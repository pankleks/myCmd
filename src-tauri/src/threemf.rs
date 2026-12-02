//! 3MF models (ZIP packages of XML) for the 3D model viewer.
//!
//! The frontend unpacks and draws the model; this module checks the package
//! first, so a small file cannot make the viewer unpack gigabytes, and reads
//! the picture that slicers save inside the package for the thumbnail grid.
use crate::error::{FsError, Result};
use crate::filesystem::absolute;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{
    fs,
    io::{Read, Seek},
    path::Path,
};

pub const MAX_3MF_PREVIEW_BYTES: u64 = 128 * 1024 * 1024;
/// The viewer allocates the unpacked size declared in the ZIP directory.
const MAX_UNPACKED_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ENTRIES: usize = 10_000;
const MAX_PICTURE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_RELS_BYTES: u64 = 1024 * 1024;
/// Metadata comes before the mesh; this much of the model part is enough.
const MAX_HEAD_BYTES: u64 = 16 * 1024;
/// Programs whose saved pictures are known to be garbage: FreeCAD (at least
/// 1.0 on Linux) writes a noise pattern, so these models are drawn instead.
const BROKEN_PICTURES: [&str; 1] = ["FreeCAD"];
/// Where slicers save pictures besides the one `_rels/.rels` names.
const PICTURE_NAMES: [&str; 3] = [
    "Metadata/thumbnail.png",
    "Metadata/plate_1.png",
    "Auxiliaries/.thumbnails/thumbnail_middle.png",
];

fn invalid() -> FsError {
    FsError::new("invalid_3mf", "This file is not a 3MF model")
}

/// Opens the package; `whole` applies the size limit for reading all of it.
fn open(path: &Path, whole: bool) -> Result<zip::ZipArchive<fs::File>> {
    let path = absolute(path)?;
    let metadata = fs::metadata(&path).map_err(|e| FsError::io(e, &path))?;
    if !metadata.is_file() {
        return Err(FsError::new("not_a_file", "Only files can be previewed"));
    }
    if whole && metadata.len() > MAX_3MF_PREVIEW_BYTES {
        return Err(FsError::new(
            "file_too_large",
            "3MF models larger than 128 MiB cannot be previewed",
        ));
    }
    let file = fs::File::open(&path).map_err(|e| FsError::io(e, &path))?;
    let archive = zip::ZipArchive::new(file).map_err(|_| invalid())?;
    if archive.len() > MAX_ENTRIES {
        return Err(FsError::new(
            "file_too_large",
            "This 3MF model has too many parts to preview",
        ));
    }
    Ok(archive)
}

/// Returns the whole package after checking that it has the parts the viewer
/// needs and does not unpack to more than 512 MiB.
pub fn read_3mf_preview(path: &Path) -> Result<Vec<u8>> {
    check(&mut open(path, true)?, MAX_UNPACKED_BYTES)?;
    let path = absolute(path)?;
    fs::read(&path).map_err(|e| FsError::io(e, &path))
}

fn check<R: Read + Seek>(archive: &mut zip::ZipArchive<R>, max_unpacked: u64) -> Result<()> {
    let mut unpacked = 0u64;
    let mut model = false;
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(|_| invalid())?;
        unpacked = unpacked.saturating_add(entry.size());
        let name = entry.name();
        model |= name
            .strip_prefix("3D/")
            .is_some_and(|rest| !rest.contains('/') && rest.ends_with(".model"));
    }
    if !model || archive.index_for_name("_rels/.rels").is_none() {
        return Err(invalid());
    }
    if unpacked > max_unpacked {
        return Err(FsError::new(
            "file_too_large",
            "3MF models that unpack to more than 512 MiB cannot be previewed",
        ));
    }
    Ok(())
}

/// Returns the picture saved in the package, scaled like other thumbnails.
/// Fails with `no_thumbnail` when there is none, so the caller can draw the model.
/// Only the directory and the picture are read, so large packages work too.
pub fn read_3mf_thumbnail(path: &Path, max_side: u32) -> Result<String> {
    let bytes = saved_picture(path, false)?;
    crate::thumbnails::image_bytes_thumbnail(&bytes, max_side)
}

/// Returns the largest picture saved in the package as a data URL, for the
/// viewer to show when the model itself cannot be shown.
pub fn read_3mf_picture(path: &Path) -> Result<String> {
    let bytes = saved_picture(path, true)?;
    let mime = match image::guess_format(&bytes) {
        Ok(image::ImageFormat::Png) => "image/png",
        Ok(image::ImageFormat::Jpeg) => "image/jpeg",
        Ok(image::ImageFormat::WebP) => "image/webp",
        Ok(image::ImageFormat::Gif) => "image/gif",
        _ => {
            return Err(FsError::new(
                "invalid_image",
                "The picture saved in this 3MF model is not a supported image",
            ))
        }
    };
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

/// Reads the package thumbnail, or with `largest` the biggest known picture
/// (Bambu Studio also saves a larger cover picture).
fn saved_picture(path: &Path, largest: bool) -> Result<Vec<u8>> {
    let mut archive = open(path, false)?;
    let no_picture = || FsError::new("no_thumbnail", "This 3MF model has no usable saved picture");
    if application(&mut archive)
        .is_some_and(|name| BROKEN_PICTURES.iter().any(|app| name.starts_with(app)))
    {
        return Err(no_picture());
    }
    let names = picture_names(&mut archive);
    let name = if largest {
        names
            .into_iter()
            .max_by_key(|name| archive.by_name(name).map(|e| e.size()).unwrap_or(0))
    } else {
        names.into_iter().next()
    }
    .ok_or_else(no_picture)?;
    let mut entry = archive.by_name(&name).map_err(|_| invalid())?;
    if entry.size() > MAX_PICTURE_BYTES {
        return Err(FsError::new(
            "image_too_large",
            "The picture saved in this 3MF model is too large",
        ));
    }
    let mut bytes = Vec::new();
    entry
        .by_ref()
        .take(MAX_PICTURE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid())?;
    Ok(bytes)
}

/// The program that wrote the model, from the `Application` metadata near the
/// start of the root model part.
fn application<R: Read + Seek>(archive: &mut zip::ZipArchive<R>) -> Option<String> {
    let entry = archive.by_name("3D/3dmodel.model").ok()?;
    let mut head = Vec::new();
    entry.take(MAX_HEAD_BYTES).read_to_end(&mut head).ok()?;
    let head = String::from_utf8_lossy(&head);
    let tag = head.split("<metadata").skip(1).find(|tag| {
        attribute(tag.split('>').next().unwrap_or(tag), "name") == Some("Application")
    })?;
    let value = tag.split_once('>')?.1.split('<').next()?;
    Some(value.trim().to_owned())
}

/// Pictures in the package: the one `_rels/.rels` names first, then the
/// usual slicer names.
fn picture_names<R: Read + Seek>(archive: &mut zip::ZipArchive<R>) -> Vec<String> {
    let mut rels = String::new();
    if let Ok(entry) = archive.by_name("_rels/.rels") {
        // A broken relationships part only loses the named picture.
        let _ = entry.take(MAX_RELS_BYTES).read_to_string(&mut rels);
    }
    thumbnail_target(&rels)
        .into_iter()
        .chain(PICTURE_NAMES.map(str::to_owned))
        .filter(|name| archive.index_for_name(name).is_some())
        .collect()
}

/// The target of the package thumbnail relationship, without the leading `/`.
fn thumbnail_target(rels: &str) -> Option<String> {
    rels.split("<Relationship")
        .skip(1)
        .map(|tag| tag.split('>').next().unwrap_or(tag))
        .find(|tag| {
            attribute(tag, "Type").is_some_and(|kind| kind.ends_with("/metadata/thumbnail"))
        })
        .and_then(|tag| attribute(tag, "Target"))
        .map(|target| target.trim_start_matches('/').to_owned())
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(start) = rest.find(name) {
        let before = rest[..start].chars().next_back();
        let after = rest[start + name.len()..].trim_start();
        rest = &rest[start + name.len()..];
        if !before.is_some_and(char::is_whitespace) {
            continue;
        }
        let Some(value) = after.strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start();
        let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        return value[1..].split(quote).next();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};
    use std::io::{Cursor, Write};

    const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
 <Relationship Target="/3D/3dmodel.model" Id="rel-1" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
 <Relationship Target="/Metadata/preview.png" Id="rel-2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail"/>
</Relationships>"#;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        RgbImage::from_pixel(width, height, Rgb([1, 2, 3]))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    fn package(path: &Path, entries: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (name, data) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn preview_needs_a_root_model_and_relationships() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("part.3mf");
        package(
            &path,
            &[
                ("_rels/.rels", RELS.as_bytes()),
                ("3D/3dmodel.model", b"<model/>"),
            ],
        );
        assert_eq!(read_3mf_preview(&path).unwrap(), fs::read(&path).unwrap());

        package(&path, &[("_rels/.rels", RELS.as_bytes())]);
        assert_eq!(read_3mf_preview(&path).unwrap_err().code, "invalid_3mf");
        package(
            &path,
            &[
                ("_rels/.rels", RELS.as_bytes()),
                ("3D/Objects/a.model", b""),
            ],
        );
        assert_eq!(read_3mf_preview(&path).unwrap_err().code, "invalid_3mf");
        fs::write(&path, b"solid not a zip").unwrap();
        assert_eq!(read_3mf_preview(&path).unwrap_err().code, "invalid_3mf");
        assert_eq!(
            read_3mf_preview(temp.path()).unwrap_err().code,
            "not_a_file"
        );
    }

    #[test]
    fn preview_rejects_packages_that_unpack_too_large() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("bomb.3mf");
        // Zeros compress well: the declared unpacked sizes count, not the file size.
        let zeros = vec![0u8; 600];
        package(
            &path,
            &[
                ("_rels/.rels", RELS.as_bytes()),
                ("3D/3dmodel.model", &zeros),
                ("3D/Objects/copy.model", &zeros),
            ],
        );
        assert!(fs::metadata(&path).unwrap().len() < 1000);
        let mut archive = open(&path, true).unwrap();
        let unpacked = 1200 + RELS.len() as u64;
        assert!(check(&mut archive, unpacked).is_ok());
        assert_eq!(
            check(&mut archive, unpacked - 1).unwrap_err().code,
            "file_too_large"
        );
    }

    #[test]
    fn thumbnail_uses_the_picture_named_by_the_package_then_slicer_names() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("part.3mf");
        package(
            &path,
            &[
                ("_rels/.rels", RELS.as_bytes()),
                ("Metadata/plate_1.png", &png(10, 10)),
                ("Metadata/preview.png", &png(800, 400)),
            ],
        );
        let url = read_3mf_thumbnail(&path, 256).unwrap();
        let (_, data) = url.split_once(";base64,").unwrap();
        let image = image::load_from_memory(&STANDARD.decode(data).unwrap()).unwrap();
        assert_eq!((image.width(), image.height()), (256, 128));

        // Bambu Studio: no thumbnail relationship, picture per plate.
        package(&path, &[("Metadata/plate_1.png", &png(10, 10))]);
        assert!(read_3mf_thumbnail(&path, 256).is_ok());

        package(&path, &[("_rels/.rels", RELS.as_bytes())]);
        assert_eq!(
            read_3mf_thumbnail(&path, 256).unwrap_err().code,
            "no_thumbnail"
        );
    }

    #[test]
    fn thumbnail_skips_freecad_pictures_and_ignores_the_whole_file_limit() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("part.3mf");
        let model = |app: &str| {
            format!(
                r#"<?xml version="1.0"?><model unit="millimeter"><metadata name="Title">x</metadata><metadata name="Application">{app}</metadata><resources/></model>"#
            )
        };
        let picture = png(10, 10);
        for (app, drawn) in [
            ("FreeCAD", true),
            ("SolidCraft", false),
            ("BambuStudio-02.06", false),
        ] {
            let model = model(app);
            package(
                &path,
                &[
                    ("_rels/.rels", RELS.as_bytes()),
                    ("3D/3dmodel.model", model.as_bytes()),
                    ("Metadata/preview.png", &picture),
                ],
            );
            assert_eq!(
                read_3mf_thumbnail(&path, 256).err().map(|e| e.code),
                drawn.then(|| "no_thumbnail".to_owned()),
                "{app}"
            );
        }
        // Past the whole-file limit, the saved picture is still read.
        let mut bytes = fs::read(&path).unwrap();
        let padded = temp.path().join("large.3mf");
        // A ZIP is found from its end, so leading padding keeps it readable.
        let mut large = vec![0u8; (MAX_3MF_PREVIEW_BYTES + 1) as usize];
        large.append(&mut bytes);
        fs::write(&padded, large).unwrap();
        assert_eq!(
            read_3mf_preview(&padded).unwrap_err().code,
            "file_too_large"
        );
        assert!(read_3mf_thumbnail(&padded, 256).is_ok());
    }

    #[test]
    fn picture_for_the_viewer_is_the_largest_one_unscaled() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("plate.3mf");
        package(
            &path,
            &[
                ("_rels/.rels", RELS.as_bytes()),
                ("Metadata/preview.png", &png(24, 18)),
                (
                    "Auxiliaries/.thumbnails/thumbnail_middle.png",
                    &png(680, 510),
                ),
            ],
        );
        let url = read_3mf_picture(&path).unwrap();
        let data = url.strip_prefix("data:image/png;base64,").unwrap();
        let image = image::load_from_memory(&STANDARD.decode(data).unwrap()).unwrap();
        assert_eq!((image.width(), image.height()), (680, 510));

        package(&path, &[("Metadata/thumbnail.png", b"not an image")]);
        assert_eq!(read_3mf_picture(&path).unwrap_err().code, "invalid_image");
        package(&path, &[("_rels/.rels", RELS.as_bytes())]);
        assert_eq!(read_3mf_picture(&path).unwrap_err().code, "no_thumbnail");
    }

    #[test]
    fn finds_the_thumbnail_relationship_in_any_attribute_order() {
        assert_eq!(
            thumbnail_target(RELS).as_deref(),
            Some("Metadata/preview.png")
        );
        assert_eq!(
            thumbnail_target(
                "<Relationship Type='http://x/metadata/thumbnail' Target = 'Metadata/t.jpg' />"
            )
            .as_deref(),
            Some("Metadata/t.jpg")
        );
        assert_eq!(
            thumbnail_target(r#"<Relationship Target="/3D/a.model" Type="x/3dmodel"/>"#),
            None
        );
        assert_eq!(thumbnail_target(""), None);
    }
}
