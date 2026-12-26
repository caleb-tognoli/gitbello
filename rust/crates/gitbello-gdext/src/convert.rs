//! Core models to Godot dictionaries and arrays. Conversion only.

use std::ops::Range;
use std::path::{Path, PathBuf};

use gitbello_core::action_log::clean_output;
use gitbello_core::askpass::{PromptKind, PromptRequest};
use gitbello_core::backend::FoundCommit;
use gitbello_core::blame::BlameLoad;
use gitbello_core::changes::{change_code, is_conflicted, FilePick};
use gitbello_core::compare::{
    CompareCommit, CompareFile, CompareMode, CompareSide, OnlyOn, RecentComparison, ResolvedSide,
};
use gitbello_core::diff::encoding::{BomChange, Encoding};
use gitbello_core::diff::eol::{FinalNewline, Marker};
use gitbello_core::diff::find::{line_body, FindQuery};
use gitbello_core::diff::image::{ImageSides, SideImage};
use gitbello_core::diff::markdown::{
    self, BlockKind, Content, LinkTarget, ListMarker, MarkdownDiff, PreviewLayout, PreviewRow,
};
use gitbello_core::diff::{
    changed_ranges, cut_text, display_text, part_of, shown,
    viewer::{self, Offered},
    DiffContent, DiffKind, FileDiff, LayoutRow, LineKind, CUT_CHARS, TAB_WIDTH, WHOLE_COLUMNS,
};
use gitbello_core::file_history::FileVersion;
use gitbello_core::file_tree::{FileTree, TreeFolder};
use gitbello_core::files_view::changes::{ChangeKind, NoMarks, TextChanges};
use gitbello_core::files_view::open_file::{OpenKind, ReadOnly};
use gitbello_core::files_view::tabs::TabId;
use gitbello_core::files_view::version::Version;
use gitbello_core::folded::{FoldGroup, FoldedGroup};
use gitbello_core::git::{GitError, GitErrorKind};
use gitbello_core::highlight::{DiffStates, LineState, Syntax, TokenKind, MAX_LEXED_CHARS};
use gitbello_core::ignore::{
    IgnoreLine, IgnorePreview, IgnoreRule, IgnoreRules, IgnoreTarget, Suggestion,
};
use gitbello_core::merge::{
    ConflictFile, ConflictKind, ConflictRow, ConflictRowKind, MergePreview, PickCheck,
    PreviewCommit, PreviewConflict, RebaseCheck, RebaseStop,
};
use gitbello_core::open_request::OpenRequest;
use gitbello_core::range_diff::{PairKind, VersionPair};
use gitbello_core::repo::{
    Change, CommitDetails, CommitFile, Conflict, FileChange, FileState, Head, Operation, Ref,
    RefKind, RepoStatus, Shelf, ShelfFile, StashEntry, Worktree,
};
use gitbello_core::runtime::ReplaceSummary;
use gitbello_core::runtime::{
    BlameState, CleanupRow, CompareState, ConflictState, DiffState, FileHistoryState,
    FileSelection, FilesView, InTheWay, RepoSearch, RepoState, SearchRow, TagRow, WorkingVersion,
    WriteReach,
};
use gitbello_core::search::{display_ranges, PreviewLoad, SearchLoad};
use gitbello_core::search_files::{preview_replace, ReplacePreview, ReplaceScope};
use gitbello_core::sidebar::{operation_label, Badge, BranchNode, LabelKind, RefLabel};
use gitbello_core::worktrees::{CleanupReason, FinishedWorktree};
use godot::prelude::*;

pub fn gstr(text: &str) -> GString {
    GString::from(text)
}

pub fn path_str(path: &Path) -> GString {
    GString::from(path.to_string_lossy().as_ref())
}

pub fn to_i64(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// Apply patch's form (`RepoSession.patch_check`): `{sources, format
/// (diff|mailbox), commits: [{subject, author}], files: [{path, old_path,
/// code (A, D, M, R, C), added, removed, binary, failure, conflict}],
/// clean, applies, three_way, error, commits_block (""|staged|edited),
/// edited}`. A file's `failure` is why `git apply --check` refused it
/// (`does_not_apply`, `exists`, `missing`, `index`, or git's words; "" when
/// it applies) and `conflict` whether a 3-way apply leaves it conflicted;
/// `three_way` is true when the patch only applies 3-way; `edited` lists
/// the uncommitted files that block commits.
pub fn patch_check(
    check: &gitbello_core::apply_patch::PatchCheck,
    block: Option<&gitbello_core::apply_patch::CommitsBlock>,
) -> VarDictionary {
    use gitbello_core::apply_patch::{CommitsBlock, PatchFailure, PatchFileChange, PatchFormat};
    let failure_id = |path: &Path| -> String {
        let failure = check.check.failing.iter().find(|(p, _)| p == path);
        match failure.map(|(_, f)| f) {
            None => String::new(),
            Some(PatchFailure::DoesNotApply) => "does_not_apply".to_owned(),
            Some(PatchFailure::AlreadyExists) => "exists".to_owned(),
            Some(PatchFailure::Missing) => "missing".to_owned(),
            Some(PatchFailure::DiffersFromIndex) => "index".to_owned(),
            Some(PatchFailure::Other(text)) => text.clone(),
        }
    };
    let conflicts = check.check.three_way.as_deref().unwrap_or_default();
    let mut files: Array<VarDictionary> = Array::new();
    for file in &check.patch.files {
        let code = match file.change {
            PatchFileChange::Added => "A",
            PatchFileChange::Deleted => "D",
            PatchFileChange::Modified => "M",
            PatchFileChange::Renamed => "R",
            PatchFileChange::Copied => "C",
        };
        let old = file.old_path.as_deref();
        let mut failure = failure_id(&file.path);
        if failure.is_empty() {
            failure = old.map(failure_id).unwrap_or_default();
        }
        files.push(&vdict! {
            "path" => &path_str(&file.path),
            "old_path" => &old.map(path_str).unwrap_or_default(),
            "code" => code,
            "added" => i64::from(file.added),
            "removed" => i64::from(file.removed),
            "binary" => file.binary,
            "failure" => &gstr(&failure),
            "conflict" => conflicts.contains(&file.path),
        });
    }
    let mut commits: Array<VarDictionary> = Array::new();
    for commit in &check.patch.commits {
        commits.push(&vdict! {
            "subject" => &gstr(&commit.subject),
            "author" => &gstr(&commit.author),
        });
    }
    let sources: PackedStringArray = check.sources.iter().map(|p| path_str(p)).collect();
    let (block_id, edited): (&str, PackedStringArray) = match block {
        None => ("", PackedStringArray::new()),
        Some(CommitsBlock::StagedChanges) => ("staged", PackedStringArray::new()),
        Some(CommitsBlock::EditedFiles(paths)) => {
            ("edited", paths.iter().map(|p| path_str(p)).collect())
        }
    };
    let format = match check.patch.format {
        PatchFormat::Diff => "diff",
        PatchFormat::Mailbox => "mailbox",
    };
    vdict! {
        "sources" => &sources,
        "format" => format,
        "commits" => &commits,
        "files" => &files,
        "clean" => check.check.is_clean(),
        "applies" => check.check.applies(),
        "three_way" => !check.check.is_clean() && check.check.three_way.is_some(),
        "error" => &gstr(check.check.error.as_deref().unwrap_or_default()),
        "commits_block" => block_id,
        "edited" => &edited,
    }
}

/// Stable snake_case id for an error kind, for GDScript to match on.
pub fn error_kind_id(kind: GitErrorKind) -> &'static str {
    kind.id()
}

/// A row of Clean up (`RepoSession::cleanup_rows`).
pub fn cleanup_row_dict(row: &CleanupRow) -> VarDictionary {
    let mut shelves: Array<VarDictionary> = Array::new();
    for shelf in &row.shelves {
        shelves.push(&vdict! {
            "oid" => &gstr(&shelf.oid),
            "name" => &gstr(&shelf.name),
            "files" => to_i64(shelf.files),
            "auto" => shelf.auto,
            "on" => shelf.on,
        });
    }
    let mut out = vdict! {
        "section" => row.section.id(),
        "why" => row.why.id(),
        "since" => row.since.unwrap_or(0),
        "shelves" => &shelves,
    };
    if let Some(branch) = &row.branch {
        out.set(
            "branch",
            &vdict! {
                "name" => &gstr(&branch.name),
                "not_in_base" => i64::from(branch.not_in_base),
                "on" => branch.on,
            },
        );
    }
    if let Some(folder) = &row.folder {
        out.set(
            "folder",
            &vdict! {
                "path" => &path_str(&folder.path),
                "missing" => folder.missing,
                "changed" => to_i64(folder.changed),
                "conflicts" => to_i64(folder.conflicts),
                "locked" => folder.locked,
                "on" => folder.on,
            },
        );
    }
    if let Some(remote) = &row.remote {
        out.set(
            "remote",
            &vdict! {
                "name" => &gstr(&remote.branch.short_name()),
                "extra" => i64::from(remote.extra),
                "on" => remote.on,
            },
        );
    }
    out
}

/// `{kind, title, message, command, stderr, exit_code, host}`; `message` is
/// the first `fatal:` or `error:` line of stderr (else its first line that
/// is not a hint or progress), `title` the human-readable kind, `host` the
/// remote host stderr names (`GitError::remote_host`), else "". `stderr` is
/// what a terminal would show: no redrawn progress lines.
pub fn error_dict(error: &GitError) -> VarDictionary {
    let lines = || {
        error
            .stderr
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
    };
    let message = lines()
        .find_map(|l| {
            l.strip_prefix("fatal: ")
                .or_else(|| l.strip_prefix("error: "))
        })
        .or_else(|| {
            lines().find(|l| {
                !["hint:", "remote:", "To ", "From "]
                    .iter()
                    .any(|p| l.starts_with(p))
            })
        })
        .unwrap_or_default();
    vdict! {
        "kind" => error_kind_id(error.kind),
        "title" => &gstr(&error.kind.to_string()),
        "message" => &gstr(message),
        "command" => &gstr(&error.command),
        "stderr" => &gstr(&clean_output(&error.stderr)),
        "exit_code" => error.exit_code.map_or(-1, i64::from),
        "host" => &gstr(&error.remote_host().unwrap_or_default()),
    }
}

/// `AppCore::take_open_requests`' entries.
pub fn open_request_dict(request: &OpenRequest) -> VarDictionary {
    match request {
        OpenRequest::Focus => vdict! { "kind" => "focus" },
        OpenRequest::Repo { repo } => vdict! { "kind" => "repo", "repo" => &gstr(repo) },
        OpenRequest::File { repo, file, line } => vdict! {
            "kind" => "file",
            "repo" => &gstr(repo),
            "file" => &gstr(file),
            "line" => i64::from(*line),
        },
        OpenRequest::History { repo, file } => vdict! {
            "kind" => "history",
            "repo" => &gstr(repo),
            "file" => &gstr(file),
        },
        OpenRequest::Blame { repo, file, line } => vdict! {
            "kind" => "blame",
            "repo" => &gstr(repo),
            "file" => &gstr(file),
            "line" => i64::from(*line),
        },
        OpenRequest::Compare {
            repo,
            left,
            right,
            mode,
        } => vdict! {
            "kind" => "compare",
            "repo" => &gstr(repo),
            "left" => &gstr(left),
            "right" => &gstr(right.as_deref().unwrap_or_default()),
            "mode" => mode.map_or("", CompareMode::id),
        },
    }
}

/// A sign-in or passphrase prompt for the dialog: `{id, job, job_label, repo, kind,
/// text, retry}` and the kind's own fields (`url`, `host`, `user`, `key`,
/// `label`, `key_type`, `fingerprint`; "" when it has none). `kind` is one
/// of `username`, `password`, `passphrase`, `ssh_password`, `code`,
/// `host_key`, `other`. `text` is untrusted: show it as plain text.
pub fn prompt_dict(prompt: &PromptRequest) -> VarDictionary {
    let mut dict = vdict! {
        "id" => i64::try_from(prompt.id).unwrap_or(i64::MAX),
        "job" => prompt.job.map_or(-1, |job| i64::try_from(job).unwrap_or(i64::MAX)),
        "job_label" => &gstr(&prompt.label),
        "repo" => &prompt.repo.as_deref().map(path_str).unwrap_or_default(),
        "text" => &gstr(&prompt.text),
        "retry" => prompt.retry,
    };
    let (kind, fields): (&str, Vec<(&str, &str)>) = match &prompt.kind {
        PromptKind::Username { url, host } => ("username", vec![("url", url), ("host", host)]),
        PromptKind::Password { url, host, user } => (
            "password",
            vec![("url", url), ("host", host), ("user", user)],
        ),
        PromptKind::Passphrase { key } => (
            "passphrase",
            vec![("key", key.as_deref().unwrap_or_default())],
        ),
        PromptKind::SshPassword { user, host } => {
            ("ssh_password", vec![("host", host), ("user", user)])
        }
        PromptKind::Code { user, host, label } => (
            "code",
            vec![("host", host), ("user", user), ("label", label)],
        ),
        PromptKind::HostKey {
            host,
            key_type,
            fingerprint,
        } => (
            "host_key",
            vec![
                ("host", host),
                ("key_type", key_type),
                ("fingerprint", fingerprint),
            ],
        ),
        PromptKind::Other => ("other", Vec::new()),
    };
    dict.set("kind", kind);
    for key in [
        "url",
        "host",
        "user",
        "key",
        "label",
        "key_type",
        "fingerprint",
    ] {
        let value = fields
            .iter()
            .find(|(k, _)| *k == key)
            .map_or("", |(_, v)| v);
        dict.set(key, &gstr(value));
    }
    dict
}

pub fn badge_dict(badge: &Badge) -> VarDictionary {
    vdict! {
        "changed" => to_i64(badge.changed),
        "conflicts" => to_i64(badge.conflicts),
        "ahead" => i64::from(badge.ahead),
        "behind" => i64::from(badge.behind),
        "unpublished" => badge.unpublished,
        "operation" => &gstr(badge.operation.map_or("", operation_label)),
        "head" => &gstr(&badge.head),
        "summary" => &gstr(&badge.summary()),
    }
}

/// What a fast-forward did: `{moved: [{branch, upstream, worktree}],
/// skipped: [{branch, worktree, reason, operation, text}]}` (`worktree` ""
/// when checked out nowhere; `reason` `not_behind`, `operation`,
/// `local_changes` or `failed`, with `operation` its id and `text` git's
/// message).
pub fn fast_forward_result(result: &gitbello_core::runtime::FastForwardResult) -> VarDictionary {
    use gitbello_core::runtime::SkipReason;
    let worktree =
        |w: &Option<std::path::PathBuf>| w.as_deref().map_or_else(GString::new, path_str);
    let mut moved: Array<VarDictionary> = Array::new();
    for m in &result.moved {
        moved.push(&vdict! {
            "branch" => &gstr(&m.branch),
            "upstream" => &gstr(&m.upstream),
            "worktree" => &worktree(&m.worktree),
        });
    }
    let mut skipped: Array<VarDictionary> = Array::new();
    for s in &result.skipped {
        let (operation, text) = match &s.reason {
            SkipReason::Operation(op) => (operation_id(Some(*op)), ""),
            SkipReason::Failed(text) => ("", text.as_str()),
            _ => ("", ""),
        };
        skipped.push(&vdict! {
            "branch" => &gstr(&s.branch),
            "worktree" => &worktree(&s.worktree),
            "reason" => &gstr(s.reason.id()),
            "operation" => &gstr(operation),
            "text" => &gstr(text),
        });
    }
    vdict! { "moved" => &moved, "skipped" => &skipped }
}

pub fn operation_id(operation: Option<Operation>) -> &'static str {
    match operation {
        None => "",
        Some(Operation::Merge) => "merge",
        Some(Operation::CherryPick) => "cherry_pick",
        Some(Operation::Revert) => "revert",
        Some(Operation::Rebase { .. }) => "rebase",
        Some(Operation::ApplyMailbox) => "am",
        Some(Operation::Bisect) => "bisect",
    }
}

fn change_id(change: Change) -> &'static str {
    match change {
        Change::Unmodified => "",
        Change::Modified => "modified",
        Change::TypeChanged => "typechange",
        Change::Added => "added",
        Change::Deleted => "deleted",
        Change::Renamed => "renamed",
        Change::Copied => "copied",
    }
}

/// The status letter the file lists show: `M`, `A`, `D`, `R`, `C`, `T`.
fn change_letter(change: Change) -> &'static str {
    match change {
        Change::Modified => "M",
        Change::Added => "A",
        Change::Deleted => "D",
        Change::Renamed => "R",
        Change::Copied => "C",
        Change::TypeChanged => "T",
        Change::Unmodified => "",
    }
}

fn conflict_id(conflict: Conflict) -> &'static str {
    match conflict {
        Conflict::BothDeleted => "both_deleted",
        Conflict::AddedByUs => "added_by_us",
        Conflict::DeletedByThem => "deleted_by_them",
        Conflict::AddedByThem => "added_by_them",
        Conflict::DeletedByUs => "deleted_by_us",
        Conflict::BothAdded => "both_added",
        Conflict::BothModified => "both_modified",
    }
}

fn change_dict(change: &FileChange) -> VarDictionary {
    let (index, worktree, conflict) = match change.state {
        FileState::Tracked { index, worktree } => (change_id(index), change_id(worktree), ""),
        FileState::Unmerged(c) => ("", "", conflict_id(c)),
        FileState::Untracked => ("", "untracked", ""),
        FileState::Ignored => ("", "ignored", ""),
    };
    vdict! {
        "path" => &path_str(&change.path),
        "original_path" => &change.original_path.as_deref().map_or_else(GString::new, path_str),
        "index" => index,
        "worktree" => worktree,
        "conflict" => conflict,
        "staged" => change.is_staged(),
        "unstaged" => change.is_unstaged(),
        "submodule" => change.submodule,
    }
}

pub fn status_dict(status: &RepoStatus) -> VarDictionary {
    let (head, detached) = match &status.head {
        Head::Branch(name) => (name.as_str(), false),
        Head::Detached => ("", true),
        Head::Unknown => ("", false),
    };
    let mut changes = Array::<VarDictionary>::new();
    for change in status
        .changes
        .iter()
        .filter(|c| c.state != FileState::Ignored)
    {
        changes.push(&change_dict(change));
    }
    vdict! {
        "head" => head,
        "detached" => detached,
        "oid" => &gstr(status.oid.as_deref().unwrap_or_default()),
        "upstream" => &gstr(status.upstream.as_deref().unwrap_or_default()),
        "ahead" => i64::from(status.ahead),
        "behind" => i64::from(status.behind),
        "stash_count" => i64::from(status.stash_count),
        "changes" => &changes,
    }
}

fn ref_dict(r: &Ref) -> VarDictionary {
    let upstream = r
        .upstream
        .as_deref()
        .map(|u| u.strip_prefix("refs/remotes/").unwrap_or(u))
        .unwrap_or_default();
    vdict! {
        "name" => &gstr(&r.name),
        "short_name" => &gstr(&r.short_name),
        "commit" => &gstr(r.commit()),
        "is_head" => r.is_head,
        "upstream" => &gstr(upstream),
        "ahead" => i64::from(r.tracking.ahead),
        "behind" => i64::from(r.tracking.behind),
        "gone" => r.tracking.gone,
        "worktree" => &r.worktree.as_deref().map_or_else(GString::new, path_str),
        "committed_at" => r.committed_at.unwrap_or(0),
        "checked_out_at" => r.checked_out_at.unwrap_or(0),
    }
}

/// Nested `{name, ref, children}` dictionaries; `ref` is the ref's dictionary
/// (see [`ref_dict`]) for branches and empty for folders.
pub fn branch_tree(nodes: &[BranchNode], refs: &[Ref]) -> Array<VarDictionary> {
    let mut out = Array::new();
    for node in nodes {
        let r = node
            .ref_name
            .as_deref()
            .and_then(|name| refs.iter().find(|r| r.name == name))
            .map(ref_dict)
            .unwrap_or_default();
        out.push(&vdict! {
            "name" => &gstr(&node.name),
            "ref" => &r,
            "children" => &branch_tree(&node.children, refs),
        });
    }
    out
}

/// Local and remote branches as [`ref_dict`]s plus `kind` (`branch` or
/// `remote`), locals first; symbolic refs such as `origin/HEAD` are left out.
pub fn branch_refs(refs: &[Ref]) -> Array<VarDictionary> {
    let mut out = Array::new();
    for kind in ["branch", "remote"] {
        for r in refs.iter().filter(|r| r.symref_target.is_none()) {
            let matches = match r.kind {
                RefKind::Branch => kind == "branch",
                RefKind::RemoteBranch { .. } => kind == "remote",
                _ => false,
            };
            if matches {
                let mut dict = ref_dict(r);
                dict.set("kind", kind);
                out.push(&dict);
            }
        }
    }
    out
}

pub fn tags(refs: &[Ref]) -> Array<VarDictionary> {
    let mut out = Array::new();
    let mut tags: Vec<&Ref> = refs.iter().filter(|r| r.kind == RefKind::Tag).collect();
    tags.sort_by(|a, b| b.short_name.cmp(&a.short_name));
    for tag in tags {
        out.push(&vdict! {
            "name" => &gstr(&tag.short_name),
            "commit" => &gstr(tag.commit()),
            "annotated" => tag.peeled.is_some(),
        });
    }
    out
}

/// A row of Repository → Tags…: `{name, commit, annotated, time (Unix
/// seconds, 0 when not known), subject, tagger, state}`; `state` is
/// `unknown`, `pushed`, `local`, `differs` or `remote`.
pub fn tag_row(row: &TagRow) -> VarDictionary {
    vdict! {
        "name" => &gstr(&row.name),
        "commit" => &gstr(&row.commit),
        "annotated" => row.annotated,
        "time" => row.date.unwrap_or(0),
        "subject" => &gstr(&row.subject),
        "tagger" => &gstr(&row.tagger),
        "state" => &gstr(row.state.as_str()),
    }
}

pub fn stashes(entries: &[StashEntry]) -> Array<VarDictionary> {
    let mut out = Array::new();
    for s in entries {
        out.push(&vdict! {
            "index" => to_i64(s.index),
            "message" => &gstr(&s.message),
            "branch" => &gstr(s.branch.as_deref().unwrap_or_default()),
            "time" => s.time,
            "oid" => &gstr(&s.oid),
        });
    }
    out
}

/// Shelf rows: `{oid, branch, name, auto, made_here, time, files,
/// branch_exists, base, base_subject}` (`files` -1 while not counted;
/// `base` the commit it was made on, `base_subject` its subject or "").
pub fn shelves(list: &[Shelf]) -> Array<VarDictionary> {
    let mut out = Array::new();
    for s in list {
        out.push(&vdict! {
            "oid" => &gstr(&s.oid),
            "branch" => &gstr(s.branch.as_deref().unwrap_or_default()),
            "name" => &gstr(&s.name),
            "auto" => s.auto,
            "made_here" => s.made_here,
            "time" => s.time,
            "files" => s.files.map_or(-1, |n| i64::try_from(n).unwrap_or(i64::MAX)),
            "branch_exists" => s.branch_exists,
            "base" => &gstr(&s.base),
            "base_subject" => &gstr(&s.base_subject),
        });
    }
    out
}

/// A shelf's files: `{path, original_path, code, untracked}`.
pub fn shelf_files(files: &[ShelfFile]) -> Array<VarDictionary> {
    let mut out = Array::new();
    for f in files {
        out.push(&shelf_file(f));
    }
    out
}

/// A shelf's file: `{path, original_path, code, untracked}`.
pub fn shelf_file(f: &ShelfFile) -> VarDictionary {
    let code = match f.change {
        _ if f.untracked => "?",
        Change::Unmodified => "M",
        change => change_letter(change),
    };
    vdict! {
        "path" => &path_str(&f.path),
        "original_path" => &f.original_path.as_deref().map_or_else(GString::new, path_str),
        "code" => code,
        "untracked" => f.untracked,
    }
}

/// A folder row of a file list in tree mode: `{kind: "folder", block,
/// path, name, depth, open, count}` (`block`: `conflicts`, `files`,
/// `group:<name>` or `ignored`; `path` the deepest folder's, `/`-separated;
/// `name` the folders the row shows, `a/b` for a compacted chain; `count`
/// the files under it).
pub fn tree_folder_row(folder: &TreeFolder) -> VarDictionary {
    vdict! {
        "kind" => "folder",
        "block" => &gstr(&folder.block.id()),
        "path" => &gstr(&folder.path),
        "name" => &gstr(&folder.name),
        "depth" => to_i64(folder.depth),
        "open" => folder.open,
        "count" => to_i64(folder.items.len()),
    }
}

/// Adds a file row's tree keys: `depth` (0 in a flat list), and in tree
/// mode `name` (the file's name, the full path being in `path`).
pub fn add_tree_keys(dict: &mut VarDictionary, tree: &FileTree, row: usize, path: &Path) {
    dict.set("depth", to_i64(tree.depth(row)));
    if tree.is_tree() {
        let name = path
            .file_name()
            .map_or_else(GString::new, |n| gstr(&n.to_string_lossy()));
        dict.set("name", &name);
    }
}

/// Worktree rows. `badge` gives the live badge of a worktree path (the
/// current one from its own status, linked ones from their badge refresh),
/// `finished` why its work is finished, if it is.
pub fn worktrees(
    list: &[Worktree],
    current: Option<&Path>,
    badge: impl Fn(&Worktree, bool) -> Option<Badge>,
    finished: impl Fn(&Worktree) -> Option<FinishedWorktree>,
) -> Array<VarDictionary> {
    let mut out = Array::new();
    let main = list
        .iter()
        .find(|wt| wt.is_main)
        .map(|wt| wt.path.as_path());
    for wt in list {
        let is_current = current.is_some_and(|c| same_path(c, &wt.path));
        let badge = badge(wt, is_current);
        let finished = finished(wt);
        out.push(&vdict! {
            "finished" => &gstr(finished.as_ref().map_or("", |f| match f.reason {
                CleanupReason::Merged => "merged",
                CleanupReason::Squashed => "squashed",
                CleanupReason::UpstreamGone => "gone",
            })),
            "finished_into" => &gstr(finished.as_ref().map_or("", |f| f.into.as_str())),
            "changed" => badge.as_ref().map_or(-1, |b| to_i64(b.changed)),
            "tracked_changed" => badge.as_ref().map_or(-1, |b| to_i64(b.tracked)),
            "conflicts" => badge.as_ref().map_or(0, |b| to_i64(b.conflicts)),
            "ahead" => badge.as_ref().map_or(0, |b| i64::from(b.ahead)),
            "behind" => badge.as_ref().map_or(0, |b| i64::from(b.behind)),
            "unpublished" => badge.as_ref().is_some_and(|b| b.unpublished),
            "operation" => &gstr(operation_id(badge.as_ref().and_then(|b| b.operation))),
            "path" => &path_str(&wt.path),
            "name" => &gstr(&wt.path.file_name().map_or_else(|| wt.path.to_string_lossy(), |n| n.to_string_lossy())),
            "short_name" => &gstr(&gitbello_core::worktrees::short_name(&wt.path, main)),
            "branch" => &gstr(wt.branch_name().unwrap_or_default()),
            "head" => &gstr(wt.head.as_deref().unwrap_or_default()),
            "detached" => wt.detached,
            "bare" => wt.bare,
            "locked" => wt.locked.is_some(),
            "lock_reason" => &gstr(wt.locked.as_deref().unwrap_or_default()),
            "prunable" => wt.prunable.is_some(),
            "is_main" => wt.is_main,
            "is_current" => is_current,
        });
    }
    out
}

/// `{oid, parents, author, email, time, committer, committer_email,
/// commit_time, summary, body, body_text, trailers, file_count, additions, deletions, coauthors}`
/// (coauthors as `[{name, email}]`, from the `Co-authored-by` trailers).
pub fn commit_info(commit: &CommitDetails) -> VarDictionary {
    let parents: PackedStringArray = commit.parents.iter().map(|p| gstr(p)).collect();
    let (text, trailers) = commit.description();
    let mut shown: Array<VarDictionary> = Array::new();
    for trailer in &trailers {
        shown.push(&vdict! { "key" => &gstr(&trailer.key), "value" => &gstr(&trailer.value) });
    }
    vdict! {
        "oid" => &gstr(&commit.oid),
        "parents" => &parents,
        "author" => &gstr(&commit.author_name),
        "email" => &gstr(&commit.author_email),
        "time" => commit.author_time,
        "committer" => &gstr(&commit.committer_name),
        "committer_email" => &gstr(&commit.committer_email),
        "commit_time" => commit.committer_time,
        "summary" => &gstr(commit.summary()),
        "body" => &gstr(commit.body()),
        // The body without its trailer block, and the block's trailers
        // (`[{key, value}]`, co-authors left out).
        "body_text" => &gstr(text),
        "trailers" => &shown,
        "file_count" => to_i64(commit.files.len()),
        "additions" => i64::from(commit.additions),
        "deletions" => i64::from(commit.deletions),
        "coauthors" => &identities(&commit.coauthors()),
        // The message's hashes that name commits: `{candidate: full hash}`
        // (`RepoSession.message_links`).
        "linked_commits" => &string_map(&commit.linked_commits),
    }
}

/// A string map as a Dictionary.
pub fn string_map(map: &std::collections::HashMap<String, String>) -> VarDictionary {
    let mut out = VarDictionary::new();
    for (key, value) in map {
        out.set(&gstr(key), &gstr(value));
    }
    out
}

/// A message's links (`gitbello_core::message_links`) as
/// `[{start, end, kind, target}]`: character offsets, kind `url`, `issue`
/// or `commit`, the address or the commit's full hash.
pub fn message_links(links: &[gitbello_core::message_links::MessageLink]) -> Array<VarDictionary> {
    let mut out = Array::new();
    for link in links {
        out.push(&vdict! {
            "start" => to_i64(link.start),
            "end" => to_i64(link.end),
            "kind" => &gstr(link.kind.id()),
            "target" => &gstr(&link.target),
        });
    }
    out
}

/// Co-authors as `[{name, email}, ...]`.
pub fn identities(list: &[(&str, &str)]) -> Array<VarDictionary> {
    let mut out = Array::new();
    for (name, email) in list {
        out.push(&vdict! { "name" => &gstr(name), "email" => &gstr(email) });
    }
    out
}

/// A commit file row: `{path, original_path, code}`.
pub fn commit_file_row(file: &CommitFile) -> VarDictionary {
    let (additions, deletions) = file
        .stat
        .map_or((-1, -1), |(a, r)| (i64::from(a), i64::from(r)));
    vdict! {
        "path" => &path_str(&file.path),
        "original_path" => &file.original_path.as_deref().map_or_else(GString::new, path_str),
        "code" => change_letter(file.change),
        // Lines added and removed; -1 for a binary file.
        "additions" => additions,
        "deletions" => deletions,
    }
}

/// A folded group's header in a file list: `{kind: "group", name, count,
/// open}`.
pub fn folded_group_row(group: &FoldedGroup) -> VarDictionary {
    vdict! {
        "kind" => "group",
        "name" => &gstr(&group.name),
        "count" => to_i64(group.items.len()),
        "open" => group.open,
    }
}

/// A Folded files group as saved: `{name, patterns, on}`.
pub fn fold_group(group: &FoldGroup) -> VarDictionary {
    let patterns: PackedStringArray = group.patterns.iter().map(|p| gstr(p)).collect();
    vdict! {
        "name" => &gstr(&group.name),
        "patterns" => &patterns,
        "on" => group.on,
    }
}

/// Groups from [`fold_group`]'s form; entries without a name are skipped,
/// and so are names seen before.
pub fn fold_groups(groups: &Array<VarDictionary>) -> Vec<FoldGroup> {
    let mut out: Vec<FoldGroup> = Vec::new();
    for dict in groups.iter_shared() {
        let name = dict
            .get("name")
            .and_then(|v| v.try_to::<GString>().ok())
            .map(|n| n.to_string().trim().to_owned())
            .unwrap_or_default();
        if name.is_empty() || out.iter().any(|g| g.name == name) {
            continue;
        }
        let patterns = dict
            .get("patterns")
            .and_then(|v| v.try_to::<PackedStringArray>().ok())
            .map(|list| {
                list.as_slice()
                    .iter()
                    .map(|p| p.to_string().trim().to_owned())
                    .filter(|p| !p.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let on = dict
            .get("on")
            .and_then(|v| v.try_to::<bool>().ok())
            .unwrap_or(true);
        out.push(FoldGroup { name, patterns, on });
    }
    out
}

/// One side of a comparison: `{spec, name, kind, full_name, oid}` (`name`
/// empty and `kind` `working` for the working copy, `oid` empty on an unborn
/// branch).
pub fn compare_side(side: &ResolvedSide) -> VarDictionary {
    vdict! {
        "spec" => &gstr(&side.spec),
        "name" => &gstr(&side.name()),
        "kind" => side.kind.id(),
        "full_name" => &gstr(side.full_name.as_deref().unwrap_or_default()),
        "oid" => &gstr(side.oid.as_deref().unwrap_or_default()),
        "subject" => &gstr(side.subject.as_deref().unwrap_or_default()),
    }
}

/// The open comparison: `{state, reloading, request, left, right, mode,
/// default_mode, can_fork, merge_base, base, only_right, only_left,
/// file_count, shown_count, additions, deletions, filter, error}`. `state`
/// is `none`, `loading` (nothing loaded yet), `error` or `ready`;
/// `reloading` says a new read runs behind a shown result. `request` is
/// `{left, right, working, mode}` as asked (`mode` "" for the default).
/// The result's fields are left out until one loaded. In Versions mode
/// (`mode` `versions`) it adds `pairs` (`{same, edited, dropped, added}`
/// counts) and `versions_capped`; `interdiff` says the files shown are an
/// edited commit's interdiff (a file row with `message` is its message).
pub fn compare_info(state: Option<&CompareState>) -> VarDictionary {
    let Some(state) = state else {
        return vdict! { "state" => "none" };
    };
    let request = state.request();
    let (right, working) = match &request.right {
        CompareSide::Rev(spec) => (spec.as_str(), false),
        CompareSide::WorkingCopy => ("", true),
    };
    let mut info = vdict! {
        "request" => &vdict! {
            "left" => &gstr(&request.left),
            "right" => &gstr(right),
            "working" => working,
            "mode" => request.mode.map_or("", CompareMode::id),
        },
        "filter" => &gstr(state.filter()),
        "shown_count" => to_i64(state.shown_count()),
        "reloading" => state.is_loading() && state.comparison().is_some(),
    };
    match (state.error(), state.comparison()) {
        (Some(error), _) if !state.is_loading() => {
            info.set("state", "error");
            info.set("error", &error_dict(error));
        }
        (_, None) => info.set("state", "loading"),
        (_, Some(_)) => info.set("state", "ready"),
    }
    let focus = match (state.focus(), state.focus_error()) {
        (None, _) => "none",
        (Some(_), _) if state.focus_loading() => "loading",
        (Some(_), Some(_)) => "error",
        (Some(_), None) => "ready",
    };
    info.set("focus", &gstr(state.focus().unwrap_or_default()));
    info.set("focus_state", focus);
    if let Some(error) = state.focus_error() {
        info.set("focus_error", &error_dict(error));
    }
    if let Some(shown) = state.shown_comparison() {
        info.set("interdiff", shown.interdiff);
        info.set("file_count", to_i64(shown.files.len()));
        info.set(
            "additions",
            i64::try_from(shown.additions).unwrap_or(i64::MAX),
        );
        info.set(
            "deletions",
            i64::try_from(shown.deletions).unwrap_or(i64::MAX),
        );
    }
    if let Some(cmp) = state.comparison() {
        info.set("all_file_count", to_i64(cmp.files.len()));
        info.set("commit_count", to_i64(cmp.commits.len()));
        info.set("commits_truncated", cmp.commits_truncated);
        info.set(
            "listed_right",
            to_i64(
                cmp.commits
                    .iter()
                    .filter(|c| c.only == OnlyOn::Right)
                    .count(),
            ),
        );
        info.set("left", &compare_side(&cmp.left));
        info.set("right", &compare_side(&cmp.right));
        info.set("mode", cmp.mode.id());
        info.set("default_mode", cmp.default_mode.id());
        info.set("can_fork", cmp.can_fork());
        info.set(
            "merge_base",
            &gstr(cmp.merge_base.as_deref().unwrap_or_default()),
        );
        info.set("base", &gstr(&cmp.base));
        info.set("only_right", i64::from(cmp.only_right));
        info.set("only_left", i64::from(cmp.only_left));
        if cmp.mode == CompareMode::Versions {
            let count =
                |kind: PairKind| to_i64(cmp.pairs.iter().filter(|p| p.kind == kind).count());
            info.set(
                "pairs",
                &vdict! {
                    "same" => count(PairKind::Same),
                    "edited" => count(PairKind::Edited),
                    "dropped" => count(PairKind::Dropped),
                    "added" => count(PairKind::Added),
                },
            );
            info.set("versions_capped", cmp.versions_capped);
        }
    }
    info
}

/// Adds a Versions mode row's pair to a `compare_commit_row`: `pair`
/// (`same`, `edited`, `dropped` or `added`) and the two versions' hashes
/// `old_oid` and `new_oid` (empty for the version without it).
pub fn add_pair(row: &mut VarDictionary, pair: &VersionPair) {
    row.set("pair", pair.kind.id());
    row.set("old_oid", &gstr(pair.old.as_deref().unwrap_or_default()));
    row.set("new_oid", &gstr(pair.new.as_deref().unwrap_or_default()));
}

/// A commit only on one side, shaped like a History row (`graph_rows`)
/// without the graph: `{oid, hash, subject, author, email, coauthors, time,
/// refs, only ("left" or "right"), parents, in_head, outgoing}`.
pub fn compare_commit_row(commit: &CompareCommit, refs: &[RefLabel]) -> VarDictionary {
    let coauthors: Vec<(&str, &str)> = commit
        .coauthors
        .iter()
        .map(|(name, email)| (name.as_str(), email.as_str()))
        .collect();
    vdict! {
        "oid" => &gstr(&commit.oid),
        "hash" => &gstr(&commit.oid),
        "subject" => &gstr(&commit.subject),
        "author" => &gstr(&commit.author),
        "email" => &gstr(&commit.email),
        "coauthors" => &identities(&coauthors),
        "refs" => &labels(refs),
        "outgoing" => false,
        "time" => commit.time,
        "only" => match commit.only {
            OnlyOn::Left => "left",
            OnlyOn::Right => "right",
        },
        "parents" => i64::from(commit.parents),
        "in_head" => commit.in_head,
    }
}

/// A version of a file's history, shaped like a History row (`graph_rows`)
/// without the graph: `{oid, hash, subject, author, email, coauthors, time,
/// refs, outgoing, parents, path, original_path, code, additions, deletions,
/// exists}`. `path` is the file's name in that commit, `code` what the
/// commit did to it; the counts are -1 for a binary file; `exists` is false
/// when the commit deleted the file.
pub fn file_version_row(version: &FileVersion, refs: &[RefLabel]) -> VarDictionary {
    let coauthors: Vec<(&str, &str)> = version
        .coauthors
        .iter()
        .map(|(name, email)| (name.as_str(), email.as_str()))
        .collect();
    let (additions, deletions) = version
        .stats
        .map_or((-1, -1), |(a, r)| (i64::from(a), i64::from(r)));
    vdict! {
        "oid" => &gstr(&version.oid),
        "hash" => &gstr(&version.oid),
        "subject" => &gstr(&version.subject),
        "author" => &gstr(&version.author),
        "email" => &gstr(&version.email),
        "coauthors" => &identities(&coauthors),
        "refs" => &labels(refs),
        "outgoing" => false,
        "time" => version.time,
        "parents" => to_i64(version.parents.len()),
        "path" => &path_str(&version.path),
        "original_path" => &version.original_path.as_deref().map_or_else(GString::new, path_str),
        "code" => change_letter(version.change),
        "additions" => additions,
        "deletions" => deletions,
        "exists" => version.exists(),
    }
}

/// The open file history: `{open, path, names, start, start_name, count,
/// total, filter, loading, error, has_working, working, selected}`. `names`
/// are every name the file had (the given one first), `start` is empty for
/// HEAD, `count` is the commits shown and `total` all of them (they differ
/// under `filter`), `error` is an `error_dict` or empty, `has_working` says
/// whether the Uncommitted changes row shows, `working` is that row
/// (`{code, original_path, additions, deletions}`, as `file_version_row`,
/// with `?` for an untracked file and `U` for a conflicted one; the counts
/// are -1 until counted and for a binary file) or empty, and `selected` is
/// a commit, `working` or "".
pub fn file_history_info(
    history: Option<&FileHistoryState>,
    working: Option<WorkingVersion>,
) -> VarDictionary {
    let Some(history) = history else {
        return vdict! { "open" => false };
    };
    let request = history.request();
    let names: PackedStringArray = history.names().iter().map(|p| path_str(p)).collect();
    let selected = match history.selected() {
        Some(FileSelection::Working) => "working".to_owned(),
        Some(FileSelection::Version(oid)) => oid.clone(),
        None => String::new(),
    };
    let working_row = working.as_ref().map_or_else(VarDictionary::new, |row| {
        let (additions, deletions) = row
            .stats
            .map_or((-1, -1), |(a, d)| (i64::from(a), i64::from(d)));
        vdict! {
            "code" => row.code,
            "original_path" => &row.original_path.as_deref().map_or_else(GString::new, path_str),
            "additions" => additions,
            "deletions" => deletions,
        }
    });
    vdict! {
        "open" => true,
        "path" => &path_str(&request.path),
        "names" => &names,
        "start" => &gstr(request.start.as_deref().unwrap_or_default()),
        "start_name" => &gstr(&request.start_name),
        "count" => to_i64(history.row_count()),
        "total" => to_i64(history.total_count()),
        "filter" => &gstr(history.filter()),
        "loading" => history.is_loading(),
        "error" => &history.error().as_ref().map(error_dict).unwrap_or_default(),
        "has_working" => working.is_some(),
        "working" => &working_row,
        "selected" => &gstr(&selected),
    }
}

/// A recent comparison: `{left, right, working, mode, left_name,
/// right_name}` (the names empty unless a side is a commit).
pub fn recent_comparison(recent: &RecentComparison) -> VarDictionary {
    let (right, working) = match &recent.right {
        CompareSide::Rev(spec) => (spec.as_str(), false),
        CompareSide::WorkingCopy => ("", true),
    };
    vdict! {
        "left" => &gstr(&recent.left),
        "right" => &gstr(right),
        "working" => working,
        "mode" => recent.mode.map_or("", CompareMode::id),
        "left_name" => &gstr(&recent.left_name),
        "right_name" => &gstr(&recent.right_name),
    }
}

/// A Compare file row: `{path, original_path, code, additions, deletions,
/// untracked}`; the counts are -1 for a binary file.
pub fn compare_file_row(file: &CompareFile) -> VarDictionary {
    let (additions, deletions) = file
        .stats
        .map_or((-1, -1), |(a, r)| (i64::from(a), i64::from(r)));
    vdict! {
        "path" => &path_str(&file.path),
        "original_path" => &file.original_path.as_deref().map_or_else(GString::new, path_str),
        "code" => change_letter(file.change),
        "additions" => additions,
        "deletions" => deletions,
        "untracked" => file.untracked,
        // Versions mode: an edited commit's message, not a file.
        "message" => gitbello_core::range_diff::is_message(&file.path),
    }
}

/// A Changes view row: `{path, original_path, code, pick, conflicted,
/// resolved, as_staged, amending, in_original_commit, locked, endings_only,
/// unsaved, unsaved_only, similarity}` (`similarity` of a rename, -1 otherwise).
/// `resolved` marks a file whose conflicts were resolved during the
/// operation, `locked` a checkbox that shows the index (a merge or
/// cherry-pick is being committed), `endings_only` a modified file whose
/// only changes are line endings or the final newline, `unsaved` a file with
/// unsaved edits and `unsaved_only` one listed only for them: git has nothing
/// to commit of it until it is saved, and an `ignored` one has no check box.
pub fn change_row(change: &FileChange, state: &RepoState) -> VarDictionary {
    let selection = state.selection();
    let mut row = vdict! {
        "path" => &path_str(&change.path),
        "original_path" => &change.original_path.as_deref().map_or_else(GString::new, path_str),
        "code" => change_code(change),
        "similarity" => change.score.map_or(-1, i64::from),
        "pick" => state.pick_state(&change.path).id(),
        "conflicted" => is_conflicted(change),
        "resolved" => state.is_resolved(&change.path),
        "as_staged" => selection.pick(&change.path) == Some(&FilePick::AsStaged),
        "amending" => state.is_amending(),
        "in_original_commit" => state.in_amended_commit(&change.path),
        "locked" => state.commit_mode().locks_picks(),
        "endings_only" => state.is_endings_only(&change.path),
        "unsaved" => state.is_unsaved(&change.path),
        "unsaved_only" => state.is_unsaved_only(&change.path),
    };
    if change.state == FileState::Ignored {
        row.set("ignored", true);
        row.set("ignored_dir", state.ignored_folder(&change.path));
        row.set("edits_hidden", state.edit_hidden(&change.path));
        if let Some((source, line)) = state.ignored_by(&change.path) {
            row.set("ignored_source", &gstr(&source.name));
            row.set("ignored_line", to_i64(line.number));
            row.set("ignored_pattern", &gstr(&line.text));
        }
    }
    row
}

/// The resolver's `diff_info` (see [`diff_info`]): `kind` and `content` are
/// `conflict`, plus `conflict` = `{kind, side, ours_label, theirs_label, has_base,
/// show_base, blocks, ours_size, theirs_size, first_row, first_split_row}`
/// (the rows of the first block's header; sizes -1 when a side is missing).
pub fn conflict_info(state: &ConflictState, show_base: bool) -> VarDictionary {
    let mut info = vdict! {
        "path" => &path_str(state.path()),
        "kind" => "conflict",
        "content" => "conflict",
        "pickable" => false,
        "as_staged" => false,
        "can_expand" => false,
        "whole" => false,
        "states" => state.states_status().id(),
    };
    let size = |s: Option<u64>| s.map_or(-1, |s| i64::try_from(s).unwrap_or(i64::MAX));
    match (state.file(), state.error()) {
        (_, Some(error)) if !state.is_loading() => {
            info.set("state", "error");
            info.set("error", &error_dict(error));
        }
        (None, _) => info.set("state", "loading"),
        (Some(file), _) => {
            info.set(
                "state",
                if state.is_loading() {
                    "loading"
                } else {
                    "ready"
                },
            );
            let layout = state.layout();
            let first = |mut rows: Box<dyn Iterator<Item = bool> + '_>| {
                rows.position(|header| header).map_or(-1, to_i64)
            };
            let header = |r: &ConflictRow| r.kind == ConflictRowKind::Header;
            let first_row = first(Box::new(layout.unified.iter().map(header)));
            let first_split_row = first(Box::new(
                layout
                    .split
                    .iter()
                    .map(|(l, _)| l.is_some_and(|r| header(&r))),
            ));
            let block = file.blocks.first();
            info.set("line_count", to_i64(layout.unified.len()));
            info.set("split_count", to_i64(layout.split.len()));
            info.set("max_line", to_i64(file.line_count()));
            set_offered(&mut info, &viewer::conflict_offered(file));
            if let Some(images) = state.images() {
                info.set("image", &images_info(images));
            }
            info.set(
                "conflict",
                &vdict! {
                    "kind" => state.kind().id(),
                    "side" => conflict_side(state.kind()),
                    "ours_label" => &gstr(block.map_or("", |b| b.ours_label.as_str())),
                    "theirs_label" => &gstr(block.map_or("", |b| b.theirs_label.as_str())),
                    "has_base" => file.has_base(),
                    "show_base" => show_base,
                    "blocks" => to_i64(file.blocks.len()),
                    "ours_size" => size(file.ours_size),
                    "theirs_size" => size(file.theirs_size),
                    "first_row" => first_row,
                    "first_split_row" => first_split_row,
                },
            );
        }
    }
    info
}

/// The side a non-text conflict is about: `ours` or `theirs` deleted a
/// modified file (`modify_delete`), or is the only one with it
/// (`added_by_one`); "" otherwise.
/// A conflict without blocks shown as its changed side's diff: `{path,
/// kind, side}` (as in [`conflict_info`]'s `conflict`).
pub fn conflict_bar(state: &ConflictState) -> VarDictionary {
    vdict! {
        "path" => &path_str(state.path()),
        "kind" => state.kind().id(),
        "side" => conflict_side(state.kind()),
    }
}

fn conflict_side(kind: ConflictKind) -> &'static str {
    match kind {
        ConflictKind::ModifyDelete {
            deleted_by_us: true,
        }
        | ConflictKind::AddedByOne { by_us: true } => "ours",
        ConflictKind::ModifyDelete {
            deleted_by_us: false,
        }
        | ConflictKind::AddedByOne { by_us: false } => "theirs",
        _ => "",
    }
}

/// One resolver row as a `diff_line`-style line (`index` -1, no picks):
/// context `kind` 1, ours 3 (drawn as removed), theirs 2 (as added), base 4,
/// a block header 0 with `text` "Conflict 1 of 3"; with `block` and `side`
/// (`context`, `header`, `ours`, `base`, `theirs`).
fn conflict_line(
    file: &ConflictFile,
    row: &ConflictRow,
    syntax: &Syntax,
    state: LineState,
    part: &LinePart,
) -> VarDictionary {
    let number = row.line.map_or(0, |l| to_i64(l + 1));
    let (kind, old, new): (i64, i64, i64) = match row.kind {
        ConflictRowKind::Context => (1, number, number),
        ConflictRowKind::Header => (0, 0, 0),
        ConflictRowKind::Ours => (3, number, 0),
        ConflictRowKind::Base => (4, number, 0),
        ConflictRowKind::Theirs => (2, 0, number),
    };
    let block = row.block.map_or(-1, to_i64);
    let mut out = vdict! {
        "index" => -1,
        "kind" => kind,
        "old" => old,
        "new" => new,
        "no_newline" => false,
        "hl" => &PackedInt32Array::new(),
        "block" => block,
        "side" => row.kind.id(),
    };
    if row.kind == ConflictRowKind::Header {
        let text = format!("Conflict {} of {}", block + 1, file.blocks.len());
        out.set("text", &gstr(&text));
        out.set("syntax", &PackedInt32Array::new());
    } else {
        let raw: &[u8] = row.line.and_then(|l| file.line(l)).unwrap_or_default();
        set_text(&mut out, raw, syntax, state, part);
    }
    out
}

/// Rows `start..start + count` of the resolver, unified (a line per row) or
/// side by side (`{left, right}`: ours left, theirs right; context, headers
/// and base lines on both). See [`conflict_line`].
pub fn conflict_rows(
    state: &ConflictState,
    split: bool,
    start: usize,
    count: usize,
    part: &LinePart,
) -> Array<VarDictionary> {
    let mut out = Array::new();
    let Some(file) = state.file() else {
        return out;
    };
    let syntax = state.syntax();
    let layout = state.layout();
    let line = |row: &ConflictRow, part: &LinePart| {
        let before = row
            .line
            .map_or_else(LineState::default, |l| state.state_before(l));
        conflict_line(file, row, &syntax, before, part)
    };
    if split {
        let unmarked = part.unmarked();
        for (left, right) in layout.split.iter().skip(start).take(count) {
            // A row on both sides is found on the right (`FindResults`).
            let on_left = match left {
                Some(row)
                    if matches!(row.kind, ConflictRowKind::Context | ConflictRowKind::Base) =>
                {
                    line(row, &unmarked)
                }
                Some(row) => line(row, part),
                None => VarDictionary::new(),
            };
            let on_right = right.as_ref().map(|r| line(r, part)).unwrap_or_default();
            out.push(&vdict! { "left" => &on_left, "right" => &on_right });
        }
    } else {
        for row in layout.unified.iter().skip(start).take(count) {
            out.push(&line(row, part));
        }
    }
    out
}

/// `{oid, subject, author, email, time}` per commit.
fn preview_commits(commits: &[PreviewCommit]) -> Array<VarDictionary> {
    let mut out = Array::<VarDictionary>::new();
    for commit in commits {
        out.push(&vdict! {
            "oid" => &gstr(&commit.oid),
            "subject" => &gstr(&commit.subject),
            "author" => &gstr(&commit.author),
            "email" => &gstr(&commit.email),
            "time" => commit.time,
        });
    }
    out
}

/// `{path, kind}` per conflict, with git's conflict type.
fn preview_conflicts(conflicts: &[PreviewConflict]) -> Array<VarDictionary> {
    let mut out = Array::<VarDictionary>::new();
    for conflict in conflicts {
        out.push(&vdict! {
            "path" => &path_str(&conflict.path),
            "kind" => &gstr(&conflict.kind),
        });
    }
    out
}

/// `{target, into, oid, up_to_date, can_ff, commit_count, commits,
/// file_count, conflicts, overlap, message, can_rebase, own_count,
/// own_commits, own_merges, own_pushed}`: `into` is the branch a land
/// merges into (empty for HEAD), `commits` and `own_commits` (HEAD's own, what
/// a rebase replays) are `{oid, subject, author, email, time}` (the first
/// 50), `conflicts` `{path, kind}` with git's conflict type, `overlap` the
/// local changes the merge touches.
pub fn merge_preview(preview: &MergePreview) -> VarDictionary {
    let overlap: PackedStringArray = preview.overlap.iter().map(|p| path_str(p)).collect();
    vdict! {
        "target" => &gstr(&preview.target),
        "into" => &gstr(&preview.into),
        "oid" => &gstr(&preview.oid),
        "up_to_date" => preview.up_to_date,
        "can_ff" => preview.can_ff,
        "commit_count" => to_i64(preview.commit_count),
        "commits" => &preview_commits(&preview.commits),
        "file_count" => to_i64(preview.files.len()),
        "conflicts" => &preview_conflicts(&preview.conflicts),
        "overlap" => &overlap,
        "message" => &gstr(&preview.message),
        "can_rebase" => preview.can_rebase(),
        "own_count" => to_i64(preview.own_count),
        "own_commits" => &preview_commits(&preview.own_commits),
        "own_merges" => to_i64(preview.own_merges),
        "own_pushed" => to_i64(preview.own_pushed),
    }
}

/// `{oid, subject, conflicts}` of the commit a replay stops at.
pub fn rebase_stop(stop: &RebaseStop) -> VarDictionary {
    vdict! {
        "oid" => &gstr(&stop.oid),
        "subject" => &gstr(&stop.subject),
        "conflicts" => &preview_conflicts(&stop.conflicts),
    }
}

/// `{target, total, checked, partial, stop}`: `stop` is empty, or the
/// commit the rebase would stop at, `{oid, subject, conflicts}`.
pub fn rebase_check(check: &RebaseCheck) -> VarDictionary {
    let stop = check
        .stop
        .as_ref()
        .map_or_else(VarDictionary::new, rebase_stop);
    vdict! {
        "target" => &gstr(&check.target),
        "total" => to_i64(check.total),
        "checked" => to_i64(check.checked),
        "partial" => check.is_partial(),
        "stop" => &stop,
    }
}

/// `{commits, rows, to_pick, checked, partial, stop, file_count, overlap,
/// merge, body}`: `rows` are `{oid, subject, author, email, time, applied}` in the
/// order asked (`applied`: HEAD already has its change, left out of the
/// pick), `to_pick` the oids to pick, `stop` as in [`rebase_check`],
/// `overlap` the local changes the picks touch, `merge` whether the only
/// commit is a merge, `body` its message after the subject.
pub fn pick_check(check: &PickCheck) -> VarDictionary {
    let stop = check.stop.as_ref().map_or_else(VarDictionary::new, |stop| {
        vdict! {
            "oid" => &gstr(&stop.oid),
            "subject" => &gstr(&stop.subject),
            "conflicts" => &preview_conflicts(&stop.conflicts),
        }
    });
    let mut rows = Array::<VarDictionary>::new();
    for row in &check.rows {
        rows.push(&vdict! {
            "oid" => &gstr(&row.commit.oid),
            "subject" => &gstr(&row.commit.subject),
            "author" => &gstr(&row.commit.author),
            "email" => &gstr(&row.commit.email),
            "time" => row.commit.time,
            "applied" => row.applied,
        });
    }
    let commits: PackedStringArray = check.commits.iter().map(|c| gstr(c)).collect();
    let to_pick: PackedStringArray = check.to_pick().iter().map(|c| gstr(c)).collect();
    let overlap: PackedStringArray = check.overlap.iter().map(|p| path_str(p)).collect();
    vdict! {
        "commits" => &commits,
        "rows" => &rows,
        "to_pick" => &to_pick,
        "checked" => to_i64(check.checked),
        "partial" => check.is_partial(),
        "stop" => &stop,
        "file_count" => to_i64(check.files.len()),
        "overlap" => &overlap,
        "merge" => check.merge,
        "body" => &gstr(&check.body),
    }
}

/// `{kind, head_name, other_name, other_oid, conflicts, resolved, step,
/// steps, message, commit_mode}`, or empty with no operation. `kind` as in
/// [`operation_id`]; `conflicts` counts the files left, `step` and `steps`
/// are 0 outside a rebase.
pub fn operation_info(state: &RepoState) -> VarDictionary {
    let Some(details) = state.operation_details() else {
        return VarDictionary::new();
    };
    let (left, resolved) = state.conflict_counts();
    let (step, steps) = details.step.unwrap_or((0, 0));
    let head = details
        .head_name
        .clone()
        .or_else(|| state.current_branch().map(str::to_owned))
        .unwrap_or_default();
    vdict! {
        "kind" => operation_id(Some(details.kind)),
        "head_name" => &gstr(&head),
        "other_name" => &gstr(details.other_name.as_deref().unwrap_or_default()),
        "other_oid" => &gstr(details.other_oid.as_deref().unwrap_or_default()),
        "conflicts" => to_i64(left),
        "resolved" => to_i64(resolved),
        "step" => i64::from(step),
        "steps" => i64::from(steps),
        "message" => &gstr(&details.message),
        "commit_mode" => state.commit_mode().id(),
        // `rebase -i`, which history edits run as.
        "interactive" => matches!(details.kind, Operation::Rebase { interactive: true }),
    }
}

/// `{oid, subject, body, time, merge, rebase_onto}`, or empty when nothing
/// can be undone; `rebase_onto` names what HEAD was just rebased onto here
/// (Undo then undoes the rebase), else it is empty.
///
/// After a history edit made here, `rewrite` is what it did (`reword`,
/// `squash`, `fixup`, `drop`, `move_up`, `move_down`, `move` or
/// `squash_into` with `rewrite_commits` commits; else empty) and
/// `rewrite_subject` the edited commit's subject, `rewrite_oid` the edited
/// commit after it (a reword's, a move's or squash's; else empty); Undo
/// undoes the edit.
/// After a reset made here, `reset` is its mode (`keep_staged`,
/// `keep_changes`, `discard`; else empty) and `rebase_onto` the commit HEAD
/// was reset to; Undo undoes the reset.
///
/// After several commits were cherry-picked or reverted here in one run,
/// `run` is `cherry_pick` or `revert` (else empty) and `run_count` the
/// commits it made; Undo takes back the whole run.
///
/// After a rebase or history edit, `versions_before` and `versions_after`
/// are the branch's tip before and after (Compare's Versions mode); else
/// they are empty.
pub fn undoable_commit(state: &RepoState) -> VarDictionary {
    let undo = state.rebase_undo();
    let rewrite = undo.and_then(|u| u.rewrite.as_ref());
    // A rebase or history edit rewrote commits: Compare's Versions mode
    // shows the branch before and after.
    let versions = undo.filter(|u| u.reset.is_none() && u.run.is_none() && u.before != u.after);
    let (oid, subject, body, time, merge) = match (state.undoable_commit(), undo) {
        (Some(c), _) => (
            c.oid.as_str(),
            c.subject.as_str(),
            c.body.as_str(),
            c.time,
            c.is_merge(),
        ),
        (None, Some(u)) => (u.after.as_str(), "", "", 0, false),
        (None, None) => return VarDictionary::new(),
    };
    vdict! {
        "oid" => &gstr(oid),
        "subject" => &gstr(subject),
        "body" => &gstr(body),
        "time" => time,
        "merge" => merge,
        "rebase_onto" => &gstr(undo.map_or("", |u| u.onto.as_str())),
        "rewrite" => rewrite.map_or("", |r| r.kind.id()),
        "rewrite_subject" => &gstr(rewrite.map_or("", |r| r.subject.as_str())),
        // The edited commit after the edit (a reword's), or "".
        "rewrite_oid" => &gstr(rewrite.and_then(|r| r.oid.as_deref()).unwrap_or_default()),
        "reset" => undo.and_then(|u| u.reset.as_ref()).map_or("", |r| r.mode.id()),
        "run" => operation_id(undo.and_then(|u| u.run).map(|r| r.operation)),
        "run_count" => undo.and_then(|u| u.run).map_or(0, |r| i64::from(r.count)),
        "rewrite_changes" => rewrite.map_or(0, |r| i64::from(r.changes)),
        "rewrite_commits" => rewrite.map_or(0, |r| i64::from(r.commits)),
        "versions_before" => &gstr(versions.map_or("", |u| u.before.as_str())),
        "versions_after" => &gstr(versions.map_or("", |u| u.after.as_str())),
    }
}

/// Absorb's preview (`RepoSession.absorb_check`): `{source, targets,
/// stays, stays_all, commits, pushed, commits_all, pushed_all}`. `source`
/// is the commit absorbed (empty for the ticked changes); `targets` are
/// `{oid, subject, pushed, changes, files: [{path, changes, lines, more}],
/// rewrites, rewrites_pushed}`, newest first (`rewrites`: the commits
/// absorbing into it rewrites, `rewrites_pushed` of them pushed; `lines`
/// and `more`: the file's hover card, see `absorb_card`); `stays` lists
/// `{path, reason, changes, lines, more}` with pushed commits left
/// alone (`reason`: `no_owner`, `pushed`, `added`, `deleted`, `binary`,
/// `mode`) and `stays_all` with them included; `commits`/`pushed` count
/// what the edit rewrites (`_all`: with pushed commits).
pub fn absorb_check(
    source: &gitbello_core::absorb::AbsorbSource,
    check: &gitbello_core::absorb::Absorption,
    list: &gitbello_core::history_edit::Rewritable,
) -> VarDictionary {
    use gitbello_core::absorb::{AbsorbSource, AbsorbStay};
    let stays = |rows: Vec<AbsorbStay>| {
        let mut out: Array<VarDictionary> = Array::new();
        for s in rows {
            let (lines, more) = absorb_card(&s.path, &s.diff);
            out.push(&vdict! {
                "path" => &gstr(&s.path),
                "reason" => s.reason.id(),
                "changes" => i64::from(s.hunks),
                "lines" => &lines,
                "more" => more,
            });
        }
        out
    };
    let mut targets: Array<VarDictionary> = Array::new();
    for t in &check.targets {
        let mut files: Array<VarDictionary> = Array::new();
        for (path, changes) in t.files() {
            let hunks: Vec<gitbello_core::absorb::DiffHunk> = t
                .hunks
                .iter()
                .filter(|p| p.source_path == path)
                .map(|p| p.hunk.clone())
                .collect();
            let (lines, more) = absorb_card(&path, &hunks);
            files.push(&vdict! {
                "path" => &gstr(&path),
                "changes" => i64::from(changes),
                "lines" => &lines,
                "more" => more,
            });
        }
        targets.push(&vdict! {
            "oid" => &gstr(&t.oid),
            "subject" => &gstr(&t.subject),
            "pushed" => t.pushed,
            "changes" => to_i64(t.hunks.len()),
            "files" => &files,
            // What absorbing into it rewrites: it and every newer commit.
            "rewrites" => to_i64(t.index + 1),
            "rewrites_pushed" => to_i64(
                list.commits.iter().take(t.index + 1).filter(|c| c.pushed).count(),
            ),
        });
    }
    let (commits, pushed) = check.reach(list, false);
    let (commits_all, pushed_all) = check.reach(list, true);
    vdict! {
        "source" => &gstr(match source {
            AbsorbSource::Working => "",
            AbsorbSource::Commit(oid) => oid,
        }),
        "targets" => &targets,
        "stays" => &stays(check.stays(false)),
        "stays_all" => &stays(check.stays(true)),
        "commits" => to_i64(commits),
        "pushed" => to_i64(pushed),
        "commits_all" => to_i64(commits_all),
        "pushed_all" => to_i64(pushed_all),
    }
}

/// Lines an Absorb preview card shows; more are counted.
const ABSORB_CARD_LINES: usize = 12;

/// The hover card of one file's changes in Absorb's preview: `{kind, text,
/// syntax}` per line (`kind` `hunk`, `added` or `removed`; `syntax` as in
/// [`diff_line`], lexed line by line) and how many lines did not fit.
fn absorb_card(
    path: &str,
    hunks: &[gitbello_core::absorb::DiffHunk],
) -> (Array<VarDictionary>, i64) {
    use gitbello_core::absorb::{card_lines, CardLine};
    let (lines, more) = card_lines(hunks, ABSORB_CARD_LINES);
    let texts: Vec<String> = lines
        .iter()
        .filter_map(|l| match l {
            CardLine::Added(t) | CardLine::Removed(t) => Some(cut_text(t)),
            CardLine::Hunk(_) => None,
        })
        .collect();
    let language = gitbello_core::highlight::detect(Path::new(path), None);
    let syntax = Syntax::new(language, &texts);
    let mut out: Array<VarDictionary> = Array::new();
    for line in &lines {
        let (kind, text, tokens) = match line {
            CardLine::Hunk(header) => ("hunk", header.clone(), PackedInt32Array::new()),
            CardLine::Added(raw) => (
                "added",
                cut_text(raw),
                syntax_of(&syntax, raw, LineState::default(), &(0..CUT_CHARS)),
            ),
            CardLine::Removed(raw) => (
                "removed",
                cut_text(raw),
                syntax_of(&syntax, raw, LineState::default(), &(0..CUT_CHARS)),
            ),
        };
        out.push(&vdict! {
            "kind" => kind,
            "text" => &gstr(&text),
            "syntax" => &tokens,
        });
    }
    (out, to_i64(more))
}

fn diff_content_id(content: DiffContent) -> &'static str {
    match content {
        DiffContent::Text => "text",
        DiffContent::Binary { .. } => "binary",
        DiffContent::TooLarge { .. } => "too_large",
        DiffContent::Combined => "combined",
    }
}

/// A diff's header counts: `count_lines` (false: its line counts are not
/// shown), and `words` and `chars` (`{added, removed, estimate}`) when the
/// file's lists count them.
fn set_counts(info: &mut VarDictionary, counts: &gitbello_core::diff::counts::TextCounts) {
    let count = |c: &gitbello_core::diff::counts::Count| {
        vdict! {
            "added" => i64::from(c.added),
            "removed" => i64::from(c.removed),
            "estimate" => c.estimate,
        }
    };
    info.set("count_lines", counts.lines);
    if let Some(words) = &counts.words {
        info.set("words", &count(words));
    }
    if let Some(chars) = &counts.chars {
        info.set("chars", &count(chars));
    }
}

/// `{state, path, kind, content, code, original_path, similarity, notes,
/// additions, deletions, line_count, split_count, max_line, can_expand,
/// whole, old_size, new_size, bytes, viewer, modes, error, oid, parent,
/// old_path}`; `state` is
/// `none`, `loading`, `error` or `ready`. `viewer` (`text`, `image`, `none`)
/// and `modes` (ids in cycle order, see `diff::viewer`) come with the diff,
/// or with `image` while an image's diff loads (its sides read without it).
/// It is `loading` too while a loaded image diff's sides are read. `line_count` and `split_count` count the rows shown
/// (see [`diff_rows`]); `can_expand` says some lines of the file are hidden
/// and `whole` that the whole file is shown. Sizes and `similarity` are -1
/// when unknown.
pub fn diff_info(state: Option<&DiffState>) -> VarDictionary {
    let Some(state) = state else {
        return vdict! { "state" => "none" };
    };
    let target = state.target();
    let kind = match target.kind {
        DiffKind::Unstaged => "unstaged",
        DiffKind::Staged => "staged",
        DiffKind::Untracked => "untracked",
        DiffKind::Head => "head",
        DiffKind::Amend => "amend",
        DiffKind::AmendStaged => "staged",
        DiffKind::Commit | DiffKind::Interdiff => "commit",
        DiffKind::Working => "working",
        DiffKind::ConflictSide { .. } => "conflict_side",
        DiffKind::File => "file",
    };
    let mut info = vdict! {
        "path" => &path_str(&target.path),
        "kind" => kind,
        "language" => state.syntax().language.map_or("", |l| l.id()),
        "states" => state.states_status().id(),
        // Ignore whitespace applies to this diff, and leaves it out now.
        "whitespace_toggle" => target.kind.ignores_whitespace(),
        "whitespace_hidden" => target.ignore_whitespace,
        // Compare's Versions mode: a diff of two patches, not of files.
        "interdiff" => target.kind == DiffKind::Interdiff,
        "message" => target.kind == DiffKind::Interdiff
            && gitbello_core::range_diff::is_message(&target.path),
        // A commit diff's commit and the parent it is compared with ("" for
        // none): where Line history reads its lines from.
        "oid" => &target.commit.as_ref().map_or_else(GString::new, |c| gstr(&c.oid)),
        "parent" => &target
            .commit
            .as_ref()
            .and_then(|c| c.parent.as_deref())
            .map_or_else(GString::new, gstr),
        "old_path" => &target
            .original_path
            .as_ref()
            .map_or_else(|| path_str(&target.path), |p| path_str(p)),
    };
    let size = |s: Option<u64>| s.map_or(-1, |s| i64::try_from(s).unwrap_or(i64::MAX));
    match (state.diff(), state.error()) {
        (_, Some(error)) if !state.is_loading() => {
            info.set("state", "error");
            info.set("error", &error_dict(error));
        }
        (None, _) => {
            info.set("state", "loading");
            // An image's sides, read while its diff loads, show already.
            if let Some(images) = state.images() {
                info.set("content", "binary");
                set_offered(&mut info, &viewer::offered_images(images));
                info.set("image", &images_info(images));
            }
        }
        (Some(diff), _) => {
            info.set(
                "state",
                if state.is_loading() || state.images_pending() {
                    "loading"
                } else {
                    "ready"
                },
            );
            let (old_size, new_size, bytes) = match diff.content {
                DiffContent::Binary { old_size, new_size } => (size(old_size), size(new_size), -1),
                DiffContent::TooLarge { bytes } => (-1, -1, size(Some(bytes))),
                DiffContent::Text | DiffContent::Combined => (-1, -1, -1),
            };
            // No lines: a rename or mode change without edits shows a card.
            // The Files view's open file never has any: its lines are the
            // file's own.
            let content = if diff.line_count() == 0
                && diff.content == DiffContent::Text
                && target.kind != DiffKind::File
            {
                "empty"
            } else {
                diff_content_id(diff.content)
            };
            let notes: PackedStringArray = diff.header.notes().iter().map(|n| gstr(n)).collect();
            info.set("content", content);
            info.set("whitespace_only", diff.whitespace_only);
            info.set("code", change_letter(diff.header.change()));
            info.set(
                "original_path",
                diff.header.original_path().unwrap_or_default(),
            );
            info.set("similarity", diff.header.similarity.map_or(-1, i64::from));
            info.set("notes", &notes);
            info.set("additions", i64::from(diff.additions));
            info.set("deletions", i64::from(diff.deletions));
            set_counts(&mut info, &diff.counts);
            let layout = state.layout();
            info.set("line_count", to_i64(layout.row_count(false)));
            info.set("split_count", to_i64(layout.row_count(true)));
            info.set("max_line", i64::from(layout.max_line_number()));
            info.set("can_expand", layout.has_hidden());
            info.set("whole", state.expansion().is_whole());
            info.set("old_size", old_size);
            info.set("new_size", new_size);
            info.set("bytes", bytes);
            let offered = match target.kind {
                DiffKind::Interdiff => viewer::offered_patch(diff),
                DiffKind::File => viewer::offered_file(diff, &target.path, state.images()),
                _ => viewer::offered(diff, &target.path),
            };
            set_offered(&mut info, &offered);
            if diff.content == DiffContent::Text {
                set_endings(&mut info, diff);
            }
            if let Some(images) = state.images() {
                info.set("image", &images_info(images));
            }
            if let Some(preview) = state.markdown() {
                info.set(
                    "markdown",
                    &markdown_info(
                        preview,
                        state.preview_layout(),
                        state.markdown_images_ready(),
                    ),
                );
            }
        }
    }
    info
}

/// `{visible, version, name, working, ref, oid, pending, restoring, path, tab,
/// kind, link, read_only, ignored, code, bytes, submodule}` of the Files view. `version` is what
/// `files_set_version` takes to show it again, `name` what to show (both ""
/// for the working copy, `working`), `ref` the branch or tag followed and
/// `oid` the commit (a shelf's stash commit, with `shelf` on); `pending` whether a version asked for is not resolved
/// yet, `restoring` the one a restored state waits for ("" for none).
/// The rest is of the current tab: its `path` and `tab` id (-1 for none),
/// and the file's `kind`: "" until it is read, `text`, `image`, `binary`,
/// `too_large` (`bytes` of it), `missing`, `submodule` (at commit
/// `submodule`) or `repo`; a `link`'s text is where it points. `read_only`
/// is why the working copy's text can't be typed in (`too_large`, `utf16`,
/// `not_utf8`, `link`; "" when it can, and in another version). Git
/// leaves an `ignored` one out, in the working copy. `code` is its status
/// code (`M`, `?`…, "" for none; a shelf's new file has `?`). Its lines and load state are those of diff slot `files` (`slot_diff_info`, …).
pub fn files_info(files: Option<&FilesView>) -> VarDictionary {
    let none = Version::default();
    let version = files.map_or(&none, FilesView::version);
    let tab = files.and_then(|f| f.tabs().current());
    let kind = files.and_then(FilesView::file_kind);
    let bytes = match kind {
        Some(OpenKind::Binary { bytes } | OpenKind::TooLarge { bytes }) => {
            i64::try_from(*bytes).unwrap_or(i64::MAX)
        }
        _ => -1,
    };
    let submodule = match kind {
        Some(OpenKind::Submodule { oid }) => oid.as_str(),
        _ => "",
    };
    vdict! {
        "visible" => files.is_some_and(FilesView::is_visible),
        "version" => &gstr(version.spec()),
        "name" => &gstr(version.display_name()),
        "working" => version.is_working_copy(),
        "ref" => &gstr(version.ref_name().unwrap_or_default()),
        "oid" => &gstr(version.oid().unwrap_or_default()),
        "shelf" => Version::shelf_of(version.spec()).is_some(),
        "pending" => files.is_some_and(|f| f.pending_version().is_some()),
        "restoring" => &gstr(files.and_then(FilesView::restoring_version).unwrap_or_default()),
        "path" => &gstr(tab.map_or("", |t| t.path.as_str())),
        "tab" => tab.map_or(-1, |t| tab_id(t.id)),
        "kind" => kind.map_or("", OpenKind::id),
        "link" => files.is_some_and(FilesView::file_is_link),
        "read_only" => files.and_then(FilesView::file_read_only).map_or("", ReadOnly::id),
        "ignored" => files.is_some_and(FilesView::file_is_ignored),
        "code" => files.map_or("", FilesView::file_code),
        "bytes" => bytes,
        "submodule" => &gstr(submodule),
    }
}

/// `{count, current, open, after, old_count, no_marks, reading}` of what the
/// Files view's text changed since the last commit: how many changes, the
/// one last gone to or opened and the open one (-1 for none), whose rows
/// (one more than its `old_count` lines) stand below line `after` of the text.
/// `no_marks` is why there are none (`new`, `conflicted`, `read_only` or
/// `incomparable`; "" when they can be found), and `reading` that they are
/// still to be found, or are those of the commit before.
pub fn files_changes(files: Option<&FilesView>) -> VarDictionary {
    let changes = files.and_then(FilesView::changes);
    let index = |index: Option<usize>| index.map_or(-1, to_i64);
    let open = changes.and_then(TextChanges::opened);
    vdict! {
        "count" => changes.map_or(0, |c| to_i64(c.all().len())),
        "current" => index(changes.and_then(TextChanges::current)),
        "open" => index(changes.and_then(TextChanges::open_index)),
        "after" => open.map_or(0, |c| to_i64(c.new)),
        "old_count" => open.map_or(0, |c| to_i64(c.old_count)),
        "no_marks" => files.and_then(FilesView::no_marks).map_or("", NoMarks::id),
        "reading" => files.is_some_and(FilesView::is_reading_commit),
    }
}

/// `{hash, subject, author}`.
pub fn found_commit(found: &FoundCommit) -> VarDictionary {
    vdict! {
        "hash" => &gstr(&found.oid),
        "subject" => &gstr(&found.subject),
        "author" => &gstr(&found.author),
    }
}

fn tab_id(id: TabId) -> i64 {
    i64::try_from(id).unwrap_or(-1)
}

/// See `RepoSession.files_tabs`.
pub fn files_tabs(files: &FilesView) -> Array<VarDictionary> {
    let current = files.tabs().current().map(|t| t.id);
    let tabs = files.tabs().all().iter();
    tabs.map(|tab| {
        vdict! {
            "id" => tab_id(tab.id),
            "path" => &gstr(&tab.path),
            "preview" => tab.preview,
            "current" => Some(tab.id) == current,
            "view" => &gstr(&tab.view),
        }
    })
    .collect()
}

/// `{rows, files, loading, error, filter, matches}` of the Files view's
/// tree: how many rows it shows, how many files the version has (what
/// ignored folders hold left out), whether its files are still being listed
/// (the rows are the ones before meanwhile), why they could not be (`error`
/// as in `Core.git_error`, else empty), the filter as typed and how many
/// files match it.
pub fn files_tree_info(files: Option<&FilesView>) -> VarDictionary {
    let Some(files) = files else {
        return vdict! {
            "rows" => 0i64,
            "files" => 0i64,
            "loading" => false,
            "error" => &VarDictionary::new(),
            "filter" => "",
            "matches" => 0i64,
        };
    };
    let error = files.tree_error().map(error_dict).unwrap_or_default();
    vdict! {
        "rows" => to_i64(files.rows().len()),
        "files" => to_i64(files.file_count()),
        "loading" => files.is_tree_loading(),
        "error" => &error,
        "filter" => &gstr(files.filter()),
        "matches" => to_i64(files.match_count()),
    }
}

/// Rows `start..start + count` of the Files view's tree: `{kind, path, name,
/// depth, open, loading, error, ignored, code, original_path, changed,
/// current}`. `kind` is `folder`, `file`, `link`, `submodule` or `repo` (only
/// a folder opens); `name` holds several folders (`a/b`) when each holds just
/// the next, and `path` is the deepest one's. `loading` and `error` (a text)
/// are of an open ignored folder's read. `code` is a file's status (`M`,
/// `A`, `?`, `R` from `original_path`…, "" for none), `changed` how many
/// changed files a folder holds, and `current` marks the current tab's file.
pub fn files_tree_rows(files: &FilesView, start: usize, count: usize) -> Array<VarDictionary> {
    let current = files.tabs().current().map(|t| t.path.as_str());
    let rows = files.rows();
    let end = start.saturating_add(count).min(rows.len());
    rows[start.min(end)..end]
        .iter()
        .map(|row| {
            let mark = files.mark(row);
            let original = mark.and_then(|m| m.original_path.as_deref());
            vdict! {
                "kind" => row.kind.id(),
                "path" => &gstr(&row.path),
                "name" => &gstr(&row.name),
                "depth" => to_i64(row.depth),
                "open" => row.open,
                "loading" => row.loading,
                "error" => &gstr(row.error.as_deref().unwrap_or_default()),
                "ignored" => row.ignored,
                "code" => mark.map_or("", |m| m.code),
                "original_path" => &gstr(original.unwrap_or_default()),
                "changed" => to_i64(files.changed_in(row)),
                "current" => current == Some(row.path.as_str()),
            }
        })
        .collect()
}

/// `{blocks, total, changes, can_expand, too_large, limit, images,
/// images_ready}` of a Markdown preview: its row count (blocks shown and gap
/// rows, see [`markdown_blocks`]), the document's block count, the row
/// indices of the changed blocks, whether gaps hide some blocks, whether a
/// side was too large to preview, the size limit in bytes, how many
/// repository pictures it shows and whether they were read.
pub fn markdown_info(
    preview: &MarkdownDiff,
    layout: &PreviewLayout,
    images_ready: bool,
) -> VarDictionary {
    let changes: PackedInt64Array = layout.changes(preview).into_iter().map(to_i64).collect();
    vdict! {
        "blocks" => to_i64(layout.rows().len()),
        "total" => to_i64(preview.blocks.len()),
        "changes" => &changes,
        "can_expand" => layout.has_hidden(),
        "too_large" => preview.too_large,
        "limit" => to_i64(markdown::MAX_MARKDOWN_BYTES),
        "images" => to_i64(preview.images.len()),
        "images_ready" => images_ready,
    }
}

/// Rows `start..start + count` of a Markdown preview as `layout` shows it.
/// A gap row is `{kind: "gap", gap, hidden, expand, anchors}`: the blocks
/// it folds away, its expanders (`up`, `down`, `both` or `all`, for
/// `RepoSession.expand_markdown`) and the anchors of the headings it hides.
/// A block is `{kind, level,
/// quote, indent, marker, number, checked, change, anchor}` plus, by kind,
/// `spans` (paragraph, heading), `info` and `lines` (code: `{text, change,
/// syntax}`, `syntax` as in `diff_lines`), or `aligns` and `rows` (table:
/// `{cells, change}`, each cell its spans). `kind` is `paragraph`,
/// `heading`, `code`, `table` or `rule`; `marker` is "", `bullet`,
/// `ordered` or `task`; `anchor` is a heading's (else empty). A span is
/// `{text, style, link, change, target, path, anchor, image}` with `style`
/// the bits of `markdown::style`, `target` where its link points (`web`,
/// `file`, `anchor` or empty), `path` the repository file, `anchor` the
/// heading after `#` and `image` the index of its picture
/// (`RepoSession.markdown_image`, -1 for none). Every `change` is `same`,
/// `added`, `removed` or `changed`.
pub fn markdown_blocks(
    preview: &MarkdownDiff,
    layout: &PreviewLayout,
    start: usize,
    count: usize,
) -> Array<VarDictionary> {
    let spans_array = |index: usize, spans: &[markdown::Span]| -> Array<VarDictionary> {
        spans
            .iter()
            .map(|span| {
                let link = span.link.as_deref().unwrap_or("");
                let (target, path, anchor) = match preview.link_target(link) {
                    LinkTarget::Web(_) => ("web", String::new(), String::new()),
                    LinkTarget::File { path, anchor } => (
                        "file",
                        path.to_string_lossy().replace('\\', "/"),
                        anchor.unwrap_or_default(),
                    ),
                    LinkTarget::Anchor(anchor) => ("anchor", String::new(), anchor),
                    LinkTarget::None => ("", String::new(), String::new()),
                };
                let image = preview.image_of(index, span).map_or(-1, to_i64);
                vdict! {
                    "text" => &gstr(&span.text),
                    "style" => i64::from(span.style),
                    "link" => &gstr(link),
                    "change" => span.change.id(),
                    "target" => target,
                    "path" => &gstr(&path),
                    "anchor" => &gstr(&anchor),
                    "image" => image,
                }
            })
            .collect()
    };
    let block_dict = |index: usize, shown: &markdown::ShownBlock| -> VarDictionary {
        let block = &shown.block;
        let (marker, number, checked) = match block.marker {
            None => ("", 0, false),
            Some(ListMarker::Bullet) => ("bullet", 0, false),
            Some(ListMarker::Ordered(n)) => ("ordered", i64::try_from(n).unwrap_or(0), false),
            Some(ListMarker::Task(done)) => ("task", 0, done),
        };
        let level = match block.kind {
            BlockKind::Heading(level) => i64::from(level),
            _ => 0,
        };
        let mut out = vdict! {
            "kind" => block.kind.id(),
            "level" => level,
            "quote" => i64::from(block.quote),
            "indent" => i64::from(block.indent),
            "marker" => marker,
            "number" => number,
            "checked" => checked,
            "change" => shown.change.id(),
            "anchor" => &gstr(shown.anchor.as_deref().unwrap_or("")),
        };
        match &block.content {
            Content::Text(spans) => out.set("spans", &spans_array(index, spans)),
            Content::Code { info, lines } => {
                let lines: Array<VarDictionary> = lines
                    .iter()
                    .enumerate()
                    .map(|(i, line)| {
                        let mut syntax = PackedInt32Array::new();
                        for token in shown.syntax.get(i).map_or(&[][..], Vec::as_slice) {
                            syntax.push(i32::try_from(token.start).unwrap_or(i32::MAX));
                            syntax.push(i32::try_from(token.end).unwrap_or(i32::MAX));
                            syntax.push(token.kind.id());
                        }
                        vdict! {
                            "text" => &gstr(&line.text),
                            "change" => line.change.id(),
                            "syntax" => &syntax,
                        }
                    })
                    .collect();
                out.set("info", &gstr(info));
                out.set("lines", &lines);
            }
            Content::Table { aligns, rows } => {
                let aligns: PackedStringArray = aligns.iter().map(|a| gstr(a.id())).collect();
                let rows: Array<VarDictionary> = rows
                    .iter()
                    .map(|row| {
                        let cells: VarArray = row
                            .cells
                            .iter()
                            .map(|c| spans_array(index, c).to_variant())
                            .collect();
                        vdict! { "cells" => &cells, "change" => row.change.id() }
                    })
                    .collect();
                out.set("aligns", &aligns);
                out.set("rows", &rows);
            }
            Content::None => {}
        }
        out
    };
    layout
        .rows()
        .iter()
        .skip(start)
        .take(count)
        .filter_map(|row| match row {
            PreviewRow::Block(index) => Some(block_dict(*index, preview.blocks.get(*index)?)),
            PreviewRow::Gap {
                gap,
                first,
                hidden,
                expanders,
            } => {
                let anchors: PackedStringArray = preview
                    .blocks
                    .iter()
                    .skip(*first)
                    .take(*hidden)
                    .filter_map(|b| b.anchor.as_deref())
                    .map(gstr)
                    .collect();
                Some(vdict! {
                    "kind" => "gap",
                    "gap" => to_i64(*gap),
                    "hidden" => to_i64(*hidden),
                    "expand" => expanders.id(),
                    "anchors" => &anchors,
                })
            }
        })
        .collect()
}

/// `{format, old, new}` of an image diff (ours and theirs for a conflict),
/// each side as [`image_side_info`].
pub fn images_info(images: &ImageSides) -> VarDictionary {
    vdict! {
        "format" => images.format.id(),
        "old" => &image_side_info(&images.old),
        "new" => &image_side_info(&images.new),
    }
}

/// `{state, size, width, height, id}` of one side of an image diff. `state`
/// is `image`, `missing`, `too_large`, `too_many_pixels` or `unreadable`;
/// `size` (bytes), `width` and `height` are -1 when unknown; `id` changes
/// with the bytes (empty without them).
pub fn image_side_info(side: &SideImage) -> VarDictionary {
    let size = side
        .size()
        .map_or(-1, |s| i64::try_from(s).unwrap_or(i64::MAX));
    let (state, dimensions, id) = match side {
        SideImage::Missing => ("missing", None, ""),
        SideImage::Loaded { dimensions, id, .. } => ("image", *dimensions, id.as_str()),
        SideImage::TooLarge { .. } => ("too_large", None, ""),
        SideImage::TooManyPixels { width, height, .. } => {
            ("too_many_pixels", Some((*width, *height)), "")
        }
        SideImage::Unreadable { .. } => ("unreadable", None, ""),
    };
    let (width, height) = dimensions.map_or((-1, -1), |(w, h)| (i64::from(w), i64::from(h)));
    vdict! {
        "state" => state,
        "size" => size,
        "width" => width,
        "height" => height,
        "id" => &gstr(id),
    }
}

/// `endings` (`{from, to, lines}`: `LF`, `CRLF` or `mixed`, and the lines
/// whose ending changed; absent when none did), `final_newline` (`added`,
/// `removed` or empty), `bom` (a UTF-8 byte order mark `added`, `removed`
/// or empty), `encoding` (`{from, to}` names like `UTF-16 LE`, when a
/// decoded diff's encoding changed), `decoded` (the new side's encoding, or
/// the old side's for a deleted file, when the diff was decoded from UTF-16
/// and is read-only; else empty) and `eol_only` (nothing else changed: the
/// card shows) of a text diff.
fn set_endings(info: &mut VarDictionary, diff: &FileDiff) {
    let summary = diff.endings();
    info.set("bom", diff.bom().change.map_or("", BomChange::id));
    if let Some(decoded) = diff.decoded {
        info.set(
            "decoded",
            decoded.new.or(decoded.old).map_or("", Encoding::label),
        );
        if let Some((from, to)) = decoded.change() {
            info.set(
                "encoding",
                &vdict! { "from" => from.label(), "to" => to.label() },
            );
        }
    } else {
        info.set("decoded", "");
    }
    if let Some((from, to)) = summary.changed {
        info.set(
            "endings",
            &vdict! {
                "from" => from.id(),
                "to" => to.id(),
                "lines" => i64::from(summary.lines),
            },
        );
    }
    info.set(
        "final_newline",
        summary.final_newline.map_or("", FinalNewline::id),
    );
    info.set("eol_only", diff.marks_only());
}

/// A marker row (`index` -1, `kind` 5): `marker` is `no_newline`,
/// `line_endings` (with `from`, `to` and `lines`), `bom` (with `change`,
/// `added` or `removed`) or `encoding` (with `from` and `to`).
fn marker_line(marker: &Marker) -> VarDictionary {
    let mut line = empty_line(5, 0);
    match marker {
        Marker::NoNewline { .. } => line.set("marker", "no_newline"),
        Marker::LineEndings { from, to, lines } => {
            line.set("marker", "line_endings");
            line.set("from", from.id());
            line.set("to", to.id());
            line.set("lines", i64::from(*lines));
        }
        Marker::Bom(change) => {
            line.set("marker", "bom");
            line.set("change", change.id());
        }
        Marker::Encoding { from, to } => {
            line.set("marker", "encoding");
            line.set("from", from.label());
            line.set("to", to.label());
        }
    }
    line
}

/// `viewer` and `modes` (in cycle order) of a diff or a conflict.
fn set_offered(info: &mut VarDictionary, offered: &Offered) {
    let modes: PackedStringArray = offered.modes.iter().map(|m| gstr(m.id())).collect();
    info.set("viewer", offered.viewer.id());
    info.set("modes", &modes);
}

/// What a view shows of its lines.
pub struct LinePart<'a> {
    /// The columns of a line too long to go whole ([`part_of`]).
    pub columns: Range<usize>,
    /// The open find bar's query: its matches are marked.
    pub find: Option<&'a FindQuery>,
}

impl<'a> LinePart<'a> {
    /// Columns `x` to `y`, or without any the first ones.
    pub fn new(columns: Vector2i, find: Option<&'a FindQuery>) -> Self {
        let from = usize::try_from(columns.x).unwrap_or(0);
        let to = usize::try_from(columns.y).unwrap_or(0);
        let columns = if to > from {
            from..to
        } else {
            0..WHOLE_COLUMNS
        };
        Self { columns, find }
    }

    /// The same columns, without the matches.
    fn unmarked(&self) -> Self {
        Self {
            columns: self.columns.clone(),
            find: None,
        }
    }
}

/// Gives row `out` the text of raw line `raw`: `text`, `syntax` ([`syntax_of`],
/// lexed from `state`) and `found`, the `[start, end)` pairs the find bar's
/// query matches (`FindResults` gives the matches' order). A line too long to
/// go whole has `width`, all its columns, and `at`, the column `text` starts
/// at; `syntax` and `found` then keep what touches `text`. Every column counts
/// from the line's start.
fn set_text(
    out: &mut VarDictionary,
    raw: &[u8],
    syntax: &Syntax,
    state: LineState,
    part: &LinePart,
) {
    let shown = part_of(&shown(raw), &part.columns);
    out.set("text", &gstr(&shown.text));
    if !shown.is_whole() {
        out.set("at", to_i64(shown.columns.start));
        out.set("width", to_i64(shown.width));
    }
    out.set("syntax", &syntax_of(syntax, raw, state, &shown.columns));
    let Some(query) = part.find else {
        return;
    };
    let found: PackedInt32Array = query
        .line_ranges(raw)
        .into_iter()
        .filter(|&(start, end)| {
            (start as usize) < shown.columns.end && end as usize > shown.columns.start
        })
        .flat_map(|(start, end)| [start, end])
        .map(|n| i32::try_from(n).unwrap_or(i32::MAX))
        .collect();
    if !found.is_empty() {
        out.set("found", &found);
    }
}

/// One diff line: `{index, kind, old, new, text, no_newline, hl, syntax}`,
/// with `at`, `width` and `found` as [`set_text`] says.
/// `kind` 0 = hunk header, 1 = context, 2 = added, 3 = removed; line numbers
/// are 0 when absent; `hl` is the changed `[start, end)` character range
/// against the paired line (empty when none); `syntax` holds
/// `start, end, token kind` triples (see `highlight::TokenKind::id`).
pub fn diff_line(
    diff: &FileDiff,
    index: usize,
    syntax: &Syntax,
    states: &DiffStates,
    part: &LinePart,
) -> VarDictionary {
    let Some(line) = diff.line(index) else {
        return VarDictionary::new();
    };
    let kind: i64 = match line.kind {
        LineKind::Hunk => 0,
        LineKind::Context => 1,
        LineKind::Added => 2,
        LineKind::Removed => 3,
    };
    let mut hl = PackedInt32Array::new();
    let moved = moved_of(diff, index);
    if moved.is_some() {
        if let Some((start, end)) = diff.moved_indent(index) {
            hl.push(i32::try_from(start).unwrap_or(i32::MAX));
            hl.push(i32::try_from(end).unwrap_or(i32::MAX));
        }
    } else if let Some(other) = diff.partner(index).and_then(|p| diff.line(p)) {
        let (text, other) = (shown(line.text), shown(other.text));
        let removed = line.kind == LineKind::Removed;
        let (old, new) = if removed {
            (&text, &other)
        } else {
            (&other, &text)
        };
        if let Some((old_range, new_range)) = changed_ranges(old, new) {
            let (start, end) = if removed { old_range } else { new_range };
            hl.push(i32::try_from(start).unwrap_or(i32::MAX));
            hl.push(i32::try_from(end).unwrap_or(i32::MAX));
        }
    }
    let mut out = vdict! {
        "index" => to_i64(index),
        "kind" => kind,
        "old" => i64::from(line.old_line.unwrap_or(0)),
        "new" => i64::from(line.new_line.unwrap_or(0)),
        "no_newline" => line.no_newline,
        "hl" => &hl,
    };
    if line.kind == LineKind::Hunk {
        out.set("text", &gstr(&display_text(line.text)));
        out.set("syntax", &PackedInt32Array::new());
    } else {
        let removed = line.kind == LineKind::Removed;
        let before = states.before(removed, line.old_line, line.new_line);
        set_text(&mut out, line.text, syntax, before, part);
    }
    if let Some(moved) = moved {
        out.set("moved", moved.direction);
        out.set("moved_first", moved.first);
        out.set("moved_line", i64::from(moved.other_line));
    }
    out
}

/// Where a moved line's other end is (see `FileDiff::moved_runs`).
struct MovedEnd {
    /// 1 when the other end is further down the diff, -1 when above.
    direction: i64,
    /// The line starts its run (the gutter's arrow shows there).
    first: bool,
    /// The other end's first line number: in the new file for a removed
    /// end, in the old file for an added one.
    other_line: u32,
}

fn moved_of(diff: &FileDiff, index: usize) -> Option<MovedEnd> {
    let runs = diff.moved_runs();
    let run = runs.get(diff.moved_run(index)?)?;
    let other = runs.get(run.other)?;
    let first = diff.line(other.first)?;
    Some(MovedEnd {
        direction: if other.first > run.first { 1 } else { -1 },
        first: index == run.first,
        other_line: first.new_line.or(first.old_line).unwrap_or(0),
    })
}

/// `start, end, token kind` triples of the syntax tokens of a raw line that
/// touch `columns` of its displayed text, lexed from `state`.
fn syntax_of(
    syntax: &Syntax,
    raw: &[u8],
    state: LineState,
    columns: &Range<usize>,
) -> PackedInt32Array {
    let mut out = PackedInt32Array::new();
    // Past any column the characters it colours reach, tabs included.
    if columns.start >= MAX_LEXED_CHARS * TAB_WIDTH {
        return out;
    }
    for token in syntax.highlight_line_from(raw, state) {
        if token.end <= columns.start || token.start >= columns.end {
            continue;
        }
        out.push(i32::try_from(token.start).unwrap_or(i32::MAX));
        out.push(i32::try_from(token.end).unwrap_or(i32::MAX));
        out.push(token.kind.id());
    }
    out
}

/// The syntax token kinds in id order: `{name, parent}` (`parent` empty
/// when the kind has none; see `highlight::TokenKind`).
pub fn syntax_kinds() -> Array<VarDictionary> {
    TokenKind::ALL
        .iter()
        .map(|kind| {
            vdict! {
                "name" => kind.name(),
                "parent" => kind.parent().map_or("", TokenKind::name),
            }
        })
        .collect()
}

/// A line without a place in the diff (`index` -1): an unchanged line
/// outside the hunks (`kind` 1), or the end row (`kind` 0, no text).
fn plain_line(
    kind: i64,
    old: u32,
    new: u32,
    raw: &[u8],
    syntax: &Syntax,
    state: LineState,
    part: &LinePart,
) -> VarDictionary {
    let mut out = vdict! {
        "index" => -1,
        "kind" => kind,
        "old" => i64::from(old),
        "new" => i64::from(new),
        "no_newline" => false,
        "hl" => &PackedInt32Array::new(),
    };
    set_text(&mut out, raw, syntax, state, part);
    out
}

/// A row without a line's text (the end row, a marker, an empty file's row).
fn empty_line(kind: i64, new: u32) -> VarDictionary {
    let part = LinePart {
        columns: 0..0,
        find: None,
    };
    let state = LineState::default();
    plain_line(kind, 0, new, b"", &Syntax::plain(), state, &part)
}

/// The `kind` of the row above an open change's lines.
const CHANGE_BAR: i64 = 6;

/// `[start, end)` as `hl` has it, empty for none.
fn word_range(range: Option<(usize, usize)>) -> PackedInt32Array {
    let ends = range.into_iter().flat_map(|(start, end)| [start, end]);
    ends.map(|n| i32::try_from(n).unwrap_or(i32::MAX)).collect()
}

/// Sets what line `line` (0-based) of the Files view's text changed since
/// the last commit: `mark` (`added` or `changed`) with its `change`, and the
/// changes that removed lines `above` it, or `below` the last one. A line of
/// the open change has `kind` 2 and its changed characters in `hl`.
fn mark_changes(out: &mut VarDictionary, changes: Option<&TextChanges>, line: usize) {
    let Some(changes) = changes else {
        return;
    };
    let marks = changes.marks(line);
    if let Some(index) = marks.within {
        out.set("mark", changes.kind(index).map_or("", ChangeKind::id));
        out.set("change", to_i64(index));
    }
    for (key, removed) in [("above", marks.above), ("below", marks.below)] {
        // An open one's rows stand for it.
        if let Some(index) = removed.filter(|_| removed != changes.open_index()) {
            out.set(key, to_i64(index));
        }
    }
    if changes.is_open_line(line) {
        out.set("kind", 2);
        out.set("hl", &word_range(changes.open_words(line, true)));
    }
}

/// Sets the open change's `mark` and `change`.
fn mark_open(out: &mut VarDictionary, changes: Option<&TextChanges>) {
    let open = changes.and_then(|c| Some((c.open_index()?, c)));
    if let Some((index, changes)) = open {
        out.set("mark", changes.kind(index).map_or("", ChangeKind::id));
        out.set("change", to_i64(index));
    }
}

/// Old line `number` of the open change: a removed line without a number,
/// `old_line` on.
fn old_line(
    changes: Option<&TextChanges>,
    number: u32,
    syntax: &Syntax,
    part: &LinePart,
) -> VarDictionary {
    let Some(shown) = changes else {
        return empty_line(3, 0);
    };
    let (text, state) = (shown.old_line(number), shown.old_state(number));
    let mut out = plain_line(3, 0, 0, text, syntax, state, &part.unmarked());
    let words = shown.open_words((number as usize).saturating_sub(1), false);
    out.set("hl", &word_range(words));
    out.set("old_line", true);
    mark_open(&mut out, changes);
    out
}

/// Rows `start..start + count` of a diff as shown, with its open gaps (see
/// `DiffLayout`). Unified: a line per row (see [`diff_line`]). Side by side:
/// `{left, right}` with a line or an empty dictionary on each side; headers
/// and unchanged lines are the same line on both. Unchanged lines outside
/// the hunks have `index` -1. Hunk headers and the end row (a header with
/// no text) carry `gap`, `expand` (their expanders: `up`, `down`, `both`,
/// `all` or empty) and `hidden`, the lines the gap hides (-1 when unknown).
/// The Files view's lines carry their marks ([`mark_changes`]); its open
/// change has a row of `kind` 6, then its old lines ([`old_line`]).
pub fn diff_rows(
    state: &DiffState,
    split: bool,
    start: usize,
    count: usize,
    part: &LinePart,
) -> Array<VarDictionary> {
    let mut out = Array::new();
    let Some(diff) = state.diff() else {
        return out;
    };
    let syntax = state.syntax();
    let states = state.line_states();
    let layout = state.layout();
    let with_expanders = |mut line: VarDictionary, gap: usize| {
        line.set("gap", to_i64(gap));
        line.set("expand", layout.expanders(gap).id());
        line.set("hidden", layout.hidden_lines(gap).map_or(-1, i64::from));
        line
    };
    for row in layout.rows(split, start, count) {
        let line = match row {
            LayoutRow::Diff(row) if split => {
                let (left, right) = diff.split_row(row).unwrap_or((None, None));
                // An unchanged line shows on both sides: its matches are
                // marked on the right, where core counts it.
                let unmarked = part.unmarked();
                let on_left = if left == right { &unmarked } else { part };
                let side = |line: Option<usize>, part: &LinePart| {
                    line.map(|l| diff_line(diff, l, &syntax, states, part))
                        .unwrap_or_default()
                };
                out.push(&vdict! {
                    "left" => &side(left, on_left),
                    "right" => &side(right, part),
                });
                continue;
            }
            LayoutRow::Diff(index) => diff_line(diff, index, &syntax, states, part),
            LayoutRow::Header(header) => {
                let index = diff.hunks.get(header.hunk).map_or(0, |h| h.line);
                let mut line = diff_line(diff, index, &Syntax::plain(), states, part);
                line.set("text", &gstr(&header.text(diff)));
                with_expanders(line, header.hunk)
            }
            LayoutRow::Hidden { old, new } => {
                let text = state
                    .old_file()
                    .and_then(|f| f.line(old))
                    .unwrap_or_default();
                let before = states.before(false, Some(old), Some(new));
                let mut line = plain_line(1, old, new, text, &syntax, before, part);
                mark_changes(&mut line, state.changes(), new as usize - 1);
                line
            }
            LayoutRow::End => {
                with_expanders(empty_line(0, 0), layout.gap_count().saturating_sub(1))
            }
            // Side by side, a no-newline marker shows on its side only.
            LayoutRow::Marker(marker @ Marker::NoNewline { old, new }) if split => {
                let side = |shown: bool| {
                    if shown {
                        marker_line(&marker)
                    } else {
                        VarDictionary::new()
                    }
                };
                out.push(&vdict! { "left" => &side(old), "right" => &side(new) });
                continue;
            }
            LayoutRow::Marker(marker) => marker_line(&marker),
            LayoutRow::Blank if split => {
                let line = empty_line(1, 1);
                out.push(&vdict! { "left" => &VarDictionary::new(), "right" => &line });
                continue;
            }
            LayoutRow::Blank => {
                let mut line = empty_line(1, 1);
                mark_changes(&mut line, state.changes(), 0);
                line
            }
            LayoutRow::ChangeBar => {
                let mut line = empty_line(CHANGE_BAR, 0);
                mark_open(&mut line, state.changes());
                line
            }
            LayoutRow::OldLine(number) => old_line(state.changes(), number, &syntax, part),
        };
        if split {
            // The same line on both sides, its matches marked on the right.
            let mut left = line.duplicate_shallow();
            left.remove("found");
            out.push(&vdict! { "left" => &left, "right" => &line });
        } else {
            out.push(&line);
        }
    }
    out
}

/// git prints forward slashes on Windows; compare paths component-wise.
fn same_path(a: &Path, b: &Path) -> bool {
    a.components().eq(b.components())
}

pub fn labels(labels: &[RefLabel]) -> Array<VarDictionary> {
    labels.iter().map(label).collect()
}

pub fn label(label: &RefLabel) -> VarDictionary {
    let kind = match label.kind {
        LabelKind::Branch => "branch",
        LabelKind::RemoteBranch => "remote",
        LabelKind::Tag => "tag",
    };
    let remotes: PackedStringArray = label.remotes.iter().map(|r| gstr(r)).collect();
    vdict! {
        "name" => &gstr(&label.name),
        "kind" => kind,
        "is_head" => label.is_head,
        "remote" => &gstr(label.remote.as_deref().unwrap_or("")),
        "remotes" => &remotes,
    }
}

/// `{kind, pattern, subject, level}` per suggestion; `kind` is `file`,
/// `name`, `extension`, `extension_below` or `folder`.
pub fn ignore_suggestions(list: &[Suggestion]) -> Array<VarDictionary> {
    list.iter()
        .map(|s| {
            vdict! {
                "kind" => &gstr(s.kind.id()),
                "pattern" => &gstr(&s.pattern),
                "subject" => &gstr(&s.subject),
                "level" => i64::from(s.level),
            }
        })
        .collect()
}

/// A rule from `{pattern, target: "shared"|"local", dir}` (`dir` for shared
/// rules: the `.gitignore`'s folder, "" for the root one).
pub fn ignore_rule(dict: &VarDictionary) -> Option<IgnoreRule> {
    let text = |key: &str| {
        dict.get(key)
            .and_then(|v| v.try_to::<GString>().ok())
            .map(|s| s.to_string())
            .unwrap_or_default()
    };
    let target = match text("target").as_str() {
        "shared" | "" => IgnoreTarget::Shared {
            dir: text("dir").into(),
        },
        "local" => IgnoreTarget::Local,
        "global" => IgnoreTarget::Global,
        _ => return None,
    };
    Some(IgnoreRule {
        pattern: text("pattern"),
        target,
    })
}

fn ignore_target_id(target: &IgnoreTarget) -> &'static str {
    match target {
        IgnoreTarget::Shared { .. } => "shared",
        IgnoreTarget::Local => "local",
        IgnoreTarget::Global => "global",
    }
}

/// The rules viewer's sources: `{kind: root|nested|local|global, name,
/// path, dir, exists, hidden_count, tracked_count, rule_count}`.
pub fn ignore_sources(rules: &IgnoreRules) -> Array<VarDictionary> {
    rules
        .sources
        .iter()
        .map(|s| {
            let rule_count = s
                .lines
                .iter()
                .filter(|l| {
                    matches!(
                        l.kind,
                        gitbello_core::ignore::LineKind::Rule
                            | gitbello_core::ignore::LineKind::Negation
                    )
                })
                .count();
            vdict! {
                "kind" => s.kind.id(),
                "name" => &gstr(&s.name),
                "path" => &path_str(&s.file),
                "dir" => &path_str(&s.dir),
                "exists" => s.exists,
                "hidden_count" => to_i64(s.hidden_count()),
                "tracked_count" => to_i64(s.tracked_count()),
                "rule_count" => to_i64(rule_count),
                "checked" => rules.checked,
            }
        })
        .collect()
}

/// A source's lines: `{number, text, kind: rule|negation|comment|blank,
/// hidden_files, hidden_folders, tracked_count, reincluded, unused}`; before
/// git's checks (`checked` off) the counts are zero and no line is unused.
pub fn ignore_lines(lines: &[IgnoreLine], checked: bool) -> Array<VarDictionary> {
    lines
        .iter()
        .map(|l| {
            vdict! {
                "number" => to_i64(l.number),
                "text" => &gstr(&l.text),
                "kind" => l.kind.id(),
                "hidden_files" => to_i64(l.hidden_files()),
                "hidden_folders" => to_i64(l.hidden_folders()),
                "tracked_count" => to_i64(l.tracked.len()),
                "reincluded" => to_i64(l.reincluded),
                "unused" => checked && l.unused(),
            }
        })
        .collect()
}

/// Rows `start..start + count` of what a line decides: its tracked matches
/// first, then what it hides; `{path, is_dir, tracked}`.
pub fn ignore_hidden(line: &IgnoreLine, start: usize, count: usize) -> Array<VarDictionary> {
    let tracked = line.tracked.iter().map(|p| (p.as_path(), false, true));
    let hidden = line
        .hidden
        .iter()
        .map(|h| (h.path.as_path(), h.is_dir, false));
    tracked
        .chain(hidden)
        .skip(start)
        .take(count)
        .map(|(path, is_dir, tracked)| {
            vdict! {
                "path" => &path_str(path),
                "is_dir" => is_dir,
                "tracked" => tracked,
            }
        })
        .collect()
}

/// `{pattern, target, dir, exists, warning, hidden_count, hidden_sample,
/// tracked_count, tracked_sample}`; `warning` is "" or a `PatternWarning` id.
pub fn ignore_preview(preview: &IgnorePreview) -> VarDictionary {
    let paths = |list: &[std::path::PathBuf]| -> PackedStringArray {
        list.iter().map(|p| path_str(p)).collect()
    };
    vdict! {
        "pattern" => &gstr(&preview.rule.pattern),
        "target" => &gstr(ignore_target_id(&preview.rule.target)),
        "dir" => &path_str(preview.rule.target.dir()),
        "exists" => preview.exists,
        "warning" => &gstr(preview.warning.map_or("", |w| w.id())),
        "hidden_count" => to_i64(preview.hidden_count),
        "hidden_sample" => &paths(&preview.hidden_sample),
        "tracked_count" => to_i64(preview.tracked_count),
        "tracked_sample" => &paths(&preview.tracked_sample),
    }
}

/// A blame: `{open, state, oid, path, lines, blamed, commits, loading,
/// error, focus, focus_lines, skipped, skipped_listed, skips_own}`. `state` is `loading` (the text or more lines are to
/// come), `done`, `error`, `binary`, `too_large` or `missing` (the working
/// copy has no such file); `oid` is empty for the working copy; `lines` and
/// `blamed` count the file's lines and those git has reported so far;
/// `focus` is the focused commit's hash, `focus_lines` whether any line
/// is blamed on it; `skipped` the skipped commits' hashes (the
/// repository's, for every blame), `skipped_listed` how many of them an
/// ignore file names, `skips_own` whether the user skipped or took back
/// any (what Clear undoes).
pub fn blame_info(blame: Option<&BlameState>) -> VarDictionary {
    let Some(blame) = blame else {
        return vdict! { "open" => false };
    };
    let load = blame.load();
    let state = match &load {
        BlameLoad::Loading => "loading",
        BlameLoad::Done => "done",
        BlameLoad::Failed(_) | BlameLoad::Cancelled => "error",
        BlameLoad::Binary => "binary",
        BlameLoad::TooLarge(_) => "too_large",
        BlameLoad::Missing => "missing",
    };
    let error = match &load {
        BlameLoad::Failed(error) => error_dict(error),
        _ => VarDictionary::new(),
    };
    let request = blame.request();
    let table = blame.table();
    vdict! {
        "open" => true,
        "state" => state,
        "oid" => &gstr(request.rev.as_deref().unwrap_or_default()),
        "path" => &path_str(&request.path),
        "lines" => to_i64(table.line_count()),
        "blamed" => to_i64(table.blamed_count()),
        "commits" => to_i64(table.commits().len()),
        "loading" => load == BlameLoad::Loading,
        "error" => &error,
        "focus" => &gstr(blame.focus().unwrap_or_default()),
        "focus_lines" => blame
            .focus()
            .is_some_and(|oid| table.next_run_of(oid, 0, true).is_some()),
        "skipped" => &table
            .skips()
            .oids
            .iter()
            .map(|oid| GString::from(oid.as_str()))
            .collect::<PackedStringArray>(),
        "skipped_listed" => to_i64(table.skips().listed.len()),
        "skips_own" => {
            let skips = table.skips();
            skips.oids.len() > skips.listed.len() || skips.named.len() > skips.listed.len()
        },
    }
}

/// Lines `start..start + count` of a blame, shaped as the diff view's
/// unchanged lines (`index` -1, `kind` 1, the line's number as `old` and
/// `new`, `text`, `syntax`) plus who wrote them: `commit` (the hash; empty
/// until git reports the line), `first` (the line starts a run of its
/// commit), `author`, `email`, `time`, `summary`, `age` (0 for the oldest
/// commit of the file, 1 for the newest), `working` (not committed yet),
/// `own` (the blamed version's own line: what its diff showed as added),
/// `focus` (the line is the focused commit's), `skipped` (the line is
/// on a skipped commit: git found no earlier one to give it to) and `from`
/// (the file the line came from when it is none of the names the file had:
/// lines copied from another file; else "").
///
/// `names` are the names the file had (its history's): a line from any
/// other path came from another file.
pub fn blame_rows(
    blame: &BlameState,
    names: &[PathBuf],
    start: usize,
    count: usize,
    part: &LinePart,
) -> Array<VarDictionary> {
    let focus = blame.focus();
    let table = blame.table();
    let syntax = table.syntax();
    let end = start.saturating_add(count).min(table.line_count());
    let mut out = Array::new();
    for line in start.min(end)..end {
        let number = u32::try_from(line + 1).unwrap_or(u32::MAX);
        let mut row = plain_line(
            1,
            number,
            number,
            table.line_text(line),
            &syntax,
            table.line_state(line),
            part,
        );
        match table.commit_of(line) {
            Some(commit) => {
                row.set("commit", &gstr(&commit.oid));
                row.set("first", table.starts_run(line));
                row.set("author", &gstr(&commit.author));
                row.set("email", &gstr(&commit.email));
                row.set("time", commit.time);
                row.set("summary", &gstr(&commit.summary));
                row.set("age", f64::from(table.age(commit)));
                row.set("working", commit.is_working());
                row.set("own", table.is_own(line));
                row.set("focus", focus == Some(commit.oid.as_str()));
                row.set("skipped", table.is_skipped(line));
                let from = table
                    .block_of(line)
                    .map(|block| &block.path)
                    .filter(|path| !names.is_empty() && !names.contains(path));
                row.set("from", &from.map(|p| path_str(p)).unwrap_or_default());
            }
            None => {
                row.set("commit", &GString::new());
                row.set("first", false);
                row.set("own", false);
                row.set("focus", false);
                row.set("skipped", false);
                row.set("from", &GString::new());
            }
        }
        out.push(&row);
    }
    out
}

/// What blame says of line `line` (0-based): `{commit, author, email, time,
/// summary, working, boundary, skipped, path, orig_line, previous,
/// previous_path}`. `skipped`: the commit is skipped and git found no
/// earlier one for the line.
/// `path` is the file's name in the commit, `orig_line` the line's number
/// there, `previous` the commit the line came from ("" when this commit
/// added it). Empty until git reports the line.
pub fn blame_line(blame: &BlameState, line: usize) -> VarDictionary {
    let table = blame.table();
    let (Some(block), Some(commit)) = (table.block_of(line), table.commit_of(line)) else {
        return VarDictionary::new();
    };
    let (previous, previous_path) = match &block.previous {
        Some((oid, path)) => (gstr(oid), path_str(path)),
        None => (GString::new(), GString::new()),
    };
    vdict! {
        "commit" => &gstr(&commit.oid),
        "author" => &gstr(&commit.author),
        "email" => &gstr(&commit.email),
        "time" => commit.time,
        "summary" => &gstr(&commit.summary),
        "working" => commit.is_working(),
        "boundary" => commit.boundary,
        "skipped" => table.is_skipped(line),
        "path" => &path_str(&block.path),
        "orig_line" => table.orig_line(line).map_or(0, i64::from),
        "previous" => &previous,
        "previous_path" => &previous_path,
    }
}

// --- Line history ---------------------------------------------------------

/// A view's line history: `{open}` without one, else `{open, loading (the
/// first rows are being read), error (error_dict, empty without one), path,
/// source ("" the working copy, ":index", or a commit's hash), from, to
/// (where the lines are now, from 1), gone (the working copy has them no
/// more: the rows are their last ones), skipped (commits left out because
/// blame skips them), count (commits), has_working, working}`, the last two
/// as in `file_history_info`: the uncommitted changes to the lines.
pub fn line_history_info(
    state: Option<&gitbello_core::runtime::LineHistoryState>,
) -> VarDictionary {
    use gitbello_core::line_log::LineSource;
    let Some(state) = state else {
        return vdict! { "open" => false };
    };
    let request = state.request();
    let source = match &request.source {
        LineSource::Working => GString::new(),
        LineSource::Index => GString::from(":index"),
        LineSource::Commit(oid) => gstr(oid),
    };
    let entries = state.history().map_or(&[][..], |h| &h.entries);
    let working = entries.first().filter(|e| e.is_uncommitted());
    vdict! {
        "open" => true,
        "loading" => state.is_loading(),
        "error" => &state.error().map(error_dict).unwrap_or_default(),
        "path" => &path_str(&request.path),
        "source" => &source,
        "from" => i64::from(request.range.start),
        "to" => i64::from(request.range.end),
        "gone" => state.is_gone(),
        "skipped" => state.history().map_or(0, |h| to_i64(h.skipped)),
        "count" => to_i64(entries.len() - usize::from(working.is_some())),
        "has_working" => working.is_some(),
        "working" => &working.map_or_else(VarDictionary::new, |e| line_history_row(e, &[])),
    }
}

/// A commit of a line history, shaped like `file_version_row`: the counts
/// are of the lines alone, `parents` is always 1 (merges are left out) and
/// `from`, `to` say where the lines are in that version (0 when it deleted
/// them); `body` is the message after the subject.
pub fn line_history_row(
    entry: &gitbello_core::line_log::LineEntry,
    refs: &[RefLabel],
) -> VarDictionary {
    let coauthors: Vec<(&str, &str)> = entry
        .coauthors
        .iter()
        .map(|(name, email)| (name.as_str(), email.as_str()))
        .collect();
    vdict! {
        "oid" => &gstr(&entry.oid),
        "hash" => &gstr(&entry.oid),
        "subject" => &gstr(&entry.subject),
        "author" => &gstr(&entry.author),
        "email" => &gstr(&entry.email),
        "coauthors" => &identities(&coauthors),
        "refs" => &labels(refs),
        "outgoing" => false,
        "time" => entry.time,
        "parents" => 1,
        "path" => &path_str(&entry.path),
        "original_path" => &entry.original_path.as_deref().map_or_else(GString::new, path_str),
        "code" => change_letter(entry.change),
        "additions" => to_i64(entry.diff.diff.additions as usize),
        "deletions" => to_i64(entry.diff.diff.deletions as usize),
        "exists" => entry.change != Change::Deleted,
        "body" => &gstr(&entry.body),
        "from" => entry.lines.map_or(0, |r| i64::from(r.start)),
        "to" => entry.lines.map_or(0, |r| i64::from(r.end)),
    }
}

/// What `RepoSession.show_line_change` drew: `{rows, additions, deletions,
/// first, last}`: `first` is the row of the first change, `last` the highest line number either side shows (for the width
/// of the line-number columns).
pub fn line_change_info(change: &gitbello_core::line_log::LineDiff) -> VarDictionary {
    let last = change
        .diff
        .lines(0, change.diff.line_count())
        .filter_map(|l| l.old_line.max(l.new_line))
        .max();
    vdict! {
        "rows" => to_i64(change.row_count()),
        "additions" => to_i64(change.diff.additions as usize),
        "deletions" => to_i64(change.diff.deletions as usize),
        "first" => change.change_row(None, true).map_or(0, to_i64),
        "last" => last.map_or(0, i64::from),
    }
}

/// Rows `start..start + count` of a line history's change (`diff_line`).
pub fn line_change_lines(
    change: &gitbello_core::line_log::LineDiff,
    start: usize,
    count: usize,
    part: &LinePart,
) -> Array<VarDictionary> {
    let end = start.saturating_add(count).min(change.row_count());
    (start..end)
        .map(|row| {
            let line = change.line_of_row(row);
            diff_line(&change.diff, line, &change.syntax, &change.states, part)
        })
        .collect()
}

// --- Definitions ----------------------------------------------------------

/// The name `view` looked up last: `{open}` without one, else `{open, loading,
/// error (error_dict, empty without one), name, path (where it was picked,
/// "" when unknown), source ("" the working copy, ":index", or a commit),
/// behind (lookups Back returns to), selected (row), more (others were left
/// out), rows}`. Each row, best first: `{path, line (from 1), kind
/// ("function", "type", "module", "constant", "variable", "macro",
/// "parameter" or "local"), scope (what encloses it, "" without), first
/// (its code's first line), count (lines of code `definition_lines` gives),
/// left_out (lines past those), declaration (it has no body)}`.
pub fn definitions_info(state: Option<&RepoState>, view: &str) -> VarDictionary {
    use gitbello_core::code_intel::TreeVersion;
    let Some((state, open)) = state.and_then(|s| Some((s, s.definitions(view)?))) else {
        return vdict! { "open" => false };
    };
    let request = open.request();
    let source = match &request.version {
        TreeVersion::Working => GString::new(),
        TreeVersion::Index => GString::from(":index"),
        TreeVersion::Rev(rev) => gstr(rev),
    };
    let origin = request.origin.as_ref();
    let mut rows = Array::<VarDictionary>::new();
    for found in open.lookup().map_or(&[][..], |l| &l.found) {
        let definition = &found.definition;
        rows.push(&vdict! {
            "path" => &gstr(&found.path),
            "line" => i64::from(definition.line),
            "kind" => definition.kind.id(),
            "scope" => &gstr(definition.scope.as_deref().unwrap_or_default()),
            "first" => i64::from(definition.first_line),
            "count" => i64::try_from(found.lines.len()).unwrap_or(i64::MAX),
            "left_out" => i64::from(found.more),
            "declaration" => definition.declaration,
        });
    }
    vdict! {
        "open" => true,
        "loading" => open.is_loading(),
        "error" => &open.error().map(error_dict).unwrap_or_default(),
        "name" => &gstr(&request.name),
        "path" => &origin.map(|o| path_str(&o.path)).unwrap_or_default(),
        "source" => &source,
        "behind" => i64::try_from(state.definitions_behind(view)).unwrap_or(i64::MAX),
        "selected" => i64::try_from(open.selected()).unwrap_or(0),
        "more" => open.lookup().is_some_and(|l| l.more),
        "rows" => &rows,
    }
}

/// Lines `start..start + count` of `view`'s selected definition's code, as
/// unchanged diff lines under their file's numbers.
pub fn definition_lines(
    state: &RepoState,
    view: &str,
    start: usize,
    count: usize,
    part: &LinePart,
) -> Array<VarDictionary> {
    let mut out = Array::new();
    let Some(found) = state
        .definitions(view)
        .and_then(|open| open.lookup()?.found.get(open.selected()))
    else {
        return out;
    };
    let end = start.saturating_add(count).min(found.lines.len());
    for at in start.min(end)..end {
        let number = found
            .definition
            .first_line
            .saturating_add(u32::try_from(at).unwrap_or(u32::MAX));
        let state = found.states.get(at).copied().unwrap_or_default();
        out.push(&plain_line(
            1,
            number,
            number,
            &found.lines[at],
            &found.syntax,
            state,
            part,
        ));
    }
    out
}

// --- Search in repo -------------------------------------------------------

fn ranges_array(ranges: &[(u32, u32)]) -> PackedInt32Array {
    let mut out = PackedInt32Array::new();
    for &(from, to) in ranges {
        out.push(i32::try_from(from).unwrap_or(i32::MAX));
        out.push(i32::try_from(to).unwrap_or(i32::MAX));
    }
    out
}

/// The worktree's search: `{open}` without one, else `{open, state
/// (idle, loading, done, error), error (error_dict), text, rev, files, lines,
/// context_lines, matches (a matching name counts one), names (files whose
/// name matches), capped, rows, reloading, selected (the selected line's index
/// among the results, -1 for none), selected_name (the file whose name is
/// selected, -1 for none), selected_row (-1 when hidden or none)}`.
pub fn search_info(search: Option<&RepoSearch>) -> VarDictionary {
    let Some(search) = search else {
        return vdict! { "open" => false };
    };
    let load = search.load();
    let state = match &load {
        None => "idle",
        Some(SearchLoad::Loading) => "loading",
        Some(SearchLoad::Done) => "done",
        Some(SearchLoad::Failed(_) | SearchLoad::Cancelled) => "error",
    };
    let error = match &load {
        Some(SearchLoad::Failed(error)) => error_dict(error),
        _ => VarDictionary::new(),
    };
    let (files, lines, context_lines, matches, capped, names, listed) = match search.results() {
        Some(results) => (
            results.files().len(),
            results.line_count(),
            results.context_line_count(),
            results.match_count(),
            results.is_capped(),
            results.files().iter().filter(|f| f.named).count(),
            results.names_listed(),
        ),
        None => (0, 0, 0, 0, false, 0, 0),
    };
    let selected = search.selected_line();
    let selected_name = search.selected_name();
    let selected_row = search.selected_row();
    let query = search.query();
    vdict! {
        "open" => true,
        "state" => state,
        "error" => &error,
        "text" => &gstr(&query.text),
        "rev" => &gstr(query.rev.as_deref().unwrap_or_default()),
        "working" => search.shows_working_copy(),
        "files" => to_i64(files),
        "lines" => to_i64(lines),
        "context_lines" => to_i64(context_lines),
        "matches" => to_i64(matches),
        "names" => to_i64(names),
        "files_only" => query.lists_files(),
        "files_total" => if query.lists_files() { to_i64(listed) } else { 0 },
        "capped" => capped,
        "rows" => to_i64(search.row_count()),
        "reloading" => search.is_reloading(),
        "selected" => selected.map_or(-1, to_i64),
        "selected_name" => selected_name.map_or(-1, to_i64),
        "selected_row" => selected_row.map_or(-1, to_i64),
    }
}

/// Rows `start..start + count` of the results: a file's header `{kind
/// "file", file, path, matches, folded, code, original_path, name_ranges
/// (where its path matches the text by name, as `[start, end)` pairs of
/// characters in `path`; empty when only its lines match or the path chips
/// alone list it), named (its name is a result), name_only (no line
/// matches), selected (its name is selected)}` (`code` and
/// `original_path` as the Changes list has them, "" for a file without
/// local changes and in a commit's search), a matching line `{kind "line",
/// line, file, path, number, text, ranges (the matches in `text`, as
/// `[start, end)` pairs of columns), new_ranges (with the replace row on:
/// each match's replacement, shown in `text` right after it), clipped
/// (characters cut before `text`), cut_end, selected, gap}`, or a context
/// line around matches
/// `{kind "context", line (the match it goes with), file, path, number,
/// text, cut_end, gap}`. `gap`: the row starts a group of lines that does
/// not follow the row above (context lines on).
pub fn search_rows(
    state: &RepoState,
    search: &RepoSearch,
    start: usize,
    count: usize,
) -> Array<VarDictionary> {
    let mut out = Array::new();
    // Before the results' guard: it reads them too.
    let selected = search.selected_line();
    let selected_name = search.selected_name();
    let Some(results) = search.results() else {
        return out;
    };
    let rows = search.rows(start, count);
    let headers: Vec<&Path> = rows
        .iter()
        .filter_map(|row| match *row {
            SearchRow::File(index) => results.file(index).map(|f| f.path.as_path()),
            _ => None,
        })
        .collect();
    let mut changes = state.search_file_changes(&headers).into_iter();
    let working_copy = search.shows_working_copy();
    let file_path = |file: usize| {
        results
            .file(file)
            .map(|f| path_str(&f.path))
            .unwrap_or_default()
    };
    for (offset, row) in rows.iter().enumerate() {
        let gap = search.gap_before(start + offset);
        let dict = match *row {
            SearchRow::File(index) => {
                let Some(file) = results.file(index) else {
                    continue;
                };
                let change = changes.next().flatten();
                let original = change
                    .as_ref()
                    .and_then(|c| c.original_path.as_deref())
                    .map_or_else(GString::new, path_str);
                vdict! {
                    "kind" => "file",
                    "file" => to_i64(index),
                    "path" => &path_str(&file.path),
                    "matches" => to_i64(file.matches),
                    "folded" => search.is_folded(&file.path),
                    "code" => change.as_ref().map_or("", |c| c.code),
                    "original_path" => &original,
                    "name_ranges" => &ranges_array(&file.name_ranges),
                    "named" => file.named,
                    "name_only" => file.lines.is_empty() && file.named,
                    "selected" => selected_name == Some(index),
                    "dirty" => working_copy && state.is_unsaved(&file.path),
                }
            }
            SearchRow::Context(index) => {
                let Some(line) = results.context_line(index) else {
                    continue;
                };
                let line_of = results.match_of_context(index);
                vdict! {
                    "kind" => "context",
                    "line" => line_of.map_or(-1, to_i64),
                    "file" => to_i64(line.file),
                    "path" => &file_path(line.file),
                    "number" => i64::from(line.number),
                    "text" => &gstr(&display_text(line.text.as_bytes())),
                    "cut_end" => line.cut_end,
                    "gap" => gap,
                }
            }
            SearchRow::Line(index) => {
                let Some(line) = results.line(index) else {
                    continue;
                };
                let path = results
                    .file(line.file)
                    .map(|f| path_str(&f.path))
                    .unwrap_or_default();
                let (text, ranges, new_ranges) = match search.replacer() {
                    Some(replacer) => {
                        let p = preview_replace(&line.text, &line.shown_ranges(), replacer);
                        let old = display_ranges(&p.text, &p.old);
                        let new = display_ranges(&p.text, &p.new);
                        (p.text, old, new)
                    }
                    None => {
                        let ranges = display_ranges(&line.text, &line.shown_ranges());
                        (line.text.clone(), ranges, Vec::new())
                    }
                };
                vdict! {
                    "kind" => "line",
                    "line" => to_i64(index),
                    "file" => to_i64(line.file),
                    "path" => &path,
                    "number" => i64::from(line.number),
                    "text" => &gstr(&display_text(text.as_bytes())),
                    "ranges" => &ranges_array(&ranges),
                    "new_ranges" => &ranges_array(&new_ranges),
                    "clipped" => line.clip > 0,
                    "cut_end" => line.cut_end,
                    "selected" => selected == Some(index),
                    "gap" => gap,
                }
            }
        };
        out.push(&dict);
    }
    out
}

/// The previewed file: `{open}` without one, else `{open, state (loading,
/// text, binary, too_large, missing, error), error, path, rev, lines,
/// bytes (too_large), line (the selected line's number, 0 for none, when
/// it is in this file), editable (it can be typed in), dirty (it has
/// unsaved edits)}`.
pub fn search_preview_info(repo: Option<&RepoState>) -> VarDictionary {
    let search = repo.and_then(RepoState::repo_search);
    let Some(preview) = search.and_then(RepoSearch::preview) else {
        return vdict! { "open" => false };
    };
    let load = preview.load();
    let state = match &load {
        PreviewLoad::Loading => "loading",
        PreviewLoad::Text => "text",
        PreviewLoad::Binary => "binary",
        PreviewLoad::TooLarge(_) => "too_large",
        PreviewLoad::Missing => "missing",
        PreviewLoad::Failed(_) => "error",
    };
    let error = match &load {
        PreviewLoad::Failed(error) => error_dict(error),
        _ => VarDictionary::new(),
    };
    let bytes = match load {
        PreviewLoad::TooLarge(bytes) => i64::try_from(bytes).unwrap_or(i64::MAX),
        _ => 0,
    };
    let line = search.map_or(0, |s| selected_number_in(s, preview.path()));
    let editable = repo.is_some_and(RepoState::search_editable);
    let lines = repo.map_or(0, RepoState::search_preview_lines);
    let dirty = repo.and_then(RepoState::search_draft_dirty) == Some(preview.path());
    vdict! {
        "open" => true,
        "state" => state,
        "error" => &error,
        "path" => &path_str(preview.path()),
        "rev" => &gstr(preview.rev().unwrap_or_default()),
        "lines" => to_i64(lines),
        "bytes" => bytes,
        "line" => i64::from(line),
        "editable" => editable,
        "dirty" => dirty,
    }
}

/// The selected line's number when it is in `path`, else 0.
fn selected_number_in(search: &RepoSearch, path: &Path) -> u32 {
    let Some(results) = search.results() else {
        return 0;
    };
    search
        .selected_line()
        .and_then(|at| results.line(at))
        .filter(|line| results.file(line.file).is_some_and(|f| f.path == path))
        .map_or(0, |line| line.number)
}

/// Lines `start..start + count` of the previewed file, shaped as the diff
/// view's unchanged lines (`kind` 1, the number as `old` and `new`, `text`,
/// `syntax`) plus `marks` (the matches, as `[start, end)` column pairs),
/// `inserted` (with the replace row on: each match's replacement, shown in
/// `text` right after it) and `current` (the selected line). A file typed
/// in shows the draft's lines. `part`'s find bar matches are `found`; on a
/// line with replacements they are the pieces around those, and `found_in`
/// has the columns, in the file's line, of the match each is a piece of.
pub fn search_preview_lines(
    state: &RepoState,
    search: &RepoSearch,
    start: usize,
    count: usize,
    part: &LinePart,
) -> Array<VarDictionary> {
    let mut out = Array::new();
    let Some((preview, draft)) = state.search_preview() else {
        return out;
    };
    // Before the results' guard: it reads them too.
    let current = selected_number_in(search, preview.path());
    let results = search.results();
    let file = results.as_ref().and_then(|r| r.file_index(preview.path()));
    let text = preview.text();
    let syntax = text.syntax();
    let replacer = search.replacer();
    let total = state.search_preview_lines();
    let end = start.saturating_add(count).min(total);
    for line in start.min(end)..end {
        let number = u32::try_from(line + 1).unwrap_or(u32::MAX);
        let raw = match draft {
            Some(draft) => draft.line_text(line).as_bytes(),
            None => text.line_text(line),
        };
        // States from the text last coloured (the draft's lands soon).
        let state = if line < text.line_count() {
            text.line_state(line)
        } else {
            Default::default()
        };
        let ranges = match (&results, file) {
            (Some(results), Some(file)) => results.ranges_of(file, number),
            _ => &[],
        };
        let (mut row, marks, inserted) = match replacer {
            Some(replacer) if !ranges.is_empty() => {
                let p = preview_replace(&String::from_utf8_lossy(line_body(raw)), ranges, replacer);
                let unmarked = part.unmarked();
                let shown = p.text.as_bytes();
                let mut row = plain_line(1, number, number, shown, &syntax, state, &unmarked);
                if let Some(query) = part.find {
                    set_found_around(&mut row, raw, &p, query);
                }
                let marks = display_ranges(&p.text, &p.old);
                (row, marks, display_ranges(&p.text, &p.new))
            }
            _ => {
                let row = plain_line(1, number, number, raw, &syntax, state, part);
                let marks = if ranges.is_empty() {
                    Vec::new()
                } else {
                    display_ranges(&String::from_utf8_lossy(raw), ranges)
                };
                (row, marks, Vec::new())
            }
        };
        row.set("marks", &ranges_array(&marks));
        row.set("inserted", &ranges_array(&inserted));
        row.set("current", current == number);
        out.push(&row);
    }
    out
}

/// Gives a preview line shown as `shown` its `found` and `found_in` (see
/// [`search_preview_lines`]): the matches of `query` in the file's line `raw`.
fn set_found_around(
    row: &mut VarDictionary,
    raw: &[u8],
    shown: &ReplacePreview,
    query: &FindQuery,
) {
    let matches = query.line_ranges(raw);
    let (pieces, of): (Vec<_>, Vec<_>) = shown.place(&query.char_ranges(raw)).into_iter().unzip();
    let of: Vec<(u32, u32)> = of
        .into_iter()
        .filter_map(|i| matches.get(i).copied())
        .collect();
    row.set(
        "found",
        &ranges_array(&display_ranges(&shown.text, &pieces)),
    );
    row.set("found_in", &ranges_array(&of));
}

/// A finished replace or undo for its toast (see
/// `RepoSession.search_replaced`).
pub fn replace_summary(summary: &ReplaceSummary) -> VarDictionary {
    let paths =
        |paths: &[PathBuf]| -> PackedStringArray { paths.iter().map(|p| path_str(p)).collect() };
    match summary {
        ReplaceSummary::Replaced {
            replaced,
            files,
            changed,
            not_text,
            removed,
            in_blocks,
            stopped,
        } => vdict! {
            "kind" => "replaced",
            "replaced" => to_i64(*replaced),
            "files" => to_i64(*files),
            "changed" => &paths(changed),
            "not_text" => &paths(not_text),
            "removed" => to_i64(*removed),
            "in_blocks" => to_i64(*in_blocks),
            "stopped" => &stopped.as_ref().map(|err| gstr(err.stderr.trim())).unwrap_or_default(),
            "disconnected" => stopped
                .as_ref()
                .is_some_and(|err| err.kind == GitErrorKind::SshConnect),
        },
        ReplaceSummary::Undone { restored, left } => vdict! {
            "kind" => "undone",
            "restored" => to_i64(*restored),
            "left" => &paths(left),
        },
    }
}

/// A worktree's checkout for GDScript: `{branch}` (full ref) or `{detached}`
/// (oid); empty for none.
fn oplog_head(head: Option<&gitbello_core::oplog::Head>) -> VarDictionary {
    use gitbello_core::oplog::Head;
    match head {
        Some(Head::Branch(name)) => vdict! { "branch" => &gstr(name) },
        Some(Head::Detached(oid)) => vdict! { "detached" => &gstr(oid) },
        None => VarDictionary::new(),
    }
}

fn subjects_dict(subjects: &std::collections::BTreeMap<String, String>) -> VarDictionary {
    let mut out = VarDictionary::new();
    for (oid, subject) in subjects {
        out.set(&gstr(oid), &gstr(subject));
    }
    out
}

/// An operation log entry (UX.md Operation log): `{id, time, label,
/// worktree, refs: [{name, before, after}], heads: [{worktree, before,
/// after}], subjects: {oid: subject}}`; a missing oid is "".
pub fn oplog_entry(entry: &gitbello_core::oplog::OpEntry) -> VarDictionary {
    let mut refs: Array<VarDictionary> = Array::new();
    for change in &entry.refs {
        refs.push(&vdict! {
            "name" => &gstr(&change.name),
            "before" => &gstr(change.before.as_deref().unwrap_or("")),
            "after" => &gstr(change.after.as_deref().unwrap_or("")),
        });
    }
    let mut heads: Array<VarDictionary> = Array::new();
    for change in &entry.heads {
        heads.push(&vdict! {
            "worktree" => &path_str(&change.worktree),
            "before" => &oplog_head(change.before.as_ref()),
            "after" => &oplog_head(change.after.as_ref()),
        });
    }
    vdict! {
        "id" => i64::try_from(entry.id).unwrap_or(i64::MAX),
        "time" => entry.time,
        "label" => &gstr(&entry.label),
        "worktree" => &path_str(&entry.worktree),
        "refs" => &refs,
        "heads" => &heads,
        "subjects" => &subjects_dict(&entry.subjects),
    }
}

/// What a restore does: `{entry, empty, refs: [{name, action (move,
/// recreate, delete, keep), from, to, worktree, pushed, fetched}], heads: [{worktree,
/// from, to}], block: {kind (operation, changes, untracked, checked_out), worktree,
/// operation, paths, branch} or empty, subjects: {oid: subject}}`.
pub fn restore_plan(plan: &gitbello_core::oplog::RestorePlan) -> VarDictionary {
    use gitbello_core::oplog::RestoreBlock;
    let mut refs: Array<VarDictionary> = Array::new();
    for r in &plan.refs {
        refs.push(&vdict! {
            "name" => &gstr(&r.name),
            "action" => &gstr(r.action.id()),
            "from" => &gstr(r.from.as_deref().unwrap_or("")),
            "to" => &gstr(r.to.as_deref().unwrap_or("")),
            "worktree" => &r.worktree.as_deref().map_or_else(GString::new, path_str),
            "pushed" => r.pushed,
            "fetched" => r.fetched,
        });
    }
    let mut heads: Array<VarDictionary> = Array::new();
    for h in &plan.heads {
        heads.push(&vdict! {
            "worktree" => &path_str(&h.worktree),
            "from" => &oplog_head(Some(&h.from)),
            "to" => &oplog_head(Some(&h.to)),
        });
    }
    let block = match &plan.block {
        None => VarDictionary::new(),
        Some(RestoreBlock::Operation {
            worktree,
            operation,
        }) => vdict! {
            "kind" => "operation",
            "worktree" => &path_str(worktree),
            "operation" => &gstr(operation_id(Some(*operation))),
        },
        Some(RestoreBlock::Changes { worktree, paths }) => {
            let list: PackedStringArray = paths.iter().map(|p| path_str(p)).collect();
            vdict! {
                "kind" => "changes",
                "worktree" => &path_str(worktree),
                "paths" => &list,
            }
        }
        Some(RestoreBlock::Untracked { worktree, paths }) => {
            let list: PackedStringArray = paths.iter().map(|p| path_str(p)).collect();
            vdict! {
                "kind" => "untracked",
                "worktree" => &path_str(worktree),
                "paths" => &list,
            }
        }
        Some(RestoreBlock::CheckedOut { worktree, branch }) => vdict! {
            "kind" => "checked_out",
            "worktree" => &path_str(worktree),
            "branch" => &gstr(branch),
        },
    };
    vdict! {
        "entry" => i64::try_from(plan.entry).unwrap_or(i64::MAX),
        "empty" => plan.is_empty(),
        "refs" => &refs,
        "heads" => &heads,
        "block" => &block,
        "subjects" => &subjects_dict(&plan.subjects),
    }
}

/// Files whose unsaved edits stand in the way of an operation.
pub fn in_the_way(files: &[InTheWay]) -> Array<VarDictionary> {
    files
        .iter()
        .map(|found| {
            vdict! {
                "repo" => &path_str(&found.repo),
                "path" => &path_str(&found.file.path),
                "changed_on_disk" => found.file.changed_on_disk,
            }
        })
        .collect()
}

/// `reach` with its `names`, as `RepoSession.unsaved_in_reach` takes them.
pub fn write_reach(reach: &str, names: &PackedStringArray) -> Option<WriteReach> {
    let texts = || -> Vec<String> { names.as_slice().iter().map(GString::to_string).collect() };
    let paths = || -> Vec<PathBuf> { texts().into_iter().map(PathBuf::from).collect() };
    let first = || texts().into_iter().next().unwrap_or_default();
    Some(match reach {
        "worktree" => WriteReach::Worktree,
        "files" => WriteReach::Files(paths()),
        "worktrees" => WriteReach::Worktrees(paths()),
        "branches" => WriteReach::Branches(texts()),
        "stack" => WriteReach::Stack(first()),
        "repository" => WriteReach::Repository,
        "shelf" => WriteReach::Shelf(first()),
        "patch" => WriteReach::Patch,
        "replace_all" => WriteReach::Replace(ReplaceScope::All),
        "replace_file" => WriteReach::Replace(ReplaceScope::File(first().parse().ok()?)),
        "replace_line" => WriteReach::Replace(ReplaceScope::Line(first().parse().ok()?)),
        "replace_stream" => WriteReach::ReplaceStream,
        "gitignore" => WriteReach::IgnoreRule(IgnoreTarget::Shared {
            dir: PathBuf::from(first()),
        }),
        "undo_discard" => WriteReach::UndoDiscard,
        "undo_replace" => WriteReach::UndoReplace,
        "undo_choice" => WriteReach::UndoChoice,
        "undo_ignore" => WriteReach::UndoIgnore,
        "undo_rebase" => WriteReach::UndoRebase,
        "undo_move" => WriteReach::UndoMove,
        "undo_fast_forward" => WriteReach::UndoFastForward(first().parse().ok()?),
        "undo_restack" => WriteReach::UndoRestack(first().parse().ok()?),
        _ => return None,
    })
}
