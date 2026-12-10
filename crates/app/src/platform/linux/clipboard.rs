//! Files on the clipboard, exchanged with the desktop's file manager.
//!
//! Wayland and X11 carry a copied file list as `text/uri-list`, and the GNOME family (Nautilus,
//! Nemo, Thunar) also writes `x-special/gnome-copied-files`, whose first line says whether the
//! files were copied or cut. The clipboard belongs to a program that must stay alive, which is
//! what `wl-copy` does for us (its daemon keeps the selection); `xclip` is used when only that is
//! installed.
//!
//! Reading the clipboard runs a program, and that program **waits for an owner**: with nothing
//! copied, `wl-paste` blocks until something is. So the answer the UI asks for between frames
//! comes from a cache ([`has_files`], [`sequence`]), and only a background thread ever runs the
//! reader, with a deadline ([`files`]).

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::RwLock;
use std::time::{Duration, Instant};

use crate::platform::error::PlatformError;
use crate::platform::types::ClipboardFiles;
use crate::shell::ShellError;

/// The GNOME format, which also says cut or copy.
const GNOME: &str = "x-special/gnome-copied-files";
/// The standard one.
const URI_LIST: &str = "text/uri-list";
/// How long the reader may take before it is killed: a program that holds the selection answers at
/// once, and one that doesn't would otherwise wait forever.
const READ_TIMEOUT: Duration = Duration::from_millis(400);

/// Our own clipboard writes, so the app can tell its paste from another program's files: the
/// desktop gives no number to compare (Windows' sequence number has no equivalent here).
static SEQUENCE: AtomicU32 = AtomicU32::new(1);

/// What the last read found; `None` when it held no file list (or was never read).
static CACHED: RwLock<Option<ClipboardFiles>> = RwLock::new(None);

/// Whether the last read (or our own write) left files on the clipboard. Safe from any thread and
/// between frames: no program runs for it.
static HAS_FILES: AtomicBool = AtomicBool::new(false);

/// The clipboard's version, for the app to tell its own copies from another program's files.
pub(crate) fn sequence() -> u32 {
    SEQUENCE.load(Ordering::Relaxed)
}

/// Whether the clipboard holds files, from the last read: cheap enough for the UI thread.
pub(crate) fn has_files() -> bool {
    HAS_FILES.load(Ordering::Relaxed)
}

/// Puts `files` on the clipboard, cut or copy, and returns the new sequence number. Background
/// thread: it runs `wl-copy`.
pub(crate) fn set_files(files: &ClipboardFiles) -> Result<u32, ShellError> {
    if files.paths.is_empty() {
        return Ok(sequence());
    }
    let verb = if files.cut { "cut" } else { "copy" };
    let mut body = String::with_capacity(64 + files.paths.len() * 48);
    body.push_str(verb);
    body.push('\n');
    for path in &files.paths {
        body.push_str("file://");
        body.push_str(&encode(&path.to_string_lossy()));
        body.push('\n');
    }
    write_selection(GNOME, &body)?;
    *CACHED.write().unwrap_or_else(|e| e.into_inner()) = Some(files.clone());
    HAS_FILES.store(true, Ordering::Relaxed);
    SEQUENCE.fetch_add(1, Ordering::Relaxed);
    Ok(sequence())
}

/// Puts plain text on the clipboard. Background thread.
pub(crate) fn set_text(text: &str) -> Result<(), ShellError> {
    write_selection("text/plain;charset=utf-8", text)?;
    if text.is_empty() {
        *CACHED.write().unwrap_or_else(|e| e.into_inner()) = None;
        HAS_FILES.store(false, Ordering::Relaxed);
    }
    SEQUENCE.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// Reads what the clipboard holds, when it holds files. Background thread: runs `wl-paste`, with
/// a deadline (an empty clipboard makes it wait for an owner).
pub(crate) fn files() -> Option<(ClipboardFiles, u32)> {
    let body = read_selection(GNOME).or_else(|| read_selection(URI_LIST));
    let parsed = body.and_then(|body| parse(&body));
    let mut cache = CACHED.write().unwrap_or_else(|e| e.into_inner());
    *cache = parsed.clone();
    drop(cache);
    HAS_FILES.store(parsed.is_some(), Ordering::Relaxed);
    parsed.map(|files| (files, sequence()))
}

/// The files a `x-special/gnome-copied-files` or `text/uri-list` body names.
fn parse(body: &str) -> Option<ClipboardFiles> {
    let mut cut = false;
    let mut paths = Vec::new();
    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line {
            "cut" => cut = true,
            "copy" => cut = false,
            _ => {
                if let Some(path) = decode_uri(line) {
                    paths.push(path);
                }
            }
        }
    }
    (!paths.is_empty()).then_some(ClipboardFiles { paths, cut })
}

/// Writes a single-type selection; `wl-copy` keeps a daemon holding it, `xclip` forks one.
fn write_selection(kind: &str, body: &str) -> Result<(), ShellError> {
    let (program, args): (&str, Vec<&str>) = if which("wl-copy") {
        ("wl-copy", vec!["--type", kind])
    } else if which("xclip") {
        ("xclip", vec!["-selection", "clipboard", "-t", kind, "-i"])
    } else {
        return Err(PlatformError::Unsupported.into());
    };
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| ShellError::from(PlatformError::Io(err)))?;
    if let Some(mut stdin) = child.stdin.take()
        && let Err(err) = stdin.write_all(body.as_bytes())
    {
        return Err(PlatformError::Io(err).into());
    }
    // `wl-copy` hands the selection to its daemon and returns.
    let _ = child.wait();
    Ok(())
}

/// Reads a selection of `kind`; `None` when the clipboard holds none, and when the reader has to
/// be killed for waiting on an empty clipboard.
fn read_selection(kind: &str) -> Option<String> {
    let (program, args): (&str, Vec<&str>) = if which("wl-paste") {
        ("wl-paste", vec!["--no-newline", "--type", kind])
    } else if which("xclip") {
        ("xclip", vec!["-selection", "clipboard", "-t", kind, "-o"])
    } else {
        return None;
    };
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + READ_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                let output = child.wait_with_output().ok()?;
                return Some(String::from_utf8_lossy(&output.stdout).into_owned())
                    .filter(|text| !text.is_empty());
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            // Nothing copied (or an owner that doesn't answer): stop it, there is no answer.
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Whether `program` is on `PATH`.
fn which(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// Everything a URI can't carry as written.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(char::from(byte));
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// `file:///a%20b` -> `/a b`; anything that isn't a local file URI is dropped.
fn decode_uri(line: &str) -> Option<PathBuf> {
    let rest = line.strip_prefix("file://")?;
    // A host (an empty one in `file:///path`) is dropped: only local paths are opened.
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let Some(at) = rest.iter().position(|b| *b == b'%') {
        bytes.extend_from_slice(&rest[..at]);
        let digits = rest.get(at + 1..at + 3)?;
        let byte = u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
        bytes.push(byte);
        rest = &rest[at + 3..];
    }
    bytes.extend_from_slice(rest);
    Some(PathBuf::from(String::from_utf8_lossy(&bytes).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_round_trip() {
        assert_eq!(encode("/a b/c.txt"), "/a%20b/c.txt");
        assert_eq!(decode_uri("file:///a%20b/c.txt"), Some(PathBuf::from("/a b/c.txt")));
        assert_eq!(decode_uri("file://localhost/x"), Some(PathBuf::from("/x")));
        assert_eq!(decode_uri("https://example.com/x"), None);
    }

    #[test]
    fn a_copied_list_is_read() {
        let files = parse("copy\nfile:///a%20b\nfile:///c\n").expect("files");
        assert_eq!(files.paths, vec![PathBuf::from("/a b"), PathBuf::from("/c")]);
        assert!(!files.cut);
        assert!(parse("cut\n").is_none(), "no paths is no file list");
        assert!(parse("").is_none());
    }
}
