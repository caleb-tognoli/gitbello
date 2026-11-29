//! The commit message template (`commit.template`), as `git commit` shows
//! it: the file without its comment lines, cleaned the way git's
//! `--cleanup=strip` cleans a message (UX.md, Changes).

/// Template files larger than this are ignored.
pub const TEMPLATE_LIMIT: usize = 64 * 1024;

/// The comment character when `core.commentChar` is unset or `auto` (git
/// then picks one the message does not use; a template starts empty).
pub const DEFAULT_COMMENT: &str = "#";

/// `text` without the lines starting with `comment`, trailing spaces,
/// leading and trailing blank lines and runs of blank lines; `None` when
/// nothing is left. A BOM and CRLF line endings are dropped.
pub fn clean_template(text: &str, comment: &str) -> Option<String> {
    let comment = match comment.trim() {
        "" | "auto" => DEFAULT_COMMENT,
        other => other,
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines: Vec<&str> = Vec::new();
    for line in text.lines() {
        if line.starts_with(comment) {
            continue;
        }
        let line = line.trim_end();
        if line.is_empty() && lines.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        lines.push(line);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_comments_and_blank_runs() {
        let text = "# Write a summary\n\nPROJ-: \n\n\n# Why?\nWhy:\n\n\nRefs:  \n# end\n\n";
        assert_eq!(
            clean_template(text, "").as_deref(),
            Some("PROJ-:\n\nWhy:\n\nRefs:")
        );
    }

    #[test]
    fn honours_the_comment_character_and_crlf() {
        let text = "\u{feff}; comment\r\n# kept\r\nBody\r\n";
        assert_eq!(clean_template(text, ";").as_deref(), Some("# kept\nBody"));
        assert_eq!(
            clean_template(text, "auto").as_deref(),
            Some("; comment\nBody")
        );
    }

    #[test]
    fn a_template_of_comments_is_empty() {
        assert_eq!(clean_template("# only\n#  comments\n\n", "#"), None);
        assert_eq!(clean_template("", "#"), None);
    }
}
