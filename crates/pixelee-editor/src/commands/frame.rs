// SPDX-License-Identifier: GPL-2.0-only

use std::ops::RangeInclusive;

use pixelee_codecs::{Error, Project, Result};
use pixelee_core::convert::IndexedPalette;
use pixelee_core::quantize::{ColorModeOptions, convert_pixel_format_with};
use pixelee_core::{Cel, Depth, Layer, LayerId, Sprite, Tag, UserData};

use crate::{Edit, Region, Session};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CelAddress {
    pub frame: u16,
    pub layer: LayerId,
}

impl CelAddress {
    fn slot(self) -> (u16, LayerId) {
        (self.frame, self.layer)
    }
}

/// Destination for a native file drop onto the timeline.
pub enum TimelineImport {
    Cels(CelAddress),
    Frames(CelAddress),
    Layers(CelAddress),
}

pub enum FrameCommand {
    Import {
        target: TimelineImport,
        files: Vec<(String, Project)>,
    },
    Insert {
        at: u16,
        duration: u16,
    },
    Duplicate {
        source: u16,
        at: u16,
    },
    Remove(RangeInclusive<u16>),
    Move {
        from: u16,
        to: u16,
    },
    Reverse(RangeInclusive<u16>),
    Duration {
        frames: RangeInclusive<u16>,
        duration: u16,
    },
    CopyCel {
        from: CelAddress,
        to: CelAddress,
        background_fill: Option<Vec<u8>>,
    },
    MoveCel {
        from: CelAddress,
        to: CelAddress,
        background_fill: Option<Vec<u8>>,
    },
    LinkCel {
        from: CelAddress,
        to: CelAddress,
    },
    UnlinkCel(CelAddress),
    ClearCel {
        at: CelAddress,
        background_fill: Option<Vec<u8>>,
    },
    CelProperties {
        at: CelAddress,
        position: (i16, i16),
        z: i16,
        opacity: u8,
        user_data: UserData,
    },
    AddTag(Tag),
    EditTag {
        index: usize,
        tag: Tag,
    },
    DeleteTag(usize),
    Loop(Option<(u16, u16)>),
}

impl Session {
    /// Executes a timeline edit and returns the cursor hint for frame creation.
    pub fn edit_frame(&mut self, command: FrameCommand) -> Result<(Option<Edit>, Option<u16>)> {
        let mut selected = None;
        let edit = self.apply(|sprite| {
            let region = match command {
                FrameCommand::Import { target, files } => {
                    if files.is_empty() {
                        return Ok(None);
                    }
                    selected = Some(import_timeline(sprite, target, files)?);
                    Region::Document
                }
                FrameCommand::Insert { at, duration } => {
                    sprite.insert_frame(at, duration, None)?;
                    selected = Some(at);
                    Region::Document
                }
                FrameCommand::Duplicate { source, at } => {
                    sprite.insert_frame(at, 0, Some(source))?;
                    selected = Some(at);
                    Region::Document
                }
                FrameCommand::Remove(frames) => {
                    let first = *frames.start();
                    sprite.delete_frame_range(frames)?;
                    selected = Some(first.min((sprite.frames().len() - 1) as u16));
                    Region::Document
                }
                FrameCommand::Move { from, to } => {
                    if !sprite.move_timeline_frame(from, to)? {
                        return Ok(None);
                    }
                    selected = Some(to);
                    Region::Document
                }
                FrameCommand::Reverse(frames) => {
                    if !sprite.reverse_frame_range(frames)? {
                        return Ok(None);
                    }
                    Region::Document
                }
                FrameCommand::Duration { frames, duration } => {
                    if duration == 0 || frames.is_empty() || sprite.frame(*frames.end()).is_none() {
                        return Err(Error::Invalid("invalid frame duration or range"));
                    }
                    let mut changed = false;
                    for frame in frames {
                        changed |= sprite.set_frame_duration(frame, duration)?;
                    }
                    if !changed {
                        return Ok(None);
                    }
                    Region::Metadata
                }
                FrameCommand::CopyCel {
                    from,
                    to,
                    background_fill,
                } => {
                    if !sprite.copy_timeline_cel(
                        from.slot(),
                        to.slot(),
                        false,
                        background_fill.as_deref(),
                    )? {
                        return Ok(None);
                    }
                    Region::Document
                }
                FrameCommand::LinkCel { from, to } => {
                    if !sprite.copy_timeline_cel(from.slot(), to.slot(), true, None)? {
                        return Ok(None);
                    }
                    Region::Document
                }
                FrameCommand::MoveCel {
                    from,
                    to,
                    background_fill,
                } => {
                    if !sprite.move_timeline_cel(
                        from.slot(),
                        to.slot(),
                        background_fill.as_deref(),
                    )? {
                        return Ok(None);
                    }
                    Region::Document
                }
                FrameCommand::UnlinkCel(at) => {
                    if !sprite.unlink_timeline_cel(at.slot())? {
                        return Ok(None);
                    }
                    Region::Metadata
                }
                FrameCommand::ClearCel {
                    at,
                    background_fill,
                } => {
                    if !sprite.clear_timeline_cel(at.slot(), background_fill.as_deref())? {
                        return Ok(None);
                    }
                    Region::Document
                }
                FrameCommand::CelProperties {
                    at,
                    position,
                    z,
                    opacity,
                    user_data,
                } => {
                    if sprite.layer(at.layer).is_none_or(|layer| {
                        layer.is_group() || !sprite.layer_effectively_editable(at.layer)
                    }) {
                        return Err(Error::Invalid("choose an editable image layer"));
                    }
                    let cel = sprite
                        .cel(at.frame, at.layer)
                        .ok_or(Error::Invalid("missing cel"))?;
                    let visual = ((cel.x, cel.y), cel.z, cel.opacity) != (position, z, opacity);
                    if !visual && cel.user_data == user_data {
                        return Ok(None);
                    }
                    let mut updated = cel.clone();
                    (updated.x, updated.y) = position;
                    updated.z = z;
                    updated.opacity = opacity;
                    updated.user_data = user_data;
                    sprite.set_cel(at.frame, at.layer, updated)?;
                    if visual {
                        Region::Document
                    } else {
                        Region::Metadata
                    }
                }
                FrameCommand::AddTag(tag) => {
                    sprite.add_tag(tag)?;
                    Region::Metadata
                }
                FrameCommand::EditTag { index, tag } => {
                    if !sprite.replace_tag(index, tag)? {
                        return Ok(None);
                    }
                    Region::Metadata
                }
                FrameCommand::DeleteTag(index) => {
                    sprite.remove_tag(index)?;
                    Region::Metadata
                }
                FrameCommand::Loop(frames) => {
                    if !sprite.set_loop_section(frames)? {
                        return Ok(None);
                    }
                    Region::Metadata
                }
            };
            Ok(Some(region))
        })?;
        Ok((edit, selected))
    }
}

fn import_timeline(
    sprite: &mut Sprite,
    target: TimelineImport,
    files: Vec<(String, Project)>,
) -> Result<u16> {
    let (TimelineImport::Cels(at) | TimelineImport::Frames(at) | TimelineImport::Layers(at)) =
        target;
    let layer = sprite
        .layer(at.layer)
        .ok_or(Error::Invalid("missing drop layer"))?;
    if sprite.frame(at.frame).is_none() {
        return Err(Error::Invalid("missing drop frame"));
    }
    if !matches!(target, TimelineImport::Layers(_))
        && (layer.is_group()
            || layer.is_tilemap()
            || layer.background()
            || !sprite.layer_effectively_editable(at.layer))
    {
        return Err(Error::Invalid(
            "drop onto an editable image layer or its layer label",
        ));
    }
    let mut layer = at.layer;
    let mut frame = at.frame;
    for (name, project) in files {
        if matches!(target, TimelineImport::Layers(_)) {
            layer = sprite.insert_layer_after(Layer::image(name), Some(layer))?;
            frame = at.frame;
        }
        for (source_frame, source) in project.sprite.frames().iter().enumerate() {
            if matches!(target, TimelineImport::Frames(_))
                || usize::from(frame) == sprite.frames().len()
            {
                sprite.insert_frame(frame, source.duration(), None)?;
            }
            let rgba = project.sprite.render(source_frame as u16, None, false)?;
            let image = if sprite.depth == Depth::Rgba {
                rgba
            } else {
                convert_pixel_format_with(
                    &rgba,
                    IndexedPalette {
                        palette: sprite.palette(frame),
                        transparent: sprite.transparent,
                        background: false,
                    },
                    sprite.depth,
                    &ColorModeOptions::default(),
                    Some(sprite.transparent),
                    sprite.transparent,
                )?
            };
            sprite.set_cel(frame, layer, Cel::image(image))?;
            frame += 1;
        }
    }
    Ok(at.frame)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameDestination {
    Number(u16),
    First,
    Previous,
    Next,
    Last,
    PreviousInTag,
    NextInTag,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;
    use pixelee_core::Image;

    fn source(colors: &[[u8; 4]]) -> Project {
        let mut sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
        let layer = sprite.layers()[0].id();
        for (i, color) in colors.iter().enumerate() {
            let frame = i as u16;
            if i > 0 {
                sprite.append_frame(250).unwrap();
            }
            let mut image = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
            image.set_pixel(0, 0, color);
            sprite.set_cel(frame, layer, Cel::image(image)).unwrap();
        }
        Project::new(sprite)
    }

    #[test]
    fn timeline_file_drop() {
        let mut doc = Document::new(source(&[[1, 2, 3, 255]]));
        let layer = doc.sprite().layers()[0].id();
        let at = CelAddress { frame: 0, layer };
        let red = [255, 0, 0, 255];
        let blue = [0, 0, 255, 255];
        let original = doc.sprite().clone();
        doc.edit_frame(FrameCommand::Import {
            target: TimelineImport::Cels(at),
            files: vec![
                ("red".into(), source(&[red])),
                ("blue".into(), source(&[blue])),
            ],
        })
        .unwrap();
        assert_eq!(doc.sprite().frames().len(), 2);
        assert_eq!(
            doc.sprite().image(0, layer).unwrap().pixel(0, 0),
            Some(red.as_slice())
        );
        assert_eq!(
            doc.sprite().image(1, layer).unwrap().pixel(0, 0),
            Some(blue.as_slice())
        );
        assert!(doc.undo().is_some());
        assert_eq!(doc.sprite(), &original);

        doc.edit_frame(FrameCommand::Import {
            target: TimelineImport::Frames(at),
            files: vec![("animation".into(), source(&[red, blue]))],
        })
        .unwrap();
        assert_eq!(doc.sprite().frames().len(), 3);
        assert_eq!(doc.sprite().frame(1).unwrap().duration(), 250);
        assert_eq!(doc.sprite().image(2, layer), original.image(0, layer));
        assert!(doc.undo().is_some());
        assert_eq!(doc.sprite(), &original);

        doc.edit_frame(FrameCommand::Import {
            target: TimelineImport::Layers(at),
            files: vec![
                ("red".into(), source(&[red])),
                ("blue".into(), source(&[blue])),
            ],
        })
        .unwrap();
        let layers = doc.sprite().layers();
        assert_eq!(layers.len(), 3);
        assert_eq!(layers[1].name(), "red");
        assert_eq!(layers[2].name(), "blue");
        assert_eq!(
            doc.sprite().image(0, layers[2].id()).unwrap().pixel(0, 0),
            Some(blue.as_slice())
        );
        assert_eq!(doc.sprite().image(0, layer), original.image(0, layer));
        assert!(doc.undo().is_some());
        assert_eq!(doc.sprite(), &original);
    }
}
