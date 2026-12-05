// SPDX-License-Identifier: GPL-2.0-only

#![forbid(unsafe_code)]

mod blend;
mod image;
mod tile;

pub use image::{Depth, Image, MAX_IMAGE_BYTES, MAX_IMAGE_DIMENSION, Rect, Rgba};

use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("invalid sprite: {0}")]
    Invalid(&'static str),
    #[error("image is too large")]
    ImageTooLarge,
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserData {
    pub text: Option<String>,
    pub color: Option<Rgba>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layer {
    pub name: String,
    pub flags: u16,
    pub group: bool,
    pub level: u16,
    pub blend: u16,
    pub opacity: u8,
    pub user_data: UserData,
}

impl Layer {
    pub fn image(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            flags: 3,
            group: false,
            level: 0,
            blend: 0,
            opacity: 255,
            user_data: UserData::default(),
        }
    }

    pub fn visible(&self) -> bool {
        self.flags & 1 != 0
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.flags = (self.flags & !1) | u16::from(visible);
    }

    pub fn background(&self) -> bool {
        self.flags & 8 != 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CelData {
    Pixels(Image),
    Link(u16),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cel {
    pub x: i16,
    pub y: i16,
    pub z: i16,
    pub opacity: u8,
    pub data: CelData,
    pub user_data: UserData,
}

impl Cel {
    pub fn image(image: Image) -> Self {
        Self {
            x: 0,
            y: 0,
            z: 0,
            opacity: 255,
            data: CelData::Pixels(image),
            user_data: UserData::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub duration: u16,
    pub cels: BTreeMap<u16, Cel>,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            duration: 100,
            cels: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteEntry {
    pub color: Rgba,
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    pub from: u16,
    pub to: u16,
    pub direction: u8,
    pub repeat: u16,
    pub color: [u8; 3],
    pub user_data: UserData,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sprite {
    pub width: u16,
    pub height: u16,
    pub depth: Depth,
    pub transparent: u8,
    pub pixel_ratio: [u8; 2],
    pub grid: [u16; 4],
    pub layer_opacity_valid: bool,
    pub user_data: UserData,
    pub layers: Vec<Layer>,
    pub frames: Vec<Frame>,
    pub palettes: BTreeMap<u16, Vec<PaletteEntry>>,
    pub tags: Vec<Tag>,
}

impl Sprite {
    pub fn blank(width: u16, height: u16, depth: Depth) -> Result<Self> {
        image::buffer_len(width, height, depth)?;
        Ok(Self {
            width,
            height,
            depth,
            transparent: 0,
            pixel_ratio: [1, 1],
            grid: [0; 4],
            layer_opacity_valid: true,
            user_data: UserData::default(),
            layers: vec![Layer::image("Layer 1")],
            frames: vec![Frame::default()],
            palettes: BTreeMap::new(),
            tags: Vec::new(),
        })
    }

    pub fn from_image(image: Image) -> Result<Self> {
        let mut sprite = Self::blank(image.width(), image.height(), image.depth())?;
        sprite.frames[0].cels.insert(0, Cel::image(image));
        Ok(sprite)
    }

    pub fn palette(&self, frame: u16) -> &[PaletteEntry] {
        self.palettes
            .range(..=frame)
            .next_back()
            .map_or(&[], |(_, entries)| entries)
    }

    pub fn image(&self, mut frame: u16, layer: u16) -> Option<&Image> {
        loop {
            let cel = self.frames.get(usize::from(frame))?.cels.get(&layer)?;
            match &cel.data {
                CelData::Pixels(image) => return Some(image),
                CelData::Link(previous) if *previous < frame => frame = *previous,
                CelData::Link(_) => return None,
            }
        }
    }

    pub fn effective_layer_opacity(&self, layer: &Layer) -> u8 {
        if self.layer_opacity_valid && !layer.background() {
            layer.opacity
        } else {
            255
        }
    }

    pub fn visible_layers(&self, selected: Option<u16>, show_all: bool) -> Vec<bool> {
        let mut groups = Vec::new();
        let mut visible = Vec::with_capacity(self.layers.len());
        for (index, layer) in self.layers.iter().enumerate() {
            while groups
                .last()
                .is_some_and(|(level, _, _)| *level >= layer.level)
            {
                groups.pop();
            }
            let parent_visible = groups.last().is_none_or(|(_, visible, _)| *visible);
            let parent_selected = groups.last().is_some_and(|(_, _, selected)| *selected);
            let is_selected = selected == Some(index as u16);
            let in_selection = selected.is_none() || parent_selected || is_selected;
            let is_visible = show_all || (parent_visible && layer.visible()) || is_selected;
            visible.push(in_selection && is_visible);
            if layer.group {
                groups.push((layer.level, is_visible, parent_selected || is_selected));
            }
        }
        visible
    }

    pub fn render(&self, frame: u16, layer: Option<u16>, show_all: bool) -> Result<Image> {
        let mut output = Image::blank(self.width, self.height, Depth::Rgba, 0)?;
        self.composite(frame, layer, show_all, &mut output)?;
        Ok(output)
    }

    fn composite(
        &self,
        frame: u16,
        layer: Option<u16>,
        show_all: bool,
        output: &mut Image,
    ) -> Result<()> {
        let cels = &self
            .frames
            .get(usize::from(frame))
            .ok_or(Error::Invalid("missing frame"))?
            .cels;
        let visible = self.visible_layers(layer, show_all);
        let mut draw_order: Vec<_> = cels.iter().collect();
        draw_order.sort_by_key(|(index, cel)| (i32::from(**index) + i32::from(cel.z), cel.z));
        for (&index, cel) in draw_order {
            let layer = self
                .layers
                .get(usize::from(index))
                .ok_or(Error::Invalid("missing layer"))?;
            if layer.group || !visible[usize::from(index)] {
                continue;
            }
            let image = self
                .image(frame, index)
                .ok_or(Error::Invalid("missing linked cel"))?;
            let palette = self.palette(frame);
            let opacity = blend::multiply(
                cel.opacity.into(),
                self.effective_layer_opacity(layer).into(),
            ) as u8;
            let mode = if layer.background() { 0 } else { layer.blend };
            output.composite(image, cel.x.into(), cel.y.into(), |dst, source| {
                let color = match image.depth() {
                    Depth::Rgba => [source[0], source[1], source[2], source[3]],
                    Depth::Grayscale => [source[0], source[0], source[0], source[1]],
                    Depth::Indexed if source[0] == self.transparent && !layer.background() => {
                        return dst;
                    }
                    Depth::Indexed => palette
                        .get(usize::from(source[0]))
                        .map_or([source[0], source[0], source[0], 255], |entry| entry.color),
                };
                blend::rgba(dst, color, opacity, mode)
            });
        }
        Ok(())
    }

    pub fn render_indexed(&self, frame: u16, layer: Option<u16>, show_all: bool) -> Result<Image> {
        if self.depth != Depth::Indexed {
            return Err(Error::Invalid("expected an indexed sprite"));
        }
        let mut output = Image::blank(self.width, self.height, Depth::Indexed, self.transparent)?;
        let cels = &self
            .frames
            .get(usize::from(frame))
            .ok_or(Error::Invalid("missing frame"))?
            .cels;
        let visible = self.visible_layers(layer, show_all);
        for (&index, cel) in cels {
            let layer = self
                .layers
                .get(usize::from(index))
                .ok_or(Error::Invalid("missing layer"))?;
            if layer.group || !visible[usize::from(index)] {
                continue;
            }
            let image = self
                .image(frame, index)
                .ok_or(Error::Invalid("missing linked cel"))?;
            output.blit_indices(
                image,
                cel.x.into(),
                cel.y.into(),
                self.transparent,
                layer.background(),
            );
        }
        Ok(output)
    }

    pub fn scale(&mut self, factor: f64) -> Result<()> {
        if !factor.is_finite() || factor <= 0.0 {
            return Err(Error::Invalid("scale must be finite and positive"));
        }
        let dimension = |value: u16| -> Result<u16> {
            let size = (f64::from(value) * factor).floor().max(1.0);
            if size > f64::from(MAX_IMAGE_DIMENSION) {
                return Err(Error::ImageTooLarge);
            }
            Ok(size as u16)
        };
        let mut scaled = self.clone();
        scaled.width = dimension(self.width)?;
        scaled.height = dimension(self.height)?;
        image::buffer_len(scaled.width, scaled.height, self.depth)?;
        for frame in &mut scaled.frames {
            for cel in frame.cels.values_mut() {
                cel.x = scale_coordinate(cel.x, factor)?;
                cel.y = scale_coordinate(cel.y, factor)?;
                if let CelData::Pixels(image) = &mut cel.data {
                    *image = image.resize(dimension(image.width())?, dimension(image.height())?)?;
                }
            }
        }
        *self = scaled;
        Ok(())
    }

    pub fn crop(&mut self, area: Rect) -> Result<()> {
        image::buffer_len(area.w, area.h, self.depth)?;
        let mut cropped = self.clone();
        cropped.width = area.w;
        cropped.height = area.h;
        for cel in cropped
            .frames
            .iter_mut()
            .flat_map(|frame| frame.cels.values_mut())
        {
            cel.x = i16::try_from(
                i32::from(cel.x)
                    .checked_sub(area.x)
                    .ok_or(Error::ImageTooLarge)?,
            )
            .map_err(|_| Error::Invalid("crop moves a cel outside the ASE coordinate range"))?;
            cel.y = i16::try_from(
                i32::from(cel.y)
                    .checked_sub(area.y)
                    .ok_or(Error::ImageTooLarge)?,
            )
            .map_err(|_| Error::Invalid("crop moves a cel outside the ASE coordinate range"))?;
        }
        *self = cropped;
        Ok(())
    }
}

fn scale_coordinate(value: i16, factor: f64) -> Result<i16> {
    let scaled = (f64::from(value) * factor).trunc();
    if scaled < f64::from(i16::MIN) || scaled > f64::from(i16::MAX) {
        return Err(Error::Invalid(
            "scale moves a cel outside the ASE coordinate range",
        ));
    }
    Ok(scaled as i16)
}

/// Records an edit and shares all untouched pixel tiles between its states.
pub struct History<R> {
    pub sprite: Sprite,
    undo: Vec<(Sprite, R)>,
    redo: Vec<(Sprite, R)>,
}

impl<R> History<R> {
    pub fn new(sprite: Sprite) -> Self {
        Self {
            sprite,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn record(&mut self, before: Sprite, region: R) {
        if before == self.sprite {
            return;
        }
        const LIMIT: usize = 64;
        if self.undo.len() == LIMIT {
            self.undo.remove(0);
        }
        self.undo.push((before, region));
        self.redo.clear();
    }

    pub fn undo(&mut self) -> Option<&R> {
        let (before, region) = self.undo.pop()?;
        self.redo
            .push((std::mem::replace(&mut self.sprite, before), region));
        self.redo.last().map(|(_, region)| region)
    }

    pub fn redo(&mut self) -> Option<&R> {
        let (after, region) = self.redo.pop()?;
        self.undo
            .push((std::mem::replace(&mut self.sprite, after), region));
        self.undo.last().map(|(_, region)| region)
    }
}

impl Sprite {
    pub fn add_image_layer(&mut self) -> Result<u16> {
        let index =
            u16::try_from(self.layers.len()).map_err(|_| Error::Invalid("too many layers"))?;
        self.layers
            .push(Layer::image(format!("Layer {}", usize::from(index) + 1)));
        Ok(index)
    }

    pub fn paint(
        &mut self,
        frame: u16,
        layer: u16,
        points: &[(u16, u16)],
        color: Rgba,
    ) -> Result<bool> {
        let layer_info = self
            .layers
            .get(usize::from(layer))
            .ok_or(Error::Invalid("missing layer"))?;
        if layer_info.group || layer_info.flags & 2 == 0 {
            return Err(Error::Invalid("choose an editable image layer"));
        }
        let native = match self.depth {
            Depth::Rgba => color.to_vec(),
            Depth::Grayscale => {
                let [r, g, b, a] = color;
                let gray =
                    (u32::from(r) * 2126 + u32::from(g) * 7152 + u32::from(b) * 722 + 5000) / 10000;
                vec![gray as u8, a]
            }
            Depth::Indexed if color[3] == 0 => vec![self.transparent],
            Depth::Indexed => {
                let palette = self.palette(frame);
                let entry = palette
                    .iter()
                    .take(256)
                    .enumerate()
                    .filter(|(index, _)| *index != usize::from(self.transparent))
                    .min_by_key(|(_, entry)| {
                        color
                            .iter()
                            .zip(entry.color)
                            .map(|(a, b)| {
                                let distance = i32::from(*a) - i32::from(b);
                                distance * distance
                            })
                            .sum::<i32>()
                    })
                    .ok_or(Error::Invalid(
                        "add an opaque color to the sprite palette first",
                    ))?;
                vec![entry.0 as u8]
            }
        };
        let Some(current) = self.frames.get(usize::from(frame)) else {
            return Err(Error::Invalid("missing frame"));
        };
        let origin = current.cels.get(&layer);
        let previous = self.image(frame, layer);
        let fill = if self.depth == Depth::Indexed {
            self.transparent
        } else {
            0
        };
        let mut left = i32::from(self.width);
        let mut top = i32::from(self.height);
        let mut right = 0;
        let mut bottom = 0;
        for &(x, y) in points {
            if x < self.width && y < self.height {
                left = left.min(i32::from(x));
                top = top.min(i32::from(y));
                right = right.max(i32::from(x) + 1);
                bottom = bottom.max(i32::from(y) + 1);
            }
        }
        if left >= right || top >= bottom || (previous.is_none() && color[3] == 0) {
            return Ok(false);
        }
        let (old_x, old_y) = origin.map_or((0, 0), |cel| (i32::from(cel.x), i32::from(cel.y)));
        if let Some(image) = previous {
            if color[3] == 0
                && (right <= old_x
                    || bottom <= old_y
                    || left >= old_x + i32::from(image.width())
                    || top >= old_y + i32::from(image.height()))
            {
                return Ok(false);
            }
            left = left.min(old_x);
            top = top.min(old_y);
            right = right.max(old_x + i32::from(image.width()));
            bottom = bottom.max(old_y + i32::from(image.height()));
        }
        let w = u16::try_from(right - left).map_err(|_| Error::ImageTooLarge)?;
        let h = u16::try_from(bottom - top).map_err(|_| Error::ImageTooLarge)?;
        let inside = |x, y| x < self.width && y < self.height;
        let paint = |image: &mut Image| {
            let mut changed = false;
            for &(x, y) in points {
                if inside(x, y) {
                    changed |= image.set_pixel(
                        (i32::from(x) - left) as u16,
                        (i32::from(y) - top) as u16,
                        &native,
                    );
                }
            }
            changed
        };
        let same_bounds = previous.is_some_and(|image| {
            (left, top, w, h) == (old_x, old_y, image.width(), image.height())
        });
        if !same_bounds
            && !points.iter().any(|&(x, y)| {
                inside(x, y)
                    && previous
                        .and_then(|image| {
                            let x = u16::try_from(i32::from(x) - old_x).ok()?;
                            let y = u16::try_from(i32::from(y) - old_y).ok()?;
                            image.pixel(x, y)
                        })
                        .map_or_else(
                            || native.iter().any(|&byte| byte != fill),
                            |pixel| pixel != native,
                        )
            })
        {
            return Ok(false);
        }
        let x = i16::try_from(left).map_err(|_| Error::ImageTooLarge)?;
        let y = i16::try_from(top).map_err(|_| Error::ImageTooLarge)?;
        let grow = |image: &mut Image| {
            if !same_bounds {
                image.grow(w, h, (old_x - left) as u16, (old_y - top) as u16, fill)?;
            }
            Ok(())
        };
        if origin.is_some_and(|cel| matches!(cel.data, CelData::Pixels(_))) {
            let cel = self.frames[usize::from(frame)]
                .cels
                .get_mut(&layer)
                .unwrap();
            let CelData::Pixels(image) = &mut cel.data else {
                unreachable!("an existing pixel cel was just checked");
            };
            grow(image)?;
            cel.x = x;
            cel.y = y;
            return Ok(paint(image));
        }
        let mut image = if let Some(previous) = previous {
            let mut image = previous.clone();
            grow(&mut image)?;
            image
        } else {
            Image::blank(w, h, self.depth, fill)?
        };
        let changed = paint(&mut image);
        if changed {
            let mut cel = Cel::image(image);
            cel.x = x;
            cel.y = y;
            if let Some(old) = origin {
                cel.opacity = old.opacity;
                cel.z = old.z;
                cel.user_data.clone_from(&old.user_data);
            }
            self.frames[usize::from(frame)].cels.insert(layer, cel);
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn successive_stroke_updates_reuse_pixels_and_preserve_undo() {
        let image = Image::blank(16, 16, Depth::Rgba, 0).unwrap();
        let mut history = History::new(Sprite::from_image(image).unwrap());
        let before = history.sprite.clone();
        let color = [5, 10, 20, 255];
        assert!(history.sprite.paint(0, 0, &[(1, 1)], color).unwrap());
        let buffer = history
            .sprite
            .image(0, 0)
            .unwrap()
            .pixel(1, 1)
            .unwrap()
            .as_ptr();
        assert!(history.sprite.paint(0, 0, &[(2, 2)], color).unwrap());
        assert_eq!(
            history
                .sprite
                .image(0, 0)
                .unwrap()
                .pixel(1, 1)
                .unwrap()
                .as_ptr(),
            buffer
        );
        history.record(before, ());
        assert!(history.undo().is_some());
        assert_eq!(
            history.sprite.image(0, 0).unwrap().pixel(1, 1),
            Some([0; 4].as_slice())
        );
        assert!(history.redo().is_some());
        assert_eq!(
            history.sprite.image(0, 0).unwrap().pixel(2, 2),
            Some(color.as_slice())
        );
    }
}
