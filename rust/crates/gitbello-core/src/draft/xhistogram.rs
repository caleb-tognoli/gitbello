//! git's histogram diff, ported from its xdiff library (`xhistogram.c`,
//! from JGit) so a draft diffs as `git diff --diff-algorithm=histogram`.
//!
//! It finds the longest common run whose lines occur least often in the
//! old part, takes it as unchanged and does the same before and after it.
//! Where every common line occurs more than [`MAX_CHAIN_LENGTH`] times, the
//! part is diffed with Myers instead, as git does.
//!
//! Unlike Myers, git runs it over the whole files: no common prefix or
//! suffix is trimmed and no records are dropped first.
//!
//! Lines are 1-based here, as in git, so `0` can mean "none".

use std::collections::HashMap;
use std::hash::BuildHasherDefault;

use super::xdiff::Fx;

/// Lines occurring more often than this in the old part are not used to
/// split it (git's `max_chain_length`).
const MAX_CHAIN_LENGTH: u32 = 64;

/// A distinct line of the old part: its first occurrence and how many
/// times it occurs.
#[derive(Clone, Copy)]
struct Rec {
    ptr: u32,
    cnt: u32,
}

/// The longest common run found so far, 1-based and inclusive.
#[derive(Default)]
struct Region {
    begin1: u32,
    end1: u32,
    begin2: u32,
    end2: u32,
}

/// One part of the old file, indexed (git's `histindex`).
struct Index<'a> {
    /// Each old and new line's class: equal lines share one.
    class1: &'a [u32],
    class2: &'a [u32],
    /// The record of each class seen in the part, plus one (0: none).
    rec_of: &'a mut [u32],
    recs: Vec<Rec>,
    /// The record of each old line of the part, by `line - ptr_shift`.
    line_map: Vec<u32>,
    /// Each old line's next occurrence (0: none), by `line - ptr_shift`.
    next_ptrs: Vec<u32>,
    ptr_shift: u32,
    /// The lowest occurrence count of the run found so far.
    cnt: u32,
    has_common: bool,
}

impl Index<'_> {
    fn same(&self, l1: u32, l2: u32) -> bool {
        self.class1[l1 as usize - 1] == self.class2[l2 as usize - 1]
    }

    fn next_ptr(&self, ptr: u32) -> u32 {
        self.next_ptrs[(ptr - self.ptr_shift) as usize]
    }

    /// How often old line `ptr` occurs in the part.
    fn count(&self, ptr: u32) -> u32 {
        self.recs[self.line_map[(ptr - self.ptr_shift) as usize] as usize].cnt
    }

    /// The record of the old part's lines equal to new line `line`.
    fn rec_for_new(&self, line: u32) -> Option<usize> {
        let at = self.rec_of[self.class2[line as usize - 1] as usize];
        (at != 0).then(|| at as usize - 1)
    }

    /// git's `scanA`: records each distinct line of old lines `line1` to
    /// `line1 + count1 - 1`, last to first, so each record's `ptr` ends on
    /// its first occurrence and `next_ptrs` chains the rest in order.
    fn scan_a(&mut self, line1: u32, count1: u32) {
        let mut ptr = line1 + count1 - 1;
        while line1 <= ptr {
            let class = self.class1[ptr as usize - 1] as usize;
            let slot = (ptr - self.ptr_shift) as usize;
            match self.rec_of[class] {
                0 => {
                    self.recs.push(Rec { ptr, cnt: 1 });
                    self.rec_of[class] = self.recs.len() as u32;
                    self.line_map[slot] = self.recs.len() as u32 - 1;
                }
                at => {
                    let rec = &mut self.recs[at as usize - 1];
                    self.next_ptrs[slot] = rec.ptr;
                    rec.ptr = ptr;
                    rec.cnt = rec.cnt.saturating_add(1);
                    self.line_map[slot] = at - 1;
                }
            }
            ptr -= 1;
        }
    }

    /// git's `try_lcs`: the longest run through new line `b_ptr`, kept in
    /// `lcs` when it is longer or its lines rarer; returns the next new
    /// line to try.
    fn try_lcs(&mut self, lcs: &mut Region, b_ptr: u32, range: (u32, u32, u32, u32)) -> u32 {
        let (line1, end1, line2, end2) = range;
        let mut b_next = b_ptr + 1;
        // git walks the hash bucket of `b_ptr`'s line; only the record
        // equal to that line does anything there.
        let Some(at) = self.rec_for_new(b_ptr) else {
            return b_next;
        };
        let rec = self.recs[at];
        if rec.cnt > self.cnt {
            self.has_common = true;
            return b_next;
        }
        let mut a_s = rec.ptr;
        self.has_common = true;
        loop {
            let mut np = self.next_ptr(a_s);
            let mut b_s = b_ptr;
            let mut a_e = a_s;
            let mut b_e = b_s;
            let mut rc = rec.cnt;
            while line1 < a_s && line2 < b_s && self.same(a_s - 1, b_s - 1) {
                a_s -= 1;
                b_s -= 1;
                if 1 < rc {
                    rc = rc.min(self.count(a_s));
                }
            }
            while a_e < end1 && b_e < end2 && self.same(a_e + 1, b_e + 1) {
                a_e += 1;
                b_e += 1;
                if 1 < rc {
                    rc = rc.min(self.count(a_e));
                }
            }
            if b_next <= b_e {
                b_next = b_e + 1;
            }
            if lcs.end1 - lcs.begin1 < a_e - a_s || rc < self.cnt {
                *lcs = Region {
                    begin1: a_s,
                    end1: a_e,
                    begin2: b_s,
                    end2: b_e,
                };
                self.cnt = rc;
            }
            if np == 0 {
                break;
            }
            while np <= a_e {
                np = self.next_ptr(np);
                if np == 0 {
                    break;
                }
            }
            if np == 0 {
                break;
            }
            a_s = np;
        }
        b_next
    }
}

/// Diffs a part with Myers, marking its changed old and new lines.
pub(super) type FallBackDiff<'f> = dyn Fn(&[&[u8]], &[&[u8]], &mut [bool], &mut [bool]) + 'f;

/// What [`find_lcs`] found.
enum Found {
    /// The common run (empty when the part has none).
    Lcs(Region),
    /// Every common line occurs too often: diff the part with Myers.
    FallBack,
}

/// git's `find_lcs` over old lines `line1..line1 + count1` and new lines
/// `line2..line2 + count2` (both counts above zero).
fn find_lcs(
    class1: &[u32],
    class2: &[u32],
    rec_of: &mut [u32],
    line1: u32,
    count1: u32,
    line2: u32,
    count2: u32,
) -> Found {
    let mut index = Index {
        class1,
        class2,
        rec_of,
        recs: Vec::with_capacity(count1 as usize / 4 + 1),
        line_map: vec![0; count1 as usize],
        next_ptrs: vec![0; count1 as usize],
        ptr_shift: line1,
        cnt: 0,
        has_common: false,
    };
    index.scan_a(line1, count1);
    index.cnt = MAX_CHAIN_LENGTH + 1;
    let range = (line1, line1 + count1 - 1, line2, line2 + count2 - 1);
    let mut lcs = Region::default();
    let mut b_ptr = line2;
    while b_ptr <= range.3 {
        b_ptr = index.try_lcs(&mut lcs, b_ptr, range);
    }
    let found = if index.has_common && MAX_CHAIN_LENGTH < index.cnt {
        Found::FallBack
    } else {
        Found::Lcs(lcs)
    };
    // Clear the classes this part used, for the next one.
    for line in line1..line1 + count1 {
        index.rec_of[class1[line as usize - 1] as usize] = 0;
    }
    found
}

/// Marks the changed lines of `old` and `new` (`changed1[i]` for old line
/// `i`, 0-based). `myers` diffs a part both sides of which hold lines,
/// marking them the same way: git's fall-back, a fresh Myers diff of the
/// part (common ends trimmed, records cleaned up, no minimal).
pub(super) fn diff<'a>(
    old: &[&'a [u8]],
    new: &[&'a [u8]],
    changed1: &mut [bool],
    changed2: &mut [bool],
    myers: &FallBackDiff<'_>,
) {
    let mut classes: HashMap<&'a [u8], u32, BuildHasherDefault<Fx>> = HashMap::default();
    let mut classify = |recs: &[&'a [u8]]| -> Vec<u32> {
        recs.iter()
            .map(|rec| {
                let next = classes.len() as u32;
                *classes.entry(rec).or_insert(next)
            })
            .collect()
    };
    let class1 = classify(old);
    let class2 = classify(new);
    let mut rec_of = vec![0u32; classes.len()];
    // git recurses into the part before each common run and loops on the
    // part after it; each part marks only its own lines, so a stack of
    // parts gives the same marks without deep recursion.
    let mut parts = vec![(1u32, old.len() as u32, 1u32, new.len() as u32)];
    while let Some((line1, count1, line2, count2)) = parts.pop() {
        let mark = |changed: &mut [bool], line: u32, count: u32| {
            for i in line..line + count {
                changed[i as usize - 1] = true;
            }
        };
        if count1 == 0 || count2 == 0 {
            mark(changed1, line1, count1);
            mark(changed2, line2, count2);
            continue;
        }
        match find_lcs(&class1, &class2, &mut rec_of, line1, count1, line2, count2) {
            Found::FallBack => {
                let (s1, s2) = ((line1 - 1) as usize, (line2 - 1) as usize);
                let (e1, e2) = (s1 + count1 as usize, s2 + count2 as usize);
                myers(
                    &old[s1..e1],
                    &new[s2..e2],
                    &mut changed1[s1..e1],
                    &mut changed2[s2..e2],
                );
            }
            Found::Lcs(lcs) if lcs.begin1 == 0 && lcs.begin2 == 0 => {
                mark(changed1, line1, count1);
                mark(changed2, line2, count2);
            }
            Found::Lcs(lcs) => {
                parts.push((line1, lcs.begin1 - line1, line2, lcs.begin2 - line2));
                parts.push((
                    lcs.end1 + 1,
                    line1 + count1 - 1 - lcs.end1,
                    lcs.end2 + 1,
                    line2 + count2 - 1 - lcs.end2,
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// The marks of `old` against `new`, and how many parts fell back.
    fn marks(old: &[&[u8]], new: &[&[u8]]) -> (Vec<bool>, Vec<bool>, usize) {
        let (mut c1, mut c2) = (vec![false; old.len()], vec![false; new.len()]);
        let calls = Cell::new(0);
        let myers = |o: &[&[u8]], n: &[&[u8]], m1: &mut [bool], m2: &mut [bool]| {
            calls.set(calls.get() + 1);
            m1.fill(true);
            m2.fill(true);
            assert_eq!((o.len(), n.len()), (m1.len(), m2.len()));
        };
        diff(old, new, &mut c1, &mut c2, &myers);
        (c1, c2, calls.get())
    }

    #[test]
    fn rare_lines_split_and_an_insertion_is_marked() {
        let old: Vec<&[u8]> = vec![b"a\n", b"}\n", b"b\n", b"}\n"];
        let new: Vec<&[u8]> = vec![b"a\n", b"}\n", b"x\n", b"}\n", b"b\n", b"}\n"];
        let (c1, c2, calls) = marks(&old, &new);
        assert_eq!(calls, 0);
        assert_eq!(c1, vec![false; 4]);
        assert_eq!(c2.iter().filter(|c| **c).count(), 2);
    }

    #[test]
    fn only_common_lines_past_the_chain_limit_fall_back() {
        let old: Vec<&[u8]> = vec![b"}\n"; 65];
        let mut new = old.clone();
        new.insert(10, b"x\n");
        assert_eq!(marks(&old, &new).2, 1);
        let old: Vec<&[u8]> = vec![b"}\n"; 64];
        let mut new = old.clone();
        new.insert(10, b"x\n");
        assert_eq!(marks(&old, &new).2, 0);
    }

    #[test]
    fn no_common_line_marks_everything() {
        let old: Vec<&[u8]> = vec![b"a\n", b"b\n"];
        let new: Vec<&[u8]> = vec![b"c\n"];
        let (c1, c2, calls) = marks(&old, &new);
        assert_eq!((c1, c2, calls), (vec![true, true], vec![true], 0));
    }
}
