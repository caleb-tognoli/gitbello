# Definitions and uses

Reading a diff, two questions come up about a name: what is it, and what else uses it.
**Find definition** and **Find uses** answer them in any version of the files.

## Picking a name

- **Where:** every text diff (Changes, History, Compare, Shelves; One file and All files),
  File history's blame, Files' text and Search's preview; not the conflict resolver, nor Compare's
  Versions mode.
- **Ctrl held** underlines the name under the mouse at once, whatever it is: nothing is
  looked up before the click. Keywords, numbers, strings and comments are not names.
- **Ctrl+click**, **Find definition** (`definition.open`, F12) and **Find uses**
  (`definition.uses`, Shift+F12). The actions take the name the menu was opened on, else
  the one the caret is in or just after, else the one a selection starts in. They are in the
  diff's, the blame's and the preview's menus, the Edit menu and the palette; greyed "Put the
  caret on a name" without one.
- **Version:** the one clicked. A diff's new side reads what it shows (the working copy, the
  index for a staged file, the commit), a removed line the version before; the blame its
  version, Files and Search's preview the one they show. Unsaved typing counts as the file's text.

## Finding definitions

There is no index: a lookup runs when asked, the same way at any version.
`git grep -l -w` names the files that have the word, and the rules of each file's language
read those.

- **Languages:** Rust, Zig, GDScript, Python, Ruby, JavaScript, TypeScript, C, C++, GLSL,
  Godot shaders, C#, Java, Dart, Kotlin, Swift, Go, PHP, PowerShell and shell. Files of
  other languages are not read.
- **Found:** functions, methods, types, enum cases, modules, constants, variables and
  members, macros, and in the function the name was picked in, its parameters and local
  variables.
- **Order:** the local declaration the name is in reach of (never after a `.`, `->` or `::`),
  then its own language's before the others' (C with C++, JavaScript with TypeScript, GLSL
  with Godot shaders), definitions with a body before declarations, the same file before its
  folder before the rest. At most 100.
- **Limits:** the rules read words, not types, so a method's name lists that method of every
  type. Files over 2 MB are left out, and at most 3,000 are read, nearest first.

## The Definitions tab

The matches show in a tab of the [panel under the diff](DIFF_VIEW.md#the-panel-under-the-diff),
beside Line history's; the view stays where it is. Ctrl+click leaves the focus in the diff,
F12 moves it to the matches.

- **Above the matches:** the name, the version when it is not the working copy ("at 1a2b3c4",
  "staged") and how many definitions there are. The tab opens at once, with the loading line.
- **Matches** (`DefinitionsList`, on the left): the file and line, the kind at the right, and
  under them what encloses the definition and its folder. **Enter** or a double-click opens the
  definition in [Files](FILES_VIEW.md#open-in-files): that version of the file, the caret on the
  name; [Back](UX.md#back-and-forward) (Alt+Left) returns to the view and the panel. A row's menu:
  **Open in ▸** and **Show in file manager** (greyed for a commit's version), **Copy path** |
  **Open in Files** (the same as Enter), **File history** (that version, on the line; greyed on a
  file not committed yet).
- **Code** (on the right): the selected definition whole, with the comments and attributes above
  it, its own line numbers and syntax colours, read-only. Past 2,000 lines it is cut.
- **Following names:** Ctrl+click and F12 work in the tab's code too, in the same version. The
  name goes on top of the one shown, and **Back** (`definition.back`, `<`; Alt+Left with the
  keyboard in the tab) returns to that one's row and scroll. The name already shown is not
  underlined and leads nowhere ("Already shown"); Find uses still takes it. Ctrl+click in Line history's code looks the name up in that commit.
- **Nothing found:** "No definition found" with **Find uses**.
- It stays on its name while other files or commits are selected, and does not follow edits: F12
  again reads the files as they are.

## Find uses

Opens [Search](SEARCH.md) on the name with Whole word and Match case on, Regex off and no path
chips, over every file of the version on screen: History's commit, Compare's right side, else
the working copy.

## Core

- `code_intel.rs`: `Definition` (name, `DefKind`, its line, the lines to show with the
  comments and attributes above it, what encloses it, whether it is only declared; for a
  local, how far it is seen), `outline(syntax, text)` for a file's definitions and
  `local_at`.
- `code_intel/tokens.rs` reads a file as words and brackets with the highlighter's lexer, so
  strings and comments never count; `#if` branches are matched as if one were there.
  `rules.rs` has each language's keywords and the shape of its definitions without one
  (`Type name(…) {`, `name(…) {`); `braces.rs` scans the languages with brackets, `indents.rs`
  Python, GDScript and Ruby. A language is a row in `rules.rs` and a case in `tests.rs`.
- `code_intel/lookup.rs`: the `CodeIntel` trait (`definitions(request, cancel)`), so another
  source of answers can stand beside `Heuristics`, the one above. `GitBackend::files_with_word`
  names the files (`--untracked` for the working copy, `--cached` for the index), read 64 at a
  time over up to 4 threads.
- `runtime/definitions.rs`: `Runtime::find_definitions(key, view, name, version, origin,
  follow)`, `select_definition`, `definitions_back` and `close_definitions`. Each view has a
  stack of up to 20 lookups, so Back shows the one before as it was without searching again.
  Event `DefinitionsChanged`.
- gdext: `find_definitions`, `definitions_info(view)`, `definition_lines(view, start, count)`,
  `select_definition`, `definitions_back`, `close_definitions`, signal `definitions_changed(view)`.
- `gitbello-cli definitions <root> <name> [--rev <rev> | --index] [--at <file>:<line>[:<column>]]
  [--body] [--time]` prints the definitions of a name in that order; `definitions <root>
  --outline <file>` every definition of a file (read-only).
- UI: `DefinitionsTab` and `DefinitionsList` (`godot/app/definitions/`), `DiffView.name_at`, `caret_name` and `marked_name`; `WorktreeView.name_target`,
  `find_definition` and `find_uses`.
