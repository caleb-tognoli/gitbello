//! Repository → Tags…'s reads: the local tags with their messages, and
//! the date and subject of the commits only the remote's tags name.

use std::collections::HashMap;
use std::path::Path;

use super::{unexpected, CliBackend};
use crate::git::{CancelToken, GitError};
use crate::repo::{parse_tags, TagInfo, TAGS_ARGS};

const SUMMARY_ARGS: &[&str] = &[
    "log",
    "--no-walk=unsorted",
    "--ignore-missing",
    "--stdin",
    "-z",
    "--format=%H%x00%ct%x00%s",
];

/// `log -z --format=%H%x00%ct%x00%s` output: `(date, subject)` by commit.
fn parse_summaries(text: &str) -> HashMap<String, (i64, String)> {
    let fields: Vec<&str> = text.split('\0').collect();
    fields
        .chunks(3)
        .filter_map(|f| match f {
            [oid, date, subject] => Some((
                oid.trim_start_matches('\n').to_owned(),
                (date.trim().parse().ok()?, (*subject).to_owned()),
            )),
            _ => None,
        })
        .filter(|(oid, _)| !oid.is_empty())
        .collect()
}

impl CliBackend {
    pub(super) fn tags_impl(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<TagInfo>, GitError> {
        let out = self.read(repo, TAGS_ARGS, cancel)?;
        parse_tags(&out.stdout).map_err(|e| unexpected(TAGS_ARGS, e))
    }

    pub(super) fn commit_summaries_impl(
        &self,
        repo: &Path,
        oids: &[String],
        cancel: &CancelToken,
    ) -> Result<HashMap<String, (i64, String)>, GitError> {
        if oids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut input = oids.join("\n");
        input.push('\n');
        let out = self
            .runner
            .read(repo)
            .args(SUMMARY_ARGS)
            .stdin(input)
            .cancel_token(cancel)
            .run()?;
        Ok(parse_summaries(&out.stdout_text()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_read_date_and_subject() {
        let text = "aaa\x001700000000\x00First\x00\nbbb\x001700000001\x00Second: x\x00";
        let read = parse_summaries(text);
        assert_eq!(read["aaa"], (1_700_000_000, "First".to_owned()));
        assert_eq!(read["bbb"], (1_700_000_001, "Second: x".to_owned()));
        assert!(parse_summaries("").is_empty());
    }
}
