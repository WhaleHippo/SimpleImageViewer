use std::{ffi::OsString, path::Path};

/// Explorer passes the quoted filename as one OS argument. Resolve relative paths
/// using the launching process's directory, also for second-instance forwarding.
pub fn image_argument(args: &[OsString], cwd: &Path) -> Option<String> {
    let value = if args.first().is_some_and(|arg| arg == "--") {
        args.get(1)
    } else {
        args.first()
    }?;
    let path = Path::new(value);
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        cwd.join(path)
    };
    Some(path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_spaces_unicode_and_sender_directory() {
        let base = std::env::temp_dir();
        let args = [OsString::from("사진 폴더/여름 #1.png")];
        assert_eq!(
            image_argument(&args, &base),
            Some(base.join(&args[0]).to_string_lossy().into_owned())
        );
    }

    #[test]
    fn accepts_separator_and_ignores_additional_images() {
        let base = std::env::temp_dir();
        let args = ["--", "one.png", "two.jpg"].map(OsString::from);
        assert_eq!(
            image_argument(&args, &base),
            Some(base.join("one.png").to_string_lossy().into_owned())
        );
        assert_eq!(image_argument(&[], &base), None);
        assert_eq!(image_argument(&[OsString::from("--")], &base), None);
    }

    #[test]
    fn absolute_filename_is_not_relative_to_receiver_directory() {
        let image = std::env::temp_dir()
            .join("another folder")
            .join("사진 #2.webp");
        let receiver = std::env::temp_dir().join("viewer executable");
        assert_eq!(
            image_argument(&[image.as_os_str().to_owned()], &receiver),
            Some(image.to_string_lossy().into_owned())
        );
    }

    #[test]
    fn filename_that_starts_with_hyphens_is_not_a_switch() {
        let base = std::env::temp_dir();
        assert_eq!(
            image_argument(&[OsString::from("--photo.png")], &base),
            Some(base.join("--photo.png").to_string_lossy().into_owned())
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_drive_unc_and_extended_paths_are_preserved() {
        for filename in [
            r"C:\사진 폴더\image 1.jpg",
            r"\\server\share\사진 폴더\image 1.png",
            r"\\?\C:\사진 폴더\image 1.webp",
            r"\\?\UNC\server\share\사진 폴더\image 1.bmp",
        ] {
            assert_eq!(
                image_argument(&[OsString::from(filename)], Path::new(r"D:\viewer")),
                Some(filename.to_owned())
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_root_relative_path_uses_sender_drive() {
        assert_eq!(
            image_argument(
                &[OsString::from(r"\photos\image.png")],
                Path::new(r"D:\sender")
            ),
            Some(r"D:\photos\image.png".to_owned())
        );
    }
}
