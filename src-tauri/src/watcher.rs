use notify::{event::ModifyKind, Config, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

// Below the frontend's 180 ms debounce, so a continuous burst still refreshes
// on its 1 s max delay (src/utils/directoryRefresh.ts) instead of every tick.
const COALESCE: Duration = Duration::from_millis(100);

/// Runs `emit` once, `COALESCE` after the first of a burst of calls; a call
/// arriving after the flag is cleared schedules a new one, so the last change
/// is always followed by an emit.
fn coalesce(pending: &Arc<AtomicBool>, emit: impl FnOnce() + Send + 'static) {
    if pending.swap(true, Ordering::SeqCst) {
        return;
    }
    let pending = pending.clone();
    std::thread::spawn(move || {
        std::thread::sleep(COALESCE);
        pending.store(false, Ordering::SeqCst);
        emit();
    });
}
use tauri::{AppHandle, Emitter};

/// How often to look for a folder that was deleted while a panel shows it.
const RETURN_INTERVAL: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 1000 });

type Emit = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
pub struct DirectoryWatchers {
    /// `None` while the folder does not exist; `wait_for_return` looks for it.
    watchers: Mutex<HashMap<PathBuf, Option<RecommendedWatcher>>>,
    latest: AtomicU64,
}

// Async so a stalled network mount blocks a worker thread, not the UI thread.
#[tauri::command]
pub async fn watch_directories(
    app: AppHandle,
    state: tauri::State<'_, Arc<DirectoryWatchers>>,
    paths: Vec<String>,
) -> std::result::Result<(), String> {
    let state = state.inner().clone();
    let emit: Emit = Arc::new(move |path| {
        let _ = app.emit("filesystem-changed", path);
    });
    tauri::async_runtime::spawn_blocking(move || watch(&state, &emit, paths))
        .await
        .map_err(|error| error.to_string())?
}

fn watch(
    state: &Arc<DirectoryWatchers>,
    emit: &Emit,
    paths: Vec<String>,
) -> std::result::Result<(), String> {
    let request = state.latest.fetch_add(1, Ordering::SeqCst) + 1;
    // Each path with whether it exists.
    let mut requested = HashMap::new();
    for path in paths {
        match fs::canonicalize(&path) {
            Ok(path) if path.is_dir() => {
                requested.insert(path, true);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                requested.insert(PathBuf::from(path), false);
            }
            _ => {}
        }
    }

    let mut watchers = state
        .watchers
        .lock()
        .map_err(|_| "Directory watcher state is unavailable".to_string())?;
    // Calls now run in parallel: an older request must not replace a newer one.
    if state.latest.load(Ordering::SeqCst) != request {
        return Ok(());
    }
    watchers.retain(|path, _| requested.contains_key(path));

    let mut first_error = None;
    for (path, exists) in requested {
        if watchers.contains_key(&path) {
            continue;
        }
        if !exists {
            watchers.insert(path.clone(), None);
            let (state, emit) = (state.clone(), emit.clone());
            std::thread::spawn(move || wait_for_return(&state, &emit, &path));
            continue;
        }
        // One failing panel (e.g. inotify limit) must not leave the other unwatched.
        match start(state, emit, &path) {
            Ok(watcher) => {
                watchers.insert(path, Some(watcher));
            }
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    first_error.map_or(Ok(()), Err)
}

fn start(
    state: &Arc<DirectoryWatchers>,
    emit: &Emit,
    path: &Path,
) -> std::result::Result<RecommendedWatcher, String> {
    // Weak: the state owns the watcher, which owns this handler.
    let (state, emit, folder) = (Arc::downgrade(state), emit.clone(), path.to_owned());
    let pending = Arc::new(AtomicBool::new(false));
    let gone = Arc::new(AtomicBool::new(false));
    RecommendedWatcher::new(
        move |event: notify::Result<notify::Event>| match event {
            Ok(event) if !matches!(event.kind, EventKind::Access(_)) => {
                // From the parent folder only news about this one counts. An
                // event without a path means that some were lost.
                let ours = |path: &PathBuf| path.starts_with(&folder);
                if !event.paths.is_empty() && !event.paths.iter().any(ours) {
                    return;
                }
                // The folder itself was deleted or renamed. Its watch ended or
                // follows it, even if a new folder already has its name.
                if matches!(
                    event.kind,
                    EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
                ) && event.paths.contains(&folder)
                {
                    gone.store(true, Ordering::SeqCst);
                }
                let (state, emit, folder, gone) =
                    (state.clone(), emit.clone(), folder.clone(), gone.clone());
                coalesce(&pending, move || {
                    emit(&folder.to_string_lossy());
                    if !gone.load(Ordering::SeqCst) && folder.is_dir() {
                        return;
                    }
                    let Some(state) = state.upgrade() else {
                        return;
                    };
                    let old = state
                        .watchers
                        .lock()
                        .ok()
                        .and_then(|mut watchers| watchers.get_mut(&folder)?.take());
                    if old.is_some() {
                        drop(old);
                        wait_for_return(&state, &emit, &folder);
                    }
                });
            }
            Err(error) => eprintln!("Filesystem watcher error: {error}"),
            _ => {}
        },
        Config::default(),
    )
    .map_err(|error| format!("Could not create filesystem watcher: {error}"))
    .and_then(|mut watcher| {
        watcher
            .watch(path, RecursiveMode::NonRecursive)
            .map_err(|error| format!("Could not watch {}: {error}", path.display()))?;
        // Windows tells only the parent that a folder was deleted or renamed.
        // Without access to the parent the folder's own changes still count.
        if let Some(parent) = path.parent().filter(|_| cfg!(windows)) {
            let _ = watcher.watch(parent, RecursiveMode::NonRecursive);
        }
        Ok(watcher)
    })
}

/// Watches the folder again once it exists, unless no panel shows it any more.
fn wait_for_return(state: &Arc<DirectoryWatchers>, emit: &Emit, path: &Path) {
    let waiting = || {
        state
            .watchers
            .lock()
            .is_ok_and(|watchers| matches!(watchers.get(path), Some(None)))
    };
    while waiting() {
        // Unlocked, because a stalled network mount can block here.
        if path.is_dir() {
            if let Ok(watcher) = start(state, emit, path) {
                if let Ok(mut watchers) = state.watchers.lock() {
                    if let Some(slot @ None) = watchers.get_mut(path) {
                        *slot = Some(watcher);
                    }
                }
                emit(&path.to_string_lossy());
                return;
            }
        }
        std::thread::sleep(RETURN_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesces_a_burst_into_one_trailing_emit() {
        let pending = Arc::new(AtomicBool::new(false));
        let emits = Arc::new(AtomicU64::new(0));
        let count = || {
            let emits = emits.clone();
            move || {
                emits.fetch_add(1, Ordering::SeqCst);
            }
        };
        for _ in 0..1000 {
            coalesce(&pending, count());
        }
        std::thread::sleep(COALESCE * 3);
        assert_eq!(emits.load(Ordering::SeqCst), 1);
        // A later change gets its own emit.
        coalesce(&pending, count());
        std::thread::sleep(COALESCE * 3);
        assert_eq!(emits.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn keeps_watching_a_folder_that_is_deleted_or_renamed_and_made_again() {
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let folder = root.join("build");
        fs::create_dir(&folder).unwrap();
        let state = Arc::new(DirectoryWatchers::default());
        let (sender, receiver) = std::sync::mpsc::channel();
        let sender = Mutex::new(sender);
        let emit: Emit = Arc::new(move |path| {
            let _ = sender.lock().unwrap().send(path.to_owned());
        });
        let request = |paths: &[&PathBuf]| {
            let paths = paths.iter().map(|p| p.to_string_lossy().into()).collect();
            watch(&state, &emit, paths).unwrap();
        };
        let quiet = || while receiver.recv_timeout(COALESCE * 4).is_ok() {};
        let notices_a_change = |name: &str| {
            std::thread::sleep(RETURN_INTERVAL + COALESCE * 3);
            quiet();
            fs::write(folder.join(name), "x").unwrap();
            let changed = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(changed, folder.to_string_lossy());
        };
        request(&[&folder]);
        notices_a_change("first");

        // Gone and back before anything reacts.
        fs::remove_dir_all(&folder).unwrap();
        fs::create_dir(&folder).unwrap();
        notices_a_change("second");

        fs::rename(&folder, root.join("old")).unwrap();
        fs::create_dir(&folder).unwrap();
        notices_a_change("third");

        // Gone for longer, while the other panel goes elsewhere.
        fs::remove_dir_all(&folder).unwrap();
        std::thread::sleep(COALESCE * 3);
        request(&[&folder, &root]);
        fs::create_dir(&folder).unwrap();
        request(&[&folder]);
        notices_a_change("fourth");

        // No panel shows it: nobody waits for it.
        fs::remove_dir_all(&folder).unwrap();
        std::thread::sleep(COALESCE * 3);
        request(&[]);
        quiet();
        fs::create_dir(&folder).unwrap();
        assert!(receiver.recv_timeout(RETURN_INTERVAL * 2).is_err());
        assert!(state.watchers.lock().unwrap().is_empty());
    }
}
