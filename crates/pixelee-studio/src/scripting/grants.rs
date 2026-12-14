// SPDX-License-Identifier: GPL-2.0-only

//! The permissions each script was granted, kept in
//! `script_permissions.json` in the profile as
//! `{"<script path>": {"granted": ["fs.read", ...]}}`, as LibreSprite does.

use pixelee_scripting::{Permission, Permissions};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const FILE: &str = "script_permissions.json";

pub struct Grants {
    file: Option<PathBuf>,
    records: BTreeMap<String, Permissions>,
}

impl Grants {
    /// The grants in `profile`, or none without a profile. A missing or
    /// damaged file counts as empty.
    pub fn load(profile: Option<&Path>) -> Self {
        let file = profile.map(|profile| profile.join(FILE));
        let records = file
            .as_deref()
            .and_then(|file| std::fs::read(file).ok())
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .map(|root| parse(&root))
            .unwrap_or_default();
        Self { file, records }
    }

    pub fn granted(&self, script: &Path) -> Permissions {
        self.records.get(&key(script)).cloned().unwrap_or_default()
    }

    /// Adds `permissions` to what `script` may do and saves the file.
    pub fn grant(&mut self, script: &Path, permissions: &Permissions) -> std::io::Result<()> {
        self.records
            .entry(key(script))
            .or_default()
            .extend(permissions.iter().copied());
        self.save()
    }

    fn save(&self) -> std::io::Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let root: Map<String, Value> = self
            .records
            .iter()
            .map(|(path, granted)| {
                let names: Vec<&str> = granted.iter().map(|permission| permission.name()).collect();
                (path.clone(), json!({ "granted": names }))
            })
            .collect();
        let bytes = serde_json::to_vec_pretty(&Value::Object(root))?;
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        pixelee_codecs::atomic_write(file, |out| Ok(std::io::Write::write_all(out, &bytes)?))
            .map_err(std::io::Error::other)
    }
}

fn parse(root: &Value) -> BTreeMap<String, Permissions> {
    let Some(root) = root.as_object() else {
        return BTreeMap::new();
    };
    root.iter()
        .filter_map(|(path, entry)| {
            let granted = entry.get("granted")?.as_array()?;
            let permissions = granted
                .iter()
                .filter_map(Value::as_str)
                .filter_map(Permission::from_name)
                .collect();
            Some((path.clone(), permissions))
        })
        .collect()
}

/// The key a script's grants are stored under: its absolute, normalized
/// path.
pub fn key(script: &Path) -> String {
    canonical(script).display().to_string()
}

/// `script` made absolute against the current folder, with `.` and `..`
/// folded, without touching the file system.
pub fn canonical(script: &Path) -> PathBuf {
    use std::path::Component;
    let absolute = if script.is_absolute() {
        script.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(script)
    };
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// What a run may do: the script's grants, after granting what it asks
/// for when there is no window to ask in, as LibreSprite does. Returns the
/// access and, when permissions were granted that way, the warning to show.
pub fn ensure_headless(
    grants: &mut Grants,
    script: &Path,
    requested: &Permissions,
) -> (Permissions, Option<String>) {
    let granted = grants.granted(script);
    let missing: Permissions = requested.difference(&granted).copied().collect();
    if missing.is_empty() {
        return (granted, None);
    }
    // A profile that cannot be written still lets this run go ahead.
    let _ = grants.grant(script, &missing);
    let names: Vec<&str> = missing.iter().map(|permission| permission.name()).collect();
    let warning = format!(
        "Warning: no UI to prompt for permissions; auto-granted {} for {}",
        names.join(" "),
        key(script)
    );
    (granted.union(&missing).copied().collect(), Some(warning))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants_persist_per_script_and_ignore_unknown_names() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("a").join("..").join("tool.js");
        let mut grants = Grants::load(Some(dir.path()));
        assert!(grants.granted(&script).is_empty());
        grants.grant(&script, &[Permission::FsRead].into()).unwrap();
        grants
            .grant(&dir.path().join("tool.js"), &[Permission::NetFetch].into())
            .unwrap();
        let again = Grants::load(Some(dir.path()));
        assert_eq!(
            again.granted(&dir.path().join("tool.js")),
            [Permission::FsRead, Permission::NetFetch].into()
        );
        let saved: Value =
            serde_json::from_slice(&std::fs::read(dir.path().join(FILE)).unwrap()).unwrap();
        let entry = &saved[key(&script)];
        assert_eq!(entry["granted"], json!(["fs.read", "net.fetch"]));

        // Unknown names, odd entries and damaged files are ignored.
        let (x, y, z) = (
            dir.path().join("x.js"),
            dir.path().join("y.js"),
            dir.path().join("z.js"),
        );
        let odd = json!({
            key(&x): {"granted": ["fs.write", "net.nope", 3]},
            key(&y): 5,
            key(&z): {},
        });
        std::fs::write(dir.path().join(FILE), odd.to_string()).unwrap();
        let odd = Grants::load(Some(dir.path()));
        assert_eq!(odd.granted(&x), [Permission::FsWrite].into());
        assert!(odd.granted(&y).is_empty());
        assert!(odd.granted(&z).is_empty());
        std::fs::write(dir.path().join(FILE), "not json").unwrap();
        assert!(Grants::load(Some(dir.path())).records.is_empty());

        // Without a profile nothing is stored.
        let mut none = Grants::load(None);
        none.grant(&script, &[Permission::FsRead].into()).unwrap();
        assert_eq!(none.granted(&script), [Permission::FsRead].into());
    }

    #[test]
    fn headless_runs_grant_what_they_ask_for_with_a_warning() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("tool.js");
        let mut grants = Grants::load(Some(dir.path()));
        grants.grant(&script, &[Permission::FsRead].into()).unwrap();
        let requested: Permissions = [
            Permission::FsRead,
            Permission::AppLaunch,
            Permission::NetServe,
        ]
        .into();
        let (access, warning) = ensure_headless(&mut grants, &script, &requested);
        assert_eq!(access, requested);
        assert_eq!(
            warning.unwrap(),
            format!(
                "Warning: no UI to prompt for permissions; auto-granted net.serve app.launch for {}",
                key(&script)
            )
        );
        assert_eq!(Grants::load(Some(dir.path())).granted(&script), requested);
        // A second run needs no warning, and nothing it did not ask for is
        // granted.
        let (access, warning) = ensure_headless(&mut grants, &script, &[Permission::FsRead].into());
        assert_eq!(access, requested);
        assert_eq!(warning, None);
        assert!(!access.contains(&Permission::FsWrite));
    }
}
