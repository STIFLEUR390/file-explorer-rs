//! Linux's [`Shell`]: the places the sidebar lists, opening a file with the desktop's own
//! program, and the file operations, on the same signatures the Windows implementation fills.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

use arke_core::failure::FailReason;
use rust_i18n::t;

use arke_platform::linux::fsops::{copy_item, move_item, remove};

use crate::platform::error::PlatformError;
use crate::platform::linux::sys;
use crate::platform::types::{
    ClipboardFiles, FileDetails, FileOp, Found, ItemFailure, OpOutcome, OpProgress, Placed,
    PutBack, RecycledItem, SettledOp, Undo, VolumeInfo,
};
use crate::shell::{KnownFolder, Permissions, Place, PlaceKind, Shell, ShellError, WindowRef};

/// The desktop's shell on Linux.
#[derive(Debug, Default)]
pub(crate) struct LinuxShell;

impl Shell for LinuxShell {
    /// The user's own folders from XDG, then every mounted disk and remote share.
    fn load_places(&self) -> Vec<Place> {
        let mut places = Vec::new();
        let Some(home) = crate::platform::paths::home_dir() else {
            return places;
        };
        places.push(Place {
            label: profile_label(&home),
            path: home.clone(),
            kind: PlaceKind::Folder(KnownFolder::Profile),
        });
        // `user-dirs.dirs` says where the desktop puts each of them; a folder that isn't there is
        // left out, as Explorer does with a missing known folder.
        for (known, key, fallback) in [
            (KnownFolder::Desktop, "XDG_DESKTOP_DIR", "Desktop"),
            (KnownFolder::Downloads, "XDG_DOWNLOAD_DIR", "Downloads"),
            (KnownFolder::Documents, "XDG_DOCUMENTS_DIR", "Documents"),
            (KnownFolder::Pictures, "XDG_PICTURES_DIR", "Pictures"),
            (KnownFolder::Music, "XDG_MUSIC_DIR", "Music"),
            (KnownFolder::Videos, "XDG_VIDEOS_DIR", "Videos"),
        ] {
            let path = user_dir(key, &home).unwrap_or_else(|| home.join(fallback));
            if path.is_dir() {
                places.push(Place {
                    label: t!(place_label_key(known)).into_owned(),
                    path,
                    kind: PlaceKind::Folder(known),
                });
            }
        }
        for root in sys::fixed_drive_roots() {
            places.push(Place {
                label: root.to_string_lossy().into_owned(),
                kind: PlaceKind::Drive {
                    remote: false,
                    space: arke_platform::linux::mounts::space(&root),
                },
                path: root,
            });
        }
        for root in sys::network_drive_roots() {
            places.push(Place {
                label: root.to_string_lossy().into_owned(),
                kind: PlaceKind::Drive {
                    remote: true,
                    space: None,
                },
                path: root,
            });
        }
        places
    }

    /// Opens a file or folder with the desktop's default program, without waiting for it.
    fn open(&self, path: &Path, _sort: Option<arke_core::SortSpec>) -> Result<(), ShellError> {
        let opened = std::process::Command::new("xdg-open")
            .arg(path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        match opened {
            Ok(_) => Ok(()),
            Err(err) => Err(PlatformError::Io(err).into()),
        }
    }

    /// `~`, `$VAR` and `${VAR}`, which is what a Linux user types.
    /// Opens the desktop's terminal in `dir`.
    fn open_terminal(&self, dir: &Path) -> Result<(), ShellError> {
        // Each terminal spells "start here" differently; `xdg-terminal-exec` inherits the folder
        // the process was started in, so it takes no option at all.
        const TERMINALS: &[(&str, Option<&str>)] = &[
            ("xdg-terminal-exec", None),
            // Ghostty inherits the folder it was started in, like xdg-terminal-exec.
            ("ghostty", None),
            ("gnome-terminal", Some("--working-directory")),
            ("kgx", Some("--working-directory")),
            ("konsole", Some("--workdir")),
            ("alacritty", Some("--working-directory")),
            ("kitty", Some("--directory")),
            ("foot", Some("--working-directory")),
            ("xfce4-terminal", Some("--working-directory")),
        ];
        let custom = std::env::var("TERMINAL")
            .ok()
            .filter(|t| !t.trim().is_empty());
        for (program, folder_option) in TERMINALS {
            let wanted = custom.as_deref().map_or(true, |t| t == *program);
            if !wanted || !which(program) {
                continue;
            }
            let mut command = std::process::Command::new(program);
            if let Some(option) = folder_option {
                command.arg(option).arg(dir);
            }
            command.current_dir(dir);
            return spawn(command).map_err(Into::into);
        }
        // `$TERMINAL` naming something outside the table: it inherits the folder from here.
        if let Some(terminal) = custom {
            let mut command = std::process::Command::new(terminal);
            command.current_dir(dir);
            return spawn(command).map_err(Into::into);
        }
        log::warn!("no terminal found for {}", dir.display());
        Err(PlatformError::Unsupported.into())
    }

    /// The POSIX owner, group and mode of the item, read from its metadata.
    fn permissions(&self, path: &Path) -> Option<Permissions> {
        use std::os::unix::fs::MetadataExt as _;
        let meta = std::fs::symlink_metadata(path).ok()?;
        Some(Permissions {
            owner: user_name(meta.uid()),
            group: group_name(meta.gid()),
            mode: mode_text(meta.mode()),
        })
    }

    /// Runs a command line in `dir`, the way the path bar does (`code .`, `bash`).
    fn run_in(&self, command_line: &str, dir: &Path) -> Result<(), ShellError> {
        let mut words = command_line.split_whitespace();
        let Some(program) = words.next() else {
            return Err(PlatformError::Unsupported.into());
        };
        let mut command = std::process::Command::new(program);
        command.args(words).current_dir(dir);
        spawn(command).map_err(Into::into)
    }

    fn expand_env(&self, input: &str) -> String {
        expand(input)
    }

    /// Local time, `YYYY-MM-DD HH:MM`.
    fn format_time(&self, time: SystemTime) -> String {
        let secs = time
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        let ((year, month, day, hour, minute), _) = sys::local_broken_down(secs);
        format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
    }

    fn file_op(&self, op: &FileOp, _owner: Option<WindowRef>) -> Result<OpOutcome, ShellError> {
        self.file_op_undoable(op, None).0
    }

    /// The same, also returning how to undo it: what the app's Ctrl+Z replays.
    fn file_op_undoable(
        &self,
        op: &FileOp,
        _owner: Option<WindowRef>,
    ) -> (Result<OpOutcome, ShellError>, Option<Undo>) {
        self.run(
            &SettledOp::unchecked(op.clone()),
            &Arc::new(OpProgress::default()),
        )
    }

    /// Runs with the app's own progress sink, so its progress center draws the work.
    fn file_op_tracked(
        &self,
        op: &FileOp,
        _owner: Option<WindowRef>,
        progress: &Arc<OpProgress>,
    ) -> (Result<OpOutcome, ShellError>, Option<Undo>) {
        self.run(&SettledOp::unchecked(op.clone()), progress)
    }

    fn file_op_settled(
        &self,
        op: &SettledOp,
        _owner: Option<WindowRef>,
        progress: &Arc<OpProgress>,
    ) -> (Result<OpOutcome, ShellError>, Option<Undo>) {
        self.run(op, progress)
    }

    /// Last access time and space on disk, straight from the file's own metadata.
    fn file_details(&self, path: &Path) -> FileDetails {
        use std::os::unix::fs::MetadataExt as _;
        match std::fs::symlink_metadata(path) {
            Ok(meta) => FileDetails {
                accessed: meta.accessed().ok(),
                size_on_disk: Some(meta.blocks() * 512),
            },
            Err(_) => FileDetails::default(),
        }
    }

    /// What `statvfs` and the mount table say about the file system at `root`.
    fn volume_info(&self, root: &Path) -> Option<VolumeInfo> {
        let fs = arke_platform::linux::mounts::fs_name(root)?;
        let mut info: libc::statvfs = unsafe { std::mem::zeroed() };
        let path = std::ffi::CString::new(root.to_string_lossy().as_bytes()).ok()?;
        // SAFETY: `path` is NUL-terminated and `info` is a valid `statvfs` to write.
        if unsafe { libc::statvfs(path.as_ptr(), &raw mut info) } != 0 {
            return None;
        }
        Some(VolumeInfo {
            label: root
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            file_system: fs,
            cluster: u64::from(info.f_frsize),
        })
    }

    /// (free, total) bytes for each root that answers, which is the sidebar's usage bar.
    fn disk_spaces(&self, roots: &[PathBuf]) -> Vec<(PathBuf, (u64, u64))> {
        roots
            .iter()
            .filter_map(|root| Some((root.clone(), arke_platform::linux::mounts::space(root)?)))
            .collect()
    }

    /// Whether `path` is on a disk in this machine (not a share, not a pseudo file system).
    fn is_local_disk(&self, path: &Path) -> bool {
        arke_platform::linux::mounts::is_local(path)
    }

    /// Whether `path` is on a disk that stays (not a share, a phone or a removable mount).
    fn is_fixed_disk(&self, path: &Path) -> bool {
        arke_platform::linux::mounts::is_local(path)
    }

    /// A file list on the clipboard, in the two formats Linux desktops exchange.
    fn set_clipboard_files(&self, files: &ClipboardFiles) -> Result<u32, ShellError> {
        crate::platform::linux::clipboard::set_files(files)
    }

    /// What the clipboard holds, when it holds files.
    fn clipboard_files(&self) -> Result<Option<(ClipboardFiles, u32)>, ShellError> {
        Ok(crate::platform::linux::clipboard::files())
    }

    fn clear_clipboard_if(&self, seq: u32) {
        // Only our own copy is cleared: another program's selection isn't ours to drop.
        if seq == crate::platform::linux::clipboard::sequence() {
            let _ = crate::platform::linux::clipboard::set_text("");
        }
    }

    fn clipboard_seq(&self) -> u32 {
        crate::platform::linux::clipboard::sequence()
    }

    /// From the last read: the UI asks between frames, and running the reader there would wait on
    /// an empty clipboard until the desktop answered.
    fn clipboard_has_files(&self) -> bool {
        crate::platform::linux::clipboard::has_files()
    }

    fn set_clipboard_text(&self, text: &str) -> Result<(), ShellError> {
        crate::platform::linux::clipboard::set_text(text)
    }

    /// The system's file menu (Explorer's "Send to", third-party verbs): Arke draws its own on
    /// Linux, so there is none to read.
    fn shell_menu(
        &self,
        _paths: &[PathBuf],
        _background: bool,
        _extended: bool,
    ) -> Result<crate::platform::types::ShellMenu, ShellError> {
        Err(PlatformError::Unsupported.into())
    }

    fn invoke_shell_menu(
        &self,
        _session: u64,
        _id: u32,
        _client_point: (i32, i32),
        _owner: Option<WindowRef>,
    ) -> Result<(), ShellError> {
        Err(PlatformError::Unsupported.into())
    }

    fn release_shell_menu(&self, _session: u64) {}

    /// The desktop's own icon for the file's type, from its icon theme, so a PDF looks like a PDF
    /// here as it does in the file manager next to it.
    fn file_icon(&self, path: &Path, size: u32) -> Option<arke_core::thumbs::Thumbnail> {
        let bytes = arke_platform::linux::icons::icon_png(path, draw_size(size))?;
        arke_core::thumbs::decode_thumbnail(&bytes, draw_size(size)).ok()
    }

    /// The same lookup from an extension alone, which is what the app asks first.
    fn type_icon(&self, ext: &str, px: u32) -> Option<arke_core::thumbs::Thumbnail> {
        let name = format!("x.{ext}");
        let mime = arke_platform::linux::icons::mime_of(Path::new(&name))?;
        let bytes = arke_platform::linux::icons::png_for_mime(mime, draw_size(px))?;
        arke_core::thumbs::decode_thumbnail(&bytes, draw_size(px)).ok()
    }

    /// Opens the desktop's file manager on the item, selected: the freedesktop `FileManager1`
    /// interface, which Nautilus, Nemo, Dolphin and Thunar answer. A desktop without it gets the
    /// folder opened instead.
    fn reveal_in_explorer(&self, path: &Path, select: bool) -> Result<(), ShellError> {
        let folder = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        if select && let Some(uri) = uri_of(path) {
            let asked = std::process::Command::new("gdbus")
                .args([
                    "call",
                    "--session",
                    "--dest",
                    "org.freedesktop.FileManager1",
                    "--object-path",
                    "/org/freedesktop/FileManager1",
                    "--method",
                    "org.freedesktop.FileManager1.ShowItems",
                ])
                .arg(format!("['{uri}']"))
                .arg("")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            if asked.is_ok_and(|status| status.success()) {
                return Ok(());
            }
        }
        self.open(folder, None)
    }

    /// No ANSI code page here: the bytes are UTF-8, and anything else is replaced.
    fn decode_ansi(&self, bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    /// The trash's contents, a few at a time, read from its own records.
    fn recycle_bin(
        &self,
        found: &mut dyn FnMut(Vec<RecycledItem>) -> bool,
    ) -> Result<(), ShellError> {
        let entries: Vec<RecycledItem> = arke_platform::linux::trash::list()
            .into_iter()
            .map(|entry| RecycledItem {
                now: entry.now.to_string_lossy().into_owned(),
                name: entry.name,
                from: entry.from,
                deleted: entry.deleted,
                size: entry.size,
                is_dir: entry.is_dir,
            })
            .collect();
        for chunk in entries.chunks(200) {
            if !found(chunk.to_vec()) {
                break;
            }
        }
        Ok(())
    }

    /// Undoes an operation: put back what was moved, recycle what was made.
    fn undo(&self, undo: &Undo, _owner: Option<WindowRef>) -> Result<OpOutcome, ShellError> {
        let mut failed = Vec::new();
        match undo {
            Undo::PutBack(items) => {
                for item in items {
                    let now = PathBuf::from(&item.now);
                    if let Err(err) =
                        arke_platform::linux::trash::restore(&now, &item.parent, &item.name)
                    {
                        failed.push(io_failure(now, &err));
                    }
                }
            }
            Undo::Remove(paths) => {
                for path in paths {
                    if let Err(err) = arke_platform::linux::trash::recycle(path) {
                        failed.push(io_failure(path.clone(), &err));
                    }
                }
            }
        }
        if failed.is_empty() {
            Ok(OpOutcome::Done)
        } else {
            Err(PlatformError::Items { failed }.into())
        }
    }

    /// Empties the trash: the data and the record, for good.
    fn recycle_purge(
        &self,
        items: &[RecycledItem],
        progress: &OpProgress,
    ) -> Result<OpOutcome, ShellError> {
        let mut failed = Vec::new();
        let mut cancelled = false;
        for item in items {
            if progress.cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            let now = Path::new(&item.now);
            match arke_platform::linux::trash::purge(now) {
                Ok(()) => {
                    progress.done.fetch_add(1, Ordering::Relaxed);
                }
                Err(err) => failed.push(io_failure(now.to_path_buf(), &err)),
            }
        }
        if failed.is_empty() {
            Ok(if cancelled {
                OpOutcome::Cancelled
            } else {
                OpOutcome::Done
            })
        } else {
            Err(PlatformError::Items { failed }.into())
        }
    }
}

impl LinuxShell {
    /// Runs a settled operation, item by item, recording how to undo what it did.
    fn run(
        &self,
        op: &SettledOp,
        progress: &Arc<OpProgress>,
    ) -> (Result<OpOutcome, ShellError>, Option<Undo>) {
        let mut undo: Vec<PutBack> = Vec::new();
        let mut made: Vec<PathBuf> = Vec::new();
        let mut failed: Vec<ItemFailure> = Vec::new();
        let mut cancelled = false;
        match &op.op {
            FileOp::Copy { .. } | FileOp::Move { .. } => {
                let copy = matches!(op.op, FileOp::Copy { .. });
                for placed in &op.items {
                    if progress.cancel.load(Ordering::Relaxed) {
                        cancelled = true;
                        break;
                    }
                    let Some(target) = landing_path(placed) else {
                        continue;
                    };
                    let found = found_at(&target);
                    if !SettledOp::may_write(
                        &op.replaced,
                        Some(&placed.source),
                        &target,
                        found.as_ref(),
                    ) {
                        failed.push(ItemFailure::new(
                            placed.source.clone(),
                            FailReason::NameTaken,
                            String::new(),
                        ));
                        continue;
                    }
                    if let Some(parent) = target.parent()
                        && let Err(err) = std::fs::create_dir_all(parent)
                    {
                        failed.push(io_failure(placed.source.clone(), &err));
                        continue;
                    }
                    let done = if copy {
                        copy_item(&placed.source, &target).inspect(|size| {
                            progress.bytes.fetch_add(*size, Ordering::Relaxed);
                        })
                    } else {
                        move_item(&placed.source, &target)
                    };
                    match done {
                        Ok(_) => {
                            progress.done.fetch_add(1, Ordering::Relaxed);
                            if copy {
                                made.push(target);
                            } else {
                                undo.push(PutBack {
                                    now: target.to_string_lossy().into_owned(),
                                    parent: placed
                                        .source
                                        .parent()
                                        .map_or_else(PathBuf::new, Path::to_path_buf),
                                    name: placed
                                        .source
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .unwrap_or_default(),
                                });
                            }
                        }
                        Err(err) => failed.push(io_failure(placed.source.clone(), &err)),
                    }
                }
                // Folders a move emptied are removed, deepest first.
                for folder in &op.emptied {
                    let _ = std::fs::remove_dir(folder);
                }
            }
            FileOp::Delete { paths, recycle } => {
                for path in paths {
                    if progress.cancel.load(Ordering::Relaxed) {
                        cancelled = true;
                        break;
                    }
                    let done = if *recycle {
                        arke_platform::linux::trash::recycle(path).map(Some)
                    } else {
                        remove(path).map(|()| None)
                    };
                    match done {
                        Ok(in_trash) => {
                            progress.done.fetch_add(1, Ordering::Relaxed);
                            // What went to the trash can come back from it ([`trash::restore`]).
                            if let Some(now) = in_trash {
                                undo.push(PutBack {
                                    now: now.to_string_lossy().into_owned(),
                                    parent: path
                                        .parent()
                                        .map_or_else(PathBuf::new, Path::to_path_buf),
                                    name: path
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .unwrap_or_default(),
                                });
                            }
                        }
                        Err(err) => failed.push(io_failure(path.clone(), &err)),
                    }
                }
            }
            FileOp::Rename { path, new_name } => match rename_into(path, new_name) {
                Ok(now) => {
                    progress.done.fetch_add(1, Ordering::Relaxed);
                    undo.push(PutBack {
                        now: now.to_string_lossy().into_owned(),
                        parent: path.parent().map_or_else(PathBuf::new, Path::to_path_buf),
                        name: path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                    });
                }
                Err(err) => failed.push(io_failure(path.clone(), &err)),
            },
            FileOp::RenameMany { items } => {
                for (path, new_name) in items {
                    if progress.cancel.load(Ordering::Relaxed) {
                        cancelled = true;
                        break;
                    }
                    match rename_into(path, new_name) {
                        Ok(now) => {
                            progress.done.fetch_add(1, Ordering::Relaxed);
                            undo.push(PutBack {
                                now: now.to_string_lossy().into_owned(),
                                parent: path.parent().map_or_else(PathBuf::new, Path::to_path_buf),
                                name: path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_default(),
                            });
                        }
                        Err(err) => failed.push(io_failure(path.clone(), &err)),
                    }
                }
            }
            FileOp::NewFolder { parent, name } | FileOp::NewFile { parent, name } => {
                let path = parent.join(name);
                let done = if matches!(op.op, FileOp::NewFolder { .. }) {
                    std::fs::create_dir(&path)
                } else {
                    std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&path)
                        .map(|_| ())
                };
                match done {
                    Ok(()) => {
                        progress.done.fetch_add(1, Ordering::Relaxed);
                        made.push(path);
                    }
                    Err(err) => failed.push(io_failure(path, &err)),
                }
            }
        }
        let result = if failed.is_empty() {
            Ok(if cancelled {
                OpOutcome::Cancelled
            } else {
                OpOutcome::Done
            })
        } else {
            Err(PlatformError::Items { failed }.into())
        };
        let undo = if made.is_empty() && undo.is_empty() {
            None
        } else if undo.is_empty() {
            Some(Undo::Remove(made))
        } else if made.is_empty() {
            Some(Undo::PutBack(undo))
        } else {
            // Both in one operation is not a case the app asks for (a copy also creates nothing
            // else); the moved items are the ones worth undoing.
            Some(Undo::PutBack(undo))
        };
        (result, undo)
    }
}

/// Where a settled item lands, giving a duplicate its " - Copy" name.
fn landing_path(placed: &Placed) -> Option<PathBuf> {
    if let Some(target) = placed.target() {
        return Some(target);
    }
    let name = placed.source.file_name()?.to_string_lossy().into_owned();
    Some(next_copy_name(&placed.folder, &name))
}

/// `report.txt` -> `report - Copy.txt`, then `report - Copy (2).txt`, until a name is free.
fn next_copy_name(folder: &Path, name: &str) -> PathBuf {
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name, String::new()),
    };
    let mut candidate = folder.join(format!("{stem} - Copy{extension}"));
    let mut n = 2;
    while candidate.exists() {
        candidate = folder.join(format!("{stem} - Copy ({n}){extension}"));
        n += 1;
    }
    candidate
}

/// A failed item, with the system's text for why.
fn io_failure(path: PathBuf, error: &std::io::Error) -> ItemFailure {
    let text = error.to_string();
    let detail = text
        .rfind(" (os error")
        .map_or(text.as_str(), |at| text[..at].trim_end())
        .to_owned();
    ItemFailure::new(path, arke_core::failure::from_io(error), detail)
}

/// What is at `path`, when anything readable is.
fn found_at(path: &Path) -> Option<Found> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    Some(Found {
        is_dir: meta.is_dir(),
        size: if meta.is_dir() { 0 } else { meta.len() },
        modified: meta.modified().ok(),
    })
}

/// Renames `path` to `new_name` beside it, returning where it is now.
fn rename_into(path: &Path, new_name: &str) -> std::io::Result<PathBuf> {
    let target = path
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .join(new_name);
    std::fs::rename(path, &target)?;
    Ok(target)
}

/// The name of user `uid`, or the number when the system doesn't know it.
fn user_name(uid: u32) -> String {
    let mut buffer = vec![0_u8; 1024];
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: `buffer` and `entry` are valid, `found` is an out pointer.
    let code = unsafe {
        libc::getpwuid_r(
            uid,
            &raw mut entry,
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            &raw mut found,
        )
    };
    if code == 0 && !found.is_null() && !entry.pw_name.is_null() {
        // SAFETY: `pw_name` points into `buffer` and is NUL-terminated.
        let name = unsafe { std::ffi::CStr::from_ptr(entry.pw_name) };
        return name.to_string_lossy().into_owned();
    }
    uid.to_string()
}

/// The name of group `gid`, or the number when the system doesn't know it.
fn group_name(gid: u32) -> String {
    let mut buffer = vec![0_u8; 1024];
    let mut entry: libc::group = unsafe { std::mem::zeroed() };
    let mut found: *mut libc::group = std::ptr::null_mut();
    // SAFETY: `buffer` and `entry` are valid, `found` is an out pointer.
    let code = unsafe {
        libc::getgrgid_r(
            gid,
            &raw mut entry,
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            &raw mut found,
        )
    };
    if code == 0 && !found.is_null() && !entry.gr_name.is_null() {
        // SAFETY: `gr_name` points into `buffer` and is NUL-terminated.
        let name = unsafe { std::ffi::CStr::from_ptr(entry.gr_name) };
        return name.to_string_lossy().into_owned();
    }
    gid.to_string()
}

/// `rwxr-xr-x (755)` from the mode bits.
fn mode_text(mode: u32) -> String {
    let mut text = String::with_capacity(13);
    for shift in [6, 3, 0] {
        let bits = (mode >> shift) & 0o7;
        text.push(if bits & 0o4 != 0 { 'r' } else { '-' });
        text.push(if bits & 0o2 != 0 { 'w' } else { '-' });
        text.push(if bits & 0o1 != 0 { 'x' } else { '-' });
    }
    format!("{text} ({:03o})", mode & 0o777)
}

/// Starts `command` without waiting for it, or without leaving its output anywhere.
fn spawn(mut command: std::process::Command) -> std::io::Result<()> {
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
}

/// Whether `program` is on `PATH`.
fn which(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// The size an icon is drawn at, when the caller wants the largest one.
const fn draw_size(size: u32) -> u32 {
    if size == 0 { 256 } else { size }
}

/// `path` as a `file://` URI, which is what the desktop interfaces take.
fn uri_of(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    Some(format!(
        "file://{}",
        text.replace('%', "%25").replace(' ', "%20")
    ))
}

/// The name shown for the home folder: the account's, as Explorer shows it.
fn profile_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| t!("place.profile").into_owned())
}

/// The translation key of a known folder's label.
const fn place_label_key(known: KnownFolder) -> &'static str {
    match known {
        KnownFolder::Profile => "place.profile",
        KnownFolder::Desktop => "place.desktop",
        KnownFolder::Downloads => "place.downloads",
        KnownFolder::Documents => "place.documents",
        KnownFolder::Pictures => "place.pictures",
        KnownFolder::Music => "place.music",
        KnownFolder::Videos => "place.videos",
    }
}

/// One folder from `~/.config/user-dirs.dirs` (`XDG_DOWNLOAD_DIR="$HOME/Downloads"`).
fn user_dir(key: &str, home: &Path) -> Option<PathBuf> {
    let config = std::env::var("XDG_CONFIG_HOME")
        .map_or_else(|_| home.join(".config"), PathBuf::from)
        .join("user-dirs.dirs");
    let text = std::fs::read_to_string(config).ok()?;
    for line in text.lines() {
        let line = line.trim();
        if !line.starts_with(key) {
            continue;
        }
        let value = line.split_once('=')?.1.trim().trim_matches('"');
        let value = value.replace("$HOME", &home.to_string_lossy());
        return Some(PathBuf::from(value));
    }
    None
}

/// Expands `~`, `$VAR` and `${VAR}`, leaving what it can't resolve as written.
fn expand(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    if let Some(home) = crate::platform::paths::home_dir()
        && let Some(tail) = rest.strip_prefix('~')
        && (tail.is_empty() || tail.starts_with('/'))
    {
        out.push_str(&home.to_string_lossy());
        rest = tail;
    }
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let braced = rest.starts_with("${");
        let start = if braced { 2 } else { 1 };
        let end = rest[start..]
            .find(|c: char| {
                if braced {
                    c == '}'
                } else {
                    !c.is_alphanumeric() && c != '_'
                }
            })
            .map_or(rest.len(), |offset| start + offset);
        let name = &rest[start..end];
        let after = if braced { end + 1 } else { end };
        match std::env::var(name) {
            Ok(value) if !name.is_empty() => {
                out.push_str(&value);
                rest = rest.get(after..).unwrap_or("");
            }
            _ => {
                out.push('$');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn expands_home_and_variables() {
        let home = crate::platform::paths::home_dir().expect("a home folder");
        assert_eq!(expand("~"), home.to_string_lossy());
        assert_eq!(
            expand("~/Documents"),
            format!("{}/Documents", home.to_string_lossy())
        );
        // SAFETY: single-threaded test using a variable of its own.
        unsafe { std::env::set_var("ARKE_TEST_DIR", "/tmp/x") };
        assert_eq!(expand("$ARKE_TEST_DIR/a"), "/tmp/x/a");
        assert_eq!(expand("${ARKE_TEST_DIR}/a"), "/tmp/x/a");
        assert_eq!(
            expand("~/a $NOT_SET_HERE"),
            format!("{}/a $NOT_SET_HERE", home.to_string_lossy())
        );
    }

    #[test]
    fn a_copy_lands_and_can_be_undone() {
        let from = tempfile::tempdir().expect("a temp folder");
        let to = tempfile::tempdir().expect("a temp folder");
        std::fs::write(from.path().join("a.txt"), b"hello").expect("write");
        std::fs::create_dir(from.path().join("sub")).expect("mkdir");
        std::fs::write(from.path().join("sub/b.txt"), b"deeper").expect("write");
        let op = FileOp::Copy {
            sources: vec![from.path().join("a.txt"), from.path().join("sub")],
            dest: to.path().to_path_buf(),
        };
        let (result, undo) =
            LinuxShell.run(&SettledOp::unchecked(op), &Arc::new(OpProgress::default()));
        result.expect("copied");
        assert_eq!(
            std::fs::read(to.path().join("a.txt")).expect("read"),
            b"hello"
        );
        assert_eq!(
            std::fs::read(to.path().join("sub/b.txt")).expect("read"),
            b"deeper"
        );
        match undo.expect("an undo") {
            Undo::Remove(paths) => assert_eq!(paths.len(), 2),
            other => panic!("expected removals, got {other:?}"),
        }
    }

    #[test]
    fn a_name_taken_is_refused_not_replaced() {
        let from = tempfile::tempdir().expect("a temp folder");
        let to = tempfile::tempdir().expect("a temp folder");
        std::fs::write(from.path().join("a.txt"), b"new").expect("write");
        std::fs::write(to.path().join("a.txt"), b"old").expect("write");
        let op = FileOp::Copy {
            sources: vec![from.path().join("a.txt")],
            dest: to.path().to_path_buf(),
        };
        let (result, _) =
            LinuxShell.run(&SettledOp::unchecked(op), &Arc::new(OpProgress::default()));
        assert!(result.is_err(), "a taken name must be reported");
        assert_eq!(
            std::fs::read(to.path().join("a.txt")).expect("read"),
            b"old",
            "the file that was there is left alone"
        );
    }

    #[test]
    fn a_move_is_one_put_back() {
        let from = tempfile::tempdir().expect("a temp folder");
        let to = tempfile::tempdir().expect("a temp folder");
        let source = from.path().join("a.txt");
        std::fs::write(&source, b"hello").expect("write");
        let op = FileOp::Move {
            sources: vec![source.clone()],
            dest: to.path().to_path_buf(),
        };
        let (result, undo) =
            LinuxShell.run(&SettledOp::unchecked(op), &Arc::new(OpProgress::default()));
        result.expect("moved");
        assert!(!source.exists());
        assert!(to.path().join("a.txt").exists());
        match undo.expect("an undo") {
            Undo::PutBack(items) => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].name, "a.txt");
                assert_eq!(items[0].parent, from.path());
            }
            other => panic!("expected put-back, got {other:?}"),
        }
    }

    #[test]
    fn duplicates_get_a_new_name() {
        let dir = tempfile::tempdir().expect("a temp folder");
        let first = dir.path().join("report.txt");
        std::fs::write(&first, b"x").expect("write");
        assert_eq!(
            next_copy_name(dir.path(), "report.txt"),
            dir.path().join("report - Copy.txt")
        );
        std::fs::write(dir.path().join("report - Copy.txt"), b"x").expect("write");
        assert_eq!(
            next_copy_name(dir.path(), "report.txt"),
            dir.path().join("report - Copy (2).txt")
        );
    }
}
