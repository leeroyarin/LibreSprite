// SPDX-License-Identifier: GPL-2.0-only

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use super::layer_edit::composite_cel;
use crate::{
    BlendMode, Cel, CelData, Depth, Error, Frame, Image, LayerFlag, LayerId, Result, Sprite, Tag,
    TagDirection,
};

enum FrameContent {
    Existing(u16),
    Copy(u16),
    Empty(Frame),
}

impl Sprite {
    pub fn insert_frame(&mut self, index: u16, duration: u16, copy: Option<u16>) -> Result<()> {
        let position = usize::from(index);
        if position > self.frames.len() || self.frames.len() >= usize::from(u16::MAX) {
            return Err(Error::Invalid("invalid insertion point or too many frames"));
        }
        if let Some(source) = copy {
            self.frame(source)
                .ok_or(Error::Invalid("missing source frame"))?;
        } else if duration == 0 {
            return Err(Error::Invalid("frame duration must be at least 1 ms"));
        }
        let mut order = self.existing_frames();
        let content = if let Some(source) = copy {
            FrameContent::Copy(source)
        } else {
            let mut frame = Frame::with_duration(duration);
            if let Some(background) = self.layers.iter().find(|layer| layer.background()) {
                frame
                    .cels
                    .insert(background.id(), self.make_background_cel(None)?);
            }
            FrameContent::Empty(frame)
        };
        order.insert(position, content);
        self.rebuild_frames(order);
        self.adjust_tags_for_insertion(index);
        Ok(())
    }

    pub fn delete_frame_range(&mut self, range: RangeInclusive<u16>) -> Result<()> {
        self.validate_frame_range(&range)?;
        let count = usize::from(*range.end() - *range.start()) + 1;
        if count == self.frames.len() {
            return Err(Error::Invalid("cannot delete the last frame"));
        }
        let mut order = self.existing_frames();
        order.drain(usize::from(*range.start())..=usize::from(*range.end()));
        self.rebuild_frames(order);
        for frame in range.rev() {
            self.adjust_tags_for_removal(frame);
        }
        Ok(())
    }

    pub fn reverse_frame_range(&mut self, range: RangeInclusive<u16>) -> Result<bool> {
        self.validate_frame_range(&range)?;
        if range.start() == range.end() {
            return Ok(false);
        }
        let mut order = self.existing_frames();
        order[usize::from(*range.start())..=usize::from(*range.end())].reverse();
        self.rebuild_frames(order);
        // Tags describe timeline sections. Keep their endpoints while reversing the contents.
        Ok(true)
    }

    /// Moves one frame to its final timeline index, preserving linked cels.
    pub fn move_timeline_frame(&mut self, from: u16, to: u16) -> Result<bool> {
        if self.frame(from).is_none() || self.frame(to).is_none() {
            return Err(Error::Invalid("invalid frame move"));
        }
        if from == to {
            return Ok(false);
        }
        let mut order = self.existing_frames();
        let frame = order.remove(usize::from(from));
        order.insert(usize::from(to), frame);
        self.rebuild_frames(order);
        // LibreSprite adjusts tags with the original insertion boundary.
        self.adjust_tags_for_removal(from);
        self.adjust_tags_for_insertion(to + u16::from(from < to));
        Ok(true)
    }

    fn validate_frame_range(&self, range: &RangeInclusive<u16>) -> Result<()> {
        if range.is_empty() || self.frame(*range.end()).is_none() {
            return Err(Error::Invalid("invalid frame range"));
        }
        Ok(())
    }

    fn existing_frames(&self) -> Vec<FrameContent> {
        (0..self.frames.len() as u16)
            .map(FrameContent::Existing)
            .collect()
    }

    fn rebuild_frames(&mut self, order: Vec<FrameContent>) {
        let baked = self.baked_plain_smart_cels();
        let origins: Vec<_> = order
            .iter()
            .map(|content| match content {
                FrameContent::Existing(frame) => Some(*frame),
                FrameContent::Copy(_) | FrameContent::Empty(_) => None,
            })
            .collect();
        let mut anchors = BTreeMap::new();
        let mut roots = BTreeMap::new();
        let mut palettes = BTreeMap::new();
        let mut previous_palette = &[][..];
        let mut frames = Vec::with_capacity(order.len());
        // Existing links always point backwards, so one forward pass finds every root.
        for (index, frame) in self.frames.iter().enumerate() {
            let index = index as u16;
            for (&layer, cel) in frame.cels() {
                let root = match cel.data {
                    CelData::Pixels(_) | CelData::Tilemap(_) => index,
                    CelData::Link(prior) => roots[&(layer, prior)],
                };
                roots.insert((layer, index), root);
            }
        }
        for (index, content) in order.into_iter().enumerate() {
            let index = index as u16;
            let (old, duplicate) = match content {
                FrameContent::Empty(frame) => {
                    frames.push(frame);
                    continue;
                }
                FrameContent::Existing(old) => (old, false),
                FrameContent::Copy(old) => (old, true),
            };
            let original = &self.frames[usize::from(old)];
            let mut rebuilt = Frame::with_duration(original.duration());
            if !duplicate {
                rebuilt.unknown_chunks = original.unknown_chunks.clone();
            }
            for (&layer, cel) in original.cels() {
                if duplicate && self.layer(layer).is_some_and(crate::Layer::is_smart_object) {
                    continue;
                }
                let root = roots[&(layer, old)];
                let mut cel = cel.clone();
                let keep_link = !duplicate
                    || self
                        .layer(layer)
                        .is_some_and(|info| info.flags().contains(LayerFlag::PreferLinkedCels));
                let earlier = keep_link
                    .then(|| anchors.get(&(layer, root)).copied())
                    .flatten();
                cel.data = if let Some(anchor) = earlier {
                    CelData::Link(anchor)
                } else {
                    if keep_link {
                        anchors.insert((layer, root), index);
                    }
                    self.frames[usize::from(root)].cels[&layer].data.clone()
                };
                rebuilt.cels.insert(layer, cel);
                if let Some(extra) = original.cel_extra(layer) {
                    rebuilt.cel_extras.insert(layer, *extra);
                }
            }
            let palette = self.palette(old);
            if previous_palette != palette {
                palettes.insert(index, palette.to_vec());
            }
            previous_palette = palette;
            frames.push(rebuilt);
        }
        self.frames = frames;
        self.palettes = palettes;
        self.remap_smart_cels(&origins, baked);
    }

    fn adjust_tags_for_insertion(&mut self, frame: u16) {
        for tag in &mut self.tags {
            tag.from += u16::from(frame <= tag.from);
            tag.to += u16::from(frame <= tag.to.saturating_add(1));
        }
    }

    fn adjust_tags_for_removal(&mut self, frame: u16) {
        self.tags.retain_mut(|tag| {
            if frame == tag.from && frame == tag.to {
                return false;
            }
            tag.from -= u16::from(frame < tag.from);
            tag.to -= u16::from(frame <= tag.to);
            true
        });
    }

    pub fn replace_tag(&mut self, index: usize, tag: Tag) -> Result<bool> {
        if self.frame(tag.to()).is_none() {
            return Err(Error::Invalid("tag refers to a missing frame"));
        }
        let current = self
            .tags
            .get_mut(index)
            .ok_or(Error::Invalid("missing animation tag"))?;
        if *current == tag {
            return Ok(false);
        }
        *current = tag;
        Ok(true)
    }

    pub fn remove_tag(&mut self, index: usize) -> Result<()> {
        if index >= self.tags.len() {
            return Err(Error::Invalid("missing animation tag"));
        }
        self.tags.remove(index);
        Ok(())
    }

    /// LibreSprite stores the playback loop as a tag named Loop.
    pub fn set_loop_section(&mut self, range: Option<(u16, u16)>) -> Result<bool> {
        let index = self.tags.iter().position(|tag| tag.name() == "Loop");
        if let Some((from, to)) = range {
            let tag = match index {
                Some(index) => Tag {
                    from,
                    to,
                    ..self.tags[index].clone()
                },
                None => Tag::new("Loop", from, to, TagDirection::Forward, 0, [0; 3])?,
            };
            if from > to {
                return Err(Error::Invalid("invalid loop range"));
            }
            if let Some(index) = index {
                self.replace_tag(index, tag)
            } else {
                self.add_tag(tag)?;
                Ok(true)
            }
        } else if let Some(index) = index {
            self.remove_tag(index)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn copy_timeline_cel(
        &mut self,
        from: (u16, LayerId),
        to: (u16, LayerId),
        linked: bool,
        background_fill: Option<&[u8]>,
    ) -> Result<bool> {
        let smart = |layer| self.layer(layer).is_some_and(crate::Layer::is_smart_object);
        if smart(from.1) || smart(to.1) {
            if self.frame(from.0).is_none()
                || self.layer(from.1).is_none()
                || self.layer(to.1).is_none()
            {
                return Err(Error::Invalid("invalid Smart Object cel copy"));
            }
            return self.extend_smart_copy_destination(to.0);
        }
        self.validate_cel_slot(to)?;
        if from == to {
            return Ok(false);
        }
        self.copy_timeline_pixels(from, to, linked, background_fill)
    }

    fn extend_smart_copy_destination(&mut self, to: u16) -> Result<bool> {
        let count = self.frames.len();
        if usize::from(to) < count {
            return Ok(false);
        }
        if to == u16::MAX {
            return Err(Error::Invalid("too many frames"));
        }
        let duration = self.frames.last().map_or(100, Frame::duration);
        let mut empty = Frame::with_duration(duration);
        if let Some(background) = self.layers.iter().find(|layer| layer.background()) {
            empty
                .cels
                .insert(background.id(), self.make_background_cel(None)?);
        }
        let mut order = self.existing_frames();
        order.extend((count..=usize::from(to)).map(|_| FrameContent::Empty(empty.clone())));
        self.rebuild_frames(order);
        for frame in count as u16..=to {
            self.adjust_tags_for_insertion(frame);
        }
        Ok(true)
    }

    fn copy_timeline_pixels(
        &mut self,
        from: (u16, LayerId),
        to: (u16, LayerId),
        linked: bool,
        background_fill: Option<&[u8]>,
    ) -> Result<bool> {
        let mut incoming = self
            .cel(from.0, from.1)
            .ok_or(Error::Invalid("missing source cel"))?
            .clone();
        let extra = self.cel_extra(from.0, from.1).copied();
        if linked {
            if from.1 != to.1 || from.0 >= to.0 {
                return Err(Error::Invalid(
                    "linked cels need an earlier frame on the same layer",
                ));
            }
            incoming.data = CelData::Link(from.0);
            return Ok(self.insert_timeline_cel(to, incoming));
        }
        if self.layer(from.1).is_some_and(crate::Layer::is_tilemap) {
            if !self.layer(to.1).is_some_and(crate::Layer::is_tilemap) {
                return Err(Error::Invalid("tilemap cel requires a tilemap layer"));
            }
            let source = self
                .tilemap(from.0, from.1)
                .ok_or(Error::Invalid("missing source tilemap"))?;
            incoming.data = CelData::Tilemap(source.clone());
            return Ok(self.insert_timeline_cel(to, incoming));
        }
        let source = self
            .image(from.0, from.1)
            .ok_or(Error::Invalid("missing source pixels"))?;
        incoming.data = CelData::Pixels(source.clone());
        let from_background = self.layer(from.1).is_some_and(crate::Layer::background);
        let to_background = self.layer(to.1).is_some_and(crate::Layer::background);
        let mut changed = self.put_timeline_cel(to, incoming, from_background, background_fill)?;
        if !to_background && self.cel_extra(to.0, to.1).copied() != extra {
            self.set_cel_extra(to.0, to.1, extra)?;
            changed = true;
        }
        Ok(changed)
    }

    /// Puts an unlinked copy of a cel at `to`. The cel may come from another
    /// sprite, but its pixels must be in this sprite's format. On a
    /// background layer the pixels are drawn over the background fill, and
    /// replace it if they come from a background layer too.
    pub fn put_timeline_cel(
        &mut self,
        to: (u16, LayerId),
        cel: Cel,
        from_background: bool,
        background_fill: Option<&[u8]>,
    ) -> Result<bool> {
        self.validate_cel_slot(to)?;
        if self.layer(to.1).is_some_and(crate::Layer::is_tilemap) {
            if !matches!(cel.data, CelData::Tilemap(_)) {
                return Err(Error::Invalid("tilemap cel requires a tilemap layer"));
            }
            return Ok(self.insert_timeline_cel(to, cel));
        }
        let CelData::Pixels(source) = &cel.data else {
            return Err(Error::Invalid("a copied cel needs its own pixels"));
        };
        if source.depth() != self.depth {
            return Err(Error::Invalid("cel depth differs from the sprite depth"));
        }
        let incoming = if self.layer(to.1).is_some_and(crate::Layer::background) {
            let background = self.make_background_cel(background_fill)?;
            let CelData::Pixels(mut fill) = background.data else {
                unreachable!("background pixels")
            };
            let position = (i32::from(cel.x), i32::from(cel.y));
            if from_background {
                fill.blit(source, position.0, position.1)?;
            } else {
                fill = composite_cel(
                    fill,
                    source,
                    position,
                    255,
                    BlendMode::Normal,
                    self.transparent,
                )?;
            }
            Cel::image(fill)
        } else {
            cel
        };
        Ok(self.insert_timeline_cel(to, incoming))
    }

    fn insert_timeline_cel(&mut self, to: (u16, LayerId), incoming: Cel) -> bool {
        if self.cel(to.0, to.1) == Some(&incoming) && self.cel_extra(to.0, to.1).is_none() {
            return false;
        }
        // Replacing a link with another link must not alter the cels that used its former pixels.
        self.detach_cel_dependents(to);
        let frame = &mut self.frames[usize::from(to.0)];
        frame.cels.insert(to.1, incoming);
        frame.cel_extras.remove(&to.1);
        true
    }

    pub fn move_timeline_cel(
        &mut self,
        from: (u16, LayerId),
        to: (u16, LayerId),
        background_fill: Option<&[u8]>,
    ) -> Result<bool> {
        self.validate_cel_slot(from)?;
        self.validate_cel_slot(to)?;
        if from == to {
            return Ok(false);
        }
        if self.cel(from.0, from.1).is_none() {
            return Err(Error::Invalid("missing source cel"));
        }
        let replacement = self.cleared_cel(from, background_fill)?;
        self.copy_timeline_pixels(from, to, false, background_fill)?;
        self.replace_cleared_cel(from, replacement);
        Ok(true)
    }

    pub fn unlink_timeline_cel(&mut self, at: (u16, LayerId)) -> Result<bool> {
        self.validate_cel_slot(at)?;
        let Some(cel) = self.cel(at.0, at.1) else {
            return Ok(false);
        };
        let CelData::Link(_) = cel.data else {
            return Ok(false);
        };
        let data = if self.layer(at.1).is_some_and(crate::Layer::is_tilemap) {
            CelData::Tilemap(
                self.tilemap(at.0, at.1)
                    .ok_or(Error::Invalid("missing linked tilemap"))?
                    .clone(),
            )
        } else {
            CelData::Pixels(
                self.image(at.0, at.1)
                    .ok_or(Error::Invalid("missing linked pixels"))?
                    .clone(),
            )
        };
        self.detach_cel_dependents(at);
        self.frames[usize::from(at.0)]
            .cels
            .get_mut(&at.1)
            .expect("cel exists")
            .data = data;
        Ok(true)
    }

    pub fn clear_timeline_cel(
        &mut self,
        at: (u16, LayerId),
        background_fill: Option<&[u8]>,
    ) -> Result<bool> {
        self.validate_cel_slot(at)?;
        let replacement = self.cleared_cel(at, background_fill)?;
        if self.cel(at.0, at.1) == replacement.as_ref() {
            return Ok(false);
        }
        self.replace_cleared_cel(at, replacement);
        Ok(true)
    }

    fn validate_cel_slot(&self, (frame, layer): (u16, LayerId)) -> Result<()> {
        if self.frame(frame).is_none() {
            return Err(Error::Invalid("missing frame"));
        }
        if self
            .layer(layer)
            .is_none_or(|info| info.is_group() || !self.layer_effectively_editable(layer))
        {
            return Err(Error::Invalid("choose an editable image layer"));
        }
        Ok(())
    }

    fn cleared_cel(&self, at: (u16, LayerId), fill: Option<&[u8]>) -> Result<Option<Cel>> {
        if !self
            .layer(at.1)
            .is_some_and(|layer| layer.background() && !layer.is_tilemap())
        {
            return Ok(None);
        }
        self.make_background_cel(fill).map(Some)
    }

    fn make_background_cel(&self, fill: Option<&[u8]>) -> Result<Cel> {
        let indexed = [self.transparent];
        let default = match self.depth {
            Depth::Rgba => [0, 0, 0, 255].as_slice(),
            Depth::Grayscale => [0, 255].as_slice(),
            Depth::Indexed => indexed.as_slice(),
        };
        let fill = fill.unwrap_or(default);
        if fill.len() != self.depth.channels()
            || (self.depth != Depth::Indexed && fill.last() != Some(&255))
        {
            return Err(Error::Invalid(
                "background color must be opaque and match sprite depth",
            ));
        }
        let mut image = Image::blank(self.width, self.height, self.depth, 0)?;
        image.fill_pixel(fill);
        Ok(Cel::image(image))
    }

    fn replace_cleared_cel(&mut self, at: (u16, LayerId), cel: Option<Cel>) {
        self.detach_cel_dependents(at);
        // A cleared Smart Object slot stays empty through later syncs.
        if let Some(object) = self
            .layers
            .iter_mut()
            .find(|layer| layer.id() == at.1)
            .and_then(crate::Layer::smart_object_data_mut)
        {
            object.set_had_cels(true);
        }
        let frame = &mut self.frames[usize::from(at.0)];
        frame.cel_extras.remove(&at.1);
        if let Some(cel) = cel {
            frame.cels.insert(at.1, cel);
        } else {
            frame.cels.remove(&at.1);
        }
    }

    fn detach_cel_dependents(&mut self, (frame, layer): (u16, LayerId)) {
        let Some(cel) = self.cel(frame, layer) else {
            return;
        };
        let (mut anchor, root_data) = match &cel.data {
            CelData::Link(prior) => (Some(*prior), None),
            CelData::Pixels(image) => (None, Some(CelData::Pixels(image.clone()))),
            CelData::Tilemap(map) => (None, Some(CelData::Tilemap(map.clone()))),
        };
        for (index, later) in self
            .frames
            .iter_mut()
            .enumerate()
            .skip(usize::from(frame) + 1)
        {
            if let Some(cel) = later.cels.get_mut(&layer)
                && matches!(cel.data, CelData::Link(target) if target == frame)
            {
                if let Some(anchor) = anchor {
                    cel.data = CelData::Link(anchor);
                } else if let Some(data) = &root_data {
                    cel.data = data.clone();
                    anchor = Some(index as u16);
                }
            }
        }
    }
}
