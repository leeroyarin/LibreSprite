// SPDX-License-Identifier: GPL-2.0-only

//! `app.range`: the Timeline range a script reads, sets and edits. Edits go
//! through an [`EditHost`] so they share the frontends' edit path.

use crate::smart::{LoadedSource, NO_SOURCES, SourceLink};
use crate::surface::{NO_SURFACE_HOST, SurfaceOutcome, SurfaceRequest};
use boa_engine::{
    Context, JsObject, JsResult, JsString, JsValue, NativeFunction, js_string,
    object::{ObjectInitializer, builtins::JsArray},
    property::Attribute,
};
use pixelee_core::rotate::Flip;
use pixelee_core::{CelRange, Layer, LayerId, RangeKind, Rgba, SmartObject, Sprite};

/// Black, LibreSprite's default background color.
const BACKGROUND: Rgba = [0, 0, 0, 255];

/// The Layer Properties transform fields a script sets on Smart Objects;
/// `None` keeps a field.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SmartFields {
    pub reset: bool,
    pub angle: Option<f64>,
    pub scale_x: Option<f64>,
    pub scale_y: Option<f64>,
    pub flip_h: Option<bool>,
    pub flip_v: Option<bool>,
}

/// An edit over a range, as a script asks for it.
#[derive(Clone, Debug, PartialEq)]
pub enum RangeEdit {
    Move {
        dx: i32,
        dy: i32,
    },
    Cut {
        background: Rgba,
    },
    Clear {
        background: Rgba,
    },
    Fill(Rgba),
    Stroke(Rgba),
    Shift {
        dx: i32,
        dy: i32,
    },
    Flip {
        flip: Flip,
        background: Rgba,
    },
    /// Degrees clockwise.
    Rotate(f64),
    /// A ratio applied to each Smart Object's scale.
    Scale(f64),
    Transform(SmartFields),
    /// A pencil stroke through sprite points on the active cel, replayed on
    /// the other cels of the range.
    Paint {
        points: Vec<(u16, u16)>,
        color: Rgba,
    },
}

/// What a range edit works on.
pub struct RangeRequest<'a> {
    pub sprite: &'a Sprite,
    pub range: &'a CelRange,
    pub layer: Option<LayerId>,
    pub frame: u16,
    pub edit: &'a RangeEdit,
}

/// Runs range edits and Easymetric Studio actions for a script and finds
/// Smart Object sources. The studio implements it with the editor's commands
/// and source cache.
pub trait EditHost {
    /// The edited sprite, `None` when nothing changed, or why the edit
    /// failed.
    fn edit_range(&mut self, request: RangeRequest<'_>) -> Result<Option<Sprite>, String>;

    /// Runs an `EasymetricStudio` call; `None` when it names no action.
    fn surface_action(
        &mut self,
        request: SurfaceRequest<'_>,
    ) -> Result<Option<SurfaceOutcome>, String> {
        let _ = request;
        Err(NO_SURFACE_HOST.to_owned())
    }

    /// The source `object` links to, from the cache when unchanged on disk.
    fn smart_source(&mut self, object: &SmartObject) -> Result<LoadedSource, String> {
        let _ = object;
        Err(NO_SOURCES.to_owned())
    }

    /// The source `object` links to, read again from disk.
    fn reload_smart_source(&mut self, object: &SmartObject) -> Result<LoadedSource, String> {
        let _ = object;
        Err(NO_SOURCES.to_owned())
    }

    /// How `object`'s linked file looks on disk; `None` when the host
    /// cannot tell.
    fn smart_link(&mut self, object: &SmartObject) -> Option<SourceLink> {
        let _ = object;
        None
    }

    /// The path a script typed, made canonical when it names a file.
    fn resolve_link_path(&mut self, path: &str) -> String {
        path.to_owned()
    }

    /// Whether two paths name the same file, whether or not it exists.
    fn same_file(&mut self, first: &str, second: &str) -> bool {
        first == second
    }
}

pub(crate) fn build_range_object(context: &mut Context) -> JsResult<JsObject> {
    let get_type = crate::getter(context, |_, _, context| {
        let state = crate::host(context)?.borrow();
        let name = match state.range.as_ref() {
            None => "empty",
            Some(range) => match range.kind() {
                RangeKind::Cels => "cels",
                RangeKind::Layers => "layers",
                RangeKind::Frames => "frames",
            },
        };
        Ok(JsString::from(name).into())
    });
    let get_layers = crate::getter(context, |_, _, context| {
        let numbers: Vec<JsValue> = {
            let state = crate::host(context)?.borrow();
            match (&state.range, &state.sprite) {
                (Some(range), Some(sprite)) => sprite
                    .layers()
                    .iter()
                    .enumerate()
                    .filter(|(_, layer)| range.selected_layers().contains(&layer.id()))
                    .map(|(number, _)| JsValue::from(number as u32))
                    .collect(),
                _ => Vec::new(),
            }
        };
        Ok(JsArray::from_iter(numbers, context).into())
    });
    let get_frames = crate::getter(context, |_, _, context| {
        let frames: Vec<JsValue> = {
            let state = crate::host(context)?.borrow();
            state.range.as_ref().map_or_else(Vec::new, |range| {
                range
                    .selected_frames()
                    .iter()
                    .map(|&frame| JsValue::from(frame))
                    .collect()
            })
        };
        Ok(JsArray::from_iter(frames, context).into())
    });

    let mut builder = ObjectInitializer::new(context);
    builder
        .accessor(
            js_string!("type"),
            Some(get_type),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("layers"),
            Some(get_layers),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("frames"),
            Some(get_frames),
            None,
            Attribute::READONLY,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let layers = layer_ids(args.first(), context)?;
                set_range(context, Some(CelRange::of_layers(layers)))
            }),
            js_string!("selectLayers"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let frames = frame_numbers(args.first(), context)?;
                set_range(context, Some(CelRange::of_frames(frames)))
            }),
            js_string!("selectFrames"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let layers = layer_ids(args.first(), context)?;
                let frames = frame_numbers(args.get(1), context)?;
                set_range(context, Some(CelRange::of_cels(layers, frames)))
            }),
            js_string!("selectCels"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, _, context| set_range(context, None)),
            js_string!("clear"),
            0,
        );
    for (name, length, parse) in EDITS {
        builder.function(
            NativeFunction::from_copy_closure(move |_, args, context| {
                let edit = parse(args, context)?;
                edit_range(context, &edit)
            }),
            JsString::from(*name),
            *length,
        );
    }
    Ok(builder.build())
}

type Parse = fn(&[JsValue], &mut Context) -> JsResult<RangeEdit>;

const EDITS: &[(&str, usize, Parse)] = &[
    ("move", 2, |args, context| {
        Ok(RangeEdit::Move {
            dx: crate::i32_arg(args, 0, context)?,
            dy: crate::i32_arg(args, 1, context)?,
        })
    }),
    ("cut", 1, |args, context| {
        Ok(RangeEdit::Cut {
            background: color_or(args.first(), BACKGROUND, context)?,
        })
    }),
    ("clearCels", 1, |args, context| {
        Ok(RangeEdit::Clear {
            background: color_or(args.first(), BACKGROUND, context)?,
        })
    }),
    ("fill", 1, |args, context| {
        Ok(RangeEdit::Fill(color(args.first(), context)?))
    }),
    ("stroke", 1, |args, context| {
        Ok(RangeEdit::Stroke(color(args.first(), context)?))
    }),
    ("shift", 2, |args, context| {
        Ok(RangeEdit::Shift {
            dx: crate::i32_arg(args, 0, context)?,
            dy: crate::i32_arg(args, 1, context)?,
        })
    }),
    ("flip", 2, |args, context| {
        let flip = match crate::as_string(args, 0, context)?.as_str() {
            "horizontal" => Flip::Horizontal,
            "vertical" => Flip::Vertical,
            _ => {
                return Err(crate::script_error(
                    "app.range.flip: the direction must be 'horizontal' or 'vertical'",
                )
                .into());
            }
        };
        Ok(RangeEdit::Flip {
            flip,
            background: color_or(args.get(1), BACKGROUND, context)?,
        })
    }),
    ("rotate", 1, |args, context| {
        Ok(RangeEdit::Rotate(number(args.first(), context)?))
    }),
    ("scale", 1, |args, context| {
        Ok(RangeEdit::Scale(number(args.first(), context)?))
    }),
    ("transform", 1, |args, context| {
        Ok(RangeEdit::Transform(fields(args.first(), context)?))
    }),
    ("paint", 2, |args, context| {
        Ok(RangeEdit::Paint {
            points: points(args.first(), context)?,
            color: color(args.get(1), context)?,
        })
    }),
];

fn set_range(context: &mut Context, range: Option<CelRange>) -> JsResult<JsValue> {
    crate::host(context)?.borrow_mut().range = range.filter(|range| !range.is_empty());
    Ok(JsValue::undefined())
}

fn edit_range(context: &mut Context, edit: &RangeEdit) -> JsResult<JsValue> {
    let mut state = crate::host(context)?.borrow_mut();
    let crate::Host {
        sprite,
        range,
        edits,
        layer,
        frame,
        ..
    } = &mut *state;
    let current = sprite.as_ref().ok_or_else(crate::no_sprite)?;
    let range = range
        .as_ref()
        .ok_or_else(|| crate::script_error("app.range is empty"))?;
    let host = edits
        .as_mut()
        .ok_or_else(|| crate::script_error("range edits need the Pixelee Studio host"))?;
    let edited = host
        .edit_range(RangeRequest {
            sprite: current,
            range,
            layer: *layer,
            frame: *frame,
            edit,
        })
        .map_err(|error| crate::script_error(&error))?;
    let changed = edited.is_some();
    if let Some(edited) = edited {
        *sprite = Some(edited);
    }
    Ok(changed.into())
}

fn list(value: Option<&JsValue>, context: &mut Context) -> JsResult<Vec<JsValue>> {
    let object = value
        .and_then(JsValue::as_object)
        .ok_or_else(|| crate::script_error("app.range: expected an array"))?;
    let length = object
        .get(js_string!("length"), context)?
        .to_length(context)?;
    (0..length)
        .map(|index| object.get(index, context))
        .collect()
}

fn layer_ids(value: Option<&JsValue>, context: &mut Context) -> JsResult<Vec<LayerId>> {
    let numbers = list(value, context)?
        .iter()
        .map(|value| value.to_i32(context))
        .collect::<JsResult<Vec<_>>>()?;
    let state = crate::host(context)?.borrow();
    let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
    numbers
        .into_iter()
        .map(|number| {
            usize::try_from(number)
                .ok()
                .and_then(|number| sprite.layers().get(number))
                .map(Layer::id)
                .ok_or_else(|| {
                    crate::script_error(&format!("layer {number} does not exist")).into()
                })
        })
        .collect()
}

fn frame_numbers(value: Option<&JsValue>, context: &mut Context) -> JsResult<Vec<u16>> {
    let numbers = list(value, context)?
        .iter()
        .map(|value| value.to_i32(context))
        .collect::<JsResult<Vec<_>>>()?;
    let state = crate::host(context)?.borrow();
    let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
    numbers
        .into_iter()
        .map(|number| {
            u16::try_from(number)
                .ok()
                .filter(|&frame| usize::from(frame) < sprite.frames().len())
                .ok_or_else(|| {
                    crate::script_error(&format!("frame {number} does not exist")).into()
                })
        })
        .collect()
}

fn number(value: Option<&JsValue>, context: &mut Context) -> JsResult<f64> {
    value.cloned().unwrap_or_default().to_number(context)
}

fn color(value: Option<&JsValue>, context: &mut Context) -> JsResult<Rgba> {
    match value {
        Some(value) if !value.is_undefined() => Ok(value.to_u32(context)?.to_le_bytes()),
        _ => Err(crate::script_error("app.range: a color is required").into()),
    }
}

fn color_or(value: Option<&JsValue>, default: Rgba, context: &mut Context) -> JsResult<Rgba> {
    match value {
        Some(value) if !value.is_undefined() => color(Some(value), context),
        _ => Ok(default),
    }
}

fn points(value: Option<&JsValue>, context: &mut Context) -> JsResult<Vec<(u16, u16)>> {
    let points = list(value, context)?
        .iter()
        .map(|point| {
            let pair = list(Some(point), context)?;
            match pair.as_slice() {
                [x, y] => {
                    let (x, y) = (x.to_i32(context)?, y.to_i32(context)?);
                    u16::try_from(x)
                        .ok()
                        .zip(u16::try_from(y).ok())
                        .ok_or_else(|| {
                            crate::script_error("app.range.paint: a point is off the canvas").into()
                        })
                }
                _ => Err(crate::script_error("app.range.paint: points are [x, y] pairs").into()),
            }
        })
        .collect::<JsResult<Vec<_>>>()?;
    if points.is_empty() {
        return Err(crate::script_error("app.range.paint: no points").into());
    }
    Ok(points)
}

fn fields(value: Option<&JsValue>, context: &mut Context) -> JsResult<SmartFields> {
    let object = value
        .and_then(JsValue::as_object)
        .ok_or_else(|| crate::script_error("app.range.transform: expected an object"))?;
    let mut get = |name: &'static str| -> JsResult<Option<JsValue>> {
        let value = object.get(JsString::from(name), context)?;
        Ok((!value.is_undefined()).then_some(value))
    };
    let (reset, angle, scale_x, scale_y, flip_h, flip_v) = (
        get("reset")?,
        get("angle")?,
        get("scaleX")?,
        get("scaleY")?,
        get("flipH")?,
        get("flipV")?,
    );
    let mut float =
        |value: Option<JsValue>| value.map(|value| value.to_number(context)).transpose();
    Ok(SmartFields {
        reset: reset.is_some_and(|value| value.to_boolean()),
        angle: float(angle)?,
        scale_x: float(scale_x)?,
        scale_y: float(scale_y)?,
        flip_h: flip_h.map(|value| value.to_boolean()),
        flip_v: flip_v.map(|value| value.to_boolean()),
    })
}
