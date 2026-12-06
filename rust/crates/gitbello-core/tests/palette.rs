//! The command palette's files and recent picks on a real repository:
//! tracked and changed files ranked for a query, and which remembered paths
//! still exist.

use crate::support;

use gitbello_core::palette::PaletteFile;
use support::rt::{open, poll_until};
use support::TestRepo;

fn paths(files: &[PaletteFile]) -> Vec<&str> {
    files.iter().map(|f| f.path.as_str()).collect()
}

#[test]
fn files_come_from_the_tracked_list_and_the_changes() {
    let repo = TestRepo::init();
    repo.commit("docs/guide è.md", "guide\n", "Add guide");
    repo.commit("src/app/main.gd", "main\n", "Add main");
    repo.write("notes/main todo.txt", "untracked\n");
    let (mut rt, key) = open(&repo);

    // Before the tracked files are listed only the changes are known.
    let state = rt.repo(&key).expect("repo");
    assert_eq!(
        paths(&state.palette_files("main", 8)),
        ["notes/main todo.txt"]
    );

    rt.load_history_paths(&key);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.palette_files("guide", 8).len() == 1)
    });
    let state = rt.repo(&key).expect("repo");
    let main = state.palette_files("main", 8);
    assert_eq!(
        paths(&main),
        ["src/app/main.gd", "notes/main todo.txt"],
        "the whole stem first"
    );
    assert!(main[0].score >= main[1].score);
    assert_eq!(paths(&state.palette_files("guide", 8)), ["docs/guide è.md"]);
    assert_eq!(paths(&state.palette_files("app/", 8)), ["src/app/main.gd"]);
    assert!(state.palette_files("", 8).is_empty());

    let asked = [
        "src/app/main.gd".to_owned(),
        "notes/main todo.txt".to_owned(),
        "src/gone.rs".to_owned(),
        "src/app/".to_owned(),
    ];
    assert_eq!(
        state.palette_paths_present(&asked),
        ["src/app/main.gd", "notes/main todo.txt"]
    );
}
