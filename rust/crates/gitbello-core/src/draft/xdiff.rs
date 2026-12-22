//! git's line diff, ported from its xdiff library so a draft diffs exactly
//! as `git diff` prints it: the Myers diff with xdiff's record cleanup and
//! cost heuristics, the change compaction with the indent heuristic, and the
//! unified output with the default function names in hunk headers.
//!
//! Records are lines with their endings: `a\n`, `a\r\n` and a last `a`
//! without a newline are three different lines, as in git.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// The line diff git runs (`--diff-algorithm`); patience is not ported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Algorithm {
    /// `myers` (git's default): Myers with xdiff's cost heuristics.
    #[default]
    Myers,
    /// `minimal`: Myers without the cost heuristics.
    Minimal,
    /// `histogram`: see [`super::xhistogram`].
    Histogram,
}

/// How to diff, as the `git diff` flags the app runs (`--unified=3`, the
/// algorithm and `diff.indentHeuristic`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Lines of context around each change.
    pub context: usize,
    pub algorithm: Algorithm,
    /// `diff.indentHeuristic` (on by default).
    pub indent_heuristic: bool,
    /// Histogram only: re-diff a group of changes that compaction moved or
    /// merged, as git 2.54 and later do (on by default; off for older git).
    pub rediff_shifted: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            context: 3,
            algorithm: Algorithm::Myers,
            indent_heuristic: true,
            rediff_shifted: true,
        }
    }
}

/// One change: `old_count` lines of the old file from `old` replaced by
/// `new_count` lines of the new file from `new` (0-based).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub old: usize,
    pub new: usize,
    pub old_count: usize,
    pub new_count: usize,
}

const MAX_EQLIMIT: usize = 1024;
const SIMSCAN_WINDOW: isize = 100;
const KPDIS_RUN: isize = 4;
const MAX_COST_MIN: isize = 256;
const HEUR_MIN_COST: isize = 256;
const SNAKE_CNT: isize = 20;
const K_HEUR: isize = 4;
const LINE_MAX: isize = isize::MAX;
/// Bytes of a function line shown in a hunk header.
const FUNC_LINE_MAX: usize = 80;

/// A quick hash for the record classes (FxHash's mix, eight bytes a step):
/// every line of both files is hashed on each re-diff.
#[derive(Default)]
pub(super) struct Fx(u64);

impl Fx {
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.add(u64::from_le_bytes(*word));
        }
        if !rest.is_empty() {
            let mut word = [0u8; 8];
            word[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(word) ^ (rest.len() as u64) << 56);
        }
    }
}

/// One side of the diff.
struct Side<'a> {
    recs: &'a [&'a [u8]],
    /// Each middle record's class (see [`prepare`]): equal records share one.
    ha: Vec<usize>,
    /// Changed records, offset by one so `-1` and `nrec` read false.
    rchg: Vec<bool>,
    /// The records the Myers pass compares (after the cleanup), by index.
    rindex: Vec<usize>,
    rha: Vec<usize>,
    dstart: isize,
    dend: isize,
}

impl<'a> Side<'a> {
    /// A side with no record changed, spanning the whole file.
    fn new(recs: &'a [&'a [u8]]) -> Self {
        Self {
            rchg: vec![false; recs.len() + 2],
            ha: Vec::new(),
            recs,
            rindex: Vec::new(),
            rha: Vec::new(),
            dstart: 0,
            dend: recs.len() as isize - 1,
        }
    }

    fn nrec(&self) -> isize {
        self.recs.len() as isize
    }

    fn chg(&self, i: isize) -> bool {
        self.rchg[(i + 1) as usize]
    }

    fn set_chg(&mut self, i: isize, value: bool) {
        self.rchg[(i + 1) as usize] = value;
    }

    /// The class of middle record `i` (see [`prepare`]).
    fn ha_at(&self, i: isize) -> usize {
        self.ha[i as usize]
    }

    /// Whether records `i` and `j` are equal.
    fn same(&self, i: isize, j: isize) -> bool {
        self.recs[i as usize] == self.recs[j as usize]
    }
}

/// The changes between `old` and `new`, in order.
pub fn changes(old: &[&[u8]], new: &[&[u8]], options: &Options) -> Vec<Change> {
    let (mut a, mut b) = if options.algorithm == Algorithm::Histogram {
        let (mut a, mut b) = (Side::new(old), Side::new(new));
        let (n1, n2) = (old.len(), new.len());
        super::xhistogram::diff(
            old,
            new,
            &mut a.rchg[1..=n1],
            &mut b.rchg[1..=n2],
            &fall_back,
        );
        (a, b)
    } else {
        let (mut a, mut b) = prepare(old, new, options);
        do_diff(&mut a, &mut b, options);
        (a, b)
    };
    change_compact(&mut a, &mut b, options);
    change_compact(&mut b, &mut a, options);
    build_script(&a, &b)
}

/// The hunks of `old` against `new` as `git diff` prints them, from the
/// first `@@` line on (no file header); empty when the two are equal.
pub fn unified(old: &[&[u8]], new: &[&[u8]], options: &Options) -> Vec<u8> {
    let changes = changes(old, new, options);
    emit(old, new, &changes, options)
}

/// The hunks of `old` against `new` as `git diff` prints them, for
/// `changes` found elsewhere (in order, apart by at least one equal record):
/// git's grouping, context and function lines.
pub fn unified_changes(
    old: &[&[u8]],
    new: &[&[u8]],
    changes: &[Change],
    options: &Options,
) -> Vec<u8> {
    emit(old, new, changes, options)
}

/// git's `xdl_fall_back_diff` for histogram: a Myers diff of one part of
/// the files, as if the part were the whole files, marking its changed
/// records in `changed1` and `changed2`.
fn fall_back(old: &[&[u8]], new: &[&[u8]], changed1: &mut [bool], changed2: &mut [bool]) {
    let options = Options::default();
    let (mut a, mut b) = prepare(old, new, &options);
    do_diff(&mut a, &mut b, &options);
    changed1.copy_from_slice(&a.rchg[1..=old.len()]);
    changed2.copy_from_slice(&b.rchg[1..=new.len()]);
}

/// git classifies every record of both files, then trims the common
/// prefix and suffix. Classes only matter for the records between them (and
/// how often each of those occurs in the other file), and records are equal
/// exactly when their bytes are, so this trims first and classifies only
/// the middle, counting the common records that share a middle class: the
/// same result, without a hash table of the whole file on every edit.
fn prepare<'a>(
    old: &'a [&'a [u8]],
    new: &'a [&'a [u8]],
    options: &Options,
) -> (Side<'a>, Side<'a>) {
    let side = |recs: &'a [&'a [u8]]| Side {
        ha: vec![usize::MAX; recs.len()],
        ..Side::new(recs)
    };
    let mut a = side(old);
    let mut b = side(new);
    trim_ends(&mut a, &mut b);
    let mut classes: HashMap<&[u8], usize, BuildHasherDefault<Fx>> = HashMap::default();
    // Per class: how many records of each file have it.
    let mut counts: Vec<[usize; 2]> = Vec::new();
    for (file, side) in [(0, &mut a), (1, &mut b)] {
        for i in side.dstart..=side.dend {
            let rec = side.recs[i as usize];
            let next = counts.len();
            let class = *classes.entry(rec).or_insert(next);
            if class == next {
                counts.push([0, 0]);
            }
            counts[class][file] += 1;
            side.ha[i as usize] = class;
        }
    }
    if !classes.is_empty() {
        // The common records are in both files alike.
        let common = (0..a.dstart).chain(a.dend + 1..a.nrec());
        for i in common {
            if let Some(&class) = classes.get(a.recs[i as usize]) {
                counts[class][0] += 1;
                counts[class][1] += 1;
            }
        }
    }
    cleanup_records(
        &mut a,
        &mut b,
        &counts,
        options.algorithm == Algorithm::Minimal,
    );
    (a, b)
}

fn trim_ends(a: &mut Side, b: &mut Side) {
    let lim = a.recs.len().min(b.recs.len());
    let mut i = 0;
    while i < lim && a.recs[i] == b.recs[i] {
        i += 1;
    }
    a.dstart = i as isize;
    b.dstart = i as isize;
    let lim = lim - i;
    let mut j = 0;
    while j < lim && a.recs[a.recs.len() - 1 - j] == b.recs[b.recs.len() - 1 - j] {
        j += 1;
    }
    a.dend = a.nrec() - j as isize - 1;
    b.dend = b.nrec() - j as isize - 1;
}

/// git's `xdl_bogosqrt`.
fn bogosqrt(mut n: usize) -> usize {
    let mut i = 1;
    while n > 0 {
        i <<= 1;
        n >>= 2;
    }
    i
}

/// Drops records without a match in the other file from the Myers pass
/// (they are changed), and records with many matches when they sit in a
/// run of such records.
fn cleanup_records<'a>(a: &mut Side<'a>, b: &mut Side<'a>, counts: &[[usize; 2]], need_min: bool) {
    let dis_of = |side: &Side, other: usize| -> Vec<u8> {
        let mlim = bogosqrt(side.recs.len()).min(MAX_EQLIMIT);
        let mut dis = vec![0u8; side.recs.len() + 1];
        for i in side.dstart..=side.dend {
            let nm = counts[side.ha_at(i)][other];
            dis[i as usize] = if nm == 0 {
                0
            } else if nm >= mlim && !need_min {
                2
            } else {
                1
            };
        }
        dis
    };
    let dis1 = dis_of(a, 1);
    let dis2 = dis_of(b, 0);
    for (side, dis) in [(a, dis1), (b, dis2)] {
        for i in side.dstart..=side.dend {
            let d = dis[i as usize];
            if d == 1 || (d == 2 && !clean_mmatch(&dis, i, side.dstart, side.dend)) {
                side.rindex.push(i as usize);
                side.rha.push(side.ha_at(i));
            } else {
                side.set_chg(i, true);
            }
        }
    }
}

/// Whether multimatch record `i` sits in a run of unmatched and
/// multimatch records long enough to drop it (git's `xdl_clean_mmatch`).
fn clean_mmatch(dis: &[u8], i: isize, mut s: isize, mut e: isize) -> bool {
    if i - s > SIMSCAN_WINDOW {
        s = i - SIMSCAN_WINDOW;
    }
    if e - i > SIMSCAN_WINDOW {
        e = i + SIMSCAN_WINDOW;
    }
    let (mut rdis0, mut rpdis0) = (0isize, 1isize);
    let mut r = 1;
    while i - r >= s {
        match dis[(i - r) as usize] {
            0 => rdis0 += 1,
            2 => rpdis0 += 1,
            _ => break,
        }
        r += 1;
    }
    if rdis0 == 0 {
        return false;
    }
    let (mut rdis1, mut rpdis1) = (0isize, 1isize);
    let mut r = 1;
    while i + r <= e {
        match dis[(i + r) as usize] {
            0 => rdis1 += 1,
            2 => rpdis1 += 1,
            _ => break,
        }
        r += 1;
    }
    if rdis1 == 0 {
        return false;
    }
    rdis1 += rdis0;
    rpdis1 += rpdis0;
    rpdis1 * KPDIS_RUN < rpdis1 + rdis1
}

struct Split {
    i1: isize,
    i2: isize,
    min_lo: bool,
    min_hi: bool,
}

/// The forward and backward diagonal vectors, indexed by diagonal.
struct Kv {
    v: Vec<isize>,
    fbase: isize,
    bbase: isize,
}

impl Kv {
    fn f(&self, d: isize) -> isize {
        self.v[(self.fbase + d) as usize]
    }
    fn set_f(&mut self, d: isize, value: isize) {
        self.v[(self.fbase + d) as usize] = value;
    }
    fn b(&self, d: isize) -> isize {
        self.v[(self.bbase + d) as usize]
    }
    fn set_b(&mut self, d: isize, value: isize) {
        self.v[(self.bbase + d) as usize] = value;
    }
}

fn do_diff(a: &mut Side, b: &mut Side, options: &Options) {
    let n1 = a.rha.len() as isize;
    let n2 = b.rha.len() as isize;
    let ndiags = n1 + n2 + 3;
    let mut kv = Kv {
        v: vec![0; (2 * ndiags + 2) as usize],
        fbase: n2 + 1,
        bbase: ndiags + n2 + 1,
    };
    let mxcost = (bogosqrt(ndiags as usize) as isize).max(MAX_COST_MIN);
    let ha1 = std::mem::take(&mut a.rha);
    let ha2 = std::mem::take(&mut b.rha);
    // xdiff recurses into both halves; the order does not matter (each
    // box only marks its own records), so a stack does the same.
    let mut boxes = vec![(
        0isize,
        n1,
        0isize,
        n2,
        options.algorithm == Algorithm::Minimal,
    )];
    while let Some((mut off1, mut lim1, mut off2, mut lim2, need_min)) = boxes.pop() {
        while off1 < lim1 && off2 < lim2 && ha1[off1 as usize] == ha2[off2 as usize] {
            off1 += 1;
            off2 += 1;
        }
        while off1 < lim1 && off2 < lim2 && ha1[(lim1 - 1) as usize] == ha2[(lim2 - 1) as usize] {
            lim1 -= 1;
            lim2 -= 1;
        }
        if off1 == lim1 {
            for i in off2..lim2 {
                let at = b.rindex[i as usize] as isize;
                b.set_chg(at, true);
            }
        } else if off2 == lim2 {
            for i in off1..lim1 {
                let at = a.rindex[i as usize] as isize;
                a.set_chg(at, true);
            }
        } else {
            let spl = split(
                &ha1, off1, lim1, &ha2, off2, lim2, &mut kv, need_min, mxcost,
            );
            boxes.push((spl.i1, lim1, spl.i2, lim2, spl.min_hi));
            boxes.push((off1, spl.i1, off2, spl.i2, spl.min_lo));
        }
    }
    a.rha = ha1;
    b.rha = ha2;
}

/// git's `xdl_split`: the middle snake of the box, or a good-enough split
/// when the edit cost grows past the heuristics' limits.
#[allow(clippy::too_many_arguments)]
fn split(
    ha1: &[usize],
    off1: isize,
    lim1: isize,
    ha2: &[usize],
    off2: isize,
    lim2: isize,
    kv: &mut Kv,
    need_min: bool,
    mxcost: isize,
) -> Split {
    let h1 = |i: isize| ha1[i as usize];
    let h2 = |i: isize| ha2[i as usize];
    let dmin = off1 - lim2;
    let dmax = lim1 - off2;
    let fmid = off1 - off2;
    let bmid = lim1 - lim2;
    let odd = (fmid - bmid) & 1 != 0;
    let (mut fmin, mut fmax) = (fmid, fmid);
    let (mut bmin, mut bmax) = (bmid, bmid);
    kv.set_f(fmid, off1);
    kv.set_b(bmid, lim1);
    let mut ec: isize = 1;
    loop {
        let mut got_snake = false;
        if fmin > dmin {
            fmin -= 1;
            kv.set_f(fmin - 1, -1);
        } else {
            fmin += 1;
        }
        if fmax < dmax {
            fmax += 1;
            kv.set_f(fmax + 1, -1);
        } else {
            fmax -= 1;
        }
        let mut d = fmax;
        while d >= fmin {
            let mut i1 = if kv.f(d - 1) >= kv.f(d + 1) {
                kv.f(d - 1) + 1
            } else {
                kv.f(d + 1)
            };
            let prev1 = i1;
            let mut i2 = i1 - d;
            while i1 < lim1 && i2 < lim2 && h1(i1) == h2(i2) {
                i1 += 1;
                i2 += 1;
            }
            if i1 - prev1 > SNAKE_CNT {
                got_snake = true;
            }
            kv.set_f(d, i1);
            if odd && bmin <= d && d <= bmax && kv.b(d) <= i1 {
                return Split {
                    i1,
                    i2,
                    min_lo: true,
                    min_hi: true,
                };
            }
            d -= 2;
        }

        if bmin > dmin {
            bmin -= 1;
            kv.set_b(bmin - 1, LINE_MAX);
        } else {
            bmin += 1;
        }
        if bmax < dmax {
            bmax += 1;
            kv.set_b(bmax + 1, LINE_MAX);
        } else {
            bmax -= 1;
        }
        let mut d = bmax;
        while d >= bmin {
            let mut i1 = if kv.b(d - 1) < kv.b(d + 1) {
                kv.b(d - 1)
            } else {
                kv.b(d + 1) - 1
            };
            let prev1 = i1;
            let mut i2 = i1 - d;
            while i1 > off1 && i2 > off2 && h1(i1 - 1) == h2(i2 - 1) {
                i1 -= 1;
                i2 -= 1;
            }
            if prev1 - i1 > SNAKE_CNT {
                got_snake = true;
            }
            kv.set_b(d, i1);
            if !odd && fmin <= d && d <= fmax && i1 <= kv.f(d) {
                return Split {
                    i1,
                    i2,
                    min_lo: true,
                    min_hi: true,
                };
            }
            d -= 2;
        }

        if need_min {
            ec += 1;
            continue;
        }

        if got_snake && ec > HEUR_MIN_COST {
            let mut best = 0;
            let mut found = (0, 0);
            let mut d = fmax;
            while d >= fmin {
                let dd = if d > fmid { d - fmid } else { fmid - d };
                let i1 = kv.f(d);
                let i2 = i1 - d;
                let v = (i1 - off1) + (i2 - off2) - dd;
                if v > K_HEUR * ec
                    && v > best
                    && off1 + SNAKE_CNT <= i1
                    && i1 < lim1
                    && off2 + SNAKE_CNT <= i2
                    && i2 < lim2
                {
                    let mut k = 1;
                    while h1(i1 - k) == h2(i2 - k) {
                        if k == SNAKE_CNT {
                            best = v;
                            found = (i1, i2);
                            break;
                        }
                        k += 1;
                    }
                }
                d -= 2;
            }
            if best > 0 {
                return Split {
                    i1: found.0,
                    i2: found.1,
                    min_lo: true,
                    min_hi: false,
                };
            }

            let mut best = 0;
            let mut d = bmax;
            while d >= bmin {
                let dd = if d > bmid { d - bmid } else { bmid - d };
                let i1 = kv.b(d);
                let i2 = i1 - d;
                let v = (lim1 - i1) + (lim2 - i2) - dd;
                if v > K_HEUR * ec
                    && v > best
                    && off1 < i1
                    && i1 <= lim1 - SNAKE_CNT
                    && off2 < i2
                    && i2 <= lim2 - SNAKE_CNT
                {
                    let mut k = 0;
                    while h1(i1 + k) == h2(i2 + k) {
                        if k == SNAKE_CNT - 1 {
                            best = v;
                            found = (i1, i2);
                            break;
                        }
                        k += 1;
                    }
                }
                d -= 2;
            }
            if best > 0 {
                return Split {
                    i1: found.0,
                    i2: found.1,
                    min_lo: false,
                    min_hi: true,
                };
            }
        }

        if ec >= mxcost {
            let (mut fbest, mut fbest1) = (-1isize, -1isize);
            let mut d = fmax;
            while d >= fmin {
                let mut i1 = kv.f(d).min(lim1);
                let mut i2 = i1 - d;
                if lim2 < i2 {
                    i1 = lim2 + d;
                    i2 = lim2;
                }
                if fbest < i1 + i2 {
                    fbest = i1 + i2;
                    fbest1 = i1;
                }
                d -= 2;
            }
            let (mut bbest, mut bbest1) = (LINE_MAX, LINE_MAX);
            let mut d = bmax;
            while d >= bmin {
                let mut i1 = off1.max(kv.b(d));
                let mut i2 = i1 - d;
                if i2 < off2 {
                    i1 = off2 + d;
                    i2 = off2;
                }
                if i1 + i2 < bbest {
                    bbest = i1 + i2;
                    bbest1 = i1;
                }
                d -= 2;
            }
            return if (lim1 + lim2) - bbest < fbest - (off1 + off2) {
                Split {
                    i1: fbest1,
                    i2: fbest - fbest1,
                    min_lo: true,
                    min_hi: false,
                }
            } else {
                Split {
                    i1: bbest1,
                    i2: bbest - bbest1,
                    min_lo: false,
                    min_hi: true,
                }
            };
        }
        ec += 1;
    }
}

/// A run of changed records `start..end` (empty when `start == end`).
#[derive(Clone, Copy)]
struct Group {
    start: isize,
    end: isize,
}

impl Group {
    fn first(side: &Side) -> Self {
        let mut end = 0;
        while side.chg(end) {
            end += 1;
        }
        Self { start: 0, end }
    }

    /// Moves to the next group; false at the end of the file.
    fn next(&mut self, side: &Side) -> bool {
        if self.end == side.nrec() {
            return false;
        }
        self.start = self.end + 1;
        self.end = self.start;
        while side.chg(self.end) {
            self.end += 1;
        }
        true
    }

    fn previous(&mut self, side: &Side) -> bool {
        if self.start == 0 {
            return false;
        }
        self.end = self.start - 1;
        self.start = self.end;
        while side.chg(self.start - 1) {
            self.start -= 1;
        }
        true
    }

    fn slide_down(&mut self, side: &mut Side) -> bool {
        if self.end < side.nrec() && side.same(self.start, self.end) {
            side.set_chg(self.start, false);
            side.set_chg(self.end, true);
            self.start += 1;
            self.end += 1;
            while side.chg(self.end) {
                self.end += 1;
            }
            true
        } else {
            false
        }
    }

    fn slide_up(&mut self, side: &mut Side) -> bool {
        if self.start > 0 && side.same(self.start - 1, self.end - 1) {
            self.start -= 1;
            self.end -= 1;
            side.set_chg(self.start, true);
            side.set_chg(self.end, false);
            while side.chg(self.start - 1) {
                self.start -= 1;
            }
            true
        } else {
            false
        }
    }
}

const MAX_INDENT: i32 = 200;
const MAX_BLANKS: i32 = 20;
const START_OF_FILE_PENALTY: i32 = 1;
const END_OF_FILE_PENALTY: i32 = 21;
const TOTAL_BLANK_WEIGHT: i32 = -30;
const POST_BLANK_WEIGHT: i32 = 6;
const RELATIVE_INDENT_PENALTY: i32 = -4;
const RELATIVE_INDENT_WITH_BLANK_PENALTY: i32 = 10;
const RELATIVE_OUTDENT_PENALTY: i32 = 24;
const RELATIVE_OUTDENT_WITH_BLANK_PENALTY: i32 = 17;
const RELATIVE_DEDENT_PENALTY: i32 = 23;
const RELATIVE_DEDENT_WITH_BLANK_PENALTY: i32 = 17;
const INDENT_WEIGHT: i32 = 60;
const INDENT_HEURISTIC_MAX_SLIDING: isize = 100;

/// git's `isspace`: space, tab, newline and carriage return.
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}

/// A line's indent with tabs to multiples of 8, or -1 for a blank line.
fn get_indent(rec: &[u8]) -> i32 {
    let mut ret = 0;
    for &c in rec {
        if !is_space(c) {
            return ret;
        } else if c == b' ' {
            ret += 1;
        } else if c == b'\t' {
            ret += 8 - ret % 8;
        }
        if ret >= MAX_INDENT {
            return MAX_INDENT;
        }
    }
    -1
}

struct Measurement {
    end_of_file: bool,
    indent: i32,
    pre_blank: i32,
    pre_indent: i32,
    post_blank: i32,
    post_indent: i32,
}

fn measure_split(side: &Side, split: isize) -> Measurement {
    let (end_of_file, indent) = if split >= side.nrec() {
        (true, -1)
    } else {
        (false, get_indent(side.recs[split as usize]))
    };
    let mut pre_blank = 0;
    let mut pre_indent = -1;
    let mut i = split - 1;
    while i >= 0 {
        pre_indent = get_indent(side.recs[i as usize]);
        if pre_indent != -1 {
            break;
        }
        pre_blank += 1;
        if pre_blank == MAX_BLANKS {
            pre_indent = 0;
            break;
        }
        i -= 1;
    }
    let mut post_blank = 0;
    let mut post_indent = -1;
    let mut i = split + 1;
    while i < side.nrec() {
        post_indent = get_indent(side.recs[i as usize]);
        if post_indent != -1 {
            break;
        }
        post_blank += 1;
        if post_blank == MAX_BLANKS {
            post_indent = 0;
            break;
        }
        i += 1;
    }
    Measurement {
        end_of_file,
        indent,
        pre_blank,
        pre_indent,
        post_blank,
        post_indent,
    }
}

#[derive(Clone, Copy, Default)]
struct Score {
    effective_indent: i32,
    penalty: i32,
}

fn score_add_split(m: &Measurement, s: &mut Score) {
    if m.pre_indent == -1 && m.pre_blank == 0 {
        s.penalty += START_OF_FILE_PENALTY;
    }
    if m.end_of_file {
        s.penalty += END_OF_FILE_PENALTY;
    }
    let post_blank = if m.indent == -1 { 1 + m.post_blank } else { 0 };
    let total_blank = m.pre_blank + post_blank;
    s.penalty += TOTAL_BLANK_WEIGHT * total_blank;
    s.penalty += POST_BLANK_WEIGHT * post_blank;
    let indent = if m.indent != -1 {
        m.indent
    } else {
        m.post_indent
    };
    let any_blanks = total_blank != 0;
    s.effective_indent += indent;
    if indent == -1 || m.pre_indent == -1 || indent == m.pre_indent {
    } else if indent > m.pre_indent {
        s.penalty += if any_blanks {
            RELATIVE_INDENT_WITH_BLANK_PENALTY
        } else {
            RELATIVE_INDENT_PENALTY
        };
    } else if m.post_indent != -1 && m.post_indent > indent {
        s.penalty += if any_blanks {
            RELATIVE_OUTDENT_WITH_BLANK_PENALTY
        } else {
            RELATIVE_OUTDENT_PENALTY
        };
    } else {
        s.penalty += if any_blanks {
            RELATIVE_DEDENT_WITH_BLANK_PENALTY
        } else {
            RELATIVE_DEDENT_PENALTY
        };
    }
}

fn score_cmp(s1: &Score, s2: &Score) -> i32 {
    let cmp_indents = i32::from(s1.effective_indent > s2.effective_indent)
        - i32::from(s1.effective_indent < s2.effective_indent);
    INDENT_WEIGHT * cmp_indents + (s1.penalty - s2.penalty)
}

/// git's `xdl_change_compact`: slides each group of changed records of
/// `side` to line up with the other file's changes, or to where the indent
/// heuristic reads best.
fn change_compact(side: &mut Side, other: &mut Side, options: &Options) {
    let mut g = Group::first(side);
    let mut go = Group::first(other);
    loop {
        if g.end != g.start {
            let original = g;
            let mut groupsize;
            let mut earliest_end;
            let mut end_matching_other;
            loop {
                groupsize = g.end - g.start;
                end_matching_other = -1;
                while g.slide_up(side) {
                    go.previous(other);
                }
                earliest_end = g.end;
                if go.end > go.start {
                    end_matching_other = g.end;
                }
                loop {
                    if !g.slide_down(side) {
                        break;
                    }
                    go.next(other);
                    if go.end > go.start {
                        end_matching_other = g.end;
                    }
                }
                if groupsize == g.end - g.start {
                    break;
                }
            }
            if g.end == earliest_end {
                // No shifting was possible.
            } else if end_matching_other != -1 {
                while go.end == go.start {
                    g.slide_up(side);
                    go.previous(other);
                }
            } else if options.indent_heuristic {
                let mut shift = earliest_end;
                if g.end - groupsize - 1 > shift {
                    shift = g.end - groupsize - 1;
                }
                if g.end - INDENT_HEURISTIC_MAX_SLIDING > shift {
                    shift = g.end - INDENT_HEURISTIC_MAX_SLIDING;
                }
                let mut best_shift = -1;
                let mut best_score = Score::default();
                while shift <= g.end {
                    let mut score = Score::default();
                    score_add_split(&measure_split(side, shift), &mut score);
                    score_add_split(&measure_split(side, shift - groupsize), &mut score);
                    if best_shift == -1 || score_cmp(&score, &best_score) <= 0 {
                        best_score = score;
                        best_shift = shift;
                    }
                    shift += 1;
                }
                while g.end > best_shift {
                    g.slide_up(side);
                    go.previous(other);
                }
            }
            // git 2.54 and later: merged groups may now hold lines equal on
            // both sides, so histogram re-diffs a group that moved with
            // Myers, unless the other file's group is empty.
            if go.end != go.start
                && options.algorithm == Algorithm::Histogram
                && options.rediff_shifted
                && (g.start != original.start || g.end != original.end)
            {
                let (s1, e1) = (g.start as usize, g.end as usize);
                let (s2, e2) = (go.start as usize, go.end as usize);
                fall_back(
                    &side.recs[s1..e1],
                    &other.recs[s2..e2],
                    &mut side.rchg[s1 + 1..=e1],
                    &mut other.rchg[s2 + 1..=e2],
                );
            }
        }
        if !g.next(side) {
            break;
        }
        go.next(other);
    }
}

fn build_script(a: &Side, b: &Side) -> Vec<Change> {
    let mut out = Vec::new();
    let mut i1 = a.nrec();
    let mut i2 = b.nrec();
    while i1 >= 0 || i2 >= 0 {
        if a.chg(i1 - 1) || b.chg(i2 - 1) {
            let l1 = i1;
            while a.chg(i1 - 1) {
                i1 -= 1;
            }
            let l2 = i2;
            while b.chg(i2 - 1) {
                i2 -= 1;
            }
            out.push(Change {
                old: i1 as usize,
                new: i2 as usize,
                old_count: (l1 - i1) as usize,
                new_count: (l2 - i2) as usize,
            });
        }
        i1 -= 1;
        i2 -= 1;
    }
    out.reverse();
    out
}

/// git's default function line: a line starting with a letter, `_` or `$`,
/// cut to 80 bytes, trailing whitespace dropped.
fn def_ff(rec: &[u8]) -> Option<&[u8]> {
    let first = *rec.first()?;
    if !(first.is_ascii_alphabetic() || first == b'_' || first == b'$') {
        return None;
    }
    let mut len = rec.len().min(FUNC_LINE_MAX);
    while len > 0 && is_space(rec[len - 1]) {
        len -= 1;
    }
    Some(&rec[..len])
}

fn push_number(out: &mut Vec<u8>, n: usize) {
    out.extend_from_slice(n.to_string().as_bytes());
}

fn push_record(out: &mut Vec<u8>, mark: u8, rec: &[u8]) {
    out.push(mark);
    out.extend_from_slice(rec);
    if rec.last() != Some(&b'\n') {
        out.extend_from_slice(b"\n\\ No newline at end of file\n");
    }
}

fn emit(old: &[&[u8]], new: &[&[u8]], changes: &[Change], options: &Options) -> Vec<u8> {
    let mut out = Vec::new();
    let ctx = options.context;
    let max_common = 2 * ctx;
    let mut func: &[u8] = &[];
    let mut funclineprev: isize = -1;
    let mut first = 0;
    while first < changes.len() {
        // The changes this hunk merges: gaps of at most twice the context.
        let mut last = first;
        while last + 1 < changes.len() {
            let prev = changes[last];
            if changes[last + 1].old - (prev.old + prev.old_count) > max_common {
                break;
            }
            last += 1;
        }
        let (xch, xche) = (changes[first], changes[last]);
        let s1 = xch.old.saturating_sub(ctx);
        let mut s2 = xch.new.saturating_sub(ctx);
        let lctx = ctx
            .min(old.len() - (xche.old + xche.old_count))
            .min(new.len() - (xche.new + xche.new_count));
        let e1 = xche.old + xche.old_count + lctx;
        let e2 = xche.new + xche.new_count + lctx;

        // The function line: searched in the old file from the line before
        // the hunk back to where the previous hunk's search started.
        let start = s1 as isize - 1;
        let limit = funclineprev;
        let step = if start > limit { -1 } else { 1 };
        let mut l = start;
        while l != limit && 0 <= l && (l as usize) < old.len() {
            if let Some(line) = def_ff(old[l as usize]) {
                func = line;
                break;
            }
            l += step;
        }
        funclineprev = start;

        let (c1, c2) = (e1 - s1, e2 - s2);
        out.extend_from_slice(b"@@ -");
        push_number(&mut out, if c1 > 0 { s1 + 1 } else { s1 });
        if c1 != 1 {
            out.push(b',');
            push_number(&mut out, c1);
        }
        out.extend_from_slice(b" +");
        push_number(&mut out, if c2 > 0 { s2 + 1 } else { s2 });
        if c2 != 1 {
            out.push(b',');
            push_number(&mut out, c2);
        }
        out.extend_from_slice(b" @@");
        if !func.is_empty() {
            out.push(b' ');
            out.extend_from_slice(func);
        }
        out.push(b'\n');

        while s2 < xch.new {
            push_record(&mut out, b' ', new[s2]);
            s2 += 1;
        }
        let (mut s1, mut s2) = (xch.old, xch.new);
        for change in &changes[first..=last] {
            while s1 < change.old && s2 < change.new {
                push_record(&mut out, b' ', new[s2]);
                s1 += 1;
                s2 += 1;
            }
            for rec in &old[change.old..change.old + change.old_count] {
                push_record(&mut out, b'-', rec);
            }
            for rec in &new[change.new..change.new + change.new_count] {
                push_record(&mut out, b'+', rec);
            }
            s1 = change.old + change.old_count;
            s2 = change.new + change.new_count;
        }
        for rec in &new[xche.new + xche.new_count..e2] {
            push_record(&mut out, b' ', rec);
        }
        first = last + 1;
    }
    out
}

/// Splits `text` into records, each keeping its `\n` (the last one may
/// have none).
pub fn records(text: &[u8]) -> Vec<&[u8]> {
    text.split_inclusive(|&b| b == b'\n').collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diff(old: &str, new: &str) -> String {
        let old = records(old.as_bytes());
        let new = records(new.as_bytes());
        String::from_utf8(unified(&old, &new, &Options::default())).unwrap()
    }

    #[test]
    fn equal_files_have_no_hunks() {
        assert_eq!(diff("a\nb\n", "a\nb\n"), "");
        assert_eq!(diff("", ""), "");
    }

    #[test]
    fn one_changed_line_with_context_and_function() {
        let old = "fn main() {\n    a();\n    b();\n    c();\n    d();\n}\n";
        let new = "fn main() {\n    a();\n    b();\n    x();\n    d();\n}\n";
        assert_eq!(
            diff(old, new),
            "@@ -1,6 +1,6 @@\n fn main() {\n     a();\n     b();\n-    c();\n+    x();\n     d();\n }\n"
        );
        let old: String = (0..20).map(|i| format!("    line {i}\n")).collect();
        let old = format!("fn top() {{\n{old}}}\n");
        let new = old.replace("line 10\n", "line ten\n");
        assert!(diff(&old, &new).starts_with("@@ -9,7 +9,7 @@ fn top() {\n"));
    }

    #[test]
    fn final_newline_and_empty_sides() {
        assert_eq!(
            diff("a\nb", "a\nb\n"),
            "@@ -1,2 +1,2 @@\n a\n-b\n\\ No newline at end of file\n+b\n"
        );
        assert_eq!(diff("", "x\n"), "@@ -0,0 +1 @@\n+x\n");
        assert_eq!(diff("x\ny\n", ""), "@@ -1,2 +0,0 @@\n-x\n-y\n");
    }

    #[test]
    fn indent_heuristic_slides_to_the_function_boundary() {
        let old = "a\n\nfn f() {\n}\n";
        let new = "a\n\nfn g() {\n}\n\nfn f() {\n}\n";
        assert_eq!(
            diff(old, new),
            "@@ -1,4 +1,7 @@\n a\n \n+fn g() {\n+}\n+\n fn f() {\n }\n"
        );
    }

    #[test]
    fn bogosqrt_matches_git() {
        assert_eq!(bogosqrt(0), 1);
        assert_eq!(bogosqrt(1), 2);
        assert_eq!(bogosqrt(4), 4);
        assert_eq!(bogosqrt(16), 8);
        assert_eq!(bogosqrt(100), 16);
    }
}
