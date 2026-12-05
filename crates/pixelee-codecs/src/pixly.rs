// SPDX-License-Identifier: GPL-2.0-only

use crate::{Error, Project, Result, png_codec, read_file, stage_write};
use pixelee_core::{BlendMode, Cel, CelData, Depth, Image, Layer, Rect, Sprite};
use serde::Deserialize;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

pub const MAX_METADATA_BYTES: usize = 16 * 1024 * 1024;

/// Byte-based Pixly representation: `.anim` XML metadata and `.png` sprite-sheet bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PixlyBytes {
    pub metadata: Vec<u8>,
    pub sheet: Vec<u8>,
}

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
    let xml = read_file(path, MAX_METADATA_BYTES)?;
    let png = read_file(&path.with_extension("png"), crate::MAX_FILE_BYTES)?;
    decode(&xml, &png)
}

pub fn decode(metadata: &[u8], sheet: &[u8]) -> Result<Project> {
    if metadata.len() > MAX_METADATA_BYTES {
        return Err(Error::Invalid("Pixly metadata exceeds size limit"));
    }
    if sheet.len() > crate::MAX_FILE_BYTES {
        return Err(Error::Invalid("Pixly sheet exceeds size limit"));
    }
    let animation: Animation =
        quick_xml::de::from_reader(metadata).map_err(|error| Error::Codec(error.to_string()))?;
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
    let png = png_codec::decode(sheet)?;
    if png.depth != Depth::Rgba {
        return Err(Error::Invalid("Pixly requires an RGB or RGBA PNG sidecar"));
    }
    let sheet = png
        .image(0, png.layers()[0].id())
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

pub fn encode(sprite: &Sprite) -> Result<PixlyBytes> {
    if sprite.depth != Depth::Rgba
        || sprite.layers().iter().any(|layer| layer.is_group())
        || sprite.layers().is_empty()
        || sprite.frames().is_empty()
    {
        return Err(Error::Invalid(
            "Pixly export requires an RGBA sprite with ungrouped layers",
        ));
    }
    for layer in sprite.layers() {
        if layer.blend() != BlendMode::Normal {
            return Err(Error::Unsupported(format!(
                "Pixly export does not support layer blend mode {:?}",
                layer.blend()
            )));
        }
        if layer.opacity() != 255 {
            return Err(Error::Unsupported(
                "Pixly export does not support layer opacity".into(),
            ));
        }
    }
    for frame in sprite.frames() {
        for layer in sprite.layers() {
            if let Some(cel) = frame.cel(layer.id()) {
                if cel.opacity != 255 {
                    return Err(Error::Unsupported(
                        "Pixly export does not support cel opacity".into(),
                    ));
                }
                if cel.z != 0 {
                    return Err(Error::Unsupported(
                        "Pixly export does not support cel z-index".into(),
                    ));
                }
            }
        }
    }
    let count = sprite.frames().len() * sprite.layers().len();
    let side = (count as f64).sqrt().ceil() as usize;
    let dimension = |value: u16| {
        u16::try_from(side * usize::from(value))
            .map_err(|_| Error::Invalid("Pixly sheet is too large"))
    };
    let (width, height) = (dimension(sprite.width)?, dimension(sprite.height)?);
    let mut sheet = Image::blank(width, height, Depth::Rgba, 0)?;
    let metadata = save_metadata(sprite, width, height, side, count, &mut sheet)?;
    let mut png = Vec::new();
    png_codec::encode(&sheet, &[], None, &mut png)?;
    Ok(PixlyBytes {
        metadata,
        sheet: png,
    })
}

pub fn save(sprite: &Sprite, path: &Path) -> Result<()> {
    let png_path = path.with_extension("png");
    let encoded = encode(sprite)?;
    save_pair(path, &png_path, &encoded.metadata, &encoded.sheet)
}

/// Stages both Pixly files and replaces the PNG sheet before the `.anim` metadata,
/// restoring or removing the PNG sheet if metadata replacement returns an error.
pub(crate) fn save_pair(path: &Path, png_path: &Path, metadata: &[u8], sheet: &[u8]) -> Result<()> {
    if path.is_dir() || png_path.is_dir() {
        return Err(Error::Invalid("Pixly output path is a directory"));
    }
    let staged_metadata = stage_write(path, |file| Ok(file.write_all(metadata)?))?;
    let staged_sheet = stage_write(png_path, |file| Ok(file.write_all(sheet)?))?;
    replace_pair(png_path, staged_sheet, || {
        staged_metadata.persist(path).map_err(|error| error.error)?;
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

    #[test]
    fn metadata_failure_removes_a_newly_created_sheet() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("first.anim");
        let png = path.with_extension("png");
        let replacement = stage_write(&png, |file| Ok(file.write_all(b"new sheet")?)).unwrap();
        let result = replace_pair(&png, replacement, || {
            assert_eq!(fs::read(&png)?, b"new sheet");
            Err(io::Error::other("injected first-save metadata failure"))
        });
        assert!(result.is_err());
        assert!(!png.exists());
        assert!(!path.exists());
    }
}
