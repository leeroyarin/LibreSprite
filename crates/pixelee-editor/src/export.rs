// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{Cel, Depth, LayerId, Rect, Sprite};

/// Composites frames for a single animated file without changing the source.
pub fn flatten_animation(
    source: &Sprite,
    frames: impl IntoIterator<Item = u16>,
    layer: Option<LayerId>,
    area: Rect,
    size: (u16, u16),
    ignore_empty: bool,
) -> pixelee_codecs::Result<Sprite> {
    use pixelee_codecs::{Error, MAX_FILE_BYTES};
    let (width, height) = size;
    let mut output = Sprite::blank(width, height, Depth::Rgba)?;
    let output_layer = output.layers()[0].id();
    let mut first = true;
    let bytes_per_frame = usize::from(width) * usize::from(height) * 4;
    let max_frames = (MAX_FILE_BYTES / bytes_per_frame).min(usize::from(u16::MAX));
    if max_frames == 0 {
        return Err(Error::Invalid(
            "Export frame exceeds the animation memory limit",
        ));
    }

    for frame in frames {
        let duration = source
            .frame(frame)
            .ok_or(Error::Invalid("Missing export frame"))?
            .duration();
        let mut image = source.render_region(frame, layer, false, area)?;
        if (image.width(), image.height()) != size {
            image = image.resize(width, height)?;
        }
        if ignore_empty && image.bounds_where(|pixel| pixel[3] != 0).is_none() {
            continue;
        }

        let index = if first {
            output.set_frame_duration(0, duration)?;
            first = false;
            0
        } else {
            if output.frames().len() >= max_frames {
                return Err(Error::Invalid(
                    "Export animation exceeds the memory or frame limit",
                ));
            }
            output.append_frame(duration)?
        };
        output.set_cel(index, output_layer, Cel::image(image))?;
    }
    if first {
        return Err(Error::Invalid("There are no frames to export"));
    }
    output.set_color_profile(source.color_profile().cloned());
    Ok(output)
}
