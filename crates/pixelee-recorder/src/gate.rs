// SPDX-License-Identifier: GPL-2.0-only

//! Recording is off under the UI test harness unless forced.

use std::env;
use std::ffi::OsStr;

/// Set by the UI test harness to its folder.
pub const UITEST_DIR_VAR: &str = "PIXELEE_UITEST_DIR";
/// `1` records under the UI test harness too.
pub const RECORD_VAR: &str = "PIXELEE_RECORD";

/// Whether recording is blocked: the harness folder is set and not empty, and recording is not
/// forced with exactly `1`.
pub fn blocked_by(uitest_dir: Option<&OsStr>, record: Option<&OsStr>) -> bool {
    uitest_dir.is_some_and(|dir| !dir.is_empty()) && record != Some(OsStr::new("1"))
}

/// [`blocked_by`] with this process's environment.
pub fn blocked_by_env() -> bool {
    blocked_by(
        env::var_os(UITEST_DIR_VAR).as_deref(),
        env::var_os(RECORD_VAR).as_deref(),
    )
}
