//! `gitbello-cli profiles [--config <file>]`: the commit profiles saved in a
//! config file, the identities in use that no profile has, and who each Home
//! repository commits as (and through which profile). Read-only: it writes
//! neither the config, the library nor any git config.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::config::Config;
use gitbello_core::identity::IdentitySource;
use gitbello_core::library;
use gitbello_core::paths;
use gitbello_core::profiles::{profile_file, profile_use, root_file, ProfileHow, Signing};
use gitbello_core::runtime::Runtime;

const WAIT: Duration = Duration::from_secs(60);

pub fn run(args: &[String]) -> Result<()> {
    let mut chosen: Option<PathBuf> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--config" => chosen = Some(iter.next().context("--config needs a file")?.into()),
            other => bail!("profiles: unexpected argument {other}"),
        }
    }
    // As the app: --config or GITBELLO_CONFIG (a scratch config, with the
    // library beside it), else the real config and the data dir's library.
    let scratch = chosen.or_else(|| std::env::var_os("GITBELLO_CONFIG").map(PathBuf::from));
    let file = match &scratch {
        Some(file) => file.clone(),
        None => paths::config_file().context("no config directory on this system")?,
    };
    println!("# {}", file.display());
    let library_dir = match &scratch {
        Some(file) => file.parent().map(Path::to_path_buf),
        None => paths::data_dir(),
    };
    let config = Config::load(&file)?;
    let mut rt = Runtime::new(config, Some(file.clone()))?;
    // A missing library file stays missing (loading one would import and save it).
    let library = library_dir
        .map(|dir| dir.join(library::FILE_NAME))
        .filter(|path| path.is_file());
    if let Some(error) = rt.load_library(library) {
        println!("library: {error}");
    }
    let dir = rt.profiles_dir().context("no profiles folder")?;
    println!("profiles folder: {}", dir.display());
    let root = root_file(&dir);
    println!(
        "root file: {}{}",
        root.display(),
        if root.is_file() { "" } else { " (missing)" }
    );

    let started = Instant::now();
    rt.load_identities();
    while rt.identities().is_none() {
        rt.poll();
        if started.elapsed() > WAIT {
            bail!("reading Home's identities took over {}s", WAIT.as_secs());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let read = started.elapsed();

    let overview = rt.profiles_overview();
    println!("\nprofiles ({}):", overview.profiles.len());
    for row in &overview.profiles {
        let p = &row.profile;
        let signing = match &p.signing {
            Signing::Off => "off".to_owned(),
            Signing::Ssh(key) => format!("ssh {key}"),
            Signing::Gpg(key) => format!("gpg {key}"),
        };
        let file = profile_file(&dir, &p.id);
        println!(
            "  {} · {}{} · {} <{}> · signing {}",
            p.id,
            p.label,
            if p.global { " · Global" } else { "" },
            p.name,
            p.email,
            signing
        );
        for folder in &p.folders {
            println!("    folder {folder}");
        }
        for repo in &row.linked {
            println!("    linked {}", repo.display());
        }
        if !file.is_file() {
            println!("    file missing: {}", file.display());
        }
    }
    println!("\nin use, not saved ({}):", overview.in_use.len());
    for known in &overview.in_use {
        let global = if known.global {
            " · Global setting"
        } else {
            ""
        };
        println!("  {} <{}>{global}", known.name, known.email);
    }
    let homes = rt.home_identities().unwrap_or_default();
    println!("\nhome repositories ({}):", homes.len());
    for home in homes {
        let who = match &home.identity {
            None => "no name and email".to_owned(),
            Some(identity) => {
                let how = match profile_use(rt.profiles(), &dir, identity, home.git_dir.as_deref())
                {
                    Some(used) => match used.how {
                        ProfileHow::Repository => format!("{} · This repository", used.label),
                        ProfileHow::Folder(folder) => format!("{} · Folder {folder}", used.label),
                        ProfileHow::Global => format!("{} · Global setting", used.label),
                    },
                    None => source(&identity.source),
                };
                format!("{} <{}> · {how}", identity.name, identity.email)
            }
        };
        let link = home
            .linked(&dir)
            .map(|id| format!(" [linked {id}]"))
            .unwrap_or_default();
        println!("  {}{link}: {who}", home.repo.display());
    }
    println!("\nread in {} ms", read.as_millis());
    Ok(())
}

fn source(source: &IdentitySource) -> String {
    match source {
        IdentitySource::Repository => "This repository".into(),
        IdentitySource::Global => "Global setting".into(),
        IdentitySource::Include(file) => format!("Included by {file}"),
        IdentitySource::System => "System setting".into(),
        IdentitySource::Environment => "Environment".into(),
    }
}
