// SPDX-License-Identifier: GPL-2.0-only

#![forbid(unsafe_code)]

use boa_engine::builtins::promise::PromiseState;
use boa_engine::{
    Context, JsNativeError, JsResult, JsString, JsValue, NativeFunction, Source, js_string,
    module::IdleModuleLoader,
    object::{
        FunctionObjectBuilder, JsObject, ObjectInitializer,
        builtins::{JsPromise, JsUint8Array},
    },
    property::Attribute,
    vm::RuntimeLimits,
};
use pixelee_core::{Cel, CelData, Depth, Image, Layer, Rect, Sprite};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

const MAX_SCRIPT_BYTES: usize = 1024 * 1024;
type Site = (u16, u16);

struct Host {
    sprite: Option<Sprite>,
    layer: u16,
    frame: u16,
    storage: BTreeMap<String, String>,
}

pub struct Input<'a> {
    pub source: &'a [u8],
    pub sprite: Option<&'a Sprite>,
    pub filename: &'a str,
    pub layer: Option<u16>,
    pub frame: u16,
    pub version: &'a str,
    pub headless: bool,
    pub storage: BTreeMap<String, String>,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Error(String);

/// Returns the edited document only if the script and its queued jobs finish successfully.
pub fn run(input: Input<'_>) -> Result<Option<Sprite>, Error> {
    if input.source.len() > MAX_SCRIPT_BYTES {
        return Err(Error("script exceeds the size limit".into()));
    }
    let source = input.source;
    let layer = input.layer.unwrap_or_else(|| {
        input
            .sprite
            .and_then(|sprite| {
                sprite
                    .layers
                    .iter()
                    .rposition(|layer| !layer.group && layer.visible())
            })
            .unwrap_or(0) as u16
    });
    let mut context = Context::builder()
        .module_loader(Rc::new(IdleModuleLoader))
        .build()
        .map_err(js_error)?;
    let mut limits = RuntimeLimits::default();
    limits.set_loop_iteration_limit(10_000_000);
    limits.set_recursion_limit(128);
    context.set_runtime_limits(limits);
    let host = Host {
        sprite: input.sprite.cloned(),
        layer,
        frame: input.frame,
        storage: input.storage,
    };
    context.insert_data(RefCell::new(host));
    install_api(&mut context, input.filename, input.version, input.headless).map_err(js_error)?;
    let value = context.eval(Source::from_bytes(source)).map_err(js_error)?;
    context.run_jobs().map_err(js_error)?;
    if value.is_promise()
        && let Some(object) = value.as_object()
    {
        match JsPromise::from_object(object).map_err(js_error)?.state() {
            PromiseState::Rejected(reason) => {
                return Err(js_error(boa_engine::JsError::from_opaque(reason)));
            }
            PromiseState::Pending => {
                return Err(Error("script finished with a pending promise".to_owned()));
            }
            PromiseState::Fulfilled(_) => {}
        }
    }
    Ok(context
        .remove_data::<RefCell<Host>>()
        .and_then(|state| state.into_inner().sprite))
}

fn install_api(
    context: &mut Context,
    filename: &str,
    version: &str,
    headless: bool,
) -> JsResult<()> {
    let color_mode = ObjectInitializer::new(context)
        .property(js_string!("RGB"), 0, Attribute::READONLY)
        .property(js_string!("GRAYSCALE"), 1, Attribute::READONLY)
        .property(js_string!("INDEXED"), 2, Attribute::READONLY)
        .property(js_string!("BITMAP"), 3, Attribute::READONLY)
        .build();
    context.register_global_property(js_string!("ColorMode"), color_mode, Attribute::READONLY)?;
    let console = ObjectInitializer::new(context)
        .function(NativeFunction::from_fn_ptr(log), js_string!("log"), 1)
        .function(NativeFunction::from_fn_ptr(log), js_string!("error"), 1)
        .function(NativeFunction::from_fn_ptr(log), js_string!("warn"), 1)
        .build();
    context.register_global_property(js_string!("console"), console, Attribute::READONLY)?;

    let storage = ObjectInitializer::new(context)
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let key = as_string(args, 0, context)?;
                Ok(host(context)?
                    .borrow()
                    .storage
                    .get(&key)
                    .map_or(JsValue::undefined(), |value| {
                        JsString::from(value.as_str()).into()
                    }))
            }),
            js_string!("get"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let key = as_string(args, 0, context)?;
                let value = as_string(args, 1, context)?;
                host(context)?.borrow_mut().storage.insert(key, value);
                Ok(JsValue::undefined())
            }),
            js_string!("set"),
            2,
        )
        .build();
    context.register_global_property(js_string!("storage"), storage, Attribute::READONLY)?;

    let command = ObjectInitializer::new(context)
        .function(
            NativeFunction::from_fn_ptr(new_layer),
            js_string!("NewLayer"),
            0,
        )
        .build();
    context.register_global_property(
        js_string!("command"),
        command.clone(),
        Attribute::READONLY,
    )?;
    let pixel_color = pixel_color(context);
    let active_sprite = sprite_object(context, filename)?;
    let active_document = if active_sprite.is_null() {
        JsValue::null()
    } else {
        ObjectInitializer::new(context)
            .property(
                js_string!("sprite"),
                active_sprite.clone(),
                Attribute::READONLY,
            )
            .build()
            .into()
    };
    let active_layer = getter(context, |_, _, context| {
        Ok(host(context)?.borrow().layer.into())
    });
    let active_frame = getter(context, |_, _, context| {
        Ok(host(context)?.borrow().frame.into())
    });
    let active_image = getter(context, |_, _, context| {
        let site = {
            let host = host(context)?.borrow();
            (host.frame, host.layer)
        };
        image_object(context, site)
    });
    let app = ObjectInitializer::new(context)
        .property(js_string!("isHeadless"), headless, Attribute::READONLY)
        .property(
            js_string!("version"),
            JsString::from(version),
            Attribute::READONLY,
        )
        .property(
            js_string!("platform"),
            JsString::from(platform()),
            Attribute::READONLY,
        )
        .property(
            js_string!("activeSprite"),
            active_sprite,
            Attribute::READONLY,
        )
        .property(
            js_string!("activeDocument"),
            active_document,
            Attribute::READONLY,
        )
        .property(js_string!("command"), command, Attribute::READONLY)
        .property(js_string!("pixelColor"), pixel_color, Attribute::READONLY)
        .accessor(
            js_string!("activeLayerNumber"),
            Some(active_layer),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("activeFrameNumber"),
            Some(active_frame),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("activeImage"),
            Some(active_image),
            None,
            Attribute::READONLY,
        )
        .function(
            NativeFunction::from_fn_ptr(transaction),
            js_string!("transaction"),
            1,
        )
        .build();
    context.register_global_property(js_string!("app"), app, Attribute::READONLY)?;
    Ok(())
}

fn sprite_object(context: &mut Context, filename: &str) -> JsResult<JsValue> {
    let details = {
        let state = host(context)?.borrow();
        state.sprite.as_ref().map(|sprite| {
            (
                sprite.width,
                sprite.height,
                mode(sprite.depth),
                sprite.frames.len() as u32,
            )
        })
    };
    let Some((width, height, mode, frames)) = details else {
        return Ok(JsValue::null());
    };
    let palette_length = host(context)?
        .borrow()
        .sprite
        .as_ref()
        .map_or(0, |sprite| sprite.palette(0).len() as u32);
    let palette = ObjectInitializer::new(context)
        .property(js_string!("length"), palette_length, Attribute::READONLY)
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let index = number(args, 0, context)? as usize;
                let state = host(context)?.borrow();
                let sprite = state.sprite.as_ref().ok_or_else(no_sprite)?;
                let color = sprite
                    .palette(state.frame)
                    .get(index)
                    .map(|entry| entry.color)
                    .ok_or_else(|| script_error("palette index is out of range"))?;
                Ok(u32::from_le_bytes(color).into())
            }),
            js_string!("get"),
            1,
        )
        .build();
    let layers = getter(context, |_, _, context| {
        let state = host(context)?.borrow();
        Ok((state.sprite.as_ref().ok_or_else(no_sprite)?.layers.len() as u32).into())
    });
    Ok(ObjectInitializer::new(context)
        .property(js_string!("width"), width, Attribute::READONLY)
        .property(js_string!("height"), height, Attribute::READONLY)
        .property(js_string!("colorMode"), mode, Attribute::READONLY)
        .property(js_string!("totalFrames"), frames, Attribute::READONLY)
        .property(
            js_string!("filename"),
            JsString::from(filename),
            Attribute::READONLY,
        )
        .property(js_string!("palette"), palette, Attribute::READONLY)
        .accessor(
            js_string!("layerCount"),
            Some(layers),
            None,
            Attribute::READONLY,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let layer = index(args, 0, context)?;
                layer_object(context, layer)
            }),
            js_string!("layer"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let x = number(args, 0, context)? as i32;
                let y = number(args, 1, context)? as i32;
                let w = index(args, 2, context)?;
                let h = index(args, 3, context)?;
                host(context)?
                    .borrow_mut()
                    .sprite
                    .as_mut()
                    .ok_or_else(no_sprite)?
                    .crop(Rect { x, y, w, h })
                    .map_err(core_error)?;
                Ok(JsValue::undefined())
            }),
            js_string!("crop"),
            4,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, _, _| Ok(JsValue::undefined())),
            js_string!("commit"),
            0,
        )
        .build()
        .into())
}

fn layer_object(context: &mut Context, layer: u16) -> JsResult<JsValue> {
    let details = host(context)?
        .borrow()
        .sprite
        .as_ref()
        .and_then(|sprite| sprite.layers.get(usize::from(layer)))
        .map(|layer| (layer.flags, layer.group, layer.background()));
    let Some((flags, group, background)) = details else {
        return Ok(JsValue::null());
    };
    let get_name = getter(context, move |_, _, context| {
        let state = host(context)?.borrow();
        let layer = &state.sprite.as_ref().ok_or_else(no_sprite)?.layers[usize::from(layer)];
        Ok(JsString::from(layer.name.as_str()).into())
    });
    let set_name = FunctionObjectBuilder::new(
        context.realm(),
        NativeFunction::from_copy_closure(move |_, args, context| {
            let name = as_string(args, 0, context)?;
            let mut state = host(context)?.borrow_mut();
            state.sprite.as_mut().ok_or_else(no_sprite)?.layers[usize::from(layer)].name = name;
            Ok(JsValue::undefined())
        }),
    )
    .length(1)
    .build();
    Ok(ObjectInitializer::new(context)
        .property(js_string!("flags"), flags, Attribute::READONLY)
        .property(js_string!("isImage"), !group, Attribute::READONLY)
        .property(js_string!("isBackground"), background, Attribute::READONLY)
        .accessor(
            js_string!("name"),
            Some(get_name),
            Some(set_name),
            Attribute::default(),
        )
        .function(
            NativeFunction::from_copy_closure(move |_, args, context| {
                let frame = index(args, 0, context)?;
                cel_object(context, (frame, layer))
            }),
            js_string!("cel"),
            1,
        )
        .function(
            NativeFunction::from_copy_closure(move |_, args, context| {
                let frame = index(args, 0, context)?;
                create_cel(context, (frame, layer))?;
                cel_object(context, (frame, layer))
            }),
            js_string!("createCel"),
            1,
        )
        .build()
        .into())
}

fn cel_object(context: &mut Context, site: Site) -> JsResult<JsValue> {
    let (frame, layer) = site;
    let location = host(context)?
        .borrow()
        .sprite
        .as_ref()
        .and_then(|sprite| sprite.frames.get(usize::from(frame)))
        .and_then(|frame| frame.cels.get(&layer))
        .map(|cel| (cel.x, cel.y));
    let Some((x, y)) = location else {
        return Ok(JsValue::null());
    };
    let image = image_object(context, site)?;
    Ok(ObjectInitializer::new(context)
        .property(js_string!("x"), x, Attribute::READONLY)
        .property(js_string!("y"), y, Attribute::READONLY)
        .property(js_string!("frame"), frame, Attribute::READONLY)
        .property(js_string!("image"), image, Attribute::READONLY)
        .build()
        .into())
}

fn image_object(context: &mut Context, site: Site) -> JsResult<JsValue> {
    let details = host(context)?
        .borrow()
        .sprite
        .as_ref()
        .and_then(|sprite| sprite.image(site.0, site.1))
        .map(|image| (image.width(), image.height(), image.depth()));
    let Some((width, height, depth)) = details else {
        return Ok(JsValue::null());
    };
    Ok(ObjectInitializer::new(context)
        .property(js_string!("width"), width, Attribute::READONLY)
        .property(js_string!("height"), height, Attribute::READONLY)
        .property(
            js_string!("stride"),
            u32::from(width) * depth.channels() as u32,
            Attribute::READONLY,
        )
        .property(js_string!("format"), mode(depth), Attribute::READONLY)
        .function(
            NativeFunction::from_copy_closure(move |_, args, context| {
                let x = index(args, 0, context)?;
                let y = index(args, 1, context)?;
                let image = image_at(context, site)?;
                let mut pixel = [0; 4];
                if let Some(value) = image.pixel(x, y) {
                    pixel[..value.len()].copy_from_slice(value);
                }
                Ok(u32::from_le_bytes(pixel).into())
            }),
            js_string!("getPixel"),
            2,
        )
        .function(
            NativeFunction::from_copy_closure(move |_, args, context| {
                let x = index(args, 0, context)?;
                let y = index(args, 1, context)?;
                let color = number(args, 2, context)?.to_le_bytes();
                edit_image(context, site, |image| {
                    image.set_pixel(x, y, &color[..image.depth().channels()]);
                    Ok(())
                })?;
                Ok(JsValue::undefined())
            }),
            js_string!("putPixel"),
            3,
        )
        .function(
            NativeFunction::from_copy_closure(move |_, _, context| {
                let image = image_at(context, site)?;
                Ok(JsUint8Array::from_iter(image.bytes().iter().copied(), context)?.into())
            }),
            js_string!("getImageData"),
            0,
        )
        .function(
            NativeFunction::from_copy_closure(move |_, args, context| {
                let object = args
                    .first()
                    .and_then(JsValue::as_object)
                    .ok_or_else(|| script_error("expected Uint8Array"))?;
                let data = JsUint8Array::from_object(object)?.to_vec(context)?;
                edit_image(context, site, |image| {
                    if data.len() != image.bytes().len() {
                        return Err(script_error("incorrect image data length").into());
                    }
                    image.pixels_mut().copy_from_slice(&data);
                    Ok(())
                })?;
                Ok(JsValue::undefined())
            }),
            js_string!("putImageData"),
            1,
        )
        .function(
            NativeFunction::from_copy_closure(move |_, args, context| {
                let color = number(args, 0, context)?.to_le_bytes();
                edit_image(context, site, |image| {
                    let channels = image.depth().channels();
                    for pixel in image.pixels_mut().chunks_exact_mut(channels) {
                        pixel.copy_from_slice(&color[..channels]);
                    }
                    Ok(())
                })?;
                Ok(JsValue::undefined())
            }),
            js_string!("clear"),
            1,
        )
        .build()
        .into())
}

fn edit_image(
    context: &Context,
    (mut frame, layer): Site,
    edit: impl FnOnce(&mut Image) -> JsResult<()>,
) -> JsResult<()> {
    let mut state = host(context)?.borrow_mut();
    let sprite = state.sprite.as_mut().ok_or_else(no_sprite)?;
    loop {
        let cel = sprite
            .frames
            .get_mut(usize::from(frame))
            .and_then(|frame| frame.cels.get_mut(&layer))
            .ok_or_else(|| script_error("cel has no image"))?;
        match &mut cel.data {
            CelData::Pixels(image) => return edit(image),
            CelData::Link(to) if *to < frame => frame = *to,
            CelData::Link(_) => return Err(script_error("invalid linked cel").into()),
        }
    }
}

fn image_at(context: &Context, (frame, layer): Site) -> JsResult<Image> {
    host(context)?
        .borrow()
        .sprite
        .as_ref()
        .and_then(|sprite| sprite.image(frame, layer))
        .cloned()
        .ok_or_else(|| script_error("cel has no image").into())
}

fn create_cel(context: &Context, (frame, layer): Site) -> JsResult<()> {
    let mut state = host(context)?.borrow_mut();
    let sprite = state.sprite.as_mut().ok_or_else(no_sprite)?;
    if sprite
        .layers
        .get(usize::from(layer))
        .is_none_or(|layer| layer.group)
    {
        return Err(script_error("createCel requires an image layer").into());
    }
    let slot = sprite
        .frames
        .get_mut(usize::from(frame))
        .ok_or_else(|| script_error("missing frame"))?;
    if slot.cels.contains_key(&layer) {
        return Err(script_error("a cel already exists at this frame").into());
    }
    let fill = if sprite.depth == Depth::Indexed {
        sprite.transparent
    } else {
        0
    };
    let image =
        Image::blank(sprite.width, sprite.height, sprite.depth, fill).map_err(core_error)?;
    slot.cels.insert(layer, Cel::image(image));
    Ok(())
}

fn new_layer(_: &JsValue, _: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let mut state = host(context)?.borrow_mut();
    let sprite = state.sprite.as_mut().ok_or_else(no_sprite)?;
    let layer = u16::try_from(sprite.layers.len()).map_err(|_| script_error("too many layers"))?;
    sprite
        .layers
        .push(Layer::image(format!("Layer {}", usize::from(layer) + 1)));
    state.layer = layer;
    Ok(JsValue::undefined())
}

fn transaction(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let callback = args
        .first()
        .and_then(JsValue::as_callable)
        .ok_or_else(|| script_error("transaction requires a function"))?;
    let before = {
        let state = host(context)?.borrow();
        (state.sprite.clone(), state.layer, state.frame)
    };
    let result = callback
        .call(&JsValue::undefined(), &[], context)
        .and_then(|value| {
            if value.is_promise() {
                Err(script_error("asynchronous transactions require the full script host").into())
            } else {
                Ok(value)
            }
        });
    if result.is_err() {
        let mut state = host(context)?.borrow_mut();
        (state.sprite, state.layer, state.frame) = before;
    }
    result
}

fn pixel_color(context: &mut Context) -> JsObject {
    let mut builder = ObjectInitializer::new(context);
    builder.function(
        NativeFunction::from_fn_ptr(|_, args, context| {
            let channels = [
                number(args, 0, context)? as u8,
                number(args, 1, context)? as u8,
                number(args, 2, context)? as u8,
                number(args, 3, context)? as u8,
            ];
            Ok(u32::from_le_bytes(channels).into())
        }),
        js_string!("rgba"),
        4,
    );
    builder.function(
        NativeFunction::from_fn_ptr(|_, args, context| {
            let channels = [
                number(args, 0, context)? as u8,
                number(args, 1, context)? as u8,
            ];
            Ok(u16::from_le_bytes(channels).into())
        }),
        js_string!("graya"),
        2,
    );
    for (name, index) in [
        ("rgbaR", 0),
        ("rgbaG", 1),
        ("rgbaB", 2),
        ("rgbaA", 3),
        ("grayaV", 0),
        ("grayaA", 1),
    ] {
        builder.function(
            NativeFunction::from_copy_closure(move |_, args, context| {
                Ok(number(args, 0, context)?.to_le_bytes()[index].into())
            }),
            JsString::from(name),
            1,
        );
    }
    builder.build()
}

fn getter(
    context: &Context,
    callback: impl Fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue> + Copy + 'static,
) -> boa_engine::object::builtins::JsFunction {
    FunctionObjectBuilder::new(context.realm(), NativeFunction::from_copy_closure(callback)).build()
}

fn log(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let text = args
        .iter()
        .map(|value| {
            value
                .to_string(context)
                .map(|value| value.to_std_string_escaped())
        })
        .collect::<JsResult<Vec<_>>>()?
        .join(" ");
    println!("{text}");
    Ok(JsValue::undefined())
}

fn as_string(args: &[JsValue], position: usize, context: &mut Context) -> JsResult<String> {
    Ok(args
        .get(position)
        .cloned()
        .unwrap_or_default()
        .to_string(context)?
        .to_std_string_escaped())
}

fn number(args: &[JsValue], position: usize, context: &mut Context) -> JsResult<u32> {
    args.get(position)
        .cloned()
        .unwrap_or_default()
        .to_u32(context)
}

fn index(args: &[JsValue], position: usize, context: &mut Context) -> JsResult<u16> {
    Ok(u16::try_from(number(args, position, context)?).unwrap_or(u16::MAX))
}

fn host(context: &Context) -> JsResult<&RefCell<Host>> {
    context
        .get_data::<RefCell<Host>>()
        .ok_or_else(|| script_error("missing Pixelee Studio host").into())
}

fn mode(depth: Depth) -> u8 {
    match depth {
        Depth::Rgba => 0,
        Depth::Grayscale => 1,
        Depth::Indexed => 2,
    }
}

fn platform() -> &'static str {
    if cfg!(target_arch = "wasm32") {
        "emscripten"
    } else {
        std::env::consts::OS
    }
}

fn no_sprite() -> JsNativeError {
    script_error("no active sprite")
}
fn script_error(message: &str) -> JsNativeError {
    JsNativeError::error().with_message(message.to_owned())
}
fn core_error(error: pixelee_core::Error) -> JsNativeError {
    script_error(&error.to_string())
}
fn js_error(error: boa_engine::JsError) -> Error {
    Error(error.to_string())
}
