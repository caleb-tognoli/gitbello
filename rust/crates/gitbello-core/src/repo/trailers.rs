//! Commit message trailers: the `Co-authored-by:` co-authors shown beside a
//! commit's author in the history rows and the commit details, and the
//! trailer block the details show apart from the description's text.

/// The trailer key, matched without case as git does.
pub const COAUTHOR_KEY: &str = "Co-authored-by";

/// Name and email of a trailer value `Name <email>`. A value without an
/// address is all name; one that is only `<email>` has an empty name.
pub fn parse_identity(value: &str) -> (&str, &str) {
    let value = value.trim();
    if let Some(open) = value.rfind('<') {
        if let Some(email) = value[open + 1..].strip_suffix('>') {
            return (value[..open].trim(), email.trim());
        }
    }
    (value, "")
}

/// The co-authors of a commit: its trailer values in order, without blanks,
/// repeats (by email, or by name when there is none) and the author.
pub fn distinct_coauthors<'a>(
    values: impl IntoIterator<Item = &'a str>,
    author_email: &str,
) -> Vec<(&'a str, &'a str)> {
    let mut out: Vec<(&str, &str)> = Vec::new();
    for value in values {
        let (name, email) = parse_identity(value);
        if name.is_empty() && email.is_empty() {
            continue;
        }
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        if !email.is_empty() && same(email, author_email) {
            continue;
        }
        let seen = out.iter().any(|&(n, e)| {
            if email.is_empty() && e.is_empty() {
                n == name
            } else {
                same(e, email)
            }
        });
        if !seen {
            out.push((name, email));
        }
    }
    out
}

/// The `Co-authored-by:` values in a full commit message: the lines of its
/// last paragraph (git's trailer block) that start with the key.
pub fn coauthor_values(message: &str) -> Vec<&str> {
    let lines: Vec<&str> = message.trim_end().lines().collect();
    // The subject alone has no trailers.
    let Some(blank) = lines.iter().rposition(|line| line.trim().is_empty()) else {
        return Vec::new();
    };
    lines[blank + 1..]
        .iter()
        .filter_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim()
                .eq_ignore_ascii_case(COAUTHOR_KEY)
                .then_some(value)
        })
        .collect()
}

/// A trailer of a commit message: `key: value`, the value's continuation
/// lines joined with single spaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trailer {
    pub key: String,
    pub value: String,
}

/// A trailer key as git reads one: letters, digits and dashes.
fn trailer_key(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once(':')?;
    let key = key.trim_end();
    let ok = !key.is_empty()
        && !line.starts_with(char::is_whitespace)
        && key.chars().all(|c| c.is_alphanumeric() || c == '-')
        // A bare URL is not a trailer.
        && !value.starts_with("//");
    ok.then_some((key, value.trim()))
}

/// A description (the message after its subject) split into its text and
/// its trailer block: the last paragraph, when every line in it is a
/// `Key: value` trailer or an indented continuation of one. Without such a
/// block the text is the whole description and the list is empty.
pub fn split_trailers(description: &str) -> (&str, Vec<Trailer>) {
    let description = description.trim_end();
    let lines: Vec<&str> = description.lines().collect();
    let start = lines
        .iter()
        .rposition(|line| line.trim().is_empty())
        .map_or(0, |blank| blank + 1);
    let mut trailers: Vec<Trailer> = Vec::new();
    for line in &lines[start..] {
        if let Some((key, value)) = trailer_key(line) {
            trailers.push(Trailer {
                key: key.to_owned(),
                value: value.to_owned(),
            });
        } else if let (true, Some(last)) =
            (line.starts_with(char::is_whitespace), trailers.last_mut())
        {
            last.value = format!("{} {}", last.value, line.trim()).trim().to_owned();
        } else {
            return (description, Vec::new());
        }
    }
    if trailers.is_empty() {
        return (description, Vec::new());
    }
    // The text ends at the newline before the block's first line.
    let cut = match start {
        0 => 0,
        _ => description
            .match_indices('\n')
            .nth(start - 1)
            .map_or(description.len(), |(at, _)| at),
    };
    (description[..cut].trim_end(), trailers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names_and_addresses() {
        assert_eq!(
            parse_identity(" Ada Lovelace <ada@example.com> "),
            ("Ada Lovelace", "ada@example.com")
        );
        assert_eq!(parse_identity("Jérôme <j@ex.fr>"), ("Jérôme", "j@ex.fr"));
        assert_eq!(parse_identity("<bot@example.com>"), ("", "bot@example.com"));
        assert_eq!(parse_identity("Just A Name"), ("Just A Name", ""));
        assert_eq!(parse_identity("Odd <x"), ("Odd <x", ""));
    }

    #[test]
    fn drops_blanks_repeats_and_the_author() {
        let values = [
            "Ada <ADA@example.com>",
            "Ada Again <ada@example.com>",
            "",
            "Me <me@example.com>",
            "Bob",
            "Bob",
            "Carol <carol@example.com>",
        ];
        assert_eq!(
            distinct_coauthors(values, "me@EXAMPLE.com"),
            vec![
                ("Ada", "ADA@example.com"),
                ("Bob", ""),
                ("Carol", "carol@example.com")
            ]
        );
    }

    #[test]
    fn reads_trailers_from_the_last_paragraph_only() {
        let message = "Fix it\n\nCo-authored-by: Not <a@trailer>\nbody\n\nSigned-off-by: Me <me@x>\nco-authored-by: Ada <ada@x>\nCo-Authored-By:Bob <bob@x>\n";
        assert_eq!(
            coauthor_values(message),
            vec![" Ada <ada@x>", "Bob <bob@x>"]
        );
        assert_eq!(
            coauthor_values("Fix\r\n\r\nCo-authored-by: Ada <ada@x>\r\n"),
            vec![" Ada <ada@x>"]
        );
        assert!(coauthor_values("Subject only").is_empty());
        assert!(coauthor_values("Subject\n\nCo-authored-by is mentioned here").is_empty());
    }

    #[test]
    fn splits_the_trailer_block_from_the_text() {
        let (text, trailers) = split_trailers(
            "Why it changed.\n\n- one\n- two\n\nSigned-off-by: Me <me@x>\nFixes: #12\nReviewed-by: Ada\n  Lovelace <ada@x>\n",
        );
        assert_eq!(text, "Why it changed.\n\n- one\n- two");
        let pairs: Vec<(&str, &str)> = trailers
            .iter()
            .map(|t| (t.key.as_str(), t.value.as_str()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("Signed-off-by", "Me <me@x>"),
                ("Fixes", "#12"),
                ("Reviewed-by", "Ada Lovelace <ada@x>")
            ]
        );
    }

    #[test]
    fn keeps_prose_and_lone_trailers() {
        let prose = "Text.\n\nThis line: is prose\nand this one is not a trailer";
        assert_eq!(split_trailers(prose), (prose, Vec::new()));
        let (text, trailers) = split_trailers("Signed-off-by: Me <me@x>");
        assert_eq!(text, "");
        assert_eq!(trailers.len(), 1);
        let (text, trailers) = split_trailers("Body\r\n\r\nLink: https://x.test/a\r\n");
        assert_eq!(
            (text, trailers[0].value.as_str()),
            ("Body", "https://x.test/a")
        );
        assert_eq!(split_trailers(""), ("", Vec::new()));
        let spaced = "Body\n\nKey with space: no";
        assert_eq!(split_trailers(spaced), (spaced, Vec::new()));
        let url = "Body\n\nhttps://x.test/a";
        assert_eq!(split_trailers(url), (url, Vec::new()));
    }
}
