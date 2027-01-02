// SPDX-License-Identifier: GPL-2.0-only

//! Sprite commands, ported from LibreSprite's `cmd_canvas_size.cpp`,
//! `cmd_sprite_size.cpp`, `cmd_rotate.cpp`, `cmd_flip.cpp`, `cmd_crop.cpp`,
//! `cmd_duplicate_sprite.cpp`, `cmd_new_sprite_from_selection.cpp`,
//! `cmd_sprite_properties.cpp` and `DocumentApi::cropSprite` and
//! `DocumentApi::trimSprite` in `src/app/document_api.cpp`.

use std::collections::BTreeMap;

use pixelee_codecs::{Error, Result};
use pixelee_core::convert::IndexedPalette;
use pixelee_core::resize::{
    ResizeColors, ResizeMethod, fixup_image_transparent_colors, resize_bitmap, resize_image,
};
use pixelee_core::rotate::{Bitmap, Flip, Turn, flip_bitmap, flip_image, turn_bitmap, turn_image};
use pixelee_core::smart_object::CanvasChange;
use pixelee_core::{
    Cel, CelData, ColorProfile, Depth, Image, Layer, LayerFlag, LayerId, Mask, PixelRatio, Rect,
    RenderingIntent, Rgba, Selection, Sprite, SpriteGrid,
};

use crate::{Document, Edit, Region, Session};

/// A change to the whole sprite. Each one is one undo step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpriteCommand {
    /// Adds the borders to the canvas, or removes them when negative, like
    /// LibreSprite's canvas size. The canvas keeps at least one pixel.
    /// Background layers fill new pixels with `background`, made opaque.
    CanvasSize {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        background: Rgba,
    },
    /// Resizes the canvas, every cel and the shown selection, like
    /// LibreSprite's sprite size.
    Resize {
        width: u16,
        height: u16,
        method: ResizeMethod,
    },
    /// Turns the canvas, every cel and the shown selection.
    Rotate(Turn),
    /// Mirrors the canvas, every cel and the selection.
    Flip(Flip),
    /// Crops the canvas to `area`, or to the bounds of the shown selection
    /// when `area` is `None`. Background layers fill new pixels with
    /// `background`, made opaque.
    Crop {
        area: Option<Rect>,
        background: Rgba,
    },
    /// Crops the canvas to the content of every frame, like LibreSprite's
    /// trim sprite. Content is what differs from the top left pixel.
    Trim { background: Rgba },
    /// Sets the transparent index of an indexed sprite. Other sprites have
    /// none, so nothing changes.
    TransparentColor(u8),
    /// Updates color metadata without touching stored pixel values.
    AssignColorProfile(Option<ColorProfile>),
    /// Re-encodes colours for another profile, mapping out-of-gamut colours with the intent.
    ConvertColorProfile(ColorProfile, RenderingIntent),
    /// Updates sprite properties (pixel aspect ratio, grid bounds, and
    /// optional transparent index for indexed sprites) as one undo step.
    Properties {
        pixel_ratio: PixelRatio,
        grid: SpriteGrid,
        transparent: Option<u8>,
    },
}

impl Session {
    /// Runs a sprite command. Commands that change nothing, such as trimming
    /// a sprite without content, return `None`.
    pub fn edit_sprite(&mut self, command: SpriteCommand) -> Result<Option<Edit>> {
        let (label, region) = match command {
            SpriteCommand::AssignColorProfile(_) => {
                (Some("Assign Color Profile"), Region::Metadata)
            }
            SpriteCommand::ConvertColorProfile(..) => {
                (Some("Convert Color Profile"), Region::Document)
            }
            _ => (None, Region::Document),
        };
        let apply = |session: &mut Session| {
            session.apply(|sprite| {
                let mut next = sprite.clone();
                run(&mut next, &command)?;
                if next == *sprite {
                    return Ok(None);
                }
                *sprite = next;
                Ok(Some(region))
            })
        };
        match label {
            Some(label) => self.with_label(label, apply),
            None => apply(self),
        }
    }
}

impl Document {
    /// Runs a sprite command as its own undo step.
    pub fn edit_sprite(&mut self, command: SpriteCommand) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().edit_sprite(command)
    }

    /// A copy of the sprite for a new document; see [`duplicate_sprite`].
    pub fn duplicate_sprite(&self, flatten: bool) -> Result<Sprite> {
        duplicate_sprite(self.sprite(), flatten)
    }

    /// The selected pixels of the current cel as a new sprite; see
    /// [`new_sprite_from_selection`].
    pub fn new_sprite_from_selection(&self) -> Result<Option<Sprite>> {
        let layer = self.layer().ok_or(Error::Invalid("missing layer"))?;
        new_sprite_from_selection(self.sprite(), self.frame(), layer)
    }
}

fn run(sprite: &mut Sprite, command: &SpriteCommand) -> Result<()> {
    match *command {
        SpriteCommand::CanvasSize {
            left,
            top,
            right,
            bottom,
            background,
        } => {
            let x1 = -i64::from(left);
            let y1 = -i64::from(top);
            let x2 = (i64::from(sprite.width) + i64::from(right)).max(x1 + 1);
            let y2 = (i64::from(sprite.height) + i64::from(bottom)).max(y1 + 1);
            let area = Rect {
                x: i32::try_from(x1).map_err(too_large)?,
                y: i32::try_from(y1).map_err(too_large)?,
                w: u16::try_from(x2 - x1).map_err(too_large)?,
                h: u16::try_from(y2 - y1).map_err(too_large)?,
            };
            crop_sprite(sprite, area, background)
        }
        SpriteCommand::Resize {
            width,
            height,
            method,
        } => resize_sprite(sprite, width, height, method),
        SpriteCommand::Rotate(turn) => rotate_sprite(sprite, turn),
        SpriteCommand::Flip(flip) => flip_sprite(sprite, flip),
        SpriteCommand::Crop { area, background } => {
            let area = match area {
                Some(area) => area,
                None => sprite
                    .selection()
                    .active()
                    .and_then(Mask::bounds)
                    .ok_or(Error::Invalid("select an area to crop to"))?,
            };
            crop_sprite(sprite, area, background)
        }
        SpriteCommand::Trim { background } => match content_bounds(sprite)? {
            Some(area) => crop_sprite(sprite, area, background),
            None => Ok(()),
        },
        SpriteCommand::AssignColorProfile(ref profile) => {
            sprite.set_color_profile(profile.clone());
            Ok(())
        }
        SpriteCommand::ConvertColorProfile(ref profile, intent) => {
            sprite.convert_color_profile_with(profile.clone(), intent)?;
            Ok(())
        }
        SpriteCommand::TransparentColor(index) => {
            if sprite.depth == Depth::Indexed {
                sprite.transparent = index;
            }
            Ok(())
        }
        SpriteCommand::Properties {
            pixel_ratio,
            grid,
            transparent,
        } => {
            sprite.set_pixel_ratio(pixel_ratio);
            sprite.set_grid(grid);
            if sprite.depth == Depth::Indexed
                && let Some(index) = transparent
            {
                sprite.transparent = index;
            }
            Ok(())
        }
    }
}

/// Every cel with the size of its image, which linked cels share.
fn cels(sprite: &Sprite) -> Vec<(u16, LayerId, Cel, u16, u16)> {
    let mut cels = Vec::new();
    for (frame, cels_of_frame) in sprite.frames().iter().enumerate() {
        let frame = frame as u16;
        for (&layer, cel) in cels_of_frame.cels() {
            if let Some(image) = sprite.image(frame, layer) {
                cels.push((frame, layer, cel.clone(), image.width(), image.height()));
            }
        }
    }
    cels
}

fn coordinate(value: i64) -> Result<i16> {
    i16::try_from(value).map_err(|_| Error::Invalid("the edit moves a cel outside the ASE range"))
}

fn too_large<T>(_: T) -> Error {
    Error::Sprite(pixelee_core::Error::ImageTooLarge)
}

/// Like LibreSprite's `DocumentApi::cropSprite`: background cels are cropped,
/// filling new pixels with the background color, and other cels move.
fn crop_sprite(sprite: &mut Sprite, area: Rect, background: Rgba) -> Result<()> {
    Image::blank(area.w, area.h, sprite.depth, 0)?;
    let [r, g, b, _] = background;
    for (frame, layer, mut cel, _, _) in cels(sprite) {
        let on_background = sprite.layer(layer).is_some_and(Layer::background);
        let cropped = match &cel.data {
            CelData::Pixels(image) if on_background => {
                let bounds = Rect {
                    x: area.x - i32::from(cel.x),
                    y: area.y - i32::from(cel.y),
                    ..area
                };
                let inside = bounds.x >= 0
                    && bounds.y >= 0
                    && bounds.x + i32::from(bounds.w) <= i32::from(image.width())
                    && bounds.y + i32::from(bounds.h) <= i32::from(image.height());
                if inside {
                    Some(image.crop(bounds, 0)?)
                } else {
                    let fill = sprite.native_color(frame, [r, g, b, 255])?;
                    let mut cropped = Image::blank(area.w, area.h, sprite.depth, 0)?;
                    cropped.fill_pixel(&fill);
                    cropped.blit(image, -bounds.x, -bounds.y)?;
                    Some(cropped)
                }
            }
            // Linked background cels share the cropped source.
            CelData::Link(_) if on_background => continue,
            _ => None,
        };
        if let Some(cropped) = cropped {
            cel.data = CelData::Pixels(cropped);
            cel.x = 0;
            cel.y = 0;
        } else {
            cel.x = coordinate(i64::from(cel.x) - i64::from(area.x))?;
            cel.y = coordinate(i64::from(cel.y) - i64::from(area.y))?;
        }
        sprite.set_cel(frame, layer, cel)?;
    }
    let mut selection = sprite.selection().clone();
    if !selection.mask.is_empty() {
        selection.mask.offset(-area.x, -area.y);
        sprite.set_selection(selection);
    }
    sprite.width = area.w;
    sprite.height = area.h;
    Ok(())
}

/// Like LibreSprite's `SpriteSizeJob::onJob`.
fn resize_sprite(sprite: &mut Sprite, width: u16, height: u16, method: ResizeMethod) -> Result<()> {
    Image::blank(width, height, sprite.depth, 0)?;
    let (old_w, old_h) = (i64::from(sprite.width), i64::from(sprite.height));
    let scale_x = |x: i64| x * i64::from(width) / old_w;
    let scale_y = |y: i64| y * i64::from(height) / old_h;
    let dimension = |value: i64| u16::try_from(value.max(1)).map_err(too_large);
    let has_background = sprite.layers().iter().any(Layer::background);
    let map_mask = (!has_background).then_some(sprite.transparent);
    for (frame, layer, mut cel, _, _) in cels(sprite) {
        cel.x = coordinate(scale_x(i64::from(cel.x)))?;
        cel.y = coordinate(scale_y(i64::from(cel.y)))?;
        if let CelData::Pixels(image) = &cel.data {
            let w = dimension(scale_x(i64::from(image.width())))?;
            let h = dimension(scale_y(i64::from(image.height())))?;
            let mut source = image.clone();
            fixup_image_transparent_colors(&mut source);
            let mut resized = Image::blank(w, h, sprite.depth, 0)?;
            let colors = ResizeColors {
                palette: sprite.palette(frame),
                transparent: sprite.transparent,
                background: sprite.layer(layer).is_some_and(Layer::background),
                map_mask,
            };
            resize_image(&source, &mut resized, method, &colors)?;
            cel.data = CelData::Pixels(resized);
        }
        sprite.set_cel(frame, layer, cel)?;
    }
    if let Some((bitmap, bounds)) = sprite.selection().active().and_then(Bitmap::from_mask) {
        // The mask gets a one pixel border before it is resized.
        let (w, h) = (bitmap.width(), bitmap.height());
        let mut bordered = Bitmap::new(
            w.checked_add(2).ok_or_else(|| too_large(()))?,
            h.checked_add(2).ok_or_else(|| too_large(()))?,
        );
        for y in 0..h {
            for x in 0..w {
                bordered.set(x + 1, y + 1, bitmap.get(x, y));
            }
        }
        let mut resized = Bitmap::new(
            dimension(scale_x(i64::from(bordered.width())))?,
            dimension(scale_y(i64::from(bordered.height())))?,
        );
        // LibreSprite's `Mask::replace` sets every pixel of the new mask.
        for y in 0..resized.height() {
            for x in 0..resized.width() {
                resized.set(x, y, true);
            }
        }
        resize_bitmap(&bordered, &mut resized, method)?;
        let x = i32::try_from(scale_x(i64::from(bounds.x) - 1)).map_err(too_large)?;
        let y = i32::try_from(scale_y(i64::from(bounds.y) - 1)).map_err(too_large)?;
        sprite.set_selection(Selection {
            mask: resized.to_mask(x, y),
            visible: true,
        });
    }
    sprite.width = width;
    sprite.height = height;
    Ok(())
}

/// Like LibreSprite's `RotateJob::onJob` for the whole sprite. Smart
/// Objects keep their look: the baked cels turn and so do the transforms.
pub(crate) fn rotate_sprite(sprite: &mut Sprite, turn: Turn) -> Result<()> {
    let (sw, sh) = (i64::from(sprite.width), i64::from(sprite.height));
    sprite.change_smart_object_canvas(CanvasChange::Turn(turn), (sprite.width, sprite.height))?;
    let place = |x: i64, y: i64, w: i64, h: i64| match turn {
        Turn::Half => (sw - x - w, sh - y - h),
        Turn::Clockwise => (sh - y - h, x),
        Turn::Counterclockwise => (y, sw - x - w),
    };
    for (frame, layer, mut cel, w, h) in cels(sprite) {
        let (x, y) = place(cel.x.into(), cel.y.into(), w.into(), h.into());
        cel.x = coordinate(x)?;
        cel.y = coordinate(y)?;
        if let CelData::Pixels(image) = &cel.data {
            cel.data = CelData::Pixels(turn_image(image, turn)?);
        }
        sprite.set_cel(frame, layer, cel)?;
    }
    if let Some((bitmap, bounds)) = sprite.selection().active().and_then(Bitmap::from_mask) {
        let (x, y) = place(
            bounds.x.into(),
            bounds.y.into(),
            bounds.w.into(),
            bounds.h.into(),
        );
        let x = i32::try_from(x).map_err(too_large)?;
        let y = i32::try_from(y).map_err(too_large)?;
        sprite.set_selection(Selection {
            mask: turn_bitmap(&bitmap, turn).to_mask(x, y),
            visible: true,
        });
    }
    if turn != Turn::Half {
        (sprite.width, sprite.height) = (sprite.height, sprite.width);
    }
    Ok(())
}

/// Like the canvas branch of LibreSprite's `FlipCommand::onExecute`, with
/// Smart Objects mirrored as in [`rotate_sprite`].
pub(crate) fn flip_sprite(sprite: &mut Sprite, flip: Flip) -> Result<()> {
    let (sw, sh) = (i64::from(sprite.width), i64::from(sprite.height));
    sprite.change_smart_object_canvas(CanvasChange::Flip(flip), (sprite.width, sprite.height))?;
    for (frame, layer, mut cel, w, h) in cels(sprite) {
        match flip {
            Flip::Horizontal => cel.x = coordinate(sw - i64::from(w) - i64::from(cel.x))?,
            Flip::Vertical => cel.y = coordinate(sh - i64::from(h) - i64::from(cel.y))?,
        }
        if let CelData::Pixels(image) = &mut cel.data {
            let bounds = Rect {
                x: 0,
                y: 0,
                w: image.width(),
                h: image.height(),
            };
            flip_image(image, bounds, flip);
        }
        sprite.set_cel(frame, layer, cel)?;
    }
    // A hidden selection flips too, so reselecting shows it mirrored.
    let selection = sprite.selection();
    if let Some((mut bitmap, bounds)) = Bitmap::from_mask(&selection.mask) {
        let visible = selection.visible;
        let whole = Rect {
            x: 0,
            y: 0,
            w: bounds.w,
            h: bounds.h,
        };
        flip_bitmap(&mut bitmap, whole, flip);
        let (mut x, mut y) = (bounds.x, bounds.y);
        match flip {
            Flip::Horizontal => x = i32::from(sprite.width) - (bounds.x + i32::from(bounds.w)),
            Flip::Vertical => y = i32::from(sprite.height) - (bounds.y + i32::from(bounds.h)),
        }
        sprite.set_selection(Selection {
            mask: bitmap.to_mask(x, y),
            visible,
        });
    }
    Ok(())
}

/// The union of every frame's content, like LibreSprite's
/// `DocumentApi::trimSprite` with `shrink_bounds`.
fn content_bounds(sprite: &Sprite) -> Result<Option<Rect>> {
    let mut bounds: Option<Rect> = None;
    for frame in 0..sprite.frames().len() as u16 {
        let image = render_native(sprite, frame)?;
        let reference = image.pixel(0, 0).expect("a canvas has pixels").to_vec();
        let same = |pixel: &[u8]| match sprite.depth {
            Depth::Indexed => pixel == reference.as_slice(),
            _ => {
                pixel == reference.as_slice()
                    || (pixel.last() == Some(&0) && reference.last() == Some(&0))
            }
        };
        let Some(area) = image.bounds_where(|pixel| !same(pixel)) else {
            continue;
        };
        bounds = Some(bounds.map_or(area, |bounds| union(bounds, area)));
    }
    Ok(bounds)
}

/// The frame as shown, in the sprite's pixel format.
fn render_native(sprite: &Sprite, frame: u16) -> Result<Image> {
    Ok(match sprite.depth {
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
    })
}

fn union(first: Rect, second: Rect) -> Rect {
    let x = first.x.min(second.x);
    let y = first.y.min(second.y);
    let right = (first.x + i32::from(first.w)).max(second.x + i32::from(second.w));
    let bottom = (first.y + i32::from(first.h)).max(second.y + i32::from(second.h));
    Rect {
        x,
        y,
        w: (right - x) as u16,
        h: (bottom - y) as u16,
    }
}

/// A copy of `sprite` for a new document, like LibreSprite's
/// `Document::duplicate`. With `flatten`, the shown layers of each frame
/// that has a shown cel are rendered into one layer, which is a background
/// layer when the sprite has one.
pub fn duplicate_sprite(sprite: &Sprite, flatten: bool) -> Result<Sprite> {
    if !flatten {
        return Ok(sprite.clone());
    }
    let visible = sprite.visible_layers(None, false);
    let mut copy = sprite.clone();
    let tops: Vec<LayerId> = sprite
        .layers()
        .iter()
        .filter(|layer| layer.level() == 0)
        .map(Layer::id)
        .collect();
    for id in tops {
        copy.remove_layer(id)?;
    }
    let mut layer = Layer::image("Layer");
    if sprite.layers().iter().any(Layer::background) {
        layer.set_name("Background");
        layer.set_flag(LayerFlag::Background, true);
        layer.set_flag(LayerFlag::LockMovement, true);
    }
    let id = copy.add_layer(layer, 0)?;
    for frame in 0..sprite.frames().len() as u16 {
        let has_cels = sprite
            .layers()
            .iter()
            .zip(&visible)
            .any(|(layer, &shown)| shown && sprite.cel(frame, layer.id()).is_some());
        if has_cels {
            copy.set_cel(frame, id, Cel::image(render_native(sprite, frame)?))?;
        }
    }
    Ok(copy)
}

/// The pixels of a cel under the shown selection as a new one-layer sprite,
/// like LibreSprite's new sprite from selection. The layer keeps the flags
/// of `layer`, and the frame's palette becomes the palette. Pixels outside
/// the selection or the cel are transparent. Returns `None` without a shown
/// selection.
pub fn new_sprite_from_selection(
    sprite: &Sprite,
    frame: u16,
    layer: LayerId,
) -> Result<Option<Sprite>> {
    let Some(mask) = sprite.selection().active() else {
        return Ok(None);
    };
    let info = sprite.layer(layer).ok_or(Error::Invalid("missing layer"))?;
    if sprite.frame(frame).is_none() {
        return Err(Error::Invalid("missing frame"));
    }
    let bounds = mask.bounds().expect("a shown mask has pixels");
    let clear = match sprite.depth {
        Depth::Indexed => sprite.transparent,
        _ => 0,
    };
    let mut image = Image::blank(bounds.w, bounds.h, sprite.depth, clear)?;
    if let (Some(cel), Some(source)) = (sprite.cel(frame, layer), sprite.image(frame, layer)) {
        for (left, y, right) in mask.spans() {
            for x in left..=right {
                let pixel = u16::try_from(x - i32::from(cel.x))
                    .ok()
                    .zip(u16::try_from(y - i32::from(cel.y)).ok())
                    .and_then(|(u, v)| source.pixel(u, v));
                if let Some(pixel) = pixel {
                    image.set_pixel((x - bounds.x) as u16, (y - bounds.y) as u16, pixel);
                }
            }
        }
    }
    let mut created = Sprite::blank(bounds.w, bounds.h, sprite.depth)?;
    created.transparent = sprite.transparent;
    let palette = sprite.palette(frame);
    if !palette.is_empty() {
        created.palettes = BTreeMap::from([(0, palette.to_vec())]);
    }
    let id = created.layers()[0].id();
    let (background, flags) = (info.background(), info.flags());
    created.edit_layer(id, |layer| {
        if background {
            layer.set_name("Background");
        }
        layer.set_flags(flags);
    })?;
    created.set_cel(0, id, Cel::image(image))?;
    Ok(Some(created))
}
