use image::{DynamicImage, ImageBuffer, ImageFormat, Rgb, Rgba};
use std::{
    fs,
    io::{Cursor, Write},
    path::Path,
};
use tempfile::tempdir;
use viewer_core::{Gallery, MAX_DIMENSION, MAX_FILE_BYTES, ViewerError, decode_image};

fn rgb_image() -> DynamicImage {
    DynamicImage::ImageRgb8(ImageBuffer::from_fn(4, 3, |x, y| {
        Rgb([x as u8 * 60, y as u8 * 80, 100])
    }))
}

fn write_format(path: &Path, format: ImageFormat) {
    let source = match format {
        ImageFormat::Ico | ImageFormat::WebP | ImageFormat::Gif => {
            DynamicImage::ImageRgba8(ImageBuffer::from_pixel(4, 3, Rgba([40, 80, 120, 255])))
        }
        ImageFormat::Farbfeld => DynamicImage::ImageRgba16(ImageBuffer::from_pixel(
            4,
            3,
            Rgba([4_000, 8_000, 12_000, 65_535]),
        )),
        _ => rgb_image(),
    };
    source.save_with_format(path, format).unwrap();
}

#[test]
fn common_formats_and_aliases_decode_to_rgba8() {
    let directory = tempdir().unwrap();
    let formats = [
        ("jpg", ImageFormat::Jpeg),
        ("jpeg", ImageFormat::Jpeg),
        ("jfif", ImageFormat::Jpeg),
        ("png", ImageFormat::Png),
        ("webp", ImageFormat::WebP),
        ("gif", ImageFormat::Gif),
        ("bmp", ImageFormat::Bmp),
        ("ico", ImageFormat::Ico),
        ("tif", ImageFormat::Tiff),
        ("tiff", ImageFormat::Tiff),
        ("tga", ImageFormat::Tga),
        ("qoi", ImageFormat::Qoi),
        ("ff", ImageFormat::Farbfeld),
        ("farbfeld", ImageFormat::Farbfeld),
    ];
    for (extension, format) in formats {
        let path = directory.path().join(format!("한글 이름.{extension}"));
        write_format(&path, format);
        let decoded = decode_image(&path).unwrap_or_else(|error| panic!("{extension}: {error}"));
        assert_eq!((decoded.width, decoded.height), (4, 3), "{extension}");
        assert_eq!(decoded.pixels.len(), 4 * 3 * 4, "{extension}");
        assert!(
            decoded.pixels.chunks_exact(4).all(|pixel| pixel[3] == 255),
            "{extension}"
        );
    }
}

#[test]
fn netpbm_variants_are_decoded() {
    let directory = tempdir().unwrap();
    let images: &[(&str, &[u8])] = &[
        ("pbm", b"P1\n2 1\n0 1\n"),
        ("pgm", b"P2\n2 1\n255\n0 255\n"),
        ("ppm", b"P3\n2 1\n255\n255 0 0 0 255 0\n"),
        ("pnm", b"P6\n2 1\n255\n\xff\x00\x00\x00\xff\x00"),
        ("pam", b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n\xff\x00\x00\xff\x00\xff\x00\xff"),
    ];
    for (extension, bytes) in images {
        let path = directory.path().join(format!("image.{extension}"));
        fs::write(&path, bytes).unwrap();
        let decoded = decode_image(&path).unwrap_or_else(|error| panic!("{extension}: {error}"));
        assert_eq!((decoded.width, decoded.height), (2, 1));
        assert_eq!(decoded.pixels.len(), 2 * 4);
    }
}

#[test]
fn radiance_hdr_decodes() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("image.hdr");
    let mut file = fs::File::create(&path).unwrap();
    image::codecs::hdr::HdrEncoder::new(&mut file)
        .encode(&[Rgb([0.1, 0.2, 0.3]); 12], 4, 3)
        .unwrap();
    file.flush().unwrap();
    let decoded = decode_image(&path).unwrap();
    assert_eq!((decoded.width, decoded.height), (4, 3));
    assert_eq!(decoded.pixels.len(), 4 * 3 * 4);
}

#[test]
fn dxt1_dds_decodes() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("image.dds");
    // DDS header followed by one 4x4 BC1/DXT1 block, with red endpoint selected.
    let mut bytes = b"DDS ".to_vec();
    for value in [124_u32, 0x81007, 4, 4, 8, 0, 0] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend([0_u8; 44]);
    for value in [32_u32, 4] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(b"DXT1");
    bytes.extend([0_u8; 20]);
    for value in [0x1000_u32, 0, 0, 0, 0] {
        bytes.extend(value.to_le_bytes());
    }
    assert_eq!(bytes.len(), 128);
    bytes.extend([0x00, 0xf8, 0, 0, 0, 0, 0, 0]);
    fs::write(&path, bytes).unwrap();
    let decoded = decode_image(&path).unwrap();
    assert_eq!((decoded.width, decoded.height), (4, 4));
    assert_eq!(decoded.pixels.len(), 4 * 4 * 4);
    assert!(
        decoded
            .pixels
            .chunks_exact(4)
            .all(|pixel| pixel == [255, 0, 0, 255])
    );
}

#[test]
fn exif_orientation_rotates_jpeg() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("portrait.jpg");
    let mut jpeg = Cursor::new(Vec::new());
    rgb_image().write_to(&mut jpeg, ImageFormat::Jpeg).unwrap();
    let jpeg = jpeg.into_inner();
    let unrotated = image::load_from_memory(&jpeg).unwrap().into_rgba8();
    let exif = b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let mut oriented = jpeg[..2].to_vec();
    oriented.extend([0xff, 0xe1]);
    oriented.extend(((exif.len() + 2) as u16).to_be_bytes());
    oriented.extend(exif);
    oriented.extend(&jpeg[2..]);
    fs::write(&path, oriented).unwrap();
    let decoded = decode_image(&path).unwrap();
    assert_eq!((decoded.width, decoded.height), (3, 4));
    assert_eq!(decoded.pixels.len(), 3 * 4 * 4);
    // EXIF orientation 6 is a clockwise quarter-turn. Verify pixel placement,
    // not only swapped dimensions, using the same JPEG's unrotated pixels.
    for y in 0..decoded.height {
        for x in 0..decoded.width {
            let offset = ((y * decoded.width + x) * 4) as usize;
            assert_eq!(
                decoded.pixels[offset..offset + 4],
                unrotated.get_pixel(y, unrotated.height() - 1 - x).0,
            );
        }
    }
}

#[test]
fn gallery_is_nonrecursive_case_insensitive_and_naturally_sorted() {
    let directory = tempdir().unwrap();
    for filename in [
        "사진 10.JPG",
        "사진 2.png",
        "사진 1.webp",
        "readme.txt",
        "unsupported.svg",
    ] {
        fs::write(directory.path().join(filename), b"placeholder").unwrap();
    }
    fs::create_dir(directory.path().join("nested.png")).unwrap();
    fs::write(
        directory.path().join("nested.png/hidden.jpg"),
        b"placeholder",
    )
    .unwrap();
    let gallery = Gallery::open(directory.path().join("사진 2.png")).unwrap();
    assert_eq!(
        gallery
            .files
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        ["사진 1.webp", "사진 2.png", "사진 10.JPG"]
    );
    assert_eq!(gallery.index, 1);
    assert_eq!(
        gallery.directory,
        fs::canonicalize(directory.path())
            .unwrap()
            .to_str()
            .unwrap()
    );
    assert_eq!(
        gallery.files[1].path,
        fs::canonicalize(directory.path().join("사진 2.png"))
            .unwrap()
            .to_str()
            .unwrap()
    );
}

#[cfg(unix)]
#[test]
fn gallery_does_not_follow_symlinks_to_another_directory() {
    let directory = tempdir().unwrap();
    let outside = tempdir().unwrap();
    let selected = directory.path().join("selected.png");
    fs::write(&selected, b"placeholder").unwrap();
    let target = outside.path().join("other.png");
    fs::write(&target, b"placeholder").unwrap();
    std::os::unix::fs::symlink(&target, directory.path().join("link.png")).unwrap();
    let gallery = Gallery::open(&selected).unwrap();
    assert_eq!(gallery.files.len(), 1);
    assert_eq!(gallery.files[0].name, "selected.png");
}

#[test]
fn corrupt_unsupported_and_missing_inputs_return_errors() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("broken.png");
    fs::write(&path, b"not an image").unwrap();
    assert!(matches!(decode_image(&path), Err(ViewerError::Decode(_))));
    let unsupported = directory.path().join("image.svg");
    fs::write(&unsupported, b"<svg/>").unwrap();
    assert!(matches!(
        Gallery::open(&unsupported),
        Err(ViewerError::UnsupportedExtension(_))
    ));
    assert!(matches!(
        decode_image(&unsupported),
        Err(ViewerError::UnsupportedExtension(_))
    ));
    assert!(matches!(
        Gallery::open(directory.path()),
        Err(ViewerError::NotAFile(_))
    ));
    assert!(matches!(
        Gallery::open(directory.path().join("absent.jpg")),
        Err(ViewerError::Io(_))
    ));
}

#[test]
fn oversized_inputs_are_rejected_before_pixel_allocation() {
    let directory = tempdir().unwrap();
    let oversized_file = directory.path().join("large.png");
    fs::File::create(&oversized_file)
        .unwrap()
        .set_len(MAX_FILE_BYTES + 1)
        .unwrap();
    assert!(matches!(
        decode_image(&oversized_file),
        Err(ViewerError::ImageTooLarge)
    ));
    let oversized_dimensions = directory.path().join("wide.ff");
    let mut header = b"farbfeld".to_vec();
    header.extend((MAX_DIMENSION + 1).to_be_bytes());
    header.extend(1_u32.to_be_bytes());
    fs::write(&oversized_dimensions, header).unwrap();
    assert!(matches!(
        decode_image(&oversized_dimensions),
        Err(ViewerError::Decode(image::ImageError::Limits(_)))
    ));
    let oversized_pixels = directory.path().join("pixels.ff");
    let mut header = b"farbfeld".to_vec();
    header.extend(16_384_u32.to_be_bytes());
    header.extend(8_192_u32.to_be_bytes());
    fs::write(&oversized_pixels, header).unwrap();
    assert!(matches!(
        decode_image(&oversized_pixels),
        Err(ViewerError::ImageTooLarge)
    ));
}

#[test]
fn alpha_is_preserved_when_decoding_uppercase_extension() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("transparent.PNG");
    let source = ImageBuffer::from_fn(3, 2, |x, _| Rgba([20_u8, 40, 60, x as u8 * 100]));
    source.save_with_format(&path, ImageFormat::Png).unwrap();
    let result = decode_image(&path).unwrap();
    assert_eq!((result.width, result.height), source.dimensions());
    assert_eq!(result.pixels, source.into_raw());
}
