//! Fuzzy matching for the command palette.

/// Scores `candidate` against `query` (case-insensitive subsequence match).
/// Higher is better; `None` if not every query character appears in order.
/// Consecutive matches, matches at word starts and an early first match score higher.
pub fn score(query: &str, candidate: &str) -> Option<i32> {
    matched(query, candidate, false).map(|(score, _)| score)
}

/// [`score`], with `case_sensitive` choosing whether letters must match in
/// case, and the character indices of `candidate` the best match took.
pub fn matched(query: &str, candidate: &str, case_sensitive: bool) -> Option<(i32, Vec<usize>)> {
    let query: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(|c| fold(c, case_sensitive))
        .collect();
    if query.is_empty() {
        return Some((0, Vec::new()));
    }
    let chars: Vec<char> = candidate.chars().collect();
    // Greedy matching from the leftmost occurrence can miss a better match
    // later on ("tab" in "Next Tab"), so try every start of the first char.
    let mut best: Option<(i32, Vec<usize>)> = None;
    for start in (0..chars.len()).filter(|&i| same(chars[i], query[0], case_sensitive)) {
        if let Some(found) = score_from(&query, &chars, start, case_sensitive) {
            if best.as_ref().is_none_or(|b| found.0 > b.0) {
                best = Some(found);
            }
        }
    }
    best
}

/// `c` as compared: itself, or its lowercase form.
fn fold(c: char, case_sensitive: bool) -> Vec<char> {
    if case_sensitive {
        vec![c]
    } else {
        c.to_lowercase().collect()
    }
}

/// Whether candidate character `c` matches query character `wanted`.
fn same(c: char, wanted: char, case_sensitive: bool) -> bool {
    if case_sensitive {
        c == wanted
    } else {
        c.to_lowercase().eq(std::iter::once(wanted))
    }
}

fn score_from(
    query: &[char],
    chars: &[char],
    start: usize,
    case_sensitive: bool,
) -> Option<(i32, Vec<usize>)> {
    let mut total = 0;
    let mut positions: Vec<usize> = Vec::with_capacity(query.len());
    for (i, &c) in chars.iter().enumerate().skip(start) {
        if positions.len() == query.len() {
            break;
        }
        if !same(c, query[positions.len()], case_sensitive) {
            continue;
        }
        let mut points = 1;
        if positions.last().is_some_and(|&p| p + 1 == i) {
            points += 5;
        }
        let at_word_start = i == 0
            || chars
                .get(i - 1)
                .is_some_and(|p| !p.is_alphanumeric() || (p.is_lowercase() && c.is_uppercase()));
        if at_word_start {
            points += 8;
        }
        total += points;
        positions.push(i);
    }
    if positions.len() < query.len() {
        return None;
    }
    let start_penalty = i32::try_from(positions.first().copied().unwrap_or(0) / 2)
        .unwrap_or(i32::MAX)
        .min(10);
    let length_penalty = i32::try_from(chars.len() / 8).unwrap_or(i32::MAX).min(10);
    Some((total - start_penalty - length_penalty, positions))
}

/// Indices of `candidates` matching `query`, best first; ties keep input order.
pub fn rank<S: AsRef<str>>(query: &str, candidates: &[S]) -> Vec<usize> {
    let mut scored: Vec<(i32, usize)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(i, c)| score(query, c.as_ref()).map(|s| (s, i)))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_subsequences_case_insensitively() {
        assert!(score("opr", "Open Repository").is_some());
        assert!(score("OPEN", "open repository").is_some());
        assert!(score("xyz", "Open Repository").is_none());
        assert!(score("ro", "or").is_none(), "order matters");
        assert_eq!(score("", "anything"), Some(0));
        assert_eq!(score("  ", "anything"), Some(0));
    }

    #[test]
    fn prefers_word_starts_and_consecutive_runs() {
        let ranked = rank(
            "tab",
            &[
                "Settings: Table Layout",
                "Close Tab",
                "Next Tab",
                "stabilize",
            ],
        );
        assert_eq!(ranked.len(), 4);
        // Word-start matches beat the mid-word one.
        assert_eq!(*ranked.last().unwrap(), 3);
        let ranked = rank("ct", &["Copy Text", "Close Tab", "ACTION"]);
        assert_eq!(&ranked[..2], &[0, 1], "ties keep input order");
        assert!(score("nt", "Next Tab").unwrap() > score("nt", "Open Terminal").unwrap());
    }

    #[test]
    fn reports_positions_and_matches_case_when_asked() {
        let (_, positions) = matched("nt", "Next Tab", false).unwrap();
        assert_eq!(positions, [0, 3], "greedy from each start");
        let (_, positions) = matched("tab", "Next Tab", false).unwrap();
        assert_eq!(positions, [5, 6, 7], "the best start, not the first t");
        assert!(matched("next", "Next Tab", true).is_none());
        assert_eq!(matched("Next", "Next Tab", true).unwrap().1, [0, 1, 2, 3]);
        assert_eq!(matched("", "x", true), Some((0, Vec::new())));
    }

    #[test]
    fn camel_case_and_separators_count_as_word_starts() {
        assert!(score("rs", "RepoSession").unwrap() > score("rs", "rose").unwrap());
        assert!(score("fb", "feature/branch").unwrap() > score("fb", "fabric").unwrap());
    }
}
