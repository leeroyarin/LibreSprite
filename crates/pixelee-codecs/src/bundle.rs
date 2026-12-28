// SPDX-License-Identifier: GPL-2.0-only

//! Saves several files as one unit, such as an OBJ model with its MTL and PNG.
//!
//! No file system replaces several files at once, so a save keeps a journal next to the first
//! file, as the Pixly pair save does:
//!
//! 1. Write every new file to `<target>.pixelee-new`.
//! 2. Atomically write `<first>.pixelee-journal`, which records which targets existed.
//! 3. In order, move each old target to `<target>.pixelee-old` and the new file onto it.
//! 4. Delete the journal. This is the commit point.
//! 5. Delete the backups.
//!
//! The next save of the same bundle, or [`recover_bundle`], first rolls back any journal it
//! finds: backups return to their targets and targets that did not exist before are removed.
//! A save that stops before step 4, by an error or by the process ending, therefore leaves the
//! previous bundle, and one that reaches step 4 leaves the new one.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::{Error, Result};

const JOURNAL: &str = "pixelee-journal";
const STAGED: &str = "pixelee-new";
const BACKUP: &str = "pixelee-old";
const JOURNAL_HEADER: &str = "pixelee bundle save journal 1";

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(suffix);
    PathBuf::from(name)
}

/// Replaces every `(path, bytes)` file together. The paths must differ and name regular files
/// or nothing.
pub fn save_bundle(files: &[(&Path, &[u8])]) -> Result<()> {
    save_bundle_with(files, &mut |_| Ok(()))
}

/// [`save_bundle`] that fails before its `step`-th file system change after staging (0 is
/// the journal), to test recovery.
#[doc(hidden)]
pub fn save_bundle_failing_at(files: &[(&Path, &[u8])], step: usize) -> Result<()> {
    let mut count = 0;
    save_bundle_with(files, &mut |_| {
        let at = count;
        count += 1;
        if at == step {
            Err(io::Error::other("injected bundle save failure"))
        } else {
            Ok(())
        }
    })
}

/// A file system change of the save, reported before it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Journal,
    Backup(usize),
    Replace(usize),
    Commit,
    Cleanup,
}

fn save_bundle_with(
    files: &[(&Path, &[u8])],
    hook: &mut dyn FnMut(Step) -> io::Result<()>,
) -> Result<()> {
    let paths: Vec<&Path> = files.iter().map(|(path, _)| *path).collect();
    let Some(&first) = paths.first() else {
        return Ok(());
    };
    for (i, path) in paths.iter().enumerate() {
        if paths[..i].contains(path) {
            return Err(Error::Invalid("bundle files must have different paths"));
        }
        if path.is_dir() {
            return Err(Error::Invalid("bundle output path is a directory"));
        }
    }
    recover_bundle(&paths)?;
    let existed = paths
        .iter()
        .map(|path| existing_file(path))
        .collect::<Result<Vec<bool>>>()?;
    // A rollback restores any backup it finds, so none may be left from an earlier save.
    remove_leftovers(&paths)?;
    let journal = sibling(first, JOURNAL);
    let staged_journal = sibling(&journal, STAGED);
    let mut text = format!("{JOURNAL_HEADER}\n");
    for &e in &existed {
        text.push_str(&format!("existed: {e}\n"));
    }
    let staged = files
        .iter()
        .try_for_each(|(path, bytes)| write_synced(&sibling(path, STAGED), bytes))
        .and_then(|()| write_synced(&staged_journal, text.as_bytes()));
    if let Err(error) = staged {
        let _ = remove_staged(&paths);
        return Err(error.into());
    }
    let result = hook(Step::Journal)
        .and_then(|()| fs::rename(&staged_journal, &journal))
        .and_then(|()| commit(&paths, &existed, hook));
    if let Err(error) = result {
        return match roll_back(&paths, &existed) {
            Ok(()) => Err(error.into()),
            Err(restore) => Err(Error::Codec(format!(
                "saving {} failed ({error}) and the previous files could not be restored yet ({restore}). Saving it again restores them first.",
                first.display()
            ))),
        };
    }
    // The save is committed. Backups that cannot be removed now go with the next save.
    if hook(Step::Cleanup).is_ok() {
        let _ = remove_leftovers(&paths);
    }
    Ok(())
}

fn commit(
    paths: &[&Path],
    existed: &[bool],
    hook: &mut dyn FnMut(Step) -> io::Result<()>,
) -> io::Result<()> {
    for (i, (&target, &existed)) in paths.iter().zip(existed).enumerate() {
        if existed {
            hook(Step::Backup(i))?;
            fs::rename(target, sibling(target, BACKUP))?;
        }
        hook(Step::Replace(i))?;
        fs::rename(sibling(target, STAGED), target)?;
    }
    hook(Step::Commit)?;
    fs::remove_file(sibling(paths[0], JOURNAL))
}

/// Rolls back a save of the bundle `paths` that stopped before its commit point. Returns
/// whether one was found. Without a journal it only removes leftover files, best effort.
pub fn recover_bundle(paths: &[&Path]) -> Result<bool> {
    let Some(&first) = paths.first() else {
        return Ok(false);
    };
    let journal = match fs::read_to_string(sibling(first, JOURNAL)) {
        Ok(journal) => journal,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let _ = remove_leftovers(paths);
            return Ok(false);
        }
        Err(error) => return Err(error.into()),
    };
    let existed = parse_journal(&journal, paths.len()).ok_or_else(|| {
        Error::Codec(format!(
            "unreadable bundle save journal at {}",
            sibling(first, JOURNAL).display()
        ))
    })?;
    roll_back(paths, &existed)?;
    Ok(true)
}

fn parse_journal(text: &str, count: usize) -> Option<Vec<bool>> {
    let mut lines = text.lines();
    if lines.next()? != JOURNAL_HEADER {
        return None;
    }
    let existed = lines
        .map(|line| line.strip_prefix("existed: ")?.parse().ok())
        .collect::<Option<Vec<bool>>>()?;
    (existed.len() == count).then_some(existed)
}

/// Restores the previous targets. Every step can repeat, so a rollback that is itself
/// interrupted finishes on the next save.
fn roll_back(paths: &[&Path], existed: &[bool]) -> io::Result<()> {
    for (&target, &existed) in paths.iter().zip(existed) {
        let backup = sibling(target, BACKUP);
        if backup.exists() {
            fs::rename(&backup, target)?;
        } else if !existed {
            remove_if_present(target)?;
        }
    }
    remove_staged(paths)?;
    remove_if_present(&sibling(paths[0], JOURNAL))
}

/// Removes files of earlier saves when no journal exists: backups then belong to a committed
/// save, and staged files to one that never reached its journal.
fn remove_leftovers(paths: &[&Path]) -> io::Result<()> {
    for path in paths {
        remove_if_present(&sibling(path, BACKUP))?;
    }
    remove_staged(paths)
}

fn remove_staged(paths: &[&Path]) -> io::Result<()> {
    for path in paths {
        remove_if_present(&sibling(path, STAGED))?;
    }
    remove_if_present(&sibling(&sibling(paths[0], JOURNAL), STAGED))
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn existing_file(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.is_file() => Ok(true),
        Ok(_) => Err(Error::Invalid("bundle destination must be a regular file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &Path) -> Option<Vec<u8>> {
        fs::read(path).ok()
    }

    fn leftovers(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".pixelee-"))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn bundle_saves_together_and_rolls_back_at_every_step() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("m.obj");
        let b = dir.path().join("m.mtl");
        let c = dir.path().join("m.png");
        let paths = [a.as_path(), b.as_path(), c.as_path()];
        let first: [&[u8]; 3] = [b"obj 1", b"mtl 1", b"png 1"];
        let second: [&[u8]; 3] = [b"obj 2", b"mtl 2", b"png 2"];
        let files = |bytes: [&'static [u8]; 3]| -> Vec<(&Path, &[u8])> {
            paths.iter().copied().zip(bytes).collect()
        };
        let contents = || paths.map(read);
        let as_vec = |bytes: [&[u8]; 3]| bytes.map(|b| Some(b.to_vec()));

        // A first save that fails leaves nothing; one that succeeds leaves only the three files.
        // Steps: journal, then a replace per new target, then the commit.
        for step in 0..5 {
            assert!(
                save_bundle_failing_at(&files(first), step).is_err(),
                "{step}"
            );
            assert_eq!(contents(), [None, None, None], "{step}");
            assert!(leftovers(dir.path()).is_empty(), "{step}");
        }
        save_bundle(&files(first)).unwrap();
        assert_eq!(contents(), as_vec(first));
        assert!(leftovers(dir.path()).is_empty());

        // Replacing it fails at the journal, at each backup and replace, and at the commit:
        // every time the first bundle is still there, whole.
        for step in 0..8 {
            assert!(
                save_bundle_failing_at(&files(second), step).is_err(),
                "{step}"
            );
            assert_eq!(contents(), as_vec(first), "{step}");
            assert!(leftovers(dir.path()).is_empty(), "{step}");
        }
        // A failure at the cleanup is after the commit: the new bundle stands.
        save_bundle_failing_at(&files(second), 8).unwrap();
        assert_eq!(contents(), as_vec(second));
        save_bundle(&files(first)).unwrap();
        assert!(leftovers(dir.path()).is_empty());

        // A save cut off mid-commit (a journal and one target replaced) is rolled back by the
        // next save, or by recover_bundle.
        let interrupted = || {
            for (path, bytes) in files(second) {
                fs::write(sibling(path, STAGED), bytes).unwrap();
            }
            fs::write(
                sibling(&a, JOURNAL),
                format!("{JOURNAL_HEADER}\nexisted: true\nexisted: true\nexisted: true\n"),
            )
            .unwrap();
            fs::rename(&a, sibling(&a, BACKUP)).unwrap();
            fs::rename(sibling(&a, STAGED), &a).unwrap();
        };
        interrupted();
        assert_eq!(contents()[0], Some(second[0].to_vec()));
        assert!(recover_bundle(&paths).unwrap());
        assert_eq!(contents(), as_vec(first));
        assert!(leftovers(dir.path()).is_empty());
        assert!(!recover_bundle(&paths).unwrap());
        interrupted();
        save_bundle(&files(second)).unwrap();
        assert_eq!(contents(), as_vec(second));
        assert!(leftovers(dir.path()).is_empty());

        // An unreadable journal is an error, not a guess.
        fs::write(sibling(&a, JOURNAL), "something else\n").unwrap();
        assert!(recover_bundle(&paths).is_err());
        assert!(save_bundle(&files(first)).is_err());
        fs::write(
            sibling(&a, JOURNAL),
            format!("{JOURNAL_HEADER}\nexisted: true\n"),
        )
        .unwrap();
        assert!(recover_bundle(&paths).is_err());
        fs::remove_file(sibling(&a, JOURNAL)).unwrap();

        // Paths must differ and must not be folders; an empty bundle does nothing.
        assert!(save_bundle(&[(a.as_path(), b"x"), (a.as_path(), b"y")]).is_err());
        assert!(save_bundle(&[(dir.path(), b"x")]).is_err());
        save_bundle(&[]).unwrap();
        assert!(!recover_bundle(&[]).unwrap());
        assert_eq!(contents(), as_vec(second));
    }
}
