// SPDX-License-Identifier: GPL-2.0-only

//! The Smart Object properties and methods of a script's layer objects. A
//! change renders what it affects from the linked source, which the edit
//! host loads; a normal layer reads neutral values and ignores most writes.

use std::sync::Arc;

use boa_engine::{
    Context, JsResult, JsString, JsValue, NativeFunction, js_string,
    object::{
        ObjectInitializer,
        builtins::{JsArray, JsFunction},
    },
    property::Attribute,
};
use pixelee_core::smart_object::{SourceStamp, TimelineMapping, Transform, tag_states};
use pixelee_core::{Layer, LayerId, SmartObject, Sprite};

use crate::EditHost;

/// A Smart Object's source and the stamp of the file it was read from.
pub type LoadedSource = (Arc<Sprite>, SourceStamp);

/// Why a source cannot be found without the studio's edit host.
pub(crate) const NO_SOURCES: &str = "Smart Object sources need the Pixelee Studio host";

const NOT_SMART: &str = "Layer is not a smart object";
const FRAME_START: &str = "frame numbers start at 1";
const STATES_INVALID: &str = "Use increasing host frames starting at 1 and existing source tags";
const EDITABLE_REQUIRED: &str = "An editable Smart Object is required";
const SELF_LINK: &str = "Cannot link smart object to its own host document";
const NO_CHANGES: &str = "No changes detected on disk";
const MISSING: &str = "Linked file missing on disk";
const EMPTY: &str = "Linked file is empty";
/// The smallest and largest scale magnitude a script sets.
const SCALE_LIMITS: (f64, f64) = (0.01, 64.0);

/// How a Smart Object's linked file looks on disk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceLink {
    /// Loaded and unchanged.
    Linked,
    /// Changed since it was loaded, or never loaded.
    Outdated,
    /// Absent, or not a readable file.
    Missing,
    /// An empty path or an empty file.
    Broken,
}

impl SourceLink {
    /// The name `layer.linkStatus` gives.
    pub fn name(self) -> &'static str {
        match self {
            Self::Linked => "Linked",
            Self::Outdated => "Outdated",
            Self::Missing => "Missing",
            Self::Broken => "Broken",
        }
    }
}

/// The accessors and methods a layer object gains, made before its
/// initializer borrows the context.
pub(crate) struct Parts {
    accessors: Vec<(JsString, JsFunction, Option<JsFunction>)>,
    methods: Vec<(JsString, NativeFunction, usize)>,
}

pub(crate) fn parts(context: &Context, layer: LayerId) -> Parts {
    let mut accessors = Vec::new();
    let mut add = |name: &str, get: JsFunction, set: Option<JsFunction>| {
        accessors.push((JsString::from(name), get, set));
    };
    macro_rules! getter {
        ($body:expr) => {
            crate::getter(context, move |_, _, context| $body(context, layer))
        };
    }
    macro_rules! setter {
        ($body:expr) => {
            Some(crate::setter(context, move |_, args, context| {
                $body(context, layer, args)?;
                Ok(JsValue::undefined())
            }))
        };
    }
    add("isSmartObject", getter!(is_smart_object), None);
    add("linkStatus", getter!(link_status), None);
    add("isDiskFileNewer", getter!(disk_file_newer), None);
    add("linkedFrameCount", getter!(linked_frame_count), None);
    add("transform", getter!(transform_object), None);
    add("scale", getter!(get_scale), setter!(set_scale));
    add("pivot", getter!(get_pivot), setter!(set_pivot));
    add("angle", getter!(get_angle), setter!(set_angle));
    add("flipH", getter!(get_flip_h), setter!(set_flip_h));
    add("flipV", getter!(get_flip_v), setter!(set_flip_v));
    for name in ["smartObjectFilepath", "sourcePath"] {
        add(name, getter!(get_filepath), setter!(set_filepath));
    }
    add(
        "smartObjectLastModified",
        getter!(get_last_modified),
        setter!(set_last_modified),
    );
    add(
        "smartObjectTimelineMapping",
        getter!(get_lower_mapping),
        setter!(set_lower_mapping),
    );
    add(
        "timelineMapping",
        getter!(get_mapping),
        setter!(set_mapping),
    );
    add(
        "smartObjectAnimationStates",
        getter!(get_states),
        setter!(set_states),
    );

    let method =
        |name: &str,
         length: usize,
         body: fn(&mut Context, LayerId, &[JsValue]) -> JsResult<JsValue>| {
            (
                JsString::from(name),
                NativeFunction::from_copy_closure(move |_, args, context| {
                    body(context, layer, args)
                }),
                length,
            )
        };
    let methods = vec![
        method("setTransform", 7, set_transform),
        method("resetTransform", 0, reset_transform),
        method("translate", 2, translate),
        method("renderCel", 2, render_cel),
        method("renderAllCels", 0, render_all_cels),
        method("syncTimeline", 1, sync_timeline),
        method("mapTimelineFrame", 1, map_timeline_frame),
        method("refreshSmartObject", 1, refresh),
    ];
    Parts { accessors, methods }
}

pub(crate) fn extend(builder: &mut ObjectInitializer<'_>, parts: Parts) {
    for (name, get, set) in parts.accessors {
        let attribute = if set.is_some() {
            Attribute::default()
        } else {
            Attribute::READONLY
        };
        builder.accessor(name, Some(get), set, attribute);
    }
    for (name, function, length) in parts.methods {
        builder.function(function, name, length);
    }
}

/// `layer`'s Smart Object, or `None` for a normal layer.
fn object(context: &Context, layer: LayerId) -> JsResult<Option<SmartObject>> {
    let state = crate::host(context)?.borrow();
    let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
    let layer = sprite
        .layer(layer)
        .ok_or_else(|| crate::script_error("layer was removed"))?;
    Ok(layer.smart_object_data().cloned())
}

/// Runs `body` with the edit host and the script's sprite.
fn with_host<T>(
    context: &Context,
    body: impl FnOnce(Option<&mut Box<dyn EditHost>>, &mut Sprite) -> JsResult<T>,
) -> JsResult<T> {
    let mut state = crate::host(context)?.borrow_mut();
    let crate::Host { sprite, edits, .. } = &mut *state;
    let sprite = sprite.as_mut().ok_or_else(crate::no_sprite)?;
    body(edits.as_mut(), sprite)
}

fn source(
    edits: Option<&mut Box<dyn EditHost>>,
    object: &SmartObject,
) -> Result<LoadedSource, String> {
    edits
        .ok_or_else(|| NO_SOURCES.to_owned())?
        .smart_source(object)
}

fn link(edits: Option<&mut Box<dyn EditHost>>, object: &SmartObject) -> JsResult<SourceLink> {
    edits
        .and_then(|host| host.smart_link(object))
        .ok_or_else(|| crate::script_error(NO_SOURCES).into())
}

/// Changes `layer`'s Smart Object and renders what the change affects.
/// Without a loadable source only moves are possible.
fn change(
    context: &Context,
    layer: LayerId,
    update: impl FnOnce(&mut SmartObject) -> pixelee_core::Result<()>,
) -> JsResult<()> {
    with_host(context, |edits, sprite| {
        let object = smart_of(sprite, layer)?;
        let result = match source(edits, &object) {
            Ok((source, _)) => sprite.update_smart_object_timeline(layer, &source, update),
            Err(_) => sprite.translate_smart_object_timeline(layer, update),
        };
        result
            .map(drop)
            .map_err(|error| crate::core_error(error).into())
    })
}

fn smart_of(sprite: &Sprite, layer: LayerId) -> JsResult<SmartObject> {
    sprite
        .layer(layer)
        .and_then(Layer::smart_object_data)
        .cloned()
        .ok_or_else(|| crate::script_error(NOT_SMART).into())
}

/// Edits `layer`'s transform when it is a Smart Object; a normal layer
/// ignores it.
fn edit_transform(
    context: &Context,
    layer: LayerId,
    edit: impl FnOnce(&mut Transform),
) -> JsResult<()> {
    if object(context, layer)?.is_none() {
        return Ok(());
    }
    change(context, layer, |object| {
        let mut transform = object.transform();
        edit(&mut transform);
        object.set_transform(transform)
    })
}

/// Stores data that needs no rendering.
fn store(context: &Context, layer: LayerId, edit: impl FnOnce(&mut SmartObject)) -> JsResult<()> {
    with_host(context, |_, sprite| {
        sprite
            .edit_layer(layer, |layer| {
                if let Some(object) = layer.smart_object_data_mut() {
                    edit(object);
                }
            })
            .map_err(|error| crate::core_error(error).into())
    })
}

/// A scale magnitude within [`SCALE_LIMITS`], keeping its sign; zero
/// becomes the smallest.
fn clamp_scale(scale: f64) -> f64 {
    scale
        .abs()
        .clamp(SCALE_LIMITS.0, SCALE_LIMITS.1)
        .copysign(scale)
}

fn given(args: &[JsValue], position: usize) -> Option<&JsValue> {
    args.get(position)
        .filter(|value| !value.is_null_or_undefined())
}

/// A point from `{x, y}`, `[x, y]`, or one number for both at `position`;
/// missing parts keep `current`.
fn point(
    args: &[JsValue],
    position: usize,
    current: (f64, f64),
    context: &mut Context,
) -> JsResult<(f64, f64)> {
    let Some(value) = args.get(position) else {
        return Ok(current);
    };
    if let Some(object) = value.as_object() {
        let mut point = current;
        let x = object.get(js_string!("x"), context)?;
        if x.is_null_or_undefined() {
            let first = object.get(0, context)?;
            if !first.is_null_or_undefined() {
                point.0 = first.to_number(context)?;
            }
            let second = object.get(1, context)?;
            if !second.is_null_or_undefined() {
                point.1 = second.to_number(context)?;
            }
        } else {
            point.0 = x.to_number(context)?;
            let y = object.get(js_string!("y"), context)?;
            if !y.is_null_or_undefined() {
                point.1 = y.to_number(context)?;
            }
        }
        return Ok(point);
    }
    if value.is_number() {
        let both = value.to_number(context)?;
        return Ok((both, both));
    }
    Ok(current)
}

/// `[x, y]` that also has `x` and `y`.
fn point_value((x, y): (f64, f64), context: &mut Context) -> JsResult<JsValue> {
    let array = JsArray::from_iter([JsValue::from(x), JsValue::from(y)], context);
    array.set(js_string!("x"), x, false, context)?;
    array.set(js_string!("y"), y, false, context)?;
    Ok(array.into())
}

/// A host frame counted from 1, as an index; `None` past the last index
/// a sprite can have.
fn frame_arg(args: &[JsValue], position: usize, context: &mut Context) -> JsResult<Option<u16>> {
    let Some(value) = given(args, position) else {
        return Ok(Some(0));
    };
    let number = value.to_number(context)?;
    if number < 1.0 || number.fract() != 0.0 {
        return Err(crate::script_error(FRAME_START).into());
    }
    Ok(u16::try_from(number as u64 - 1).ok())
}

fn parse_mapping(text: &str) -> TimelineMapping {
    if text.eq_ignore_ascii_case("hold") {
        TimelineMapping::Hold
    } else if text.eq_ignore_ascii_case("fixed") {
        TimelineMapping::Fixed
    } else {
        TimelineMapping::Loop
    }
}

fn mapping_name(mapping: TimelineMapping) -> &'static str {
    match mapping {
        TimelineMapping::Loop => "Loop",
        TimelineMapping::Hold => "Hold",
        TimelineMapping::Fixed => "Fixed",
    }
}

/// The text of a mapping write: strings and numbers count, as in Lua.
fn mapping_text(value: Option<&JsValue>, context: &mut Context) -> JsResult<Option<String>> {
    match value {
        Some(value) if value.is_string() || value.is_number() => {
            Ok(Some(value.to_string(context)?.to_std_string_escaped()))
        }
        _ => Ok(None),
    }
}

fn is_smart_object(context: &mut Context, layer: LayerId) -> JsResult<JsValue> {
    Ok(object(context, layer)?.is_some().into())
}

fn link_status(context: &mut Context, layer: LayerId) -> JsResult<JsValue> {
    let Some(object) = object(context, layer)? else {
        return Ok(JsValue::null());
    };
    let status = with_host(context, |edits, _| link(edits, &object))?;
    Ok(JsString::from(status.name()).into())
}

fn disk_file_newer(context: &mut Context, layer: LayerId) -> JsResult<JsValue> {
    let Some(object) = object(context, layer)? else {
        return Ok(false.into());
    };
    let status = with_host(context, |edits, _| link(edits, &object))?;
    Ok((status == SourceLink::Outdated).into())
}

fn linked_frame_count(context: &mut Context, layer: LayerId) -> JsResult<JsValue> {
    let Some(object) = object(context, layer)? else {
        return Ok(0.into());
    };
    let count = with_host(context, |edits, _| {
        Ok(source(edits, &object).map_or(0, |(source, _)| source.frames().len()))
    })?;
    Ok((count as u32).into())
}

fn current_transform(context: &Context, layer: LayerId) -> JsResult<Transform> {
    Ok(object(context, layer)?.map_or_else(Transform::default, |object| object.transform()))
}

fn transform_object(context: &mut Context, layer: LayerId) -> JsResult<JsValue> {
    let transform = current_transform(context, layer)?;
    let frame = transform.frame;
    Ok(ObjectInitializer::new(context)
        .property(js_string!("x"), frame.position.0, Attribute::all())
        .property(js_string!("y"), frame.position.1, Attribute::all())
        .property(js_string!("scaleX"), frame.scale.0, Attribute::all())
        .property(js_string!("scaleY"), frame.scale.1, Attribute::all())
        .property(js_string!("angle"), frame.angle, Attribute::all())
        .property(js_string!("flipH"), frame.flip_h, Attribute::all())
        .property(js_string!("flipV"), frame.flip_v, Attribute::all())
        .property(js_string!("pivotX"), transform.pivot.0, Attribute::all())
        .property(js_string!("pivotY"), transform.pivot.1, Attribute::all())
        .build()
        .into())
}

fn get_scale(context: &mut Context, layer: LayerId) -> JsResult<JsValue> {
    let scale = current_transform(context, layer)?.frame.scale;
    point_value(scale, context)
}

fn set_scale(context: &mut Context, layer: LayerId, args: &[JsValue]) -> JsResult<()> {
    let current = current_transform(context, layer)?.frame.scale;
    let (x, y) = point(args, 0, current, context)?;
    edit_transform(context, layer, |transform| {
        transform.frame.scale = (clamp_scale(x), clamp_scale(y));
    })
}

fn get_pivot(context: &mut Context, layer: LayerId) -> JsResult<JsValue> {
    let pivot = current_transform(context, layer)?.pivot;
    point_value(pivot, context)
}

fn set_pivot(context: &mut Context, layer: LayerId, args: &[JsValue]) -> JsResult<()> {
    let current = current_transform(context, layer)?.pivot;
    let pivot = point(args, 0, current, context)?;
    edit_transform(context, layer, |transform| transform.pivot = pivot)
}

fn get_angle(context: &mut Context, layer: LayerId) -> JsResult<JsValue> {
    Ok(current_transform(context, layer)?.frame.angle.into())
}

fn set_angle(context: &mut Context, layer: LayerId, args: &[JsValue]) -> JsResult<()> {
    let angle = args
        .first()
        .cloned()
        .unwrap_or_default()
        .to_number(context)?;
    edit_transform(context, layer, |transform| transform.frame.angle = angle)
}

fn get_flip_h(context: &mut Context, layer: LayerId) -> JsResult<JsValue> {
    Ok(current_transform(context, layer)?.frame.flip_h.into())
}

fn set_flip_h(context: &mut Context, layer: LayerId, args: &[JsValue]) -> JsResult<()> {
    let flip = args.first().is_some_and(JsValue::to_boolean);
    edit_transform(context, layer, |transform| transform.frame.flip_h = flip)
}

fn get_flip_v(context: &mut Context, layer: LayerId) -> JsResult<JsValue> {
    Ok(current_transform(context, layer)?.frame.flip_v.into())
}

fn set_flip_v(context: &mut Context, layer: LayerId, args: &[JsValue]) -> JsResult<()> {
    let flip = args.first().is_some_and(JsValue::to_boolean);
    edit_transform(context, layer, |transform| transform.frame.flip_v = flip)
}

fn get_filepath(context: &mut Context, layer: LayerId) -> JsResult<JsValue> {
    Ok(
        object(context, layer)?.map_or_else(JsValue::null, |object| {
            JsString::from(object.filepath()).into()
        }),
    )
}

fn set_filepath(context: &mut Context, layer: LayerId, args: &[JsValue]) -> JsResult<()> {
    let Some(object) = object(context, layer)? else {
        return Err(
            crate::script_error("Cannot set smartObjectFilepath on non-smart layer").into(),
        );
    };
    let typed = crate::as_string(args, 0, context)?;
    if typed.is_empty() {
        return Err(crate::script_error("Filepath cannot be empty").into());
    }
    let host_file = crate::host(context)?.borrow().filename.clone();
    with_host(context, |mut edits, sprite| {
        let path = match edits.as_mut() {
            Some(host) => host.resolve_link_path(&typed),
            None => typed.clone(),
        };
        let own = match edits.as_mut() {
            Some(host) => host.same_file(&host_file, &path),
            None => host_file == path,
        };
        if !host_file.is_empty() && own {
            return Err(crate::script_error(SELF_LINK).into());
        }
        if object.filepath() == path {
            return Ok(());
        }
        let core = crate::core_error;
        sprite
            .edit_layer(layer, |layer| {
                if let Some(object) = layer.smart_object_data_mut() {
                    object.set_filepath(path.clone());
                    object.set_relative_path("");
                    object.set_source_stamp(SourceStamp::default());
                }
            })
            .map_err(core)?;
        let relinked = smart_of(sprite, layer)?;
        if let Some(Ok((source, stamp))) = edits.map(|host| host.reload_smart_source(&relinked)) {
            loaded(sprite, layer, &source, stamp).map_err(core)?;
        }
        Ok(())
    })
}

/// Renders `layer` from a freshly read source and stores its stamp.
fn loaded(
    sprite: &mut Sprite,
    layer: LayerId,
    source: &Sprite,
    stamp: SourceStamp,
) -> pixelee_core::Result<()> {
    sprite.sync_smart_object_timeline(layer, source)?;
    sprite.edit_layer(layer, |layer| {
        if let Some(object) = layer.smart_object_data_mut() {
            object.set_source_stamp(stamp);
        }
    })
}

fn get_last_modified(context: &mut Context, layer: LayerId) -> JsResult<JsValue> {
    let seconds = object(context, layer)?.map_or(0, |object| object.last_modified());
    Ok((seconds as f64).into())
}

fn set_last_modified(context: &mut Context, layer: LayerId, args: &[JsValue]) -> JsResult<()> {
    if object(context, layer)?.is_none() {
        return Err(
            crate::script_error("Cannot set smartObjectLastModified on non-smart layer").into(),
        );
    }
    let seconds = args
        .first()
        .cloned()
        .unwrap_or_default()
        .to_number(context)?;
    // Infinities and NaN have no whole part either.
    if seconds.fract() != 0.0 {
        return Err(crate::script_error("smartObjectLastModified must be a whole number").into());
    }
    store(context, layer, |object| {
        object.set_last_modified(seconds as i64);
    })
}

fn get_lower_mapping(context: &mut Context, layer: LayerId) -> JsResult<JsValue> {
    Ok(
        object(context, layer)?.map_or_else(JsValue::null, |object| {
            JsString::from(mapping_name(object.mapping()).to_ascii_lowercase()).into()
        }),
    )
}

fn set_lower_mapping(context: &mut Context, layer: LayerId, args: &[JsValue]) -> JsResult<()> {
    if object(context, layer)?.is_none() {
        return Err(crate::script_error(
            "Cannot set smartObjectTimelineMapping on non-smart layer",
        )
        .into());
    }
    let Some(text) = mapping_text(args.first(), context)? else {
        return Err(crate::script_error("smartObjectTimelineMapping must be a string").into());
    };
    apply_mapping(context, layer, parse_mapping(&text))
}

fn get_mapping(context: &mut Context, layer: LayerId) -> JsResult<JsValue> {
    Ok(
        object(context, layer)?.map_or_else(JsValue::null, |object| {
            JsString::from(mapping_name(object.mapping())).into()
        }),
    )
}

fn set_mapping(context: &mut Context, layer: LayerId, args: &[JsValue]) -> JsResult<()> {
    if object(context, layer)?.is_none() {
        return Ok(());
    }
    match mapping_text(args.first(), context)? {
        Some(text) => apply_mapping(context, layer, parse_mapping(&text)),
        None => Ok(()),
    }
}

fn apply_mapping(context: &Context, layer: LayerId, mapping: TimelineMapping) -> JsResult<()> {
    change(context, layer, |object| {
        object.set_mapping(mapping);
        Ok(())
    })
}

fn get_states(context: &mut Context, layer: LayerId) -> JsResult<JsValue> {
    Ok(
        object(context, layer)?.map_or_else(JsValue::null, |object| {
            JsString::from(object.animation_states()).into()
        }),
    )
}

fn set_states(context: &mut Context, layer: LayerId, args: &[JsValue]) -> JsResult<()> {
    let editable = {
        let state = crate::host(context)?.borrow();
        let sprite = state.sprite.as_ref().ok_or_else(crate::no_sprite)?;
        sprite
            .layer(layer)
            .is_some_and(|layer| layer.is_smart_object() && layer.editable())
    };
    if !editable {
        return Err(crate::script_error(EDITABLE_REQUIRED).into());
    }
    let states = crate::as_string(args, 0, context)?;
    with_host(context, |edits, sprite| {
        let object = smart_of(sprite, layer)?;
        let (source, _) = source(edits, &object).map_err(|error| crate::script_error(&error))?;
        if tag_states::validate(&states, &source).is_err() {
            return Err(crate::script_error(STATES_INVALID).into());
        }
        sprite
            .update_smart_object_timeline(layer, &source, |object| {
                object.set_animation_states(states);
                Ok(())
            })
            .map(drop)
            .map_err(|error| crate::core_error(error).into())
    })
}

/// `setTransform` in its two forms, chosen by whether the fourth or fifth
/// argument is a boolean.
fn set_transform(context: &mut Context, layer: LayerId, args: &[JsValue]) -> JsResult<JsValue> {
    if object(context, layer)?.is_none() {
        return Ok(JsValue::undefined());
    }
    let mut transform = current_transform(context, layer)?;
    let is_bool = |position: usize| args.get(position).is_some_and(JsValue::is_boolean);
    let scaled_form = args.len() >= 4 && (is_bool(3) || (args.len() >= 5 && is_bool(4)));
    // The first argument of the scale, angle, flips and pivot.
    let first = if scaled_form {
        0
    } else {
        if let Some(x) = given(args, 0) {
            transform.frame.position.0 = x.to_number(context)?;
        }
        if let Some(y) = given(args, 1) {
            transform.frame.position.1 = y.to_number(context)?;
        }
        2
    };
    if let Some(x) = given(args, first) {
        transform.frame.scale.0 = clamp_scale(x.to_number(context)?);
    }
    if let Some(y) = given(args, first + 1) {
        transform.frame.scale.1 = clamp_scale(y.to_number(context)?);
    }
    if let Some(angle) = given(args, first + 2) {
        transform.frame.angle = angle.to_number(context)?;
    }
    if let Some(flip) = given(args, first + 3) {
        transform.frame.flip_h = flip.to_boolean();
    }
    if let Some(flip) = given(args, first + 4) {
        transform.frame.flip_v = flip.to_boolean();
    }
    if let Some(pivot) = given(args, first + 5) {
        if pivot.is_object() {
            transform.pivot = point(args, first + 5, transform.pivot, context)?;
        } else {
            transform.pivot.0 = pivot.to_number(context)?;
            if let Some(y) = given(args, first + 6) {
                transform.pivot.1 = y.to_number(context)?;
            }
        }
    }
    edit_transform(context, layer, |current| *current = transform)?;
    Ok(JsValue::undefined())
}

/// Scale 1, angle 0 and no flips, keeping the position and pivot.
fn reset_transform(context: &mut Context, layer: LayerId, _: &[JsValue]) -> JsResult<JsValue> {
    edit_transform(context, layer, |transform| {
        transform.frame.scale = (1.0, 1.0);
        transform.frame.angle = 0.0;
        (transform.frame.flip_h, transform.frame.flip_v) = (false, false);
    })?;
    Ok(JsValue::undefined())
}

fn translate(context: &mut Context, layer: LayerId, args: &[JsValue]) -> JsResult<JsValue> {
    let mut delta = [0.0; 2];
    for (position, value) in delta.iter_mut().enumerate() {
        if let Some(given) = given(args, position) {
            *value = given.to_number(context)?;
        }
    }
    edit_transform(context, layer, |transform| {
        transform.frame.position.0 += delta[0];
        transform.frame.position.1 += delta[1];
    })?;
    Ok(JsValue::undefined())
}

fn render_cel(context: &mut Context, layer: LayerId, args: &[JsValue]) -> JsResult<JsValue> {
    if object(context, layer)?.is_none() {
        return Ok(JsValue::undefined());
    }
    let Some(frame) = frame_arg(args, 0, context)? else {
        return Ok(false.into());
    };
    let linked = match given(args, 1) {
        Some(_) => match frame_arg(args, 1, context)? {
            Some(linked) => Some(linked),
            None => return Ok(false.into()),
        },
        None => None,
    };
    let drawn = with_host(context, |edits, sprite| {
        let object = smart_of(sprite, layer)?;
        let Ok((source, _)) = source(edits, &object) else {
            return Ok(false);
        };
        sprite
            .render_smart_object_frame(layer, frame, &source, linked)
            .map_err(|error| crate::core_error(error).into())
    })?;
    Ok(drawn.into())
}

fn render_all_cels(context: &mut Context, layer: LayerId, _: &[JsValue]) -> JsResult<JsValue> {
    if object(context, layer)?.is_none() {
        return Ok(JsValue::undefined());
    }
    with_host(context, |edits, sprite| {
        let object = smart_of(sprite, layer)?;
        if let Ok((source, _)) = source(edits, &object) {
            sprite
                .sync_smart_object_timeline(layer, &source)
                .map_err(crate::core_error)?;
        }
        Ok(())
    })?;
    Ok(JsValue::undefined())
}

fn sync_timeline(context: &mut Context, layer: LayerId, args: &[JsValue]) -> JsResult<JsValue> {
    if object(context, layer)?.is_none() {
        return Ok(JsValue::undefined());
    }
    let mapping = match args.first() {
        Some(value) if value.is_string() => Some(parse_mapping(
            &value.to_string(context)?.to_std_string_escaped(),
        )),
        _ => None,
    };
    let count = with_host(context, |edits, sprite| {
        let object = smart_of(sprite, layer)?;
        let core = crate::core_error;
        match (source(edits, &object), mapping) {
            (Ok((source, _)), Some(mapping)) => {
                sprite
                    .update_smart_object_timeline(layer, &source, |object| {
                        object.set_mapping(mapping);
                        Ok(())
                    })
                    .map_err(core)?;
            }
            (Ok((source, _)), None) => {
                sprite
                    .sync_smart_object_timeline(layer, &source)
                    .map_err(core)?;
            }
            (Err(_), Some(mapping)) => {
                sprite
                    .edit_layer(layer, |layer| {
                        if let Some(object) = layer.smart_object_data_mut() {
                            object.set_mapping(mapping);
                        }
                    })
                    .map_err(core)?;
            }
            (Err(_), None) => {}
        }
        Ok(sprite
            .frames()
            .iter()
            .filter(|frame| frame.cel(layer).is_some())
            .count())
    })?;
    Ok((count as u32).into())
}

fn map_timeline_frame(
    context: &mut Context,
    layer: LayerId,
    args: &[JsValue],
) -> JsResult<JsValue> {
    if object(context, layer)?.is_none() {
        return Ok(JsValue::undefined());
    }
    if given(args, 0).is_none() {
        return Err(crate::script_error(FRAME_START).into());
    }
    let frame = frame_arg(args, 0, context)?.ok_or_else(|| crate::script_error(FRAME_START))?;
    let mapped = with_host(context, |edits, sprite| {
        let object = smart_of(sprite, layer)?;
        let (source, _) = source(edits, &object).map_err(|error| crate::script_error(&error))?;
        Ok(object.map_frame(frame, &source))
    })?;
    Ok(mapped.map_or_else(JsValue::undefined, |mapped| (u32::from(mapped) + 1).into()))
}

/// `true`, or `[false, reason]`.
fn refresh(context: &mut Context, layer: LayerId, args: &[JsValue]) -> JsResult<JsValue> {
    let force = given(args, 0).is_some_and(JsValue::to_boolean);
    let outcome = match object(context, layer)? {
        None => Err(NOT_SMART.to_owned()),
        Some(object) => with_host(context, |edits, sprite| {
            let Some(host) = edits else {
                return Ok(Err(NO_SOURCES.to_owned()));
            };
            match host.smart_link(&object) {
                None => return Ok(Err(NO_SOURCES.to_owned())),
                Some(SourceLink::Missing) => return Ok(Err(MISSING.to_owned())),
                Some(SourceLink::Broken) => return Ok(Err(EMPTY.to_owned())),
                Some(SourceLink::Linked) if !force => return Ok(Err(NO_CHANGES.to_owned())),
                Some(_) => {}
            }
            match host.reload_smart_source(&object) {
                Ok((source, stamp)) => {
                    loaded(sprite, layer, &source, stamp).map_err(crate::core_error)?;
                    Ok(Ok(()))
                }
                Err(error) => Ok(Err(error)),
            }
        })?,
    };
    match outcome {
        Ok(()) => Ok(true.into()),
        Err(reason) => Ok(JsArray::from_iter(
            [JsValue::from(false), JsString::from(reason).into()],
            context,
        )
        .into()),
    }
}
