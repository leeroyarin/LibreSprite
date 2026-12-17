// SPDX-License-Identifier: GPL-2.0-only

//! Six Surface carving: the voxel volume cut from the face silhouettes, joined across unlinked
//! columns and sculpted by the depth sheet, and a cache of carved volumes.

mod cache;
mod linked;
mod volume;

pub use cache::{VOLUME_CACHE_SIZE, VolumeCache, volume_key};
pub use linked::{ColumnLinks, LinkedSamples, column_of, is_upper};
pub use volume::{PIVOT_CENTER, Pivot, Volume, carve};
