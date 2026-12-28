// SPDX-License-Identifier: GPL-2.0-only

use boa_engine::{
    Context, JsObject, JsResult, JsString, JsValue, NativeFunction, js_string,
    object::{
        FunctionObjectBuilder, ObjectInitializer,
        builtins::{JsArray, JsFunction, JsUint8Array},
    },
    property::Attribute,
};
use pixelee_core::smart_object::{NEW_CEL_REFUSED, PIXELS_REFUSED};
use pixelee_core::{
    Cel, Depth, Image, Layer, LayerFlag, LayerId, Mask, PaletteEntry, Rect, Selection, Tag,
    TagDirection,
    convert::{IndexedPalette, to_rgba},
};

type Site = (u16, LayerId);

pub(crate) fn build_app_constructor(context: &mut Context) -> JsResult<JsFunction> {
    let builder = FunctionObjectBuilder::new(
        context.realm(),
        NativeFunction::from_fn_ptr(|_, _, context| Ok(build_app_object(context)?.into())),
    )
    .name(js_string!("App"))
    .constructor(true);
    Ok(builder.build())
}

pub(crate) fn build_app_object(context: &mut Context) -> JsResult<JsObject> {
    let active_sprite = crate::getter(context, |_, _, context| {
        if crate::host(context)?.borrow().sprite.is_none() {
            Ok(JsValue::null())
        } else {
            Ok(sprite_object(context)?.into())
        }
    });
    let active_document = crate::getter(context, |_, _, context| document_object(context));
    let active_layer = crate::getter(context, |_, _, context| {
        let state = crate::host(context)?.borrow();
        let index = state
            .sprite
            .as_ref()
            .and_then(|sprite| {
                sprite
                    .layers()
                    .iter()
                    .position(|layer| Some(layer.id()) == state.layer)
            })
            .unwrap_or(0);
        Ok((index as u32).into())
    });
    let active_frame = crate::getter(context, |_, _, context| {
        Ok(crate::host(context)?.borrow().frame.into())
    });
    let active_image = crate::getter(context, |_, _, context| {
        let site = {
            let state = crate::host(context)?.borrow();
            match (&state.sprite, state.layer) {
                (Some(sprite), Some(layer)) if sprite.image(state.frame, layer).is_some() => {
                    Some((state.frame, layer))
                }
                _ => None,
            }
        };
        match site {
            Some(site) => image_object(context, site),
            None => Ok(JsValue::null()),
        }
    });
    let get_pixel_color = crate::getter(context, |_, _, context| {
        context
            .global_object()
            .get(js_string!("pixelColor"), context)
    });
    let get_command = crate::getter(context, |_, _, context| {
        context.global_object().get(js_string!("command"), context)
    });

    let (version, headless) = {
        let state = crate::host(context)?.borrow();
        (state.version.clone(), state.headless)
    };
    let range = crate::range::build_range_object(context)?;

    Ok(ObjectInitializer::new(context)
        .property(js_string!("isHeadless"), headless, Attribute::READONLY)
        .property(
            js_string!("version"),
            JsString::from(version.as_str()),
            Attribute::READONLY,
        )
        .property(
            js_string!("platform"),
            JsString::from(crate::platform()),
            Attribute::READONLY,
        )
        .accessor(
            js_string!("activeSprite"),
            Some(active_sprite),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("activeDocument"),
            Some(active_document),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("pixelColor"),
            Some(get_pixel_color),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("command"),
            Some(get_command),
            None,
            Attribute::READONLY,
        )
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
        .property(js_string!("range"), range, Attribute::READONLY)
        .function(
            NativeFunction::from_fn_ptr(crate::transaction),
            js_string!("transaction"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(crate::critical),
            js_string!("critical"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(crate::steps::begin_step),
            js_string!("beginStep"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, _, _| Ok(JsValue::undefined())),
            js_string!("redraw"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, _, _| Ok(JsValue::null())),
            js_string!("open"),
            1,
        )
        .build())
}

pub(crate) fn build_document_constructor(context: &mut Context) -> JsResult<JsFunction> {
    non_constructible(context, "Document")
}

pub(crate) fn build_sprite_constructor(context: &mut Context) -> JsResult<JsFunction> {
    let builder = FunctionObjectBuilder::new(
        context.realm(),
        NativeFunction::from_fn_ptr(|_, _, context| Ok(sprite_object(context)?.into())),
    )
    .name(js_string!("Sprite"))
    .constructor(true);
    Ok(builder.build())
}

pub(crate) fn build_layer_constructor(context: &mut Context) -> JsResult<JsFunction> {
    non_constructible(context, "Layer")
}

pub(crate) fn build_cel_constructor(context: &mut Context) -> JsResult<JsFunction> {
    non_constructible(context, "Cel")
}

pub(crate) fn build_frame_constructor(context: &mut Context) -> JsResult<JsFunction> {
    non_constructible(context, "Frame")
}

pub(crate) fn build_image_constructor(context: &mut Context) -> JsResult<JsFunction> {
    non_constructible(context, "Image")
}

pub(crate) fn build_palette_constructor(context: &mut Context) -> JsResult<JsFunction> {
    non_constructible(context, "Palette")
}

pub(crate) fn build_pixel_color_constructor(context: &mut Context) -> JsResult<JsFunction> {
    let builder = FunctionObjectBuilder::new(
        context.realm(),
        NativeFunction::from_fn_ptr(|_, _, context| Ok(pixel_color_object(context).into())),
    )
    .name(js_string!("PixelColor"))
    .constructor(true);
    Ok(builder.build())
}

pub(crate) fn build_selection_constructor(context: &mut Context) -> JsResult<JsFunction> {
    let builder = FunctionObjectBuilder::new(
        context.realm(),
        NativeFunction::from_fn_ptr(|_, _, context| Ok(selection_object(context).into())),
    )
    .name(js_string!("Selection"))
    .constructor(true);
    Ok(builder.build())
}

fn non_constructible(context: &mut Context, name: &'static str) -> JsResult<JsFunction> {
    let builder = FunctionObjectBuilder::new(
        context.realm(),
        NativeFunction::from_copy_closure(move |_, _, _| {
            Err(crate::script_error(&format!("{name} cannot be constructed directly")).into())
        }),
    )
    .name(JsString::from(name))
    .constructor(true);
    Ok(builder.build())
}

fn document_object(context: &mut Context) -> JsResult<JsValue> {
    if crate::host(context)?.borrow().sprite.is_none() {
        return Ok(JsValue::null());
    }
    let get_sprite = crate::getter(context, |_, _, context| Ok(sprite_object(context)?.into()));
    Ok(ObjectInitializer::new(context)
        .accessor(
            js_string!("sprite"),
            Some(get_sprite),
            None,
            Attribute::READONLY,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, _, context| {
                let mut state = crate::host(context)?.borrow_mut();
                state.sprite = None;
                state.layer = None;
                state.frame = 0;
                Ok(true.into())
            }),
            js_string!("close"),
            0,
        )
        .build()
        .into())
}

pub(crate) fn sprite_object(context: &mut Context) -> JsResult<JsObject> {
    let get_width = crate::getter(context, |_, _, context| {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        Ok(sprite.width.into())
    });
    let set_width = crate::setter(context, |_, args, context| {
        let width = positive_u16(args, 0, context, "width")?;
        let mut state = crate::host(context)?.borrow_mut();
        let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
        let height = sprite.height;
        sprite
            .crop(Rect {
                x: 0,
                y: 0,
                w: width,
                h: height,
            })
            .map_err(crate::core_error)?;
        Ok(JsValue::undefined())
    });
    let get_height = crate::getter(context, |_, _, context| {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        Ok(sprite.height.into())
    });
    let set_height = crate::setter(context, |_, args, context| {
        let height = positive_u16(args, 0, context, "height")?;
        let mut state = crate::host(context)?.borrow_mut();
        let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
        let width = sprite.width;
        sprite
            .crop(Rect {
                x: 0,
                y: 0,
                w: width,
                h: height,
            })
            .map_err(crate::core_error)?;
        Ok(JsValue::undefined())
    });
    let get_mode = crate::getter(context, |_, _, context| {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        Ok(crate::mode(sprite.depth).into())
    });
    let get_frames = crate::getter(context, |_, _, context| {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        Ok((sprite.frames().len() as u32).into())
    });
    let get_layers = crate::getter(context, |_, _, context| {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        Ok((sprite.layers().len() as u32).into())
    });
    let get_filename = crate::getter(context, |_, _, context| {
        let state = crate::host(context)?.borrow();
        let _ = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        Ok(JsString::from(state.filename.as_str()).into())
    });
    let get_palette = crate::getter(context, |_, _, context| {
        let state = crate::host(context)?.borrow();
        let _ = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        drop(state);
        Ok(palette_object(context).into())
    });
    let get_selection = crate::getter(context, |_, _, context| {
        let state = crate::host(context)?.borrow();
        let _ = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        drop(state);
        Ok(selection_object(context).into())
    });
    let get_tag_count = crate::getter(context, |_, _, context| {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        Ok((sprite.tags().len() as u32).into())
    });
    let get_slice_count = crate::slice::count_getter(context);

    let mut builder = ObjectInitializer::new(context);
    builder
        .accessor(
            js_string!("width"),
            Some(get_width),
            Some(set_width),
            Attribute::default(),
        )
        .accessor(
            js_string!("height"),
            Some(get_height),
            Some(set_height),
            Attribute::default(),
        )
        .accessor(
            js_string!("colorMode"),
            Some(get_mode),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("totalFrames"),
            Some(get_frames),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("layerCount"),
            Some(get_layers),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("filename"),
            Some(get_filename),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("palette"),
            Some(get_palette),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("selection"),
            Some(get_selection),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("tagCount"),
            Some(get_tag_count),
            None,
            Attribute::READONLY,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let raw = crate::i32_arg(args, 0, context)?;
                let Ok(idx) = usize::try_from(raw) else {
                    return Ok(JsValue::null());
                };
                layer_object(context, idx)
            }),
            js_string!("layer"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let raw = crate::i32_arg(args, 0, context)?;
                let Ok(idx) = u16::try_from(raw) else {
                    return Ok(JsValue::null());
                };
                frame_object(context, idx)
            }),
            js_string!("frame"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let duration = match args.first() {
                    Some(v) if !v.is_undefined() => {
                        let raw = v.to_i32(context)?;
                        u16::try_from(raw).ok().filter(|&d| d > 0).ok_or_else(|| {
                            crate::script_error("frame duration must be 1..=65535")
                        })?
                    }
                    _ => 100,
                };
                let frame_idx = {
                    let mut state = crate::host(context)?.borrow_mut();
                    let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
                    sprite.append_frame(duration).map_err(crate::core_error)?
                };
                frame_object(context, frame_idx)
            }),
            js_string!("addFrame"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let raw = crate::i32_arg(args, 0, context)?;
                let idx = u16::try_from(raw)
                    .map_err(|_| crate::script_error("frame index out of range"))?;
                let mut state = crate::host(context)?.borrow_mut();
                let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
                sprite
                    .delete_frame_range(idx..=idx)
                    .map_err(crate::core_error)?;
                let max_frame = sprite.frames().len().saturating_sub(1) as u16;
                state.frame = state.frame.min(max_frame);
                Ok(JsValue::undefined())
            }),
            js_string!("removeFrame"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let raw = crate::i32_arg(args, 0, context)?;
                let Ok(idx) = usize::try_from(raw) else {
                    return Ok(JsValue::null());
                };
                tag_object(context, idx)
            }),
            js_string!("tag"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let name = crate::as_string(args, 0, context)?;
                let from = u16::try_from(crate::i32_arg(args, 1, context)?)
                    .map_err(|_| crate::script_error("invalid tag start frame"))?;
                let to = u16::try_from(crate::i32_arg(args, 2, context)?)
                    .map_err(|_| crate::script_error("invalid tag end frame"))?;
                let direction = match args.get(3) {
                    Some(val) if !val.is_undefined() => {
                        parse_tag_direction(&val.to_string(context)?.to_std_string_escaped())?
                    }
                    _ => TagDirection::Forward,
                };
                let repeat = match args.get(4) {
                    Some(val) if !val.is_undefined() => u16::try_from(val.to_i32(context)?)
                        .map_err(|_| crate::script_error("invalid tag repeat"))?,
                    _ => 0,
                };
                let color = match args.get(5) {
                    Some(val) if !val.is_undefined() => {
                        let c = val.to_u32(context)?.to_le_bytes();
                        [c[0], c[1], c[2]]
                    }
                    _ => [0, 0, 0],
                };
                let tag = Tag::new(name, from, to, direction, repeat, color)
                    .map_err(crate::core_error)?;
                let idx = {
                    let mut state = crate::host(context)?.borrow_mut();
                    let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
                    sprite.add_tag(tag).map_err(crate::core_error)?;
                    sprite.tags().len() - 1
                };
                tag_object(context, idx)
            }),
            js_string!("addTag"),
            6,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let idx = usize::try_from(crate::i32_arg(args, 0, context)?)
                    .map_err(|_| crate::script_error("invalid tag index"))?;
                let mut state = crate::host(context)?.borrow_mut();
                let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
                sprite.remove_tag(idx).map_err(crate::core_error)?;
                Ok(JsValue::undefined())
            }),
            js_string!("removeTag"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let width = positive_u16(args, 0, context, "resize width")?;
                let height = positive_u16(args, 1, context, "resize height")?;
                let mut state = crate::host(context)?.borrow_mut();
                let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
                sprite
                    .crop(Rect {
                        x: 0,
                        y: 0,
                        w: width,
                        h: height,
                    })
                    .map_err(crate::core_error)?;
                Ok(JsValue::undefined())
            }),
            js_string!("resize"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let x = crate::i32_arg(args, 0, context)?;
                let y = crate::i32_arg(args, 1, context)?;
                let w = positive_u16(args, 2, context, "crop width")?;
                let h = positive_u16(args, 3, context, "crop height")?;
                crate::host(context)?
                    .borrow_mut()
                    .sprite
                    .as_mut()
                    .ok_or_else(crate::no_sprite)?
                    .crop(Rect { x, y, w, h })
                    .map_err(crate::core_error)?;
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
        .function(
            NativeFunction::from_fn_ptr(|_, _, _| {
                Err(crate::script_error("sprite.save requires a file host").into())
            }),
            js_string!("save"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, _, _| {
                Err(crate::script_error("sprite.saveAs requires a file host").into())
            }),
            js_string!("saveAs"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, _, _| {
                Err(crate::script_error("sprite.loadPalette requires a file host").into())
            }),
            js_string!("loadPalette"),
            1,
        );
    crate::slice::install(&mut builder, get_slice_count);
    Ok(builder.build())
}

fn layer_object(context: &mut Context, position: usize) -> JsResult<JsValue> {
    let layer_id = {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        let Some(layer) = sprite.layers().get(position) else {
            return Ok(JsValue::null());
        };
        layer.id()
    };

    let get_flags = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let layer = resolve_layer(&state, layer_id)?;
        Ok(layer.flags().bits().into())
    });
    let get_is_image = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let layer = resolve_layer(&state, layer_id)?;
        Ok((!layer.is_group()).into())
    });
    let get_is_background = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let layer = resolve_layer(&state, layer_id)?;
        Ok(layer.background().into())
    });
    let get_is_transparent = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let layer = resolve_layer(&state, layer_id)?;
        Ok((!layer.background()).into())
    });
    let get_is_visible = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let layer = resolve_layer(&state, layer_id)?;
        Ok(layer.visible().into())
    });
    let set_is_visible = crate::setter(context, move |_, args, context| {
        let visible = args.first().is_some_and(JsValue::to_boolean);
        let mut state = crate::host(context)?.borrow_mut();
        let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
        sprite
            .set_layer_visible(layer_id, visible)
            .map_err(crate::core_error)?;
        Ok(JsValue::undefined())
    });
    let get_is_editable = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let layer = resolve_layer(&state, layer_id)?;
        Ok(layer.editable().into())
    });
    let set_is_editable = crate::setter(context, move |_, args, context| {
        let editable = args.first().is_some_and(JsValue::to_boolean);
        let mut state = crate::host(context)?.borrow_mut();
        let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
        sprite
            .edit_layer(layer_id, |layer| {
                layer.set_flag(LayerFlag::Editable, editable)
            })
            .map_err(crate::core_error)?;
        Ok(JsValue::undefined())
    });
    let get_is_movable = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let layer = resolve_layer(&state, layer_id)?;
        let movable = !layer.flags().contains(LayerFlag::LockMovement) && !layer.background();
        Ok(movable.into())
    });
    let get_is_continuous = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let layer = resolve_layer(&state, layer_id)?;
        Ok(layer.flags().contains(LayerFlag::PreferLinkedCels).into())
    });
    let get_opacity = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let layer = resolve_layer(&state, layer_id)?;
        Ok(layer.opacity().into())
    });
    let set_opacity = crate::setter(context, move |_, args, context| {
        let opacity = crate::i32_arg(args, 0, context)?.clamp(0, 255) as u8;
        let mut state = crate::host(context)?.borrow_mut();
        let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
        sprite
            .edit_layer(layer_id, |layer| layer.set_opacity(opacity))
            .map_err(crate::core_error)?;
        Ok(JsValue::undefined())
    });
    let get_blend = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let layer = resolve_layer(&state, layer_id)?;
        Ok(JsString::from(layer.blend().name()).into())
    });
    let get_name = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let layer = resolve_layer(&state, layer_id)?;
        Ok(JsString::from(layer.name()).into())
    });
    let set_name = crate::setter(context, move |_, args, context| {
        let name = crate::as_string(args, 0, context)?;
        let mut state = crate::host(context)?.borrow_mut();
        state
            .sprite
            .as_mut()
            .ok_or_else(crate::no_sprite)?
            .edit_layer(layer_id, |layer| layer.set_name(name))
            .map_err(crate::core_error)?;
        Ok(JsValue::undefined())
    });
    let get_cel_count = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        let layer = resolve_layer(&state, layer_id)?;
        let count = if layer.is_group() {
            0
        } else {
            sprite
                .frames()
                .iter()
                .filter(|frame| frame.cel(layer_id).is_some())
                .count() as u32
        };
        Ok(count.into())
    });

    let smart = crate::smart::parts(context, layer_id);
    let mut builder = ObjectInitializer::new(context);
    builder
        .accessor(
            js_string!("flags"),
            Some(get_flags),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("isImage"),
            Some(get_is_image),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("isBackground"),
            Some(get_is_background),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("isTransparent"),
            Some(get_is_transparent),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("isVisible"),
            Some(get_is_visible),
            Some(set_is_visible),
            Attribute::default(),
        )
        .accessor(
            js_string!("isEditable"),
            Some(get_is_editable),
            Some(set_is_editable),
            Attribute::default(),
        )
        .accessor(
            js_string!("isMovable"),
            Some(get_is_movable),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("isContinuous"),
            Some(get_is_continuous),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("opacity"),
            Some(get_opacity),
            Some(set_opacity),
            Attribute::default(),
        )
        .accessor(
            js_string!("blendMode"),
            Some(get_blend),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("celCount"),
            Some(get_cel_count),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("name"),
            Some(get_name),
            Some(set_name),
            Attribute::default(),
        )
        .function(
            NativeFunction::from_copy_closure(move |_, args, context| {
                let raw = crate::i32_arg(args, 0, context)?;
                let Ok(frame) = u16::try_from(raw) else {
                    return Ok(JsValue::null());
                };
                cel_object(context, (frame, layer_id))
            }),
            js_string!("cel"),
            1,
        )
        .function(
            NativeFunction::from_copy_closure(move |_, args, context| {
                let raw = crate::i32_arg(args, 0, context)?;
                let frame = u16::try_from(raw)
                    .map_err(|_| crate::script_error("createCel: frame out of range"))?;
                create_cel(context, (frame, layer_id))?;
                cel_object(context, (frame, layer_id))
            }),
            js_string!("createCel"),
            1,
        );
    crate::smart::extend(&mut builder, smart);
    Ok(builder.build().into())
}

fn cel_object(context: &mut Context, site: Site) -> JsResult<JsValue> {
    let (frame, layer) = site;
    {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        if sprite.cel(frame, layer).is_none() {
            return Ok(JsValue::null());
        }
    }
    let get_x = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let cel = resolve_cel(&state, site)?;
        Ok(cel.x.into())
    });
    let set_x = crate::setter(context, move |_, args, context| {
        let x = to_i16(crate::i32_arg(args, 0, context)?, "cel.x")?;
        edit_cel(context, site, |cel| cel.x = x)?;
        Ok(JsValue::undefined())
    });
    let get_y = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let cel = resolve_cel(&state, site)?;
        Ok(cel.y.into())
    });
    let set_y = crate::setter(context, move |_, args, context| {
        let y = to_i16(crate::i32_arg(args, 0, context)?, "cel.y")?;
        edit_cel(context, site, |cel| cel.y = y)?;
        Ok(JsValue::undefined())
    });
    let get_z = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let cel = resolve_cel(&state, site)?;
        Ok(cel.z.into())
    });
    let set_z = crate::setter(context, move |_, args, context| {
        let z = to_i16(crate::i32_arg(args, 0, context)?, "cel.zIndex")?;
        edit_cel(context, site, |cel| cel.z = z)?;
        Ok(JsValue::undefined())
    });
    let get_opacity = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let cel = resolve_cel(&state, site)?;
        Ok(cel.opacity.into())
    });
    let set_opacity = crate::setter(context, move |_, args, context| {
        let opacity = crate::i32_arg(args, 0, context)?.clamp(0, 255) as u8;
        edit_cel(context, site, |cel| cel.opacity = opacity)?;
        Ok(JsValue::undefined())
    });
    let get_image = crate::getter(context, move |_, _, context| {
        let has_image = {
            let state = crate::host(context)?.borrow();
            state
                .sprite
                .as_ref()
                .and_then(|s| s.image(site.0, site.1))
                .is_some()
        };
        if has_image {
            image_object(context, site)
        } else {
            Ok(JsValue::null())
        }
    });

    Ok(ObjectInitializer::new(context)
        .accessor(
            js_string!("x"),
            Some(get_x),
            Some(set_x),
            Attribute::default(),
        )
        .accessor(
            js_string!("y"),
            Some(get_y),
            Some(set_y),
            Attribute::default(),
        )
        .accessor(
            js_string!("zIndex"),
            Some(get_z),
            Some(set_z),
            Attribute::default(),
        )
        .accessor(
            js_string!("opacity"),
            Some(get_opacity),
            Some(set_opacity),
            Attribute::default(),
        )
        .property(js_string!("frame"), frame, Attribute::READONLY)
        .accessor(
            js_string!("image"),
            Some(get_image),
            None,
            Attribute::READONLY,
        )
        .function(
            NativeFunction::from_copy_closure(move |_, args, context| {
                let x = to_i16(crate::i32_arg(args, 0, context)?, "cel.setPosition x")?;
                let y = to_i16(crate::i32_arg(args, 1, context)?, "cel.setPosition y")?;
                edit_cel(context, site, |cel| {
                    cel.x = x;
                    cel.y = y;
                })?;
                Ok(JsValue::undefined())
            }),
            js_string!("setPosition"),
            2,
        )
        .build()
        .into())
}

fn frame_object(context: &mut Context, frame: u16) -> JsResult<JsValue> {
    {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        if sprite.frame(frame).is_none() {
            return Ok(JsValue::null());
        }
    }
    let get_duration = crate::getter(context, move |_, _, context| {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        let slot = sprite
            .frame(frame)
            .ok_or_else(|| crate::script_error("frame was removed"))?;
        Ok(slot.duration().into())
    });
    let set_duration = crate::setter(context, move |_, args, context| {
        let duration = positive_u16(args, 0, context, "frame duration")?;
        let mut state = crate::host(context)?.borrow_mut();
        let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
        sprite
            .set_frame_duration(frame, duration)
            .map_err(crate::core_error)?;
        Ok(JsValue::undefined())
    });
    Ok(ObjectInitializer::new(context)
        .property(js_string!("frameNumber"), frame, Attribute::READONLY)
        .accessor(
            js_string!("duration"),
            Some(get_duration),
            Some(set_duration),
            Attribute::default(),
        )
        .build()
        .into())
}

fn tag_object(context: &mut Context, index: usize) -> JsResult<JsValue> {
    let details = {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        let Some(tag) = sprite.tags().get(index) else {
            return Ok(JsValue::null());
        };
        let c = tag.color();
        (
            tag.name().to_owned(),
            tag.from(),
            tag.to(),
            tag.direction().name().to_owned(),
            tag.repeat(),
            u32::from_le_bytes([c[0], c[1], c[2], 255]),
        )
    };
    Ok(ObjectInitializer::new(context)
        .property(
            js_string!("name"),
            JsString::from(details.0.as_str()),
            Attribute::READONLY,
        )
        .property(js_string!("fromFrame"), details.1, Attribute::READONLY)
        .property(js_string!("toFrame"), details.2, Attribute::READONLY)
        .property(
            js_string!("aniDir"),
            JsString::from(details.3.as_str()),
            Attribute::READONLY,
        )
        .property(js_string!("repeat"), details.4, Attribute::READONLY)
        .property(js_string!("color"), details.5, Attribute::READONLY)
        .build()
        .into())
}

/// The hidden property of an Image object that names its frame and layer
/// position, so `tools` can take it as a brush image.
const IMAGE_CEL: &str = "__pixeleeImage";

/// The pixels of an Image object, or `None` for another object.
pub(crate) fn image_of(object: &JsObject, context: &mut Context) -> JsResult<Option<Image>> {
    let cel = object.get(js_string!(IMAGE_CEL), context)?;
    let Some(cel) = cel.as_object().filter(|cel| cel.is_array()) else {
        return Ok(None);
    };
    let frame = cel.get(0, context)?.as_number();
    let position = cel.get(1, context)?.as_number();
    let (Some(frame), Some(position)) = (frame, position) else {
        return Ok(None);
    };
    let state = crate::host(context)?.borrow();
    Ok(state.sprite.as_ref().and_then(|sprite| {
        let layer = sprite.layers().get(position as usize)?;
        sprite.image(frame as u16, layer.id()).cloned()
    }))
}

fn image_object(context: &mut Context, site: Site) -> JsResult<JsValue> {
    let position = {
        let state = crate::host(context)?.borrow();
        let Some(sprite) = state
            .sprite
            .as_ref()
            .filter(|sprite| sprite.image(site.0, site.1).is_some())
        else {
            return Ok(JsValue::null());
        };
        sprite
            .layers()
            .iter()
            .position(|layer| layer.id() == site.1)
            .unwrap_or_default()
    };
    let cel = JsArray::from_iter(
        [JsValue::from(site.0), JsValue::from(position as u32)],
        context,
    );
    let get_width = crate::getter(context, move |_, _, context| {
        Ok(image_at(context, site)?.width().into())
    });
    let get_height = crate::getter(context, move |_, _, context| {
        Ok(image_at(context, site)?.height().into())
    });
    let get_stride = crate::getter(context, move |_, _, context| {
        let img = image_at(context, site)?;
        Ok((u32::from(img.width()) * img.depth().channels() as u32).into())
    });
    let get_format = crate::getter(context, move |_, _, context| {
        let img = image_at(context, site)?;
        Ok(crate::mode(img.depth()).into())
    });

    Ok(ObjectInitializer::new(context)
        .property(js_string!(IMAGE_CEL), cel, Attribute::empty())
        .accessor(
            js_string!("width"),
            Some(get_width),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("height"),
            Some(get_height),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("stride"),
            Some(get_stride),
            None,
            Attribute::READONLY,
        )
        .accessor(
            js_string!("format"),
            Some(get_format),
            None,
            Attribute::READONLY,
        )
        .function(
            NativeFunction::from_copy_closure(move |_, args, context| {
                let raw_x = crate::i32_arg(args, 0, context)?;
                let raw_y = crate::i32_arg(args, 1, context)?;
                let (Ok(x), Ok(y)) = (u16::try_from(raw_x), u16::try_from(raw_y)) else {
                    return Ok(0.into());
                };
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
                let raw_x = crate::i32_arg(args, 0, context)?;
                let raw_y = crate::i32_arg(args, 1, context)?;
                let color = crate::u32_arg(args, 2, context)?.to_le_bytes();
                let (Ok(x), Ok(y)) = (u16::try_from(raw_x), u16::try_from(raw_y)) else {
                    return Ok(JsValue::undefined());
                };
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
                Ok(JsUint8Array::from_iter(image.to_bytes(), context)?.into())
            }),
            js_string!("getImageData"),
            0,
        )
        .function(
            NativeFunction::from_copy_closure(move |_, args, context| {
                let object = args
                    .first()
                    .and_then(JsValue::as_object)
                    .ok_or_else(|| crate::script_error("expected Uint8Array"))?;
                let data = JsUint8Array::from_object(object)?.to_vec(context)?;
                edit_image(context, site, |image| {
                    image
                        .replace_bytes(&data)
                        .map_err(|_| crate::script_error("incorrect image data length").into())
                })?;
                Ok(JsValue::undefined())
            }),
            js_string!("putImageData"),
            1,
        )
        .function(
            NativeFunction::from_copy_closure(move |_, args, context| {
                let color = crate::u32_arg(args, 0, context)?.to_le_bytes();
                edit_image(context, site, |image| {
                    let channels = image.depth().channels();
                    image.fill_pixel(&color[..channels]);
                    Ok(())
                })?;
                Ok(JsValue::undefined())
            }),
            js_string!("clear"),
            1,
        )
        .function(
            NativeFunction::from_copy_closure(move |_, _, context| {
                let rgba = {
                    let state = crate::host(context)?.borrow();
                    let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
                    let image = sprite
                        .image(site.0, site.1)
                        .ok_or_else(|| crate::script_error("cel has no image"))?;
                    let background = sprite.layer(site.1).is_some_and(Layer::background);
                    to_rgba(
                        image,
                        IndexedPalette {
                            palette: sprite.palette(site.0),
                            transparent: sprite.transparent,
                            background,
                        },
                    )
                    .map_err(crate::core_error)?
                };
                let png =
                    encode_uncompressed_rgba_png(rgba.width(), rgba.height(), &rgba.to_bytes());
                let encoded = crate::storage::encode_base64_bytes(&png);
                Ok(JsString::from(format!("data:image/png;base64,{encoded}").as_str()).into())
            }),
            js_string!("getPNGData"),
            0,
        )
        .build()
        .into())
}

fn palette_object(context: &mut Context) -> JsObject {
    let get_length = crate::getter(context, |_, _, context| {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        Ok((sprite.palette(state.frame).len() as u32).into())
    });
    let set_length = crate::setter(context, |_, args, context| {
        let raw = crate::i32_arg(args, 0, context)?;
        if raw < 0 {
            return Err(crate::script_error("palette length cannot be negative").into());
        }
        let target = raw as usize;
        let mut state = crate::host(context)?.borrow_mut();
        let frame = state.frame;
        let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
        let mut entries = sprite.palette(frame).to_vec();
        entries.resize(
            target,
            PaletteEntry {
                color: [0, 0, 0, 255],
                name: None,
            },
        );
        sprite.set_palette(frame, entries);
        Ok(JsValue::undefined())
    });

    ObjectInitializer::new(context)
        .accessor(
            js_string!("length"),
            Some(get_length),
            Some(set_length),
            Attribute::default(),
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let raw = crate::i32_arg(args, 0, context)?;
                let index = usize::try_from(raw)
                    .map_err(|_| crate::script_error("palette index is out of range"))?;
                let state = crate::host(context)?.borrow();
                let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
                let color = sprite
                    .palette(state.frame)
                    .get(index)
                    .map(|entry| entry.color)
                    .ok_or_else(|| crate::script_error("palette index is out of range"))?;
                Ok(u32::from_le_bytes(color).into())
            }),
            js_string!("get"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let raw = crate::i32_arg(args, 0, context)?;
                let Ok(index) = usize::try_from(raw) else {
                    return Ok(JsValue::undefined());
                };
                let b_undef = args.get(2).is_none_or(JsValue::is_undefined);
                let d_undef = args.get(4).is_none_or(JsValue::is_undefined);
                let color = if b_undef {
                    crate::u32_arg(args, 1, context)?.to_le_bytes()
                } else {
                    let r = crate::i32_arg(args, 1, context)? as u8;
                    let g = crate::i32_arg(args, 2, context)? as u8;
                    let b = crate::i32_arg(args, 3, context)? as u8;
                    let a = if d_undef {
                        0xFF
                    } else {
                        crate::i32_arg(args, 4, context)? as u8
                    };
                    [r, g, b, a]
                };
                let mut state = crate::host(context)?.borrow_mut();
                let frame = state.frame;
                let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
                let mut entries = sprite.palette(frame).to_vec();
                if index < entries.len() {
                    entries[index].color = color;
                    sprite.set_palette(frame, entries);
                }
                Ok(JsValue::undefined())
            }),
            js_string!("set"),
            5,
        )
        .build()
}

fn selection_object(context: &mut Context) -> JsObject {
    let get_bounds = crate::getter(context, |_, _, context| {
        let rect = {
            let state = crate::host(context)?.borrow();
            let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
            sprite.selection().active().and_then(Mask::bounds)
        };
        let Some(rect) = rect else {
            return Ok(JsValue::null());
        };
        Ok(ObjectInitializer::new(context)
            .property(js_string!("x"), rect.x, Attribute::all())
            .property(js_string!("y"), rect.y, Attribute::all())
            .property(js_string!("width"), rect.w, Attribute::all())
            .property(js_string!("height"), rect.h, Attribute::all())
            .build()
            .into())
    });

    ObjectInitializer::new(context)
        .accessor(
            js_string!("bounds"),
            Some(get_bounds),
            None,
            Attribute::READONLY,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let x = crate::i32_arg(args, 0, context)?;
                let y = crate::i32_arg(args, 1, context)?;
                let w = crate::i32_arg(args, 2, context)?;
                let h = crate::i32_arg(args, 3, context)?;
                let mut state = crate::host(context)?.borrow_mut();
                let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
                let selection = if w > 0 && h > 0 {
                    let w = u16::try_from(w).unwrap_or(u16::MAX);
                    let h = u16::try_from(h).unwrap_or(u16::MAX);
                    Selection {
                        mask: Mask::from_rect(Rect { x, y, w, h }),
                        visible: true,
                    }
                } else {
                    Selection::default()
                };
                sprite.set_selection(selection);
                Ok(JsValue::undefined())
            }),
            js_string!("select"),
            4,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, _, context| {
                let mut state = crate::host(context)?.borrow_mut();
                let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
                sprite.set_selection(Selection {
                    mask: Mask::from_rect(Rect {
                        x: 0,
                        y: 0,
                        w: sprite.width,
                        h: sprite.height,
                    }),
                    visible: true,
                });
                Ok(JsValue::undefined())
            }),
            js_string!("selectAll"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, _, context| {
                let mut state = crate::host(context)?.borrow_mut();
                let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
                let mut selection = sprite.selection().clone();
                selection.visible = false;
                sprite.set_selection(selection);
                Ok(JsValue::undefined())
            }),
            js_string!("deselect"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, _, context| {
                let mut state = crate::host(context)?.borrow_mut();
                let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
                let mut selection = sprite.selection().clone();
                selection.visible = !selection.mask.is_empty();
                sprite.set_selection(selection);
                Ok(JsValue::undefined())
            }),
            js_string!("reselect"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, _, context| {
                let mut state = crate::host(context)?.borrow_mut();
                let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
                let bounds = Rect {
                    x: 0,
                    y: 0,
                    w: sprite.width,
                    h: sprite.height,
                };
                let active = sprite.selection().active().cloned().unwrap_or_default();
                let inverted = active.invert(bounds);
                let visible = !inverted.is_empty();
                sprite.set_selection(Selection {
                    mask: inverted,
                    visible,
                });
                Ok(JsValue::undefined())
            }),
            js_string!("invert"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let x = crate::i32_arg(args, 0, context)?;
                let y = crate::i32_arg(args, 1, context)?;
                let state = crate::host(context)?.borrow();
                let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
                let hit = sprite
                    .selection()
                    .active()
                    .is_some_and(|mask| mask.contains(x, y));
                Ok(hit.into())
            }),
            js_string!("contains"),
            2,
        )
        .build()
}

pub(crate) fn pixel_color_object(context: &mut Context) -> JsObject {
    let mut builder = ObjectInitializer::new(context);
    builder.function(
        NativeFunction::from_fn_ptr(|_, args, context| {
            let alpha = match args.get(3) {
                Some(val) if !val.is_undefined() => val.to_i32(context)? as u8,
                _ => 0xFF,
            };
            let channels = [
                crate::i32_arg(args, 0, context)? as u8,
                crate::i32_arg(args, 1, context)? as u8,
                crate::i32_arg(args, 2, context)? as u8,
                alpha,
            ];
            Ok(u32::from_le_bytes(channels).into())
        }),
        js_string!("rgba"),
        4,
    );
    builder.function(
        NativeFunction::from_fn_ptr(|_, args, context| {
            let alpha = match args.get(1) {
                Some(val) if !val.is_undefined() => val.to_i32(context)? as u8,
                _ => 0xFF,
            };
            let channels = [crate::i32_arg(args, 0, context)? as u8, alpha];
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
                Ok(crate::u32_arg(args, 0, context)?.to_le_bytes()[index].into())
            }),
            JsString::from(name),
            1,
        );
    }
    builder.build()
}

fn resolve_layer(state: &crate::Host, id: LayerId) -> JsResult<&Layer> {
    state
        .sprite
        .as_ref()
        .ok_or_else(crate::no_sprite)?
        .layer(id)
        .ok_or_else(|| crate::script_error("layer was removed").into())
}

fn resolve_cel(state: &crate::Host, (frame, layer): Site) -> JsResult<&Cel> {
    state
        .sprite
        .as_ref()
        .ok_or_else(crate::no_sprite)?
        .cel(frame, layer)
        .ok_or_else(|| crate::script_error("cel was removed").into())
}

fn edit_cel(context: &Context, (frame, layer): Site, edit: impl FnOnce(&mut Cel)) -> JsResult<()> {
    let mut state = crate::host(context)?.borrow_mut();
    let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
    let mut cel = sprite
        .cel(frame, layer)
        .cloned()
        .ok_or_else(|| crate::script_error("cel was removed"))?;
    edit(&mut cel);
    sprite
        .set_cel(frame, layer, cel)
        .map_err(crate::core_error)?;
    Ok(())
}

fn edit_image(
    context: &Context,
    (frame, layer): Site,
    edit: impl FnOnce(&mut Image) -> JsResult<()>,
) -> JsResult<()> {
    let mut state = crate::host(context)?.borrow_mut();
    let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
    if sprite.layer(layer).is_some_and(Layer::is_smart_object) {
        return Err(crate::script_error(PIXELS_REFUSED).into());
    }
    if !sprite.edit_image(frame, layer, edit)? {
        return Err(crate::script_error("cel has no editable image").into());
    }
    Ok(())
}

fn image_at(context: &Context, (frame, layer): Site) -> JsResult<Image> {
    crate::host(context)?
        .borrow()
        .sprite
        .as_ref()
        .and_then(|sprite| sprite.image(frame, layer))
        .cloned()
        .ok_or_else(|| crate::script_error("cel has no image").into())
}

fn create_cel(context: &Context, (frame, layer): Site) -> JsResult<()> {
    let mut state = crate::host(context)?.borrow_mut();
    let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
    if sprite.layer(layer).is_none_or(Layer::is_group) {
        return Err(crate::script_error("createCel requires an image layer").into());
    }
    if sprite.layer(layer).is_some_and(Layer::is_smart_object) {
        return Err(crate::script_error(NEW_CEL_REFUSED).into());
    }
    let slot = sprite
        .frame(frame)
        .ok_or_else(|| crate::script_error("missing frame"))?;
    if slot.cel(layer).is_some() {
        return Err(crate::script_error("a cel already exists at this frame").into());
    }
    let fill = if sprite.depth == Depth::Indexed {
        sprite.transparent
    } else {
        0
    };
    let image =
        Image::blank(sprite.width, sprite.height, sprite.depth, fill).map_err(crate::core_error)?;
    sprite
        .set_cel(frame, layer, Cel::image(image))
        .map_err(crate::core_error)?;
    Ok(())
}

fn positive_u16(args: &[JsValue], pos: usize, context: &mut Context, label: &str) -> JsResult<u16> {
    let val = crate::i32_arg(args, pos, context)?;
    u16::try_from(val)
        .ok()
        .filter(|&n| n > 0)
        .ok_or_else(|| crate::script_error(&format!("{label} must be 1..=65535")).into())
}

fn to_i16(value: i32, label: &str) -> JsResult<i16> {
    i16::try_from(value)
        .map_err(|_| crate::script_error(&format!("{label} is out of i16 range")).into())
}

fn parse_tag_direction(name: &str) -> JsResult<TagDirection> {
    match name {
        "forward" => Ok(TagDirection::Forward),
        "reverse" => Ok(TagDirection::Reverse),
        "pingpong" => Ok(TagDirection::PingPong),
        "pingpong_reverse" => Ok(TagDirection::PingPongReverse),
        _ => Err(crate::script_error(&format!("unknown tag direction: {name}")).into()),
    }
}

fn encode_uncompressed_rgba_png(width: u16, height: u16, rgba: &[u8]) -> Vec<u8> {
    let row_bytes = usize::from(width) * 4 + 1;
    let raw_len = row_bytes * usize::from(height);
    let mut raw = Vec::with_capacity(raw_len);
    for row in rgba.chunks_exact(usize::from(width) * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }

    let mut zlib = Vec::with_capacity(2 + raw.len() + raw.len().div_ceil(65535) * 5 + 4);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let mut chunks = raw.chunks(65535).peekable();
    if chunks.peek().is_none() {
        zlib.extend_from_slice(&[0x01, 0x00, 0x00, 0xff, 0xff]);
    } else {
        while let Some(block) = chunks.next() {
            let final_flag = if chunks.peek().is_none() { 1_u8 } else { 0_u8 };
            let len = block.len() as u16;
            let nlen = !len;
            zlib.push(final_flag);
            zlib.extend_from_slice(&len.to_le_bytes());
            zlib.extend_from_slice(&nlen.to_le_bytes());
            zlib.extend_from_slice(block);
        }
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = Vec::with_capacity(8 + 25 + 12 + zlib.len() + 12);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = [0_u8; 13];
    ihdr[0..4].copy_from_slice(&u32::from(width).to_be_bytes());
    ihdr[4..8].copy_from_slice(&u32::from(height).to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    push_png_chunk(&mut out, b"IHDR", &ihdr);
    push_png_chunk(&mut out, b"IDAT", &zlib);
    push_png_chunk(&mut out, b"IEND", &[]);
    out
}

fn push_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(kind, data);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32(kind: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for &byte in kind.iter().chain(data.iter()) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut a = 1_u32;
    let mut b = 0_u32;
    for &byte in data {
        a = (a + u32::from(byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}
