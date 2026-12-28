// SPDX-License-Identifier: GPL-2.0-only

use boa_engine::{
    Context, JsObject, JsResult, JsString, JsSymbol, JsValue, NativeFunction, js_string,
    object::{FunctionObjectBuilder, ObjectInitializer, builtins::JsArray},
};
use pixelee_core::{
    Depth, Image, Layer, Mask, PaletteEntry, Rect, Selection, Sprite, quantize::Dithering,
};
use std::collections::BTreeMap;

struct ParamDesc {
    name: &'static str,
    description: &'static str,
    required: bool,
    default_value: &'static str,
}

struct CommandDesc {
    id: &'static str,
    friendly_name: &'static str,
    params: &'static [ParamDesc],
}

const COMMANDS: &[CommandDesc] = &[
    CommandDesc {
        id: "NewFile",
        friendly_name: "New File",
        params: &[
            ParamDesc {
                name: "width",
                description: "Sprite width in pixels.",
                required: false,
                default_value: "32",
            },
            ParamDesc {
                name: "height",
                description: "Sprite height in pixels.",
                required: false,
                default_value: "32",
            },
            ParamDesc {
                name: "color-mode",
                description: "Pixel format: rgb, grayscale or indexed.",
                required: false,
                default_value: "rgb",
            },
            ParamDesc {
                name: "background",
                description: "Background color: transparent, white or black.",
                required: false,
                default_value: "transparent",
            },
        ],
    },
    CommandDesc {
        id: "NewLayer",
        friendly_name: "New Layer",
        params: &[
            ParamDesc {
                name: "top",
                description: "Create the layer on top; false inserts it above the active layer.",
                required: false,
                default_value: "false",
            },
            ParamDesc {
                name: "name",
                description: "Layer name. Empty generates a \"Layer N\" name.",
                required: false,
                default_value: "",
            },
        ],
    },
    CommandDesc {
        id: "DuplicateLayer",
        friendly_name: "Duplicate Layer",
        params: &[],
    },
    CommandDesc {
        id: "RemoveLayer",
        friendly_name: "Remove Layer",
        params: &[],
    },
    CommandDesc {
        id: "NewFrame",
        friendly_name: "New Frame",
        params: &[ParamDesc {
            name: "content",
            description: "Frame content: current, frame or empty.",
            required: false,
            default_value: "current",
        }],
    },
    CommandDesc {
        id: "RemoveFrame",
        friendly_name: "Remove Frame",
        params: &[],
    },
    CommandDesc {
        id: "GotoFirstFrame",
        friendly_name: "Go to First Frame",
        params: &[],
    },
    CommandDesc {
        id: "GotoPreviousFrame",
        friendly_name: "Go to Previous Frame",
        params: &[],
    },
    CommandDesc {
        id: "GotoNextFrame",
        friendly_name: "Go to Next Frame",
        params: &[],
    },
    CommandDesc {
        id: "GotoLastFrame",
        friendly_name: "Go to Last Frame",
        params: &[],
    },
    CommandDesc {
        id: "GotoFrame",
        friendly_name: "Go to Frame",
        params: &[ParamDesc {
            name: "frame",
            description: "Target zero-based frame number.",
            required: true,
            default_value: "0",
        }],
    },
    CommandDesc {
        id: "ChangePixelFormat",
        friendly_name: "Change Pixel Format",
        params: &[
            ParamDesc {
                name: "format",
                description: "Target pixel format: rgb, grayscale or indexed.",
                required: false,
                default_value: "rgb",
            },
            ParamDesc {
                name: "dithering",
                description: "Dithering when converting to indexed: none or ordered.",
                required: false,
                default_value: "none",
            },
        ],
    },
    CommandDesc {
        id: "DeselectMask",
        friendly_name: "Deselect",
        params: &[],
    },
    CommandDesc {
        id: "MaskAll",
        friendly_name: "Select All",
        params: &[],
    },
    CommandDesc {
        id: "EasymetricStudio",
        friendly_name: "Easymetric Studio",
        params: &[
            ParamDesc {
                name: "action",
                description: "The headless action, such as state, newObject or previewStats.",
                required: false,
                default_value: "",
            },
            ParamDesc {
                name: "object",
                description: "The object to work on: a key or name, Object 1, root or empty.",
                required: false,
                default_value: "",
            },
            ParamDesc {
                name: "out",
                description: "The file that receives the JSON or the export.",
                required: false,
                default_value: "",
            },
        ],
    },
];

pub(crate) fn build_command_constructor(
    context: &mut Context,
) -> JsResult<boa_engine::object::builtins::JsFunction> {
    let builder = FunctionObjectBuilder::new(
        context.realm(),
        NativeFunction::from_fn_ptr(|_, _, context| Ok(build_command_object(context)?.into())),
    )
    .name(js_string!("Command"))
    .constructor(true);
    Ok(builder.build())
}

pub(crate) fn build_command_object(context: &mut Context) -> JsResult<JsObject> {
    let params_sym: JsSymbol = crate::host(context)?.borrow().command_params_sym.clone();
    let params_bag = ObjectInitializer::new(context).build();

    let mut builder = ObjectInitializer::new(context);
    builder.function(
        NativeFunction::from_fn_ptr(|this, args, context| {
            let key = crate::as_string(args, 0, context)?;
            let value = crate::as_string(args, 1, context)?;
            let bag = receiver_params(this, context)?;
            bag.set(
                JsString::from(key.as_str()),
                JsString::from(value.as_str()),
                false,
                context,
            )?;
            Ok(this.clone())
        }),
        js_string!("setParameter"),
        2,
    );
    builder.function(
        NativeFunction::from_fn_ptr(|this, _, context| {
            let sym = crate::host(context)?.borrow().command_params_sym.clone();
            if let Some(obj) = this.as_object() {
                let fresh = ObjectInitializer::new(context).build();
                obj.set(sym, fresh, false, context)?;
            }
            Ok(this.clone())
        }),
        js_string!("clearParameters"),
        0,
    );
    builder.function(
        NativeFunction::from_fn_ptr(|_, args, context| {
            let name = crate::as_string(args, 0, context)?;
            let Some(desc) = COMMANDS.iter().find(|cmd| cmd.id == name) else {
                return Ok(JsValue::null());
            };
            let mut param_objs = Vec::with_capacity(desc.params.len());
            for param in desc.params {
                let mut pb = ObjectInitializer::new(context);
                pb.property(
                    js_string!("name"),
                    JsString::from(param.name),
                    boa_engine::property::Attribute::all(),
                )
                .property(
                    js_string!("description"),
                    JsString::from(param.description),
                    boa_engine::property::Attribute::all(),
                )
                .property(
                    js_string!("required"),
                    param.required,
                    boa_engine::property::Attribute::all(),
                );
                if !param.default_value.is_empty() {
                    pb.property(
                        js_string!("default"),
                        JsString::from(param.default_value),
                        boa_engine::property::Attribute::all(),
                    );
                }
                param_objs.push(pb.build().into());
            }
            let params_array = JsArray::from_iter(param_objs, context);
            let rsp = ObjectInitializer::new(context)
                .property(
                    js_string!("name"),
                    JsString::from(desc.id),
                    boa_engine::property::Attribute::all(),
                )
                .property(
                    js_string!("friendlyName"),
                    JsString::from(desc.friendly_name),
                    boa_engine::property::Attribute::all(),
                )
                .property(
                    js_string!("params"),
                    params_array,
                    boa_engine::property::Attribute::all(),
                )
                .build();
            Ok(rsp.into())
        }),
        js_string!("info"),
        1,
    );

    for desc in COMMANDS {
        let cmd_id = desc.id;
        builder.function(
            NativeFunction::from_copy_closure(move |this, args, context| {
                run_command_call(cmd_id, this, args, context)
            }),
            JsString::from(cmd_id),
            1,
        );
    }

    let obj = builder.build();
    obj.set(params_sym, params_bag, false, context)?;
    Ok(obj)
}

fn receiver_params(this: &JsValue, context: &mut Context) -> JsResult<JsObject> {
    let sym = crate::host(context)?.borrow().command_params_sym.clone();
    let Some(obj) = this.as_object() else {
        return Err(crate::script_error("Command receiver must be an object").into());
    };
    let val = obj.get(sym.clone(), context)?;
    if let Some(bag) = val.as_object() {
        Ok(bag)
    } else {
        let fresh = ObjectInitializer::new(context).build();
        obj.set(sym, fresh.clone(), false, context)?;
        Ok(fresh)
    }
}

fn read_params_map(bag: &JsObject, context: &mut Context) -> JsResult<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    for key in bag.own_property_keys(context)? {
        if matches!(key, boa_engine::property::PropertyKey::Symbol(_)) {
            continue;
        }
        let key_str = key.to_string();
        let val = bag.get(JsString::from(key_str.as_str()), context)?;
        if !val.is_undefined() {
            map.insert(key_str, val.to_string(context)?.to_std_string_escaped());
        }
    }
    Ok(map)
}

fn run_command_call(
    id: &str,
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let bag = receiver_params(this, context)?;
    let has_transient = args
        .first()
        .and_then(JsValue::as_object)
        .filter(|obj| !obj.is_array() && !obj.is_callable());
    let has_transient_params = has_transient.is_some();
    if let Some(transient) = has_transient {
        for key in transient.own_property_keys(context)? {
            if matches!(key, boa_engine::property::PropertyKey::Symbol(_)) {
                continue;
            }
            if transient.has_own_property(key.clone(), context)? {
                let key_str = key.to_string();
                let val = transient.get(JsString::from(key_str.as_str()), context)?;
                if val.is_undefined() {
                    continue;
                }
                let val_str = val.to_string(context)?.to_std_string_escaped();
                bag.set(
                    JsString::from(key_str.as_str()),
                    JsString::from(val_str.as_str()),
                    false,
                    context,
                )?;
            }
        }
    }
    let params = read_params_map(&bag, context)?;
    let result = if id == "EasymetricStudio" {
        crate::surface::run(params, context)
    } else {
        execute_command(id, &params, context).map(|executed| i32::from(executed).into())
    };
    if has_transient_params && let Some(obj) = this.as_object() {
        let sym = crate::host(context)?.borrow().command_params_sym.clone();
        let fresh = ObjectInitializer::new(context).build();
        obj.set(sym, fresh, false, context)?;
    }
    result
}

fn execute_command(
    id: &str,
    params: &BTreeMap<String, String>,
    context: &mut Context,
) -> JsResult<bool> {
    let mut state = crate::host(context)?.borrow_mut();
    match id {
        "NewFile" => {
            let width = match params.get("width") {
                Some(s) => match s.parse::<u16>() {
                    Ok(w) if w > 0 => w,
                    _ => return Ok(false),
                },
                None => 32,
            };
            let height = match params.get("height") {
                Some(s) => match s.parse::<u16>() {
                    Ok(h) if h > 0 => h,
                    _ => return Ok(false),
                },
                None => 32,
            };
            let depth = match params
                .get("color-mode")
                .or_else(|| params.get("colorMode"))
                .map(|s| s.to_ascii_lowercase())
                .as_deref()
            {
                None | Some("rgb") | Some("rgba") | Some("0") => Depth::Rgba,
                Some("grayscale") | Some("gray") | Some("1") => Depth::Grayscale,
                Some("indexed") | Some("2") => Depth::Indexed,
                Some(_) => return Ok(false),
            };
            let bg_rgba = match params
                .get("background")
                .map(|s| s.to_ascii_lowercase())
                .as_deref()
            {
                None | Some("transparent") => None,
                Some("white") => Some([255, 255, 255, 255]),
                Some("black") => Some([0, 0, 0, 255]),
                Some(_) => return Ok(false),
            };
            let Ok(image) = Image::blank(width, height, depth, 0) else {
                return Ok(false);
            };
            let Ok(mut sprite) = Sprite::from_image(image) else {
                return Ok(false);
            };
            if depth == Depth::Indexed {
                sprite.set_palette(
                    0,
                    vec![
                        PaletteEntry {
                            color: [0, 0, 0, 0],
                            name: None,
                        },
                        PaletteEntry {
                            color: [0, 0, 0, 255],
                            name: None,
                        },
                        PaletteEntry {
                            color: [255, 255, 255, 255],
                            name: None,
                        },
                    ],
                );
            }
            let layer_id = sprite.layers().first().map(Layer::id);
            if let (Some(rgba), Some(id)) = (bg_rgba, layer_id) {
                let Ok(fill) = sprite.native_color(0, rgba) else {
                    return Ok(false);
                };
                if sprite.convert_to_background(id, &fill).is_err() {
                    return Ok(false);
                }
            }
            state.layer = layer_id;
            state.frame = 0;
            state.sprite = Some(sprite);
            Ok(true)
        }
        "NewLayer" => {
            let active_layer = state.layer;
            let Some(sprite) = state.sprite.as_mut() else {
                return Ok(false);
            };
            let name = match params.get("name").map(String::as_str) {
                Some(name) if !name.is_empty() => name.to_owned(),
                _ => next_layer_name(sprite),
            };
            let top = params.get("top").is_some_and(|v| v == "true");
            let id = if top || active_layer.is_none() {
                sprite
                    .insert_layer_after(Layer::image(name), None)
                    .map_err(crate::core_error)?
            } else {
                sprite
                    .insert_layer_after(Layer::image(name), active_layer)
                    .map_err(crate::core_error)?
            };
            state.layer = Some(id);
            Ok(true)
        }
        "DuplicateLayer" => {
            let Some(active) = state.layer else {
                return Ok(false);
            };
            let Some(sprite) = state.sprite.as_mut() else {
                return Ok(false);
            };
            let Ok(copy) = sprite.duplicate_layer(active) else {
                return Ok(false);
            };
            state.layer = Some(copy);
            Ok(true)
        }
        "RemoveLayer" => {
            let Some(active) = state.layer else {
                return Ok(false);
            };
            let Some(sprite) = state.sprite.as_mut() else {
                return Ok(false);
            };
            let pos = sprite.layers().iter().position(|l| l.id() == active);
            if sprite.delete_layer(active).is_err() {
                return Ok(false);
            }
            let next_layer = pos
                .and_then(|idx| {
                    sprite
                        .layers()
                        .get(idx)
                        .or_else(|| idx.checked_sub(1).and_then(|p| sprite.layers().get(p)))
                })
                .or_else(|| sprite.layers().first())
                .map(Layer::id);
            state.layer = next_layer;
            Ok(true)
        }
        "NewFrame" => {
            let frame = state.frame;
            let Some(sprite) = state.sprite.as_mut() else {
                return Ok(false);
            };
            let Some(current) = sprite.frame(frame) else {
                return Ok(false);
            };
            let duration = current.duration().max(1);
            let copy = match params.get("content").map(String::as_str) {
                Some("empty") => None,
                None | Some("current") | Some("frame") | Some(_) => Some(frame),
            };
            let insert_at = frame.saturating_add(1);
            if sprite.insert_frame(insert_at, duration, copy).is_err() {
                return Ok(false);
            }
            state.frame = insert_at;
            Ok(true)
        }
        "RemoveFrame" => {
            let frame = state.frame;
            let Some(sprite) = state.sprite.as_mut() else {
                return Ok(false);
            };
            if sprite.delete_frame_range(frame..=frame).is_err() {
                return Ok(false);
            }
            let max_frame = sprite.frames().len().saturating_sub(1) as u16;
            state.frame = state.frame.min(max_frame);
            Ok(true)
        }
        "GotoFirstFrame" => {
            let Some(_) = state.sprite.as_ref() else {
                return Ok(false);
            };
            state.frame = 0;
            Ok(true)
        }
        "GotoPreviousFrame" => {
            let Some(sprite) = state.sprite.as_ref() else {
                return Ok(false);
            };
            if sprite.frames().is_empty() {
                return Ok(false);
            }
            state.frame = if state.frame == 0 {
                (sprite.frames().len() - 1) as u16
            } else {
                state.frame - 1
            };
            Ok(true)
        }
        "GotoNextFrame" => {
            let Some(sprite) = state.sprite.as_ref() else {
                return Ok(false);
            };
            if sprite.frames().is_empty() {
                return Ok(false);
            }
            state.frame = ((usize::from(state.frame) + 1) % sprite.frames().len()) as u16;
            Ok(true)
        }
        "GotoLastFrame" => {
            let Some(sprite) = state.sprite.as_ref() else {
                return Ok(false);
            };
            let Some(last) = sprite.frames().len().checked_sub(1) else {
                return Ok(false);
            };
            state.frame = last as u16;
            Ok(true)
        }
        "GotoFrame" => {
            let Some(sprite) = state.sprite.as_ref() else {
                return Ok(false);
            };
            let Some(target) = params.get("frame").and_then(|s| s.parse::<u16>().ok()) else {
                return Ok(false);
            };
            if usize::from(target) >= sprite.frames().len() {
                return Ok(false);
            }
            state.frame = target;
            Ok(true)
        }
        "ChangePixelFormat" => {
            let Some(sprite) = state.sprite.as_mut() else {
                return Ok(false);
            };
            let depth = match params
                .get("format")
                .map(|s| s.to_ascii_lowercase())
                .as_deref()
            {
                None | Some("rgb") | Some("rgba") | Some("0") => Depth::Rgba,
                Some("grayscale") | Some("gray") | Some("1") => Depth::Grayscale,
                Some("indexed") | Some("2") => Depth::Indexed,
                Some(_) => return Ok(false),
            };
            let dithering = match params
                .get("dithering")
                .map(|s| s.to_ascii_lowercase())
                .as_deref()
            {
                Some("ordered") => Dithering::Ordered,
                _ => Dithering::None,
            };
            if sprite.depth == Depth::Indexed
                && depth == Depth::Indexed
                && dithering == Dithering::Ordered
            {
                return Ok(false);
            }
            if sprite.set_color_mode(depth, dithering).is_err() {
                return Ok(false);
            }
            Ok(true)
        }
        "DeselectMask" => {
            let Some(sprite) = state.sprite.as_mut() else {
                return Ok(false);
            };
            let mut selection = sprite.selection().clone();
            selection.visible = false;
            sprite.set_selection(selection);
            Ok(true)
        }
        "MaskAll" => {
            let Some(sprite) = state.sprite.as_mut() else {
                return Ok(false);
            };
            let mask = Mask::from_rect(Rect {
                x: 0,
                y: 0,
                w: sprite.width,
                h: sprite.height,
            });
            sprite.set_selection(Selection {
                mask,
                visible: true,
            });
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn next_layer_name(sprite: &Sprite) -> String {
    let mut max_num = 0usize;
    for layer in sprite.layers() {
        if let Some(rest) = layer.name().strip_prefix("Layer ")
            && let Ok(num) = rest.parse::<usize>()
        {
            max_num = max_num.max(num);
        }
    }
    format!("Layer {}", max_num + 1)
}
