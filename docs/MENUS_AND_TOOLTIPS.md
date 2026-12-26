# Actions, menus, tooltips and options

Every user-facing operation is an action in `ActionRegistry` (golden rule 10). Menus, the menu bar, the palette, shortcuts, buttons' tooltips and Settings → Keyboard all read from it.

## Actions

- `Action`: `id`, `label` (full, for the palette and Settings → Keyboard), `menu_label` (short, for menus, the menu bar and tooltip cards: "Delete…" in a branch's menu, "Copy hash"; `ActionRegistry.MENU_LABELS`), `category`, `context`, `shortcut`, `visible`, `enabled` with its `reason`, `checked` / `radio`, `dynamic_label`, `shortcut_from` (borrow another action's shortcut for display), `list_key` (the key its list handles itself, for display: Delete on a shelf) and `run` (with its origin control). Both labels are translated.
- **Two predicates:** `visible` (does it apply here?) hides an item; `enabled` (can it run now?) greys it, with its reason as the item's tooltip. Pairs such as Lock / Unlock and Pin / Unpin show one entry; conflict and operation items hide outside a conflict or an operation. Reasons are short fragments, the fix when there is one ("Select a file", "Switch to Changes", "Select HEAD in History"), else the state ("No conflicts", "Already checked out"); the first check that fails decides (no repository, then the repository loading, then the view, then the target). Every action with an `enabled` check has a reason (`action_reasons_smoke` fails otherwise); "Unavailable here" is the palette's last resort, and `CommandPalette.DISABLED_HINTS` keeps a few shorter forms. `main.gd`'s `_repo_block` and `_view_block` give the shared ones.
- `Actions.set_visible`, `Actions.set_checked`, `Actions.tooltip(id)`, `Actions.shown_shortcuts`, `shortcut_text`.

## ActionMenu

`ActionMenu` (`app/actions/action_menu.gd`) fills every `PopupMenu`: the menu bar, context menus, the Add and Sync menus and the choice menus (a form's submit ▾, Ignore rules' chip and template menus, the image side's Open, the conflict's Both ▾, the folder hint's close menu). It takes a list of action ids, separators, static submenus and dynamic submenus, and handles icons, shortcuts, check and radio items, disabled state and tooltips once. `ActionMenu.family` builds Copy ▸, Compare ▸ and Open in ▸ (flat when only one item shows); `ActionMenu.scoped` makes a submenu whose actions act on another target (a worktree menu's Branch ▸). Tests press entries by action id (`menu_ids`, `press_menu_id`).

- **One menu per object:** `Menus` (`app/actions/menus.gd`) holds one definition each for a branch, remote branch, tag, worktree, commit, changed file, ignored file, file at a commit, diff, conflict block and Home card, used wherever it is opened (the graph's ref chips, the branch list, the worktree list, History's, Compare's and File history's lists); items that do not apply there are hidden by `visible`.
- **Order:** primary action → create (New branch…, New tag…) → families → destructive last, behind a separator.
- **Titles** only where the menu acts on more than what was clicked: a labelled separator on multi-selections ("3 files"). Ref menus have none: they open on the label, chip or row that names the ref.
- **Files and folders** have one menu each, the same in every tab ([below](#files-and-folders)). In the menus of text (a diff, the blame, Search's preview) **Open in Files** is above Open in ▸.
- **Show in file manager** is beside Open in ▸ on every file and diff menu: `changes.show_file` on Changes' highlighted file, `search.show_file` on a match, `diff.show_file` on the file a diff shows (a commit's, Compare's, a shelf's). Greyed "The file isn't in the working copy" on a deleted file, and "On an SSH host".
- **Open in ▸** (on an SSH host, on a copy: [SSH.md](SSH.md#opening-files-in-apps)) on every file and diff menu (`Menus.open_file`, built by `OpenWith`): the apps as one list, a divider, then the web host:
  - the default app, named after it with its own icon and the tooltip "Default for .txt files" ("Default app" until the type is looked up; left out for a type without one, so the list starts at the other apps);
  - up to five other apps the OS lists for the type, in its order, then **Other app…** (`file.open_with_other`, "Open with other app…" in the palette): Windows' "How do you want to open this file?" dialog over the window, elsewhere an app picked in a native file dialog in the applications folder;
  - after the divider, the file's web host, named after it ("GitHub": `Action.family_label`; hidden off a known host).
  - The apps are looked up by the file's absolute path (on Linux an extensionless file's content can decide its type) and kept per extension for the session.
  - App icons keep their own colours (the light theme does not recolour them), drawn 16 px wide from the 32 px file on a scaled screen; an app without one gets the grey generic app icon. The app rows are plain choices and open the working-copy file or the commit's version alike.
  - Where Open cannot run (greyed: no file, Search over a commit), only the greyed default and the web host show.
  - The apps are looked up per extension when a file is selected (the diff's file, Search's match) and when a file menu opens, and kept for the session. When the app comes back to the front they turn stale: they stay shown, and the next selection or menu looks again. A menu already open is not refilled. A failed launch shows "Cannot open the file" with why ([ARCHITECTURE.md](ARCHITECTURE.md) §3.11).
  - Flat when only one of them shows ("Open", "Open on GitHub"). Folder menus (Repository, Worktree, a worktree chip, a Home card) have their own: Terminal, File manager.
- **Shortcuts** show in every menu.
- **Drawing:** a menu opened with `open_at` redraws every frame for `REDRAW_MS` (300 ms). On Windows the right-click that brings the app to the front can show the menu's window after its only frame was drawn (low processor mode), which left it blank.
- **Icons:** nearly every item has one where it is specific; no repeats inside a family, no forced matches (left without: the conflict side choices, Short hash, Subject). Checkable items show the check mark and the icon. The menu bar's submenus take theirs from `AppMenuBar.SUB_ICONS`. An icon that changes with the app's state comes from `Action.dynamic_icon`: Changes (its tab, the views popover, the palette) shows a tree or a list, as its files do.

## Files and folders

A file's menu and a folder's read the same in every tab, from the list's row and from the path over a diff ([DIFF_VIEW.md](DIFF_VIEW.md#the-path)). Each part is there only when it holds items:

```
A file     Open in ▸, Show in file manager, Copy path ▸ | Open in Files, File history, Commit history | <hides it> | <what the tab does to it>
A folder   Open in ▸, Copy path ▸ | Open in Files, Commit history, Search in files | <hides it> | <what the tab does to its files>
```

- **Copy path ▸** Relative (`diff.copy_path`: from the top of the worktree with `/`, a folder's ending in one, as the filters match it) or Absolute (`diff.copy_full_path`).
- **Open in Files** (`files.open`) opens a file, or shows a folder in the tree, in the version on screen ([FILES_VIEW.md](FILES_VIEW.md#open-in-files)).
- **A text in Files** has Open change (Close change), Discard change and Show changes after Copy and Select all, on a change only; on the old lines of an open change the menu is only Copy, Discard change and Close change ([FILES_VIEW.md](FILES_VIEW.md#change-marks)).
- **Commit history** (`history.of_path`) is History with that path ([HISTORY.md](HISTORY.md#search)); **File history** opens the file's own view.
- **Search in files** (`search.in_folder`) searches in that folder, in the version on screen. Left out in Shelves, which Search can't read.
- **What hides it:** Ignore ▸ and Fold file… in Changes, Fold file… and Fold folder… in a commit's and Compare's.
- **What the tab does:** Changes: conflict choices, Move to group ▸, Shelve…, Discard…, Restore line endings / BOM. Compare: Save as patch…, Restore from ‹side›. Shelves: Restore, Discard. Search: Search in ▸, Leave out ▸, Copy results. Files: Show changes, and Collapse all folders on a folder.
- **A folder's menu needs no row:** it acts on the folder it opened on (`FolderTarget`, `godot/ui/path_label/folder_target.gd`, set while the menu is filled and while its choice runs: `ActionMenu.open_in_scope`), so it works from the path when the list isn't a tree.

## Menu bar

```
File       Home, Open…, Open recent ▸, Clone…, Scan…, New ▸ | Close tab | Settings… | Quit
Edit       Copy, Select all | Undo | Find, Next / Previous match
View       Back, Forward | Activity, Git log | Command palette
Repository Fetch, Fast-forward ▸, Push ▸ | Remotes…, Tags…, Ignore rules… | Shelve…, Restore left | Terminal, File manager | Continue / Resolve / Abort | Clean up…, Refresh
Worktree   New…, Setup… | Sync ▸, Stack ▸, Land… | Terminal, File manager, Copy path | Move… / Locate…, Lock / Unlock | Delete…
Branch     Switch…, New… | Merge / Rebase…, Compare… | Rename…, Upstream…
Commit     Commit, Amend…, Undo last | Cherry-pick…, Revert…, Reset to here…, Check out… | New tag… | Copy hash
Help       Shortcuts…, What's new, Report an issue, Open config folder | About
```

- Branch has no Delete…: the bar's target is the current branch, which cannot be deleted. The Worktree items act on the selected worktree when no chip was right-clicked (`RepoTab.current_worktree_ref`). View holds only places to go: the views are in the view switch, on Alt+number and in the palette, and their settings in the options popovers and the palette. Help → What's new and Report an issue open the project's GitHub pages; Open config folder uses `Core.config_folder()`.
- Definitions: `godot/app/main/app_menu_bar.gd` (`&""` is a separator).
- **Stack ▸** (Restack…, Push stack | Stack on…, Remove from stack; `StackActions`) sits in the Worktree menu, every local branch's menu (the branch list, History's labels, the stack bar's chips) and the bar's ⋯, and its items are in the palette. It acts on the menu's branch, else the checked-out one. A branch outside any stack shows Stack on… alone, flat; the base, remote branches and tags show none. Greyed reasons: "Not in a stack", "Stack is up to date", "Restack paused at feat-b", "wt-b has local changes", "wt-b: rebasing", "Nothing to push", "No remote (Repository → Remotes…)", "main is a base for stacks" ([STACKS.md](STACKS.md)).

## Undo

- **Edit → Undo** (`edit.undo`, Ctrl+Z) runs the newest file-level undo in the active view: a discard (including Restore line endings and restores from Compare or File history), an ignore rule, a shelf discard, a conflict choice, a clean up ([CLEANUP.md](CLEANUP.md)), a landed worktree ([UX.md](UX.md#land)), or what was chosen for a file opened from an SSH host ([SSH.md](SSH.md#opening-files-in-apps)). Core tracks which is newest (`undo_order.rs`, `RepoState::newest_undo`), with the job whose result pushed each entry; each stack stays the source of truth, and entries a stack drops on its own are skipped. The item is labelled with what it takes back ("Undo discard"). The four undos have no Ctrl+Z of their own and show it while they are the newest.
- **Undo last commit** stays its own item (the undo strip) and never runs on Ctrl+Z.
- A toast's Undo closes the toast as soon as its entry is gone: taken back by Edit → Undo or any other path, or dropped by its stack (`RepoState::undo_live(job)`, checked by `Feedback` whenever that repository's jobs start or end).

## Copy and Open on <host>

- **Copy ▸** Hash, Short hash, Subject, Message on a commit; Copy name on a branch, remote branch or tag; Copy path ▸ on a file or folder ([Files and folders](#files-and-folders)).
- **Save as patch…** after Copy ▸ on a History commit, and in Compare's commit, All changes and file menus ([COMPARE.md](COMPARE.md) Actions).
- **Open on <host>** for a commit, a branch with a live upstream, a remote branch, a tag, and a file in History or File history, on GitHub, GitLab, Bitbucket, Azure DevOps, Codeberg and Gitea, recognised by host name (`web_links.rs`, unit-tested; `runtime/web_pages.rs`; `RepoSession.ref_web_page`, `commit_web_page`). A self-hosted server is GitHub (Enterprise), GitLab or Gitea / Forgejo when the first label of its name says so (`gitlab.example.com`), or when Web pages ▸ in Remotes… sets it (`remote.<name>.gitbelloWebHost`: `github`, `gitlab`, `gitea`, or `none` for no pages even on a known host; read with the remotes, cached until the config changes): its pages are https on the same host (an https remote keeps its port, an ssh remote's port is dropped) and are labelled with the kind ("Open on GitLab"). Hidden for unknown hosts, local remotes, branches never pushed, and commits and tags the default remote is known not to have: after each refs refresh a `rev-list` lists the commits of HEAD, the branches and the tags that neither a remote-tracking branch of the default remote nor one of the remote's known tags has (`--stdin --ignore-missing` for the tags; up to 5,000; past that, other commits count as unknown), and after each fetch `git ls-remote --tags` reads the remote's tags (Push tag and deleting a tag on the remote update them; the listing runs again when their commits change). The tags are kept for the next run in `<cache dir>/remote-tags/<hash of the common git dir>` with the remote's name and fetch URL, read off the main thread when the repository opens and used until the next fetch while the URL is the same. While nothing is known yet (no fetch and nothing saved, the listing still running), the entry shows. Push tag is hidden in a tag's menu, and greyed in Tags…, for a tag the remote has at the same commit.
- **Create pull request** (Create merge request on GitLab, gitbello's own word where no host is known) in a branch's menu (local or remote), the chip's Branch ▸, Sync ▾ and Worktree → Sync ▸ (the current branch), and Compare's bar (**Pull request** / **Merge request** beside Merge…: the right side's branch into the left side's) opens the host's new pull request page (`WebTarget::NewPullRequest`; `RepoState::pull_request`, `RepoSession.pull_request`). Its base is the branch's stack parent, else the remote's default branch (`origin/HEAD`, else its `main` or `master`); hidden where the branch is the base itself or its remote has no web pages. With an `upstream` remote on the same GitHub, Gitea, Forgejo or Codeberg server (a fork), the page is upstream's, into its default branch, with `owner:branch` as the head. A branch never pushed or ahead of its upstream is pushed first, and a stack parent the remote lacks or is behind with it, in one push (`push_branches`); the label says so when a branch on the remote moves ("Push and create pull request", "Push 2 branches and create pull request"; publishing alone keeps "Create pull request") and the page opens once every branch was pushed. Greyed while the branch is behind or diverged from its upstream ("Behind its upstream: pull first").

## Tooltip cards

- Buttons and list rows use one `TooltipCard` (`ui/tooltip_card/`): the short label, the shortcut as key caps on the right, and optional muted fact lines (the target, "2 commits to origin/main", or why it is disabled); rows add icon + text lines (the worktree chip's card has the same layout).
- `TooltipCard.install` (from `Main._ready`) turns every Godot tooltip whose text has a tab (`Label\tCtrl+B`) or a second line into a card, drawn inside Godot's own tooltip label. `ActionRegistry.tooltip` returns the short label, the canonical shortcut and why it is disabled, so every action-backed button gets the card; other controls build card text with `TooltipCard.text_for`.
- Wording: fragments, no sentences or trailing periods, nothing that restates the label. Dialog text, form errors, notes and toasts keep their sentences. Menu items keep Godot's plain-text tooltip (the reason only).
- **Scrolling closes them:** a `VirtualList` or `ChipFlow` that scrolls under the mouse (wheel, scroll bar drag, keys, code; `TooltipCard.dismiss_under`) and middle-click autoscroll as it starts call `TooltipCard.dismiss(viewport)`, which closes the open tooltip and drops the one waiting to show; the next shows once the mouse moves and rests again. Godot has no script call for this, so `dismiss` pushes the viewport an empty pan gesture far outside every control at the end of the frame (once a frame however often it is called): Godot drops its tooltip on every gesture, and this one reaches no control.
- Headless Godot shows no tooltips, so `tooltip_card_smoke` checks the hook on a hand-built popup and `tooltip_scroll_smoke` the dismissing gesture; `tooltip_screenshots.tscn` and `scrolling_screenshots.tscn` hover real controls.

## Options popovers

The filter fields' options are one themed popover per field, opened by a sliders button.

```
[🔍 src/…                ✕ │ ⚟2]      ⚟ = sliders icon, 2 = CountBadge
          ┌───────────────────────────────────────┐
          │ Filter                         Clear  │
          │ (+ New) (~ Modified) (− Deleted)      │   lit = shown
          │ (✓ Included) (✗ Excluded)             │
          │ (↵ Line endings) ( ⊘ Ignored files )  │
          ├───────────────────────────────────────┤
          │ View                                  │
          │ Rows    [≡ Compact | ☰ Detailed]      │
          │ Graph   (⌇ Show graph)                │
          └───────────────────────────────────────┘
```

- **Sections:** Filter (what is listed) and View (how it looks), split by a full-width divider; each with an optional accent icon and a bold title. One label column across sections. At most 400 px wide.
- **Either/or choices** are segmented controls (`SegmentedControl`) with an icon and a short label, the chosen side filled with the accent: Rows `Compact | Detailed`, Branches `Current | All`.
- **On/off options** are toggle chips (`ToggleChip`) that fill with the accent when on, wrapping in a flow row: Changes' New / Modified / Deleted, Included / Excluded and Line endings (lit at first: a chip off hides those files) and Ignored files (off at first: lit, it lists them); History's Show graph.
- **Dynamic lists** are check rows (`add_checks`, with a `count` badge and `{separator}`): the shelves' branch filter.
- **Text rows** (`add_text`) are a one-line field whose value is its text, counted when not empty: Search's Files filter.
- **The field's buttons** (clear, options and the like) are as tall as the field's text row (`FilterFieldButton`, `FilterFieldOptions`); smaller icon buttons elsewhere use `SmallIconButton`.
- **Active state:** with the popover closed, the button reads pressed with an accent `CountBadge` (`CountBadgeAccent`) of the options that differ from their default. History's branch scope does not count (it is in the button's tooltip), so History never shows a badge.
- **Clear:** an accent-tinted pill with a cross at the right of the Filter header, shown while a counted filter is on (`changes.clear_filter_options`); it resets counted filters only, not the text, view settings or the branch scope.
- **Behaviour:** clicks change options live and keep the popover open; Tab / Shift+Tab move between controls, Left / Right within a segmented control, Space / Enter toggle, Escape closes and returns focus to the field. Alt+Down in the field opens it (`view.options`). Shortcuts show in each control's tooltip.
- **Where:** Changes (View: Show `List | Tree`, not counted; Filter: three chip rows with Clear), Compare's filter field (View: Show and Diff `One file | All files`), the commit files and shelf files headers (`ListHeader.add_options()`: a sliders button at the header's end, View: Show and Diff, no badge; `ViewOptions` runs each choice's action), History (Filter: Branches; View: Rows and Show graph), File history (View: Rows), Blame (its own sliders button: Ignore whitespace and Show minimap, Follow lines and Skipped commits with Clear, with a badge), every diff header but an image's (Diff: Show whitespace changes, greyed with its reason where hiding does not apply, and Show minimap, with a badge), the shelves' branch filter (its GitBranch button and badge).
- **Checks app-wide:** check, radio, partial and switch icons are generated from the palette in `AppTheme._add_checks` (cached by SVG) on the `CheckBox`, `CheckButton` and `PopupMenu` theme types, so Settings, dialogs, menus and the shelf list match.
- Code: `godot/ui/options_popover/` (`OptionsPopover` with `add_section(title, clear_action)`, `add_segmented`, `add_chips`, `add_checks`, `add_text`, the `changed(id, value)` signal and `count()`), `FilterField.add_options()` (returns the popover behind the button, signal `option_changed`). Theme types `OptionsPopover`, `OptionsSection`, `Segmented`, `SegmentedButton`, `ToggleChip`. `set_disabled(id, reason)` greys a chip or check row with the reason as its tooltip (a greyed chip that is on draws `disabled_on`). The diff header's mode picker is not in a popover.

## Settings → Keyboard

- A **Keyboard** category in Settings, opened by Help → Shortcuts…, the palette and Ctrl+/ (`ShortcutsPage`, `ShortcutChip`, `KeyCap` theme types).
- **Page:** a toolbar with a filter (label, category, context, shortcut text), a keyboard button in the field to search by pressing a shortcut, a **Changed** toggle with the count, and **Reset All…** (confirmed). Below it one folding section per category with its count; each row has the action's icon, its label, a context tag (none for global actions), an accent dot when changed and the shortcuts as key caps in chips. Hidden actions with a default key (Ctrl+1 … Ctrl+9, `F`, `K`, "Show view N") are listed so they can be rebound; actions without a shortcut show an "Add shortcut" chip on hover. Hovering a row shows its clear (×) and revert buttons. Settings' own search adds "Matching shortcuts: N", which opens the page with the search carried over.
- **Recording:** a click on a chip, or Enter on it, records: the chip pulses "Press keys…", modifiers alone wait for the key, Escape cancels (the window does not close on Escape meanwhile). A key that another action uses in an overlapping context opens a strip under the row ("Ctrl+K is already used by App → Command palette") with **Reassign** (focused; takes the key from the other action, which keeps any other shortcut) and **Cancel**. Choosing the defaults clears the override; Meta must match (not on macOS).
- **Contexts:** `Action.context` comes from the id prefix (`ActionRegistry.CONTEXT_PREFIXES`): Global, Changes, History, Shelves, Diff and Resolver. Two contexts overlap when they are the same, one is Global, or the diff sits inside the other (Changes, History, Shelves); the resolver replaces the diff, so a key can be shared by a diff action and a resolver action.
- Overrides stay one shortcut per action; saved shortcuts of renamed actions move over (`RENAMED_ACTIONS`). Multiple bindings, chords and import/export are not offered.
- **Shared keys** (`ActionRegistry.KEY_PARTNERS`): three actions of the Files view have the key of a repository tab's: Close file and Close tab (Ctrl+W), Next file tab and Next tab (Ctrl+Tab), Previous file tab and Previous tab (Ctrl+Shift+Tab). While the Files one can run the key is its own, else the tab's. Toggle comment (Ctrl+K, Ctrl+/) shares them with the command palette and Settings → Keyboard: the keys are its own while the caret is in a file's text. A pair is no conflict and Reassign leaves the partner alone; each can be rebound without the other. A third action given the key conflicts with both.
- **Open in Files** has one row for its two behaviours: `Action.shortcut_else` names the action a key runs while its own cannot (`view.files` without a file), so a new key moves both.
- Registry calls: `conflicts`, `release_shortcut`, `reset_all_shortcuts`, `with_shortcuts`.
