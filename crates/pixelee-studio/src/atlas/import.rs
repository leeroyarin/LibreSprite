// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{Cel, Depth, Image, Layer, Rect, Sprite, Tag};

use crate::{Edit, Result, Session};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridLayout {
    Horizontal,
    Vertical,
    #[default]
    Rows,
    Columns,
}

#[derive(Clone, Copy, Debug)]
pub struct GridImport {
    pub frame: u16,
    pub tile: Rect,
    pub layout: GridLayout,
    pub partial_tiles: bool,
}

/// Splits the active sheet into one animation layer and records a single document edit.
pub fn import_grid(session: &mut Session, grid: GridImport) -> Result<Option<Edit>> {
    let sprite = session.sprite();
    let mut animation = Sprite::empty(grid.tile.w, grid.tile.h, sprite.depth)?;
    let partial = grid.partial_tiles && grid.layout != GridLayout::Columns;
    let columns = if grid.layout == GridLayout::Vertical {
        1
    } else {
        tile_count(grid.tile.x, grid.tile.w, sprite.width, partial)
    };
    let rows = if grid.layout == GridLayout::Horizontal {
        1
    } else {
        tile_count(grid.tile.y, grid.tile.h, sprite.height, partial)
    };
    let count = columns * rows;
    if count == 0 {
        return Err("sprite sheet grid contains no tiles".into());
    }
    let tile_bytes =
        u64::from(grid.tile.w) * u64::from(grid.tile.h) * sprite.depth.channels() as u64;
    if count > u64::from(u16::MAX) || count * tile_bytes > 256 * 1024 * 1024 {
        return Err("sprite sheet grid exceeds import limits".into());
    }

    let image = source_image(sprite, grid.frame)?;
    let fill = if sprite.depth == Depth::Indexed {
        sprite.transparent
    } else {
        0
    };
    animation.transparent = sprite.transparent;
    animation.set_pixel_ratio(sprite.pixel_ratio());
    animation.set_grid(sprite.grid());
    animation.user_data = sprite.user_data.clone();
    let palette = sprite.palette(grid.frame);
    if !palette.is_empty() {
        animation.palettes.insert(0, palette.to_vec());
    }
    let layer = animation.add_layer(Layer::image("Sprite Sheet"), 0)?;
    let durations = sprite.frames();
    let last_frame = count as u16 - 1;
    for index in 0..=last_frame {
        let index = u64::from(index);
        let (x, y) = if grid.layout == GridLayout::Columns {
            (index / rows, index % rows)
        } else {
            (index % columns, index / columns)
        };
        let bounds = Rect {
            x: (i64::from(grid.tile.x) + x as i64 * i64::from(grid.tile.w)) as i32,
            y: (i64::from(grid.tile.y) + y as i64 * i64::from(grid.tile.h)) as i32,
            ..grid.tile
        };
        let source_frame = (index as usize).min(durations.len() - 1);
        let frame = animation.append_frame(durations[source_frame].duration())?;
        animation.set_cel(frame, layer, Cel::image(image.crop(bounds, fill)?))?;
    }
    for tag in sprite.tags().iter().filter(|tag| tag.from() <= last_frame) {
        let mut retained = Tag::new(
            tag.name(),
            tag.from(),
            tag.to().min(last_frame),
            tag.direction(),
            tag.repeat(),
            tag.color(),
        )?;
        retained.set_user_data(tag.user_data().clone());
        animation.add_tag(retained)?;
    }
    Ok(session.replace_sprite(animation)?)
}

fn tile_count(origin: i32, step: u16, end: u16, partial: bool) -> u64 {
    let span = (i64::from(end) - i64::from(origin)).max(0) as u64;
    let step = u64::from(step);
    if partial {
        span.div_ceil(step)
    } else {
        span / step
    }
}

fn source_image(sprite: &Sprite, frame: u16) -> Result<Image> {
    if sprite.depth == Depth::Indexed {
        return Ok(sprite.render_indexed(frame, None, false)?);
    }
    let rendered = sprite.render(frame, None, false)?;
    if sprite.depth == Depth::Grayscale {
        let pixels = rendered.to_bytes();
        let pixels = pixels
            .chunks_exact(4)
            .flat_map(|pixel| [pixel[0], pixel[3]])
            .collect();
        return Ok(Image::from_bytes(
            rendered.width(),
            rendered.height(),
            Depth::Grayscale,
            pixels,
        )?);
    }
    Ok(rendered)
}
