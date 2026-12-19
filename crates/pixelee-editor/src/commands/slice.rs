// SPDX-License-Identifier: GPL-2.0-only

use std::collections::HashSet;

use pixelee_codecs::{Error, Result};
use pixelee_core::{Slice, SliceBounds, SliceKey, Sprite};

use crate::{Document, Edit, Region};

/// Slice metadata edits. Each command makes at most one undo step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SliceCommand {
    Create(Slice),
    Replace {
        index: usize,
        slice: Slice,
    },
    Move {
        frame: u32,
        indices: Vec<usize>,
        offset: (i32, i32),
    },
    Duplicate(usize),
    Remove(usize),
}

impl Document {
    pub fn edit_slice(&mut self, command: SliceCommand) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().edit_slice(command)
    }
}

impl crate::Session {
    pub(crate) fn edit_slice(&mut self, command: SliceCommand) -> Result<Option<Edit>> {
        let label = match command {
            SliceCommand::Create(_) => "New Slice",
            SliceCommand::Replace { .. } => "Slice Properties",
            SliceCommand::Move { .. } => "Move Slices",
            SliceCommand::Duplicate(_) => "Duplicate Slice",
            SliceCommand::Remove(_) => "Delete Slice",
        };
        self.with_label(label, |session| {
            session.apply(|sprite| apply(sprite, command))
        })
    }
}

fn apply(sprite: &mut Sprite, command: SliceCommand) -> Result<Option<Region>> {
    match command {
        SliceCommand::Create(mut slice) => {
            validate_slice(sprite, &slice, None)?;
            make_name_unique(sprite, &mut slice);
            sprite.add_slice(slice);
        }
        SliceCommand::Replace { index, slice } => {
            let current = at(sprite, index)?;
            if *current == slice {
                return Ok(None);
            }
            validate_slice(sprite, &slice, Some(current))?;
            sprite.edit_slice(index, |target| *target = slice)?;
        }
        SliceCommand::Move {
            frame,
            indices,
            offset,
        } => {
            if offset == (0, 0) || indices.is_empty() {
                return Ok(None);
            }
            if frame as usize >= sprite.frames().len() {
                return Err(Error::Invalid("Slice key is outside the animation"));
            }
            let mut updates = Vec::with_capacity(indices.len());
            for index in indices {
                let Some(active) = at(sprite, index)?.active_key_at(frame) else {
                    continue;
                };
                let bounds = active.bounds();
                let x = bounds
                    .x()
                    .checked_add(offset.0)
                    .ok_or(Error::Invalid("Slice position is out of range"))?;
                let y = bounds
                    .y()
                    .checked_add(offset.1)
                    .ok_or(Error::Invalid("Slice position is out of range"))?;
                let mut key = SliceKey::new(
                    frame,
                    SliceBounds::new(x, y, bounds.width(), bounds.height()),
                );
                key.set_center(active.center());
                key.set_pivot(active.pivot());
                updates.push((index, key));
            }
            if updates.is_empty() {
                return Ok(None);
            }
            for (index, key) in updates {
                sprite.edit_slice(index, |slice| slice.set_key(key))?;
            }
        }
        SliceCommand::Duplicate(index) => {
            let mut slice = at(sprite, index)?.clone();
            make_name_unique(sprite, &mut slice);
            sprite.add_slice(slice);
        }
        SliceCommand::Remove(index) => {
            sprite.remove_slice(index)?;
        }
    }
    Ok(Some(Region::Metadata))
}

fn at(sprite: &Sprite, index: usize) -> Result<&Slice> {
    sprite
        .slices()
        .get(index)
        .ok_or(Error::Invalid("Slice no longer exists"))
}

fn make_name_unique(sprite: &Sprite, slice: &mut Slice) {
    let names: HashSet<_> = sprite.slices().iter().map(Slice::name).collect();
    if !names.contains(slice.name()) {
        return;
    }
    let base = slice.name();
    for suffix in 2.. {
        let candidate = format!("{base} {suffix}");
        if !names.contains(candidate.as_str()) {
            slice.set_name(candidate);
            break;
        }
    }
}

fn validate_slice(sprite: &Sprite, slice: &Slice, original: Option<&Slice>) -> Result<()> {
    if slice.name().trim().is_empty() && original.is_none_or(|old| old.name() != slice.name()) {
        return Err(Error::Invalid("Enter a name for the slice"));
    }
    for key in slice.keys() {
        if original.and_then(|old| old.key_at(key.frame())) == Some(key) {
            continue;
        }
        if key.frame() as usize >= sprite.frames().len() {
            return Err(Error::Invalid("Slice key is outside the animation"));
        }
        validate_geometry(*key)?;
    }
    Ok(())
}

/// Checks new bounds and the slice-relative nine-patch center.
pub fn validate_geometry(key: SliceKey) -> Result<()> {
    let bounds = key.bounds();
    if bounds.is_empty() {
        return Err(Error::Invalid("Slice width and height must be positive"));
    }
    if let Some(center) = key.center()
        && (center.x() < 0
            || center.y() < 0
            || center.width() == 0
            || center.height() == 0
            || i64::from(center.x()) + i64::from(center.width()) > i64::from(bounds.width())
            || i64::from(center.y()) + i64::from(center.height()) > i64::from(bounds.height()))
    {
        return Err(Error::Invalid(
            "Nine-patch center must fit within the slice",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_codecs::Project;
    use pixelee_core::{Depth, SliceBounds, SliceCenter, SliceKey, SlicePivot, Sprite, UserData};

    #[test]
    fn duplicate_preserves_keys_and_delete_undo_restores_the_slice() {
        let mut sprite = Sprite::blank(12, 12, Depth::Rgba).unwrap();
        sprite.append_frame(80).unwrap();
        let mut slice = Slice::with_keys(
            "Button",
            vec![
                SliceKey::new(0, SliceBounds::new(0, 0, 8, 8))
                    .with_center(SliceCenter::new(1, 1, 6, 6)),
                SliceKey::new(1, SliceBounds::new(1, 2, 8, 8)).with_pivot(SlicePivot::new(2, 3)),
            ],
        );
        slice.set_user_data(UserData::with_text("UI"));
        sprite.add_slice(slice.clone());
        let mut doc = Document::new(Project::new(sprite));
        assert!(
            doc.edit_slice(SliceCommand::Duplicate(0))
                .unwrap()
                .is_some()
        );
        let copy = &doc.sprite().slices()[1];
        assert_eq!(copy.name(), "Button 2");
        assert_eq!(copy.keys(), slice.keys());
        assert_eq!(copy.user_data(), slice.user_data());

        assert!(doc.edit_slice(SliceCommand::Remove(0)).unwrap().is_some());
        assert_eq!(doc.sprite().slices().len(), 1);
        doc.undo().unwrap();
        assert_eq!(doc.sprite().slices()[0], slice);
        doc.undo().unwrap();
        assert_eq!(doc.sprite().slices(), &[slice]);
    }

    #[test]
    fn invalid_center_changes_neither_document_nor_undo_history() {
        let sprite = Sprite::blank(8, 8, Depth::Rgba).unwrap();
        let mut doc = Document::new(Project::new(sprite));
        let key = SliceKey::new(0, SliceBounds::new(0, 0, 8, 8))
            .with_center(SliceCenter::new(6, 0, 3, 1));
        assert!(
            doc.edit_slice(SliceCommand::Create(Slice::with_keys(
                "Bad center",
                vec![key]
            )))
            .is_err()
        );
        assert!(doc.sprite().slices().is_empty());
        assert!(doc.undo().is_none());
        assert!(!doc.session().dirty());
    }
}
