// SPDX-License-Identifier: GPL-2.0-only

mod overlay;

pub use overlay::{PreviewPass, PreviewScope, RenderPreviews};

use crate::{
    BlendMode, Cel, Depth, Error, Image, Layer, LayerId, PixelRatio, Rect, Result, Sprite,
    TileEntry, blend,
};

/// Scales `image` by `ratio` using nearest-neighbor expansion so non-square
/// pixels become square pixels at `(width * ratio.width(), height * ratio.height())`.
pub fn apply_pixel_ratio(image: &Image, ratio: PixelRatio) -> Result<Image> {
    if ratio == PixelRatio::SQUARE {
        return Ok(image.clone());
    }
    let width = image
        .width()
        .checked_mul(u16::from(ratio.width()))
        .filter(|&w| w <= crate::MAX_IMAGE_DIMENSION)
        .ok_or(Error::ImageTooLarge)?;
    let height = image
        .height()
        .checked_mul(u16::from(ratio.height()))
        .filter(|&h| h <= crate::MAX_IMAGE_DIMENSION)
        .ok_or(Error::ImageTooLarge)?;
    image.resize(width, height)
}

enum RenderItem<'a> {
    Leaf {
        index: usize,
        layer: &'a Layer,
        cel: &'a Cel,
    },
    Group {
        index: usize,
        layer: &'a Layer,
        children: Vec<RenderItem<'a>>,
    },
}

impl RenderItem<'_> {
    fn sort_key(&self) -> (i64, i16) {
        match *self {
            Self::Leaf { index, cel, .. } => (index as i64 + i64::from(cel.z), cel.z),
            Self::Group { index, .. } => (index as i64, 0),
        }
    }
}

impl Sprite {
    pub fn render(&self, frame: u16, layer: Option<LayerId>, show_all: bool) -> Result<Image> {
        self.render_with_reference(frame, layer, show_all, false)
    }

    pub fn render_with_reference(
        &self,
        frame: u16,
        layer: Option<LayerId>,
        show_all: bool,
        include_reference: bool,
    ) -> Result<Image> {
        self.render_region_with_reference(
            frame,
            layer,
            show_all,
            self.canvas_bounds(),
            include_reference,
        )
    }

    /// Renders `frame` for export, scaling by [`Self::pixel_ratio`] when
    /// `apply_pixel_ratio` is `true` and keeping raw sprite pixels otherwise.
    pub fn render_for_export(
        &self,
        frame: u16,
        layer: Option<LayerId>,
        show_all: bool,
        apply_pixel_ratio: bool,
    ) -> Result<Image> {
        let image = self.render(frame, layer, show_all)?;
        if apply_pixel_ratio {
            self::apply_pixel_ratio(&image, self.pixel_ratio())
        } else {
            Ok(image)
        }
    }

    /// Builds an export-ready sprite for `frame`, applying [`Self::pixel_ratio`]
    /// via nearest-neighbor scaling when `apply_pixel_ratio` is `true`.
    pub fn export_sprite_with_pixel_ratio(
        &self,
        frame: u16,
        apply_pixel_ratio: bool,
    ) -> Result<Sprite> {
        if !apply_pixel_ratio || self.pixel_ratio() == crate::PixelRatio::SQUARE {
            let mut single = self.render_sprite_frame(frame)?;
            if !apply_pixel_ratio {
                single.set_pixel_ratio(self.pixel_ratio());
            }
            return Ok(single);
        }
        let ratio = self.pixel_ratio();
        let single = self.render_sprite_frame(frame)?;
        let image = single
            .image(0, single.layers()[0].id())
            .expect("single layer");
        let scaled = self::apply_pixel_ratio(image, ratio)?;
        let mut out = Sprite::from_image(scaled)?;
        out.transparent = self.transparent;
        out.set_palette(0, self.palette(frame).to_vec());
        out.set_color_profile(self.color_profile().cloned());
        Ok(out)
    }

    fn render_sprite_frame(&self, frame: u16) -> Result<Sprite> {
        let can_keep_indexed = self.depth == Depth::Indexed
            && !self.frames.get(usize::from(frame)).is_some_and(|f| {
                self.layers.iter().any(|layer| {
                    if layer.is_reference() || !self.layer_effectively_visible(layer.id()) {
                        return false;
                    }
                    if layer.is_group() {
                        return self.effective_layer_opacity(layer) < 255
                            || self.effective_layer_blend(layer) != BlendMode::Normal;
                    }
                    let Some(cel) = f.cels.get(&layer.id()) else {
                        return false;
                    };
                    cel.opacity < 255
                        || self.effective_layer_blend(layer) != BlendMode::Normal
                        || self.effective_layer_opacity(layer) < 255
                })
            });
        let image = if can_keep_indexed {
            self.render_indexed(frame, None, false)?
        } else {
            let rgba = self.render(frame, None, false)?;
            if self.depth == Depth::Grayscale {
                let bytes = rgba
                    .to_bytes()
                    .chunks_exact(4)
                    .flat_map(|px| [px[0], px[3]])
                    .collect();
                Image::from_bytes(rgba.width(), rgba.height(), Depth::Grayscale, bytes)?
            } else {
                rgba
            }
        };
        let mut out = Sprite::from_image(image)?;
        out.transparent = self.transparent;
        out.set_palette(0, self.palette(frame).to_vec());
        out.set_color_profile(self.color_profile().cloned());
        Ok(out)
    }

    fn canvas_bounds(&self) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: self.width,
            h: self.height,
        }
    }

    /// Renders a rectangle inside the canvas using the same compositing as a full render.
    pub fn render_region(
        &self,
        frame: u16,
        layer: Option<LayerId>,
        show_all: bool,
        area: Rect,
    ) -> Result<Image> {
        self.render_region_with_reference(frame, layer, show_all, area, false)
    }

    pub fn render_region_with_reference(
        &self,
        frame: u16,
        layer: Option<LayerId>,
        show_all: bool,
        area: Rect,
        include_reference: bool,
    ) -> Result<Image> {
        self.composite_region(frame, layer, show_all, area, None, include_reference)
    }

    fn collect_render_items<'a>(
        &'a self,
        cels: &'a std::collections::BTreeMap<LayerId, Cel>,
        visible: &[bool],
        start: usize,
        end: usize,
    ) -> Vec<RenderItem<'a>> {
        let mut items = Vec::new();
        let mut idx = start;
        while idx < end {
            let layer = &self.layers[idx];
            if layer.is_group() {
                let sub_end = self.layer_subtree_end(idx).min(end);
                let children = self.collect_render_items(cels, visible, idx + 1, sub_end);
                if !children.is_empty() {
                    let isolate = visible[idx]
                        && (self.effective_layer_opacity(layer) < 255
                            || self.effective_layer_blend(layer) != BlendMode::Normal);
                    if isolate {
                        items.push(RenderItem::Group {
                            index: idx,
                            layer,
                            children,
                        });
                    } else {
                        items.extend(children);
                    }
                }
                idx = sub_end;
            } else {
                if visible[idx]
                    && let Some(cel) = cels.get(&layer.id())
                {
                    items.push(RenderItem::Leaf {
                        index: idx,
                        layer,
                        cel,
                    });
                }
                idx += 1;
            }
        }
        items
    }

    fn render_items(
        &self,
        frame: u16,
        area: Rect,
        previews: Option<(&RenderPreviews<'_>, PreviewPass)>,
        mut items: Vec<RenderItem<'_>>,
        output: &mut Image,
    ) -> Result<()> {
        items.sort_by_key(RenderItem::sort_key);
        let palette = self.palette(frame);
        for item in items {
            match item {
                RenderItem::Group {
                    layer, children, ..
                } => {
                    let mut group_buf = Image::blank(area.w, area.h, Depth::Rgba, 0)?;
                    self.render_items(frame, area, previews, children, &mut group_buf)?;
                    let opacity = self.effective_layer_opacity(layer);
                    let mode = self.effective_layer_blend(layer);
                    composite_layer_image(
                        output,
                        &group_buf,
                        0,
                        0,
                        palette,
                        self.transparent,
                        false,
                        opacity,
                        mode,
                    );
                }
                RenderItem::Leaf { layer, cel, .. } => {
                    let id = layer.id();
                    let opacity = blend::multiply(
                        cel.opacity.into(),
                        self.effective_layer_opacity(layer).into(),
                    ) as u8;
                    let mode = self.effective_layer_blend(layer);
                    if layer.is_tilemap() {
                        let tilemap = self
                            .tilemap(frame, id)
                            .ok_or(Error::Invalid("missing linked cel"))?;
                        let Some(tileset) = self.layer_tileset(layer) else {
                            continue;
                        };
                        let tw = i32::from(tileset.tile_width());
                        let th = i32::from(tileset.tile_height());
                        let ox = i32::from(cel.x);
                        let oy = i32::from(cel.y);
                        for ty in 0..tilemap.height() {
                            for tx in 0..tilemap.width() {
                                let Some(entry) = tilemap.get(tx, ty) else {
                                    continue;
                                };
                                if entry.is_empty() {
                                    continue;
                                };
                                let Some(tile_img) = usize::try_from(entry.id())
                                    .ok()
                                    .and_then(|idx| tileset.tile(idx))
                                    .and_then(|tile| tile.image())
                                else {
                                    continue;
                                };
                                let flipped;
                                let source = if entry.flip_x() || entry.flip_y() || entry.flip_d() {
                                    flipped = orient_tile(tile_img, entry, self.transparent)?;
                                    &flipped
                                } else {
                                    tile_img
                                };
                                let px = ox.saturating_add(i32::from(tx).saturating_mul(tw));
                                let py = oy.saturating_add(i32::from(ty).saturating_mul(th));
                                composite_layer_image(
                                    output,
                                    source,
                                    px.saturating_sub(area.x),
                                    py.saturating_sub(area.y),
                                    palette,
                                    self.transparent,
                                    layer.background(),
                                    opacity,
                                    mode,
                                );
                            }
                        }
                        continue;
                    }
                    let source = self
                        .image(frame, id)
                        .ok_or(Error::Invalid("missing linked cel"))?;
                    let (image, (x, y)) = previews
                        .and_then(|(previews, pass)| previews.cel(id, frame, source, pass))
                        .unwrap_or((source, (i32::from(cel.x), i32::from(cel.y))));
                    composite_layer_image(
                        output,
                        image,
                        x.saturating_sub(area.x),
                        y.saturating_sub(area.y),
                        palette,
                        self.transparent,
                        layer.background(),
                        opacity,
                        mode,
                    );
                }
            }
        }
        Ok(())
    }

    pub(crate) fn composite_region(
        &self,
        frame: u16,
        layer: Option<LayerId>,
        show_all: bool,
        area: Rect,
        previews: Option<(&RenderPreviews<'_>, PreviewPass)>,
        include_reference: bool,
    ) -> Result<Image> {
        if area.x < 0
            || area.y < 0
            || area.x > i32::from(self.width) - i32::from(area.w)
            || area.y > i32::from(self.height) - i32::from(area.h)
        {
            return Err(Error::Invalid("render region is outside the canvas"));
        }
        let mut output = Image::blank(area.w, area.h, Depth::Rgba, 0)?;
        let cels = &self
            .frames
            .get(usize::from(frame))
            .ok_or(Error::Invalid("missing frame"))?
            .cels;
        let visible = self.visible_layers_with_reference(layer, show_all, include_reference);
        let items = self.collect_render_items(cels, &visible, 0, self.layers.len());
        self.render_items(frame, area, previews, items, &mut output)?;
        Ok(output)
    }
}

#[allow(clippy::too_many_arguments)]
fn composite_layer_image(
    output: &mut Image,
    image: &Image,
    x: i32,
    y: i32,
    palette: &[crate::PaletteEntry],
    transparent: u8,
    background: bool,
    opacity: u8,
    mode: BlendMode,
) {
    output.composite(image, x, y, |dst, source| {
        let color = match image.depth() {
            Depth::Rgba => [source[0], source[1], source[2], source[3]],
            Depth::Grayscale => [source[0], source[0], source[0], source[1]],
            Depth::Indexed if source[0] == transparent && !background => {
                return dst;
            }
            Depth::Indexed => palette
                .get(usize::from(source[0]))
                .map_or([source[0], source[0], source[0], 255], |entry| entry.color),
        };
        blend::rgba(dst, color, opacity, mode)
    });
}

pub(crate) fn orient_tile(image: &Image, entry: TileEntry, transparent: u8) -> Result<Image> {
    let w = usize::from(image.width());
    let h = usize::from(image.height());
    let channels = image.depth().channels();
    let src = image.to_bytes();
    let fill = if image.depth() == Depth::Indexed {
        transparent
    } else {
        0
    };
    let mut dst = vec![fill; src.len()];
    for dy in 0..h {
        for dx in 0..w {
            let mut sx = if entry.flip_x() { w - 1 - dx } else { dx };
            let mut sy = if entry.flip_y() { h - 1 - dy } else { dy };
            if entry.flip_d() {
                std::mem::swap(&mut sx, &mut sy);
            }
            if sx < w && sy < h {
                let s = (sy * w + sx) * channels;
                let d = (dy * w + dx) * channels;
                dst[d..d + channels].copy_from_slice(&src[s..s + channels]);
            }
        }
    }
    Image::from_bytes(image.width(), image.height(), image.depth(), dst)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cel, CelData, PaletteEntry};

    #[test]
    fn regions_match_composited_crops_across_depths_and_frame_links() {
        let area = Rect {
            x: 29,
            y: 25,
            w: 38,
            h: 40,
        };
        for depth in [Depth::Rgba, Depth::Grayscale, Depth::Indexed] {
            let channels = depth.channels();
            let base = [88, 41, 33, 255];
            let over = [120, 180, 5, 190];
            let layer_image = |pixel: [u8; 4]| {
                Image::from_bytes(84, 74, depth, pixel[..channels].repeat(84 * 74)).unwrap()
            };
            let mut sprite = Sprite::from_image(layer_image(base)).unwrap();
            let top = sprite.add_image_layer().unwrap();
            sprite
                .edit_layer(top, |layer| layer.set_blend(BlendMode::Multiply))
                .unwrap();
            let mut cel = Cel::image(layer_image(over));
            cel.x = -6;
            cel.y = 8;
            cel.z = 2;
            cel.opacity = 191;
            sprite.frames[0].cels.insert(top, cel.clone());
            sprite.append_frame(100).unwrap();
            cel.data = CelData::Link(0);
            cel.x = 35;
            sprite.frames[1].cels.insert(top, cel);
            if depth == Depth::Indexed {
                sprite.palettes.insert(
                    1,
                    vec![
                        PaletteEntry {
                            color: base,
                            name: None
                        };
                        121
                    ],
                );
            }
            for selected in [None, Some(top)] {
                for frame in 0..2 {
                    let full = sprite.render(frame, selected, false).unwrap();
                    let expected = full.crop(area, 0).unwrap();
                    let actual = sprite.render_region(frame, selected, false, area).unwrap();
                    assert_eq!(actual.to_bytes(), expected.to_bytes());
                }
            }
        }
    }

    #[test]
    fn rejects_out_of_bounds_or_empty_regions() {
        let sprite = Sprite::blank(8, 8, Depth::Rgba).unwrap();
        let area = Rect {
            x: 7,
            y: 7,
            w: 2,
            h: 1,
        };
        assert!(sprite.render_region(0, None, false, area).is_err());
        let area = Rect {
            x: i32::MAX,
            ..area
        };
        assert!(sprite.render_region(0, None, false, area).is_err());
        let area = Rect {
            x: 0,
            y: 0,
            w: 0,
            h: 1,
        };
        assert!(sprite.render_region(0, None, false, area).is_err());
    }
}
