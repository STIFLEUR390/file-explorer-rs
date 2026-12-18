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
    #[expect(trivial_numeric_casts, reason = "time_t is 32-bit on 32-bit targets")]
    let time = secs.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as libc::time_t;
    // SAFETY: an all-zero `tm` is a valid value for `localtime_r` to overwrite.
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
    Some((kb("VmData:")?, kb("VmPeak:")?, kb("VmRSS:")?, kb("VmHWM:")?))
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

// ─── Single instance: one Unix socket, one JSON message per connection
//
// The Windows build passes these requests over a named pipe in NUL-separated UTF-16 fields. A
// socket has no such format to keep, so the same `Request`/`Reply` types go as JSON: readable in
// a log, and no shared encoder to keep in step with the Windows one.

use std::io::{Read as _, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::Duration;
use std::time::Instant;

use crate::instance::{Asked, Quit, Reply, Request, SendOutcome};

/// The resident Arke's listening socket, held while it serves.
pub(crate) struct Listener {
    socket: UnixListener,
    path: PathBuf,
}

/// Where the resident Arke listens: the user's runtime folder when there is one, `/tmp` otherwise
/// (with the user's id in the name, since `/tmp` is shared).
fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    // SAFETY: plain syscall, no memory is touched.
    let uid = unsafe { libc::geteuid() };
    dir.join(format!("arke-{uid}.sock"))
}

/// Whether this process bound the socket, so quitting takes it away.
static WE_LISTEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Becomes the resident Arke, `None` when another one answers already.
pub(crate) fn listen() -> Option<Listener> {
    let path = socket_path();
    if path.exists() {
        // A socket file left by a process that died is stale: connecting tells the two apart.
        if UnixStream::connect(&path).is_ok() {
            return None;
        }
        let _ = std::fs::remove_file(&path);
    }
    let socket = UnixListener::bind(&path).ok()?;
    // Only this user may send requests through it.
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    WE_LISTEN.store(true, std::sync::atomic::Ordering::Relaxed);
    Some(Listener { socket, path })
}

/// Serves requests as the resident Arke, one thread per connection (each waits on the UI thread).
pub(crate) fn serve<R: Into<Reply>>(
    listener: Listener,
    handler: impl Fn(Request) -> R + Send + Sync + 'static,
) {
    let handler = std::sync::Arc::new(handler);
    arke_platform::spawn_thread("instance", move || {
        for stream in listener.socket.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            let handler = std::sync::Arc::clone(&handler);
            arke_platform::spawn_thread("instance-call", move || {
                let Some(request) = read_request(&mut stream) else {
                    return;
                };
                let reply: Reply = handler(request).into();
                let body = serde_json::to_vec(&reply).unwrap_or_default();
                let _ = stream.write_all(&body);
                let _ = stream.flush();
            });
        }
        let _ = std::fs::remove_file(&listener.path);
    });
}

/// Hands `request` to the resident Arke.
pub(crate) fn send(req: &Request, timeout: Duration) -> SendOutcome {
    match exchange(req, timeout) {
        Ok(Reply::Status(true) | Reply::Data(_)) => SendOutcome::Delivered,
        Ok(Reply::Status(false)) => SendOutcome::Failed,
        Err(Link::NoServer) => SendOutcome::NoServer,
        Err(Link::Failed) => SendOutcome::Failed,
    }
}

/// Asks the resident Arke an integration API request (`arke --api`).
pub(crate) fn ask(json: &str, timeout: Duration) -> Asked {
    match exchange(&Request::Api(json.to_owned()), timeout) {
        Ok(Reply::Data(bytes)) => Asked::Replied(bytes),
        Ok(Reply::Status(_)) => Asked::Failed,
        Err(Link::NoServer) => Asked::NoServer,
        Err(Link::Failed) => Asked::Failed,
    }
}

/// Whether a resident Arke answers.
pub(crate) fn resident_exists() -> bool {
    UnixStream::connect(socket_path()).is_ok()
}

/// Asks the resident Arke running `exe` to quit, waiting up to `timeout` for it to go. The
/// resident here is always this program (`OtherCopy` is a Windows notion: another copy's exe can
/// hold the pipe), so it is never reported.
pub(crate) fn quit_resident_of(_exe: &Path, timeout: Duration) -> Quit {
    match exchange(&Request::Quit, timeout) {
        // Nothing answers: nothing to quit.
        Err(Link::NoServer) => Quit::Gone,
        Err(Link::Failed) => Quit::StillRunning,
        // File operations still running: it quits once they are done.
        Ok(Reply::Data(bytes)) if bytes == [crate::instance::QUITS_LATER] => Quit::StillRunning,
        Ok(_) => {
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                if UnixStream::connect(socket_path()).is_err() {
                    return Quit::Gone;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Quit::StillRunning
        }
    }
}

/// The program the process `pid` runs, from `/proc`.
pub(crate) fn process_exe(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

/// Why an exchange didn't produce a reply.
enum Link {
    /// Nothing listens: no Arke runs.
    NoServer,
    /// Something listened but the exchange failed.
    Failed,
}

/// Sends one request and reads the one reply, within `timeout`.
fn exchange(request: &Request, timeout: Duration) -> Result<Reply, Link> {
    let body = serde_json::to_vec(request).map_err(|_| Link::Failed)?;
    let mut stream = UnixStream::connect(socket_path()).map_err(|_| Link::NoServer)?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    stream.write_all(&body).map_err(|_| Link::Failed)?;
    // One message per connection: the end of it is what wakes the server.
    stream
        .shutdown(std::net::Shutdown::Write)
        .map_err(|_| Link::Failed)?;
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).map_err(|_| Link::Failed)?;
    serde_json::from_slice(&reply).map_err(|_| Link::Failed)
}

/// Takes the socket away on the way out, so nothing stale is left for the next launch (which
/// would clear it itself, but a clean exit leaves the folder clean).
pub(crate) fn before_quit() {
    if WE_LISTEN.swap(false, std::sync::atomic::Ordering::Relaxed) {
        let _ = std::fs::remove_file(socket_path());
    }
}

/// The request at the other end of `stream`, read to its end.
fn read_request(stream: &mut UnixStream) -> Option<Request> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut body = Vec::new();
    stream.read_to_end(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

// ─── A background process is worth starting

/// Whether there is room to start background work: always, outside Windows' memory-pressure API.
pub(crate) fn background_work_ok() -> bool {
    true
}

/// Tests: sets a file's access and modification times to `when`.
#[cfg(test)]
pub(crate) fn set_file_times(path: &Path, when: SystemTime) -> std::io::Result<()> {
    let file = std::fs::File::options().write(true).open(path)?;
    let times = std::fs::FileTimes::new()
        .set_accessed(when)
        .set_modified(when);
    file.set_times(times)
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
