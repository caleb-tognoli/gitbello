# Performance log

Graph benchmarks recorded with `cargo xtask bench-graph <repo> [--ui] --record`.
Benchmarks only read the repository. Targets are in ARCHITECTURE.md §3.9.

## History graph summary (2026-10-24, git/git, 85,790 commits)

Machine: Windows 11, 20 threads, NVIDIA RTX 4070, 170 Hz display. git 2.53.0, Godot 4.7.1, Rust 1.99.1.

| Target (ARCHITECTURE.md §3.9) | Result | Status |
|---|---|---|
| Full index < 2 s | 0.81 s (0.94 s with commit-graph) | met |
| First screen < 300 ms | 98–105 ms with a commit-graph file; 630–645 ms without | met only with commit-graph (see below) |
| < 150 bytes/commit in the index (excluding strings) | 58.5 bytes/commit (4.8 MiB) + 4.1 MiB strings | met |
| 60 fps scrolling, no dropped frames | Row-by-row: p99 8.6 ms, max 9–15 ms. Page per frame (fling): p99 11–12 ms, max 18–19 ms in 1–2 of 300 frames | met for normal scrolling; a 1–2 frame miss under extreme flinging |
| Idle CPU near 0% | 0.23 CPU-s over 20 s with git/git loaded (≈1.2% of one core, 0.06% of the machine) | met |

Other numbers: a 50-row slice (lanes replayed from the nearest checkpoint plus commit fields) takes 44 µs on average and 124 µs at most in core. The UI fetches 160 rows per window in 2.3 ms on average. The app's private memory is ~171 MB with git/git loaded.

**First screen without a commit-graph.** `git log --topo-order` has to walk the whole history before it prints the first commit unless `.git/objects/info/commit-graph` exists. A fresh `git clone` doesn't write one, but `git gc`, `git maintenance` and `fetch.writeCommitGraph` do. gitbello can't make git stream sooner; writing a commit-graph after clone is an idea on the board.

**Lane width.** git/git's `--all` history keeps up to 164 lanes open at once: maint and seen merges of topics forked from old bases. That's the real topology. The UI draws at most `GraphView/constants/max_lanes` (24) and clips the rest.

## Raw runs

### 2026-10-24 · windows x86_64 · 20 threads Intel64 Family 6 Model 151 Stepping 2, GenuineIntel

```text
repo            git/git (fresh clone, no commit-graph)
git             2.53.0
commits         85790
first page      638.8 ms (100 rows)
full index      814.6 ms
wall            815.8 ms
max lanes       164
index memory    4.78 MiB (58.5 bytes/commit, target < 150)
string memory   4.12 MiB
50-row slice    avg 44.5 us, max 110.8 us (400 samples)

scroll benchmark (Godot 4.7.1.stable.official.a13da4feb, debug library)
rows 85790
refresh_hz 170
frames 600
dropped_frames 6
row_frame_ms_p50 6.98
row_draw_us_p50 1481
row_frame_ms_p99 8.25
row_draw_us_p99 1976
row_frame_ms_max 8.53
row_draw_us_max 5680
page_frame_ms_p50 7.01
page_draw_us_p50 3422
page_frame_ms_p99 8.97
page_draw_us_p99 6800
page_frame_ms_max 18.14
page_draw_us_max 15956
fetches 104
fetch_us_p50 2293
fetch_us_max 2970
static_memory_mb 54.8
```

### 2026-10-24 · windows x86_64 · 20 threads Intel64 Family 6 Model 151 Stepping 2, GenuineIntel

```text
repo            <temp mirror of git/git with commit-graph>
git             2.53.0
commits         85790
first page      100.0 ms (100 rows)
full index      956.6 ms
wall            956.8 ms
max lanes       164
index memory    4.78 MiB (58.5 bytes/commit, target < 150)
string memory   4.12 MiB
50-row slice    avg 44.2 us, max 209.7 us (400 samples)
```

## Diffs and change lists

Debug build of `gitbello-cli` (core at opt-level 2), Windows, git 2.53.0, temp repo.
`gitbello-cli diff <root> <file> [--full]` and `GITBELLO_LOG=1 gitbello-cli status <root>`.

```text
diff, 20k-line file, 1 in 3 lines changed   26,668 lines   36 ms (git + parse)
diff, 50k-line file, every line changed     100,001 lines  63 ms with --full
same file without --full                    stops at the 2 MiB limit after 49 ms
status, 10,000 untracked files              42 ms
```

The change lists and the diff view fetch only a window around the visible rows
(`change_rows`, `diff_lines`), so list length does not change frame cost.

## Diff view rendering

`godot --path godot res://tests/perf/diff_bench.tscn -- --repo=<root> --file=<path>`
(windowed, debug gdext, RTX 4070, 144 Hz display). Temp repo with a
24,000-line Rust file, 4,000 changed line pairs; syntax and changed-word
highlights on.

```text
diff load (git + parse + pairing)      69 ms
unified fetch, 300 rows                p50 1.3 ms, max 1.5 ms
side-by-side fetch, 300 rows           p50 2.7 ms, max 3.0 ms
paging through the diff, frame time    p50 6.98 ms, p99 8.29 ms, max 8.41 ms
```

Line staging round trip (core test `random_selections_stage_exactly_what_was_picked`,
30 rounds of diff + patch + `git apply --check` + apply + unstage): 11 s in total,
about 0.35 s per round including fixture commits.


## Home

`gitbello-cli home-bench <folder> [--depth N] [--max N]` (read-only) scans a
folder the way Scan folder… does, then reads up to 50 summaries through the
runtime as Home does (`SUMMARY_JOBS` = 2 at a time). Release build, git
2.53.0.windows.3, Windows, 2026-10-31:

```text
50 fixture repositories (plus their 50 bare origins), depth 1
scan     100 repositories (50 not bare) in 304.4 ms
summary  50 of 50 in 2031 ms, first after 78 ms, 81 ms each

C:\caleb\dev, depth 3 (real repositories, gitbello's own included)
scan     14 repositories (13 not bare) in 3.1 ms
summary  13 of 13 in 872 ms, first after 93 ms, 134 ms each
```

Home only asks for the rows and cards on screen, a screenful at a time, and
each status arrives on its own, so the first rows fill in within ~100 ms.

## Activity

`gitbello-cli activity <repo>...` (read-only) reads a week and the work left
behind of each repository one after another, as one Activity job does (the app
runs `ACTIVITY_JOBS` = 2 at a time). Debug build, git 2.53.0.windows.3,
Windows, 2026-11-28, three runs:

```text
C:\caleb\dev\gitbello (6 worktrees, 18 events, 7 left behind)  822-833 ms
C:\caleb\dev\Antonio  (3 left behind)                           698-822 ms
```

Most of it is the status of each worktree (uncommitted work); the log and
reflog walks of a week take a few tens of milliseconds. Each repository
arrives on its own, so the tab fills in as reads finish.

## History search

`gitbello-cli graph-bench <repo>` (read-only) searches the loaded index the way
one search job does. git/git, 85,790 commits, git 2.53.0, release build (the
debug build is within 15%, its longest chunk 0.53 ms):

```text
search fix       10381 matches in 4.7 ms
search Junio     31564 matches in 4.2 ms
search zzzqqqxx  0 matches in 3.6 ms
search ed47fdf7  1 matches in 6.8 ms     (hash prefix, plus subjects and authors)
search chunk    max 0.30 ms per 4096 rows (read lock held)
```

History filter (2026-11-29, same repository, 85,790 commits, git 2.53.0,
Windows 11, release build): the git passes (message, paths) after the index
scan, then the filtered history of the matches. Two runs; the path pass varies
with the OS cache:

```text
text "fix"                        21028 matches  passes  788-847 ms   filtered build 27-30 ms
paths builtin/                    14303 matches  passes 1268-3257 ms  filtered build 22 ms
text "fix" + paths builtin/        3636 matches  passes 2055-2966 ms  filtered build 8 ms
paths Documentation/RelNotes/      2360 matches  passes  745-783 ms   filtered build 5 ms
first 50 filtered rows            0.01-0.02 ms
```

The passes run as background read jobs: subject, author and hash matches show
first, and the filtered list keeps the old rows (under the loading line) until
its build lands. With both text and paths the two passes are separate jobs and
run at once.

Until 2026-12-05 `graph-bench` (`CommitSearch::run_now`) ran the two passes one
after the other, so the "text + paths" row above is their sum; it now runs them
at once, as the app always did. Same repository and machine, release build,
two runs each, before → after (this machine was slower that day: compare the
pairs, not with the rows above):

```text
text "fix" + paths builtin/        3636 matches  passes 3552-3570 ms → 2139-2182 ms
text "fix"                        21028 matches  passes 1294-1304 ms → 1297-1324 ms
paths builtin/                    14303 matches  passes 2087-4074 ms → 2018-2054 ms
search ed4 (3 hex characters)         1 match    12.0-13.7 ms  (index scan plus the short-hash scan)
search chunk                      max 0.47-0.55 ms → 0.44-0.47 ms per 4096 rows
```

`ed4` finds one commit, not the 23 whose hash starts with it: an email has
"ed4" (`wired4ever.net`), and 1–3 hex characters match hashes only when
nothing else matches.

Revisions and ref names (2026-12-05, same repository and machine, 1,022
branches, remote branches and tags, release build): the named pass runs beside
the message pass, `rev-parse --verify` plus one `for-each-ref`, about 100 ms;
when nothing in scope matches, the `for-each-ref --contains` that tells "On
another branch" from "Not on any branch" adds about 175 ms. The whole search
is no slower than a plain text's, which the message pass bounds:

```text
text "v2.4"                         195 matches  passes 726 ms   filtered build 1.6 ms
text "HEAD~1000"                      2 matches  passes 717 ms   filtered build 1.0 ms
text "fix"                        21028 matches  passes 768 ms   (same run)
```

A whole search fits in a frame, and loading or the UI's slice reads wait at
most one chunk for the read lock.

## Diff minimap

`godot --path godot res://tests/perf/diff_bench.tscn -- --repo=<root> --file=<path> [--no-minimap]`
(windowed, debug gdext). Temp repo with a 50,000-line Rust file, every line
changed: a 100,001-row diff (loaded with `--full`). Tiles are 256 rows at
94 × 2 px a row, rendered by core into RGBA bytes; the overview has 800
buckets.

```text
minimap tile, unified          p50 0.65 ms, max 0.77 ms
minimap tile, side by side     p50 1.05 ms, max 1.09 ms
overview, unified              1.7 ms
overview, side by side         0.9 ms
paging, frame time             p50 41.0 ms with the minimap, 39.6 ms without
```

A tile is rendered once and kept (12 at most), so scrolling only draws
textures; the minimap adds about 1.4 ms a frame while paging through this
worst case, whose 40 ms frames come from fetching and drawing 30 fully
changed, highlighted rows a page.

After the changed-word tint and whole-file strip (same file and command, windowed): tiles now draw the
changed words of paired lines, and the strip and its positions map the
whole file.

```text
minimap tile, unified          p50 0.83 ms, max 0.96 ms
minimap tile, side by side     p50 1.38 ms, max 1.60 ms
overview, unified              1.7 ms
overview, side by side         0.9 ms
paging, frame time             p50 43.4 ms with the minimap, 43.3 ms without
```

Word ranges cost about 0.2 to 0.3 ms a tile. They are computed only for
tiles: computing them for every row of the overview took it to 66 ms.

## History: All files mode across files

`res://tests/perf/stream_bench.tscn -- --repo=<dir>/repo` on the repository
`tests/perf/stream_bench_prep.sh` builds: a commit editing 1,000 files (999
twenty-function scripts, two lines each, and a 1.9 MB, 34,000-line file in the
middle edited every 400 lines; 2,032 lines changed each way). Windowed at
1500×900 off screen, debug gdext, Windows 11, RTX 4070, two runs
(2026-12-06):

```text
entries (1,000)                342, 434 ms
first card ready               392, 505 ms
content height                 ~259,000 px
wheel (60 px a frame, 300)     p50 6.1 ms, p99 13.7-17.4 ms, max 16.8-19.4 ms
page a frame to the end (385)  p50 6.9-7.0 ms, p99 17.4-17.6 ms, max 41.0, 32.8 ms
strip refetch (both runs)      p50 3.4-3.8 ms, max 4.7-5.6 ms (87-95 while scrolling)
strip redraw                   p50 0.30 ms, max 0.58-0.66 ms
kept after scrolling           63-70 cards, 0.2 MB; 6 panels made, 4 at most
process memory (working set)   436 MB before, 459-461 MB after scrolling, 461-462 MB after Find
Find "tuned" (2,032 matches)   793 ms, 1,008 ms (80 git processes, every file searched)
strip refetch while counting   p50 3.7-3.8 ms, max 4.6-4.8 ms (31 times)
```

The strip reads its marks again when a card arrives (`stream_changed`) or a
height changes, at most once a frame; a page a frame outruns the loads (the
top card was not loaded yet on 380 of 385 frames), so every frame of that
phase had one. `gitbello-cli stream <repo> HEAD~1 --find tuned --time`
(debug) counts the same 2,032 matches in 745 ms with 80 git processes.

## Compare: All files mode across files

The same bench and repository with `--compare=HEAD~2`: Compare opened on
`HEAD~2` ⇄ `HEAD~1` with All files on, so the cards are the same 1,000
files. Same machine, one run each, History run again beside it
(2026-12-11):

```text
                               Compare                  History
entries (1,000)                697 ms                   353 ms
first card ready               747 ms                   408 ms
content height                 ~258,900 px              ~259,700 px
wheel (60 px a frame, 300)     p50 6.3, p99 16.6, max 18.7 ms   p50 6.1, p99 14.3, max 24.3 ms
page a frame to the end        p50 6.4, p99 16.9, max 32.6 ms (320)   p50 7.0, p99 21.4, max 41.3 ms (364)
strip refetch while scrolling  p50 3.5 ms, max 5.7 ms (83)          p50 3.5 ms, max 5.9 ms (91)
strip redraw                   p50 0.33 ms, max 0.57 ms             p50 0.31 ms, max 1.7 ms
kept after scrolling           63 cards, 0.2 MB; 8 panels made, 5 at most   69 cards, 0.2 MB; 7 made, 5 at most
process memory (working set)   460 → 491 → 492 MB                   467 → 482 → 484 MB
Find "tuned" (2,032 matches)   753 ms (80 git processes)            727 ms (80 git processes)
```

Scrolling, the strip and Find cost what they cost in History. The first
card waits on the comparison itself (merge base, its commits, its files
with their counts) before the stream has a list: `gitbello-cli stream
<repo> HEAD~1 --compare HEAD~2 --time` (debug) has the list after 654-839
ms against 369 ms for the commit, and counts the same 2,032 matches in
745 ms.

The syntax highlighting runs below were taken in stages, called P1 … P7 in their text: P1 the framework, P2 more languages, P3 web and data languages, P4 more scripting languages, P5a line states, P5b mixed-language files, P6 readable colours, P7 quieter colours.

## Syntax highlighting: quieter colours

Share of a file's visible characters drawn in a colour (not plain text),
release `gitbello-cli highlight` over this repository's files (samples
excluded), before (P6 HEAD, old palette) and after. "Red/green" counts the
kinds drawn in a red or green hue; after P7 only a patch's added and
removed lines are.

```text
                     files   coloured        red/green
                             before  after   before  after
toml                    10     96%    37%      59%     0%
godot_resource          61     94%    54%      37%     0%
xml (svg)               75     90%    29%      67%     0%
yaml                     2     78%    21%      56%     0%
rust                   159     64%    47%       9%     0%
gdscript               153     67%    47%      15%     0%
python                   2     64%    53%      32%     0%
shell                    2     72%    70%      37%     0%
powershell               1     81%    75%      19%     0%
markdown                10     24%    24%      18%     0%
csv                      1     97%    97%      30%     0%
```

On the samples (`gitbello-core/tests/highlight`), red fell from 12–31% to
0 in Batch, Makefile, PHP, PowerShell, HTML, XML, LESS, SCSS and shell;
JSON went from 85% to 57% coloured, TOML 87% to 58%, YAML 77% to 52%, XML
85% to 59%, Godot resources 91% to 51%, code 2–12 points less (the function
names). Lexing time is unchanged: the data lexers push fewer tokens.

## Syntax highlighting: readable colours per background

Tables (`AppTheme.syntax_color_tables`, headless, debug gdext): the first
build of a background's table, made readable for the 39 kinds plus plain
and hunk text, took 2.7 ms (dark) and 4.8 ms (light) with 18 lightness and
14 chroma halvings, built while drawing. Now 12 and 10 halvings (lightness
within 1/4096), each distinct colour once per table, and the tables shared
by every view: 0.7 and 1.1 ms the first time, 13 µs after.

Diff view, `res://tests/perf/diff_bench.tscn` (windowed, debug gdext) on
the P1 setup: the P5b commit's GDScript (`git archive`, the same DLL) as
before and this branch as after, alternating, four runs each. Paging
redraws every row: drawing picks the row's table once per line and looks
another up only for pieces under the changed words or the selection
(looking one up per piece cost about 8 ms at p99).

```text
                               before                     after
unified fetch 300 rows, p50    1716 / 1706 / 1735 / 1709  1710 / 1695 / 1710 / 1713 us
paging frame p99               48.5 / 47.2 / 48.5 / 49.8  50.1 / 49.2 / 50.2 / 49.4 ms
```

## Syntax highlighting: mixed-language files

Lexing, release `gitbello-cli highlight-bench` as in P1. On the P5a
samples, this branch and the P5a commit (built from `git archive`) timed
alternately, three runs each: 31.2 to 31.5 µs per 100 lines against 29.3
to 29.8, about 6% slower across languages (every line now starts from a
whole `LineState` and leaves one with its embedded frames, about 20 ns).
HTML, PHP and Godot resources do more per line (37.5 to 42.5 µs against
29.1 to 33.0): script and style bodies and `.tscn` scripts are lexed in
their languages. The new samples:

```text
language      lines      lines/s   us/100 lines     us/long line   states us/100
html             42      2525025           39.6              156            46.2
php (HTML)       31      1991456           50.2              159            46.1
php              45      2623524           38.1              120            41.9
razor            36      2008536           49.8               58            67.5
razor (cshtml)   34      2385630           41.9                9            52.1
all (45)                 3283719           30.5
```

A PHP island is lexed up to each `?>` in turn until one is outside strings
and comments; lexing every island to the line's end first gave 3.5 ms on
the HTML sample's long line (many `<?= … ?>`), now 159 µs. Budget: 1 ms
per 100 lines, 5 ms per long line.

Diff view, `res://tests/perf/diff_bench.tscn` (windowed, debug gdext) on
the P1 setup: the P5a commit built from `git archive` (before) and this
branch (after), alternating, two runs each. Fetches, tiles and frames
within noise. Load read 10 to 17 ms slower in four pairs, but the two
DLLs swapped in the same project folder gave the opposite (base 116 to
133 ms, branch 105 to 110 ms, three pairs): the difference is the
folder, not the code. Lexing the 5,143-line bench file in a debug build
takes 2.6 ms either way.

```text
                               before            after
unified fetch 300 rows, p50    1711 / 1727 us    1688 / 1696 us
side by side fetch, p50        3967 / 3817 us    3831 / 3925 us
minimap tile unified, p50       533 /  544 us     542 /  559 us
minimap tile split, p50         751 /  747 us     760 /  794 us
paging frame p99               60.8 / 49.8 ms    51.6 / 51.0 ms
```

## Syntax highlighting: line states

Lexing, release `gitbello-cli highlight-bench` as in P1: 30.3 µs per 100
lines over the 42 samples, which grew multi-line cases (P4: 28.8). The new
`states us/100` column times `LineStates::of_text`, the whole-file pass the
states job makes: 13.7 to 63.8 µs per 100 lines, about what lexing costs.
A 10,027-line Rust file (the sample repeated) takes 3.5 ms. Budget: states
ready within 100 ms of the diff for files up to 10,000 lines.

Diff view, `res://tests/perf/diff_bench.tscn` (windowed, debug gdext) on
the P1 setup: the P5 plan commit built from `git archive` (before) and this
branch (after), alternating, two runs each. `states_ms` is new: from the
selection to the states landing (a `git cat-file` of the old side, the
working file and both passes, debug build), about 40 ms after the diff.

```text
                               before            after
load                            91.0 / 105.8 ms   106.0 / 104.8 ms
states ready                       -              144.7 / 145.8 ms
unified fetch 300 rows, p50    1837 / 1692 us    1692 / 1690 us
side by side fetch, p50        3865 / 3819 us    3828 / 3816 us
minimap tile unified, p50       533 /  535 us     524 /  530 us
minimap tile split, p50         743 /  715 us     756 /  745 us
paging frame p99               47.2 / 47.3 ms    46.3 / 47.8 ms
```

## File lists as a tree

`res://tests/perf/tree_bench.tscn -- --repo=<dir>/repo` on the repository
`tests/perf/tree_bench_prep.sh` builds: 20,000 new files in 200 folders
(`module-NN/part-NN/file-NNN.txt`). Changes is opened as a list, shown as a
tree, then as a list again; each mode adds a file and refreshes five times
and scrolls 240 frames. Windowed at 1280×800 off screen, release gdext,
Windows 11, 20 cores (2026-12-11):

```text
                          tree (20,220 rows)       list (20,000 rows)
flip to the mode          29.4 ms                  22.2 ms
refresh to the new row    p50 499 ms, max 505 ms   p50 509 ms, max 527 ms
scroll a row a frame      p50 5.88 ms, max 9.1 ms  p50 5.88 ms, max 9.4 ms
scroll a page a frame     p50 5.89 ms, max 14.6 ms p50 5.89 ms, max 10.4 ms
Godot static memory       231.6 MB at the end
```

A refresh is `git status` over the 20,000 untracked files either way; the
tree's build is a small part of it: `gitbello-cli file-tree <repo> --changes
--time` (release) builds the 220 folders and 20,220 rows in 8.6-9.9 ms.

## Changes' All files mode

The same `tree_bench.tscn` run on the same 20,000 new files then turns on
All files in Changes: a card per file. Windowed at 1280×800 off screen,
release gdext, Windows 11, 20 cores, with other sessions' builds running
(the list's own refresh took 1.4-1.9 s in this run against 0.5 s in the
tree run above, so compare the two columns of a row, not runs):
(2026-12-12)

```text
turn on (to the top card loaded)        342 ms, 20,000 cards
line counts (numstat + 20,000 sizes)    1,496 ms in the background
refresh to the new card                 p50 1,581 ms, max 1,711 ms
  the list's, same run                  p50 1,425 ms, max 1,956 ms
  the stream's read of every entry      28.6-30.0 ms (stream_shape 2.3-3.0 ms)
scroll a row a frame                    p50 5.88 ms, p95 11.4 ms
scroll a page a frame                   p50 19.7 ms, p95 28.7 ms
content height changes while scrolling  0-1 of 240 frames
panels made                             11 (110 ms in all)
Godot static memory                     263.9 MB at the end
```

The stream reads its entries as numbers (`RepoSession.stream_shape`, nine
per entry: file, flags, state, rows, estimates, lines added and removed)
and reads a card's whole row only when it shows; before that, reading
20,000 rows took 0.9-1.3 s per refresh and turning on took 1.9 s. A page a
frame puts about eleven new one-line cards on screen each frame (about a
millisecond each to fill); the strip's overview of the 20,000 entries is
fetched at most every 150 ms while cards load.

### Typing in a card

`stream_bench.tscn -- --typing=<file>`: 200 keys typed at the end of an
added line, each timed from the key event to the end of the frame that
shows it, in the file's Changes card and then in One file. A throwaway
repository with 68 changed files (67 of 120 lines, one of 3,000 lines with
60 changed lines). Windowed off screen, debug gdext, Windows 11, 20 cores,
other sessions' test runs and builds going on (CPU 16-100 % around the
runs, sampled before each).
(2026-12-13)

```text
file          card: p50 / p99 / max       One file: p50 / p99 / max
120 lines     11.66 / 13.44 / 13.65 ms    11.66 / 11.76 / 11.79 ms
              13.84 / 37.66 / 57.12 ms    11.60 / 21.11 / 26.26 ms   (load not sampled)
3,000 lines   11.71 / 11.80 / 14.39 ms    11.71 / 17.61 / 17.67 ms   (CPU 90 %)
              11.69 / 17.62 / 23.43 ms    11.70 / 17.64 / 22.03 ms
```

A key shows on the next frame in both: the medians are the frame time
(vsync), and a card costs nothing a frame of its own doesn't; the tails
are the busy machine's.

### Conflicts in cards

A throwaway merge stopped on 200 conflicted files (60 lines, two blocks
each) with 20 clean edits, `gitbello-cli stream <repo> --changes --rows
<window> --time`, release build, Windows 11, 20 cores, other sessions'
test runs going on. The status refresh is the median of five, each timed
until every job it started is done.
(2026-12-13)

```text
turn on (to the window's 12 resolver cards read)   91-119 ms
line counts (numstat)                              220-228 ms in the background
status refresh, 12 resolver cards in the window    147-197 ms
  the same with 12 clean cards in the window       76-77 ms
  All files off                                    70-80 ms
a block choice to its card redrawn (windowed)      8.5-10.0 ms
```

A status refresh reads every loaded resolver card again (as One file reads
its resolver), about 6-10 ms a card: 70-120 ms over the clean window,
which misses the +50 ms target (left for a later change). Skipping the read of a card whose file is the
text its resolver already holds would remove most of it.

## Syntax highlighting: more scripting languages

Lexing, release `gitbello-cli highlight-bench` as in P1. The six new
samples:

```text
language      lines      lines/s   us/100 lines     us/long line
batch            32      2533149           39.5               51
dart             53      3962321           25.2                7
lua              36      3912193           25.6                8
php              43      3314321           30.2               53
ruby             56      4189578           23.9               71
zig              53      4049666           24.7                6
all (42)                 3476774           28.8
```

The machine ran slower than in P3: the P3 build, timed the same day on its
36 samples, gave 29.2 µs per 100 lines (26.4 in P3's run); this branch
gave 28.8, 29.2 and 29.9 over three runs. Budget: 1 ms per 100 lines,
5 ms per long line.

Diff view, `res://tests/perf/diff_bench.tscn` (windowed, debug gdext) on
the P1 setup: the P3 commit built from `git archive` (before) and this
branch (after), alternating, two runs each. Within noise.

```text
                               before            after
unified fetch 300 rows, p50    1694 / 1769 us    1692 / 1740 us
side by side fetch, p50        3776 / 3769 us    3718 / 3777 us
minimap tile unified, p50       527 /  525 us     517 /  539 us
minimap tile split, p50         728 /  733 us     733 /  724 us
paging frame p99               48.3 / 48.1 ms    48.2 / 48.3 ms
```

## Syntax highlighting: web and data languages

Lexing, release `gitbello-cli highlight-bench` as in P1: 26.4 µs per 100
lines over the 36 samples (P2: 27.0 over 24). Budget: 1 ms per 100 lines,
5 ms per long line.

```text
language      lines      lines/s   us/100 lines     us/long line
css              33      3771644           26.5               98
csv               6      4321210           23.1               46
diff             19      6779661           14.8                7
dotenv           10      5056890           19.8               41
gitattributes     9      4302103           23.2               91
html             21      2529968           39.5               83
ignore           10      8074283           12.4               25
less             25      4208754           23.8               62
scss             35      4507405           22.2               91
sql              23      2637312           37.9               63
tsv               5      7905138           12.7               12
xml              17      3415712           29.3               26
all (36)                 3783370           26.4
```

Lines are now lexed raw, with their tabs (TSV delimiters, Makefile
recipes), and tokens mapped to the displayed columns. Diff view,
`res://tests/perf/diff_bench.tscn` (windowed, debug gdext) on the P1 setup
(5,142-line Rust file, 5,878 rows): the P2 commit built from `git archive`
(before) and this branch (after), alternating, two runs each.

```text
                               before            after
unified fetch 300 rows, p50    1668 / 1652 us    1657 / 1633 us
side by side fetch, p50        3810 / 3761 us    3770 / 3748 us
minimap tile unified, p50       511 /  500 us     528 /  527 us
minimap tile split, p50         718 /  678 us     714 /  723 us
paging frame p99               49.2 / 48.0 ms    49.9 / 47.8 ms
```

A first version copied each line into a new `String` before lexing; the
fetches were 5% and the tiles 4 to 7% slower. Lexing the borrowed text
brought the fetches back level; the tiles stay 1 to 5% slower (they also
validate each line's UTF-8 twice).

## Syntax highlighting: more languages

Lexing, release `gitbello-cli highlight-bench` as in P1. The Spec lexer looks
words up in tables built once per language (an FNV hash map, and which ASCII
characters can open a comment, string or attribute), which more than pays
for the new rules: 27.0 µs per 100 lines over all samples (P1: 27.9 over 11
languages). Budget: 1 ms per 100 lines, 5 ms per long line.

```text
language      lines      lines/s   us/100 lines     us/long line
c                27      3864319           25.9               67
cpp              32      3664682           27.3               15
csharp           28      2934857           34.1               16
dockerfile       22      3278933           30.5               14
gdscript         30      3905487           25.6                6
glsl             31      3938759           25.4               73
go               31      5132025           19.5               64
godot_resource   28      4683057           21.4               41
godot_shader     25      2243158           44.6               98
ini              19      4706465           21.2               10
java             29      3636820           27.5               32
javascript       27      3463315           28.9               56
json             13      3335899           30.0              110
kotlin           35      3946775           25.3               58
makefile         27      4528302           22.1               23
markdown         25      8080155           12.4                9
powershell       29      3123990           32.0               44
python           35      2916545           34.3               79
rust             33      2875817           34.8                6
shell            29      3888703           25.7               86
swift            27      3597841           27.8                6
toml             18      5902607           16.9                5
typescript       35      3478261           28.7               55
yaml             26      4994237           20.0               41
all                      3706144           27.0
```

Diff view, `res://tests/perf/diff_bench.tscn` (windowed, debug gdext) on the
P1 setup (a 5,142-line Rust file, every seventh line edited, 5,878 rows):
the P1 commit built from `git archive` (before) and this branch (after),
alternating, two runs each. Budget: no regression over 10%.

```text
                               before            after
unified fetch 300 rows, p50    1694 / 1643 us    1647 / 1662 us
side by side fetch, p50        3754 / 3778 us    3746 / 3876 us
minimap tile unified, p50       528 /  518 us     500 /  509 us
minimap tile split, p50         736 /  730 us     703 /  682 us
overview (800 buckets)          0.1 ms            0.1 ms
paging frame, p50 / p99        6.96 / 43 ms      7.00 / 48 ms
```

Before the tables, with the word lists scanned and a `String` allocated per
word, the tiles were 8% (unified) and 11% (split) slower than P1.

## Syntax highlighting: the framework

Lexing, release `gitbello-cli highlight-bench` over the core samples
(200 rounds; the long line is the sample's code lines joined up to the
10,000-character lexing limit). Budget: 1 ms per 100 lines, 5 ms per long line.

```text
language      lines      lines/s   us/100 lines     us/long line
c                27      2617928           38.2              139
gdscript         30      3497726           28.6              109
go               31      3822441           26.2              124
javascript       27      2743624           36.4              148
json             12      5692600           17.6               66
markdown         23     10233593            9.8                6
python           34      3077202           32.5              123
rust             32      2403485           41.6               94
shell            29      4421743           22.6               99
toml             18      5164252           19.4                7
yaml             26      5183930           19.3               78
all                      3584741           27.9
```

Diff view, `res://tests/perf/diff_bench.tscn` (windowed, debug gdext) on a
temp repo with a 5,142-line Rust file, every seventh line edited (5,569
rows), two runs each of `main` (before) and this branch (after). Budget: no
regression over 10%.

```text
                               before            after
unified fetch 300 rows, p50    1713 / 1914 us    1718 / 1764 us
side by side fetch, p50        3820 / 3987 us    4031 / 3812 us
minimap tile unified, p50       537 /  575 us     589 /  561 us
minimap tile split, p50         763 /  778 us     819 /  794 us
overview (800 buckets)          0.2 ms            0.2 ms
paging frame, p50 / p99        6.97 / 47 ms      6.97 / 46 ms
```

The differences are within run-to-run noise (tiles +3 to 5%, fetches
either way).

## Image diffs

`res://tests/perf/image_bench.tscn -- --repo=<root> --file=big.png,photo.jpg`
(windowed, Windows 11, Compatibility renderer) on a throwaway repo where both
files are modified: `big.png` 4096×4096 (15.1 MiB, both sides) and
`photo.jpg` 4600×3200 (19.6 MiB, just under the 20 MiB preview limit, both
sides). The release and debug gdext builds give the same times: the diff
job is bound by git.

```text
                          4096² PNG    19.6 MiB JPG
diff job (git + bytes)    311 ms       484 ms
first picture             568 ms       715 ms
longest frame meanwhile   16.0 ms      16.4 ms   (idle: 8.5 ms)
show_info (bytes copied)  13.0 ms      15.0 ms
again, from the cache     308 ms       481 ms    (longest frame 8.5 ms)
```

The diff job is `git diff` (235–270 ms for a 20 MB binary: git hashes the
working file) and `git cat-file` of the old blob (about 130 ms), so the
300 ms target to the first picture is missed for files this large;
decoding both sides on worker threads adds about 250 ms. The main thread
target is met: an image larger than 2048 px shows a 2048 px preview with
mipmaps made on the worker, one texture uploads a frame, and the full image
uploads only when zoomed in past the preview (uploading a full 4096² texture
took 31–39 ms, and both sides landed in one frame: 85–119 ms before).

2026-11-23, the sides read in their own job beside `git diff`
(`image::read_sides_early`), shown as they decode. A throwaway repo where
both files are modified: `big.png` 4096×4096 (15.4 MiB, a third noise) and
`photo.jpg` 4600×3200 (19.6 MiB, noise), Windows 11, release gdext, three
interleaved runs of each build; `image_bench` now shows the panel each new
state of the diff and counts the first picture even when it comes first.

```text
                        before          after
4096² PNG
  diff ready            247–255 ms      188–197 ms
  first picture         360–362 ms      181–187 ms
  again, from the cache 233–245 ms      52–59 ms
19.6 MiB JPG
  diff ready            421–423 ms      278–301 ms
  first picture         636–642 ms      354–373 ms
  again, from the cache 411–419 ms      135–142 ms
longest frame           15–28 ms        14–17 ms   (idle: 8.0–8.5 ms)
```

The 300 ms target is met for the PNG; the JPG still takes the old blob's
read (`cat-file`, ~130 ms for 20 MB) plus decoding on the workers before
both sides show. Shown again, a picture now waits only for the sides' read
(the decoded images are kept by blob id), not for `git diff`.

## Co-authors in the graph load

2026-11-07, git/git (fresh clone, 86,059 commits, 238 `Co-authored-by`
trailers), git 2.53.0, release `gitbello-cli graph-bench`, three runs each.
The log format gains `%(trailers:key=Co-authored-by,valueonly,unfold,separator=%x1e)`.

```text
                before            after
first page      623 to 677 ms     658 to 665 ms (one cold outlier: 1065 ms)
full index      795 to 861 ms     998 to 1003 ms
index memory    58.5 bytes/commit 58.5 bytes/commit
string memory   4.13 MiB          4.14 MiB
```

The extra ~190 ms is git's: `git log` alone takes 833 to 1011 ms with the
old format, 980 to 1033 ms with the trailers and 1077 to 1167 ms with the
whole body (`%b`). Co-authors are stored only for the rows that have them
(three `u32` vectors), so the index does not grow per commit.

## File history

2026-11-10, git/git (82,797 commits), git 2.43.0, Linux, 4 cores, release
`gitbello-cli file-history <root> <file> --time`, warm, three runs each.
"First row" is the time from the request to the first commit a view could
show; "full list" is every pass done (one pass per name the file had).

```text
file              commits  passes  first row     full list
Makefile          3,285    1       13 to 34 ms   1.50 to 1.68 s
builtin/log.c     863      2       11 to 15 ms   1.70 to 1.81 s
t/t4202-log.sh    177      1       45 to 52 ms   1.33 to 1.38 s
README.md         55       2       47 to 52 ms   0.97 to 1.00 s
```

The 100 ms target to the first rows is met; the full list is git's walk of
the whole history, once per pass. For reference, on the same clone:
`git log -- Makefile` takes about 0.8 s and
`git log -- builtin/log.c builtin-log.c` about 0.75 s without diffs; the
raw entries, the line counts and rename detection (`--raw --numstat -M`)
make up most of the rest, and the second pass of a renamed file costs
another walk.

- **`--follow`.** `git log --follow -- builtin/log.c` lists 611 commits in
  2.9 s. The path-limited log over both names lists 863, the same commits
  as `git log -- builtin/log.c builtin-log.c`: the 252 others were made
  under the old name on branches merged after the rename.
- **Merges.** `--diff-merges=first-parent` on `git log` turns history
  simplification off: `Makefile` lists 21,072 commits instead of 3,285, in
  2.2 s instead of 0.8 s. The log is read without merge diffs and
  `git diff-tree --stdin` reads the merges it lists, a batch per chunk.
- **Cold.** After dropping the page cache, `Makefile`'s full list took
  1.92 s (`git log --raw --numstat -M -- Makefile` alone: 2.09 s).
- **One outlier.** A run started right after `cargo xtask check` took
  2.2 s to the first row and 32.7 s to the full list of `Makefile`. It did
  not come back in the runs above, cold or warm; the machine was most
  likely still busy, but the cause was not measured.

## Blame

2026-11-11, git/git (82,797 commits), git 2.43.0, Linux, 4 cores, release
`gitbello-cli blame <root> <file> --rev HEAD --time`, warm, three runs each.
"Text" is the time from the request to the file's lines (what the view
shows first), "first block" to the first lines git names a commit for, and
"blame" to the last.

```text
file              lines   commits  text       first block   blame
Makefile          4,144   956      3 to 5 ms  12 to 13 ms   1.49 to 1.51 s
builtin/log.c     2,858   395      3 ms       13 ms         0.84 s
README.md         75      19       2 to 3 ms  16 to 17 ms   0.40 to 0.46 s
```

The text and the first names are on screen well inside the 100 ms target;
the rest is git's walk, streamed into the gutter as it goes
(`git blame --incremental` of `Makefile` alone: 1.5 s, the same as
`--porcelain`).

- **Options.** `Makefile` with `-w -M` (Ignore whitespace and Detect moved
  lines): 2.03 to 2.09 s, 1,000 commits named instead of 956.
- **Skips and Follow lines** (2026-12-05, gitbello's own
  `rust/crates/gitbello-core/src/runtime.rs`, 7,368 lines, 70 commits; debug
  build, Windows, git 2.53, warm, three runs each). Reading the skipped
  commits (the choices file, `.git-blame-ignore-revs` and one
  `git config --get-all blame.ignoreRevsFile`) sits between the text and the
  first block: 23 to 27 ms. Times from the request:

  ```text
  follow        text      skips     first block   blame
  Off           36-37 ms  61-64 ms  95-107 ms     156-195 ms
  In file (-M)  35-37 ms  59-66 ms  94-104 ms     331-340 ms
  Across (-C)   33-36 ms  58-62 ms  110-119 ms    1.01-1.09 s
  ```
- **Working copy.** `Makefile` without `--rev` (the file on disk, no
  uncommitted lines): the text in under 1 ms, the first block in 8 to
  10 ms, the blame in 1.22 to 1.41 s.
- **One outlier.** The first run after `cargo build --release` took 1.8 s
  to the text, 2.8 s to the first block and 24.4 s to the end. It did not
  come back in the eleven runs that followed; as for file history, the machine was
  most likely still busy, and the cause was not measured.

## Editing the working copy: re-diff per edit

Core at opt-level 2 (the dev profile), Windows, one edit then `Draft::diff()`
(the port of git's xdiff, then the parse), synthetic files.

```text
file                                   edit + diff
10,000 lines (avg of 200 keystrokes)   0.65 ms (worst 0.88 ms)
60,000 lines, 1.5 MB                   3.4 ms (xdiff 1.5 ms)
60,000 lines, ~2,000 lines changed     12.4 ms (1,512 hunks)
draft of a 10,000-line file            0.7 ms
```

Only the records between the common prefix and suffix are classified (git
classifies both whole files first: 9 ms of the 60,000-line case did that).

### In the resolver

Release build, Windows, a conflicted file with two blocks: one keystroke on a
line between them through `Runtime::edit_draft` (the edit, then the
resolver's file parsed again from the draft's text and laid out), 40 per
size; the line states follow in a job.

```text
file           keystroke (median, worst)   re-parse
1,000 lines    0.06 ms, 0.19 ms            0.05 ms
10,000 lines   1.3 ms, 1.4 ms              1.1 ms
60,000 lines   6.1 ms, 6.7 ms              5.9 ms
```

## Absorb

Release build, Windows, `gitbello-cli absorb <repo> --time` on a 200-commit
branch whose commits each changed a 400-line file (`f.txt`) and one of 20
other files. The check is what the preview waits for: the selection's
`diff -U0`, one `log -z --name-status` of the editable commits and one
`log -p -U0` limited to the files' names (it was one diff per commit, 6 s on
the same branch, before).

```text
case                                         check (5 runs)    absorb
a change no commit owns (walks all 200)      637–658 ms        -
two changes owned by commits 1 and 100       656–676 ms        7.8 s
```

The absorb's time is mostly `rebase -i` replaying 199 commits.

Fold in's conflict check on the same branch, into its oldest commit (199
commits after it), timed as the job's git calls from a script (5 runs, with
two `rev-parse` calls the job does not make): `commit-tree` of the fixup,
`merge-tree --write-tree --merge-base=HEAD` and the `log` of the later
commits naming the conflicted files took 136–219 ms (the first run cold).
The job also builds the selection's tree in a temporary index first, as the
absorb check does.

## Restack check

Debug build, Windows (20 cores), a stack whose branches (one commit each) are
each checked out in their own worktree, the base moved by one commit. The
check replays every moving branch on throwaway commits and reads the status
of every stack worktree; the check dialog opens after 0.2 s with a spinner
until it arrives ([STACKS.md](STACKS.md)).

```text
case                                          time to the dialog's rows
3 branches (restack_flow_smoke)               1.5–2.1 s
6 branches (restack_flow_smoke)               2.5–7.3 s (7.3 s beside other smoke runs)
6 branches, gitbello-cli restack --dry-run    check 2.7–3.0 s (3 runs)
merge dialog, rebase with Move branches above 1.7–2.1 s to the rows (3 branches)
merge dialog, a plain rebase's check          0.17 s
```

## Tags window

Repository → Tags… on a debug build, Windows, 20 cores. The repository: 1,000
commits and 5,000 tags (2,500 annotated with five-line messages, 2,500
lightweight), refs packed (`git pack-refs --all`; 5,000 loose tag files took
`git for-each-ref` itself 15 s while a build loaded the machine). Window times
from a scratch bench in a windowed sandbox, three opens in one run:

| Step | First open | Reopens |
|---|---|---|
| `Actions.run_action(&"repo.tags")` returns | 24 ms (no rows yet) | 77 ms (rows from the last read) |
| `tags_loaded` (the read on a worker thread) | 321 ms | 125-184 ms |
| first frame drawn with 5,000 rows | 373 ms | 177-237 ms |
| `tag_rows()` (gdext, 5,000 dictionaries) | 16-20 ms | |
| rows rebuilt after a read (`tag_rows` and the list) | 44-49 ms | |
| a filter keystroke (rows kept between reads) | 14 ms (40 ms when it read `tag_rows` again) | |
| a frame while open | 3-7 ms | |
| static memory | +15 MB on the first open, +0.8 MB per reopen | |

`gitbello-cli tags <root> --time` (the runtime started, the read, the rows):
5,000 tags 1.1-1.3 s read, 18-51 ms rows; git's own repository (1,012 tags)
0.8-1.3 s read, 0.4 ms rows, read-only. The CLI's read includes starting the
runtime (0.4 s on a three-tag repository).

## Smoke suite: shards and a compile-only pass

`cargo xtask smoke` wall time, warm build, on the machine above (20 threads,
nothing else running). Before: `df21a2c`, one Godot process. After: four shards
plus a compile process (`min(4, cores / 2)`), split by the last run's times.

| Run | Min | Median | Max | Runs |
|---|---|---|---|---|
| Before (one process) | 213.2 s | 221.8 s | 269.4 s | 3 |
| After (4 shards) | 76.3 s | 84.3 s | 97.3 s | 11 |
| `--shards 1` (one process, as before) | | 190.7 s in Godot | | 1 |
| `--compile-only` | | 11-14 s in Godot (236 scripts) | | many |

In the sharded runs the four shards end within a few seconds of each other
(tests take 55-72 s per shard). The other ~20 s are the build check, the
import and the fixtures (each shard builds its own, ~12 s, alongside the import).
Tests run slower side by side: `merge_smoke` takes 16-17 s alone and 19 s
in a shard.

The known timing-sensitive checks (`action_menu_smoke` "and stops after a
moment", `merge_smoke`'s undo checks, `worktrees_smoke`'s delete-while-in-use)
failed 0 times in the 11 sharded runs and the 3 single-process ones. They
did fail with the machine already busy (another session's core suite and a release
build): a sharded run then took 244 s, and `merge_smoke`, `home_smoke` and
`worktrees_smoke` "tracking the remote branch" failed. That same shard
replayed alone passed in 80 s.

Lowering low processor mode's sleep per frame from 6.9 ms to 1 ms
(`OS.low_processor_usage_mode_sleep_usec`) saved nothing (86.5 s, 90.6 s and
140.2 s), and its first run failed `branches_smoke` and `worktrees_smoke`, so
the runner keeps the default.

## Fewer git processes per refresh

The CLI backend keeps each repository's paths (the `rev-parse --git-dir
--git-common-dir --is-bare-repository` most reads start) and its remotes
(`remote -v`, read twice per refs refresh) until the files they come from
change: the worktree's `.git` file, the common `config` and
`config.worktree`, stamped by modified time and size. A refs refresh now starts
one git process (`for-each-ref`) instead of four.
Whether any remote branch exists (asked by status before it counts an
unpushed branch's commits, and by Delete branch and the merge checks) is read
from `refs/remotes/` and `packed-refs` instead of a `for-each-ref`; a reftable
repository still asks git.

Git processes started by the `merge::` and `content_merge::` tests (28 tests,
counted with `GIT_TRACE2`), before (`fd9bbbb`) and after:

| Command | Before | After |
|---|---|---|
| all (paths and remotes cached) | 3,867 | 3,133 (-19%) |
| `rev-parse` (repository paths) | 417 | 31 |
| `remote -v` | 382 | 29 |
| `for-each-ref --count=1 refs/remotes/` (status) | 332 | 0 |

The core suite's wall time on the machine above, busy with other sessions'
builds, alternating before and after: 210.6 s → 189.2 s, then 242.9 s → 244.3 s.
Load swamps the difference. With the remote-branch check read from the files
too, the totals could not be counted cleanly: on the loaded machine 3 to 10 of
the 28 tests timed out (so did the build before both changes, 3 and 7 of 28),
cutting their runs short. The three tests that built 20-30 commits one add
and commit at a time now use one `git fast-import` (`TestRepo::commit_many`);
no merge test builds a long history.

`gitbello-cli busy-bench` on git/git could not compare refresh latency: on the
busy machine edit → diff and commit → status took ~30 s in both builds (the
watcher's busy hold, `watch::BUSY_HOLD`).

## Busy hold on tracked files only

The watcher's busy hold (up to `watch::BUSY_HOLD`, 30 s) now starts and lasts
only while tracked files are written, and git-dir changes report their refs
while Status waits. busy-bench appends an untracked `bench-churn.log` every
200 ms, which used to hold every refresh. `gitbello-cli busy-bench` on git/git,
quiet machine (an exclusive run), release builds of `009bc63` and of the change:

| Step | Before | After |
|---|---|---|
| open → status | 242 ms | 241 ms |
| open → every history | 3,588 ms | 3,787 ms |
| select file → diff shown (median) | 60 ms | 71 ms |
| edit → diff shows it (median of 4) | 30,140 ms | 1,401 ms |
| commit → status (median of 3) | 29,583 ms | 1,069 ms (max 1,823) |
| commit → history top (median of 3) | 29,910 ms | 2,005 ms |
| show other worktrees' history | 361 ms | 1,931 ms |
| longest poll (core per frame) | 7.8 ms | 1.4 ms |

Edit → diff is the 1 s cap on a burst that never goes quiet (the churn log)
plus the diff. Other worktrees' history is slower because the status reads the
hold used to put off now run beside it, one about every second while the log
grows. `gitbello-cli write-race --reader runtime` (tracked files rewritten while
the runtime watches): error 1224 failures 1 before, 0 after.

## `cargo xtask quick`

Wall time of `cargo xtask quick`, warm build, on the machine above, each after a
fresh one-line edit (`cargo xtask check` takes ~130 s and `cargo xtask smoke`
~85 s on the same machine).

| Edit | Picks | fmt | library + cli | clippy | test build | unit | core | Godot | Total |
|---|---|---|---|---|---|---|---|---|---|
| `src/runtime/branch_delete.rs` (3 runs) | `branch_delete::`, compile pass | 1.2-1.8 s | 6.5-7.5 s | 3.4-3.6 s | 3.5-4.5 s | 1.8-2.0 s | 6.5-8.0 s | 21.0-23.6 s | 28.7-32.9 s |
| a helper in `src/runtime.rs` | `line_states::`, `minimap::` (its callers), compile pass | 3.8 s | 19.2 s | 5.1 s | 7.8 s | 2.0 s | 3.1 s | 20.1 s | 43.2 s |
| `godot/ui/diff_view/diff_minimap.gd` | 4 smoke tests | 1.2 s | 6.6 s | 3.3 s | 3.5 s | 1.7 s | none | 38.4 s | 54.8 s |
| an unused variable in a script | `compare_smoke` | 1.3 s | 6.5 s | 5.6 s | 3.6 s | 1.5 s | none | 11.2 s (fails) | 19.1 s, fails |

With only the compile pass to run in Godot, clippy, the test build and the tests
run beside it (Godot: the import, then the compile pass of 236 scripts), so the
Rust columns overlap the Godot one. With smoke tests to run they go one after the
other: beside smoke tests the same load failed `worktrees_smoke` "tracking the
remote branch" (backlog #86) in 3 of 4 runs and 0 of 4 one after the other, with
`--core merge,worktrees,shelf_files,selection,absorb` and
`--smoke merge_smoke.gd,worktrees_smoke.gd,action_menu_smoke.gd,branches_smoke.gd,home_smoke.gd`:

| Order | Totals | Failed runs |
|---|---|---|
| Side by side | 83.8, 87.0, 107.8, 87.8 s | 3 of 4 (`worktrees_smoke` each time) |
| One after the other | 119.3, 92.8, 108.6, 97.4 s | 0 of 4 |

## Test slots and shared smoke fixtures

Measured 2026-12-12 and 13 on the machine above while other sessions ran their
own `check`, `smoke` and `quick` in other worktrees, on an xtask without the
queue. Side by side, suites time out rather than slow down:

| Run | Wall | Result |
|---|---|---|
| `cargo xtask check` | 1354 s | 81 core tests failed, all 20 s waits |
| `cargo xtask check` | 3642 s | core binary killed at its 3600 s limit |
| `cargo xtask check` | 1222 s | 96 core tests failed (core binary 1092 s) |
| `cargo xtask smoke`, 6 runs | 335-638 s | every shard at its 300 s limit |
| `smoke --only home_smoke` | 70.8 s in Godot | passed (6 s alone) |

`code_size_smoke`'s theme rebuild took 9 s. The recorded smoke times
(`target/smoke-times.tsv`) summed 1506 s for 70 tests, against 448 s for 96
tests on 2026-12-11. 4 and 8 shards could not be compared under that load
(592 s and 534 s, both timed out), so the default stays at 4.

For a while after that the tests of `check`, `smoke` and `quick` took test
slots (a machine-wide queue in xtask, since removed: runs are now queued
outside the repository): 4 per machine, every one for a full suite. Waits
seen: 299 s for a `smoke --only` behind another, 147 s and 277 s for two
runs queued behind a held lock (they started in arrival order), 52 s behind a
`testq` run. A 1-slot `smoke --only` ran beside another 1-slot run without
waiting.

Smoke fixtures are built once and copied into each shard instead of built by
every shard (four `gitbello-cli fixture` runs at once), all beside the Godot
import:

| Load | Import | Build once | Copy into 4 shards |
|---|---|---|---|
| light | 22.6 s | 11.3 s | 7.5 s |
| light | 51.0 s | 10.3 s | 14.1 s |
| heavy | | 34.7-46.1 s | 39.5-44.0 s |

The copy hard-links `.git/objects`, skips the hook samples (840 of 2686 files)
and rewrites the three kinds of git files that hold the fixture folder's path.
It stays inside the import's time when the machine is lightly loaded; under heavy
load it costs about as much as a second build.
