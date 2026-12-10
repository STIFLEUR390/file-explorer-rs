//! The search service reads the NTFS master file table and the USN journal: Windows only. On other
//! targets, say so instead of failing on the Windows API (#57).

fn main() {
    // The service reads the NTFS master file table, so it is Windows only; elsewhere the crate is
    // empty (every module is `#[cfg(windows)]`) and this script has nothing to prepare.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
}
