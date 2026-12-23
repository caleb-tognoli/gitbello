//! Seeds a fresh worktree's `rust/target/debug` from the main checkout's, so
//! its first build compiles only the workspace crates.
//!
//! Cargo names a workspace crate's artifacts by its path relative to the
//! workspace, so another checkout's third-party artifacts are fresh here. The
//! workspace crates' own artifacts are never copied: cargo trusts a source
//! older than its artifact, and a copy keeps the main checkout's times, so a
//! worktree whose sources are older than that build would run stale code.
//!
//! The copy skips `incremental`, never overwrites a file, copies each file
//! under a temporary name before renaming it into place and copies the
//! fingerprints last, so an interrupted seed only costs rebuilds. It holds
//! `.seed-lock` meanwhile (a second command waits for it) and a shared lock on
//! the main checkout's `.cargo-lock` (a build there holds it: this command
//! then builds cold), and writes `.seeded` when done.
//!
//! It does nothing with `GITBELLO_SEED_TARGET=0`, in CI, with
//! `CARGO_TARGET_DIR` set, in the main checkout, when the target has built
//! gitbello-core or been seeded already, when the main checkout has no debug
//! target, or when that target was built by another rustc or for another host.

use std::collections::BTreeSet;
use std::env;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Instant;

use anyhow::{bail, Context, Result};

/// Written into `target/debug` once a seed finishes.
const MARKER: &str = ".seeded";
/// Held while a seed copies; a second command waits for it.
const LOCK: &str = ".seed-lock";
/// A file being copied, renamed into place once whole.
const TEMP_SUFFIX: &str = ".seed-tmp";
/// The folders of `target/debug` worth copying; fingerprints go last.
const COPIED: [&str; 3] = ["deps", "build", ".fingerprint"];

/// Whether `cargo xtask <command> <args>` builds the debug profile.
pub fn builds_debug(command: &str, args: &[String]) -> bool {
    let own = |args: &[String]| -> bool {
        let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
        !args[..end].iter().any(|a| a == "--release" || a == "-r")
    };
    match command {
        "build" | "run" => own(args),
        "test" | "check" | "quick" | "smoke" | "test-times" | "bless-highlight" => true,
        _ => false,
    }
}

/// Seeds `target` (this checkout's `rust/target`) if it is fresh. Never
/// fails: a problem is printed and the build goes on cold.
pub fn maybe_seed(repo: &Path, target: &Path) {
    let env = |name: &str| env::var(name).ok();
    if env_skip(env).is_some() {
        return;
    }
    let debug = target.join("debug");
    if !is_fresh(&debug) {
        return;
    }
    let Some(main) = main_checkout(repo) else {
        return;
    };
    if same_dir(&main, repo) {
        return;
    }
    let source = main.join("rust").join("target");
    if let Err(reason) = compatible(&source, target) {
        eprintln!(
            "xtask: not seeding rust/target from {}: {reason}",
            main.display()
        );
        return;
    }
    if let Err(err) = seed_locked(&main, &source.join("debug"), &debug) {
        eprintln!("xtask: seeding rust/target failed, building cold: {err:#}");
    }
}

/// Why the environment turns seeding off, if it does.
fn env_skip(env: impl Fn(&str) -> Option<String>) -> Option<&'static str> {
    if env("GITBELLO_SEED_TARGET").is_some_and(|v| v.trim() == "0") {
        return Some("GITBELLO_SEED_TARGET=0");
    }
    if env("CI").is_some_and(|v| !v.is_empty() && v != "0" && v != "false") {
        return Some("CI");
    }
    if env("CARGO_TARGET_DIR").is_some_and(|v| !v.is_empty()) {
        return Some("CARGO_TARGET_DIR");
    }
    None
}

/// A debug target that has neither built gitbello-core nor been seeded.
/// xtask's own build is there already: it ran before this.
fn is_fresh(debug: &Path) -> bool {
    if debug.join(MARKER).exists() {
        return false;
    }
    let Ok(entries) = fs::read_dir(debug.join(".fingerprint")) else {
        return true;
    };
    !entries
        .flatten()
        .any(|e| unit_package(&e.file_name().to_string_lossy()) == Some("gitbello-core"))
}

/// The main checkout: the first worktree `git worktree list` names.
pub fn main_checkout(repo: &Path) -> Option<PathBuf> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["worktree", "list", "--porcelain"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    first_worktree(&String::from_utf8_lossy(&output.stdout))
}

fn first_worktree(porcelain: &str) -> Option<PathBuf> {
    porcelain
        .lines()
        .find_map(|line| line.strip_prefix("worktree "))
        .map(PathBuf::from)
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Checks that `source` (the main checkout's `rust/target`) has a debug
/// target built by the rustc that built `target`'s xtask.
fn compatible(source: &Path, target: &Path) -> std::result::Result<(), String> {
    if !source.join("debug").join(".fingerprint").is_dir() {
        return Err("it has no debug build".to_owned());
    }
    let ours = fs::read_to_string(target.join(".rustc_info.json")).unwrap_or_default();
    let theirs = fs::read_to_string(source.join(".rustc_info.json")).unwrap_or_default();
    let ours = rustc_ids(&ours);
    if ours.is_empty() || ours.iter().any(|id| !rustc_ids(&theirs).contains(id)) {
        return Err(format!(
            "it was built by another rustc or for another host (here: {})",
            ours.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(())
}

/// The `release:` and `host:` lines of the `rustc -vV` outputs cargo keeps
/// in `.rustc_info.json`.
fn rustc_ids(info: &str) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for key in ["release: ", "host: "] {
        for (at, _) in info.match_indices(key) {
            let rest = &info[at..];
            let end = rest.find(['\\', '"']).unwrap_or(rest.len());
            ids.insert(rest[..end].to_owned());
        }
    }
    ids
}

/// Takes this target's seed lock and a shared lock on the source's
/// `.cargo-lock`, then copies.
fn seed_locked(main: &Path, source: &Path, debug: &Path) -> Result<()> {
    fs::create_dir_all(debug).with_context(|| format!("failed to create {}", debug.display()))?;
    let lock_path = debug.join(LOCK);
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .with_context(|| format!("failed to open {}", lock_path.display()))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            eprintln!("xtask: waiting for another command seeding rust/target");
            lock.lock()
                .with_context(|| format!("failed to lock {}", lock_path.display()))?;
        }
        Err(TryLockError::Error(err)) => {
            return Err(err).with_context(|| format!("failed to lock {}", lock_path.display()))
        }
    }
    // The other command may have seeded it meanwhile.
    if !is_fresh(debug) {
        return Ok(());
    }
    let cargo_lock = source.join(".cargo-lock");
    let _source_lock = match File::open(&cargo_lock) {
        Ok(file) => match file.try_lock_shared() {
            Ok(()) => Some(file),
            Err(TryLockError::WouldBlock) => {
                eprintln!(
                    "xtask: not seeding rust/target: cargo is building in {} (next command tries again)",
                    main.display()
                );
                return Ok(());
            }
            Err(TryLockError::Error(err)) => {
                return Err(err).with_context(|| format!("failed to lock {}", cargo_lock.display()))
            }
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => {
            return Err(err).with_context(|| format!("failed to open {}", cargo_lock.display()))
        }
    };

    eprintln!(
        "xtask: seeding rust/target from {} (third-party builds; GITBELLO_SEED_TARGET=0 turns this off)",
        main.display()
    );
    let started = Instant::now();
    let copied = seed(source, debug)?;
    fs::write(
        debug.join(MARKER),
        format!("seeded from {}\n", source.display()),
    )
    .context("failed to write the seed marker")?;
    eprintln!(
        "xtask: seeded {} files, {:.1} GB in {:.0} s",
        copied.files,
        copied.bytes as f64 / 1e9,
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

#[derive(Debug, Default, PartialEq)]
struct Copied {
    files: u64,
    bytes: u64,
}

/// Copies the third-party part of `source` (a `target/debug`) into `dest`:
/// artifacts first, fingerprints last.
fn seed(source: &Path, dest: &Path) -> Result<Copied> {
    let members = member_hashes(&source.join(".fingerprint"));
    let mut copied = Copied::default();
    for phase in [&COPIED[..2], &COPIED[2..]] {
        let mut files = Vec::new();
        for dir in phase {
            list(&source.join(dir), &PathBuf::from(dir), &members, &mut files)?;
        }
        let done = copy_all(source, dest, &files)?;
        copied.files += done.files;
        copied.bytes += done.bytes;
    }
    Ok(copied)
}

/// The package a unit folder (`.fingerprint/<package>-<hash>` or
/// `build/<package>-<hash>`) belongs to.
fn unit_package(name: &str) -> Option<&str> {
    let (package, hash) = name.rsplit_once('-')?;
    is_hash(hash).then_some(package)
}

fn is_hash(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether a package is one of the workspace's (`gitbello-*`, `xtask`).
fn is_member(package: &str) -> bool {
    package.starts_with("gitbello-") || package == "xtask"
}

/// The hashes of the workspace crates' units: their artifacts in `deps`
/// carry the same hash as their fingerprint folders.
fn member_hashes(fingerprints: &Path) -> BTreeSet<String> {
    fs::read_dir(fingerprints)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let package = unit_package(&name)?;
            is_member(package).then(|| name[package.len() + 1..].to_owned())
        })
        .collect()
}

/// Whether `name`, an entry of `deps`, `build` or `.fingerprint`, belongs to
/// a workspace crate.
fn is_member_entry(name: &str, members: &BTreeSet<String>) -> bool {
    if unit_package(name).is_some_and(is_member) {
        return true;
    }
    // deps/<target>-<hash>.<ext>
    let stem = name.split('.').next().unwrap_or(name);
    stem.rsplit_once('-')
        .is_some_and(|(_, hash)| members.contains(hash))
}

/// Lists the files under `dir` (as paths relative to the debug folder),
/// skipping the workspace crates' entries and leftover temporary copies.
fn list(dir: &Path, rel: &Path, members: &BTreeSet<String>, out: &mut Vec<PathBuf>) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err).with_context(|| format!("failed to read {}", dir.display())),
    };
    let top = rel.components().count() == 1;
    for entry in entries {
        let entry = entry.with_context(|| format!("failed to read {}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(TEMP_SUFFIX) || (top && is_member_entry(&name, members)) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            list(&entry.path(), &rel.join(&name), members, out)?;
        } else if kind.is_file() {
            out.push(rel.join(&name));
        }
    }
    Ok(())
}

/// Copies `files` from `source` to `dest` on a few threads; a file already
/// in `dest` is kept.
fn copy_all(source: &Path, dest: &Path, files: &[PathBuf]) -> Result<Copied> {
    let next = AtomicUsize::new(0);
    let (count, bytes) = (AtomicU64::new(0), AtomicU64::new(0));
    let error: Mutex<Option<anyhow::Error>> = Mutex::new(None);
    let threads = thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8));
    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(rel) = files.get(i) else { break };
                match error.lock() {
                    Ok(slot) if slot.is_none() => {}
                    _ => break,
                }
                match copy_one(&source.join(rel), &dest.join(rel)) {
                    Ok(Some(n)) => {
                        count.fetch_add(1, Ordering::Relaxed);
                        bytes.fetch_add(n, Ordering::Relaxed);
                    }
                    Ok(None) => {}
                    Err(err) => {
                        if let Ok(mut slot) = error.lock() {
                            slot.get_or_insert(err);
                        }
                    }
                }
            });
        }
    });
    if let Some(err) = error.into_inner().ok().flatten() {
        return Err(err);
    }
    Ok(Copied {
        files: count.into_inner(),
        bytes: bytes.into_inner(),
    })
}

/// Copies one file under a temporary name, then renames it into place, so a
/// file that exists is whole. None when `to` existed.
fn copy_one(from: &Path, to: &Path) -> Result<Option<u64>> {
    if to.exists() {
        return Ok(None);
    }
    let Some(parent) = to.parent() else {
        bail!("no folder for {}", to.display());
    };
    fs::create_dir_all(parent).with_context(|| format!("failed to create {}", parent.display()))?;
    let mut temp = to.as_os_str().to_owned();
    temp.push(TEMP_SUFFIX);
    let temp = PathBuf::from(temp);
    let bytes = fs::copy(from, &temp)
        .with_context(|| format!("failed to copy {} to {}", from.display(), temp.display()))?;
    fs::rename(&temp, to)
        .with_context(|| format!("failed to rename {} to {}", temp.display(), to.display()))?;
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("xtask-seed-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Every file under `root`, relative, sorted.
    fn files(root: &Path) -> Vec<String> {
        fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let rel = if rel.is_empty() {
                    name
                } else {
                    format!("{rel}/{name}")
                };
                if entry.file_type().unwrap().is_dir() {
                    walk(&entry.path(), &rel, out);
                } else {
                    out.push(rel);
                }
            }
        }
        let mut out = Vec::new();
        walk(root, "", &mut out);
        out.sort();
        out
    }

    const CORE: &str = "065d7f052addb491";
    const XTASK: &str = "11c8647b9afbc8f7";
    const ANYHOW: &str = "0123456789abcdef";
    const GODOT: &str = "fedcba9876543210";

    /// A main checkout's debug target: third-party units, workspace units
    /// (current and old test binaries), incremental files, uplifted outputs.
    fn main_target(root: &Path) {
        for (path, text) in [
            (format!("deps/libanyhow-{ANYHOW}.rlib"), "anyhow"),
            (format!("deps/anyhow-{ANYHOW}.d"), "anyhow.d"),
            (format!("deps/libgodot_core-{GODOT}.rlib"), "godot"),
            (format!("deps/libgitbello_core-{CORE}.rlib"), "stale core"),
            (format!("deps/shelf_files-{CORE}.exe"), "stale test"),
            (format!("deps/xtask-{XTASK}.exe"), "main's xtask"),
            (format!("build/godot-core-{GODOT}/out/gen.rs"), "generated"),
            (
                format!("build/gitbello-gdext-{CORE}/build-script-build.exe"),
                "x",
            ),
            (format!(".fingerprint/anyhow-{ANYHOW}/lib-anyhow"), "fp"),
            (
                format!(".fingerprint/godot-core-{GODOT}/lib-godot_core"),
                "fp",
            ),
            (
                format!(".fingerprint/gitbello-core-{CORE}/lib-gitbello_core"),
                "fp",
            ),
            (format!(".fingerprint/xtask-{XTASK}/bin-xtask"), "fp"),
            (
                "incremental/gitbello_core-1/s-1/dep-graph.bin".to_owned(),
                "inc",
            ),
            ("gitbello-cli.exe".to_owned(), "uplifted"),
            ("examples/x.exe".to_owned(), "example"),
        ] {
            write(&root.join(path), text);
        }
    }

    #[test]
    fn seed_copies_third_party_units_only_and_keeps_existing_files() {
        let dir = scratch("copy");
        let (source, dest) = (dir.join("main"), dir.join("worktree"));
        main_target(&source);
        // This worktree's xtask was built before the seed: its own anyhow and
        // xtask units stay as they are.
        write(&dest.join(format!("deps/libanyhow-{ANYHOW}.rlib")), "ours");
        write(
            &dest.join(format!(".fingerprint/xtask-{XTASK}/bin-xtask")),
            "ours",
        );
        // A copy cut short by an earlier run: copied again whole.
        write(
            &dest.join(format!("deps/libgodot_core-{GODOT}.rlib{TEMP_SUFFIX}")),
            "god",
        );
        assert!(is_fresh(&dest), "xtask's own build leaves the target fresh");

        let copied = seed(&source, &dest).unwrap();

        assert_eq!(
            files(&dest),
            [
                format!(".fingerprint/anyhow-{ANYHOW}/lib-anyhow"),
                format!(".fingerprint/godot-core-{GODOT}/lib-godot_core"),
                format!(".fingerprint/xtask-{XTASK}/bin-xtask"),
                format!("build/godot-core-{GODOT}/out/gen.rs"),
                format!("deps/anyhow-{ANYHOW}.d"),
                format!("deps/libanyhow-{ANYHOW}.rlib"),
                format!("deps/libgodot_core-{GODOT}.rlib"),
            ]
        );
        assert_eq!(copied.files, 5);
        let read = |rel: String| fs::read_to_string(dest.join(rel)).unwrap();
        assert_eq!(read(format!("deps/libanyhow-{ANYHOW}.rlib")), "ours");
        assert_eq!(
            read(format!(".fingerprint/xtask-{XTASK}/bin-xtask")),
            "ours"
        );
        assert_eq!(read(format!("deps/libgodot_core-{GODOT}.rlib")), "godot");
        assert!(is_fresh(&dest), "the marker, not the copy, ends freshness");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fingerprints_are_copied_after_every_artifact() {
        let dir = scratch("order");
        let (source, dest) = (dir.join("main"), dir.join("worktree"));
        main_target(&source);
        // An artifact that cannot be copied stops the seed before any
        // fingerprint lands.
        fs::create_dir_all(dest.join(format!("deps/libgodot_core-{GODOT}.rlib{TEMP_SUFFIX}")))
            .unwrap();
        assert!(seed(&source, &dest).is_err());
        assert!(!dest.join(".fingerprint").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn freshness_comes_from_gitbello_core_and_the_marker() {
        let dir = scratch("fresh");
        assert!(is_fresh(&dir.join("missing")));
        write(
            &dir.join(format!(".fingerprint/xtask-{XTASK}/bin-xtask")),
            "fp",
        );
        write(
            &dir.join(format!(".fingerprint/anyhow-{ANYHOW}/lib-anyhow")),
            "fp",
        );
        assert!(is_fresh(&dir));
        write(&dir.join(MARKER), "seeded");
        assert!(!is_fresh(&dir));
        fs::remove_file(dir.join(MARKER)).unwrap();
        write(
            &dir.join(format!(".fingerprint/gitbello-core-{CORE}/lib")),
            "fp",
        );
        assert!(!is_fresh(&dir));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn workspace_entries_are_told_apart() {
        let members: BTreeSet<String> = [CORE.to_owned()].into();
        for (name, member) in [
            (format!("gitbello-core-{CORE}"), true),
            (format!("gitbello-gdext-{GODOT}"), true),
            (format!("xtask-{XTASK}"), true),
            (format!("libgitbello_core-{CORE}.rlib"), true),
            (format!("shelf_files-{CORE}.exe"), true),
            (format!("core-{CORE}.pdb"), true),
            (format!("godot-core-{GODOT}"), false),
            (format!("libgodot_core-{GODOT}.rlib"), false),
            (format!("anyhow-{ANYHOW}.d"), false),
        ] {
            assert_eq!(is_member_entry(&name, &members), member, "{name}");
        }
    }

    #[test]
    fn only_debug_builds_seed() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(builds_debug("build", &args(&[])));
        assert!(!builds_debug("build", &args(&["--release"])));
        assert!(builds_debug("run", &args(&["--", "--release"])));
        assert!(!builds_debug("run", &args(&["-r", "--", "x"])));
        for command in [
            "test",
            "check",
            "quick",
            "smoke",
            "test-times",
            "bless-highlight",
        ] {
            assert!(builds_debug(command, &args(&[])), "{command}");
        }
        for command in ["bench-graph", "help"] {
            assert!(!builds_debug(command, &args(&[])), "{command}");
        }
    }

    #[test]
    fn the_environment_turns_it_off() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert_eq!(env_skip(env(&[])), None);
        assert_eq!(env_skip(env(&[("GITBELLO_SEED_TARGET", "1")])), None);
        assert_eq!(
            env_skip(env(&[("GITBELLO_SEED_TARGET", "0")])),
            Some("GITBELLO_SEED_TARGET=0")
        );
        assert_eq!(env_skip(env(&[("CI", "true")])), Some("CI"));
        assert_eq!(env_skip(env(&[("CI", "false")])), None);
        assert_eq!(
            env_skip(env(&[("CARGO_TARGET_DIR", "C:/t")])),
            Some("CARGO_TARGET_DIR")
        );
    }

    #[test]
    fn the_main_checkout_is_the_first_worktree() {
        let porcelain = "worktree C:/caleb/dev/gitbello\nHEAD 009bc63\nbranch refs/heads/main\n\n\
                         worktree C:/caleb/dev/gitbello/.claude/worktrees/b3\nHEAD 97801e7\n";
        assert_eq!(
            first_worktree(porcelain),
            Some(PathBuf::from("C:/caleb/dev/gitbello"))
        );
        assert_eq!(first_worktree(""), None);
    }

    #[test]
    fn only_a_target_built_by_the_same_rustc_and_host_seeds() {
        let dir = scratch("rustc");
        let (source, target) = (dir.join("main"), dir.join("worktree"));
        let info = |host: &str| {
            format!(
                r#"{{"outputs":{{"1":{{"stdout":"rustc 1.99.1\nbinary: rustc\nhost: {host}\nrelease: 1.99.1\n"}}}}}}"#
            )
            .replace("\n", "\\n")
        };
        write(
            &target.join(".rustc_info.json"),
            &info("x86_64-pc-windows-gnu"),
        );
        assert_eq!(
            compatible(&source, &target),
            Err("it has no debug build".to_owned())
        );
        fs::create_dir_all(source.join("debug/.fingerprint")).unwrap();
        write(
            &source.join(".rustc_info.json"),
            &info("x86_64-pc-windows-msvc"),
        );
        assert!(compatible(&source, &target).is_err());
        write(
            &source.join(".rustc_info.json"),
            &info("x86_64-pc-windows-gnu"),
        );
        assert_eq!(compatible(&source, &target), Ok(()));
        assert_eq!(
            rustc_ids(&info("h")),
            ["host: h".to_owned(), "release: 1.99.1".to_owned()].into()
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
