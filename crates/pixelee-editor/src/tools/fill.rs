// SPDX-License-Identifier: GPL-2.0-only

use super::brush::{Area, paint, symmetric};
use super::ink::{InkOptions, ink_options};
use super::tilemap;
use crate::{Command, InkSource, Position, Tool, ToolContext, ToolGroup, ToolInk, ToolSettings};
use pixelee_core::floodfill::{flood_fill, pixels_match};
use pixelee_core::{Depth, Image, LayerId, Mask, Sprite};

/// Which pixels the paint bucket compares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FillReference {
    /// The current cel, with transparent pixels outside it.
    #[default]
    ActiveLayer,
    /// The composited frame.
    AllLayers,
}

/// Fills the area around the pressed pixel with the current color.
pub struct PaintBucket {
    ink: InkOptions,
    tolerance: u8,
    contiguous: bool,
    reference: FillReference,
}

impl Default for PaintBucket {
    /// LibreSprite's defaults: tolerance 0, contiguous, active layer.
    fn default() -> Self {
        Self {
            ink: InkOptions::default(),
            tolerance: 0,
            contiguous: true,
            reference: FillReference::ActiveLayer,
        }
    }
}

impl PaintBucket {
    ink_options!();

    pub fn tolerance(&self) -> u8 {
        self.tolerance
    }

    pub fn set_tolerance(&mut self, tolerance: u8) {
        self.tolerance = tolerance;
    }

    pub fn contiguous(&self) -> bool {
        self.contiguous
    }

    pub fn set_contiguous(&mut self, contiguous: bool) {
        self.contiguous = contiguous;
    }

    pub fn reference(&self) -> FillReference {
        self.reference
    }

    pub fn set_reference(&mut self, reference: FillReference) {
        self.reference = reference;
    }
}

/// Native pixels of the fill reference in canvas coordinates.
enum Source<'a> {
    Layer {
        image: Option<(&'a Image, i32, i32)>,
        transparent: Vec<u8>,
    },
    Tilemap {
        sprite: &'a Sprite,
        frame: u16,
        layer: LayerId,
        transparent: Vec<u8>,
    },
    Frame(Image),
    Rendered(&'a Image),
}

fn from(image: &Image, x: i32, y: i32) -> Option<&[u8]> {
    image.pixel(u16::try_from(x).ok()?, u16::try_from(y).ok()?)
}

impl Source<'_> {
    fn depth(&self, sprite: &Sprite) -> Depth {
        match self {
            Source::Layer { .. } | Source::Tilemap { .. } => sprite.depth,
            Source::Frame(_) | Source::Rendered(_) => Depth::Rgba,
        }
    }

    fn pixel(&self, x: i32, y: i32) -> &[u8] {
        match self {
            Source::Layer { image, transparent } => image
                .and_then(|(image, left, top)| from(image, x - left, y - top))
                .unwrap_or(transparent),
            Source::Tilemap {
                sprite,
                frame,
                layer,
                transparent,
            } => sprite
                .tilemap_pixel(*frame, *layer, x, y)
                .unwrap_or(transparent),
            Source::Frame(image) => from(image, x, y).unwrap_or(&[0; 4]),
            Source::Rendered(image) => from(image, x, y).unwrap_or(&[0; 4]),
        }
    }
}

fn source<'a>(context: &ToolContext<'a>, reference: FillReference) -> Option<Source<'a>> {
    let sprite = context.sprite;
    match reference {
        FillReference::AllLayers => {
            let has_visible_reference = sprite
                .layers()
                .iter()
                .any(|layer| layer.is_reference() && sprite.layer_effectively_visible(layer.id()));
            Some(match context.rendered.filter(|_| !has_visible_reference) {
                Some(image) => Source::Rendered(image),
                None => Source::Frame(sprite.render(context.frame, None, false).ok()?),
            })
        }
        FillReference::ActiveLayer => {
            let layer = context.layer?;
            let transparent = match sprite.depth {
                Depth::Rgba => vec![0; 4],
                Depth::Grayscale => vec![0; 2],
                Depth::Indexed => vec![sprite.transparent],
            };
            if sprite
                .layer(layer)
                .is_some_and(pixelee_core::Layer::is_tilemap)
            {
                return Some(Source::Tilemap {
                    sprite,
                    frame: context.frame,
                    layer,
                    transparent,
                });
            }
            let image = sprite.image(context.frame, layer).and_then(|image| {
                let cel = sprite.cel(context.frame, layer)?;
                Some((image, i32::from(cel.x), i32::from(cel.y)))
            });
            Some(Source::Layer { image, transparent })
        }
    }
}

/// Calls `hline` for the runs of pixels that match the pressed one, like
/// LibreSprite's flood fill point shape. Pixels outside `mask` do not match.
pub(crate) fn flood(
    context: &ToolContext,
    at: Position,
    (tolerance, contiguous, reference): (u8, bool, FillReference),
    mask: Option<&Mask>,
    hline: impl FnMut(i32, i32, i32),
) {
    let sprite = context.sprite;
    let Some(source) = source(context, reference) else {
        return;
    };
    let depth = source.depth(sprite);
    let start = at;
    if !(0..i32::from(sprite.width)).contains(&start.0)
        || !(0..i32::from(sprite.height)).contains(&start.1)
    {
        return;
    }
    let seed = source.pixel(start.0, start.1).to_vec();
    flood_fill(
        sprite.width,
        sprite.height,
        start,
        contiguous,
        |x, y| {
            mask.is_none_or(|mask| mask.contains(x, y))
                && pixels_match(depth, source.pixel(x, y), &seed, tolerance)
        },
        hline,
    );
}

impl Tool for PaintBucket {
    fn group(&self) -> ToolGroup {
        ToolGroup::Paint
    }

    fn settings(&mut self) -> ToolSettings<'_> {
        ToolSettings {
            ink: Some(ToolInk::Paint(&mut self.ink)),
            tolerance: Some(&mut self.tolerance),
            ..ToolSettings::default()
        }
    }

    fn id(&self) -> &'static str {
        "paint_bucket"
    }

    fn label(&self) -> &'static str {
        "Paint Bucket"
    }

    fn key(&self) -> char {
        'g'
    }

    fn edits(&self) -> bool {
        true
    }

    fn press(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        let mask = context.sprite.selection().active();
        if tilemap::is_draw_tiles(context) {
            if self.reference != FillReference::ActiveLayer {
                return Vec::new();
            }
            let mut points = Vec::new();
            for seed in symmetric(context, at, (1, 1)) {
                points.extend(tilemap::flood_tiles(context, seed, self.contiguous, mask));
            }
            return tilemap::paint_tiles(points, tilemap::tile_entry(context, false));
        }
        let Some(mut area) = Area::new(
            context.sprite,
            0,
            0,
            i32::from(context.sprite.width) - 1,
            i32::from(context.sprite.height) - 1,
        ) else {
            return Vec::new();
        };
        // Like LibreSprite, the fill does not cross the selection edge.
        let settings = (self.tolerance, self.contiguous, self.reference);
        // Each symmetry copy of the pressed point fills from the same pixels.
        for seed in symmetric(context, at, (1, 1)) {
            flood(context, seed, settings, mask, |x1, y, x2| {
                area.hline(x1, y, x2)
            });
        }
        paint(area.points(), self.ink.paint(context), InkSource::Start)
    }

    fn drag(&mut self, _context: &ToolContext, _at: Position) -> Vec<Command> {
        Vec::new()
    }
}
