# gitbello architecture

How gitbello is built and why. The UX of each workflow is in [UX.md](UX.md); feature internals are in the other files of this folder (see [the index](#other-docs)). Pending work lives on the project's backlog, not in the repository.

---

## 1. Vision and scope

gitbello is a lightweight, native-feeling Git GUI for people who juggle many repositories and worktrees every day. Its main differentiators over GitHub Desktop and Fork are:

- **Repos and worktrees as first-class citizens.** Each repo opens in a tab, its worktrees sit in a strip of chips inside that tab, and live status shows everywhere.
- **A clean, uncluttered UI.** Balanced density, big simple buttons for the main features that lead to the detailed actions, keyboard-friendly, with a command palette for everything.
- **Better workflows** for merge (conflict preview before merging), shelving changes (stash without the stack) and creating worktrees.
- **Fast and idle-quiet.** Native Rust core and a Godot UI that redraws only when needed.

### In scope

File, hunk and line selection for commits · commit and amend · fetch, pull and push · branches · tags · stash (as shelves) · history graph and search · diff viewer (text, Markdown preview, images) · blame and file history · Compare · conflict resolver · merge, rebase and cherry-pick · history editing (reword, squash down, move, drop) · worktrees (chip strip, one-click creation with setup, cleanup) · ignore rules · repository library (Home) · command palette · live status badges and auto-fetch.

### Out of scope

- Hosting integrations (GitHub, GitLab, …): gitbello is pure git. The exceptions are avatar lookups ([HISTORY.md](HISTORY.md#avatars)) and the "Open on <host>" and Create pull request links, which only build URLs.
- A full interactive rebase planner (several edits in one run); one-shot history edits are built.
- Submodule and LFS management: they work transparently through git and are displayed only.
- A bundled git and an auto-updater.

---

## 2. Decisions

| # | Decision | Choice |
|---|---|---|
| D1 | UI framework | Godot 4, latest stable 4.x, pinned in `project.godot` and CI (currently **4.7**; CI uses 4.7.2; gdext `godot = "=0.5.5"` with `api-4-7`) |
| D2 | UI language | Typed GDScript, thin view only |
| D3 | Native layer | Rust through gdext (`godot` crate, pinned version) |
| D4 | Git access | System `git` CLI behind a `GitBackend` trait; `gix` may replace hot reads later |
| D5 | Minimum git | **2.40** (needs `worktree list -z`, `merge-tree --write-tree`); checked at startup |
| D6 | Multi-project model | One tab per repo; its pinned worktrees are chips in a strip inside the tab, with a temporary chip for one that isn't. Opening a linked worktree's path focuses its repo's tab with that chip selected |
| D7 | Themes | Light and dark themes built at runtime from one palette each plus a user accent colour, following the OS setting |
| D8 | Testing | Rust core tests on temp repos, parser unit tests, headless Godot smoke tests, screenshot scripts |
| D9 | Distribution | Open source on GitHub, MIT license |
| D10 | Staging model | The Changes checkboxes and diff line picks are gitbello's own selection, seeded from the index and written to it at commit time (§3.10) |
| D11 | Stash model | Shelves: stashes tied to a branch, identified by commit; a Shelves view that opens on demand when the repository has shelves (or is pinned) |
| D12 | Visual style | Same family as Caleb's spritesheetbelli (surface/raised/border tokens, recoloured Godot editor icons, segmented toggles, section headers, labels-left forms), tuned for long lists, the graph and diffs |
| D13 | Repository list | A repository library (every repo ever added, no cap, `library.toml` in the data dir) shown on Home, which is both the no-tab state and what the tab-strip **+** opens |
| D14 | Network | Only git talks to remotes, except avatar lookups: on by default, a Settings toggle and per-provider switches, cached on disk, no bundled token; offline or failing lookups fall back to initials |
| D15 | Worktree path | `.worktrees/{branch_slug}` by default, relative to the main worktree's root and locally excluded through `.git/info/exclude`; editable in Settings |
| D16 | HTTP | Through the system `curl` (`CurlRunner`, same no-console, no-prompt and cancel handling as `GitRunner`). Crates were ruled out: `ureq` with rustls needs a C compiler for `ring` (none on the local windows-gnu toolchain), and with native-tls pulls `schannel` → `windows-sys` 0.61 |

---

## 3. Architecture

### 3.1 Layers

```
┌──────────────────────────────────────────────────────────┐
│ Godot (typed GDScript)                                   │
│  App shell · tabs · worktree chips · ActionRegistry      │
│  Custom controls: VirtualList, GraphView, DiffView       │
└──────────────▲──────────────────────────┬────────────────┘
               │ signals (events)         │ #[func] calls
┌──────────────┴──────────────────────────▼────────────────┐
│ gitbello-gdext (cdylib) — type conversion only           │
│  RepoSession (Node) · AppCore (singleton) · converters   │
└──────────────▲──────────────────────────┬────────────────┘
               │ Event channel            │ Rust API
┌──────────────┴──────────────────────────▼────────────────┐
│ gitbello-core (pure Rust)                                │
│  JobScheduler · RepoState · Watcher · GraphIndex         │
│  Operations (stage, commit, fetch…) · Config · Library   │
│  GitBackend trait → CliBackend                           │
│  GitRunner (process spawning, env, parsing helpers)      │
└──────────────────────────────────────────────────────────┘
```

`gitbello-cli` links `gitbello-core` directly for headless testing, debugging and benchmarks.

`gitbello-askpass` is a small std-only executable (a bin of `gitbello-core` that uses nothing from its library) shipped beside the gdext library. git and ssh run it for sign-in and passphrase prompts, and it passes each prompt to the core's prompt broker over a loopback connection ([ASKPASS.md](ASKPASS.md)).

The `gitbello` command (another bin of `gitbello-core`) opens a path or a view in the running app, or starts it. One app runs per user: it holds a lock and takes later launches' requests over a loopback connection ([COMMAND.md](COMMAND.md)).

### 3.2 GitRunner

There is one place that spawns git processes. Every call goes through it.

- It resolves the git binary once (PATH, plus an override in settings; it also looks in the usual Git for Windows and Homebrew folders, for apps started from the Finder or right after an installer added Git), runs `git --version`, and refuses to open repos if the version is below the minimum.
- **Environment** for every call:
  - `GIT_TERMINAL_PROMPT=0`
  - `GIT_OPTIONAL_LOCKS=0` for read jobs
  - `LC_ALL=C` and `LANG=C` so error parsing is stable
  - `GIT_PAGER=cat`
  - a no-op `GIT_EDITOR` to guard against stray editor launches
  - in a prompt scope only (a job the user started, or a background job while gitbello remembers an answer): `GIT_ASKPASS` pointing at `gitbello-askpass`, `SSH_ASKPASS` too with `SSH_ASKPASS_REQUIRE=force` when the ssh git runs is OpenSSH 8.4 or later, and the helper's `GITBELLO_ASKPASS_ADDR`, `GITBELLO_ASKPASS_TOKEN` and `GITBELLO_ASKPASS_RUN`. The scope is the job's thread-local one, set by the scheduler, or one given with `GitCommand::prompts`. These variables never reach the command log, the tally or errors ([ASKPASS.md](ASKPASS.md)).
- **Global flags:** `-c core.quotepath=false -c color.ui=false`. Use `-z` output formats wherever git supports them.
- **Windows:** set `CREATE_NO_WINDOW` (0x08000000) through `CommandExt::creation_flags`.
- **Streaming mode** for long output (log, diff, blame): it reads stdout incrementally. **Progress mode** for fetch, pull and push: it parses `--progress` lines from stderr into progress events.
- **Cancellation:** each running process is tied to a `CancelToken` and is killed on cancel.
- **Errors:** each call returns a `GitError { command, exit_code, stderr, kind }`, where `kind` is classified (auth failed, non-fast-forward, offline, remote not found, conflict, lock exists, not a repo, and so on) so the UI can offer specific fixes; `GitError::remote_host` reads the host a remote failure names from stderr.
- **Logging:** every command, its duration and exit code go to the job that ran it in the Git log, with its output ([GIT_LOG.md](GIT_LOG.md)).
- **SSH repositories:** for a repository path `ssh://[user@]host[:port]/path` the runner sends the same command (environment, flags, quoted arguments) to `ssh::run`/`ssh::stream`, which run it as `git -C <path>` on the host over a pool of kept-open ssh sessions speaking a small framed protocol to `sh`; streams, stdin, progress, cancel and the log work as for local repos, and a host that can't be reached is `GitErrorKind::SshConnect`. Every file core reads or writes in a worktree or git dir goes through `gitbello_core::files`, which runs on the host over the same sessions for such paths (`cargo xtask fs-access`, part of `check` and `quick`, fails on direct `std::fs` access outside it). Paths git itself reads from the environment or arguments (`GIT_INDEX_FILE`, `-F` message files) are the host's own (`files::host_path`); the runner translates nothing. [SSH.md](SSH.md) has the details.

### 3.3 Backend and models

`GitBackend` is a trait with read operations (status, refs, worktrees, log stream, path log, diff, blame, show, stash list, merge preview, compare) and write operations (stage patch, commit, checkout, branch ops, fetch/pull/push, stash ops, worktree ops, cherry-pick, merge, rebase, conflict resolution, ignore rules). `CliBackend` implements all of it; test backends implement only what they need (methods with defaults return `None`).

The main parsing sources are:

| Data | Command |
|---|---|
| Status | `git status --porcelain=v2 -z --branch --show-stash` |
| Refs | `git for-each-ref --format=...` with NUL-separated fields (includes upstream, ahead/behind via `%(upstream:track)`) |
| Worktrees | `git worktree list --porcelain -z` |
| Log | `git log --stdin --topo-order -z --format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s` plus the body's `Co-authored-by:` trailers (streamed), from the tips `git rev-list --no-walk=unsorted --all` lists, leaving out `refs/stash`, `refs/notes/*`, `refs/prefetch/*`, `refs/original/*` and `refs/replace/*` |
| In-progress operation | presence of `MERGE_HEAD`, `CHERRY_PICK_HEAD`, `REBASE_HEAD` and `rebase-merge/` in the git dir (`git rev-parse --git-dir`, `--git-common-dir`) |

Models (`RepoStatus`, `FileChange`, `Ref`, `Worktree`, `Commit`, `Hunk`, `StashEntry`, `OperationState`, …) are plain Rust structs in core. gdext converts them to `Dictionary` or packed arrays only at the boundary.

### 3.4 Jobs and events

- `JobScheduler` runs a small pool of worker threads (std threads, `Mutex` + `Condvar` queue and an `mpsc` event channel; no async runtime or extra crates).
- Each repo has a **write queue** (FIFO, one at a time). Reads run on the shared pool. A read that would race with a queued write waits until the write is done. Fetch runs as a read, so commits never wait for the network.
- Jobs report `Started`, `Progress`, `Finished(Result)` and `Cancelled` through one `Event` channel per `AppCore`.
- After any write, the scheduler queues a targeted refresh. For example, a commit refreshes status, refs and the graph head; staging refreshes only status and the affected diff.
- **Coalescing:** duplicate queued refreshes of the same kind collapse into one. One asked for while another runs is queued beside it (the running one may have read too early); if the newer one lands first, the older result is dropped (`RepoState::refresh_overtaken`).
- **Prompt scopes:** the scheduler runs each job in a scope of the runtime's `PromptBroker`. Jobs whose label is in `runtime::PROMPTING_LABELS` (fetch, pull, push and the other remote actions the user starts, plus commits, merges and rewrites git may sign) are interactive: a prompt reaches the UI as `RuntimeEvent::PromptAsked` (gdext's `Core.prompt_asked`, shown by `Prompts` in a dialog) and waits for `Runtime::answer_prompt`. Every other job answers only from memory ([ASKPASS.md](ASKPASS.md)). A Fetch the user starts while an auto-fetch runs cancels the auto-fetch and starts once it has ended.
- **Priorities (busy machines):** a free worker takes writes first, then the reads of the worktree on screen (`Runtime::set_shown`, which `Main` keeps up to date), then the other worktrees' reads, then Background jobs (summaries, auto-fetch, badges, avatars). Within a worktree, Interactive reads (the status, the refs, the shown diff, a commit's details, previews, the history, which loads only while shown) go before Normal ones. The order is decided when a worker is free, so showing another worktree reorders what is queued. Background jobs and the other worktrees' reads never take the last free worker; with no worktree on screen (Home), only Background jobs leave it. Superseding labels (the diff, commit details, previews, HEAD info) cancel the same repo's older queued or running job. The table is `runtime::job_policy`.
- **Quiet refreshes:** a refresh whose result equals the current state sends no event. The shown diff reloads only when its inputs changed (HEAD, the file's status, the file's size and mtime); a load already running is not cancelled, it runs once more when it ends. The line-endings scan skips when the modified files' stats are unchanged.
- **Quitting:** `Main.request_quit` saves the views and the window's place, takes the windows off the screen (`Core.hide_windows`, Windows only: Godot cannot hide its main window) and quits; the rest runs out of sight. `Runtime::shut_down` cancels every job and drops the queued ones, waits for writes and jobs marked `JobSpec::finishing` (a worktree setup, Save as patch, a trusted host key) however long they take, and 500 ms at most (`QUIT_GRACE`) for other reads and the watcher, whose git calls are cancelled too. A read still held by then (an SSH connect, a dead network folder) ends with the process; gdext pins its library so Godot's unload does not pull the code from under it. A new read job that writes files or starts programs of its own must be `finishing`.
- **The sender of host files** (`host_copies::keeper`, `runtime/host_copies.rs`): the one background thread that looks at files outside repositories. It reports what apps saved in the copies of files on SSH hosts; `Runtime::poll` turns each report into a write job of its worktree, whether or not a tab shows it, and the UI hears of what needs an answer (`HostCopiesChanged`, `HostCopiesDone`).

### 3.5 Godot boundary

- `AppCore` is an autoload singleton (the `Core` autoload owns it). It owns the core `Runtime` (config, git, jobs, watcher, repo state, library), drains the event channel in `_process`, and routes events to the right `RepoSession`.
- `RepoSession` is a Node, one per open worktree. A repo tab creates the session of its selected worktree chip first and the others when their chip is first selected; chip badges come from the worktree badges, which need no session (§3.6, "Worktrees of one repository"). It exposes:
  - **Queries** returning small data: `status()`, `refs()`, `worktrees()`, `operation_info()`.
  - **Slice queries:** `graph_row_count()`, `graph_rows(start, count)` (commit fields plus lane data), `diff_lines(start, count, columns)` (`columns`: the part to send of lines over 2,000 columns, [DIFF_VIEW.md](DIFF_VIEW.md#long-lines)), `change_rows(start, count)` and the slot-keyed diff calls (`slot_diff_info(slot)`, `slot_diff_lines(slot, …)`, `diff_split_rows(slot, …)`, `image_side(slot, …)`, `open_version(slot, …)`, `expand_diff(slot, …)`, `markdown_blocks(slot, …)`, `expand_markdown(slot, …)`, the minimap calls), where `slot` is `changes`, `commit`, `compare`, `file` or `blame`.
  - **Commands** that return a job id: `commit(...)`, `fetch()`, `merge(...)`, and so on.
  - **Signals:** `status_changed`, `refs_changed`, `graph_changed(range)`, `selection_changed`, `job_progress(id, pct, text)`, `job_finished(id, ok, error_dict)`, and one per feature (`merge_preview_ready`, `file_history_changed`, `blame_changed`, …).
- When nothing is changing, `_process` does almost nothing. The event drain is a cheap `try_recv` loop.

### 3.6 Watching and refresh

- `notify` with gitbello's own per-repository debouncer (250 ms quiet, 1 s at most) on each open worktree directory and its git dir. The common dir is watched for refs.
- **Files still being written:** when a burst reaches 1 s while working-tree files keep changing and one of them is tracked (one `git cat-file --batch-check` on `:<path>` then: it reads the index, not the files), its status waits for 250 ms without a tracked write instead, up to 30 s (`BUSY_HOLD`). A tool regenerating many tracked files gets one refresh when it is done, not one a second: a refresh mid-write reads half-written files, and on Windows git maps the files it hashes or diffs, so the tool's next truncate or resize of such a file fails ("a user-mapped section open", error 1224). Untracked files never hold (status lists them without reading them), so a log or database written nonstop doesn't, and their writes don't extend a hold. While held, git-dir changes (a commit, a checkout) report their other refreshes after their own 250 ms of quiet, and only the status waits; the watcher shares the held file (`RepoWatcher::held_file`), which the runtime reports with `Refreshing` and Changes names in a line under its header. Bursts of untracked or ignored files and git-dir changes alone keep the 1 s limit (untracked ones not ignored, by one `git check-ignore`, need a status). `gitbello-cli write-race` measures the writes that fail, `busy-bench` the delays.
- **Events that come late:** the watcher thread takes every queued event before it judges what is due (they pile up while it waits for git or for the CPU), and before it reports a burst as quiet it reads the modification times of the burst's files (a held one's tracked files, at most 512): the OS can deliver a write's event later than the debounce, so a file written within the last 250 ms keeps the burst waiting whatever the events say, under the same 1 s and 30 s limits. A file time in the future (a network drive's clock) is not counted.
- Ignore `objects/` churn and any path git would ignore. Status does the real work; the watcher only decides whether a status refresh is needed.
- **Dropped events:** when the OS drops events (an inotify queue overflow, an FSEvents rescan) or the watcher reports an error, every worktree whose watched folders hold the reported paths (all of them when there are none) gets a full refresh. notify 8 reports no overflow on Windows (notify 9 does, but needs a `windows-sys` that breaks the windows-gnu build), so a burst of at least 1,000 events (`BIG_BURST`, the size that overflows its buffer) gets a full refresh once it is reported, on every platform.
- **Folder by folder on Linux:** a recursive inotify watch puts a watch on every folder, ignored ones (`node_modules`, `target`) included, and runs out of `max_user_watches`. On Linux (`watch::PER_FOLDER`; `RepoWatcher::with_mode` runs it elsewhere in tests) the git dirs are watched recursively and the worktree folder by folder on the watcher thread: one `git ls-files --others --ignored --exclude-standard --directory` lists the ignored folders, the walk skips them and `.git`, and does not follow symbolic links. A folder made or moved into the worktree is walked (its ignored folders listed again) when its burst is reported, before the refresh, so files written in it next are seen. A folder that cannot be watched marks the repository degraded (`RepoWatcher::take_degraded`): it is polled.
- **Polling** (`runtime/polling.rs`): a worktree on a network or remote file system (`remote_fs`: a UNC path or remote drive on Windows (`GetDriveTypeW`), a network, FUSE or 9P mount in `/proc/self/mountinfo` on Linux, a mount without `local` in macOS's `mount`, read by the open job) is `remote`: still watched where events come (Windows shares send them), and polled, since edits made on another machine may send none. One whose watch failed is `unavailable`, polled only. A polled worktree asks for Status, Refs and Operation every 5 s while it is on screen in a focused window (`Runtime::set_foreground`, set along with `set_shown`), stretched to 4 times its last status; every 60 s otherwise. A poll waits for the last one's status, and a poll that finds nothing new sends no event. The repository tab's card names a polled worktree ("Network folder" after a globe, "File watching unavailable"). A repository on an SSH host is `ssh`: never watched, polled every 2 s in a focused window and every 10 s in an unfocused one that isn't minimized ("SSH host" after a server icon); a poll there that finds the status and the changed files' times as they were reads nothing more ([SSH.md](SSH.md), "Quiet polls"). The stamps the main thread checks on a refresh (an open diff's inputs, line endings, Folded files' attributes, the blame's working copy) read no files on a host, so an open diff there loads again after any other status; a load that finds what is shown changes nothing on screen. Paths keep their spelling: `\\?\UNC\srv\share` becomes `\\srv\share`, and a folder opened through a mapped drive keeps its letter.
- **Worktrees of one repository** (`runtime/siblings.rs`) share the worktree list, every worktree's badge and the finished ones, each read once for all the open ones:
  - An open worktree's badge comes from its own status; no other worktree reads it.
  - One that is not open is watched for its badge alone (`RepoWatcher::watch_badge`: its folder and its git dir). A commit, a checkout or an operation starting or ending is read at once. Edits and staging are read once its files are quiet, then at most once every 30 s (`PollIntervals::badge_cooldown`); files git ignores start no status. Two of these reads run at a time per repository, as Background jobs. F5 reads them all again, the window's focus only those not read in the last 30 s; after a job such as a fetch, which moves upstreams, each is read once its last read is 30 s old.
  - Where watching fails it is polled every 60 s. When Linux runs out of watches, these give theirs up before an open worktree does. On an SSH host they are read when a job, the focus or F5 asks.
  - A job that deletes or moves a worktree ends its watch first (`submit_releasing`): Windows keeps a folder that is watched.
  - The list is read by one open worktree (the one on screen when it can), which hands it to the others. The search for finished worktrees runs again only when the base, its tip, or a linked worktree's branch, tip or upstream changed.
- **Window focus in** (`NOTIFICATION_APPLICATION_FOCUS_IN`) triggers a cheap refresh of the active tab as a reliable fallback.
- **Auto-fetch:** a configurable interval (default 10 min). Every fetch, automatic or not, then reads the default remote's tags with `git ls-remote --tags` (kept in the cache folder for the next run; for Open on <host> and Push tag; [MENUS_AND_TOOLTIPS.md](MENUS_AND_TOOLTIPS.md#copy-and-open-on-host)). It runs with `--prune`, one repository at a time, staggered, skips repositories with a write queued, and reports one failure per failure streak. A fetch, pull or push that cannot reach the host marks the repository and its worktrees unreachable (`RepoState::unreachable_host`, `runtime/remote_reach.rs`) until one reaches it; an auto-fetch failing that way is never reported. Worktrees of one repository share one timer: any fetch in one of them (automatic or not) restarts the interval for all, and its remote tags go to the other open worktrees on the same remote. Before an auto-fetch the core asks on a worker whether the connection is metered (`metered.rs`: Windows' Network List Manager cost through hand-written COM calls, NetworkManager's `Metered` through `busctl` on Linux, unknown elsewhere; `GITBELLO_METERED=yes|no` overrides it): while it is, auto-fetch waits and asks again every minute, unless `auto_fetch_on_metered` is set. An unknown answer fetches.

### 3.7 Godot app structure and settings

- **Project settings:**
  - `application/run/low_processor_mode = true`
  - `display/window/energy_saving/keep_screen_on = false` (Godot turns it on by default, which
    keeps the screen on and the computer awake for as long as the app runs)
  - HiDPI enabled
  - native file dialogs on
  - the untyped-declaration GDScript warning set to **error**
  - a sensible minimum window size
  - subwindows not embedded (`embed_subwindows = false`: menus, popovers, tooltips and
    dialogs are OS windows) and per-pixel transparency allowed
    (`display/window/per_pixel_transparency/allowed`), so `ThemeManager.install_rounded_corners`
    can make every `Popup` window see-through as it is added: their rounded panels show the
    screen behind their corners instead of black. Only popups change; the main window and
    dialogs stay opaque. Where the OS cannot blend (Linux without a compositor) the corners
    stay dark. The same hook gives every `ProgressBar` a `ProgressSweep`, which draws its
    indeterminate sweep with rounded ends (Godot cuts its own chunk square at the bar's ends).
- **UI scale:** `ThemeManager.ui_scale` is the screen's scale (the OS scale on macOS,
  else DPI / 96, rounded to quarters, clamped to 1..3) times the chosen **Interface size**
  (Settings → Interface: 90, 100, 110, 125 or 150%, `interface_size`; a saved size not
  offered snaps to the nearest). It is the root window's `content_scale_factor`, set at
  launch and again by `ThemeManager.apply_scale` when the size is chosen or the window
  lands on a screen of another DPI (`Main`'s `NOTIFICATION_WM_POSITION_CHANGED` and the
  window's `dpi_changed`): popups open at the old scale close, and every control gets a
  theme change (the minimap's tiles are drawn again at the new scale). The window's
  minimum size (`Main.MIN_WINDOW_SIZE`, 960 × 600) is in scaled units: Godot's
  `min_size` is in screen pixels, so `ThemeManager.fit_min_size` sets it to the minimum
  times the scale, capped to the screen's usable area, at launch and on each change,
  growing a smaller window.
- **Title row:** on Windows `TitleRow` (the menu strip's row) draws the menus, a drag area
  and the window buttons where the system's title bar was. The window keeps its Windows
  frame; gdext's `title_frame` subclasses its window procedure (hand-written Win32
  bindings, like `live_resize`): `WM_NCCALCSIZE` gives the caption's rows to the client
  (inset by the sizing border when maximized) and `WM_NCHITTEST` answers a thin band along
  the top as the top sizing border and the drag area and the empty space after the tabs
  (`Core.set_title_caption`, in client pixels; `gitbello_core::window_caption` tells them
  apart) as the caption, so Windows keeps snapping, Win+arrows, the work area, the window
  menu, the outline, rounded corners and shadow. A right-click in the tabs' space is
  handed to the client as `WM_RBUTTONDOWN`/`UP` (the tab row's menu) instead of opening
  the window menu. The `system_title_bar` setting releases
  the hook at once (UX.md, Title row). The hook goes on before `WindowMemory` restores the
  window (which corrects Godot's placing for the frame it no longer shows) and only from
  the scene that placed the app's window (`TitleRow.owns_window`: `Boot`, or a `Main` that
  is the current scene).
- **Window memory:** `WindowMemory` saves the window's last windowed rect (followed on
  resizes and, through `Main`'s `NOTIFICATION_WM_POSITION_CHANGED`, on moves) and whether it
  was maximized when the app quits (app-wide UI state `gitbello:window`) and restores
  them at launch, before the UI scale is worked out; a rect whose top edge is on no
  screen opens centred on the primary screen. At launch the loading shell (`Boot`)
  restores it and hands it to `Main`; otherwise only a `Main` that is the tree's current
  scene uses it, so smoke tests and screenshot scripts keep their windows where they
  put them.
- **Launch:** the main scene is `Boot`, a loading shell drawn at once while `main.tscn` loads on a thread; saved repository tabs come back pending and open one by one, the shown one first, and Main's windows and Activity load on first use ([STARTUP.md](STARTUP.md)).
- **Shell:** `Main` holds the tab strip (repo tabs plus at most one Home tab, always last) and the menu bar. A `RepoTab` holds the worktree strip (hidden without linked worktrees) and one `WorktreeView` per opened worktree (its Changes, History, Files, Shelves, Compare, File history and Search views). Two tabs found to be one repository merge. Jobs report to `Feedback` through `RepoOps`, with the control that started the flow (see UX.md, Feedback).
- **Custom controls** (in `godot/ui/`):
  - **`VirtualList`:** draws only visible rows with `_draw()`, handles selection, keyboard navigation, multi-select and context menus, and rows of other heights (`row_top`, `row_extent`, `row_at_offset`). It is the base for the commit list, file lists, the diff and the blame.
  - **`GraphView`:** draws lanes and nodes for visible rows from the lane data supplied by core, inside the commit list.
  - **`DiffView`:** unified and side-by-side views with hunk and line selection gutters, intra-line highlights, syntax colours per background and a core-rendered minimap in place of its scroll bar ([DIFF_VIEW.md](DIFF_VIEW.md)). `BlameView` is a `DiffView` with a leading gutter.
  - **`ImageDiffView`:** the image viewer ([DIFF_VIEW.md](DIFF_VIEW.md#image-viewer)).
  - **`LoadingIndicator`:** one smooth spinner in the accent colour over any panel. While nothing can be shown it sits in the middle with a short caption; while shown content reloads, a thin accent line slides along the top edge instead. It never takes the mouse, appears after 0.2 s (or at once, going on from a given start: the loading shell's line carries on in the window and its pending tabs), and has no seconds counter.
  - **`EmptyState`:** what a panel shows with nothing in it. The big form (title, hint, suggested actions) is "No local changes"; the compact form (`create_compact`: a muted icon, a terse title and at most one small button) is used for nothing selected ("No file selected"), nothing there ("No commits yet", "No differences") and filters matching nothing ("No matches" with Clear filter). Empty states show only once a load has finished; errors keep their own messages.
  - **`AutoScroll`:** browser-style middle-click autoscroll in every window for every `VirtualList`, `ScrollContainer`, `Tree`, `ItemList`, multi-line `TextEdit` and scrolling `RichTextLabel`, without opting in ([DIFF_VIEW.md](DIFF_VIEW.md#middle-click-autoscroll)).
  - `BottomPanel`: the panel under a view's diff, a tab per open `PanelContent` (Line history), sized by its `BottomSplit` ([DIFF_VIEW.md](DIFF_VIEW.md#the-panel-under-the-diff)).
  - Smaller shared pieces: `FilterField`, `OptionsPopover` / `SegmentedControl` / `ToggleChip`, `RefChip`, `AvatarPainter`, `RelativeDate`, `MarkStrip`, `PathLabel`, `ChipFlow`, `TooltipCard`, `FormDialog`.
- **`ActionRegistry`** (autoload). Every user-facing operation is an action: `{ id, label, menu_label, category, context, shortcut, visible, enabled (with a reason), run }`. The command palette, the menu bar, big buttons and every context menu (through `ActionMenu`) are built from it; shortcuts are rebindable in Settings → Keyboard. A run carries its origin control so the job's progress shows there. See [MENUS_AND_TOOLTIPS.md](MENUS_AND_TOOLTIPS.md).
- **Theming:** `AppTheme` (`godot/app/theme/app_theme.gd`, modelled on spritesheetbelli's) builds the project theme at startup from one palette per theme, the accent colour and the added/removed colours from Settings, and rebuilds it when the OS theme, the theme override or those colours change. The app follows `DisplayServer.is_dark_mode()` and reacts to changes; focus in checks it again but rebuilds only when it changed (`ThemeManager.refresh`), since a rebuild then blanked the menu a right-click on the unfocused window opened.
  - **Tokens:** background, surface, raised, hover, border, text, muted text, accent, error, plus the git colours (graph lanes, ref labels, added/removed/modified/renamed, diff backgrounds and highlights, syntax).
  - **Type variations** for the big header buttons, worktree chips, segmented toggles, section headers, toasts and the blocking overlay. Text on selected rows is checked for WCAG AA contrast against the accent (`theme_smoke.gd`, 11 accents in both themes).
  - Ref labels are darkened until their text reads; diff backgrounds are the git colours blended into the background.
- **Icons:** Godot editor SVG icons (MIT, notice kept in `themes/icons/LICENSES.md`) plus git and app icons drawn on the same 16 px grid in the same greys (`#e0e0e0`), imported as `DPITexture`, recoloured for the light theme; active icons take the accent colour.
- **Localization:** English source strings are keys in `godot/localization/gitbello.csv`, imported as Godot translations. `L10n` applies the persisted Settings → Interface → Language choice (System, English or Italian); System selects Italian for `it*` OS locales and English otherwise. Fixed app/core messages are translated at the UI boundary, while paths, refs, user content, Git commands/progress and raw stderr remain unchanged. Controls with dynamic text refresh on `NOTIFICATION_TRANSLATION_CHANGED`.
- **Menu bar:** a `MenuBar` with `prefer_global_menu`, so macOS gets the system menu bar where Godot supports it and the other platforms an in-window bar.

### 3.8 Config and persistence

- User config lives in the OS config dir (`gitbello_core::paths`, written by hand; the `directories` crate's Windows dependency does not build on the GNU toolchain) as TOML (`config.toml`; `GITBELLO_CONFIG` overrides the path in tests). Unknown keys are kept. It holds:
  - clone folder (empty means the last clone's folder, `last_clone_folder`, then Documents)
  - open repo tabs, each with its selected worktree
  - worktree path template and branch prefix
  - terminal command (default: the platform's terminal)
  - pull mode (`ff-only` by default, `merge` or `rebase`)
  - auto-fetch interval, and whether it runs on metered connections (`auto_fetch_on_metered`, off)
  - keybindings
  - theme override, interface language, accent colour, added/removed colours
  - diff settings (`diff_text_mode`, `diff_image_mode`, `diff_markdown_mode`, `diff_minimap`), history rows and graph, blame options, avatar settings and providers, the ignore-folder hint
- Per-repo user state (last selected branch, History's scope, Compare's recent comparisons, the Ignore dialog's target, dismissed hints, each worktree's unsent commit message, each worktree's open views with what Compare, File history and Search show in them, `ui_state::SavedViews`) is stored in the app's data dir in `repos.toml`, keyed by the repo's canonical path. Panel sizes (the shared sidebar width, the shelf files' width, the commit details' height and files width) are app-wide, in the same file under `gitbello:panes`: every tab and worktree uses them and follows a resize at once.
- The repository library is `library.toml` in the same dir: one `[[repo]]` per repository (`path`, optional `name`, `pinned`, `added`, `opened`, `root_commit`, `sign_off` when Sign off is on, and `[repo.setup]` with the worktree setup's `copy` and `command`), unknown keys kept; a broken file is set aside as `library.toml.broken` and the list starts empty, with a toast.
- The data dir also holds the copies of files on SSH hosts opened in apps (`host-copies/`: [SSH.md](SSH.md#opening-files-in-apps)).
- The cache dir (`paths::cache_dir`, `GITBELLO_CACHE_DIR` in tests) holds opened file versions (`versions/`, cleared at startup), profile pictures (`avatars/`), the icons of Open in ▸'s apps (`app-icons/`, §3.11) and the remotes' tags from the last fetch (`remote-tags/`, one file per repository, with when each remote was last fetched in a `.fetched` file beside it).
- **Last fetch times** (`runtime/fetch_times.rs`) are one per remote of a repository, shared by its worktrees. They come from the `FETCH_HEAD` of each worktree (its time, and the URLs whose branches it names), so a terminal's fetches count and a failed one, which leaves it empty, doesn't; a clone's time is in the first line of HEAD's reflog. They are read when a repository opens, after gitbello fetches or pulls and, on this computer, after each refs refresh.
- **Never write to the user's repo** beyond what the user asks for (ignore rules, commits, …).

### 3.9 History graph

- Stream `git log` in topological order, parsing commits as they arrive. Build a compact `GraphIndex` with commit table, parent indices and ref decorations; authors, co-authors and subjects are interned in an arena.
- **Lane assignment** happens incrementally in core: a standard "active lanes" algorithm that assigns each commit a column and emits edge segments per row, with the lane state checkpointed every 256 rows so slices are replayed. Godot receives per-row `{column, color_idx, segments[]}`.
- **Memory target:** under 150 bytes per commit in the index, excluding strings.
- **Reloads:** when HEAD or the refs move, the graph reloads after a short delay, only while the History view is shown (a hidden one is marked stale and catches up when shown; HEAD info for the undo strip still reloads). The reload lists the tips first: unchanged tips load nothing, new commits on top of the old tips are streamed alone and the old index is copied under them (`GraphIndex::extend_from`), anything else (a rewrite, dropped commits) loads in full. The old rows stay shown until the reload is done (`graph_reloading_changed`), then swap in one reset.
- **Performance targets:** about 80k commits (the `git/git` repo) fully indexed in under 2 s on a modern machine. The first screen appears within 300 ms (stream the first page). Scrolling holds 60 fps. Idle CPU stays near 0%. Measured in [perf.md](perf.md): all met except the first screen on repos without a commit-graph file (git itself takes ~640 ms to emit the first commit on git/git) and 1–2 frames over 16.7 ms when flinging a page per frame.
- `in_head` on graph rows (from `rev-list --branches --remotes --tags --not HEAD`, loaded with the graph) decides where merge entries show.
- **Only matches:** History can list a subset of the graph (its search's matches): a `FilteredGraph` (`graph/filter.rs`) is a `GraphIndex` of the kept rows, each linked to its nearest kept ancestors, with its own lanes; an edge that skips hidden commits is a gap (`Segment.gap`, drawn dotted). It is built by a read job and swapped in with a `GraphReset`; History reads its rows through `RepoState::history_index()`, the filtered graph or the whole one ([HISTORY.md](HISTORY.md#search)).

### 3.10 Diff, staging and selection

- Diffs come from git (`git diff`, `git diff --cached`, `git show`), parsed into hunks and lines in core.
- **Viewing:** the diff text is selected like plain text (drag, double and triple click, Shift, Ctrl+A, Ctrl+C; one side at a time side by side), not as highlighted rows; drags after a double or triple click go by words or lines, Shift+Left/Right extend it (Ctrl by words); Copy and Select all are actions in the diff's context menu and the Edit menu; the arrow keys move a line at a time and only they show a caret, and the lines a selection touches are what Space picks and Delete discards. Diffs load with `-U3`.
- **Gaps:** the lines between hunks open GitHub Desktop-style: a hunk header's expanders show 20 more lines above it or below the previous hunk (all of a gap of 20 or fewer), each says how many lines it hides, an end row ("Show 47 more lines") opens the rest of the file, and **Show whole file** (`diff.toggle_whole_file`, the header's toggle) opens every gap. Core keeps the open gaps per diff (`Expansion`, kept across reloads of the same file) and builds a `DiffLayout` of runs (diff lines, a recounted header, unchanged lines, marker rows, the end row); the unchanged lines come from the old side's blob (`git cat-file blob`, read in a job once a gap opens or when the last hunk may not reach the end of the file, up to 16 MB, a failed read not retried), since git's context lines come from that side too.
- **Hunk and line patches:** build a minimal patch from the selected lines (recomputing hunk headers) and apply it with `git apply --cached --recount`, checked first. Discarding a selection applies the reverse patch to the working tree, after a confirmation. Discards back the file up as a blob first and Undo restores it (the last 20 per repository, in memory). Undo keeps what was edited since (`runtime/discard_undo.rs`): the backup also holds each file's blob id as the discard left it, so a file still like that, or deleted since, gets its old bytes back, one edited since gets the old lines merged beside the newer ones (`line_merge.rs`, three-way on the xdiff port), and one where they touch the same lines, or that is binary or was made again since, is left alone. `RuntimeEvent::DiscardLeft` names the files left, `Runtime::restore_left` writes their old bytes anyway as a discard of its own, which Undo takes back. The same code undoes an applied patch, Restore version, Compare's restore, Restore line endings and Restore BOM. Line picks work on tracked files and untracked files.
- **Editing the working copy** (typing in the Changes diff: `DiffEditing`, [DIFF_VIEW.md](DIFF_VIEW.md#typing-in-the-diff)): when an editable Changes diff lands (`Head`, `Unstaged`, `Untracked` or `Amend`, text, not conflicted), a read job (`read file to edit`) loads the file and its base blob into a `Draft` (`draft/mod.rs`); edits made before it arrives wait for it. A draft keeps its lines with their own endings (a new line break takes the file's commoner one, the BOM and a missing final newline are kept), groups undo steps as VS Code does (typing or deleting runs, broken by a 1 s pause, a caret jump or a new line; pastes, cuts, joins, word deletes, line moves and indents stand alone), and re-diffs itself in memory on every edit with `draft/xdiff.rs`, a port of git's xdiff (Myers with its record cleanup and cost heuristics, `minimal`, histogram from `draft/xhistogram.rs` with its fall-back to Myers on long chains, the change compaction and indent heuristic, the default function names in hunk headers) run with the algorithm the repository's diffs use (`GitBackend::diff_algorithm`: its `diff.algorithm`, else histogram; [DIFF_VIEW.md](DIFF_VIEW.md#diff-algorithm)), so its diff is the one `git diff` prints once saved; `tests/draft_diff.rs` checks it against real `git diff` runs of each. Records keep their endings; whether git turns CRLF into LF before comparing (autocrlf, a `text` attribute) is learnt by diffing the unedited draft both ways against git's diff (`matches_git` says whether either matched: a custom diff driver or patience, which has no port, can differ). Its diff replaces git's in the Changes slot while it has unsaved edits or a save git's diff has not shown yet (back to the file's text, it stays when it matched git, else git's diff loads again), and a draft read sends `DiffChanged` only when something shown changed; its syntax line states are found in a job from the draft's text. Each reload of the diff re-reads the file: a draft without unsaved edits follows it (an undo step), one with them keeps them as a conflict. Saving is a write job (`save file`) that refuses when the file changed since the draft read it unless forced (Overwrite), so git work asked for after it runs after it; Edit → Undo takes a save back (`UndoKind::Save`, `undo save`, the last 20, when the file still holds what was saved), the draft keeping its text. Files over 4 MB, binary or not UTF-8 stay read-only. A conflicted text file in the resolver gets a draft too, loaded from the bytes the resolver read (`sync_conflict_draft`): after each edit core parses the resolver's file from the draft's text, edits whose lines meet a conflict block are refused, and block choices wait for unsaved edits to be saved ([DIFF_VIEW.md](DIFF_VIEW.md#typing-in-the-resolver)). Search's preview of a working-copy file is a draft target too (`DiffSlot::Search`, slot `"search"`; [SEARCH.md](SEARCH.md)): `sync_search_draft` reads the file into a draft with no base (it shows no diff), and after each edit `put_search_draft` finds the query's matches in the draft's text and splices that file's records into the finished results (`SearchResults::replace_file`), again after each rerun while it is dirty; the preview's syntax comes from the draft's text (`PreviewLoader::submit_text`). **One draft per file** (`runtime/draft/held.rs`): `RepoState.drafts` holds a file's text once (`DraftFile`: the `Draft`, its saves and reads) and the views that show it beside (`DraftView`: slot, kind, and for a diff its `DraftBase`), so typing in one view shows in all; what an edit without a slot acts on is the view last aimed at (`begin_draft`). A view is a diff, the resolver, or the text alone (`ViewKind`): Search's preview and the Files view's file (`runtime/draft/files_slot.rs`), a conflicted one with its markers. The Files view's text is also compared with the last commit's for its change marks, apart from any diff (`runtime/files_view/marks.rs`; [FILES_VIEW.md](FILES_VIEW.md#change-marks)). An empty file has a row for its line 1 (`DiffLayout::add_blank_line`) where it is typed in. A Markdown preview of unsaved text is built from the draft in the job that finds its line states. A file no view shows keeps its text while it has an undo history, so Ctrl+Z works on coming back to it: those files take 64 MB together at most, the ones used longest ago dropped first. Held files the status does not follow are checked on disk (`runtime/draft/disk.rs`: a stat after each status refresh, on a host one request for all of them (`files::host_file_stamps`), and only those that changed since are read; the watcher is told of their paths): changed under unsaved edits is a conflict, without them a file no view shows starts again from the disk, without its history. Several files hold unsaved edits at once, kept when no view shows them; past 256 MB of unsaved text a file without any takes none (`DraftError::NoRoom`), and unsaved text is never dropped. Files with only unsaved edits are rows of the Changes list (`runtime/draft/rows.rs`: added to git's status for the selection and the list, `is_unsaved_only`; a tracked one is picked as a later change is, an ignored one or one whose edits are hidden has no pick, and commit plans leave them all out), and an ignored file's diff is the file as plain text with only its unsaved edits marked (`runtime/plain_file.rs`, `DiffKind::File`). `save_drafts(paths, force)` writes several files as one job and one step of Edit → Undo, each file on its own: one that changed on disk, can't be written or is still loading (typed in before its text was read) is left with its edits and named (`RuntimeEvent::FilesLeft`), the others are saved; its undo puts back those unchanged since and names the rest. **The gate** (`runtime/unsaved_gate.rs`): every operation that writes the working copy says what it reaches (`WriteReach`: the worktree, some files, other worktrees, a stack, the whole repository, …) and refuses to start while a file there has unsaved edits (`RuntimeEvent::UnsavedInTheWay`); the UI asks first ([DIFF_VIEW.md](DIFF_VIEW.md#unsaved-edits)). Discarding a file puts its unsaved text beside the discard's backup (`runtime/draft/aside.rs`), so its undo brings back both. `RepoSession`: `draft_status()`, `draft_status_in(slot)`, `unsaved_files()` (signals `unsaved_files_changed`, `files_left`), `unsaved_in_reach(reach, names)`, `unsaved_in_commit(group)` (signal `unsaved_in_the_way`), `move_drafts_to(repo)`, `save_drafts(paths, force)`, `discard_drafts(paths)`, `reload_draft_of(path)`, `draft_replace`, `draft_delete`, `draft_move_lines`, `draft_indent`, `draft_paste_lines`, `draft_undo`, `draft_edit_empty(slot)`, `draft_snap`, `draft_line_text`, `draft_range_text`, `save_draft(force)`, `reload_draft`, `discard_draft`, `undo_save`.
- **Commit selection** (D10): the file checkboxes and the hunk and line picks are a selection kept in core, one per worktree.
  - **Model** (`changes.rs`): each changed file has a pick: `Included`, `Excluded`, `AsStaged` (committed exactly as the index has it) or `Lines` (line keys). The checkbox shows all, none or partial. Line picks are keys, not rows, so they survive a reload of the diff: a removed line by its old line number, an added line by the old line it follows plus a hash of its text and its ordinal. Status keeps each file's index blob and mode (porcelain v2 `hI`/`mI`) for this. Lines added to a partly picked file start left out.
  - **Seeding:** when the index has staged changes, the selection starts as exactly those; otherwise every change starts selected. Moves of unchanged contents (`R100`, what `git mv` stages) don't count as staged: with nothing else in the index every change starts selected, edits made to a moved file since included (also when the move appears later). Changes that appear later start selected. When a file's index blob changes from the one seen (staging outside gitbello), that file alone is reseeded from the index, so nothing staged elsewhere is silently dropped. A file staged in part starts `AsStaged`; when its diff opens, the staged lines are matched onto it and it becomes a `Lines` pick if every staged line matches, else it stays `AsStaged` with a note. The selection lives in memory: after a restart it is seeded again from the index.
  - **Commit groups** (`commit_groups.rs`, `runtime/commit_groups.rs`): several planned commits live in the same `Selection`. Each file's entry holds one pick per group (one group is the single selection, unchanged) and every `Selection` method that names no group works on the selected one; a line belongs to at most one group (ticking takes it from another; check-all takes everything), and what no group holds is ungrouped. A file a group holds whole stays whole; a file split between groups keeps its diff's keys (`Known`, with the HEAD they anchor to and its file's stamp). With two or more groups a status leaves a new file, or one whose index blob changed outside gitbello, ungrouped, and keeps picks through a HEAD move; after each status a read job (`commit group diffs`) stats the split files and diffs those that changed on disk or anchor to an old HEAD (tracked files with one `git diff HEAD`, through `commit_file_diffs`), and `Selection::reconcile_file` applies the rules: lines gone drop; a new line in a block whose grouped lines are all one group's joins it (shared and new blocks stay ungrouped); after a HEAD move the old keys are matched to the new diff by kind and text in order (an LCS, greedy past 4M cells) and the rest go ungrouped. Lines typed in gitbello go by where they were typed (`runtime/draft/typed.rs`): a draft typed in more than one group's view, or outside them, keeps its text at each change between them (`TypedRun`, only while there are groups, 16 texts or 16 MB a file, the oldest joining the next); the check after a save diffs each against HEAD and reconciles them in order, then git's diff of the file, each new block by its view's rule. A check a save overtook is set aside for the next. **The run** (`Runtime::commit_groups`; `commit` with two or more groups goes there): the groups holding something, in chip order (empty ones skipped; one without a summary blocks it, `RunBlock`), as one write job labelled `commit`. Before the first commit the job checks HEAD, hashes the files the groups take whole in a scratch index (`snapshot_files`: `add -A`, then `ls-files -s`) and reads the split files' diffs once; each group's `IndexWrite` is then `groups_plan(k)` (groups 1..k together) cut from that one snapshot onto the start's tree, so every commit takes the working copy as it was when the run started, and stale lines stop it before anything commits. The commits chain through `commit_selection` (hooks per commit, the real index reset as for one commit). A failure stops the run: the job's `RunOutcome` lists the landed groups, which leave (`commit_landed`; the last group left stays as the single selection), the stopped group is selected and the job reports its error (a hook's output, `hook_rejected`). Commit / Commit anyway / Commit unsigned go on from it (`--no-verify` for that group only, unsigned for the rest), extending the same run while HEAD is its last commit (`RepoState::group_run`). Its undo (`group_run_undo`, `Runtime::undo_commit_groups`, label `undo commit groups`) checks HEAD, resets `--mixed` to the start (`undo_commit_run`, the reset of Undo commit) and puts back the selection as it was before the run (`restore_snapshot`). Commit this group only (`commit_group_only`) is a one-group run from `group_plan(id)`; today's Undo commit of it puts the groups back too. The run and its undo live in memory. Groups are saved per worktree (`SavedGroups`, `commit_groups` in `repos.toml`, beside the commit draft, only while there are two or more: messages, picks, split files' keys, index blobs and HEAD) and `Runtime::restore_commit_groups` reconciles them as live edits would. During an amend the selection is the amend's own and the groups wait in the saved selection.
  - **Group views** (`commit_groups/view.rs`, `runtime/commit_groups.rs`): with two or more groups the Changes view shows one group's view (the selected group's, or Ungrouped's while chosen and something is ungrouped; `Runtime::set_group_view`, not saved): the list holds the files the view holds anything of (conflicted and ignored files as before; the Included/Excluded chips do nothing while there are groups), and a file the view holds in part (split by lines, text, against HEAD, not a rename) shows only the view's lines as changes. Its diff load also reads HEAD's blob, then `ViewDiff::build` writes the synthetic old side (HEAD with every other change applied), lists the view's lines as `xdiff::Change` runs and prints them with git's own hunk grouping and context (`xdiff::unified_changes`) for `parse_diff`; the header's old id is a fake `view-…` id and the synthetic text is set as the slot's `OldFile` at once, so gaps, Find, line states and a draft's base read it and nothing asks git for that id. The slot keeps the full diff and HEAD's text (`LoadedView`): a move, a view switch or a pick change cuts the view again in a read job without git (`refresh_views`). Every line call on a Changes diff or card takes the rows shown and maps them to the full diff (`DiffState::full_lines`): picks, moves (`move_lines_in` with `MoveTarget`: a group, a new group, Ungrouped; the view and selection stay), apply, shelve lines; `line_groups(slot)` gives each row's group. Discard and Shelve… in a view take only the view's lines of a split file (a Discard patch of its keys, backed up for Undo discard; a new file's lines too). Typing in a view diffs the draft against the synthetic side; its rows map to HEAD keys through `ViewDiff::compose` for live owners, and a save hints the viewed group (`Entry::typed`) so the next check gives new blocks the view's rule (`edited_owners`: a new block joins the viewed group unless it touches only one other group's lines). While a view's rows are a draft's, line calls on it wait for the save. `RepoState::group_counts(view)` counts files and changed lines per group: split files from their keys, whole files from `LineCounts`, which the `commit group diffs` job fills only for files whose stamp or HEAD changed (tracked ones with one `git diff --numstat`, new ones by reading them; nothing changed, no git). Delete group goes on Edit → Undo (`UndoKind::DeleteGroup`, `delete_group`; `undo_delete_commit_group` puts it back at its place with its message and only those of its lines still ungrouped; a run or a restore drops these entries). The UI asks `commit_group_view()` for the view (its number labels the list's, the header's, the diff's and the cards' number buttons, `PickPainter.draw_group`) and moves through `move_lines_to_group` / `move_files_to_group` (-1 a new group, -2 Ungrouped); behaviour in [COMMIT_GROUPS.md](COMMIT_GROUPS.md).
  - **Diff:** the Changes view shows the working copy against HEAD (`DiffKind::Head`; the empty tree before the first commit). Line picks and line discards use this diff. During amend, `DiffKind::Amend` compares the working copy with the original commit's first parent (its empty tree for a root commit), and `DiffKind::AmendStaged` compares the preserved selection snapshot with that parent; line picks use both, while line discard is unavailable. Discarding whole files always restores them from the real HEAD (index and working copy; untracked files are deleted), backed up for Undo.
  - **Commit:** one write job builds the commit in a temporary index (`GIT_INDEX_FILE`), so the real index is never touched until the commit exists: `read-tree HEAD` (or the amend parent's tree); whole files with `add -A` (a staged rename takes its source; a staged deletion whose file is still on disk is written as a removal); `AsStaged` files with `update-index --index-info` from the selection snapshot's blob; `Lines` files by re-reading the applicable diff, matching the keys and `apply --cached --recount` (a key that no longer matches fails the job before anything is written); then `commit -F -` (with `--amend` and `--allow-empty` when amending). Only then are the committed paths reset in the real index (`reset -q --`). A failing hook or a cancel leaves the real index as it was.
  - **Amend session:** `begin_amend` first writes the current selection to a temporary-index tree snapshot, preserving partial and overlapping changes without touching HEAD, the real index or working files. Its baseline and message come from HEAD; its change list merges the parent-to-working diff with the parent-to-snapshot diff. The ordinary selection is saved separately and restored on cancel. Status refreshes update the amend model from the fixed baseline and snapshot; a changed HEAD, branch or operation ends the session, and saving checks the expected HEAD and branch again in the write job. `cancel_amend` is local and immediate. `is_amending`, `in_amended_commit` and `amend_requires_force_push` feed the UI; the last uses known remote-tracking refs and upstream state.
  - **API:** `Runtime::{pick_files, pick_all, pick_lines}` change the selection in memory (no job) and send `SelectionChanged`; `select_change` loads the applicable Changes diff; `commit` commits the selection; `commit_block_reason` says why it cannot ("Nothing included", "Resolve conflicts first", "Write a summary"). `RepoSession` lists one change list (`change_count()`, `change_rows(start, count)` with `{path, original_path, code, pick, conflicted, as_staged, amending, in_original_commit, resolved, locked, endings_only, ignored_by}`, `change_paths`, `change_index`, `shown_picked_paths`), `select_change(path, full)`, `pick_files(paths, include)`, `pick_all(include)`, `pick_lines(lines, include)` (a hunk header takes its hunk), `picked_count()`, `selection_state()` (the check-all box), `commit_block_reason(amend)` and the `selection_changed` signal; diff rows carry `picked`, `diff_info` carries `as_staged`. `apply_lines("discard", …)` discards lines. `Runtime::{shelve_picked, shelve_lines}` (`RepoSession.shelve_picked(paths, name)`, `can_shelve_lines()`, `shelve_lines(lines, name)`) shelve the ticked part of files or selected lines (UX.md, Shelves): the job re-reads each file's diff, matches the keys and passes two patches per file to `GitBackend::shelve_selection`, which builds the stash in a scratch index before touching the working copy; afterwards the files keep the picks of their remaining lines through the index reset (`Selection::set_after_index_change`).
- **Large or binary files:** above a size threshold, show a summary with a "Load" button. Binary files show a size and type summary only, except images, which open in the image viewer.

### 3.11 Opening files with other apps

Open in ▸ names the apps the OS lists for a file's type (`gitbello_core::open_with`). The OS decides which apps show; gitbello keeps no list of its own. Every call blocks, so callers run it on a worker.

- **API:**
  - `apps_for(path, icon_dir) -> Apps { default: Option<App>, others: Vec<App> }`. Each `App { id, name, icon: Option<AppIcon { px16, px32 }> }` has a name as the OS shows it, an `id` to open with and its icon as 16 and 32 px PNG files. `others` holds at most `MAX_OTHERS` (5) apps the OS recommends for the type, in its order, without the default.
  - It never fails: what cannot be read is left out, and an unknown type has no default and no others.
  - `open_with(path, id)` opens a file with one of those apps.
  - `other_app()` says what Other app… is on this platform:
    - `SystemDialog`: call `open_with_other(path, hwnd)`, which shows the OS's dialog over that window, opens the file with the pick and returns when the dialog closes (Cancel is `Ok`).
    - `PickApp { start_dir }`: pick an app in a file dialog opened there, then call `open_with_picked(path, app)`.
  - Errors are `OpenWithError` (`Unsupported`, `NotFound` for an id the type no longer lists, `Os`, `Io`).
- **Icons** are cached in `icon_dir()` (`<cache dir>/app-icons`), named by `icon_key`: a hash of the app's id, its icon's location and that file's modification time. An updated app gets its icon read again; files are written whole (`write_atomically`) and never pruned.
- **Windows** (`open_with/windows.rs`, COM by hand as in `metered.rs`):
  - The default app comes from `IQueryAssociations` (what `AssocQueryStringW` asks: the app's name and executable). Windows answers an unknown type with `OpenWith.exe`, which counts as no default.
  - The others are `SHAssocEnumHandlers(ext, ASSOC_FILTER_RECOMMENDED)`'s handlers (as Explorer's Open with ▸ lists them). Each handler's `GetName` is its id (an executable's path, or a name for a packaged app such as Photos), and `GetUIName` is its name.
  - The default is the handler whose id is the default's executable, else whose name is its name; when none is, the default is made from the executable (opened with `ShellExecuteW`). The matching is `split_default`, which the unit tests check on captured answers.
  - `open_with` finds the handler again and calls `IAssocHandler::Invoke` with the file's data object (`SHCreateItemFromParsingName`, `BindToHandler`).
  - Other app… is `SHOpenWithDialog` with Just once / Always (`OAIF_ALLOW_REGISTRATION | OAIF_REGISTER_EXT | OAIF_EXEC`); picking Always changes Windows' default app for the type. `open_with_picked` is `Unsupported`.
  - Icons come from `SHDefExtractIconW` at 32 and 16 px, or from a packaged app's logo (`@{package?ms-resource:…}` resolved by `SHLoadIndirectString`). WIC turns either into pixels (scaled premultiplied, fitted and centred), written by `gitbello_core::png`.
  - Only ole32, shell32, user32 and kernel32 are linked. `SHLoadIndirectString` is looked up at run time, because windows-gnu has no shlwapi import library.
  - A lookup takes 50–90 ms with icons written and 40–60 ms with them reused. `SHAssocEnumHandlers` takes 35–50 ms of that, whatever the type, so callers cache per extension.
- **macOS** (`open_with/macos.rs`, CoreFoundation and `objc_msgSend` by hand):
  - Launch Services answers for the file (an empty stand-in of the same name in a scratch folder when the path doesn't exist, removed after): `LSCopyDefaultApplicationURLForURL` is the default, `LSCopyApplicationURLsForURL` the others, in its order, without repeats of a bundle id (older copies) and without apps inside other apps' bundles.
  - An app's id is its `.app` path; its name is Finder's (`kCFURLLocalizedNameKey`), else the bundle's `CFBundleDisplayName` or `CFBundleName`, else the folder's, `.app` dropped (`bundle_display_name`).
  - Icons are `NSWorkspace iconForFile:` drawn by Core Graphics into 16 and 32 px bitmaps, written as PNGs, keyed by the bundle's `Info.plist` time.
  - `open_with` and `open_with_picked` (a picked `.app`) run `open -a <app> <file>`. Other app… is `PickApp` in `/Applications`; a pick isn't remembered, as in Finder.
- **Linux** (`open_with/linux.rs` over `open_with/xdg.rs`, which reads the freedesktop.org files itself and is tested on a built tree on every platform; no `xdg-mime`):
  - The file's type comes from its name through shared-mime-info's `globs2` (highest weight, then longest pattern; aliases resolved), so the path need not exist; a name no glob matches is `text/plain` when the file exists and reads as text.
  - The apps are what GIO and xdg-open pick: for the type, then each type it is a kind of (`subclasses`, and `text/plain` for `text/*`), the `[Default Applications]` then the associations: each `mimeapps.list` (desktop-specific ones first) in the config dirs, then in each data dir's `applications` with its `mimeinfo.cache` (or its desktop files' `MimeType` when it has none), `[Removed Associations]` hiding an app from less important lists. The default is the first usable app; the others follow (at most `MAX_OTHERS`). Hidden apps, apps whose `TryExec` is missing and `Terminal=true` apps are left out.
  - An app's id is its desktop file's path; its name is `Name` in the user's locale (`LC_ALL`, `LC_MESSAGES`, `LANG`).
  - Icons are looked up as the Icon Theme spec says (the theme in use and the ones it inherits, hicolor, then `pixmaps`; the folder matching the size, else the closest) and the found PNG or SVG files are copied into the cache as they are. The theme in use is read from KDE's `kdeglobals`, Xfce's or the GNOME family's settings, else GTK's `settings.ini`, at most once a minute.
  - A lookup reads the files afresh each time: 8–12 ms with icons copied, 4–8 ms with them reused (debug build, a Debian container with four apps).
  - `open_with` runs the desktop file's `Exec` as an argument list (never a shell) with its field codes expanded, detached in its own process group. Other app… is `PickApp` in `/usr/share/applications`: a picked desktop file of an `applications` folder is put first in the type's `[Added Associations]` of `$XDG_CONFIG_HOME/mimeapps.list` (as file managers do) and opened; another desktop file or an executable is only opened.
- `gitbello-cli open-with <file> [--icons <dir>] [--open <n> | --other]` prints a file's apps with their ids and icon files, and the time of a first and a second lookup.
- **In the app** the runtime keeps the apps per file type (`runtime/open_with.rs`, an app book like the avatars'):
  - `Runtime::request_apps(path)` looks a type up (its lower-case extension, `app_type_key`) unless it is known and fresh or already asked; one lookup runs at a time and `RuntimeEvent::AppsLoaded { extension }` brings it (`Runtime::apps`). `mark_apps_stale` (the app came back to the front) keeps the answers shown and looks a type up again on its next request.
  - Lookups, `open_with_app`, `open_with_other` (a modal dialog) and `open_with_picked` each run on a thread of their own, never on the job pool, so a dialog left open holds no worker git jobs wait for. A failed launch is `RuntimeEvent::OpenWithFailed` and marks its type stale.
  - The apps come from an `AppSource`: `SystemApps` (this module) or a scripted `FakeApps` (tests; gdext's `Core.use_fake_apps` installs one for smoke tests).
  - gdext forwards it (`gitbello-gdext/src/open_with.rs`: `request_apps`, `apps`, `mark_apps_stale`, `open_with_app`, `other_app`, `open_with_other`, `open_with_picked`, signals `apps_ready` and `open_with_failed`). GDScript's `OpenWith` starts a lookup by the file's absolute path when a file is selected (the diff panel's file, Search's match) and when a file menu opens, and builds Open in ▸ from what is cached ([MENUS_AND_TOOLTIPS.md](MENUS_AND_TOOLTIPS.md)).

---

## 4. Distribution

- **Releases:** `.github/workflows/release.yml` builds the gdext library, `gitbello-askpass` and the `gitbello` command on Windows (static CRT), Linux (ubuntu-22.04) and macOS (both universal; the `[dependencies]` of `godot/gitbello.gdextension` put the helper beside the app, in `Contents/Frameworks` on macOS), exports the three presets in `godot/export_presets.cfg` with Godot's stock templates, and attaches them to a draft release whose notes are the `CHANGELOG.md` section of the tag's version. The steps to cut one are in CONTRIBUTING.md.
- **Windows:** a zip plus an Inno Setup installer (`packaging/windows/installer.iss`, current user, offers to download Git for Windows pinned by URL and SHA-256 when git is missing or older than 2.40).
- **Windows taskbar ID:** Godot gives every window the AppUserModelID `Godot.<name>.<config/version>`, and a taskbar pin keeps the ID it was made with, so an ID that changes with the version opens a second button beside the pin after an update. `config/version.windows="app"` in `project.godot` overrides the version there and keeps the ID at `Godot.Gitbello.app` (nothing else reads that setting at run time: the app's version comes from core). The installer gives its Start menu shortcut the same ID and moves pins of the installed app to it. Don't change the ID.
- **Linux:** a `.tar.gz` with `install.sh` (as spritesheetbelli).
- **macOS:** an `.app` zip, ad-hoc signed, with the unsigned-app steps in the README.
- **Branding:** `themes/branding/logo.svg` (a shared-stem "gb" drawn as a branch along the squircle's diagonal, off-white on steel blue with muted amber commit dots) and a heavier `logo_small.svg` for 24 px and below; `tools/export_branding.gd` draws `icon.png` (window icon; the boot splash shows no image, docs/STARTUP.md), `icon.ico` (Windows) and `icon_macos.png` (1024 px on the system icon grid, made into an `.icns` by the macOS export).

---

## 5. Testing strategy

- **Unit tests:** parsers and other logic that needs no real git (planning, naming) on captured git output fixtures, including unusual cases (renames, copies, unmerged entries, submodules, unicode paths, CRLF, records split across chunks).
- **Integration tests:** real temp repos created with the fixture builders in `gitbello-core/tests/support`, with local bare repos standing in as remotes. How they stay lean (one test per repository it builds, ~5 s per test, ~15 s for a merged one, `cargo xtask test-times`) is in CONTRIBUTING's "Tests".
- **Scheduler tests:** ordering, coalescing and cancellation, using a fake backend.
- **Smoke tests:** headless Godot scripts under `godot/tests/smoke/` that load scenes, open fixture repos (`gitbello-cli fixture`) and check the wiring only (the scene loads, actions reach core, the key states show). `cargo xtask smoke` splits them over up to eight headless Godot processes (`min(8, cores / 2)`) (balanced by the last run's times, kept in `target/smoke-times.tsv`, which CI keeps in its cache per OS), each with its own copy of the fixtures (built once, with the absolute paths git wrote pointed at the copy), scratch config, cache and git config, while one more process checks that every script compiles (`--compile-only` runs only that check; `--tests` replays one shard's list in order).
- **Screenshot scripts:** `godot/tests/visual/` walk features in numbered shots for review (listed in AGENTS.md).
- **Performance:** `cargo xtask bench-graph`, `gitbello-cli` benches and `godot/tests/perf/` scenes; results go in [perf.md](perf.md).
- **Manual test scripts** for Caleb at the end of each feature.

## 6. Risks and mitigations

| Risk | Mitigation |
|---|---|
| Godot UI too slow or awkward for large lists and text | Keep large data in Rust and fetch visible slices; keep core UI-agnostic so a different frontend stays possible |
| gdext API changes (pre-1.0) | Pin versions; keep the boundary small (`gitbello-gdext` only) |
| git output differences across versions or platforms | Minimum version check, `-z` formats, `LC_ALL=C`, fixture tests in CI on all three OSes |
| Line-staging bugs corrupting the index | Extensive patch-construction tests (`tests/line_staging.rs`, including 30 random selections against an independent model); `git apply --check` before applying; discard backups |
| Commit-time staging losing work staged elsewhere | Selection seeded from the index and reseeded on outside changes; the commit is built in a temporary index, so the real index changes only after the commit exists; tests for outside staging and failing hooks (`tests/selection.rs`) |
| UI changes breaking smoke coverage | Smoke tests updated with each change, not after; screenshots reviewed before commits |

---

## Other docs

- [UX.md](UX.md): the window, menus, Home, worktrees, branches, sync, Changes, shelves, merge, rebase, the resolver, feedback, keyboard.
- [DIFF_VIEW.md](DIFF_VIEW.md): diff modes, the minimap and autoscroll, the image viewer, Open, line endings.
- [SYNTAX_HIGHLIGHTING.md](SYNTAX_HIGHLIGHTING.md): the lexer framework, languages, line states, colours.
- [HISTORY.md](HISTORY.md): history rows, refs, authors and avatars, search, file history and blame.
- [COMPARE.md](COMPARE.md): comparing branches, commits and the working copy.
- [SEARCH.md](SEARCH.md): searching the text of the files (`git grep`).
- [FILES_VIEW.md](FILES_VIEW.md): the files of the working copy, a branch, a tag or a commit as a tree with tabs, and Open in Files from the other views.
- [DEFINITIONS.md](DEFINITIONS.md): finding where a name in a diff is defined and what uses it.
- [ACTIVITY.md](ACTIVITY.md): a week of your work across the library and the work left behind.
- [MENUS_AND_TOOLTIPS.md](MENUS_AND_TOOLTIPS.md): `ActionMenu`, the menu bar, undo, tooltip cards, options popovers, Settings → Keyboard.
- [IGNORE_RULES.md](IGNORE_RULES.md) and [SHELF_FILE_ACTIONS.md](SHELF_FILE_ACTIONS.md): those two features in depth.
- [SHELF_OPERATIONS.md](SHELF_OPERATIONS.md): shelves following a renamed branch, moving a shelf, restoring one in a new worktree.
- [CLEANUP.md](CLEANUP.md): Repository → Clean up…: finished branches, worktrees and shelves in one window.
- [FOLDED_FILES.md](FOLDED_FILES.md): pattern groups that fold files under a header in Changes, a commit's files and Compare.
- [OPERATION_LOG.md](OPERATION_LOG.md): the log of ref changes per repository and Restore.
- [GIT_LOG.md](GIT_LOG.md): what gitbello did: the Git log tab, what is kept and how commands find their action.
- [COMMIT_GROUPS.md](COMMIT_GROUPS.md): several planned commits from the local changes: the chips, group views and their number buttons, the run and its undo.
- [STACKS.md](STACKS.md): stacked branches: links, the stack bar, Restack, Push stack and the merge dialog's Move branches above.
- [APPLY_PATCH.md](APPLY_PATCH.md): applying patch and mailbox files, as changes or commits.
- [COMMAND.md](COMMAND.md): the `gitbello` command, what it opens, and how later launches reach the one running app.
- [ASKPASS.md](ASKPASS.md): sign-in and passphrase prompts: the helper, the prompt broker, scopes, sharing, retries, Remember and the dialog.
- [SSH.md](SSH.md): repositories on SSH hosts: locations, the session pool and protocol, connect errors and host keys, the file layer, Home's cards and Open on SSH host…, and SSH tabs.
- [STARTUP.md](STARTUP.md): what a launch shows until the window can be used (the loading shell, pending tabs, what loads on first use) and how it is measured.
- [perf.md](perf.md): measured timings.
