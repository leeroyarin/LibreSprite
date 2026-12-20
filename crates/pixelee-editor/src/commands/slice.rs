// SPDX-License-Identifier: GPL-2.0-only

use std::collections::HashSet;

use pixelee_codecs::{Error, Result};
use pixelee_core::{Slice, SliceBounds, SliceCenter, SliceKey, SlicePivot, Sprite};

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
    Resize {
        frame: u32,
        indices: Vec<usize>,
        before: SliceBounds,
        after: SliceBounds,
    },
    Duplicate(usize),
    Paste(Vec<Slice>),
    Remove(usize),
    RemoveMany(Vec<usize>),
}

impl Document {
    pub fn edit_slice(&mut self, command: SliceCommand) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().edit_slice(command)
    }

    pub fn slice_at(&self, (x, y): (u16, u16)) -> Option<usize> {
        hit_slice(self.sprite(), self.frame(), (i32::from(x), i32::from(y)))
    }

    pub fn copy_selected_slices(&self) -> Vec<Slice> {
        self.selected_slices()
            .iter()
            .filter_map(|&index| self.sprite().slices().get(index).cloned())
            .collect()
    }

    pub fn paste_slices(&mut self, slices: Vec<Slice>) -> Result<Option<Edit>> {
        let first = self.sprite().slices().len();
        let count = slices.len();
        let edit = self.edit_slice(SliceCommand::Paste(slices))?;
        if edit.is_some() {
            self.set_selected_slices((first..first + count).collect());
        }
        Ok(edit)
    }

    pub fn delete_selected_slices(&mut self) -> Result<Option<Edit>> {
        self.edit_slice(SliceCommand::RemoveMany(self.selected_slices().to_vec()))
    }
}

impl crate::Session {
    pub(crate) fn edit_slice(&mut self, command: SliceCommand) -> Result<Option<Edit>> {
        let label = match command {
            SliceCommand::Create(_) => "New Slice",
            SliceCommand::Replace { .. } => "Slice Properties",
            SliceCommand::Move { .. } => "Move Slices",
            SliceCommand::Resize { .. } => "Resize Slices",
            SliceCommand::Duplicate(_) => "Duplicate Slice",
            SliceCommand::Paste(_) => "Paste Slices",
            SliceCommand::Remove(_) => "Delete Slice",
            SliceCommand::RemoveMany(_) => "Delete Slices",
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
        SliceCommand::Resize {
            frame,
            indices,
            before,
            after,
        } => {
            if before == after || indices.is_empty() {
                return Ok(None);
            }
            if frame as usize >= sprite.frames().len() || before.is_empty() || after.is_empty() {
                return Err(Error::Invalid("Invalid slice resize bounds"));
            }
            let mut updates = Vec::new();
            for index in indices {
                if let Some(key) = at(sprite, index)?
                    .active_key_at(frame)
                    .filter(|key| !key.bounds().is_empty())
                {
                    updates.push((index, resize_key(*key, frame, before, after)?));
                }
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
        SliceCommand::Paste(slices) => {
            if slices.is_empty() {
                return Ok(None);
            }
            if slices
                .iter()
                .flat_map(Slice::keys)
                .any(|key| key.frame() as usize >= sprite.frames().len())
            {
                return Err(Error::Invalid(
                    "The destination has fewer frames than the copied slice keys",
                ));
            }
            for mut slice in slices {
                make_name_unique(sprite, &mut slice);
                sprite.add_slice(slice);
            }
        }
        SliceCommand::Remove(index) => {
            sprite.remove_slice(index)?;
        }
        SliceCommand::RemoveMany(mut indices) => {
            if indices.is_empty() {
                return Ok(None);
            }
            indices.sort_unstable();
            indices.dedup();
            at(sprite, *indices.last().expect("nonempty indices"))?;
            for index in indices.into_iter().rev() {
                sprite.remove_slice(index)?;
            }
        }
    }
    Ok(Some(Region::Metadata))
}

fn resize_key(
    key: SliceKey,
    frame: u32,
    before: SliceBounds,
    after: SliceBounds,
) -> Result<SliceKey> {
    let old = key.bounds();
    let bounds = scale_bounds(old, before, after)?;
    let source = SliceBounds::new(0, 0, old.width(), old.height());
    let target = SliceBounds::new(0, 0, bounds.width(), bounds.height());
    let mut result = SliceKey::new(frame, bounds);
    if let Some(center) = key
        .center()
        .filter(|center| *center != SliceCenter::default())
    {
        let center = scale_bounds(
            SliceBounds::new(center.x(), center.y(), center.width(), center.height()),
            source,
            target,
        )?;
        result.set_center(Some(SliceCenter::new(
            center.x(),
            center.y(),
            center.width(),
            center.height(),
        )));
    }
    if let Some(pivot) = key.pivot() {
        let x = resize_coord(i64::from(pivot.x()), source.width(), target.width());
        let y = resize_coord(i64::from(pivot.y()), source.height(), target.height());
        result.set_pivot(Some(SlicePivot::new(coordinate(x)?, coordinate(y)?)));
    }
    validate_geometry(result)?;
    Ok(result)
}

fn coordinate(value: i128) -> Result<i32> {
    i32::try_from(value).map_err(|_| Error::Invalid("Slice position is out of range"))
}

fn resize_coord(value: i64, from: u32, to: u32) -> i128 {
    i128::from(value) * i128::from(to) / i128::from(from)
}

fn scale_bounds(bounds: SliceBounds, from: SliceBounds, to: SliceBounds) -> Result<SliceBounds> {
    let axis = |pos: i32, size: u32, origin: i32, length: u32, dest: i32, new_length: u32| {
        let start = i64::from(pos) - i64::from(origin);
        let scaled_start = resize_coord(start, length, new_length);
        let scaled_end = resize_coord(start + i64::from(size), length, new_length);
        let position = coordinate(i128::from(dest) + scaled_start)?;
        let extent = u32::try_from((scaled_end - scaled_start).max(1))
            .map_err(|_| Error::Invalid("Slice dimension is out of range"))?;
        Ok::<_, Error>((position, extent))
    };
    let (x, w) = axis(
        bounds.x(),
        bounds.width(),
        from.x(),
        from.width(),
        to.x(),
        to.width(),
    )?;
    let (y, h) = axis(
        bounds.y(),
        bounds.height(),
        from.y(),
        from.height(),
        to.y(),
        to.height(),
    )?;
    Ok(SliceBounds::new(x, y, w, h))
}

pub(crate) fn group_bounds(sprite: &Sprite, frame: u16, indices: &[usize]) -> Option<SliceBounds> {
    let mut bounds = indices.iter().filter_map(|&index| {
        Some(
            sprite
                .slices()
                .get(index)?
                .active_key_at(u32::from(frame))?
                .bounds(),
        )
        .filter(|bounds| !bounds.is_empty())
    });
    let first = bounds.next()?;
    let edges = |bounds: SliceBounds| {
        let x = i64::from(bounds.x());
        let y = i64::from(bounds.y());
        (
            x,
            y,
            x + i64::from(bounds.width()),
            y + i64::from(bounds.height()),
        )
    };
    let (mut left, mut top, mut right, mut bottom) = edges(first);
    for bounds in bounds {
        let (x, y, x2, y2) = edges(bounds);
        left = left.min(x);
        top = top.min(y);
        right = right.max(x2);
        bottom = bottom.max(y2);
    }
    Some(SliceBounds::new(
        left as i32,
        top as i32,
        u32::try_from(right - left).ok()?,
        u32::try_from(bottom - top).ok()?,
    ))
}

/// Handle positions paired with the axes they resize, in canvas pixels.
pub fn resize_handles(bounds: SliceBounds) -> impl Iterator<Item = ((i8, i8), (i32, i32))> {
    let axis = |start: i32, size: u32| {
        let first = i64::from(start);
        let last = first + i64::from(size.saturating_sub(1));
        if size < 3 {
            [first - 1, first, last + 1]
        } else {
            [first, (first + last) / 2, last]
        }
    };
    let xs = axis(bounds.x(), bounds.width());
    let ys = axis(bounds.y(), bounds.height());
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ]
    .into_iter()
    .filter_map(move |(dx, dy)| {
        let x = i32::try_from(xs[(dx + 1) as usize]).ok()?;
        let y = i32::try_from(ys[(dy + 1) as usize]).ok()?;
        Some(((dx, dy), (x, y)))
    })
}

pub(crate) fn hit_slice(sprite: &Sprite, frame: u16, (x, y): (i32, i32)) -> Option<usize> {
    sprite.slices().iter().rposition(|slice| {
        slice.active_key_at(u32::from(frame)).is_some_and(|key| {
            let bounds = key.bounds();
            let dx = i64::from(x) - i64::from(bounds.x());
            let dy = i64::from(y) - i64::from(bounds.y());
            (0..i64::from(bounds.width())).contains(&dx)
                && (0..i64::from(bounds.height())).contains(&dy)
        })
    })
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
    fn clipboard_groups_preserve_keys_and_undo_as_a_unit() {
        let mut sprite = Sprite::blank(12, 12, Depth::Rgba).unwrap();
        sprite.append_frame(80).unwrap();
        let slices = vec![
            Slice::with_keys("A", vec![SliceKey::new(0, SliceBounds::new(1, 1, 3, 3))]),
            Slice::with_keys("B", vec![SliceKey::new(1, SliceBounds::new(4, 4, 3, 3))]),
        ];
        let mut wrong = Document::new(Project::new(Sprite::blank(12, 12, Depth::Rgba).unwrap()));
        assert!(wrong.paste_slices(slices.clone()).is_err());
        assert!(wrong.sprite().slices().is_empty());
        assert!(wrong.undo().is_none());

        let mut doc = Document::new(Project::new(sprite));
        doc.paste_slices(slices.clone()).unwrap().unwrap();
        assert_eq!(doc.copy_selected_slices(), slices);
        doc.paste_slices(slices.clone()).unwrap().unwrap();
        assert_eq!(doc.selected_slices(), &[2, 3]);
        let copies = doc.copy_selected_slices();
        assert_eq!(copies[0].name(), "A 2");
        assert_eq!(copies[1].keys(), slices[1].keys());
        doc.delete_selected_slices().unwrap().unwrap();
        assert_eq!(doc.sprite().slices(), slices);
        doc.undo().unwrap();
        assert_eq!(&doc.sprite().slices()[2..], &copies);
        doc.undo().unwrap();
        assert_eq!(doc.sprite().slices(), slices);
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
