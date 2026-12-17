// SPDX-License-Identifier: GPL-2.0-only

//! What the preview camera shows: angles, pivot, style, cutouts, outline, shades and grids.

use crate::carve::{PIVOT_CENTER, Pivot};

use super::grid::PanelGrid;

/// How the Diffuse map is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RenderStyle {
    /// The texture lit by the preview light.
    #[default]
    TexturedLit,
    /// The texture as painted.
    TexturedFlat,
    /// Each face in its own colour, lit.
    ColoredFaces,
    /// The Normal map.
    NormalShaded,
    /// The Depth map.
    DepthShaded,
    /// Voxel edges in blue over the darkened, lit texture.
    WireframeTex,
}

impl RenderStyle {
    pub const ALL: [RenderStyle; 6] = [
        RenderStyle::TexturedLit,
        RenderStyle::TexturedFlat,
        RenderStyle::ColoredFaces,
        RenderStyle::NormalShaded,
        RenderStyle::DepthShaded,
        RenderStyle::WireframeTex,
    ];

    /// The style's number, 0 to 5.
    pub fn index(self) -> i32 {
        self as i32
    }

    /// The style with this number; any other number is Textured Lit.
    pub fn from_index(index: i32) -> Self {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or_default()
    }
}

/// The preview camera and drawing options.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct View {
    /// Turn around the vertical axis, in degrees: 0 looks at Back, 180 at Front.
    pub yaw: i32,
    /// Tilt in degrees. The view direction's y is −sin(pitch) with y down, so a positive pitch
    /// looks up from below at Down and a negative one down at Top.
    pub pitch: i32,
    /// The point the camera turns around, and the carving slab, as box percentages.
    pub pivot: Pivot,
    pub style: RenderStyle,
    /// Leave texels at alpha 16 or less empty (except in Colored Faces).
    pub cutouts: bool,
    /// Show cut texels in magenta in Diffuse instead of leaving them empty.
    pub show_cutouts: bool,
    /// A one-pixel outline around the silhouette, and Top edges tinted.
    pub outline: bool,
    /// Light bands: 0 is smooth, 2 to 8 quantise the light into that many perceptual levels.
    pub shades: u8,
    /// The panel grids, by face index, drawn on objects that take grids.
    pub grids: [PanelGrid; 6],
}

impl Default for View {
    /// The preview's starting view: yaw 45, pitch 30, centred, Textured Lit, cutouts on and
    /// hidden, outline on, smooth light, grids off.
    fn default() -> Self {
        Self {
            yaw: 45,
            pitch: 30,
            pivot: PIVOT_CENTER,
            style: RenderStyle::TexturedLit,
            cutouts: true,
            show_cutouts: false,
            outline: true,
            shades: 0,
            grids: [PanelGrid::default(); 6],
        }
    }
}
