// SPDX-License-Identifier: GPL-2.0-only

use crate::{Command, Point, Position, Tool, ToolContext};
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

    fn press(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        let (Ok(x), Ok(y)) = (u16::try_from(at.0), u16::try_from(at.1)) else {
            return Vec::new();
        };
        let at = (x, y);
        let color = match context.rendered {
            Some(image) => image
                .pixel(at.0, at.1)
                .and_then(|pixel| pixel.try_into().ok()),
            None => sample(context.sprite, context.frame, at),
        };
        color.map(Command::Pick).into_iter().collect()
    }

    fn drag(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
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
    let pixel = sprite
        .render_region_with_reference(frame, None, false, area, true)
        .ok()?;
    pixel.pixel(0, 0)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_core::{BlendMode, Cel, CelData, Depth, Image, Layer, LayerFlag, PaletteEntry};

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
        let bottom_layer = sprite.layer_id_at(0).unwrap();
        let mut top = Layer::image("Top");
        top.set_opacity(128);
        top.set_blend(BlendMode::Multiply);
        let top_layer = sprite.add_layer(top, 0).unwrap();
        let mut hidden = Layer::image("Hidden");
        hidden.set_visible(false);
        let hidden_layer = sprite.add_layer(hidden, 0).unwrap();
        let mut bottom = filled(4, 3, Depth::Rgba, 0);
        for x in 0..4 {
            bottom.set_pixel(x, 1, &[200, 40, 10, 255]);
        }
        let mut cel = Cel::image(bottom);
        cel.x = -1;
        cel.y = 1;
        sprite.set_cel(0, bottom_layer, cel).unwrap();
        let mut cel = Cel::image(filled(3, 3, Depth::Rgba, 180));
        cel.x = 2;
        cel.y = 2;
        cel.opacity = 200;
        sprite.set_cel(0, top_layer, cel).unwrap();
        sprite
            .set_cel(0, hidden_layer, Cel::image(filled(6, 5, Depth::Rgba, 255)))
            .unwrap();
        let linked = sprite.append_frame(100).unwrap();
        let mut link = sprite.cel(0, top_layer).unwrap().clone();
        link.x = 0;
        link.data = CelData::Link(0);
        sprite.set_cel(linked, top_layer, link).unwrap();
        assert_matches_render(&sprite, 0);
        assert_matches_render(&sprite, 1);
        assert_eq!(sample(&sprite, 0, (6, 0)), None);
    }

    #[test]
    fn hidden_layers_keep_their_cels_without_affecting_samples() {
        let mut sprite = Sprite::from_image(filled(2, 2, Depth::Rgba, 255)).unwrap();
        let mut hidden = Layer::image("Hidden");
        hidden.set_visible(false);
        let layer = sprite.add_layer(hidden, 0).unwrap();
        sprite
            .set_cel(0, layer, Cel::image(filled(2, 2, Depth::Rgba, 128)))
            .unwrap();
        assert_matches_render(&sprite, 0);
        assert_eq!(sample(&sprite, 0, (0, 0)), Some([255; 4]));

        sprite.set_layer_visible(layer, true).unwrap();
        assert_matches_render(&sprite, 0);
        assert_ne!(sample(&sprite, 0, (0, 0)), Some([255; 4]));
    }

    #[test]
    fn indexed_samples_use_the_frame_palette_and_background() {
        let mut sprite = Sprite::blank(4, 4, Depth::Indexed).unwrap();
        let background = sprite.layer_id_at(0).unwrap();
        sprite
            .edit_layer(background, |layer| {
                layer.set_flag(LayerFlag::Background, true)
            })
            .unwrap();
        let top_layer = sprite.add_layer(Layer::image("Top"), 0).unwrap();
        let entry = |color| PaletteEntry { color, name: None };
        sprite.palettes.insert(
            0,
            vec![
                entry([1, 2, 3, 255]),
                entry([9, 8, 7, 255]),
                entry([5, 5, 5, 255]),
            ],
        );
        sprite
            .set_cel(0, background, Cel::image(filled(4, 4, Depth::Indexed, 0)))
            .unwrap();
        let mut cel = Cel::image(filled(2, 2, Depth::Indexed, 2));
        cel.x = 1;
        cel.y = 1;
        sprite.set_cel(0, top_layer, cel).unwrap();
        assert_matches_render(&sprite, 0);
    }
}
