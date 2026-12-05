// SPDX-License-Identifier: GPL-2.0-only

use crate::{Command, Point, Tool, ToolContext};
use pixelee_core::{Rect, Rgba, Sprite};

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
        let color = match context.rendered {
            Some(image) => image
                .pixel(at.0, at.1)
                .and_then(|pixel| pixel.try_into().ok()),
            None => sample(context.sprite, context.frame, at),
        };
        color.map(Command::Pick).into_iter().collect()
    }

    fn drag(&mut self, context: &ToolContext, at: Point) -> Vec<Command> {
        self.press(context, at)
    }
}

/// Composites one pixel when there is no cached frame to sample.
pub fn sample(sprite: &Sprite, frame: u16, (x, y): Point) -> Option<Rgba> {
    let area = Rect {
        x: x.into(),
        y: y.into(),
        w: 1,
        h: 1,
    };
    let pixel = sprite.render_region(frame, None, false, area).ok()?;
    pixel.pixel(0, 0)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_core::{Cel, CelData, Depth, Frame, Image, Layer, PaletteEntry};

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
