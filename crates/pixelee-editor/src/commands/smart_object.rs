// SPDX-License-Identifier: GPL-2.0-only

//! Place Linked (Smart Object) and Convert To: Smart Object, Separate Smart
//! Objects and Group. Frontends show the file dialogs and pass the chosen
//! paths; these commands supply the defaults. Rotate, Flip and the Layer
//! Properties fields edit a Smart Object's transform instead of its pixels.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pixelee_codecs::{Error, Project, Result};
use pixelee_core::rotate::{Flip, Turn};
use pixelee_core::smart_object::{FrameTransform, SourceStamp, protected_layer as protected};
use pixelee_core::{
    CelRange, CelRef, CelTarget, GroupExpansion, Layer, LayerFlag, LayerId, LinkedCels, Rect, Rgba,
    SmartObject, Sprite,
};

use crate::commands::range::{FlipPlan, LOCKED, TurnPlan, merge, turn_for};
use crate::commands::sprite::{flip_sprite, rotate_sprite};
use crate::smart_object::{Sources, normalize, resolve_source_path};
use crate::{Document, Edit, Region, Session};

/// The extensions the Place dialog lists.
pub const SOURCE_EXTENSIONS: [&str; 2] = ["ase", "aseprite"];

/// The extension a converted source gets when its name has none.
pub const SOURCE_EXTENSION: &str = "aseprite";

/// Where Place, Convert and Separate open their dialogs: the host's folder.
pub fn dialog_folder(host_path: Option<&Path>) -> Option<PathBuf> {
    host_path?
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

/// The options of Place Linked (Smart Object).
#[derive(Clone, Debug, Default)]
pub struct Place<'a> {
    /// The file as given; tried as a full path first, then as written.
    pub filename: &'a str,
    /// The layer name; the file title by default.
    pub name: Option<String>,
    /// The top-left corner; centred by default.
    pub position: Option<(i32, i32)>,
    /// The active layer, which the new layer goes above.
    pub above: Option<LayerId>,
    /// The host document's file, to refuse placing it into itself.
    pub host_path: Option<&'a Path>,
}

/// The result of a command that adds Smart Object layers.
#[derive(Debug)]
pub struct Placed {
    pub edit: Option<Edit>,
    /// The new layers with their source files, bottom to top. Frontends make
    /// the last one active and watch the files.
    pub layers: Vec<(LayerId, PathBuf)>,
}

/// A Convert To target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConvertTarget {
    SmartObject,
    SeparateSmartObjects,
    Group,
}

impl ConvertTarget {
    /// The target named by a `to` parameter.
    pub fn parse(to: &str) -> Option<Self> {
        match to {
            "smartobject" | "smart_object" => Some(Self::SmartObject),
            "separatesmartobjects" | "separate_smart_objects" => Some(Self::SeparateSmartObjects),
            "group" => Some(Self::Group),
            _ => None,
        }
    }

    /// Whether the command is enabled for the selected `layers`.
    pub fn available(self, sprite: &Sprite, layers: &[LayerId]) -> bool {
        let selected = selected(sprite, layers);
        match (self, selected.as_slice()) {
            (_, []) => false,
            (Self::SmartObject, [layer]) => {
                !layer.is_smart_object() && !layer.flags().contains(LayerFlag::Reference)
            }
            (Self::SmartObject, _) => true,
            (Self::SeparateSmartObjects, layers) => layers.len() > 1,
            (Self::Group, [layer]) => layer.is_smart_object(),
            (Self::Group, _) => true,
        }
    }
}

/// `name` made safe as a file name: each of `/ \ : * ? " < > |` becomes
/// `_`, and an empty name becomes `layer`.
pub fn sanitize_file_name(name: &str) -> String {
    if name.is_empty() {
        return "layer".to_owned();
    }
    name.chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

/// The file name the Convert to Smart Object dialog suggests: the layer's
/// name for one layer, otherwise `SmartObject`.
pub fn suggested_source_name(sprite: &Sprite, layers: &[LayerId]) -> String {
    match selected(sprite, layers).as_slice() {
        [layer] => format!("{}.{SOURCE_EXTENSION}", sanitize_file_name(layer.name())),
        _ => format!("SmartObject.{SOURCE_EXTENSION}"),
    }
}

/// The file Convert to Smart Object writes without a dialog:
/// `<temp>/<name>_<ticks>.aseprite`, where the name is the layer's for one
/// layer and `smart_object` for several.
pub fn headless_source_path(
    temp: &Path,
    sprite: &Sprite,
    layers: &[LayerId],
    ticks: u128,
) -> PathBuf {
    let name = match selected(sprite, layers).as_slice() {
        [layer] => sanitize_file_name(layer.name()),
        _ => "smart_object".to_owned(),
    };
    temp.join(format!("{name}_{ticks}.{SOURCE_EXTENSION}"))
}

/// `path` with `.aseprite` added when it has no extension.
pub fn source_file_path(path: &Path) -> PathBuf {
    if path.extension().is_some() {
        path.to_path_buf()
    } else {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".{SOURCE_EXTENSION}"));
        PathBuf::from(name)
    }
}

/// The folder Separate Smart Objects writes to: the `folder` parameter, the
/// dialog's choice, the host's folder, or else `temp`.
pub fn separate_folder(
    folder: Option<&Path>,
    chosen: Option<&Path>,
    host_path: Option<&Path>,
    temp: &Path,
) -> PathBuf {
    folder
        .or(chosen)
        .map(Path::to_path_buf)
        .or_else(|| dialog_folder(host_path))
        .unwrap_or_else(|| temp.to_path_buf())
}

/// Whether Flatten is disabled: the sprite has a Smart Object, whose
/// pixels only Convert to Group may turn into plain layers.
pub fn flatten_blocked(sprite: &Sprite) -> bool {
    sprite.layers().iter().any(Layer::is_smart_object)
}

/// Whether Merge Down is disabled for `layer`: it or the layer below is a
/// Smart Object or reference layer.
pub fn merge_down_blocked(sprite: &Sprite, layer: LayerId) -> bool {
    let layers = sprite.layers();
    let Some(at) = layers.iter().position(|item| item.id() == layer) else {
        return false;
    };
    let level = layers[at].level();
    let below = layers[..at]
        .iter()
        .rev()
        .take_while(|item| item.level() >= level)
        .find(|item| item.level() == level);
    protected(&layers[at]) || below.is_some_and(protected)
}

/// Whether the background conversions are disabled for `layer`: it is a
/// Smart Object or reference layer.
pub fn background_blocked(sprite: &Sprite, layer: LayerId) -> bool {
    sprite.layer(layer).is_some_and(protected)
}

/// A transform edit of Smart Objects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SmartTransform {
    /// Turn clockwise by any finite number of degrees.
    Rotate(f64),
    Flip(Flip),
    /// The Layer Properties fields.
    Fields(TransformFields),
    /// Multiply both scales by a positive ratio, as the Scale handle does.
    /// Each scale keeps its sign and stays within [`SCALE_LIMITS`].
    Scale(f64),
}

/// The smallest and largest scale magnitude a Scale edit gives.
pub const SCALE_LIMITS: (f64, f64) = (0.01, 64.0);

/// The Layer Properties transform fields the user changed; `None` keeps a
/// field as it is in each targeted frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TransformFields {
    /// Reset Transform: scale 1, angle 0 and no flips, keeping the
    /// position. The other fields apply after it.
    pub reset: bool,
    pub angle: Option<f64>,
    /// Ignored when less than 0.01 either way.
    pub scale_x: Option<f64>,
    /// Ignored when less than 0.01 either way.
    pub scale_y: Option<f64>,
    pub flip_h: Option<bool>,
    pub flip_v: Option<bool>,
}

impl TransformFields {
    fn apply(&self, mut frame: FrameTransform) -> FrameTransform {
        if self.reset {
            frame.scale = (1.0, 1.0);
            frame.angle = 0.0;
            (frame.flip_h, frame.flip_v) = (false, false);
        }
        if let Some(angle) = self.angle {
            frame.angle = angle;
        }
        let usable = |scale: &f64| scale.abs() >= 0.01;
        if let Some(scale) = self.scale_x.filter(usable) {
            frame.scale.0 = scale;
        }
        if let Some(scale) = self.scale_y.filter(usable) {
            frame.scale.1 = scale;
        }
        frame.flip_h = self.flip_h.unwrap_or(frame.flip_h);
        frame.flip_v = self.flip_v.unwrap_or(frame.flip_v);
        frame
    }
}

impl SmartTransform {
    /// `frame` with this change applied, as a commit stores it; previews use
    /// it too.
    pub fn frame(&self, mut frame: FrameTransform) -> FrameTransform {
        match self {
            Self::Rotate(degrees) => frame.turned(*degrees),
            Self::Flip(flip) => frame.mirrored(*flip),
            Self::Fields(fields) => fields.apply(frame),
            Self::Scale(ratio) => {
                let scaled = |scale: f64| {
                    let (low, high) = SCALE_LIMITS;
                    (scale.abs() * ratio).clamp(low, high).copysign(scale)
                };
                frame.scale = (scaled(frame.scale.0), scaled(frame.scale.1));
                frame
            }
        }
    }

    fn check(&self) -> Result<()> {
        match self {
            Self::Rotate(degrees) if !degrees.is_finite() => turn_for(*degrees).map(|_| ()),
            Self::Scale(ratio) if !ratio.is_finite() || *ratio <= 0.0 => {
                Err(Error::Invalid("scale ratio must be positive"))
            }
            _ => Ok(()),
        }
    }
}

/// Which Smart Objects a transform edit targets.
#[derive(Clone, Copy, Debug)]
pub enum TransformScope<'a> {
    /// Every visible, editable Smart Object of the range, with groups
    /// expanded unless a descendant is selected, in each selected frame
    /// that has a cel.
    Range(&'a CelRange),
    /// One cel.
    Cel { layer: LayerId, frame: u16 },
    /// Chosen frames of chosen layers, each frame getting an override, as
    /// a handle drag over a range targets them. Layers that are not Smart
    /// Objects and frames without a cel are skipped.
    Frames(&'a [(LayerId, Vec<u16>)]),
}

/// A Smart Object a transform edit changes, with its loaded source.
struct SmartEdit {
    layer: LayerId,
    /// The frames that get overrides, or `None` for the layer transform.
    frames: Option<Vec<u16>>,
    source: Arc<Sprite>,
}

/// The visible, editable Smart Objects of `range` with the selected frames
/// that have a cel.
fn range_targets(sprite: &Sprite, range: &CelRange) -> Vec<(LayerId, Vec<u16>)> {
    let cels = range.cels_where(
        sprite,
        GroupExpansion::WithoutSelectedDescendants,
        LinkedCels::EachFrame,
        |state| state.visible && state.editable && state.layer.is_smart_object(),
    );
    let mut targets: Vec<(LayerId, Vec<u16>)> = Vec::new();
    for CelRef { layer, frame } in cels {
        match targets.last_mut() {
            Some((last, frames)) if *last == layer => frames.push(frame),
            _ => targets.push((layer, vec![frame])),
        }
    }
    targets
}

/// The targets of `scope`. A cel must exist in the sprite; a hidden or
/// locked Smart Object is refused, and an empty slot targets nothing.
fn scope_targets(sprite: &Sprite, scope: TransformScope) -> Result<Vec<(LayerId, Vec<u16>)>> {
    match scope {
        TransformScope::Range(range) => Ok(range_targets(sprite, range)),
        TransformScope::Frames(targets) => Ok(targets
            .iter()
            .filter(|(layer, _)| sprite.layer(*layer).is_some_and(Layer::is_smart_object))
            .map(|(layer, frames)| {
                let frames = frames
                    .iter()
                    .copied()
                    .filter(|&frame| sprite.cel(frame, *layer).is_some())
                    .collect::<Vec<_>>();
                (*layer, frames)
            })
            .filter(|(_, frames)| !frames.is_empty())
            .collect()),
        TransformScope::Cel { layer, frame } => {
            if usize::from(frame) >= sprite.frames().len() {
                return Err(Error::Invalid("missing frame"));
            }
            let states = sprite.layer_states();
            let state = states
                .iter()
                .find(|state| state.layer.id() == layer)
                .ok_or(Error::Invalid("missing layer"))?;
            if !state.layer.is_smart_object() {
                return Err(Error::Invalid("Layer is not a smart object"));
            }
            if !state.visible || !state.editable {
                return Err(Error::Invalid(LOCKED));
            }
            Ok(match sprite.cel(frame, layer) {
                Some(_) => vec![(layer, vec![frame])],
                None => Vec::new(),
            })
        }
    }
}

/// The edits for `targets`, skipping Smart Objects whose source cannot be
/// loaded so their transform keeps matching their pixels. With a range or
/// several frames each frame gets an override; otherwise the layer
/// transform changes.
fn plan_edits(
    sprite: &Sprite,
    targets: Vec<(LayerId, Vec<u16>)>,
    per_frame: bool,
    sources: &mut Sources,
) -> Vec<SmartEdit> {
    let per_frame = per_frame || sprite.frames().len() > 1;
    targets
        .into_iter()
        .filter_map(|(layer, frames)| {
            let object = sprite.layer(layer)?.smart_object_data()?;
            let source = load_source(object, sources).ok()?;
            Some(SmartEdit {
                layer,
                frames: per_frame.then_some(frames),
                source,
            })
        })
        .collect()
}

/// Applies `change` to each edit's transforms and renders the frames that
/// changed. A layer-wide edit also changes the frame 0 override, if any.
fn run_edits(
    sprite: &mut Sprite,
    edits: &[SmartEdit],
    change: &SmartTransform,
) -> Result<Option<Region>> {
    let mut region = None;
    for edit in edits {
        let old = sprite
            .layer(edit.layer)
            .and_then(Layer::smart_object_data)
            .ok_or(Error::Invalid("missing Smart Object layer"))?
            .clone();
        let mut updated = old.clone();
        match &edit.frames {
            None => {
                let mut transform = updated.transform();
                transform.frame = change.frame(transform.frame);
                updated.set_transform(transform)?;
                if let Some(frame) = updated.frame_override(0) {
                    updated.set_frame_override(0, Some(change.frame(frame)))?;
                }
            }
            Some(frames) => {
                for &frame in frames {
                    let base = updated.frame_transform(frame).frame;
                    updated.set_frame_override(frame, Some(change.frame(base)))?;
                }
            }
        }
        if updated == old {
            continue;
        }
        let before = drawn_cels(sprite, edit.layer);
        sprite.update_smart_object_timeline(edit.layer, &edit.source, |object| {
            *object = updated;
            Ok(())
        })?;
        let changed = changed_frames(&before, &drawn_cels(sprite, edit.layer));
        let layer_region = match (&edit.frames, changed.as_slice()) {
            (_, []) => Region::Metadata,
            (Some(_), [(frame, area)]) => Region::Frame {
                frame: *frame,
                area: *area,
            },
            _ => Region::Document,
        };
        region = Some(merge(region, layer_region));
    }
    Ok(region)
}

type DrawnCel = Option<(Rect, pixelee_core::Image)>;

/// Each frame's cel of `layer`: its canvas area and pixels.
fn drawn_cels(sprite: &Sprite, layer: LayerId) -> Vec<DrawnCel> {
    (0..sprite.frames().len() as u16)
        .map(|frame| {
            let cel = sprite.cel(frame, layer)?;
            let image = sprite.image(frame, layer)?;
            let area = Rect {
                x: i32::from(cel.x),
                y: i32::from(cel.y),
                w: image.width(),
                h: image.height(),
            };
            Some((area, image.clone()))
        })
        .collect()
}

/// The frames whose cel changed, each with the area it covered before and
/// after.
fn changed_frames(before: &[DrawnCel], after: &[DrawnCel]) -> Vec<(u16, Rect)> {
    let area = |cel: &DrawnCel| cel.as_ref().map(|(area, _)| *area);
    before
        .iter()
        .zip(after)
        .enumerate()
        .filter(|(_, (old, new))| old != new)
        .filter_map(|(frame, (old, new))| {
            let area = match (area(old), area(new)) {
                (Some(a), Some(b)) => crate::session::union(a, b),
                (a, b) => a.or(b)?,
            };
            Some((frame as u16, area))
        })
        .collect()
}

impl Session {
    /// Rotates, flips or sets the Layer Properties fields of the Smart
    /// Objects of `scope`, as one undo step. A Smart Object whose source
    /// cannot be loaded is skipped. Any finite angle is allowed.
    pub fn transform_smart_objects(
        &mut self,
        scope: TransformScope,
        change: SmartTransform,
        mut sources: Sources,
    ) -> Result<Option<Edit>> {
        change.check()?;
        let sprite = self.sprite();
        let targets = scope_targets(sprite, scope)?;
        if targets.is_empty() {
            return match scope {
                TransformScope::Range(_) => Err(Error::Invalid(LOCKED)),
                TransformScope::Cel { .. } | TransformScope::Frames(_) => Ok(None),
            };
        }
        let per_frame = !matches!(scope, TransformScope::Cel { .. });
        let edits = plan_edits(sprite, targets, per_frame, &mut sources);
        self.apply(|sprite| run_edits(sprite, &edits, &change))
    }

    /// [`Session::flip_range`] that also mirrors the range's Smart Objects
    /// when no selection is shown, as one undo step.
    pub fn flip_range_with_sources(
        &mut self,
        range: &CelRange,
        flip: Flip,
        background: Rgba,
        mut sources: Sources,
    ) -> Result<Option<Edit>> {
        let sprite = self.sprite();
        let plan = FlipPlan::new(sprite, range, background)?;
        let targets = match sprite.selection().active() {
            Some(_) => Vec::new(),
            None => range_targets(sprite, range),
        };
        if plan.is_empty() && targets.is_empty() {
            return Err(Error::Invalid(LOCKED));
        }
        let edits = plan_edits(sprite, targets, true, &mut sources);
        self.apply(|sprite| {
            let pixels = plan.run(sprite, flip)?;
            let smart = run_edits(sprite, &edits, &SmartTransform::Flip(flip))?;
            Ok(match (pixels, smart) {
                (Some(pixels), Some(smart)) => Some(pixels.merge(smart)),
                (pixels, smart) => pixels.or(smart),
            })
        })
    }

    /// [`Session::rotate_range`] that also turns the range's Smart Objects
    /// when no selection is shown, as one undo step. Any finite angle is
    /// allowed when only Smart Objects are targeted.
    pub fn rotate_range_with_sources(
        &mut self,
        range: &CelRange,
        degrees: f64,
        mut sources: Sources,
    ) -> Result<Option<Edit>> {
        let sprite = self.sprite();
        let cels: Vec<_> = range
            .cels_for(sprite, CelTarget::Pixels)
            .into_iter()
            .filter(|cel| !sprite.layer(cel.layer).is_some_and(Layer::is_tilemap))
            .collect();
        let targets = match sprite.selection().active() {
            Some(_) => Vec::new(),
            None => range_targets(sprite, range),
        };
        if cels.is_empty() && targets.is_empty() {
            return Err(Error::Invalid(LOCKED));
        }
        let change = SmartTransform::Rotate(degrees);
        change.check()?;
        let plan = match cels.is_empty() {
            true => None,
            false => turn_for(degrees)?
                .map(|turn| TurnPlan::new(sprite, &cels, turn))
                .transpose()?,
        };
        let edits = plan_edits(sprite, targets, true, &mut sources);
        self.apply(|sprite| {
            let pixels = plan.map(|plan| plan.run(sprite)).transpose()?;
            let smart = run_edits(sprite, &edits, &change)?;
            Ok(match (pixels, smart) {
                (Some(pixels), Some(smart)) => Some(pixels.merge(smart)),
                (pixels, smart) => pixels.or(smart),
            })
        })
    }

    /// Turns the whole canvas like `SpriteCommand::Rotate`, then renders
    /// each Smart Object whose source loads from its turned transform. The
    /// others keep their turned pixels.
    pub fn rotate_canvas_with_sources(
        &mut self,
        turn: Turn,
        sources: Sources,
    ) -> Result<Option<Edit>> {
        self.change_canvas(|sprite| rotate_sprite(sprite, turn), sources)
    }

    /// Mirrors the whole canvas like `SpriteCommand::Flip`, with Smart
    /// Objects as in [`Session::rotate_canvas_with_sources`].
    pub fn flip_canvas_with_sources(
        &mut self,
        flip: Flip,
        sources: Sources,
    ) -> Result<Option<Edit>> {
        self.change_canvas(|sprite| flip_sprite(sprite, flip), sources)
    }

    fn change_canvas(
        &mut self,
        change: impl FnOnce(&mut Sprite) -> Result<()>,
        mut sources: Sources,
    ) -> Result<Option<Edit>> {
        let loaded: Vec<(LayerId, Arc<Sprite>)> = self
            .sprite()
            .layers()
            .iter()
            .filter_map(|layer| {
                let object = layer.smart_object_data()?;
                Some((layer.id(), load_source(object, &mut sources).ok()?))
            })
            .collect();
        self.apply(|sprite| {
            change(sprite)?;
            for (layer, source) in &loaded {
                sprite.sync_smart_object_timeline(*layer, source)?;
            }
            Ok(Some(Region::Document))
        })
    }

    /// Places the file as a new Smart Object above the active layer, with a
    /// cel for every host frame, as one undo step.
    pub fn place_smart_object(&mut self, place: Place, sources: Sources) -> Result<Placed> {
        let raw = PathBuf::from(place.filename);
        let full = match sources.host_folder {
            Some(folder) if raw.is_relative() => normalize(&folder.join(&raw)),
            _ => normalize(&raw),
        };
        let path = [full, raw]
            .into_iter()
            .find(|path| sources.files.info(path).is_some_and(|info| info.is_file))
            .ok_or_else(|| {
                failure(format!(
                    "PlaceSmartObject: File not found: {}",
                    place.filename
                ))
            })?;
        if place.host_path.is_some_and(|host| same_file(host, &path)) {
            return Err(Error::Invalid(
                "PlaceSmartObject: Cannot place document into itself",
            ));
        }
        let (source, stamp) = sources.cache.source(&path, sources.files).map_err(|_| {
            failure(format!(
                "PlaceSmartObject: Failed to load file: {}",
                path.display()
            ))
        })?;
        let name = place.name.unwrap_or_else(|| file_title(&path));
        let sprite = self.sprite();
        let (x, y) = place.position.unwrap_or((
            i32::from(sprite.width) / 2 - i32::from(source.width) / 2,
            i32::from(sprite.height) / 2 - i32::from(source.height) / 2,
        ));
        let mut object = SmartObject::new(path.to_string_lossy());
        let mut transform = object.transform();
        transform.frame.position = (f64::from(x), f64::from(y));
        object.set_transform(transform)?;
        object.set_source_stamp(stamp);
        let layer = Layer::smart_object(name, object);
        let mut placed = None;
        let edit = self.apply(|sprite| {
            let id = sprite.insert_layer_after(layer, place.above)?;
            sprite.sync_smart_object_timeline(id, &source)?;
            placed = Some(id);
            Ok(Some(Region::Document))
        })?;
        Ok(Placed {
            edit,
            layers: vec![(placed.expect("placed layer"), path)],
        })
    }

    /// Saves `layers` to a new source at `path` (with `.aseprite` added when
    /// it has no extension), then replaces them with one Smart Object at the
    /// origin above the top one, as one undo step. The file is written
    /// before the document changes, so undo keeps it.
    pub fn convert_to_smart_object(
        &mut self,
        layers: &[LayerId],
        path: &Path,
        mut sources: Sources,
    ) -> Result<Placed> {
        if !ConvertTarget::SmartObject.available(self.sprite(), layers) {
            return Err(Error::Invalid("Cannot convert to smart object"));
        }
        let roots = self.sprite().layer_roots(layers)?;
        let path = source_file_path(path);
        let (source, stamp) = save_source(self.sprite(), &roots, &path, &mut sources)?;
        let name = match selected(self.sprite(), layers).as_slice() {
            [layer] => layer.name().to_owned(),
            _ => file_title(&path),
        };
        let top = *roots.last().expect("convertible layers");
        let mut placed = None;
        let edit = self.apply(|sprite| {
            let id = sprite.insert_layer_after(smart_layer(name, &path, stamp), Some(top))?;
            for &root in &roots {
                sprite.remove_layer(root)?;
            }
            sprite.sync_smart_object_timeline(id, &source)?;
            placed = Some(id);
            Ok(Some(Region::Document))
        })?;
        Ok(Placed {
            edit,
            layers: vec![(placed.expect("converted layer"), path)],
        })
    }

    /// Saves each selected layer, with its descendants, to its own source
    /// in `folder` and replaces it with a Smart Object, as one undo step.
    /// Existing files are never replaced: a taken name gets `_2`, `_3` and
    /// so on. Layers that are already Smart Objects are skipped.
    pub fn separate_smart_objects(
        &mut self,
        layers: &[LayerId],
        folder: &Path,
        mut sources: Sources,
    ) -> Result<Placed> {
        if !ConvertTarget::SeparateSmartObjects.available(self.sprite(), layers) {
            return Err(Error::Invalid("Cannot convert to separate smart objects"));
        }
        let sprite = self.sprite();
        let mut saved = Vec::new();
        for root in sprite.layer_roots(layers)? {
            let layer = sprite.layer(root).expect("selected layer");
            if layer.is_smart_object() {
                continue;
            }
            let base = sanitize_file_name(layer.name());
            // Each file is written before the next name is chosen, so two
            // layers with the same name get different files.
            let path = (1u32..)
                .map(|count| {
                    let name = if count == 1 {
                        base.clone()
                    } else {
                        format!("{base}_{count}")
                    };
                    folder.join(format!("{name}.{SOURCE_EXTENSION}"))
                })
                .find(|path| sources.files.info(path).is_none())
                .expect("a free file name");
            let (source, stamp) = save_source(sprite, &[root], &path, &mut sources)?;
            saved.push((root, layer.name().to_owned(), path, source, stamp));
        }
        let mut placed = Vec::new();
        let edit = self.apply(|sprite| {
            if saved.is_empty() {
                return Ok(None);
            }
            for (root, name, path, source, stamp) in &saved {
                let id = sprite
                    .insert_layer_after(smart_layer(name.clone(), path, *stamp), Some(*root))?;
                sprite.remove_layer(*root)?;
                sprite.sync_smart_object_timeline(id, source)?;
                placed.push((id, path.clone()));
            }
            Ok(Some(Region::Document))
        })?;
        Ok(Placed {
            edit,
            layers: placed,
        })
    }

    /// Convert to Group: unpacks one Smart Object into a group of its
    /// source's layers, or puts two or more layers into a new group named
    /// "Group". One undo step; returns the group.
    pub fn convert_to_group(
        &mut self,
        layers: &[LayerId],
        mut sources: Sources,
    ) -> Result<(Option<Edit>, LayerId)> {
        if !ConvertTarget::Group.available(self.sprite(), layers) {
            return Err(Error::Invalid("Cannot convert to group"));
        }
        let roots = self.sprite().layer_roots(layers)?;
        let unpack = match selected(self.sprite(), layers).as_slice() {
            [layer] => layer
                .smart_object_data()
                .map(|object| (layer.id(), object.clone())),
            _ => None,
        };
        if let Some((id, object)) = unpack {
            let source = load_for_unpack(&object, &mut sources)?;
            let mut group = None;
            let edit = self.apply(|sprite| {
                group = Some(sprite.unpack_smart_object(id, &source)?);
                Ok(Some(Region::Document))
            })?;
            return Ok((edit, group.expect("unpacked group")));
        }
        let top = *roots.last().expect("grouped layers");
        let mut group = None;
        let edit = self.apply(|sprite| {
            let id = sprite.insert_layer_after(Layer::group("Group"), Some(top))?;
            for &root in &roots {
                sprite.restack_layer(root, Some(id), None)?;
            }
            group = Some(id);
            Ok(Some(Region::Document))
        })?;
        Ok((edit, group.expect("new group")))
    }
}

impl Document {
    /// See [`Session::place_smart_object`].
    pub fn place_smart_object(&mut self, place: Place, sources: Sources) -> Result<Placed> {
        self.finish();
        self.session_mut().place_smart_object(place, sources)
    }

    /// See [`Session::convert_to_smart_object`].
    pub fn convert_to_smart_object(
        &mut self,
        layers: &[LayerId],
        path: &Path,
        sources: Sources,
    ) -> Result<Placed> {
        self.finish();
        self.session_mut()
            .convert_to_smart_object(layers, path, sources)
    }

    /// See [`Session::separate_smart_objects`].
    pub fn separate_smart_objects(
        &mut self,
        layers: &[LayerId],
        folder: &Path,
        sources: Sources,
    ) -> Result<Placed> {
        self.finish();
        self.session_mut()
            .separate_smart_objects(layers, folder, sources)
    }

    /// Flip that edits Smart Objects' transforms. Floating pixels, a shown
    /// selection or a plain current layer use [`Document::flip_selection`],
    /// which leaves Smart Objects alone; a range uses
    /// [`Session::flip_range_with_sources`].
    pub fn flip_with_sources(&mut self, flip: Flip, sources: Sources) -> Result<Option<Edit>> {
        if self.moving_pixels() {
            return self.flip_selection(flip);
        }
        self.finish();
        if let Some(range) = self.range_for_transforms() {
            let background = self.background_color();
            return self
                .session_mut()
                .flip_range_with_sources(&range, flip, background, sources);
        }
        match self.smart_cel() {
            Some(scope) if self.mask().is_none() => self.session_mut().transform_smart_objects(
                scope,
                SmartTransform::Flip(flip),
                sources,
            ),
            _ => self.flip_selection(flip),
        }
    }

    /// Rotate by any angle that edits Smart Objects' transforms; other cels
    /// need a multiple of 90 degrees. Routed like
    /// [`Document::flip_with_sources`].
    pub fn rotate_with_sources(&mut self, degrees: f64, sources: Sources) -> Result<Option<Edit>> {
        let pixels = |document: &mut Self| match turn_for(degrees)? {
            Some(turn) => document.rotate_selection(turn),
            None => Ok(None),
        };
        if self.moving_pixels() {
            return pixels(self);
        }
        self.finish();
        if let Some(range) = self.range_for_transforms() {
            if self.mask().is_none() {
                return self
                    .session_mut()
                    .rotate_range_with_sources(&range, degrees, sources);
            }
            return pixels(self);
        }
        match self.smart_cel() {
            Some(scope) if self.mask().is_none() => self.session_mut().transform_smart_objects(
                scope,
                SmartTransform::Rotate(degrees),
                sources,
            ),
            _ => pixels(self),
        }
    }

    /// Applies the Layer Properties transform fields to the range's Smart
    /// Objects, or else to the current cel's. See
    /// [`Session::transform_smart_objects`].
    pub fn set_smart_object_fields(
        &mut self,
        fields: TransformFields,
        sources: Sources,
    ) -> Result<Option<Edit>> {
        self.finish();
        let change = SmartTransform::Fields(fields);
        match self.range_for_transforms() {
            Some(range) => self.session_mut().transform_smart_objects(
                TransformScope::Range(&range),
                change,
                sources,
            ),
            None => {
                let layer = self.layer().ok_or(Error::Invalid("missing layer"))?;
                let frame = self.frame();
                self.session_mut().transform_smart_objects(
                    TransformScope::Cel { layer, frame },
                    change,
                    sources,
                )
            }
        }
    }

    /// See [`Session::rotate_canvas_with_sources`].
    pub fn rotate_canvas_with_sources(
        &mut self,
        turn: Turn,
        sources: Sources,
    ) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().rotate_canvas_with_sources(turn, sources)
    }

    /// See [`Session::flip_canvas_with_sources`].
    pub fn flip_canvas_with_sources(
        &mut self,
        flip: Flip,
        sources: Sources,
    ) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().flip_canvas_with_sources(flip, sources)
    }

    /// The range Rotate and Flip work on, if the range drives transforms.
    fn range_for_transforms(&self) -> Option<CelRange> {
        self.range().filter(|_| self.range_transforms()).cloned()
    }

    /// The current cel, when its layer is a Smart Object.
    fn smart_cel(&self) -> Option<TransformScope<'static>> {
        let layer = self.layer()?;
        self.sprite()
            .layer(layer)
            .filter(|info| info.is_smart_object())
            .map(|_| TransformScope::Cel {
                layer,
                frame: self.frame(),
            })
    }

    /// See [`Session::convert_to_group`].
    pub fn convert_to_group(
        &mut self,
        layers: &[LayerId],
        sources: Sources,
    ) -> Result<(Option<Edit>, LayerId)> {
        self.finish();
        self.session_mut().convert_to_group(layers, sources)
    }
}

/// The distinct layers of `layers` that exist, bottom to top.
fn selected<'a>(sprite: &'a Sprite, layers: &[LayerId]) -> Vec<&'a Layer> {
    sprite
        .layers()
        .iter()
        .filter(|layer| layers.contains(&layer.id()))
        .collect()
}

fn failure(message: String) -> Error {
    Error::Io(io::Error::other(message))
}

fn file_title(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn same_file(a: &Path, b: &Path) -> bool {
    let (a, b) = (normalize(a), normalize(b));
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

fn smart_layer(name: String, path: &Path, stamp: SourceStamp) -> Layer {
    let mut object = SmartObject::new(path.to_string_lossy());
    object.set_source_stamp(stamp);
    Layer::smart_object(name, object)
}

/// Writes `roots` as a new source at `path` and loads it back.
fn save_source(
    sprite: &Sprite,
    roots: &[LayerId],
    path: &Path,
    sources: &mut Sources,
) -> Result<(Arc<Sprite>, SourceStamp)> {
    let saved = || -> Result<_> {
        let source = sprite.layers_as_source(roots)?;
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or(SOURCE_EXTENSION);
        let bytes = Project::new(source).to_bytes(extension)?.primary;
        sources.files.write(path, &bytes)?;
        Ok(())
    };
    saved().map_err(|error| failure(format!("Failed to save smart object: {error}")))?;
    sources
        .cache
        .reload(path, sources.files)
        .map_err(|error| failure(format!("Failed to save smart object: {error}")))
}

/// The loaded source of `object`, or else the one on disk.
fn load_for_unpack(object: &SmartObject, sources: &mut Sources) -> Result<Arc<Sprite>> {
    load_source(object, sources).map_err(|_| {
        failure(format!(
            "Cannot convert to group: linked file could not be loaded: {}",
            object.filepath()
        ))
    })
}

/// The Smart Object's source: cached by its resolved or stored path, or
/// else loaded.
fn load_source(object: &SmartObject, sources: &mut Sources) -> Result<Arc<Sprite>> {
    let path = resolve_source_path(object, sources.host_folder, sources.files);
    let cache = &mut *sources.cache;
    if let Some(source) = cache
        .cached(&path)
        .or_else(|| cache.cached(Path::new(object.filepath())))
    {
        return Ok(source);
    }
    cache.source(&path, sources.files).map(|(source, _)| source)
}
