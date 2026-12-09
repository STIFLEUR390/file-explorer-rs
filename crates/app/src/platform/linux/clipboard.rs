//! Files on the clipboard, exchanged with the desktop's file manager.
//!
//! Wayland and X11 carry a copied file list as `text/uri-list`, and the GNOME family (Nautilus,
//! Nemo, Thunar) also writes `x-special/gnome-copied-files`, whose first line says whether the
//! files were copied or cut. The clipboard belongs to a program that must stay alive, which is
//! what `wl-copy` does for us (its daemon keeps the selection); `xclip` is used when only that is
//! installed.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::platform::error::PlatformError;
use crate::platform::types::ClipboardFiles;
use crate::shell::ShellError;

/// The GNOME format, which also says cut or copy.
const GNOME: &str = "x-special/gnome-copied-files";
/// The standard one.
const URI_LIST: &str = "text/uri-list";

/// Our own clipboard writes, so the app can tell its paste from another program's files: the
/// desktop gives no number to compare (Windows' sequence number has no equivalent here).
static SEQUENCE: AtomicU32 = AtomicU32::new(1);

/// What [`set_files`] returned last.
pub(crate) fn sequence() -> u32 {
    SEQUENCE.load(Ordering::Relaxed)
}

/// Puts `files` on the clipboard, cut or copy, and returns the new sequence number.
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
    SEQUENCE.fetch_add(1, Ordering::Relaxed);
    Ok(sequence())
}

/// Puts plain text on the clipboard.
pub(crate) fn set_text(text: &str) -> Result<(), ShellError> {
    write_selection("text/plain;charset=utf-8", text)?;
    SEQUENCE.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// What the clipboard holds when it holds files, with the sequence number to compare.
pub(crate) fn files() -> Option<(ClipboardFiles, u32)> {
    let body = read_selection(GNOME).or_else(|| read_selection(URI_LIST))?;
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
    (!paths.is_empty()).then_some((
        ClipboardFiles { paths, cut },
        SEQUENCE.load(Ordering::Relaxed),
    ))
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
    if let Some(stdin) = child.stdin.as_mut()
        && let Err(err) = stdin.write_all(body.as_bytes())
    {
        return Err(PlatformError::Io(err).into());
    }
    // `wl-copy` hands the selection to its daemon and returns; waiting is short either way.
    let _ = child.wait();
    Ok(())
}

/// Reads a selection of `kind`, empty text when it holds none.
fn read_selection(kind: &str) -> Option<String> {
    let (program, args): (&str, Vec<&str>) = if which("wl-paste") {
        ("wl-paste", vec!["--no-newline", "--type", kind])
    } else if which("xclip") {
        ("xclip", vec!["-selection", "clipboard", "-t", kind, "-o"])
    } else {
        return None;
    };
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
        .filter(|text| !text.is_empty())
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
    fn a_copied_list_is_read_back() {
        // The body the GNOME format writes.
        let body = "copy\nfile:///a%20b\nfile:///c\n";
        let mut paths = Vec::new();
        for line in body.lines().filter(|line| line.starts_with("file://")) {
            paths.push(decode_uri(line).expect("a path"));
        }
        assert_eq!(paths, vec![PathBuf::from("/a b"), PathBuf::from("/c")]);
    }
}
