//! Linux's own part of the platform layer: what the app asks of the system that isn't a window
//! and isn't the file manager's shell. Mounts and free space now; the rest (trash, icons,
//! clipboard, the resident socket) lands here as it is ported.
//!
//! The rules of the crate hold here too: this never depends on `arke-app` or on GPUI, and what it
//! needs of them is passed in.

pub mod fsops;
pub mod icons;
pub mod mounts;
pub mod trash;

/// `secs` since the epoch broken down into the local time zone, and the offset from UTC in
/// seconds: (year, month, day, hour, minute, second).
pub fn local_parts(secs: i64) -> ((i32, u32, u32, u32, u32, u32), i64) {
    #[expect(trivial_numeric_casts, reason = "time_t is 32-bit on 32-bit targets")]
    let time = secs.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as libc::time_t;
    // SAFETY: an all-zero `tm` is a valid value for `localtime_r` to overwrite.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: `time` is a valid time_t and `tm` is a valid `tm` to write.
    if unsafe { libc::localtime_r(&raw const time, &raw mut tm) }.is_null() {
        return ((1970, 1, 1, 0, 0, 0), 0);
    }
    (
        (
            tm.tm_year + 1900,
            (tm.tm_mon + 1).cast_unsigned(),
            tm.tm_mday.cast_unsigned(),
            tm.tm_hour.cast_unsigned(),
            tm.tm_min.cast_unsigned(),
            tm.tm_sec.cast_unsigned(),
        ),
        tm.tm_gmtoff,
    )
}

/// Lowers this thread's I/O priority so index builds don't compete for the disk.
pub fn lower_io_priority() {
    // `ionice`'s idle class, which the kernel applies per thread: what the Windows side does with
    // `THREAD_MODE_BACKGROUND_BEGIN`. Failure is ignored (a container may not allow it).
    const IOPRIO_WHO_PROCESS: libc::c_int = 1;
    const IOPRIO_CLASS_SHIFT: libc::c_int = 13;
    const IOPRIO_CLASS_IDLE: libc::c_int = 3;
    // SAFETY: plain syscall wrapper, no memory is touched.
    let _ = unsafe {
        libc::syscall(
            libc::SYS_ioprio_set,
            IOPRIO_WHO_PROCESS,
            0,
            IOPRIO_CLASS_IDLE << IOPRIO_CLASS_SHIFT,
        )
    };
}
