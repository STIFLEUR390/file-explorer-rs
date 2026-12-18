//! The desktop's trash can: the freedesktop.org Trash specification, which is nothing more than
//! two folders and a small text file per item.
//!
//! `$XDG_DATA_HOME/Trash` (by default `~/.local/share/Trash`) holds `files/` with what was thrown
//! away and `info/` with one `<name>.trashinfo` per item saying where it came from and when. The
//! desktop's own trash viewer (Nautilus, Dolphin) reads exactly that, so Arke's deletions show up
//! there and can be restored from either program.

use std::fmt::Write as _;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// The trash folder of the user's own files.
pub fn trash_dir() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| crate::paths::home_dir().map(|home| home.join(".local/share")))?;
    Some(data.join("Trash"))
}

/// Moves `path` to the trash, returning where it lies there (`…/files/<name>`), which is what
/// puts it back. Its own folder and name are kept, so the trash viewer can restore it too.
pub fn recycle(path: &Path) -> Result<PathBuf> {
    let trash = trash_dir().ok_or_else(|| Error::new(ErrorKind::NotFound, "no home folder"))?;
    recycle_into(&trash, path)
}

/// [`recycle`] into `trash`, which is what the tests use.
pub(crate) fn recycle_into(trash: &Path, path: &Path) -> Result<PathBuf> {
    let files = trash.join("files");
    let info = trash.join("info");
    std::fs::create_dir_all(&files)?;
    std::fs::create_dir_all(&info)?;
    let name = path
        .file_name()
        .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "no name to recycle"))?
        .to_string_lossy()
        .into_owned();
    // A name already in the trash gets a numbered one, as the desktops do.
    let mut candidate = name.clone();
    let mut n = 2;
    while files.join(&candidate).exists() || info.join(format!("{candidate}.trashinfo")).exists() {
        candidate = numbered(&name, n);
        n += 1;
    }
    let record = info.join(format!("{candidate}.trashinfo"));
    std::fs::write(&record, trash_info(path))?;
    let target = files.join(&candidate);
    match std::fs::rename(path, &target) {
        Ok(()) => Ok(target),
        Err(err) => {
            // Another file system: copy it over, then remove the original.
            let moved = if path.is_dir() {
                copy_tree(path, &target)
            } else {
                std::fs::copy(path, &target).map(|_| ())
            };
            if moved.is_err() {
                let _ = std::fs::remove_file(&record);
                return Err(err);
            }
            let removed = if path.is_dir() {
                std::fs::remove_dir_all(path)
            } else {
                std::fs::remove_file(path)
            };
            match removed {
                Ok(()) => Ok(target),
                Err(err) => {
                    let _ = std::fs::remove_file(&record);
                    let _ = remove_tree(&target);
                    Err(err)
                }
            }
        }
    }
}

/// The `.trashinfo` body: where it came from (percent-encoded, as the spec says) and when.
fn trash_info(path: &Path) -> String {
    let when = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let ((year, month, day, hour, minute, second), _) = crate::linux::local_parts(when);
    format!(
        "[Trash Info]\nPath={}\nDeletionDate={year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}\n",
        percent_encode(&path.to_string_lossy())
    )
}

/// Percent-encodes everything a URL can't carry as written, keeping `/` (the spec's own form for
/// a path).
fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(char::from(byte));
            }
            other => {
                out.push('%');
                let _ = write!(out, "{other:02X}");
            }
        }
    }
    out
}

/// `name.ext` -> `name.2.ext`, as the spec suggests.
fn numbered(name: &str, n: u32) -> String {
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => format!("{stem}.{n}.{extension}"),
        _ => format!("{name}.{n}"),
    }
}

fn copy_tree(source: &Path, target: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(source)?;
    if meta.file_type().is_symlink() {
        std::os::unix::fs::symlink(std::fs::read_link(source)?, target)?;
        return Ok(());
    }
    if !meta.is_dir() {
        std::fs::copy(source, target)?;
        return Ok(());
    }
    std::fs::create_dir_all(target)?;
    for item in std::fs::read_dir(source)? {
        let item = item?;
        copy_tree(&item.path(), &target.join(item.file_name()))?;
    }
    Ok(())
}

fn remove_tree(path: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(name: &str) -> std::io::Result<tempfile::NamedTempFile> {
        let file = tempfile::NamedTempFile::with_prefix(name)?;
        std::fs::write(file.path(), b"contents")?;
        Ok(file)
    }

    #[test]
    fn a_recycled_file_lands_in_files_with_its_record() {
        let trash = tempfile::tempdir().expect("a temp folder");
        let object = object("note").expect("a file");
        let kept = object.path().to_path_buf();
        // Keep the file alive after recycling: move it into a folder of its own first.
        let folder = tempfile::tempdir().expect("a temp folder");
        let path = folder.path().join("note.txt");
        std::fs::write(&path, b"contents").expect("write");
        drop(object);

        recycle_into(trash.path(), &path).expect("recycled");
        assert!(!path.exists());
        assert!(trash.path().join("files/note.txt").exists());
        let record = std::fs::read_to_string(trash.path().join("info/note.txt.trashinfo"))
            .expect("a record");
        assert!(record.starts_with("[Trash Info]"));
        assert!(record.contains("DeletionDate="));
        assert!(
            record.contains(&kept.to_string_lossy().replace("/note", ""))
                || record.contains("Path=/")
        );
    }

    #[test]
    fn a_name_already_there_gets_a_number() {
        let trash = tempfile::tempdir().expect("a temp folder");
        for _ in 0..2 {
            let folder = tempfile::tempdir().expect("a temp folder");
            let path = folder.path().join("note.txt");
            std::fs::write(&path, b"contents").expect("write");
            recycle_into(trash.path(), &path).expect("recycled");
        }
        assert!(trash.path().join("files/note.txt").exists());
        assert!(trash.path().join("files/note.2.txt").exists());
    }

    #[test]
    fn the_trash_lists_what_it_holds_and_puts_it_back() {
        let trash = tempfile::tempdir().expect("a temp folder");
        let folder = tempfile::tempdir().expect("a temp folder");
        let path = folder.path().join("note.txt");
        std::fs::write(&path, b"contents").expect("write");
        recycle_into(trash.path(), &path).expect("recycled");

        let entries = list_in(trash.path());
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "note.txt");
        // `from` is the folder it came from, with the name kept apart (that is what restoring
        // needs: a whole original path here would make a folder of the file's name).
        assert_eq!(entries[0].from, folder.path());
        assert_eq!(entries[0].size, 8);
        assert!(!entries[0].is_dir);
        assert!(entries[0].deleted.is_some());

        restore(&entries[0].now, &folder.path().join("back"), "note.txt").expect("restored");
        assert_eq!(
            std::fs::read(folder.path().join("back/note.txt")).expect("read"),
            b"contents"
        );
        assert!(list_in(trash.path()).is_empty(), "the record went with it");
    }

    #[test]
    fn purging_removes_the_item_and_its_record() {
        let trash = tempfile::tempdir().expect("a temp folder");
        let folder = tempfile::tempdir().expect("a temp folder");
        let path = folder.path().join("gone.txt");
        std::fs::write(&path, b"x").expect("write");
        recycle_into(trash.path(), &path).expect("recycled");
        let entries = list_in(trash.path());
        purge(&entries[0].now).expect("purged");
        assert!(list_in(trash.path()).is_empty());
        assert!(!entries[0].now.exists());
    }

    #[test]
    fn a_folder_is_counted_whole() {
        let trash = tempfile::tempdir().expect("a temp folder");
        let folder = tempfile::tempdir().expect("a temp folder");
        let dir = folder.path().join("tree");
        std::fs::create_dir(&dir).expect("mkdir");
        std::fs::write(dir.join("a"), b"1234").expect("write");
        recycle_into(trash.path(), &dir).expect("recycled");
        let entries = list_in(trash.path());
        assert!(entries[0].is_dir);
        assert_eq!(entries[0].size, 4);
    }

    #[test]
    fn paths_are_percent_encoded() {
        assert_eq!(percent_encode("/a b/c"), "/a%20b/c");
        assert_eq!(percent_encode("/é"), "/%C3%A9");
    }
}

/// One thing in the trash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashEntry {
    /// Where it lies now: `files/<name>`.
    pub now: PathBuf,
    /// The folder it came from.
    pub from: PathBuf,
    /// The name it had.
    pub name: String,
    /// When it was thrown away, when the record says.
    pub deleted: Option<std::time::SystemTime>,
    /// Its size (a folder's contents counted).
    pub size: u64,
    /// Whether it is a folder.
    pub is_dir: bool,
}

/// Everything in the trash, unsorted.
pub fn list() -> Vec<TrashEntry> {
    let Some(trash) = trash_dir() else {
        return Vec::new();
    };
    list_in(&trash)
}

/// [`list`] of the trash at `trash`, which is what the tests use.
pub(crate) fn list_in(trash: &Path) -> Vec<TrashEntry> {
    let info = trash.join("info");
    let files = trash.join("files");
    let Ok(records) = std::fs::read_dir(&info) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for record in records.flatten() {
        let path = record.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("trashinfo") {
            continue;
        }
        let Some(name) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".trashinfo"))
            .map(str::to_owned)
        else {
            continue;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        // `Path` is the item's whole original path, name included; the entry keeps the folder and
        // the name apart, since that is what putting it back needs.
        let mut original = None;
        let mut deleted = None;
        for line in text.lines() {
            if let Some(value) = line.strip_prefix("Path=") {
                original = Some(PathBuf::from(percent_decode(value.trim())));
            } else if let Some(value) = line.strip_prefix("DeletionDate=") {
                deleted = parse_date(value.trim());
            }
        }
        let Some(original) = original else {
            continue;
        };
        let from = original
            .parent()
            .map_or_else(PathBuf::new, Path::to_path_buf);
        // The record's own name wins (a file put back under the name it had), the trash file's
        // name is the fallback.
        let name = original
            .file_name()
            .map_or(name, |name| name.to_string_lossy().into_owned());
        let now = files.join(&name);
        let meta = std::fs::symlink_metadata(&now).ok();
        let is_dir = meta.as_ref().is_some_and(std::fs::Metadata::is_dir);
        entries.push(TrashEntry {
            size: size_of(&now),
            now,
            name,
            from,
            deleted,
            is_dir,
        });
    }
    entries
}

/// Puts an item back at `parent/name`, recreating the folder. Fails when the name is taken there.
pub fn restore(now: &Path, parent: &Path, name: &str) -> Result<()> {
    let target = parent.join(name);
    if target.exists() {
        return Err(Error::new(ErrorKind::AlreadyExists, "the name is taken"));
    }
    std::fs::create_dir_all(parent)?;
    move_item(now, &target)?;
    let _ = std::fs::remove_file(record_of(now));
    Ok(())
}

/// Deletes an item of the trash and its record for good.
pub fn purge(now: &Path) -> Result<()> {
    remove_tree(now)?;
    match std::fs::remove_file(record_of(now)) {
        Ok(()) => Ok(()),
        // The record may be gone already; the data is what mattered.
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// The record that names where `now` (`…/files/<name>`) came from.
fn record_of(now: &Path) -> PathBuf {
    let name = now
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    now.parent()
        .and_then(Path::parent)
        .map_or_default(|trash| trash.join("info").join(format!("{name}.trashinfo")))
}

/// Bytes a file or a folder takes.
fn size_of(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if !meta.is_dir() {
        return meta.len();
    }
    let Ok(items) = std::fs::read_dir(path) else {
        return 0;
    };
    items.flatten().map(|item| size_of(&item.path())).sum()
}

/// `2026-12-10T08:16:22` in the local time zone, as the specification writes it.
fn parse_date(text: &str) -> Option<std::time::SystemTime> {
    let mut parts = text.split(['T', '-', ':', ' ']);
    let year: i32 = parts.next()?.parse().ok()?;
    let month: i32 = parts.next()?.parse().ok()?;
    let day: i32 = parts.next()?.parse().ok()?;
    let hour: i32 = parts.next().unwrap_or("0").parse().ok()?;
    let minute: i32 = parts.next().unwrap_or("0").parse().ok()?;
    let second: i32 = parts.next().unwrap_or("0").parse().ok()?;
    // SAFETY: an all-zero `tm` is a valid value; every field `mktime` reads is set below.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = year - 1900;
    tm.tm_mon = month - 1;
    tm.tm_mday = day;
    tm.tm_hour = hour;
    tm.tm_min = minute;
    tm.tm_sec = second;
    tm.tm_isdst = -1;
    // SAFETY: `tm` is a fully set `tm`; `mktime` only reads it and writes its normalised fields.
    let secs = unsafe { libc::mktime(&raw mut tm) };
    if secs < 0 {
        return None;
    }
    std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(secs.cast_unsigned()))
}

/// The inverse of [`percent_encode`].
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && let Some(hex) = text.get(at + 1..at + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            at += 3;
            continue;
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `move_item` from the file operations module, kept private here to avoid a second copy.
fn move_item(source: &Path, target: &Path) -> Result<()> {
    crate::linux::fsops::move_item(source, target).map(|_| ())
}
