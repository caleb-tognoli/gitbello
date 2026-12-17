//! Building a history in two git processes: a [`Builder`] collects the
//! commits and branch moves a setup would have made with
//! [`TestRepo::commit`], `git switch`, `git mv` and [`TestRepo::merge`],
//! then writes them with one `git fast-import` and checks the result out
//! with one `git read-tree`.
//!
//! Each step moves the fixture clock exactly as the helper or git command
//! it stands for did, and commits are dated, named and cleaned up as git
//! does it, so a built history is the same, hash for hash, as the one
//! those steps made, reflogs and `ORIG_HEAD` included (`support::tests`
//! checks it; stacks infer links from the reflogs). Files are stored as they
//! are given, with no line-ending or attribute filters: the fixtures turn
//! `core.autocrlf` off, and setups built this way write no
//! `.gitattributes`.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use super::{path_arg, ref_from_files, TestRepo, NEXT_DIR};

/// Who the fixtures commit as.
const IDENT: &str = "Ada Lövelace <ada@example.com>";

/// A commit the builder makes; [`Built::oid`] gives its hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Mark(usize);

/// Where a branch points while the history is being built.
#[derive(Debug, Clone)]
enum Tip {
    /// A commit made in this build.
    Mark(Mark),
    /// A commit that was there before.
    Oid(String),
}

impl Tip {
    fn reference(&self) -> String {
        match self {
            Tip::Mark(mark) => format!(":{}", mark.0),
            Tip::Oid(oid) => oid.clone(),
        }
    }
}

/// Every file of a commit, by path.
type Files = BTreeMap<String, String>;

/// A commit made in this build.
struct Made {
    parents: Vec<Tip>,
    /// Its files, when its first parent's are known (built here, or none).
    files: Option<Files>,
}

/// Collects commits and branch moves; [`Builder::finish`] writes them.
pub struct Builder<'a> {
    repo: &'a TestRepo,
    /// The checkout it builds in: the repository, or another clone of it.
    dir: PathBuf,
    stream: String,
    /// The branch checked out at the end (what HEAD names).
    current: String,
    /// The tips of the branches this build read or moved; `None`: unborn.
    tips: HashMap<String, Option<Tip>>,
    /// Branches whose tip this build moved, in the order first moved.
    moved: Vec<String>,
    /// The commits made, by mark (mark 0 is never used).
    made: Vec<Made>,
    /// Changes staged for the next commit (`git mv`): a path's new content,
    /// or `None` for a removed path.
    staged: Vec<(String, Option<String>)>,
    /// The reflog lines git would have written, in order.
    logs: Vec<LogEntry>,
    /// What `ORIG_HEAD` names after the last merge.
    orig_head: Option<Tip>,
    /// Lightweight tags made, in order.
    tags: Vec<(String, Tip)>,
}

/// One reflog line: `ref` (`HEAD` or `refs/heads/…`) moved from `old`
/// (`None`: created) to `new` at `time`.
struct LogEntry {
    name: String,
    old: Option<Tip>,
    new: Tip,
    time: i64,
    message: String,
}

impl TestRepo {
    /// Starts building a history on the branch checked out now. The working
    /// tree must be clean: [`Builder::finish`] resets it to the new state.
    pub fn build(&self) -> Builder<'_> {
        self.build_in(self.path())
    }

    /// [`TestRepo::build`] in another checkout `dir` that is not a linked
    /// worktree (a clone next to the repository), with this repository's
    /// clock and identity.
    pub fn build_in(&self, dir: &Path) -> Builder<'_> {
        let head = fs::read_to_string(dir.join(".git").join("HEAD"))
            .expect("read HEAD: the builder works in a checkout with a .git folder");
        let current = head
            .trim()
            .strip_prefix("ref: refs/heads/")
            .expect("the builder starts on a branch")
            .to_owned();
        Builder {
            repo: self,
            dir: dir.to_owned(),
            stream: String::new(),
            current,
            tips: HashMap::new(),
            moved: Vec::new(),
            made: vec![Made {
                parents: Vec::new(),
                files: None,
            }],
            staged: Vec::new(),
            logs: Vec::new(),
            orig_head: None,
            tags: Vec::new(),
        }
    }
}

impl Builder<'_> {
    /// What [`TestRepo::commit`] does: writes `file` and commits it on the
    /// current branch, with anything [`Builder::mv`] staged. Moves the clock
    /// three times, as `add`, `commit` and `rev-parse` did.
    pub fn commit(&mut self, file: &str, content: &str, message: &str) -> Mark {
        self.repo.tick(); // add
        let time = self.repo.tick(); // commit
        self.repo.tick(); // rev-parse
        let mut changes = std::mem::take(&mut self.staged);
        changes.push((file.to_owned(), Some(content.to_owned())));
        let parent = self.tip(&self.current.clone());
        let initial = if parent.is_none() { " (initial)" } else { "" };
        let log = format!("commit{initial}: {}", subject(message));
        self.write_commit(parent.into_iter().collect(), changes, message, time, log)
    }

    /// `git mv <from> <to>`: stages the rename for the next commit. One clock
    /// step. The current branch must have been built here (its files known).
    pub fn mv(&mut self, from: &str, to: &str) {
        let files = self.current_files().expect("mv needs a branch built here");
        let content = self
            .staged
            .iter()
            .rev()
            .find(|(path, _)| path == from)
            .map(|(_, content)| content.clone())
            .unwrap_or_else(|| files.get(from).cloned())
            .unwrap_or_else(|| panic!("mv: no file {from}"));
        self.staged.push((from.to_owned(), None));
        self.staged.push((to.to_owned(), Some(content)));
        self.repo.tick();
    }

    /// `git rm <path>`: stages its removal for the next commit. One clock
    /// step.
    pub fn rm(&mut self, path: &str) {
        self.staged.push((path.to_owned(), None));
        self.repo.tick();
    }

    /// What [`TestRepo::merge`] does: `git merge --no-ff -m <message>
    /// <branch>` on the current branch, two clock steps (the merge and its
    /// `rev-parse`). A path changed on one side only takes that side;
    /// `resolved` gives the merged content (or `None`: gone) of paths both
    /// sides changed, and of any path git's rename detection merges, as git
    /// would have merged it. Both sides' histories must have been made by
    /// builders on this repository.
    pub fn merge(
        &mut self,
        branch: &str,
        message: &str,
        resolved: &[(&str, Option<&str>)],
    ) -> Mark {
        let time = self.repo.tick(); // merge
        self.repo.tick(); // rev-parse
        let ours = self
            .tip(&self.current.clone())
            .expect("merge onto a commit");
        let theirs = self.tip(branch).expect("merge a branch with commits");
        let base = self.merge_base(&ours, &theirs);
        let files = |tip: &Tip| -> Files {
            self.files_of(tip)
                .expect("merge needs histories made by builders")
        };
        let (our_files, their_files) = (files(&ours), files(&theirs));
        let base_files = base.as_ref().map(files).unwrap_or_default();
        let resolved: BTreeMap<&str, Option<&str>> = resolved.iter().copied().collect();
        let paths: std::collections::BTreeSet<&String> = our_files
            .keys()
            .chain(their_files.keys())
            .chain(base_files.keys())
            .collect();
        let mut changes = Vec::new();
        for path in paths {
            let (b, o, t) = (
                base_files.get(path),
                our_files.get(path),
                their_files.get(path),
            );
            let merged = match resolved.get(path.as_str()) {
                Some(content) => content.map(str::to_owned),
                None if o == t || t == b => o.cloned(),
                None if o == b => t.cloned(),
                None => panic!("merge: both sides changed {path}; say how it merges"),
            };
            if merged.as_ref() != o {
                changes.push((path.clone(), merged));
            }
        }
        self.orig_head = Some(ours.clone());
        let log = format!("merge {branch}: Merge made by the 'ort' strategy.");
        self.write_commit(vec![ours, theirs], changes, message, time, log)
    }

    /// `git switch -c <name>` (or `checkout -b`): a new branch at the
    /// current commit, checked out. One clock step.
    pub fn switch_new(&mut self, name: &str) {
        let at = self.tip(&self.current.clone());
        let time = self.repo.tick();
        self.create(name, at, time, "HEAD");
        self.check_out(name, time);
    }

    /// `git switch -c <name> <start>`: a new branch at another branch's
    /// commit (or a full ref name's, `refs/remotes/…`), checked out. One
    /// clock step.
    pub fn switch_new_at(&mut self, name: &str, start: &str) {
        let at = self.tip(start);
        let time = self.repo.tick();
        self.create(name, at, time, start);
        self.check_out(name, time);
    }

    /// `git branch <name>`: a new branch at the current commit. One clock
    /// step.
    pub fn branch(&mut self, name: &str) {
        let current = self.current.clone();
        let at = self.tip(&current);
        let time = self.repo.tick();
        // `git branch <name>` names the branch it started from.
        self.create(name, at, time, &current);
    }

    /// `git tag <name>`: a lightweight tag at the current commit. One clock
    /// step.
    pub fn tag(&mut self, name: &str) {
        let at = self.tip(&self.current.clone()).expect("tag a commit");
        self.tags.push((name.to_owned(), at));
        self.repo.tick();
    }

    /// `git switch <name>` (or `checkout`): checks an existing branch out.
    /// One clock step.
    pub fn switch(&mut self, name: &str) {
        let time = self.repo.tick();
        self.check_out(name, time);
    }

    fn check_out(&mut self, name: &str, time: i64) {
        assert!(self.staged.is_empty(), "switch with staged changes");
        let from = self.tip(&self.current.clone());
        let to = self.tip(name).expect("switch to a branch with commits");
        let message = format!("checkout: moving from {} to {name}", self.current);
        self.log("HEAD", from, to, time, message);
        self.current = name.to_owned();
    }

    /// Writes the history with one `git fast-import`, the reflogs git would
    /// have written, and checks the current branch out with one
    /// `git read-tree --reset -u`. Neither process moves the clock:
    /// the steps already did.
    pub fn finish(mut self) -> Built {
        assert!(self.staged.is_empty(), "staged changes never committed");
        for branch in self.moved.clone() {
            if let Some(Some(tip)) = self.tips.get(&branch) {
                let from = tip.reference();
                _ = writeln!(self.stream, "reset refs/heads/{branch}\nfrom {from}\n");
            }
        }
        for (name, at) in &self.tags {
            let from = at.reference();
            _ = writeln!(self.stream, "reset refs/tags/{name}\nfrom {from}\n");
        }
        let repo = self.repo;
        // fast-import writes reflogs of its own: keep what was there before.
        let git_dir = self.dir.join(".git");
        let mut log_names: Vec<String> = Vec::new();
        for entry in &self.logs {
            if !log_names.contains(&entry.name) {
                log_names.push(entry.name.clone());
            }
        }
        let logs_before: Vec<String> = log_names
            .iter()
            .map(|name| fs::read_to_string(git_dir.join("logs").join(name)).unwrap_or_default())
            .collect();
        let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let marks = repo.sibling(&format!("fast-import marks {n}"));
        let marks_arg = format!("--export-marks={}", path_arg(&marks));
        repo.quiet_command_in(&self.dir)
            .args(["fast-import", "--quiet", &marks_arg])
            .stdin(self.stream.as_str())
            .run()
            .unwrap_or_else(|err| panic!("fast-import failed: {err}"));
        let mut oids = vec![String::new(); self.made.len()];
        let text = fs::read_to_string(&marks).expect("read the marks");
        _ = fs::remove_file(&marks);
        for line in text.lines() {
            let (mark, oid) = line.split_once(' ').expect("a marks line");
            let mark: usize = mark.trim_start_matches(':').parse().expect("a mark");
            oids[mark] = oid.to_owned();
        }
        let oid = |tip: &Tip| match tip {
            Tip::Mark(mark) => oids[mark.0].clone(),
            Tip::Oid(oid) => oid.clone(),
        };
        // Later builders merge onto these commits: keep what they hold.
        for (mark, made) in self.made.iter().enumerate().skip(1) {
            let parents = made.parents.iter().map(oid).collect();
            let files = made.files.clone();
            repo.built
                .borrow_mut()
                .insert(oids[mark].clone(), BuiltCommit { parents, files });
        }
        for (name, before) in log_names.iter().zip(logs_before) {
            let mut text = before;
            for entry in self.logs.iter().filter(|e| &e.name == name) {
                let old = entry.old.as_ref().map_or_else(|| "0".repeat(40), oid);
                let (new, time, message) = (oid(&entry.new), entry.time, &entry.message);
                _ = writeln!(text, "{old} {new} {IDENT} {time} +0000\t{message}");
            }
            let path = git_dir.join("logs").join(name);
            fs::create_dir_all(path.parent().expect("a logs folder")).expect("logs folder");
            fs::write(&path, text).expect("write a reflog");
        }
        if let Some(tip) = &self.orig_head {
            fs::write(git_dir.join("ORIG_HEAD"), format!("{}\n", oid(tip))).expect("ORIG_HEAD");
        }
        // HEAD names the branch as `git switch` left it; the index and the
        // working tree follow without a checkout's reflog line.
        let head = format!("ref: refs/heads/{}\n", self.current);
        fs::write(git_dir.join("HEAD"), head).expect("write HEAD");
        repo.quiet_command_in(&self.dir)
            .args(["read-tree", "--reset", "-u", "HEAD"])
            .run()
            .unwrap_or_else(|err| panic!("read-tree of {} failed: {err}", self.current));
        Built { oids }
    }

    /// Adds a commit to the stream on the current branch and moves the
    /// branch to it.
    fn write_commit(
        &mut self,
        parents: Vec<Tip>,
        changes: Vec<(String, Option<String>)>,
        message: &str,
        time: i64,
        log: String,
    ) -> Mark {
        let mark = Mark(self.made.len());
        let old = parents.first().cloned();
        let mut files = match parents.first() {
            None => Some(Files::new()),
            Some(parent) => self.files_of(parent),
        };
        let message = cleanup(message);
        let who = format!("{IDENT} {time} +0000");
        let branch = self.current.clone();
        let s = &mut self.stream;
        _ = writeln!(s, "commit refs/heads/{branch}\nmark :{}", mark.0);
        _ = writeln!(s, "author {who}\ncommitter {who}");
        _ = writeln!(s, "data {}\n{message}", message.len());
        for (i, parent) in parents.iter().enumerate() {
            let verb = if i == 0 { "from" } else { "merge" };
            _ = writeln!(s, "{verb} {}", parent.reference());
        }
        for (path, content) in &changes {
            match content {
                Some(content) => {
                    let (path, len) = (quote(path), content.len());
                    _ = writeln!(s, "M 100644 inline {path}\ndata {len}\n{content}");
                }
                None => _ = writeln!(s, "D {}", quote(path)),
            }
            if let Some(files) = &mut files {
                match content {
                    Some(content) => files.insert(path.clone(), content.clone()),
                    None => files.remove(path),
                };
            }
        }
        _ = writeln!(s);
        self.made.push(Made { parents, files });
        self.set_tip(&branch, Some(Tip::Mark(mark)));
        let new = Tip::Mark(mark);
        self.log(
            &format!("refs/heads/{branch}"),
            old.clone(),
            new.clone(),
            time,
            log.clone(),
        );
        self.log("HEAD", old, new, time, log);
        mark
    }

    /// The files of the current branch's tip, when known.
    fn current_files(&mut self) -> Option<Files> {
        match self.tip(&self.current.clone()) {
            None => Some(Files::new()),
            Some(tip) => self.files_of(&tip),
        }
    }

    /// A commit's files: known for commits builders made on this repository.
    fn files_of(&self, tip: &Tip) -> Option<Files> {
        match tip {
            Tip::Mark(mark) => self.made[mark.0].files.clone(),
            Tip::Oid(oid) => self.repo.built.borrow().get(oid)?.files.clone(),
        }
    }

    /// A commit's parents, for commits builders made on this repository.
    fn parents_of(&self, tip: &Tip) -> Vec<Tip> {
        match tip {
            Tip::Mark(mark) => self.made[mark.0].parents.clone(),
            Tip::Oid(oid) => match self.repo.built.borrow().get(oid) {
                Some(made) => made.parents.iter().cloned().map(Tip::Oid).collect(),
                None => panic!("merge needs histories made by builders"),
            },
        }
    }

    /// The nearest commit both reach.
    fn merge_base(&self, ours: &Tip, theirs: &Tip) -> Option<Tip> {
        let mut ancestors = HashSet::new();
        let mut queue = vec![ours.clone()];
        while let Some(tip) = queue.pop() {
            if ancestors.insert(tip.reference()) {
                queue.extend(self.parents_of(&tip));
            }
        }
        let mut queue = VecDeque::from([theirs.clone()]);
        let mut seen = HashSet::new();
        while let Some(tip) = queue.pop_front() {
            if ancestors.contains(&tip.reference()) {
                return Some(tip);
            }
            if seen.insert(tip.reference()) {
                queue.extend(self.parents_of(&tip));
            }
        }
        None
    }

    /// The branch's tip: moved in this build, else read from the repository.
    fn tip(&mut self, branch: &str) -> Option<Tip> {
        if let Some(tip) = self.tips.get(branch) {
            return tip.clone();
        }
        let name = if branch.starts_with("refs/") {
            branch.to_owned()
        } else {
            format!("refs/heads/{branch}")
        };
        let tip = ref_from_files(&self.dir, &name).map(Tip::Oid);
        self.tips.insert(branch.to_owned(), tip.clone());
        tip
    }

    fn create(&mut self, name: &str, at: Option<Tip>, time: i64, from: &str) {
        assert!(self.tip(name).is_none(), "branch {name} exists already");
        let at = at.expect("a new branch needs a commit");
        let message = format!("branch: Created from {from}");
        self.log(
            &format!("refs/heads/{name}"),
            None,
            at.clone(),
            time,
            message,
        );
        self.set_tip(name, Some(at));
    }

    fn log(&mut self, name: &str, old: Option<Tip>, new: Tip, time: i64, message: String) {
        self.logs.push(LogEntry {
            name: name.to_owned(),
            old,
            new,
            time,
            message,
        });
    }

    fn set_tip(&mut self, branch: &str, tip: Option<Tip>) {
        if !self.moved.iter().any(|b| b == branch) {
            self.moved.push(branch.to_owned());
        }
        self.tips.insert(branch.to_owned(), tip);
    }
}

/// A commit a builder made, kept on its [`TestRepo`] for later builders.
pub struct BuiltCommit {
    parents: Vec<String>,
    files: Option<Files>,
}

/// The commits a [`Builder`] made.
pub struct Built {
    oids: Vec<String>,
}

impl Built {
    /// The hash of the commit `mark` names.
    pub fn oid(&self, mark: Mark) -> String {
        self.oids[mark.0].clone()
    }
}

/// A commit message as `git commit -F -` and `git merge -m` store it
/// (`--cleanup=whitespace`): trailing spaces cut from each line, blank
/// lines at the start and end dropped and runs of them made one, ending in
/// a newline.
fn cleanup(message: &str) -> String {
    let mut out = String::new();
    let mut blank = false;
    for line in message.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            blank = !out.is_empty();
            continue;
        }
        if blank {
            out.push('\n');
            blank = false;
        }
        out.push_str(line);
        out.push('\n');
    }
    assert!(!out.is_empty(), "git refuses an empty commit message");
    out
}

/// A commit message's subject as reflogs give it: its first line.
fn subject(message: &str) -> String {
    cleanup(message)
        .lines()
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// A path for a fast-import command, C-quoted.
fn quote(path: &str) -> String {
    let mut out = String::from("\"");
    for c in path.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
