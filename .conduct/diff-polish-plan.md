# Histogram diffs and diff viewer polish: build plan

Four diff items, planned with Caleb on 2026-12-05. Each step's full context is in its backlog item's file (on Caleb's board, outside the repo; workers get the paths in their brief).

## 1. Histogram in the draft differ (#198)

Port git's xhistogram (`xdiff/xhistogram.c`), with its fall-back to Myers on regions whose chains run long, into `rust/crates/gitbello-core/src/draft/xdiff.rs`, selectable through `xdiff::Options` beside `minimal`.

- **Done when:** `tests/draft_diff.rs` compares the draft's diff with real `git diff --diff-algorithm=histogram` runs over samples that include an inserted function between two others, repeated lines that trigger the Myers fall-back, CRLF files and a missing final newline, and every existing Myers comparison still passes.
- **Out:** porting patience.

## 2. Histogram for every diff the app runs (#198)

Every git command that computes a diff for the app (Changes, staged, History, Compare, shelves, line and file history patches) passes `--diff-algorithm=histogram` when the repository's `diff.algorithm` is unset (read once per repository through `GitRunner`); a set `diff.algorithm` is respected (no flag). Drafts take the same algorithm git ran: histogram by default, `minimal` as today, `myers`/`default` Myers; `patience` keeps today's `matches_git = false` fallback.

- **Done when:** an inserted function diffs as one added block in Changes and History (core test on a temp repo); a repository with `diff.algorithm=myers` still gets Myers hunks; a fresh draft reports `matches_git` with histogram; partial staging, shelve lines, absorb and discard-lines tests pass; `diff_bench` timings before and after are in the summary; ARCHITECTURE's draft paragraph and `DIFF_VIEW.md` say which algorithm runs; a CHANGELOG line.
- **Out:** a Settings choice of algorithm.

## 3. Diff options popover (#236, with #263)

Replace the diff header's ¶ toggle with an options popover in every `DiffPanel` header: a `Sliders` icon button styled like Blame's options (`DetailsIconButton`, with a badge), opening an `OptionsPopover` with two chips:

- **Show whitespace changes**: on = shown (the default); counted, so the badge lights while whitespace changes are hidden. Greyed, with the reason in its tooltip, where hiding doesn't apply (the editable Changes diff, added or deleted files, non-text content).
- **Show minimap**: not counted.

On image diffs, where neither applies, the button hides. The action `diff.ignore_whitespace` is relabelled **Show whitespace changes** and checked while they're shown (id and the `diff_ignore_whitespace` setting stay). The minimap toggle leaves the context menus (`Menus.diff()`, `Menus.conflict_block()`, Blame's and line history's menus) and stays in View → Diff and the palette; Blame's options popover gets a **Show minimap** chip. Then check every context menu for another lone check item and report any left.

- **Done when:** no ¶ button; the popover works in each diff header (Changes, History, Compare, shelves, resolver, line history) with the badge while hiding; `ignore_whitespace_smoke` and `diff_view_smoke` drive the popover; `diff_modes_screenshots --whitespace-repo`, `menus_screenshots` and `blame_screenshots` run in both themes and are looked at; `DIFF_VIEW.md`, `CHANGELOG.md` and `gitbello.csv` (EN/IT) updated.
- **Out:** a Settings section for diff options; Blame's other options.

## 4. Find in file polish (#143)

`convert::mark_found` (gdext) tints an unchanged line's matches only on the right side of a split row, as core counts them (removed lines left, added right); `DiffFind.open()` sets every option chip on and off from `last_options` each time the bar opens closed.

- **Done when:** side by side, the count equals the tinted matches (`find_in_file_screenshots` shots 07/17, both themes); `diff_find_smoke` asserts that a bar opened in another view after an options change shows the last find's chips.

## 5. Same pixels chip (#225)

After both sides of an image diff decode, compare their full-resolution data on the worker thread (never the downscaled previews); when size and pixels match, show a **Same pixels** chip in the image header beside the sizes, with a tooltip saying only the file's bytes changed. No chip when a side is only a preview or fails to decode. Modes stay.

- **Done when:** a re-encoded PNG pair added to the CLI's images fixture shows the chip and a one-pixel change doesn't (smoke); `image_diff_screenshots` shoots it in both themes; `DIFF_VIEW.md` (or the image viewer's doc), CHANGELOG and `gitbello.csv` updated.
- **Out:** flagging such files in the Changes list.
