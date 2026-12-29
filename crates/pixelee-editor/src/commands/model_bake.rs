// SPDX-License-Identifier: GPL-2.0-only

//! Model Studio bake: renders a pose or a sequence and stores it in a new RGB sprite or the
//! active one, as one undo step.

use std::path::Path;

use pixelee_codecs::{Error, Project, Result};
use pixelee_core::{Cel, Depth, Image, Layer, Sprite, Tag, TagDirection};
use pixelee_model3d::glb::issue::{self, ModelIssue};
use pixelee_model3d::glb::{Image as Rgba, Model, Settings};
use pixelee_model3d::project::copy_project;

use crate::{Edit, Region, Session};

pub const RENDER_POSE: &str = "Render Pose";
pub const BAKE_SEQUENCE: &str = "Bake Sequence";
pub const RENDER_LAYER: &str = "Model Render";
pub const OUTLINE_LAYER: &str = "Model Outline";
pub const TURNTABLE_TAG: &str = "Turntable";
pub const MOTION_TAG: &str = "Model Motion";
pub const DESTINATION_SIZE: &str = "The active sprite must be RGB and match the output size.";
pub const FRAME_LIMIT: &str = "This sequence would exceed the 65,535 frame limit.";
/// Most frames a sprite holds.
pub const MAX_SPRITE_FRAMES: usize = 65_535;
/// The duration of frames a bake adds without a sample duration.
pub const NEW_FRAME_DURATION: u16 = 100;

/// One rendered frame. `outline` is set when the outline bakes to its own layer.
#[derive(Clone, Debug, PartialEq)]
pub struct BakedFrame {
    pub model: Rgba,
    pub outline: Option<Rgba>,
    /// Milliseconds; 0 for a pose.
    pub duration: i32,
}

fn issue(issue: ModelIssue) -> Error {
    Error::Codec(issue.to_string())
}

/// Renders a pose at `time`, or the whole sequence. A sequence refits a copy of `settings`
/// first when fit on bake is on and a vertex would leave the frame.
pub fn render_bake(
    model: &Model,
    settings: &Settings,
    sequence: bool,
    time: f64,
    canceled: &dyn Fn() -> bool,
) -> std::result::Result<Vec<BakedFrame>, ModelIssue> {
    let mut setup = settings.clone();
    let times: Vec<(f64, i32)> = if sequence {
        if setup.fit_sequence_on_bake {
            model.fit_if_clipped_cancellable(&mut setup, canceled)?;
        }
        setup
            .timing
            .samples(setup.width, setup.height)?
            .iter()
            .map(|sample| (sample.time, sample.duration))
            .collect()
    } else {
        vec![(time, 0)]
    };
    let separate = setup.outline.enabled && setup.outline.separate_layer;
    times
        .into_iter()
        .map(|(time, duration)| {
            let layers = model.render_layers_cancellable(&setup, time, canceled)?;
            Ok(if separate {
                BakedFrame {
                    model: layers.model,
                    outline: Some(layers.outline),
                    duration,
                }
            } else {
                BakedFrame {
                    model: layers.combined,
                    outline: None,
                    duration,
                }
            })
        })
        .collect()
}

/// Refuses Add to Active Sprite unless the sprite is RGB at the output size, and `appended`
/// frames that would pass the sprite frame limit. A pose appends none: it draws into a frame
/// that exists.
pub fn check_destination(sprite: &Sprite, settings: &Settings, appended: usize) -> Result<()> {
    if sprite.depth != Depth::Rgba
        || u32::from(sprite.width) != settings.width
        || u32::from(sprite.height) != settings.height
    {
        return Err(Error::Invalid(DESTINATION_SIZE));
    }
    if sprite.frames().len() + appended > MAX_SPRITE_FRAMES {
        return Err(Error::Invalid(FRAME_LIMIT));
    }
    Ok(())
}

/// A new RGB sprite at the output size with the project of `source`. It has no frames until a
/// bake adds them.
pub fn output_sprite(source: &Sprite, settings: &Settings) -> Result<Sprite> {
    let size = |v: u32| u16::try_from(v).map_err(|_| Error::Invalid(DESTINATION_SIZE));
    let mut sprite = Sprite::empty(size(settings.width)?, size(settings.height)?, Depth::Rgba)?;
    copy_project(source, &mut sprite)?;
    Ok(sprite)
}

/// The new sprite's file name: the GLB name with the `.aseprite` extension.
pub fn output_name(model_name: &str) -> String {
    let stem = Path::new(model_name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("model");
    format!("{stem}.aseprite")
}

/// The sequence tag: "Turntable", the clip name, or "Model Motion".
pub fn tag_name(model: &Model, settings: &Settings) -> String {
    if settings.turntable {
        return TURNTABLE_TAG.into();
    }
    settings
        .clip
        .and_then(|clip| model.clips().get(clip))
        .map_or_else(|| MOTION_TAG.into(), |clip| clip.name.clone())
}

/// `name`, or `name 2`, `name 3`… when a tag already has it.
pub fn unique_tag_name(sprite: &Sprite, name: &str) -> String {
    let taken = |candidate: &str| sprite.tags().iter().any(|tag| tag.name() == candidate);
    let mut unique = name.to_string();
    let mut i = 2;
    while taken(&unique) {
        unique = format!("{name} {i}");
        i += 1;
    }
    unique
}

pub fn baked_status(frames: usize) -> String {
    format!("Rendered {frames} frame(s).")
}

fn image(frame: &Rgba) -> Result<Image> {
    let size = |v: u32| u16::try_from(v).map_err(|_| Error::Invalid(DESTINATION_SIZE));
    Ok(Image::from_bytes(
        size(frame.width)?,
        size(frame.height)?,
        Depth::Rgba,
        frame.rgba.clone(),
    )?)
}

fn store(
    sprite: &mut Sprite,
    frames: &[BakedFrame],
    start: u16,
    sequence: bool,
    tag: &str,
) -> Result<()> {
    let end = usize::from(start) + frames.len() - 1;
    if end >= MAX_SPRITE_FRAMES {
        return Err(Error::Invalid(FRAME_LIMIT));
    }
    while sprite.frames().len() <= end {
        sprite.append_frame(NEW_FRAME_DURATION)?;
    }
    let render = sprite.insert_layer_after(Layer::image(RENDER_LAYER), None)?;
    let outline = match frames[0].outline {
        Some(_) => Some(sprite.insert_layer_after(Layer::image(OUTLINE_LAYER), None)?),
        None => None,
    };
    for (frame, baked) in (start..).zip(frames) {
        sprite.set_cel(frame, render, Cel::image(image(&baked.model)?))?;
        if let (Some(layer), Some(lines)) = (outline, &baked.outline) {
            sprite.set_cel(frame, layer, Cel::image(image(lines)?))?;
        }
        if sequence {
            let duration = baked.duration.clamp(1, i32::from(u16::MAX)) as u16;
            sprite.set_frame_duration(frame, duration)?;
        }
    }
    if sequence {
        let name = unique_tag_name(sprite, tag);
        sprite.add_tag(Tag::new(
            name,
            start,
            end as u16,
            TagDirection::Forward,
            0,
            [0; 3],
        )?)?;
    }
    Ok(())
}

impl Session {
    /// Stores baked frames from `start` as one "Render Pose" or "Bake Sequence" step: a new
    /// "Model Render" layer, a "Model Outline" layer when the frames carry outlines, and for a
    /// sequence the frame durations and a tag named after `tag`.
    pub fn commit_baked_output(
        &mut self,
        frames: &[BakedFrame],
        start: u16,
        sequence: bool,
        tag: &str,
    ) -> Result<Option<Edit>> {
        if frames.is_empty() {
            return Ok(None);
        }
        let label = if sequence { BAKE_SEQUENCE } else { RENDER_POSE };
        self.with_label(label, |session| {
            session.apply(|sprite| {
                // Built on a copy, so a failure leaves the sprite as it was.
                let mut next = sprite.clone();
                store(&mut next, frames, start, sequence, tag)?;
                *sprite = next;
                Ok(Some(Region::Document))
            })
        })
    }
}

/// What a bake renders and where it goes.
pub struct BakeRequest<'a> {
    pub model: &'a Model,
    /// The GLB file name.
    pub name: &'a str,
    pub settings: &'a Settings,
    pub sequence: bool,
    /// The studio's current time, for a pose.
    pub time: f64,
    /// Adds to the active sprite instead of a new one.
    pub append: bool,
    /// The active sprite's current frame, for an appended pose.
    pub frame: u16,
}

/// A finished bake.
pub struct Baked {
    /// The new document, unless the bake was added to the active sprite.
    pub output: Option<(String, Session)>,
    /// The first baked frame.
    pub start: u16,
    pub frames: usize,
}

impl Baked {
    pub fn status(&self) -> String {
        baked_status(self.frames)
    }
}

/// Renders and stores a bake. `session` is the active document. Returns `None` when the render
/// was cancelled; nothing changes then or on an error.
pub fn bake(
    session: &mut Session,
    request: &BakeRequest,
    canceled: &dyn Fn() -> bool,
) -> Result<Option<Baked>> {
    let settings = request.settings;
    if request.append {
        let appended = if request.sequence {
            settings
                .timing
                .samples(settings.width, settings.height)
                .map_err(issue)?
                .len()
        } else {
            0
        };
        check_destination(session.sprite(), settings, appended)?;
    }
    let frames = match render_bake(
        request.model,
        settings,
        request.sequence,
        request.time,
        canceled,
    ) {
        Ok(frames) => frames,
        Err(e) if e.id == issue::CANCELED => return Ok(None),
        Err(e) => return Err(issue(e)),
    };
    let tag = tag_name(request.model, settings);
    let (start, output) = if request.append {
        let start = if request.sequence {
            session.sprite().frames().len() as u16
        } else {
            request.frame
        };
        session.commit_baked_output(&frames, start, request.sequence, &tag)?;
        (start, None)
    } else {
        let sprite = output_sprite(session.sprite(), settings)?;
        let mut output = Session::new(Project::new(sprite));
        output.commit_baked_output(&frames, 0, request.sequence, &tag)?;
        (0, Some((output_name(request.name), output)))
    };
    Ok(Some(Baked {
        output,
        start,
        frames: frames.len(),
    }))
}
