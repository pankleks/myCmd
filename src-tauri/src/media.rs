//! Streams local video files to the viewer's `<video>` element from a small
//! HTTP server on 127.0.0.1. WebKitGTK hands media URLs to GStreamer, which
//! cannot read an app-defined URI scheme, so a real HTTP URL is needed.
//!
//! Only files opened with `open_media` can be read, each under a random
//! token. Byte ranges are streamed from the file, so seeking works and large
//! files are never read into memory.
use crate::{
    error::{blocking, FsError, Result},
    system_actions::local_item,
};
use std::{
    collections::VecDeque,
    fs::File,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

/// Previews opened recently enough to still be playing.
const OPEN_LIMIT: usize = 16;
/// Request lines and headers longer than this are refused.
const MAX_HEADER_LINE: u64 = 8 * 1024;
const MAX_HEADERS: usize = 100;

type Files = Arc<Mutex<VecDeque<(String, PathBuf)>>>;

#[derive(Default)]
pub struct MediaServer {
    files: Files,
    /// The server's port, once it has started.
    port: Mutex<Option<u16>>,
}

impl MediaServer {
    /// Allows the file to be streamed and returns its URL.
    fn open(&self, path: PathBuf) -> std::io::Result<String> {
        let port = self.start()?;
        let token = uuid::Uuid::new_v4().simple().to_string();
        let mut files = self.files.lock().unwrap();
        if files.len() == OPEN_LIMIT {
            files.pop_front();
        }
        files.push_back((token.clone(), path));
        Ok(format!("http://127.0.0.1:{port}/{token}"))
    }

    fn start(&self) -> std::io::Result<u16> {
        let mut port = self.port.lock().unwrap();
        if let Some(port) = *port {
            return Ok(port);
        }
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let bound = listener.local_addr()?.port();
        let files = self.files.clone();
        std::thread::Builder::new()
            .name("media-server".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let files = files.clone();
                    // Each connection streams one range; the player closes it to seek.
                    let _ = std::thread::Builder::new()
                        .name("media-stream".into())
                        .spawn(move || {
                            let _ = serve(&files, stream);
                        });
                }
            })?;
        *port = Some(bound);
        Ok(bound)
    }
}

/// Allows the viewer to stream one local file and returns its URL.
#[tauri::command]
pub async fn open_media(path: String, state: tauri::State<'_, Arc<MediaServer>>) -> Result<String> {
    let server = state.inner().clone();
    blocking("io_error", move || {
        let path = local_item(Path::new(&path))?;
        if !std::fs::metadata(&path)
            .map_err(|e| FsError::io(e, &path))?
            .is_file()
        {
            return Err(FsError::new("invalid_path", "Only files can be played"));
        }
        server
            .open(path)
            .map_err(|e| FsError::new("io_error", format!("Cannot start video streaming: {e}")))
    })
    .await
}

fn serve(files: &Files, mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    (&mut reader).take(MAX_HEADER_LINE).read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let mut range = None;
    for _ in 0..MAX_HEADERS {
        let mut header = String::new();
        if (&mut reader).take(MAX_HEADER_LINE).read_line(&mut header)? == 0
            || header.trim().is_empty()
        {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.trim().eq_ignore_ascii_case("range") {
                range = Some(value.trim().to_owned());
            }
        }
    }
    let status = |stream: &mut TcpStream, status: &str, extra: &str| {
        write!(
            stream,
            "HTTP/1.1 {status}\r\n{extra}Content-Length: 0\r\nConnection: close\r\n\r\n"
        )
    };
    if method != "GET" && method != "HEAD" {
        return status(
            &mut stream,
            "405 Method Not Allowed",
            "Allow: GET, HEAD\r\n",
        );
    }
    let token = target
        .trim_start_matches('/')
        .split('?')
        .next()
        .unwrap_or("");
    let path = {
        let files = files.lock().unwrap();
        files
            .iter()
            .find(|(open, _)| open == token)
            .map(|(_, path)| path.clone())
    };
    let Some((path, mut file)) =
        path.and_then(|path| File::open(&path).ok().map(|file| (path, file)))
    else {
        return status(&mut stream, "404 Not Found", "");
    };
    let size = file.metadata()?.len();
    let Some((start, end)) = byte_range(range.as_deref(), size) else {
        return status(
            &mut stream,
            "416 Range Not Satisfiable",
            &format!("Content-Range: bytes */{size}\r\n"),
        );
    };
    let length = if size == 0 { 0 } else { end + 1 - start };
    let (status_line, content_range) = if range.is_some() && size > 0 {
        (
            "206 Partial Content",
            format!("Content-Range: bytes {start}-{end}/{size}\r\n"),
        )
    } else {
        ("200 OK", String::new())
    };
    write!(
        stream,
        "HTTP/1.1 {status_line}\r\nContent-Type: {}\r\nAccept-Ranges: bytes\r\n{content_range}Content-Length: {length}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        content_type(&path)
    )?;
    if method == "GET" && length > 0 {
        use std::io::Seek;
        file.seek(std::io::SeekFrom::Start(start))?;
        // Ends early when the player closes the connection, for example to seek.
        std::io::copy(&mut file.take(length), &mut stream)?;
    }
    stream.flush()
}

/// The inclusive byte range to send; a request without a usable range gets
/// the whole file. None when the range cannot be satisfied.
fn byte_range(range: Option<&str>, size: u64) -> Option<(u64, u64)> {
    let Some(spec) = range.and_then(|range| range.trim().strip_prefix("bytes=")) else {
        // Unknown units are ignored, as HTTP allows.
        return Some((0, size.saturating_sub(1)));
    };
    if size == 0 {
        return None;
    }
    // Only the first range of a multi-range request is sent.
    let (start, end) = match spec.split(',').next()?.trim().split_once('-')? {
        ("", suffix) => (
            size.saturating_sub(suffix.parse::<u64>().ok()?.max(1)),
            size - 1,
        ),
        (start, "") => (start.parse().ok()?, size - 1),
        (start, end) => (start.parse().ok()?, end.parse::<u64>().ok()?.min(size - 1)),
    };
    (start <= end).then_some((start, end))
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
    fn ranges_are_limited_to_the_file() {
        assert_eq!(byte_range(None, 100), Some((0, 99)));
        assert_eq!(byte_range(Some("bytes=0-"), 100), Some((0, 99)));
        assert_eq!(byte_range(Some("bytes=10-19"), 100), Some((10, 19)));
        assert_eq!(byte_range(Some("bytes=90-500"), 100), Some((90, 99)));
        assert_eq!(byte_range(Some("bytes=-10"), 100), Some((90, 99)));
        assert_eq!(byte_range(Some("bytes=5-9, 20-30"), 100), Some((5, 9)));
        assert_eq!(byte_range(Some("items=5-"), 100), Some((0, 99)));
        for bad in ["bytes=100-", "bytes=50-10", "bytes=x-"] {
            assert_eq!(byte_range(Some(bad), 100), None, "{bad}");
        }
        assert_eq!(byte_range(Some("bytes=0-"), 0), None);
    }

    fn get(url: &str, headers: &str) -> String {
        let address = url.trim_start_matches("http://");
        let (host, path) = address.split_at(address.find('/').unwrap());
        let mut stream = TcpStream::connect(host).unwrap();
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: {host}\r\n{headers}\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn streams_only_opened_files_over_http() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.MP4");
        std::fs::write(&path, b"0123456789").unwrap();
        let server = MediaServer::default();
        let url = server.open(path).unwrap();
        assert!(url.starts_with("http://127.0.0.1:"));

        let whole = get(&url, "");
        assert!(whole.starts_with("HTTP/1.1 200 OK\r\n"), "{whole}");
        assert!(whole.contains("Content-Type: video/mp4\r\n"));
        assert!(whole.contains("Accept-Ranges: bytes\r\n"));
        assert!(whole.ends_with("\r\n\r\n0123456789"));

        let part = get(&url, "Range: bytes=2-5\r\n");
        assert!(
            part.starts_with("HTTP/1.1 206 Partial Content\r\n"),
            "{part}"
        );
        assert!(part.contains("Content-Range: bytes 2-5/10\r\n"));
        assert!(part.ends_with("\r\n\r\n2345"));

        let beyond = get(&url, "Range: bytes=10-\r\n");
        assert!(beyond.starts_with("HTTP/1.1 416 "), "{beyond}");

        let (base, _) = url.rsplit_once('/').unwrap();
        assert!(get(&format!("{base}/unknown"), "").starts_with("HTTP/1.1 404 "));
    }

    #[test]
    fn forgets_the_oldest_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.webm");
        std::fs::write(&path, b"x").unwrap();
        let server = MediaServer::default();
        let first = server.open(path.clone()).unwrap();
        for _ in 0..OPEN_LIMIT {
            server.open(path.clone()).unwrap();
        }
        assert!(get(&first, "").starts_with("HTTP/1.1 404 "));
    }
}
