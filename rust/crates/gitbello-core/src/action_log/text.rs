//! What git printed, made fit to keep: progress lines dropped, secrets
//! masked, long output cut.

use std::sync::OnceLock;

use regex::Regex;

/// Output kept per command; the start and the end of a longer one stay.
const MAX_OUTPUT: usize = 16 * 1024;

/// `output` as a terminal would leave it: of a line redrawn with carriage
/// returns only the last state, no trailing blank lines, and the middle of
/// a very long text left out.
pub fn clean_output(output: &str) -> String {
    let lines: Vec<&str> = output
        .split('\n')
        .map(|line| {
            let mut states = line.trim_end().rsplit('\r');
            states.find(|s| !s.trim().is_empty()).unwrap_or("")
        })
        .map(str::trim_end)
        .collect();
    cut(lines.join("\n").trim_matches('\n'))
}

fn cut(text: &str) -> String {
    if text.len() <= MAX_OUTPUT {
        return text.to_owned();
    }
    let half = MAX_OUTPUT / 2;
    let mut head = half;
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = text.len() - half;
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    let left_out = text[head..tail].lines().count();
    format!("{}\n… {left_out} lines …\n{}", &text[..head], &text[tail..])
}

/// Masks what lets someone sign in: a web URL's user and password, any
/// other URL's password, authorization headers, token parameters and the
/// known hosts' access tokens.
pub fn mask_secrets(text: &str) -> String {
    static RULES: OnceLock<Vec<(Regex, &str)>> = OnceLock::new();
    let rules = RULES.get_or_init(|| {
        [
            (r"(?i)\b(https?://)[^/\s@'\x22]+@", "${1}***@"),
            (r"(?i)\b([a-z][a-z0-9+.-]*://[^/\s:@'\x22]+):[^/\s@'\x22]+@", "${1}:***@"),
            (r"(?i)(authorization:\s*(?:basic|bearer|token)?\s*)[^\s'\x22]+", "${1}***"),
            (r"(?i)([?&](?:access_token|private_token|token|password)=)[^&\s'\x22]+", "${1}***"),
            (r"\b(?:gh[pousr]_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{16,}|glpat-[A-Za-z0-9_-]{16,})", "***"),
        ]
        .into_iter()
        .filter_map(|(rule, with)| Some((Regex::new(rule).ok()?, with)))
        .collect()
    });
    rules.iter().fold(text.to_owned(), |text, (rule, with)| {
        match rule.replace_all(&text, *with) {
            std::borrow::Cow::Borrowed(_) => text,
            std::borrow::Cow::Owned(masked) => masked,
        }
    })
}

/// What went wrong in one line: git's `fatal:` or `error:` line, else the
/// first one, else `fallback`.
pub(super) fn first_line(stderr: &str, fallback: &str) -> String {
    let text = clean_output(stderr);
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let said = |l: &&str| l.starts_with("fatal:") || l.starts_with("error:");
    let line = lines.clone().find(said).or_else(|| lines.next());
    let line = line.map_or(fallback, |l| {
        l.trim_start_matches("fatal:")
            .trim_start_matches("error:")
            .trim()
    });
    mask_secrets(line)
}
