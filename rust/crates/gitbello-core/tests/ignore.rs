//! Ignore rules from the Changes view: previews, writing rules to
//! `.gitignore` and `info/exclude`, untracking and undo, on real temporary
//! repositories.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::changes::PickState;
use gitbello_core::config::Config;
use gitbello_core::git::GitErrorKind;
use gitbello_core::ignore::{IgnorePreview, IgnoreRule, IgnoreTarget, Untrack};
use gitbello_core::repo::FileState;
use gitbello_core::runtime::{Runtime, RuntimeEvent};
use support::rt::{finish, open, poll_until, settle, succeed};
use support::TestRepo;

fn shared(pattern: &str) -> IgnoreRule {
    IgnoreRule {
        pattern: pattern.to_owned(),
        target: IgnoreTarget::Shared {
            dir: PathBuf::new(),
        },
    }
}

fn preview(rt: &mut Runtime, key: &Path, rule: IgnoreRule) -> IgnorePreview {
    let job = rt.load_ignore_preview(key, rule).expect("preview starts");
    poll_until(rt, |_, ev| {
        ev.iter()
            .any(|e| matches!(e, RuntimeEvent::IgnorePreviewLoaded { job: j, .. } if *j == job))
    });
    rt.ignore_preview(key).expect("preview").clone()
}

/// Paths status lists (ignored ones left out).
fn listed(rt: &Runtime, key: &Path) -> Vec<String> {
    rt.repo(key)
        .and_then(|s| s.status())
        .map(|s| {
            s.changes
                .iter()
                .filter(|c| c.state != FileState::Ignored)
                .map(|c| c.path.to_string_lossy().replace('\\', "/"))
                .collect()
        })
        .unwrap_or_default()
}

fn index_has(repo: &TestRepo, path: &str) -> bool {
    !repo.git(&["ls-files", "--", path]).trim().is_empty()
}

/// A repository with tracked build output, plus untracked logs and assets.
fn project() -> TestRepo {
    let repo = TestRepo::init();
    repo.write("build/a.o", "object a\n");
    repo.commit("src/main.c", "int main;\n", "base");
    repo.git(&["add", "-f", "build/a.o"]);
    repo.git(&["commit", "-q", "-m", "track build output"]);
    repo.write("build/b.o", "object b\n");
    repo.write("logs/x.log", "log\n");
    repo.write("src/game/assets/hero.import", "import\n");
    repo.write("hero.import", "root import\n");
    repo
}

#[test]
fn local_rules_go_to_the_shared_exclude_file() {
    let repo = project();
    repo.git(&["add", "logs/x.log"]);
    repo.git(&["commit", "-q", "-m", "log"]);
    repo.write("logs/y.log", "y\n");
    let linked = repo.add_worktree("topic", "linked worktree é");
    fs::write(linked.join("notes.tmp"), "n\n").unwrap();
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    let key = rt.open(&linked);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.status().is_some())
    });

    let rule = IgnoreRule {
        pattern: "*.tmp".into(),
        target: IgnoreTarget::Local,
    };
    let job = rt.add_ignore_rule(&key, rule, Untrack::Keep);
    succeed(&mut rt, &key, job);
    let exclude = fs::read_to_string(repo.path().join(".git/info/exclude")).unwrap();
    assert!(
        exclude.ends_with("\n*.tmp\n") || exclude == "*.tmp\n",
        "{exclude:?}"
    );
    assert!(!listed(&rt, &key).contains(&"notes.tmp".to_owned()));
    assert!(!linked.join(".gitignore").exists());
    // The main worktree sees it too.
    fs::write(repo.path().join("main.tmp"), "m\n").unwrap();
    assert!(repo
        .git(&["status", "--porcelain"])
        .lines()
        .all(|l| !l.contains("main.tmp")));
}

#[test]
fn paths_with_spaces_and_non_ascii() {
    let repo = TestRepo::init();
    repo.commit("readme.txt", "r\n", "base");
    repo.write("dir é/a b [1].log", "x\n");
    repo.write("dir é/keep.log", "k\n");
    let (mut rt, key) = open(&repo);
    let list =
        gitbello_core::ignore::suggestions(&[PathBuf::from("dir é/a b [1].log")], Path::new(""));
    let file_rule = shared(&list[0].pattern);
    assert_eq!(file_rule.pattern, "/dir é/a b \\[1].log");
    let seen = preview(&mut rt, &key, file_rule.clone());
    assert_eq!(seen.hidden_sample, vec![PathBuf::from("dir é/a b [1].log")]);
    let job = rt.add_ignore_rule(&key, file_rule, Untrack::Keep);
    succeed(&mut rt, &key, job);
    let shown = listed(&rt, &key);
    assert!(
        !shown.contains(&"dir é/a b [1].log".to_owned()),
        "{shown:?}"
    );
    assert!(shown.contains(&"dir é/keep.log".to_owned()), "{shown:?}");
}

/// Rules on one repository walked as cases: previews (hidden changes,
/// tracked matches, a rule matching everything), a rule added (once) and
/// undone, quick rules refused over tracked files, Edit → Undo taking back
/// the newest file-level change and each undo entry tied to its job, an
/// undo after an outside edit, and a nested `.gitignore` keeping CRLF.
#[test]
fn rules_preview_add_and_undo() {
    use gitbello_core::undo_order::UndoKind;
    let repo = project();
    fs::write(repo.path().join("src/.gitignore"), "*.bak\r\n").unwrap();
    let (mut rt, key) = open(&repo);

    // Previews.
    let build = preview(&mut rt, &key, shared("/build/"));
    assert_eq!(
        build.hidden_sample,
        vec![PathBuf::from("build/b.o")],
        "preview"
    );
    assert_eq!(
        build.tracked_sample,
        vec![PathBuf::from("build/a.o")],
        "preview"
    );
    assert!(!build.exists, "preview");
    assert_eq!(build.warning, None, "preview");
    let logs = preview(&mut rt, &key, shared("*.log"));
    assert_eq!((logs.hidden_count, logs.tracked_count), (1, 0), "preview");
    let below = preview(&mut rt, &key, shared("/src/game/**/*.import"));
    assert_eq!(
        below.hidden_sample,
        vec![PathBuf::from("src/game/assets/hero.import")],
        "preview"
    );
    let everywhere = preview(&mut rt, &key, shared("*.import"));
    assert_eq!(everywhere.hidden_count, 2, "preview");
    let everything = preview(&mut rt, &key, shared("*"));
    assert_eq!(
        everything.warning.map(|w| w.id()),
        Some("matches_everything"),
        "preview"
    );

    // A rule added, again (nothing written, no undo behind it), undone.
    assert!(listed(&rt, &key).contains(&"logs/x.log".to_owned()), "add");
    let job = rt.add_ignore_rule(&key, shared("*.log"), Untrack::Keep);
    succeed(&mut rt, &key, job);
    assert_eq!(
        fs::read_to_string(repo.path().join(".gitignore")).unwrap(),
        "*.log\n",
        "add"
    );
    assert!(!listed(&rt, &key).contains(&"logs/x.log".to_owned()), "add");
    assert!(listed(&rt, &key).contains(&".gitignore".to_owned()), "add");
    assert!(preview(&mut rt, &key, shared("*.log")).exists, "add");
    let job = rt.add_ignore_rule(&key, shared("*.log"), Untrack::Keep);
    succeed(&mut rt, &key, job);
    assert_eq!(
        fs::read_to_string(repo.path().join(".gitignore")).unwrap(),
        "*.log\n",
        "add again"
    );
    assert!(rt.can_undo_ignore(&key), "add");
    let job = rt.undo_ignore(&key);
    succeed(&mut rt, &key, job);
    assert!(!repo.path().join(".gitignore").exists(), "add undone");
    assert!(
        listed(&rt, &key).contains(&"logs/x.log".to_owned()),
        "add undone"
    );
    assert!(!rt.can_undo_ignore(&key), "add undone");

    // Quick rules refuse when tracked files match.
    let job = rt.add_ignore_rule(&key, shared("/build/"), Untrack::RefuseIfTracked);
    let error = finish(&mut rt, &key, job).expect("refused");
    assert_eq!(error.kind, GitErrorKind::TrackedMatches, "quick");
    assert!(!repo.path().join(".gitignore").exists(), "quick");
    assert!(!rt.can_undo_ignore(&key), "quick");
    // Without tracked matches the quick rule goes through.
    let job = rt.add_ignore_rule(&key, shared("/logs/"), Untrack::RefuseIfTracked);
    succeed(&mut rt, &key, job);
    assert_eq!(
        fs::read_to_string(repo.path().join(".gitignore")).unwrap(),
        "/logs/\n",
        "quick"
    );
    let job = rt.undo_ignore(&key);
    succeed(&mut rt, &key, job);

    // Edit → Undo takes back the newest file-level change.
    repo.write("src/main.c", "int main; // edited\n");
    settle(&mut rt, &key);
    let newest = |rt: &Runtime| rt.repo(&key).and_then(|s| s.newest_undo());
    assert_eq!(newest(&rt), None, "newest");
    let job = rt.discard_files(&key, vec![PathBuf::from("src/main.c")]);
    succeed(&mut rt, &key, job);
    assert_eq!(newest(&rt), Some(UndoKind::Discard), "newest");
    let job = rt.add_ignore_rule(&key, shared("*.log"), Untrack::Keep);
    succeed(&mut rt, &key, job);
    assert_eq!(newest(&rt), Some(UndoKind::IgnoreRule), "newest");
    // Undoing the rule uncovers the discard before it.
    let job = rt.undo_ignore(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(newest(&rt), Some(UndoKind::Discard), "newest");
    let job = rt.undo_discard(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(newest(&rt), None, "newest");
    assert_eq!(
        fs::read_to_string(repo.path().join("src/main.c")).unwrap(),
        "int main; // edited\n",
        "newest"
    );

    // An undo that fails stays, and works once asked again.
    let discard = rt.discard_files(&key, vec![PathBuf::from("src/main.c")]);
    succeed(&mut rt, &key, discard);
    let folder = repo.path().join("src/main.c");
    fs::remove_file(&folder).unwrap();
    fs::create_dir(&folder).unwrap();
    let job = rt.undo_discard(&key);
    finish(&mut rt, &key, job).expect("a folder is in the way");
    assert_eq!(newest(&rt), Some(UndoKind::Discard), "failed undo");
    assert!(rt.repo(&key).unwrap().undo_live(discard.unwrap()));
    fs::remove_dir(&folder).unwrap();
    let job = rt.undo_discard(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(newest(&rt), None, "asked again");
    assert_eq!(
        fs::read_to_string(&folder).unwrap(),
        "int main; // edited\n",
        "asked again"
    );

    // Each undo entry stays tied to the job that pushed it.
    let live = |rt: &Runtime, job: Option<u64>| {
        rt.repo(&key)
            .is_some_and(|s| job.is_some_and(|j| s.undo_live(j)))
    };
    let discard = rt.discard_files(&key, vec![PathBuf::from("src/main.c")]);
    succeed(&mut rt, &key, discard);
    let rule = rt.add_ignore_rule(&key, shared("*.log"), Untrack::Keep);
    succeed(&mut rt, &key, rule);
    assert!(live(&rt, discard), "tied");
    assert!(live(&rt, rule), "tied");
    // Edit → Undo takes the rule back: its entry goes, the discard's stays.
    let job = rt.undo_ignore(&key);
    assert!(!live(&rt, rule), "tied: popped as soon as the undo starts");
    succeed(&mut rt, &key, job);
    assert!(live(&rt, discard), "tied");
    // The undo job itself pushed no entry.
    assert!(!live(&rt, job), "tied");
    let job = rt.undo_discard(&key);
    assert!(!live(&rt, discard), "tied");
    succeed(&mut rt, &key, job);

    // Undo after an outside edit removes only the rule's lines; with them
    // gone it is refused.
    let job = rt.add_ignore_rule(&key, shared("*.log\n/build/"), Untrack::Keep);
    succeed(&mut rt, &key, job);
    let gitignore = repo.path().join(".gitignore");
    fs::write(&gitignore, "# mine\n*.log\n/build/\nnode_modules/\n").unwrap();
    let job = rt.undo_ignore(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(
        fs::read_to_string(&gitignore).unwrap(),
        "# mine\nnode_modules/\n",
        "outside edit"
    );
    let job = rt.add_ignore_rule(&key, shared("*.log"), Untrack::Keep);
    succeed(&mut rt, &key, job);
    fs::write(&gitignore, "node_modules/\n").unwrap();
    let job = rt.undo_ignore(&key);
    let error = finish(&mut rt, &key, job).expect("refused");
    assert_eq!(error.kind, GitErrorKind::Stale, "outside edit");
    assert_eq!(
        fs::read_to_string(&gitignore).unwrap(),
        "node_modules/\n",
        "outside edit"
    );

    // A nested .gitignore keeps CRLF and scopes the rule.
    assert_eq!(
        rt.ignore_files(&key, &[PathBuf::from("src/game/assets/hero.import")]),
        vec![PathBuf::new(), PathBuf::from("src")],
        "nested"
    );
    assert_eq!(
        rt.ignore_files(&key, &[PathBuf::from("hero.import")]),
        vec![PathBuf::new()],
        "nested"
    );
    let rule = IgnoreRule {
        pattern: "*.import".into(),
        target: IgnoreTarget::Shared { dir: "src".into() },
    };
    let seen = preview(&mut rt, &key, rule.clone());
    assert_eq!(
        seen.hidden_sample,
        vec![PathBuf::from("src/game/assets/hero.import")],
        "nested"
    );
    let job = rt.add_ignore_rule(&key, rule, Untrack::Keep);
    succeed(&mut rt, &key, job);
    assert_eq!(
        fs::read(repo.path().join("src/.gitignore")).unwrap(),
        b"*.bak\r\n*.import\r\n",
        "nested"
    );
    let shown = listed(&rt, &key);
    assert!(
        !shown.contains(&"src/game/assets/hero.import".to_owned()),
        "nested"
    );
    assert!(shown.contains(&"hero.import".to_owned()), "nested");
}

/// Untracking with a rule: refused when staged content would be lost; Undo
/// restores untracked files with their staged content; untracked build
/// output stays on disk and the commit removes it.
#[test]
fn untracking_keeps_files_on_disk_and_undo_restores_the_index() {
    let repo = project();
    repo.commit("conf/app.cfg", "v1\n", "config");
    repo.write("conf/app.cfg", "v2\n");
    repo.git(&["add", "conf/app.cfg"]);
    repo.write("conf/app.cfg", "v3\n");
    let (mut rt, key) = open(&repo);

    // Staged content that would be lost: refused, the rule taken back.
    let job = rt.add_ignore_rule(&key, shared("/conf/"), Untrack::Remove);
    assert!(finish(&mut rt, &key, job).is_some(), "refused");
    assert!(index_has(&repo, "conf/app.cfg"), "refused");
    assert!(
        !repo.path().join(".gitignore").exists(),
        "refused: the rule is taken back"
    );

    // Undo restores the untracked file with its staged content.
    repo.write("conf/app.cfg", "v2\n");
    settle(&mut rt, &key);
    let staged = repo.git(&["ls-files", "-s", "--", "conf/app.cfg"]);
    let job = rt.add_ignore_rule(&key, shared("/conf/"), Untrack::Remove);
    succeed(&mut rt, &key, job);
    assert!(!index_has(&repo, "conf/app.cfg"), "untracked");
    let job = rt.undo_ignore(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(
        repo.git(&["ls-files", "-s", "--", "conf/app.cfg"]),
        staged,
        "undo"
    );
    assert!(!repo.path().join(".gitignore").exists(), "undo");
    assert_eq!(
        fs::read_to_string(repo.path().join("conf/app.cfg")).unwrap(),
        "v2\n",
        "undo"
    );

    // Untracking keeps the file; the commit removes it. Leave .gitignore
    // out first: untracking includes it again.
    fs::write(repo.path().join(".gitignore"), "*.tmp\n").unwrap();
    settle(&mut rt, &key);
    rt.pick_files(&key, &[PathBuf::from(".gitignore")], false);
    let job = rt.add_ignore_rule(&key, shared("/build/"), Untrack::Remove);
    succeed(&mut rt, &key, job);
    assert!(
        repo.path().join("build/a.o").is_file(),
        "the file stays on disk"
    );
    assert!(!index_has(&repo, "build/a.o"), "build");
    assert_eq!(
        fs::read_to_string(repo.path().join(".gitignore")).unwrap(),
        "*.tmp\n/build/\n",
        "build"
    );
    let state = rt.repo(&key).unwrap();
    assert_eq!(
        state.selection().state(Path::new(".gitignore")),
        PickState::All,
        "build"
    );
    assert_eq!(
        state.selection().state(Path::new("build/a.o")),
        PickState::All,
        "build"
    );
    assert!(
        !listed(&rt, &key).contains(&"build/b.o".to_owned()),
        "build"
    );
    let job = rt.commit(&key, "Stop tracking build output\n".into(), false);
    succeed(&mut rt, &key, job);
    let tree = repo.git(&["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(!tree.contains("build/a.o"), "{tree}");
    assert!(tree.contains(".gitignore"), "{tree}");
    assert!(repo.path().join("build/a.o").is_file(), "commit");
    assert!(
        listed(&rt, &key).iter().all(|p| !p.starts_with("build/")),
        "commit"
    );
}
