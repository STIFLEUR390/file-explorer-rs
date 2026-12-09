//! `arke-indexd`: standalone binary for the background service, for development. Release
//! builds run the service as `arke.exe --indexd` (see `cli.rs`).

use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    // `args_os`: `std::env::args` panics on an argument that isn't valid Unicode.
    arke_indexd::cli::run(
        std::env::args_os()
            .skip(1)
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect(),
        None,
    )
}

/// Nothing to index outside Windows (the service reads the NTFS MFT).
#[cfg(not(windows))]
fn main() -> ExitCode {
    ExitCode::SUCCESS
}
