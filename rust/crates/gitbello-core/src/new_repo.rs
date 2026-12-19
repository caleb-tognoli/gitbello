//! Options of the Create, Initialize folder and Clone flows (UX.md Home)
//! and the starter files they write.

use std::fs;
use std::io;
use std::path::Path;

/// Message of the first commit Create and Initialize folder can make.
pub const FIRST_COMMIT_MESSAGE: &str = "Initial commit";

/// A bundled `.gitignore` template (see `templates/gitignore/README.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GitignoreTemplate {
    /// The file's name without `.gitignore`: "Rust", "VisualStudio", "macOS".
    pub name: &'static str,
    /// An editor's or a system's files (github/gitignore's `Global/`), which
    /// suit the global ignore file, rather than a project's.
    pub global: bool,
    pub text: &'static str,
}

/// Every bundled template: the projects' first, then the editors' and
/// systems', each sorted by name (listed by `build.rs`).
pub const GITIGNORE_TEMPLATES: &[GitignoreTemplate] =
    include!(concat!(env!("OUT_DIR"), "/gitignore_templates.rs"));

pub fn gitignore_template(name: &str) -> Option<&'static str> {
    find_template(name).map(|t| t.text)
}

pub fn find_template(name: &str) -> Option<&'static GitignoreTemplate> {
    GITIGNORE_TEMPLATES.iter().find(|t| t.name == name)
}

/// Files or folders at a project's top that tell which templates suit it:
/// a name (`Cargo.toml`), a folder (`ProjectSettings/`) or an extension
/// (`*.csproj`), and the templates it suggests.
const TEMPLATE_MARKERS: &[(&str, &[&str])] = &[
    ("Cargo.toml", &["Rust"]),
    ("project.godot", &["Godot"]),
    ("package.json", &["Node"]),
    ("bun.lock", &["bun"]),
    ("bun.lockb", &["bun"]),
    ("deno.json", &["Deno"]),
    ("deno.jsonc", &["Deno"]),
    ("next.config.js", &["Nextjs"]),
    ("next.config.mjs", &["Nextjs"]),
    ("next.config.ts", &["Nextjs"]),
    ("angular.json", &["Angular"]),
    ("pyproject.toml", &["Python"]),
    ("requirements.txt", &["Python"]),
    ("setup.py", &["Python"]),
    ("Pipfile", &["Python"]),
    ("go.mod", &["Go"]),
    ("pom.xml", &["Maven", "Java"]),
    ("build.gradle", &["Gradle", "Java"]),
    ("build.gradle.kts", &["Gradle", "Kotlin"]),
    ("settings.gradle", &["Gradle"]),
    ("*.sln", &["VisualStudio"]),
    ("*.csproj", &["VisualStudio"]),
    ("*.fsproj", &["VisualStudio"]),
    ("*.vbproj", &["VisualStudio"]),
    ("*.uproject", &["UnrealEngine"]),
    ("ProjectSettings/", &["Unity"]),
    ("Gemfile", &["Ruby"]),
    ("composer.json", &["Composer"]),
    ("artisan", &["Laravel"]),
    ("pubspec.yaml", &["Dart"]),
    ("CMakeLists.txt", &["CMake"]),
    ("mix.exs", &["Elixir"]),
    ("rebar.config", &["Erlang"]),
    ("stack.yaml", &["Haskell"]),
    ("*.cabal", &["Haskell"]),
    ("Package.swift", &["Swift"]),
    ("build.zig", &["Zig"]),
    ("gleam.toml", &["Gleam"]),
    ("Project.toml", &["Julia"]),
    ("*.Rproj", &["R"]),
    ("DESCRIPTION", &["R"]),
    ("dune-project", &["OCaml"]),
    ("flake.nix", &["Nix"]),
    ("default.nix", &["Nix"]),
    ("*.tf", &["Terraform"]),
    ("*.tex", &["TeX"]),
    ("*.kicad_pro", &["KiCad"]),
    ("*.qbs", &["Qt"]),
    ("*.pro", &["Qt"]),
    ("build.sbt", &["Scala"]),
    ("project.clj", &["Leiningen"]),
    ("*.nimble", &["Nim"]),
    ("foundry.toml", &["Solidity-Remix"]),
];

/// The templates that suit a folder holding `entries` (its top-level names;
/// folders end with `/`), best guesses first, then the template of the
/// system `os` names (`std::env::consts::OS`); each once.
pub fn suggested_templates(entries: &[String], os: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for (marker, names) in TEMPLATE_MARKERS {
        let hit = entries.iter().any(|entry| match marker.strip_prefix('*') {
            Some(ext) => !entry.ends_with('/') && entry.ends_with(ext) && entry.len() > ext.len(),
            None => entry == marker,
        });
        if hit {
            for name in *names {
                if let Some(t) = find_template(name).filter(|t| !out.contains(&t.name)) {
                    out.push(t.name);
                }
            }
        }
    }
    let system = match os {
        "windows" => Some("Windows"),
        "macos" => Some("macOS"),
        "linux" | "freebsd" | "openbsd" | "netbsd" => Some("Linux"),
        _ => None,
    };
    if let Some(t) = system.and_then(find_template) {
        out.push(t.name);
    }
    out
}

/// The top-level names of `folder` for [`suggested_templates`] (folders with
/// a trailing `/`); empty when it cannot be read.
pub fn folder_entries(folder: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                name + "/"
            } else {
                name
            }
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateOptions {
    pub initial_branch: String,
    /// Name of a [`GITIGNORE_TEMPLATES`] entry.
    pub gitignore: Option<String>,
    /// Writes `README.md` with the folder name as its title.
    pub readme: bool,
    /// Commits every file after `git init` (when there is any).
    pub first_commit: bool,
    /// Initializes a folder that has files (Initialize folder) instead of a
    /// missing or empty one (Create).
    pub existing: bool,
}

impl CreateOptions {
    pub fn new(initial_branch: &str) -> Self {
        Self {
            initial_branch: initial_branch.to_owned(),
            gitignore: None,
            readme: false,
            first_commit: false,
            existing: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CloneOptions {
    /// Checks out this branch instead of the remote's default.
    pub branch: Option<String>,
    pub submodules: bool,
}

/// Why `path` cannot be initialized in place, or `None`: it must be an
/// existing folder that is not a repository yet.
pub fn init_folder_error(path: &Path) -> Option<&'static str> {
    if path.as_os_str().is_empty() {
        return Some("Choose a folder.");
    }
    if !path.is_dir() {
        return Some("Choose an existing folder.");
    }
    if path.join(".git").exists() {
        return Some("This folder is already a git repository.");
    }
    None
}

/// Writes the template and README that `options` asks for, leaving files
/// that exist alone.
pub fn write_starter_files(path: &Path, options: &CreateOptions) -> io::Result<()> {
    if let Some(text) = options.gitignore.as_deref().and_then(gitignore_template) {
        write_new(&path.join(".gitignore"), text)?;
    }
    if options.readme {
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        write_new(&path.join("README.md"), &format!("# {name}\n"))?;
    }
    Ok(())
}

/// Whether `path` has anything besides `.git` to commit.
pub fn has_files(path: &Path) -> bool {
    fs::read_dir(path).is_ok_and(|entries| {
        entries
            .filter_map(Result::ok)
            .any(|e| e.file_name() != ".git")
    })
}

fn write_new(path: &Path, text: &str) -> io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_template_has_content() {
        let mut names = std::collections::HashSet::new();
        for t in GITIGNORE_TEMPLATES {
            assert!(!t.text.trim().is_empty(), "{}", t.name);
            // macOS keeps a literal CR inside `Icon[\r]`, as upstream has it.
            assert!(!t.text.contains("\r\n"), "{}: LF line ends", t.name);
            assert!(names.insert(t.name), "{} twice", t.name);
            assert_eq!(gitignore_template(t.name), Some(t.text));
        }
        assert!(GITIGNORE_TEMPLATES.len() > 200);
        let at = |name: &str| GITIGNORE_TEMPLATES.iter().position(|t| t.name == name);
        assert!(
            at("Rust") < at("Zig") && at("Zig") < at("macOS"),
            "projects first, by name"
        );
        assert!(find_template("macOS").is_some_and(|t| t.global));
        assert!(find_template("Rust").is_some_and(|t| !t.global));
        assert_eq!(gitignore_template("Cobol"), None);
    }

    #[test]
    fn suggests_templates_from_a_folders_files() {
        let names = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            suggested_templates(&names(&["Cargo.toml", "src/", "project.godot"]), "windows"),
            ["Rust", "Godot", "Windows"]
        );
        assert_eq!(
            suggested_templates(&names(&["App.csproj", "App.sln", "pom.xml"]), "macos"),
            ["Maven", "Java", "VisualStudio", "macOS"]
        );
        assert_eq!(
            suggested_templates(
                &names(&["ProjectSettings/", "Gemfile/", ".csproj"]),
                "linux"
            ),
            ["Unity", "Linux"],
            "a folder named like a file, or a bare extension, is no marker"
        );
        assert_eq!(suggested_templates(&[], "haiku"), Vec::<&str>::new());
        for (marker, list) in TEMPLATE_MARKERS {
            for name in *list {
                assert!(find_template(name).is_some(), "{marker} -> {name}");
            }
        }
    }
}
