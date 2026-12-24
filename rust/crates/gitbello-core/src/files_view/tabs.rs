//! The Files view's open files, as tabs: at most one of them is the preview
//! tab, which the next file looked at replaces. Which tab was looked at when
//! decides the one shown after the current one closes.

use std::path::{Component, Path};

use super::listing::slashed;

pub type TabId = u64;

/// `path` as a tab has it, from the repository's root and `/`-separated;
/// `None` for one that leaves the repository.
pub fn tab_path(path: &str) -> Option<String> {
    let path = slashed(path);
    let mut names = Vec::new();
    for part in Path::new(&path).components() {
        match part {
            Component::Normal(name) => names.push(name.to_string_lossy()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!names.is_empty()).then(|| names.join("/"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    /// Never used again for another file.
    pub id: TabId,
    /// From the repository's root, `/`-separated.
    pub path: String,
    /// The next file opened without keeping it takes this tab's place.
    pub preview: bool,
    /// What the UI keeps with the tab (its scroll position), saved with it.
    pub view: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tabs {
    tabs: Vec<Tab>,
    current: Option<TabId>,
    /// The tabs in the order they were last looked at, the current one last.
    recent: Vec<TabId>,
    last_id: TabId,
}

impl Tabs {
    /// The tabs as they stand in the row, with the ones last looked at from
    /// `recent` (indexes, oldest first; the last one is current).
    pub fn restored(
        tabs: impl IntoIterator<Item = (String, bool, String)>,
        recent: &[usize],
    ) -> Self {
        let mut restored = Self::default();
        for (path, preview, view) in tabs {
            let Some(path) = tab_path(&path).filter(|p| !restored.has_path(p)) else {
                continue;
            };
            let preview = preview && !restored.tabs.iter().any(|t| t.preview);
            let id = restored.new_id();
            restored.tabs.push(Tab {
                id,
                path,
                preview,
                view,
            });
            restored.recent.push(id);
        }
        for &at in recent {
            if let Some(id) = restored.tabs.get(at).map(|t| t.id) {
                restored.look_at(id);
            }
        }
        restored.current = restored.recent.last().copied();
        restored
    }

    pub fn all(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn current(&self) -> Option<&Tab> {
        self.tab(self.current?)
    }

    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn has_path(&self, path: &str) -> bool {
        self.of_path(path).is_some()
    }

    /// Indexes of the tabs in the order they were last looked at.
    pub fn recent(&self) -> Vec<usize> {
        self.recent
            .iter()
            .filter_map(|&id| self.position(id))
            .collect()
    }

    fn of_path(&self, path: &str) -> Option<TabId> {
        self.tabs.iter().find(|t| t.path == path).map(|t| t.id)
    }

    fn position(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn new_id(&mut self) -> TabId {
        self.last_id += 1;
        self.last_id
    }

    fn look_at(&mut self, id: TabId) {
        self.recent.retain(|&r| r != id);
        self.recent.push(id);
        self.current = Some(id);
    }

    /// Shows the file `path`: in its tab when it has one, else in the
    /// preview tab's place, or in a new tab after the current one (always
    /// when `keep`, which makes it no preview).
    pub fn open(&mut self, path: &str, keep: bool) {
        if let Some(id) = self.of_path(path) {
            self.look_at(id);
            if keep {
                self.keep(id);
            }
            return;
        }
        let id = self.new_id();
        let tab = Tab {
            id,
            path: path.to_owned(),
            preview: !keep,
            view: String::new(),
        };
        let preview = self.tabs.iter().position(|t| t.preview);
        match preview.filter(|_| !keep) {
            Some(at) => {
                let old = std::mem::replace(&mut self.tabs[at], tab);
                self.recent.retain(|&r| r != old.id);
            }
            None => {
                let at = self
                    .current
                    .and_then(|id| self.position(id))
                    .map_or(self.tabs.len(), |at| at + 1);
                self.tabs.insert(at, tab);
            }
        }
        self.look_at(id);
    }

    /// Whether another tab is current now.
    pub fn select(&mut self, id: TabId) -> bool {
        if self.current == Some(id) || self.position(id).is_none() {
            return false;
        }
        self.look_at(id);
        true
    }

    /// Shows the next tab in the row (or the one before), around its end.
    pub fn step(&mut self, forward: bool) -> bool {
        let count = self.tabs.len();
        let Some(at) = self.current.and_then(|id| self.position(id)) else {
            return false;
        };
        let to = if forward { at + 1 } else { at + count - 1 } % count;
        self.select(self.tabs[to].id)
    }

    /// Makes a preview tab stay.
    pub fn keep(&mut self, id: TabId) -> bool {
        match self.tabs.iter_mut().find(|t| t.id == id) {
            Some(tab) => std::mem::take(&mut tab.preview),
            None => false,
        }
    }

    /// Closes a tab; when it was current, the one looked at before shows.
    pub fn close(&mut self, id: TabId) -> bool {
        let Some(at) = self.position(id) else {
            return false;
        };
        self.tabs.remove(at);
        self.recent.retain(|&r| r != id);
        if self.current == Some(id) {
            self.current = self.recent.last().copied();
        }
        true
    }

    /// Moves a tab to index `to` of the row.
    pub fn move_to(&mut self, id: TabId, to: usize) -> bool {
        let Some(at) = self.position(id) else {
            return false;
        };
        let to = to.min(self.tabs.len() - 1);
        if to == at {
            return false;
        }
        let tab = self.tabs.remove(at);
        self.tabs.insert(to, tab);
        true
    }

    pub fn set_view(&mut self, id: TabId, view: &str) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            view.clone_into(&mut tab.view);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The row: `*` before the current tab, the preview tab in brackets.
    fn row(tabs: &Tabs) -> String {
        let current = tabs.current().map(|t| t.id);
        let names: Vec<String> = tabs
            .all()
            .iter()
            .map(|t| {
                let name = if t.preview {
                    format!("[{}]", t.path)
                } else {
                    t.path.clone()
                };
                if Some(t.id) == current {
                    format!("*{name}")
                } else {
                    name
                }
            })
            .collect();
        names.join(" ")
    }

    fn id(tabs: &Tabs, path: &str) -> TabId {
        tabs.of_path(path).unwrap()
    }

    #[test]
    fn the_preview_tab_is_replaced_until_it_is_kept() {
        let mut tabs = Tabs::default();
        assert!(!tabs.step(true));
        tabs.open("a", true);
        tabs.open("b", true);
        tabs.select(id(&tabs, "a"));
        tabs.open("c", false);
        assert_eq!(row(&tabs), "a *[c] b");
        let first = id(&tabs, "c");
        tabs.open("d", false);
        assert_eq!(row(&tabs), "a *[d] b");
        assert_ne!(id(&tabs, "d"), first);
        // In its own place, whichever tab is current.
        tabs.select(id(&tabs, "b"));
        tabs.open("e", false);
        assert_eq!(row(&tabs), "a *[e] b");
        // A kept one goes beside it.
        tabs.open("f", true);
        assert_eq!(row(&tabs), "a [e] *f b");
        tabs.open("e", false);
        assert_eq!(row(&tabs), "a *[e] f b");
        tabs.open("e", true);
        tabs.open("g", false);
        assert_eq!(row(&tabs), "a e *[g] f b");
        assert!(tabs.keep(id(&tabs, "g")));
        assert!(!tabs.keep(id(&tabs, "g")));
    }

    #[test]
    fn closing_shows_the_last_tab_looked_at() {
        let mut tabs = Tabs::default();
        for path in ["a", "b", "c", "d"] {
            tabs.open(path, true);
        }
        tabs.select(id(&tabs, "a"));
        tabs.select(id(&tabs, "c"));
        assert!(tabs.close(id(&tabs, "c")));
        assert_eq!(row(&tabs), "*a b d");
        assert!(tabs.close(id(&tabs, "b")));
        assert_eq!(row(&tabs), "*a d");
        assert!(tabs.close(id(&tabs, "a")));
        assert_eq!(row(&tabs), "*d");
        assert!(tabs.close(id(&tabs, "d")));
        assert_eq!(
            tabs,
            Tabs {
                last_id: 4,
                ..Tabs::default()
            }
        );
        assert!(!tabs.close(4));
    }

    #[test]
    fn tabs_move_and_step_around() {
        let mut tabs = Tabs::default();
        for path in ["a", "b", "c"] {
            tabs.open(path, true);
        }
        assert!(tabs.move_to(id(&tabs, "c"), 0));
        assert_eq!(row(&tabs), "*c a b");
        assert!(tabs.move_to(id(&tabs, "c"), 9));
        assert!(!tabs.move_to(id(&tabs, "c"), 9));
        assert_eq!(row(&tabs), "a b *c");
        assert!(tabs.step(true));
        assert_eq!(row(&tabs), "*a b c");
        assert!(tabs.step(false));
        assert_eq!(row(&tabs), "a b *c");
    }

    #[test]
    fn a_tab_never_leaves_the_repository() {
        assert_eq!(tab_path("src\\a b/é.rs"), Some("src/a b/é.rs".to_owned()));
        assert_eq!(tab_path("./src//a"), Some("src/a".to_owned()));
        for path in ["", ".", "../a", "src/../../a", "/etc/passwd"] {
            assert_eq!(tab_path(path), None, "{path}");
        }
    }

    #[test]
    fn restoring_keeps_the_order_looked_at() {
        let tab = |path: &str, preview| (path.to_owned(), preview, String::new());
        let mut tabs = Tabs::restored(
            [
                tab("a", false),
                tab("b", true),
                tab("a", false),
                tab("../x", false),
                tab("c", true),
            ],
            &[2, 0, 1, 9],
        );
        assert_eq!(row(&tabs), "a *[b] c");
        assert_eq!(tabs.recent(), [2, 0, 1]);
        tabs.close(id(&tabs, "b"));
        assert_eq!(row(&tabs), "*a c");
        assert_eq!(row(&Tabs::restored([], &[0])), "");
    }
}
