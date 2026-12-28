// SPDX-License-Identifier: GPL-2.0-only
// Layout follows the LibreSprite DocumentExporter and the MIT-licensed Aseprite PackingRects.

mod import;

pub use import::{GridImport, GridLayout, GridSpacing, import_grid, import_grid_with};

use crate::{APP_ID, Result, VERSION};
use pixelee_codecs::{Format, FormatId, atomic_write, format_for_path, png_codec};
use pixelee_core::{
    CelData, Depth, Image, LayerId, PaletteEntry, Rect, Sprite, SpriteGrid, UserData,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Rows,
    Columns,
    Horizontal,
    Vertical,
    Packed,
}

#[derive(Default)]
pub struct Options {
    pub image: Option<PathBuf>,
    pub data: Option<PathBuf>,
    pub array: bool,
    pub layout: Layout,
    pub width: u16,
    pub height: u16,
    pub border: u16,
    pub shape: u16,
    pub inner: u16,
    pub trim: bool,
    pub ignore_empty: bool,
    pub list_layers: bool,
    pub list_tags: bool,
    /// Group tagged frames together within each selected input range.
    pub per_tag: bool,
    pub filename: String,
    /// Cut every frame of an input to the union of their content. `trim` wins.
    pub trim_sprite: bool,
    /// Grow trimmed bounds to whole cells of the sprite grid.
    pub trim_by_grid: bool,
    /// Repeat each frame's outermost pixels one pixel outward.
    pub extrude: bool,
    /// Give frames with equal pixels one place on the sheet.
    pub merge_duplicates: bool,
    pub list_slices: bool,
    /// Round the sheet's width and height up to powers of two.
    pub power_of_two: bool,
    /// Names the tags in the data; empty for the plain name.
    pub tagname_format: String,
    /// Frames per row in the rows layout; zero wraps by width.
    pub columns: u16,
    /// Frames per column in the columns layout; zero wraps by height.
    pub rows: u16,
    /// Name each listed layer's parent group in the data.
    pub layer_groups: bool,
}

impl Options {
    pub fn enabled(&self) -> bool {
        self.image.is_some() || self.data.is_some()
    }
}

#[derive(Clone, Copy)]
pub struct Input<'a> {
    pub path: &'a Path,
    pub sprite: &'a Sprite,
    pub layer: Option<LayerId>,
    pub frames: (u16, u16),
    pub tag: Option<&'a str>,
    /// The slice this input shows, named in its frame names.
    pub slice: Option<&'a str>,
}

struct Sample {
    input: usize,
    filename: String,
    duration: u16,
    source: Rect,
    bounds: Rect,
    pixels: Option<Image>,
    duplicate: Option<usize>,
}

impl Sample {
    /// The frame rect's size, inner padding included.
    fn size(&self, inner: i32) -> (i32, i32) {
        (
            i32::from(self.bounds.w) + 2 * inner,
            i32::from(self.bounds.h) + 2 * inner,
        )
    }

    /// The sheet cell's size: the frame rect and its extrusion.
    fn cell(&self, options: &Options) -> (i32, i32) {
        let (w, h) = self.size(options.inner.into());
        let extrude = extrusion(options);
        (w + 2 * extrude, h + 2 * extrude)
    }
}

fn extrusion(options: &Options) -> i32 {
    i32::from(options.extrude)
}

pub fn export(inputs: &[Input<'_>], options: &Options) -> Result<()> {
    export_with_metadata(inputs, options, None)
}

pub(crate) fn export_with_metadata(
    inputs: &[Input<'_>],
    options: &Options,
    metadata_output: Option<&mut dyn Write>,
) -> Result<()> {
    if inputs.is_empty() {
        return Err("no sprites to export".into());
    }
    if let (Some(image), Some(data)) = (&options.image, &options.data)
        && image == data
    {
        return Err("--sheet and --data need different output paths".into());
    }
    if let Some(path) = &options.image
        && format_for_path(path).map(Format::id) != Some(FormatId::Png)
    {
        return Err("--sheet requires a PNG output path".into());
    }
    let tagged;
    let inputs = if options.per_tag {
        tagged = split_tags(inputs);
        &tagged
    } else {
        inputs
    };
    let palette = shared_palette(inputs);
    let samples = capture(inputs, options, palette.is_some())?;
    if samples.is_empty() {
        return Err("no frames to export".into());
    }
    let (positions, width, height) = place(&samples, options)?;
    let depth = if palette.is_some() {
        Depth::Indexed
    } else {
        Depth::Rgba
    };
    let transparent = palette.map(|(_, transparent)| transparent);
    let mut sheet = Image::blank(width, height, depth, transparent.unwrap_or(0))?;
    if options.image.is_some() {
        let inner = i32::from(options.inner);
        let extrude = extrusion(options);
        for (sample, &(x, y)) in samples.iter().zip(&positions) {
            if let Some(pixels) = &sample.pixels {
                sheet.blit(pixels, x + extrude + inner, y + extrude + inner)?;
                if extrude > 0 {
                    let (w, h) = sample.size(inner);
                    extrude_edges(&mut sheet, x + extrude, y + extrude, w, h);
                }
            }
        }
    }
    let data = if options.data.is_some() || metadata_output.is_some() {
        Some(metadata(inputs, &samples, &positions, &sheet, options)?)
    } else {
        None
    };
    if let Some(path) = &options.image {
        atomic_write(path, |file| {
            png_codec::encode(
                &sheet,
                palette.map_or(&[], |(colors, _)| colors),
                transparent,
                file,
            )
        })?;
    }
    if let Some(bytes) = data {
        if let Some(path) = &options.data {
            atomic_write(path, |file| Ok(file.write_all(&bytes)?))?;
        } else if let Some(output) = metadata_output {
            output.write_all(&bytes)?;
        }
    }
    Ok(())
}

fn split_tags<'a>(inputs: &[Input<'a>]) -> Vec<Input<'a>> {
    let mut result = Vec::new();
    for input in inputs {
        let before = result.len();
        for tag in input.sprite.tags() {
            let from = tag.from().max(input.frames.0);
            let to = tag.to().min(input.frames.1);
            if from <= to {
                result.push(Input {
                    frames: (from, to),
                    tag: Some(tag.name()),
                    ..*input
                });
            }
        }
        if result.len() == before {
            result.push(*input);
        }
    }
    result
}

fn shared_palette<'a>(inputs: &[Input<'a>]) -> Option<(&'a [PaletteEntry], u8)> {
    let sprite = inputs.first()?.sprite;
    let palette = sprite.palette(0);
    let transparent = sprite.transparent;
    if palette.len() > 256 || palette.is_empty() {
        return None;
    }
    inputs
        .iter()
        .all(|input| {
            input.sprite.depth == Depth::Indexed
                && input.sprite.transparent == transparent
                && input.sprite.palettes.len() == 1
                && input.sprite.palette(0) == palette
        })
        .then_some((palette, transparent))
}

fn capture(inputs: &[Input<'_>], options: &Options, indexed: bool) -> Result<Vec<Sample>> {
    let mut samples: Vec<Sample> = Vec::new();
    let mut used_bytes = 0;
    let trims = options.trim || options.trim_sprite;
    // Frames without content are left out when trimming each frame or ignoring empty ones.
    let skips_empty = options.trim || options.ignore_empty;
    let mut unique = HashMap::<(u16, u16, u64), Vec<usize>>::new();
    for (index, input) in inputs.iter().enumerate() {
        let mut previous = HashMap::<u16, usize>::new();
        let sprite = input.sprite;
        let (from, to) = input.frames;
        if from > to || usize::from(to) >= sprite.frames().len() {
            return Err("sprite sheet input frame range is out of bounds".into());
        }
        if input.layer.is_some_and(|id| sprite.layer(id).is_none()) {
            return Err("sprite sheet input layer does not exist".into());
        }
        let multi = from < to;
        let source = Rect {
            x: 0,
            y: 0,
            w: sprite.width,
            h: sprite.height,
        };
        let layer = input.layer.and_then(|id| sprite.layer(id));
        let visible = sprite.visible_layers(input.layer, false);
        let background = sprite
            .layers()
            .iter()
            .zip(visible)
            .any(|(layer, visible)| layer.background() && visible);
        let first = samples.len();
        let mut union: Option<Rect> = None;
        for frame in from..=to {
            let cel = input.layer.and_then(|layer| sprite.cel(frame, layer));
            let target = cel.and_then(|cel| match cel.data {
                CelData::Link(link) => previous.get(&link).copied(),
                CelData::Pixels(_) | CelData::Tilemap(_) => None,
            });
            let filename = sample_filename(input, options, frame, multi);
            let duration = sprite.frames()[usize::from(frame)].duration();
            if let Some(target) = target {
                previous.insert(frame, target);
                samples.push(Sample {
                    input: index,
                    filename,
                    duration,
                    source,
                    bounds: source,
                    pixels: None,
                    duplicate: Some(target),
                });
                continue;
            }
            if skips_empty && layer.is_some_and(|layer| !layer.is_group()) && cel.is_none() {
                continue;
            }
            let native_indexed = sprite.depth == Depth::Indexed;
            let rendered = if native_indexed {
                sprite.render_indexed(frame, input.layer, false)?
            } else {
                sprite.render(frame, input.layer, false)?
            };
            let mut bounds = source;
            if trims || options.ignore_empty {
                let reference = if trims && background {
                    rendered.pixel(0, 0).unwrap_or(&[]).to_vec()
                } else if native_indexed {
                    vec![sprite.transparent]
                } else {
                    vec![0; 4]
                };
                let by_alpha = !(native_indexed || trims && background);
                let content = rendered.bounds_where(|pixel| {
                    if by_alpha {
                        pixel[3] != 0
                    } else {
                        pixel != reference
                    }
                });
                match content {
                    None if skips_empty => continue,
                    None => {}
                    Some(content) if options.trim => {
                        bounds = snap_to_grid(content, sprite.grid(), source, options);
                    }
                    Some(content) => {
                        union = Some(union.map_or(content, |union| join(union, content)));
                    }
                }
            }
            let rendered = if native_indexed && !indexed {
                sprite.render(frame, input.layer, false)?
            } else {
                rendered
            };
            previous.insert(frame, samples.len());
            samples.push(Sample {
                input: index,
                filename,
                duration,
                source,
                bounds,
                pixels: Some(rendered),
                duplicate: None,
            });
        }
        // Trimming each frame collects no union, so `trim` wins.
        let sprite_bounds = options
            .trim_sprite
            .then_some(union)
            .flatten()
            .map(|union| snap_to_grid(union, sprite.grid(), source, options));
        for at in first..samples.len() {
            if let Some(target) = samples[at].duplicate {
                samples[at].bounds = samples[target].bounds;
                continue;
            }
            if let Some(bounds) = sprite_bounds {
                samples[at].bounds = bounds;
            }
            let sample = &mut samples[at];
            if sample.bounds != source
                && let Some(pixels) = &sample.pixels
            {
                let fill = if indexed { sprite.transparent } else { 0 };
                sample.pixels = Some(pixels.crop(sample.bounds, fill)?);
            }
            let pixels = sample
                .pixels
                .as_ref()
                .expect("a unique frame keeps its pixels");
            used_bytes += pixels.byte_len();
            // `at` counts the frames captured before this one.
            if used_bytes > 256 * 1024 * 1024 || at >= 65_535 {
                return Err("sprite sheet exceeds export limits".into());
            }
            if options.merge_duplicates {
                let bytes = pixels.to_bytes();
                let key = (pixels.width(), pixels.height(), fnv1a(&bytes));
                let earlier = unique.entry(key).or_default();
                let same = earlier.iter().copied().find(|&other| {
                    samples[other]
                        .pixels
                        .as_ref()
                        .is_some_and(|other| other.to_bytes() == bytes)
                });
                match same {
                    Some(other) => {
                        samples[at].pixels = None;
                        samples[at].duplicate = Some(other);
                    }
                    None => earlier.push(at),
                }
            }
        }
    }
    Ok(samples)
}

/// `content` grown outward to whole cells of `grid` within `canvas`, when trimming by grid.
fn snap_to_grid(content: Rect, grid: SpriteGrid, canvas: Rect, options: &Options) -> Rect {
    if !options.trim_by_grid || grid.is_empty() {
        return content;
    }
    let snap = |start: i32, size: u16, origin: i32, step: u16, end: u16| {
        let (step, origin) = (i64::from(step), i64::from(origin));
        let low = origin + (i64::from(start) - origin).div_euclid(step) * step;
        let high = i64::from(start) + i64::from(size);
        let high = origin + (high - origin + step - 1).div_euclid(step) * step;
        let (low, high) = (low.max(0), high.min(i64::from(end)));
        (low as i32, (high - low) as u16)
    };
    let (x, w) = snap(content.x, content.w, grid.x(), grid.width(), canvas.w);
    let (y, h) = snap(content.y, content.h, grid.y(), grid.height(), canvas.h);
    Rect { x, y, w, h }
}

/// The smallest rect holding both.
fn join(a: Rect, b: Rect) -> Rect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    let right = (a.x + i32::from(a.w)).max(b.x + i32::from(b.w));
    let bottom = (a.y + i32::from(a.h)).max(b.y + i32::from(b.h));
    Rect {
        x,
        y,
        w: (right - x) as u16,
        h: (bottom - y) as u16,
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn sample_filename(input: &Input<'_>, options: &Options, frame: u16, multi: bool) -> String {
    let layer = input
        .layer
        .and_then(|id| input.sprite.layer(id))
        .map(|layer| layer.name());
    let containing = input
        .sprite
        .tags()
        .iter()
        .filter(|tag| (tag.from()..=tag.to()).contains(&frame));
    let inner = input.tag.or_else(|| {
        containing
            .clone()
            .min_by_key(|tag| tag.to() - tag.from())
            .map(|tag| tag.name())
    });
    let outer = containing.max_by_key(|tag| tag.to() - tag.from());
    let default;
    let template = if options.filename.is_empty() {
        default = if multi || layer.is_some() || input.tag.is_some() || input.slice.is_some() {
            format!(
                "{{title}}{}{}{}{}.{{extension}}",
                if layer.is_some() { " ({layer})" } else { "" },
                if input.slice.is_some() {
                    " ({slice})"
                } else {
                    ""
                },
                if input.tag.is_some() { " #{tag}" } else { "" },
                if multi { " {frame}" } else { "" }
            )
        } else {
            "{name}".to_owned()
        };
        &default
    } else {
        &options.filename
    };
    let duration = input.sprite.frames()[usize::from(frame)].duration();
    let template = template
        .replace("{duration}", &duration.to_string())
        .replace("{slice}", input.slice.unwrap_or_default());
    filename(
        &template,
        input.path,
        layer.unwrap_or_default(),
        inner.unwrap_or_default(),
        outer.map_or("", |tag| tag.name()),
        multi.then_some(frame - input.frames.0),
        None,
    )
}

pub fn filename(
    template: &str,
    path: &Path,
    layer: &str,
    inner: &str,
    outer: &str,
    frame: Option<u16>,
    tag_frame: Option<u16>,
) -> String {
    let mut output = String::new();
    let mut remainder = template;
    while let Some((prefix, next)) = remainder.split_once('{') {
        output.push_str(prefix);
        let Some((key, suffix)) = next.split_once('}') else {
            output.push('{');
            output.push_str(next);
            return output;
        };
        match key {
            "fullname" => output.push_str(&path.to_string_lossy()),
            "path" => output.push_str(
                &path
                    .parent()
                    .filter(|part| !part.as_os_str().is_empty())
                    .unwrap_or(Path::new("."))
                    .to_string_lossy(),
            ),
            "name" => output.push_str(&path.file_name().unwrap_or_default().to_string_lossy()),
            "title" => output.push_str(&path.file_stem().unwrap_or_default().to_string_lossy()),
            "extension" => output.push_str(&path.extension().unwrap_or_default().to_string_lossy()),
            "layer" => output.push_str(layer),
            "tag" | "innertag" => output.push_str(inner),
            "outertag" => output.push_str(outer),
            _ => {
                if let Some(offset) = key.strip_prefix("frame") {
                    append_frame(&mut output, frame, offset);
                } else if let Some(offset) = key.strip_prefix("tagframe") {
                    append_frame(&mut output, tag_frame, offset);
                } else {
                    output.push('{');
                    output.push_str(key);
                    output.push('}');
                }
            }
        }
        remainder = suffix;
    }
    output.push_str(remainder);
    output
}

fn append_frame(output: &mut String, frame: Option<u16>, offset: &str) {
    if let Some(frame) = frame {
        let offset_value = offset.parse::<i32>().unwrap_or(0);
        let value = i32::from(frame).saturating_add(offset_value);
        let width = offset.len().min(16);
        output.push_str(&format!("{value:0width$}"));
    }
}

type Positions = Vec<(i32, i32)>;

fn place(samples: &[Sample], options: &Options) -> Result<(Positions, u16, u16)> {
    let mut positions = vec![(0, 0); samples.len()];
    let mut width = i32::from(options.width);
    let mut height = i32::from(options.height);
    let border = i32::from(options.border);
    let shape = i32::from(options.shape);
    if options.layout == Layout::Packed {
        let sizes = samples
            .iter()
            .enumerate()
            .filter(|(_, sample)| sample.duplicate.is_none())
            .map(|(index, sample)| (index, sample.cell(options)))
            .collect::<Vec<_>>();
        (width, height) = pack(&sizes, &mut positions, width, height)?;
    } else {
        let columns = options.layout == Layout::Columns;
        let vertical = columns != options.per_tag;
        let limit = if vertical { height } else { width };
        let count = usize::from(if columns {
            options.rows
        } else {
            options.columns
        });
        let mut in_line = 0;
        let mut along = border;
        let mut across = border;
        let mut line_size = 0;
        let mut previous_input = None;
        for (index, sample) in samples.iter().enumerate() {
            if sample.duplicate.is_some() {
                continue;
            }
            let (w, h) = sample.cell(options);
            let (size, cross) = if vertical { (h, w) } else { (w, h) };
            let new_line = previous_input.is_some_and(|previous| {
                if options.per_tag || (limit == 0 && count == 0) {
                    previous != sample.input
                } else if count > 0 {
                    in_line == count
                } else {
                    along + size > limit - border
                }
            });
            if new_line {
                along = border;
                across += line_size + shape;
                line_size = 0;
                in_line = 0;
            }
            positions[index] = if vertical {
                (across, along)
            } else {
                (along, across)
            };
            along += size + shape;
            line_size = line_size.max(cross);
            in_line += 1;
            previous_input = Some(sample.input);
        }
        if width == 0 || height == 0 {
            // A single requested dimension controls wrapping. The output fits the samples.
            width = 0;
            height = 0;
        }
    }
    for (index, sample) in samples.iter().enumerate() {
        if let Some(previous) = sample.duplicate {
            positions[index] = positions[previous];
        }
        let (x, y) = positions[index];
        let (w, h) = sample.cell(options);
        width = width.max(x + w + border);
        height = height.max(y + h + border);
    }
    if options.power_of_two {
        width = (width.max(1) as u32).next_power_of_two() as i32;
        height = (height.max(1) as u32).next_power_of_two() as i32;
    }
    let max = i32::from(pixelee_core::MAX_IMAGE_DIMENSION);
    if width > max || height > max {
        return Err("sprite sheet dimensions exceed export limits".into());
    }
    Ok((positions, width as u16, height as u16))
}

fn pack(
    sizes: &[(usize, (i32, i32))],
    positions: &mut Positions,
    width: i32,
    height: i32,
) -> Result<(i32, i32)> {
    if sizes.len() > 2_048 {
        return Err("more than 2048 unique frames require a row or column sheet layout".into());
    }
    let mut sorted = sizes.to_vec();
    sorted.sort_by_key(|(_, (w, h))| std::cmp::Reverse(i64::from(*w) * i64::from(*h)));
    if width > 0 && height > 0 {
        return if pack_in(&sorted, positions, width, height) {
            Ok((width, height))
        } else {
            Err("sprites do not fit in the requested packed sheet dimensions".into())
        };
    }
    let area: i64 = sorted
        .iter()
        .map(|(_, (w, h))| i64::from(*w) * i64::from(*h))
        .sum();
    let mut width = 1;
    let mut height = 1;
    let max = i32::from(pixelee_core::MAX_IMAGE_DIMENSION);
    while width <= max && height <= max {
        if i64::from(width) * i64::from(height) >= area
            && pack_in(&sorted, positions, width, height)
        {
            return Ok((width, height));
        }
        if width == height {
            width *= 2;
        } else {
            height *= 2;
        }
    }
    Err("could not pack the sprite sheet within the image limits".into())
}

fn pack_in(
    sizes: &[(usize, (i32, i32))],
    positions: &mut Positions,
    width: i32,
    height: i32,
) -> bool {
    let mut occupied: Vec<(i32, i32, i32, i32)> = Vec::new();
    for &(index, (w, h)) in sizes {
        let mut placement = None;
        // Candidate rows only change when the rectangle no longer overlaps an earlier bottom edge.
        let mut rows = vec![0];
        rows.extend(occupied.iter().map(|rect| rect.3));
        rows.sort_unstable();
        rows.dedup();
        for y in rows.into_iter().filter(|&y| y + h <= height) {
            let mut x = 0;
            while x + w <= width {
                let next = occupied
                    .iter()
                    .filter(|&&(left, top, right, bottom)| {
                        x < right && x + w > left && y < bottom && y + h > top
                    })
                    .map(|rect| rect.2)
                    .max();
                if let Some(next) = next {
                    x = next;
                } else {
                    placement = Some((x, y));
                    break;
                }
            }
            if placement.is_some() {
                break;
            }
        }
        let Some((x, y)) = placement else {
            return false;
        };
        occupied.push((x, y, x + w, y + h));
        positions[index] = (x, y);
    }
    true
}

fn dimensions(rect: Rect) -> Value {
    json!({ "x": rect.x, "y": rect.y, "w": rect.w, "h": rect.h })
}

fn metadata(
    inputs: &[Input<'_>],
    samples: &[Sample],
    positions: &[(i32, i32)],
    image: &Image,
    options: &Options,
) -> Result<Vec<u8>> {
    let extrude = extrusion(options);
    let records = samples.iter().zip(positions).map(|(sample, &(x, y))| {
        let (w, h) = sample.size(options.inner.into());
        let (x, y) = (x + extrude, y + extrude);
        let mut record = json!({
            "frame": { "x": x, "y": y, "w": w, "h": h },
            "rotated": false,
            "trimmed": sample.bounds != sample.source,
            "spriteSourceSize": dimensions(sample.bounds),
            "sourceSize": { "w": sample.source.w, "h": sample.source.h },
            "duration": sample.duration,
        });
        if options.array {
            record["filename"] = json!(sample.filename);
        }
        (&sample.filename, record)
    });
    let mut meta = json!({
        "app": APP_ID,
        "version": VERSION,
        "format": if image.depth() == Depth::Indexed { "I8" } else { "RGBA8888" },
        "size": { "w": image.width(), "h": image.height() },
        "scale": "1",
    });
    if let Some(path) = &options.image {
        meta["image"] = json!(path.to_string_lossy());
    }
    if options.list_tags {
        meta["frameTags"] = Value::Array(
            inputs
                .iter()
                .flat_map(|input| input.sprite.tags().iter().map(move |tag| (input, tag)))
                .map(|(input, tag)| {
                    let name = if options.tagname_format.is_empty() {
                        tag.name().to_owned()
                    } else {
                        let layer = input
                            .layer
                            .and_then(|id| input.sprite.layer(id))
                            .map_or("", |layer| layer.name());
                        let template = options.tagname_format.replace("{duration}", "");
                        filename(
                            &template,
                            input.path,
                            layer,
                            tag.name(),
                            tag.name(),
                            None,
                            None,
                        )
                    };
                    let mut value = json!({
                        "name": name,
                        "from": tag.from(),
                        "to": tag.to(),
                        "direction": tag.direction().name(),
                    });
                    if tag.repeat() > 0 {
                        value["repeat"] = json!(tag.repeat().to_string());
                    }
                    add_user_data(&mut value, tag.user_data());
                    value
                })
                .collect(),
        );
    }
    if options.list_layers {
        meta["layers"] = Value::Array(
            inputs
                .iter()
                .flat_map(|input| layer_metadata(input.sprite, options.layer_groups))
                .collect(),
        );
    }
    if options.list_slices {
        let mut listed = HashSet::new();
        meta["slices"] = Value::Array(
            inputs
                .iter()
                .filter(|input| listed.insert(input.path))
                .flat_map(|input| input.sprite.slices())
                .map(slice_metadata)
                .collect(),
        );
    }
    let mut bytes = Vec::new();
    if options.array {
        let frames = Value::Array(records.map(|(_, record)| record).collect());
        serde_json::to_writer_pretty(&mut bytes, &json!({ "frames": frames, "meta": meta }))?;
        bytes.push(b'\n');
        return Ok(bytes);
    }

    // LibreSprite's JSON hash follows capture order, including unpadded frame numbers.
    bytes.extend_from_slice(b"{\n  \"frames\": {");
    let mut seen = HashSet::new();
    for (index, (name, record)) in records.enumerate() {
        if !seen.insert(name) {
            return Err(format!("duplicate sprite sheet frame name {name:?}; use --format json-array or --filename-format").into());
        }
        if index > 0 {
            bytes.push(b',');
        }
        bytes.extend_from_slice(b"\n    ");
        serde_json::to_writer(&mut bytes, name)?;
        bytes.extend_from_slice(b": ");
        serde_json::to_writer(&mut bytes, &record)?;
    }
    bytes.extend_from_slice(b"\n  },\n  \"meta\": ");
    serde_json::to_writer(&mut bytes, &meta)?;
    bytes.extend_from_slice(b"\n}\n");
    Ok(bytes)
}

fn slice_metadata(slice: &pixelee_core::Slice) -> Value {
    let mut value = json!({ "name": slice.name(), "color": "#0000ffff" });
    add_user_data(&mut value, slice.user_data());
    let keys = slice
        .keys()
        .iter()
        .filter(|key| !key.is_hidden())
        .map(|key| {
            let bounds = key.bounds();
            let mut entry = json!({
                "frame": key.frame(),
                "bounds": {
                    "x": bounds.x(),
                    "y": bounds.y(),
                    "w": bounds.width(),
                    "h": bounds.height(),
                },
            });
            if let Some(center) = key.center() {
                entry["center"] = json!({
                    "x": center.x(),
                    "y": center.y(),
                    "w": center.width(),
                    "h": center.height(),
                });
            }
            if let Some(pivot) = key.pivot() {
                entry["pivot"] = json!({ "x": pivot.x(), "y": pivot.y() });
            }
            entry
        })
        .collect();
    value["keys"] = Value::Array(keys);
    value
}

/// Repeats the outermost pixels of the `w` × `h` rect at (`x`, `y`) one pixel outward.
fn extrude_edges(sheet: &mut Image, x: i32, y: i32, w: i32, h: i32) {
    let mut copy = |from: (i32, i32), to: (i32, i32)| {
        let pixel = u16::try_from(from.0)
            .ok()
            .zip(u16::try_from(from.1).ok())
            .and_then(|(fx, fy)| sheet.pixel(fx, fy).map(<[u8]>::to_vec));
        if let (Some(pixel), Ok(tx), Ok(ty)) = (pixel, u16::try_from(to.0), u16::try_from(to.1)) {
            sheet.set_pixel(tx, ty, &pixel);
        }
    };
    for row in y..y + h {
        copy((x, row), (x - 1, row));
        copy((x + w - 1, row), (x + w, row));
    }
    for column in x - 1..=x + w {
        copy((column, y), (column, y - 1));
        copy((column, y + h - 1), (column, y + h));
    }
}

/// The index of each layer's parent group.
pub(crate) fn layer_parents(sprite: &Sprite) -> Vec<Option<usize>> {
    let layers = sprite.layers();
    let mut groups: Vec<usize> = Vec::new();
    layers
        .iter()
        .enumerate()
        .map(|(index, layer)| {
            while groups
                .last()
                .is_some_and(|&group| layers[group].level() >= layer.level())
            {
                groups.pop();
            }
            let parent = groups.last().copied();
            if layer.is_group() {
                groups.push(index);
            }
            parent
        })
        .collect()
}

fn layer_metadata(sprite: &Sprite, groups: bool) -> impl Iterator<Item = Value> + '_ {
    let parents = layer_parents(sprite);
    sprite
        .layers()
        .iter()
        .zip(parents)
        .map(move |(layer, parent)| {
            let id = layer.id();
            let mut value = json!({ "name": layer.name() });
            if let Some(parent) = parent.filter(|_| groups) {
                value["group"] = json!(sprite.layers()[parent].name());
            }
            if !layer.is_group() {
                value["opacity"] = json!(layer.opacity());
                value["blendMode"] = json!(layer.blend().name());
            }
            add_user_data(&mut value, layer.user_data());
            let cels: Vec<_> = sprite
                .frames()
                .iter()
                .enumerate()
                .filter_map(|(frame, item)| {
                    let cel = item.cel(id)?;
                    let data = match cel.data {
                        CelData::Pixels(_) | CelData::Tilemap(_) => &cel.user_data,
                        CelData::Link(link) => &sprite.cel(link, id)?.user_data,
                    };
                    if *data == UserData::default() {
                        return None;
                    }
                    let mut value = json!({ "frame": frame });
                    add_user_data(&mut value, data);
                    Some(value)
                })
                .collect();
            if !cels.is_empty() {
                value["cels"] = json!(cels);
            }
            value
        })
}

fn add_user_data(value: &mut Value, data: &UserData) {
    if let Some(text) = &data.text {
        value["data"] = json!(text);
    }
    if let Some([r, g, b, a]) = data.color {
        value["color"] = json!(format!("#{r:02x}{g:02x}{b:02x}{a:02x}"));
    }
    if !data.properties().is_empty() {
        let mut props = serde_json::Map::new();
        for (ext, entries) in data.properties() {
            if *ext == 0 {
                for (key, prop) in entries {
                    props.insert(key.clone(), property_value_to_json(prop));
                }
            } else {
                props.insert(ext.to_string(), property_map_to_json(entries));
            }
        }
        value["properties"] = Value::Object(props);
    }
}

fn property_map_to_json(entries: &pixelee_core::PropertyMap) -> Value {
    let map = entries
        .iter()
        .map(|(key, value)| (key.clone(), property_value_to_json(value)))
        .collect();
    Value::Object(map)
}

fn property_value_to_json(value: &pixelee_core::PropertyValue) -> Value {
    use pixelee_core::PropertyValue;
    match value {
        PropertyValue::Bool(v) => json!(v),
        PropertyValue::I8(v) => json!(v),
        PropertyValue::U8(v) => json!(v),
        PropertyValue::I16(v) => json!(v),
        PropertyValue::U16(v) => json!(v),
        PropertyValue::I32(v) => json!(v),
        PropertyValue::U32(v) => json!(v),
        PropertyValue::I64(v) => json!(v),
        PropertyValue::U64(v) => json!(v),
        PropertyValue::Fixed(v) => json!(f64::from(*v) / 65_536.0),
        PropertyValue::F32(v) => json!(v),
        PropertyValue::F64(v) => json!(v),
        PropertyValue::String(s) => json!(s),
        PropertyValue::Point(p) => json!({ "x": p.x, "y": p.y }),
        PropertyValue::Size(s) => json!({ "w": s.w, "h": s.h }),
        PropertyValue::Rect(r) => json!({ "x": r.x, "y": r.y, "w": r.w, "h": r.h }),
        PropertyValue::Vector(items) => {
            Value::Array(items.iter().map(property_value_to_json).collect())
        }
        PropertyValue::Map(entries) => property_map_to_json(entries),
        PropertyValue::Uuid(u) => json!(format!(
            "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            u[0],
            u[1],
            u[2],
            u[3],
            u[4],
            u[5],
            u[6],
            u[7],
            u[8],
            u[9],
            u[10],
            u[11],
            u[12],
            u[13],
            u[14],
            u[15]
        )),
    }
}
