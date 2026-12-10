//! Streams local video files to the viewer's `<video>` element through the
//! `media:` protocol. Only files opened with `open_media` can be read, each
//! under a random token, and every request returns at most one chunk so that
//! large files are never read into memory.
use crate::{
    error::{blocking, FsError, Result},
    system_actions::local_item,
};
use std::{
    collections::VecDeque,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::http::{header, Response, StatusCode};

/// The largest response body; players ask again for the rest.
const CHUNK: u64 = 4 * 1024 * 1024;
/// Previews opened recently enough to still be playing.
const OPEN_LIMIT: usize = 16;

#[derive(Default)]
pub struct MediaFiles(Mutex<VecDeque<(String, PathBuf)>>);

impl MediaFiles {
    fn open(&self, path: PathBuf) -> String {
        let token = uuid::Uuid::new_v4().simple().to_string();
        let mut files = self.0.lock().unwrap();
        if files.len() == OPEN_LIMIT {
            files.pop_front();
        }
        files.push_back((token.clone(), path));
        token
    }

    fn path(&self, token: &str) -> Option<PathBuf> {
        let files = self.0.lock().unwrap();
        files
            .iter()
            .find(|(open, _)| open == token)
            .map(|(_, path)| path.clone())
    }
}

/// Allows the viewer to stream one local file and returns its token.
#[tauri::command]
pub async fn open_media(path: String, state: tauri::State<'_, MediaFiles>) -> Result<String> {
    let path = blocking("io_error", move || {
        let path = local_item(Path::new(&path))?;
        if !std::fs::metadata(&path)
            .map_err(|e| FsError::io(e, &path))?
            .is_file()
        {
            return Err(FsError::new("invalid_path", "Only files can be played"));
        }
        Ok(path)
    })
    .await?;
    Ok(state.open(path))
}

/// Answers one `media:` request: `/<token>` with an optional byte range.
pub fn respond(files: &MediaFiles, uri_path: &str, range: Option<&str>) -> Response<Vec<u8>> {
    let status = |status: StatusCode| Response::builder().status(status).body(Vec::new()).unwrap();
    let Some(path) = files.path(uri_path.trim_start_matches('/')) else {
        return status(StatusCode::NOT_FOUND);
    };
    let Ok(mut file) = std::fs::File::open(&path) else {
        return status(StatusCode::NOT_FOUND);
    };
    let Ok(size) = file.metadata().map(|metadata| metadata.len()) else {
        return status(StatusCode::INTERNAL_SERVER_ERROR);
    };
    let Some((start, end)) = byte_range(range, size) else {
        return Response::builder()
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(header::CONTENT_RANGE, format!("bytes */{size}"))
            .body(Vec::new())
            .unwrap();
    };
    let mut body = Vec::with_capacity((end + 1 - start) as usize);
    if file.seek(SeekFrom::Start(start)).is_err()
        || file.take(end + 1 - start).read_to_end(&mut body).is_err()
    {
        return status(StatusCode::INTERNAL_SERVER_ERROR);
    }
    // The file may have shrunk since its size was read.
    if body.is_empty() {
        return status(StatusCode::RANGE_NOT_SATISFIABLE);
    }
    let end = start + body.len() as u64 - 1;
    Response::builder()
        .status(StatusCode::PARTIAL_CONTENT)
        .header(header::CONTENT_TYPE, content_type(&path))
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"))
        .header(header::CONTENT_LENGTH, body.len())
        .header(header::CACHE_CONTROL, "no-store")
        .body(body)
        .unwrap()
}

/// The inclusive byte range to send, at most one chunk; a request without a
/// range gets the first chunk. None when the range cannot be satisfied.
fn byte_range(range: Option<&str>, size: u64) -> Option<(u64, u64)> {
    if size == 0 {
        return None;
    }
    let (start, end) = match range.and_then(|range| range.trim().strip_prefix("bytes=")) {
        None => (0, size - 1),
        // Only the first range of a multi-range request is sent.
        Some(spec) => match spec.split(',').next()?.trim().split_once('-')? {
            ("", suffix) => (
                size.saturating_sub(suffix.parse::<u64>().ok()?.max(1)),
                size - 1,
            ),
            (start, "") => (start.parse().ok()?, size - 1),
            (start, end) => (start.parse().ok()?, end.parse::<u64>().ok()?.min(size - 1)),
        },
    };
    (start <= end).then_some((start, end.min(start + CHUNK - 1)))
}

fn content_type(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "ogv" => "video/ogg",
        "avi" => "video/x-msvideo",
        "mpg" | "mpeg" => "video/mpeg",
        "3gp" => "video/3gpp",
        "wmv" => "video/x-ms-wmv",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_limited_to_the_file_and_one_chunk() {
        let size = 10 * CHUNK;
        assert_eq!(byte_range(None, size), Some((0, CHUNK - 1)));
        assert_eq!(byte_range(Some("bytes=0-"), 100), Some((0, 99)));
        assert_eq!(byte_range(Some("bytes=10-19"), 100), Some((10, 19)));
        assert_eq!(byte_range(Some("bytes=90-500"), 100), Some((90, 99)));
        assert_eq!(byte_range(Some("bytes=-10"), 100), Some((90, 99)));
        assert_eq!(byte_range(Some("bytes=5-9, 20-30"), 100), Some((5, 9)));
        assert_eq!(
            byte_range(Some("bytes=100-"), size),
            Some((100, 99 + CHUNK))
        );
        // Unknown units are ignored, as HTTP allows.
        assert_eq!(byte_range(Some("items=5-"), 100), Some((0, 99)));
        for bad in ["bytes=100-", "bytes=50-10", "bytes=x-"] {
            assert_eq!(byte_range(Some(bad), 100), None, "{bad}");
        }
        assert_eq!(byte_range(None, 0), None);
    }

    #[test]
    fn serves_only_opened_files_in_ranges() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.MP4");
        std::fs::write(&path, b"0123456789").unwrap();
        let files = MediaFiles::default();
        assert_eq!(
            respond(&files, "/unknown", None).status(),
            StatusCode::NOT_FOUND
        );
        let token = files.open(path);
        let response = respond(&files, &format!("/{token}"), Some("bytes=2-5"));
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.body(), b"2345");
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 2-5/10");
        assert_eq!(response.headers()[header::CONTENT_TYPE], "video/mp4");
        assert_eq!(
            respond(&files, &format!("/{token}"), Some("bytes=10-")).status(),
            StatusCode::RANGE_NOT_SATISFIABLE
        );
    }

    #[test]
    fn forgets_the_oldest_files() {
        let files = MediaFiles::default();
        let first = files.open("/first".into());
        for _ in 0..OPEN_LIMIT {
            files.open("/other".into());
        }
        assert_eq!(files.path(&first), None);
    }
}
