// SPDX-License-Identifier: GPL-2.0-only

use crate::{Command, Point, Tool, ToolContext};
use pixelee_core::{CelData, Rgba, Sprite};
use std::collections::BTreeMap;

/// Picks the composited color under the pointer.
pub struct Picker;

impl Tool for Picker {
    fn id(&self) -> &'static str {
        "eyedropper"
    }

    fn label(&self) -> &'static str {
        "Eyedropper"
    }

    fn key(&self) -> char {
        'i'
    }

    fn edits(&self) -> bool {
        false
    }

    fn press(&mut self, context: &ToolContext, at: Point) -> Vec<Command> {
        sample(context.sprite, context.frame, at)
            .map(Command::Pick)
            .into_iter()
            .collect()
    }

    fn drag(&mut self, context: &ToolContext, at: Point) -> Vec<Command> {
        self.press(context, at)
    }
}

/// The color that `Sprite::render` shows at one pixel. It composites a 1 × 1
/// copy of the cels under the pixel, so its cost does not grow with the canvas.
pub fn sample(sprite: &Sprite, frame: u16, (x, y): Point) -> Option<Rgba> {
    if x >= sprite.width || y >= sprite.height {
        return None;
    }
    let source = sprite.frames.get(usize::from(frame))?;
    let mut probe = Sprite::blank(1, 1, sprite.depth).ok()?;
    probe.transparent = sprite.transparent;
    probe.layer_opacity_valid = sprite.layer_opacity_valid;
    probe.layers.clone_from(&sprite.layers);
    probe.palettes = BTreeMap::from([(0, sprite.palette(frame).to_vec())]);
    probe.frames[0].duration = source.duration;
    let visible = sprite.visible_layers(None, false);
    for (&index, cel) in &source.cels {
        let layer = sprite.layers.get(usize::from(index))?;
        if layer.group || !visible[usize::from(index)] {
            continue;
        }
        let image = sprite.image(frame, index)?;
        let dx = i32::from(x) - i32::from(cel.x);
        let dy = i32::from(y) - i32::from(cel.y);
        if !(0..i32::from(image.width())).contains(&dx)
            || !(0..i32::from(image.height())).contains(&dy)
        {
            continue;
        }
        let mut cel = cel.clone();
        // Image sides are at most 16,384 pixels, so the offsets fit.
        cel.x = -dx as i16;
        cel.y = -dy as i16;
        cel.data = CelData::Pixels(image.clone());
        probe.frames[0].cels.insert(index, cel);
    }
    let pixel = probe.render(0, None, false).ok()?;
    pixel.pixel(0, 0)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_core::{Cel, Depth, Frame, Image, Layer, PaletteEntry};

    fn assert_matches_render(sprite: &Sprite, frame: u16) {
        let render = sprite.render(frame, None, false).unwrap();
        for y in 0..sprite.height {
            for x in 0..sprite.width {
                let expected: Rgba = render.pixel(x, y).unwrap().try_into().unwrap();
                assert_eq!(sample(sprite, frame, (x, y)), Some(expected), "({x}, {y})");
            }
        }
    }

    fn filled(w: u16, h: u16, depth: Depth, value: u8) -> Image {
        Image::blank(w, h, depth, value).unwrap()
    }

    #[test]
    fn samples_match_the_full_render() {
        let mut sprite = Sprite::blank(6, 5, Depth::Rgba).unwrap();
        sprite.layers.push(Layer::image("Top"));
        sprite.layers.push(Layer::image("Hidden"));
        sprite.layers[1].opacity = 128;
        sprite.layers[1].blend = 1;
        sprite.layers[2].set_visible(false);
        let mut bottom = filled(4, 3, Depth::Rgba, 0);
        for x in 0..4 {
            bottom.set_pixel(x, 1, &[200, 40, 10, 255]);
        }
        let mut cel = Cel::image(bottom);
        cel.x = -1;
        cel.y = 1;
        sprite.frames[0].cels.insert(0, cel);
        let mut cel = Cel::image(filled(3, 3, Depth::Rgba, 180));
        cel.x = 2;
        cel.y = 2;
        cel.opacity = 200;
        sprite.frames[0].cels.insert(1, cel);
        sprite.frames[0]
            .cels
            .insert(2, Cel::image(filled(6, 5, Depth::Rgba, 255)));
        let mut linked = Frame::default();
        let mut link = sprite.frames[0].cels[&1].clone();
        link.x = 0;
        link.data = CelData::Link(0);
        linked.cels.insert(1, link);
        sprite.frames.push(linked);
        assert_matches_render(&sprite, 0);
        assert_matches_render(&sprite, 1);
        assert_eq!(sample(&sprite, 0, (6, 0)), None);
    }

    #[test]
    fn samples_ignore_missing_links_on_hidden_layers() {
        let mut sprite = Sprite::from_image(filled(2, 2, Depth::Rgba, 255)).unwrap();
        let mut hidden = Layer::image("Hidden");
        hidden.set_visible(false);
        sprite.layers.push(hidden);
        let mut cel = sprite.frames[0].cels[&0].clone();
        cel.data = CelData::Link(10);
        sprite.frames[0].cels.insert(1, cel);
        assert_matches_render(&sprite, 0);

        sprite.layers[1].set_visible(true);
        assert!(sprite.render(0, None, false).is_err());
        assert_eq!(sample(&sprite, 0, (0, 0)), None);
    }

    #[test]
    fn indexed_samples_use_the_frame_palette_and_background() {
        let mut sprite = Sprite::blank(4, 4, Depth::Indexed).unwrap();
        sprite.layers[0].flags |= 8;
        sprite.layers.push(Layer::image("Top"));
        let entry = |color| PaletteEntry { color, name: None };
        sprite.palettes.insert(
            0,
            vec![
                entry([1, 2, 3, 255]),
                entry([9, 8, 7, 255]),
                entry([5, 5, 5, 255]),
            ],
        );
        sprite.frames[0]
            .cels
            .insert(0, Cel::image(filled(4, 4, Depth::Indexed, 0)));
        let mut cel = Cel::image(filled(2, 2, Depth::Indexed, 2));
        cel.x = 1;
        cel.y = 1;
        sprite.frames[0].cels.insert(1, cel);
        assert_matches_render(&sprite, 0);
    }
}
