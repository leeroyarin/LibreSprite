// SPDX-License-Identifier: GPL-2.0-only

use crate::{Error, Project, Result, png_codec, read_file, stage_write};
use pixelee_core::{Cel, CelData, Depth, Image, Layer, Rect, Sprite};
use serde::Deserialize;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

#[derive(Deserialize)]
struct Animation {
    #[serde(rename = "@version")]
    version: f64,
    #[serde(rename = "Info")]
    info: Info,
    #[serde(rename = "Frames")]
    frames: Frames,
}

#[derive(Deserialize)]
struct Info {
    #[serde(rename = "@layerCount")]
    layers: u16,
    #[serde(rename = "@frameWidth")]
    width: u16,
    #[serde(rename = "@frameHeight")]
    height: u16,
}

#[derive(Deserialize)]
struct Frames {
    #[serde(rename = "@length")]
    length: usize,
    #[serde(rename = "Frame")]
    cells: Vec<Cell>,
}

#[derive(Deserialize)]
struct Cell {
    #[serde(rename = "@duration")]
    duration: Option<u16>,
    #[serde(rename = "@visible", default)]
    visible: bool,
    #[serde(rename = "Region")]
    region: Region,
    #[serde(rename = "Index")]
    index: Index,
}

#[derive(Deserialize)]
struct Region {
    #[serde(rename = "@x")]
    x: u16,
    #[serde(rename = "@y")]
    y: u16,
}

#[derive(Deserialize)]
struct Index {
    #[serde(rename = "@linear")]
    linear: usize,
}

pub fn open(path: &Path) -> Result<Project> {
    let xml = read_file(path, 16 * 1024 * 1024)?;
    let animation: Animation = quick_xml::de::from_reader(xml.as_slice())
        .map_err(|error| Error::Codec(error.to_string()))?;
    let Info {
        layers,
        width,
        height,
    } = animation.info;
    let layer_count = usize::from(layers);
    let image_count = animation.frames.length;
    if !animation.version.is_finite()
        || animation.version < 1.5
        || image_count == 0
        || layer_count == 0
        || !image_count.is_multiple_of(layer_count)
        || image_count != animation.frames.cells.len()
    {
        return Err(Error::Invalid("invalid Pixly animation metadata"));
    }
    let frame_count = image_count / layer_count;
    let pixels_per_cel = u64::from(width) * u64::from(height) * 4;
    if frame_count > usize::from(u16::MAX)
        || pixels_per_cel * image_count as u64 > 256 * 1024 * 1024
    {
        return Err(Error::Invalid("Pixly exceeds the animation limits"));
    }
    let mut sprite = Sprite::empty(width, height, Depth::Rgba)?;
    for layer in 1..=layers {
        sprite.add_layer(Layer::image(format!("Layer {layer}")), 0)?;
    }
    for _ in 0..frame_count {
        sprite.append_frame(200)?;
    }
    let png = Project::open(&path.with_extension("png"))?;
    if png.sprite.depth != Depth::Rgba {
        return Err(Error::Invalid("Pixly requires an RGB or RGBA PNG sidecar"));
    }
    let sheet = png
        .sprite
        .image(0, png.sprite.layers()[0].id())
        .ok_or(Error::Invalid("missing Pixly PNG image"))?;
    let mut visible = vec![0; layer_count];
    let mut seen = HashSet::new();
    let mut cells = animation.frames.cells;
    cells.sort_by_key(|cell| cell.index.linear);
    for cell in cells {
        let index = cell.index.linear;
        if index >= image_count || !seen.insert(index) {
            return Err(Error::Invalid("invalid Pixly cell index"));
        }
        let frame = index / layer_count;
        let layer = index % layer_count;
        visible[layer] += usize::from(cell.visible);
        if let Some(duration) = cell.duration {
            sprite.set_frame_duration(frame as u16, duration)?;
        }
        let right = u32::from(cell.region.x) + u32::from(width);
        let top = sheet
            .height()
            .checked_sub(cell.region.y)
            .and_then(|edge| edge.checked_sub(height));
        let Some(y) = top.filter(|_| right <= u32::from(sheet.width())) else {
            return Err(Error::Invalid("Pixly cell is outside its PNG"));
        };
        let image = sheet.crop(
            Rect {
                x: cell.region.x.into(),
                y: y.into(),
                w: width,
                h: height,
            },
            0,
        )?;
        if let Some(bounds) = image.bounds_where(|pixel| pixel[3] != 0) {
            let image = image.crop(bounds, 0)?;
            let mut cel = Cel::image(image.clone());
            cel.x = bounds.x as i16;
            cel.y = bounds.y as i16;
            let layer = sprite.layers()[layer].id();
            if frame > 0 {
                let previous = sprite.cel(frame as u16 - 1, layer);
                if previous.is_some_and(|previous| previous.x == cel.x && previous.y == cel.y)
                    && sprite.image(frame as u16 - 1, layer) == Some(&image)
                {
                    cel.data = CelData::Link(frame as u16 - 1);
                }
            }
            sprite.set_cel(frame as u16, layer, cel)?;
        }
    }
    for (index, frames) in visible.into_iter().enumerate() {
        let layer = sprite.layers()[index].id();
        sprite.edit_layer(layer, |layer| layer.set_visible(frames > frame_count / 2))?;
    }
    Ok(Project::new(sprite))
}

pub fn save(sprite: &Sprite, path: &Path) -> Result<()> {
    if sprite.depth != Depth::Rgba
        || sprite.layers().iter().any(|layer| layer.is_group())
        || sprite.layers().is_empty()
        || sprite.frames().is_empty()
    {
        return Err(Error::Invalid(
            "Pixly export requires an RGBA sprite with ungrouped layers",
        ));
    }
    let count = sprite.frames().len() * sprite.layers().len();
    let side = (count as f64).sqrt().ceil() as usize;
    let dimension = |value: u16| {
        u16::try_from(side * usize::from(value))
            .map_err(|_| Error::Invalid("Pixly sheet is too large"))
    };
    let (width, height) = (dimension(sprite.width)?, dimension(sprite.height)?);
    let mut sheet = Image::blank(width, height, Depth::Rgba, 0)?;
    let png_path = path.with_extension("png");
    if path.is_dir() || png_path.is_dir() {
        return Err(Error::Invalid("Pixly output path is a directory"));
    }
    let xml = save_metadata(sprite, width, height, side, count, &mut sheet)?;
    let metadata = stage_write(path, |file| Ok(file.write_all(&xml)?))?;
    let sheet = stage_write(&png_path, |file| png_codec::encode(&sheet, &[], None, file))?;
    replace_pair(&png_path, sheet, || {
        metadata.persist(path).map_err(|error| error.error)?;
        Ok(())
    })
}

fn replace_pair(
    png_path: &Path,
    sheet: tempfile::NamedTempFile,
    commit_metadata: impl FnOnce() -> io::Result<()>,
) -> Result<()> {
    let backup = match fs::symlink_metadata(png_path) {
        Ok(info) if info.is_file() => Some(stage_write(png_path, |backup| {
            io::copy(&mut File::open(png_path)?, backup)?;
            backup.set_permissions(info.permissions())?;
            Ok(())
        })?),
        Ok(_) => {
            return Err(Error::Invalid(
                "Pixly sheet destination must be a regular file",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    sheet.persist(png_path).map_err(|error| error.error)?;
    if let Err(error) = commit_metadata() {
        match backup {
            Some(backup) => {
                if let Err(restore) = backup.persist(png_path) {
                    let path = restore.file.into_temp_path();
                    let location = path.to_path_buf();
                    path.keep().map_err(|keep| keep.error)?;
                    return Err(Error::Codec(format!(
                        "Pixly metadata save failed ({error}) and the sheet could not be restored ({}). The previous sheet is at {}",
                        restore.error,
                        location.display()
                    )));
                }
            }
            None => {
                if let Err(restore) = fs::remove_file(png_path) {
                    return Err(Error::Codec(format!(
                        "Pixly metadata save failed ({error}) and the new sheet could not be removed ({restore})"
                    )));
                }
            }
        }
        return Err(error.into());
    }
    Ok(())
}

fn save_metadata(
    sprite: &Sprite,
    width: u16,
    height: u16,
    side: usize,
    count: usize,
    sheet: &mut Image,
) -> Result<Vec<u8>> {
    let mut xml = Vec::new();
    let layer_count = sprite.layers().len();
    writeln!(&mut xml, "<PixlyAnimation version=\"1.5\">")?;
    writeln!(
        &mut xml,
        "  <Info sheetWidth=\"{width}\" sheetHeight=\"{height}\" totalCollumns=\"{side}\" totalRows=\"{side}\" frameWidth=\"{}\" frameHeight=\"{}\" layerCount=\"{layer_count}\"/>",
        sprite.width, sprite.height,
    )?;
    writeln!(&mut xml, "  <Frames length=\"{count}\">")?;
    let (w, h) = (usize::from(sprite.width), usize::from(sprite.height));
    for (frame_index, frame) in sprite.frames().iter().enumerate() {
        for (layer_index, layer) in sprite.layers().iter().enumerate() {
            let index = frame_index * layer_count + layer_index;
            let (column, row) = (index % side, index / side);
            let (x, y) = (column * w, row * h);
            writeln!(
                &mut xml,
                "    <Frame duration=\"{}\" visible=\"{}\">",
                frame.duration(),
                layer.visible()
            )?;
            writeln!(
                &mut xml,
                "      <Region x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\"/>"
            )?;
            writeln!(
                &mut xml,
                "      <Index linear=\"{index}\" collumn=\"{column}\" row=\"{row}\"/>"
            )?;
            writeln!(&mut xml, "    </Frame>")?;
            let layer = layer.id();
            if let Some(cel) = frame.cel(layer) {
                let image = sprite
                    .image(frame_index as u16, layer)
                    .ok_or(Error::Invalid("invalid Pixly linked cel"))?;
                let mut cell = Image::blank(sprite.width, sprite.height, Depth::Rgba, 0)?;
                cell.blit(image, cel.x.into(), cel.y.into())?;
                sheet.blit(&cell, x as i32, i32::from(height) - (y + h) as i32)?;
            }
        }
    }
    writeln!(&mut xml, "  </Frames>\n</PixlyAnimation>")?;
    Ok(xml)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_failure_restores_the_previous_sheet() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sprite.anim");
        let png = path.with_extension("png");
        let sprite = Sprite::blank(3, 2, Depth::Rgba).unwrap();
        save(&sprite, &path).unwrap();
        let previous = fs::read(&png).unwrap();
        let replacement = stage_write(&png, |file| Ok(file.write_all(b"new sheet")?)).unwrap();
        let result = replace_pair(&png, replacement, || {
            assert_eq!(fs::read(&png)?, b"new sheet");
            Err(io::Error::other("injected metadata write failure"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&png).unwrap(), previous);
        assert_eq!(open(&path).unwrap().sprite.width, 3);
    }
}
