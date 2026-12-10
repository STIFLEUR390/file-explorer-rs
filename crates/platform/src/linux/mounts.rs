//! Mounts, free space and file system names, as Linux reports them.
//!
//! `/proc/self/mounts` is one line per mount (`source target type options dump pass`) with
//! `\040`-style escapes in the names. Nothing here touches a disk: reading that file and
//! `statvfs` on a mount point is all it takes, so it is safe on the UI thread.

use std::path::{Path, PathBuf};

/// One mount point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mount {
    /// The device or remote share: `/dev/nvme0n1p2`, `nas:/docs`, `none`.
    pub source: String,
    /// Where it is mounted.
    pub target: PathBuf,
    /// The file system type: `ext4`, `btrfs`, `cifs`, `fuse.sshfs`, `proc`.
    pub fs: String,
}

/// File systems holding real files on a local device.
const LOCAL_FS: &[&str] = &[
    "ext2",
    "ext3",
    "ext4",
    "btrfs",
    "xfs",
    "f2fs",
    "bcachefs",
    "vfat",
    "exfat",
    "ntfs",
    "ntfs3",
    "zfs",
    "hfsplus",
    "udf",
    "iso9660",
];

/// File systems whose files live on another machine.
const REMOTE_FS: &[&str] = &[
    "nfs",
    "nfs4",
    "cifs",
    "smb3",
    "smbfs",
    "sshfs",
    "fuse.sshfs",
    "davfs",
    "fuse.rclone",
    "fuse.smbnetfs",
    "fuse.davfs2",
];

/// Mounts of the kernel's own interfaces, which are never places to browse.
const PSEUDO_FS: &[&str] = &[
    "proc",
    "sysfs",
    "devtmpfs",
    "devpts",
    "tmpfs",
    "cgroup",
    "cgroup2",
    "autofs",
    "securityfs",
    "debugfs",
    "tracefs",
    "configfs",
    "fusectl",
    "mqueue",
    "hugetlbfs",
    "pstore",
    "bpf",
    "binfmt_misc",
    "nsfs",
    "ramfs",
    "overlay",
    "squashfs",
];

/// Every mount, root first (the file is read in mount order, and `/` is mounted first).
pub fn mounts() -> Vec<Mount> {
    let Ok(text) = std::fs::read_to_string("/proc/self/mounts") else {
        return Vec::new();
    };
    text.lines().filter_map(parse_line).collect()
}

/// One line of `/proc/self/mounts`, `None` when it is malformed.
fn parse_line(line: &str) -> Option<Mount> {
    let mut fields = line.split(' ');
    let source = unescape(fields.next()?);
    let target = PathBuf::from(unescape(fields.next()?));
    let fs = fields.next()?.to_owned();
    (!source.is_empty() && !target.as_os_str().is_empty()).then_some(Mount {
        source,
        target,
        fs,
    })
}

/// `/proc/self/mounts` writes a space, a tab, a newline and a backslash as `\040`, `\011`,
/// `\012` and `\134`.
fn unescape(field: &str) -> String {
    if !field.contains('\\') {
        return field.to_owned();
    }
    let mut out = String::with_capacity(field.len());
    let mut rest = field;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let digits = rest.get(1..4).and_then(|d| u8::from_str_radix(d, 8).ok());
        match digits {
            Some(byte) if rest.len() >= 4 => {
                out.push(char::from(byte));
                rest = &rest[4..];
            }
            _ => {
                out.push('\\');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The mount points worth showing as places: the root, then every local disk, in the order the
/// system mounted them.
///
/// A mount under another one on the same device (a btrfs subvolume such as `/home`, a bind mount)
/// is left out: its parent already stands for that disk.
pub fn fixed_roots() -> Vec<PathBuf> {
    let mut kept: Vec<Mount> = Vec::new();
    for mount in mounts()
        .into_iter()
        .filter(|mount| LOCAL_FS.contains(&mount.fs.as_str()))
    {
        let inside_the_same_disk = kept
            .iter()
            .any(|seen| mount.target.starts_with(&seen.target) && seen.source == mount.source);
        if !inside_the_same_disk {
            kept.push(mount);
        }
    }
    kept.into_iter().map(|mount| mount.target).collect()
}

/// The mount points of remote file systems (`cifs`, `nfs`, `sshfs`…).
pub fn network_roots() -> Vec<PathBuf> {
    mounts()
        .into_iter()
        .filter(|mount| REMOTE_FS.contains(&mount.fs.as_str()))
        .map(|mount| mount.target)
        .collect()
}

/// The mount `path` is on: the longest mount point that is a parent of it.
pub fn mount_of(path: &Path) -> Option<Mount> {
    mounts()
        .into_iter()
        .filter(|mount| path.starts_with(&mount.target))
        .max_by_key(|mount| mount.target.as_os_str().len())
}

/// Whether `path` lives on another machine.
pub fn is_network(path: &Path) -> bool {
    mount_of(path).is_some_and(|mount| REMOTE_FS.contains(&mount.fs.as_str()))
}

/// The file system type at `path` (`ext4`, `cifs`…).
pub fn fs_name(path: &Path) -> Option<String> {
    mount_of(path).map(|mount| mount.fs)
}

/// Whether the file system type at `path` is one a local disk holds.
pub fn is_local(path: &Path) -> bool {
    mount_of(path).is_some_and(|mount| LOCAL_FS.contains(&mount.fs.as_str()))
}

/// Whether the file system type is a pseudo one, which is never browsed.
pub fn is_pseudo(fs: &str) -> bool {
    PSEUDO_FS.contains(&fs)
}

/// (free, total) bytes of the file system holding `path`, as `statvfs` reports them.
pub fn space(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt as _;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut info: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is NUL-terminated and `info` is a valid `statvfs` to write.
    if unsafe { libc::statvfs(path.as_ptr(), &raw mut info) } != 0 {
        return None;
    }
    let unit = u64::from(info.f_frsize);
    Some((
        info.f_bavail.saturating_mul(unit),
        info.f_blocks.saturating_mul(unit),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_round_trip() {
        assert_eq!(unescape(r"/media/a\040b"), "/media/a b");
        assert_eq!(unescape(r"/media/a\134b"), r"/media/a\b");
        assert_eq!(unescape("/media/plain"), "/media/plain");
        assert_eq!(unescape(r"trailing\"), r"trailing\");
    }

    #[test]
    fn parses_a_mount_line() {
        let mount = parse_line("/dev/sda1 / ext4 rw,relatime 0 0").expect("a mount");
        assert_eq!(mount.target, PathBuf::from("/"));
        assert_eq!(mount.fs, "ext4");
        assert!(parse_line("garbage").is_none());
    }

    #[test]
    fn this_machine_has_a_root() {
        assert!(mounts().iter().any(|mount| mount.target == Path::new("/")));
    }
}
