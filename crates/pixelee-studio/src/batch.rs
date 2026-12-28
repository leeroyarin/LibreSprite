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
      --set KEY=VALUE         Seed storage for later script runs
      --script-param KEY=VALUE
                              Same as --set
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
      --sheet-columns N       Put N frames on each row
      --sheet-rows N          Put N frames in each column
      --border-padding N      Pad around the sheet
      --shape-padding N       Pad between sprites
      --inner-padding N       Pad inside each sprite
      --trim-sprite           Trim every frame to the sprite's combined content
      --trim-by-grid          Grow trimmed bounds to whole grid cells
      --extrude               Repeat the edge pixels of each frame one pixel outward
      --merge-duplicates      Place identical frames once on the sheet
      --power-of-two-size     Round the sheet size up to powers of two
      --tagname-format FMT    Name tags in the sheet data using placeholders
      --frame-range FROM,TO   Include a zero-based, inclusive range
      --frame-tag NAME, --tag NAME
                              Include frames in a named tag
      --play-subtags          Save frames in playback order, repeating nested tags
      --all-layers            Include hidden layers
      --layer NAME            Include a layer from the next sprite (repeat to combine)
      --ignore-layer NAME     Hide a layer of the next sprite (repeatable)
      --split-layers          Export layers from the next sprite separately
      --split-tags            Save or export each tag separately
      --split-grid            Save each grid cell separately
      --slice NAME            Cut the next sprite to a slice
      --split-slices          Export the slices of the next sprite separately
      --export-tileset        Save the tilesets of visible tilemap layers
      --oneframe              Keep only the first frame of later sprites
      --trim                  Trim transparent borders
      --ignore-empty          Skip empty frames
      --filename-format FMT   Name output frames using placeholders
      --list-layers           List layers and add them to sheet metadata
      --list-layer-hierarchy  List layers with their group paths
      --list-tags             List tags and add them to sheet metadata
      --list-slices           List slices and add them to sheet metadata
      --preview               Print the files that would be written and write nothing
      --noinapp               Accepted for compatibility; does nothing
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
    Columns(u16),
    Rows(u16),
    SplitTags,
    SplitGrid,
    IgnoreLayer(String),
    TrimSprite,
    TrimByGrid,
    Extrude,
    MergeDuplicates,
    PowerOfTwo,
    TagnameFormat(String),
    ListLayerHierarchy,
    ListSlices,
    OneFrame,
    ExportTileset,
    PlaySubtags,
    Preview,
    Slice(String),
    SplitSlices,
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
            "--set" | "--script-param" => {
                let line = string()?;
                let (key, value) = line
                    .split_once('=')
                    .filter(|(key, _)| !key.is_empty())
                    .ok_or_else(|| format!("{option} requires KEY=VALUE"))?;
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
            "--sheet-columns" => Action::Columns(positive(&string()?, option)?),
            "--sheet-rows" => Action::Rows(positive(&string()?, option)?),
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
            "--frame-tag" | "--tag" => Action::Tag(string()?),
            "--all-layers" => Action::AllLayers,
            "--layer" | "--import-layer" => Action::Layer(string()?),
            "--ignore-layer" => Action::IgnoreLayer(string()?),
            "--split-layers" => Action::Split,
            "--split-tags" => Action::SplitTags,
            "--split-grid" => Action::SplitGrid,
            "--slice" => Action::Slice(string()?),
            "--split-slices" => Action::SplitSlices,
            "--trim-sprite" => Action::TrimSprite,
            "--trim-by-grid" => Action::TrimByGrid,
            "--extrude" => Action::Extrude,
            "--merge-duplicates" => Action::MergeDuplicates,
            "--power-of-two-size" => Action::PowerOfTwo,
            "--tagname-format" => Action::TagnameFormat(string()?),
            "--list-layer-hierarchy" => Action::ListLayerHierarchy,
            "--list-slices" => Action::ListSlices,
            "--oneframe" => Action::OneFrame,
            "--export-tileset" => Action::ExportTileset,
            "--play-subtags" => Action::PlaySubtags,
            "--preview" => Action::Preview,
            "--noinapp" => continue,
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
    layers: Vec<String>,
    ignore: Vec<String>,
    split: bool,
    oneframe: bool,
    slice: Option<String>,
    split_slices: bool,
    tag: Option<String>,
    range: Option<(u16, u16)>,
}

/// A part of a sprite: the whole canvas, or one slice's name and area.
type Part = Option<(String, Rect)>;

/// Options that shape every later `--save-as`.
#[derive(Default)]
struct SaveSettings {
    crop: Option<Rect>,
    trim: bool,
    template: String,
    split_tags: bool,
    split_grid: bool,
    play_subtags: bool,
    export_tileset: bool,
    preview: bool,
}

struct OpenDocument {
    path: PathBuf,
    editor: Document,
    layers: Vec<Option<LayerId>>,
    split: bool,
    slices: Vec<Part>,
    split_slices: bool,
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
    let mut list_hierarchy = false;
    let mut list_tags = false;
    let mut list_slices = false;
    let mut settings = SaveSettings {
        preview: actions
            .iter()
            .any(|action| matches!(action, Action::Preview)),
        ..SaveSettings::default()
    };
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
                let names = std::mem::take(&mut filters.layers);
                let ignored = std::mem::take(&mut filters.ignore);
                let count = editor.sprite().frames().len() as u16;
                if (filters.oneframe && count > 1) || !ignored.is_empty() || names.len() > 1 {
                    let mut sprite = editor.sprite().clone();
                    if filters.oneframe && count > 1 {
                        sprite.delete_frame_range(1..=count - 1)?;
                    }
                    for name in &ignored {
                        let id = find_layer(&sprite, name, &path)?;
                        sprite.set_layer_visible(id, false)?;
                    }
                    if names.len() > 1 {
                        let ids = names
                            .iter()
                            .map(|name| find_layer(&sprite, name, &path))
                            .collect::<Result<Vec<_>>>()?;
                        show_only(&mut sprite, &ids)?;
                    }
                    editor.session_mut().replace_sprite(sprite)?;
                }
                let sprite = editor.sprite();
                let visible = sprite.visible_layers(None, false);
                if std::mem::take(&mut list_layers) {
                    for (layer, _) in sprite
                        .layers()
                        .iter()
                        .zip(&visible)
                        .filter(|(_, visible)| **visible)
                    {
                        println!("{}", layer.name());
                    }
                }
                if std::mem::take(&mut list_hierarchy) {
                    let mut paths = Vec::<String>::new();
                    for (layer, parent) in sprite.layers().iter().zip(atlas::layer_parents(sprite))
                    {
                        let path = match parent {
                            Some(parent) => format!("{}/{}", paths[parent], layer.name()),
                            None => layer.name().to_owned(),
                        };
                        paths.push(path);
                    }
                    for (path, _) in paths.iter().zip(&visible).filter(|(_, visible)| **visible) {
                        println!("{path}");
                    }
                }
                if std::mem::take(&mut list_tags) {
                    for tag in sprite.tags() {
                        println!("{}", tag.name());
                    }
                }
                if std::mem::take(&mut list_slices) {
                    for slice in sprite.slices() {
                        println!("{}", slice.name());
                    }
                }
                let split = std::mem::take(&mut filters.split);
                let layers = if let [name] = names.as_slice() {
                    vec![Some(find_layer(sprite, name, &path)?)]
                } else if split {
                    sprite
                        .layers()
                        .iter()
                        .zip(&visible)
                        .filter(|(layer, visible)| **visible && !layer.is_group())
                        .map(|(layer, _)| Some(layer.id()))
                        .collect()
                } else {
                    vec![None]
                };
                let split_slices = std::mem::take(&mut filters.split_slices);
                let slices = slice_parts(sprite, filters.slice.take(), split_slices, &path)?;
                documents.push(OpenDocument {
                    path,
                    editor,
                    layers,
                    split,
                    slices,
                    split_slices,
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
                settings.trim = options.trim;
                settings.template.clone_from(&options.filename);
                save(doc, &path, &settings)?;
            }
            Action::Script(path) => {
                if settings.preview {
                    println!("Would run script {}", path.display());
                    continue;
                }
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
            Action::Crop(bounds) => settings.crop = Some(bounds),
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
            Action::Layer(layer) => filters.layers.push(layer),
            Action::IgnoreLayer(layer) => filters.ignore.push(layer),
            Action::Split => filters.split = true,
            Action::OneFrame => filters.oneframe = true,
            Action::SplitTags => settings.split_tags = true,
            Action::SplitGrid => settings.split_grid = true,
            Action::Slice(name) => filters.slice = Some(name),
            Action::SplitSlices => filters.split_slices = true,
            Action::PlaySubtags => settings.play_subtags = true,
            Action::ExportTileset => settings.export_tileset = true,
            Action::Preview => {}
            Action::Columns(columns) => {
                options.columns = columns;
                options.layout = atlas::Layout::Rows;
            }
            Action::Rows(rows) => {
                options.rows = rows;
                options.layout = atlas::Layout::Columns;
            }
            Action::TrimSprite => options.trim_sprite = true,
            Action::TrimByGrid => options.trim_by_grid = true,
            Action::Extrude => options.extrude = true,
            Action::MergeDuplicates => options.merge_duplicates = true,
            Action::PowerOfTwo => options.power_of_two = true,
            Action::TagnameFormat(format) => options.tagname_format = format,
            Action::ListLayerHierarchy => {
                list_hierarchy = true;
                options.list_layers = true;
                options.layer_groups = true;
            }
            Action::ListSlices => {
                list_slices = true;
                options.list_slices = true;
            }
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
                    if settings.preview {
                        println!("Would write {}", target.display());
                        continue;
                    }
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
        let cropped = documents
            .iter()
            .map(|doc| {
                doc.slices
                    .iter()
                    .map(|part| {
                        part.as_ref()
                            .map(|(_, area)| {
                                let mut sprite = doc.editor.sprite().clone();
                                sprite.crop(*area).map(|()| sprite)
                            })
                            .transpose()
                    })
                    .collect::<std::result::Result<Vec<_>, _>>()
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut inputs = Vec::new();
        for (doc, cropped) in documents.iter().zip(&cropped) {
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
                for (part, copy) in doc.slices.iter().zip(cropped) {
                    inputs.push(atlas::Input {
                        path: &doc.path,
                        sprite: copy.as_ref().unwrap_or(sprite),
                        layer,
                        frames: range,
                        tag: tag.map(|tag| tag.name()).or(doc.range.map(|_| "Tag")),
                        slice: part.as_ref().map(|(name, _)| name.as_str()),
                    });
                }
            }
        }
        if verbose {
            eprintln!("Exporting sprite sheet");
        }
        if settings.split_tags {
            export_tag_sheets(&inputs, &mut options, settings.preview)?;
        } else {
            export_sheet(&inputs, &options, settings.preview)?;
        }
    }
    Ok(())
}

/// The parts a sprite is saved and exported as.
fn slice_parts(
    sprite: &Sprite,
    slice: Option<String>,
    split: bool,
    path: &Path,
) -> Result<Vec<Part>> {
    if let Some(name) = slice {
        let found = sprite
            .slices()
            .iter()
            .find(|slice| slice.name() == name)
            .ok_or_else(|| format!("slice {name:?} is missing from {}", path.display()))?;
        let area = slice_area(sprite, found).ok_or_else(|| {
            format!(
                "slice {name:?} has no visible bounds on frame 0 in {}",
                path.display()
            )
        })?;
        return Ok(vec![Some((name, area))]);
    }
    if !split {
        return Ok(vec![None]);
    }
    let parts = sprite
        .slices()
        .iter()
        .filter_map(|slice| Some(Some((slice.name().to_owned(), slice_area(sprite, slice)?))))
        .collect::<Vec<_>>();
    if parts.is_empty() {
        return Err(format!("--split-slices found no slice in {}", path.display()).into());
    }
    Ok(parts)
}

/// A slice's bounds on frame 0, clipped to the canvas. A hidden key has no width.
fn slice_area(sprite: &Sprite, slice: &pixelee_core::Slice) -> Option<Rect> {
    let bounds = slice.key_at(0)?.bounds();
    let left = i64::from(bounds.x()).max(0);
    let top = i64::from(bounds.y()).max(0);
    let right = (i64::from(bounds.x()) + i64::from(bounds.width())).min(i64::from(sprite.width));
    let bottom = (i64::from(bounds.y()) + i64::from(bounds.height())).min(i64::from(sprite.height));
    (right > left && bottom > top).then(|| Rect {
        x: left as i32,
        y: top as i32,
        w: (right - left) as u16,
        h: (bottom - top) as u16,
    })
}

fn find_layer(sprite: &Sprite, name: &str, path: &Path) -> Result<LayerId> {
    sprite
        .layers()
        .iter()
        .find(|layer| layer.name() == name)
        .map(|layer| layer.id())
        .ok_or_else(|| format!("layer {name:?} is missing from {}", path.display()).into())
}

/// Shows only `layers`, with their contents and the groups that hold them.
fn show_only(sprite: &mut Sprite, layers: &[LayerId]) -> Result<()> {
    let mut shown = vec![false; sprite.layers().len()];
    for &layer in layers {
        let visible = sprite.visible_layers(Some(layer), false);
        let position = sprite
            .layers()
            .iter()
            .position(|item| item.id() == layer)
            .ok_or("selected layer is missing from the sprite")?;
        let mut level = sprite.layers()[position].level();
        for (index, parent) in sprite.layers()[..position].iter().enumerate().rev() {
            if parent.is_group() && parent.level() < level {
                shown[index] = true;
                level = parent.level();
            }
        }
        for (shown, visible) in shown.iter_mut().zip(visible) {
            *shown |= visible;
        }
    }
    for (index, visible) in shown.into_iter().enumerate() {
        let id = sprite.layers()[index].id();
        sprite.set_layer_visible(id, visible)?;
    }
    Ok(())
}

fn export_sheet(
    inputs: &[atlas::Input<'_>],
    options: &atlas::Options,
    preview: bool,
) -> Result<()> {
    if preview {
        for path in options.image.iter().chain(&options.data) {
            println!("Would write {}", path.display());
        }
        return Ok(());
    }
    atlas::export_with_metadata(inputs, options, Some(&mut std::io::stdout().lock()))
}

/// Exports one sheet per tag name, with the tag in the output paths.
fn export_tag_sheets(
    inputs: &[atlas::Input<'_>],
    options: &mut atlas::Options,
    preview: bool,
) -> Result<()> {
    let mut names = Vec::new();
    for tag in inputs.iter().flat_map(|input| input.sprite.tags()) {
        if !names.contains(&tag.name()) {
            names.push(tag.name());
        }
    }
    if names.is_empty() {
        return export_sheet(inputs, options, preview);
    }
    let image = options.image.take();
    let data = options.data.take();
    for name in names {
        let tagged = inputs
            .iter()
            .filter_map(|input| {
                let tag = input.sprite.tags().iter().find(|tag| tag.name() == name)?;
                let from = tag.from().max(input.frames.0);
                let to = tag.to().min(input.frames.1);
                (from <= to).then_some(atlas::Input {
                    frames: (from, to),
                    tag: Some(tag.name()),
                    ..*input
                })
            })
            .collect::<Vec<_>>();
        if tagged.is_empty() {
            continue;
        }
        options.image = image.as_deref().map(|path| tag_path(path, name));
        options.data = data.as_deref().map(|path| tag_path(path, name));
        export_sheet(&tagged, options, preview)?;
    }
    Ok(())
}

/// Puts `tag` in place of `{tag}`, or before the extension as ` #tag`.
fn tag_path(path: &Path, tag: &str) -> PathBuf {
    let text = path.to_string_lossy();
    PathBuf::from(if text.contains("{tag}") {
        text.replace("{tag}", tag)
    } else {
        atlas::filename(
            "{path}/{title} #{tag}.{extension}",
            path,
            "",
            tag,
            tag,
            None,
            None,
        )
    })
}

fn save(doc: &mut OpenDocument, path: &Path, settings: &SaveSettings) -> Result<()> {
    if settings.export_tileset {
        return save_tilesets(doc, path, settings);
    }
    if let Some(bounds) = settings.crop {
        let mut sprite = doc.editor.sprite().clone();
        sprite.crop(bounds)?;
        doc.editor.session_mut().replace_sprite(sprite)?;
    }
    let original = doc.editor.sprite();
    for &layer in &doc.layers {
        let name = layer
            .and_then(|id| original.layer(id))
            .map_or("", |layer| layer.name());
        for part in &doc.slices {
            let mut copy = original.clone();
            if let Some((_, area)) = part {
                copy.crop(*area)?;
            }
            if let Some(layer) = layer {
                show_only(&mut copy, &[layer])?;
            }
            if settings.trim {
                trim_sprite(&mut copy)?;
            }
            for (tag, sprite) in variants(&copy, settings)? {
                let target = Target {
                    path,
                    source: &doc.path,
                    layer: name,
                    tag: tag.as_deref(),
                    slice: part.as_ref().map(|(name, _)| name.as_str()),
                    split: doc.split,
                    split_slices: doc.split_slices,
                };
                write_sprite(&doc.editor, &sprite, &target, settings)?;
            }
        }
    }
    Ok(())
}

/// The sprites one save writes: one per tag with `--split-tags`, in playback
/// order with `--play-subtags`.
fn variants(sprite: &Sprite, settings: &SaveSettings) -> Result<Vec<(Option<String>, Sprite)>> {
    if settings.split_tags && !sprite.tags().is_empty() {
        let last = sprite.frames().len() as u16 - 1;
        return sprite
            .tags()
            .iter()
            .enumerate()
            .map(|(index, tag)| {
                let order = if settings.play_subtags {
                    playback_order(sprite, Some(index))?
                } else {
                    (tag.from().min(last)..=tag.to().min(last)).collect()
                };
                Ok((Some(tag.name().to_owned()), arrange(sprite, &order)?))
            })
            .collect();
    }
    if settings.play_subtags {
        return Ok(vec![(
            None,
            arrange(sprite, &playback_order(sprite, None)?)?,
        )]);
    }
    Ok(vec![(None, sprite.clone())])
}

fn playback_order(sprite: &Sprite, tag: Option<usize>) -> Result<Vec<u16>> {
    let mut playback = sprite.export_playback(tag, None, None, true)?;
    let order = playback
        .by_ref()
        .take(usize::from(u16::MAX))
        .collect::<Vec<_>>();
    if playback.next().is_some() {
        return Err("the playback order has too many frames".into());
    }
    Ok(order)
}

/// A copy of `sprite` holding the frames of `order`. A contiguous run keeps
/// the tags; any other order drops them.
fn arrange(sprite: &Sprite, order: &[u16]) -> Result<Sprite> {
    let mut result = sprite.clone();
    let count = sprite.frames().len() as u16;
    let contiguous = order.windows(2).all(|pair| pair[1] == pair[0] + 1);
    if let (true, Some(&first), Some(&last)) = (contiguous, order.first(), order.last()) {
        if last + 1 < count {
            result.delete_frame_range(last + 1..=count - 1)?;
        }
        if first > 0 {
            result.delete_frame_range(0..=first - 1)?;
        }
        return Ok(result);
    }
    while !result.tags().is_empty() {
        result.remove_tag(0)?;
    }
    for &frame in order {
        result.insert_frame(result.frames().len() as u16, 1, Some(frame))?;
    }
    result.delete_frame_range(0..=count - 1)?;
    Ok(result)
}

/// Where one save goes and what names its files.
struct Target<'a> {
    path: &'a Path,
    /// The opened file, which names the parts of a placeholder `path`.
    source: &'a Path,
    layer: &'a str,
    tag: Option<&'a str>,
    slice: Option<&'a str>,
    split: bool,
    split_slices: bool,
}

fn write_sprite(
    editor: &Document,
    sprite: &Sprite,
    target: &Target<'_>,
    settings: &SaveSettings,
) -> Result<()> {
    let sequence = format_for_path(target.path)
        .is_some_and(|format| format.capabilities().contains(Capabilities::SEQUENCES))
        && sprite.frames().len() > 1;
    let named = target.split || target.split_slices || target.tag.is_some();
    let default = if named {
        format!(
            "{{path}}/{{title}}{}{}{}{}.{{extension}}",
            if target.split { " ({layer})" } else { "" },
            if target.split_slices {
                " ({slice})"
            } else {
                ""
            },
            if target.tag.is_some() { " #{tag}" } else { "" },
            if sequence { " {frame}" } else { "" },
        )
    } else {
        "{fullname}".to_owned()
    };
    let text = target.path.to_string_lossy();
    let placeholders = settings.template.is_empty() && text.contains('{');
    let (pattern, path) = if !settings.template.is_empty() {
        (settings.template.as_str(), target.path)
    } else if placeholders {
        (text.as_ref(), target.source)
    } else {
        (default.as_str(), target.path)
    };
    let explicit = named || placeholders || !settings.template.is_empty();
    let pattern = pattern.replace("{slice}", target.slice.unwrap_or_default());
    let pattern = pattern.as_str();
    let cells = if settings.split_grid {
        grid_cells(sprite)?
    } else {
        vec![None]
    };
    for (cell, bounds) in cells.into_iter().enumerate() {
        let cropped;
        let sprite = if let Some(bounds) = bounds {
            let mut copy = sprite.clone();
            copy.crop(bounds)?;
            cropped = copy;
            &cropped
        } else {
            sprite
        };
        let mark = |destination: PathBuf| {
            if bounds.is_some() {
                cell_path(&destination, cell)
            } else {
                destination
            }
        };
        if sequence {
            for frame in 0..sprite.frames().len() as u16 {
                let destination = if explicit {
                    let tags = sprite
                        .tags()
                        .iter()
                        .filter(|tag| (tag.from()..=tag.to()).contains(&frame));
                    let inner = tags.clone().min_by_key(|tag| tag.to() - tag.from());
                    let outer = tags.max_by_key(|tag| tag.to() - tag.from());
                    let (inner_name, outer_name, tag_frame) = match target.tag {
                        Some(tag) => (tag, tag, frame),
                        None => (
                            inner.map_or("", |tag| tag.name()),
                            outer.map_or("", |tag| tag.name()),
                            inner.map_or(frame, |tag| frame - tag.from()),
                        ),
                    };
                    let name = PathBuf::from(atlas::filename(
                        pattern,
                        path,
                        target.layer,
                        inner_name,
                        outer_name,
                        Some(frame),
                        Some(tag_frame),
                    ));
                    if pattern.contains("{frame") || pattern.contains("{tagframe") {
                        name
                    } else {
                        numbered_path(&name, frame, false)?
                    }
                } else {
                    numbered_path(target.path, frame, true)?
                };
                let destination = mark(destination);
                if settings.preview {
                    println!("Would write {}", destination.display());
                    continue;
                }
                pixelee_codecs::save_frame(sprite, frame, &destination)?;
            }
        } else {
            let tag = target.tag.unwrap_or_default();
            let destination = mark(PathBuf::from(atlas::filename(
                pattern,
                path,
                target.layer,
                tag,
                tag,
                None,
                None,
            )));
            if settings.preview {
                println!("Would write {}", destination.display());
                continue;
            }
            #[cfg(feature = "scripting")]
            if let Some(job) = crate::scripting::formats::start_save(sprite, &destination) {
                job.wait()
                    .map_err(|error| format!("{}: {error}", destination.display()))?;
                continue;
            }
            editor
                .session()
                .save_copy(sprite, &destination)
                .map_err(|error| format!("{}: {error}", destination.display()))?;
        }
    }
    Ok(())
}

/// The canvas part of each grid cell, row by row.
fn grid_cells(sprite: &Sprite) -> Result<Vec<Option<Rect>>> {
    let grid = sprite.grid();
    if grid.is_empty() {
        return Err("--split-grid requires a sprite grid".into());
    }
    let step = (i32::from(grid.width()), i32::from(grid.height()));
    let size = (i32::from(sprite.width), i32::from(sprite.height));
    let start = |origin: i32, step: i32| {
        let offset = origin.rem_euclid(step);
        if offset > 0 { offset - step } else { 0 }
    };
    let mut cells = Vec::new();
    let mut y = start(grid.y(), step.1);
    while y < size.1 {
        let mut x = start(grid.x(), step.0);
        while x < size.0 {
            let (left, top) = (x.max(0), y.max(0));
            let (right, bottom) = ((x + step.0).min(size.0), (y + step.1).min(size.1));
            cells.push(Some(Rect {
                x: left,
                y: top,
                w: (right - left) as u16,
                h: (bottom - top) as u16,
            }));
            x += step.0;
        }
        y += step.1;
    }
    Ok(cells)
}

/// `path` with `-cell` added to its file stem.
fn cell_path(path: &Path, cell: usize) -> PathBuf {
    let text = path.to_string_lossy();
    PathBuf::from(match path.extension() {
        Some(extension) => {
            let extension = extension.to_string_lossy();
            let stem = &text[..text.len() - extension.len() - 1];
            format!("{stem}-{cell}.{extension}")
        }
        None => format!("{text}-{cell}"),
    })
}

/// Saves the tileset of each visible tilemap layer.
fn save_tilesets(doc: &mut OpenDocument, path: &Path, settings: &SaveSettings) -> Result<()> {
    let sprite = doc.editor.sprite();
    let layers = sprite
        .layers()
        .iter()
        .zip(sprite.visible_layers(None, false))
        .filter(|(layer, visible)| *visible && layer.is_tilemap())
        .map(|(layer, _)| (layer.id(), layer.name().to_owned()))
        .collect::<Vec<_>>();
    if layers.is_empty() {
        return Err(format!("{} has no visible tilemap layer", doc.path.display()).into());
    }
    let default = if layers.len() > 1 {
        "{path}/{title} ({layer}).{extension}"
    } else {
        "{fullname}"
    };
    let pattern = if settings.template.is_empty() {
        default
    } else {
        settings.template.as_str()
    };
    let active = doc.editor.layer();
    let mut result = Ok(());
    for (id, name) in &layers {
        let destination = PathBuf::from(atlas::filename(pattern, path, name, "", "", None, None));
        if settings.preview {
            println!("Would write {}", destination.display());
            continue;
        }
        doc.editor.set_layer(*id);
        result = pixelee_editor::commands::tileset::export_tileset(&doc.editor)
            .map_err(Into::into)
            .and_then(|tileset| {
                doc.editor
                    .session()
                    .save_copy(&tileset, &destination)
                    .map_err(|error| format!("{}: {error}", destination.display()).into())
            });
        if result.is_err() {
            break;
        }
    }
    if let Some(layer) = active {
        doc.editor.set_layer(layer);
    }
    result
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
