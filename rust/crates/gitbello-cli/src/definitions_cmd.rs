//! `definitions`: where a name is defined, as Peek definition finds it.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{bail, Context, Result};
use gitbello_core::code_intel::{
    outline, CodeIntel, Heuristics, LookupRequest, Origin, TreeVersion,
};
use gitbello_core::git::CancelToken;
use gitbello_core::highlight::{detect, line_text, Syntax};

/// `definitions <root> <name> [--rev <rev> | --index] [--at <file>:<line>[:<column>]]
/// [--body] [--time]`, or `definitions <root> --outline <file>`: prints the
/// definitions of a name, best first, or every one a file has (read-only).
pub fn definitions(args: &[String]) -> Result<()> {
    let mut words = Vec::new();
    let mut version = TreeVersion::Working;
    let mut origin = None;
    let (mut body, mut time, mut file) = (false, false, None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--rev" => {
                version = TreeVersion::Rev(rest.next().context("--rev needs a revision")?.clone());
            }
            "--index" => version = TreeVersion::Index,
            "--at" => {
                let at = rest.next().context("--at needs <file>:<line>")?;
                let mut parts = at.splitn(3, ':');
                origin = Some(Origin {
                    path: PathBuf::from(parts.next().unwrap_or_default()),
                    line: parts.next().context("--at needs a line")?.parse()?,
                    column: parts.next().map_or(Ok(0), str::parse)?,
                    text: None,
                });
            }
            "--outline" => file = Some(rest.next().context("--outline needs a file")?.clone()),
            "--body" => body = true,
            "--time" => time = true,
            other if other.starts_with("--") => bail!("unknown option {other}"),
            _ => words.push(arg.clone()),
        }
    }
    let root = words.first().context("definitions needs a worktree root")?;
    if let Some(file) = file {
        let text = std::fs::read(Path::new(root).join(&file))?;
        let lines: Vec<String> = text
            .split(|&b| b == b'\n')
            .take(64)
            .map(line_text)
            .collect();
        let language = detect(Path::new(&file), lines.first().map(String::as_str));
        let started = Instant::now();
        let found = outline(&Syntax::new(language, &lines), &text);
        let took = started.elapsed();
        for d in &found {
            let scope = d.scope.as_ref().map_or(String::new(), |s| format!("{s}."));
            println!(
                "{:>6} {:<9} {scope}{} ({}-{})",
                d.line,
                d.kind.id(),
                d.name,
                d.first_line,
                d.last_line
            );
        }
        if time {
            println!("{} definitions in {took:.1?}", found.len());
        }
        return Ok(());
    }
    let name = words.get(1).context("definitions needs a name")?;
    let backend = crate::repo_cmds::backend()?;
    let request = LookupRequest {
        name: name.clone(),
        version,
        origin,
    };
    let started = Instant::now();
    let lookup = Heuristics {
        backend: &backend,
        toplevel: Path::new(root),
    }
    .definitions(&request, &CancelToken::new())
    .context("the lookup failed")?;
    let took = started.elapsed();
    for f in &lookup.found {
        let d = &f.definition;
        let scope = d.scope.as_deref().unwrap_or("-");
        let mark = if d.declaration { " (declaration)" } else { "" };
        println!("{}:{}  {}  {scope}{mark}", f.path, d.line, d.kind.id());
        if body {
            for (i, line) in f.lines.iter().enumerate() {
                println!("  {:>5}  {}", d.first_line as usize + i, line_text(line));
            }
        }
    }
    let more = if lookup.more { "+" } else { "" };
    println!("{}{more} definitions", lookup.found.len());
    if time {
        println!("in {took:.0?}");
    }
    Ok(())
}
