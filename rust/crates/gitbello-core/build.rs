//! Lists the bundled `.gitignore` templates (`templates/gitignore`, see its
//! README) for `new_repo::GITIGNORE_TEMPLATES`: the project templates at the
//! top and the editors and systems in `Global/`, each sorted by name.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let root = Path::new(&env::var("CARGO_MANIFEST_DIR").expect("manifest dir"))
        .join("templates")
        .join("gitignore");
    let mut out = String::from("&[\n");
    for (dir, global) in [(root.clone(), false), (root.join("Global"), true)] {
        println!("cargo:rerun-if-changed={}", dir.display());
        for (name, path) in templates(&dir) {
            println!("cargo:rerun-if-changed={}", path.display());
            writeln!(
                out,
                "    GitignoreTemplate {{ name: {name:?}, global: {global}, text: include_str!({:?}) }},",
                path.display().to_string()
            )
            .expect("write");
        }
    }
    out.push(']');
    let dest = PathBuf::from(env::var("OUT_DIR").expect("out dir")).join("gitignore_templates.rs");
    fs::write(dest, out).expect("write the template list");
}

/// The `<name>.gitignore` files of `dir`, sorted by name ignoring case.
fn templates(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .expect("templates/gitignore")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter_map(|path| {
            let name = path
                .file_name()?
                .to_str()?
                .strip_suffix(".gitignore")?
                .to_owned();
            Some((name, path))
        })
        .collect();
    found.sort_by_key(|(name, _)| name.to_lowercase());
    found
}
