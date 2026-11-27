//! The whitespace repository `fixture --whitespace` adds: `whitespace`, for
//! the smoke test and screenshots of Ignore whitespace in read-only diffs.
//!
//! Two commits. The second wraps `src/app.rs` in a module (every line
//! re-indented) and renames one call, only re-indents `style.css` with
//! tabs and trailing spaces, renames `old notes.txt` to `notes.txt` with a
//! trailing space added, and adds `added.txt`.

use std::fs;
use std::path::Path;

use anyhow::Result;

use crate::fixture::Git;

const APP: &str = "\
use std::fmt;

pub struct Greeter {
    name: String,
    count: u32,
}

impl Greeter {
    pub fn new(name: &str) -> Self {
        Self { name: name.to_owned(), count: 0 }
    }

    pub fn greet(&mut self) -> String {
        self.count += 1;
        format!(\"Hello, {}! ({})\", self.name, self.count)
    }
}

impl fmt::Display for Greeter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, \"{}\", self.name)
    }
}
";

const STYLE: &str = "\
body {
  margin: 0;
  font-family: sans-serif;
}

.header {
  padding: 8px;
  color: #333;
}
";

const NOTES: &str = "Notes\n\n- whitespace\n- renames\n";

pub fn build(git: &Git<'_>, dir: &Path) -> Result<()> {
    let repo = dir.join("whitespace");
    fs::create_dir_all(repo.join("src"))?;
    git.run(&repo, &["init", "--quiet", "--initial-branch=main"], None)?;
    git.run(&repo, &["config", "core.autocrlf", "false"], None)?;
    let put = |file: &str, content: &str| fs::write(repo.join(file), content);
    put("src/app.rs", APP)?;
    put("style.css", STYLE)?;
    put("old notes.txt", NOTES)?;
    git.run(&repo, &["add", "--all"], None)?;
    git.run(
        &repo,
        &["commit", "--quiet", "-F", "-"],
        Some("Add the greeter"),
    )?;

    let mut app = String::from("pub mod greeter {\n");
    for line in APP.lines() {
        if line.is_empty() {
            app.push('\n');
        } else {
            app.push_str("    ");
            app.push_str(&line.replace(
                "self.count += 1;",
                "self.count = self.count.saturating_add(1);",
            ));
            app.push('\n');
        }
    }
    app.push_str("}\n");
    put("src/app.rs", &app)?;
    let style: String = STYLE
        .lines()
        .map(|l| match l.strip_prefix("  ") {
            Some(rest) => format!("\t{rest}  \n"),
            None => format!("{l}\n"),
        })
        .collect();
    put("style.css", &style)?;
    git.run(&repo, &["mv", "old notes.txt", "notes.txt"], None)?;
    put("notes.txt", &NOTES.replace("- renames", "- renames "))?;
    put("added.txt", "A new file.\n")?;
    git.run(&repo, &["add", "--all"], None)?;
    git.run(
        &repo,
        &["commit", "--quiet", "-F", "-"],
        Some("Wrap the greeter in a module"),
    )?;
    Ok(())
}
