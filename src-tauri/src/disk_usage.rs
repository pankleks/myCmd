use crate::{
    cancellation::Registry,
    error::{blocking, FsError, Result},
    filesystem,
};
use serde::Serialize;
use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, State};

const MAX_ITEMS: usize = 100;

#[derive(Serialize)]
pub struct DiskSpace {
    total: u64,
    used: u64,
    /// What this user can still write; less than `total - used` where the
    /// system keeps a reserve.
    available: u64,
}

#[derive(Serialize)]
pub struct Item {
    path: String,
    parent: String,
    size: u64,
}

#[derive(Serialize)]
pub struct Analysis {
    folders: Vec<Item>,
    files: Vec<Item>,
    size: u64,
    skipped: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    request_id: String,
    files: u64,
    size: u64,
}

#[cfg(unix)]
#[allow(clippy::unnecessary_cast)] // Not u64 on every system.
fn space(path: &Path) -> io::Result<DiskSpace> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let stat = unsafe { stat.assume_init() };
    // shortcut: macOS counts blocks in 32 bits here (16 TB with 4 KB blocks),
    // use statfs there when larger disks matter.
    let bytes = |blocks: libc::fsblkcnt_t| blocks as u64 * stat.f_frsize as u64;
    Ok(DiskSpace {
        total: bytes(stat.f_blocks),
        used: bytes(stat.f_blocks.saturating_sub(stat.f_bfree)),
        available: bytes(stat.f_bavail),
    })
}

#[cfg(windows)]
fn space(path: &Path) -> io::Result<DiskSpace> {
    let (mut available, mut total, mut free) = (0, 0, 0);
    unsafe {
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            &windows::core::HSTRING::from(path),
            Some(&mut available),
            Some(&mut total),
            Some(&mut free),
        )?;
    }
    Ok(DiskSpace {
        total,
        used: total.saturating_sub(free),
        available,
    })
}

/// Tells which folders are stored on the analyzed disk, and which are other
/// disks or a second view of the same files.
#[cfg(unix)]
struct Disk {
    devices: std::collections::HashSet<u64>,
    /// Mount points and what is mounted there; known on Linux only.
    mounts: std::collections::HashMap<PathBuf, String>,
    source: Option<String>,
    links: std::collections::HashSet<(u64, u64)>,
}

#[cfg(unix)]
impl Disk {
    fn new(root: &Path) -> io::Result<Self> {
        use std::os::unix::fs::MetadataExt;
        #[cfg(target_os = "linux")]
        let mounts = filesystem::mount_sources();
        #[cfg(not(target_os = "linux"))]
        let mounts = std::collections::HashMap::<PathBuf, String>::new();
        #[allow(unused_mut)]
        let mut devices = std::collections::HashSet::from([fs::symlink_metadata(root)?.dev()]);
        // The macOS system disk is two volumes shown as one: /Users is on the other.
        #[cfg(target_os = "macos")]
        if root == Path::new("/") {
            if let Ok(data) = fs::symlink_metadata("/System/Volumes/Data") {
                devices.insert(data.dev());
            }
        }
        Ok(Self {
            devices,
            source: root.ancestors().find_map(|p| mounts.get(p)).cloned(),
            mounts,
            links: Default::default(),
        })
    }

    fn enters(&mut self, path: &Path) -> io::Result<bool> {
        use std::os::unix::fs::MetadataExt;
        #[cfg(target_os = "macos")]
        if path == Path::new("/System/Volumes") {
            return Ok(false);
        }
        let mounted = self.mounts.get(path);
        // Before any stat, which would hang on an unreachable server.
        if mounted.is_some() && mounted != self.source.as_ref() {
            return Ok(false);
        }
        let device = fs::symlink_metadata(path)?.dev();
        Ok(if mounted.is_some() {
            // A btrfs subvolume such as /home is a new device; a bind mount is not.
            self.devices.insert(device)
        } else {
            self.devices.contains(&device)
        })
    }

    /// Bytes taken on the disk, so sparse files do not look huge. A file with
    /// several hard links counts once.
    fn file_size(&mut self, metadata: &fs::Metadata) -> u64 {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() > 1 && !self.links.insert((metadata.dev(), metadata.ino())) {
            return 0;
        }
        metadata.blocks() * 512
    }
}

#[cfg(windows)]
struct Disk;

#[cfg(windows)]
impl Disk {
    fn new(_: &Path) -> io::Result<Self> {
        Ok(Self)
    }

    /// Junctions and mounted volumes are links for Rust, so they never get here.
    fn enters(&mut self, _: &Path) -> io::Result<bool> {
        Ok(true)
    }

    fn file_size(&mut self, metadata: &fs::Metadata) -> u64 {
        use std::os::windows::fs::MetadataExt;
        // OFFLINE | RECALL_ON_DATA_ACCESS: the content is only in the cloud.
        if metadata.file_attributes() & 0x0040_1000 != 0 {
            0
        } else {
            metadata.len()
        }
    }
}

struct Folder {
    path: PathBuf,
    size: u64,
    largest_child: u64,
    pending: Vec<PathBuf>,
}

type Largest = BinaryHeap<Reverse<(u64, PathBuf)>>;

fn keep(largest: &mut Largest, size: u64, path: PathBuf) {
    if size == 0 {
        return;
    }
    largest.push(Reverse((size, path)));
    if largest.len() > MAX_ITEMS {
        largest.pop();
    }
}

fn items(largest: Largest) -> Vec<Item> {
    largest
        .into_sorted_vec()
        .into_iter()
        .map(|Reverse((size, path))| Item {
            parent: path.parent().map(filesystem::text).unwrap_or_default(),
            path: filesystem::text(&path),
            size,
        })
        .collect()
}

// shortcut: one thread, use a pool when a full disk takes too long to analyze.
fn analyze(
    root: &Path,
    check: impl Fn() -> Result<()>,
    mut progress: impl FnMut(u64, u64),
) -> Result<Analysis> {
    let root = filesystem::absolute(root)?;
    let mut disk = Disk::new(&root).map_err(|e| FsError::io(e, &root))?;
    let (mut folders, mut files) = (Largest::new(), Largest::new());
    let (mut count, mut size, mut skipped) = (0, 0, 0);
    let mut reported = Instant::now();
    // The open folders, from the root down to the current one.
    let mut stack: Vec<Folder> = Vec::new();
    let mut next = Some(root);
    loop {
        check()?;
        if let Some(path) = next.take() {
            let mut folder = Folder {
                path,
                size: 0,
                largest_child: 0,
                pending: Vec::new(),
            };
            let entries = match fs::read_dir(&folder.path) {
                Ok(entries) => Some(entries),
                Err(e) if stack.is_empty() => return Err(FsError::io(e, &folder.path)),
                Err(_) => {
                    skipped += 1;
                    None
                }
            };
            for entry in entries.into_iter().flatten() {
                check()?;
                let add = || -> io::Result<()> {
                    let entry = entry?;
                    let kind = entry.file_type()?;
                    if kind.is_dir() {
                        let path = entry.path();
                        if disk.enters(&path)? {
                            folder.pending.push(path);
                        }
                    } else if kind.is_file() {
                        let bytes = disk.file_size(&entry.metadata()?);
                        count += 1;
                        size += bytes;
                        folder.size += bytes;
                        keep(&mut files, bytes, entry.path());
                    }
                    Ok(())
                };
                if add().is_err() {
                    skipped += 1;
                }
                if reported.elapsed() >= Duration::from_millis(200) {
                    progress(count, size);
                    reported = Instant::now();
                }
            }
            stack.push(folder);
        }
        next = stack.last_mut().and_then(|folder| folder.pending.pop());
        if next.is_some() {
            continue;
        }
        let Some(done) = stack.pop() else {
            break;
        };
        if let Some(parent) = stack.last_mut() {
            parent.size += done.size;
            parent.largest_child = parent.largest_child.max(done.size);
            // /home, /home/me and /home/me/videos of nearly the same size would
            // fill the list: keep only the last one.
            if done.largest_child < done.size / 10 * 9 {
                keep(&mut folders, done.size, done.path);
            }
        }
    }
    Ok(Analysis {
        folders: items(folders),
        files: items(files),
        size,
        skipped,
    })
}

#[tauri::command]
pub async fn disk_space(path: String) -> Result<DiskSpace> {
    blocking("io_error", move || {
        let path = Path::new(&path);
        space(path).map_err(|e| FsError::io(e, path))
    })
    .await
}

/// Cancelled with `cancel_directory_sizing`.
#[tauri::command]
pub async fn analyze_disk(
    app: AppHandle,
    sizing: State<'_, Registry>,
    path: String,
    request_id: String,
) -> Result<Analysis> {
    let request = sizing.register(request_id.clone())?;
    blocking("io_error", move || {
        analyze(
            Path::new(&path),
            || request.check(),
            |files, size| {
                let _ = app.emit(
                    "disk-analysis-progress",
                    Progress {
                        request_id: request_id.clone(),
                        files,
                        size,
                    },
                );
            },
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(items: &[Item]) -> Vec<&str> {
        items
            .iter()
            .map(|item| item.path.rsplit(['/', '\\']).next().unwrap())
            .collect()
    }

    #[test]
    fn reports_the_space_of_a_disk() {
        let temp = tempfile::tempdir().unwrap();
        let disk = space(temp.path()).unwrap();
        assert!(disk.total > 0);
        assert!(disk.used <= disk.total && disk.available <= disk.total);
        assert!(space(&temp.path().join("missing")).is_err());
    }

    #[test]
    fn lists_the_largest_folders_and_files_first() {
        let temp = tempfile::tempdir().unwrap();
        let write = |path: &str, kilobytes: usize| {
            let path = temp.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![1; kilobytes * 1024]).unwrap();
        };
        write("chain/inner/a.bin", 512);
        write("chain/inner/b.bin", 256);
        write("mixed/one/c.bin", 128);
        write("mixed/two/d.bin", 64);
        write("empty/zero", 0);
        let result = analyze(temp.path(), || Ok(()), |_, _| {}).unwrap();
        assert_eq!(names(&result.files), ["a.bin", "b.bin", "c.bin", "d.bin"]);
        // "chain" holds nothing but "inner", so only "inner" is listed.
        assert_eq!(names(&result.folders), ["inner", "mixed", "one", "two"]);
        assert_eq!(
            Path::new(&result.files[0].path).parent().unwrap(),
            Path::new(&result.files[0].parent)
        );
        assert_eq!(result.skipped, 0);
        assert!(result.size >= 960 * 1024);
    }

    #[test]
    fn keeps_only_the_largest_items() {
        let mut largest = Largest::new();
        for size in 0..=MAX_ITEMS as u64 + 5 {
            keep(&mut largest, size, PathBuf::from(format!("/{size}")));
        }
        let items = items(largest);
        assert_eq!(items.len(), MAX_ITEMS);
        assert_eq!(items[0].size, MAX_ITEMS as u64 + 5);
        assert_eq!(items.last().unwrap().size, 6);
    }

    #[test]
    fn stops_when_cancelled_and_fails_for_a_missing_folder() {
        let temp = tempfile::tempdir().unwrap();
        let cancelled = || Err(FsError::new("cancelled", "cancelled"));
        let error = analyze(temp.path(), cancelled, |_, _| {}).err().unwrap();
        assert_eq!(error.code, "cancelled");
        assert!(analyze(&temp.path().join("missing"), || Ok(()), |_, _| {}).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn counts_disk_blocks_once_and_does_not_follow_links() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("file");
        fs::write(&file, vec![1; 256 * 1024]).unwrap();
        fs::hard_link(&file, temp.path().join("hard")).unwrap();
        std::os::unix::fs::symlink(temp.path(), temp.path().join("loop")).unwrap();
        fs::File::create(temp.path().join("sparse"))
            .unwrap()
            .set_len(1 << 30)
            .unwrap();
        let result = analyze(temp.path(), || Ok(()), |_, _| {}).unwrap();
        assert!((256 * 1024..1 << 20).contains(&result.size));
        assert_eq!(result.files[0].size, result.size);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn enters_subvolumes_but_not_other_disks_or_bind_mounts() {
        let temp = tempfile::tempdir().unwrap();
        let mut disk = Disk::new(temp.path()).unwrap();
        for name in ["plain", "other", "bind", "subvolume"] {
            fs::create_dir(temp.path().join(name)).unwrap();
        }
        disk.source = Some("/dev/sda1".into());
        for (name, source) in [
            ("other", "/dev/sdb1"),
            ("bind", "/dev/sda1"),
            ("subvolume", "/dev/sda1"),
        ] {
            disk.mounts.insert(temp.path().join(name), source.into());
        }
        assert!(disk.enters(&temp.path().join("plain")).unwrap());
        assert!(!disk.enters(&temp.path().join("other")).unwrap());
        assert!(!disk.enters(&temp.path().join("bind")).unwrap());
        // Without its device among the known ones it looks like a subvolume.
        disk.devices.clear();
        assert!(!disk.enters(&temp.path().join("plain")).unwrap());
        assert!(disk.enters(&temp.path().join("subvolume")).unwrap());
    }
}
