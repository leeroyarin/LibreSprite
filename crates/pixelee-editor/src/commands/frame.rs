// SPDX-License-Identifier: GPL-2.0-only

use std::ops::RangeInclusive;

use pixelee_codecs::{Error, Result};
use pixelee_core::{LayerId, Tag, UserData};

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

pub enum FrameCommand {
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
