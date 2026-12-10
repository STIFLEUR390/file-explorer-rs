//! System queries on Linux: the same names and signatures as `unported/sys.rs`, which every
//! function not ported yet still comes from (the glob below).

pub(crate) use super::super::unported::sys::*;

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

// ─── Locale

/// The UI language: `ARKE_LANG` when set, else the system's (`LANG` or `LC_MESSAGES`), as a
/// `ll-RR` code (`fr-FR`), else English.
pub(crate) fn ui_locale() -> String {
    if let Ok(lang) = std::env::var("ARKE_LANG")
        && !lang.trim().is_empty()
    {
        return lang;
    }
    std::env::var("LC_ALL")
        .or_else(|_| std::env::var("LC_MESSAGES"))
        .or_else(|_| std::env::var("LANG"))
        .ok()
        .and_then(|value| locale_code(&value))
        .unwrap_or_else(|| "en".to_owned())
}

/// The user's locale as the system spells it (`fr_FR.UTF-8`), for display.
pub(crate) fn user_locale_name() -> String {
    std::env::var("LC_ALL")
        .or_else(|_| std::env::var("LANG"))
        .unwrap_or_else(|_| "en_US.UTF-8".to_owned())
}

/// `fr_FR.UTF-8` -> `fr-FR`, `C`/`POSIX`/empty -> `None`.
fn locale_code(value: &str) -> Option<String> {
    let base = value.split(['.', '@']).next()?.trim();
    if base.is_empty() || base == "C" || base == "POSIX" {
        return None;
    }
    let mut parts = base.split(['_', '-']);
    let language = parts.next()?;
    if language.is_empty() {
        return None;
    }
    Some(match parts.next() {
        Some(region) => format!("{}-{}", language.to_lowercase(), region.to_uppercase()),
        None => language.to_lowercase(),
    })
}

// ─── Time

/// Now and the local offset, read from the C library's time zone rules.
pub(crate) fn clock() -> arke_core::index_query::Clock {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    arke_core::index_query::Clock {
        now,
        utc_offset: local_broken_down(now).1,
    }
}

/// `secs` broken down into the local time zone: (year, month, day, hour, minute, offset seconds
/// from UTC).
pub(crate) fn local_broken_down(secs: i64) -> ((i32, u32, u32, u32, u32), i64) {
    let time = secs.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: `time` is a valid time_t and `tm` is a valid `tm` to write.
    if unsafe { libc::localtime_r(&raw const time, &raw mut tm) }.is_null() {
        return ((1970, 1, 1, 0, 0), 0);
    }
    (
        (
            tm.tm_year + 1900,
            (tm.tm_mon + 1).cast_unsigned(),
            tm.tm_mday.cast_unsigned(),
            tm.tm_hour.cast_unsigned(),
            tm.tm_min.cast_unsigned(),
        ),
        tm.tm_gmtoff,
    )
}

// ─── Drives: the mounts Linux reports

/// The fixed drives' roots: the root of the tree and every local disk.
pub(crate) fn fixed_drive_roots() -> Vec<PathBuf> {
    arke_platform::linux::mounts::fixed_roots()
        .into_iter()
        .filter(|root| !arke_platform::linux::mounts::is_pseudo(&fs_of(root)))
        .collect()
}

/// The network drives' roots: remote file systems mounted locally.
pub(crate) fn network_drive_roots() -> Vec<PathBuf> {
    arke_platform::linux::mounts::network_roots()
}

/// Whether `path` is on a remote file system.
pub(crate) fn is_network_path(path: &Path) -> bool {
    arke_platform::linux::mounts::is_network(path)
}

/// The file system type at `root`, empty when unknown.
fn fs_of(root: &Path) -> String {
    arke_platform::linux::mounts::fs_name(root).unwrap_or_default()
}

/// Lowers this thread's I/O priority, as the Windows side does in the background.
pub(crate) fn lower_io_priority() {
    arke_platform::linux::lower_io_priority();
}

/// The process's memory use: (private, peak private, resident, peak resident) bytes, from
/// `/proc/self/status`.
pub(crate) fn memory_use() -> Option<(u64, u64, u64, u64)> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let kb = |name: &str| -> Option<u64> {
        status
            .lines()
            .find(|line| line.starts_with(name))
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|value| value.parse::<u64>().ok())
            .map(|value| value * 1024)
    };
    Some((
        kb("VmData:")?,
        kb("VmPeak:")?,
        kb("VmRSS:")?,
        kb("VmHWM:")?,
    ))
}

// ─── Drives coming and going

/// Watches the mount table and reports a change whenever a disk is plugged in, mounted or removed.
///
/// `/proc/self/mounts` can't be watched (it is a kernel file, and inotify on it says nothing), so
/// a thread reads it a few times a minute: the list is one small file, and the sidebar only asks
/// for its places again when it changed.
pub(crate) fn watch_drives() -> flume::Receiver<arke_platform::DriveEvent> {
    let (tx, rx) = flume::unbounded();
    arke_platform::spawn_thread("mounts", move || {
        let mut last = mount_table();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(5));
            let now = mount_table();
            if now != last {
                last = now;
                if tx.send(arke_platform::DriveEvent::Changed).is_err() {
                    // The app is gone: nothing left to tell.
                    return;
                }
            }
        }
    });
    rx
}

/// The mount points a place is shown for, as one comparable string.
fn mount_table() -> String {
    let mut roots = arke_platform::linux::mounts::fixed_roots();
    roots.extend(arke_platform::linux::mounts::network_roots());
    roots
        .iter()
        .map(|root| root.to_string_lossy())
        .collect::<Vec<_>>()
        .join("\n")
}

// ─── A background process is worth starting

/// Whether there is room to start background work: always, outside Windows' memory-pressure API.
pub(crate) fn background_work_ok() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_codes() {
        assert_eq!(locale_code("fr_FR.UTF-8").as_deref(), Some("fr-FR"));
        assert_eq!(locale_code("de_DE@euro").as_deref(), Some("de-DE"));
        assert_eq!(locale_code("ja").as_deref(), Some("ja"));
        assert_eq!(locale_code("C"), None);
        assert_eq!(locale_code("POSIX"), None);
        assert_eq!(locale_code(""), None);
    }

    #[test]
    fn time_breaks_down_locally() {
        let ((year, month, day, ..), offset) = local_broken_down(0);
        assert_eq!((year, month, day), (1970, 1, 1));
        assert!(offset.abs() < 24 * 3600);
    }
}
