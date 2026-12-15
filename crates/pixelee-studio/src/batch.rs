// SPDX-License-Identifier: GPL-2.0-only

use crate::{Result, atlas};
use pixelee_codecs::{Capabilities, FormatId, Project, format_for_path};
use pixelee_core::quantize::{
    ColorModeOptions, DitheringAlgorithm, DitheringMatrix, DitheringOptions,
};
use pixelee_core::{Depth, LayerId, Rect, Sprite};
use pixelee_editor::Document;
use pixelee_editor::state_json::StateReport;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};

pub const HELP: &str = "Pixelee Studio | Sprite editor and batch exporter

Usage: pixelee-studio [OPTIONS] [FILES]...

  -b, --batch                 Run without a window (can combine with -v as -bv)
  -?, --help                  Show this help
      --version               Print the version
      --extract-extension ARCHIVE DIR
                              Extract an extension with an extensions-enabled build
      --thumbnail IN OUT [N]  Render the first frame to a PNG thumbnail
      --save-as FILE          Save the previous input to another file
      --script FILE           Run a script with a scripting-enabled build
      --set KEY=VALUE        Seed storage for later script runs
      --scale FACTOR          Resize previously opened sprites
      --shrink-to W,H         Shrink previously opened sprites to fit
      --crop X,Y,W,H          Apply a crop on each subsequent save
      --color-mode MODE       Convert previously opened sprites to rgb, grayscale, or indexed
      --dithering-algorithm ALGORITHM
                              none (default), ordered, old, or error-diffusion for
                              later RGB to indexed conversions
      --dithering-matrix MATRIX
                              bayer8x8 (default), bayer4x4, or bayer2x2 for later
                              ordered and old dithering
      --sheet PNG             Export a sprite sheet image
      --data JSON             Write sheet metadata to a file instead of stdout
      --format FORMAT         json-hash (default) or json-array
      --sheet-type TYPE       horizontal, vertical, rows, columns, packed
      --sheet-pack            Pack sprites into a compact sheet
      --sheet-width N         Set the sheet width
      --sheet-height N        Set the sheet height
      --border-padding N      Pad around the sheet
      --shape-padding N       Pad between sprites
      --inner-padding N       Pad inside each sprite
      --frame-range FROM,TO   Include a zero-based, inclusive range
      --frame-tag NAME        Include frames in a named tag
      --all-layers            Include hidden layers
      --layer NAME            Include one layer from the next sprite
      --split-layers          Export layers from the next sprite separately
      --trim                  Trim transparent borders
      --ignore-empty          Skip empty frames
      --filename-format FMT   Name output frames using placeholders
      --list-layers           List layers and add them to sheet metadata
      --list-tags             List tags and add them to sheet metadata
      --state-json[=FILE]     Print or write document-state JSON (version 1)
      --state-out FILE        Write --state-json output to FILE instead of stdout
  -v, --verbose, --debug      Report batch progress
";

pub enum Invocation {
    Help,
    Version,
    Batch(Vec<Action>),
    Thumbnail(PathBuf, PathBuf, Option<u16>),
    Editor(Vec<PathBuf>),
}

pub enum Action {
    Open(PathBuf),
    Save(PathBuf),
    Script(PathBuf),
    Set(String, String),
    Sheet(PathBuf),
    Data(PathBuf),
    Array(bool),
    Layout(atlas::Layout),
    Width(u16),
    Height(u16),
    Border(u16),
    Shape(u16),
    Inner(u16),
    Range(u16, u16),
    Tag(String),
    AllLayers,
    Layer(String),
    Split,
    Trim,
    IgnoreEmpty,
    Filename(String),
    ListLayers,
    ListTags,
    Scale(f64),
    Shrink(u16, u16),
    Crop(Rect),
    ColorMode(Depth),
    DitheringAlgorithm(DitheringAlgorithm),
    DitheringMatrix(DitheringMatrix),
    StateJson(Option<PathBuf>),
    StateOut(PathBuf),
    Verbose,
}

pub fn parse(args: Vec<OsString>) -> Result<Invocation> {
    if args.first().is_some_and(|arg| arg == "--thumbnail") {
        let mut args = args.into_iter().skip(1);
        let input = args.next().ok_or("--thumbnail requires an input sprite")?;
        let output = args.next().ok_or("--thumbnail requires an output PNG")?;
        let size = args
            .next()
            .map(|value| {
                positive(
                    value.to_str().ok_or("invalid thumbnail size")?,
                    "--thumbnail",
                )
            })
            .transpose()?;
        if args.next().is_some() {
            return Err("--thumbnail accepts input, output, and an optional size".into());
        }
        return Ok(Invocation::Thumbnail(input.into(), output.into(), size));
    }
    let mut batch = false;
    let mut filenames_only = false;
    let mut actions = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let Some(option) = arg
            .to_str()
            .filter(|text| text.starts_with('-') && !filenames_only)
        else {
            actions.push(Action::Open(arg.into()));
            continue;
        };
        let (option, inline) = option
            .split_once('=')
            .map_or((option, None), |(key, value)| (key, Some(value)));
        if let Some(flags) = option.strip_prefix('-').filter(|flags| {
            inline.is_none()
                && flags.len() > 1
                && flags
                    .bytes()
                    .all(|flag| matches!(flag, b'b' | b'v' | b'?' | b'h'))
        }) {
            if flags.contains(['?', 'h']) {
                return Ok(Invocation::Help);
            }
            batch |= flags.contains('b');
            if flags.contains('v') {
                actions.push(Action::Verbose);
            }
            continue;
        }
        let mut value = || -> Result<OsString> {
            inline
                .map(OsString::from)
                .or_else(|| args.next())
                .ok_or_else(|| format!("{option} requires a value").into())
        };
        let mut string = || -> Result<String> {
            value()?
                .into_string()
                .map_err(|_| format!("{option} requires valid UTF-8").into())
        };
        let action = match option {
            "--" => {
                filenames_only = true;
                continue;
            }
            "-?" | "-h" | "--help" => return Ok(Invocation::Help),
            "--version" => return Ok(Invocation::Version),
            "-b" | "--batch" => {
                batch = true;
                continue;
            }
            "-v" | "--verbose" | "--debug" => Action::Verbose,
            "--palette" => {
                return Err("--palette startup defaults are unavailable in Pixelee Studio".into());
            }
            "--shell" => {
                return Err("--shell is unavailable; use --batch --script FILE".into());
            }
            "--save-as" => Action::Save(value()?.into()),
            "--script" => Action::Script(value()?.into()),
            "--set" => {
                let line = string()?;
                let (key, value) = line
                    .split_once('=')
                    .filter(|(key, _)| !key.is_empty())
                    .ok_or("--set requires KEY=VALUE")?;
                Action::Set(key.to_owned(), value.to_owned())
            }
            "--sheet" => Action::Sheet(value()?.into()),
            "--data" => Action::Data(value()?.into()),
            "--format" => match string()?.as_str() {
                "json-hash" => Action::Array(false),
                "json-array" => Action::Array(true),
                _ => return Err("--format requires json-hash or json-array".into()),
            },
            "--sheet-pack" => Action::Layout(atlas::Layout::Packed),
            "--sheet-type" => Action::Layout(match string()?.as_str() {
                "horizontal" => atlas::Layout::Horizontal,
                "vertical" => atlas::Layout::Vertical,
                "rows" => atlas::Layout::Rows,
                "columns" => atlas::Layout::Columns,
                "packed" => atlas::Layout::Packed,
                _ => {
                    return Err(
                        "--sheet-type requires horizontal, vertical, rows, columns, or packed"
                            .into(),
                    );
                }
            }),
            "--sheet-width" => Action::Width(number(&string()?, option)?),
            "--sheet-height" => Action::Height(number(&string()?, option)?),
            "--border-padding" => Action::Border(number(&string()?, option)?),
            "--shape-padding" => Action::Shape(number(&string()?, option)?),
            "--inner-padding" => Action::Inner(number(&string()?, option)?),
            "--frame-range" => {
                let value = string()?;
                let [from, to] = parts(&value, option)?;
                let (from, to) = (number(from, option)?, number(to, option)?);
                if from > to {
                    return Err("--frame-range must be ascending".into());
                }
                Action::Range(from, to)
            }
            "--frame-tag" => Action::Tag(string()?),
            "--all-layers" => Action::AllLayers,
            "--layer" | "--import-layer" => Action::Layer(string()?),
            "--split-layers" => Action::Split,
            "--trim" => Action::Trim,
            "--ignore-empty" => Action::IgnoreEmpty,
            "--filename-format" => Action::Filename(string()?),
            "--list-layers" => Action::ListLayers,
            "--list-tags" => Action::ListTags,
            "--scale" => Action::Scale(number(&string()?, option)?),
            "--shrink-to" => {
                let value = string()?;
                let [w, h] = parts(&value, option)?;
                Action::Shrink(positive(w, option)?, positive(h, option)?)
            }
            "--crop" => {
                let value = string()?;
                let [x, y, w, h] = parts(&value, option)?;
                Action::Crop(Rect {
                    x: number(x, option)?,
                    y: number(y, option)?,
                    w: positive(w, option)?,
                    h: positive(h, option)?,
                })
            }
            "--color-mode" => Action::ColorMode(match string()?.as_str() {
                "rgb" => Depth::Rgba,
                "grayscale" => Depth::Grayscale,
                "indexed" => Depth::Indexed,
                _ => return Err("--color-mode requires rgb, grayscale, or indexed".into()),
            }),
            "--dithering-algorithm" => {
                Action::DitheringAlgorithm(DitheringAlgorithm::from_name(&string()?).ok_or(
                    "--dithering-algorithm requires none, ordered, old, or error-diffusion",
                )?)
            }
            "--dithering-matrix" => {
                let name = string()?;
                Action::DitheringMatrix(DitheringMatrix::named(&name).ok_or_else(|| {
                    format!(
                        "unknown dithering matrix {name:?}; --dithering-matrix requires bayer8x8, bayer4x4, or bayer2x2"
                    )
                })?)
            }
            "--state-json" => {
                let out = match inline {
                    Some("") => return Err("--state-json= requires a file path".into()),
                    Some(path) => Some(PathBuf::from(path)),
                    None => None,
                };
                Action::StateJson(out)
            }
            "--state-out" => {
                let path = value()?;
                if path.is_empty() {
                    return Err("--state-out= requires a file path".into());
                }
                Action::StateOut(path.into())
            }
            _ => return Err(format!("unknown option {option:?}; see --help").into()),
        };
        actions.push(action);
    }
    if batch
        || actions
            .iter()
            .any(|action| !matches!(action, Action::Open(_)))
    {
        Ok(Invocation::Batch(actions))
    } else {
        let paths = actions
            .into_iter()
            .filter_map(|action| match action {
                Action::Open(path) => Some(path),
                _ => None,
            })
            .collect();
        Ok(Invocation::Editor(paths))
    }
}

fn number<T: std::str::FromStr>(value: &str, option: &str) -> Result<T> {
    value
        .trim()
        .parse()
        .map_err(|_| format!("invalid value {value:?} for {option}").into())
}

fn positive(value: &str, option: &str) -> Result<u16> {
    let result = number(value, option)?;
    if result == 0 {
        return Err(format!("{option} requires positive dimensions").into());
    }
    Ok(result)
}

fn parts<'a, const N: usize>(value: &'a str, option: &str) -> Result<[&'a str; N]> {
    let parts = value.split(',').collect::<Vec<_>>();
    parts
        .try_into()
        .map_err(|_| format!("{option} requires {N} comma-separated values").into())
}

#[derive(Default)]
struct Filters {
    all_layers: bool,
    layer: Option<String>,
    split: bool,
    tag: Option<String>,
    range: Option<(u16, u16)>,
}

struct OpenDocument {
    path: PathBuf,
    editor: Document,
    layers: Vec<Option<LayerId>>,
    split: bool,
    tag: Option<String>,
    range: Option<(u16, u16)>,
}

pub fn run(actions: Vec<Action>) -> Result<()> {
    // LibreSprite's batch mode scans the script folders and raises
    // `app_boot` first, so the formats bundled scripts register are ready.
    #[cfg(feature = "scripting")]
    crate::scripting::scripts::boot_headless();
    let mut options = atlas::Options::default();
    let mut filters = Filters::default();
    let mut documents = Vec::<OpenDocument>::new();
    let mut list_layers = false;
    let mut list_tags = false;
    let mut crop = None;
    let mut verbose = false;
    let mut storage = BTreeMap::new();
    let mut dithering = DitheringAlgorithm::None;
    let mut matrix = DitheringMatrix::default();
    let mut state_out = None::<PathBuf>;
    for action in actions {
        match action {
            Action::Open(path) => {
                if verbose {
                    eprintln!("Opening {}", path.display());
                }
                let project = open_project(&path)?;
                let mut editor = Document::new(project);
                if filters.all_layers {
                    editor.session_mut().show_all_layers()?;
                }
                let sprite = editor.sprite();
                if std::mem::take(&mut list_layers) {
                    let visible = sprite.visible_layers(None, false);
                    for (layer, _) in sprite
                        .layers()
                        .iter()
                        .zip(visible)
                        .filter(|(_, visible)| *visible)
                    {
                        println!("{}", layer.name());
                    }
                }
                if std::mem::take(&mut list_tags) {
                    for tag in sprite.tags() {
                        println!("{}", tag.name());
                    }
                }
                let layer = filters.layer.take();
                let split = std::mem::take(&mut filters.split);
                let layers = match (layer, split) {
                    (Some(name), _) => vec![Some(
                        sprite
                            .layers()
                            .iter()
                            .find(|layer| layer.name() == name)
                            .map(|layer| layer.id())
                            .ok_or_else(|| {
                                format!("layer {name:?} is missing from {}", path.display())
                            })?,
                    )],
                    (None, true) => sprite
                        .layers()
                        .iter()
                        .zip(sprite.visible_layers(None, false))
                        .filter(|(layer, visible)| *visible && !layer.is_group())
                        .map(|(layer, _)| Some(layer.id()))
                        .collect(),
                    _ => vec![None],
                };
                documents.push(OpenDocument {
                    path,
                    editor,
                    layers,
                    split,
                    tag: filters.tag.clone(),
                    range: filters.range,
                });
            }
            Action::Save(path) => {
                let doc = documents
                    .last_mut()
                    .ok_or("open a sprite before --save-as")?;
                if verbose {
                    eprintln!("Saving {}", path.display());
                }
                save(doc, &path, crop, options.trim, &options.filename)?;
            }
            Action::Script(path) => {
                if verbose {
                    eprintln!("Running script {}", path.display());
                }
                run_script(&path, documents.last_mut(), &storage)?;
            }
            Action::Set(key, value) => {
                storage.insert(key, value);
            }
            Action::Scale(factor) => {
                if !factor.is_finite() || factor <= 0.0 {
                    return Err("--scale requires a finite positive factor".into());
                }
                for entry in &mut documents {
                    entry.editor.session_mut().scale(factor)?;
                }
            }
            Action::Shrink(width, height) => {
                for entry in &mut documents {
                    let sprite = entry.editor.sprite();
                    let factor = (f64::from(width) / f64::from(sprite.width))
                        .min(f64::from(height) / f64::from(sprite.height));
                    if factor < 1.0 {
                        entry.editor.session_mut().scale(factor)?;
                    }
                }
            }
            Action::Crop(bounds) => crop = Some(bounds),
            Action::ColorMode(depth) => {
                let options = ColorModeOptions::new()
                    .with_dithering(DitheringOptions::new(dithering).with_matrix(matrix.clone()));
                for entry in &mut documents {
                    if verbose {
                        eprintln!("Changing the color mode of {}", entry.path.display());
                    }
                    entry
                        .editor
                        .session_mut()
                        .set_color_mode_with(depth, &options)
                        .map_err(|error| format!("{}: {error}", entry.path.display()))?;
                }
            }
            Action::DitheringAlgorithm(algorithm) => dithering = algorithm,
            Action::DitheringMatrix(choice) => matrix = choice,
            Action::Sheet(path) => options.image = Some(path),
            Action::Data(path) => options.data = Some(path),
            Action::Array(array) => options.array = array,
            Action::Layout(layout) => options.layout = layout,
            Action::Width(width) => options.width = width,
            Action::Height(height) => options.height = height,
            Action::Border(border) => options.border = border,
            Action::Shape(shape) => options.shape = shape,
            Action::Inner(inner) => options.inner = inner,
            Action::Range(from, to) => filters.range = Some((from, to)),
            Action::Tag(tag) => filters.tag = Some(tag),
            Action::AllLayers => filters.all_layers = true,
            Action::Layer(layer) => filters.layer = Some(layer),
            Action::Split => filters.split = true,
            Action::Trim => options.trim = true,
            Action::IgnoreEmpty => options.ignore_empty = true,
            Action::Filename(filename) => options.filename = filename,
            Action::ListLayers => {
                list_layers = true;
                options.list_layers = true;
            }
            Action::ListTags => {
                list_tags = true;
                options.list_tags = true;
            }
            Action::StateOut(path) => state_out = Some(path),
            Action::StateJson(explicit_out) => {
                let report = if let Some(doc) = documents.last() {
                    let sprite = doc.editor.sprite();
                    let active_layer = (doc.layers.len() == 1)
                        .then_some(doc.layers[0])
                        .flatten()
                        .or_else(|| doc.editor.layer());
                    let tag = doc
                        .tag
                        .as_ref()
                        .map(|name| {
                            sprite
                                .tags()
                                .iter()
                                .find(|tag| tag.name() == name)
                                .ok_or_else(|| {
                                    format!("tag {name:?} is missing from {}", doc.path.display())
                                })
                        })
                        .transpose()?;
                    let frame = if let Some(tag) = tag {
                        tag.from()
                    } else if let Some((from, to)) = doc.range {
                        if usize::from(to) >= sprite.frames().len() {
                            return Err(format!(
                                "frame range exceeds the number of frames in {}",
                                doc.path.display()
                            )
                            .into());
                        }
                        from
                    } else {
                        doc.editor.frame()
                    };
                    StateReport::from_sprite(
                        sprite,
                        frame,
                        active_layer,
                        doc.path.to_string_lossy().into_owned(),
                        false,
                        None,
                    )
                } else {
                    StateReport::empty(false, None)
                };
                let json = report.to_json();
                if let Some(target) = explicit_out.as_ref().or(state_out.as_ref()) {
                    if verbose {
                        eprintln!("Writing state JSON to {}", target.display());
                    }
                    pixelee_codecs::atomic_write(target, |file| {
                        file.write_all(json.as_bytes())?;
                        file.write_all(b"\n")?;
                        Ok(())
                    })?;
                } else {
                    println!("{json}");
                }
            }
            Action::Verbose => verbose = true,
        }
    }
    if options.enabled() {
        let mut inputs = Vec::new();
        for doc in &documents {
            let sprite = doc.editor.sprite();
            let tag = doc
                .tag
                .as_ref()
                .map(|name| {
                    sprite
                        .tags()
                        .iter()
                        .find(|tag| tag.name() == name)
                        .ok_or_else(|| {
                            format!("tag {name:?} is missing from {}", doc.path.display())
                        })
                })
                .transpose()?;
            let range = tag
                .map(|tag| (tag.from(), tag.to()))
                .or(doc.range)
                .unwrap_or((0, (sprite.frames().len() - 1) as u16));
            if usize::from(range.1) >= sprite.frames().len() {
                return Err(format!(
                    "frame range exceeds the number of frames in {}",
                    doc.path.display()
                )
                .into());
            }
            for &layer in &doc.layers {
                inputs.push(atlas::Input {
                    path: &doc.path,
                    sprite,
                    layer,
                    frames: range,
                    tag: tag.map(|tag| tag.name()).or(doc.range.map(|_| "Tag")),
                });
            }
        }
        if verbose {
            eprintln!("Exporting sprite sheet");
        }
        atlas::export_with_metadata(&inputs, &options, Some(&mut std::io::stdout().lock()))?;
    }
    Ok(())
}

fn save(
    doc: &mut OpenDocument,
    path: &Path,
    crop: Option<Rect>,
    trim: bool,
    template: &str,
) -> Result<()> {
    let sequence = format_for_path(path)
        .is_some_and(|format| format.capabilities().contains(Capabilities::SEQUENCES))
        && doc.editor.sprite().frames().len() > 1;
    for index in 0..doc.layers.len() {
        let layer = doc.layers[index];
        if let Some(bounds) = crop {
            let mut sprite = doc.editor.sprite().clone();
            sprite.crop(bounds)?;
            doc.editor.session_mut().replace_sprite(sprite)?;
        }
        let original = doc.editor.sprite();
        let mut copy = original.clone();
        if let Some(layer) = layer {
            let mut visible = copy.visible_layers(Some(layer), false);
            let position = copy
                .layers()
                .iter()
                .position(|item| item.id() == layer)
                .ok_or("selected layer is missing from the sprite")?;
            let mut level = copy.layers()[position].level();
            for (index, parent) in copy.layers()[..position].iter().enumerate().rev() {
                if parent.is_group() && parent.level() < level {
                    visible[index] = true;
                    level = parent.level();
                }
            }
            for (index, visible) in visible.into_iter().enumerate() {
                let id = copy.layers()[index].id();
                copy.set_layer_visible(id, visible)?;
            }
        }
        if trim {
            trim_sprite(&mut copy)?;
        }
        let name = layer
            .and_then(|id| original.layer(id))
            .map_or("", |layer| layer.name());
        let default = match (doc.split, sequence) {
            (true, true) => "{path}/{title} ({layer}) {frame}.{extension}",
            (true, false) => "{path}/{title} ({layer}).{extension}",
            (false, _) => "{fullname}",
        };
        let pattern = if template.is_empty() {
            default
        } else {
            template
        };
        if sequence {
            let explicit = doc.split || !template.is_empty();
            for frame in 0..copy.frames().len() as u16 {
                let destination = if explicit {
                    let tags = copy
                        .tags()
                        .iter()
                        .filter(|tag| (tag.from()..=tag.to()).contains(&frame));
                    let inner = tags.clone().min_by_key(|tag| tag.to() - tag.from());
                    let outer = tags.max_by_key(|tag| tag.to() - tag.from());
                    let name = atlas::filename(
                        pattern,
                        path,
                        name,
                        inner.map_or("", |tag| tag.name()),
                        outer.map_or("", |tag| tag.name()),
                        Some(frame),
                        Some(inner.map_or(frame, |tag| frame - tag.from())),
                    );
                    let name = PathBuf::from(name);
                    if pattern.contains("{frame") || pattern.contains("{tagframe") {
                        name
                    } else {
                        numbered_path(&name, frame, false)?
                    }
                } else {
                    numbered_path(path, frame, true)?
                };
                pixelee_codecs::save_frame(&copy, frame, &destination)?;
            }
        } else {
            let destination = atlas::filename(pattern, path, name, "", "", None, None);
            #[cfg(feature = "scripting")]
            if let Some(job) = crate::scripting::formats::start_save(&copy, Path::new(&destination))
            {
                job.wait()
                    .map_err(|error| format!("{destination}: {error}"))?;
                continue;
            }
            doc.editor
                .session()
                .save_copy(&copy, Path::new(&destination))
                .map_err(|error| format!("{destination}: {error}"))?;
        }
    }
    Ok(())
}

/// Opens `path`, through the script format for its extension when one
/// handles it.
fn open_project(path: &Path) -> Result<Project> {
    #[cfg(feature = "scripting")]
    if let Some(job) = crate::scripting::formats::start_load(path) {
        let sprite = job
            .wait()
            .map_err(|error| format!("{}: {error}", path.display()))?
            .ok_or("a script format load gave no sprite")?;
        return Ok(Project::new(sprite));
    }
    Ok(Project::open(path).map_err(|error| format!("{}: {error}", path.display()))?)
}

fn numbered_path(path: &Path, frame: u16, use_suffix: bool) -> Result<PathBuf> {
    let title = path
        .file_stem()
        .ok_or("missing sequence filename")?
        .to_string_lossy();
    let extension = path
        .extension()
        .ok_or("missing sequence extension")?
        .to_string_lossy();
    let stem = if use_suffix {
        title.trim_end_matches(|ch: char| ch.is_ascii_digit())
    } else {
        &title
    };
    let suffix = &title[stem.len()..];
    let start = if suffix.is_empty() {
        u64::from(use_suffix)
    } else {
        suffix.parse::<u64>()?
    };
    let number = start
        .checked_add(u64::from(frame))
        .ok_or("sequence frame number overflow")?;
    let width = suffix.len();
    Ok(path.with_file_name(format!("{stem}{number:0width$}.{extension}")))
}

fn trim_sprite(sprite: &mut Sprite) -> Result<()> {
    let mut left = i32::from(sprite.width);
    let mut top = i32::from(sprite.height);
    let mut right = 0;
    let mut bottom = 0;
    for frame in 0..sprite.frames().len() as u16 {
        let image = if sprite.depth == Depth::Indexed {
            sprite.render_indexed(frame, None, false)?
        } else {
            sprite.render(frame, None, false)?
        };
        let bounds = image.bounds_where(|pixel| {
            if sprite.depth == Depth::Indexed {
                pixel[0] != sprite.transparent
            } else {
                pixel[3] != 0
            }
        });
        if let Some(bounds) = bounds {
            left = left.min(bounds.x);
            top = top.min(bounds.y);
            right = right.max(bounds.x + i32::from(bounds.w));
            bottom = bottom.max(bounds.y + i32::from(bounds.h));
        }
    }
    if right > left {
        sprite.crop(Rect {
            x: left,
            y: top,
            w: (right - left) as u16,
            h: (bottom - top) as u16,
        })?;
    }
    Ok(())
}

#[cfg(feature = "scripting")]
fn run_script(
    path: &Path,
    doc: Option<&mut OpenDocument>,
    storage: &BTreeMap<String, String>,
) -> Result<()> {
    let (filename, editor) = doc.map_or((None, None), |doc| {
        (Some(doc.path.as_path()), Some(&mut doc.editor))
    });
    crate::scripting::run(path, filename, editor, true, storage.clone())?;
    Ok(())
}

#[cfg(not(feature = "scripting"))]
fn run_script(
    _path: &Path,
    _doc: Option<&mut OpenDocument>,
    _storage: &BTreeMap<String, String>,
) -> Result<()> {
    Err("--script requires a build with --features scripting".into())
}

pub fn thumbnail(input: &Path, output: &Path, size: Option<u16>) -> Result<()> {
    if format_for_path(output).is_some_and(|format| format.id() == FormatId::Ase) || input == output
    {
        return Err("use a separate output path for the PNG thumbnail".into());
    }
    let sprite = Project::open(input)?.sprite;
    let image = sprite.render(0, None, false)?;
    let largest = image.width().max(image.height());
    let image = if let Some(size) = size.filter(|&size| size < largest) {
        let scale =
            |dimension| (u32::from(dimension) * u32::from(size) / u32::from(largest)).max(1) as u16;
        image.resize(scale(image.width()), scale(image.height()))?
    } else {
        image
    };
    pixelee_codecs::atomic_write(output, |file| {
        pixelee_codecs::png_codec::encode(&image, &[], None, file)
    })?;
    Ok(())
}
