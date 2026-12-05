// SPDX-License-Identifier: GPL-2.0-only

use crate::Result;
use cap_std::{ambient_authority, fs::Dir};
use libarchive_oxide::{
    ArchiveReader, Extractor, SeekArchiveReader, libarchive_oxide_core::Limits,
};
use rar_rs::{ArchiveReader as RarReader, ExtractOptions};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const MAX_ARCHIVE: u64 = 256 * 1024 * 1024;
const MAX_OUTPUT: u64 = 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 100_000;

pub fn extract(input: &Path, output: &Path) -> Result<()> {
    let mut file = File::open(input)?;
    if file.metadata()?.len() > MAX_ARCHIVE {
        return Err("extension archive is too large".into());
    }
    let name = output.file_name().ok_or("choose a new output directory")?;
    let parent = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let staging = tempfile::Builder::new()
        .prefix(".pixelee-extension-")
        .tempdir_in(parent)?;
    let mut signature = [0; 8];
    file.read_exact(&mut signature)?;
    file.seek(SeekFrom::Start(0))?;
    if signature.starts_with(b"Rar!\x1a\x07") {
        extract_rar(input, staging.path())?;
    } else {
        extract_standard(file, signature, staging.path())?;
    }
    let destination = parent.join(name);
    if fs::symlink_metadata(&destination).is_ok() {
        return Err(format!("output already exists: {}", destination.display()).into());
    }
    fs::rename(staging.path(), destination)?;
    Ok(())
}

fn extract_standard(file: File, signature: [u8; 8], output: &Path) -> Result<()> {
    let limits = Limits::safe()
        .with_decoded_total(Some(MAX_OUTPUT))
        .with_entry_bytes(Some(MAX_OUTPUT))
        .with_entries(Some(MAX_ENTRIES as u64));
    let root = Dir::open_ambient_dir(output, ambient_authority())?;
    let mut extractor = Extractor::with_limits(root, limits);
    let report = if signature.starts_with(b"PK")
        || signature.starts_with(&[0x37, 0x7a, 0xbc, 0xaf, 0x27, 0x1c])
    {
        let mut archive = SeekArchiveReader::with_limits(file, limits)?;
        extractor.extract_seek_matching(&mut archive, |_| true)?
    } else {
        let mut archive = ArchiveReader::with_limits(file, limits);
        extractor.extract(&mut archive)?
    };
    if report.has_rejections() || report.outcomes().is_empty() {
        return Err("extension archive is empty or contains unsupported entries".into());
    }
    Ok(())
}

fn extract_rar(input: &Path, output: &Path) -> Result<()> {
    let mut archive = RarReader::open(input)?;
    if archive.entries().len() == 0 || archive.entries().len() > MAX_ENTRIES {
        return Err("RAR extension has an invalid number of entries".into());
    }
    let mut bytes = 0_u64;
    let mut members = Vec::new();
    for entry in archive.entries() {
        let path = libarchive_oxide::sanitize(entry.name().as_bytes())
            .ok_or("unsafe archive entry path")?;
        bytes = bytes
            .checked_add(entry.size())
            .filter(|&bytes| bytes <= MAX_OUTPUT)
            .ok_or("extension extraction exceeds the size limit")?;
        if entry.is_encrypted() || entry.damaged() {
            return Err("encrypted or damaged RAR extension entries are unsupported".into());
        }
        members.push((entry.id(), path, entry.is_dir()));
    }
    let options = ExtractOptions {
        max_unpacked_bytes: Some(MAX_OUTPUT),
        max_total_unpacked_bytes: Some(MAX_OUTPUT),
        max_dict_size: Some(64 * 1024 * 1024),
        ..ExtractOptions::default()
    };
    for (id, path, directory) in members {
        let destination = output.join(path);
        if directory {
            fs::create_dir_all(&destination)?;
        } else {
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(destination)?;
            archive.copy_entry_to_with_options(id, &mut file, options.clone())?;
        }
    }
    Ok(())
}
