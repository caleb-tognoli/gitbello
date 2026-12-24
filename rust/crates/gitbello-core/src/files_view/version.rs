//! The version of the repository the Files view and Search read: the working
//! copy, a branch or tag (followed as it moves), a commit, or (Files alone)
//! a shelf.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::repo::Ref;

/// The characters of a commit's hash shown as its name.
const SHORT_OID: usize = 7;
/// What asks for a shelf: this and its stash commit.
const SHELF_SPEC: &str = "shelf:";

/// The new files of a shelf: git keeps them in a commit of their own (the
/// stash's third parent), beside the one with the rest of the worktree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShelvedNew {
    pub oid: String,
    /// `/`-separated.
    pub paths: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub enum Version {
    #[default]
    WorkingCopy,
    /// A ref, at the commit it points to now.
    Ref {
        /// Full, such as `refs/heads/main`.
        name: String,
        /// As shown, such as `main`.
        short_name: String,
        oid: String,
    },
    /// A commit that no ref was named for.
    Commit {
        oid: String,
        /// Empty when unknown.
        subject: String,
    },
    /// The worktree as a shelf has it: what it was made on with its changes,
    /// its new files included.
    Shelf {
        /// `shelf:` and `oid`.
        spec: String,
        /// The stash commit.
        oid: String,
        name: String,
        new_files: Option<Arc<ShelvedNew>>,
    },
}

impl Version {
    pub fn shelf(oid: String, name: String, new_files: Option<ShelvedNew>) -> Self {
        Self::Shelf {
            spec: format!("{SHELF_SPEC}{oid}"),
            oid,
            name,
            new_files: new_files.map(Arc::new),
        }
    }

    /// The stash commit of the shelf `spec` asks for.
    pub fn shelf_of(spec: &str) -> Option<&str> {
        spec.trim().strip_prefix(SHELF_SPEC)
    }

    /// A shelf's new files; `None` for another version or without any.
    pub fn shelved_new(&self) -> Option<&ShelvedNew> {
        match self {
            Self::Shelf { new_files, .. } => new_files.as_deref(),
            _ => None,
        }
    }

    /// The commit the file at `path` is read from; `None` for the working
    /// copy.
    pub fn oid_of(&self, path: &str) -> Option<&str> {
        match self.shelved_new() {
            Some(new) if new.paths.contains(path) => Some(&new.oid),
            _ => self.oid(),
        }
    }

    pub fn is_working_copy(&self) -> bool {
        *self == Self::WorkingCopy
    }

    /// The commit read; `None` for the working copy.
    pub fn oid(&self) -> Option<&str> {
        match self {
            Self::WorkingCopy => None,
            Self::Ref { oid, .. } | Self::Commit { oid, .. } | Self::Shelf { oid, .. } => Some(oid),
        }
    }

    /// The ref followed, in full.
    pub fn ref_name(&self) -> Option<&str> {
        match self {
            Self::Ref { name, .. } => Some(name),
            _ => None,
        }
    }

    /// What asks for this version again: empty for the working copy, the
    /// ref's full name, the commit, or `shelf:` and the shelf's.
    pub fn spec(&self) -> &str {
        if let Self::Shelf { spec, .. } = self {
            return spec;
        }
        self.ref_name().or(self.oid()).unwrap_or_default()
    }

    /// The name to show: a commit's subject (its short hash without one);
    /// empty for the working copy.
    pub fn display_name(&self) -> &str {
        match self {
            Self::WorkingCopy => "",
            Self::Ref { short_name, .. } => short_name,
            Self::Commit { oid, subject } if subject.is_empty() => {
                oid.get(..SHORT_OID).unwrap_or(oid)
            }
            Self::Commit { subject, .. } => subject,
            Self::Shelf { name, .. } => name,
        }
    }

    /// Whether this is what `spec` asks for: the working copy (empty), the
    /// ref, or the commit read, also when it is read as a ref's.
    pub fn is(&self, spec: &str) -> bool {
        let spec = spec.trim();
        match self {
            Self::WorkingCopy => spec.is_empty(),
            Self::Ref {
                name,
                short_name,
                oid,
            } => [name, short_name, oid].iter().any(|n| *n == spec),
            Self::Commit { oid, .. } => oid == spec,
            Self::Shelf { spec: own, .. } => own == spec,
        }
    }

    /// The name to show for `spec` when nothing has it any more: without a
    /// ref's namespace, a commit's hash short.
    pub fn name_of(spec: &str) -> &str {
        let spec = Self::shelf_of(spec).unwrap_or(spec);
        for namespace in ["refs/heads/", "refs/tags/", "refs/remotes/"] {
            if let Some(name) = spec.strip_prefix(namespace) {
                return name;
            }
        }
        let is_hash = spec.len() >= 40 && spec.bytes().all(|b| b.is_ascii_hexdigit());
        if is_hash {
            &spec[..SHORT_OID]
        } else {
            spec
        }
    }

    fn of_ref(found: &Ref) -> Self {
        Self::Ref {
            name: found.name.clone(),
            short_name: found.short_name.clone(),
            oid: found.commit().to_owned(),
        }
    }

    /// The version `spec` names without asking git: nothing for the working
    /// copy, a ref by its full name, or by a short one only one ref has.
    /// `None`: git has to resolve it to a commit.
    pub fn find(spec: &str, refs: &[Ref]) -> Option<Self> {
        let spec = spec.trim();
        if spec.is_empty() {
            return Some(Self::WorkingCopy);
        }
        if let Some(found) = refs.iter().find(|r| r.name == spec) {
            return Some(Self::of_ref(found));
        }
        // Some tag's short name may be another ref's full one.
        if spec.starts_with("refs/") {
            return None;
        }
        let mut named = refs.iter().filter(|r| r.short_name == spec);
        match (named.next(), named.next()) {
            (Some(found), None) => Some(Self::of_ref(found)),
            _ => None,
        }
    }

    /// This version once the refs are `refs`: the followed ref where it
    /// points now, `None` when it is gone.
    pub fn followed(&self, refs: &[Ref]) -> Option<Self> {
        let Some(name) = self.ref_name() else {
            return Some(self.clone());
        };
        refs.iter().find(|r| r.name == name).map(Self::of_ref)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::{RefKind, Tracking};

    fn named(name: &str, short: &str, kind: RefKind, oid: &str) -> Ref {
        Ref {
            name: name.to_owned(),
            kind,
            short_name: short.to_owned(),
            target: oid.to_owned(),
            peeled: None,
            upstream: None,
            tracking: Tracking::default(),
            is_head: false,
            symref_target: None,
            worktree: None,
            committed_at: None,
            checked_out_at: None,
        }
    }

    #[test]
    fn finds_refs_and_follows_them() {
        let mut refs = vec![
            named("refs/heads/main", "main", RefKind::Branch, "aaaaaaaaaa"),
            named("refs/heads/v1", "v1", RefKind::Branch, "bbbbbbbbbb"),
            named("refs/tags/v1", "v1", RefKind::Tag, "cccccccccc"),
        ];
        assert_eq!(Version::find("  ", &refs), Some(Version::WorkingCopy));
        let main = Version::find("main", &refs).unwrap();
        assert_eq!(main, Version::find("refs/heads/main", &refs).unwrap());
        assert_eq!(
            (main.spec(), main.display_name()),
            ("refs/heads/main", "main")
        );
        assert!(["main", "refs/heads/main", "aaaaaaaaaa"]
            .iter()
            .all(|spec| main.is(spec)));
        assert!(!main.is("") && !main.is("v1") && Version::WorkingCopy.is(" "));
        // git picks between a branch and a tag of one name.
        assert_eq!(Version::find("v1", &refs), None);
        assert_eq!(Version::find("main~2", &refs), None);
        refs[0].target = "dddddddddd".to_owned();
        assert_eq!(main.followed(&refs).unwrap().oid(), Some("dddddddddd"));
        refs.remove(0);
        assert_eq!(main.followed(&refs), None);
        let mut commit = Version::Commit {
            oid: "aaaaaaaaaa".to_owned(),
            subject: String::new(),
        };
        assert_eq!(commit.display_name(), "aaaaaaa");
        if let Version::Commit { subject, .. } = &mut commit {
            *subject = "Add a file".to_owned();
        }
        assert_eq!(
            (commit.display_name(), commit.spec()),
            ("Add a file", "aaaaaaaaaa")
        );
        assert_eq!(Version::name_of("refs/remotes/origin/x"), "origin/x");
        assert_eq!(Version::name_of(&"ab".repeat(20)), "abababa");
        assert_eq!(commit.followed(&refs), Some(commit));
    }

    #[test]
    fn a_shelf_reads_its_new_files_from_their_own_commit() {
        let new = ShelvedNew {
            oid: "bbbbbbbbbb".to_owned(),
            paths: BTreeSet::from(["src/new.rs".to_owned()]),
        };
        let shelf = Version::shelf("aaaaaaaaaa".to_owned(), "Fix".to_owned(), Some(new));
        assert_eq!(
            (shelf.spec(), shelf.display_name()),
            ("shelf:aaaaaaaaaa", "Fix")
        );
        assert_eq!(Version::shelf_of(shelf.spec()), Some("aaaaaaaaaa"));
        assert_eq!(Version::shelf_of("aaaaaaaaaa"), None);
        assert!(shelf.is("shelf:aaaaaaaaaa") && !shelf.is("aaaaaaaaaa") && !shelf.is(""));
        assert_eq!(shelf.oid_of("src/new.rs"), Some("bbbbbbbbbb"));
        assert_eq!(shelf.oid_of("src/old.rs"), Some("aaaaaaaaaa"));
        assert_eq!(shelf.followed(&[]), Some(shelf));
        let spec = format!("shelf:{}", "ab".repeat(20));
        assert_eq!(Version::name_of(&spec), "abababa");
    }
}
