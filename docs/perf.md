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

**Lane width.** git/git's `--all` history keeps up to 164 lanes open at once: maint and seen merges of topics forked from old bases. That's the real topology. The UI draws at most Settings' Graph lanes (12 by default) and folds the rest into one overflow lane.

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

Home only asks for the cards on screen, a screenful at a time, and
each status arrives on its own, so the first cards fill in within ~100 ms.

The linked worktrees are read after the summaries, in the same two slots
(`linked`, 2026-12-24, same machine; the second run, with git's files in the
disk cache):

```text
C:\caleb\dev, depth 3
scan     17 repositories (16 not bare) in 2.6 ms
summary  16 of 16 in 1091 ms, first after 114 ms, 136 ms each
linked   7 worktrees of 16 repositories in 494 ms more

7 throwaway repositories, one with 12 linked worktrees and one with 4
scan     7 repositories (7 not bare) in 73.2 ms
summary  7 of 7 in 416 ms, first after 99 ms, 119 ms each
linked   17 worktrees of 7 repositories in 626 ms more
```

A first run on `C:\caleb\dev` took 1775 ms for the summaries and 672 ms more
for the worktrees.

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

## Branches of the commits HEAD lacks

2026-12-24, git/git (85,790 commits, 1,022 refs), git 2.53.0, release
`gitbello-cli graph-bench`, two runs. The walk behind History's icon on
commits of other branches (`OutsideHead::find`), for the checked-out commit
and as if one halfway down the history were checked out:

```text
HEAD        3,227 commits in  10 sets of refs   1.9 to 2.1 ms
halfway    43,392 commits in 423 sets of refs   6.3 to 6.4 ms
```

It runs in a background read job once per graph load, HEAD or ref change.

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

### In a very long line

`long_line_bench`, release build, Windows, windowed at 170 Hz (5.9 ms a frame): a minified
file of 964 KB in one line, edited, in the Changes diff. Before, the view got only the
line's first 2,000 characters; now it gets the columns on screen
([DIFF_VIEW.md](DIFF_VIEW.md#long-lines)). Medians of 40, with the slowest:

| | Before | After |
|---|---|---|
| A key at the line's start, until its frame | 321 ms (479) | 27 ms (38) |
| A key at the line's end, until its frame | 322 ms (425) | 25 ms (31) |
| An arrow key | 74 ms (85) | 0.4 ms (0.6) |
| End | 76 ms, stopped at column 2,001 | 0.4 ms, at column 964,519 |
| Scrolling sideways, 40 or 5,000 columns a frame | 5.9 ms (9.7), to column 2,001 | 5.9 ms (6.4), to the end |

A key misses one 60 Hz frame (16.7 ms) by 8 to 10 ms there. The same key in a file of short
lines takes 16 to 18 ms, before and after.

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

## Ignore rules window

`gitbello-cli ignore-rules <root> --time --runs 1` with `GITBELLO_GIT_TALLY` set,
release builds before and after the window kept its rules and split its checks,
Windows, 20 cores: three rounds of the two builds in turns in one exclusive slot,
medians. *30,000 ignored*: 30 folders with 1,000 ignored logs, 100 tracked files
and a `.gitignore` each. *gitbello*: a worktree of this repository.

| Step | 30,000 ignored, before | after | gitbello, before | after |
|---|---|---|---|---|
| first opening: the lines | 76 ms | 48 ms | 58 ms | 35 ms |
| first opening: the counts | 2,649 ms | 841 ms | 218 ms | 132 ms |
| opened again: lines, counts | 63, 2,529 ms | 0, 0 ms | 59, 191 ms | 0, 0 ms |
| opened again: the fresh load ends | 2,529 ms | 870 ms | 191 ms | 121 ms |
| 5 status refreshes 100 ms apart: all done | 2,890 ms | 1,761 ms | 673 ms | 700 ms |
| the same: loads that finished, git processes | 1, 24 | 2, 25 | 1, 31 | 5, 35 |

Nearly all of a large load is `git check-ignore`, about 80 ms per 1,000 paths: four
processes share the list (10 git processes a load instead of 7). In a small
repository a load now fits between two refreshes, so each one's counts show instead
of only the last's, for a few more git processes.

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

## Core and smoke test times: baseline

Taken 2026-12-13 at `e90998a` (branch `cc/b1-timing-rules-390ad4`) on the machine above
(i7-12700, 20 threads, git 2.53.0.windows.3), right after a reboot. Each run held
every test slot, so no other session's tests ran beside it; other sessions'
builds could. CPU load (5 samples over 2 s) and `cargo xtask queue`:

| Moment | CPU | Queue |
|---|---:|---|
| test-times gets the slots (12:00:31) | 44% | test-times running; another worktree's `smoke` waiting |
| test-times ends (12:05:29), slots released | 29% | that `smoke` running |
| smoke gets the slots (12:08:29) | 25% | smoke running, nobody waiting |
| smoke ends (12:11:10), slots released | 0% | empty |

`cargo xtask test-times` (four tests at once, each alone in its own process)
took 299 s and every test passed; `cargo xtask smoke` took 148.7 s in Godot (four
shards of 109-149 s, compile pass 22 s), every test passed. Each core time is
the test process's wall time; "git s" sums the git processes' times, which can
exceed it because a test's job threads run git side by side.

724 core tests: 1196.3 s of test time, 52740 git calls, 1701.5 s in git (each time includes a process start of ~11 ms).

**Slowest 15**

| Test | s | git calls | git s |
|---|---:|---:|---:|
| `restack::times_a_stack_of_thirty_commits` | 11.4 | 356 | 10.9 |
| `restack::continue_in_the_app_carries_on_and_the_operation_log_records_it` | 8.2 | 499 | 14.7 |
| `fast_forward::undo_leaves_a_branch_that_moved_since_and_says_so` | 7.0 | 254 | 9.6 |
| `shelf_files::restore_one_preserves_staging_unrelated_local_edits_and_the_remainder` | 6.5 | 302 | 8.8 |
| `restack::a_conflict_pauses_in_its_worktree_and_continue_carries_on` | 6.5 | 223 | 6.4 |
| `restack::a_rebase_finished_outside_gitbello_leaves_the_rest_out_of_date` | 6.5 | 207 | 6.3 |
| `restack::a_second_conflict_pauses_again_and_switches_back_after` | 6.4 | 202 | 6.2 |
| `selection::amend_session_rejects_stale_head_and_preserves_failed_hook_state` | 6.3 | 355 | 9.5 |
| `fast_forward::moves_every_branch_and_undo_puts_them_back` | 6.1 | 203 | 8.4 |
| `absorb::absorbs_a_commit_into_older_ones` | 5.6 | 255 | 8.3 |
| `restack::scope_branch_moves_only_that_branch` | 5.6 | 195 | 5.5 |
| `stack::worktrees_of_one_repository_share_one_squash_check` | 5.6 | 411 | 13.4 |
| `absorb::pushed_commits_take_changes_only_when_asked` | 5.5 | 230 | 7.5 |
| `history_edit::squashes_fixes_up_and_drops` | 5.5 | 312 | 9.5 |
| `restack::rebase_update_refs_moves_no_other_branch` | 5.5 | 178 | 5.3 |

**Most git calls (15)**

| Test | s | git calls | git s |
|---|---:|---:|---:|
| `restack::continue_in_the_app_carries_on_and_the_operation_log_records_it` | 8.2 | 499 | 14.7 |
| `stack::worktrees_of_one_repository_share_one_squash_check` | 5.6 | 411 | 13.4 |
| `restack::times_a_stack_of_thirty_commits` | 11.4 | 356 | 10.9 |
| `selection::amend_session_rejects_stale_head_and_preserves_failed_hook_state` | 6.3 | 355 | 9.5 |
| `oplog::records_operations_and_restores_to_before_one` | 5.4 | 345 | 9.6 |
| `commit_message::skipping_hooks_finishes_a_merge_and_a_cherry_pick` | 4.4 | 313 | 8.9 |
| `history_edit::squashes_fixes_up_and_drops` | 5.5 | 312 | 9.5 |
| `oplog::moves_a_branch_in_another_worktree_and_keeps_its_changes` | 3.9 | 305 | 8.9 |
| `shelf_files::restore_one_preserves_staging_unrelated_local_edits_and_the_remainder` | 6.5 | 302 | 8.8 |
| `worktrees::add_lock_remove_and_prune_worktrees` | 4.0 | 282 | 7.9 |
| `shelf_files::undo_refuses_a_changed_or_missing_remainder_and_remains_available` | 5.0 | 281 | 8.6 |
| `merge::cherry_picks_as_commits_or_into_changes` | 4.6 | 273 | 8.5 |
| `reset::resets_keeping_changes_and_undoes` | 4.6 | 273 | 7.7 |
| `stack::gitbellos_own_creates_link_the_new_branch` | 4.5 | 262 | 7.5 |
| `merge::undoes_a_merge_commit_either_way` | 4.6 | 261 | 8.0 |

**Over 5 s (26)**

| Test | s | git calls | git s |
|---|---:|---:|---:|
| `restack::times_a_stack_of_thirty_commits` | 11.4 | 356 | 10.9 |
| `restack::continue_in_the_app_carries_on_and_the_operation_log_records_it` | 8.2 | 499 | 14.7 |
| `fast_forward::undo_leaves_a_branch_that_moved_since_and_says_so` | 7.0 | 254 | 9.6 |
| `shelf_files::restore_one_preserves_staging_unrelated_local_edits_and_the_remainder` | 6.5 | 302 | 8.8 |
| `restack::a_conflict_pauses_in_its_worktree_and_continue_carries_on` | 6.5 | 223 | 6.4 |
| `restack::a_rebase_finished_outside_gitbello_leaves_the_rest_out_of_date` | 6.5 | 207 | 6.3 |
| `restack::a_second_conflict_pauses_again_and_switches_back_after` | 6.4 | 202 | 6.2 |
| `selection::amend_session_rejects_stale_head_and_preserves_failed_hook_state` | 6.3 | 355 | 9.5 |
| `fast_forward::moves_every_branch_and_undo_puts_them_back` | 6.1 | 203 | 8.4 |
| `absorb::absorbs_a_commit_into_older_ones` | 5.6 | 255 | 8.3 |
| `restack::scope_branch_moves_only_that_branch` | 5.6 | 195 | 5.5 |
| `stack::worktrees_of_one_repository_share_one_squash_check` | 5.6 | 411 | 13.4 |
| `absorb::pushed_commits_take_changes_only_when_asked` | 5.5 | 230 | 7.5 |
| `history_edit::squashes_fixes_up_and_drops` | 5.5 | 312 | 9.5 |
| `restack::rebase_update_refs_moves_no_other_branch` | 5.5 | 178 | 5.3 |
| `oplog::records_operations_and_restores_to_before_one` | 5.4 | 345 | 9.6 |
| `restack::restacks_across_worktrees_and_their_files_follow` | 5.4 | 181 | 5.2 |
| `restack::a_base_only_behind_its_remote_restacks_onto_the_remote` | 5.3 | 159 | 5.2 |
| `absorb::absorbs_the_ticked_changes_and_keeps_every_file` | 5.3 | 247 | 7.9 |
| `sync::amending_a_pushed_commit_is_a_rewrite_and_force_pushes_with_a_pinned_lease` | 5.3 | 220 | 7.6 |
| `line_staging::random_selections_stage_exactly_what_was_picked_2` | 5.2 | 182 | 5.0 |
| `restack::a_conflicting_branch_checked_out_nowhere_runs_here_and_switches_back` | 5.2 | 173 | 5.0 |
| `draft_diff::generated_files_diff_like_git_histogram_and_minimal` | 5.2 | 10 | 4.6 |
| `fast_forward::a_branch_that_moved_since_the_refs_were_read_is_skipped` | 5.1 | 156 | 6.8 |
| `fast_forward::local_edits_keep_a_worktree_back_but_not_the_others` | 5.0 | 143 | 6.4 |
| `shelf_files::undo_refuses_a_changed_or_missing_remainder_and_remains_available` | 5.0 | 281 | 8.6 |

**Modules (78)**

| Module | tests | s | git calls | git s |
|---|---:|---:|---:|---:|
| `restack` | 23 | 112.7 | 3933 | 116.0 |
| `shelf_files` | 16 | 58.9 | 2947 | 91.4 |
| `worktrees` | 23 | 57.1 | 3159 | 96.8 |
| `merge` | 21 | 53.8 | 3023 | 92.3 |
| `selection` | 23 | 44.5 | 2405 | 68.5 |
| `absorb` | 11 | 40.8 | 1892 | 61.7 |
| `file_history` | 27 | 38.3 | 1369 | 48.6 |
| `fast_forward` | 8 | 37.6 | 1104 | 48.6 |
| `stack` | 16 | 36.5 | 1463 | 46.3 |
| `reset` | 10 | 36.2 | 1928 | 59.8 |
| `sync` | 12 | 36.0 | 1656 | 57.9 |
| `oplog` | 9 | 30.8 | 1929 | 57.2 |
| `history_edit` | 8 | 24.8 | 1371 | 42.4 |
| `stack_push` | 8 | 23.7 | 663 | 24.2 |
| `branch_delete` | 9 | 21.3 | 946 | 33.1 |
| `line_staging` | 10 | 20.5 | 738 | 20.9 |
| `compare` | 14 | 20.3 | 839 | 25.8 |
| `blame` | 20 | 19.1 | 532 | 21.6 |
| `search` | 20 | 18.8 | 476 | 21.1 |
| `draft_diff` | 9 | 18.8 | 50 | 16.5 |
| `shelf_lines` | 10 | 18.4 | 1042 | 31.0 |
| `branches` | 8 | 17.6 | 1039 | 32.5 |
| `profiles` | 11 | 16.9 | 925 | 25.8 |
| `shelves` | 9 | 16.7 | 999 | 31.5 |
| `remotes` | 7 | 16.2 | 871 | 28.7 |
| `commit_stream` | 16 | 15.6 | 848 | 26.7 |
| `worktree_move` | 10 | 15.6 | 1004 | 30.2 |
| `shelf_ops` | 7 | 14.7 | 732 | 24.1 |
| `apply_patch` | 10 | 14.0 | 794 | 24.6 |
| `merged_branch` | 7 | 12.8 | 689 | 21.1 |
| `avatars` | 22 | 12.4 | 300 | 9.1 |
| `ignore` | 12 | 12.4 | 783 | 23.9 |
| `graph_search` | 11 | 12.3 | 367 | 15.0 |
| `content_merge` | 7 | 11.3 | 414 | 14.2 |
| `commit_message` | 5 | 11.2 | 697 | 20.0 |
| `moves` | 8 | 11.1 | 670 | 19.2 |
| `ignore_rules` | 11 | 11.0 | 678 | 21.0 |
| `graph_load` | 14 | 10.6 | 249 | 9.9 |
| `watch` | 8 | 10.6 | 75 | 3.6 |
| `range_diff` | 6 | 10.3 | 312 | 10.7 |
| `history` | 6 | 9.1 | 288 | 10.0 |
| `host_stream` | 7 | 8.6 | 410 | 12.7 |
| `hidden_edits` | 7 | 8.3 | 430 | 14.2 |
| `drafts` | 7 | 7.7 | 424 | 12.7 |
| `image_diffs` | 8 | 7.7 | 281 | 8.6 |
| `backend` | 10 | 7.2 | 117 | 6.8 |
| `encoding` | 9 | 7.2 | 390 | 12.4 |
| `git_runner` | 13 | 7.0 | 112 | 6.6 |
| `folded` | 9 | 7.0 | 392 | 12.5 |
| `activity` | 7 | 7.0 | 208 | 6.6 |
| `library` | 9 | 6.9 | 121 | 6.8 |
| `patch` | 6 | 6.7 | 203 | 7.3 |
| `changes` | 8 | 6.6 | 240 | 8.8 |
| `diff_retry` | 4 | 6.2 | 307 | 8.8 |
| `line_endings` | 7 | 6.0 | 310 | 9.8 |
| `runtime` | 7 | 5.9 | 214 | 6.4 |
| `diff_algorithm` | 4 | 5.6 | 257 | 8.4 |
| `add_repository` | 6 | 5.4 | 118 | 5.0 |
| `busy` | 4 | 5.2 | 188 | 5.5 |
| `markdown_diffs` | 7 | 4.5 | 193 | 6.3 |
| `ignore_whitespace` | 6 | 4.2 | 122 | 4.5 |
| `file_tree` | 5 | 4.1 | 211 | 6.6 |
| `tree_stream` | 4 | 3.8 | 200 | 6.3 |
| `line_states` | 4 | 3.5 | 168 | 5.6 |
| `minimap` | 3 | 3.3 | 167 | 5.3 |
| `open_version` | 3 | 3.2 | 120 | 4.4 |
| `commit_details` | 3 | 2.8 | 91 | 3.2 |
| `find_in_file` | 4 | 2.7 | 175 | 5.0 |
| `identity` | 4 | 2.2 | 116 | 3.1 |
| `syntax_detection` | 2 | 2.0 | 95 | 3.2 |
| `jobs` | 18 | 1.8 | 0 | 0.0 |
| `palette` | 1 | 0.9 | 34 | 1.3 |
| `trust` | 3 | 0.9 | 39 | 1.2 |
| `highlight` | 11 | 0.8 | 0 | 0.0 |
| `diff_layout` | 1 | 0.7 | 44 | 1.2 |
| `moved_code` | 1 | 0.6 | 39 | 1.0 |
| `open_with_runtime` | 6 | 0.3 | 5 | 0.1 |
| `open_with` | 4 | 0.3 | 0 | 0.0 |

Per area of the test-suite work (A-D), core (`target/core-times.tsv`) beside smoke
(`target/smoke-times.tsv`, the same run's times per test, summed):

| Area | core tests | core s | git calls | smoke tests | smoke s |
|---|---:|---:|---:|---:|---:|
| A: reading (history, diffs, search) | 242 | 263.2 | 9641 | 30 | 106.1 |
| B: rewriting (merges, branches, stacks, oplog) | 161 | 480.4 | 21391 | 18 | 168.4 |
| C: working copy (changes, shelves, ignore) | 149 | 253.6 | 12743 | 17 | 88.1 |
| D: repositories, sync, shell | 172 | 199.1 | 8965 | 39 | 115.8 |
| **all** | 724 | 1196.3 | 52740 | 104 | 478.5 |

**Slowest smoke tests:**

| Smoke test | s |
|---|---:|
| `restack_flow_smoke.gd` | 45.5 |
| `merge_smoke.gd` | 21.6 |
| `shell_smoke.gd` | 20.4 |
| `shelves_smoke.gd` | 15.9 |
| `stack_push_merge_smoke.gd` | 15.5 |
| `worktrees_smoke.gd` | 15.0 |
| `changes_smoke.gd` | 13.5 |
| `stack_bar_smoke.gd` | 12.3 |
| `shelf_actions_smoke.gd` | 11.4 |
| `branches_smoke.gd` | 9.6 |
| `diff_retry_smoke.gd` | 9.6 |
| `diff_stream_smoke.gd` | 8.3 |
| `sync_smoke.gd` | 8.2 |
| `cherry_pick_smoke.gd` | 7.9 |
| `history_edit_smoke.gd` | 7.9 |

Before the reboot the same tools measured about five times slower on an
otherwise idle machine (CPU ~30%, git starting in ~40 ms): 6,018 s of core test
time with one test past its 20 s wait, the whole `core` binary in one process
337 s with 5 tests failing their waits, and every smoke shard at its 300 s
limit. Numbers that far off mean the machine, not the tests: reboot and measure
again.

## Cheaper fixtures

The core test helpers (`rust/crates/gitbello-core/tests/support`) start fewer git
processes, without changing what any test asserts or the repositories it gets:

- `TestRepo::commit` reads the new HEAD from the ref files instead of running
  `rev-parse`, and commits a file that was already there with `commit -i`
  instead of `add` and `commit`: 3 git processes become 2, or 1.
- `repo.build()` (`support/builder.rs`) writes a setup's commits, branches,
  switches, renames, removals, tags and merges with one `git fast-import` and
  one `git read-tree`, with the reflogs and `ORIG_HEAD` git would have written.
  Each step moves the fixture clock as the command it stands for, so the
  history is the same hash for hash; `support::tests` checks it against git.
- The multi-commit setups of 13 modules use it: file_history, restack, merge,
  fast_forward, reset, search, blame, absorb, compare, history_edit,
  branch_delete, selection, worktrees. `stack` keeps its plain setups (its
  tests check how branches real git made are inferred from their reflogs);
  `remotes` has no multi-commit setup to build.

Every git call is sorted by who started it: fixture calls before the first
call of the code under test (setup), fixture calls after it (asserts, mid-test
steps), and the code under test. Both builds ran back to back on 2026-12-13,
base `97801e7` then `0bcabdf`, each test alone in its own process, four at
once, holding every test slot (other sessions' builds could run):

| | Before | After |
|---|---:|---:|
| Core tests | 738 | 740 (2 support self-tests) |
| Git calls | 40,850 | 37,885 |
| Setup | 7,726 | 4,969 |
| Asserts and mid-test steps | 1,779 | 1,422 |
| Code under test | 31,345 | 31,494 |
| Test time (sum, s) | 1,160 | 1,025 |
| Time in git (sum, s) | 1,500 | 1,391 |

The code under test's calls move by a few hundred from run to run (the
runtime's refreshes follow the watcher), and under load more: the same base
measured under heavy load made 43,005 calls in 6,245 s of test time. Setup
calls are fixed. Setup was 18% of the calls; the code under test is 83% now,
so merging tests (steps 5-6) is where the rest is.

Per module (the 13 converted, then the two left as they were):

| Module | tests | calls before | after | setup before | after | s before | after |
|---|---:|---:|---:|---:|---:|---:|---:|
| `file_history` | 27 | 1162 | 724 | 564 | 114 | 38.2 | 22.9 |
| `restack` | 23 | 3551 | 3216 | 420 | 108 | 101.5 | 98.1 |
| `merge` | 21 | 2138 | 1832 | 367 | 144 | 50.6 | 39.5 |
| `fast_forward` | 8 | 911 | 756 | 322 | 181 | 42.1 | 27.9 |
| `reset` | 10 | 1337 | 1224 | 240 | 102 | 29.6 | 28.6 |
| `search` | 20 | 416 | 277 | 230 | 94 | 11.9 | 8.7 |
| `blame` | 20 | 471 | 334 | 225 | 84 | 20.5 | 10.1 |
| `absorb` | 11 | 1395 | 1273 | 214 | 107 | 52.6 | 31.0 |
| `compare` | 14 | 674 | 560 | 193 | 77 | 21.2 | 14.3 |
| `history_edit` | 8 | 943 | 811 | 161 | 75 | 23.7 | 20.0 |
| `branch_delete` | 9 | 797 | 752 | 163 | 118 | 24.7 | 21.2 |
| `selection` | 23 | 1737 | 1686 | 170 | 123 | 40.6 | 44.1 |
| `worktrees` | 23 | 2093 | 2064 | 197 | 165 | 47.6 | 49.0 |
| the 13 | 217 | 17,625 | 15,509 | 3,466 | 1,492 | 505.0 | 415.5 |
| `stack` | 16 | 1238 | 1169 | 274 | 212 | 36.6 | 36.0 |
| `remotes` | 15 | 1066 | 1048 | 160 | 142 | 25.7 | 24.7 |

`cargo xtask test-times` after the change: 740 tests in 284 s (four at once),
1,134.7 s of test time, 37,763 git calls, every test passed.

## Seeded worktree targets

The first build in a new worktree used to compile everything, third-party crates
included (godot-core alone: ~290 s of `cargo check` under load). xtask now seeds
an empty worktree target from the main checkout's (CONTRIBUTING, "Worktrees: a
seeded target"). Measured on the 20-core Windows machine (windows-gnu), with
the worktree's `rust/target` deleted before each run; cold means
`GITBELLO_SEED_TARGET=0`. Load is the mean CPU load sampled every 15 s while a
phase ran; other sessions' builds and tests ran meanwhile. Waits for test slots
and the test runs are left out: seeding doesn't change them.

- **Reuse:** a copy of the main checkout's `debug` target is reused from another
  path: every third-party unit was fresh (clippy 64 of 64, test build 46 of
  46). Only the four workspace crates rebuild.
- **The copy:** 4,527 files, 4.8 GB in 7 s (20 s once at 97% load). The main
  checkout's `debug` holds 19 GB: 9.6 GB incremental files, 3.9 GB of the
  workspace crates' own builds (old test binaries included) and 7.2 GB of
  third-party builds (several feature and profile variants).

First `cargo xtask check`, 2026-12-14 (both runs passed every test):

| Phase | Cold | Load | Seeded | Load |
|---|---:|---:|---:|---:|
| seed copy | | | 7 s | |
| clippy | 88 s | 64% | 33 s | 60% |
| test build | 150 s | 88% | 122 s | 87% |
| **builds** | **238 s** | | **162 s** | |

First `cargo xtask quick` (every test picked: the branch touches the smoke
runner), 2026-12-13; the seeded run had the heavier load, so the saving is if
anything larger:

| Phase | Cold | Load | Seeded | Load |
|---|---:|---:|---:|---:|
| seed copy | | | 7 s | |
| build library and cli | 157 s | 46% | 80 s | 71% |
| clippy | 67 s | 62% | 32 s | 71% |
| test build | 61 s | 87% | 65 s | 82% |
| **builds** | **285 s** | | **184 s** | |

What stays is the workspace crates: gitbello-core (opt-level 2) as a library,
as its unit tests and as the `core` test binary is most of the test build. A
first pair on 2026-12-13, with the two sides under very different load (a cold
`quick` at 1,500 s of builds against 454 s seeded), is not counted.

## Pruning area A

Step 5 and 6 of the lean test suite for area A (reading: history, diffs,
search). Core tests that build the same repository are merged into one test
that walks its cases, so the setup's git calls and the runtime's start are
paid once; `draft_diff` keeps its tests with fewer cases of the same kinds.
Smoke tests lose checks core already covers, or that another smoke test
repeats; `blame` joins `file_history`, `code_size` joins `diff_find` and
`history_rows` joins `history` (same fixture, one window); `diff_retry`
keeps the Changes wiring and its three-mode flow with shots moves to
`tests/visual/diff_retry_flow.gd`; the 200-file scroll timing in
`diff_stream` goes (`tests/perf/stream_bench.tscn` times it).

Before (`97d7248`, in a worktree of its own) and after ran back to back on
2026-12-14, under the same conditions: `cargo xtask test-times` for both, then
`cargo xtask smoke --tests` with the area's smoke files in one process for
both (the before run's 30 files, the after run's 27). The machine was shared:
test-times holds every test slot, but other sessions' builds could run
beside it. The earlier baseline's smoke times (`history_stream` and
`diff_stream` near 26 s) were taken under heavy load and are not compared.

Core, area A's 31 modules (each test alone in its own process, four at
once):

| Module | Tests | Time (s) | Git calls |
|---|---:|---:|---:|
| `file_history` | 27 → 5 | 20.8 → 9.2 | 720 → 390 |
| `draft_diff` | 9 → 9 | 16.9 → 6.8 | 50 → 50 |
| `compare` | 14 → 7 | 14.3 → 11.8 | 560 → 438 |
| `commit_stream` | 16 → 8 | 14.2 → 8.5 | 680 → 421 |
| `blame` | 20 → 5 | 10.5 → 6.6 | 334 → 220 |
| `commit_message` | 5 → 2 | 9.8 → 9.7 | 451 → 417 |
| `search` | 20 → 4 | 9.0 → 4.1 | 280 → 152 |
| `graph_search` | 11 → 6 | 8.9 → 7.2 | 303 → 281 |
| `range_diff` | 6 → 3 | 8.7 → 6.0 | 256 → 175 |
| `history` | 7 → 5 | 8.4 → 7.6 | 247 → 225 |
| `host_stream` | 7 → 4 | 7.7 → 4.8 | 316 → 206 |
| `graph_load` | 14 → 7 | 7.6 → 6.6 | 195 → 158 |
| `image_diffs` | 8 → 8 | 6.7 → 7.1 | 253 → 253 |
| `encoding` | 9 → 2 | 5.5 → 2.5 | 286 → 113 |
| `diff_retry` | 4 → 2 | 5.4 → 2.9 | 226 → 98 |
| `line_endings` | 7 → 3 | 4.4 → 3.2 | 221 → 137 |
| `diff_algorithm` | 4 → 4 | 4.2 → 4.7 | 198 → 198 |
| `markdown_diffs` | 7 → 7 | 3.9 → 3.9 | 161 → 161 |
| `file_tree` | 5 → 5 | 3.9 → 3.7 | 156 → 156 |
| `tree_stream` | 4 → 4 | 3.6 → 3.4 | 154 → 154 |
| `ignore_whitespace` | 6 → 6 | 3.1 → 3.2 | 102 → 102 |
| `line_states` | 4 → 4 | 2.6 → 2.6 | 125 → 125 |
| `minimap` | 3 → 3 | 2.5 → 2.6 | 115 → 116 |
| `commit_details` | 3 → 3 | 2.2 → 2.3 | 76 → 76 |
| `find_in_file` | 4 → 4 | 2.2 → 2.3 | 130 → 130 |
| `open_version` | 3 → 3 | 2.1 → 2.0 | 96 → 96 |
| `highlight` | 11 → 11 | 1.4 → 0.7 | 0 → 0 |
| `syntax_detection` | 2 → 2 | 1.3 → 1.3 | 72 → 72 |
| `diff_layout` | 1 → 1 | 0.6 → 0.6 | 34 → 34 |
| `palette` | 1 → 1 | 0.5 → 0.6 | 25 → 25 |
| `moved_code` | 1 → 1 | 0.5 → 0.5 | 30 → 30 |
| **Area A** | **243 → 139** | **193.5 → 138.8** | **6,852 → 5,209** |

The whole suite: 740 → 636 tests, 252.9 → 238.5 s of wall time, 999.5 →
953.1 s of test time, 37,626 → 35,981 git calls. One area A test runs past
5 s: `commit_message::the_template_hook_rejections_and_skipping_hooks`, 5.6 s
and 228 git calls, where the four tests it replaced took 6.1 s and 268 calls.
The before run's `graph_search::only_matches_shows_the_matches_linked_over_the_rest`
failed a race (a refresh can want another build right after the list
shows); the after run waits for the list and the build together.

Smoke, area A's files in one Godot process:

| Smoke test | Before (s) | After (s) |
|---|---:|---:|
| `blame_smoke.gd` | 4.0 | merged into `file_history_smoke.gd` |
| `code_size_smoke.gd` | 2.8 | merged into `diff_find_smoke.gd` |
| `commit_list_smoke.gd` | 0.5 | 0.7 |
| `compare_smoke.gd` | 9.5 | 7.3 |
| `compare_stream_smoke.gd` | 5.5 | 4.6 |
| `diff_find_smoke.gd` | 2.3 | 2.7 (with `code_size_smoke.gd`: 5.1 before) |
| `diff_modes_smoke.gd` | 3.4 | 2.9 |
| `diff_retry_smoke.gd` | 10.6 | 1.6 |
| `diff_stream_smoke.gd` | 9.8 | 3.4 |
| `diff_view_smoke.gd` | 3.5 | 2.8 |
| `encoding_smoke.gd` | 2.5 | 2.1 |
| `file_history_smoke.gd` | 5.2 | 6.4 (with `blame_smoke.gd`: 9.2 before) |
| `file_tree_lists_smoke.gd` | 4.1 | 3.5 |
| `history_smoke.gd` | 6.5 | 5.5 (with `history_rows_smoke.gd`: 8.1 before) |
| `history_filter_smoke.gd` | 3.0 | 2.4 |
| `history_rows_smoke.gd` | 1.6 | merged into `history_smoke.gd` |
| `history_scope_smoke.gd` | 3.7 | 4.7 |
| `history_stream_smoke.gd` | 3.6 | 3.2 |
| `ignore_whitespace_smoke.gd` | 1.7 | 1.9 |
| `image_diff_smoke.gd` | 2.7 | 2.9 |
| `line_endings_smoke.gd` | 2.0 | 2.2 |
| `loading_empty_smoke.gd` | 0.4 | 0.4 |
| `markdown_preview_smoke.gd` | 1.6 | 1.7 |
| `moved_lines_smoke.gd` | 1.8 | 1.8 |
| `palette_smoke.gd` | 2.2 | 2.0 |
| `search_smoke.gd` | 4.5 | 5.0 |
| `stream_find_smoke.gd` | 3.7 | 3.4 |
| `syntax_smoke.gd` | 2.3 | 2.2 |
| `tree_stream_smoke.gd` | 1.9 | 1.7 |
| `virtual_list_smoke.gd` | 0.1 | 0.2 |
| **Area A** | **106.9** | **79.2** |

`history_rows_smoke.gd`'s before time is from a run of its own (1.6 s): in
the one-process order it ran after `history_smoke.gd`, whose merge changes
`repo-5`, and failed on its wait (32.9 s). Run first inside
`history_smoke.gd` it reads `repo-5` before the merge.

## Pruning area B

Steps 5 and 6 of the lean-suite plan for area B (merges, branches, stacks,
the operation log): tests that build the same repository merged into one test
walking its cases, the restack timing test dropped (`gitbello-cli restack
<root> <branch> --dry-run --time` times the check), and the area's smoke tests
cut to wiring.

`cargo xtask test-times` on the base test files, then on the new ones,
back to back (the other modules' tests took 669 s and 674 s of test time in
the two runs, so the load was alike):

| Module | tests before | after | s before | after | git calls before | after |
|---|---:|---:|---:|---:|---:|---:|
| `restack` | 23 | 12 | 98.8 | 86.3 | 3230 | 2703 |
| `merge` | 21 | 18 | 45.3 | 42.8 | 1842 | 1754 |
| `absorb` | 11 | 7 | 39.0 | 32.2 | 1277 | 1169 |
| `stack` | 16 | 13 | 36.1 | 36.8 | 1175 | 1136 |
| `fast_forward` | 8 | 2 | 28.8 | 16.7 | 764 | 600 |
| `oplog` | 9 | 6 | 28.3 | 21.4 | 1212 | 999 |
| `reset` | 10 | 5 | 26.8 | 23.0 | 1180 | 1074 |
| `history_edit` | 8 | 4 | 22.9 | 18.7 | 837 | 746 |
| `stack_push` | 8 | 5 | 22.9 | 18.2 | 508 | 428 |
| `branch_delete` | 9 | 2 | 22.4 | 14.5 | 746 | 546 |
| `branches` | 8 | 6 | 16.2 | 13.7 | 672 | 630 |
| `apply_patch` | 10 | 4 | 12.8 | 9.7 | 515 | 379 |
| `merged_branch` | 7 | 2 | 11.9 | 7.0 | 437 | 307 |
| `content_merge` | 7 | 3 | 11.8 | 8.7 | 314 | 250 |
| `patch` | 6 | 4 | 6.5 | 5.2 | 147 | 140 |
| area B | 161 | 93 | 430.5 | 354.8 | 14,856 | 12,861 |

Area B's time in git went from 585.5 s to 481.3 s. The whole suite, before area A was pruned: 740
tests, 1,099.7 s of test time and 37,978 git calls before; 672 tests,
1,028.9 s and 35,975 calls after; every test passed in both runs. No area-B
test takes over 15 s: the longest, `restack::a_conflict_pauses_in_its_worktree_then_continue_skip_or_abort`,
takes 12.6 s (416 git calls); 17 merged tests take over 5 s, each replacing
two to five tests that built the same repository.

The four smoke tests that changed, in one process
(`cargo xtask smoke --tests restack_flow_smoke.gd,stack_push_merge_smoke.gd,stack_bar_smoke.gd,merge_smoke.gd`),
on the base files and the new ones, alternating, two rounds (s):

| Smoke test | before 1 | after 1 | before 2 | after 2 |
|---|---:|---:|---:|---:|
| `restack_flow_smoke` | 36.4 | 16.6 | 45.6 | 17.3 |
| `stack_push_merge_smoke` | 50.1 (failed) | 10.2 | 20.3 | 11.5 |
| `stack_bar_smoke` | 12.4 | 8.9 | 12.3 | 9.0 |
| `merge_smoke` | 22.7 | 16.7 | 20.7 | 16.7 |
| the four | 126.9 | 56.6 | 103.9 | 58.7 |

The base `stack_push_merge_smoke` failed in round 1 on a load-sensitive check
of the force push's confirmation ("Push 1 branch" against "Push 2 branches"),
which the cut version no longer walks. The other area-B smoke tests were
already wiring and are unchanged.

## Pruning area C

Steps 5 and 6 of the lean-suite plan for area C (the working copy: changes,
shelves, ignore): tests that build the same repository merged into one test
walking its cases, `line_staging`'s three random tests made one test of ten
seeded rounds, and the area's smoke tests cut where a core test already
covers the flow.

`cargo xtask test-times` on the base test files, then on the new ones,
back to back (the other modules' tests took 679 s and 717 s of test time in
the two runs). `selection` was timed again alone (`--only selection::`) after
two of its merges were split back: they cut neither time nor git calls.

| Module | tests before | after | s before | after | git calls before | after |
|---|---:|---:|---:|---:|---:|---:|
| `shelf_files` | 16 | 6 | 53.9 | 43.9 | 2096 | 1686 |
| `selection` | 23 | 16 | 39.6 | 38.8 | 1686 | 1534 |
| `line_staging` | 10 | 3 | 19.8 | 9.4 | 660 | 312 |
| `shelf_lines` | 10 | 3 | 17.1 | 18.2 | 733 | 650 |
| `shelves` | 9 | 5 | 14.2 | 13.6 | 637 | 548 |
| `shelf_ops` | 7 | 5 | 13.4 | 12.7 | 518 | 499 |
| `ignore` | 12 | 4 | 10.4 | 6.4 | 481 | 277 |
| `moves` | 8 | 4 | 10.4 | 11.3 | 516 | 469 |
| `watch` | 8 | 2 | 9.2 | 7.2 | 62 | 32 |
| `ignore_rules` | 11 | 5 | 9.2 | 7.3 | 466 | 314 |
| `drafts` | 7 | 2 | 6.1 | 4.7 | 291 | 167 |
| `hidden_edits` | 7 | 2 | 6.0 | 3.9 | 281 | 177 |
| `folded` | 9 | 5 | 5.9 | 4.2 | 261 | 183 |
| `changes` | 8 | 4 | 5.8 | 4.3 | 199 | 165 |
| `busy` | 4 | 2 | 4.5 | 3.0 | 129 | 72 |
| area C | 149 | 68 | 225.6 | 188.7 | 9,016 | 7,085 |

Area C's time in git went from 310.9 s to 261.2 s. The whole suite: 568
tests, 904.8 s of test time and 34,120 git calls before; 483 tests (with the
twelve-test `selection`), 904.5 s and 32,287 calls after, the other modules
38 s slower in that run; every test passed in both runs. No area-C test takes
over 15 s. The merged tests over 5 s, beside what each replaced:

| Merged test | s | git calls | replaced |
|---|---:|---:|---|
| `shelf_files::discarding_files_leaves_a_remainder_and_undo_puts_the_shelf_back` | 11.1 | 565 | 7 tests, 19.9 s, 801 calls |
| `shelf_files::restore_each_kind_of_file` and `discard_each_kind_of_file_and_undo` | 9.9 + 7.5 | 285 + 277 | 4 tests, 17.4 s, 669 calls |
| `shelf_lines::untracked_files_and_lines_share_a_shelf_and_clashes_touch_nothing` | 7.6 | 253 | 2 tests, 6.6 s, 260 calls |
| `shelf_lines::shelving_lines_of_one_file` | 7.3 | 279 | 6 tests, 7.1 s, 330 calls |

The kinds test first ran 16.4 s as one test; it was split in two sharing its
setup. `shelf_files::restore_one_preserves_staging_unrelated_local_edits_and_the_remainder`
(6.0 s) and `selection::amend_session_rejects_stale_head_and_preserves_failed_hook_state`
(5.8 s) are unchanged.

The six smoke tests that changed, in one process
(`cargo xtask smoke --tests shelves_smoke.gd,changes_smoke.gd,shelf_actions_smoke.gd,commit_box_smoke.gd,lines_smoke.gd,shelve_lines_smoke.gd`),
on the base files and the new ones, alternating, two rounds (s):

| Smoke test | before 1 | after 1 | before 2 | after 2 |
|---|---:|---:|---:|---:|
| `shelves_smoke` | 13.8 | 9.5 | 13.1 | 8.5 |
| `changes_smoke` | 10.8 | 8.9 | 11.0 | 7.6 |
| `shelf_actions_smoke` | 9.5 | 8.1 | 8.9 | 7.5 |
| `commit_box_smoke` | 6.5 | 5.3 | 6.2 | 5.8 |
| `shelve_lines_smoke` | 2.7 | 2.4 | 2.7 | 2.6 |
| `lines_smoke` | 2.1 | 2.2 | 2.0 | 2.2 |
| the six | 45.4 | 36.4 | 43.9 | 34.2 |

No area-C smoke files merged: no two use the same repository. The other
eleven were already wiring and GDScript state and are unchanged.

## Pruning area D

Steps 5 and 6 of the lean-suite plan for area D (repositories, sync, the
shell): tests that build the same repository merged into one test walking its
cases, and the area's smoke tests cut to wiring (three view smoke files and
the two open-with files merged into one each). `git_runner`, `jobs`,
`open_with` and `open_with_runtime` are unchanged. The profile save tests
stay apart: merged, every save rewrote each saved profile's file, and the
walk cost more git calls (280 against 244) than the four tests.

`cargo xtask test-times` on the base test files, then on the new ones,
back to back (the other modules' tests took 783 s and 762 s of test time in
the two runs, so the load was alike):

| Module | tests before | after | s before | after | git calls before | after |
|---|---:|---:|---:|---:|---:|---:|
| `worktrees` | 23 | 8 | 52.9 | 40.8 | 2080 | 1706 |
| `sync` | 12 | 5 | 35.6 | 31.5 | 1174 | 1035 |
| `remotes` | 15 | 8 | 29.0 | 21.9 | 1082 | 873 |
| `profiles` | 11 | 10 | 19.8 | 19.1 | 823 | 817 |
| `avatars` | 22 | 19 | 13.9 | 12.5 | 217 | 145 |
| `worktree_move` | 10 | 3 | 13.4 | 9.7 | 605 | 436 |
| `tags` | 5 | 2 | 13.4 | 4.6 | 348 | 143 |
| `library` | 9 | 6 | 7.6 | 6.7 | 114 | 114 |
| `activity` | 7 | 5 | 7.5 | 6.4 | 180 | 163 |
| `backend` | 10 | 6 | 6.1 | 4.1 | 95 | 77 |
| `runtime` | 7 | 1 | 5.8 | 3.4 | 151 | 59 |
| `git_runner` | 13 | 13 | 3.8 | 3.9 | 50 | 50 |
| `add_repository` | 6 | 2 | 3.7 | 2.4 | 57 | 41 |
| `identity` | 4 | 2 | 2.6 | 2.3 | 110 | 99 |
| `jobs` | 18 | 18 | 1.9 | 1.9 | 0 | 0 |
| `trust` | 3 | 1 | 0.8 | 0.8 | 33 | 37 |
| `open_with` | 4 | 4 | 0.3 | 0.4 | 0 | 0 |
| `open_with_runtime` | 6 | 6 | 0.3 | 0.5 | 5 | 5 |
| area D | 185 | 119 | 218.7 | 172.7 | 7,124 | 5,800 |

Area D's time in git went from 298.1 s to 225.6 s. The whole suite: 568
tests, 1,002.0 s of test time and 34,281 git calls before; 502 tests,
934.4 s and 33,052 calls after; every test passed in both runs. No area-D
test takes over 15 s. The merged tests over 5 s, beside the tests they
replaced (s, git calls):

| Merged test | s | git calls | replaced | s | git calls |
|---|---:|---:|---:|---:|---:|
| `sync::fetches_pulls_and_pushes_the_default_branch` | 12.4 | 401 | 5 tests | 15.2 | 495 |
| `sync::a_rewrite_is_an_own_commit_replaced_on_a_pushed_branch` | 10.3 | 338 | 3 tests | 11.1 | 349 |
| `worktrees::creates_from_the_remote_fetched_or_last_fetched` | 8.9 | 405 | 4 tests | 10.2 | 429 |
| `worktrees::creates_from_local_starts_rolls_back_and_undoes` | 8.8 | 436 | 5 tests | 9.5 | 459 |
| `worktrees::adds_locks_removes_and_prunes_worktrees` | 8.3 | 255 | 3 tests | 8.9 | 282 |
| `worktree_move::moves_a_worktree_undoes_and_refuses` | 7.6 | 342 | 7 tests | 10.6 | 487 |
| `worktrees::finished_worktrees_follow_the_refs_and_cleanup_removes_them` | 5.7 | 188 | 2 tests | 8.9 | 285 |

`worktrees::adds_locks_removes_and_prunes_worktrees` and
`worktree_move::moves_a_worktree_undoes_and_refuses` walk a Windows-only
case (a program running from the worktree) that asks every process which
modules it loaded; under load that one call took 22–35 s.
`sync::auto_fetch_runs_once_per_repository_across_its_worktrees` waits up
to 60 s (was 20 s) for its four fetches, one per repository: the next
auto-fetch is due an interval after the last one ends, so under load four
take longer than 20 s. It took 3.3 s here (3.7 s before).

The smoke tests that changed, in one process
(`cargo xtask smoke --tests shell_smoke.gd,worktrees_smoke.gd,sync_smoke.gd,home_smoke.gd,delete_worktree_smoke.gd,` then the base's
`view_memory_smoke.gd,view_restore_smoke.gd,view_switch_smoke.gd,open_file_smoke.gd,open_with_apps_smoke.gd`
or the new `views_smoke.gd,open_file_smoke.gd`), on the base files and the
new ones, alternating, two rounds (s):

| Smoke test | before 1 | after 1 | before 2 | after 2 |
|---|---:|---:|---:|---:|
| `shell_smoke` | 19.1 | 14.7 | 20.5 | 11.8 |
| `worktrees_smoke` | 14.4 | 13.2 | 13.6 | 11.8 |
| `sync_smoke` | 7.8 | 7.7 | 8.1 | 7.3 |
| `home_smoke` | 5.8 | 5.9 | 5.5 | 5.0 |
| `delete_worktree_smoke` | 4.9 | 3.8 | 4.5 | 3.8 |
| `views_smoke` (was `view_memory`, `view_restore`, `view_switch`) | 7.8 | 36.0 (failed) | 7.0 | 5.1 |
| `open_file_smoke` (with `open_with_apps`) | 4.5 | 2.6 | 4.1 | 2.1 |
| the seven | 64.5 | 83.9 | 63.3 | 47.0 |

`views_smoke` failed once in round 1: after the restart, File history did not
select the saved version within the wait. The check is unchanged from
`view_restore_smoke`. It passed in seven more runs, three alone and four
in this order, and now prints what File history restored when it fails.

## Smoke shards: calibration

`cargo xtask smoke` at 4, 6, 8 and 10 shards, taken 2026-12-15 and 17 at
`bd4c8e3` and `bdff141` (branch `cc/b8-calibrate-shards-744aff`) on the machine
above (i7-12700: 8 performance and 4 efficiency cores, 20 threads, 32 GB). The
old default, `min(4, cores / 2)`, is 4 here, so the 4-shard runs are the old
default's. Each run had the machine to itself (an exclusive loadgate slot) after
a warm build and a warm-up run, with 3.6-12.1% CPU load before it (5 samples over
5 s). Counts were run interleaved (10, 8, 6, 4, 4, 6, 8, 10, …) so that drift
over the day hits every count alike.

Every run leaves out `changes_stream_conflicts_smoke` (backlog #431: it fails
whenever another test runs before it in its process), so they ran
`cargo xtask smoke --tests <the other 104> --shards <n>`, which splits the list
as a full run does. The split comes from `target/smoke-times.tsv`, the times of
the run before. "Total" is the whole command (build check, import, fixtures,
shards, cleanup); "Godot" is the shards' phase smoke prints. The table compares
the **median total of the runs where every test passed**.

| Shards | Clean runs, total (Godot) | Median total | Median Godot | Commit charge added | Other runs |
|---:|---|---:|---:|---:|---|
| 4 | 135.8 (117.0), 137.7 (123.1) | 136.8 s | 120.1 s | 2.6-3.9 GB | 167.7 (152.7, `views_smoke` failed); 134.5 (119.9, `stack_bar_smoke` failed); 314.0 (shard timed out) |
| 6 | 112.9 (96.5), 102.9 (83.6), 113.5 (96.5) | 112.9 s | 96.5 s | 3.2-4.3 GB | 153.6 (136.7, `home_smoke` and `compare_stream_smoke` failed) |
| 8 | 96.7 (78.0), 90.3 (74.1), 93.4 (75.9) | 93.4 s | 75.9 s | 4.3-4.5 GB | 218.9 (200.3, `apply_patch_smoke` and `worktree_move_smoke` failed, 12% CPU before); 191.2 (172.1, `changes_stream_typing_smoke` failed) |
| 10 | 91.7 (70.5), 97.6 (77.9) | 94.7 s | 74.2 s | 5.5-5.7 GB | 95.9 (75.8, `worktrees_smoke` failed); 98.7 (80.5, `palette_smoke` failed, split skewed by the run before); three at 320-321 s (a shard timed out) |

8 shards are 31% faster than 4 and 17% faster than 6. 10 are no faster than
8 in total (94.7 s against 93.4 s): their Godot phase is 1.7 s shorter, and
removing two more fixture copies at the end takes that back. So
`MAX_DEFAULT_SHARDS` is 8 (the fewest shards within 5% of the fastest median
total) and the default is `min(8, cores / 2)`. The formula stays: past 8
shards on 20 threads the shards only slow each other, and on smaller machines
`cores / 2` is what binds (CI's 4-thread runners get 2 shards, as before).

At 8 shards the free RAM never went below 12.8 GB of 32, and the commit charge
rose by 4.3-4.5 GB (each shard is a Godot process with its own fixture copy).

Balance is not what limits the time. In the clean 8-shard runs the shards end
within 4-12 s of each other (64.7-78.0 s), the compile process takes 28-30 s
beside them, and the longest test, `restack_flow_smoke`, takes 17-22 s. The
rest of the total, about 17 s, is the build check, the import (9-12 s) and
the cleanup.

Failures, all outside the code these runs changed:

- `changes_stream_typing_smoke` failed 5 times in 22 runs (the warm-up
  included): `view` on Nil at line 99 after a 52 s wait. Four of those times
  it was the first test in its process (it passed the other 2 times it was
  first), and four times the tests after it in its shard failed too until the
  shard ran into the 300 s limit. More shards put more tests first in a process.
- `compare_stream_smoke` failed twice (once in the warm-up). Each of
  `views_smoke`, `stack_bar_smoke`, `home_smoke`, `apply_patch_smoke`,
  `worktree_move_smoke`, `worktrees_smoke` and `palette_smoke` (`\` against
  `/` in a remembered file path) failed once and passed in every other run.
- A failed run wrote its failing tests' inflated times into the record (151 s for
  `encoding_smoke`, normally 3.6 s), and the next run's split gave such tests
  shards of their own (one 10-shard run had two shards of one test each). Since
  `bdff141`, smoke records only passing tests' times.

## Test temp folder and the virus scanner

2026-12-23, same machine, Defender's real-time protection on: the tests' repositories in
the system temp folder against a folder Defender excludes, runs interleaved, alone on the
machine. 57 core tests (`merge`, `restack`, `shelf_files`, `worktrees`, `reset`, `sync`;
3 runs each) took 34.3 s against 34.2 s (medians); 8 long smoke tests in 8 shards (2 runs
each) 29.8 s against 29.6 s in Godot. Only copying the smoke fixtures got faster, 5.5 s
against 2.8 s, so the tests stay in the system temp folder.

## Startup

Measured 2026-12-17 with `cargo xtask bench-startup --export` (docs/STARTUP.md):
an exported build (release library, Godot 4.7.1), median of 5 launches after a
warm-up, ms since the engine started. Three saved tabs of tiny fixture
repositories, the second shown on Changes; before is the build without the
loading shell, pending tabs or lazy dialogs (`--project`), run the same hour.

| Mark | Before | After |
|---|---|---|
| Autoloads ready | 781 | 811 |
| First frame (wall clock) | 3203: the window | 953: the loading shell |
| `main.tscn` loaded (scripts compiled) | 2298 | 2123 |
| Window drawn | 3186 | 2159 |
| Shown tab's status drawn | 3222 | 2375 |
| Every tab open | 3186 (all before the first frame) | 2925 (after, one by one) |

With no saved tabs the first frame went from 2707 to 951 ms and the window from
2689 to 2155 ms. `--chains` on the editor binary: `main.tscn` loaded 134 scripts
in 3210 ms before Main's windows and Activity loaded on first use, 113 in 2460 ms
after (an exported build compiles about 0.4x as long; measured, the lazy windows
saved about 0.15 s of it). Most of what is left is the repository tab's views,
one cycle of about 100 scripts (about 2.1 s on the editor binary, 0.85 s
exported): the target of under 2 s to a usable tab needs those untangled.

### Closing

Measured 2026-12-24 on exported builds (release library, Godot 4.7.1, Windows),
median ms from the close request to the window gone and to the process gone.
Before, the window went with the process (ARCHITECTURE §3.4, Quitting, has what
changed). The first row is `cargo xtask bench-startup --export` (4 runs, fixture
tabs); the others open throwaway clones (gitbello with 6 worktrees as tabs and
another repository; 2 or 3 runs) through the same marks.

| Closed | Before | Window gone | Process gone |
|---|---|---|---|
| 3 small tabs, as soon as they are open | 334 | 8 | 346 |
| 8 tabs, as soon as they are open | 277 | 16 | 296 |
| 8 tabs, while auto-fetch runs | 294 | 18 | 286 |
| While an SSH host does not answer | 9443 | 26 to 67 | 893 |

Of the 0.3 s left, about 0.2 s is Godot freeing the scene and the engine.

## Repositories on SSH hosts

`gitbello-cli ssh-bench <repo>... --file README.md --search GitRunner --runs 10`,
debug build, Windows (20 cores), on a clone of gitbello (409 commits, 1,915 files,
README.md edited and a file added), each step after one warm-up, medians (max).
The host is `tools/ssh_test_host.sh` (alpine, git 2.47) in Docker on the same
machine, raw (a round trip about 25 ms through Windows' OpenSSH) and with 40 ms
added by `latency 40` (round trip 44 ms). The local columns compare the build
before every file access went through `gitbello_core::files` (dd4d2ccb) with the
one after, run twice each in the same exclusive slot ([SSH.md](SSH.md)).

```text
step                      local before   local after   Docker raw   Docker +40 ms
first status (connect)    237–339 ms     227–236 ms    590 ms       842 ms
status refresh            235 (240)      238 (249)     136 (141)    259 (268)
                          236 (254)      237 (267)
history first rows        68 (77)        64 (69)       13 (124)     94 (718)
                          65 (83)        63 (70)
diff README.md            34 (40)        30 (33)       5 (5)        45 (62)
                          29 (33)        30 (42)
search, 33 files 84 hits  136 (171)      132 (137)     70 (73)      196 (232)
                          138 (148)      138 (151)
```

A status refresh is `git status` and move pairing; locally on Windows most of it
is git's process start and the untracked scan, which Linux git in the container
does faster. On the host each step costs about one round trip per git call or
file batch: with 40 ms added, a refresh takes 3 round trips more than raw, a diff
1, Search about 3 (its files read in chunks of 256 with one round trip each).
History's slowest first page (718 ms) is the first run after the delay changed.

Replace all (`gitbello-cli search … --replace`, debug build) over 250 files of
40 matching lines (10,000 matches, the cap) on the same container, two runs each:

```text
local     Docker raw        Docker +40 ms
60–74 ms  1,126 / 1,137 ms  1,544 / 1,520 ms
```

It reads and writes 64 files a request, so 40 ms more per round trip adds about
0.4 s (10 round trips), where a read and a write per file would add 20 s. Most of
the raw time is the host's `sh`, which starts a few tools for each file.

The core tests over the stand-in host (`*.standin`: Git Bash's sh on the same
machine) pay 130–200 ms a git call against about 40 ms locally (`GITBELLO_GIT_TALLY`),
since each call goes through Git Bash spawning its framing tools and sh before git.
The walks whose operations make many calls run over 5 s for that reason alone:
restoring one file of a shelf makes 50 calls (about 35 for the rewrite), commit
and amend 66.

A scan is one round trip however many folders it walks:
`gitbello-cli home-bench ssh://gbdocker/home/git/big --ssh-config <file>`, three
runs each, on 2,121 folders holding 40 repositories (depth 3), the time to
connect included.

| Host's replies | Scan |
|---|---|
| raw | 169–174 ms |
| 50 ms later | 820–825 ms |

### Quiet polls

`gitbello-cli ssh-bench <repo> --standin --runs 5`, debug build, Windows, on the CLI's
`repo-1` fixture (one file edited, one new, the edited one's diff open) through the
stand-in host, before (5e129458) and after polls stopped reading what had not changed.
Medians (max). The stand-in starts Windows processes, so its times are far above a real
host's; the git commands are the same there.

```text
step                                  before               after
tab refresh, everything read          1338 ms (1546), 12 git   976 ms (1046), 8 git
poll that finds nothing new           1358 ms (1515), 12 git   975 ms (1003), 6 git
polls a minute, on screen, focused    12                   30
git commands a minute, at most        144                  180
```

The changed files' times cost one more request, without git; the fewer git calls also come
from keeping the host repository's paths for 30 s.

On a real Linux host (Alpine in Docker, git 2.47.3, busybox's `stat`; docs/SSH.md): a clone of
this repository (2,069 files, one edited, one new), `--runs 10`, debug build, as it is (3 ms
round trips) and with `tools/ssh_test_host.sh latency 40`. The stand-in runs the same number
of git commands on the same clone.

```text
step                                  3 ms round trips      40 ms more
status refresh                        159 ms (184)          323 ms (398)
diff                                    6 ms (7)             48 ms (51)
tab refresh, everything read          182 ms (196), 8 git   556 ms (635), 8 git
poll that finds nothing new           166 ms (277), 5 git   366 ms (378), 5 git
```

macOS (BSD `stat`) is not measured.

## Files view

`gitbello-cli files <repo> --time` (release build, exclusive), Windows, git
2.53.0, 2026-12-23, on the repository of `godot/tests/perf/files_bench_prep.sh`:
20,001 tracked files in 220 folders, 50,000 ignored ones in `node_modules`, and
two ignored files and an ignored folder in each of 200 folders (20,401 files
listed with the ignored ones). Medians of 3 runs (max):

| | Working copy | A commit (`--rev HEAD`) |
|---|---|---|
| Files shown | 101 (116) ms | 59 (59) ms |
| Ignored files added beside them | 150 (201) ms | none |
| Open every folder (2,220 rows) | 2.2 (2.6) ms | 3.1 (3.3) ms |
| Filter (2,000 files match) | 2.1 (2.8) ms | 2.4 (3.5) ms |
| Open `node_modules` (500 folders) | 51 (62) ms | |

A status refresh while the view shows: the status itself 37 (38) ms, the files
48 (53) ms after it and the ignored ones 207 (292) ms after it, most of that the
rest the view takes between two ignored lists; with `node_modules` open 57 (59)
and 185 (205) ms. With Show ignored files off the files take 54 ms (one run).
Opening a small file takes 11 ms (one run). git alone: `status` 46 ms,
`ls-files` 47 ms, the ignored list 66 ms (one run each).

On screen, `res://tests/perf/files_view_bench.tscn` on the same repository: windowed
off screen at 1280x800, a release library, alone on the machine, 2026-12-24, three
runs. A game was open, so the runs were kept on the fast cores. The screen refreshes
at 170 Hz, so 5.9 ms is one refresh and the shortest a frame can be.

| | Median | Worst |
|---|---|---|
| Open the view, to the rows / to the ignored files | 65 / 100 ms | 71 / 124 ms |
| Scroll 20,822 rows, a row a frame | 5.9 ms a frame | 7.2 ms |
| Scroll them a page a frame | 5.9 ms a frame | 7.1 ms |
| Hold Down, a file shown per row, 240 rows | 5.9 ms a frame | 6.2 ms |
| Last file's text after Down is let go | 2.0 ms | 2.4 ms |
| Filter, each change of its text | 6.1 ms | 9.4 ms |
| Open a file in a new tab | 17.7 ms | 25.1 ms |
| Go to another open tab | 5.9 ms | 11.6 ms |

Opening all 220 folders one after another takes 458 ms, 2 ms each. An ordinary diff
in Changes loads in 70.6 ms before the view was added and after it (three runs of 20
each, worst 82.3 and 82.4 ms), and Godot's static memory with that diff open goes from
164.1 to 168.8 MB.

The ways into the view, the same script and repository, 2026-12-24, three runs of 10
each (medians of the runs' medians, worst of all):

| | Median | Worst |
|---|---|---|
| Enter on a match in Search, to its file on screen | 17.6 ms | 23.5 ms |
| The same with Files closed (three runs of one) | 47.1 ms | 51.7 ms |
| Open the worktree on History, without / with ten saved file tabs | 275 / 264 ms | 305 / 328 ms |
| Open it on Files, without / with ten saved file tabs | 311 / 311 ms | 346 / 352 ms |

Ten restored tabs add nothing that shows beside the runs' own spread: only the current
one's file is read.

### Typing in Files

`gitbello-cli draft-bench --work <empty dir>`, release build, alone on the machine, the medians of two runs (15 keys each; one key's call in core, the 3.8 MB file has 140 changed lines):

| A key typed in | Files alone | Changes alone | Changes, Files open too | Files, Changes open too | Changes, Search open too | Search, Changes open too |
|---|---|---|---|---|---|---|
| median | 3.3-3.7 ms | 37-38 ms | 36 ms | 34-35 ms | 52-57 ms | 58-59 ms |

The marks of what changed since the last commit (the 140 lines are 140 changes, compared again around the typed line on every key) add about 0.4 ms to a key in Files alone: 4.7 ms with them, 4.2 ms in the build before them (2026-12-26, the middle of three runs' medians each, the two builds in turn; 6.9 ms the longest key of either). Holding Down through the tree above, whose files have no changes, stays at 5.9 ms a frame, 6.2 ms at most (two runs each).

Files draws the draft's text alone; what a key costs beside Changes is the diff. The process holds 34 MB, 77 MB with 20 files of 1 MiB unsaved and 74-78 MB with a tab in Files for each: an unsaved file's text is not kept again for its tab.

## The shown worktree's jobs first

The scheduler starts the reads of the worktree on screen before the other
worktrees' ([ARCHITECTURE.md](ARCHITECTURE.md) §3.4), and the history load is no
longer a Background job. A scratch program over the runtime, on a clone of this
repository with 8 linked worktrees (9 open), debug builds of `7fe99cb6` and of the
change, two runs each in turn. The machine was busy with other builds, so compare
the columns, not the times with other sections. Refs still ran at Normal priority in
the After runs; they now start beside the history load, for its rows' chips.

| Step | Before | After |
|---|---|---|
| open a worktree with History showing → first rows (median of 18) | 2,132 ms (max 6,339) | 355 ms (max 821) |
| commit in the shown worktree → history shows it (median of 6) | 9,470 ms (max 21,445) | 1,020 ms (max 3,137) |
| four 5 s worktree setups running from another worktree, select a file → diff | 4,976 and 5,089 ms | 511 and 99 ms |
| commit → every open worktree quiet | 13.5-26.5 s | 14.1-32.7 s |
| git processes per commit | 336-338 | 317-349 |

The total work was the same: each open worktree still read every worktree's badge
and the merged branches on its own, until they shared them (next section).

## Worktree badges read once per repository

Open worktrees share the worktree list, every badge and the search for merged branches
([ARCHITECTURE.md](ARCHITECTURE.md) §3.6). `gitbello-cli worktree-bench <this repository>
--work <dir> --worktrees 8 --rounds 2` (release builds of `e41c812e` with the bench and of
the change, Windows, 2026-12-25, nothing else gated running; the two rounds' values).

All 9 worktrees open:

| Step | Git processes before | After | Until quiet before | After |
|---|---|---|---|---|
| open them all | 832 | 258 | 23.9 s | 7.3 s |
| commit in the shown worktree | 601, 589 | 121, 121 | 17.4, 16.4 s | 2.4, 2.2 s |
| stage a file in another one | 570, 570 | 2, 2 | 18.7, 18.1 s | 0.5, 0.4 s |
| edit a file in another one | 3, 3 | 3, 3 | 0.4, 0.4 s | 0.4, 0.4 s |
| the window regains focus | 23, 23 | 5, 5 | 1.1, 1.0 s | 0.1, 0.1 s |

One open, the other 8 watched for their badge:

| Step | Git processes before | After | Until quiet before | After |
|---|---|---|---|---|
| open it | 124 | 102 | 4.7 s | 5.3 s |
| commit in it | 72, 69 | 17, 17 | 5.0, 4.7 s | 1.1, 1.0 s |
| stage a file in another one | 71, 71 | 0, 0 | 4.8, 4.8 s | 0, 0 s |
| edit a file in another one | 0, 0 (never seen) | 0, 0 | 0, 0 s | 0, 0 s |
| the window regains focus | 23, 23 | 7, 21 | 0.9, 0.9 s | 0.1, 0.6 s |

The zeros after are the 30 s between two reads of a worktree that is not open: the bench
writes the file it stages just before that step, and that write's read (not in the table)
starts the wait. Focus reads the ones last read more than 30 s ago, all 8 in the second
round.

## Finding definitions

`gitbello-cli definitions <root> <name> --time` (release build, Windows, git 2.53.0, warm disk
cache), the whole lookup, process start left out. A lookup is one `git grep -l -w`, then the
files it names read and scanned; at a commit the files come through `git cat-file --batch`.

| Repository | Name | Definitions | Working copy | At `HEAD` |
|---|---|---|---|---|
| this one (1,984 files) | `run_action` | 1 | 155 ms | 389 ms |
| | `Runtime` | 2 | 154 ms | 363 ms |
| | `update` | 2 | 106 ms | 210 ms |
| | `open_at` | 4 | 328 ms | 882 ms |
| | `new` | 98 | 365 ms | 1,000 ms |
| | none | 0 | 92 ms | 132 ms |
| a game (3,292 files) | `_process` | 44 | 178 ms | 356 ms |
| | `_ready` | 100+ | 193 ms | 439 ms |

The first lookup after a boot waits for the disk: `_ready` took 10 s in the working copy and
3 s at `HEAD` there. Scanning is a small part: a 28 KB GDScript file takes 1.2 ms.

## What `quick` picks, and the slowest smoke tests (2026-12-24)

`cargo xtask quick --dry-run --base <commit>~1` on the last 45 commits of `main` up to
`4a280adf`, with the picking rules before and after they stopped counting names in comments
and strings and narrowed what wide scripts and items pick (CONTRIBUTING, "Which check when").
40 of them pick tests; the test time is the picked smoke tests' recorded times, summed over
the shards.

| | Before | After |
|---|---|---|
| Commits picking 95 smoke tests or more | 25 | 2 |
| Smoke tests picked, median | 106.5 | 11 |
| Their test time, median / mean | 521 / 375 s | 62 / 132 s |
| Commits picking 75 core modules or more | 17 | 3 |
| Core modules picked, median / mean | 3 / 41 | 3 / 16 |

The smoke tests that ran whole git flows core already tests, cut to the wiring: one full run
of 127 tests in 8 shards each, on a machine shared with other sessions:

| Test | Before | After |
|---|---|---|
| `restack_flow_smoke` | 26.2 s | 15.3 s |
| `stack_push_merge_smoke` | 15.4 s | 12.2 s |
| `merge_smoke` | 14.6 s | 11.1 s |
| `stack_bar_smoke` | 13.6 s | 7.3 s |
| `sync_smoke` | 12.8 s | 8.8 s |
| `branches_smoke` | 13.9 s | 11.0 s |
| All 127 | 559 s | 520 s |

The merge, cherry-pick and shelf flakes ("unable to unlink old '…': Invalid argument", Windows)
came from the smoke tests reading files through Godot's `FileAccess`. Its open files can't be
replaced, and every process started meanwhile inherits them: a git started on a job thread at
that moment held the file until it ended, longer than git's own retry (some 0.1 s). A test that
read a file while a refresh started git processes, then deleted it: 8 of 40 deletes refused
with `FileAccess`, none of 40 with `TestFiles`, which reads through the core. git's own reads
are harmless (2.53): 1,583 `git reset --hard` beside `git diff`, `git status` and `git stash
create` had none refused for it. They do refuse a write that truncates the file in place, which
is why the core's writes try again for two seconds.
