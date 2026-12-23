//! Finding definitions on a real repository: each version's files
//! (untracked, staged, a commit's, unsaved edits), the order they are listed
//! in, and the runtime's lookups with Back.

use crate::support;

use std::path::PathBuf;

use gitbello_core::backend::CliBackend;
use gitbello_core::code_intel::{
    CodeIntel, Heuristics, Lookup, LookupRequest, Origin, TreeVersion,
};
use gitbello_core::git::CancelToken;
use gitbello_core::runtime::Runtime;
use support::rt::{open, poll_until};
use support::TestRepo;

fn at(path: &str, line: u32, column: usize) -> Option<Origin> {
    Some(Origin {
        path: PathBuf::from(path),
        line,
        column,
        text: None,
    })
}

fn look_up(repo: &TestRepo, name: &str, version: TreeVersion, origin: Option<Origin>) -> Lookup {
    let backend = CliBackend::new(repo.app_runner());
    let request = LookupRequest {
        name: name.to_owned(),
        version,
        origin,
    };
    Heuristics {
        backend: &backend,
        toplevel: repo.path(),
    }
    .definitions(&request, &CancelToken::new())
    .expect("definitions")
}

/// `path:line kind`, best first.
fn places(lookup: &Lookup) -> Vec<String> {
    lookup
        .found
        .iter()
        .map(|f| {
            let d = &f.definition;
            format!("{}:{} {}", f.path, d.line, d.kind.id())
        })
        .collect()
}

const VIEW: &str = "changes";

const MAIN: &str = "use git::open;

fn main() {
    let path = 1;
    open(path);
    self.path();
}

fn other() {
    path();
}
";

/// `open` in the same folder, elsewhere, in a C header (declared) and
/// source, and in Python; a call of it in a text file.
fn repo() -> TestRepo {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("src è/main.rs", MAIN, "Main");
    b.commit(
        "src è/git.rs",
        "/// Opens it.\npub fn open(path: u8) {\n    run(path)\n}\n",
        "Open",
    );
    b.commit("lib/a.rs", "impl A {\n    fn open(&self) {}\n}\n", "Lib");
    b.commit("lib/path.rs", "pub fn path() {}\n", "Path");
    b.commit("c/git.h", "int open(int row);\n", "Header");
    b.commit(
        "c/git.c",
        "int open(int row) {\n  return row;\n}\n",
        "Source",
    );
    b.commit("tool.py", "def open():\n    pass\n", "Tool");
    b.commit("notes.txt", "fn open() {}\n", "Notes");
    b.finish();
    repo
}

#[test]
fn definitions_come_from_the_version_and_nearest_first() {
    let repo = repo();
    let main = "src è/main.rs";
    let everywhere = [
        "src è/git.rs:2 function",
        "lib/a.rs:2 function",
        "c/git.c:1 function",
        "tool.py:1 function",
        "c/git.h:1 function",
    ];

    let open = look_up(&repo, "open", TreeVersion::Working, at(main, 5, 4));
    assert_eq!(places(&open), everywhere);
    assert!(!open.more);
    let first = &open.found[0];
    assert_eq!(first.definition.first_line, 1, "its comment comes along");
    assert_eq!(first.lines[0], b"/// Opens it.");
    assert_eq!(first.lines.len(), 4);
    assert_eq!(first.states.len(), 4);
    assert_eq!(open.found[1].definition.scope.as_deref(), Some("A"));

    // From C the C files come first, the body before the declaration.
    let from_c = look_up(&repo, "open", TreeVersion::Working, at("c/x.h", 1, 0));
    assert_eq!(
        places(&from_c)[..2],
        ["c/git.c:1 function", "c/git.h:1 function"]
    );

    // A local of the function it is in, not after a dot nor elsewhere.
    let path = |line, column| {
        places(&look_up(
            &repo,
            "path",
            TreeVersion::Working,
            at(main, line, column),
        ))
    };
    let local = "src è/main.rs:4 local";
    let function = "lib/path.rs:1 function";
    assert_eq!(path(5, 9), [local, function]);
    assert_eq!(path(6, 9), [function]);
    assert_eq!(path(10, 4), [function]);

    // Nothing, and what is not a name.
    for name in ["nowhere", "", "1x", "a b", "-e"] {
        let none = look_up(&repo, name, TreeVersion::Working, None);
        assert_eq!(none, Lookup::default(), "{name:?}");
    }

    // The same at a commit, whatever the working copy has.
    let head = TreeVersion::Rev(repo.head());
    let first_commit = TreeVersion::Rev("HEAD~7".to_owned());
    repo.write("lib/path.rs", "pub fn renamed() {}\n");
    repo.write("new file.rs", "struct Fresh;\n");
    assert_eq!(
        places(&look_up(&repo, "open", head.clone(), at(main, 5, 4))),
        everywhere
    );
    let first = look_up(&repo, "open", first_commit, at(main, 5, 4));
    assert!(first.found.is_empty());
    let found = |name: &str, version: &TreeVersion| {
        places(&look_up(&repo, name, version.clone(), None)).join(" ")
    };
    let renamed = "lib/path.rs:1 function";
    assert_eq!(found("renamed", &TreeVersion::Working), renamed);
    assert_eq!(found("renamed", &TreeVersion::Index), "");
    assert_eq!(found("Fresh", &TreeVersion::Working), "new file.rs:1 type");
    repo.git(&["add", "-A"]);
    assert_eq!(found("renamed", &TreeVersion::Index), renamed);
    assert_eq!(found("Fresh", &TreeVersion::Index), "new file.rs:1 type");
    assert_eq!(found("renamed", &head), "");

    // Unsaved edits: the only place that has the name.
    let mut edited = at(main, 1, 3).expect("origin");
    edited.text = Some(b"fn typed() {}\n".to_vec());
    let typed = look_up(&repo, "typed", TreeVersion::Working, Some(edited));
    assert_eq!(places(&typed), ["src è/main.rs:1 function"]);
}

#[test]
fn followed_names_go_back() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    let ready = |rt: &mut Runtime| {
        poll_until(rt, |rt, _| {
            rt.repo(&key)
                .and_then(|s| s.definitions(VIEW))
                .is_some_and(|d| !d.is_loading())
        });
    };
    let shown = |rt: &Runtime| {
        let state = rt.repo(&key).expect("repo");
        let open = state.definitions(VIEW).expect("a lookup");
        let count = open.lookup().map_or(0, |l| l.found.len());
        let name = open.request().name.clone();
        (name, count, open.selected(), state.definitions_behind(VIEW))
    };
    let work = TreeVersion::Working;

    rt.find_definitions(
        &key,
        VIEW,
        "open",
        work.clone(),
        at("src è/main.rs", 5, 4),
        false,
    );
    assert!(rt
        .repo(&key)
        .unwrap()
        .definitions(VIEW)
        .unwrap()
        .is_loading());
    ready(&mut rt);
    rt.select_definition(&key, VIEW, 1);
    rt.select_definition(&key, VIEW, 99);
    assert_eq!(shown(&rt), ("open".to_owned(), 5, 1, 0));

    rt.find_definitions(&key, VIEW, "path", work.clone(), None, true);
    ready(&mut rt);
    assert_eq!(shown(&rt), ("path".to_owned(), 1, 0, 1));
    assert!(rt.definitions_back(&key, VIEW));
    assert_eq!(shown(&rt), ("open".to_owned(), 5, 1, 0), "as it was");
    assert!(!rt.definitions_back(&key, VIEW));

    // Another view keeps its own.
    rt.find_definitions(&key, "history", "main", work.clone(), None, false);
    assert_eq!(shown(&rt), ("open".to_owned(), 5, 1, 0));

    // A name picked in a diff starts over; closing forgets everything.
    rt.find_definitions(&key, VIEW, "path", work.clone(), None, true);
    rt.find_definitions(&key, VIEW, "main", work, None, false);
    ready(&mut rt);
    assert_eq!(shown(&rt), ("main".to_owned(), 1, 0, 0));
    rt.close_definitions(&key, VIEW);
    assert!(rt.repo(&key).unwrap().definitions(VIEW).is_none());
}
