// SPDX-License-Identifier: GPL-2.0-only

use std::io;
use std::path::Path;
use std::time::UNIX_EPOCH;

/// What the source provider needs to know about a path.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FileInfo {
    pub is_file: bool,
    pub length: u64,
    /// Unix seconds and nanoseconds, if the time is readable.
    pub modified: Option<(i64, u32)>,
}

/// File access for Smart Object sources. Hosts without a file system and
/// tests supply their own.
pub trait SourceFiles {
    /// `None` when nothing exists at `path`.
    fn info(&self, path: &Path) -> Option<FileInfo>;
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    /// Writes a converted source, creating missing folders and replacing any
    /// file at `path`. Hosts that cannot write refuse.
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let _ = (path, bytes);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "this host cannot write files",
        ))
    }
}

/// The local file system. Linked sources are only read; Convert writes new
/// ones.
#[derive(Clone, Copy, Debug, Default)]
pub struct NativeFiles;

impl SourceFiles for NativeFiles {
    fn info(&self, path: &Path) -> Option<FileInfo> {
        let metadata = std::fs::metadata(path).ok()?;
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .and_then(|time| Some((i64::try_from(time.as_secs()).ok()?, time.subsec_nanos())));
        Some(FileInfo {
            is_file: metadata.is_file(),
            length: metadata.len(),
            modified,
        })
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let length = std::fs::metadata(path)?.len();
        if length > pixelee_codecs::MAX_FILE_BYTES as u64 {
            return Err(io::Error::other("linked file is too large"));
        }
        std::fs::read(path)
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if let Some(folder) = path
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
        {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(path, bytes)
    }
}
