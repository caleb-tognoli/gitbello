//! Whether a folder lives on a network or remote file system (an SMB share,
//! a mapped drive, `\\wsl$`, NFS, sshfs and other FUSE mounts). File events
//! there come late, only for this machine's own edits, or not at all, so the
//! runtime refreshes such a worktree by polling (ARCHITECTURE §3.6).

use std::path::Path;

/// Whether `path` is on a network or remote file system. A path that cannot
/// be checked counts as local.
pub fn is_remote(path: &Path) -> bool {
    imp::is_remote(path)
}

/// Linux file system types (`/proc/self/mountinfo`) whose files can change
/// on another machine: network file systems, 9P (WSL's `/mnt/c`) and FUSE
/// mounts (sshfs, rclone, s3fs, …; `fuseblk` is a local disk).
pub fn is_remote_fs_type(fs_type: &str) -> bool {
    const REMOTE: &[&str] = &[
        "nfs",
        "nfs4",
        "cifs",
        "smb3",
        "smbfs",
        "9p",
        "v9fs",
        "drvfs",
        "ncpfs",
        "afs",
        "ceph",
        "glusterfs",
        "lustre",
        "gpfs",
        "davfs",
        "sshfs",
        "fuse",
        "virtiofs",
    ];
    REMOTE.contains(&fs_type) || fs_type.starts_with("fuse.")
}

/// The file system type of the mount holding `path` (absolute, resolved),
/// from the text of `/proc/self/mountinfo`: the longest mount point that
/// contains it.
pub fn mountinfo_fs_type<'a>(mountinfo: &'a str, path: &Path) -> Option<&'a str> {
    let mut best: Option<(usize, &str)> = None;
    for line in mountinfo.lines() {
        // id parent major:minor root mount-point options [optional…] - type source super
        let mut fields = line.split(' ');
        let Some(point) = fields.nth(4) else {
            continue;
        };
        let Some(fs_type) = fields.skip_while(|f| *f != "-").nth(1) else {
            continue;
        };
        let point = unescape_octal(point);
        if path.starts_with(&point) && best.is_none_or(|(len, _)| point.len() >= len) {
            best = Some((point.len(), fs_type));
        }
    }
    best.map(|(_, fs_type)| fs_type)
}

/// Whether the mount holding `path` is remote, from the output of macOS's
/// `mount`: local file systems carry the `local` option there.
pub fn mount_output_is_remote(output: &str, path: &Path) -> bool {
    let mut best: Option<(usize, bool)> = None;
    for line in output.lines() {
        // "//me@nas/share on /Volumes/share (smbfs, nodev, nosuid, mounted by me)"
        let Some((_, rest)) = line.split_once(" on ") else {
            continue;
        };
        let Some((point, options)) = rest.rsplit_once(" (") else {
            continue;
        };
        let local = options
            .trim_end_matches(')')
            .split(", ")
            .any(|option| option == "local");
        if path.starts_with(point) && best.is_none_or(|(len, _)| point.len() >= len) {
            best = Some((point.len(), !local));
        }
    }
    best.is_some_and(|(_, remote)| remote)
}

/// Mount points in mountinfo escape spaces, tabs, newlines and backslashes
/// as `\040`-style octal.
fn unescape_octal(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 4 <= bytes.len() {
            let digits = &bytes[i + 1..i + 4];
            if digits.iter().all(|d| (b'0'..=b'7').contains(d)) {
                let value = digits.iter().fold(0u32, |v, d| v * 8 + u32::from(d - b'0'));
                if let Ok(byte) = u8::try_from(value) {
                    out.push(byte);
                    i += 4;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    const DRIVE_REMOTE: u32 = 4;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }

    pub fn is_remote(path: &Path) -> bool {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return rest.starts_with("UNC\\") || rest.starts_with("unc\\");
        }
        // `\\server\share`, `\\wsl$\…`, `\\wsl.localhost\…`.
        if text.starts_with(r"\\") || text.starts_with("//") {
            return true;
        }
        if !crate::library::has_drive_letter(path) {
            return false;
        }
        let root: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .take(2)
            .chain([u16::from(b'\\'), 0])
            .collect();
        // SAFETY: `root` is a NUL-terminated wide string ("Z:\").
        unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_REMOTE }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::path::Path;

    pub fn is_remote(path: &Path) -> bool {
        let Ok(mountinfo) = std::fs::read_to_string("/proc/self/mountinfo") else {
            return false;
        };
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        super::mountinfo_fs_type(&mountinfo, &path).is_some_and(super::is_remote_fs_type)
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::path::Path;
    use std::process::Command;

    pub fn is_remote(path: &Path) -> bool {
        let Ok(output) = Command::new("/sbin/mount").output() else {
            return false;
        };
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        super::mount_output_is_remote(&String::from_utf8_lossy(&output.stdout), &path)
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod imp {
    use std::path::Path;

    pub fn is_remote(_path: &Path) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUNTINFO: &str = "\
22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
40 22 0:35 / /mnt/nas rw,relatime shared:20 - nfs4 nas:/export rw
41 40 8:3 / /mnt/nas/local rw - ext4 /dev/sda3 rw
42 22 0:40 / /home/me/remote\\040box rw,nosuid - fuse.sshfs me@box:/srv rw
43 22 0:41 / /mnt/c rw,noatime - 9p drvfs rw
44 22 8:4 / /media/usb rw - fuseblk /dev/sdb1 rw
";

    #[test]
    fn finds_the_mount_of_a_path_and_whether_it_is_remote() {
        let kind = |path: &str| mountinfo_fs_type(MOUNTINFO, Path::new(path));
        assert_eq!(kind("/home/me/code"), Some("ext4"));
        assert_eq!(kind("/mnt/nas/repo"), Some("nfs4"));
        assert_eq!(kind("/mnt/nas/local/repo"), Some("ext4"));
        assert_eq!(kind("/mnt/nasty"), Some("ext4"));
        assert_eq!(kind("/home/me/remote box/repo"), Some("fuse.sshfs"));
        assert_eq!(kind("/mnt/c/Users/me/repo"), Some("9p"));
        for remote in ["nfs4", "cifs", "fuse.sshfs", "fuse.rclone", "9p"] {
            assert!(is_remote_fs_type(remote), "{remote}");
        }
        for local in ["ext4", "btrfs", "fuseblk", "tmpfs", "overlay", "zfs"] {
            assert!(!is_remote_fs_type(local), "{local}");
        }

        let mount = "\
/dev/disk3s1s1 on / (apfs, sealed, local, read-only, journaled)
/dev/disk3s5 on /System/Volumes/Data (apfs, local, journaled, nobrowse, protect)
//me@nas/projects on /Volumes/projects (smbfs, nodev, nosuid, mounted by me)
me@box:/srv on /Users/me/remote (macfuse, nodev, nosuid, synchronous, mounted by me)
";
        let remote = |path: &str| mount_output_is_remote(mount, Path::new(path));
        assert!(!remote("/System/Volumes/Data/Users/me/code"));
        assert!(remote("/Volumes/projects/site"));
        assert!(remote("/Users/me/remote/repo"));
        assert!(!remote("/Users/me/code"));
    }

    #[cfg(windows)]
    #[test]
    fn shares_are_remote_and_local_drives_are_not() {
        assert!(is_remote(Path::new(r"\\nas\projects\site")));
        assert!(is_remote(Path::new(r"\\wsl$\Ubuntu\home\me")));
        assert!(is_remote(Path::new(r"\\?\UNC\nas\projects")));
        assert!(!is_remote(Path::new(r"\\?\C:\Windows")));
        assert!(!is_remote(&std::env::temp_dir()));
    }
}
