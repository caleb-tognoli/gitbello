//! The Files view (docs/FILES_VIEW.md): the tree of a version's files and
//! the open ones, on real temporary repositories.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::commit_groups::MoveTarget;
use gitbello_core::config::Config;
use gitbello_core::diff::find::FindQuery;
use gitbello_core::diff::PatchMode;
use gitbello_core::files_view::listing::EntryKind;
use gitbello_core::files_view::open_file::OpenKind;
use gitbello_core::highlight::Syntax;
use gitbello_core::runtime::{DiffSlot, FilesView, FindSlot, Runtime, RuntimeEvent};
use support::rt::{open, poll_until, settle};
use support::TestRepo;

fn view<'a>(rt: &'a Runtime, key: &Path) -> &'a FilesView {
    rt.repo(key).expect("open").files_view().expect("shown")
}

/// The tree's rows: indent, name, then `/` (open) or `+` (closed) for a
/// folder and the kind of the rest but files, `(ignored)`, the status code
/// or a folder's changed files.
fn rows(rt: &Runtime, key: &Path) -> Vec<String> {
    let files = view(rt, key);
    files
        .rows()
        .iter()
        .map(|row| {
            let mut text = format!("{}{}", "  ".repeat(row.depth), row.name);
            match row.kind {
                EntryKind::Folder if row.open => text.push('/'),
                EntryKind::Folder => text.push_str(" +"),
                EntryKind::File => {}
                kind => text += &format!(" <{}>", kind.id()),
            }
            if row.ignored {
                text += " (ignored)";
            }
            if let Some(mark) = files.mark(row) {
                text += &format!(" {}", mark.code);
            }
            if files.changed_in(row) > 0 {
                text += &format!(" {}", files.changed_in(row));
            }
            text
        })
        .collect()
}

/// Refreshes and waits until the tree has all of it: the ignored files too,
/// which are listed after the rest.
fn refresh(rt: &mut Runtime, key: &Path) {
    settle(rt, key);
    poll_until(rt, |rt, _| view(rt, key).is_settled());
}

fn show(rt: &mut Runtime, key: &Path) {
    rt.set_files_visible(key, true);
    refresh(rt, key);
}

fn show_version(rt: &mut Runtime, key: &Path, spec: &str) {
    rt.set_files_version(key, spec);
    refresh(rt, key);
}

fn open_folder(rt: &mut Runtime, key: &Path, path: &str) {
    rt.open_files_folder(key, path, true);
    poll_until(rt, |rt, _| view(rt, key).is_settled());
}

/// A link to the folder `target` that anyone may make: a junction on Windows.
fn link_folder(target: &Path, link: &Path) {
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([link, target])
            .output()
            .expect("mklink");
        assert!(made.status.success(), "{made:?}");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).expect("symlink");
}

/// A submodule at `path` as the index has it: a commit and an empty folder.
fn stage_submodule(repo: &TestRepo, path: &str, oid: &str) {
    repo.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("160000,{oid},{path}"),
    ]);
    std::fs::create_dir_all(repo.path().join(path)).expect("folder");
}

#[test]
fn the_tree_lists_the_working_copy_and_commits() {
    let repo = TestRepo::init();
    repo.write(".gitignore", "build/\n*.log\n");
    repo.write("docs/gone.md", "gone\n");
    repo.write("docs/kept.md", "kept\n");
    repo.write("rust/crates/a b.rs", "fn a() {}\n");
    repo.write("rust/crates/é/ü.rs", "fn u() {}\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "files"]);
    stage_submodule(&repo, "vendor/sub", &repo.head());
    // A link as the index has it, whatever the disk can hold.
    repo.write("target.txt", "docs/kept.md");
    let blob = repo.git(&["hash-object", "-w", "target.txt"]);
    std::fs::remove_file(repo.path().join("target.txt")).expect("remove");
    repo.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("120000,{blob},link"),
    ]);
    repo.git(&["commit", "--quiet", "-m", "a submodule and a link"]);
    repo.git(&["checkout", "--quiet", "--", "link"]);
    repo.git(&["tag", "v1"]);
    let first = repo.head();

    std::fs::remove_file(repo.path().join("docs/gone.md")).expect("remove");
    repo.write("rust/crates/a b.rs", "fn b() {}\n");
    repo.write("new/ñ 1.txt", "new\n");
    repo.write("rust/z.log", "log\n");
    repo.write("build/out/x.o", "x");
    repo.write("build/a.txt", "a");
    for inner in ["other", "build/dep"] {
        let dir = repo.path().join(inner);
        repo.git(&["init", "--quiet", &support::path_arg(&dir)]);
        std::fs::write(dir.join("in.txt"), "in\n").expect("write");
    }
    link_folder(repo.path(), &repo.path().join("build/loop"));

    let (mut rt, key) = open(&repo);
    show(&mut rt, &key);
    let closed = [
        "build + (ignored)",
        "docs + 1",
        "new + 1",
        "rust + 1",
        "vendor +",
        ".gitignore",
        "link <link>",
        "other <repo> ?",
    ];
    assert_eq!(rows(&rt, &key), closed);
    assert_eq!(view(&rt, &key).file_count(), 9);

    // Folders open; a deleted tracked file is left out.
    for folder in [
        "docs",
        "new",
        "vendor",
        "rust",
        "rust/crates",
        "rust/crates/é",
    ] {
        open_folder(&mut rt, &key, folder);
    }
    assert_eq!(
        rows(&rt, &key)[1..],
        [
            "docs/ 1",
            "  kept.md",
            "new/ 1",
            "  ñ 1.txt ?",
            "rust/ 1",
            "  crates/ 1",
            "    é/",
            "      ü.rs",
            "    a b.rs M",
            "  z.log (ignored)",
            "vendor/",
            "  sub <submodule>",
            ".gitignore",
            "link <link>",
            "other <repo> ?",
        ]
    );

    // An ignored folder is read level by level, links and repositories in it
    // never.
    open_folder(&mut rt, &key, "build");
    assert_eq!(
        rows(&rt, &key)[..6],
        [
            "build/ (ignored)",
            "  out + (ignored)",
            "  a.txt (ignored)",
            "  dep <repo> (ignored)",
            "  loop <link> (ignored)",
            "docs/ 1",
        ]
    );
    open_folder(&mut rt, &key, "build/out");
    assert_eq!(rows(&rt, &key)[2], "    x.o (ignored)");
    // It is read again with each refresh, though the status stays.
    repo.write("build/out/y.o", "y");
    std::fs::remove_file(repo.path().join("build/a.txt")).expect("remove");
    refresh(&mut rt, &key);
    assert_eq!(rows(&rt, &key)[3], "    y.o (ignored)");
    assert!(!rows(&rt, &key).contains(&"  a.txt (ignored)".to_owned()));
    rt.open_files_folder(&key, "build", false);
    assert_eq!(rows(&rt, &key)[..2], ["build + (ignored)", "docs/ 1"]);

    // An open file is ignored whether its row shows or not: its folder is
    // closed here, then a filter hides it.
    let ignored = |rt: &mut Runtime, path: &str| {
        rt.open_in_files(&key, path, false);
        wait(rt, &key);
        view(rt, &key).file_is_ignored()
    };
    assert_eq!(view(&rt, &key).row_of("build/out/y.o"), None);
    assert!(ignored(&mut rt, "build/out/y.o"));
    rt.set_files_filter(&key, "ü.rs");
    for (path, expected) in [("rust/z.log", true), ("rust/crates/é/ü.rs", false)] {
        assert_eq!(ignored(&mut rt, path), expected, "{path}");
    }
    assert!(ignored(&mut rt, "build/out/y.o"));
    rt.set_files_filter(&key, "");

    // Without the ignored files.
    rt.config_mut().files_show_ignored = false;
    refresh(&mut rt, &key);
    assert!(rows(&rt, &key).iter().all(|r| !r.contains("(ignored)")));
    assert!(ignored(&mut rt, "build/out/y.o"));
    // Not listed, but there: Back may still show it.
    assert!(!view(&rt, &key).lacks("build/out/y.o"));
    assert!(!ignored(&mut rt, "rust/crates/é/ü.rs"));
    assert!(!ignored(&mut rt, "nowhere.txt"));
    rt.config_mut().files_show_ignored = true;
    refresh(&mut rt, &key);
    assert_eq!(rows(&rt, &key)[0], "build + (ignored)");

    // The filter searches paths and opens what holds the matches.
    rt.set_files_filter(&key, "CRATES\\É");
    assert_eq!(rows(&rt, &key), ["rust/crates/é/", "  ü.rs"]);
    assert_eq!(view(&rt, &key).match_count(), 1);
    rt.set_files_filter(&key, "");

    // A commit has its own files, with the same folders open.
    show_version(&mut rt, &key, "v1");
    let committed = [
        "docs/",
        "  gone.md",
        "  kept.md",
        "rust/crates/",
        "  é/",
        "    ü.rs",
        "  a b.rs",
        "vendor/",
        "  sub <submodule>",
        ".gitignore",
        "link <link>",
    ];
    assert_eq!(rows(&rt, &key), committed);
    assert_eq!(view(&rt, &key).version().ref_name(), Some("refs/tags/v1"));
    show_version(&mut rt, &key, &first);
    assert_eq!(rows(&rt, &key), committed);
    assert_eq!(view(&rt, &key).version().oid(), Some(first.as_str()));
    assert_eq!(view(&rt, &key).version().ref_name(), None);
    show_version(&mut rt, &key, "HEAD~1");
    assert!(!rows(&rt, &key).contains(&"link <link>".to_owned()));

    // A version that isn't there is reported and changes nothing.
    let before = rows(&rt, &key);
    rt.set_files_version(&key, "no such branch");
    let events = poll_until(&mut rt, |rt, _| view(rt, &key).pending_version().is_none());
    assert!(events.iter().any(|e| matches!(
        e,
        RuntimeEvent::FilesVersionFailed { spec, .. } if spec == "no such branch"
    )));
    assert_eq!(rows(&rt, &key), before);

    show_version(&mut rt, &key, "");
    assert_eq!(rows(&rt, &key)[1..4], ["docs/ 1", "  kept.md", "new/ 1"]);
}

#[test]
fn a_branch_is_followed_until_it_is_deleted() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "a");
    repo.branch("topic");
    let (mut rt, key) = open(&repo);
    show(&mut rt, &key);
    show_version(&mut rt, &key, "topic");
    assert_eq!(rows(&rt, &key), ["a.txt"]);

    repo.commit("b.txt", "b\n", "b");
    repo.git(&["branch", "--force", "topic", "main"]);
    refresh(&mut rt, &key);
    assert_eq!(rows(&rt, &key), ["a.txt", "b.txt"]);

    // It moves while the view is hidden and another tab is opened before the
    // file shown is read again: that one is not left as it was.
    assert_eq!(open_file(&mut rt, &key, "b.txt", true), "b");
    assert_eq!(open_file(&mut rt, &key, "a.txt", true), "a");
    rt.set_files_visible(&key, false);
    repo.commit("a.txt", "a two\n", "a two");
    repo.git(&["branch", "--force", "topic", "main"]);
    settle(&mut rt, &key);
    rt.open_in_files(&key, "b.txt", false);
    show(&mut rt, &key);
    assert_eq!(file(&rt, &key), "b");
    assert_eq!(open_file(&mut rt, &key, "a.txt", false), "a two");
    // The same while it shows, with the read under way.
    repo.commit("a.txt", "a three\n", "a three");
    repo.git(&["branch", "--force", "topic", "main"]);
    let moved = repo.head();
    rt.refresh(&key, gitbello_core::jobs::RefreshSet::all());
    poll_until(&mut rt, |rt, _| {
        view(rt, &key).version().oid() == Some(moved.as_str())
    });
    assert_eq!(file(&rt, &key), "a two");
    assert_eq!(open_file(&mut rt, &key, "b.txt", false), "b");
    assert_eq!(open_file(&mut rt, &key, "a.txt", false), "a three");

    repo.git(&["branch", "--quiet", "-D", "topic"]);
    repo.write("c.txt", "c\n");
    rt.refresh(&key, gitbello_core::jobs::RefreshSet::all());
    poll_until(&mut rt, |_, seen| {
        seen.iter()
            .any(|e| matches!(e, RuntimeEvent::FilesVersionLost { name, .. } if name == "topic"))
    });
    refresh(&mut rt, &key);
    assert!(view(&rt, &key).version().is_working_copy());
    assert_eq!(rows(&rt, &key), ["a.txt", "b.txt", "c.txt ?"]);
}

#[test]
fn conflicted_and_left_out_files_show_as_the_disk_has_them() {
    let repo = TestRepo::init();
    repo.write("kept/a.txt", "a\n");
    repo.write("left/b.txt", "b\n");
    repo.write("left/deep/c.txt", "c\n");
    repo.git(&["add", "-A"]);
    repo.start_conflicting_merge("clash.txt");
    let (mut rt, key) = open(&repo);
    show(&mut rt, &key);
    // Once, though the index has it in three stages.
    assert_eq!(rows(&rt, &key), ["kept +", "left +", "clash.txt U"]);
    std::fs::remove_file(repo.path().join("clash.txt")).expect("remove");
    refresh(&mut rt, &key);
    assert_eq!(rows(&rt, &key), ["kept +", "left +"]);

    // Hidden edits stay; what a sparse checkout leaves out goes.
    repo.git(&["merge", "--abort"]);
    repo.git(&["update-index", "--skip-worktree", "kept/a.txt"]);
    refresh(&mut rt, &key);
    assert_eq!(rows(&rt, &key), ["kept +", "left +", "clash.txt"]);
    repo.git(&["sparse-checkout", "set", "--no-cone", "/kept/"]);
    refresh(&mut rt, &key);
    assert_eq!(rows(&rt, &key), ["kept +"]);
}

/// A local folder on a stand-in host (`/c/…` on Windows, for Git Bash).
fn standin_url(host: &str, path: &Path) -> PathBuf {
    let text = support::path_arg(path);
    let on_host = match text.as_bytes() {
        [drive, b':', rest @ ..] if cfg!(windows) => format!(
            "/{}{}",
            char::from(*drive).to_ascii_lowercase(),
            String::from_utf8_lossy(rest)
        ),
        _ => text,
    };
    PathBuf::from(format!("ssh://{host}{on_host}"))
}

#[test]
fn a_repository_on_an_ssh_host_shows_the_same() {
    gitbello_core::ssh::enable_stand_in();
    let repo = TestRepo::init();
    repo.write(".gitignore", "build/\n");
    repo.commit("src/a b.txt", "a\n", "a");
    repo.write("src/ñ.txt", "n\n");
    repo.write("build/out/x.o", "x");
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    rt.set_remote_tags_dir(None);
    let key = rt.open(&standin_url("filesview.standin", repo.path()));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.status().is_some() && s.refs().is_some())
    });
    show(&mut rt, &key);
    open_folder(&mut rt, &key, "src");
    open_folder(&mut rt, &key, "build");
    assert_eq!(
        rows(&rt, &key),
        [
            "build/ (ignored)",
            "  out + (ignored)",
            "src/ 1",
            "  a b.txt",
            "  ñ.txt ?",
            ".gitignore ?",
        ]
    );
    show_version(&mut rt, &key, "main");
    assert_eq!(rows(&rt, &key), ["src/", "  a b.txt"]);
}

/// The tabs in their order: `*` before the current one, the preview tab in
/// brackets.
fn tabs(rt: &Runtime, key: &Path) -> String {
    let tabs = view(rt, key).tabs();
    let current = tabs.current().map(|t| t.id);
    let names: Vec<String> = tabs
        .all()
        .iter()
        .map(|t| {
            let mark = if Some(t.id) == current { "*" } else { "" };
            if t.preview {
                format!("{mark}[{}]", t.path)
            } else {
                format!("{mark}{}", t.path)
            }
        })
        .collect();
    names.join(" ")
}

/// The current tab's file: its kind and, of a text, the lines its viewer
/// shows.
fn file(rt: &Runtime, key: &Path) -> String {
    let files = view(rt, key);
    let Some(kind) = files.file_kind() else {
        return "-".to_owned();
    };
    let shown = files.file().expect("a file");
    let text: Vec<String> = match shown.old_file() {
        Some(old) => (1..=old.line_count())
            .filter_map(|n| old.line(n))
            .map(|line| String::from_utf8_lossy(line).into_owned())
            .collect(),
        None => Vec::new(),
    };
    // An empty file of the working copy has its line 1 to type in.
    let empty = *kind == OpenKind::Text && text.is_empty() && files.version().is_working_copy();
    assert_eq!(
        shown.layout().row_count(false),
        text.len() + usize::from(empty)
    );
    if *kind != OpenKind::Text {
        return format!("<{}>", kind.id());
    }
    let link = if files.file_is_link() { "-> " } else { "" };
    format!("{link}{}", text.join("|"))
}

fn wait(rt: &mut Runtime, key: &Path) -> Vec<RuntimeEvent> {
    poll_until(rt, |rt, _| view(rt, key).is_settled())
}

fn open_file(rt: &mut Runtime, key: &Path, path: &str, keep: bool) -> String {
    rt.open_in_files(key, path, keep);
    wait(rt, key);
    file(rt, key)
}

fn tab(rt: &Runtime, key: &Path, path: &str) -> u64 {
    let mut tabs = view(rt, key).tabs().all().iter();
    tabs.find(|t| t.path == path).expect("a tab").id
}

#[test]
fn open_files_follow_the_version() {
    let repo = TestRepo::init();
    repo.write("src/a b.rs", "fn one() {}\n");
    repo.write("docs/é.md", "# One\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "one"]);
    repo.branch("topic");
    let first = repo.head();
    repo.write("src/a b.rs", "fn two() {}\n");
    repo.commit("late.txt", "late\n", "two");
    repo.git(&["commit", "--quiet", "-am", "two and a half"]);
    repo.write("src/a b.rs", "fn disk() {}\n");

    let (mut rt, key) = open(&repo);
    show(&mut rt, &key);
    assert_eq!(
        open_file(&mut rt, &key, "src\\a b.rs", false),
        "fn disk() {}"
    );
    assert_eq!(open_file(&mut rt, &key, "docs/é.md", false), "# One");
    assert_eq!(tabs(&rt, &key), "*[docs/é.md]");
    assert_eq!(open_file(&mut rt, &key, "docs/é.md", true), "# One");
    assert_eq!(open_file(&mut rt, &key, "late.txt", true), "late");
    assert_eq!(
        open_file(&mut rt, &key, "src/a b.rs", false),
        "fn disk() {}"
    );
    assert_eq!(tabs(&rt, &key), "docs/é.md late.txt *[src/a b.rs]");
    // Nothing outside the repository opens.
    assert_eq!(open_file(&mut rt, &key, "../x", true), "fn disk() {}");

    // A tab keeps its path in each version; a file not there says so.
    show_version(&mut rt, &key, "topic");
    assert_eq!(file(&rt, &key), "fn one() {}");
    let late = tab(&rt, &key, "late.txt");
    rt.select_files_tab(&key, late);
    wait(&mut rt, &key);
    assert_eq!(file(&rt, &key), "<missing>");
    let lacks = |rt: &Runtime, path: &str| view(rt, &key).lacks(path);
    assert!(lacks(&rt, "late.txt") && !lacks(&rt, "docs/é.md"));
    show_version(&mut rt, &key, "");
    assert_eq!(file(&rt, &key), "late");
    assert!(!lacks(&rt, "late.txt") && lacks(&rt, "docs/gone.md"));
    let path = tab(&rt, &key, "src/a b.rs");
    rt.select_files_tab(&key, path);
    // Kept from before, so it shows at once.
    assert_eq!(file(&rt, &key), "fn disk() {}");
    wait(&mut rt, &key);

    // A change on disk, a deletion and the file back.
    repo.write("src/a b.rs", "fn disk() {}\nfn more() {}\n");
    refresh(&mut rt, &key);
    assert_eq!(file(&rt, &key), "fn disk() {}|fn more() {}");
    // One that finds the same reads nothing again.
    let text = |rt: &Runtime| view(rt, &key).file()?.old_file().map(std::ptr::from_ref);
    let before = text(&rt);
    refresh(&mut rt, &key);
    assert_eq!(text(&rt), before);
    std::fs::remove_file(repo.path().join("src/a b.rs")).expect("remove");
    refresh(&mut rt, &key);
    assert_eq!(file(&rt, &key), "<missing>");
    assert_eq!(tabs(&rt, &key), "docs/é.md late.txt *[src/a b.rs]");
    repo.git(&["checkout", "--quiet", "--", "."]);
    refresh(&mut rt, &key);
    assert_eq!(file(&rt, &key), "fn two() {}");

    // The branch viewed moves: its own file is read again.
    show_version(&mut rt, &key, "topic");
    assert_eq!(file(&rt, &key), "fn one() {}");
    repo.git(&["branch", "--force", "topic", "main"]);
    refresh(&mut rt, &key);
    assert_eq!(file(&rt, &key), "fn two() {}");

    // A version and a file in one step: nothing of the version before is
    // shown of it, not even when git has to look the version up.
    rt.open_in_files_at(&key, &first, "docs/é.md", false);
    rt.open_in_files(&key, "late.txt", false);
    assert_eq!(file(&rt, &key), "fn two() {}");
    let mut shown = Vec::new();
    poll_until(&mut rt, |rt, _| {
        shown.push(file(rt, &key));
        view(rt, &key).is_settled()
    });
    shown.dedup();
    assert_eq!(shown, ["fn two() {}", "<missing>"]);
    assert_eq!(tabs(&rt, &key), "docs/é.md *late.txt [src/a b.rs]");
    let version = view(&rt, &key).version().clone();
    assert_eq!(
        (version.oid(), version.ref_name()),
        (Some(first.as_str()), None)
    );
    // One that isn't there opens nothing, but what was asked for apart.
    rt.open_in_files_at(&key, "nowhere", "docs/new.md", true);
    rt.open_in_files(&key, "docs/é.md", false);
    let events = wait(&mut rt, &key);
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::FilesVersionFailed { spec, .. } if spec == "nowhere")));
    assert_eq!(view(&rt, &key).version(), &version);
    assert_eq!(tabs(&rt, &key), "*docs/é.md late.txt [src/a b.rs]");

    // Closing shows the last one looked at.
    let current = tab(&rt, &key, "docs/é.md");
    rt.close_files_tab(&key, current);
    wait(&mut rt, &key);
    assert_eq!(tabs(&rt, &key), "*late.txt [src/a b.rs]");
    rt.step_files_tab(&key, true);
    rt.move_files_tab(&key, path_of(&rt, &key), 0);
    rt.keep_files_tab(&key, path_of(&rt, &key));
    rt.set_files_tab_view(&key, path_of(&rt, &key), "line 3");
    wait(&mut rt, &key);
    assert_eq!(tabs(&rt, &key), "*src/a b.rs late.txt");

    // Saved and restored, on a branch and once that is gone.
    show_version(&mut rt, &key, "topic");
    open_folder(&mut rt, &key, "src");
    let state = rt.files_state(&key).expect("a state");
    let tree = rows(&rt, &key);
    rt.close_files(&key);
    assert!(rt.repo(&key).expect("open").files_view().is_none());
    rt.restore_files(&key, &state);
    assert_eq!(tabs(&rt, &key), "*src/a b.rs late.txt");
    show(&mut rt, &key);
    assert_eq!(file(&rt, &key), "fn two() {}");
    assert_eq!(rows(&rt, &key), tree);
    assert_eq!(view(&rt, &key).tabs().all()[0].view, "line 3");
    assert_eq!(rt.files_state(&key), Some(state.clone()));

    // On a commit, which git resolves in a job: the version it will show is
    // known at once. A file opened meanwhile joins the tabs.
    rt.close_files(&key);
    rt.restore_files(&key, &state.replace("refs/heads/topic", &first));
    assert_eq!(view(&rt, &key).restoring_version(), Some(first.as_str()));
    assert!(view(&rt, &key).shows(&first) && !view(&rt, &key).shows(""));
    rt.open_in_files(&key, "docs/é.md", false);
    show(&mut rt, &key);
    assert_eq!(view(&rt, &key).restoring_version(), None);
    assert!(view(&rt, &key).shows(&first));
    assert_eq!(tabs(&rt, &key), "src/a b.rs *[docs/é.md] late.txt");

    // Closed while it shows, it has nothing to keep.
    rt.close_files(&key);
    show(&mut rt, &key);
    assert_eq!(rt.files_state(&key), None);
    drop(rt);

    repo.git(&["branch", "--quiet", "-D", "topic"]);
    // git would take the name for this tag.
    repo.git(&["tag", "refs/heads/topic"]);
    let (mut rt, key) = open(&repo);
    rt.restore_files(&key, &state);
    rt.set_files_visible(&key, true);
    let events = wait(&mut rt, &key);
    let lost = events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::FilesVersionLost { name, .. } if name == "topic"));
    assert!(lost && view(&rt, &key).version().is_working_copy());
    assert_eq!(file(&rt, &key), "fn two() {}");
    assert_eq!(tabs(&rt, &key), "*src/a b.rs late.txt");
}

/// The current tab.
fn path_of(rt: &Runtime, key: &Path) -> u64 {
    view(rt, key).tabs().current().expect("a tab").id
}

#[test]
fn every_kind_of_file_opens_as_what_it_is() {
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x03";
    let repo = TestRepo::init();
    let bytes = |path: &str, bytes: &[u8]| {
        std::fs::write(repo.path().join(path), bytes).expect("write");
    };
    repo.write(".gitignore", "ignored.txt\n/away\n");
    repo.write("text.rs", "/* a\nb */ fn c() {}\n");
    repo.write("empty.txt", "");
    repo.write("doc.md", "# Title\n\n![p](pic.png)\n");
    bytes("pic.png", PNG);
    repo.write(
        "pointer.png",
        "version https://git-lfs.github.com/spec/v1\n",
    );
    bytes("data.bin", b"a\0b");
    bytes("utf16.txt", b"\xFF\xFEh\0i\0\n\0");
    bytes("large.txt", &b"line\n".repeat(1_700_000));
    bytes("large.bin", &vec![0; 8_500_000]);
    repo.git(&["add", "-A"]);
    repo.write("target", "text.rs");
    let blob = repo.git(&["hash-object", "-w", "target"]);
    std::fs::remove_file(repo.path().join("target")).expect("remove");
    for link in ["link", "link.png"] {
        repo.git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("120000,{blob},{link}"),
        ]);
    }
    repo.commit("a.txt", "a\n", "all but the submodule");
    let commit = repo.head();
    stage_submodule(&repo, "sub", &commit);
    repo.git(&["commit", "--quiet", "-m", "the submodule"]);
    repo.git(&["checkout", "--quiet", "--", "link", "link.png"]);
    let nested = repo.path().join("nested");
    repo.git(&["init", "--quiet", &support::path_arg(&nested)]);
    std::fs::write(nested.join("in.txt"), "in\n").expect("write");
    repo.write("ignored.txt", "ignored\n");
    // Another version's folder is a link here: not looked behind.
    let outside = support::TempDir::new("outside");
    std::fs::write(outside.path().join("secret.txt"), "secret\n").expect("write");
    link_folder(outside.path(), &repo.path().join("away"));

    let both = [
        ("text.rs", "/* a|b */ fn c() {}"),
        ("empty.txt", ""),
        ("doc.md", "# Title||![p](pic.png)"),
        ("pic.png", "<image>"),
        ("pointer.png", "version https://git-lfs.github.com/spec/v1"),
        ("data.bin", "<binary>"),
        ("utf16.txt", "hi"),
        ("large.txt", "<too_large>"),
        ("large.bin", "<binary>"),
        ("link", "-> text.rs"),
        ("link.png", "-> text.rs"),
        ("sub", "<submodule>"),
        ("nowhere/x.txt", "<missing>"),
    ];
    let (mut rt, key) = open(&repo);
    // Before the tree is listed, then with it.
    rt.set_files_visible(&key, true);
    for version in ["", "main"] {
        rt.set_files_version(&key, version);
        for (path, expected) in both {
            assert_eq!(open_file(&mut rt, &key, path, false), expected, "{path}");
            let files = view(&rt, &key);
            let state = files.file().expect("a file");
            match path {
                "text.rs" => {
                    assert_ne!(state.syntax(), Syntax::plain());
                    // The second line starts inside the comment.
                    assert!(!state.state_before(false, Some(2), Some(2)).is_start());
                }
                "pic.png" => {
                    let image = &state.images().expect("a picture").new;
                    assert_eq!(image.size(), Some(PNG.len() as u64));
                }
                "sub" => {
                    let oid = commit.clone();
                    assert_eq!(files.file_kind(), Some(&OpenKind::Submodule { oid }));
                }
                _ => {}
            }
        }
        // The pictures of a document are read after it.
        rt.open_in_files(&key, "doc.md", false);
        poll_until(&mut rt, |rt, _| {
            let state = view(rt, &key).file();
            state.is_some_and(|s| !s.is_loading() && s.markdown_images_ready())
        });
        let state = view(&rt, &key).file().expect("a file");
        assert_eq!(state.markdown().expect("a document").blocks.len(), 2);
        assert!(state.markdown_image(0).is_some());
        // Read all the same once asked for.
        assert_eq!(open_file(&mut rt, &key, "large.txt", false), "<too_large>");
        rt.load_file_anyway(&key);
        wait(&mut rt, &key);
        assert!(file(&rt, &key).starts_with("line|line|"));
    }
    assert_eq!(open_file(&mut rt, &key, "nested", false), "<missing>");
    show_version(&mut rt, &key, "");
    assert_eq!(file(&rt, &key), "<repo>");
    assert_eq!(open_file(&mut rt, &key, "ignored.txt", false), "ignored");
    assert_eq!(
        open_file(&mut rt, &key, "away/secret.txt", false),
        "<missing>"
    );
    let away = open_file(&mut rt, &key, "away", false);
    assert!(away.starts_with("-> "), "{away}");
}

#[test]
fn an_open_file_takes_typing_and_nothing_else() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "one\ntwo\n", "a");
    repo.write("a.txt", "one\nchanged\nadded\n");
    let (mut rt, key) = open(&repo);
    show(&mut rt, &key);
    // The same file's diff beside it takes everything the open file must not.
    rt.select_change(&key, Path::new("a.txt"), false);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).expect("open").can_pick_lines()
    });
    assert!(rt.move_lines_in(&key, DiffSlot::Changes, MoveTarget::NewGroup, &[1, 2]));
    assert_eq!(open_file(&mut rt, &key, "a.txt", true), "one|changed|added");
    let slot = DiffSlot::Files;
    let modes = [PatchMode::Stage, PatchMode::Unstage, PatchMode::Discard];
    for commit in [false, true] {
        let state = rt.repo(&key).expect("open");
        assert!(!state.can_pick_lines_in(slot));
        assert!(state.line_picks(slot).is_empty());
        assert!(!state.as_staged_in(slot));
        assert!(!state.can_shelve_lines_in(slot));
        // Typing is for the working copy's (tests/files_editing.rs).
        assert_eq!(state.draft_editable_in(slot), !commit);
        assert!(state.conflict_in(slot).is_none());
        for mode in modes {
            assert!(!state.can_apply_lines_in(slot, mode));
            assert!(rt.apply_lines_in(&key, slot, &[0, 1, 2], mode).is_none());
        }
        assert!(rt.shelve_lines_in(&key, slot, &[1, 2], "x").is_none());
        assert!(!rt.pick_lines_in(&key, slot, &[1, 2], false));
        assert!(!rt.move_lines_to_group(&key, slot, 2, &[1, 2]));
        for target in [MoveTarget::NewGroup, MoveTarget::Ungrouped] {
            assert!(!rt.move_lines_in(&key, slot, target, &[1, 2]));
        }
        assert_eq!(rt.begin_draft(&key, slot), !commit);
        let drafted = rt.repo(&key).expect("open").draft_status().target;
        assert_eq!(drafted == Some(slot), !commit);
        // What changes a diff's own rows leaves the file whole.
        rt.show_whole_diff(&key, slot, false);
        rt.show_whitespace(&key, slot);
        rt.show_conflict_changes(&key, slot, true);
        rt.set_diff_ignore_whitespace(!commit).expect("saved");
        wait(&mut rt, &key);
        let text = if commit {
            "one|two"
        } else {
            "one|changed|added"
        };
        assert_eq!(file(&rt, &key), text);

        // Find works on it as on a diff.
        let query = FindQuery::new("ONE", false, false).expect("a query");
        rt.set_find(&key, FindSlot::Diff(slot), Some(query));
        let state = rt.repo(&key).expect("open");
        let found = state.with_found(FindSlot::Diff(slot), false, |found, _| found.len());
        assert_eq!(found, Some(1));
        if !commit {
            show_version(&mut rt, &key, "main");
        }
    }
    let text = std::fs::read_to_string(repo.path().join("a.txt")).expect("read");
    assert_eq!(text, "one\nchanged\nadded\n");
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");
}

#[test]
fn a_shelf_is_a_version_with_its_new_files() {
    let repo = TestRepo::init();
    repo.write("src/a.txt", "one\n");
    repo.write("src/gone.txt", "gone\n");
    repo.git(&["add", "src"]);
    repo.commit("b.txt", "b\n", "base");
    repo.write("src/a.txt", "shelved\n");
    repo.write("src/é new.txt", "new\n");
    std::fs::remove_file(repo.path().join("src/gone.txt")).expect("remove");
    repo.git(&["stash", "push", "-u", "-m", "Fix it"]);
    let shelf = format!("shelf:{}", repo.git(&["rev-parse", "stash@{0}"]));

    let (mut rt, key) = open(&repo);
    show(&mut rt, &key);
    open_folder(&mut rt, &key, "src");
    rt.open_in_files_at(&key, &shelf, "src/é new.txt", false);
    wait(&mut rt, &key);
    assert_eq!(file(&rt, &key), "new");
    assert_eq!(view(&rt, &key).file_code(), "?");
    assert_eq!(
        rows(&rt, &key),
        ["src/ 1", "  a.txt", "  é new.txt ?", "b.txt"]
    );
    let version = view(&rt, &key).version().clone();
    assert_eq!(
        (version.spec(), version.display_name()),
        (shelf.as_str(), "Fix it")
    );
    // The commit that has it is the one its default app and pictures read.
    let shown = view(&rt, &key).file().expect("a file").target().clone();
    let untracked = repo.git(&["rev-parse", "stash@{0}^3"]);
    assert_eq!(shown.commit.map(|side| side.oid), Some(untracked));
    assert_eq!(open_file(&mut rt, &key, "src/a.txt", false), "shelved");
    assert_eq!(view(&rt, &key).file_code(), "");
    assert_eq!(open_file(&mut rt, &key, "src/gone.txt", false), "<missing>");

    // It comes back after a restart, also once the shelf is discarded.
    let saved = rt.files_state(&key).expect("a state");
    repo.git(&["stash", "drop"]);
    rt.close_files(&key);
    show(&mut rt, &key);
    rt.restore_files(&key, &saved);
    refresh(&mut rt, &key);
    assert_eq!(view(&rt, &key).version().spec(), shelf);
    assert_eq!(open_file(&mut rt, &key, "src/é new.txt", false), "new");
}

/// `locate_file` with `last_commit_with`'s answer.
#[test]
fn a_file_is_located_in_files_and_in_the_last_commit_with_it() {
    let repo = TestRepo::init();
    repo.commit("a b.txt", "a\n", "add a");
    repo.commit("a b.txt", "a two\n", "edit a");
    repo.git(&["rm", "--quiet", "a b.txt"]);
    repo.git(&["commit", "--quiet", "-m", "delete a"]);
    let deleted = repo.head();
    repo.commit("b.txt", "b\n", "add b");
    repo.commit("c.txt", "c\n", "add c");
    std::fs::remove_file(repo.path().join("c.txt")).expect("remove");
    repo.write("dir/new.txt", "new\n");

    let (mut rt, key) = open(&repo);
    let locate = |rt: &mut Runtime, path: &str, revs: &[&str]| {
        let revs = revs.iter().map(|r| (*r).to_owned()).collect();
        let asked = rt.locate_file(&key, path, revs).expect("asked");
        let mut found = None;
        poll_until(rt, |_, seen| {
            for event in seen {
                if let RuntimeEvent::FileLocated { job, found: f, .. } = event {
                    if *job == asked {
                        found = Some(f.clone().expect("found"));
                    }
                }
            }
            found.is_some()
        });
        let found = found.expect("found");
        (found.in_files, found.last.map(|c| c.subject))
    };
    let said = |in_files: bool, subject: &str| (in_files, Some(subject.to_owned()));
    // Files never showed: nothing is open in it.
    assert_eq!(locate(&mut rt, "b.txt", &[]), (false, None));
    show(&mut rt, &key);
    assert_eq!(locate(&mut rt, "b.txt", &[]), (true, None));
    assert_eq!(locate(&mut rt, "dir/", &[]), (true, None));
    // Deleted in the working copy, by the commit shown, and long before.
    assert_eq!(locate(&mut rt, "c.txt", &["HEAD"]), said(false, "add c"));
    for rev in [deleted.as_str(), "HEAD"] {
        assert_eq!(locate(&mut rt, "a b.txt", &[rev]), said(false, "edit a"));
    }
    // Never there, a revision git doesn't know, then one that has it.
    assert_eq!(locate(&mut rt, "none.txt", &["HEAD"]), (false, None));
    let revs = ["no such rev", "HEAD~4"];
    assert_eq!(locate(&mut rt, "a b.txt", &revs), said(false, "add a"));
    // Files shows a version that has it.
    show_version(&mut rt, &key, "HEAD~3");
    assert_eq!(locate(&mut rt, "a b.txt", &["HEAD"]), said(true, "edit a"));
    assert_eq!(locate(&mut rt, "dir/", &[]), (false, None));
}
