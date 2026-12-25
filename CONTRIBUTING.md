# Contributing to gitbello

gitbello is a fast, open-source, cross-platform Git GUI focused on working across many
repositories and worktrees. It is meant to replace GitHub Desktop and Fork for daily use.

- **App/UI:** Godot 4 (latest stable 4.x, pinned), typed GDScript, used as a thin view layer.
- **Core:** Rust, exposed to Godot through GDExtension using the `godot` crate (gdext).
- **Git:** the system `git` executable (CLI) behind a backend trait. `gix` may replace hot read paths later.
- **Targets:** Windows, Linux, macOS.

How it is built is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and how the workflows
behave in [docs/UX.md](docs/UX.md); features have their own docs in `docs/` (listed at
the end of ARCHITECTURE.md). Read the ones your change touches before starting it. The
golden rules in [AGENTS.md](AGENTS.md) (no Godot in the core, every git call through
`GitRunner`, never block the main thread, …) apply to every change, whoever writes it.

## Setting up

You need:

- **Rust** through [rustup](https://rustup.rs). `rust-toolchain.toml` pins the version
  (with rustfmt and clippy); rustup installs it the first time you build.
- **Godot 4.7.x**, the standard build (not .NET), the version in `GODOT_VERSION` of
  `.github/workflows/ci.yml`. The gdext `api-4-7` feature in `rust/Cargo.toml` and
  `config/features` in `godot/project.godot` must match it.
- **git 2.40** or newer on your `PATH`.

Point `GODOT` at the Godot executable, or put `godot` on your `PATH`:

```sh
export GODOT=/path/to/Godot_v4.7.2-stable_linux.x86_64
```

```powershell
$env:GODOT = "C:\path\to\Godot_v4.7.2-stable_win64_console.exe"
```

On Windows use the `_console.exe` build, so headless runs print to your terminal.

### Windows: the windows-gnu toolchain

gitbello builds with either Windows toolchain (`x86_64-pc-windows-msvc`, which CI uses,
or `x86_64-pc-windows-gnu`), and both must keep working. The windows-gnu toolchain cannot
link `raw-dylib` imports, so:

- Avoid crates that pull `windows-sys` 0.61+ or other `raw-dylib` imports. Check with
  `cargo tree -i windows-sys` (from `rust/`) after adding or updating a dependency.
- `winapi-util` is pinned to 0.1.9 in `Cargo.lock` for this reason: don't `cargo update`
  it, and update other crates by name (`cargo update -p <crate>`) rather than all at once.

To build with windows-gnu, make it rustup's default host; the pinned version then
installs for it:

```sh
rustup set default-host x86_64-pc-windows-gnu
```

## Building, running and testing

Everything runs through `cargo xtask`, from the repository root or `rust/`:

```
cargo xtask build            # build gdext (debug) and copy into godot/bin
cargo xtask build --release
cargo xtask run              # build + launch Godot project
cargo xtask test             # cargo test for the whole workspace
cargo xtask quick            # while working: fmt, clippy, unit tests, the core tests and
                             # smoke tests your changes pick, the smoke compile pass
cargo xtask quick --dry-run  # only print what quick would run and why
cargo xtask check            # fmt --check + clippy -D warnings + every test
cargo xtask smoke            # every headless Godot smoke test, sharded, + the compile pass
cargo xtask smoke --only <text>      # the smoke tests whose file name contains <text>
cargo xtask smoke --tests <a_smoke.gd,b_smoke.gd>   # exactly these, in order, in one process
                                     # (with --shards <n>: split as a full run is)
cargo xtask smoke --shards <n>       # split over <n> Godot processes (default min(8, cores / 2))
cargo xtask smoke --compile-only     # load every script and run no test
cargo xtask test-times       # each core test alone: its time and git calls, in
                             # target/core-times.tsv (--only <text>, --jobs <n>)
cargo xtask bench-graph <repo> [--ui] [--record]   # graph load + scroll benchmark (read-only)
cargo xtask bench-startup [--export] [--record]     # launch time to the shell and the first tab
cargo xtask bless-highlight  # rewrite the syntax samples' expected tokens (review the diff)
```

`cargo xtask help` lists every task.

### Worktrees: a seeded target

In a git worktree whose `rust/target` has never built gitbello-core, the first xtask
command that builds debug (anything but `help`, `bench-graph` and
`--release`) copies the main checkout's third-party artifacts from its
`rust/target/debug` (the main checkout is the first entry of `git worktree list`),
so cargo compiles only the workspace crates. It leaves out incremental files and
the workspace crates' own files: cargo judges those by file times, and a copy
keeps the main checkout's. It prints what it copied (a few GB, seconds) and
writes `rust/target/debug/.seeded`; `docs/perf.md` has the times it saves.

It does nothing in the main checkout, in CI, with `CARGO_TARGET_DIR` set, when
the main checkout has no debug target or built it with another rustc or host
(windows-gnu and msvc don't mix), and while cargo builds there (the next command
tries again). A second command waits for a seed in progress. Set
`GITBELLO_SEED_TARGET=0` to turn it off. To undo a seed that went wrong, delete
the worktree's `rust/target` (or `cargo clean` it): the next command seeds
again, or builds cold with `GITBELLO_SEED_TARGET=0`.

### Which check when

- **While working:** `cargo xtask quick` after each change (about 30 s after a one-file
  core edit on a 20-core machine). It looks at what changed since the merge-base with
  `main` plus your staged, unstaged and untracked files, and prints each file with the
  tests it picked and why. On a branch cut from another branch, pass
  `--base <that branch>` so it skips the parent's changes. `--core merge,reset` and
  `--smoke merge_smoke.gd` add tests its rules missed.
- **Before a review:** `quick` passes, with the tests of the feature you changed added
  through `--core` and `--smoke` when it did not pick them. No full suite yet.
- **Once per landing:** `cargo xtask check` and `cargo xtask smoke`, the full suites, after
  the review, with the latest `main` merged in, on the tree that lands. `quick` picks tests
  by names and can miss a test that a change breaks from afar. Run them again only if code
  changes after that. For a pull request, that is before you open it; CI does the rest.
- **Before and after pruning tests or changing test fixtures:** `cargo xtask test-times`
  (or `--only <module>::`), to show what the change saved.
- **CI** runs `check` and `smoke` on Linux, Windows and macOS.

Don't run two full suites (`check`, `smoke`) side by side, from two worktrees say:
they starve each other's git processes and Godot shards into timeouts. Small runs
(`quick`, `smoke --only`) fit beside each other.

How `quick` picks: a core source picks the test modules named after it
(`src/runtime/branch_delete.rs` → `branch_delete::`) or listed for it in
`CORE_ALIASES` in `rust/xtask/src/quick.rs`; a shared core file (`runtime.rs`,
`backend.rs`, `jobs.rs`, `lib.rs`, … in `CORE_HUBS`) picks the modules that name the
items around its changed lines, else those that name what uses them there or the core
sources that use them; an item that more than one module in six names (`Runtime::new`)
picks the few in `CORE_BROAD` instead. Shared test code, a workspace build file or a file
no rule covers runs every module. A script or scene picks the smoke tests that name its
`class_name` or file name, else those named after its folder. One that more than one test
in twelve names (`Main`, `AppTheme`) picks only those named after it and those that name a
function you changed or what calls it, with the shell's four (`SHELL_SMOKE`) for the ones
over half the tests open. A gdext function picks the smoke tests of the scripts that call
it (the shell's when over 15 do); `project.godot` and the smoke runner pick every smoke
test. Names in comments and strings don't count. A new core source needs a `CORE_ALIASES`
row unless its name already names a module (xtask's tests check).

### Flaky tests

`check`, `quick` and a full `smoke` run each failed core or smoke test once more, alone
(a smoke test in a process of its own, with fresh fixtures). If all of them pass, the run
passes and prints a `FLAKY` line for each with its first failure. Nothing is replayed when
more than 5 tests failed, when a unit test or the compile pass failed, or when the output
does not say which test it was. `smoke --only` and `--tests` never replay: use them to look
into a failure (each shard prints the `--tests` line that runs it again in the same order).
Under a failed smoke check, `git log:` lines name the git runs that failed since the test
began: often the reason a wait ran out.

- A `FLAKY` line is a finding, not a pass: name it in the review summary or pull request.
  If your change touches what the test covers, look into it before landing; a test that
  fails one time in ten can be a race in the app.
- Each flake adds a row (`date  test  suite  branch  why`) to `rust/target/flaky.tsv` of the
  main checkout, which all its worktrees share. **At three rows the test is fixed, or
  deleted** when another test covers it (with the mapping table below); then delete its rows.

### Tests

- **Core:** every core feature gets tests, and the suite stays lean:
  - Integration tests (`rust/crates/gitbello-core/tests/<module>.rs`, one `core` test
    binary) run against real temporary repositories built with the fixture helpers in
    `rust/crates/gitbello-core/tests/support`. Tests that build the same repository
    are one test that walks its cases, so the setup's git calls are paid once. Exact
    repeats go. A setup of several commits and branches goes through
    `repo.build()` (`support/builder.rs`): one `git fast-import` and one
    `git read-tree` for the whole history, the same commits hash for hash.
  - Logic that needs no real git (parsing, planning, naming) gets unit tests next to
    the code, with captured git output.
  - A core test runs ~5 s at most on a quiet machine, so libtest's threads stay
    busy. A test that merges several cases may run up to ~15 s when the merge cuts
    the total time or git calls (show both in the change); split or slim one past
    that. libtest starts tests in name order, so a long test late in the order ends
    up as the run's tail.
  - Never run state-changing git commands on a real repository (this one included)
    outside a temp dir; read-only commands are fine.
- **`gitbello-cli`:** a headless harness over the core, handy for checking logic without
  the UI, for example `gitbello-cli status <path>` or `gitbello-cli graph <path> --rows 0..50`.
  `gitbello-cli fixture <dir>` builds throwaway fixture repositories.
- **Smoke tests:** `godot/tests/smoke/*_smoke.gd` instantiate scenes, drive them with a
  fixture repository and check the wiring only: the scene loads, an action calls the
  right core code, the key states show. What git ends up with, edge cases and timing
  are tested in core; a check a core test already covers doesn't belong in a smoke
  test. `cargo xtask smoke` builds the library,
  imports the project headless, builds throwaway fixtures once and copies them with a
  scratch config (`GITBELLO_CONFIG`) into each shard, and runs them in a few Godot
  processes beside a compile pass that loads every script. Each test starts from the
  settings the process began with: before each one the runner puts back the settings
  and UI state the tests before it changed (`Core.restore_settings`) and gives the
  window the app's minimum size, so a test that fails halfway leaves nothing on for
  the next, and none depends on which tests ran before it. Add one for each UI feature.
  Read and write repository files with `read_file` and `write_file`, never `FileAccess`
  (an xtask test checks this): Windows lets nobody replace a file open through it, and a
  git process started meanwhile inherits the open file and keeps it until it ends.
- **Visual and performance scripts:** `godot/tests/visual/` captures screenshots of a
  feature in both themes and `godot/tests/perf/` times hot paths. Each script's header
  says what it expects; [AGENTS.md](AGENTS.md) lists them all with their arguments.
  Run them on throwaway fixtures with `GITBELLO_CONFIG` set to a scratch file, never your
  real config. Attach the screenshots to UI pull requests. A script that replaces a
  static hook with a lambda (`RepoOps.opener`) puts the old one back before it quits:
  otherwise Godot ends with exit code -1, though every shot was saved.
- **Removing or merging tests:** the change carries a mapping table in its pull request
  (or review summary): each removed or merged core test or smoke check beside what still
  covers it, a test name or "wiring only, dropped by rule".
- **Per-test times:** `cargo xtask test-times` runs each core integration test alone
  in its own process (four at once; `--jobs <n>`, `--only <text>`; run it alone, like a full
  suite), and writes `target/core-times.tsv`: a header row, then one row per
  test sorted by name, tab-separated: `test`, `ms` (the process's wall time, process
  start included), `git_calls`, `git_ms` (time in git), `result` (`ok`, `FAIL` or
  `timeout`, after 5 minutes) and `module`. A run with `--only` replaces only its
  tests' rows. It counts git calls through `GITBELLO_GIT_TALLY`: when that names a
  file, `GitRunner` adds a line to it for each git process it starts. It prints Markdown
  tables for `docs/perf.md`: the slowest tests, those with the most git calls, those
  over 5 s (each one a merge that pays for itself, or a test to slim) and every
  module's totals. Smoke keeps its times in `target/smoke-times.tsv`.
- **Performance claims need numbers:** log timings and memory and put them in the pull
  request. `docs/perf.md` keeps the recorded benchmarks.

## Conventions

- **Rust:** edition 2021+, `rustfmt` defaults, `clippy -D warnings`. Use `thiserror` for errors in core and `anyhow` only in xtask and cli. No `unwrap()` outside tests.
- **GDScript:** typed only: every variable, parameter and return value is typed, and a
  change leaves no GDScript warnings. Every warning Godot turns on by default is set to
  error in `project.godot` (untyped declarations included), so a script with a warning
  fails to load: the smoke compile pass (`cargo xtask smoke --compile-only`, also part
  of `quick` and `smoke`) catches it, while an import alone may not. `snake_case` files and functions, `PascalCase` classes (`class_name`). One scene per feature component. Signals for upward communication, method calls for downward.
  Defer methods, never lambdas (`_hide_list.call_deferred()`, not `(func() -> void: …).call_deferred()`,
  nor a lambda connected with `CONNECT_DEFERRED`): Godot reads a queued lambda's `self` even once it is
  freed, and crashes now and then, while quitting above all. An xtask test checks this. A static
  `Callable` set to a lambda is cleared in its owner's `_exit_tree`, as in `Main`.
- **Theming:** no hardcoded colors or sizes in scenes. Use the theme and its type variations. The theme is built at runtime by `godot/app/theme/app_theme.gd` (one palette per theme plus the user's accent colour); add colours, sizes and variations there. Icons are SVGs in `godot/themes/icons/` drawn in the Godot editor's greys (`#e0e0e0`) and imported as `DPITexture` (copy an existing `.svg.import`), so the light theme can recolour them; get them with `AppTheme.icon(&"Name")`. An action's icon is set once, in `ActionRegistry.ICONS`; a button that runs an action takes it from there (`Actions.icon(id)`), so an operation shows the same icon in menus, the palette, toolbars and empty states. Keep `godot/themes/icons/LICENSES.md` up to date.
- **Localization:** every fixed user-facing string uses English as its translation key in `godot/localization/gitbello.csv` (English and Italian columns). When one English text needs different translations in different places, give each place a more specific key with that English in the `en` column (`"New (group)","New","Nuovo"`). Display it with `tr()`/`TranslationServer.translate()` and refresh dynamic controls on `NOTIFICATION_TRANSLATION_CHANGED`. Do not translate paths, refs, user content, Git commands/progress or raw stderr. `godot/app/localization/l10n.gd` applies the persisted language choice.
- **Actions:** every user-facing operation is an Action in the action registry (id,
  label, shortcut, enabled predicate); menus, context menus, shortcuts and the command
  palette all read from it.
- **Godot project settings** that must stay on: low processor mode, HiDPI, native file dialogs. See ARCHITECTURE §3.7.
- **Cross-platform:** use `gitbello_core::paths` for config and data dirs, keep paths as `PathBuf` in core, and test path handling with spaces and non-ASCII characters.
- **Dependencies:** keep them few, and keep them buildable on windows-gnu (see
  [above](#windows-the-windows-gnu-toolchain)). Open an issue before adding a crate or a
  Godot addon.
- **Docs:** keep `docs/` true to the code: when a feature changes, update its doc in the
  same change. Docs describe what is built, not plans. User-visible changes get a line in
  the `Unreleased` section of `CHANGELOG.md`.

## Repository layout

```
gitbello/
├─ AGENTS.md                  # rules for AI coding agents (imports this file)
├─ CONTRIBUTING.md
├─ docs/                      # ARCHITECTURE.md, UX.md, feature docs, perf.md
├─ rust/
│  ├─ Cargo.toml              # workspace
│  ├─ crates/
│  │  ├─ gitbello-core/       # pure Rust. NO godot dependency.
│  │  ├─ gitbello-gdext/      # cdylib: thin Godot bindings over core
│  │  └─ gitbello-cli/        # dev-only headless harness for core
│  └─ xtask/                  # build/copy/run tasks (cargo xtask ...)
├─ godot/
│  ├─ project.godot
│  ├─ gitbello.gdextension
│  ├─ bin/                    # built native libs (gitignored)
│  ├─ app/                    # scenes + scripts, grouped by feature
│  ├─ ui/                     # reusable controls (virtual list, graph, diff view)
│  └─ themes/icons/           # SVG icons (Godot editor set + git icons), recoloured per theme
├─ packaging/                 # Windows installer, Linux launcher
└─ .github/                   # CI and release workflows, issue and PR templates
```

## Commits

Use [Conventional Commits](https://www.conventionalcommits.org): `type(scope): summary`,
for example `feat(ui): show the summary's length past 50 characters` or
`fix(core): keep the stash order after a rename`.

- **Types:** `feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `build`, `ci`, `chore`.
- **Scopes:** `core`, `gdext`, `cli`, `ui`, `xtask`, or leave it out.
- Keep the summary under 72 characters (50 reads best), in the imperative, without a
  final full stop. Explain why in the body when it isn't obvious.
- Make small, focused commits: one change each, each building and passing tests.

## Pull requests

1. For anything bigger than a fix, open an issue first so the approach can be agreed,
   especially new crates or addons, architecture changes (ARCHITECTURE.md) and changes to
   the interfaces between core, gdext and GDScript.
2. Branch from `main` and keep the pull request to one feature or fix. If it grows much
   larger than planned, split it.
3. Run `cargo xtask check` and `cargo xtask smoke` (not just `quick`); both must pass.
4. Update the feature's doc in `docs/` and `CHANGELOG.md` when behaviour changes.
5. Open the pull request against `main` and fill in the template: what changed, how you
   tested it, and screenshots of both themes for UI changes.
6. CI must be green on all three platforms before review. Address review comments with
   new commits.

## Releases

Bump the version in `rust/Cargo.toml`, `godot/project.godot` and `godot/export_presets.cfg`, add its `CHANGELOG.md` section, then push a `v<version>` tag. `.github/workflows/release.yml` builds every platform and the Windows installer (`packaging/`) and attaches them to a draft release.

## Reporting bugs and ideas

Use the issue forms: **Bug report** asks for the version, OS, git version and steps;
**Feature request** for the problem and the workflow you have in mind. For a crash,
attach the Godot output (run from a terminal) if you can.

## License

By contributing you agree that your contributions are licensed under the
[MIT License](LICENSE).
