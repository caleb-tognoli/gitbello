//! Moved code over runtime state on a temporary repository: a function
//! moved (and re-indented) in the working copy reads as moved at both ends,
//! in the diff, its minimap and the change stops.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::diff::minimap::{
    change_row, overview, DiffMinimap, Mark, MinimapSource, OVERVIEW_MOVED,
};
use gitbello_core::diff::LineKind;
use support::rt::{open, poll_until};
use support::TestRepo;

const BEFORE: &str = "def parse_header(line):
    parts = line.split(':')
    return parts[0].strip()

class Parser:
    def body(self):
        return self.text

    def render(self):
        return draw(self.body())
";

const AFTER: &str = "class Parser:
    def body(self):
        return self.text

    def render(self):
        return draw(self.body())

    def parse_header(line):
        parts = line.split(':')
        return parts[0].strip()
";

#[test]
fn a_function_moved_into_a_class_reads_as_moved() {
    let repo = TestRepo::init();
    repo.commit("src/pärser.py", BEFORE, "base");
    repo.write("src/pärser.py", AFTER);
    let (mut rt, key) = open(&repo);
    let path = PathBuf::from("src/pärser.py");
    rt.select_change(&key, Path::new(&path), false);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.diff())
            .is_some_and(|d| d.target().path == path && !d.is_loading() && d.diff().is_some())
    });
    let state = rt.repo(&key).unwrap();
    let shown = state.diff().unwrap();
    let diff = shown.diff().unwrap();

    let runs = diff.moved_runs();
    assert_eq!(runs.len(), 2, "one move, two ends");
    let (from, to) = (runs[0], runs[1]);
    assert_eq!(from.count, 3);
    assert_eq!(diff.line(from.first).unwrap().kind, LineKind::Removed);
    assert_eq!(diff.line(to.first).unwrap().kind, LineKind::Added);
    assert_eq!(diff.line(to.first).unwrap().new_line, Some(8));
    assert_eq!(diff.moved_counterpart(from.first + 1), Some(to.first + 1));
    // Re-indented: the added end's indentation is marked.
    assert_eq!(diff.moved_indent(to.first), Some((0, 4)));
    assert_eq!(diff.moved_indent(to.first + 1), Some((0, 8)));
    // The blank line removed with the function is a plain change.
    assert!((0..diff.line_count())
        .filter(|&i| diff.moved_run(i).is_none())
        .any(|i| diff.line(i).unwrap().kind == LineKind::Removed));

    let source = DiffMinimap::new(
        diff,
        shown.layout(),
        shown.old_file(),
        state.diff_picks(),
        false,
        shown.syntax(),
        shown.line_states(),
    );
    let marks: Vec<Mark> = (0..source.row_count())
        .filter_map(|r| source.row(r).left.map(|l| l.mark))
        .filter(|m| *m == Mark::Moved)
        .collect();
    assert_eq!(marks.len(), 6);
    assert!(overview(&source, source.row_count(), false)
        .iter()
        .any(|f| f & OVERVIEW_MOVED != 0));
    // F7 stops at each end: the removed end's block, then the added end's.
    let first = change_row(&source, 0, true).unwrap();
    let second = change_row(&source, first, true).unwrap();
    assert_eq!(source.row(first).left.unwrap().mark, Mark::Moved);
    assert!(second > first);
    assert!((second..source.row_count())
        .any(|r| source.row(r).left.is_some_and(|l| l.mark == Mark::Moved)));
}
