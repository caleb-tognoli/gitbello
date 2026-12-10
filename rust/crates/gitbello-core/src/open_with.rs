//! Open in ▸'s apps (ARCHITECTURE §3.11): the default app and the other
//! apps the OS lists for a file's type, each with its name, an id to open
//! the file with and its icon files; opening a file with one of
//! them; and Other app…, which is the OS's own dialog on Windows and a
//! picked app elsewhere.
//!
//! Every call blocks (COM, Launch Services, the XDG files, icon files):
//! run it on a worker.
//! The OS decides which apps show; gitbello keeps no list of its own.
//! Windows is in `open_with/windows.rs`, macOS in `open_with/macos.rs`
//! and Linux in `open_with/linux.rs` over the XDG files of
//! `open_with/xdg.rs`.

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use sha2::{Digest, Sha256};
use thiserror::Error;

/// At most this many apps besides the default.
pub const MAX_OTHERS: usize = 5;

/// An app that can open a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// What [`open_with`] takes: on Windows the handler's name (an
    /// executable's path, or a name for a packaged app), on macOS the
    /// `.app` bundle's path, on Linux the desktop file's path.
    pub id: String,
    /// The app's name as the OS shows it ("Notepad").
    pub name: String,
    /// `None` when the OS has no icon for it, or it could not be written.
    pub icon: Option<AppIcon>,
}

/// An app's icon as files in the icon cache, for 16 and 32 px: PNGs of
/// exactly that size on Windows and macOS; on Linux the icon theme's own
/// files copied as they are, PNG or SVG and about that size, so load
/// them by extension and draw them at 16 px.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppIcon {
    pub px16: PathBuf,
    pub px32: PathBuf,
}

/// The apps for a file's type.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Apps {
    /// `None` when the type has no default app (an unknown extension).
    pub default: Option<App>,
    /// Up to [`MAX_OTHERS`] other apps the OS recommends for the type, in
    /// its order, without the default.
    pub others: Vec<App>,
}

/// What Other app… does on this platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OtherApp {
    /// The OS has its own dialog: call [`open_with_other`].
    SystemDialog,
    /// Pick an app in a file dialog opened in `start_dir`, then call
    /// [`open_with_picked`].
    PickApp { start_dir: PathBuf },
}

#[derive(Debug, Error)]
pub enum OpenWithError {
    #[error("not supported on this system")]
    Unsupported,
    #[error("`{0}` is no longer listed for this file type")]
    NotFound(String),
    #[error("{call} failed (0x{code:08x})")]
    Os { call: &'static str, code: u32 },
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// The default app and the others for `path`'s type, with their icons
/// written under `icon_dir` (no icons without it). Goes by the name on
/// Windows and Linux and by an empty stand-in on macOS, so `path` need
/// not exist. Never fails: what cannot be read
/// is left out.
pub fn apps_for(path: &Path, icon_dir: Option<&Path>) -> Apps {
    imp::apps_for(path, icon_dir)
}

/// Opens `path` with the app whose [`App::id`] is `app_id`.
pub fn open_with(path: &Path, app_id: &str) -> Result<(), OpenWithError> {
    imp::open_with(path, app_id)
}

/// What Other app… does here.
pub fn other_app() -> OtherApp {
    imp::other_app()
}

/// Windows: shows "How do you want to open this file?" (Just once /
/// Always) over `parent_window` (an HWND, 0 for none) and opens `path`
/// with the app picked. Blocks until the dialog closes; Cancel is `Ok`.
/// Elsewhere [`OpenWithError::Unsupported`].
pub fn open_with_other(path: &Path, parent_window: i64) -> Result<(), OpenWithError> {
    imp::open_with_other(path, parent_window)
}

/// Opens `path` with the app picked for Other app… ([`OtherApp::PickApp`]).
/// [`OpenWithError::Unsupported`] on Windows, which has its own dialog.
pub fn open_with_picked(path: &Path, app: &Path) -> Result<(), OpenWithError> {
    imp::open_with_picked(path, app)
}

/// Where the apps' icons are cached: `<cache dir>/app-icons`.
pub fn icon_dir() -> Option<PathBuf> {
    crate::paths::cache_dir().map(|dir| dir.join("app-icons"))
}

/// The cache key of an app's icon: its id, where the icon comes from and
/// that file's modification time (so an updated app's icon is read again).
pub fn icon_key(id: &str, source: &str, modified: Option<SystemTime>) -> String {
    let mut hash = Sha256::new();
    hash.update(id.as_bytes());
    hash.update([0]);
    hash.update(source.as_bytes());
    hash.update([0]);
    if let Some(time) = modified.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()) {
        hash.update(time.as_nanos().to_le_bytes());
    }
    hash.finalize()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The icon files of `key` in `dir`.
pub fn icon_files(dir: &Path, key: &str) -> AppIcon {
    AppIcon {
        px16: dir.join(format!("{key}-16.png")),
        px32: dir.join(format!("{key}-32.png")),
    }
}

/// Writes `bytes` to `path` through a temporary file beside it, so a
/// lookup running at the same time never reads half a file.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(
        ".{}-{:?}.tmp",
        std::process::id(),
        std::thread::current().id()
    ));
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// A handler the OS lists for a type, before its icon is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handler {
    pub id: String,
    pub name: String,
    /// Where its icon comes from, as the OS says (`path,index` on Windows).
    pub icon: String,
}

/// What the OS says the type's default is: its app's name and executable.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DefaultInfo {
    pub name: Option<String>,
    pub executable: Option<String>,
}

/// Splits the recommended `handlers` into the default and the others (at
/// most [`MAX_OTHERS`], in order, duplicates dropped). The default is the
/// handler whose id is the default's executable, else whose name is its
/// name; when none is, a handler made from `default` itself (its
/// executable's own icon). Windows' answer for an unknown type, "Pick an
/// application" (`OpenWith.exe`), is no default.
pub fn split_default(
    default: &DefaultInfo,
    handlers: Vec<Handler>,
) -> (Option<Handler>, Vec<Handler>) {
    let picker = default
        .executable
        .as_deref()
        .is_some_and(is_open_with_picker);
    let executable = default.executable.as_deref().filter(|_| !picker);
    let name = default.name.as_deref().filter(|_| !picker);
    let mut seen: Vec<String> = Vec::new();
    let mut unique = Vec::new();
    for handler in handlers {
        let key = handler.id.to_lowercase();
        if !seen.contains(&key) {
            seen.push(key);
            unique.push(handler);
        }
    }
    let position = executable
        .and_then(|exe| unique.iter().position(|h| h.id.eq_ignore_ascii_case(exe)))
        .or_else(|| name.and_then(|n| unique.iter().position(|h| h.name == n)));
    let chosen = match position {
        Some(i) => Some(unique.remove(i)),
        None => executable.map(|exe| Handler {
            id: exe.to_owned(),
            name: name.map_or_else(|| app_name_from_path(exe), str::to_owned),
            icon: format!("{exe},0"),
        }),
    };
    unique.truncate(MAX_OTHERS);
    (chosen, unique)
}

/// The file name of a Windows path, split at `\` and `/` on every
/// platform (the unit tests run on Linux and macOS too).
fn windows_file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn is_open_with_picker(executable: &str) -> bool {
    windows_file_name(executable).eq_ignore_ascii_case("OpenWith.exe")
}

fn app_name_from_path(executable: &str) -> String {
    let name = windows_file_name(executable);
    let stem = match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    };
    if stem.is_empty() {
        executable.to_owned()
    } else {
        stem.to_owned()
    }
}

/// Splits a Windows icon location (`C:\app.exe,-101`) into its file and
/// index; a location without a valid index is index 0.
pub fn split_icon_location(location: &str) -> (&str, i32) {
    match location.rsplit_once(',') {
        Some((file, index)) => match index.trim().parse() {
            Ok(index) => (file, index),
            Err(_) => (location, 0),
        },
        None => (location, 0),
    }
}

/// macOS: an app's name as Finder shows it, from `names` (the OS's
/// localized name, the bundle's display name, its name) in order, else
/// the bundle folder's name; a trailing `.app` dropped.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn bundle_display_name(names: [Option<&str>; 3], bundle: &Path) -> String {
    let strip = |name: &str| -> String {
        let name = name.trim();
        match name.len().checked_sub(4) {
            Some(cut) if name.is_char_boundary(cut) && name[cut..].eq_ignore_ascii_case(".app") => {
                name[..cut].trim_end().to_owned()
            }
            _ => name.to_owned(),
        }
    };
    names
        .into_iter()
        .flatten()
        .map(strip)
        .find(|name| !name.is_empty())
        .or_else(|| {
            bundle
                .file_name()
                .map(|f| strip(&f.to_string_lossy()))
                .filter(|name| !name.is_empty())
        })
        .unwrap_or_else(|| bundle.to_string_lossy().into_owned())
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as imp;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as imp;

// The XDG files: only Linux reads them, the tests run everywhere.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod xdg;

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod imp {
    use super::{Apps, OpenWithError, OtherApp};
    use std::path::{Path, PathBuf};

    pub fn apps_for(_path: &Path, _icon_dir: Option<&Path>) -> Apps {
        Apps::default()
    }

    pub fn open_with(_path: &Path, _app_id: &str) -> Result<(), OpenWithError> {
        Err(OpenWithError::Unsupported)
    }

    pub fn other_app() -> OtherApp {
        OtherApp::PickApp {
            start_dir: PathBuf::from("/usr/share/applications"),
        }
    }

    pub fn open_with_other(_path: &Path, _parent_window: i64) -> Result<(), OpenWithError> {
        Err(OpenWithError::Unsupported)
    }

    pub fn open_with_picked(_path: &Path, _app: &Path) -> Result<(), OpenWithError> {
        Err(OpenWithError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn handler(id: &str, name: &str) -> Handler {
        Handler {
            id: id.to_owned(),
            name: name.to_owned(),
            icon: format!("{id},0"),
        }
    }

    const NOTEPAD: &str = r"C:\Program Files\WindowsApps\Microsoft.WindowsNotepad_11.2609.11.0_x64__8wekyb3d8bbwe\Notepad\Notepad.exe";
    const CODE: &str = r"C:\Users\me\AppData\Local\Programs\Microsoft VS Code\Code.exe";

    /// `.txt` as a Windows machine answers it: the default is Notepad.
    #[test]
    fn the_default_is_the_handler_of_the_default_executable() {
        let info = DefaultInfo {
            name: Some("Notepad".into()),
            executable: Some(NOTEPAD.to_lowercase()),
        };
        let (default, others) = split_default(
            &info,
            vec![
                handler(NOTEPAD, "Notepad"),
                handler(CODE, "Visual Studio Code"),
            ],
        );
        assert_eq!(default.map(|h| h.name), Some("Notepad".to_owned()));
        assert_eq!(others, vec![handler(CODE, "Visual Studio Code")]);
    }

    /// `.png`: the default, Photos, is a packaged app without an
    /// executable, whose handler is named by its name.
    #[test]
    fn a_packaged_default_is_found_by_name() {
        let info = DefaultInfo {
            name: Some("Photo Viewer".into()),
            executable: None,
        };
        let (default, others) = split_default(
            &info,
            vec![
                handler("paint", "Paint"),
                handler("Photo Viewer", "Photo Viewer"),
                handler("krita", "Krita"),
            ],
        );
        assert_eq!(default.map(|h| h.id), Some("Photo Viewer".to_owned()));
        assert_eq!(
            others.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(),
            ["Paint", "Krita"]
        );
    }

    #[test]
    fn an_unknown_type_has_no_default() {
        let info = DefaultInfo {
            name: Some("Pick an application".into()),
            executable: Some(r"C:\WINDOWS\system32\OpenWith.exe".into()),
        };
        let (default, others) = split_default(&info, Vec::new());
        assert_eq!(default, None);
        assert!(others.is_empty());
        assert_eq!(split_default(&DefaultInfo::default(), Vec::new()).0, None);
    }

    #[test]
    fn a_default_not_listed_is_made_from_its_executable() {
        let info = DefaultInfo {
            name: None,
            executable: Some(CODE.into()),
        };
        let (default, others) = split_default(&info, vec![handler(NOTEPAD, "Notepad")]);
        assert_eq!(
            default,
            Some(Handler {
                id: CODE.into(),
                name: "Code".into(),
                icon: format!("{CODE},0"),
            })
        );
        assert_eq!(others.len(), 1);
    }

    #[test]
    fn others_are_capped_and_unique() {
        let handlers = (0..8)
            .map(|i| handler(&format!("app{}", i % 7), &format!("App {i}")))
            .collect();
        let (default, others) = split_default(&DefaultInfo::default(), handlers);
        assert_eq!(default, None);
        assert_eq!(
            others.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
            ["app0", "app1", "app2", "app3", "app4"]
        );
    }

    #[test]
    fn icon_locations_split_into_file_and_index() {
        assert_eq!(
            split_icon_location(r"C:\a b\app.exe,-101"),
            (r"C:\a b\app.exe", -101)
        );
        assert_eq!(split_icon_location(r"C:\app.exe,0"), (r"C:\app.exe", 0));
        assert_eq!(split_icon_location(r"C:\app.ico"), (r"C:\app.ico", 0));
        assert_eq!(split_icon_location("a,b,c"), ("a,b,c", 0));
    }

    #[test]
    fn icon_keys_change_with_the_app_and_its_file() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let key = icon_key("code", r"C:\Code.exe,0", Some(t));
        assert_eq!(key.len(), 16);
        assert_eq!(key, icon_key("code", r"C:\Code.exe,0", Some(t)));
        assert_ne!(key, icon_key("code", r"C:\Code.exe,1", Some(t)));
        assert_ne!(key, icon_key("cod", r"eC:\Code.exe,0", Some(t)));
        assert_ne!(
            key,
            icon_key("code", r"C:\Code.exe,0", Some(t + Duration::from_secs(1)))
        );
        let files = icon_files(Path::new("icons"), &key);
        assert_eq!(files.px16, Path::new("icons").join(format!("{key}-16.png")));
        assert_eq!(files.px32, Path::new("icons").join(format!("{key}-32.png")));
    }

    #[test]
    fn writes_files_whole() {
        let dir = std::env::temp_dir().join(format!("gitbello öpen-with {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("icon-16.png");
        write_atomically(&file, b"one").unwrap();
        write_atomically(&file, b"two").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Launch Services' answers for a few bundles: Finder's localized
    /// name first, the bundle's keys when it has none, the folder last.
    #[test]
    fn bundle_names_prefer_the_localized_one() {
        let safari = Path::new("/Applications/Safari.app");
        assert_eq!(
            bundle_display_name([Some("Safari"), Some("Safari"), Some("Safari")], safari),
            "Safari"
        );
        // A German user's Calculator; the extension shown in Finder.
        assert_eq!(
            bundle_display_name(
                [Some("Rechner.app"), None, Some("Calculator")],
                Path::new("/System/Applications/Calculator.app")
            ),
            "Rechner"
        );
        assert_eq!(
            bundle_display_name(
                [None, Some("Visual Studio Code"), Some("Code")],
                Path::new("/Applications/Visual Studio Code.app")
            ),
            "Visual Studio Code"
        );
        assert_eq!(
            bundle_display_name(
                [Some("  "), None, Some("Xcode")],
                Path::new("/x/Xcode-beta.app")
            ),
            "Xcode"
        );
        assert_eq!(
            bundle_display_name([None, None, None], Path::new("/Applications/Tool.APP")),
            "Tool"
        );
        assert_eq!(
            bundle_display_name([None, None, None], Path::new("/Applications/Plain Tool")),
            "Plain Tool"
        );
        assert_eq!(
            bundle_display_name([Some("é.app"), None, None], safari),
            "é"
        );
    }

    #[test]
    fn other_app_matches_the_platform() {
        let other = other_app();
        if cfg!(windows) {
            assert_eq!(other, OtherApp::SystemDialog);
            assert!(matches!(
                open_with_picked(Path::new("a.txt"), Path::new("b.exe")),
                Err(OpenWithError::Unsupported)
            ));
        } else {
            assert!(matches!(other, OtherApp::PickApp { .. }));
        }
    }
}
