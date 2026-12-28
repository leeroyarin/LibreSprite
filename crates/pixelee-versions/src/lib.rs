// SPDX-License-Identifier: GPL-2.0-only

//! Saved versions of a document: full snapshots with thumbnails, listed in a manifest kept in
//! a `.versions` folder next to the document, or in any storage a host supplies, and the pixel
//! diff of a version against the current document.

mod diff;
mod manifest;
mod storage;
mod store;
mod thumbnail;

pub use diff::{
    DIFF_ADDED, DIFF_MODIFIED, DIFF_REMOVED, DiffCounts, VersionDiff, diff_images, diff_sprites,
    flatten_frame,
};
pub use manifest::{MANIFEST_FILE, MANIFEST_FORMAT, Manifest, VersionEntry};
pub use storage::{FsStorage, MemoryStorage, VersionStorage, normalize_path, versions_dir};
pub use store::{
    DEFAULT_AUTHOR, RECOVERED_AUTHOR, SNAPSHOT_EXTENSION, Stamp, THUMBNAIL_EXTENSION, VersionStore,
    snapshot_base,
};
pub use thumbnail::{THUMBNAIL_SIZE, thumbnail_png, thumbnail_size};
