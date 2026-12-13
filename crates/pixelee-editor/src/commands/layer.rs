// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{Error, Result};
use pixelee_core::{BlendMode, Layer, LayerFlag, LayerId, Sprite, SpriteGrid};

use crate::{Edit, Region, Session};

pub enum LayerCommand {
    New {
        name: Option<String>,
        group: bool,
        after: Option<LayerId>,
    },
    Remove(LayerId),
    Duplicate(LayerId),
    MergeDown(LayerId),
    Flatten,
    Properties {
        layer: LayerId,
        name: String,
        opacity: u8,
        blend: BlendMode,
    },
    SetLocked {
        layer: LayerId,
        locked: bool,
    },
    ToBackground {
        layer: LayerId,
        fill: Vec<u8>,
    },
    FromBackground(LayerId),
    ToTilemap {
        layer: LayerId,
        grid: Option<SpriteGrid>,
    },
    Move {
        layer: LayerId,
        parent: Option<LayerId>,
        before: Option<LayerId>,
    },
}

impl Session {
    /// Executes a layer command and returns the new active layer when appropriate.
    pub fn edit_layer(&mut self, command: LayerCommand) -> Result<(Option<Edit>, Option<LayerId>)> {
        let mut active = None;
        let edit = self.apply(|sprite| {
            let region = match command {
                LayerCommand::New { name, group, after } => {
                    let name = name
                        .filter(|name| !name.is_empty())
                        .unwrap_or_else(|| next_layer_name(sprite, group));
                    let layer = if group {
                        Layer::group(name)
                    } else {
                        Layer::image(name)
                    };
                    active = Some(sprite.insert_layer_after(layer, after)?);
                    Region::Document
                }
                LayerCommand::Remove(layer) => {
                    sprite.delete_layer(layer)?;
                    Region::Document
                }
                LayerCommand::Duplicate(layer) => {
                    active = Some(sprite.duplicate_layer(layer)?);
                    Region::Document
                }
                LayerCommand::MergeDown(layer) => {
                    if super::smart_object::merge_down_blocked(sprite, layer) {
                        return Ok(None);
                    }
                    active = Some(sprite.merge_layer_down(layer)?);
                    Region::Document
                }
                LayerCommand::Flatten => {
                    if super::smart_object::flatten_blocked(sprite) {
                        return Ok(None);
                    }
                    active = Some(sprite.flatten_layers()?);
                    Region::Document
                }
                LayerCommand::Properties {
                    layer,
                    name,
                    opacity,
                    blend,
                } => {
                    let current = sprite.layer(layer).ok_or(Error::Invalid("missing layer"))?;
                    let style = current.opacity() != opacity || current.blend() != blend;
                    if !style && current.name() == name {
                        return Ok(None);
                    }
                    sprite.edit_layer(layer, |target| {
                        target.set_name(name);
                        target.set_opacity(opacity);
                        target.set_blend(blend);
                    })?;
                    if style {
                        Region::Document
                    } else {
                        Region::Metadata
                    }
                }
                LayerCommand::SetLocked { layer, locked } => {
                    let current = sprite.layer(layer).ok_or(Error::Invalid("missing layer"))?;
                    let editable = !locked;
                    if current.editable() == editable {
                        return Ok(None);
                    }
                    sprite.edit_layer(layer, |target| {
                        target.set_flag(LayerFlag::Editable, editable);
                    })?;
                    Region::Metadata
                }
                LayerCommand::ToBackground { layer, fill } => {
                    sprite.convert_to_background(layer, &fill)?;
                    Region::Document
                }
                LayerCommand::FromBackground(layer) => {
                    sprite.convert_from_background(layer)?;
                    Region::Document
                }
                LayerCommand::ToTilemap { layer, grid } => {
                    match grid {
                        Some(grid) => sprite.convert_to_tilemap_with_grid(layer, grid)?,
                        None => sprite.convert_to_tilemap(layer)?,
                    };
                    Region::Document
                }
                LayerCommand::Move {
                    layer,
                    parent,
                    before,
                } => {
                    if !sprite.restack_layer(layer, parent, before)? {
                        return Ok(None);
                    }
                    Region::Document
                }
            };
            Ok(Some(region))
        })?;
        Ok((edit, active))
    }
}

fn next_layer_name(sprite: &Sprite, group: bool) -> String {
    let prefix = if group { "Group " } else { "Layer " };
    let last = sprite
        .layers()
        .iter()
        .filter_map(|layer| layer.name().strip_prefix(prefix)?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("{prefix}{}", u64::from(last) + 1)
}
