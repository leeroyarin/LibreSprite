// SPDX-License-Identifier: GPL-2.0-only

//! The scene stored with a sprite, and configs saved to files or the clipboard.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::json::{
    Out, boolean, color, integer, invalid, keys, lights, number, parse_object, unsigned, vec3,
    write_color, write_keys, write_lights,
};
use super::{CONFIG_FILE_LIMIT, SCENE_LIMIT, VERSION};
use crate::glb::issue::{self, ModelIssue, Result};
use crate::glb::render::Settings;

/// Reading a config file failed.
pub const READ_FAILED: &str = "easymetric_model.read_failed";

/// Whole milliseconds; a non-finite time is written as null.
fn ms(v: f64) -> Out {
    if v.is_finite() {
        Out::Int(v.round() as i64)
    } else {
        Out::Null
    }
}

fn version(field: Option<&Value>) -> Result<()> {
    if integer(field)? == VERSION {
        Ok(())
    } else {
        Err(ModelIssue::new(issue::SCENE_VERSION))
    }
}

/// Reads the scene a sprite stores. Fields added after the first release keep their defaults
/// when missing.
pub fn decode_settings(source: &str) -> Result<Settings> {
    let json = parse_object(source, SCENE_LIMIT)?;
    let get = |key: &str| json.get(key);
    version(get("version"))?;
    let mut s = Settings {
        orientation: vec3(get("orientation"))?,
        heading: number(get("heading"))?,
        model_scale: number(get("modelScale"))?,
        base_pivot: boolean(get("basePivot"))?,
        yaw: number(get("yaw"))?,
        pitch: number(get("pitch"))?,
        target: vec3(get("target"))?,
        framing: number(get("framing"))?,
        width: unsigned(get("width"))?,
        height: unsigned(get("height"))?,
        ambient: number(get("ambient"))?,
        lights: lights(get("lights"))?,
        clip: match integer(get("clip"))? {
            -1 => None,
            clip => Some(usize::try_from(clip).map_err(|_| invalid())?),
        },
        turntable: boolean(get("turntable"))?,
        position: keys(get("position"))?,
        rotation: keys(get("rotation"))?,
        scale: keys(get("scale"))?,
        ..Settings::default()
    };
    let t = &mut s.timing;
    t.start = integer(get("start"))?.into();
    t.end = integer(get("end"))?.into();
    t.fps = integer(get("fps"))?;
    t.speed = number(get("speed"))?.into();
    t.looping = boolean(get("loop"))?;
    // The fields added later are optional; the required ones read again unchanged.
    apply_lighting(&mut s, &json)?;
    apply_output(&mut s, &json)?;
    apply_motion(&mut s, &json)?;
    let p = &mut s.pose;
    for (key, field) in [
        ("posture", &mut p.posture),
        ("guard", &mut p.guard),
        ("armSpace", &mut p.arm_space),
        ("stance", &mut p.stance),
        ("activity", &mut p.activity),
    ] {
        if json.contains_key(key) {
            *field = number(get(key))?;
        }
    }
    Ok(s)
}

/// The scene as compact JSON of at most 60,000 bytes.
pub fn encode_settings(s: &Settings) -> Result<String> {
    let t = &s.timing;
    let p = &s.pose;
    let o = &s.outline;
    let value = Out::object([
        ("version", Out::Int(VERSION.into())),
        ("orientation", Out::vec(s.orientation)),
        ("heading", Out::Num(s.heading)),
        ("modelScale", Out::Num(s.model_scale)),
        ("basePivot", Out::Bool(s.base_pivot)),
        ("yaw", Out::Num(s.yaw)),
        ("pitch", Out::Num(s.pitch)),
        ("target", Out::vec(s.target)),
        ("framing", Out::Num(s.framing)),
        ("width", Out::Int(s.width.into())),
        ("height", Out::Int(s.height.into())),
        ("ambient", Out::Num(s.ambient)),
        ("shadowStrength", Out::Num(s.shadow_strength)),
        ("groundShadow", Out::Bool(s.ground_shadow)),
        ("shadesEnabled", Out::Bool(s.shades_enabled)),
        ("shades", Out::Int(s.shades.into())),
        ("outlineEnabled", Out::Bool(o.enabled)),
        ("outlineWidth", Out::Int(o.width.into())),
        ("outlineColor", write_color(o.color)),
        ("outlineSeparateLayer", Out::Bool(o.separate_layer)),
        ("lights", write_lights(&s.lights)),
        ("clip", Out::Int(s.clip.map_or(-1, |c| c as i64))),
        ("start", ms(t.start)),
        ("end", ms(t.end)),
        ("fps", Out::Int(t.fps.into())),
        ("exportFrames", Out::Int(t.export_frames.into())),
        ("speed", Out::Num(t.speed as f32)),
        ("loop", Out::Bool(t.looping)),
        ("turntable", Out::Bool(s.turntable)),
        ("holdPositionX", Out::Bool(s.hold_position[0])),
        ("holdPositionY", Out::Bool(s.hold_position[1])),
        ("holdPositionZ", Out::Bool(s.hold_position[2])),
        ("fitSequenceOnBake", Out::Bool(s.fit_sequence_on_bake)),
        ("posture", Out::Num(p.posture)),
        ("guard", Out::Num(p.guard)),
        ("armSpace", Out::Num(p.arm_space)),
        ("stance", Out::Num(p.stance)),
        ("activity", Out::Num(p.activity)),
        ("position", write_keys(&s.position)),
        ("rotation", write_keys(&s.rotation)),
        ("scale", write_keys(&s.scale)),
    ]);
    let mut out = String::new();
    value.compact(&mut out);
    limit(out)
}

fn limit(text: String) -> Result<String> {
    if text.len() > SCENE_LIMIT {
        Err(ModelIssue::new(issue::SCENE_SIZE))
    } else {
        Ok(text)
    }
}

/// The settings a config shares between models, as pretty JSON. It leaves out the clip, its
/// range and timing, and the motion keys.
pub fn encode_config(s: &Settings) -> Result<String> {
    let o = &s.outline;
    let t = &s.timing;
    let doc = Out::object([
        ("version", Out::Int(VERSION.into())),
        (
            "model",
            Out::object([
                ("orientation", Out::vec(s.orientation)),
                ("heading", Out::Num(s.heading)),
                ("modelScale", Out::Num(s.model_scale)),
                ("basePivot", Out::Bool(s.base_pivot)),
            ]),
        ),
        (
            "camera",
            Out::object([
                ("yaw", Out::Num(s.yaw)),
                ("pitch", Out::Num(s.pitch)),
                ("target", Out::vec(s.target)),
                ("framing", Out::Num(s.framing)),
            ]),
        ),
        (
            "lighting",
            Out::object([
                ("ambient", Out::Num(s.ambient)),
                ("shadowStrength", Out::Num(s.shadow_strength)),
                ("groundShadow", Out::Bool(s.ground_shadow)),
                ("shadesEnabled", Out::Bool(s.shades_enabled)),
                ("shades", Out::Int(s.shades.into())),
                ("lights", write_lights(&s.lights)),
            ]),
        ),
        (
            "motion",
            Out::object([
                ("holdPositionX", Out::Bool(s.hold_position[0])),
                ("holdPositionY", Out::Bool(s.hold_position[1])),
                ("holdPositionZ", Out::Bool(s.hold_position[2])),
            ]),
        ),
        (
            "output",
            Out::object([
                ("width", Out::Int(s.width.into())),
                ("height", Out::Int(s.height.into())),
                ("fps", Out::Int(t.fps.into())),
                ("exportFrames", Out::Int(t.export_frames.into())),
                ("fitSequenceOnBake", Out::Bool(s.fit_sequence_on_bake)),
                ("outlineEnabled", Out::Bool(o.enabled)),
                ("outlineWidth", Out::Int(o.width.into())),
                ("outlineColor", write_color(o.color)),
                ("outlineSeparateLayer", Out::Bool(o.separate_layer)),
            ]),
        ),
    ]);
    let mut out = String::new();
    doc.pretty(&mut out, 0);
    out.push('\n');
    limit(out)
}

type Fields = Map<String, Value>;

fn apply_model(s: &mut Settings, obj: &Fields) -> Result<()> {
    if obj.contains_key("orientation") {
        s.orientation = vec3(obj.get("orientation"))?;
    }
    for (key, field) in [
        ("heading", &mut s.heading),
        ("modelScale", &mut s.model_scale),
    ] {
        if obj.contains_key(key) {
            *field = number(obj.get(key))?;
        }
    }
    if obj.contains_key("basePivot") {
        s.base_pivot = boolean(obj.get("basePivot"))?;
    }
    Ok(())
}

fn apply_camera(s: &mut Settings, obj: &Fields) -> Result<()> {
    for (key, field) in [
        ("yaw", &mut s.yaw),
        ("pitch", &mut s.pitch),
        ("framing", &mut s.framing),
    ] {
        if obj.contains_key(key) {
            *field = number(obj.get(key))?;
        }
    }
    if obj.contains_key("target") {
        s.target = vec3(obj.get("target"))?;
    }
    Ok(())
}

fn apply_lighting(s: &mut Settings, obj: &Fields) -> Result<()> {
    if obj.contains_key("ambient") {
        s.ambient = number(obj.get("ambient"))?;
    }
    if obj.contains_key("shadowStrength") {
        s.shadow_strength = number(obj.get("shadowStrength"))?;
    }
    for (key, field) in [
        ("groundShadow", &mut s.ground_shadow),
        ("shadesEnabled", &mut s.shades_enabled),
    ] {
        if obj.contains_key(key) {
            *field = boolean(obj.get(key))?;
        }
    }
    if obj.contains_key("shades") {
        s.shades = unsigned(obj.get("shades"))?;
    }
    if obj.contains_key("lights") {
        s.lights = lights(obj.get("lights"))?;
    }
    Ok(())
}

fn apply_motion(s: &mut Settings, obj: &Fields) -> Result<()> {
    for (axis, key) in ["holdPositionX", "holdPositionY", "holdPositionZ"]
        .into_iter()
        .enumerate()
    {
        if obj.contains_key(key) {
            s.hold_position[axis] = boolean(obj.get(key))?;
        }
    }
    Ok(())
}

fn apply_output(s: &mut Settings, obj: &Fields) -> Result<()> {
    for (key, field) in [("width", &mut s.width), ("height", &mut s.height)] {
        if obj.contains_key(key) {
            *field = unsigned(obj.get(key))?;
        }
    }
    if obj.contains_key("fps") {
        s.timing.fps = integer(obj.get("fps"))?;
    }
    if obj.contains_key("exportFrames") {
        s.timing.export_frames = integer(obj.get("exportFrames"))?;
    }
    let o = &mut s.outline;
    for (key, field) in [
        ("fitSequenceOnBake", &mut s.fit_sequence_on_bake),
        ("outlineEnabled", &mut o.enabled),
        ("outlineSeparateLayer", &mut o.separate_layer),
    ] {
        if obj.contains_key(key) {
            *field = boolean(obj.get(key))?;
        }
    }
    if obj.contains_key("outlineWidth") {
        o.width = unsigned(obj.get("outlineWidth"))?;
    }
    if obj.contains_key("outlineColor") {
        o.color = color(obj.get("outlineColor"))?;
    }
    Ok(())
}

/// The keys a flat config may hold without section objects.
const FLAT_KEYS: [&str; 26] = [
    "orientation",
    "heading",
    "modelScale",
    "basePivot",
    "yaw",
    "pitch",
    "target",
    "framing",
    "ambient",
    "shadowStrength",
    "groundShadow",
    "shadesEnabled",
    "shades",
    "lights",
    "holdPositionX",
    "holdPositionY",
    "holdPositionZ",
    "width",
    "height",
    "fps",
    "exportFrames",
    "fitSequenceOnBake",
    "outlineEnabled",
    "outlineWidth",
    "outlineColor",
    "outlineSeparateLayer",
];

/// Applies a config over `current`. Sections and fields it leaves out keep their values, and
/// the clip, its range and timing, and the motion keys are always kept. A config without
/// sections is read flat when it holds any known key.
pub fn apply_config(current: &Settings, source: &str) -> Result<Settings> {
    let json = parse_object(source, SCENE_LIMIT)?;
    if json.contains_key("version") {
        version(json.get("version"))?;
    }
    let mut next = current.clone();
    let mut applied = false;
    type Apply = fn(&mut Settings, &Fields) -> Result<()>;
    let sections: [(&str, Apply); 5] = [
        ("model", apply_model),
        ("camera", apply_camera),
        ("lighting", apply_lighting),
        ("motion", apply_motion),
        ("output", apply_output),
    ];
    for (name, apply) in sections {
        if let Some(section) = json.get(name) {
            apply(&mut next, section.as_object().ok_or_else(invalid)?)?;
            applied = true;
        }
    }
    if !applied {
        if !FLAT_KEYS.iter().any(|key| json.contains_key(*key)) {
            return Err(invalid());
        }
        for (_, apply) in sections {
            apply(&mut next, &json)?;
        }
    }
    Ok(next)
}

/// Applies pasted clipboard text as a config.
pub fn paste_config(current: &Settings, text: Option<&str>) -> Result<Settings> {
    match text {
        Some(text) if !text.is_empty() => apply_config(current, text),
        _ => Err(ModelIssue::new(issue::CLIPBOARD_EMPTY)),
    }
}

/// Reads a config file of at most 64 KiB.
pub fn read_config(reader: impl Read) -> Result<String> {
    let mut bytes = Vec::new();
    reader
        .take(CONFIG_FILE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ModelIssue::new(READ_FAILED))?;
    if bytes.len() > CONFIG_FILE_LIMIT {
        return Err(invalid());
    }
    String::from_utf8(bytes).map_err(|_| invalid())
}

/// Where configs are saved: `easymetric/configs` in the user folder.
pub fn config_dir(user_dir: &Path) -> PathBuf {
    user_dir.join("easymetric").join("configs")
}

/// The file name Save Config suggests: the model's file title, or "model".
pub fn config_file_name(model_name: &str) -> String {
    let stem = Path::new(model_name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("model");
    format!("{stem}.json")
}

/// A chosen save path, with `.json` added unless it already ends so.
pub fn config_save_path(path: &Path) -> PathBuf {
    let is_json = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
    if is_json {
        path.to_path_buf()
    } else {
        let mut name = path.as_os_str().to_owned();
        name.push(".json");
        PathBuf::from(name)
    }
}
