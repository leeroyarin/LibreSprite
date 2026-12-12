// SPDX-License-Identifier: GPL-2.0-only

use crate::{Rgba, UserData};

/// Slice bounding rectangle in canvas coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SliceBounds {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

impl SliceBounds {
    pub const EMPTY: Self = Self {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
    };

    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn x(self) -> i32 {
        self.x
    }

    pub const fn y(self) -> i32 {
        self.y
    }

    pub const fn width(self) -> u32 {
        self.width
    }

    pub const fn height(self) -> u32 {
        self.height
    }

    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }
}

/// Optional 9-slice center rectangle relative to slice bounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SliceCenter {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

impl SliceCenter {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn x(self) -> i32 {
        self.x
    }

    pub const fn y(self) -> i32 {
        self.y
    }

    pub const fn width(self) -> u32 {
        self.width
    }

    pub const fn height(self) -> u32 {
        self.height
    }
}

/// Optional slice pivot relative to slice origin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlicePivot {
    x: i32,
    y: i32,
}

impl SlicePivot {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub const fn x(self) -> i32 {
        self.x
    }

    pub const fn y(self) -> i32 {
        self.y
    }
}

/// Frame-keyed slice geometry and metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SliceKey {
    frame: u32,
    bounds: SliceBounds,
    center: Option<SliceCenter>,
    pivot: Option<SlicePivot>,
}

impl SliceKey {
    pub const fn new(frame: u32, bounds: SliceBounds) -> Self {
        Self {
            frame,
            bounds,
            center: None,
            pivot: None,
        }
    }

    pub const fn with_center(mut self, center: SliceCenter) -> Self {
        self.center = Some(center);
        self
    }

    pub const fn with_pivot(mut self, pivot: SlicePivot) -> Self {
        self.pivot = Some(pivot);
        self
    }

    pub const fn frame(&self) -> u32 {
        self.frame
    }

    pub const fn bounds(&self) -> SliceBounds {
        self.bounds
    }

    pub fn set_bounds(&mut self, bounds: SliceBounds) {
        self.bounds = bounds;
    }

    pub const fn center(&self) -> Option<SliceCenter> {
        self.center
    }

    pub fn set_center(&mut self, center: Option<SliceCenter>) {
        self.center = center;
    }

    pub const fn pivot(&self) -> Option<SlicePivot> {
        self.pivot
    }

    pub fn set_pivot(&mut self, pivot: Option<SlicePivot>) {
        self.pivot = pivot;
    }

    /// ASE spec: a key with width 0 hides the slice from that frame onward.
    pub const fn is_hidden(&self) -> bool {
        self.bounds.width == 0
    }
}

/// Named sprite slice with frame keys and user data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slice {
    name: String,
    keys: Vec<SliceKey>,
    user_data: UserData,
}

impl Slice {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            keys: Vec::new(),
            user_data: UserData::default(),
        }
    }

    pub fn with_keys(name: impl Into<String>, keys: Vec<SliceKey>) -> Self {
        let mut slice = Self::new(name);
        for key in keys {
            slice.set_key(key);
        }
        slice
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }

    pub fn keys(&self) -> &[SliceKey] {
        &self.keys
    }

    pub fn set_key(&mut self, key: SliceKey) {
        match self.keys.binary_search_by_key(&key.frame, |k| k.frame) {
            Ok(index) => self.keys[index] = key,
            Err(index) => self.keys.insert(index, key),
        }
    }

    pub fn remove_key(&mut self, frame: u32) -> Option<SliceKey> {
        let index = self.keys.binary_search_by_key(&frame, |k| k.frame).ok()?;
        Some(self.keys.remove(index))
    }

    /// Latest key at or before `frame`.
    pub fn key_at(&self, frame: u32) -> Option<&SliceKey> {
        let index = self.keys.partition_point(|k| k.frame <= frame);
        index.checked_sub(1).map(|i| &self.keys[i])
    }

    /// Latest non-hidden key at or before `frame`.
    pub fn active_key_at(&self, frame: u32) -> Option<&SliceKey> {
        self.key_at(frame).filter(|key| !key.is_hidden())
    }

    pub fn color(&self) -> Option<Rgba> {
        self.user_data.color
    }

    pub fn set_color(&mut self, color: Option<Rgba>) {
        self.user_data.color = color;
    }

    pub fn user_data(&self) -> &UserData {
        &self.user_data
    }

    pub fn user_data_mut(&mut self) -> &mut UserData {
        &mut self.user_data
    }

    pub fn set_user_data(&mut self, user_data: UserData) {
        self.user_data = user_data;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_sort_and_hide_from_zero_width_frame() {
        let mut slice = Slice::with_keys(
            "hit",
            vec![
                SliceKey::new(4, SliceBounds::new(10, 20, 0, 8)),
                SliceKey::new(2, SliceBounds::new(1, 2, 16, 16)),
                SliceKey::new(7, SliceBounds::new(3, 4, 12, 10)),
            ],
        );

        assert_eq!(slice.key_at(0), None);
        assert_eq!(slice.active_key_at(1), None);
        assert_eq!(slice.key_at(2).map(|k| k.bounds().x()), Some(1));
        assert_eq!(slice.active_key_at(3).map(|k| k.bounds().x()), Some(1));
        assert!(slice.key_at(4).is_some_and(SliceKey::is_hidden));
        assert_eq!(slice.active_key_at(4), None);
        assert_eq!(slice.active_key_at(6), None);
        assert_eq!(slice.active_key_at(7).map(|k| k.bounds().width()), Some(12));

        slice.set_key(SliceKey::new(4, SliceBounds::new(5, 6, 8, 8)));
        assert_eq!(slice.active_key_at(5).map(|k| k.bounds().x()), Some(5));
        assert_eq!(slice.keys().len(), 3);
    }
}
