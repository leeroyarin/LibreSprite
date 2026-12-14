// SPDX-License-Identifier: GPL-2.0-only

//! Where Pixelee Studio keeps per-user files, for every frontend.

use std::env;
use std::path::PathBuf;

/// The Pixelee Studio profile folder, and the LibreSprite one it imports
/// from.
pub fn profile_dirs() -> Option<(PathBuf, PathBuf)> {
    if cfg!(target_os = "windows") {
        let root = env::var_os("APPDATA")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)?;
        Some((root.join("Pixelee Studio"), root.join("LibreSprite")))
    } else if cfg!(target_os = "macos") {
        let root = home()?.join("Library").join("Application Support");
        Some((root.join("Pixelee Studio"), root.join("LibreSprite")))
    } else {
        let root = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| home().map(|path| path.join(".config")))?;
        Some((root.join("pixelee-studio"), root.join("libresprite")))
    }
}

/// The Pixelee Studio profile folder.
pub fn profile_dir() -> Option<PathBuf> {
    profile_dirs().map(|(profile, _)| profile)
}

fn home() -> Option<PathBuf> {
    env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}
