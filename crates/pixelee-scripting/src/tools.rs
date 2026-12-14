// SPDX-License-Identifier: GPL-2.0-only

//! The `tools` object: drawing-tool gestures and text, after LibreSprite's
//! `src/app/script/api/tools_script.cpp` and `script_tool_driver.cpp`. The
//! options are checked here in LibreSprite's order and with its messages; a
//! [`ToolHost`] replays the gesture with the editor's tools.

use crate::{host, script_error};
use boa_engine::{
    Context, JsObject, JsResult, JsString, JsValue, NativeFunction, js_string,
    object::{ObjectInitializer, builtins::JsArray},
};
use pixelee_core::brush::BrushPattern;
use pixelee_core::{BrushType, Image, LayerId, Rgba, Sprite};
use std::path::PathBuf;

/// LibreSprite's tool IDs, from `data/gui.xml`.
pub const TOOL_IDS: &[&str] = &[
    "rectangular_marquee",
    "elliptical_marquee",
    "lasso",
    "polygonal_lasso",
    "magic_wand",
    "pencil",
    "spray",
    "eraser",
    "eyedropper",
    "zoom",
    "hand",
    "move",
    "slice",
    "paint_bucket",
    "line",
    "curve",
    "rectangle",
    "filled_rectangle",
    "ellipse",
    "filled_ellipse",
    "contour",
    "polygon",
    "blur",
    "jumble",
];

/// LibreSprite's ink IDs, from `src/app/tools/tool_box.cpp`.
pub const INK_IDS: &[&str] = &[
    "selection",
    "paint",
    "paint_fg",
    "paint_bg",
    "paint_copy",
    "paint_lock_alpha",
    "shading",
    "eraser",
    "replace_fg_with_bg",
    "replace_bg_with_fg",
    "pick_fg",
    "pick_bg",
    "zoom",
    "scroll",
    "move",
    "slice",
    "blur",
    "jumble",
];

/// The freehand tools `tools.stroke` runs.
const FREEHAND: &[&str] = &["pencil", "eraser", "spray", "contour", "blur", "jumble"];

/// A pointer event of a gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointer {
    Down,
    Move,
    Up,
}

/// One pointer event, in sprite coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerEvent {
    pub pointer: Pointer,
    pub x: i32,
    pub y: i32,
    /// From 0 to 1; 1 unless the script gave one.
    pub pressure: f32,
}

/// Changes to the tool's brush; `None` keeps a field.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrushOptions {
    pub kind: Option<BrushType>,
    pub size: Option<u16>,
    pub angle: Option<i32>,
    pub pattern: Option<BrushPattern>,
    pub image: Option<Image>,
}

/// A tool gesture. `None` options keep the tool's own settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Gesture {
    /// A LibreSprite tool ID.
    pub tool: String,
    /// A LibreSprite ink ID; `None` keeps the tool's ink.
    pub ink: Option<String>,
    pub brush: BrushOptions,
    /// Replaces the foreground color.
    pub color: Option<Rgba>,
    pub opacity: Option<u8>,
    /// Draws the shape filled.
    pub filled: Option<bool>,
    pub tolerance: Option<u8>,
    pub contiguous: Option<bool>,
    pub events: Vec<PointerEvent>,
}

/// Text pasted by copy at a point.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    /// Where the text's top-left lands.
    pub x: i32,
    pub y: i32,
    pub text: String,
    /// The TrueType or OpenType file, resolved against the script's folder.
    pub font: PathBuf,
    /// From 1 to 999.
    pub size: u16,
    /// `None` keeps the text tool's setting.
    pub antialias: Option<bool>,
    /// Replaces the foreground color.
    pub color: Option<Rgba>,
}

/// What a `tools` call asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolCall {
    Gesture(Gesture),
    Text(Text),
}

/// A `tools` call on a document.
pub struct ToolRequest<'a> {
    /// The method, such as `tools.line`, that errors start with.
    pub method: &'static str,
    pub sprite: &'a Sprite,
    pub layer: LayerId,
    pub frame: u16,
    pub call: &'a ToolCall,
}

/// What a `tools` call changed.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolOutcome {
    pub sprite: Sprite,
    /// The undo label: the tool's name, or "Paste Text".
    pub label: String,
}

/// Runs `tools` calls with the frontend's tools, brush, ink and colors.
/// Without one, `tools` calls throw.
pub trait ToolHost {
    /// The active tool's ID, which `tools.stroke` uses by default.
    fn active_tool(&self) -> String;
    /// The edited sprite, `None` when nothing changed, or why the call
    /// failed.
    fn run_tool(&mut self, request: ToolRequest<'_>) -> Result<Option<ToolOutcome>, String>;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Method {
    Stroke,
    Line,
    Rectangle,
    Ellipse,
    Curve,
    Fill,
    Text,
}

impl Method {
    fn name(self) -> &'static str {
        match self {
            Self::Stroke => "tools.stroke",
            Self::Line => "tools.line",
            Self::Rectangle => "tools.rectangle",
            Self::Ellipse => "tools.ellipse",
            Self::Curve => "tools.curve",
            Self::Fill => "tools.fill",
            Self::Text => "tools.text",
        }
    }

    /// The tool used without a `tool` option; `None` is the active tool.
    fn default_tool(self) -> Option<&'static str> {
        match self {
            Self::Stroke | Self::Text => None,
            Self::Line => Some("line"),
            Self::Rectangle => Some("rectangle"),
            Self::Ellipse => Some("ellipse"),
            Self::Curve => Some("curve"),
            Self::Fill => Some("paint_bucket"),
        }
    }
}

pub(crate) fn build_tools_object(context: &mut Context) -> JsObject {
    ObjectInitializer::new(context)
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| call(context, Method::Stroke, args)),
            js_string!("stroke"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| call(context, Method::Line, args)),
            js_string!("line"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| call(context, Method::Rectangle, args)),
            js_string!("rectangle"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| call(context, Method::Ellipse, args)),
            js_string!("ellipse"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| call(context, Method::Curve, args)),
            js_string!("curve"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| call(context, Method::Fill, args)),
            js_string!("fill"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| call(context, Method::Text, args)),
            js_string!("text"),
            1,
        )
        .build()
}

fn error(message: String) -> boa_engine::JsError {
    script_error(&message).into()
}

/// The object an option names, unless it is missing or an array.
fn object(value: &JsValue) -> Option<JsObject> {
    value.as_object().filter(|object| !object.is_array())
}

fn array(value: &JsValue) -> Option<JsArray> {
    value
        .as_object()
        .filter(|object| object.is_array())
        .and_then(|object| JsArray::from_object(object.clone()).ok())
}

fn get(options: &JsObject, key: &str, context: &mut Context) -> JsResult<JsValue> {
    options.get(JsString::from(key), context)
}

fn number(options: &JsObject, key: &str, context: &mut Context) -> JsResult<Option<f64>> {
    Ok(get(options, key, context)?.as_number())
}

fn string(options: &JsObject, key: &str, context: &mut Context) -> JsResult<Option<String>> {
    Ok(get(options, key, context)?
        .as_string()
        .map(|text| text.to_std_string_escaped()))
}

fn boolean(options: &JsObject, key: &str, context: &mut Context) -> JsResult<Option<bool>> {
    Ok(get(options, key, context)?.as_boolean())
}

/// A number as C++'s `(int)` cast keeps it.
fn int(number: f64) -> i32 {
    number as i32
}

/// A required sprite coordinate.
fn coordinate(options: &JsObject, key: &str, name: &str, context: &mut Context) -> JsResult<i32> {
    number(options, key, context)?.map(int).ok_or_else(|| {
        error(format!(
            "{name}: '{key}' is required (a sprite-space integer)"
        ))
    })
}

/// The cel a call draws on and the color it draws with.
struct Target {
    layer: LayerId,
    frame: u16,
    color: Option<Rgba>,
}

/// LibreSprite's `parseDrawingTarget`.
fn target(options: &JsObject, name: &str, context: &mut Context) -> JsResult<Target> {
    let (frames, current_frame, current_layer) = {
        let state = host(context)?.borrow();
        if state.tools.is_none() {
            return Err(error(format!("{name}: no UI context is available")));
        }
        let Some(sprite) = &state.sprite else {
            return Err(error(format!("{name}: no active document")));
        };
        let layer = state
            .layer
            .and_then(|id| sprite.layers().iter().position(|layer| layer.id() == id))
            .unwrap_or(0);
        (sprite.frames().len(), state.frame, layer)
    };
    let frame = number(options, "frame", context)?.map_or(i32::from(current_frame), int);
    let frame = u16::try_from(frame)
        .ok()
        .filter(|&frame| usize::from(frame) < frames)
        .ok_or_else(|| error(format!("{name}: the frame is out of range")))?;
    let index = number(options, "layer", context)?.map_or(current_layer as i64, |n| int(n).into());
    let layer = {
        let state = host(context)?.borrow();
        usize::try_from(index)
            .ok()
            .and_then(|index| state.sprite.as_ref()?.layers().get(index))
            .map(pixelee_core::Layer::id)
    }
    .ok_or_else(|| error(format!("{name}: the layer index is out of range")))?;
    let color =
        number(options, "color", context)?.map(|number| (number as i64 as u32).to_le_bytes());
    Ok(Target {
        layer,
        frame,
        color,
    })
}

fn call(context: &mut Context, method: Method, args: &[JsValue]) -> JsResult<JsValue> {
    let name = method.name();
    let options = args
        .first()
        .and_then(object)
        .ok_or_else(|| error(format!("{name}: the options must be an object")))?;
    let (target, call) = if method == Method::Text {
        let text = text(&options, context)?;
        let target = target(&options, name, context)?;
        let color = target.color;
        (target, ToolCall::Text(Text { color, ..text }))
    } else {
        let (target, gesture) = gesture(&options, method, context)?;
        (target, ToolCall::Gesture(gesture))
    };
    let prefix = if method == Method::Text {
        name
    } else {
        "ScriptToolLoop"
    };
    run(context, name, prefix, target, &call)
}

/// LibreSprite's `parseToolOptions` and the method's own options.
fn gesture(
    options: &JsObject,
    method: Method,
    context: &mut Context,
) -> JsResult<(Target, Gesture)> {
    let name = method.name();
    let target = target(options, name, context)?;
    let tool = match string(options, "tool", context)? {
        Some(id) if TOOL_IDS.contains(&id.as_str()) => id,
        Some(id) => return Err(error(format!("Unknown tool id: {id}"))),
        None => match method.default_tool() {
            Some(id) => id.to_owned(),
            None => host(context)?
                .borrow()
                .tools
                .as_ref()
                .map(|tools| tools.active_tool())
                .unwrap_or_default(),
        },
    };
    let ink = match string(options, "ink", context)? {
        Some(id) if id.is_empty() => None,
        Some(id) if INK_IDS.contains(&id.as_str()) => Some(id),
        Some(id) => return Err(error(format!("Unknown ink id: {id}"))),
        None => None,
    };
    let brush = brush(options, name, context)?;
    let opacity = match number(options, "opacity", context)? {
        Some(number) => Some(
            u8::try_from(int(number))
                .map_err(|_| error(format!("{name}: the opacity must be between 0 and 255")))?,
        ),
        None => None,
    };
    let mut gesture = Gesture {
        tool,
        ink,
        brush,
        color: target.color,
        opacity,
        filled: None,
        tolerance: None,
        contiguous: None,
        events: Vec::new(),
    };
    let point = |x: &str, y: &str, context: &mut Context| -> JsResult<(i32, i32)> {
        Ok((
            coordinate(options, x, name, context)?,
            coordinate(options, y, name, context)?,
        ))
    };
    match method {
        Method::Stroke => {
            if !FREEHAND.contains(&gesture.tool.as_str()) {
                return Err(error(format!(
                    "tools.stroke: '{}' is not a supported freehand tool (pencil, eraser, spray, contour, blur, jumble)",
                    gesture.tool
                )));
            }
            gesture.filled = boolean(options, "filled", context)?;
            gesture.events = stroke_events(options, context)?;
        }
        Method::Line | Method::Rectangle | Method::Ellipse => {
            let from = point("x1", "y1", context)?;
            let to = point("x2", "y2", context)?;
            if method != Method::Line {
                gesture.filled = Some(boolean(options, "filled", context)?.unwrap_or(false));
            }
            gesture.events = two_points(from, to);
        }
        Method::Curve => {
            let points = [
                point("x1", "y1", context)?,
                point("x2", "y2", context)?,
                point("x3", "y3", context)?,
                point("x4", "y4", context)?,
            ];
            gesture.events = four_points(points);
        }
        Method::Fill => {
            let at = point("x", "y", context)?;
            if let Some(number) = number(options, "tolerance", context)? {
                gesture.tolerance = Some(u8::try_from(int(number)).map_err(|_| {
                    error("tools.fill: the tolerance must be between 0 and 255".to_owned())
                })?);
            }
            gesture.contiguous = boolean(options, "contiguous", context)?;
            gesture.events = vec![event(Pointer::Down, at), event(Pointer::Up, at)];
        }
        Method::Text => unreachable!("text is not a gesture"),
    }
    Ok((target, gesture))
}

fn event(pointer: Pointer, (x, y): (i32, i32)) -> PointerEvent {
    PointerEvent {
        pointer,
        x,
        y,
        pressure: 1.0,
    }
}

/// A press at the first point, a move to the second and a release there.
fn two_points(from: (i32, i32), to: (i32, i32)) -> Vec<PointerEvent> {
    vec![
        event(Pointer::Down, from),
        event(Pointer::Move, to),
        event(Pointer::Up, to),
    ]
}

/// The curve tool's clicks: a drag between the ends, then a click on each
/// control point, as LibreSprite's `four_points` orders them.
fn four_points([p1, p2, p3, p4]: [(i32, i32); 4]) -> Vec<PointerEvent> {
    use Pointer::{Down, Move, Up};
    vec![
        event(Down, p1),
        event(Move, p4),
        event(Up, p4),
        event(Down, p2),
        event(Move, p2),
        event(Up, p2),
        event(Move, p3),
        event(Down, p3),
        event(Up, p3),
    ]
}

/// A press at the first point, a move to each other one and a release at
/// the last.
fn stroke_events(options: &JsObject, context: &mut Context) -> JsResult<Vec<PointerEvent>> {
    let points = array(&get(options, "points", context)?).ok_or_else(|| {
        error(
            "tools.stroke: 'points' is required (an array of [x, y] or [x, y, pressure])"
                .to_owned(),
        )
    })?;
    let length = points.length(context)?;
    if length == 0 {
        return Err(error(
            "tools.stroke: at least one point is needed".to_owned(),
        ));
    }
    let mut events = Vec::new();
    for index in 0..length {
        let point = array(&points.get(index, context)?).ok_or_else(|| {
            error("tools.stroke: each point must be [x, y] or [x, y, pressure]".to_owned())
        })?;
        let size = point.length(context)?;
        if size < 2 {
            return Err(error(
                "tools.stroke: each point needs at least x and y".to_owned(),
            ));
        }
        let mut item = |index: u64| -> JsResult<f64> {
            Ok(point.get(index, context)?.as_number().unwrap_or(0.0))
        };
        let pressure = if size >= 3 {
            let pressure = item(2)? as f32;
            if !(0.0..=1.0).contains(&pressure) {
                return Err(error(
                    "tools.stroke: the pressure must be between 0 and 1".to_owned(),
                ));
            }
            pressure
        } else {
            1.0
        };
        events.push(PointerEvent {
            pointer: if index == 0 {
                Pointer::Down
            } else {
                Pointer::Move
            },
            x: int(item(0)?),
            y: int(item(1)?),
            pressure,
        });
    }
    let last = *events.last().expect("a stroke has a point");
    events.push(PointerEvent {
        pointer: Pointer::Up,
        ..last
    });
    Ok(events)
}

/// LibreSprite's `parseBrush`: the brush changes, checked.
fn brush(options: &JsObject, name: &str, context: &mut Context) -> JsResult<BrushOptions> {
    let mut brush = BrushOptions::default();
    let Some(object) = object(&get(options, "brush", context)?) else {
        return Ok(brush);
    };
    if let Some(kind) = string(&object, "type", context)? {
        brush.kind = Some(match kind.as_str() {
            "circle" => BrushType::Circle,
            "square" => BrushType::Square,
            "line" => BrushType::Line,
            "image" => BrushType::Image,
            _ => return Err(error(format!("{name}: unknown brush type: {kind}"))),
        });
    }
    // The size and angle apply to the shape brushes only.
    if brush.kind != Some(BrushType::Image) {
        if let Some(size) = number(&object, "size", context)? {
            let size = int(size);
            if !(i32::from(pixelee_core::brush::MIN_SIZE)
                ..=i32::from(pixelee_core::brush::MAX_SIZE))
                .contains(&size)
            {
                return Err(error(format!(
                    "{name}: the brush size must be between {} and {}",
                    pixelee_core::brush::MIN_SIZE,
                    pixelee_core::brush::MAX_SIZE
                )));
            }
            brush.size = u16::try_from(size).ok();
        }
        if let Some(angle) = number(&object, "angle", context)? {
            let angle = int(angle);
            if !(0..=359).contains(&angle) {
                return Err(error(format!(
                    "{name}: the brush angle must be between 0 and 359"
                )));
            }
            brush.angle = Some(angle);
        }
    }
    if let Some(pattern) = string(&object, "pattern", context)? {
        brush.pattern = Some(match pattern.as_str() {
            "aligned_to_source" => BrushPattern::AlignedToSource,
            "aligned_to_destination" => BrushPattern::AlignedToDestination,
            "paint_brush" => BrushPattern::PaintBrush,
            _ => return Err(error(format!("{name}: unknown brush pattern: {pattern}"))),
        });
    }
    if let Some(image) = object_value(&get(&object, "image", context)?) {
        brush.image =
            Some(crate::sprite::image_of(&image, context)?.ok_or_else(|| {
                error(format!("{name}: the brush 'image' must be an Image object"))
            })?);
    }
    if brush.kind == Some(BrushType::Image) && brush.image.is_none() {
        return Err(error(format!(
            "{name}: an image brush needs the 'image' field"
        )));
    }
    Ok(brush)
}

/// Any object, arrays included.
fn object_value(value: &JsValue) -> Option<JsObject> {
    value.as_object()
}

/// LibreSprite's checks of `tools.text`'s own options, before the target.
fn text(options: &JsObject, context: &mut Context) -> JsResult<Text> {
    let name = Method::Text.name();
    let x = coordinate(options, "x", name, context)?;
    let y = coordinate(options, "y", name, context)?;
    let text = string(options, "string", context)?
        .ok_or_else(|| error(format!("{name}: 'string' is required")))?;
    if text.is_empty() {
        return Err(error(format!("{name}: 'string' must not be empty")));
    }
    let font = string(options, "font", context)?
        .ok_or_else(|| error(format!("{name}: 'font' is required (a TTF/OTF file path)")))?;
    let font = crate::host_api::resolve(context, &font)?;
    let size = number(options, "size", context)?.ok_or_else(|| {
        error(format!(
            "{name}: 'size' is required (an integer between 1 and 999)"
        ))
    })?;
    let size = u16::try_from(int(size))
        .ok()
        .filter(|size| (1..=999).contains(size))
        .ok_or_else(|| error(format!("{name}: the font size must be between 1 and 999")))?;
    let antialias = boolean(options, "antialias", context)?;
    Ok(Text {
        x,
        y,
        text,
        font,
        size,
        antialias,
        color: None,
    })
}

/// Checks the layer as LibreSprite's tool loop does, runs the call on the
/// host and makes it an undo step of its own.
fn run(
    context: &mut Context,
    name: &'static str,
    prefix: &str,
    target: Target,
    call: &ToolCall,
) -> JsResult<JsValue> {
    let mut state = host(context)?.borrow_mut();
    let crate::Host {
        sprite,
        tools,
        steps,
        transaction_depth,
        ..
    } = &mut *state;
    let current = sprite.as_ref().ok_or_else(crate::no_sprite)?;
    let layer = current
        .layers()
        .iter()
        .find(|layer| layer.id() == target.layer)
        .ok_or_else(|| error(format!("{name}: the layer index is out of range")))?;
    if !layer.visible() {
        return Err(error(format!("{prefix}: the layer is hidden")));
    }
    if !layer.editable() {
        return Err(error(format!("{prefix}: the layer is locked")));
    }
    if layer.is_group() {
        return Err(error(format!("{prefix}: the layer is a group")));
    }
    let tools = tools
        .as_mut()
        .ok_or_else(|| error(format!("{name}: no UI context is available")))?;
    let outcome = tools
        .run_tool(ToolRequest {
            method: name,
            sprite: current,
            layer: target.layer,
            frame: target.frame,
            call,
        })
        .map_err(error)?;
    if let Some(ToolOutcome {
        sprite: edited,
        label,
    }) = outcome
    {
        let before = sprite.replace(edited).expect("the call had a sprite");
        if *transaction_depth == 0 {
            let after = sprite.as_ref().expect("the call left a sprite");
            steps.tool_call(&label, before, after);
        }
    }
    Ok(JsValue::undefined())
}
