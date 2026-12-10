//! Dragging local files out of the panels into other applications.
use crate::{
    error::{blocking, FsError, Result},
    system_actions::local_item,
};
use std::path::{Path, PathBuf};

const DRAG_IMAGE: &[u8] = include_bytes!("../icons/32x32.png");

fn drag_error(error: impl std::fmt::Display) -> FsError {
    FsError::new("drag_error", error.to_string())
}

/// Starts a native copy drag of the given local files and folders. It must be
/// called while the mouse button is still held down.
#[tauri::command]
pub async fn start_file_drag(window: tauri::WebviewWindow, paths: Vec<String>) -> Result<()> {
    let paths = blocking("drag_error", move || {
        paths
            .iter()
            .map(|path| local_item(Path::new(path)))
            .collect::<Result<Vec<_>>>()
    })
    .await?;
    if paths.is_empty() {
        return Ok(());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let owner = window.clone();
    window
        .run_on_main_thread(move || {
            let _ = tx.send(start(&owner, paths));
        })
        .map_err(drag_error)?;
    // On Windows this returns after the drop; elsewhere once the drag has begun.
    blocking("drag_error", move || rx.recv().map_err(drag_error)?).await
}

#[cfg(target_os = "linux")]
fn start(window: &tauri::WebviewWindow, paths: Vec<PathBuf>) -> Result<()> {
    use gtk::{gdk, gdk_pixbuf, prelude::*};
    let window = window.gtk_window().map_err(drag_error)?;
    let uris = file_uris(&paths)?;
    let targets = gtk::TargetList::new(&[]);
    targets.add_uri_targets(0);
    let data = window.connect_drag_data_get(move |_, _, selection, _, _| {
        let uris: Vec<&str> = uris.iter().map(String::as_str).collect();
        selection.set_uris(&uris);
    });
    // Disconnect both handlers when this drag ends, whatever its outcome.
    let handlers = std::rc::Rc::new(std::cell::RefCell::new(vec![data]));
    let disconnect = {
        let handlers = handlers.clone();
        move |window: &gtk::ApplicationWindow| {
            for id in handlers.borrow_mut().drain(..) {
                window.disconnect(id);
            }
        }
    };
    let end = window.connect_drag_end({
        let disconnect = disconnect.clone();
        move |window, _| disconnect(window)
    });
    handlers.borrow_mut().push(end);
    let Some(context) = window.drag_begin_with_coordinates(
        &targets,
        gdk::DragAction::COPY,
        gdk::ffi::GDK_BUTTON1_MASK as i32,
        None,
        -1,
        -1,
    ) else {
        disconnect(&window);
        return Err(FsError::new("drag_error", "Could not start dragging"));
    };
    let loader = gdk_pixbuf::PixbufLoader::new();
    if loader
        .write(DRAG_IMAGE)
        .and_then(|_| loader.close())
        .is_ok()
    {
        if let Some(icon) = loader.pixbuf() {
            context.drag_set_icon_pixbuf(&icon, 0, 0);
        }
    }
    Ok(())
}

#[cfg(any(target_os = "linux", test))]
fn file_uris(paths: &[PathBuf]) -> Result<Vec<String>> {
    paths
        .iter()
        .map(|path| {
            url::Url::from_file_path(path)
                .map(String::from)
                .map_err(|_| FsError::new("invalid_path", "Only local paths can be dragged"))
        })
        .collect()
}

#[cfg(any(windows, target_os = "macos"))]
fn start(window: &tauri::WebviewWindow, paths: Vec<PathBuf>) -> Result<()> {
    drag::start_drag(
        window,
        drag::DragItem::Files(paths),
        drag::Image::Raw(DRAG_IMAGE.to_vec()),
        |_, _| {},
        drag::Options::default(),
    )
    .map_err(drag_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uris_are_percent_encoded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a space # % 日本.txt");
        let uri = &file_uris(std::slice::from_ref(&path)).unwrap()[0];
        assert!(uri.starts_with("file:///"));
        assert!(!uri.contains(' ') && !uri.contains('#'));
        assert_eq!(url::Url::parse(uri).unwrap().to_file_path().unwrap(), path);
    }
}
