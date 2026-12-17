// SPDX-License-Identifier: GPL-2.0-only

//! Column links: the lower face of a linked column reads its upper face, mirrored.

use pixelee_core::Rgba;

use crate::surface::{DRAWN_ALPHA, DepthTexel, Face, FaceSize, FaceSizes, SurfaceSamples};

/// Column links, one per opposite pair: Top/Down, Front/Back, Right/Left.
pub type ColumnLinks = [bool; 3];

/// The column of a face: 0 for Top/Down, 1 for Front/Back, 2 for Right/Left.
pub fn column_of(face: Face) -> usize {
    face.index() / 2
}

/// Whether the face is the upper one of its column (Top, Front or Right).
pub fn is_upper(face: Face) -> bool {
    face.index().is_multiple_of(2)
}

/// Samples seen through the column links. The lower face of a linked column (Down, Back or
/// Left) is its upper face mirrored, with the upper face's size: Top and Down flip v, the
/// others flip u. Both faces of a linked column show their own pixels, never the fallback.
#[derive(Clone, Copy, Debug)]
pub struct LinkedSamples<'a> {
    samples: &'a SurfaceSamples,
    links: ColumnLinks,
}

impl<'a> LinkedSamples<'a> {
    pub fn new(samples: &'a SurfaceSamples, links: ColumnLinks) -> Self {
        Self { samples, links }
    }

    pub fn samples(&self) -> &'a SurfaceSamples {
        self.samples
    }

    pub fn links(&self) -> ColumnLinks {
        self.links
    }

    /// Whether the face's column is linked.
    pub fn is_linked(&self, face: Face) -> bool {
        self.links[column_of(face)]
    }

    /// The face that holds `face`'s pixels and the texel there, clamped into the face.
    fn locate(&self, face: Face, u: i64, v: i64) -> (Face, usize) {
        let source = if self.is_linked(face) && !is_upper(face) {
            face.opposite()
        } else {
            face
        };
        let f = self.samples.face(source);
        let (w, h) = (i64::from(f.w), i64::from(f.h));
        let (mut u, mut v) = (u.clamp(0, w - 1), v.clamp(0, h - 1));
        if source != face {
            if column_of(face) == 0 {
                v = h - 1 - v;
            } else {
                u = w - 1 - u;
            }
        }
        (source, (v * w + u) as usize)
    }

    pub fn size(&self, face: Face) -> FaceSize {
        let (source, _) = self.locate(face, 0, 0);
        let f = self.samples.face(source);
        FaceSize { w: f.w, h: f.h }
    }

    pub fn sizes(&self) -> FaceSizes {
        let mut sizes = FaceSizes::uniform(1, 1);
        for face in Face::ALL {
            let size = self.size(face);
            sizes.set(face, size.w, size.h);
        }
        sizes
    }

    /// Whether any colour of the face, as seen, has alpha above 16.
    pub fn is_drawn(&self, face: Face) -> bool {
        let (source, _) = self.locate(face, 0, 0);
        self.samples.is_drawn(source)
    }

    /// The colour at (`u`, `v`): [`SurfaceSamples::color`] for an unlinked column.
    pub fn color(&self, face: Face, u: i64, v: i64) -> Rgba {
        if !self.is_linked(face) {
            return self.samples.color(face, u, v);
        }
        let (source, i) = self.locate(face, u, v);
        self.samples.face(source).color[i]
    }

    /// Whether the texel is solid: [`SurfaceSamples::is_solid`] for an unlinked column, else
    /// its colour alpha above 16 (which with a Base layer is its Base alpha above 16).
    pub fn is_solid(&self, face: Face, u: i64, v: i64) -> bool {
        if !self.is_linked(face) {
            return self.samples.is_solid(face, u, v);
        }
        let (source, i) = self.locate(face, u, v);
        self.samples.face(source).color[i][3] > DRAWN_ALPHA
    }

    pub fn depth(&self, face: Face, u: i64, v: i64) -> DepthTexel {
        let (source, i) = self.locate(face, u, v);
        self.samples.face(source).depth[i]
    }
}
