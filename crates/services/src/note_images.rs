//! Content-addressed local Note images. No uploads and no credential access.
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    path::{Path, PathBuf},
};
pub const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;
fn destination(note: &Path, id: uuid::Uuid, bytes: &[u8]) -> Result<(PathBuf, String), String> {
    if bytes.len() > MAX_IMAGE_BYTES || bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("notes.image.invalid".into());
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 40_000_000 {
        return Err("notes.image.invalid".into());
    }
    let parent = note.parent().ok_or("notes.image.failed")?;
    let relative = format!("turbodbnote-assets/{id}/{:x}.png", Sha256::digest(bytes));
    Ok((parent.join(&relative), relative))
}
pub fn dib_to_bmp(dib: &[u8]) -> Result<Vec<u8>, String> {
    let invalid = || "notes.image.invalid".to_string();
    if dib.len() < 40 || dib.len() > 160 * 1024 * 1024 {
        return Err(invalid());
    }
    let u32_at = |offset| u32::from_le_bytes(dib[offset..offset + 4].try_into().unwrap());
    let header = u32_at(0) as usize;
    if ![40, 108, 124].contains(&header) || dib.len() < header {
        return Err(invalid());
    }
    let width = i32::from_le_bytes(dib[4..8].try_into().unwrap());
    let height = i32::from_le_bytes(dib[8..12].try_into().unwrap());
    let bits = u16::from_le_bytes(dib[14..16].try_into().unwrap());
    let compression = u32_at(16);
    if width <= 0
        || height == 0
        || height == i32::MIN
        || width as u64 * height.unsigned_abs() as u64 > 40_000_000
        || !matches!(bits, 8 | 16 | 24 | 32)
        || !matches!(compression, 0 | 3 | 6)
    {
        return Err(invalid());
    }
    let palette = if bits <= 8 {
        let used = u32_at(32);
        if used == 0 {
            1usize << bits
        } else {
            used as usize
        }
    } else {
        u32_at(32) as usize
    };
    let masks = if header == 40 && compression == 3 {
        12
    } else if header == 40 && compression == 6 {
        16
    } else {
        0
    };
    let offset = header
        .checked_add(masks)
        .and_then(|v| v.checked_add(palette.checked_mul(4)?))
        .ok_or_else(invalid)?;
    let stride = (width as usize * bits as usize).div_ceil(32) * 4;
    let required = offset
        .checked_add(
            stride
                .checked_mul(height.unsigned_abs() as usize)
                .ok_or_else(invalid)?,
        )
        .ok_or_else(invalid)?;
    if required > dib.len() {
        return Err(invalid());
    }
    let mut bmp = Vec::with_capacity(dib.len() + 14);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&((dib.len() + 14) as u32).to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&((offset + 14) as u32).to_le_bytes());
    bmp.extend_from_slice(dib);
    Ok(bmp)
}
pub fn normalize_image(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("notes.image.invalid".into());
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "notes.image.invalid")?;
    let (width, height) = reader
        .into_dimensions()
        .map_err(|_| "notes.image.invalid")?;
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 40_000_000 {
        return Err("notes.image.invalid".into());
    }
    let image = image::load_from_memory(bytes).map_err(|_| "notes.image.invalid")?;
    let mut output = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut output, image::ImageFormat::Png)
        .map_err(|_| "notes.image.invalid")?;
    if output.get_ref().len() > MAX_IMAGE_BYTES {
        return Err("notes.image.invalid".into());
    }
    Ok(output.into_inner())
}
pub fn store_png(note: &Path, id: uuid::Uuid, bytes: &[u8]) -> Result<String, String> {
    let (path, relative) = destination(note, id, bytes)?;
    let parent = path.parent().ok_or("notes.image.failed")?;
    let root = note.parent().ok_or("notes.image.failed")?;
    for folder in [root.join("turbodbnote-assets"), parent.to_path_buf()] {
        if folder.exists()
            && std::fs::symlink_metadata(&folder)
                .map_err(|_| "notes.image.failed")?
                .file_type()
                .is_symlink()
        {
            return Err("notes.image.failed".into());
        }
    }
    std::fs::create_dir_all(parent).map_err(|_| "notes.image.failed")?;
    if path.exists() {
        if std::fs::read(&path).map_err(|_| "notes.image.failed")? != bytes {
            return Err("notes.image.failed".into());
        }
        return Ok(relative);
    }
    let mut temporary =
        tempfile::NamedTempFile::new_in(parent).map_err(|_| "notes.image.failed")?;
    temporary
        .write_all(bytes)
        .map_err(|_| "notes.image.failed")?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|_| "notes.image.failed")?;
    temporary
        .persist_noclobber(&path)
        .map_err(|_| "notes.image.failed")?;
    Ok(relative)
}
pub fn render_markdown(note: &Path, source: &str) -> String {
    let Some(parent) = note.parent() else {
        return source.into();
    };
    source
        .split("](turbodbnote-assets/")
        .enumerate()
        .map(|(i, part)| {
            if i == 0 {
                return part.to_string();
            }
            let Some(end) = part.find(')') else {
                return format!("](turbodbnote-assets/{part}");
            };
            let relative = &part[..end];
            if relative
                .split('/')
                .any(|p| p == ".." || p.contains(['\\', ':']))
            {
                return format!("](turbodbnote-assets/{part}");
            }
            let path = parent.join("turbodbnote-assets").join(relative);
            format!(
                "](file:///{}){}",
                path.to_string_lossy()
                    .replace('\\', "/")
                    .replace('%', "%25")
                    .replace('(', "%28")
                    .replace(')', "%29")
                    .replace('#', "%23")
                    .replace(' ', "%20"),
                &part[end + 1..]
            )
        })
        .collect()
}

pub fn copy_resources(from: &Path, to: &Path, note: &turbodbn_core::Note) -> Result<(), String> {
    if from.parent() == to.parent() {
        return Ok(());
    }
    for cell in &note.cells {
        if let turbodbn_core::CellContent::Markdown { source } = &cell.content {
            for part in source.split("](turbodbnote-assets/").skip(1) {
                let relative = part.split(')').next().ok_or("notes.image.failed")?;
                let Some((directory, file)) = relative.split_once('/') else {
                    return Err("notes.image.failed".into());
                };
                let id = uuid::Uuid::parse_str(directory).map_err(|_| "notes.image.failed")?;
                if file.len() != 68
                    || !file.ends_with(".png")
                    || !file[..64].bytes().all(|b| b.is_ascii_hexdigit())
                {
                    return Err("notes.image.failed".into());
                }
                let path = from
                    .parent()
                    .ok_or("notes.image.failed")?
                    .join("turbodbnote-assets")
                    .join(relative);
                let metadata = std::fs::metadata(&path).map_err(|_| "notes.image.failed")?;
                if metadata.len() > MAX_IMAGE_BYTES as u64 {
                    return Err("notes.image.invalid".into());
                }
                let bytes = std::fs::read(path).map_err(|_| "notes.image.failed")?;
                let stored = store_png(to, id, &bytes)?;
                if stored != format!("turbodbnote-assets/{relative}") {
                    return Err("notes.image.failed".into());
                }
            }
        }
    }
    Ok(())
}
pub fn attachments(note: &Path, source: &str) -> Vec<PathBuf> {
    let Some(parent) = note.parent() else {
        return vec![];
    };
    source
        .split("](turbodbnote-assets/")
        .skip(1)
        .filter_map(|part| {
            let reference = part.split(')').next()?;
            let (id, file) = reference.split_once('/')?;
            uuid::Uuid::parse_str(id).ok()?;
            if file.len() != 68
                || !file.ends_with(".png")
                || !file[..64].bytes().all(|b| b.is_ascii_hexdigit())
            {
                return None;
            }
            Some(parent.join("turbodbnote-assets").join(reference))
        })
        .take(128)
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn dibv5_masks_preserve_alpha() {
        let mut dib = vec![0u8; 124];
        dib[..4].copy_from_slice(&124u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib[8..12].copy_from_slice(&(-1i32).to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib[16..20].copy_from_slice(&3u32.to_le_bytes());
        for (offset, mask) in [
            (40, 0x00ff0000u32),
            (44, 0x0000ff00),
            (48, 0x000000ff),
            (52, 0xff000000),
        ] {
            dib[offset..offset + 4].copy_from_slice(&mask.to_le_bytes());
        }
        dib.extend([5, 10, 20, 128]);
        let bmp = super::dib_to_bmp(&dib).unwrap();
        let image = image::load_from_memory(&bmp).unwrap().to_rgba8();
        assert_eq!(image.get_pixel(0, 0).0, [20, 10, 5, 128]);
    }
    #[test]
    fn dib_padding_and_top_down_rows_keep_colors() {
        for height in [2i32, -2i32] {
            let mut dib = vec![0u8; 40];
            dib[..4].copy_from_slice(&40u32.to_le_bytes());
            dib[4..8].copy_from_slice(&1i32.to_le_bytes());
            dib[8..12].copy_from_slice(&height.to_le_bytes());
            dib[12..14].copy_from_slice(&1u16.to_le_bytes());
            dib[14..16].copy_from_slice(&24u16.to_le_bytes());
            let red = [0, 0, 255, 0];
            let blue = [255, 0, 0, 0];
            if height > 0 {
                dib.extend(blue);
                dib.extend(red);
            } else {
                dib.extend(red);
                dib.extend(blue);
            }
            let bmp = super::dib_to_bmp(&dib).unwrap();
            let rgba = image::load_from_memory(&bmp).unwrap().to_rgba8();
            assert_eq!(rgba.get_pixel(0, 0).0, [255, 0, 0, 255]);
            assert_eq!(rgba.get_pixel(0, 1).0, [0, 0, 255, 255]);
            dib.truncate(41);
            assert!(super::dib_to_bmp(&dib).is_err());
        }
    }
    #[test]
    fn bitmap_and_png_normalize_without_losing_pixels() {
        let image = image::DynamicImage::new_rgb8(3, 2);
        for format in [image::ImageFormat::Bmp, image::ImageFormat::Png] {
            let mut bytes = std::io::Cursor::new(Vec::new());
            image.write_to(&mut bytes, format).unwrap();
            let png = super::normalize_image(bytes.get_ref()).unwrap();
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
            let decoded = image::load_from_memory(&png).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (3, 2));
        }
        assert!(super::normalize_image(b"not an image").is_err());
    }
    #[test]
    fn png_limits_dedup_and_relative_rendering() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("sample.note");
        let id = uuid::Uuid::new_v4();
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend([0u8; 8]);
        bytes.extend(2u32.to_be_bytes());
        bytes.extend(2u32.to_be_bytes());
        let path = super::store_png(&note, id, &bytes).unwrap();
        assert_eq!(path, super::store_png(&note, id, &bytes).unwrap());
        let rendered = super::render_markdown(&note, &format!("![x]({path}) next"));
        assert!(rendered.ends_with(".png) next"));
        assert!(rendered.contains("file:///"));
        assert!(super::store_png(&note, id, b"invalid").is_err());
        let target_dir = tempfile::tempdir().unwrap();
        let target = target_dir.path().join("copy.note");
        let mut document = turbodbn_core::Note::new("image");
        document.cells.push(turbodbn_core::Cell::new(
            "",
            turbodbn_core::CellContent::Markdown {
                source: format!("![x]({path})"),
            },
        ));
        super::copy_resources(&note, &target, &document).unwrap();
        assert_eq!(std::fs::read(target_dir.path().join(&path)).unwrap(), bytes);
    }
}
