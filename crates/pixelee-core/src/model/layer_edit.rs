// SPDX-License-Identifier: GPL-2.0-only

use crate::smart_object::{
    BACKGROUND_REFUSED, FLATTEN_REFUSED, MERGE_REFUSED, protected_layer as protected,
};
use crate::{
    BlendMode, Cel, CelData, Depth, Error, Image, Layer, LayerFlag, LayerId, Rect, Result, Sprite,
    blend,
};

impl Sprite {
    /// Inserts above a sibling, or at the top of the root when no sibling is given.
    pub fn insert_layer_after(
        &mut self,
        mut layer: Layer,
        sibling: Option<LayerId>,
    ) -> Result<LayerId> {
        if layer.background() {
            return Err(Error::Invalid("use background conversion"));
        }
        let (position, level) = if let Some(sibling) = sibling {
            let index = self.layer_position(sibling)?;
            (self.layer_subtree_end(index), self.layers[index].level())
        } else {
            (self.layers.len(), 0)
        };
        layer.id = self.reserve_layer_ids(1)?;
        layer.set_level(level);
        let id = layer.id();
        self.layers.insert(position, layer);
        Ok(id)
    }

    /// Inserts a layer tree, listed bottom to top with levels relative to its
    /// root, above a sibling or at the top of the root. Returns the new IDs in
    /// the same order.
    pub fn insert_layer_tree_after(
        &mut self,
        tree: Vec<(Layer, u16)>,
        sibling: Option<LayerId>,
    ) -> Result<Vec<LayerId>> {
        if tree.is_empty() {
            return Err(Error::Invalid("invalid layer tree"));
        }
        let mut previous: Option<(u16, bool)> = None;
        for (layer, level) in &tree {
            let limit = previous.map_or(0, |(level, group)| level + u16::from(group));
            if *level > limit || (previous.is_some() && *level == 0) || layer.background() {
                return Err(Error::Invalid("invalid layer tree"));
            }
            previous = Some((*level, layer.is_group()));
        }
        let (position, base) = if let Some(sibling) = sibling {
            let index = self.layer_position(sibling)?;
            (self.layer_subtree_end(index), self.layers[index].level())
        } else {
            (self.layers.len(), 0)
        };
        let mut levels = Vec::with_capacity(tree.len());
        for (_, level) in &tree {
            levels.push(
                base.checked_add(*level)
                    .ok_or(Error::Invalid("layer hierarchy is too deep"))?,
            );
        }
        let first = self.reserve_layer_ids(tree.len())?;
        let mut ids = Vec::with_capacity(tree.len());
        let inserted: Vec<Layer> = tree
            .into_iter()
            .zip(levels)
            .enumerate()
            .map(|(offset, ((mut layer, _), level))| {
                layer.id = LayerId(first.0 + offset as u32);
                layer.set_level(level);
                ids.push(layer.id());
                layer
            })
            .collect();
        self.layers.splice(position..position, inserted);
        Ok(ids)
    }

    fn reserve_layer_ids(&mut self, count: usize) -> Result<LayerId> {
        let next = u32::try_from(count)
            .ok()
            .and_then(|count| self.next_layer.checked_add(count))
            .ok_or(Error::Invalid("too many layers"))?;
        let first = LayerId(self.next_layer);
        self.next_layer = next;
        Ok(first)
    }

    pub fn duplicate_layer(&mut self, layer: LayerId) -> Result<LayerId> {
        let start = self.layer_position(layer)?;
        let end = self.layer_subtree_end(start);
        let mut copies = self.layers[start..end].to_vec();
        let first = self.reserve_layer_ids(copies.len())?;
        let name = format!("{} Copy", copies[0].name());
        copies[0].set_name(name);
        for (offset, copy) in copies.iter_mut().enumerate() {
            let original = copy.id();
            copy.id = LayerId(first.0 + offset as u32);
            // A copy is a new layer, so it gets its own UUID when saved.
            copy.set_uuid(None);
            if copy.background() {
                copy.set_flag(LayerFlag::Background, false);
                copy.set_flag(LayerFlag::LockMovement, false);
            }
            for frame in &mut self.frames {
                if let Some(cel) = frame.cels.get(&original).cloned() {
                    frame.cels.insert(copy.id(), cel);
                }
                if let Some(extra) = frame.cel_extras.get(&original).copied() {
                    frame.cel_extras.insert(copy.id(), extra);
                }
            }
        }
        self.layers.splice(end..end, copies);
        Ok(first)
    }

    pub fn delete_layer(&mut self, layer: LayerId) -> Result<()> {
        let start = self.layer_position(layer)?;
        if !self.layers[start].editable() {
            return Err(Error::Invalid("layer is locked"));
        }
        if self.layer_subtree_end(start) - start == self.layers.len() {
            return Err(Error::Invalid("cannot delete the last layer"));
        }
        self.remove_layer(layer)
    }

    /// Moves a subtree before a sibling or to the end of its new parent.
    pub fn restack_layer(
        &mut self,
        layer: LayerId,
        parent: Option<LayerId>,
        before: Option<LayerId>,
    ) -> Result<bool> {
        let start = self.layer_position(layer)?;
        let end = self.layer_subtree_end(start);
        let moving = &self.layers[start];
        if moving.background() || moving.flags().contains(LayerFlag::LockMovement) {
            return Err(Error::Invalid("layer movement is locked"));
        }
        let parent = parent.map(|id| self.layer_position(id)).transpose()?;
        let level = if let Some(index) = parent {
            let group = &self.layers[index];
            if !group.is_group() || (start..end).contains(&index) {
                return Err(Error::Invalid("invalid destination group"));
            }
            group
                .level()
                .checked_add(1)
                .ok_or(Error::Invalid("layer hierarchy is too deep"))?
        } else {
            0
        };
        let position = if let Some(before) = before {
            let index = self.layer_position(before)?;
            if self.layer_parent(index) != parent || self.layers[index].background() {
                return Err(Error::Invalid("invalid destination sibling"));
            }
            index
        } else {
            parent.map_or(self.layers.len(), |index| self.layer_subtree_end(index))
        };
        let difference = i32::from(level) - i32::from(moving.level());
        if difference == 0 && (position == start || position == end) {
            return Ok(false);
        }
        if self.layers[start..end]
            .iter()
            .any(|layer| u16::try_from(i32::from(layer.level()) + difference).is_err())
        {
            return Err(Error::Invalid("layer hierarchy is too deep"));
        }
        let mut moved: Vec<_> = self.layers.drain(start..end).collect();
        for item in &mut moved {
            item.set_level((i32::from(item.level()) + difference) as u16);
        }
        let position = if position >= end {
            position - moved.len()
        } else {
            position
        };
        self.layers.splice(position..position, moved);
        Ok(true)
    }

    pub fn merge_layer_down(&mut self, source: LayerId) -> Result<LayerId> {
        let at = self.layer_position(source)?;
        let src_layer = &self.layers[at];
        let parent = self.layer_parent(at);
        let below = (parent.map_or(0, |index| index + 1)..at)
            .rev()
            .find(|&index| self.layers[index].level() == src_layer.level())
            .ok_or(Error::Invalid("no layer below"))?;
        let dst_layer = &self.layers[below];
        if src_layer.is_group()
            || dst_layer.is_group()
            || src_layer.is_tilemap()
            || dst_layer.is_tilemap()
            || src_layer.background()
        {
            return Err(Error::Invalid("merge down needs neighboring image layers"));
        }
        if [src_layer, dst_layer].iter().any(|layer| protected(layer)) {
            return Err(Error::Invalid(MERGE_REFUSED));
        }
        let dest = dst_layer.id();
        let mut merged = Vec::with_capacity(self.frames.len());
        for frame in 0..self.frames.len() as u16 {
            let src = self.cel_image_data(frame, source);
            let dst = self.cel_image_data(frame, dest);
            let cel = match (dst, src) {
                (None, None) => None,
                (Some((cel, image)), None) => Some(with_image(cel.clone(), image.clone())),
                (None, Some((cel, image))) => {
                    let mut copied = Cel::image(image.clone());
                    copied.x = cel.x;
                    copied.y = cel.y;
                    copied.opacity = self.source_opacity(src_layer, cel);
                    Some(copied)
                }
                (Some((dst_cel, dst_image)), Some((src_cel, src_image))) => {
                    let bounds = if dst_layer.background() {
                        Rect {
                            x: 0,
                            y: 0,
                            w: self.width,
                            h: self.height,
                        }
                    } else {
                        union_bounds(
                            cel_bounds(dst_cel, dst_image),
                            cel_bounds(src_cel, src_image),
                        )?
                    };
                    let result = dst_image.crop(
                        Rect {
                            x: bounds.x - i32::from(dst_cel.x),
                            y: bounds.y - i32::from(dst_cel.y),
                            ..bounds
                        },
                        if self.depth == Depth::Indexed {
                            self.transparent
                        } else {
                            0
                        },
                    )?;
                    let result = composite_cel(
                        result,
                        src_image,
                        (
                            i32::from(src_cel.x) - bounds.x,
                            i32::from(src_cel.y) - bounds.y,
                        ),
                        self.source_opacity(src_layer, src_cel),
                        src_layer.blend(),
                        self.transparent,
                    )?;
                    let mut cel = with_image(dst_cel.clone(), result);
                    cel.x = bounds.x as i16;
                    cel.y = bounds.y as i16;
                    Some(cel)
                }
            };
            merged.push(cel);
        }
        for (frame, replacement) in self.frames.iter_mut().zip(merged) {
            if let Some(cel) = replacement {
                frame.cels.insert(dest, cel);
                frame.cel_extras.remove(&dest);
            }
        }
        self.remove_layer(source)?;
        Ok(dest)
    }

    pub fn flatten_layers(&mut self) -> Result<LayerId> {
        if self.layers.iter().any(Layer::is_smart_object) {
            return Err(Error::Invalid(FLATTEN_REFUSED));
        }
        let background = self
            .layers
            .first()
            .filter(|layer| layer.background() && layer.visible())
            .map(Layer::id);
        let mut flattened = Vec::with_capacity(self.frames.len());
        for frame in 0..self.frames.len() as u16 {
            let image = match self.depth {
                Depth::Indexed => self.render_indexed(frame, None, false)?,
                depth => native_from_rgba(self.render(frame, None, false)?, depth)?,
            };
            flattened.push(Cel::image(image));
        }
        let layer = if let Some(id) = background {
            self.layers.truncate(1);
            id
        } else {
            let id = self.reserve_layer_ids(1)?;
            let mut layer = Layer::image("Flattened");
            layer.id = id;
            self.layers = vec![layer];
            id
        };
        for (frame, cel) in self.frames.iter_mut().zip(flattened) {
            frame.cels.clear();
            frame.cel_extras.clear();
            frame.cels.insert(layer, cel);
        }
        Ok(layer)
    }

    pub fn convert_to_background(&mut self, layer: LayerId, fill: &[u8]) -> Result<()> {
        let at = self.layer_position(layer)?;
        let info = &self.layers[at];
        if protected(info) {
            return Err(Error::Invalid(BACKGROUND_REFUSED));
        }
        if info.is_group() || info.is_tilemap() || !info.editable() || !info.visible() {
            return Err(Error::Invalid(
                "background conversion needs a visible editable image layer",
            ));
        }
        if self.layers.iter().any(Layer::background) {
            return Err(Error::Invalid("sprite already has a background layer"));
        }
        if fill.len() != self.depth.channels()
            || (self.depth != Depth::Indexed && fill.last() != Some(&255))
        {
            return Err(Error::Invalid(
                "background color must be opaque and match sprite depth",
            ));
        }
        let mut cels = Vec::with_capacity(self.frames.len());
        for frame in 0..self.frames.len() as u16 {
            let mut image = Image::blank(self.width, self.height, self.depth, 0)?;
            image.fill_pixel(fill);
            let mut cel = if let Some((cel, source)) = self.cel_image_data(frame, layer) {
                let result = composite_cel(
                    image,
                    source,
                    (i32::from(cel.x), i32::from(cel.y)),
                    cel.opacity,
                    info.blend(),
                    self.transparent,
                )?;
                with_image(cel.clone(), result)
            } else {
                Cel::image(image)
            };
            cel.x = 0;
            cel.y = 0;
            cel.z = 0;
            cel.opacity = 255;
            cels.push(cel);
        }
        let mut background = self.layers.remove(at);
        background.set_level(0);
        background.set_name("Background");
        background.set_flag(LayerFlag::Background, true);
        background.set_flag(LayerFlag::LockMovement, true);
        self.layers.insert(0, background);
        for (frame, cel) in self.frames.iter_mut().zip(cels) {
            frame.cels.insert(layer, cel);
            frame.cel_extras.remove(&layer);
        }
        Ok(())
    }

    pub fn convert_from_background(&mut self, layer: LayerId) -> Result<()> {
        if !self.layer(layer).is_some_and(Layer::background) {
            return Err(Error::Invalid("layer is not a background"));
        }
        self.edit_layer(layer, |layer| {
            layer.set_flag(LayerFlag::Background, false);
            layer.set_flag(LayerFlag::LockMovement, false);
            layer.set_name("Layer 0");
        })
    }

    fn cel_image_data(&self, frame: u16, layer: LayerId) -> Option<(&Cel, &Image)> {
        Some((self.cel(frame, layer)?, self.image(frame, layer)?))
    }

    fn source_opacity(&self, layer: &Layer, cel: &Cel) -> u8 {
        blend::multiply(
            cel.opacity.into(),
            self.effective_layer_opacity(layer).into(),
        ) as u8
    }
}

fn with_image(mut cel: Cel, image: Image) -> Cel {
    cel.data = CelData::Pixels(image);
    cel
}

fn cel_bounds(cel: &Cel, image: &Image) -> Rect {
    Rect {
        x: cel.x.into(),
        y: cel.y.into(),
        w: image.width(),
        h: image.height(),
    }
}

fn union_bounds(a: Rect, b: Rect) -> Result<Rect> {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    let right = (a.x + i32::from(a.w)).max(b.x + i32::from(b.w));
    let bottom = (a.y + i32::from(a.h)).max(b.y + i32::from(b.h));
    Ok(Rect {
        x,
        y,
        w: u16::try_from(right - x).map_err(|_| Error::ImageTooLarge)?,
        h: u16::try_from(bottom - y).map_err(|_| Error::ImageTooLarge)?,
    })
}

pub(super) fn composite_cel(
    mut output: Image,
    source: &Image,
    (x, y): (i32, i32),
    opacity: u8,
    mode: BlendMode,
    transparent: u8,
) -> Result<Image> {
    if output.depth() == Depth::Indexed {
        output.blit_indices(source, x, y, transparent, false);
        return Ok(output);
    }
    let depth = output.depth();
    if depth == Depth::Grayscale {
        let bytes = output
            .to_bytes()
            .chunks_exact(2)
            .flat_map(|px| [px[0], px[0], px[0], px[1]])
            .collect();
        output = Image::from_bytes(output.width(), output.height(), Depth::Rgba, bytes)?;
    }
    output.composite(source, x, y, |dst, pixel| {
        let src = if depth == Depth::Grayscale {
            [pixel[0], pixel[0], pixel[0], pixel[1]]
        } else {
            pixel.try_into().expect("RGBA source")
        };
        blend::rgba(dst, src, opacity, mode)
    });
    native_from_rgba(output, depth)
}

fn native_from_rgba(image: Image, depth: Depth) -> Result<Image> {
    if depth == Depth::Rgba {
        return Ok(image);
    }
    let bytes = image
        .to_bytes()
        .chunks_exact(4)
        .flat_map(|px| [px[0], px[3]])
        .collect();
    Image::from_bytes(image.width(), image.height(), depth, bytes)
}
