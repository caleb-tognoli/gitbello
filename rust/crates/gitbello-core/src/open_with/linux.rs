//! Linux: the apps come from the XDG files (`xdg.rs`), read where the
//! environment says; an app opens as its desktop entry's `Exec` line says,
//! detached from gitbello. Other app… records a picked desktop file in the
//! type's `[Added Associations]` of `~/.config/mimeapps.list`, as file
//! managers do.

use std::env;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::xdg::{self, DesktopEntry, Locale, MimeDb, Xdg};
use super::{write_atomically, Apps, OpenWithError, OtherApp};

pub fn apps_for(path: &Path, icon_dir: Option<&Path>) -> Apps {
    xdg::apps_for(&environment(), path, icon_dir)
}

pub fn open_with(path: &Path, app_id: &str) -> Result<(), OpenWithError> {
    let desktop_file = Path::new(app_id);
    let entry =
        DesktopEntry::read(desktop_file).ok_or_else(|| OpenWithError::NotFound(app_id.into()))?;
    launch_entry(&entry, desktop_file, path, &environment())
}

pub fn other_app() -> OtherApp {
    OtherApp::PickApp {
        start_dir: PathBuf::from("/usr/share/applications"),
    }
}

pub fn open_with_other(_path: &Path, _parent_window: i64) -> Result<(), OpenWithError> {
    Err(OpenWithError::Unsupported)
}

/// A desktop file: recorded for the file's type when it is one of the
/// desktop's apps, then opened. An executable: run with the file. Neither
/// is remembered otherwise.
pub fn open_with_picked(path: &Path, app: &Path) -> Result<(), OpenWithError> {
    let env = environment();
    if app.extension().is_some_and(|e| e == "desktop") {
        let entry = DesktopEntry::read(app).ok_or_else(|| not_an_app(app))?;
        // Recording is a convenience: opening goes ahead without it.
        let _ = record_pick(&env, path, app);
        return launch_entry(&entry, app, path, &env);
    }
    let executable = fs::metadata(app)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0);
    if !executable {
        return Err(not_an_app(app));
    }
    spawn(
        &[
            app.to_string_lossy().into_owned(),
            path.to_string_lossy().into_owned(),
        ],
        None,
    )
}

fn not_an_app(app: &Path) -> OpenWithError {
    OpenWithError::Io(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("`{}` is not an app", app.display()),
    ))
}

/// Puts `app` first in the `[Added Associations]` of `path`'s type in
/// `$XDG_CONFIG_HOME/mimeapps.list`, when `app` is one of the desktop's
/// apps (its id names it) and the type is known.
fn record_pick(env: &Xdg, path: &Path, app: &Path) -> io::Result<()> {
    let (Some(id), Some(config)) = (xdg::desktop_id(env, app), env.config_home.as_ref()) else {
        return Ok(());
    };
    let Some(mime) = xdg::file_type(&MimeDb::load(&env.all_data_dirs()), path) else {
        return Ok(());
    };
    fs::create_dir_all(config)?;
    let list = config.join("mimeapps.list");
    let text = match fs::read_to_string(&list) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    write_atomically(&list, xdg::add_association(&text, &mime, &id).as_bytes())
}

fn launch_entry(
    entry: &DesktopEntry,
    desktop_file: &Path,
    path: &Path,
    env: &Xdg,
) -> Result<(), OpenWithError> {
    let args = xdg::command_for(entry, desktop_file, path, env.locale.as_ref())
        .ok_or_else(|| not_an_app(desktop_file))?;
    let dir = entry.string("Path").map(PathBuf::from);
    spawn(&args, dir)
}

/// Starts `args` detached: its own process group (a signal to gitbello's
/// doesn't reach it), no standard streams, reaped when it exits. Never a
/// shell.
fn spawn(args: &[String], dir: Option<PathBuf>) -> Result<(), OpenWithError> {
    let Some((program, rest)) = args.split_first() else {
        return Err(OpenWithError::Io(io::ErrorKind::InvalidInput.into()));
    };
    let mut command = Command::new(program);
    command
        .args(rest)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    if let Some(dir) = dir.filter(|d| d.is_dir()) {
        command.current_dir(dir);
    }
    let mut child = command.spawn()?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// The desktop as the environment describes it (XDG base directories with
/// their defaults, `XDG_CURRENT_DESKTOP`, the locale, the icon theme).
fn environment() -> Xdg {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_absolute());
    let dir = |name: &str, below_home: &str| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|d| d.is_absolute())
            .or_else(|| home.as_ref().map(|h| h.join(below_home)))
    };
    let dirs = |name: &str, default: &str| -> Vec<PathBuf> {
        let value = env::var(name).ok().filter(|v| !v.is_empty());
        let mut dirs: Vec<PathBuf> = value
            .as_deref()
            .unwrap_or(default)
            .split(':')
            .map(PathBuf::from)
            .filter(|d| d.is_absolute())
            .collect();
        dirs.dedup();
        dirs
    };
    let mut xdg = Xdg {
        config_home: dir("XDG_CONFIG_HOME", ".config"),
        config_dirs: dirs("XDG_CONFIG_DIRS", "/etc/xdg"),
        data_home: dir("XDG_DATA_HOME", ".local/share"),
        data_dirs: dirs("XDG_DATA_DIRS", "/usr/local/share:/usr/share"),
        home,
        desktops: env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .split(':')
            .map(str::to_lowercase)
            .filter(|d| !d.is_empty())
            .collect(),
        locale: ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|name| env::var(name).ok().filter(|v| !v.is_empty()))
            .and_then(|value| Locale::parse(&value)),
        icon_theme: None,
        exec_path: env::var_os("PATH")
            .map(|path| env::split_paths(&path).collect())
            .unwrap_or_default(),
    };
    xdg.icon_theme = icon_theme(&xdg);
    xdg
}

/// The icon theme in use, asked of the desktop at most once a minute (a
/// lookup runs per file type, and asking may start a process).
fn icon_theme(env: &Xdg) -> Option<String> {
    static THEME: Mutex<Option<(Instant, Option<String>)>> = Mutex::new(None);
    let mut slot = THEME.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((asked, theme)) = slot.as_ref() {
        if asked.elapsed() < Duration::from_secs(60) {
            return theme.clone();
        }
    }
    let theme = ask_icon_theme(env);
    *slot = Some((Instant::now(), theme.clone()));
    theme
}

/// KDE's `kdeglobals` (breeze when unset); Xfce's and the GNOME family's
/// settings; else GTK's `settings.ini`.
fn ask_icon_theme(env: &Xdg) -> Option<String> {
    let config_files = |name: &str| -> Vec<PathBuf> {
        env.config_home
            .iter()
            .chain(&env.config_dirs)
            .map(|dir| dir.join(name))
            .collect()
    };
    let on = |desktop: &str| env.desktops.iter().any(|d| d == desktop);
    if on("kde") {
        let theme = config_files("kdeglobals")
            .iter()
            .find_map(|file| xdg::kde_icon_theme(&fs::read_to_string(file).ok()?));
        return Some(theme.unwrap_or_else(|| "breeze".to_owned()));
    }
    let asked = if on("xfce") {
        setting(
            "xfconf-query",
            &["-c", "xsettings", "-p", "/Net/IconThemeName"],
        )
    } else if on("mate") {
        setting("gsettings", &["get", "org.mate.interface", "icon-theme"])
    } else if on("x-cinnamon") || on("cinnamon") {
        setting(
            "gsettings",
            &["get", "org.cinnamon.desktop.interface", "icon-theme"],
        )
    } else {
        setting(
            "gsettings",
            &["get", "org.gnome.desktop.interface", "icon-theme"],
        )
    };
    asked.or_else(|| {
        ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"]
            .iter()
            .flat_map(|name| config_files(name))
            .find_map(|file| xdg::gtk_icon_theme(&fs::read_to_string(file).ok()?))
    })
}

fn setting(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    xdg::setting_output(&String::from_utf8_lossy(&output.stdout))
}
