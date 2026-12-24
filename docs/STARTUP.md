# Startup

What a launch shows and does until the window can be used, and how it is
measured. Numbers are in [perf.md](perf.md#startup).

## What it costs

Most of a launch is Godot compiling the app's GDScript when `main.tscn` loads:
`main.gd` names most classes, so loading it loads about 110 scripts (134 before
its windows loaded on first use). An exported build (scripts as compressed
binary tokens) pays about 1.2 s of it, the editor binary about 2.5 s; most of
that is the repository tab's views, which reference each other in one cycle of
about 100 scripts. The engine itself is about 0.8 s, the theme build about
40 ms, opening the shown repository tab about 200 ms. With three saved tabs an
exported build draws the loading shell at about 0.95 s and the shown tab's
status at about 2.4 s (perf.md, Startup).

## The sequence

0. **Before there is a window**, a launch while gitbello already runs hands over what it was
   asked to open and ends, with nothing shown ([COMMAND.md](COMMAND.md)).
1. **Before any script runs**, the OS window opens in the saved theme's
   background colour: `project.godot` shows no splash image and reads
   `user://startup.cfg` (`application/config/project_settings_override`), where
   `ThemeManager.apply` writes the background as the splash colour whenever it
   changes. Only the real settings write it: with `GITBELLO_CONFIG` set (tests,
   scripts) nothing is written, since they share Godot's user folder with the app.
2. **The loading shell** (`app/main/boot.tscn`, the main scene) restores the
   window's size and place (`WindowMemory`, after hooking its frame for the
   title row on Windows), builds the theme and draws the menu titles in their
   title row (with its window buttons) and the saved tabs (folder names, SSH host chips, a turning spinner in each repository tab's
   marker place) where the real window has them, with the loading line in the
   content area. It takes nothing a click could open. It uses only scripts that
   load on their own in a few milliseconds; its copies of the menu titles, the
   app pages' names and the minimum window size are checked against the real
   ones by `startup_smoke`.
3. **`main.tscn` loads on a thread** (`ResourceLoader.load_threaded_request`),
   so the shell keeps drawing frames while the scripts compile. Once loaded,
   `Boot` instantiates it and hands the window over
   (`SceneTree.change_scene_to_node`): `Main` takes the window memory, the built
   theme, the loading line's start time and the spinners' frame from `Boot` instead of doing them
   again. Closing the window meanwhile hides it and quits once the load ends
   (quitting during the threaded load crashes). Nothing may load `main.gd` on
   the main thread while the load runs: that stalls it.
4. **Saved repository tabs come back pending** (`PendingTab`): the tab with
   its folder's name and the spinner, its page the loading line. After the
   window's first frame the shown tab opens first; each other one opens once
   the one before shows its status (and its first history rows when History
   shows), or after 3 s, one at a time so the window never stalls for long. A
   pending tab chosen, asked for (Home, the command line) or closed early opens
   or closes at once; pending tabs are saved as they were. A tab on an SSH host
   comes back with its host chip, without asking the host
   (`PendingTab.comes_back`; a local folder must still exist), and the next tab
   opens right after it instead of waiting for the network; one whose host is
   away stays, disconnected, until it answers (docs/SSH.md).
5. **Settings → Keyboard builds its rows only when shown.** Registering the
   actions used to rebuild a hidden row per action before the first frame
   (about 350 ms and 7,000 nodes).
6. **Main's windows and Activity load on first use.** `Main.LATER` names
   Settings, About, Remotes, Tags, Operation log, Ignore rules, Folded files,
   Fold file, Commit profiles (with its undo toasts) and the Activity page by
   path only, so `main.gd` compiles without them; `_later(id)` loads and sets
   one up the first time an action or a test asks for it (their accessors
   return it untyped), and what only asks about one (an action's enabled or
   visible state) gets null until it exists (`_made_or_null`). The repository
   tab's views still compile with `main.tscn`: they reference each other in one
   cycle of about 100 scripts, so loading any of them loads all.

## Measuring

- `cargo xtask bench-startup [--export]` times launches of a copy of the
  project in `target/bench-startup` (windowed, off screen, without focus; a
  scratch config, cache and Godot user folder) with three saved fixture tabs
  and with none, and prints each mark's median. `--export` exports it first
  (needs the export template), the numbers that count; `--project <dir>` times
  another copy of `godot/` (a before build); `--record` appends to perf.md.
- The marks come from `StartupTrace`: with `GITBELLO_STARTUP_TRACE=<file>`, the
  app writes each mark's time since the engine started, keeps the window off
  screen and quits once its tabs are open. `shell_frame` is the loading shell
  drawn, `window_frame` the real window drawn, `tab_ready` the shown tab's
  status (and history) drawn, `tabs_loaded` every tab open. The app then
  closes its window as the user does: `close` is the request, `close_saved`
  the state saved and `hidden` the windows off the screen; the bench adds the
  time from `close` to the end of the process (ARCHITECTURE §3.4, Quitting).
  `GITBELLO_STARTUP_SETTLE=<ms>` waits that long first, to time closing an app
  at rest.
- `cargo xtask bench-startup --chains [--after <res path>]` loads each script
  alone in a fresh headless process (`tests/perf/load_chain.gd`) and lists the
  slowest with how many scripts each pulled in; `--after` loads that script
  first (what a dialog adds once a repository tab's view is loaded).
- `res://tests/visual/startup_screenshots.tscn` shoots the shell, the window
  just after the swap and every tab open, in both themes (AGENTS.md has its
  arguments).
