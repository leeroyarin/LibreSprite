// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{Rect, Slice, Sprite};

use super::Face;

/// Largest face side kept in face data.
pub const FACE_SIZE_MAX: u32 = 1024;
/// Largest model side, for the model size fields and linked face sizes.
pub const MODEL_SIZE_MAX: u32 = 256;

/// Face size in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FaceSize {
    pub w: u32,
    pub h: u32,
}

/// Model box size: width (X), height (Y) and depth (Z).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModelSize {
    pub x: u32,
    pub y: u32,
    pub z: u32,
}

/// The six face sizes, each kept within 1..=[`FACE_SIZE_MAX`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FaceSizes([FaceSize; 6]);

fn face_size(w: u32, h: u32) -> FaceSize {
    FaceSize {
        w: w.clamp(1, FACE_SIZE_MAX),
        h: h.clamp(1, FACE_SIZE_MAX),
    }
}

impl FaceSizes {
    /// Every face at `w` × `h`.
    pub fn uniform(w: u32, h: u32) -> Self {
        Self([face_size(w, h); 6])
    }

    /// Sizes from the frame-zero key of each face's slice. A face without a slice, or with an empty
    /// frame-zero key, takes a sixth of the canvas: width ÷ 3 by height ÷ 2. The first slice whose
    /// name matches a face wins.
    pub fn from_slices(slices: &[Slice], width: u32, height: u32) -> Self {
        let mut sizes = Self::uniform(width / 3, height / 2);
        for face in Face::ALL {
            let key = slices
                .iter()
                .find(|slice| Face::from_name(slice.name()) == Some(face))
                .and_then(|slice| slice.key_at(0))
                .map(|key| key.bounds())
                .filter(|bounds| !bounds.is_empty());
            if let Some(bounds) = key {
                sizes.set(face, bounds.width(), bounds.height());
            }
        }
        sizes
    }

    /// [`FaceSizes::from_slices`] over the sprite's slices and canvas.
    pub fn from_sprite(sprite: &Sprite) -> Self {
        Self::from_slices(
            sprite.slices(),
            u32::from(sprite.width),
            u32::from(sprite.height),
        )
    }

    pub fn get(&self, face: Face) -> FaceSize {
        self.0[face.index()]
    }

    /// Sets one face, clamping each side to 1..=[`FACE_SIZE_MAX`].
    pub fn set(&mut self, face: Face, w: u32, h: u32) {
        self.0[face.index()] = face_size(w, h);
    }

    /// W and H from Front, D from Right.
    pub fn model_size(&self) -> ModelSize {
        let front = self.get(Face::Front);
        ModelSize {
            x: front.w,
            y: front.h,
            z: self.get(Face::Right).w,
        }
    }

    /// Sizes every face from a model size, each side clamped to 1..=[`MODEL_SIZE_MAX`].
    pub fn set_model_size(&mut self, size: ModelSize) {
        let clamp = |v: u32| v.clamp(1, MODEL_SIZE_MAX);
        self.apply(clamp(size.x), clamp(size.y), clamp(size.z));
    }

    /// Resizes `face` to `w` × `h` (each clamped to 1..=[`MODEL_SIZE_MAX`]) and the other five to
    /// match: Top and Down are X × Z, Front and Back X × Y, Right and Left Z × Y. Model sides the
    /// face does not show keep their current size.
    pub fn link(&mut self, face: Face, w: u32, h: u32) {
        let w = w.clamp(1, MODEL_SIZE_MAX);
        let h = h.clamp(1, MODEL_SIZE_MAX);
        let ModelSize {
            mut x,
            mut y,
            mut z,
        } = self.model_size();
        match face {
            Face::Top | Face::Down => (x, z) = (w, h),
            Face::Front | Face::Back => (x, y) = (w, h),
            Face::Right | Face::Left => (z, y) = (w, h),
        }
        self.apply(x, y, z);
    }

    fn apply(&mut self, x: u32, y: u32, z: u32) {
        for face in Face::ALL {
            let (w, h) = match face {
                Face::Top | Face::Down => (x, z),
                Face::Front | Face::Back => (x, y),
                Face::Right | Face::Left => (z, y),
            };
            self.set(face, w, h);
        }
    }

    pub fn layout(&self) -> Layout {
        let mut columns = [1; 3];
        let mut rows = [1; 2];
        for face in Face::ALL {
            let (column, row) = face.grid();
            let size = self.get(face);
            columns[column] = columns[column].max(size.w);
            rows[row] = rows[row].max(size.h);
        }
        Layout {
            columns,
            rows,
            sizes: *self,
        }
    }
}

/// The exact 3×2 sheet: each column is as wide as its widest face and each row as tall as its
/// tallest face, with no gaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Layout {
    columns: [u32; 3],
    rows: [u32; 2],
    sizes: FaceSizes,
}

impl Layout {
    pub fn columns(&self) -> [u32; 3] {
        self.columns
    }

    pub fn rows(&self) -> [u32; 2] {
        self.rows
    }

    /// The face's own size at the top-left of its cell.
    pub fn face_rect(&self, face: Face) -> Rect {
        let (column, row) = face.grid();
        let x: u32 = self.columns[..column].iter().sum();
        let y: u32 = self.rows[..row].iter().sum();
        let size = self.sizes.get(face);
        // Sides are at most FACE_SIZE_MAX, so every sum fits.
        Rect {
            x: x as i32,
            y: y as i32,
            w: size.w as u16,
            h: size.h as u16,
        }
    }

    /// Sum of the columns by sum of the rows.
    pub fn sheet_size(&self) -> FaceSize {
        FaceSize {
            w: self.columns.iter().sum(),
            h: self.rows.iter().sum(),
        }
    }
}
