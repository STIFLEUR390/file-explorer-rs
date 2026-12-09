//! Linux's part of the app's platform layer: the [`Shell`](crate::shell::Shell) the rest of Arke
//! drives, and the system queries in [`sys`]. What isn't ported yet still comes from
//! `platform/unported.rs`, which macOS keeps using.

pub(crate) mod clipboard;
pub(crate) mod shell;
pub(crate) mod sys;

pub(crate) use shell::LinuxShell as SystemShell;
