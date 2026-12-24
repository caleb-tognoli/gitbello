//! The Files view's state as one text, kept between launches with the other
//! views' (`ui_state`): the version, the tabs and the open folders.

use toml::{Table, Value};

use super::tabs::Tabs;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Saved {
    /// What asks for the version ([`super::version::Version::spec`]).
    pub version: String,
    pub tabs: Tabs,
    pub open_folders: Vec<String>,
}

impl Saved {
    pub fn is_empty(&self) -> bool {
        self.version.is_empty() && self.tabs.all().is_empty() && self.open_folders.is_empty()
    }

    pub fn to_text(&self) -> String {
        let tabs = self
            .tabs
            .all()
            .iter()
            .map(|tab| {
                let mut table = Table::new();
                table.insert("path".into(), Value::String(tab.path.clone()));
                if tab.preview {
                    table.insert("preview".into(), Value::Boolean(true));
                }
                if !tab.view.is_empty() {
                    table.insert("view".into(), Value::String(tab.view.clone()));
                }
                Value::Table(table)
            })
            .collect();
        let recent = self
            .tabs
            .recent()
            .into_iter()
            .filter_map(|at| i64::try_from(at).ok())
            .map(Value::Integer)
            .collect();
        let folders = self
            .open_folders
            .iter()
            .map(|f| Value::String(f.clone()))
            .collect();
        let mut table = Table::new();
        table.insert("version".into(), Value::String(self.version.clone()));
        table.insert("open_folders".into(), Value::Array(folders));
        table.insert("recent".into(), Value::Array(recent));
        table.insert("tabs".into(), Value::Array(tabs));
        table.to_string()
    }

    /// `None` for a text that is not a saved state; anything unknown or
    /// missing in one is left out.
    pub fn parse(text: &str) -> Option<Self> {
        let table: Table = text.parse().ok()?;
        let list = |key: &str| {
            let items = table.get(key).and_then(Value::as_array);
            items.map_or(&[][..], |items| &items[..])
        };
        let text = |value: Option<&Value>| {
            value
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_default()
        };
        let recent: Vec<usize> = list("recent")
            .iter()
            .filter_map(|at| usize::try_from(at.as_integer()?).ok())
            .collect();
        let tabs = list("tabs").iter().map(|tab| {
            let preview = tab.get("preview").and_then(Value::as_bool);
            (
                text(tab.get("path")),
                preview.unwrap_or(false),
                text(tab.get("view")),
            )
        });
        Some(Self {
            version: text(table.get("version")),
            tabs: Tabs::restored(tabs, &recent),
            open_folders: list("open_folders")
                .iter()
                .filter_map(|f| f.as_str().map(str::to_owned))
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_reads_back_as_it_was() {
        let mut tabs = Tabs::default();
        tabs.open("src/a \"b\".rs", true);
        tabs.open("docs/é.md", false);
        let first = tabs.all()[0].id;
        tabs.set_view(first, "line=12\nx");
        tabs.select(first);
        let saved = Saved {
            version: "refs/heads/main".to_owned(),
            tabs,
            open_folders: vec!["docs".to_owned(), "src/ñ".to_owned()],
        };
        assert_eq!(Saved::parse(&saved.to_text()), Some(saved));
        assert_eq!(
            Saved::parse(&Saved::default().to_text()),
            Some(Saved::default())
        );
    }

    #[test]
    fn a_broken_state_is_left_out() {
        assert_eq!(Saved::parse("not = ["), None);
        assert_eq!(Saved::parse(""), Some(Saved::default()));
        let odd = "version = 3\nrecent = [-1, \"x\", 0]\ntabs = [1, { path = \"a\" }, {}]\n";
        let saved = Saved::parse(odd).unwrap();
        assert_eq!(saved.version, "");
        assert_eq!(saved.tabs.current().map(|t| t.path.as_str()), Some("a"));
        assert_eq!(saved.tabs.all().len(), 1);
    }
}
