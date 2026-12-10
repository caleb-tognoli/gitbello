//! Open in ▸'s apps, asked of the real OS. Windows always has apps for
//! `.txt`; a macOS or Linux build machine may have none, so there only
//! the contract is checked (the XDG lookup itself is tested on a built
//! tree in `open_with::xdg`).

#[cfg(windows)]
mod windows {
    use gitbello_core::open_with::{apps_for, open_with, AppIcon, OpenWithError};
    use std::path::{Path, PathBuf};

    fn icon_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("gitbello öpen-with {name} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn assert_png(icon: &AppIcon) {
        for (file, size) in [(&icon.px16, 16u32), (&icon.px32, 32)] {
            let bytes = std::fs::read(file).expect("the icon file");
            assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "{}", file.display());
            assert_eq!(&bytes[16..20], &size.to_be_bytes());
            assert_eq!(&bytes[20..24], &size.to_be_bytes());
        }
    }

    /// Every Windows install opens `.txt` with something (Notepad unless
    /// the user picked another), with an icon; the file need not exist.
    #[test]
    fn a_text_file_has_a_default_app_with_an_icon() {
        let dir = icon_dir("txt");
        let apps = apps_for(Path::new(r"C:\no such folder\notes.TXT"), Some(&dir));
        let default = apps.default.expect("a default app for .txt");
        assert!(!default.name.is_empty());
        assert!(!default.id.is_empty());
        assert_png(default.icon.as_ref().expect("the default app's icon"));
        assert!(apps.others.len() <= 5);
        assert!(apps
            .others
            .iter()
            .all(|app| !app.id.eq_ignore_ascii_case(&default.id)));

        // A second lookup reuses the icon files.
        let again = apps_for(Path::new("other.txt"), Some(&dir));
        assert_eq!(again.default.map(|a| a.icon), Some(default.icon));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_unknown_type_or_no_extension_has_no_apps() {
        let apps = apps_for(Path::new("a.gitbello-no-such-type"), None);
        assert_eq!(apps.default, None);
        assert!(apps.others.is_empty());
        let apps = apps_for(Path::new("Makefile-gitbello"), None);
        assert_eq!(apps.default, None);
    }

    #[test]
    fn without_an_icon_dir_no_icons_are_written() {
        let apps = apps_for(Path::new("notes.txt"), None);
        let default = apps.default.expect("a default app for .txt");
        assert_eq!(default.icon, None);
    }

    /// An id no handler has is refused before anything opens.
    #[test]
    fn an_unknown_app_is_not_found() {
        let dir = icon_dir("unknown-app");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("notes.txt");
        std::fs::write(&file, "hi").unwrap();
        let result = open_with(&file, r"C:\gitbello\no-such-app.exe");
        assert!(
            matches!(result, Err(OpenWithError::NotFound(_))),
            "{result:?}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix {
    use gitbello_core::open_with::{apps_for, open_with, OpenWithError, MAX_OTHERS};
    use std::path::Path;

    #[test]
    fn the_answer_keeps_the_contract() {
        let dir =
            std::env::temp_dir().join(format!("gitbello öpen-with unix {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for name in ["notes.txt", "picture.png", "main.rs"] {
            let apps = apps_for(&Path::new("/no such folder").join(name), Some(&dir));
            assert!(apps.others.len() <= MAX_OTHERS, "{name}: {apps:?}");
            for app in apps.default.iter().chain(&apps.others) {
                assert!(!app.name.is_empty(), "{name}: {app:?}");
                assert!(Path::new(&app.id).exists(), "{name}: {app:?}");
                if let Some(icon) = &app.icon {
                    assert!(icon.px16.is_file() && icon.px32.is_file(), "{icon:?}");
                }
            }
            if let Some(default) = &apps.default {
                assert!(apps.others.iter().all(|app| app.id != default.id));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unknown_type_has_no_apps() {
        let apps = apps_for(Path::new("/no such folder/a.gitbello-no-such-type"), None);
        assert_eq!(apps.default, None);
        assert!(apps.others.is_empty());
    }

    #[test]
    fn an_unknown_app_is_not_found() {
        let result = open_with(Path::new("/tmp/a.txt"), "/gitbello/no-such-app.desktop");
        assert!(
            matches!(result, Err(OpenWithError::NotFound(_))),
            "{result:?}"
        );
    }
}
