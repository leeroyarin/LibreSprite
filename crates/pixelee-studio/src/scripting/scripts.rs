// SPDX-License-Identifier: GPL-2.0-only

//! The script folders, after LibreSprite's `ScriptMenu`,
//! `AppScripting::scanScript` and `fireBootEvents`. The Scripts menu lists
//! the user's scripts folder, then the bundled one. Scanning also reads each
//! script's `///listen` lines: an event a script listens for loads it on
//! first use, then reaches its handler. `app_boot` is raised once at
//! startup, so the bundled file formats register before any file opens.

use super::grants;
use super::thread::{self, Event, Target};
use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

/// A script or folder in the Scripts menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    /// A folder's entries; `None` for a script.
    pub children: Option<Vec<Entry>>,
}

/// `(event, script)` for each `///listen` line, in scan order.
static HOOKS: Mutex<Vec<(String, PathBuf)>> = Mutex::new(Vec::new());

/// The scripts that ran since the last rescan, as LibreSprite's
/// `loadedScripts`: an event for any other listening script loads it first.
static LOADED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

fn hooks() -> std::sync::MutexGuard<'static, Vec<(String, PathBuf)>> {
    HOOKS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn loaded() -> std::sync::MutexGuard<'static, BTreeSet<PathBuf>> {
    LOADED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The user's scripts folder, in the profile.
pub fn user_folder() -> Option<PathBuf> {
    pixelee_ui::user_dir::profile_dir().map(|profile| profile.join("scripts"))
}

/// Where a build keeps its bundled `data/scripts`, beside the executable at
/// `exe`, as for the bundled font.
fn bundled_candidates(exe: &Path) -> Vec<PathBuf> {
    let Some(dir) = exe.parent() else {
        return Vec::new();
    };
    let data = Path::new("data").join("scripts");
    vec![
        dir.join(&data),
        dir.join("..")
            .join("share")
            .join("pixelee-studio")
            .join(&data),
        dir.join("..").join("Resources").join(&data),
    ]
}

/// The bundled scripts folder, if this build has one.
pub fn bundled_folder() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    bundled_candidates(&exe)
        .into_iter()
        .find(|candidate| candidate.is_dir())
}

/// The `///listen` events of the script at `path`, or `None` when it is not
/// a `.js` file that can be read, as LibreSprite's `scanScript`. Only the
/// `///` lines at the top of the file count.
pub fn listened(path: &Path) -> Option<Vec<String>> {
    let is_js = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("js"));
    if !is_js {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.is_dir() {
        return None;
    }
    let mut events = Vec::new();
    for line in BufReader::new(file).split(b'\n') {
        let Ok(line) = line else { break };
        let line = String::from_utf8_lossy(&line);
        let mut parts: Vec<&str> = line.trim().split(' ').map(str::trim).collect();
        let Some(rest) = parts[0].strip_prefix("///") else {
            break;
        };
        let key = rest.trim();
        if key.is_empty() {
            parts.remove(0);
            if parts.is_empty() {
                break;
            }
        } else {
            parts[0] = key;
        }
        if parts[0].to_lowercase() == "listen" {
            events.extend(parts[1..].iter().map(|event| (*event).to_owned()));
        }
    }
    Some(events)
}

/// LibreSprite's `base::compare_filenames`: numbers by value, other
/// characters without case.
fn compare_names(a: &str, b: &str) -> Ordering {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let digits = |text: &[char], start: usize| {
                let end = start
                    + text[start..]
                        .iter()
                        .take_while(|c| c.is_ascii_digit())
                        .count();
                let value = text[start..end].iter().fold(0u128, |value, c| {
                    value.saturating_mul(10) + u128::from(*c as u8 - b'0')
                });
                (value, end)
            };
            let ((x, next_i), (y, next_j)) = (digits(&a, i), digits(&b, j));
            if x != y {
                return x.cmp(&y);
            }
            (i, j) = (next_i, next_j);
        } else if is_separator(a[i]) && is_separator(b[j]) {
            (i, j) = (i + 1, j + 1);
        } else {
            let (x, y) = (lower(a[i]), lower(b[j]));
            if x != y {
                return x.cmp(&y);
            }
            (i, j) = (i + 1, j + 1);
        }
    }
    (a.len() - i).min(1).cmp(&(b.len() - j).min(1))
}

fn is_separator(c: char) -> bool {
    c == '/' || c == '\\'
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Lists `folder` as LibreSprite's menu does: folders first, then scripts,
/// each by name; files that are not scripts are left out. Each script's
/// `///listen` events are added to `found`.
fn scan_folder(folder: &Path, found: &mut Vec<(String, PathBuf)>, depth: usize) -> Vec<Entry> {
    let Ok(read) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut children: Vec<(bool, String, PathBuf)> = read
        .flatten()
        .map(|entry| {
            let path = entry.path();
            (
                path.is_dir(),
                entry.file_name().to_string_lossy().into_owned(),
                path,
            )
        })
        .collect();
    children
        .sort_by(|(a_dir, a, _), (b_dir, b, _)| b_dir.cmp(a_dir).then_with(|| compare_names(a, b)));
    let mut entries = Vec::new();
    for (is_dir, name, path) in children {
        if is_dir {
            // A folder that links back up must not scan forever.
            let children = if depth < MAX_DEPTH {
                scan_folder(&path, found, depth + 1)
            } else {
                Vec::new()
            };
            entries.push(Entry {
                name,
                path,
                children: Some(children),
            });
        } else if let Some(events) = listened(&path) {
            let script = grants::canonical(&path);
            found.extend(events.into_iter().map(|event| (event, script.clone())));
            entries.push(Entry {
                name,
                path,
                children: None,
            });
        }
    }
    entries
}

const MAX_DEPTH: usize = 16;

/// Scans `folders` in order, replacing the `///listen` hooks and forgetting
/// which scripts ran, as LibreSprite's Rescan scripts. Environments stay:
/// a listening script's next event runs it again, which replaces its
/// environment unless critical work is still open.
pub fn scan(folders: &[PathBuf]) -> Vec<Entry> {
    let mut found = Vec::new();
    let mut entries = Vec::new();
    for folder in folders {
        if folder.is_dir() {
            entries.extend(scan_folder(folder, &mut found, 0));
        }
    }
    *hooks() = found;
    loaded().clear();
    entries
}

/// The user's folder, created if needed as LibreSprite does when it builds
/// the menu, then the bundled one.
pub fn folders(create: bool) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    if let Some(user) = user_folder() {
        if create {
            let _ = std::fs::create_dir_all(&user);
        }
        folders.push(user);
    }
    folders.extend(bundled_folder());
    folders
}

/// The scripts that listen for `event`, in scan order.
pub fn listeners(event: &str) -> Vec<PathBuf> {
    hooks()
        .iter()
        .filter(|(name, _)| name == event)
        .map(|(_, script)| script.clone())
        .collect()
}

/// Whether `script` ran since the last rescan.
pub fn is_loaded(script: &Path) -> bool {
    loaded().contains(&grants::canonical(script))
}

/// Notes that `script` ran to its end.
pub(crate) fn mark_loaded(script: &Path) {
    loaded().insert(script.to_path_buf());
}

/// Copies `source` into `folder` under its own name, as LibreSprite's
/// Install script, and returns the copy.
#[cfg_attr(
    not(feature = "desktop"),
    allow(dead_code, reason = "only the desktop installs scripts")
)]
pub fn install_into(source: &Path, folder: &Path) -> Result<PathBuf, String> {
    let name = source
        .file_name()
        .ok_or_else(|| format!("{} is not a file", source.display()))?;
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("Could not create {}: {error}", folder.display()))?;
    let destination = folder.join(name);
    if grants::canonical(source) != grants::canonical(&destination) {
        std::fs::copy(source, &destination).map_err(|error| {
            format!(
                "Could not install {} into {}: {error}",
                source.display(),
                folder.display()
            )
        })?;
    }
    Ok(destination)
}

/// Copies `source` into the user's scripts folder.
#[cfg_attr(
    not(feature = "desktop"),
    allow(dead_code, reason = "only the desktop installs scripts")
)]
pub fn install(source: &Path) -> Result<PathBuf, String> {
    let folder = user_folder().ok_or("there is no profile folder to install scripts into")?;
    install_into(source, &folder)
}

/// Delivers `event` to the loaded `script` with no document, returning the
/// error it ended with.
fn deliver(script: &Path, event: &str) -> Result<(), String> {
    let cancel = Arc::new(AtomicBool::new(false));
    thread::with_shared(|scripts| {
        scripts.dispatch(
            script,
            vec![Event::Str(event.to_owned())],
            Target::default(),
            cancel,
        )
    })
    .map_err(|error| format!("the scripting thread did not start: {error}"))?
    .recv()
    .unwrap_or_else(|_| {
        Err(format!(
            "{}: the script stopped unexpectedly",
            script.display()
        ))
    })
    .map(|_| ())
}

/// Raises `event` for each script listening for it, without a window: a
/// script that has not run since the last rescan runs first, with the
/// permissions it asks for granted, as LibreSprite's batch mode does. A run
/// that fails drops the event for that script. Errors go to standard error.
pub fn raise_headless(event: &str) {
    for script in listeners(event) {
        if !is_loaded(&script) {
            let ran = super::run(&script, None, None, true, Default::default());
            if let Err(error) = ran {
                eprintln!("{error}");
            }
            if !is_loaded(&script) {
                continue;
            }
        }
        if let Err(error) = deliver(&script, event) {
            eprintln!("{error}");
        }
    }
}

/// Scans the script folders and raises `app_boot`, for batch runs.
pub fn boot_headless() {
    scan(&folders(false));
    raise_headless("app_boot");
}

#[cfg(test)]
mod tests;
