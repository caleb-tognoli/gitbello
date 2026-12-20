//! Commit groups as they are saved per worktree (`commit_groups` in
//! `repos.toml`, beside the unsent message): the groups' messages, each
//! file's picks and the keys of split files, with the HEAD and index blobs
//! they were seen with, so the next session reconciles them as a live one
//! would.

use std::collections::HashMap;
use std::path::PathBuf;

use toml::{Table, Value};

use super::{Group, Known};
use crate::changes::{Entry, FilePick, LineKey, Selection};

/// What a worktree's commit groups need to come back (see
/// [`Selection::saved_groups`], [`Selection::restore_groups`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedGroups {
    /// HEAD the line keys anchor to.
    pub head: Option<String>,
    /// The selected group's position.
    pub selected: usize,
    /// Each group's `(summary, body)`, in order.
    pub groups: Vec<(String, String)>,
    /// Files some group holds something of, by path.
    pub files: Vec<SavedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedFile {
    pub path: PathBuf,
    /// Its index blob when saved.
    pub index: Option<String>,
    /// One pick per group.
    pub picks: Vec<SavedPick>,
    /// The keys of its diff, in diff order, when it is split.
    pub keys: Vec<LineKey>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedPick {
    Excluded,
    Included,
    AsStaged,
    /// Indices into [`SavedFile::keys`].
    Lines(Vec<u32>),
}

impl Selection {
    /// The groups to save, `None` with a single group (nothing is saved
    /// then; the commit draft keeps the message).
    pub fn saved_groups(&self) -> Option<SavedGroups> {
        if !self.has_groups() {
            return None;
        }
        let mut files: Vec<SavedFile> = self
            .files
            .iter()
            .filter(|(_, e)| e.picks.iter().any(|p| *p != FilePick::Excluded))
            .map(|(path, entry)| saved_file(path.clone(), entry))
            .collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Some(SavedGroups {
            head: self.head.clone(),
            selected: self.active,
            groups: self
                .groups
                .iter()
                .map(|g| (g.summary.clone(), g.body.clone()))
                .collect(),
            files,
        })
    }

    /// Puts back saved groups (fewer than two do nothing). Files saved with
    /// a different number of picks are left out; every other file becomes
    /// ungrouped at the next status, and split files are checked against
    /// their diffs as if edited ([`Selection::reconcile_file`]). Returns
    /// whether it restored.
    pub fn restore_groups(&mut self, saved: &SavedGroups) -> bool {
        let count = saved.groups.len();
        if count < 2 {
            return false;
        }
        self.groups = saved
            .groups
            .iter()
            .zip(1..)
            .map(|((summary, body), id)| Group {
                id,
                summary: summary.clone(),
                body: body.clone(),
            })
            .collect();
        self.next_id = count as u64 + 1;
        self.active = saved.selected.min(count - 1);
        self.head = saved.head.clone();
        self.seeded = true;
        self.files = saved
            .files
            .iter()
            .filter(|f| f.picks.len() == count)
            .map(|file| (file.path.clone(), restored_entry(file, &saved.head)))
            .collect();
        true
    }
}

fn saved_file(path: PathBuf, entry: &Entry) -> SavedFile {
    let split = entry.picks.iter().any(|p| matches!(p, FilePick::Lines(_)));
    let keys: Vec<LineKey> = match (&entry.known, split) {
        (Some(known), true) => known.keys.clone(),
        (None, true) => {
            let mut keys: Vec<LineKey> = entry
                .picks
                .iter()
                .filter_map(|p| match p {
                    FilePick::Lines(keys) => Some(keys.iter().cloned()),
                    _ => None,
                })
                .flatten()
                .collect();
            keys.sort();
            keys
        }
        _ => Vec::new(),
    };
    let index: HashMap<&LineKey, u32> = keys.iter().zip(0..).collect();
    let picks = entry
        .picks
        .iter()
        .map(|pick| match pick {
            FilePick::Excluded => SavedPick::Excluded,
            FilePick::Included => SavedPick::Included,
            FilePick::AsStaged => SavedPick::AsStaged,
            FilePick::Lines(held) => {
                SavedPick::Lines(held.iter().filter_map(|k| index.get(k).copied()).collect())
            }
        })
        .collect();
    SavedFile {
        path,
        index: entry.seen_index.clone(),
        picks,
        keys,
    }
}

fn restored_entry(file: &SavedFile, head: &Option<String>) -> Entry {
    let picks: Vec<FilePick> = file
        .picks
        .iter()
        .map(|pick| match pick {
            SavedPick::Excluded => FilePick::Excluded,
            SavedPick::Included => FilePick::Included,
            SavedPick::AsStaged => FilePick::AsStaged,
            SavedPick::Lines(indices) => {
                let mut keys: Vec<LineKey> = indices
                    .iter()
                    .filter_map(|&i| file.keys.get(i as usize).cloned())
                    .collect();
                keys.sort();
                keys.dedup();
                if keys.is_empty() {
                    FilePick::Excluded
                } else {
                    FilePick::Lines(keys)
                }
            }
        })
        .collect();
    let split = picks.iter().any(|p| matches!(p, FilePick::Lines(_)));
    let mut entry = Entry::new(picks, file.index.clone());
    if split {
        entry.known = Some(Known {
            head: head.clone(),
            keys: file.keys.clone(),
            stamp: None,
        });
    }
    entry
}

impl SavedGroups {
    /// As a `repos.toml` table.
    pub fn to_table(&self) -> Table {
        let mut table = Table::new();
        if let Some(head) = &self.head {
            table.insert("head".into(), Value::String(head.clone()));
        }
        table.insert("selected".into(), Value::Integer(self.selected as i64));
        let groups = self
            .groups
            .iter()
            .map(|(summary, body)| {
                let mut group = Table::new();
                group.insert("summary".into(), Value::String(summary.clone()));
                group.insert("body".into(), Value::String(body.clone()));
                Value::Table(group)
            })
            .collect();
        table.insert("groups".into(), Value::Array(groups));
        let files = self
            .files
            .iter()
            .map(|file| {
                let mut entry = Table::new();
                let path = file.path.to_string_lossy().replace('\\', "/");
                entry.insert("path".into(), Value::String(path));
                if let Some(index) = &file.index {
                    entry.insert("index".into(), Value::String(index.clone()));
                }
                let picks = file
                    .picks
                    .iter()
                    .map(|p| Value::String(pick_text(p)))
                    .collect();
                entry.insert("picks".into(), Value::Array(picks));
                if !file.keys.is_empty() {
                    let keys = file
                        .keys
                        .iter()
                        .map(|k| Value::String(key_text(k)))
                        .collect();
                    entry.insert("keys".into(), Value::Array(keys));
                }
                Value::Table(entry)
            })
            .collect();
        table.insert("files".into(), Value::Array(files));
        table
    }

    /// Reads [`Self::to_table`]'s table; parts it cannot read are left out.
    pub fn from_table(table: &Table) -> Self {
        let text = |t: &Table, name: &str| t.get(name).and_then(Value::as_str).map(str::to_owned);
        let tables = |name: &str| {
            table
                .get(name)
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(Value::as_table).collect::<Vec<_>>())
                .unwrap_or_default()
        };
        let groups = tables("groups")
            .into_iter()
            .map(|g| {
                (
                    text(g, "summary").unwrap_or_default(),
                    text(g, "body").unwrap_or_default(),
                )
            })
            .collect();
        let files = tables("files")
            .into_iter()
            .filter_map(|f| {
                let strings = |name: &str| -> Vec<&str> {
                    f.get(name)
                        .and_then(Value::as_array)
                        .map(|items| items.iter().filter_map(Value::as_str).collect())
                        .unwrap_or_default()
                };
                let keys: Option<Vec<LineKey>> =
                    strings("keys").into_iter().map(parse_key).collect();
                let picks: Option<Vec<SavedPick>> =
                    strings("picks").into_iter().map(parse_pick).collect();
                Some(SavedFile {
                    path: PathBuf::from(text(f, "path")?),
                    index: text(f, "index"),
                    picks: picks?,
                    keys: keys?,
                })
            })
            .collect();
        Self {
            head: text(table, "head"),
            selected: table
                .get("selected")
                .and_then(Value::as_integer)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(0),
            groups,
            files,
        }
    }
}

/// `none`, `whole`, `staged` or `lines 0-3,7`.
fn pick_text(pick: &SavedPick) -> String {
    match pick {
        SavedPick::Excluded => "none".into(),
        SavedPick::Included => "whole".into(),
        SavedPick::AsStaged => "staged".into(),
        SavedPick::Lines(indices) => {
            let mut sorted = indices.clone();
            sorted.sort_unstable();
            let mut runs: Vec<String> = Vec::new();
            let mut i = 0;
            while i < sorted.len() {
                let start = sorted[i];
                let mut end = start;
                while i + 1 < sorted.len() && sorted[i + 1] == end + 1 {
                    i += 1;
                    end = sorted[i];
                }
                runs.push(if start == end {
                    start.to_string()
                } else {
                    format!("{start}-{end}")
                });
                i += 1;
            }
            format!("lines {}", runs.join(","))
        }
    }
}

fn parse_pick(text: &str) -> Option<SavedPick> {
    Some(match text {
        "none" => SavedPick::Excluded,
        "whole" => SavedPick::Included,
        "staged" => SavedPick::AsStaged,
        _ => {
            let runs = text.strip_prefix("lines ")?;
            let mut indices = Vec::new();
            for run in runs.split(',') {
                match run.split_once('-') {
                    Some((a, b)) => indices.extend(a.parse::<u32>().ok()?..=b.parse::<u32>().ok()?),
                    None => indices.push(run.parse().ok()?),
                }
            }
            SavedPick::Lines(indices)
        }
    })
}

/// `+12 0 utext` (an added line after HEAD's line 12, the first with that
/// text there) or `-3 0 x<hex>` for text that is not UTF-8.
fn key_text(key: &LineKey) -> String {
    let sign = if key.added { '+' } else { '-' };
    let text = match std::str::from_utf8(&key.text) {
        Ok(text) => format!("u{text}"),
        Err(_) => {
            let hex: String = key.text.iter().map(|b| format!("{b:02x}")).collect();
            format!("x{hex}")
        }
    };
    format!("{sign}{} {} {text}", key.old_line, key.nth)
}

fn parse_key(text: &str) -> Option<LineKey> {
    let added = match text.as_bytes().first()? {
        b'+' => true,
        b'-' => false,
        _ => return None,
    };
    let mut parts = text[1..].splitn(3, ' ');
    let old_line = parts.next()?.parse().ok()?;
    let nth = parts.next()?.parse().ok()?;
    let rest = parts.next()?;
    let bytes: Vec<u8> = if let Some(text) = rest.strip_prefix('u') {
        text.as_bytes().to_vec()
    } else {
        let hex = rest.strip_prefix('x')?;
        if hex.len() % 2 != 0 {
            return None;
        }
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
            .collect::<Option<_>>()?
    };
    Some(LineKey {
        added,
        old_line,
        nth,
        text: bytes.into(),
    })
}
