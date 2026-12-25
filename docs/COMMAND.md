# The gitbello command

`gitbello` in a terminal, an editor or a script opens something in the gitbello window
already open, or starts gitbello with it. Only one gitbello runs per user.

## What it opens

| Command | Opens |
|---|---|
| `gitbello` | the repository around the current folder; outside one, just gitbello |
| `gitbello <folder>` | the repository around that folder, on that worktree (also an `ssh://` URL) |
| `gitbello <file>[:<line>]` | the file in Files, on the line (`src/main.rs:42`, or `:42:7` as compilers print it) |
| `gitbello --history <file>` | File history of the file, which may be deleted |
| `gitbello --blame <file>[:<line>]` | File history on the file's blame, at the line |
| `gitbello --compare <a>..<b> [<folder>]` | Compare on the two revisions; `<a>...<b>` starts from their merge base, `<a>` alone compares with the working copy, an empty side is `HEAD` |
| `gitbello --help`, `--version` | nothing: they print |

- The command returns at once and prints nothing when it worked. What is wrong is said in the
  terminal: exit code 1 for something that can't be opened (no such file, not in a git
  repository), 2 for arguments it doesn't know.
- An open repository's tab is shown again, never opened twice.
- A folder git can't read (another owner's, a bare repository) is opened anyway: the app says
  what is wrong and what helps.
- What is asked while a dialog is open waits until it closes; the window comes up at once.
  Unsaved edits stay as they are. When the dialog asked about them before quitting, the app
  stays open for what was asked.
- Files asks before it switches version ([FILES_VIEW.md](FILES_VIEW.md)): the command always
  means the working copy.

Starting the app itself again (Start menu, taskbar, launcher) brings the open window up.

## How it gets there

- **The command** is a small program (`gitbello-core`'s bin `gitbello`), shipped in the app's
  `bin` folder: on Windows it and the app are both `gitbello.exe`. In a macOS bundle it is in
  `Contents/Frameworks`. It finds the app from where it really is, through links.
- **Windows:** the installer's **Add the gitbello command to PATH** (ticked) puts that folder
  on the user's PATH; an update keeps the choice and uninstalling takes it off. With the
  `.zip`, add `bin` to PATH yourself.
- **Linux:** `install.sh` links it as `~/.local/bin/gitbello`.
- **macOS:** link it once:
  `sudo ln -s /Applications/gitbello.app/Contents/Frameworks/gitbello /usr/local/bin/gitbello`

## One app at a time

`gitbello_core::single_instance`, with `open_request` for what is asked.

- The app holds a lock on `app.lock` in its data folder until it quits; the OS drops it however
  the app ends. It listens on a loopback port of its own and writes the port, its
  process id and a random token to `app.instance` beside the lock, readable by the user only.
- A launch that finds the lock held sends its request (length-prefixed fields: a version, the
  token, then the request's) and waits for the answer. Without the lock held it is the app, or
  starts it (`-- --open <fields>`; after `--` because Godot runs a bare `x.tscn` argument as a
  scene).
- An app that is quitting takes no more requests: the launch waits until it has saved
  everything and starts a new one, while the old process may still wait for a push to end. One
  that holds the lock for 10 s without answering gives an error, never a second app.
- On Windows the launch passes its right to come to the front to the app
  (`AllowSetForegroundWindow`); without it Windows flashes the taskbar button instead. On
  Wayland the compositor decides.
- **The app's launch** does this when Godot initializes the extension's `Core` level, before
  there is a window (`gitbello-gdext/src/instance.rs`): a second launch shows nothing. It then
  hands requests to `OpenRequests` (`godot/app/main/open_requests.gd`), which opens them.
- **Who takes part:** release builds of the library, not started headless or for the editor.
  Development builds (the editor, `cargo xtask run`, tests) run beside the installed app.
  `GITBELLO_SINGLE_INSTANCE=1` or `0` overrides. Apps on different `GITBELLO_CONFIG`s don't see
  each other: the two files are then beside that config.
- `GITBELLO_APP` names the app the command starts (tests).
