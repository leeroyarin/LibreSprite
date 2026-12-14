// SPDX-License-Identifier: GPL-2.0-only

//! Moving layers into a new Smart Object source and back out of one.

use super::{Quality, Transform, render_transformed, transformed_bounds};
use crate::convert::IndexedPalette;
use crate::{Cel, CelData, Error, Image, Layer, LayerFlag, LayerId, Result, Sprite};

impl Sprite {
    /// `layers` without those inside another listed group, from bottom to top.
    pub fn layer_roots(&self, layers: &[LayerId]) -> Result<Vec<LayerId>> {
        let mut positions = layers
            .iter()
            .map(|&id| self.layer_position(id))
            .collect::<Result<Vec<_>>>()?;
        positions.sort_unstable();
        positions.dedup();
        let nested = |at: usize| {
            let mut parent = self.layer_parent(at);
            while let Some(index) = parent {
                if positions.binary_search(&index).is_ok() {
                    return true;
                }
                parent = self.layer_parent(index);
            }
            false
        };
        Ok(positions
            .iter()
            .filter(|&&at| !nested(at))
            .map(|&at| self.layers[at].id())
            .collect())
    }

    /// A new sprite holding `layers` with their descendants, cels and links,
    /// and this sprite's canvas, colour mode, palettes, frames, durations,
    /// tags and user data. Only the bottom layer keeps a Background flag.
    pub fn layers_as_source(&self, layers: &[LayerId]) -> Result<Sprite> {
        let roots = self.layer_roots(layers)?;
        if roots.is_empty() {
            return Err(Error::Invalid("no layers to convert"));
        }
        let mut source = Sprite::empty(self.width, self.height, self.depth)?;
        source.transparent = self.transparent;
        source.set_pixel_ratio(self.pixel_ratio());
        source.set_grid(self.grid());
        source.layer_opacity_valid = self.layer_opacity_valid;
        source.group_opacity_valid = self.group_opacity_valid;
        source.user_data = self.user_data.clone();
        source.palettes = self.palettes.clone();
        source.color_profile = self.color_profile.clone();
        for frame in &self.frames {
            source.append_frame(frame.duration)?;
        }
        for tag in &self.tags {
            source.add_tag(tag.clone())?;
        }
        for root in roots {
            let start = self.layer_position(root)?;
            let end = self.layer_subtree_end(start);
            let base = self.layers[start].level();
            for layer in &self.layers[start..end] {
                let mut copy = layer.clone();
                if copy.background() && !source.layers.is_empty() {
                    copy.set_flag(LayerFlag::Background, false);
                    copy.set_flag(LayerFlag::LockMovement, false);
                }
                let id = source.add_layer(copy, layer.level() - base)?;
                for (index, frame) in self.frames.iter().enumerate() {
                    if let Some(cel) = frame.cels.get(&layer.id()) {
                        source.frames[index].cels.insert(id, cel.clone());
                    }
                }
            }
        }
        Ok(source)
    }

    /// Replaces Smart Object `layer` with a group holding `source`'s layer
    /// tree, and returns the group. Each host frame that shows the object
    /// gets the source frame it showed, drawn through that frame's transform
    /// in this sprite's colour mode, so the picture does not change. Frames
    /// that show the same source cel the same way are linked. The group keeps
    /// the layer's name, flags and user data, but no Smart Object data.
    pub fn unpack_smart_object(&mut self, layer: LayerId, source: &Sprite) -> Result<LayerId> {
        let at = self.layer_position(layer)?;
        let smart = &self.layers[at];
        let object = smart
            .smart_object_data()
            .ok_or(Error::Invalid("Layer is not a smart object"))?
            .clone();
        let mut group = Layer::group(smart.name());
        let mut flags = smart.flags();
        flags.set(LayerFlag::SmartObject, false);
        group.set_flags(flags);
        group.set_user_data(smart.user_data().clone());
        let mut tree = vec![(group, 0)];
        for item in source.layers() {
            let mut copy = if item.is_group() {
                Layer::group(item.name())
            } else {
                Layer::image(item.name())
            };
            let mut flags = item.flags();
            flags.set(LayerFlag::SmartObject, false);
            flags.set(LayerFlag::Background, false);
            copy.set_flags(flags);
            copy.set_user_data(item.user_data().clone());
            copy.set_blend(item.blend());
            copy.set_opacity(item.opacity());
            let level = item
                .level()
                .checked_add(1)
                .ok_or(Error::Invalid("layer hierarchy is too deep"))?;
            tree.push((copy, level));
        }
        let shown: Vec<(u16, u16, Transform)> = (0..self.frames.len() as u16)
            .filter(|&frame| self.cel(frame, layer).is_some())
            .filter_map(|frame| {
                let mapped = object.map_frame(frame, source)?;
                Some((frame, mapped, object.frame_transform(frame)))
            })
            .collect();
        let mut cels = Vec::new();
        for (index, item) in source.layers().iter().enumerate() {
            if item.is_group() {
                continue;
            }
            // Each drawn cel, by source image frame, cel position and transform.
            let mut drawn: Vec<(u16, i16, i16, Transform, u16)> = Vec::new();
            for &(frame, mapped, transform) in &shown {
                let (Some(cel), Some(image_frame)) = (
                    source.cel(mapped, item.id()),
                    source.image_frame(mapped, item.id()),
                ) else {
                    continue;
                };
                let same = drawn.iter().find(|entry| {
                    (entry.0, entry.1, entry.2, entry.3) == (image_frame, cel.x, cel.y, transform)
                });
                let placed = if let Some(&(.., earlier)) = same {
                    let mut linked = cels
                        .iter()
                        .find(|(at, target, _)| *at == earlier && *target == index)
                        .map(|(.., cel)| Cel::clone(cel))
                        .expect("linked frame was drawn");
                    linked.data = CelData::Link(earlier);
                    linked
                } else {
                    let image = source
                        .image(image_frame, item.id())
                        .expect("cel frame has pixels");
                    let image = self.import_cel_image(
                        frame,
                        image,
                        IndexedPalette {
                            palette: source.palette(mapped),
                            transparent: source.transparent,
                            background: false,
                        },
                    )?;
                    let Some((image, x, y)) =
                        self.draw_unpacked(source, &image, cel, &transform)?
                    else {
                        continue;
                    };
                    drawn.push((image_frame, cel.x, cel.y, transform, frame));
                    Cel {
                        x,
                        y,
                        z: cel.z,
                        opacity: cel.opacity,
                        data: CelData::Pixels(image),
                        user_data: cel.user_data.clone(),
                    }
                };
                cels.push((frame, index, placed));
            }
        }
        let ids = self.insert_layer_tree_after(tree, Some(layer))?;
        self.remove_layer(layer)?;
        for (frame, index, cel) in cels {
            self.frames[usize::from(frame)]
                .cels
                .insert(ids[index + 1], cel);
        }
        Ok(ids[0])
    }

    /// One source cel drawn where the Smart Object shows it: moved by the
    /// position alone when nothing else changes, otherwise drawn on the
    /// source canvas and rendered through the transform.
    fn draw_unpacked(
        &self,
        source: &Sprite,
        image: &Image,
        cel: &Cel,
        transform: &Transform,
    ) -> Result<Option<(Image, i16, i16)>> {
        let frame = transform.frame;
        let position = |x: i32, y: i32| -> Result<(i16, i16)> {
            let x = i16::try_from(x).map_err(|_| Error::Invalid("cel position is out of range"))?;
            let y = i16::try_from(y).map_err(|_| Error::Invalid("cel position is out of range"))?;
            Ok((x, y))
        };
        if frame.scale == (1.0, 1.0) && frame.angle == 0.0 && !frame.flip_h && !frame.flip_v {
            let Some(bounds) = transformed_bounds(source.width, source.height, transform)? else {
                return Ok(None);
            };
            let (x, y) = position(i32::from(cel.x) + bounds.x, i32::from(cel.y) + bounds.y)?;
            return Ok(Some((image.clone(), x, y)));
        }
        let mut canvas = Image::blank(source.width, source.height, self.depth, self.transparent)?;
        canvas.blit(image, i32::from(cel.x), i32::from(cel.y))?;
        let Some(rendered) = render_transformed(
            &canvas,
            transform,
            Quality::RotSprite,
            u32::from(self.transparent),
        )?
        else {
            return Ok(None);
        };
        let (x, y) = position(rendered.x, rendered.y)?;
        Ok(Some((rendered.image, x, y)))
    }
}
