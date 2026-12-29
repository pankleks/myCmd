use crate::error::{FsError, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};

pub const MAX_TEXT_PREVIEW_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_PDF_PREVIEW_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_STL_PREVIEW_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_MODULE_PREVIEW_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_IMAGE_PREVIEW_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_IMAGE_PREVIEW_PIXELS: usize = 16_000_000;
pub const MAX_IMAGE_PREVIEW_DIMENSION: usize = 16_384;
const MAX_ANIMATION_PREVIEW_FRAMES: usize = 100;
const MAX_ANIMATION_PREVIEW_FRAME_PIXELS: usize = 64_000_000;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub r#type: String,
    pub extension: String,
    pub size: u64,
    pub modified: Option<u64>,
    pub hidden: bool,
    pub directory_target: bool,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<Entry>,
    pub skipped_entries: usize,
    pub warnings: Vec<FsError>,
}
#[derive(Serialize)]
pub struct Root {
    pub name: String,
    pub path: String,
    pub r#type: String,
}
pub fn text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

#[cfg(test)]
pub fn directory_size(p: &Path) -> Result<u64> {
    directory_size_checked(p, || Ok(()))
}

pub fn directory_size_checked(p: &Path, check: impl Fn() -> Result<()>) -> Result<u64> {
    check()?;
    let metadata = fs::symlink_metadata(p).map_err(|e| FsError::io(e, p))?;
    if metadata.is_symlink() || !metadata.is_dir() {
        return Err(FsError::new(
            "invalid_path",
            "Size calculation requires a directory, not a symbolic link",
        ));
    }
    let root = absolute(p)?;
    let mut total = 0u64;
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        check()?;
        for entry in fs::read_dir(&dir).map_err(|e| FsError::io(e, &dir))? {
            check()?;
            let path = entry.map_err(|e| FsError::io(e, &dir))?.path();
            let meta = fs::symlink_metadata(&path).map_err(|e| FsError::io(e, &path))?;
            if meta.is_dir() && !meta.file_type().is_symlink() {
                stack.push(path);
            } else if meta.is_file() {
                total = total.checked_add(meta.len()).ok_or_else(|| {
                    FsError::new("size_overflow", "Total file size exceeds supported range")
                })?;
            }
        }
    }
    Ok(total)
}
/// Replaces a leading `~` by the home folder, as shells do.
pub fn expand_home(p: &Path) -> Result<PathBuf> {
    let Ok(rest) = p.strip_prefix("~") else {
        return Ok(p.to_owned());
    };
    let home =
        dirs::home_dir().ok_or_else(|| FsError::new("not_found", "Home directory unavailable"))?;
    // `join` with an empty path would add a trailing separator.
    Ok(if rest.as_os_str().is_empty() {
        home
    } else {
        home.join(rest)
    })
}
pub fn absolute(p: &Path) -> Result<PathBuf> {
    let p = expand_home(p)?;
    fs::canonicalize(&p).map_err(|e| FsError::io(e, &p))
}

/// Canonical Windows paths start with `\\?\`; Explorer and cmd.exe accept only the plain form.
#[cfg(windows)]
pub fn plain_windows_path(path: &Path) -> String {
    let path = path.to_string_lossy();
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned()
    }
}

/// cmd.exe cannot run in a `\\?\` or UNC folder: it prints a warning and
/// silently runs in C:\Windows instead, so refuse rather than run there.
#[cfg(windows)]
pub fn windows_working_directory(path: &Path) -> Result<PathBuf> {
    let plain = plain_windows_path(path);
    if plain.starts_with(r"\\") {
        return Err(FsError::new(
            "invalid_path",
            "Commands cannot run in a network (UNC) folder. Map it to a drive letter first.",
        ));
    }
    Ok(PathBuf::from(plain))
}

pub fn read_pdf_preview(path: &Path) -> Result<Vec<u8>> {
    let path = absolute(path)?;
    let metadata = fs::metadata(&path).map_err(|e| FsError::io(e, &path))?;
    if !metadata.is_file() {
        return Err(FsError::new("not_a_file", "Only files can be previewed"));
    }
    let content = read_bounded(&path, &metadata, MAX_PDF_PREVIEW_BYTES, || {
        FsError::new(
            "file_too_large",
            "PDFs larger than 64 MiB cannot be previewed",
        )
    })?;
    if !content.starts_with(b"%PDF-") {
        return Err(FsError::new(
            "invalid_pdf",
            "This file is not a PDF document",
        ));
    }
    Ok(content)
}

pub fn read_stl_preview(path: &Path) -> Result<Vec<u8>> {
    let path = absolute(path)?;
    let metadata = fs::metadata(&path).map_err(|e| FsError::io(e, &path))?;
    if !metadata.is_file() {
        return Err(FsError::new("not_a_file", "Only files can be previewed"));
    }
    let content = read_bounded(&path, &metadata, MAX_STL_PREVIEW_BYTES, || {
        FsError::new(
            "file_too_large",
            "STL models larger than 128 MiB cannot be previewed",
        )
    })?;
    // Binary STL: 80-byte header, u32 triangle count, 50 bytes per triangle.
    // Some binary files also start with "solid", so check the size first.
    let binary = content.len() >= 84
        && u32::from_le_bytes(content[80..84].try_into().unwrap()) as u64 * 50 + 84
            == content.len() as u64;
    if !binary && !content.trim_ascii_start().starts_with(b"solid") {
        return Err(FsError::new("invalid_stl", "This file is not an STL model"));
    }
    Ok(content)
}

/// A MOD, S3M, XM or IT tracker module. Fails with `not_a_module` for other
/// files with these extensions (for example Go's `go.mod`), so the viewer can
/// show them as text.
pub fn read_module_preview(path: &Path) -> Result<Vec<u8>> {
    let path = absolute(path)?;
    let metadata = fs::metadata(&path).map_err(|e| FsError::io(e, &path))?;
    if !metadata.is_file() {
        return Err(FsError::new("not_a_file", "Only files can be previewed"));
    }
    let content = read_bounded(&path, &metadata, MAX_MODULE_PREVIEW_BYTES, || {
        FsError::new(
            "file_too_large",
            "Tracker modules larger than 64 MiB cannot be played",
        )
    })?;
    let old_mod = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mod"))
        && is_soundtracker_module(&content);
    if !old_mod && !has_module_signature(&content) {
        return Err(FsError::new(
            "not_a_module",
            "This file is not a tracker module",
        ));
    }
    Ok(content)
}

fn has_module_signature(content: &[u8]) -> bool {
    if content.starts_with(b"Extended Module: ") || content.starts_with(b"IMPM") {
        return true;
    }
    if content.get(44..48) == Some(b"SCRM") {
        return true;
    }
    // 31-sample MOD: the tag after the order table names the tracker or
    // the channel count ("M.K.", "8CHN", "16CH", ...).
    let Some(tag) = content.get(1080..1084) else {
        return false;
    };
    const TAGS: [&[u8; 4]; 15] = [
        b"M.K.", b"M!K!", b"M&K!", b"N.T.", b"FLT4", b"FLT8", b"EXO4", b"EXO8", b"CD81", b"CD61",
        b"OKTA", b"OCTA", b"FEST", b"LARD", b"NSMS",
    ];
    let digit = |b: u8| b.is_ascii_digit();
    TAGS.iter().any(|known| tag == *known)
        || (digit(tag[0]) && &tag[1..] == b"CHN")
        || (digit(tag[0]) && digit(tag[1]) && (&tag[2..] == b"CH" || &tag[2..] == b"CN"))
        || (&tag[..3] == b"TDZ" && digit(tag[3]))
}

/// The first Soundtracker modules have 15 samples and no tag, so check that
/// the header is plausible: sample volumes up to 64, a song length of 1 to
/// 128 and pattern numbers below 128. Text files have no zero bytes.
fn is_soundtracker_module(content: &[u8]) -> bool {
    const HEADER: usize = 20 + 15 * 30 + 2 + 128;
    content.len() > HEADER
        && content.contains(&0)
        && (0..15).all(|sample| content[20 + sample * 30 + 25] <= 64)
        && (1..=128).contains(&content[470])
        && content[472..HEADER].iter().all(|&pattern| pattern < 128)
}

/// Reads at most `limit` bytes, failing with `too_large` also when the file
/// grew after `metadata` was taken.
fn read_bounded(
    path: &Path,
    metadata: &fs::Metadata,
    limit: u64,
    too_large: impl Fn() -> FsError,
) -> Result<Vec<u8>> {
    if metadata.len() > limit {
        return Err(too_large());
    }
    let file = fs::File::open(path).map_err(|e| FsError::io(e, path))?;
    let mut content = Vec::with_capacity(metadata.len() as usize);
    file.take(limit + 1)
        .read_to_end(&mut content)
        .map_err(|e| FsError::io(e, path))?;
    if content.len() as u64 > limit {
        return Err(too_large());
    }
    Ok(content)
}

pub(crate) fn utf16_encoding(content: &[u8]) -> Option<bool> {
    if content.starts_with(&[0xff, 0xfe]) {
        return Some(true);
    }
    if content.starts_with(&[0xfe, 0xff]) {
        return Some(false);
    }
    if content.len() >= 4 && content.len().is_multiple_of(2) {
        // Recognize BOM-less UTF-16 conservatively: ASCII text has a zero
        // high byte in almost every code unit, but no zero low bytes.
        let pairs = content.len() / 2;
        let chunks = content.as_chunks::<2>().0;
        let little = chunks.iter().filter(|p| p[1] == 0).count();
        let big = chunks.iter().filter(|p| p[0] == 0).count();
        if little * 10 >= pairs * 9 && chunks.iter().all(|p| p[0] != 0) {
            return Some(true);
        }
        if big * 10 >= pairs * 9 && chunks.iter().all(|p| p[1] != 0) {
            return Some(false);
        }
    }
    None
}

pub(crate) fn utf16_units(bytes: &[u8], little_endian: bool) -> Vec<u16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| {
            if little_endian {
                u16::from_le_bytes([p[0], p[1]])
            } else {
                u16::from_be_bytes([p[0], p[1]])
            }
        })
        .collect()
}

pub(crate) fn has_binary_controls(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{1b}' | '\u{8}' | '\u{c}'))
}

pub fn read_text_preview(path: &Path) -> Result<String> {
    let path = absolute(path)?;
    let metadata = fs::metadata(&path).map_err(|e| FsError::io(e, &path))?;
    if !metadata.is_file() {
        return Err(FsError::new("not_a_file", "Only files can be previewed"));
    }
    let content = read_bounded(&path, &metadata, MAX_TEXT_PREVIEW_BYTES, || {
        FsError::new(
            "file_too_large",
            "Files larger than 8 MiB cannot be previewed",
        )
    })?;
    if let Some(little_endian) = utf16_encoding(&content) {
        let bytes = if content.starts_with(&[0xff, 0xfe]) || content.starts_with(&[0xfe, 0xff]) {
            &content[2..]
        } else {
            &content[..]
        };
        if bytes.len() % 2 != 0 {
            return Err(FsError::new(
                "invalid_encoding",
                "File is not valid UTF-16 text",
            ));
        }
        let units = utf16_units(bytes, little_endian);
        let text = String::from_utf16(&units)
            .map_err(|_| FsError::new("invalid_encoding", "File is not valid UTF-16 text"))?;
        if has_binary_controls(&text) {
            return Err(FsError::new(
                "binary_file",
                "Binary files cannot be previewed as text",
            ));
        }
        return Ok(text);
    }
    if content.contains(&0) {
        return Err(FsError::new(
            "binary_file",
            "Binary files cannot be previewed as text",
        ));
    }
    String::from_utf8(content)
        .map_err(|_| FsError::new("invalid_encoding", "File is not valid UTF-8 text"))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewImage {
    pub data_url: String,
    pub width: usize,
    pub height: usize,
    pub frames: usize,
}

pub fn read_markdown_image(markdown_path: &Path, source: &str) -> Result<PreviewImage> {
    let markdown_path = absolute(markdown_path)?;
    let base = markdown_path
        .parent()
        .ok_or_else(|| FsError::new("invalid_path", "Markdown file has no parent folder"))?;
    let source = source.split(['?', '#']).next().unwrap_or_default().trim();
    let decoded = decode_uri_path(source)
        .ok_or_else(|| FsError::new("invalid_image_path", "Invalid image path"))?;
    let relative = Path::new(&decoded);
    if decoded.is_empty()
        || relative.is_absolute()
        || decoded.starts_with("//")
        || has_uri_scheme(&decoded)
    {
        return Err(FsError::new(
            "invalid_image_path",
            "Only relative local images can be previewed",
        ));
    }

    let path = absolute(&base.join(relative))?;
    image_data_url(&path)
}

pub fn read_image_preview(path: &Path) -> Result<String> {
    Ok(image_data_url(&absolute(path)?)?.data_url)
}

fn image_data_url(path: &Path) -> Result<PreviewImage> {
    let metadata = fs::metadata(path).map_err(|e| FsError::io(e, path))?;
    if !metadata.is_file() {
        return Err(FsError::new("not_a_file", "Image source is not a file"));
    }
    let mime = match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("heic") => "image/heic",
        Some("heif") => "image/heif",
        Some("bmp") => "image/bmp",
        _ => {
            return Err(FsError::new(
                "unsupported_image",
                "This raster image format cannot be previewed",
            ));
        }
    };
    let content = read_bounded(path, &metadata, MAX_IMAGE_PREVIEW_BYTES, || {
        FsError::new(
            "image_too_large",
            "Images larger than 4 MiB cannot be previewed",
        )
    })?;

    if matches!(mime, "image/heic" | "image/heif")
        && !matches!(
            imagesize::image_type(&content),
            Ok(imagesize::ImageType::Heif(imagesize::Compression::Hevc))
        )
    {
        return Err(FsError::new(
            "invalid_image",
            "This file is not a supported HEIC/HEIF image",
        ));
    }
    let (size, frames) = validate_image_dimensions(&content)?;
    Ok(PreviewImage {
        data_url: format!("data:{mime};base64,{}", STANDARD.encode(content)),
        width: size.width,
        height: size.height,
        frames,
    })
}

fn validate_image_dimensions(content: &[u8]) -> Result<(imagesize::ImageSize, usize)> {
    validate_avif_brands(content)?;
    let size = imagesize::blob_size(content)
        .map_err(|_| FsError::new("invalid_image", "Image dimensions could not be read"))?;
    if size.width == 0 || size.height == 0 {
        return Err(FsError::new(
            "invalid_image",
            "Image dimensions must be nonzero",
        ));
    }
    if size.width > MAX_IMAGE_PREVIEW_DIMENSION
        || size.height > MAX_IMAGE_PREVIEW_DIMENSION
        || size
            .width
            .checked_mul(size.height)
            .is_none_or(|pixels| pixels > MAX_IMAGE_PREVIEW_PIXELS)
    {
        return Err(FsError::new(
            "image_too_large",
            "Image exceeds preview limits (16 million pixels or 16384 pixels per side)",
        ));
    }
    let frames = if content.starts_with(b"GIF87a") || content.starts_with(b"GIF89a") {
        validate_gif_frames(content, size.width * size.height)?
    } else {
        1
    };
    if content.starts_with(b"\x89PNG\r\n\x1a\n") {
        reject_chunked_animation(content, true)?;
    } else if content.starts_with(b"RIFF") && content.get(8..12) == Some(b"WEBP") {
        reject_chunked_animation(content, false)?;
    }
    Ok((size, frames))
}

fn validate_avif_brands(content: &[u8]) -> Result<()> {
    if content.get(4..8) == Some(b"ftyp") {
        let end = u32::from_be_bytes(content[..4].try_into().unwrap()) as usize;
        let brands = content
            .get(16..end)
            .ok_or_else(|| FsError::new("invalid_image", "Invalid AVIF brand box"))?;
        if [b"msf1", b"hevc", b"hevx"].iter().any(|sequence| {
            content.get(8..12) == Some(sequence.as_slice())
                || brands
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|brand| brand == *sequence)
        }) {
            return Err(FsError::new(
                "unsupported_image",
                "HEIF image sequences cannot be previewed; open in the default app",
            ));
        }
        if content.get(8..12) == Some(b"avis")
            || brands
                .as_chunks::<4>()
                .0
                .iter()
                .any(|brand| brand == b"avis")
        {
            return Err(FsError::new(
                "unsupported_image",
                "Animated AVIF sequences cannot be previewed; open in the default app",
            ));
        }
    }
    Ok(())
}

fn reject_chunked_animation(content: &[u8], png: bool) -> Result<()> {
    let invalid = || FsError::new("invalid_image", "Invalid animation container metadata");
    let mut offset = if png { 8 } else { 12 };
    let end = if png {
        content.len()
    } else {
        let declared = u32::from_le_bytes(content[4..8].try_into().unwrap()) as usize;
        declared
            .checked_add(8)
            .filter(|end| *end <= content.len())
            .ok_or_else(invalid)?
    };
    while offset < end {
        let header = content.get(offset..offset + 8).ok_or_else(invalid)?;
        let (kind, length) = if png {
            (
                &header[4..8],
                u32::from_be_bytes(header[..4].try_into().unwrap()) as usize,
            )
        } else {
            (
                &header[..4],
                u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize,
            )
        };
        let data_end = offset
            .checked_add(8)
            .and_then(|start| start.checked_add(length))
            .ok_or_else(invalid)?;
        let next = data_end
            .checked_add(if png { 4 } else { length % 2 })
            .filter(|next| *next <= end)
            .ok_or_else(invalid)?;
        if (png && matches!(kind, b"acTL" | b"fcTL" | b"fdAT"))
            || (!png && matches!(kind, b"ANIM" | b"ANMF"))
            || (!png
                && kind == b"VP8X"
                && content
                    .get(offset + 8)
                    .is_some_and(|flags| flags & 0x02 != 0))
        {
            return Err(FsError::new(
                "unsupported_image",
                "Only GIF animation is supported; open this image in the default app",
            ));
        }
        offset = next;
        if png && kind == b"IEND" {
            break;
        }
    }
    Ok(())
}

fn validate_gif_frames(content: &[u8], canvas_pixels: usize) -> Result<usize> {
    let invalid = |_| FsError::new("invalid_image", "GIF frame metadata could not be read");
    let mut options = gif::DecodeOptions::new();
    options.skip_frame_decoding(true);
    options.check_frame_consistency(true);
    let mut decoder = options.read_info(content).map_err(invalid)?;
    let mut frames = 0usize;
    while decoder.read_next_frame().map_err(invalid)?.is_some() {
        frames += 1;
        if frames > MAX_ANIMATION_PREVIEW_FRAMES
            || canvas_pixels
                .checked_mul(frames)
                .is_none_or(|pixels| pixels > MAX_ANIMATION_PREVIEW_FRAME_PIXELS)
        {
            return Err(FsError::new(
                "image_too_large",
                "GIF exceeds preview limits (100 frames or 64 million cumulative canvas pixels)",
            ));
        }
    }
    if frames == 0 {
        return Err(FsError::new("invalid_image", "GIF has no image frames"));
    }
    Ok(frames)
}

pub(crate) fn decode_uri_path(source: &str) -> Option<String> {
    let bytes = source.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex_value(*bytes.get(index + 1)?)?;
            let low = hex_value(*bytes.get(index + 2)?)?;
            decoded.push((high << 4) | low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn hex_value(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

pub(crate) fn has_uri_scheme(source: &str) -> bool {
    let Some(colon) = source.find(':') else {
        return false;
    };
    let first_separator = source.find(['/', '\\']).unwrap_or(usize::MAX);
    colon < first_separator
}

pub fn entry(p: &Path) -> Result<Entry> {
    if p.to_str().is_none() {
        return Err(FsError::new(
            "invalid_path",
            "This path cannot be represented as Unicode",
        ));
    }
    let m = fs::symlink_metadata(p).map_err(|e| FsError::io(e, p))?;
    let name = p
        .file_name()
        .unwrap_or(p.as_os_str())
        .to_string_lossy()
        .into_owned();
    #[cfg(windows)]
    let hidden = {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 6 != 0
    };
    #[cfg(not(windows))]
    let hidden = name.starts_with('.');
    Ok(Entry {
        name,
        path: text(p),
        r#type: if m.is_symlink() {
            "symlink"
        } else if m.is_dir() {
            "directory"
        } else {
            "file"
        }
        .into(),
        extension: p
            .extension()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        size: if m.is_dir() { 0 } else { m.len() },
        modified: m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs()),
        hidden,
        directory_target: p.is_dir(),
    })
}
pub fn list(p: &Path) -> Result<Listing> {
    let p = absolute(p)?;
    let results = fs::read_dir(&p).map_err(|e| FsError::io(e, &p))?.map(|e| {
        e.map_err(|e| FsError::io(e, &p))
            .and_then(|e| entry(&e.path()))
    });
    let (entries, skipped_entries, warnings) = collect_listing_entries(results);
    Ok(Listing {
        path: text(&p),
        parent: p.parent().map(text),
        entries,
        skipped_entries,
        warnings,
    })
}

fn collect_listing_entries(
    results: impl Iterator<Item = Result<Entry>>,
) -> (Vec<Entry>, usize, Vec<FsError>) {
    let mut entries = Vec::new();
    let mut skipped = 0;
    let mut warnings = Vec::new();
    for result in results {
        match result {
            Ok(entry) => entries.push(entry),
            Err(error) => {
                skipped += 1;
                // Bound diagnostic payloads even when thousands of entries fail.
                if warnings.len() < 20 {
                    warnings.push(error);
                }
            }
        }
    }
    (entries, skipped, warnings)
}
pub fn validate_name(name: &str) -> Result<()> {
    let mut parts = Path::new(name).components();
    if name.is_empty()
        || name.contains(['/', '\\'])
        || !matches!(parts.next(), Some(Component::Normal(_)))
        || parts.next().is_some()
    {
        return Err(FsError::new(
            "invalid_path",
            "Enter a single file or directory name",
        ));
    }
    #[cfg(windows)]
    {
        let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
        let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && matches!(stem.as_bytes()[3], b'1'..=b'9'));
        if reserved
            || name.ends_with([' ', '.'])
            || name.chars().any(|c| c < ' ' || "<>:\"|?*".contains(c))
        {
            return Err(FsError::new("invalid_path", "Invalid Windows file name"));
        }
    }
    Ok(())
}
#[cfg(target_os = "linux")]
fn mount_path(field: &str) -> PathBuf {
    field
        .replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
        .into()
}

/// Every mount point with the device or share mounted there.
#[cfg(target_os = "linux")]
pub fn mount_sources() -> std::collections::HashMap<PathBuf, String> {
    fs::read_to_string("/proc/self/mountinfo")
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (mount, filesystem) = line.split_once(" - ")?;
            Some((
                mount_path(mount.split_whitespace().nth(4)?),
                filesystem.split_whitespace().nth(1)?.to_owned(),
            ))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn visible_mount(line: &str) -> Option<PathBuf> {
    let (mount, filesystem) = line.split_once(" - ")?;
    let fields: Vec<_> = mount.split_whitespace().collect();
    // Bind mounts, including individual files and container mounts, are not
    // separate drives. A normal filesystem mount has '/' as its root.
    if *fields.get(3)? != "/" {
        return None;
    }
    let path = mount_path(fields.get(4)?);
    let fs: Vec<_> = filesystem.split_whitespace().collect();
    let kind = *fs.first()?;
    let source = *fs.get(1)?;
    if ["/proc", "/sys", "/dev", "/snap", "/var/lib/snapd", "/run"]
        .iter()
        .any(|base| path.starts_with(base))
        && !(path.starts_with("/run/media")
            || path.starts_with("/run/user") && kind == "fuse.gvfsd-fuse")
    {
        return None;
    }
    let disk = source.starts_with("/dev/")
        && !source.starts_with("/dev/loop")
        && !source.starts_with("/dev/ram")
        && kind != "squashfs";
    let network = matches!(kind, "nfs" | "nfs4" | "cifs" | "smb3" | "fuse.sshfs");
    let user_mount = matches!(
        kind,
        "fuseblk" | "fuse.exfat" | "fuse.ntfs-3g" | "fuse.gvfsd-fuse"
    );
    if disk || network || user_mount {
        Some(path)
    } else {
        None
    }
}

pub fn roots() -> Vec<Root> {
    let mut roots = Vec::new();
    if let Some(p) = dirs::home_dir() {
        roots.push(Root {
            name: "Home".into(),
            path: text(&p),
            r#type: "home".into(),
        });
    }
    #[cfg(windows)]
    for letter in b'A'..=b'Z' {
        let p = format!("{}:\\", letter as char);
        if Path::new(&p).is_dir() {
            roots.push(Root {
                name: p.clone(),
                path: p,
                r#type: "drive".into(),
            });
        }
    }
    #[cfg(unix)]
    {
        roots.push(Root {
            name: "/".into(),
            path: "/".into(),
            r#type: "root".into(),
        });
        let mut mounts = Vec::<PathBuf>::new();
        #[cfg(target_os = "linux")]
        if let Ok(contents) = fs::read_to_string("/proc/self/mountinfo") {
            for line in contents.lines() {
                if let Some(p) = visible_mount(line) {
                    mounts.push(p);
                }
            }
        }
        // Linux mountinfo already supplies actual mount targets, without
        // mistaking /media/<username> or ordinary /mnt folders for drives.
        #[cfg(not(target_os = "linux"))]
        for base in ["/Volumes", "/mnt", "/media", "/run/media"] {
            if let Ok(items) = fs::read_dir(base) {
                for item in items.flatten() {
                    if item.path().is_dir() {
                        mounts.push(item.path());
                    }
                }
            }
        }
        mounts.sort();
        mounts.dedup();
        for p in mounts {
            let path = text(&p);
            if !roots.iter().any(|r| r.path == path) {
                roots.push(Root {
                    name: path.clone(),
                    path,
                    r#type: "mount".into(),
                });
            }
        }
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[cfg(windows)]
    #[test]
    fn converts_canonical_windows_paths_to_plain_paths() {
        assert_eq!(
            plain_windows_path(Path::new(r"\\?\C:\Data\日本語.txt")),
            r"C:\Data\日本語.txt"
        );
        assert_eq!(
            plain_windows_path(Path::new(r"\\?\UNC\server\share\file.txt")),
            r"\\server\share\file.txt"
        );
        assert_eq!(
            plain_windows_path(Path::new(r"C:\Data\file.txt")),
            r"C:\Data\file.txt"
        );
        assert_eq!(
            windows_working_directory(Path::new(r"\\?\C:\Data")).unwrap(),
            PathBuf::from(r"C:\Data")
        );
        assert_eq!(
            windows_working_directory(Path::new(r"\\?\UNC\server\share"))
                .unwrap_err()
                .code,
            "invalid_path"
        );
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn mount_picker_hides_system_snap_and_bind_mounts() {
        for line in [
            "1 0 0:1 / /run rw - tmpfs tmpfs rw",
            "1 0 0:1 / /snap/firefox/1 ro - squashfs /dev/loop0 ro",
            "1 0 0:1 / /sys rw - sysfs sysfs rw",
            "1 0 0:1 /subdir /mnt/bind rw - ext4 /dev/sda1 rw",
            "1 0 0:1 / /var/lib/docker rw - overlay overlay rw",
        ] {
            assert!(visible_mount(line).is_none(), "{line}");
        }
        for (line, expected) in [
            (
                "1 0 0:1 / /media/user/Data\\040Drive rw - ext4 /dev/sdb1 rw",
                "/media/user/Data Drive",
            ),
            (
                "1 0 0:1 / /mnt/share rw - cifs //server/share rw",
                "/mnt/share",
            ),
            (
                "1 0 0:1 / /run/media/user/USB rw - vfat /dev/sdc1 rw",
                "/run/media/user/USB",
            ),
        ] {
            assert_eq!(visible_mount(line), Some(PathBuf::from(expected)));
        }
    }
    const PNG_BASE64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";

    fn png() -> Vec<u8> {
        STANDARD.decode(PNG_BASE64).unwrap()
    }

    fn animated_gif(width: u16, height: u16, frames: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder =
                gif::Encoder::new(&mut bytes, width, height, &[0, 0, 0, 255, 0, 0]).unwrap();
            let frame = gif::Frame {
                width: 1,
                height: 1,
                buffer: std::borrow::Cow::Borrowed(&[0]),
                ..Default::default()
            };
            for _ in 0..frames {
                encoder.write_frame(&frame).unwrap();
            }
        }
        bytes
    }

    #[test]
    fn gif_preview_bounds_frame_counts_without_decoding_pixels() {
        validate_image_dimensions(&animated_gif(1, 1, 100)).unwrap();
        assert_eq!(
            validate_image_dimensions(&animated_gif(1, 1, 101))
                .unwrap_err()
                .code,
            "image_too_large"
        );
    }

    #[test]
    fn gif_preview_bounds_cumulative_canvas_pixels() {
        validate_image_dimensions(&animated_gif(4000, 4000, 4)).unwrap();
        assert_eq!(
            validate_image_dimensions(&animated_gif(4000, 4000, 5))
                .unwrap_err()
                .code,
            "image_too_large"
        );
    }

    #[test]
    fn gif_preview_rejects_missing_frames() {
        assert_eq!(
            validate_image_dimensions(&animated_gif(1, 1, 0))
                .unwrap_err()
                .code,
            "invalid_image"
        );
    }

    #[test]
    fn gif_previews_remain_supported_and_return_frame_cost_metadata() {
        let temp = tempfile::tempdir().unwrap();
        let image = temp.path().join("animated.gif");
        let markdown = temp.path().join("README.md");
        fs::write(&image, animated_gif(1, 1, 2)).unwrap();
        fs::write(&markdown, "![animation](animated.gif)").unwrap();
        assert!(read_image_preview(&image)
            .unwrap()
            .starts_with("data:image/gif;base64,"));
        let preview = read_markdown_image(&markdown, "animated.gif").unwrap();
        assert_eq!((preview.width, preview.height, preview.frames), (1, 1, 2));
        let json = serde_json::to_value(preview).unwrap();
        assert_eq!(json["frames"], 2);
    }

    #[test]
    fn real_animation_fixtures_accept_gif_and_reject_apng() {
        let gif = STANDARD
            .decode(include_str!("../../src/test/fixtures/animated-gif.base64").trim())
            .unwrap();
        let (size, frames) = validate_image_dimensions(&gif).unwrap();
        assert_eq!((size.width, size.height, frames), (1, 1, 2));
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        let mut decoder = options.read_info(gif.as_slice()).unwrap();
        assert_eq!(
            decoder.read_next_frame().unwrap().unwrap().buffer.as_ref(),
            &[0, 0, 0, 255]
        );
        assert_eq!(
            decoder.read_next_frame().unwrap().unwrap().buffer.as_ref(),
            &[255, 0, 0, 255]
        );
        assert!(decoder.read_next_frame().unwrap().is_none());
        let png = STANDARD
            .decode(include_str!("../../src/test/fixtures/animated-png.base64").trim())
            .unwrap();
        assert_eq!(
            validate_image_dimensions(&png).unwrap_err().code,
            "unsupported_image"
        );
    }

    fn animation_container(png: bool, frames: usize) -> Vec<u8> {
        fn chunk(bytes: &mut Vec<u8>, png: bool, kind: &[u8; 4], data: &[u8]) {
            let length = data.len() as u32;
            if png {
                bytes.extend(length.to_be_bytes());
                bytes.extend(kind);
            } else {
                bytes.extend(kind);
                bytes.extend(length.to_le_bytes());
            }
            bytes.extend(data);
            if png {
                bytes.extend([0; 4]);
            } else if data.len() % 2 == 1 {
                bytes.push(0);
            }
        }
        let mut bytes = if png {
            b"\x89PNG\r\n\x1a\n".to_vec()
        } else {
            b"RIFF\0\0\0\0WEBP".to_vec()
        };
        if png {
            let mut control = (frames as u32).to_be_bytes().to_vec();
            control.extend([0; 4]);
            chunk(&mut bytes, true, b"acTL", &control);
        } else {
            chunk(&mut bytes, false, b"ANIM", &[0; 6]);
        }
        for _ in 0..frames {
            let mut frame = vec![0; if png { 26 } else { 16 }];
            if png {
                frame[4..8].copy_from_slice(&1u32.to_be_bytes());
                frame[8..12].copy_from_slice(&1u32.to_be_bytes());
            }
            chunk(&mut bytes, png, if png { b"fcTL" } else { b"ANMF" }, &frame);
        }
        if png {
            chunk(&mut bytes, true, b"IEND", &[]);
        } else {
            let length = (bytes.len() - 8) as u32;
            bytes[4..8].copy_from_slice(&length.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn png_and_webp_animations_are_rejected_regardless_of_frame_count() {
        for png in [true, false] {
            for frames in [0, 1, 100, 101] {
                assert_eq!(
                    reject_chunked_animation(&animation_container(png, frames), png)
                        .unwrap_err()
                        .code,
                    "unsupported_image"
                );
            }
        }
    }

    #[test]
    fn static_containers_accept_valid_chunks_and_reject_truncation() {
        reject_chunked_animation(&png(), true).unwrap();
        // A bounded RIFF chunk containing ordinary still-image bytes.
        let webp = b"RIFF\x0c\0\0\0WEBPVP8 \0\0\0\0";
        reject_chunked_animation(webp, false).unwrap();
        for png in [true, false] {
            let bytes = if png {
                b"\x89PNG\r\n\x1a\nIHDR".to_vec()
            } else {
                webp[..webp.len() - 1].to_vec()
            };
            assert_eq!(
                reject_chunked_animation(&bytes, png).unwrap_err().code,
                "invalid_image"
            );
        }
    }

    #[test]
    fn webp_animation_flag_is_rejected_without_frame_chunks() {
        let mut webp = b"RIFF\x16\0\0\0WEBPVP8X\x0a\0\0\0".to_vec();
        webp.extend([0; 10]);
        reject_chunked_animation(&webp, false).unwrap();
        webp[20] = 0x02;
        assert_eq!(
            reject_chunked_animation(&webp, false).unwrap_err().code,
            "unsupported_image"
        );
    }

    #[test]
    fn avif_sequences_are_rejected_for_major_and_compatible_brands() {
        for major in [b"avif", b"avis"] {
            let mut bytes = 20u32.to_be_bytes().to_vec();
            bytes.extend(b"ftyp");
            bytes.extend(major);
            bytes.extend([0; 4]);
            bytes.extend(b"avis");
            assert_eq!(
                validate_avif_brands(&bytes).unwrap_err().code,
                "unsupported_image"
            );
        }
        let mut still = 20u32.to_be_bytes().to_vec();
        still.extend(b"ftypavif\0\0\0\0avif");
        validate_avif_brands(&still).unwrap();
    }

    fn jpeg_header() -> Vec<u8> {
        vec![
            0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, 0, 1, 0, 1, 3, 1, 17, 0, 2, 17, 0, 3, 17, 0, 0xff,
            0xd9,
        ]
    }

    #[test]
    fn image_preview_rejects_small_files_with_huge_dimensions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("huge.png");
        let mut image = png();
        // PNG IHDR dimensions; no pixel decoding or giant allocation needed.
        image[16..20].copy_from_slice(&5000u32.to_be_bytes());
        image[20..24].copy_from_slice(&5000u32.to_be_bytes());
        fs::write(&path, &image).unwrap();
        assert_eq!(
            read_image_preview(&path).unwrap_err().code,
            "image_too_large"
        );
        let markdown = dir.path().join("README.md");
        fs::write(&markdown, "").unwrap();
        assert_eq!(
            read_markdown_image(&markdown, "huge.png").unwrap_err().code,
            "image_too_large"
        );
    }

    #[test]
    fn image_dimensions_reject_zero_and_excessive_sides() {
        let mut image = png();
        image[16..20].copy_from_slice(&0u32.to_be_bytes());
        assert_eq!(
            validate_image_dimensions(&image).unwrap_err().code,
            "invalid_image"
        );
        image[16..20].copy_from_slice(&16385u32.to_be_bytes());
        assert_eq!(
            validate_image_dimensions(&image).unwrap_err().code,
            "image_too_large"
        );
    }

    #[test]
    fn image_dimensions_accept_the_pixel_limit_boundary() {
        let mut image = png();
        image[16..20].copy_from_slice(&4000u32.to_be_bytes());
        image[20..24].copy_from_slice(&4000u32.to_be_bytes());
        validate_image_dimensions(&image).unwrap();
        image[20..24].copy_from_slice(&4001u32.to_be_bytes());
        assert_eq!(
            validate_image_dimensions(&image).unwrap_err().code,
            "image_too_large"
        );
    }

    #[test]
    fn image_preview_rejects_unreadable_image_headers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("invalid.png");
        fs::write(&path, "not an image").unwrap();
        assert_eq!(read_image_preview(&path).unwrap_err().code, "invalid_image");
    }

    #[test]
    fn listing_retains_valid_entries_when_another_entry_disappears() {
        let dir = tempfile::tempdir().unwrap();
        let valid = dir.path().join("valid.txt");
        fs::write(&valid, "content").unwrap();
        let (entries, skipped, warnings) = collect_listing_entries(
            vec![entry(&valid), entry(&dir.path().join("removed.txt"))].into_iter(),
        );
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "valid.txt");
        assert_eq!(skipped, 1);
        assert_eq!(warnings[0].code, "not_found");
    }

    #[test]
    fn listing_bounds_warning_samples_without_losing_the_count() {
        let (entries, skipped, warnings) = collect_listing_entries(
            (0..100).map(|_| Err(FsError::new("permission_denied", "Cannot read entry"))),
        );
        assert!(entries.is_empty());
        assert_eq!(skipped, 100);
        assert_eq!(warnings.len(), 20);
        let listing = Listing {
            path: "/example".into(),
            parent: None,
            entries,
            skipped_entries: skipped,
            warnings,
        };
        let json = serde_json::to_value(listing).unwrap();
        assert_eq!(json["skippedEntries"], 100);
        assert!(json.get("skipped_entries").is_none());
    }

    #[test]
    fn listing_still_rejects_directory_level_failures() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        fs::write(&file, "content").unwrap();
        assert!(list(&file).is_err());
        assert!(list(&dir.path().join("missing")).is_err());
    }

    // Linux filesystems permit arbitrary filename bytes; APFS rejects them.
    #[cfg(target_os = "linux")]
    #[test]
    fn listing_skips_non_unicode_names_without_hiding_valid_files() {
        use std::os::unix::ffi::OsStringExt;
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("valid.txt"), "content").unwrap();
        fs::write(
            dir.path().join(std::ffi::OsString::from_vec(vec![0xff])),
            "content",
        )
        .unwrap();
        let listing = list(dir.path()).unwrap();
        assert_eq!(listing.entries.len(), 1);
        assert_eq!(listing.skipped_entries, 1);
        assert_eq!(listing.warnings[0].code, "invalid_path");
    }

    #[test]
    fn directory_size_sums_nested_files() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("nested")).unwrap();
        let mut a = fs::File::create(dir.path().join("a.bin")).unwrap();
        a.write_all(&[0u8; 100]).unwrap();
        let mut b = fs::File::create(dir.path().join("nested/b.bin")).unwrap();
        b.write_all(&[0u8; 50]).unwrap();
        assert_eq!(directory_size(dir.path()).unwrap(), 150);
    }

    #[test]
    fn directory_size_rejects_missing_paths() {
        let temp = tempfile::tempdir().unwrap();
        let missing = temp.path().join("missing");
        assert!(directory_size(&missing).is_err());
    }

    #[test]
    fn directory_size_checks_cancellation_between_entries() {
        use std::cell::Cell;
        let temp = tempfile::tempdir().unwrap();
        for index in 0..10 {
            fs::write(temp.path().join(format!("file-{index}")), b"content").unwrap();
        }
        let checks = Cell::new(0);
        let error = directory_size_checked(temp.path(), || {
            checks.set(checks.get() + 1);
            if checks.get() >= 4 {
                Err(FsError::new("cancelled", "Directory sizing cancelled"))
            } else {
                Ok(())
            }
        })
        .unwrap_err();
        assert_eq!(error.code, "cancelled");
        assert_eq!(checks.get(), 4);
        assert_eq!(directory_size(temp.path()).unwrap(), 70);
    }

    #[test]
    fn pdf_preview_is_bounded_and_rejects_non_documents() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("sample.pdf");
        fs::write(&path, b"%PDF-1.7\nfixture").unwrap();
        assert_eq!(read_pdf_preview(&path).unwrap(), b"%PDF-1.7\nfixture");
        fs::write(&path, b"not a PDF").unwrap();
        assert_eq!(read_pdf_preview(&path).unwrap_err().code, "invalid_pdf");
        assert_eq!(
            read_pdf_preview(temp.path()).unwrap_err().code,
            "not_a_file"
        );
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_PDF_PREVIEW_BYTES + 1)
            .unwrap();
        assert_eq!(read_pdf_preview(&path).unwrap_err().code, "file_too_large");
    }

    #[test]
    fn stl_preview_accepts_ascii_and_binary_models_only() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("model.stl");
        fs::write(&path, b"  solid cube\nendsolid cube\n").unwrap();
        assert!(read_stl_preview(&path).is_ok());
        let mut binary = vec![0u8; 80];
        binary.extend_from_slice(&2u32.to_le_bytes());
        binary.resize(84 + 2 * 50, 0);
        fs::write(&path, &binary).unwrap();
        assert_eq!(read_stl_preview(&path).unwrap(), binary);
        binary.push(0);
        fs::write(&path, &binary).unwrap();
        assert_eq!(read_stl_preview(&path).unwrap_err().code, "invalid_stl");
        assert_eq!(
            read_stl_preview(temp.path()).unwrap_err().code,
            "not_a_file"
        );
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_STL_PREVIEW_BYTES + 1)
            .unwrap();
        assert_eq!(read_stl_preview(&path).unwrap_err().code, "file_too_large");
    }

    #[test]
    fn module_preview_accepts_tracker_modules_only() {
        let temp = tempfile::tempdir().unwrap();
        let write = |name: &str, content: &[u8]| {
            let path = temp.path().join(name);
            fs::write(&path, content).unwrap();
            path
        };
        let tagged = |offset: usize, tag: &[u8]| {
            let mut content = vec![0u8; 2048];
            content[offset..offset + tag.len()].copy_from_slice(tag);
            content
        };
        for (name, content) in [
            ("song.xm", b"Extended Module: song".to_vec()),
            ("song.it", b"IMPMsong".to_vec()),
            ("song.s3m", tagged(44, b"SCRM")),
            ("song.mod", tagged(1080, b"M.K.")),
            ("song.mod", tagged(1080, b"6CHN")),
            ("song.mod", tagged(1080, b"16CH")),
            // A module with the wrong extension still plays.
            ("song.s3m", tagged(1080, b"M.K.")),
        ] {
            let path = write(name, &content);
            assert_eq!(read_module_preview(&path).unwrap(), content, "{name}");
        }

        let mut soundtracker = vec![0u8; 2048];
        soundtracker[470] = 1;
        let path = write("old.mod", &soundtracker);
        assert!(read_module_preview(&path).is_ok());
        // Only .mod files may be untagged Soundtracker modules.
        let path = write("old.xm", &soundtracker);
        assert_eq!(read_module_preview(&path).unwrap_err().code, "not_a_module");
        soundtracker[470] = 0;
        let path = write("old.mod", &soundtracker);
        assert_eq!(read_module_preview(&path).unwrap_err().code, "not_a_module");

        let go_mod = "module example.com/app\n\ngo 1.24\n".repeat(40);
        let path = write("go.mod", go_mod.as_bytes());
        assert_eq!(read_module_preview(&path).unwrap_err().code, "not_a_module");
        let path = write("short.s3m", b"SCRM");
        assert_eq!(read_module_preview(&path).unwrap_err().code, "not_a_module");
        assert_eq!(
            read_module_preview(temp.path()).unwrap_err().code,
            "not_a_file"
        );
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_MODULE_PREVIEW_BYTES + 1)
            .unwrap();
        assert_eq!(
            read_module_preview(&path).unwrap_err().code,
            "file_too_large"
        );
    }

    #[test]
    fn read_text_preview_preserves_text() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("sample.ts");
        fs::write(&path, "const answer = 42;\n").unwrap();
        assert_eq!(read_text_preview(&path).unwrap(), "const answer = 42;\n");
    }

    #[test]
    fn read_text_preview_rejects_directories() {
        let temp = tempfile::tempdir().unwrap();
        let error = read_text_preview(temp.path()).unwrap_err();
        assert_eq!(error.code, "not_a_file");
    }

    #[test]
    fn read_text_preview_rejects_binary_data() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("sample.bin");
        fs::write(&path, [0, 1, 2]).unwrap();
        let error = read_text_preview(&path).unwrap_err();
        assert_eq!(error.code, "binary_file");
    }

    #[test]
    fn read_text_preview_rejects_invalid_utf8() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("sample.txt");
        fs::write(&path, [0xff, 0x80]).unwrap();
        let error = read_text_preview(&path).unwrap_err();
        assert_eq!(error.code, "invalid_encoding");
    }

    #[test]
    fn read_text_preview_rejects_large_files() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("large.txt");
        let file = fs::File::create(&path).unwrap();
        file.set_len(MAX_TEXT_PREVIEW_BYTES + 1).unwrap();
        let error = read_text_preview(&path).unwrap_err();
        assert_eq!(error.code, "file_too_large");
    }

    #[test]
    fn read_text_preview_decodes_utf16_logs() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("application.log");
        for little in [true, false] {
            for bom in [true, false] {
                let text = "2026-09-30 \u{1b}[32mINFO\u{1b}[0m Started\r\nNext line\tOK\n";
                let mut bytes = Vec::new();
                if bom {
                    bytes.extend(if little { [0xff, 0xfe] } else { [0xfe, 0xff] });
                }
                for unit in text.encode_utf16() {
                    bytes.extend(if little {
                        unit.to_le_bytes()
                    } else {
                        unit.to_be_bytes()
                    });
                }
                fs::write(&path, bytes).unwrap();
                assert_eq!(read_text_preview(&path).unwrap(), text);
            }
        }
        let text = "Log: café 日本語 😀\n";
        let mut bytes = vec![0xff, 0xfe];
        for unit in text.encode_utf16() {
            bytes.extend(unit.to_le_bytes());
        }
        fs::write(&path, bytes).unwrap();
        assert_eq!(read_text_preview(&path).unwrap(), text);
    }

    #[test]
    fn binary_control_detection_preserves_terminal_controls() {
        assert!(!has_binary_controls(
            "Log: café 日本語 😀\n\r\t\u{1b}\u{8}\u{c}"
        ));
        for control in ['\0', '\u{1}', '\u{7}', '\u{7f}', '\u{85}'] {
            assert!(has_binary_controls(&format!("text{control}")));
        }
    }

    #[test]
    fn read_text_preview_rejects_invalid_utf16_and_binary_controls() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("sample.log");
        for bytes in [vec![0xff, 0xfe, 65], vec![0xff, 0xfe, 0, 0xd8]] {
            fs::write(&path, bytes).unwrap();
            assert_eq!(
                read_text_preview(&path).unwrap_err().code,
                "invalid_encoding"
            );
        }
        fs::write(&path, [0xff, 0xfe, 0, 0]).unwrap();
        assert_eq!(read_text_preview(&path).unwrap_err().code, "binary_file");
    }

    #[test]
    fn read_text_preview_accepts_large_utf16_terminal_logs() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("large.log");
        let text = "\u{1b}[32mINFO\u{1b}[0m Log output\r\n".repeat(60_000);
        let mut bytes = vec![0xff, 0xfe];
        for unit in text.encode_utf16() {
            bytes.extend(unit.to_le_bytes());
        }
        assert!(bytes.len() > 2 * 1024 * 1024);
        fs::write(&path, bytes).unwrap();
        assert_eq!(read_text_preview(&path).unwrap(), text);
    }

    #[test]
    #[ignore = "Set MYCMD_LOG_TEST_DIR to validate external log fixtures"]
    fn read_text_preview_external_logs() {
        let Ok(directory) = std::env::var("MYCMD_LOG_TEST_DIR") else {
            eprintln!("skipped: set MYCMD_LOG_TEST_DIR to a folder of .log files");
            return;
        };
        let mut count = 0;
        for item in fs::read_dir(directory).unwrap() {
            let path = item.unwrap().path();
            if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("log"))
            {
                let text = read_text_preview(&path)
                    .unwrap_or_else(|e| panic!("{}: {:?}", path.display(), e));
                assert!(!text.is_empty(), "{}", path.display());
                count += 1;
            }
        }
        assert!(count > 0, "No log fixtures found");
    }

    #[test]
    fn read_markdown_image_returns_a_data_url_for_relative_raster_image() {
        let temp = tempfile::tempdir().unwrap();
        let markdown = temp.path().join("README.md");
        let image = temp.path().join("diagram.png");
        fs::write(&markdown, "![diagram](diagram.png)").unwrap();
        fs::write(&image, png()).unwrap();

        let image = read_markdown_image(&markdown, "diagram.png").unwrap();
        assert_eq!((image.width, image.height), (1, 1));
        assert_eq!(
            image.data_url,
            format!("data:image/png;base64,{PNG_BASE64}")
        );
        let json = serde_json::to_value(image).unwrap();
        assert!(json["dataUrl"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png"));
        assert_eq!(json["width"], 1);
        assert_eq!(json["height"], 1);
        assert_eq!(json["frames"], 1);
    }

    #[test]
    fn read_markdown_image_decodes_spaces_in_relative_paths() {
        let temp = tempfile::tempdir().unwrap();
        let markdown = temp.path().join("README.md");
        fs::write(&markdown, "").unwrap();
        fs::write(temp.path().join("my image.jpg"), jpeg_header()).unwrap();

        assert!(read_markdown_image(&markdown, "my%20image.jpg")
            .unwrap()
            .data_url
            .starts_with("data:image/jpeg;base64,"));
    }

    #[test]
    fn read_markdown_image_rejects_remote_sources_and_non_images() {
        let temp = tempfile::tempdir().unwrap();
        let markdown = temp.path().join("README.md");
        fs::write(&markdown, "").unwrap();
        let remote_error = read_markdown_image(&markdown, "https://example.com/a.png").unwrap_err();
        assert_eq!(remote_error.code, "invalid_image_path");

        fs::write(temp.path().join("page.html"), "<script>alert(1)</script>").unwrap();
        let file_error = read_markdown_image(&markdown, "page.html").unwrap_err();
        assert_eq!(file_error.code, "unsupported_image");
    }

    #[test]
    fn read_markdown_image_rejects_large_images() {
        let temp = tempfile::tempdir().unwrap();
        let markdown = temp.path().join("README.md");
        fs::write(&markdown, "").unwrap();
        let file = fs::File::create(temp.path().join("large.png")).unwrap();
        file.set_len(MAX_IMAGE_PREVIEW_BYTES + 1).unwrap();

        let error = read_markdown_image(&markdown, "large.png").unwrap_err();
        assert_eq!(error.code, "image_too_large");
    }

    #[test]
    fn read_image_preview_returns_a_data_url_for_raster_images() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("picture.jpg");
        fs::write(&path, jpeg_header()).unwrap();

        assert_eq!(
            read_image_preview(&path).unwrap(),
            format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg_header()))
        );
    }

    #[test]
    fn heic_preview_reads_valid_hevc_images_and_preserves_safety_limits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.HEIC");
        let content = STANDARD
            .decode(include_str!("../../src/test/fixtures/heic.base64").trim())
            .unwrap();
        fs::write(&path, &content).unwrap();
        assert_eq!(
            read_image_preview(&path).unwrap(),
            format!("data:image/heic;base64,{}", STANDARD.encode(&content))
        );
        let heif = dir.path().join("photo.heif");
        fs::write(&heif, &content).unwrap();
        assert!(read_image_preview(&heif)
            .unwrap()
            .starts_with("data:image/heif;base64,"));
        let mut oversized = content.clone();
        let ispe = oversized
            .windows(4)
            .position(|bytes| bytes == b"ispe")
            .unwrap();
        oversized[ispe + 8..ispe + 12].copy_from_slice(&16_385u32.to_be_bytes());
        fs::write(&path, oversized).unwrap();
        assert_eq!(
            read_image_preview(&path).unwrap_err().code,
            "image_too_large"
        );
        for offset in [8, 20] {
            let mut sequence = content.clone();
            sequence[offset..offset + 4].copy_from_slice(b"msf1");
            fs::write(&path, sequence).unwrap();
            assert_eq!(
                read_image_preview(&path).unwrap_err().code,
                "unsupported_image"
            );
        }
        fs::write(&path, b"not an image").unwrap();
        assert_eq!(read_image_preview(&path).unwrap_err().code, "invalid_image");
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_IMAGE_PREVIEW_BYTES + 1)
            .unwrap();
        assert_eq!(
            read_image_preview(&path).unwrap_err().code,
            "image_too_large"
        );
    }

    #[test]
    fn read_image_preview_rejects_unsupported_types_and_large_images() {
        let temp = tempfile::tempdir().unwrap();
        let svg = temp.path().join("picture.svg");
        fs::write(&svg, "<svg></svg>").unwrap();
        assert_eq!(
            read_image_preview(&svg).unwrap_err().code,
            "unsupported_image"
        );

        let large = temp.path().join("large.png");
        let file = fs::File::create(&large).unwrap();
        file.set_len(MAX_IMAGE_PREVIEW_BYTES + 1).unwrap();
        assert_eq!(
            read_image_preview(&large).unwrap_err().code,
            "image_too_large"
        );
    }
}
