// SPDX-License-Identifier: GPL-2.0-only

//! Auto-align: after a stroke, nudge the stroked view so its drawing lines up with the reference
//! views, Front for width and height and Top for depth.

use pixelee_codecs::Result;
use pixelee_core::{Cel, CelData, Depth, Image, Sprite};
use pixelee_model3d::{Axis, Face, UvCoord};

use super::ghost::{Occupancy, face_occupancy, is_linked_lower};
use super::lookup::object_layers;
use super::sheets::object_rects;

/// The largest offset the limit can allow.
pub const ALIGN_LIMIT_MAX: i32 = 16;

/// The auto-align preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlignSettings {
    pub enabled: bool,
    /// The largest offset, in pixels, that is fixed; clamped to 0..=[`ALIGN_LIMIT_MAX`].
    pub limit: i32,
}

impl Default for AlignSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            limit: 4,
        }
    }
}

impl AlignSettings {
    pub fn clamped_limit(&self) -> i32 {
        self.limit.clamp(0, ALIGN_LIMIT_MAX)
    }
}

/// What auto-align does for one stroked face: the shift in view pixels (`du` right, `dv` down)
/// and the texts for the tip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlignPlan {
    pub face: Face,
    pub du: i32,
    pub dv: i32,
    /// One entry per shifted axis, such as `+2 px depth`.
    pub shifted: Vec<String>,
    /// Readouts for axes left as drawn.
    pub notes: Vec<String>,
}

impl AlignPlan {
    fn new(face: Face) -> Self {
        Self {
            face,
            du: 0,
            dv: 0,
            shifted: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// Whether the plan moves anything.
    pub fn shifts(&self) -> bool {
        self.du != 0 || self.dv != 0
    }

    /// The undo label of the shift, such as `Align Right View`.
    pub fn label(&self) -> String {
        format!("Align {} View", self.face.display_name())
    }

    /// The tip text: the shifts, then each note after ` | `. Empty when there is nothing to say.
    pub fn summary(&self) -> String {
        let mut text = String::new();
        if !self.shifted.is_empty() {
            text = format!(
                "{} view aligned {}",
                self.face.display_name(),
                self.shifted.join(", ")
            );
        }
        for note in &self.notes {
            if !text.is_empty() {
                text.push_str(" | ");
            }
            text.push_str(note);
        }
        text
    }

    /// How long the tip stays: longer when it has readouts.
    pub fn tip_millis(&self) -> u32 {
        if self.notes.is_empty() { 2500 } else { 5000 }
    }
}

fn axis_name(axis: Axis) -> &'static str {
    match axis {
        Axis::X => "width",
        Axis::Y => "height",
        Axis::Z => "depth",
    }
}

fn reference(axis: Axis) -> Face {
    match axis {
        Axis::Z => Face::Top,
        Axis::X | Axis::Y => Face::Front,
    }
}

/// A face's drawn span along a model axis.
struct Extent {
    /// The face's size along the axis.
    size: usize,
    /// First to last content index, holes included.
    len: usize,
    /// The low end in model index space.
    first: i64,
    /// -1 when the face runs against the axis.
    sign: i64,
}

fn extent(occupancy: &Occupancy, face: Face, axis: Axis) -> Option<Extent> {
    let map = face.axes().into_iter().find(|map| map.axis == axis)?;
    let flags = match map.along {
        UvCoord::U => &occupancy.cols[face.index()],
        UvCoord::V => &occupancy.rows[face.index()],
    };
    let lo = flags.iter().position(|flag| *flag)?;
    let hi = flags.iter().rposition(|flag| *flag)?;
    let size = flags.len();
    let first = if map.flipped { size - 1 - hi } else { lo };
    Some(Extent {
        size,
        len: hi - lo + 1,
        first: first as i64,
        sign: if map.flipped { -1 } else { 1 },
    })
}

/// Plans auto-align for a stroke in `face` of the object `key` on `frame`.
///
/// Each of the face's two axes is compared with its reference view, Front for X and Y and Top
/// for Z. Equal spans on equal face sizes offset by at most `limit` pixels are shifted to line
/// up; other differences give a readout. A stroke in the reference view moves nothing and
/// reports how the other views differ. The lower face of a linked column is never aligned.
pub fn plan_align(
    sprite: &Sprite,
    key: &str,
    frame: u16,
    face: Face,
    linked: [bool; 3],
    limit: i32,
) -> AlignPlan {
    let mut plan = AlignPlan::new(face);
    let Some(occupancy) = face_occupancy(sprite, key, [frame; 6]) else {
        return plan;
    };
    if is_linked_lower(face, linked) {
        return plan;
    }
    let limit = i64::from(limit.clamp(0, ALIGN_LIMIT_MAX));
    let name = face.display_name();
    for map in face.axes() {
        let axis = map.axis;
        let word = axis_name(axis);
        let reference_face = reference(axis);
        let reference_name = reference_face.display_name();
        let Some(r) = extent(&occupancy, reference_face, axis) else {
            continue;
        };
        if face == reference_face {
            // The reference matches itself, so it adds no note.
            for other in Face::ALL {
                if is_linked_lower(other, linked) {
                    continue;
                }
                let Some(g) = extent(&occupancy, other, axis) else {
                    continue;
                };
                let other_name = other.display_name();
                if g.len != r.len {
                    plan.notes.push(format!(
                        "{other_name}: {word} {} px, {reference_name} says {} px",
                        g.len, r.len
                    ));
                } else if g.size == r.size && g.first != r.first {
                    let offset = (g.first - r.first) * g.sign;
                    plan.notes.push(format!(
                        "{other_name}: {word} offset {offset:+} px from {reference_name}"
                    ));
                }
            }
            continue;
        }
        let Some(v) = extent(&occupancy, face, axis) else {
            continue;
        };
        if v.len != r.len {
            plan.notes.push(format!(
                "{name}: {word} {} px, {reference_name} says {} px",
                v.len, r.len
            ));
            continue;
        }
        if v.size != r.size {
            plan.notes.push(format!(
                "{name}: {word} not aligned, the face is {} px and {reference_name} is {} px",
                v.size, r.size
            ));
            continue;
        }
        let delta = r.first - v.first;
        if delta == 0 {
            continue;
        }
        let px = delta * v.sign;
        if delta.abs() > limit {
            plan.notes.push(format!(
                "{name}: {word} offset {:+} px from {reference_name} (over the {limit} px auto-align limit, left as drawn)",
                -px
            ));
            continue;
        }
        // Offsets are at most 16, so they fit.
        match map.along {
            UvCoord::U => plan.du += px as i32,
            UvCoord::V => plan.dv += px as i32,
        }
        plan.shifted.push(format!("{px:+} px {word}"));
    }
    plan
}

/// The bytes of an empty pixel in `sprite`'s colour mode.
fn empty_pixel(sprite: &Sprite, depth: Depth) -> Vec<u8> {
    match depth {
        Depth::Indexed => vec![sprite.transparent],
        Depth::Grayscale => vec![0; 2],
        Depth::Rgba => vec![0; 4],
    }
}

/// Moves `face` of the object `key` on `frame` by (`du`, `dv`) view pixels on its Base, Texture
/// and Depth sheets. Pixels pushed past the face edge are lost; vacated Base and Texture pixels
/// are empty, and vacated Depth pixels repeat the face's edge. Pixels outside the face stay. When
/// the face is the upper face of a linked column, its lower face is rewritten as its mirror:
/// Down flipped vertically, Back and Left flipped horizontally. A cel that does not cover the
/// faces grows to the canvas; a missing cel is skipped.
pub(crate) fn shift_face(
    sprite: &mut Sprite,
    key: &str,
    frame: u16,
    face: Face,
    (du, dv): (i32, i32),
    linked: [bool; 3],
) -> Result<()> {
    let layers = object_layers(sprite, key);
    let rects = object_rects(sprite, key);
    let rect = rects[face.index()];
    let column = face.index() / 2;
    let partner =
        (face.index().is_multiple_of(2) && linked[column]).then(|| rects[face.index() + 1]);
    let flip_v = column == 0;
    for (layer, replicate) in [
        (layers.base, false),
        (layers.texture, false),
        (layers.depth, true),
    ] {
        let Some(layer) = layer else {
            continue;
        };
        let Some(cel) = sprite.cel(frame, layer).cloned() else {
            continue;
        };
        let CelData::Pixels(image) = &cel.data else {
            continue;
        };
        let empty = empty_pixel(sprite, image.depth());
        let covers = |r: pixelee_core::Rect| {
            let (x, y) = (i32::from(cel.x), i32::from(cel.y));
            r.x >= x
                && r.y >= y
                && r.x + i32::from(r.w) <= x + i32::from(image.width())
                && r.y + i32::from(r.h) <= y + i32::from(image.height())
        };
        let (mut working, ox, oy) = if covers(rect) && partner.is_none_or(covers) {
            (image.clone(), i32::from(cel.x), i32::from(cel.y))
        } else {
            let fill = if image.depth() == Depth::Indexed {
                sprite.transparent
            } else {
                0
            };
            let mut grown = Image::blank(sprite.width, sprite.height, image.depth(), fill)?;
            grown.blit(image, i32::from(cel.x), i32::from(cel.y))?;
            (grown, 0, 0)
        };
        let source = working.clone();
        let read = |image: &Image, x: i32, y: i32| -> Vec<u8> {
            match (u16::try_from(x), u16::try_from(y)) {
                (Ok(x), Ok(y)) => image
                    .pixel(x, y)
                    .map_or_else(|| empty.clone(), <[u8]>::to_vec),
                _ => empty.clone(),
            }
        };
        let (w, h) = (i32::from(rect.w), i32::from(rect.h));
        for v in 0..h {
            for u in 0..w {
                let (mut su, mut sv) = (u - du, v - dv);
                if replicate {
                    su = su.clamp(0, w - 1);
                    sv = sv.clamp(0, h - 1);
                }
                let pixel = if (0..w).contains(&su) && (0..h).contains(&sv) {
                    read(&source, rect.x - ox + su, rect.y - oy + sv)
                } else {
                    empty.clone()
                };
                set(&mut working, rect.x - ox + u, rect.y - oy + v, &pixel);
            }
        }
        if let Some(mirror) = partner {
            let cw = i32::from(rect.w.min(mirror.w));
            let ch = i32::from(rect.h.min(mirror.h));
            for v in 0..ch {
                for u in 0..cw {
                    let (fu, fv) = if flip_v {
                        (u, h - 1 - v)
                    } else {
                        (w - 1 - u, v)
                    };
                    let pixel = read(&working, rect.x - ox + fu, rect.y - oy + fv);
                    set(&mut working, mirror.x - ox + u, mirror.y - oy + v, &pixel);
                }
            }
        }
        let moved = Cel {
            x: ox as i16,
            y: oy as i16,
            data: CelData::Pixels(working),
            ..cel
        };
        sprite.set_cel(frame, layer, moved)?;
    }
    Ok(())
}

fn set(image: &mut Image, x: i32, y: i32, pixel: &[u8]) {
    if let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) {
        image.set_pixel(x, y, pixel);
    }
}
