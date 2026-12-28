// SPDX-License-Identifier: GPL-2.0-only

//! Slice objects: `sprite.slice(index)`, `sprite.addSlice` and the rest of P35's first
//! object-model slice. A Slice names its slice by index and reads its frame-0 key.

use boa_engine::{
    Context, JsError, JsObject, JsResult, JsString, JsValue, NativeFunction, js_string,
    object::{ObjectInitializer, builtins::JsFunction},
    property::Attribute,
};
use pixelee_core::{Rgba, Slice, SliceBounds, SliceCenter, SliceKey, SlicePivot, Sprite};

/// The colour a slice without one shows.
const DEFAULT_COLOR: Rgba = [0, 0, 255, 255];
const GONE: &str = "the slice no longer exists";

fn error(message: &str) -> JsError {
    crate::script_error(message).into()
}

/// Adds `sliceCount`, `slice`, `addSlice` and `removeSlice` to a Sprite object being built.
pub(crate) fn install(builder: &mut ObjectInitializer<'_>, count: JsFunction) {
    builder
        .accessor(
            js_string!("sliceCount"),
            Some(count),
            None,
            Attribute::READONLY,
        )
        .function(NativeFunction::from_fn_ptr(slice), js_string!("slice"), 1)
        .function(
            NativeFunction::from_fn_ptr(add_slice),
            js_string!("addSlice"),
            5,
        )
        .function(
            NativeFunction::from_fn_ptr(remove_slice),
            js_string!("removeSlice"),
            1,
        );
}

/// The `sliceCount` getter.
pub(crate) fn count_getter(context: &Context) -> JsFunction {
    crate::getter(context, |_, _, context| {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        Ok((sprite.slices().len() as u32).into())
    })
}

fn slice(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Ok(index) = usize::try_from(crate::i32_arg(args, 0, context)?) else {
        return Ok(JsValue::null());
    };
    let exists = {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        index < sprite.slices().len()
    };
    if !exists {
        return Ok(JsValue::null());
    }
    Ok(slice_object(context, index).into())
}

fn add_slice(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let name = crate::as_string(args, 0, context)?;
    let bounds = bounds_of(
        crate::i32_arg(args, 1, context)?,
        crate::i32_arg(args, 2, context)?,
        crate::i32_arg(args, 3, context)?,
        crate::i32_arg(args, 4, context)?,
    )?;
    let index = {
        let mut state = crate::host(context)?.borrow_mut();
        let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
        sprite.add_slice(Slice::with_keys(name, vec![SliceKey::new(0, bounds)]));
        sprite.slices().len() - 1
    };
    Ok(slice_object(context, index).into())
}

fn remove_slice(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let index = usize::try_from(crate::i32_arg(args, 0, context)?)
        .map_err(|_| error("invalid slice index"))?;
    let mut state = crate::host(context)?.borrow_mut();
    let sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
    sprite.remove_slice(index).map_err(crate::core_error)?;
    Ok(JsValue::undefined())
}

fn bounds_of(x: i32, y: i32, width: i32, height: i32) -> JsResult<SliceBounds> {
    match (u32::try_from(width), u32::try_from(height)) {
        (Ok(width @ 1..), Ok(height @ 1..)) => Ok(SliceBounds::new(x, y, width, height)),
        _ => Err(error("slice bounds need a width and height of at least 1")),
    }
}

/// Reads the slice at `index` with `read`.
fn read<R>(context: &Context, index: usize, read: impl FnOnce(&Slice) -> R) -> JsResult<R> {
    let state = crate::host(context)?.borrow();
    let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
    sprite
        .slices()
        .get(index)
        .map(read)
        .ok_or_else(|| error(GONE))
}

/// Changes the slice at `index` with `edit`.
fn edit(context: &Context, index: usize, edit: impl FnOnce(&mut Slice)) -> JsResult<JsValue> {
    let mut state = crate::host(context)?.borrow_mut();
    let sprite: &mut Sprite = state.sprite.as_mut().ok_or_else(crate::no_sprite)?;
    if index >= sprite.slices().len() {
        return Err(error(GONE));
    }
    sprite.edit_slice(index, edit).map_err(crate::core_error)?;
    Ok(JsValue::undefined())
}

/// The frame-0 key, which every slice made here has.
fn first_key(slice: &Slice) -> Option<&SliceKey> {
    slice.keys().iter().find(|key| key.frame() == 0)
}

/// Replaces the frame-0 key with `change` applied to it.
fn edit_key(slice: &mut Slice, change: impl FnOnce(SliceKey) -> SliceKey) {
    let key = first_key(slice)
        .copied()
        .unwrap_or(SliceKey::new(0, SliceBounds::EMPTY));
    slice.set_key(change(key));
}

fn field(object: &JsObject, name: &str, context: &mut Context) -> JsResult<i32> {
    let value = object.get(JsString::from(name), context)?;
    if value.is_undefined() {
        return Err(error(&format!("the {name} field is missing")));
    }
    value.to_i32(context)
}

fn rect_value(context: &mut Context, x: i32, y: i32, width: u32, height: u32) -> JsValue {
    ObjectInitializer::new(context)
        .property(js_string!("x"), x, Attribute::all())
        .property(js_string!("y"), y, Attribute::all())
        .property(js_string!("width"), width, Attribute::all())
        .property(js_string!("height"), height, Attribute::all())
        .build()
        .into()
}

/// The rect object in `args`, or `None` for null or undefined.
fn rect_arg(args: &[JsValue], context: &mut Context) -> JsResult<Option<(i32, i32, i32, i32)>> {
    let value = args.first().cloned().unwrap_or_default();
    if value.is_null_or_undefined() {
        return Ok(None);
    }
    let object = value
        .as_object()
        .ok_or_else(|| error("expected an object with x, y, width and height"))?;
    Ok(Some((
        field(&object, "x", context)?,
        field(&object, "y", context)?,
        field(&object, "width", context)?,
        field(&object, "height", context)?,
    )))
}

fn slice_object(context: &mut Context, index: usize) -> JsObject {
    let get_name = crate::getter(context, move |_, _, context| {
        let name = read(context, index, |slice| slice.name().to_owned())?;
        Ok(JsString::from(name.as_str()).into())
    });
    let set_name = crate::setter(context, move |_, args, context| {
        let name = crate::as_string(args, 0, context)?;
        edit(context, index, |slice| slice.set_name(name))
    });
    let get_bounds = crate::getter(context, move |_, _, context| {
        let bounds = read(context, index, |slice| {
            first_key(slice).map(SliceKey::bounds)
        })?;
        Ok(match bounds {
            Some(b) => rect_value(context, b.x(), b.y(), b.width(), b.height()),
            None => JsValue::null(),
        })
    });
    let set_bounds = crate::setter(context, move |_, args, context| {
        let (x, y, w, h) =
            rect_arg(args, context)?.ok_or_else(|| error("slice bounds cannot be null"))?;
        let bounds = bounds_of(x, y, w, h)?;
        edit(context, index, |slice| {
            edit_key(slice, |mut key| {
                key.set_bounds(bounds);
                key
            });
        })
    });
    let get_center = crate::getter(context, move |_, _, context| {
        let center = read(context, index, |slice| first_key(slice)?.center())?;
        Ok(match center {
            Some(c) => rect_value(context, c.x(), c.y(), c.width(), c.height()),
            None => JsValue::null(),
        })
    });
    let set_center = crate::setter(context, move |_, args, context| {
        let center = match rect_arg(args, context)? {
            Some((x, y, w, h)) => match (u32::try_from(w), u32::try_from(h)) {
                (Ok(w), Ok(h)) => Some(SliceCenter::new(x, y, w, h)),
                _ => {
                    return Err(error("a slice center cannot have a negative size"));
                }
            },
            None => None,
        };
        edit(context, index, |slice| {
            edit_key(slice, |mut key| {
                key.set_center(center);
                key
            });
        })
    });
    let get_pivot = crate::getter(context, move |_, _, context| {
        let pivot = read(context, index, |slice| first_key(slice)?.pivot())?;
        Ok(match pivot {
            Some(p) => ObjectInitializer::new(context)
                .property(js_string!("x"), p.x(), Attribute::all())
                .property(js_string!("y"), p.y(), Attribute::all())
                .build()
                .into(),
            None => JsValue::null(),
        })
    });
    let set_pivot = crate::setter(context, move |_, args, context| {
        let value = args.first().cloned().unwrap_or_default();
        let pivot = match value.as_object() {
            Some(object) => Some(SlicePivot::new(
                field(&object, "x", context)?,
                field(&object, "y", context)?,
            )),
            None if value.is_null_or_undefined() => None,
            None => return Err(error("expected an object with x and y")),
        };
        edit(context, index, |slice| {
            edit_key(slice, |mut key| {
                key.set_pivot(pivot);
                key
            });
        })
    });
    let get_color = crate::getter(context, move |_, _, context| {
        let color = read(context, index, |slice| {
            slice.color().unwrap_or(DEFAULT_COLOR)
        })?;
        Ok(u32::from_le_bytes(color).into())
    });
    let set_color = crate::setter(context, move |_, args, context| {
        let color = match crate::u32_arg(args, 0, context)? {
            0 => None,
            packed => Some(packed.to_le_bytes()),
        };
        edit(context, index, |slice| slice.set_color(color))
    });
    let get_data = crate::getter(context, move |_, _, context| {
        let data = read(context, index, |slice| slice.user_data().text.clone())?;
        Ok(JsString::from(data.unwrap_or_default().as_str()).into())
    });
    let set_data = crate::setter(context, move |_, args, context| {
        let text = crate::as_string(args, 0, context)?;
        edit(context, index, |slice| {
            slice.user_data_mut().text = (!text.is_empty()).then_some(text);
        })
    });
    ObjectInitializer::new(context)
        .accessor(
            js_string!("name"),
            Some(get_name),
            Some(set_name),
            Attribute::all(),
        )
        .accessor(
            js_string!("bounds"),
            Some(get_bounds),
            Some(set_bounds),
            Attribute::all(),
        )
        .accessor(
            js_string!("center"),
            Some(get_center),
            Some(set_center),
            Attribute::all(),
        )
        .accessor(
            js_string!("pivot"),
            Some(get_pivot),
            Some(set_pivot),
            Attribute::all(),
        )
        .accessor(
            js_string!("color"),
            Some(get_color),
            Some(set_color),
            Attribute::all(),
        )
        .accessor(
            js_string!("data"),
            Some(get_data),
            Some(set_data),
            Attribute::all(),
        )
        .build()
}
