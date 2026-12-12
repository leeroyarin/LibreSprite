// SPDX-License-Identifier: GPL-2.0-only

use crate::Result;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const RECENT_LIMIT: usize = 16;
const MAX_RECENT_BYTES: u64 = 256 * 1024;
const RECENT_FILENAME: &str = "recent-files.json";

#[derive(Default)]
pub(crate) struct RecentFiles {
    paths: Vec<PathBuf>,
}

impl RecentFiles {
    pub(crate) fn load(profile: &Path) -> Result<Self> {
        let mut bytes = Vec::new();
        match File::open(profile.join(RECENT_FILENAME)) {
            Ok(file) => file.take(MAX_RECENT_BYTES + 1).read_to_end(&mut bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        if bytes.len() as u64 > MAX_RECENT_BYTES {
            return Err("Recent files list exceeds its size limit".into());
        }
        let paths: Vec<PathBuf> = serde_json::from_slice(&bytes)?;
        let mut list = Self::default();
        for path in paths.iter().rev().filter(|path| path.is_file()) {
            list.record(path);
        }
        Ok(list)
    }

    pub(crate) fn import<'a>(profile: &Path, paths: impl Iterator<Item = &'a Path>) -> Result<()> {
        if profile.join(RECENT_FILENAME).try_exists()? {
            return Ok(());
        }
        let paths: Vec<_> = paths.take(RECENT_LIMIT).collect();
        if !paths.is_empty() {
            let mut recent = Self::default();
            for path in paths.into_iter().rev() {
                recent.record(path);
            }
            recent.save(profile)?;
        }
        Ok(())
    }

    pub(crate) fn record(&mut self, path: &Path) {
        let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        self.paths.retain(|entry| *entry != path);
        self.paths.insert(0, path);
        self.paths.truncate(RECENT_LIMIT);
    }

    pub(crate) fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    pub(crate) fn save(&self, profile: &Path) -> Result<()> {
        let bytes = serde_json::to_vec(&self.paths)?;
        pixelee_codecs::atomic_write(&profile.join(RECENT_FILENAME), |file| {
            Ok(file.write_all(&bytes)?)
        })?;
        Ok(())
    }
}

pub(crate) fn same_path(first: &Path, second: &Path) -> bool {
    first == second
        || fs::canonicalize(first)
            .ok()
            .is_some_and(|path| fs::canonicalize(second).is_ok_and(|other| path == other))
}

pub(crate) fn open_associated(path: &Path, folder: bool) -> Result<()> {
    let path = std::path::absolute(path)?;
    let target = if folder {
        path.parent().ok_or("The file has no containing folder")?
    } else {
        &path
    };
    if !target.exists() {
        return Err(format!("{} is no longer available", target.display()).into());
    }
    sdl3::url::open_url(&file_url(target)?)?;
    Ok(())
}

fn file_url(path: &Path) -> Result<String> {
    let path = path.to_str().ok_or("This path is not valid Unicode")?;
    let mut url = String::from("file://");
    if cfg!(windows) {
        let windows = path.replace('\\', "/");
        let path = windows.strip_prefix("//?/").unwrap_or(&windows);
        if let Some(share) = path
            .strip_prefix("UNC/")
            .or_else(|| path.strip_prefix("//"))
        {
            append_path(&mut url, share, false);
        } else {
            url.push('/');
            append_path(&mut url, path, true);
        }
    } else {
        append_path(&mut url, path, false);
    }
    Ok(url)
}

fn append_path(url: &mut String, path: &str, drive: bool) {
    for (index, byte) in path.bytes().enumerate() {
        if byte.is_ascii_alphanumeric()
            || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~')
            || drive && index == 1 && byte == b':'
        {
            url.push(char::from(byte));
        } else {
            write!(url, "%{byte:02X}").expect("writing to a String succeeds");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_files_survive_restart_in_most_recent_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut recent = RecentFiles::load(dir.path()).unwrap();
        for number in 0..20 {
            let path = dir.path().join(format!("art-{number}.ase"));
            fs::write(&path, []).unwrap();
            recent.record(&path);
        }
        let older = dir.path().join("art-7.ase");
        recent.record(&older);
        recent.save(dir.path()).unwrap();
        let reopened = RecentFiles::load(dir.path()).unwrap();
        assert_eq!(reopened.paths(), recent.paths());
        assert!(same_path(&reopened.paths()[0], &older));
        assert_eq!(reopened.paths().len(), RECENT_LIMIT);
        fs::remove_file(older).unwrap();
        let reopened = RecentFiles::load(dir.path()).unwrap();
        assert_eq!(reopened.paths().len(), RECENT_LIMIT - 1);
        assert!(same_path(
            &reopened.paths()[0],
            &dir.path().join("art-19.ase")
        ));
    }

    #[test]
    fn file_urls_keep_paths_local_and_escape_url_delimiters() {
        #[cfg(windows)]
        let (path, expected) = (
            Path::new(r"\\?\C:\art\A #?%é.ase"),
            "file:///C:/art/A%20%23%3F%25%C3%A9.ase",
        );
        #[cfg(not(windows))]
        let (path, expected) = (
            Path::new("/art/A #?%é.ase"),
            "file:///art/A%20%23%3F%25%C3%A9.ase",
        );
        assert_eq!(file_url(path).unwrap(), expected);
        #[cfg(windows)]
        assert_eq!(
            file_url(Path::new(r"\\?\UNC\server\share\test sprite.ase")).unwrap(),
            "file://server/share/test%20sprite.ase"
        );
    }
}
