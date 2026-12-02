//! Filesystem and image decoding, kept independent from the desktop runtime.
//!
//! Images are read only. Animations and multipage images display their first frame.
//! Every codec is compiled into the executable; no external image codec DLL is used.

use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageReader, Limits};
use serde::Serialize;
use std::{
    cmp::Ordering,
    fs::{self, File},
    io::BufReader,
    path::{Path, PathBuf},
};
use thiserror::Error;

const EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jfif", "png", "webp", "gif", "bmp", "ico", "tif", "tiff", "tga", "pnm", "ppm",
    "pgm", "pbm", "pam", "qoi", "dds", "hdr", "ff", "farbfeld",
];

/// Limit encoded input independently of the decoder's allocation limits.
pub const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_DIMENSION: u32 = 32_768;
pub const MAX_PIXELS: u64 = 64 * 1024 * 1024;
pub const MAX_DECODED_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum ViewerError {
    #[error("파일을 읽을 수 없습니다: {0}")]
    Io(#[from] std::io::Error),
    #[error("지원하지 않는 이미지 확장자입니다: {0}")]
    UnsupportedExtension(String),
    #[error("이미지 파일을 선택해 주세요: {0}")]
    NotAFile(String),
    #[error("경로를 표시할 수 없습니다: {0:?}")]
    InvalidPath(PathBuf),
    #[error("선택한 이미지가 폴더에서 사라졌습니다.")]
    MissingSelection,
    #[error(
        "이미지가 너무 큽니다. 파일은 256 MiB, 한 변은 32,768 픽셀, 전체는 약 6,700만 픽셀 이하만 열 수 있습니다."
    )]
    ImageTooLarge,
    #[error("이미지를 해석할 수 없습니다: {0}")]
    Decode(#[from] image::ImageError),
}

pub fn supported_extensions() -> &'static [&'static str] {
    EXTENSIONS
}

pub fn is_supported(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ImageEntry {
    pub path: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Gallery {
    pub directory: String,
    pub files: Vec<ImageEntry>,
    pub index: usize,
}

impl Gallery {
    /// Enumerate regular images in the chosen file's directory, without recursion.
    /// A user-selected symlink resolves to the target directory. Symlinks encountered
    /// during enumeration are skipped, so traversal cannot escape that directory.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ViewerError> {
        let selected = fs::canonicalize(path)?;
        if !selected.is_file() {
            return Err(ViewerError::NotAFile(selected.display().to_string()));
        }
        if !is_supported(&selected) {
            return Err(ViewerError::UnsupportedExtension(
                selected.display().to_string(),
            ));
        }
        let directory = selected.parent().ok_or(ViewerError::MissingSelection)?;
        let selected_text = path_text(&selected)?;
        let mut files = Vec::new();
        for entry in fs::read_dir(directory)? {
            // An unrelated inaccessible/deleted entry must not prevent opening a photo.
            let Ok(entry) = entry else { continue };
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_file() || !is_supported(&entry.path()) {
                continue;
            }
            let Ok(canonical) = fs::canonicalize(entry.path()) else {
                continue;
            };
            if canonical.parent() != Some(directory) {
                continue;
            }
            let (Ok(path), Some(name)) = (
                path_text(&canonical),
                entry.file_name().to_str().map(str::to_owned),
            ) else {
                continue;
            };
            files.push(ImageEntry { path, name });
        }
        files.sort_by(|a, b| natural_cmp(&a.name, &b.name));
        let index = files
            .iter()
            .position(|file| file.path == selected_text)
            .ok_or(ViewerError::MissingSelection)?;
        Ok(Self {
            directory: path_text(directory)?,
            files,
            index,
        })
    }
}

fn path_text(path: &Path) -> Result<String, ViewerError> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| ViewerError::InvalidPath(path.to_owned()))
}

/// Case-insensitive natural order, without converting digit runs into integers.
/// Thus even filenames containing hundreds of digits have deterministic ordering.
fn natural_cmp(left: &str, right: &str) -> Ordering {
    let lower_left = left.to_lowercase();
    let lower_right = right.to_lowercase();
    let (a, b) = (lower_left.as_bytes(), lower_right.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        let ordering = if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (start_i, start_j) = (i, j);
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let (mut significant_i, mut significant_j) = (start_i, start_j);
            while significant_i < i && a[significant_i] == b'0' {
                significant_i += 1;
            }
            while significant_j < j && b[significant_j] == b'0' {
                significant_j += 1;
            }
            (i - significant_i)
                .cmp(&(j - significant_j))
                .then_with(|| a[significant_i..i].cmp(&b[significant_j..j]))
                .then_with(|| (i - start_i).cmp(&(j - start_j)))
        } else {
            let ordering = a[i].cmp(&b[j]);
            i += 1;
            j += 1;
            ordering
        };
        if ordering != Ordering::Equal {
            return ordering;
        }
    }
    (a.len() - i)
        .cmp(&(b.len() - j))
        .then_with(|| left.cmp(right))
}

/// Decode the first frame and return a display-ready PNG, applying EXIF orientation.
/// The byte, pixel, and dimension checks happen before allocating decoded pixels.
/// Decoder intermediate-memory limits are best effort, not a global process memory cap.
pub fn decode_image(path: &Path) -> Result<Vec<u8>, ViewerError> {
    if !is_supported(path) {
        return Err(ViewerError::UnsupportedExtension(
            path.display().to_string(),
        ));
    }
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(ViewerError::NotAFile(path.display().to_string()));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(ViewerError::ImageTooLarge);
    }
    let mut reader = ImageReader::new(BufReader::new(file));
    // TGA has no reliable magic signature, so retain the extension as a fallback.
    if let Some(extension) = path.extension().and_then(|extension| extension.to_str()) {
        let format = match extension.to_ascii_lowercase().as_str() {
            "farbfeld" | "ff" => Some(image::ImageFormat::Farbfeld),
            extension => image::ImageFormat::from_extension(extension),
        };
        if let Some(format) = format {
            reader.set_format(format);
        }
    }
    let mut reader = reader.with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS
        || decoder.total_bytes() > MAX_DECODED_BYTES
    {
        return Err(ViewerError::ImageTooLarge);
    }
    let orientation = decoder.orientation()?;
    let mut decoded = DynamicImage::from_decoder(decoder)?;
    decoded.apply_orientation(orientation);
    let rgba = decoded.into_rgba8();
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut bytes,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Adaptive,
    )
    .write_image(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order_handles_numeric_runs_and_leading_zeroes() {
        let mut names = [
            "image10.png",
            "IMAGE2.png",
            "image1.png",
            "image02.png",
            "image000.png",
            "image0.png",
        ];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            [
                "image0.png",
                "image000.png",
                "image1.png",
                "IMAGE2.png",
                "image02.png",
                "image10.png"
            ]
        );
        assert_eq!(
            natural_cmp(
                "a999999999999999999999999.jpg",
                "a1000000000000000000000000.jpg"
            ),
            Ordering::Less
        );
    }
}
