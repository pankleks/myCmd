use crate::{
    error::{blocking, FsError, Result},
    filesystem::{self, Entry, Listing},
};
use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    path::Path,
};

const MAX_ENTRIES: usize = 100_000;
const MAX_UNPACKED_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_LINK_TARGET_BYTES: u64 = 64 * 1024;

/// Entry options that keep the item's date and Unix permissions.
pub fn zip_options(metadata: &std::fs::Metadata) -> zip::write::FullFileOptions<'static> {
    use chrono::{Datelike, Timelike};
    let mut options = zip::write::FullFileOptions::default();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        options = options.unix_permissions(metadata.permissions().mode() & 0o777);
    }
    let seconds = filetime::FileTime::from_last_modification_time(metadata).unix_seconds();
    // The classic field: local time, in steps of two seconds, from 1980.
    let local =
        chrono::DateTime::from_timestamp(seconds, 0).map(|t| t.with_timezone(&chrono::Local));
    if let Some(time) = local.and_then(|t| {
        zip::DateTime::from_date_and_time(
            u16::try_from(t.year()).ok()?,
            t.month() as u8,
            t.day() as u8,
            t.hour() as u8,
            t.minute() as u8,
            t.second() as u8,
        )
        .ok()
    }) {
        options = options.last_modified_time(time);
    }
    // The "extended timestamp" (UT) field: exact and in UTC, as Info-ZIP does.
    if let Ok(seconds) = i32::try_from(seconds) {
        let mut data = vec![1];
        data.extend(seconds.to_le_bytes());
        // Without it the entry still has its classic date.
        let _ = options.add_extra_data(0x5455, data.into(), false);
    }
    options
}

/// What an archive says about an entry, besides its content.
#[derive(Default)]
struct Attributes {
    modified: Option<filetime::FileTime>,
    mode: Option<u32>,
}
impl Attributes {
    fn zip<R: std::io::Read>(entry: &zip::read::ZipFile<R>) -> Self {
        use chrono::TimeZone;
        let exact = entry.extra_data_fields().find_map(|field| match field {
            // Signed, although the library reads it as unsigned.
            zip::ExtraField::ExtendedTimestamp(time) => {
                time.mod_time().map(|t| i64::from(t as i32))
            }
            _ => None,
        });
        let classic = || {
            let time = entry.last_modified()?;
            chrono::Local
                .with_ymd_and_hms(
                    time.year().into(),
                    time.month().into(),
                    time.day().into(),
                    time.hour().into(),
                    time.minute().into(),
                    time.second().into(),
                )
                .earliest()
                .map(|t| t.timestamp())
        };
        Self {
            modified: exact
                .or_else(classic)
                .map(|seconds| filetime::FileTime::from_unix_time(seconds, 0)),
            mode: entry.unix_mode(),
        }
    }
    fn seven_zip(entry: &sevenz_rust2::ArchiveEntry) -> Self {
        // p7zip keeps the Unix mode in the upper half of the attributes.
        const UNIX_EXTENSION: u32 = 0x8000;
        let attributes = entry.windows_attributes;
        Self {
            modified: entry
                .has_last_modified_date
                .then(|| filetime::FileTime::from_system_time(entry.last_modified_date.into())),
            mode: (entry.has_windows_attributes && attributes & UNIX_EXTENSION != 0)
                .then_some(attributes >> 16),
        }
    }
    fn is_link(&self) -> bool {
        self.mode.is_some_and(|mode| mode & 0o170000 == 0o120000)
    }
    /// Best effort: the content is what matters. The permissions of the new
    /// item set the limit, so an archive cannot open it up beyond the umask.
    fn apply(&self, path: &Path) {
        #[cfg(unix)]
        if let Some(mode) = self.mode.map(|mode| mode & 0o777).filter(|mode| *mode != 0) {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(metadata) = std::fs::symlink_metadata(path) {
                let own = metadata.permissions().mode() & 0o777;
                // Whoever may read a new file may also run it; the owner can
                // always go through a folder and move its contents.
                let allowed = own | (own & 0o444) >> 2;
                let owner = if metadata.is_dir() { 0o700 } else { 0o400 };
                let mode = mode & allowed | owner;
                let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
            }
        }
        if let Some(modified) = self.modified {
            let _ = filetime::set_file_mtime(path, modified);
        }
    }
}

struct CheckedReader<'a> {
    reader: &'a mut dyn std::io::Read,
    check: &'a dyn Fn() -> Result<()>,
    budget: &'a mut u64,
}
impl std::io::Read for CheckedReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        (self.check)().map_err(|error| std::io::Error::other(error.message))?;
        let size = self.reader.read(buffer)?;
        *self.budget = self.budget.saturating_add(size as u64);
        if *self.budget > MAX_UNPACKED_BYTES {
            return Err(std::io::Error::other(
                "Archive rewrite exceeds the 8 GiB safety limit",
            ));
        }
        Ok(size)
    }
}

pub fn delete_selected(
    path: &Path,
    directory: &str,
    members: &[String],
    check: impl Fn() -> Result<()>,
) -> Result<()> {
    check()?;
    if safe_name(directory).is_none()
        || (!directory.is_empty() && !directory.ends_with('/'))
        || members.is_empty()
    {
        return Err(FsError::new(
            "invalid_path",
            "Invalid archive deletion selection",
        ));
    }
    for member in members {
        filesystem::validate_name(member)?;
    }
    let members: HashSet<&str> = members.iter().map(String::as_str).collect();
    let path = filesystem::absolute(path)?;
    let original = std::fs::symlink_metadata(&path).map_err(|e| FsError::io(e, &path))?;
    if !original.is_file() || original.file_type().is_symlink() || original.permissions().readonly()
    {
        return Err(FsError::new(
            "invalid_path",
            "Archive must be a writable regular file",
        ));
    }
    let error = |e: String| FsError::new("archive_error", e);
    let mut removed = std::collections::BTreeSet::new();
    let mut keep = |name: &str| -> Result<bool> {
        // Like extraction: unselected members are copied raw, never resolved,
        // so an unsafe name only blocks a selection that contains it.
        if !selected(name, directory, &members) {
            return Ok(true);
        }
        let safe = safe_name(name).ok_or_else(|| error("Unsafe archive member path".into()))?;
        let first = safe[directory.len()..]
            .split('/')
            .next()
            .unwrap_or_default();
        removed.insert(first.to_owned());
        Ok(false)
    };
    let mut replacement = tempfile::NamedTempFile::new_in(path.parent().unwrap())
        .map_err(|e| FsError::io(e, &path))?;
    if has_extension(&path, "zip") {
        let mut archive =
            zip::ZipArchive::new(File::open(&path).map_err(|e| FsError::io(e, &path))?)
                .map_err(|e| error(e.to_string()))?;
        if archive.len() > MAX_ENTRIES {
            return Err(error("Too many archive entries".into()));
        }
        let mut writer = zip::ZipWriter::new(replacement.as_file_mut());
        writer.set_raw_comment(archive.comment().to_vec().into());
        for i in 0..archive.len() {
            check()?;
            let entry = archive.by_index_raw(i).map_err(|e| error(e.to_string()))?;
            if !keep(entry.name())? {
                continue;
            }
            if !entry.is_symlink() && !entry.is_dir() {
                writer
                    .raw_copy_file(entry)
                    .map_err(|e| error(e.to_string()))?;
                continue;
            }
            // A raw copy marks every entry as a regular file, which turns
            // links into text files: write links and folders again instead.
            let name = entry.name().to_owned();
            let link = entry.is_symlink();
            let mut options = zip::write::SimpleFileOptions::default();
            if let Some(mode) = entry.unix_mode() {
                options = options.unix_permissions(mode);
            }
            if let Some(modified) = entry.last_modified().filter(|time| time.is_valid()) {
                options = options.last_modified_time(modified);
            }
            drop(entry);
            if link {
                let mut target = String::new();
                let entry = archive.by_index(i).map_err(|e| error(e.to_string()))?;
                if entry.size() > MAX_LINK_TARGET_BYTES {
                    return Err(error(format!("Invalid symbolic link: {name}")));
                }
                std::io::Read::read_to_string(
                    &mut std::io::Read::take(entry, MAX_LINK_TARGET_BYTES),
                    &mut target,
                )
                .map_err(|e| error(e.to_string()))?;
                writer.add_symlink(name, target, options)
            } else {
                writer.add_directory(name, options)
            }
            .map_err(|e| error(e.to_string()))?;
        }
        writer.finish().map_err(|e| error(e.to_string()))?;
        // Validate retained members before committing the replacement.
        let mut verify = zip::ZipArchive::new(
            File::open(replacement.path()).map_err(|e| FsError::io(e, &path))?,
        )
        .map_err(|e| error(e.to_string()))?;
        let mut budget = 0;
        for i in 0..verify.len() {
            check()?;
            let mut entry = verify.by_index(i).map_err(|e| error(e.to_string()))?;
            std::io::copy(
                &mut CheckedReader {
                    reader: &mut entry,
                    check: &check,
                    budget: &mut budget,
                },
                &mut std::io::sink(),
            )
            .map_err(|e| error(e.to_string()))?;
        }
    } else if has_extension(&path, "7z") {
        let mut archive = sevenz_rust2::ArchiveReader::open(&path, sevenz_rust2::Password::empty())
            .map_err(|e| error(e.to_string()))?;
        if archive.archive().files.len() > MAX_ENTRIES {
            return Err(error("Too many archive entries".into()));
        }
        let mut writer = sevenz_rust2::ArchiveWriter::new(replacement.as_file_mut())
            .map_err(|e| error(e.to_string()))?;
        let mut budget = 0;
        let mut failure = None;
        archive
            .for_each_entries(|entry, reader| {
                if failure.is_some() {
                    return Ok(false);
                }
                let result = (|| -> Result<()> {
                    check()?;
                    if entry.is_anti_item {
                        return Err(error("7z anti-items are not supported for deletion".into()));
                    }
                    let retained = keep(&entry.name)?;
                    let mut checked = CheckedReader {
                        reader,
                        check: &check,
                        budget: &mut budget,
                    };
                    if retained {
                        writer
                            .push_archive_entry(entry.clone(), Some(&mut checked))
                            .map_err(|e| error(e.to_string()))?;
                    }
                    // Deleted members still need draining in solid blocks.
                    std::io::copy(&mut checked, &mut std::io::sink())
                        .map_err(|e| error(e.to_string()))?;
                    Ok(())
                })();
                if let Err(error) = result {
                    failure = Some(error);
                    return Ok(false);
                }
                Ok(true)
            })
            .map_err(|e| error(e.to_string()))?;
        if let Some(failure) = failure {
            return Err(failure);
        }
        writer.finish().map_err(|e| error(e.to_string()))?;
        let mut verify =
            sevenz_rust2::ArchiveReader::open(replacement.path(), sevenz_rust2::Password::empty())
                .map_err(|e| error(e.to_string()))?;
        budget = 0;
        verify
            .for_each_entries(|_, reader| {
                std::io::copy(
                    &mut CheckedReader {
                        reader,
                        check: &check,
                        budget: &mut budget,
                    },
                    &mut std::io::sink(),
                )?;
                Ok(true)
            })
            .map_err(|e| error(e.to_string()))?;
    } else {
        return Err(error("Only ZIP and 7z are supported".into()));
    }
    if members.iter().any(|member| !removed.contains(*member)) {
        return Err(error("Selected archive member no longer exists".into()));
    }
    check()?;
    let current = std::fs::symlink_metadata(&path).map_err(|e| FsError::io(e, &path))?;
    if !current.is_file()
        || current.len() != original.len()
        || current.modified().ok() != original.modified().ok()
    {
        return Err(error(
            "Archive changed during rewrite; original was not replaced".into(),
        ));
    }
    replacement
        .as_file()
        .set_permissions(original.permissions())
        .map_err(|e| FsError::io(e, &path))?;
    replacement
        .as_file()
        .sync_all()
        .map_err(|e| FsError::io(e, &path))?;
    replacement
        .persist(&path)
        .map_err(|e| error(e.to_string()))?;
    Ok(())
}

#[derive(Debug)]
pub struct Extracted {
    pub paths: Vec<std::path::PathBuf>,
    /// Symbolic links left out: they could point anywhere outside the target.
    pub skipped_links: u64,
}

/// Decode into private staging, then let the regular copy worker handle
/// conflicts and commit files. Never extract archive paths into the target.
pub fn extract_selected(
    archive_path: &Path,
    directory: &str,
    members: &[String],
    staging: &Path,
    check: impl Fn() -> Result<()>,
) -> Result<Extracted> {
    use std::io::{Read, Write};
    if safe_name(directory).is_none()
        || (!directory.is_empty() && !directory.ends_with('/'))
        || members.is_empty()
    {
        return Err(FsError::new("invalid_path", "Invalid extraction selection"));
    }
    for member in members {
        filesystem::validate_name(member)?;
    }
    let members: HashSet<&str> = members.iter().map(String::as_str).collect();
    let archive_path = filesystem::absolute(archive_path)?;
    let mut count = 0usize;
    let mut written = 0u64;
    let mut found = std::collections::BTreeSet::new();
    let mut paths = std::collections::BTreeSet::new();
    let mut folders = Vec::new();
    let mut skipped_links = 0;
    let mut extract =
        |name: &str, folder: bool, attributes: Attributes, reader: &mut dyn Read| -> Result<()> {
            check()?;
            count += 1;
            if count > MAX_ENTRIES {
                return Err(FsError::new("archive_limit", "Too many archive entries"));
            }
            if !selected(name, directory, &members) {
                return Ok(());
            }
            let Some(name) = safe_name(name) else {
                return Err(FsError::new("invalid_path", "Unsafe archive member path"));
            };
            let Some(relative) = name.strip_prefix(directory) else {
                return Ok(());
            };
            let relative = relative.trim_end_matches('/');
            let first = relative.split('/').next().unwrap_or_default();
            if !members.contains(first) {
                return Ok(());
            }
            found.insert(first.to_owned());
            if relative.is_empty() || relative.split('/').any(|part| part.is_empty()) {
                return Err(FsError::new(
                    "invalid_path",
                    "Ambiguous archive member path",
                ));
            }
            if attributes.is_link() {
                skipped_links += 1;
                return Ok(());
            }
            let target = staging.join(relative);
            for component in relative.split('/') {
                filesystem::validate_name(component)?;
            }
            if folder {
                std::fs::create_dir_all(&target).map_err(|e| FsError::io(e, &target))?;
                folders.push((target, attributes));
            } else {
                if !paths.insert(relative.to_owned()) {
                    return Err(FsError::new("invalid_path", "Duplicate archive member"));
                }
                std::fs::create_dir_all(target.parent().unwrap())
                    .map_err(|e| FsError::io(e, &target))?;
                let mut output = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&target)
                    .map_err(|e| FsError::io(e, &target))?;
                let mut buffer = [0u8; 64 * 1024];
                loop {
                    check()?;
                    let size = reader
                        .read(&mut buffer)
                        .map_err(|e| FsError::io(e, &target))?;
                    if size == 0 {
                        break;
                    }
                    written += size as u64;
                    if written > MAX_UNPACKED_BYTES {
                        return Err(FsError::new(
                            "archive_limit",
                            "Extraction exceeds the 8 GiB safety limit",
                        ));
                    }
                    output
                        .write_all(&buffer[..size])
                        .map_err(|e| FsError::io(e, &target))?;
                }
                drop(output);
                attributes.apply(&target);
            }
            Ok(())
        };
    let archive_error = |e: String| FsError::new("archive_error", e);
    if has_extension(&archive_path, "zip") {
        let mut archive = zip::ZipArchive::new(
            File::open(&archive_path).map_err(|e| FsError::io(e, &archive_path))?,
        )
        .map_err(|e| archive_error(e.to_string()))?;
        if archive.len() > MAX_ENTRIES {
            return Err(archive_error("Too many archive entries".into()));
        }
        for i in 0..archive.len() {
            check()?;
            // Raw metadata allows unselected encrypted files to be skipped.
            let raw = archive
                .by_index_raw(i)
                .map_err(|e| archive_error(e.to_string()))?;
            let name = raw.name().to_owned();
            let folder = raw.is_dir();
            drop(raw);
            // Unsafe names outside the selection are never extracted, so they need not block it.
            if !selected(&name, directory, &members) {
                continue;
            }
            let mut entry = archive
                .by_index(i)
                .map_err(|e| archive_error(e.to_string()))?;
            extract(&name, folder, Attributes::zip(&entry), &mut entry)?;
        }
    } else if has_extension(&archive_path, "7z") {
        let mut archive =
            sevenz_rust2::ArchiveReader::open(&archive_path, sevenz_rust2::Password::empty())
                .map_err(|e| archive_error(e.to_string()))?;
        if archive.archive().files.len() > MAX_ENTRIES {
            return Err(archive_error("Too many archive entries".into()));
        }
        let mut failure = None;
        archive
            .for_each_entries(|entry, reader| {
                if failure.is_some() {
                    return Ok(false);
                }
                if entry.is_anti_item {
                    return Ok(true);
                }
                let attributes = Attributes::seven_zip(entry);
                match extract(&entry.name, entry.is_directory, attributes, reader) {
                    Ok(()) => {
                        // Solid blocks share a decoder. Every member must be
                        // consumed, even when it is outside the selection.
                        let mut buffer = [0u8; 64 * 1024];
                        loop {
                            if let Err(error) = check() {
                                failure = Some(error);
                                return Ok(false);
                            }
                            match reader.read(&mut buffer) {
                                Ok(0) => break,
                                Ok(_) => {}
                                Err(error) => {
                                    failure =
                                        Some(FsError::new("archive_error", error.to_string()));
                                    return Ok(false);
                                }
                            }
                        }
                        Ok(true)
                    }
                    Err(error) => {
                        failure = Some(error);
                        Ok(false)
                    }
                }
            })
            .map_err(|e| archive_error(e.to_string()))?;
        if let Some(error) = failure {
            return Err(error);
        }
    } else {
        return Err(archive_error("Only ZIP and 7z are supported".into()));
    }
    if members.iter().any(|member| !found.contains(*member)) {
        return Err(archive_error(
            "Selected archive member no longer exists".into(),
        ));
    }
    // Adding files changes a folder's date, so folders come last, inner first.
    for (folder, attributes) in folders.iter().rev() {
        attributes.apply(folder);
    }
    Ok(Extracted {
        paths: found
            .into_iter()
            .map(|name| staging.join(name))
            // Nothing is there for a link.
            .filter(|path| path.exists())
            .collect(),
        skipped_links,
    })
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .eq_ignore_ascii_case(extension)
}

/// Whether a raw member name falls under one of the selected top-level members.
fn selected(name: &str, directory: &str, members: &HashSet<&str>) -> bool {
    let name = name.replace('\\', "/");
    name.strip_prefix(directory).is_some_and(|relative| {
        let first = relative.split('/').next().unwrap_or_default();
        members.contains(first)
    })
}

fn safe_name(name: &str) -> Option<String> {
    let name = name.replace('\\', "/");
    if name.starts_with('/')
        || name.contains(':')
        || name.contains('\0')
        || name.split('/').any(|part| part == ".." || part == ".")
    {
        return None;
    }
    Some(name)
}

fn listing(path: &Path, directory: &str, members: Vec<(String, bool, u64)>) -> Result<Listing> {
    let mut entries = BTreeMap::<String, Entry>::new();
    let mut skipped = 0;
    for (name, is_directory, size) in members {
        let Some(name) = safe_name(&name) else {
            skipped += 1;
            continue;
        };
        let Some(relative) = name.strip_prefix(directory) else {
            continue;
        };
        let Some(first) = relative.split('/').next().filter(|s| !s.is_empty()) else {
            continue;
        };
        let folder = is_directory || relative.contains('/');
        let entry = Entry {
            name: first.to_owned(),
            path: String::new(),
            r#type: if folder { "directory" } else { "file" }.into(),
            extension: if folder {
                String::new()
            } else {
                Path::new(first)
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            },
            size: if folder { 0 } else { size },
            modified: None,
            hidden: first.starts_with('.'),
            directory_target: folder,
        };
        match entries.get(first) {
            Some(previous) if previous.directory_target || !folder => {}
            _ => {
                entries.insert(first.to_owned(), entry);
            }
        }
    }
    Ok(Listing {
        path: filesystem::text(path),
        parent: path.parent().map(filesystem::text),
        entries: entries.into_values().collect(),
        skipped_entries: skipped,
        warnings: vec![],
    })
}

#[tauri::command]
pub async fn list_archive(archive_path: String, directory: String) -> Result<Listing> {
    blocking("archive_error", move || {
        let path = filesystem::absolute(Path::new(&archive_path))?;
        if safe_name(&directory).is_none() || (!directory.is_empty() && !directory.ends_with('/')) {
            return Err(FsError::new("invalid_path", "Invalid archive directory"));
        }
        let error = |e: String| {
            FsError::new(
                "archive_error",
                format!("Cannot browse archive (corrupt, encrypted or unsupported): {e}"),
            )
        };
        let mut members = Vec::new();
        if has_extension(&path, "zip") {
            let file = File::open(&path).map_err(|e| FsError::io(e, &path))?;
            let mut archive = zip::ZipArchive::new(file).map_err(|e| error(e.to_string()))?;
            if archive.len() > MAX_ENTRIES {
                return Err(error("Too many archive entries".into()));
            }
            for i in 0..archive.len() {
                let entry = archive.by_index_raw(i).map_err(|e| error(e.to_string()))?;
                members.push((entry.name().to_owned(), entry.is_dir(), entry.size()));
            }
        } else if has_extension(&path, "7z") {
            let reader = sevenz_rust2::ArchiveReader::open(&path, sevenz_rust2::Password::empty())
                .map_err(|e| error(e.to_string()))?;
            if reader.archive().files.len() > MAX_ENTRIES {
                return Err(error("Too many archive entries".into()));
            }
            for entry in &reader.archive().files {
                if !entry.is_anti_item {
                    members.push((entry.name.clone(), entry.is_directory, entry.size));
                }
            }
        } else {
            return Err(error("Only ZIP and 7z are supported".into()));
        }
        listing(&path, &directory, members)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extraction_leaves_out_links_and_counts_them() {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let zip_path = temp.path().join("links.zip");
        let options = zip::write::SimpleFileOptions::default();
        let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        zip.start_file("docs/real.txt", options).unwrap();
        zip.write_all(b"real").unwrap();
        zip.add_symlink("docs/link", "/etc/passwd", options)
            .unwrap();
        zip.add_symlink("top", "docs", options).unwrap();
        zip.finish().unwrap();
        let sevenz_path = temp.path().join("links.7z");
        let mut sevenz = sevenz_rust2::ArchiveWriter::create(&sevenz_path).unwrap();
        for (name, content, mode) in [
            ("docs/real.txt", "real", 0o100644u32),
            ("docs/link", "/etc/passwd", 0o120777),
            ("top", "docs", 0o120777),
        ] {
            let mut entry = sevenz_rust2::ArchiveEntry::new_file(name);
            entry.has_windows_attributes = true;
            entry.windows_attributes = mode << 16 | 0x8000;
            sevenz
                .push_archive_entry(entry, Some(content.as_bytes()))
                .unwrap();
        }
        sevenz.finish().unwrap();
        for path in [zip_path, sevenz_path] {
            let extract = |members: &[String]| {
                let target = tempfile::tempdir().unwrap();
                let result =
                    extract_selected(&path, "", members, target.path(), || Ok(())).unwrap();
                (target, result)
            };
            let (target, result) = extract(&["docs".into(), "top".into()]);
            assert_eq!(result.skipped_links, 2);
            assert_eq!(result.paths, [target.path().join("docs")]);
            let names: Vec<_> = std::fs::read_dir(target.path().join("docs"))
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            assert_eq!(names, ["real.txt"]);
            let (_target, result) = extract(&["top".into()]);
            assert_eq!(result.skipped_links, 1);
            assert!(result.paths.is_empty());
        }
    }
    #[test]
    fn selectively_extracts_later_members_of_a_solid_sevenz_block() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("solid.7z");
        let mut writer = sevenz_rust2::ArchiveWriter::create(&path).unwrap();
        writer
            .push_archive_entries(
                vec![
                    sevenz_rust2::ArchiveEntry::new_file("skip.txt"),
                    sevenz_rust2::ArchiveEntry::new_file("gulpfile.js"),
                ],
                vec![
                    sevenz_rust2::SourceReader::new(std::io::Cursor::new(
                        b"unselected bytes".to_vec(),
                    )),
                    sevenz_rust2::SourceReader::new(std::io::Cursor::new(
                        b"selected contents".to_vec(),
                    )),
                ],
            )
            .unwrap();
        writer.finish().unwrap();
        let target = tempfile::tempdir().unwrap();
        extract_selected(&path, "", &["gulpfile.js".into()], target.path(), || Ok(())).unwrap();
        assert_eq!(
            std::fs::read(target.path().join("gulpfile.js")).unwrap(),
            b"selected contents"
        );
        assert!(!target.path().join("skip.txt").exists());
        let before = std::fs::read(&path).unwrap();
        assert!(
            delete_selected(&path, "", &["skip.txt".into()], || Err(FsError::new(
                "cancelled",
                "Cancelled"
            )))
            .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        delete_selected(&path, "", &["skip.txt".into()], || Ok(())).unwrap();
        let mut reader =
            sevenz_rust2::ArchiveReader::open(&path, sevenz_rust2::Password::empty()).unwrap();
        assert_eq!(reader.archive().files.len(), 1);
        assert_eq!(
            reader.read_file("gulpfile.js").unwrap(),
            b"selected contents"
        );
    }
    #[test]
    fn deleting_from_a_zip_keeps_links_folders_and_file_modes() {
        use std::io::{Read, Write};
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("links.zip");
        let mut writer = zip::ZipWriter::new(File::create(&path).unwrap());
        let time = zip::DateTime::from_date_and_time(2024, 5, 6, 7, 8, 10).unwrap();
        let options = |mode| {
            zip::write::SimpleFileOptions::default()
                .unix_permissions(mode)
                .last_modified_time(time)
        };
        writer.start_file("remove.txt", options(0o644)).unwrap();
        writer.add_directory("lib/", options(0o750)).unwrap();
        writer.start_file("lib/run.sh", options(0o755)).unwrap();
        writer.write_all(b"#!/bin/sh").unwrap();
        writer
            .add_symlink("lib/libż.so", "../żródło.so.1", options(0o777))
            .unwrap();
        writer.finish().unwrap();
        let entries = || {
            let mut archive = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
            (0..archive.len())
                .map(|i| {
                    let mut entry = archive.by_index(i).unwrap();
                    let mut content = String::new();
                    entry.read_to_string(&mut content).unwrap();
                    let time = entry.last_modified().unwrap();
                    (
                        entry.name().to_owned(),
                        entry.unix_mode(),
                        time.to_string(),
                        content,
                    )
                })
                .collect::<Vec<_>>()
        };
        let before = entries();
        assert_eq!(before[3].1, Some(0o120777));
        delete_selected(&path, "", &["remove.txt".into()], || Ok(())).unwrap();
        assert_eq!(entries(), before[1..]);
    }
    #[test]
    fn unsafe_members_block_only_selections_that_contain_them() {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("mixed.zip");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        for name in [
            "good.txt",
            "../evil.txt",
            "docs/../escape.txt",
            "docs/ok.txt",
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"data").unwrap();
        }
        zip.finish().unwrap();
        let target = tempfile::tempdir().unwrap();
        extract_selected(&path, "", &["good.txt".into()], target.path(), || Ok(())).unwrap();
        assert_eq!(
            std::fs::read(target.path().join("good.txt")).unwrap(),
            b"data"
        );
        let blocked = tempfile::tempdir().unwrap();
        assert_eq!(
            extract_selected(&path, "", &["docs".into()], blocked.path(), || Ok(()))
                .unwrap_err()
                .message,
            "Unsafe archive member path"
        );
        assert!(!temp.path().join("evil.txt").exists());
        assert!(!blocked.path().join("escape.txt").exists());

        let before = std::fs::read(&path).unwrap();
        assert_eq!(
            delete_selected(&path, "", &["docs".into()], || Ok(()))
                .unwrap_err()
                .message,
            "Unsafe archive member path"
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        delete_selected(&path, "", &["good.txt".into()], || Ok(())).unwrap();
        let mut names: Vec<String> = zip::ZipArchive::new(File::open(&path).unwrap())
            .unwrap()
            .file_names()
            .map(str::to_owned)
            .collect();
        names.sort();
        assert_eq!(names, ["../evil.txt", "docs/../escape.txt", "docs/ok.txt"]);
    }

    #[test]
    fn extracts_only_selected_files_and_rejects_unsafe_paths() {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("selected.zip");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        for name in ["docs/a.txt", "docs/b.txt", "other.txt"] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"hello").unwrap();
        }
        zip.finish().unwrap();
        let target = tempfile::tempdir().unwrap();
        extract_selected(&path, "docs/", &["a.txt".into()], target.path(), || Ok(())).unwrap();
        assert_eq!(
            std::fs::read(target.path().join("a.txt")).unwrap(),
            b"hello"
        );
        assert!(!target.path().join("b.txt").exists());
        assert!(!target.path().join("other.txt").exists());
        assert!(
            extract_selected(&path, "", &["../escape".into()], target.path(), || Ok(())).is_err()
        );
        assert!(
            extract_selected(&path, "", &["docs".into()], target.path(), || Err(
                FsError::new("cancelled", "Cancelled")
            ))
            .is_err()
        );
    }
    #[test]
    fn browses_real_zip_and_sevenz_archives() {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        std::fs::create_dir_all(source.join("nested")).unwrap();
        std::fs::write(source.join("nested/file.txt"), b"hello").unwrap();
        let zip_path = temp.path().join("sample.zip");
        let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        zip.start_file("nested/file.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"hello").unwrap();
        zip.finish().unwrap();
        let sevenz_path = temp.path().join("sample.7z");
        sevenz_rust2::compress_to_path(&source, &sevenz_path).unwrap();
        for path in [zip_path, sevenz_path] {
            let result = tauri::async_runtime::block_on(list_archive(
                filesystem::text(&path),
                String::new(),
            ))
            .unwrap();
            assert!(result.entries.iter().any(|entry| entry.directory_target));
            let target = tempfile::tempdir().unwrap();
            let members: Vec<String> = result
                .entries
                .iter()
                .map(|entry| entry.name.clone())
                .collect();
            let sources = extract_selected(&path, "", &members, target.path(), || Ok(()))
                .unwrap()
                .paths;
            assert!(!sources.is_empty());
            assert!(sources.iter().all(|path| path.exists()));
            delete_selected(&path, "", &members, || Ok(())).unwrap();
            let after = tauri::async_runtime::block_on(list_archive(
                filesystem::text(&path),
                String::new(),
            ))
            .unwrap();
            assert!(after.entries.is_empty());
        }
    }
    #[test]
    fn synthesizes_directories_and_rejects_unsafe_members() {
        let result = listing(
            Path::new("test.zip"),
            "",
            vec![
                ("folder/file.txt".into(), false, 42),
                ("../bad".into(), false, 1),
            ],
        )
        .unwrap();
        assert_eq!(result.entries.len(), 1);
        assert_eq!(result.entries[0].name, "folder");
        assert!(result.entries[0].directory_target);
        assert_eq!(result.skipped_entries, 1);
        let nested = listing(
            Path::new("test.zip"),
            "folder/",
            vec![("folder/file.txt".into(), false, 42)],
        )
        .unwrap();
        assert_eq!(nested.entries[0].size, 42);
    }
}
