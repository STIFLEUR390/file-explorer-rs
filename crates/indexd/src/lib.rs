//! Arke's optional background service `arke-indexd`, plus the parts Arke itself uses (protocol,
//! client).
//!
//! The service (journal reading, pipe server, install) also lives here, entered through
//! [`cli::run`]: release builds run it as `arke.exe --indexd <command>`, and development can use
//! the standalone `arke-indexd.exe`.
//!
//! It reads the NTFS MFT and USN journal, so it is Windows only: on other systems the crate is
//! empty and `arke-indexd` exits with success without doing anything.

#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        reason = "a failing test should stop right there"
    )
)]

#[cfg(windows)]
pub mod cli;
#[cfg(windows)]
pub mod client;
#[cfg(windows)]
pub mod proto;
#[cfg(windows)]
pub mod sec;

#[cfg(windows)]
mod changes;
#[cfg(windows)]
mod install;
#[cfg(windows)]
mod logger;
#[cfg(windows)]
mod mft;
#[cfg(windows)]
mod power;
#[cfg(windows)]
mod server;
#[cfg(windows)]
mod service;
#[cfg(windows)]
mod usn;

#[cfg(windows)]
pub use usn::journal_size;
