// SPDX-License-Identifier: GPL-2.0-only

//! The `file` object: file formats written in script, after LibreSprite's
//! `src/app/script/api/file_script.cpp` and `src/app/file/script_file_format.cpp`.
//! A script registers a format with `file.registerFormat`. Opening or saving
//! a file with one of its extensions raises a `format_load` or `format_save`
//! event with a request ID, and the script answers through `file.onLoad`,
//! `file.onSave` or their error forms. A [`FormatHost`] keeps the formats
//! and the open requests.

use crate::{host, host_api::bytes_of, print, script_error};
use boa_engine::{
    Context, JsObject, JsResult, JsString, JsValue, NativeFunction, js_string,
    object::{FunctionObjectBuilder, ObjectInitializer, builtins::JsArray},
    property::PropertyKey,
};
use pixelee_core::{
    Cel, Depth, Image, Layer, LayerFlag, MAX_IMAGE_DIMENSION, PaletteEntry, Sprite,
};
use std::path::PathBuf;

/// The most frames a codec reply may claim, as in LibreSprite.
pub const MAX_CODEC_FRAMES: usize = 10_000;

/// A format a script registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptFormat {
    /// The canonical path of the script, which answers the codec events.
    pub script: PathBuf,
    pub name: String,
    /// The extensions, as the script wrote them, without dots.
    pub extensions: Vec<String>,
    pub load: bool,
    pub save: bool,
}

/// A codec's answer to a request.
#[derive(Clone, Debug, PartialEq)]
pub enum CodecReply {
    /// Frames that passed LibreSprite's checks, as a sprite.
    Sprite(Box<Sprite>),
    /// The bytes of a saved file.
    Bytes(Vec<u8>),
    /// A reply that failed the checks, with LibreSprite's message.
    Invalid(String),
    /// `file.onLoadError` or `file.onSaveError`, with the script's message.
    Error(String),
}

/// Keeps script formats and the requests waiting for their codecs.
pub trait FormatHost {
    /// Registers `format`, replacing the one the same script registered.
    fn register(&mut self, format: ScriptFormat);
    /// Answers request `id`. False when no such request is waiting.
    fn settle(&mut self, id: i32, reply: CodecReply) -> bool;
    /// Restarts the watchdog of request `id`. False when no such request is
    /// waiting.
    fn reset_watchdog(&mut self, id: i32) -> bool;
    /// Called while the script's event loop waits, and only then, so a codec
    /// working without a break cannot run out its watchdog.
    fn tick(&mut self) {}
}

/// Builds the `File` constructor and the `file` object.
pub(crate) fn install(context: &mut Context) -> JsResult<()> {
    let constructor = FunctionObjectBuilder::new(
        context.realm(),
        NativeFunction::from_fn_ptr(|_, _, context| Ok(file_object(context).into())),
    )
    .name(js_string!("File"))
    .constructor(true)
    .build();
    context.register_global_property(
        js_string!("File"),
        constructor,
        boa_engine::property::Attribute::all(),
    )?;
    // LibreSprite runs `globalThis.file = new File();`.
    let file = file_object(context);
    context.register_global_property(
        js_string!("file"),
        file,
        boa_engine::property::Attribute::all(),
    )?;
    Ok(())
}

fn file_object(context: &mut Context) -> JsObject {
    ObjectInitializer::new(context)
        .function(
            NativeFunction::from_fn_ptr(register_format),
            js_string!("registerFormat"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| resolve("file.onLoad", args, context)),
            js_string!("onLoad"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| resolve("file.onSave", args, context)),
            js_string!("onSave"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| fail("file.onLoadError", args, context)),
            js_string!("onLoadError"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| fail("file.onSaveError", args, context)),
            js_string!("onSaveError"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(reset_watchdog),
            js_string!("resetWatchdog"),
            1,
        )
        .build()
}

const USAGE: &str = "file.registerFormat: expected {name, extensions, load, save}";

/// A property of `object` if it holds a string.
fn string_field(object: &JsObject, key: &str, context: &mut Context) -> JsResult<Option<String>> {
    Ok(own(object, key, context)?
        .and_then(|value| value.as_string().map(|text| text.to_std_string_escaped())))
}

/// An own property of `object`, as LibreSprite's JSON conversion sees it.
fn own(object: &JsObject, key: &str, context: &mut Context) -> JsResult<Option<JsValue>> {
    let key = PropertyKey::from(JsString::from(key));
    if !object.has_own_property(key.clone(), context)? {
        return Ok(None);
    }
    object.get(key, context).map(Some)
}

fn register_format(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let spec = args.first().and_then(JsValue::as_object).filter(|spec| {
        !spec.is_callable() && !spec.is_array() && !is_bytes(&JsValue::from(spec.clone()))
    });
    let Some(spec) = spec else {
        print(context, USAGE);
        return Ok(JsValue::null());
    };
    let name = string_field(&spec, "name", context)?.filter(|name| !name.is_empty());
    let extensions = string_field(&spec, "extensions", context)?.filter(|list| !list.is_empty());
    let (Some(name), Some(extensions)) = (name, extensions) else {
        print(context, USAGE);
        return Ok(JsValue::null());
    };
    let flag = |key: &str, context: &mut Context| -> JsResult<bool> {
        Ok(own(&spec, key, context)?.and_then(|value| value.as_boolean()) == Some(true))
    };
    let load = flag("load", context)?;
    if load && !crate::host_api::allowed(context, crate::Permission::FsRead)? {
        return Err(script_error(&crate::Permission::FsRead.deny_message()).into());
    }
    let save = flag("save", context)?;
    if save && !crate::host_api::allowed(context, crate::Permission::FsWrite)? {
        return Err(script_error(&crate::Permission::FsWrite.deny_message()).into());
    }
    let mut state = host(context)?.borrow_mut();
    // LibreSprite keys formats by the running script's file.
    let script = state
        .script
        .clone()
        .unwrap_or_else(|| PathBuf::from(&state.filename));
    let format = ScriptFormat {
        script,
        name,
        extensions: extensions
            .split(',')
            .filter(|extension| !extension.is_empty())
            .map(str::to_owned)
            .collect(),
        load,
        save,
    };
    match state.formats.as_mut() {
        Some(formats) => formats.register(format),
        None => {
            drop(state);
            print(
                context,
                "file.registerFormat: script formats are not available here",
            );
        }
    }
    Ok(JsValue::undefined())
}

/// The request ID argument, converted as LibreSprite's `(int)id`.
fn request_id(args: &[JsValue], context: &mut Context) -> JsResult<i32> {
    let id = args
        .first()
        .cloned()
        .unwrap_or_default()
        .to_number(context)?;
    Ok(id as i32)
}

fn settle(name: &str, id: i32, reply: CodecReply, context: &mut Context) -> JsResult<JsValue> {
    let settled = host(context)?
        .borrow_mut()
        .formats
        .as_mut()
        .is_some_and(|formats| formats.settle(id, reply));
    if !settled {
        print(
            context,
            &format!("{name}: unknown or completed request id {id}"),
        );
    }
    Ok(JsValue::undefined())
}

fn resolve(name: &str, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let id = request_id(args, context)?;
    let value = args.get(1).cloned().unwrap_or_default();
    let reply = match bytes_of(&value, context)? {
        Some(bytes) => CodecReply::Bytes(bytes),
        None => match load_reply(&value, context)? {
            Ok(sprite) => CodecReply::Sprite(Box::new(sprite)),
            Err(message) => CodecReply::Invalid(message),
        },
    };
    settle(name, id, reply, context)
}

fn fail(name: &str, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let id = request_id(args, context)?;
    let message = crate::as_string(args, 1, context)?;
    settle(name, id, CodecReply::Error(message), context)
}

fn reset_watchdog(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let id = request_id(args, context)?;
    let reset = host(context)?
        .borrow_mut()
        .formats
        .as_mut()
        .is_some_and(|formats| formats.reset_watchdog(id));
    if !reset {
        print(
            context,
            &format!("file.resetWatchdog: unknown or completed request id {id}"),
        );
    }
    Ok(JsValue::undefined())
}

fn is_bytes(value: &JsValue) -> bool {
    value.as_object().is_some_and(|object| {
        boa_engine::object::builtins::JsUint8Array::from_object(object.clone()).is_ok()
            || boa_engine::object::builtins::JsUint8ClampedArray::from_object(object.clone())
                .is_ok()
    })
}

/// Whether LibreSprite's JSON conversion makes `value` an object: not an
/// array, a function or a byte array.
fn as_plain_object(value: &JsValue) -> Option<JsObject> {
    value
        .as_object()
        .filter(|object| !object.is_array() && !object.is_callable() && !is_bytes(value))
}

/// The pixel format of a load descriptor: its bytes per pixel, and whether
/// it loads as an indexed sprite.
fn load_format(format: &str) -> Option<(usize, bool)> {
    match format {
        "INDEXED" => Some((1, true)),
        "RGB" => Some((3, false)),
        "RGBA" => Some((4, false)),
        "GRAYA" => Some((2, false)),
        _ => None,
    }
}

/// One checked frame of a load reply.
struct Frame {
    format: String,
    data: Vec<u8>,
    palette: Option<Vec<f64>>,
    transparent: Option<u8>,
}

/// Checks a `file.onLoad` reply as LibreSprite does and builds the sprite:
/// one layer, one cel per frame. The error is LibreSprite's message.
fn load_reply(value: &JsValue, context: &mut Context) -> JsResult<Result<Sprite, String>> {
    let Some(object) = as_plain_object(value) else {
        return Ok(Err("format codec: expected { frames: [...] }".into()));
    };
    let descriptors = match own(&object, "frames", context)? {
        Some(frames) => {
            let Some(array) = frames
                .as_object()
                .filter(|frames| frames.is_array())
                .and_then(|frames| JsArray::from_object(frames.clone()).ok())
            else {
                return Ok(Err("format codec: frames must be an array".into()));
            };
            let length = array.length(context)?;
            if length as usize > MAX_CODEC_FRAMES {
                return Ok(Err(format!("format codec: too many frames ({length})")));
            }
            (0..length)
                .map(|index| array.get(index, context))
                .collect::<JsResult<Vec<_>>>()?
        }
        None => vec![value.clone()],
    };
    if descriptors.is_empty() {
        return Ok(Err("format codec: no frames".into()));
    }
    let mut size = (0, 0);
    let mut indexed = false;
    let mut frames = Vec::with_capacity(descriptors.len());
    for (index, descriptor) in descriptors.iter().enumerate() {
        let number = index + 1;
        let Some(d) = as_plain_object(descriptor) else {
            return Ok(Err(format!(
                "format codec: frame {number} is not an object"
            )));
        };
        let width = own(&d, "width", context)?.and_then(|value| value.as_number());
        let height = own(&d, "height", context)?.and_then(|value| value.as_number());
        let (Some(width), Some(height)) = (width, height) else {
            return Ok(Err(format!(
                "format codec: frame {number}: missing width/height"
            )));
        };
        let (width, height) = (width as i32, height as i32);
        let limit = i32::from(MAX_IMAGE_DIMENSION);
        if width <= 0 || height <= 0 || width > limit || height > limit {
            return Ok(Err(format!(
                "format codec: bad frame dimensions ({width}x{height})"
            )));
        }
        if index == 0 {
            size = (width, height);
        } else if (width, height) != size {
            return Ok(Err("format codec: frames have different sizes".into()));
        }
        let format = string_field(&d, "format", context)?.unwrap_or_default();
        let Some((bytes_per_pixel, is_indexed)) = load_format(&format) else {
            return Ok(Err(format!(
                "format codec: unknown frame format \"{format}\""
            )));
        };
        if index == 0 {
            indexed = is_indexed;
        } else if is_indexed != indexed {
            return Ok(Err(
                "format codec: frames have different pixel formats".into()
            ));
        }
        let data = match own(&d, "data", context)? {
            Some(data) => bytes_of(&data, context)?,
            None => None,
        };
        let Some(data) = data else {
            return Ok(Err(format!(
                "format codec: frame {number}: missing pixel data"
            )));
        };
        if data.len() != width as usize * height as usize * bytes_per_pixel {
            return Ok(Err(format!(
                "format codec: frame {number}: data size mismatch"
            )));
        }
        let mut frame = Frame {
            format,
            data,
            palette: None,
            transparent: None,
        };
        if indexed {
            if let Some(palette) = own(&d, "palette", context)? {
                let array = palette
                    .as_object()
                    .filter(|palette| palette.is_array())
                    .and_then(|palette| JsArray::from_object(palette.clone()).ok());
                let length = match &array {
                    Some(array) => array.length(context)?,
                    None => 0,
                };
                let Some(array) = array.filter(|_| (1..=256).contains(&length)) else {
                    return Ok(Err(format!("format codec: frame {number}: bad palette")));
                };
                let entries = (0..length)
                    .map(|entry| {
                        array
                            .get(entry, context)
                            .map(|value| value.as_number().unwrap_or(0.0))
                    })
                    .collect::<JsResult<Vec<_>>>()?;
                frame.palette = Some(entries);
            }
            if let Some(transparent) = own(&d, "transparentIndex", context)? {
                let index = transparent.as_number().map(|index| index as i32);
                let Some(index) = index.filter(|index| (0..256).contains(index)) else {
                    return Ok(Err(format!(
                        "format codec: frame {number}: bad transparent index"
                    )));
                };
                frame.transparent = Some(index as u8);
            }
        }
        frames.push(frame);
    }
    Ok(build_sprite(size, indexed, frames).map_err(|error| error.to_string()))
}

/// LibreSprite's `doc::color_t` channels: red in the low byte.
fn unpack(color: f64) -> [u8; 4] {
    (color as i64 as u32).to_le_bytes()
}

fn pack([r, g, b, a]: [u8; 4]) -> f64 {
    f64::from(u32::from_le_bytes([r, g, b, a]))
}

fn build_sprite(
    (width, height): (i32, i32),
    indexed: bool,
    frames: Vec<Frame>,
) -> pixelee_core::Result<Sprite> {
    let (width, height) = (width as u16, height as u16);
    let depth = if indexed { Depth::Indexed } else { Depth::Rgba };
    let mut sprite = Sprite::empty(width, height, depth)?;
    // A frame without alpha loads as an opaque background layer.
    let alpha = if indexed {
        frames.iter().any(|frame| frame.transparent.is_some())
    } else {
        frames[0].format != "RGB"
    };
    let layer = if alpha {
        sprite.add_image_layer()?
    } else {
        let mut background = Layer::image("Background");
        background.set_flag(LayerFlag::Background, true);
        sprite.add_layer(background, 0)?
    };
    for frame in frames {
        let index = sprite.append_frame(100)?;
        let pixels = match frame.format.as_str() {
            "RGB" => frame
                .data
                .chunks_exact(3)
                .flat_map(|rgb| [rgb[0], rgb[1], rgb[2], 255])
                .collect(),
            "GRAYA" => frame
                .data
                .chunks_exact(2)
                .flat_map(|va| [va[0], va[0], va[0], va[1]])
                .collect(),
            _ => frame.data,
        };
        if let Some(palette) = frame.palette {
            sprite.palettes.insert(
                index,
                palette
                    .into_iter()
                    .map(|color| PaletteEntry {
                        color: unpack(color),
                        name: None,
                    })
                    .collect(),
            );
        }
        if let Some(transparent) = frame.transparent {
            sprite.transparent = transparent;
        }
        let image = Image::from_bytes(width, height, depth, pixels)?;
        sprite.set_cel(index, layer, Cel::image(image))?;
    }
    Ok(sprite)
}

/// The `format_save` payload: each frame of `sprite` rendered in its own
/// pixel format, as LibreSprite's frame descriptors.
pub(crate) fn save_frames(sprite: &Sprite, context: &mut Context) -> JsResult<JsValue> {
    let mut frames = Vec::with_capacity(sprite.frames().len());
    for frame in 0..sprite.frames().len() as u16 {
        let (format, bytes) = match sprite.depth {
            Depth::Indexed => (
                "INDEXED",
                sprite
                    .render_indexed(frame, None, false)
                    .map_err(crate::core_error)?
                    .to_bytes(),
            ),
            depth => {
                let rgba = sprite
                    .render(frame, None, false)
                    .map_err(crate::core_error)?
                    .to_bytes();
                if depth == Depth::Grayscale {
                    ("GRAY", rgba.chunks_exact(4).map(|pixel| pixel[0]).collect())
                } else {
                    ("RGBA", rgba)
                }
            }
        };
        let data = boa_engine::object::builtins::JsUint8Array::from_iter(bytes, context)?;
        let descriptor = ObjectInitializer::new(context)
            .property(
                js_string!("width"),
                sprite.width,
                boa_engine::property::Attribute::all(),
            )
            .property(
                js_string!("height"),
                sprite.height,
                boa_engine::property::Attribute::all(),
            )
            .property(
                js_string!("format"),
                js_string!(format),
                boa_engine::property::Attribute::all(),
            )
            .property(
                js_string!("data"),
                data,
                boa_engine::property::Attribute::all(),
            )
            .build();
        if sprite.depth == Depth::Indexed {
            let palette = sprite.palette(frame);
            let entries: Vec<JsValue> = palette
                .iter()
                .map(|entry| pack(entry.color).into())
                .collect();
            let length = entries.len();
            let entries = JsArray::from_iter(entries, context);
            descriptor.set(js_string!("palette"), entries, false, context)?;
            if usize::from(sprite.transparent) < length {
                descriptor.set(
                    js_string!("transparentIndex"),
                    f64::from(sprite.transparent),
                    false,
                    context,
                )?;
            }
        }
        frames.push(descriptor.into());
    }
    Ok(JsArray::from_iter(frames, context).into())
}
