// SPDX-License-Identifier: GPL-2.0-only

//! The headless Easymetric Studio actions, `EasymetricStudio{action=…}`, and the document state
//! JSON with its Easymetric sections.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pixelee_codecs::{Error, Result};
use pixelee_core::{LayerId, Rect, Sprite};
use pixelee_model3d::Face;

use super::block::BlockPlan;
use super::depth::{DEPTH_SIZE_MAX, DepthStroke, DepthTool};
use super::ghost::{FaceGrid, ghost_hints};
use super::lookup::{ROOT_KEY, SharedLayers, TEXTURE, object_layers};
use super::objects::{
    BlockSpec, NEW_OBJECT_COLOR, NewObject, ObjectEdit, Place, model_box, place_block,
    resolve_object_key, resolve_objects,
};
use super::render::{
    SurfaceExport, bake_view, render_surface_scene_timed, surface_obj_bundle, surface_scene,
};
use super::setup::Seed;
use super::sheets::{ResizeMode, object_rects};
use crate::smart_object::Sources;
use crate::state_json::{JsonValue, StateReport, rect_pixel_stats};
use crate::{Button, Session};

/// The error of a `shades` that is neither 0 nor 2 to 8.
pub const SHADES_ERROR: &str = "Shades must be 0 (smooth) or 2-8";
/// The error of an action that needs the studio's source cache.
pub const SOURCES_ERROR: &str = "Smart Object sources need the Pixelee Studio host";

/// What an open studio should do after an action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StudioRequest {
    /// Focus the object with this key.
    Focus(String),
    PreviewFloat(PreviewFloat),
}

/// `previewFloat`'s modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewFloat {
    Pop,
    Dock,
    Toggle,
}

/// What the host gives an action.
pub struct SurfaceEnv<'a> {
    /// The active frame, 0-based.
    pub frame: u16,
    pub layer: Option<LayerId>,
    /// The document's file, for the state JSON.
    pub filename: &'a str,
    pub ui_available: bool,
    /// The source cache, for `setupSmartObjects` and `convertToGroups`.
    pub sources: Option<Sources<'a>>,
    /// The folder and the ticks naming the source `setupSmartObjects` saves.
    pub temp: Option<(&'a Path, u128)>,
    /// Milliseconds from any fixed start, for the `previewStats` timings.
    pub clock: &'a dyn Fn() -> f64,
}

fn no_clock() -> f64 {
    0.0
}

impl Default for SurfaceEnv<'_> {
    fn default() -> Self {
        Self {
            frame: 0,
            layer: None,
            filename: "",
            ui_available: false,
            sources: None,
            temp: None,
            clock: &no_clock,
        }
    }
}

/// What an action gives back besides its edit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurfaceReply {
    /// The JSON of `state`, `previewStats` and `unifyObjects`.
    pub json: Option<String>,
    /// Print the JSON to the console, as no `out` was given.
    pub print: bool,
    /// Files to write, in order.
    pub files: Vec<(PathBuf, Vec<u8>)>,
    pub request: Option<StudioRequest>,
}

/// A command's text parameters.
struct Params<'a>(&'a BTreeMap<String, String>);

impl Params<'_> {
    fn text(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    fn has(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    /// A number, its fraction cut toward zero, or `default` when missing.
    fn int(&self, key: &str, default: i64) -> Result<i64> {
        let Some(text) = self.text(key) else {
            return Ok(default);
        };
        match text.trim().parse::<f64>() {
            Ok(number) if number.is_finite() => Ok(number.trunc() as i64),
            _ => Err(Error::Codec(format!("{key} must be a number"))),
        }
    }

    fn int32(&self, key: &str, default: i32) -> Result<i32> {
        let number = self.int(key, i64::from(default))?;
        Ok(number.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
    }

    fn side(&self, key: &str, default: i64) -> Result<u32> {
        Ok(self.int(key, default)?.clamp(1, 256) as u32)
    }

    fn byte(&self, key: &str, default: u8) -> Result<u8> {
        Ok(self.int(key, i64::from(default))?.clamp(0, 255) as u8)
    }

    fn frame(&self, key: &str, default: i64) -> Result<u16> {
        Ok(self.int(key, default)?.clamp(0, i64::from(u16::MAX)) as u16)
    }

    fn path(&self, key: &str) -> Option<PathBuf> {
        self.text(key)
            .filter(|text| !text.is_empty())
            .map(PathBuf::from)
    }
}

/// The face named by `text`: a slice or display name, such as `DOWN` or `Bottom`, in any case;
/// `default` for anything else.
pub fn parse_face(text: Option<&str>, default: Face) -> Face {
    let Some(text) = text else {
        return default;
    };
    let text = text.to_ascii_lowercase();
    Face::ALL
        .into_iter()
        .find(|face| {
            text == face.slice_name().to_ascii_lowercase()
                || text == face.display_name().to_ascii_lowercase()
        })
        .unwrap_or(default)
}

/// Runs `EasymetricStudio` with `params` on `session`. `None` without an `action`.
///
/// `object` names the object most actions work on: a key, a group or display name, `Object 1`,
/// `root` or empty for the root. Objects from before the shared model size are unified first by
/// newObject and modelSize, which read the model, and by linkDims, blockLayout and deleteObject
/// within their own edit.
pub fn run_surface_action(
    session: &mut Session,
    params: &BTreeMap<String, String>,
    mut env: SurfaceEnv<'_>,
) -> Result<Option<SurfaceReply>> {
    let Some(action) = params.get("action").map(String::as_str) else {
        return Ok(None);
    };
    let p = Params(params);
    let key = match p.text("object") {
        Some(text) => resolve_object_key(session.sprite(), text)
            .ok_or_else(|| Error::Codec(format!("no object named {text}")))?,
        None => ROOT_KEY.to_owned(),
    };
    let mut reply = SurfaceReply::default();
    if matches!(action, "newObject" | "modelSize") {
        session.unify_surface_objects()?;
    }
    match action {
        "unifyObjects" => {
            let model = session.unify_surface_objects()?.0.unwrap_or([0; 3]);
            let json = object(vec![
                ("changed", JsonValue::Bool(model[0] > 0)),
                ("modelSize", ints(model.map(i64::from))),
            ]);
            let text = to_text(&json);
            if let Some(out) = p.path("out") {
                reply.files.push((out, text.clone().into_bytes()));
            }
            reply.json = Some(text);
        }
        "modelSize" => {
            let current = model_box(session.sprite()).map(i64::from);
            let model = [
                p.side("width", current[0])?,
                p.side("height", current[1])?,
                p.side("depth", current[2])?,
            ];
            let mode = if p.text("mode") == Some("stretch") {
                ResizeMode::Stretch
            } else {
                ResizeMode::Keep
            };
            session.resize_surface_model(model, mode)?;
        }
        "newObject" => {
            let block = [
                p.side("bw", p.int("width", 8)?)?,
                p.side("bh", p.int("height", 8)?)?,
                p.side("bd", p.int("depth", 8)?)?,
            ];
            let frame = p.frame("frame", 0)?;
            let [r, g, b, _] = NEW_OBJECT_COLOR;
            let color = [p.byte("r", r)?, p.byte("g", g)?, p.byte("b", b)?, 255];
            let place = Place::from_name(p.text("place").unwrap_or("center"));
            let placed = place_block(session.sprite(), &key, frame, block, place);
            let spec = NewObject {
                name: p.text("name").unwrap_or("Object").to_owned(),
                block: (p.text("block") == Some("true")).then_some(BlockSpec {
                    size: placed.block,
                    origin: placed.origin,
                    frame,
                    color,
                }),
            };
            let (created, _) = session.new_surface_object(&spec)?;
            if env.ui_available {
                reply.request = Some(StudioRequest::Focus(created));
            }
        }
        "setObject" => {
            let rank = p.int32("rank", -2)?;
            let edit = ObjectEdit {
                rank: (rank >= -1).then_some(rank),
                visible: p.has("visible").then(|| p.text("visible") != Some("false")),
                name: p.text("name").map(str::to_owned),
            };
            session.set_surface_object(&key, &edit)?;
        }
        "previewStats" => {
            let shades = p.int("shades", 0)?;
            if shades != 0 && !(2..=8).contains(&shades) {
                return Err(Error::Invalid(SHADES_ERROR));
            }
            let frame = one_based(session.sprite(), p.int("frame", 1)?)?;
            let (yaw, pitch) = (p.int32("yaw", 45)?, p.int32("pitch", 30)?);
            let stats = preview_stats(session.sprite(), frame, yaw, pitch, shades as u8, env.clock);
            let text = to_text(&stats.json);
            if let Some(raw) = p.path("raw") {
                reply.files.push((raw, stats.raw));
            }
            match p.path("out") {
                Some(out) => reply.files.push((out, text.clone().into_bytes())),
                None => reply.print = true,
            }
            reply.json = Some(text);
        }
        "exportObj" => {
            if let Some(out) = p.path("out") {
                let frame = one_based(session.sprite(), p.int("frame", 1)?)?;
                let options = SurfaceExport {
                    frame,
                    ..SurfaceExport::default()
                };
                let bundle = surface_obj_bundle(session.sprite(), &out, &options)?;
                reply.files.extend([
                    (bundle.obj_path, bundle.obj.into_bytes()),
                    (bundle.mtl_path, bundle.mtl.into_bytes()),
                    (bundle.png_path, bundle.png),
                ]);
            }
        }
        "deleteObject" => {
            session.delete_surface_object(&key)?;
        }
        "focusObject" => {
            if env.ui_available {
                reply.request = Some(StudioRequest::Focus(key));
            }
        }
        "linkDims" => {
            let face = parse_face(p.text("face"), Face::Top);
            let (w, h) = (p.side("width", 32)?, p.side("height", 32)?);
            session.link_surface_dims(&key, face, w, h)?;
        }
        "blockLayout" => {
            let block = [
                p.side("width", 22)?,
                p.side("height", 21)?,
                p.side("depth", 22)?,
            ];
            let cell = [
                p.side("cellW", i64::from(block[0]))?,
                p.side("cellH", i64::from(block[1]))?,
                p.side("cellD", i64::from(block[2]))?,
            ];
            let [r, g, b, _] = NEW_OBJECT_COLOR;
            let color = [
                p.byte("r", r)?,
                p.byte("g", g)?,
                p.byte("b", b)?,
                p.byte("a", 255)?,
            ];
            let frame = p.frame("frame", 0)?;
            session.surface_block_layout(&key, frame, &BlockPlan::new(block, cell), color)?;
        }
        "setupSmartObjects" => {
            let (Some(sources), Some((temp, ticks))) = (env.sources.take(), env.temp) else {
                return Err(Error::Invalid(SOURCES_ERROR));
            };
            let path = temp.join(format!("{TEXTURE}_{ticks}.aseprite"));
            session.setup_surface_smart_objects(&path, sources)?;
        }
        "convertToGroups" => {
            let sources = env.sources.take().ok_or(Error::Invalid(SOURCES_ERROR))?;
            session.convert_surface_smart_objects_to_groups(sources)?;
        }
        "setupSurfaces" | "setupGroups" => {
            session.setup_six_surfaces(Seed::Starter)?;
        }
        "setupSurfacesEasy" => {
            session.setup_six_surfaces(Seed::Easy)?;
        }
        "generateDepthFromBase" => {
            session.generate_depth_from_base(&key, 0)?;
        }
        "depthDab" => {
            let face = parse_face(p.text("face"), Face::Front);
            let (u, v) = (p.int32("u", 0)?, p.int32("v", 0)?);
            let radius = p
                .int("radius", 0)?
                .clamp(0, i64::from(DEPTH_SIZE_MAX - 1) / 2) as u16;
            let stroke = DepthStroke {
                tool: DepthTool::Brush,
                face,
                frame: 0,
                button: if p.text("mode") == Some("minus") {
                    Button::Secondary
                } else {
                    Button::Primary
                },
                size: radius * 2 + 1,
                square: false,
                foreground: [255; 4],
                background: [0, 0, 0, 255],
            };
            let rect = object_rects(session.sprite(), &key)[face.index()];
            let point = (rect.x.saturating_add(u), rect.y.saturating_add(v));
            session.depth_stroke(&key, &stroke, &[point])?;
        }
        "flipFace" => {
            let face = parse_face(p.text("face"), Face::Top);
            let horizontal = p.text("axis") != Some("v");
            let frame = if p.has("frame") {
                p.frame("frame", 1)?.saturating_sub(1)
            } else {
                env.frame
            };
            session.flip_surface_face(&key, face, horizontal, frame)?;
        }
        "state" => {
            let report = surface_state(
                session.sprite(),
                &key,
                env.frame,
                env.layer,
                env.filename,
                env.ui_available,
            );
            let text = report.to_json();
            match p.path("out") {
                Some(out) => reply.files.push((out, text.clone().into_bytes())),
                None => reply.print = true,
            }
            reply.json = Some(text);
        }
        "previewFloat" => {
            if env.ui_available {
                let mode = match p.text("mode") {
                    Some("pop") => PreviewFloat::Pop,
                    Some("dock") => PreviewFloat::Dock,
                    _ => PreviewFloat::Toggle,
                };
                reply.request = Some(StudioRequest::PreviewFloat(mode));
            }
        }
        "bake3D" | "render3D" => {
            let (yaw, pitch) = (p.int32("yaw", 45)?, p.int32("pitch", 30)?);
            session.bake_surface_render(yaw, pitch)?;
        }
        other => {
            return Err(Error::Codec(format!(
                "unknown EasymetricStudio action: {other}"
            )));
        }
    }
    Ok(Some(reply))
}

/// A frame counted from 1, as a 0-based frame of `sprite`.
fn one_based(sprite: &Sprite, frame: i64) -> Result<u16> {
    let count = sprite.frames().len() as i64;
    if (1..=count).contains(&frame) {
        Ok((frame - 1) as u16)
    } else {
        Err(Error::Invalid("The frame is outside the sprite"))
    }
}

/// The result of `previewStats`.
pub struct PreviewStats {
    pub json: JsonValue,
    /// The diffuse map as RGBA rows.
    pub raw: Vec<u8>,
}

/// Renders `frame` of every visible object with the bake view at `yaw`, `pitch` and `shades`,
/// and reports the 64-bit FNV-1a hash of the diffuse pixels, the map size, the cut texels hit,
/// the timings `clock` measured and the pixels each object won.
pub fn preview_stats(
    sprite: &Sprite,
    frame: u16,
    yaw: i32,
    pitch: i32,
    shades: u8,
    clock: &dyn Fn() -> f64,
) -> PreviewStats {
    let start = clock();
    let scene = surface_scene(sprite, frame, true);
    let extracted = clock();
    let view = pixelee_model3d::View {
        shades,
        ..bake_view(yaw, pitch)
    };
    let (render, volume_ms) = render_surface_scene_timed(&scene, &view, |_| [false; 3], clock);
    let rendered = clock();
    let diffuse = &render.maps.diffuse;
    let raw = diffuse.to_bytes();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for pixel in raw.chunks_exact(4) {
        hash ^= u64::from(u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]));
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let objects = scene
        .iter()
        .zip(&render.object_px)
        .map(|(source, &px)| {
            object(vec![
                ("key", JsonValue::String(source.key.clone())),
                ("px", JsonValue::Int(i64::from(px))),
            ])
        })
        .collect();
    let json = object(vec![
        ("hash", JsonValue::String(format!("{hash:016x}"))),
        ("outW", JsonValue::Int(i64::from(diffuse.width()))),
        ("outH", JsonValue::Int(i64::from(diffuse.height()))),
        ("cutoutPx", JsonValue::Int(i64::from(render.cutout_px))),
        ("shades", JsonValue::Int(i64::from(shades))),
        ("extractMs", JsonValue::Float(extracted - start)),
        ("renderMs", JsonValue::Float(rendered - extracted)),
        ("volumeMs", JsonValue::Float(volume_ms)),
        ("objects", JsonValue::Array(objects)),
    ]);
    PreviewStats { json, raw }
}

/// The document state with the Easymetric sections: `faces` of the object `key` on `frame`,
/// `hasSurfaces`, `hasDepthLayer`, every object, `modelSize`, and a closed `studio`.
pub fn surface_state(
    sprite: &Sprite,
    key: &str,
    frame: u16,
    layer: Option<LayerId>,
    filename: &str,
    ui_available: bool,
) -> StateReport {
    let mut report = StateReport::from_sprite(sprite, frame, layer, filename, ui_available, None);
    let frame = report.sprite.as_ref().map_or(0, |state| state.frame);
    let layers = object_layers(sprite, key);
    let grids = [FaceGrid {
        on: false,
        ..FaceGrid::default()
    }; 6];
    let ghost = ghost_hints(sprite, key, [frame; 6], &grids, [false; 3]);
    let rects = object_rects(sprite, key);
    let faces = Face::ALL
        .into_iter()
        .map(|face| {
            let mut entry = face_stats(sprite, frame, &layers, rects[face.index()]);
            let missing = |cells: Vec<u32>| ints(cells.into_iter().map(i64::from));
            entry.insert(
                "ghost".to_owned(),
                object(vec![
                    ("cols", missing(ghost.col_missing(face))),
                    ("rows", missing(ghost.row_missing(face))),
                ]),
            );
            (face.slice_name().to_owned(), JsonValue::Object(entry))
        })
        .collect();
    let objects = resolve_objects(sprite)
        .into_iter()
        .map(|info| {
            let layers = object_layers(sprite, &info.key);
            let rects = object_rects(sprite, &info.key);
            let faces = Face::ALL
                .into_iter()
                .map(|face| {
                    let entry = face_stats(sprite, frame, &layers, rects[face.index()]);
                    (face.slice_name().to_owned(), JsonValue::Object(entry))
                })
                .collect();
            let group = info
                .group
                .and_then(|id| sprite.layer(id))
                .map(|group| group.name().to_owned())
                .unwrap_or_default();
            object(vec![
                ("name", JsonValue::String(info.name)),
                ("key", JsonValue::String(info.key)),
                ("group", JsonValue::String(group)),
                ("visible", JsonValue::Bool(info.visible)),
                ("offset", ints(info.meta.offset.map(i64::from))),
                ("rank", JsonValue::Int(i64::from(info.meta.rank))),
                ("priority", JsonValue::Int(info.priority as i64)),
                ("box", ints(info.size.map(i64::from))),
                ("bandY", JsonValue::Int(i64::from(info.band_y))),
                ("hasDepthLayer", JsonValue::Bool(layers.depth.is_some())),
                ("faces", JsonValue::Object(faces)),
            ])
        })
        .collect();
    let sections = [
        ("faces", JsonValue::Object(faces)),
        ("hasSurfaces", JsonValue::Bool(layers.base.is_some())),
        ("hasDepthLayer", JsonValue::Bool(layers.depth.is_some())),
        ("objects", JsonValue::Array(objects)),
        ("modelSize", ints(model_box(sprite).map(i64::from))),
        ("studio", object(vec![("open", JsonValue::Bool(false))])),
    ];
    for (name, value) in sections {
        report
            .add_section(name, value)
            .expect("Easymetric sections are not generic keys");
    }
    report
}

/// A face's `uv` and the rect stats of each sheet with a cel on `frame`.
fn face_stats(
    sprite: &Sprite,
    frame: u16,
    layers: &SharedLayers,
    rect: Rect,
) -> BTreeMap<String, JsonValue> {
    let mut entry = BTreeMap::new();
    entry.insert(
        "uv".to_owned(),
        ints([
            i64::from(rect.x),
            i64::from(rect.y),
            i64::from(rect.w),
            i64::from(rect.h),
        ]),
    );
    for (name, layer) in [
        ("base", layers.base),
        ("texture", layers.texture),
        ("depth", layers.depth),
    ] {
        let Some(layer) = layer.filter(|&layer| sprite.cel(frame, layer).is_some()) else {
            continue;
        };
        let stats = rect_pixel_stats(sprite, frame, layer, rect);
        entry.insert(
            name.to_owned(),
            object(vec![
                ("opaque", JsonValue::Int(stats.opaque as i64)),
                ("sum", JsonValue::Int(stats.sum as i64)),
                ("hash", JsonValue::String(stats.hash_hex())),
            ]),
        );
    }
    entry
}

fn object(fields: Vec<(&str, JsonValue)>) -> JsonValue {
    JsonValue::Object(
        fields
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect(),
    )
}

fn ints(values: impl IntoIterator<Item = i64>) -> JsonValue {
    JsonValue::Array(values.into_iter().map(JsonValue::Int).collect())
}

fn to_text(value: &JsonValue) -> String {
    let mut text = String::new();
    value.write_to(&mut text);
    text
}
