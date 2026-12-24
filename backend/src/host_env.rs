//! A program this host starts gets the host's environment, not the AppImage's.
//!
//! An AppImage runs us with its bundle in front of the host's search paths; a HOST program
//! inheriting that loads the bundle's older libraries and dies before it starts (measured
//! 2026-12-17 on Fedora 43: `kde-open`, so *Open in browser* did nothing; `podman`). The rule and
//! its tests are the SDK's, `entity_sdk::host_env` (core-rust, from our `CR-17b-1`); this is only
//! the `Command` the shell's starters take. Outside an AppImage a command is left as it is.

use std::ffi::OsStr;
use std::process::Command;

/// `program`, to be started with the host's environment.
pub fn host_command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    if std::env::var_os("APPDIR").is_some_and(|d| !d.is_empty()) {
        cmd.env_clear().envs(entity_sdk::host_env::host_environment());
    }
    cmd
}
