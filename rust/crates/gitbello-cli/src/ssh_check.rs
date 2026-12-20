//! `ssh-check <host|ssh-url> [--trust <fingerprint>] [--timeout <s>]
//! [--standin] [--ssh-config <file>]`: connects to an SSH host as gitbello
//! does and prints the class of a failure (with the host key's fingerprint
//! when it is unknown) or the git it found, with the time to connect, to
//! the first command and of a round trip. `--trust` first adds the key
//! with that fingerprint to known_hosts (the user's, or the one the
//! `--ssh-config` file names); `--standin` lets `*.standin` hosts run
//! through the stand-in.

use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::ssh::{self, ConnectClass, Host};

pub fn run(args: &[String]) -> Result<()> {
    let mut host = None;
    let mut trust = None;
    let mut timeout = ssh::CONNECT_TIMEOUT;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--trust" => trust = Some(it.next().context("--trust needs a fingerprint")?.clone()),
            "--timeout" => {
                let secs: u64 = it
                    .next()
                    .context("--timeout needs seconds")?
                    .parse()
                    .context("--timeout needs whole seconds")?;
                timeout = Duration::from_secs(secs);
            }
            "--standin" => ssh::enable_stand_in(),
            "--ssh-config" => {
                let file = it.next().context("--ssh-config needs a file")?;
                ssh::configure(ssh::Settings {
                    ssh: None,
                    args: vec!["-F".into(), file.into()],
                    env: Vec::new(),
                });
            }
            other if host.is_none() => host = Some(other.to_owned()),
            other => bail!("unexpected argument `{other}`"),
        }
    }
    let text = host.context("ssh-check needs a host or an ssh:// URL")?;
    let host = Host::parse(&text).with_context(|| format!("not a host: {text}"))?;
    println!("host: {host}");

    if let Some(fingerprint) = trust {
        let started = Instant::now();
        let file = ssh::trust(&host, &fingerprint).map_err(|e| anyhow::anyhow!("{e}"))?;
        println!(
            "trusted: {fingerprint} in {} ({})",
            file.display(),
            ms(started)
        );
    }

    let started = Instant::now();
    let info = match ssh::connect(&host, timeout) {
        Ok(info) => info,
        Err(err) => {
            println!("class: {}", err.class.name());
            if let ConnectClass::UnknownHostKey {
                key_type,
                fingerprint,
            } = &err.class
            {
                println!("fingerprint: {key_type} {fingerprint}");
            }
            println!("error: {err}");
            if !err.message.is_empty() {
                println!("ssh said:\n{}", err.message);
            }
            println!("time: {}", ms(started));
            return Ok(());
        }
    };
    println!("connect: {}", ms(started));
    println!(
        "git: {} ({}) on {}",
        info.git, info.git_version, info.system
    );

    let started = Instant::now();
    let out = ssh::run(&host, r#""$GB_GIT" --version"#, b"", None, &mut |_| {})
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    println!(
        "first command: {} ({})",
        ms(started),
        String::from_utf8_lossy(&out.stdout).trim()
    );
    let mut trips: Vec<Duration> = (0..5)
        .map(|_| {
            let started = Instant::now();
            let _ = ssh::run(&host, ":", b"", None, &mut |_| {});
            started.elapsed()
        })
        .collect();
    trips.sort();
    println!(
        "round trip: {:.1} ms (median of 5)",
        trips[2].as_secs_f64() * 1000.0
    );
    Ok(())
}

fn ms(since: Instant) -> String {
    format!("{:.0} ms", since.elapsed().as_secs_f64() * 1000.0)
}
