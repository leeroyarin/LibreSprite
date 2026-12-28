// SPDX-License-Identifier: GPL-2.0-only

//! Saved versions of a document: full snapshots with thumbnails, listed in a manifest kept in
//! a `.versions` folder next to the document, or in any storage a host supplies.

mod manifest;
mod storage;
mod store;
mod thumbnail;

pub use manifest::{MANIFEST_FILE, MANIFEST_FORMAT, Manifest, VersionEntry};
pub use storage::{FsStorage, MemoryStorage, VersionStorage, normalize_path, versions_dir};
pub use store::{
    DEFAULT_AUTHOR, RECOVERED_AUTHOR, SNAPSHOT_EXTENSION, Stamp, THUMBNAIL_EXTENSION, VersionStore,
    snapshot_base,
};
pub use thumbnail::{THUMBNAIL_SIZE, thumbnail_png, thumbnail_size};
