// SPDX-License-Identifier: GPL-2.0-only

use crate::{Error, Image, Layer, LayerId, Rect, Result, Sprite};

/// The frames that can use a preview image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreviewScope {
    /// A Smart Object preview belongs to one frame and is hidden in onion skin.
    Frame,
    /// A raster preview follows other cels sharing the same linked pixel data.
    Linked,
}

/// Whether to show temporary frame-only pixels in this render.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreviewPass {
    Canvas,
    OnionSkin,
}

/// Temporary cel images for one immutable sprite view.
pub struct RenderPreviews<'a> {
    sprite: &'a Sprite,
    entries: Vec<Preview<'a>>,
}

struct Preview<'a> {
    layer: LayerId,
    frame: u16,
    source: &'a Image,
    image: Image,
    position: (i32, i32),
    scope: PreviewScope,
}

impl<'a> RenderPreviews<'a> {
    pub fn new(sprite: &'a Sprite) -> Self {
        Self {
            sprite,
            entries: Vec::new(),
        }
    }

    /// Replaces a cel for rendering at a position in canvas pixels.
    pub fn set(
        &mut self,
        layer: &'a Layer,
        frame: u16,
        image: Image,
        position: (i32, i32),
        scope: PreviewScope,
    ) -> Result<()> {
        let id = self
            .layer_id(layer)
            .filter(|_| !layer.is_group())
            .ok_or(Error::Invalid(
                "preview needs an image layer in this sprite",
            ))?;
        let source = self
            .sprite
            .image(frame, id)
            .ok_or(Error::Invalid("preview needs an existing image cel"))?;
        let preview = Preview {
            layer: id,
            frame,
            source,
            image,
            position,
            scope,
        };
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.is_at(id, frame)) {
            *entry = preview;
        } else {
            self.entries.push(preview);
        }
        Ok(())
    }

    fn layer_id(&self, layer: &Layer) -> Option<LayerId> {
        let id = layer.id();
        self.sprite
            .layer(id)
            .filter(|&candidate| std::ptr::eq(candidate, layer))
            .map(|_| id)
    }

    pub fn remove(&mut self, layer: &Layer, frame: u16) -> bool {
        let Some(id) = self.layer_id(layer) else {
            return false;
        };
        let Some(index) = self.entries.iter().position(|entry| entry.is_at(id, frame)) else {
            return false;
        };
        self.entries.remove(index);
        true
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn render(
        &self,
        frame: u16,
        layer: Option<LayerId>,
        show_all: bool,
        pass: PreviewPass,
    ) -> Result<Image> {
        self.render_region(frame, layer, show_all, self.sprite.canvas_bounds(), pass)
    }

    pub fn render_region(
        &self,
        frame: u16,
        layer: Option<LayerId>,
        show_all: bool,
        area: Rect,
        pass: PreviewPass,
    ) -> Result<Image> {
        self.sprite.composite_region(
            frame,
            layer,
            show_all,
            area,
            Some((self, pass)),
            pass == PreviewPass::Canvas,
        )
    }

    pub(super) fn cel(
        &self,
        layer: LayerId,
        frame: u16,
        source: &Image,
        pass: PreviewPass,
    ) -> Option<(&Image, (i32, i32))> {
        let mut linked = None;
        for preview in &self.entries {
            if preview.layer != layer {
                continue;
            }
            if preview.frame == frame
                && (pass == PreviewPass::Canvas || preview.scope == PreviewScope::Linked)
            {
                return Some((&preview.image, preview.position));
            }
            if preview.scope == PreviewScope::Linked && std::ptr::eq(preview.source, source) {
                linked = linked.or(Some((&preview.image, preview.position)));
            }
        }
        linked
    }
}

impl Preview<'_> {
    fn is_at(&self, layer: LayerId, frame: u16) -> bool {
        self.layer == layer && self.frame == frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlendMode, Cel, CelData, Depth, Frame, PaletteEntry, Rgba};

    const RED: Rgba = [240, 20, 12, 255];
    const GREEN: Rgba = [20, 235, 10, 255];
    const BLUE: Rgba = [6, 15, 250, 240];

    fn image(color: Rgba) -> Image {
        Image::from_bytes(2, 2, Depth::Rgba, color.repeat(4)).unwrap()
    }

    fn placed(color: Rgba, x: i16, y: i16) -> Cel {
        let mut cel = Cel::image(image(color));
        cel.x = x;
        cel.y = y;
        cel
    }

    fn pixel(rendered: &Image, x: u16, y: u16) -> Rgba {
        rendered.pixel(x, y).unwrap().try_into().unwrap()
    }

    fn linked_sprite() -> Sprite {
        let mut sprite = Sprite::blank(8, 8, Depth::Rgba).unwrap();
        sprite.frames.resize_with(3, Frame::default);
        sprite.frames[0]
            .cels
            .insert(sprite.layers[0].id(), placed(RED, 1, 1));
        for frame in 1..3 {
            let mut linked = sprite.frames[0].cels[&sprite.layers[0].id()].clone();
            linked.x += frame as i16;
            linked.data = CelData::Link((frame - 1) as u16);
            sprite.frames[frame]
                .cels
                .insert(sprite.layers[0].id(), linked);
        }
        sprite
    }

    #[test]
    fn overlay_multiple_layers_keep_draw_order() {
        let mut sprite = Sprite::blank(8, 8, Depth::Rgba).unwrap();
        let top = sprite.add_image_layer().unwrap();
        sprite
            .edit_layer(top, |layer| {
                layer.set_blend(BlendMode::Multiply);
                layer.set_opacity(186);
            })
            .unwrap();
        sprite.frames[0]
            .cels
            .insert(sprite.layers[0].id(), placed(BLUE, 0, 0));
        let mut upper = placed(RED, 5, 5);
        upper.opacity = 170;
        sprite.frames[0].cels.insert(top, upper);
        let mut previews = RenderPreviews::new(&sprite);
        let upper = sprite.layer(top).unwrap();
        // Pick a different insertion order from the layer stacking order.
        previews
            .set(upper, 0, image(BLUE), (3, 2), PreviewScope::Frame)
            .unwrap();
        previews
            .set(
                &sprite.layers[0],
                0,
                image(GREEN),
                (2, 2),
                PreviewScope::Frame,
            )
            .unwrap();
        let mut expected = sprite.clone();
        expected.frames[0]
            .cels
            .insert(sprite.layers[0].id(), placed(GREEN, 2, 2));
        let mut expected_upper = placed(BLUE, 3, 2);
        expected_upper.opacity = 170;
        expected.frames[0].cels.insert(top, expected_upper);
        assert_eq!(
            previews
                .render(0, None, false, PreviewPass::Canvas)
                .unwrap(),
            expected.render(0, None, false).unwrap()
        );

        previews
            .set(upper, 0, image(RED), (3, 2), PreviewScope::Frame)
            .unwrap();
        let mutated = previews
            .render(0, None, false, PreviewPass::Canvas)
            .unwrap();
        assert_eq!(pixel(&mutated, 2, 2), GREEN);
        assert_ne!(mutated, expected.render(0, None, false).unwrap());
    }

    #[test]
    fn overlay_smart_preview_keeps_linked_frames_committed() {
        let sprite = linked_sprite();
        assert!(std::ptr::eq(
            sprite.image(0, sprite.layers[0].id()).unwrap(),
            sprite.image(2, sprite.layers[0].id()).unwrap()
        ));
        let mut previews = RenderPreviews::new(&sprite);
        previews
            .set(
                &sprite.layers[0],
                1,
                image(GREEN),
                (5, 2),
                PreviewScope::Frame,
            )
            .unwrap();
        let changed = previews
            .render(1, None, false, PreviewPass::Canvas)
            .unwrap();
        assert_eq!(pixel(&changed, 5, 2), GREEN);
        assert_eq!(pixel(&changed, 2, 1), [0; 4]);
        for frame in [0, 2] {
            assert_eq!(
                previews
                    .render(frame, None, false, PreviewPass::Canvas)
                    .unwrap(),
                sprite.render(frame, None, false).unwrap()
            );
        }
    }

    #[test]
    fn overlay_normal_preview_preserves_linked_data_behavior() {
        let mut sprite = linked_sprite();
        sprite.frames.push(Frame::default());
        // An independent copy has identical pixels without referencing the linked cel.
        let independent = sprite.frames[0].cels[&sprite.layers[0].id()].clone();
        sprite.frames[3]
            .cels
            .insert(sprite.layers[0].id(), independent);
        let layer = &sprite.layers[0];
        let mut previews = RenderPreviews::new(&sprite);
        previews
            .set(layer, 1, image(GREEN), (5, 5), PreviewScope::Linked)
            .unwrap();
        for frame in [0, 1, 2] {
            for pass in [PreviewPass::Canvas, PreviewPass::OnionSkin] {
                let rendered = previews.render(frame, None, false, pass).unwrap();
                assert_eq!(pixel(&rendered, 5, 5), GREEN);
            }
        }
        assert_eq!(
            previews
                .render(3, None, false, PreviewPass::Canvas)
                .unwrap(),
            sprite.render(3, None, false).unwrap()
        );
        previews
            .set(layer, 2, image(RED), (4, 1), PreviewScope::Linked)
            .unwrap();
        let exact = previews
            .render(2, None, false, PreviewPass::Canvas)
            .unwrap();
        assert_eq!(pixel(&exact, 4, 1), RED);
        assert_eq!(pixel(&exact, 5, 5), [0; 4]);
    }

    #[test]
    fn overlay_smart_previews_stay_out_of_onion_skin() {
        let mut sprite = linked_sprite();
        let top = sprite.add_image_layer().unwrap();
        for frame in &mut sprite.frames {
            frame.cels.insert(top, placed(RED, 0, 5));
        }
        let mut previews = RenderPreviews::new(&sprite);
        for frame in 0..2 {
            previews
                .set(
                    &sprite.layers[0],
                    frame,
                    image(GREEN),
                    (4, 2),
                    PreviewScope::Frame,
                )
                .unwrap();
            previews
                .set(
                    sprite.layer(top).unwrap(),
                    frame,
                    image(GREEN),
                    (2, 5),
                    PreviewScope::Frame,
                )
                .unwrap();
        }
        for frame in 0..2 {
            let canvas = previews
                .render(frame, None, false, PreviewPass::Canvas)
                .unwrap();
            assert_eq!(pixel(&canvas, 4, 2), GREEN);
            assert_eq!(pixel(&canvas, 2, 5), GREEN);
            assert_eq!(
                previews
                    .render(frame, None, false, PreviewPass::OnionSkin)
                    .unwrap(),
                sprite.render(frame, None, false).unwrap()
            );
        }
    }

    #[test]
    fn overlay_groups_follow_visibility_and_keep_onion_committed() {
        let mut sprite = Sprite::blank(8, 8, Depth::Rgba).unwrap();
        let old = sprite.layers()[0].id();
        sprite.remove_layer(old).unwrap();
        sprite.add_layer(Layer::group("Parent"), 0).unwrap();
        let mut subgroup = Layer::group("Hidden");
        subgroup.set_visible(false);
        sprite.add_layer(subgroup, 1).unwrap();
        let child = sprite.add_layer(Layer::image("Child"), 2).unwrap();
        sprite.frames[0].cels.insert(child, placed(RED, 1, 1));
        let mut previews = RenderPreviews::new(&sprite);
        previews
            .set(
                sprite.layer(child).unwrap(),
                0,
                image(GREEN),
                (4, 4),
                PreviewScope::Frame,
            )
            .unwrap();

        for (selected, show_all, point) in [
            (None, false, [0; 4]),
            (None, true, GREEN),
            (Some(child), false, GREEN),
        ] {
            let canvas = previews
                .render(0, selected, show_all, PreviewPass::Canvas)
                .unwrap();
            assert_eq!(pixel(&canvas, 4, 4), point);
            let onion = previews
                .render(0, selected, show_all, PreviewPass::OnionSkin)
                .unwrap();
            assert_eq!(onion, sprite.render(0, selected, show_all).unwrap());
        }
    }

    #[test]
    fn overlay_region_matches_full_preview_and_erases_old_position() {
        let area = Rect {
            x: 0,
            y: 30,
            w: 37,
            h: 36,
        };
        for native in [&RED[..], &[180, 255], &[1]] {
            let depth = match native.len() {
                4 => Depth::Rgba,
                2 => Depth::Grayscale,
                _ => Depth::Indexed,
            };
            let mut sprite = Sprite::blank(80, 70, depth).unwrap();
            sprite.palettes.insert(
                0,
                vec![
                    PaletteEntry {
                        color: [0; 4],
                        name: None,
                    },
                    PaletteEntry {
                        color: RED,
                        name: None,
                    },
                ],
            );
            let mut original =
                Cel::image(Image::from_bytes(4, 4, depth, native.repeat(16)).unwrap());
            original.x = 32;
            original.y = 34;
            sprite.frames[0]
                .cels
                .insert(sprite.layers[0].id(), original);
            let mut previews = RenderPreviews::new(&sprite);
            let moved = Image::from_bytes(4, 4, depth, native.repeat(16)).unwrap();
            previews
                .set(&sprite.layers[0], 0, moved, (-2, 33), PreviewScope::Frame)
                .unwrap();
            let entire = previews
                .render(0, None, false, PreviewPass::Canvas)
                .unwrap();
            let region = previews
                .render_region(0, None, false, area, PreviewPass::Canvas)
                .unwrap();

            assert_eq!(region, entire.crop(area, 0).unwrap());
            assert_eq!(pixel(&region, 32, 4), [0; 4]);
            assert_ne!(pixel(&region, 0, 3), [0; 4]);
            assert_ne!(
                pixel(&sprite.render(0, None, false).unwrap(), 32, 34),
                [0; 4]
            );
        }
    }

    #[test]
    fn overlay_removal_restores_committed_render_without_mutation() {
        let mut sprite = linked_sprite();
        sprite.add_layer(Layer::group("Group"), 0).unwrap();
        let baseline = sprite.clone();
        let layer = &sprite.layers[0];
        let mut previews = RenderPreviews::new(&sprite);
        let foreign = layer.clone();
        assert!(
            previews
                .set(&foreign, 0, image(GREEN), (0, 0), PreviewScope::Frame)
                .is_err()
        );
        assert!(
            previews
                .set(
                    &sprite.layers[1],
                    0,
                    image(GREEN),
                    (0, 0),
                    PreviewScope::Frame
                )
                .is_err()
        );
        assert!(
            previews
                .set(layer, 6, image(GREEN), (0, 0), PreviewScope::Frame)
                .is_err()
        );

        previews
            .set(
                layer,
                0,
                image(GREEN),
                (i32::MIN, i32::MAX),
                PreviewScope::Frame,
            )
            .unwrap();
        assert_eq!(
            pixel(
                &previews
                    .render(0, None, false, PreviewPass::Canvas)
                    .unwrap(),
                1,
                1
            ),
            [0; 4]
        );
        previews
            .set(layer, 1, image(BLUE), (4, 4), PreviewScope::Frame)
            .unwrap();
        assert!(previews.remove(layer, 0));
        assert!(!previews.remove(layer, 0));
        assert_eq!(
            previews
                .render(0, None, false, PreviewPass::Canvas)
                .unwrap(),
            baseline.render(0, None, false).unwrap()
        );
        assert_ne!(
            previews
                .render(1, None, false, PreviewPass::Canvas)
                .unwrap(),
            baseline.render(1, None, false).unwrap()
        );
        previews.clear();
        assert_eq!(
            previews
                .render(1, None, false, PreviewPass::Canvas)
                .unwrap(),
            baseline.render(1, None, false).unwrap()
        );
        assert_eq!(sprite, baseline);
        assert!(std::ptr::eq(
            sprite.image(0, sprite.layers[0].id()).unwrap(),
            sprite.image(2, sprite.layers[0].id()).unwrap()
        ));
    }
}
