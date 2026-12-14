// SPDX-License-Identifier: GPL-2.0-only

//! Script permissions, as LibreSprite has them. A script asks for
//! privileged APIs with `///permission <name>...` lines in its leading `///`
//! header. The host decides which to grant before the run, and each gated
//! call checks the grants of the running script.

use std::collections::BTreeSet;

/// A privileged capability a script can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Permission {
    FsRead,
    FsWrite,
    NetFetch,
    NetServe,
    AppLaunch,
}

/// A set of permissions.
pub type Permissions = BTreeSet<Permission>;

impl Permission {
    pub const ALL: [Self; 5] = [
        Self::FsRead,
        Self::FsWrite,
        Self::NetFetch,
        Self::NetServe,
        Self::AppLaunch,
    ];

    /// The name scripts and the grant store use.
    pub fn name(self) -> &'static str {
        match self {
            Self::FsRead => "fs.read",
            Self::FsWrite => "fs.write",
            Self::NetFetch => "net.fetch",
            Self::NetServe => "net.serve",
            Self::AppLaunch => "app.launch",
        }
    }

    /// The permission with `name`, which is case-sensitive.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|permission| permission.name() == name)
    }

    /// The error a denied call reports.
    pub fn deny_message(self) -> String {
        format!(
            "Permission denied: '{}' permission not granted to this script",
            self.name()
        )
    }
}

/// What the running script may do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Access {
    /// Code that is not a script file, such as a console line, may do
    /// everything.
    Unrestricted,
    /// A script file may do what it was granted.
    Granted(Permissions),
}

impl Default for Access {
    fn default() -> Self {
        Self::Granted(Permissions::new())
    }
}

impl Access {
    pub fn allows(&self, permission: Permission) -> bool {
        match self {
            Self::Unrestricted => true,
            Self::Granted(granted) => granted.contains(&permission),
        }
    }
}

/// The permissions `source` asks for in its leading `///` header. The
/// header ends at the first line that does not start with `///` or holds
/// nothing after it. Keys are case-insensitive; unknown names are ignored.
pub fn requested(source: &[u8]) -> Permissions {
    let mut result = Permissions::new();
    let text = String::from_utf8_lossy(source);
    for line in text.lines() {
        let line = line.trim();
        let mut parts: Vec<&str> = line.split(' ').map(str::trim).collect();
        let Some(first) = parts.first().and_then(|part| part.strip_prefix("///")) else {
            break;
        };
        let first = first.trim();
        if first.is_empty() {
            parts.remove(0);
            if parts.is_empty() {
                break;
            }
        } else {
            parts[0] = first;
        }
        let key = parts.remove(0).to_lowercase();
        if key != "permission" {
            continue;
        }
        result.extend(parts.into_iter().filter_map(Permission::from_name));
    }
    result
}
