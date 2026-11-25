# Search

Search the text of every file of a worktree, or of one commit's tree, and go from a match to the file at its line.

```
[ abc1234 × ][ 🔍 login              12  ⚙ ]  | src/auth.rs                Working copy
▾ src/auth.rs                           3  |  12  fn check(token: &str) {
    12  fn login(user: &str)              |  13      login(user)        ← every match tinted,
    40  // login retries                  |  14  }                        the selected one stronger
▸ docs/UX.md                            9  |
```

## View

- A *Search* view joins the switch only while it is open, with a close × on its tab, like Compare and File history. One search per worktree; not restored on restart.
- **Opening it:** **Search in files…** (`search.open`, Ctrl+Shift+F, Edit menu, palette) opens the tab with a one-line text selection of the diff or blame on screen in the field, else the worktree's last search, selected, with the focus in the field. Fetch moved from Ctrl+Shift+F to Ctrl+Shift+R. History's commit menu has **Search in this commit…** (`commit.search`), which searches that commit's tree: its short hash shows as a chip before the field (the tooltip has its subject); a click on the chip goes back to the working copy.
- **Field:** runs as you type, 250 ms after the last key, each search replacing the one running. Its count is the number of matches (`10,000+` in the warning colour once capped). Enter and Shift+Enter step to the next and previous match, Down moves into the results, Escape clears. Its options popover (`OptionsPopover`): **Match case**, **Regex** (extended), **Whole word**, **Include untracked** (greyed for a commit) and **Files**, a text row of globs or folders separated by commas or spaces, `!` before one leaving its files out (`*.rs, !tests/`). The options count on the button; Clear (and `search.clear_options`) turns them off.
- **Results:** a header row per file (a fold arrow, the file name, its folder muted, its number of matches at the right) and its matching lines: the line number and the text without its leading blanks, every match tinted as History's search, `…` where a long line was clipped around its first match (500 characters are kept). Up and Down walk the matches, stopping on a folded file's header only; Left folds the file the cursor is in, Right opens a folded one; a click on a header folds or opens it. **Collapse all** and **Expand all** (`search.collapse_all`, `search.expand_all`) fold every file. F3 and Shift+F3 (`search.next_match`, `search.previous_match`, also in the field) step through the matches, wrapping, opening a folded file. The first match is selected when results arrive.
- **Stopped:** a search stops at 10,000 matches, with "Stopped at 10,000 matches. Narrow the search." under the results.
- **Empty and failed:** "Search the files" without text; "No matches" (with Clear options while an option is on); a failed search (an invalid regex) says why in place of the results.
- **Preview:** the selected match's file as the searched source has it (the working copy, or the commit's version), syntax-coloured, with one line-number column, every match tinted and the selected match's line more strongly (`SearchPreview`, a `DiffView` reading `marks` and `current`); it scrolls the selected line to the middle. The bar names the file and the source (Working copy or the commit's short hash). Text selects and copies as in any diff. A binary file, one too large to show (over the blame's size limit) or a deleted one says so instead.
- **Rerun:** a search of the working copy runs again after each status refresh (an edit, a checkout, a pull) behind the results shown, which it replaces once done, keeping the selected match (the nearest line of the same file) and the folded files; the preview reads the file again the same way. A commit's search never runs again.
- **A match's menu:** **Blame at this line** (`search.blame_line`, also Enter and double-click) opens File history with Blame on at the match's line, read from the commit searched; greyed "Not committed yet" for an untracked file. **File history** (Ctrl+Shift+H), Open, Show in file manager (the working copy's file; greyed "Searched a commit" for a commit), Copy path, Collapse all, Expand all. The preview's menu: Copy, Select all, Blame at this line, Open.
- Ctrl+F in Search focuses the field.

## Core

- `search.rs`: `SearchQuery` (text, case, regex, whole word, untracked, the path filter as pathspecs, the commit), `GrepParser` reading `git grep` records and the match ranges from the colour codes of `color.grep.match=reverse` (every other colour off), `SearchResults` (files in git's order with their lines, capped at `MAX_MATCHES`), `SearchLoader` (the job and its progress), `PreviewLoader` (one file's text and syntax, through the blame's source reader), `display_ranges` (match columns with tabs expanded).
- `backend/grep.rs`: `git -c color.grep.*… grep --color=always -n --no-column -I --null <options> -e <text> [<rev>] -- <pathspecs>`; exit 1 is no match, not an error; binary files are skipped (`-I`); no submodules.
- `runtime/repo_search.rs`: the worktree's search (`RepoSearch`): rows (a file, then its lines unless folded), the selected line kept by path and number, folds kept by path across runs, stepping, the quiet rerun after a status refresh and the preview swap. Events `RepoSearchChanged` and `RepoSearchPreviewChanged`.
- gdext: `search_repo(text, options)`, `close_repo_search`, `repo_search_info`, `repo_search_rows(start, count)`, `repo_search_select`, `repo_search_step`, `repo_search_fold`, `repo_search_fold_all`, `repo_search_preview_info`, `repo_search_preview_lines(start, count)`, signals `repo_search_changed` and `repo_search_preview_changed` (prefixed: History's commit search has `search_info` and `search_changed`). Results stay in Rust and are fetched in slices.
- `gitbello-cli search <root> <text> [--rev <rev>] [--case] [--regex] [--word] [--untracked] [--paths <filter>] [--lines a..b] [--time]` prints a line per match (`path:line: text`, matches in `[…]`) and, with `--time`, how long it took (read-only).
- UI: `godot/app/search/` (`SearchView`, `SearchResultsList`, `SearchPreview`); theme types `SearchResults`, `SearchFieldRow`, `SearchCapped`, `OptionsText` and `DiffView`'s `match_bg` and `match_current_bg`.
