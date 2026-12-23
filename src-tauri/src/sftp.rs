use crate::{
    config,
    error::{blocking, FsError, Result},
    filesystem::{Entry, Listing},
};
use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use ssh2::{
    CheckResult, FileStat, HostKeyType, KnownHostFileKind, KnownHostKeyFormat, KnownHosts, Session,
    Sftp,
};
use std::{
    collections::HashMap,
    fs,
    net::{TcpStream, ToSocketAddrs},
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

const MAX_ENTRIES: usize = 100_000;
const MAX_RESOLVED_LINKS: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub directory: String,
    pub key_path: Option<String>,
    /// Remembered so a password profile does not reopen as "SSH agent".
    #[serde(default)]
    pub auth: Option<Auth>,
}

impl Profile {
    pub fn validate(&self) -> Result<()> {
        if uuid::Uuid::parse_str(&self.id).is_err()
            || self.name.trim().is_empty()
            || self.name.len() > 200
            || self.host.is_empty()
            || self.host.len() > 253
            || self.host.chars().any(|c| {
                c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | '@' | '[' | ']')
            })
            || self.port == 0
            || self.username.is_empty()
            || self.username.len() > 200
            || self.username.chars().any(char::is_control)
        {
            return Err(FsError::new(
                "invalid_connection",
                "Enter a name, hostname or IP, port, and username",
            ));
        }
        if !self.directory.is_empty() {
            remote_path(&self.directory)?;
        }
        if self
            .key_path
            .as_ref()
            .is_some_and(|path| path.contains('\0'))
        {
            return Err(FsError::new(
                "invalid_connection",
                "Invalid private key path",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Auth {
    Agent,
    Key,
    Password,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectRequest {
    pub profile: Profile,
    pub auth: Auth,
    pub password: Option<String>,
    pub passphrase: Option<String>,
    pub trust_fingerprint: Option<String>,
    /// Identifies this attempt for `cancel_sftp_connect`.
    pub attempt: String,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum ConnectResult {
    HostKey {
        fingerprint: String,
        /// The server is known already, by a key of another type.
        known: bool,
    },
    Connected {
        id: String,
        path: String,
        name: String,
    },
}

pub struct Connection {
    pub sftp: Sftp,
    _session: Session,
}

#[cfg(all(test, unix))]
impl Connection {
    pub(crate) fn socket_for_test(&self) -> std::os::fd::RawFd {
        use std::os::fd::AsRawFd;
        self._session.as_raw_fd()
    }
}

#[derive(Default)]
pub struct Manager {
    sessions: Mutex<HashMap<String, Arc<Mutex<Connection>>>>,
    known_hosts_lock: Mutex<()>,
    attempts: crate::cancellation::Registry,
}

impl Manager {
    pub fn get(&self, id: &str) -> Result<Arc<Mutex<Connection>>> {
        self.sessions
            .lock()
            .map_err(lock_error)?
            .get(id)
            .cloned()
            .ok_or_else(|| {
                FsError::new(
                    "sftp_disconnected",
                    "SFTP connection is not open. Use Connections to reconnect.",
                )
            })
    }
    pub(crate) fn connect(
        &self,
        request: ConnectRequest,
        known_path: &Path,
        user_known_path: Option<&Path>,
    ) -> Result<ConnectResult> {
        let attempt = self.attempts.register(request.attempt.clone())?;
        // The network calls run to their timeouts; a cancelled attempt must
        // only leave no trace: no trusted key and no replaced session.
        let check = || {
            attempt
                .check()
                .map_err(|_| FsError::new("cancelled", "Connecting was cancelled"))
        };
        let profile = &request.profile;
        profile.validate()?;
        let addresses = (profile.host.as_str(), profile.port)
            .to_socket_addrs()
            .map_err(|e| FsError::new("sftp_connect", e.to_string()))?;
        let mut stream = None;
        for address in addresses.take(8) {
            check()?;
            if let Ok(socket) = TcpStream::connect_timeout(&address, Duration::from_secs(10)) {
                stream = Some(socket);
                break;
            }
        }
        let stream =
            stream.ok_or_else(|| FsError::new("sftp_connect", "Unable to reach the SSH server"))?;
        stream
            .set_read_timeout(Some(Duration::from_secs(15)))
            .map_err(|e| FsError::new("sftp_connect", e.to_string()))?;
        stream
            .set_write_timeout(Some(Duration::from_secs(15)))
            .map_err(|e| FsError::new("sftp_connect", e.to_string()))?;
        let mut session = Session::new().map_err(error)?;
        session.set_timeout(15_000);
        session.set_tcp_stream(stream);
        let known_types = {
            let _guard = self.known_hosts_lock.lock().map_err(lock_error)?;
            prefer_known_keys(&session, profile, known_path, user_known_path)?
        };
        session.handshake().map_err(error)?;
        let fingerprint = format!(
            "SHA256:{}",
            STANDARD_NO_PAD.encode(session.host_key_hash(ssh2::HashType::Sha256).ok_or_else(
                || FsError::new(
                    "sftp_host_key",
                    "Server did not provide a host key fingerprint"
                )
            )?)
        );
        let (key, key_type) = session
            .host_key()
            .ok_or_else(|| FsError::new("sftp_host_key", "Server did not provide a host key"))?;
        let key = key.to_vec();
        // Hold the file lock only for file access, not during network login.
        let trusted = {
            let _guard = self.known_hosts_lock.lock().map_err(lock_error)?;
            verify_host(
                &session,
                profile,
                &key,
                key_type,
                known_path,
                user_known_path,
            )?
        };
        if !trusted && request.trust_fingerprint.as_deref() != Some(&fingerprint) {
            if request.trust_fingerprint.is_some() {
                return Err(FsError::new(
                    "sftp_host_key_changed",
                    "The server key changed after confirmation. Connection blocked.",
                ));
            }
            return Ok(ConnectResult::HostKey {
                fingerprint,
                known: known_types,
            });
        }
        check()?;
        match request.auth {
            Auth::Agent => authenticate_with_agent(&session, &profile.username)?,
            Auth::Key => {
                let path = profile
                    .key_path
                    .as_ref()
                    .filter(|p| !p.is_empty())
                    .ok_or_else(|| {
                        FsError::new("invalid_connection", "Choose a private key file")
                    })?;
                session
                    .userauth_pubkey_file(
                        &profile.username,
                        None,
                        Path::new(path),
                        request.passphrase.as_deref(),
                    )
                    .map_err(error)?;
            }
            Auth::Password => session
                .userauth_password(&profile.username, request.password.as_deref().unwrap_or(""))
                .map_err(error)?,
        }
        if !session.authenticated() {
            return Err(FsError::new("sftp_auth", "SSH authentication failed"));
        }
        let sftp = session.sftp().map_err(error)?;
        let start = if profile.directory.is_empty() {
            "."
        } else {
            &profile.directory
        };
        let path = sftp.realpath(Path::new(start)).map_err(error)?;
        let path = path
            .to_str()
            .ok_or_else(|| FsError::new("invalid_path", "Remote path is not valid Unicode"))?
            .to_owned();
        remote_path(&path)?;
        if !sftp.stat(Path::new(&path)).map_err(error)?.is_dir() {
            return Err(FsError::new(
                "invalid_path",
                "Starting directory is not a folder",
            ));
        }
        if !trusted {
            let _guard = self.known_hosts_lock.lock().map_err(lock_error)?;
            check()?;
            save_host(&session, profile, &key, key_type, known_path)?;
        }
        let mut sessions = self.sessions.lock().map_err(lock_error)?;
        check()?;
        // Reconnecting replaces an idle (possibly dead) session, never one mid-transfer.
        if sessions
            .get(&profile.id)
            .is_some_and(|old| matches!(old.try_lock(), Err(std::sync::TryLockError::WouldBlock)))
        {
            return Err(FsError::new(
                "sftp_busy",
                "This connection is busy with a transfer. Reconnect when it finishes.",
            ));
        }
        let old = sessions.insert(
            profile.id.clone(),
            Arc::new(Mutex::new(Connection {
                sftp,
                _session: session,
            })),
        );
        // Closing a dead session waits for the network timeout; do it unlocked.
        drop(sessions);
        drop(old);
        Ok(ConnectResult::Connected {
            id: profile.id.clone(),
            path,
            name: profile.name.clone(),
        })
    }
}

/// Offers every key of the SSH agent, as `ssh` does. The library's own
/// `userauth_agent` stops after the first one.
fn authenticate_with_agent(session: &Session, username: &str) -> Result<()> {
    let mut agent = session.agent().map_err(error)?;
    agent
        .connect()
        .map_err(|e| FsError::new("sftp_auth", format!("The SSH agent is not available: {e}")))?;
    agent.list_identities().map_err(error)?;
    let identities = agent.identities().map_err(error)?;
    if identities.is_empty() {
        return Err(FsError::new(
            "sftp_auth",
            "The SSH agent has no keys. Add one with ssh-add, or choose a private key file.",
        ));
    }
    let mut last = None;
    for identity in &identities {
        match agent.userauth(username, identity) {
            Ok(()) => return Ok(()),
            Err(e) => last = Some(e),
        }
    }
    Err(FsError::new(
        "sftp_auth",
        format!(
            "The server accepted none of the {} keys in the SSH agent: {}",
            identities.len(),
            last.unwrap()
        ),
    ))
}

const KEY_TYPES: [&str; 6] = [
    "ssh-ed25519",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "ssh-rsa",
    "ssh-dss",
];

fn key_type_name(kind: HostKeyType) -> Result<&'static str> {
    Ok(match kind {
        HostKeyType::Rsa => "ssh-rsa",
        HostKeyType::Dss => "ssh-dss",
        HostKeyType::Ecdsa256 => "ecdsa-sha2-nistp256",
        HostKeyType::Ecdsa384 => "ecdsa-sha2-nistp384",
        HostKeyType::Ecdsa521 => "ecdsa-sha2-nistp521",
        HostKeyType::Ed25519 => "ssh-ed25519",
        _ => {
            return Err(FsError::new(
                "sftp_host_key",
                "Unsupported server host key type",
            ))
        }
    })
}

/// The server's name in a known_hosts file: a port other than 22 is part of it.
fn known_host_name(profile: &Profile) -> String {
    if profile.port == 22 {
        profile.host.clone()
    } else {
        format!("[{}]:{}", profile.host, profile.port)
    }
}

/// The text of a known_hosts file; empty when there is none.
fn read_known_hosts(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        result => result.map_err(|e| FsError::io(e, path)),
    }
}

/// libssh2 compares a key with every entry for the host whatever its type, so
/// an ed25519 line would "mismatch" an ECDSA key: load the lines of one type.
/// Unreadable lines are skipped, as OpenSSH does.
fn hosts_of_type(session: &Session, contents: &str, type_name: &str) -> Result<KnownHosts> {
    let mut hosts = session.known_hosts().map_err(error)?;
    for line in contents.lines() {
        if line.split_whitespace().nth(1) == Some(type_name) {
            let _ = hosts.read_str(line, KnownHostFileKind::OpenSSH);
        }
    }
    Ok(hosts)
}

/// Asks the server for a key of a type that is known for it, as OpenSSH does:
/// a server has several keys, and another one would look like a new server.
/// Returns whether any key of this server is known.
fn prefer_known_keys(
    session: &Session,
    profile: &Profile,
    path: &Path,
    user_path: Option<&Path>,
) -> Result<bool> {
    let mut files = Vec::new();
    for path in user_path.into_iter().chain(std::iter::once(path)) {
        files.push(read_known_hosts(path)?);
    }
    let known_types = |name: &str| -> Result<Vec<&str>> {
        let mut types = Vec::new();
        for kind in KEY_TYPES {
            for contents in &files {
                // No key equals this one: anything but "not found" is an entry.
                let result = hosts_of_type(session, contents, kind)?.check(name, b"-");
                if !matches!(result, CheckResult::NotFound) {
                    types.push(kind);
                    break;
                }
            }
        }
        Ok(types)
    };
    let mut types = known_types(&known_host_name(profile))?;
    let known = !types.is_empty();
    if !known && profile.port != 22 {
        types = known_types(&profile.host)?;
    }
    if !types.is_empty() {
        let mut algorithms = session
            .supported_algs(ssh2::MethodType::HostKey)
            .map_err(error)?;
        // Stable: within both groups the library's order stays.
        algorithms.sort_by_key(|algorithm| {
            let kind = if algorithm.starts_with("rsa-sha2-") {
                "ssh-rsa"
            } else {
                algorithm
            };
            !types.contains(&kind)
        });
        session
            .method_pref(ssh2::MethodType::HostKey, &algorithms.join(","))
            .map_err(error)?;
    }
    Ok(known)
}

fn verify_host(
    session: &Session,
    profile: &Profile,
    key: &[u8],
    kind: HostKeyType,
    path: &Path,
    user_path: Option<&Path>,
) -> Result<bool> {
    let type_name = key_type_name(kind)?;
    let encoded_key = base64::engine::general_purpose::STANDARD.encode(key);
    let mut trusted = false;
    for path in user_path.into_iter().chain(std::iter::once(path)) {
        let contents = read_known_hosts(path)?;
        for line in contents.lines() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            // libssh2 does not know markers; honour @revoked for this exact key.
            if fields.first() == Some(&"@revoked")
                && fields.get(2) == Some(&type_name)
                && fields.get(3) == Some(&encoded_key.as_str())
            {
                return Err(FsError::new(
                    "sftp_host_key_changed",
                    format!(
                        "The server key is revoked in {}. Connection blocked.",
                        path.display()
                    ),
                ));
            }
        }
        let hosts = hosts_of_type(session, &contents, type_name)?;
        let mut result = hosts.check(&known_host_name(profile), key);
        // The entry for port 22 can confirm a server on another port, but a
        // different key there only means that it is another server.
        if profile.port != 22
            && matches!(result, CheckResult::NotFound)
            && matches!(hosts.check(&profile.host, key), CheckResult::Match)
        {
            result = CheckResult::Match;
        }
        match result {
            CheckResult::Match => trusted = true,
            CheckResult::NotFound => {}
            _ => {
                return Err(FsError::new(
                    "sftp_host_key_changed",
                    format!(
                        "SSH host key does not match {}. Connection blocked. Verify the server key outside myCmd before updating that file.",
                        path.display()
                    ),
                ))
            }
        }
    }
    Ok(trusted)
}

fn save_host(
    session: &Session,
    profile: &Profile,
    key: &[u8],
    kind: HostKeyType,
    path: &Path,
) -> Result<()> {
    let mut hosts = session.known_hosts().map_err(error)?;
    if path.exists() {
        hosts
            .read_file(path, KnownHostFileKind::OpenSSH)
            .map_err(error)?;
    }
    let host = known_host_name(profile);
    let format = match kind {
        HostKeyType::Rsa => KnownHostKeyFormat::SshRsa,
        HostKeyType::Dss => KnownHostKeyFormat::SshDss,
        HostKeyType::Ecdsa256 => KnownHostKeyFormat::Ecdsa256,
        HostKeyType::Ecdsa384 => KnownHostKeyFormat::Ecdsa384,
        HostKeyType::Ecdsa521 => KnownHostKeyFormat::Ecdsa521,
        HostKeyType::Ed25519 => KnownHostKeyFormat::Ed25519,
        _ => {
            return Err(FsError::new(
                "sftp_host_key",
                "Unsupported server host key type",
            ))
        }
    };
    hosts.add(&host, key, "myCmd", format).map_err(error)?;
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent).map_err(|e| FsError::io(e, parent))?;
    let temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| FsError::io(e, path))?;
    hosts
        .write_file(temp.path(), KnownHostFileKind::OpenSSH)
        .map_err(error)?;
    temp.as_file()
        .sync_all()
        .map_err(|e| FsError::io(e, path))?;
    temp.persist(path).map_err(|e| FsError::io(e.error, path))?;
    Ok(())
}

pub fn error(error: ssh2::Error) -> FsError {
    let code = match error.code() {
        ssh2::ErrorCode::SFTP(2 | 10) => "not_found",
        ssh2::ErrorCode::SFTP(3) => "permission_denied",
        _ => "sftp_error",
    };
    FsError::new(code, error.to_string())
}
fn lock_error(error: impl std::fmt::Display) -> FsError {
    FsError::new("sftp_error", error.to_string())
}

pub fn remote_path(path: &str) -> Result<()> {
    if !path.starts_with('/')
        || path.len() > 16_384
        || path.contains(['\0', '\\'])
        || path.split('/').any(|p| p == "." || p == "..")
    {
        return Err(FsError::new(
            "invalid_path",
            "Enter an absolute remote path without dot segments or backslashes",
        ));
    }
    Ok(())
}
pub fn remote_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 1024
        || matches!(name, "." | "..")
        || name.contains(['/', '\\', '\0'])
    {
        return Err(FsError::new("invalid_path", "Unsafe remote filename"));
    }
    Ok(())
}
pub fn join(parent: &str, name: &str) -> Result<String> {
    remote_path(parent)?;
    remote_name(name)?;
    Ok(format!("{}/{name}", parent.trim_end_matches('/')))
}
pub fn parent(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit_once('/')
        .map(|(parent, _)| if parent.is_empty() { "/" } else { parent })
        .unwrap_or("/")
        .to_owned()
}
pub fn name(path: &str) -> Result<&str> {
    remote_path(path)?;
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    remote_name(name)?;
    Ok(name)
}

/// Names that cannot be addressed (non-Unicode or containing '\\'), lossily decoded for messages.
pub type InvalidNames = Vec<String>;

pub fn directory(
    sftp: &Sftp,
    path: &str,
    mut check: impl FnMut() -> Result<()>,
) -> Result<(Vec<(String, FileStat)>, InvalidNames)> {
    remote_path(path)?;
    let mut handle = sftp.opendir(Path::new(path)).map_err(error)?;
    let mut entries = Vec::new();
    let mut invalid = Vec::new();
    loop {
        check()?;
        let item = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handle.readdir()))
            .map_err(|_| FsError::new("invalid_path", "Remote directory contains filenames that cannot be represented on this platform"))?;
        match item {
            Ok((path, stat)) => {
                let Some(name) = path.to_str().filter(|name| remote_name(name).is_ok()) else {
                    if path
                        .to_str()
                        .is_some_and(|name| name == "." || name == "..")
                    {
                        continue;
                    }
                    invalid.push(path.to_string_lossy().into_owned());
                    continue;
                };
                if entries.len() >= MAX_ENTRIES {
                    return Err(FsError::new(
                        "sftp_limit",
                        "Remote directory exceeds 100,000 entries",
                    ));
                }
                entries.push((name.to_owned(), stat));
            }
            // libssh2 reports FILE (-16) when a directory handle reaches EOF.
            Err(e) if e.code() == ssh2::ErrorCode::Session(-16) => break,
            Err(e) => return Err(error(e)),
        }
    }
    Ok((entries, invalid))
}

pub fn entry(path: &str, stat: &FileStat) -> Result<Entry> {
    let name = name(path)?.to_owned();
    let kind = stat.file_type();
    let is_dir = stat.is_dir();
    let is_link = kind == ssh2::FileType::Symlink;
    if !is_dir && !is_link && !stat.is_file() {
        return Err(FsError::new(
            "invalid_path",
            "Unsupported remote filesystem object",
        ));
    }
    Ok(Entry {
        extension: name
            .rsplit_once('.')
            .map(|(_, ext)| ext)
            .unwrap_or("")
            .into(),
        hidden: name.starts_with('.'),
        name,
        path: path.into(),
        r#type: if is_dir {
            "directory"
        } else if is_link {
            "symlink"
        } else {
            "file"
        }
        .into(),
        size: if is_dir { 0 } else { stat.size.unwrap_or(0) },
        modified: stat.mtime,
        directory_target: is_dir,
    })
}

#[tauri::command]
pub async fn connect_sftp(
    request: ConnectRequest,
    state: tauri::State<'_, Arc<Manager>>,
) -> Result<ConnectResult> {
    let manager = state.inner().clone();
    blocking("sftp_error", move || {
        let known = config::config_dir().join("sftp_known_hosts");
        let user_known = dirs::home_dir().map(|home| home.join(".ssh/known_hosts"));
        manager.connect(request, &known, user_known.as_deref())
    })
    .await
}
#[tauri::command]
pub fn cancel_sftp_connect(attempt: String, state: tauri::State<'_, Arc<Manager>>) -> Result<()> {
    state.attempts.cancel(&[attempt])
}
#[tauri::command]
pub async fn disconnect_sftp(id: String, state: tauri::State<'_, Arc<Manager>>) -> Result<()> {
    let manager = state.inner().clone();
    blocking("sftp_error", move || {
        let session = manager.sessions.lock().map_err(lock_error)?.remove(&id);
        drop(session);
        Ok(())
    })
    .await
}
#[tauri::command]
pub async fn list_sftp(
    id: String,
    path: String,
    state: tauri::State<'_, Arc<Manager>>,
) -> Result<Listing> {
    let connection = state.get(&id)?;
    blocking("sftp_error", move || {
        remote_path(&path)?;
        // A transfer holds the connection for its whole run; fail fast instead of freezing the panel.
        let connection = connection.try_lock().map_err(|e| match e {
            std::sync::TryLockError::WouldBlock => FsError::new(
                "sftp_busy",
                "Connection is busy with a transfer. Refresh when it finishes.",
            ),
            std::sync::TryLockError::Poisoned(e) => lock_error(e),
        })?;
        let sftp = &connection.sftp;
        let canonical = sftp.realpath(Path::new(&path)).map_err(error)?;
        let path = canonical
            .to_str()
            .ok_or_else(|| FsError::new("invalid_path", "Remote path is not Unicode"))?
            .to_owned();
        remote_path(&path)?;
        let mut entries = Vec::new();
        // Names this app cannot address (non-Unicode, containing '\\') are hidden, not fatal.
        let (items, invalid) = directory(sftp, &path, || Ok(()))?;
        let mut skipped = invalid.len();
        let mut warnings = Vec::new();
        // shortcut: each link target is one sequential round trip under the
        // connection lock; past this many, links are listed as non-directories.
        let mut resolvable = MAX_RESOLVED_LINKS;
        for (name, stat) in items {
            let full = join(&path, &name)?;
            match entry(&full, &stat) {
                Ok(mut item) => {
                    if item.r#type == "symlink" {
                        if resolvable == 0 && warnings.is_empty() {
                            warnings.push(FsError::new(
                                "sftp_links_unresolved",
                                format!(
                                    "Only the first {MAX_RESOLVED_LINKS} symbolic links were checked for folder targets."
                                ),
                            ));
                        }
                        if resolvable > 0 {
                            resolvable -= 1;
                            item.directory_target =
                                sftp.stat(Path::new(&full)).is_ok_and(|stat| stat.is_dir());
                        }
                    }
                    entries.push(item);
                }
                Err(_) => skipped += 1,
            }
        }
        Ok(Listing {
            parent: if path == "/" {
                None
            } else {
                Some(parent(&path))
            },
            path,
            entries,
            skipped_entries: skipped,
            warnings,
        })
    }).await
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn profile() -> Profile {
        Profile {
            id: uuid::Uuid::new_v4().to_string(),
            name: "Test".into(),
            host: "127.0.0.1".into(),
            port: 22,
            username: "test".into(),
            directory: String::new(),
            key_path: None,
            auth: Some(Auth::Password),
        }
    }

    #[test]
    fn profiles_saved_before_auth_was_remembered_still_load() {
        let json = r#"{"id":"b02db8da-ccdc-41bb-8db0-5c7b0e798d7a","name":"W","host":"h","port":22,"username":"u","directory":"","keyPath":null}"#;
        assert_eq!(serde_json::from_str::<Profile>(json).unwrap().auth, None);
        let saved = serde_json::to_string(&profile()).unwrap();
        assert!(saved.contains(r#""auth":"password""#));
    }

    #[test]
    fn validates_connections_and_remote_paths_at_the_boundary() {
        let mut item = profile();
        item.validate().unwrap();
        item.host = "host\0attacker".into();
        assert!(item.validate().is_err());
        for path in ["relative", "/a/../b", "/a/./b", "/a\\b", "/nul\0"] {
            assert!(remote_path(path).is_err());
        }
        for child in [
            "",
            ".",
            "..",
            "../outside",
            "nested/file",
            "nested\\file",
            "nul\0",
        ] {
            assert!(join("/safe", child).is_err());
        }
        assert_eq!(join("/", "日本語 # %.txt").unwrap(), "/日本語 # %.txt");
        assert_eq!(parent("/a/b"), "/a");
        assert_eq!(parent("/a"), "/");
        assert!(name("/").is_err());
    }

    #[test]
    fn known_hosts_require_explicit_trust_and_block_changed_keys() {
        use HostKeyType::Ed25519;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        let session = Session::new().unwrap();
        let profile = profile();
        let key = b"test host key bytes";
        assert!(!verify_host(&session, &profile, key, Ed25519, &path, None).unwrap());
        save_host(&session, &profile, key, Ed25519, &path).unwrap();
        assert!(verify_host(&session, &profile, key, Ed25519, &path, None).unwrap());
        let changed =
            verify_host(&session, &profile, b"different", Ed25519, &path, None).unwrap_err();
        assert_eq!(changed.code, "sftp_host_key_changed");
        assert!(changed.message.contains(&path.display().to_string()));
        let user_path = dir.path().join("user_known_hosts");
        save_host(&session, &profile, b"conflicting", Ed25519, &user_path).unwrap();
        assert_eq!(
            verify_host(&session, &profile, key, Ed25519, &path, Some(&user_path))
                .unwrap_err()
                .code,
            "sftp_host_key_changed"
        );
    }

    #[test]
    fn known_hosts_ignore_other_key_types_unreadable_lines_and_honour_revoked_keys() {
        use HostKeyType::Ed25519;
        let dir = tempfile::tempdir().unwrap();
        let session = Session::new().unwrap();
        let profile = profile();
        let key = b"test host key bytes";
        // OpenSSH may know the host by another key type than the one negotiated.
        let line = |name: &str, key: &[u8], kind| {
            let path = dir.path().join(name);
            save_host(&session, &profile, key, kind, &path).unwrap();
            fs::read_to_string(path).unwrap()
        };
        let ecdsa = line("ecdsa", b"ecdsa key", HostKeyType::Ecdsa256);
        let ed25519 = line("ed25519", key, Ed25519);
        let mixed = dir.path().join("mixed");
        fs::write(&mixed, format!("not a known_hosts line\n{ecdsa}")).unwrap();
        assert!(!verify_host(&session, &profile, key, Ed25519, &mixed, None).unwrap());
        fs::write(&mixed, format!("not a known_hosts line\n{ecdsa}{ed25519}")).unwrap();
        assert!(verify_host(&session, &profile, key, Ed25519, &mixed, None).unwrap());
        let revoked = dir.path().join("revoked");
        fs::write(
            &revoked,
            format!(
                "@revoked * ssh-ed25519 {}\n",
                base64::engine::general_purpose::STANDARD.encode(key)
            ),
        )
        .unwrap();
        assert_eq!(
            verify_host(&session, &profile, key, Ed25519, &revoked, None)
                .unwrap_err()
                .code,
            "sftp_host_key_changed"
        );
    }

    #[test]
    fn known_hosts_tell_servers_on_other_ports_apart() {
        use HostKeyType::{Ecdsa256, Ed25519};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        let session = Session::new().unwrap();
        let standard = profile();
        let other = Profile {
            port: 2222,
            ..profile()
        };
        save_host(&session, &standard, b"standard", Ed25519, &path).unwrap();
        let verify = |profile: &Profile, key: &[u8]| {
            verify_host(&session, profile, key, Ed25519, &path, None)
        };
        // Another server behind the same address is new, not "changed".
        assert!(!verify(&other, b"other").unwrap());
        // The same server on a second port is recognized by its key.
        assert!(verify(&other, b"standard").unwrap());
        save_host(&session, &other, b"other", Ed25519, &path).unwrap();
        assert!(verify(&other, b"other").unwrap());
        assert!(verify(&standard, b"standard").unwrap());
        assert!(verify(&standard, b"other").is_err());
        assert!(verify(&other, b"replaced").is_err());

        let known = |profile: &Profile| {
            let session = Session::new().unwrap();
            prefer_known_keys(&session, profile, &path, None).unwrap()
        };
        assert!(known(&other));
        let third = Profile {
            port: 3333,
            ..profile()
        };
        assert!(!known(&third));
        save_host(&session, &third, b"ecdsa", Ecdsa256, &path).unwrap();
        assert!(known(&third));
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "starts a private local OpenSSH server and agent; requires /usr/sbin/sshd, ssh-keygen, ssh-agent and ssh-add"]
    fn sftp_live_agent_offers_every_key_and_known_host_keys_come_first() {
        use std::process::{Command, Stdio};
        struct Agent(std::process::Child);
        impl Drop for Agent {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let fixture = Fixture::new();
        let file = |name: &str| fixture.dir.path().join(name);
        let request = || ConnectRequest {
            auth: Auth::Agent,
            ..fixture.request(None)
        };
        let manager = Manager::default();
        let name = known_host_name(&fixture.profile);
        let key = |file_name: &str| fs::read_to_string(file(file_name)).unwrap();

        // Known by a type the server does not have: ask, and say so.
        fs::write(
            &fixture.known,
            format!("{name} ssh-rsa AAAAB3NzaC1yc2EAAAAB\n"),
        )
        .unwrap();
        for (known, contents) in [(false, String::new()), (true, key("known_hosts"))] {
            fs::write(&fixture.known, contents).unwrap();
            match manager.connect(request(), &fixture.known, None).unwrap() {
                ConnectResult::HostKey { known: actual, .. } => assert_eq!(actual, known),
                _ => panic!("An unknown key needs explicit trust"),
            }
        }

        let socket = file("agent.sock");
        let agent = Command::new("ssh-agent")
            .args(["-D", "-a"])
            .arg(&socket)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let _agent = Agent(agent);
        for _ in 0..100 {
            if socket.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        std::env::set_var("SSH_AUTH_SOCK", &socket);
        // Whichever of its keys the server is known by, it is not a new server.
        for host_key in ["host.pub", "host_ecdsa.pub"] {
            fs::write(&fixture.known, format!("{name} {}", key(host_key))).unwrap();
            let error = manager
                .connect(request(), &fixture.known, None)
                .unwrap_err();
            assert!(error.message.contains("no keys"), "{}", error.message);
        }
        let add = |key: &str| {
            let output = Command::new("ssh-add").arg(file(key)).output().unwrap();
            assert!(output.status.success());
        };
        add("stranger");
        let error = manager
            .connect(request(), &fixture.known, None)
            .unwrap_err();
        assert!(error.message.contains("none of the 1"), "{}", error.message);
        // The agent lists the refused key first.
        add("client");
        assert!(matches!(
            manager.connect(request(), &fixture.known, None).unwrap(),
            ConnectResult::Connected { .. }
        ));
    }

    #[cfg(unix)]
    pub struct Fixture {
        pub dir: tempfile::TempDir,
        pub profile: Profile,
        pub known: std::path::PathBuf,
        pub server: std::process::Child,
    }
    #[cfg(unix)]
    impl Fixture {
        pub fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            for (key, kind) in [
                ("host", "ed25519"),
                ("host_ecdsa", "ecdsa"),
                ("client", "ed25519"),
                ("stranger", "ed25519"),
            ] {
                let output = std::process::Command::new("ssh-keygen")
                    .args(["-q", "-t", kind, "-N", "", "-f"])
                    .arg(dir.path().join(key))
                    .output()
                    .unwrap();
                assert!(
                    output.status.success(),
                    "{}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            let username = std::process::Command::new("id")
                .arg("-un")
                .output()
                .unwrap();
            let username = String::from_utf8(username.stdout)
                .unwrap()
                .trim()
                .to_owned();
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            drop(listener);
            let config = format!("Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nHostKey {}\nAuthorizedKeysFile {}\nPidFile {}\nStrictModes no\nUsePAM no\nPasswordAuthentication no\nPubkeyAuthentication yes\nPermitRootLogin yes\nAllowUsers {username}\nSubsystem sftp internal-sftp\nLogLevel ERROR\n", dir.path().join("host").display(), dir.path().join("host_ecdsa").display(), dir.path().join("client.pub").display(), dir.path().join("sshd.pid").display());
            let config_path = dir.path().join("sshd_config");
            fs::write(&config_path, config).unwrap();
            let log = fs::File::create(dir.path().join("sshd.log")).unwrap();
            let server = std::process::Command::new("/usr/sbin/sshd")
                .args(["-D", "-e", "-f"])
                .arg(config_path)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(log)
                .spawn()
                .unwrap();
            let mut fixture = Self {
                known: dir.path().join("known_hosts"),
                profile: Profile {
                    port,
                    username,
                    key_path: Some(dir.path().join("client").to_str().unwrap().into()),
                    ..profile()
                },
                dir,
                server,
            };
            for _ in 0..100 {
                if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                    return fixture;
                }
                if fixture.server.try_wait().unwrap().is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            panic!(
                "Private sshd did not start: {}",
                fs::read_to_string(fixture.dir.path().join("sshd.log")).unwrap()
            );
        }
        pub fn request(&self, fingerprint: Option<String>) -> ConnectRequest {
            ConnectRequest {
                profile: self.profile.clone(),
                auth: Auth::Key,
                password: None,
                passphrase: None,
                trust_fingerprint: fingerprint,
                attempt: uuid::Uuid::new_v4().to_string(),
            }
        }
        pub fn connect(&self, manager: &Manager) {
            let result = manager
                .connect(self.request(None), &self.known, None)
                .unwrap();
            let fingerprint = match result {
                ConnectResult::HostKey { fingerprint, .. } => fingerprint,
                _ => panic!("Unknown server must require explicit trust"),
            };
            assert_eq!(
                manager
                    .connect(self.request(Some("SHA256:wrong".into())), &self.known, None)
                    .unwrap_err()
                    .code,
                "sftp_host_key_changed"
            );
            assert!(!self.known.exists());
            let cancelled = self.request(Some(fingerprint.clone()));
            manager
                .attempts
                .cancel(std::slice::from_ref(&cancelled.attempt))
                .unwrap();
            let error = manager.connect(cancelled, &self.known, None).unwrap_err();
            assert_eq!(error.code, "cancelled");
            assert!(!self.known.exists());
            let mut denied = self.request(Some(fingerprint.clone()));
            denied.profile.username = "mycmd-no-such-user".into();
            assert!(manager.connect(denied, &self.known, None).is_err());
            assert!(!self.known.exists());
            assert!(matches!(
                manager
                    .connect(self.request(Some(fingerprint)), &self.known, None)
                    .unwrap(),
                ConnectResult::Connected { .. }
            ));
            assert!(matches!(
                manager
                    .connect(self.request(None), &self.known, None)
                    .unwrap(),
                ConnectResult::Connected { .. }
            ));
        }
    }
    #[cfg(unix)]
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = self.server.kill();
            let _ = self.server.wait();
        }
    }
}
