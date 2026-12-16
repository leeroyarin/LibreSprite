// SPDX-License-Identifier: GPL-2.0-only

//! Clipboard commands, ported from LibreSprite's `src/app/util/clipboard.cpp`,
//! `src/app/util/new_image_from_mask.cpp`, `src/app/cmd/clear_mask.cpp`,
//! `src/app/cmd/trim_cel.cpp`, `src/app/cmd/copy_cel.cpp` and the paste
//! placement in `Editor::pasteImage`. New Layer via Copy, New Layer via
//! Cut and Paste As New Sprite follow Aseprite's public documentation.

use std::collections::HashMap;
use std::ops::RangeInclusive;

use pixelee_codecs::{Error, Result};
use pixelee_core::convert::{IndexedPalette, to_rgba};
use pixelee_core::ink::Pixel;
use pixelee_core::{
    Cel, CelData, Depth, Image, Ink, InkPaint, Layer, LayerFlag, LayerId, Mask, PaletteEntry, Rect,
    Rgba, Selection, Sprite, TiledMode,
};

use crate::session::{cel_bounds, paint_region};
use crate::{Edit, Region, Session};

/// The clipboard a frontend provides, such as the system clipboard or one
/// shared by its open documents. Hosts that can only hold images exchange
/// them with [`ClipboardImage::to_rgba`] and [`ClipboardImage::from_rgba`].
pub trait Clipboard {
    fn set(&mut self, content: ClipboardContent);
    fn get(&mut self) -> Option<ClipboardContent>;
}

/// A clipboard kept in memory.
#[derive(Clone, Debug, Default)]
pub struct MemoryClipboard {
    content: Option<ClipboardContent>,
}

impl Clipboard for MemoryClipboard {
    fn set(&mut self, content: ClipboardContent) {
        self.content = Some(content);
    }

    fn get(&mut self) -> Option<ClipboardContent> {
        self.content.clone()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardContent {
    Image(ClipboardImage),
    Cels(ClipboardCels),
}

/// Copied pixels, in the format of the sprite they came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardImage {
    pub image: Image,
    /// The palette of indexed images.
    pub palette: Vec<PaletteEntry>,
    /// The transparent index of indexed images.
    pub transparent: u8,
    /// Whether the pixels came from a background layer, whose indexed
    /// pixels have no transparent index.
    pub background: bool,
    /// The copied selection, in canvas coordinates. Its bounds place the
    /// image. Without a mask the whole image is pasted in the middle of
    /// the view.
    pub mask: Option<Mask>,
}

impl ClipboardImage {
    /// An image from outside the editor, such as a host clipboard image.
    pub fn from_rgba(image: Image) -> Result<Self> {
        if image.depth() != Depth::Rgba {
            return Err(Error::Invalid("expected an RGBA image"));
        }
        Ok(Self {
            image,
            palette: Vec::new(),
            transparent: 0,
            background: false,
            mask: None,
        })
    }

    /// The pixels as RGBA, for a host clipboard. Pixels outside the
    /// selection are transparent, except on background layers, as in
    /// LibreSprite's `set_native_clipboard_bitmap`.
    pub fn to_rgba(&self) -> Result<Image> {
        Ok(to_rgba(&self.image, self.source())?)
    }

    fn source(&self) -> IndexedPalette<'_> {
        IndexedPalette {
            palette: &self.palette,
            transparent: self.transparent,
            background: self.background,
        }
    }

    /// The pixels of the current cel under the selection, like LibreSprite's
    /// copy, or the frame as shown when `merged`, like copy merged. The
    /// selection must be shown, and without `merged` the layer must be a
    /// shown image layer with a cel.
    pub fn copy(
        sprite: &Sprite,
        frame: u16,
        layer: Option<LayerId>,
        merged: bool,
    ) -> Result<Option<Self>> {
        let Some(mask) = sprite.selection().active() else {
            return Ok(None);
        };
        let area = mask.bounds().expect("a shown mask has pixels");
        let clear = clear_value(sprite);
        let info = layer.and_then(|layer| sprite.layer(layer));
        let source = if merged {
            let rendered = match sprite.depth {
                Depth::Indexed => sprite.render_indexed(frame, None, false)?,
                Depth::Rgba => sprite.render(frame, None, false)?,
                Depth::Grayscale => sprite.import_image(
                    frame,
                    &sprite.render(frame, None, false)?,
                    IndexedPalette {
                        palette: &[],
                        transparent: 0,
                        background: false,
                    },
                )?,
            };
            (rendered, 0, 0)
        } else {
            let Some(info) = info.filter(|info| !info.is_group() && info.visible()) else {
                return Ok(None);
            };
            let (Some(cel), Some(image)) =
                (sprite.cel(frame, info.id()), sprite.image(frame, info.id()))
            else {
                return Ok(None);
            };
            (image.clone(), i32::from(cel.x), i32::from(cel.y))
        };
        let (image, left, top) = source;
        let mut copied = Image::blank(area.w, area.h, sprite.depth, clear[0])?;
        for v in 0..area.h {
            for u in 0..area.w {
                let (x, y) = (area.x + i32::from(u), area.y + i32::from(v));
                if !mask.contains(x, y) {
                    continue;
                }
                let pixel = u16::try_from(x - left)
                    .ok()
                    .zip(u16::try_from(y - top).ok())
                    .and_then(|(x, y)| image.pixel(x, y));
                if let Some(pixel) = pixel {
                    copied.set_pixel(u, v, pixel);
                }
            }
        }
        Ok(Some(Self {
            image: copied,
            palette: sprite.palette(frame).to_vec(),
            transparent: sprite.transparent,
            background: info.is_some_and(Layer::background),
            mask: Some(mask.clone()),
        }))
    }
}

impl ClipboardContent {
    /// A new sprite the size of a copied image, like Aseprite's Paste As
    /// New Sprite, or `None` for copied cels. Indexed images keep their
    /// palette. The sprite has one transparent layer, so pixels outside the
    /// copied selection stay transparent.
    pub fn to_sprite(&self) -> Result<Option<Sprite>> {
        let ClipboardContent::Image(copied) = self else {
            return Ok(None);
        };
        let mut sprite = Sprite::from_image(copied.image.clone())?;
        if copied.image.depth() == Depth::Indexed {
            sprite.palettes.insert(0, copied.palette.clone());
            sprite.transparent = copied.transparent;
        }
        Ok(Some(sprite))
    }
}

/// Where a pasted image goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PasteTarget {
    /// Onto the current layer, selecting the pasted pixels, as LibreSprite
    /// does once the pasted pixels are dropped.
    #[default]
    InPlace,
    /// Onto a new layer at the top, selecting the pasted pixels.
    NewLayer,
    /// Onto a new reference layer at the top, selecting the pasted pixels.
    ReferenceLayer,
}

/// Cels copied from a range of frames and layers, like LibreSprite's
/// timeline range copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardCels {
    /// The copied layers from the top of the range down, with one slot for
    /// each copied frame.
    layers: Vec<Vec<CopiedCel>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CopiedCel {
    Empty,
    Cel {
        /// A cel with its own pixels.
        cel: Cel,
        palette: Vec<PaletteEntry>,
        transparent: u8,
        background: bool,
        /// The cels of the source sprite that share these pixels have the
        /// same key.
        link: Option<(usize, u16)>,
    },
}

impl ClipboardCels {
    /// Copies the cels of `frames` on the layers at `layers`, which are
    /// indices into [`Sprite::layers`], counted from the bottom. Group
    /// layers copy as empty cels.
    pub fn copy(
        sprite: &Sprite,
        frames: RangeInclusive<u16>,
        layers: RangeInclusive<usize>,
    ) -> Result<Self> {
        if frames.is_empty()
            || usize::from(*frames.end()) >= sprite.frames().len()
            || layers.is_empty()
            || *layers.end() >= sprite.layers().len()
        {
            return Err(Error::Invalid("the cel range is outside the sprite"));
        }
        let copied = layers
            .rev()
            .map(|index| {
                let layer = &sprite.layers()[index];
                frames
                    .clone()
                    .map(|frame| copy_cel(sprite, index, layer, frame))
                    .collect()
            })
            .collect();
        Ok(Self { layers: copied })
    }

    pub fn frames(&self) -> usize {
        self.layers.first().map_or(0, Vec::len)
    }

    pub fn layers(&self) -> usize {
        self.layers.len()
    }
}

fn copy_cel(sprite: &Sprite, index: usize, layer: &Layer, frame: u16) -> CopiedCel {
    let id = layer.id();
    let (Some(cel), Some(image)) = (sprite.cel(frame, id), sprite.image(frame, id)) else {
        return CopiedCel::Empty;
    };
    let sharing: Vec<u16> = (0..sprite.frames().len() as u16)
        .filter(|&other| {
            sprite
                .image(other, id)
                .is_some_and(|other| std::ptr::eq(other, image))
        })
        .collect();
    let mut cel = cel.clone();
    cel.data = CelData::Pixels(image.clone());
    CopiedCel::Cel {
        cel,
        palette: sprite.palette(frame).to_vec(),
        transparent: sprite.transparent,
        background: layer.background(),
        link: (sharing.len() > 1).then(|| (index, sharing[0])),
    }
}

impl Session {
    /// Copies the selected pixels of a cel, clears them, and deselects, as
    /// one undo step like LibreSprite's cut. Background layers are cleared
    /// to `background`, made opaque; other layers become transparent and
    /// their cel is trimmed to its content. Returns `None` when the layer
    /// cannot be cut: it must be a shown, editable image layer with a cel,
    /// and the selection must be shown.
    pub fn cut(
        &mut self,
        frame: u16,
        layer: LayerId,
        background: Rgba,
    ) -> Result<Option<(ClipboardImage, Edit)>> {
        let sprite = self.sprite();
        if sprite.layer(layer).is_none_or(|info| {
            !sprite.layer_effectively_visible(layer)
                || !sprite.layer_effectively_editable(layer)
                || info.is_smart_object()
                || info.is_reference()
        }) {
            return Ok(None);
        }
        let Some(copied) = ClipboardImage::copy(sprite, frame, Some(layer), false)? else {
            return Ok(None);
        };
        let mask = sprite.selection().mask.clone();
        let edit = self.apply(|sprite| {
            let region = clear_mask(sprite, frame, layer, &mask, background)?;
            sprite.set_selection(Selection {
                mask,
                visible: false,
            });
            Ok(Some(region.unwrap_or(Region::Metadata)))
        })?;
        Ok(Some((copied, edit.expect("cutting deselects"))))
    }

    /// Copies the selected pixels of a cel to a new layer just above it,
    /// or moves them there when `cut`, as one undo step like Aseprite's New
    /// Layer via Copy and New Layer via Cut. Without a shown selection the
    /// whole cel is taken. Cut pixels of a background layer become
    /// `background`, made opaque, as with Cut. The selection stays. Returns
    /// the new layer, or `None` when the layer is not a shown image layer,
    /// or for `cut` not an editable one.
    pub fn new_layer_via(
        &mut self,
        frame: u16,
        layer: LayerId,
        cut: bool,
        background: Rgba,
    ) -> Result<Option<(LayerId, Edit)>> {
        let sprite = self.sprite();
        if usize::from(frame) >= sprite.frames().len() {
            return Err(Error::Invalid("missing frame"));
        }
        if sprite.layer(layer).is_none_or(|info| {
            info.is_group()
                || info.is_tilemap()
                || info.is_reference()
                || info.is_smart_object()
                || !sprite.layer_effectively_visible(layer)
                || (cut && !sprite.layer_effectively_editable(layer))
        }) {
            return Ok(None);
        }
        let canvas = Rect {
            x: 0,
            y: 0,
            w: sprite.width,
            h: sprite.height,
        };
        let mask = match sprite.selection().active() {
            Some(mask) => mask.intersect_rect(canvas),
            None => Mask::from_rect(canvas),
        };
        let pixels = cel_pixels(sprite, frame, layer, &mask);
        let name = next_layer_name(sprite);
        let label = if cut {
            "New Layer via Cut"
        } else {
            "New Layer via Copy"
        };
        let mut added = None;
        let edit = self.named(label, |session| {
            session.apply(|sprite| {
                let new = sprite.insert_layer_after(Layer::image(name), Some(layer))?;
                added = Some(new);
                sprite.paint_native(frame, new, &pixels)?;
                if cut {
                    clear_mask(sprite, frame, layer, &mask, background)?;
                }
                Ok(Some(Region::Document))
            })
        })?;
        Ok(added.zip(edit))
    }

    /// Pastes `content` as one undo step and selects the pasted pixels.
    /// The image takes the sprite's format and goes where it was copied
    /// from, as in LibreSprite's `Editor::pasteImage`: if the middle of its
    /// mask is outside `view`, it goes to the middle of the view instead,
    /// and it is moved into the canvas as far as it fits. `view` is the
    /// visible part of the canvas. Returns the new layer for
    /// [`PasteTarget::NewLayer`].
    pub fn paste_image(
        &mut self,
        frame: u16,
        layer: Option<LayerId>,
        content: &ClipboardImage,
        target: PasteTarget,
        view: Rect,
    ) -> Result<(Option<LayerId>, Option<Edit>)> {
        let sprite = self.sprite();
        if usize::from(frame) >= sprite.frames().len() {
            return Err(Error::Invalid("missing frame"));
        }
        if target == PasteTarget::InPlace
            && layer
                .and_then(|layer_id| sprite.layer(layer_id).map(|info| (layer_id, info)))
                .is_none_or(|(layer_id, info)| {
                    info.is_group()
                        || !sprite.layer_effectively_visible(layer_id)
                        || !sprite.layer_effectively_editable(layer_id)
                        || info.is_smart_object()
                        || info.is_reference()
                })
        {
            return Err(Error::Invalid("choose a shown, editable image layer"));
        }
        let image = sprite.import_image(frame, &content.image, content.source())?;
        let mask = paste_mask(sprite, content, &image, view);
        let mut pasted = None;
        let edit = self.apply(|sprite| {
            let (layer, mut region) = match target {
                PasteTarget::InPlace => (layer.expect("checked above"), Region::Metadata),
                PasteTarget::NewLayer => (sprite.add_image_layer()?, Region::Document),
                PasteTarget::ReferenceLayer => (sprite.add_reference_layer()?, Region::Document),
            };
            let pixels = sprite.paste_pixels(frame, layer, &image, &mask);
            let points: Vec<_> = pixels.iter().map(|(point, _)| *point).collect();
            let old_bounds = cel_bounds(sprite, frame, layer);
            let painted = if target == PasteTarget::ReferenceLayer {
                sprite.init_reference_pixels(frame, layer, &pixels)?
            } else {
                sprite.paint_native(frame, layer, &pixels)?
            };
            if painted && region == Region::Metadata {
                region = paint_region(sprite, frame, layer, &points, old_bounds);
            }
            let selection = Selection {
                mask,
                visible: true,
            };
            if region == Region::Metadata && *sprite.selection() == selection {
                return Ok(None);
            }
            sprite.set_selection(selection);
            if matches!(target, PasteTarget::NewLayer | PasteTarget::ReferenceLayer) {
                pasted = Some(layer);
            }
            Ok(Some(region))
        })?;
        Ok((pasted, edit))
    }

    /// Pastes copied cels with the top copied layer on `layer` and the
    /// first copied frame on `frame`, adding frames as needed, like
    /// LibreSprite's cel paste. Empty copied cels clear the cels they land
    /// on, and copies of linked cels stay linked on layers that prefer
    /// linked cels. Copied layers that would land below the bottom layer
    /// are left out, and group layers are skipped.
    pub fn paste_cels(
        &mut self,
        frame: u16,
        layer: LayerId,
        cels: &ClipboardCels,
    ) -> Result<Option<Edit>> {
        let top = self
            .sprite()
            .layers()
            .iter()
            .position(|info| info.id() == layer)
            .ok_or(Error::Invalid("missing layer"))?;
        if usize::from(frame) >= self.sprite().frames().len() {
            return Err(Error::Invalid("missing frame"));
        }
        self.apply(|sprite| {
            let needed = usize::from(frame) + cels.frames();
            if needed > usize::from(u16::MAX) {
                return Err(Error::Invalid("too many frames"));
            }
            let mut changed = false;
            while sprite.frames().len() < needed {
                let last = sprite.frames().last().expect("a sprite has frames");
                sprite.insert_frame(sprite.frames().len() as u16, last.duration(), None)?;
                changed = true;
            }
            for (offset, copied) in cels.layers.iter().enumerate() {
                let Some(index) = top.checked_sub(offset) else {
                    break;
                };
                let target = &sprite.layers()[index];
                if target.is_group() || target.is_reference() {
                    continue;
                }
                let (id, linked) = (
                    target.id(),
                    target.flags().contains(LayerFlag::PreferLinkedCels),
                );
                let mut related = HashMap::new();
                for (step, slot) in copied.iter().enumerate() {
                    let at = (frame + step as u16, id);
                    changed |= paste_cel(sprite, at, slot, linked, &mut related)?;
                }
            }
            Ok(changed.then_some(Region::Document))
        })
    }
}

fn paste_cel(
    sprite: &mut Sprite,
    at: (u16, LayerId),
    slot: &CopiedCel,
    linked: bool,
    related: &mut HashMap<(usize, u16), u16>,
) -> Result<bool> {
    let CopiedCel::Cel {
        cel,
        palette,
        transparent,
        background,
        link,
    } = slot
    else {
        if sprite.cel(at.0, at.1).is_none() {
            return Ok(false);
        }
        return Ok(sprite.clear_timeline_cel(at, None)?);
    };
    if let Some(&first) = link.filter(|_| linked).and_then(|key| related.get(&key)) {
        return Ok(sprite.copy_timeline_cel((first, at.1), at, true, None)?);
    }
    let CelData::Pixels(image) = &cel.data else {
        unreachable!("copied cels have their own pixels")
    };
    let source = IndexedPalette {
        palette,
        transparent: *transparent,
        background: *background,
    };
    let mut copy = cel.clone();
    copy.data = CelData::Pixels(sprite.import_cel_image(at.0, image, source)?);
    let changed = sprite.put_timeline_cel(at, copy, *background, None)?;
    if let Some(key) = link {
        related.insert(*key, at.0);
    }
    Ok(changed)
}

/// The mask of a pasted image, moved to where the image goes.
fn paste_mask(sprite: &Sprite, content: &ClipboardImage, image: &Image, view: Rect) -> Mask {
    let (w, h) = (i32::from(image.width()), i32::from(image.height()));
    let middle = |view: Rect| {
        (
            view.x + i32::from(view.w) / 2 - w / 2,
            view.y + i32::from(view.h) / 2 - h / 2,
        )
    };
    let mut mask = content.mask.clone().unwrap_or_else(|| {
        let (x, y) = middle(view);
        Mask::from_rect(Rect {
            x,
            y,
            w: image.width(),
            h: image.height(),
        })
    });
    let bounds = mask.bounds().expect("a copied mask has pixels");
    let center = (
        bounds.x + i32::from(bounds.w) / 2,
        bounds.y + i32::from(bounds.h) / 2,
    );
    let (mut x, mut y) = if contains(view, center.0, center.1) {
        (
            bounds.x.min(view.x + i32::from(view.w) - 1).max(view.x - w),
            bounds.y.min(view.y + i32::from(view.h) - 1).max(view.y - h),
        )
    } else {
        middle(view)
    };
    x = x.min(i32::from(sprite.width) - w).max(0);
    y = y.min(i32::from(sprite.height) - h).max(0);
    mask.offset(x - bounds.x, y - bounds.y);
    mask
}

/// Clears the pixels of a cel under `mask`, like LibreSprite's
/// `cmd::ClearMask`, and trims transparent layers like `cmd::TrimCel`.
/// Background layers are cleared to `background`, made opaque; other layers
/// become transparent. Returns `None` when nothing changed.
pub(crate) fn clear_mask(
    sprite: &mut Sprite,
    frame: u16,
    layer: LayerId,
    mask: &Mask,
    background: Rgba,
) -> Result<Option<Region>> {
    let Some(bounds) = cel_bounds(sprite, frame, layer) else {
        return Ok(None);
    };
    let points: Vec<(u16, u16)> = mask
        .spans()
        .into_iter()
        .flat_map(|(left, y, right)| (left..=right).map(move |x| (x, y)))
        .filter(|&(x, y)| contains(bounds, x, y))
        .filter_map(|(x, y)| Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?)))
        .collect();
    let on_background = sprite.layer(layer).is_some_and(Layer::background);
    let pixels = if on_background {
        let [r, g, b, _] = background;
        let ink = InkPaint {
            ink: Ink::Copy,
            primary: [r, g, b, 255],
            secondary: [r, g, b, 255],
            opacity: 255,
            tiled: TiledMode::default(),
        };
        sprite.ink_pixels(frame, layer, &points, &ink)
    } else {
        let clear = clear_value(sprite);
        points
            .iter()
            .filter(|&&(x, y)| x < sprite.width && y < sprite.height)
            .map(|&point| (point, clear))
            .collect()
    };
    let old_bounds = cel_bounds(sprite, frame, layer);
    let region = sprite
        .paint_native(frame, layer, &pixels)?
        .then(|| paint_region(sprite, frame, layer, &points, old_bounds));
    if !on_background {
        trim_cel(sprite, frame, layer)?;
    }
    Ok(region)
}

/// The pixels of a cel under `mask`, in canvas coordinates. `mask` must lie
/// inside the canvas.
fn cel_pixels(
    sprite: &Sprite,
    frame: u16,
    layer: LayerId,
    mask: &Mask,
) -> Vec<((u16, u16), Pixel)> {
    let (Some(bounds), Some(image)) =
        (cel_bounds(sprite, frame, layer), sprite.image(frame, layer))
    else {
        return Vec::new();
    };
    let channels = sprite.depth.channels();
    mask.spans()
        .into_iter()
        .flat_map(|(left, y, right)| (left..=right).map(move |x| (x, y)))
        .filter(|&(x, y)| contains(bounds, x, y))
        .filter_map(|(x, y)| {
            let pixel = image.pixel((x - bounds.x) as u16, (y - bounds.y) as u16)?;
            let mut value = [0; 4];
            value[..channels].copy_from_slice(pixel);
            Some(((x as u16, y as u16), value))
        })
        .collect()
}

/// The next free "Layer N" name. This repeats the private helper in
/// `commands/layer.rs`, which another task holds.
fn next_layer_name(sprite: &Sprite) -> String {
    let last = sprite
        .layers()
        .iter()
        .filter_map(|layer| layer.name().strip_prefix("Layer ")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("Layer {}", u64::from(last) + 1)
}

/// Shrinks a transparent layer's cel to its content, or removes it when it
/// has none, like LibreSprite's `TrimCel`. Pixels shared with other frames
/// are not cropped, because each linked cel keeps its own position.
pub(crate) fn trim_cel(sprite: &mut Sprite, frame: u16, layer: LayerId) -> Result<()> {
    let (Some(cel), Some(image)) = (sprite.cel(frame, layer), sprite.image(frame, layer)) else {
        return Ok(());
    };
    let transparent = sprite.transparent;
    let content = match sprite.depth {
        Depth::Indexed => image.bounds_where(|pixel| pixel[0] != transparent),
        _ => image.bounds_where(|pixel| pixel.last() != Some(&0)),
    };
    let Some(content) = content else {
        sprite.clear_timeline_cel((frame, layer), None)?;
        return Ok(());
    };
    let shared = matches!(cel.data, CelData::Link(_))
        || (0..sprite.frames().len() as u16).any(|other| {
            other != frame
                && sprite
                    .image(other, layer)
                    .is_some_and(|other| std::ptr::eq(other, image))
        });
    if shared || (content.w, content.h) == (image.width(), image.height()) {
        return Ok(());
    }
    let mut trimmed = cel.clone();
    trimmed.x += content.x as i16;
    trimmed.y += content.y as i16;
    trimmed.data = CelData::Pixels(image.crop(content, 0)?);
    sprite.set_cel(frame, layer, trimmed)?;
    Ok(())
}

/// The value of a cleared pixel: the transparent index or transparent black.
pub(crate) fn clear_value(sprite: &Sprite) -> [u8; 4] {
    match sprite.depth {
        Depth::Indexed => [sprite.transparent, 0, 0, 0],
        _ => [0; 4],
    }
}

pub(crate) fn contains(rect: Rect, x: i32, y: i32) -> bool {
    (rect.x..rect.x + i32::from(rect.w)).contains(&x)
        && (rect.y..rect.y + i32::from(rect.h)).contains(&y)
}
