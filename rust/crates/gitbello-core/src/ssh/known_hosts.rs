//! Trusting a host key: appending exactly the key the user was shown to the
//! known_hosts file ssh reads. Never prompts, never replaces a key.

use std::collections::HashMap;
use std::env;
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::connect::{ConnectClass, ConnectError};
use super::location::Host;
use super::transport::{self, Settings};

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[(n >> (18 - 6 * i)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Standard base64 (padding optional); `None` on any other character.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.trim_end_matches('=').bytes() {
        let value = ALPHABET.iter().position(|&a| a == c)?;
        acc = (acc << 6) | u32::try_from(value).ok()?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((acc >> bits) & 0xff).ok()?);
        }
    }
    Some(out)
}

/// `SHA256:<base64 without padding>` of a public key blob, as ssh shows it.
pub fn fingerprint(blob: &[u8]) -> String {
    let digest = Sha256::digest(blob);
    format!("SHA256:{}", base64_encode(&digest).trim_end_matches('='))
}

/// The known_hosts host part: `name`, or `[name]:port` off port 22.
pub fn host_pattern(name: &str, port: u16) -> String {
    if port == 22 {
        name.to_owned()
    } else {
        format!("[{name}]:{port}")
    }
}

/// `ssh -G` output as key → values (keys lowercase; a key given twice
/// keeps its first value, as ssh does).
pub fn parse_config(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in text.lines() {
        if let Some((key, value)) = line.trim().split_once(' ') {
            map.entry(key.to_lowercase())
                .or_insert_with(|| value.trim().to_owned());
        }
    }
    map
}

/// A `~`-relative path from ssh's config, expanded to the home folder
/// (USERPROFILE on Windows, as ssh.exe does; HOME elsewhere).
fn expand_home(path: &str) -> PathBuf {
    let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) else {
        return PathBuf::from(path);
    };
    let vars: &[&str] = if cfg!(windows) {
        &["USERPROFILE", "HOME"]
    } else {
        &["HOME"]
    };
    let home = vars
        .iter()
        .find_map(|v| env::var_os(v).filter(|h| !h.is_empty()))
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join(rest)
}

/// The key lines (`type base64`) of known_hosts text, comments left out.
pub fn scanned_keys(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let (_host, kind, key) = (words.next()?, words.next()?, words.next()?);
            Some((kind.to_owned(), key.to_owned()))
        })
        .collect()
}

/// Where ssh would look for `host`'s key and what it would call it, from
/// `ssh -G`.
struct Target {
    /// The name ssh looks the key up under (HostKeyAlias, else HostName).
    name: String,
    port: u16,
    file: PathBuf,
    hashed: bool,
}

fn target(host: &Host, settings: &Settings) -> io::Result<Target> {
    let config = parse_config(&transport::ssh_config(host, settings)?);
    let hostname = config
        .get("hostname")
        .cloned()
        .unwrap_or_else(|| host.name.clone());
    let name = config
        .get("hostkeyalias")
        .filter(|a| !a.is_empty() && *a != "none")
        .cloned()
        .unwrap_or_else(|| hostname.clone());
    let port = config
        .get("port")
        .and_then(|p| p.parse().ok())
        .or(host.port)
        .unwrap_or(22);
    let file = config
        .get("userknownhostsfile")
        .and_then(|files| files.split_whitespace().next().map(str::to_owned))
        .unwrap_or_else(|| "~/.ssh/known_hosts".to_owned());
    let hashed = config.get("hashknownhosts").is_some_and(|v| v == "yes");
    Ok(Target {
        name,
        port,
        file: expand_home(&file),
        hashed,
    })
}

/// Appends `host`'s key with `fingerprint` (as shown in an
/// [`ConnectClass::UnknownHostKey`]) to the user's known_hosts, hashed when
/// ssh hashes them. The key is read again over a fresh connection, and refused if
/// the host no longer offers one with that fingerprint.
pub fn trust(
    host: &Host,
    fingerprint_shown: &str,
    settings: &Settings,
    timeout: Duration,
) -> Result<PathBuf, ConnectError> {
    let fail = |message: String| ConnectError::new(host.to_string(), ConnectClass::Other, message);
    let target = target(host, settings).map_err(|e| fail(format!("ssh -G failed: {e}")))?;
    let scanned = transport::offered_keys(host, settings, timeout)
        .map_err(|e| fail(format!("could not read {host}'s host key: {e}")))?;
    let key = scanned_keys(&scanned).into_iter().find(|(_, key)| {
        base64_decode(key).is_some_and(|blob| fingerprint(&blob) == fingerprint_shown)
    });
    let Some((kind, key)) = key else {
        return Err(fail(format!(
            "{host} no longer offers the key {fingerprint_shown}; nothing was trusted"
        )));
    };
    let mut line = format!("{} {kind} {key}", host_pattern(&target.name, target.port));
    if target.hashed {
        line = transport::hash_line(&line, settings)
            .map_err(|e| fail(format!("hashing the known_hosts entry failed: {e}")))?;
    }
    append_line(&target.file, &line)
        .map_err(|e| fail(format!("could not write {}: {e}", target.file.display())))?;
    Ok(target.file)
}

/// Appends `line` to `file`, after a newline if the file lacks a final one.
fn append_line(file: &std::path::Path, line: &str) -> io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let ends_open = std::fs::read(file)
        .ok()
        .is_some_and(|bytes| !bytes.is_empty() && !bytes.ends_with(b"\n"));
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)?;
    if ends_open {
        out.write_all(b"\n")?;
    }
    out.write_all(format!("{line}\n").as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_and_fingerprints_match_ssh() {
        for (raw, encoded) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (b"\xff\x00\xfe", "/wD+"),
        ] {
            assert_eq!(base64_encode(raw), encoded);
            assert_eq!(base64_decode(encoded).as_deref(), Some(raw));
        }
        assert_eq!(base64_decode("Zm9v!"), None);
        // `ssh-keygen -lf` of this public key prints this fingerprint.
        let key = "AAAAC3NzaC1lZDI1NTE5AAAAIDLzDZTo9jvZjk+2a/YkkgZ85ygW56EZojhmbKbIvLyH";
        let blob = base64_decode(key).unwrap();
        assert_eq!(
            fingerprint(&blob),
            "SHA256:sndVyC7OFbYyWHIpUwpSk65EfYCpdirNZO2GiVxy0zQ"
        );
        assert_eq!(host_pattern("box", 22), "box");
        assert_eq!(host_pattern("127.0.0.1", 2221), "[127.0.0.1]:2221");
    }

    #[test]
    fn reads_ssh_config_and_known_hosts_lines() {
        let config = parse_config(
            "user me\nhostname 10.0.0.5\nport 2221\nhashknownhosts yes\nuserknownhostsfile ~/.ssh/known_hosts ~/.ssh/known_hosts2\nhostname ignored\n",
        );
        assert_eq!(config["hostname"], "10.0.0.5");
        assert_eq!(config["port"], "2221");
        assert_eq!(
            config["userknownhostsfile"],
            "~/.ssh/known_hosts ~/.ssh/known_hosts2"
        );
        assert!(expand_home("~/.ssh/known_hosts").ends_with(".ssh/known_hosts"));
        assert_eq!(expand_home("/etc/x"), PathBuf::from("/etc/x"));

        let scan = "# 127.0.0.1:2221 SSH-2.0-OpenSSH_9.9\n[127.0.0.1]:2221 ssh-ed25519 AAAAC3Nz\n[127.0.0.1]:2221 ssh-rsa AAAAB3Nz\n";
        assert_eq!(
            scanned_keys(scan),
            vec![
                ("ssh-ed25519".to_owned(), "AAAAC3Nz".to_owned()),
                ("ssh-rsa".to_owned(), "AAAAB3Nz".to_owned())
            ]
        );
    }

    #[test]
    fn appends_after_a_missing_final_newline() {
        let dir = env::temp_dir().join(format!("gitbello known hösts {}", std::process::id()));
        let file = dir.join("sub").join("known_hosts");
        append_line(&file, "a ssh-ed25519 AAAA").unwrap();
        std::fs::write(&file, "a ssh-ed25519 AAAA").unwrap();
        append_line(&file, "b ssh-ed25519 BBBB").unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(text, "a ssh-ed25519 AAAA\nb ssh-ed25519 BBBB\n");
    }
}
