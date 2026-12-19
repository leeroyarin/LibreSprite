// SPDX-License-Identifier: GPL-2.0-only

use std::path::Path;

use egui::{ComboBox, DragValue, Ui};
use pixelee_codecs::{Error, ExportOptions, JpegOptions, Result, WebpOptions};
use pixelee_core::{LayerId, Rect, Sprite};
use pixelee_editor::Document;

const FORMATS: [(&str, &str); 3] = [("PNG", "png"), ("JPEG", "jpg"), ("WebP", "webp")];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Area {
    #[default]
    Canvas,
    Selection,
    Slice(usize),
}

#[derive(Clone, Copy)]
pub(crate) struct Settings {
    format: usize,
    quality: u8,
    scale: u16,
    pixel_ratio: bool,
    layer: Option<LayerId>,
    area: Area,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            format: 0,
            quality: 90,
            scale: 100,
            pixel_ratio: true,
            layer: None,
            area: Area::Canvas,
        }
    }
}

impl Settings {
    pub(crate) fn extension(self) -> &'static str {
        FORMATS[self.format].1
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, doc: &Document) -> bool {
        let sprite = doc.sprite();
        ui.heading("Export As");
        ui.horizontal(|ui| {
            for (index, (label, _)) in FORMATS.iter().enumerate() {
                ui.selectable_value(&mut self.format, index, *label);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Scale");
            ui.add(DragValue::new(&mut self.scale).range(1..=1600).suffix("%"))
                .on_hover_text("Resize the output with nearest-neighbor sampling.");
            if self.format != 0 {
                ui.label("Quality");
                ui.add(DragValue::new(&mut self.quality).range(1..=100));
            }
        });
        ui.checkbox(&mut self.pixel_ratio, "Apply pixel ratio");
        let layer_name = self
            .layer
            .and_then(|id| sprite.layer(id))
            .map_or("Visible layers", |layer| layer.name());
        ComboBox::from_id_salt("export-as-layer")
            .selected_text(layer_name)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.layer, None, "Visible layers");
                for layer in sprite.layers() {
                    ui.selectable_value(&mut self.layer, Some(layer.id()), layer.name());
                }
            })
            .response
            .on_hover_text("Choose the visible composite, one layer, or a group.");
        ComboBox::from_id_salt("export-as-area")
            .selected_text(match self.area {
                Area::Canvas => "Full canvas",
                Area::Selection => "Selection bounds",
                Area::Slice(index) => sprite
                    .slices()
                    .get(index)
                    .map_or("Missing slice", |slice| slice.name()),
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.area, Area::Canvas, "Full canvas");
                if doc.selection().is_some() {
                    ui.selectable_value(&mut self.area, Area::Selection, "Selection bounds");
                }
                for (index, slice) in sprite.slices().iter().enumerate() {
                    if slice.active_key_at(u32::from(doc.frame())).is_some() {
                        ui.selectable_value(&mut self.area, Area::Slice(index), slice.name());
                    }
                }
            });
        match self.area(doc).and_then(|area| self.size(sprite, area)) {
            Ok((width, height)) => {
                ui.label(format!("{width} × {height} px"));
                true
            }
            Err(error) => {
                ui.colored_label(ui.visuals().warn_fg_color, error.to_string());
                false
            }
        }
    }

    fn area(self, doc: &Document) -> Result<Rect> {
        let sprite = doc.sprite();
        let canvas = Rect {
            x: 0,
            y: 0,
            w: sprite.width,
            h: sprite.height,
        };
        let bounds = match self.area {
            Area::Canvas => return Ok(canvas),
            Area::Selection => {
                let area = doc
                    .selection()
                    .ok_or(Error::Invalid("The selection is empty"))?;
                (
                    i64::from(area.x),
                    i64::from(area.y),
                    i64::from(area.w),
                    i64::from(area.h),
                )
            }
            Area::Slice(index) => {
                let bounds = sprite
                    .slices()
                    .get(index)
                    .and_then(|slice| slice.active_key_at(u32::from(doc.frame())))
                    .ok_or(Error::Invalid("The slice is inactive on this frame"))?
                    .bounds();
                (
                    i64::from(bounds.x()),
                    i64::from(bounds.y()),
                    i64::from(bounds.width()),
                    i64::from(bounds.height()),
                )
            }
        };
        let x = bounds.0.max(0);
        let y = bounds.1.max(0);
        let w = (bounds.0 + bounds.2).min(i64::from(canvas.w)) - x;
        let h = (bounds.1 + bounds.3).min(i64::from(canvas.h)) - y;
        if w <= 0 || h <= 0 {
            return Err(Error::Invalid(
                "The export area does not intersect the canvas",
            ));
        }
        Ok(Rect {
            x: x as i32,
            y: y as i32,
            w: w as u16,
            h: h as u16,
        })
    }

    fn size(self, sprite: &Sprite, area: Rect) -> Result<(u16, u16)> {
        let ratio = if self.pixel_ratio {
            sprite.pixel_ratio().as_array()
        } else {
            [1, 1]
        };
        let scale = |dim, ratio| {
            let value = (u32::from(dim) * u32::from(self.scale) / 100).max(1) * u32::from(ratio);
            u16::try_from(value)
                .ok()
                .filter(|&value| value <= pixelee_core::MAX_IMAGE_DIMENSION)
                .ok_or(Error::Invalid(
                    "The export dimensions exceed the image limit",
                ))
        };
        Ok((scale(area.w, ratio[0])?, scale(area.h, ratio[1])?))
    }

    pub(crate) fn save(self, doc: &Document, path: &Path) -> Result<()> {
        let sprite = doc.sprite();
        let area = self.area(doc)?;
        let (width, height) = self.size(sprite, area)?;
        if self.layer.is_some_and(|id| sprite.layer(id).is_none()) {
            return Err(Error::Invalid("The export layer no longer exists"));
        }
        let options = match self.extension() {
            "jpg" => ExportOptions::Jpeg(JpegOptions {
                quality: self.quality,
            }),
            "webp" => ExportOptions::Webp(WebpOptions {
                lossless: false,
                quality: self.quality,
                ..WebpOptions::default()
            }),
            _ => ExportOptions::None,
        };
        if self.layer.is_none() && self.area == Area::Canvas && self.scale == 100 {
            if !self.pixel_ratio {
                return pixelee_codecs::save_frame_with_options(
                    sprite,
                    doc.frame(),
                    path,
                    &options,
                );
            }
            let output = sprite.export_sprite_with_pixel_ratio(doc.frame(), true)?;
            return pixelee_codecs::save_frame_with_options(&output, 0, path, &options);
        }
        let mut image = sprite.render_region(doc.frame(), self.layer, false, area)?;
        if (image.width(), image.height()) != (width, height) {
            image = image.resize(width, height)?;
        }
        let mut output = Sprite::from_image(image)?;
        output.set_color_profile(sprite.color_profile().cloned());
        if !self.pixel_ratio {
            output.set_pixel_ratio(sprite.pixel_ratio());
        }
        pixelee_codecs::save_frame_with_options(&output, 0, path, &options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_codecs::Project;
    use pixelee_core::{Depth, PixelRatio, Slice, SliceBounds, SliceKey};

    #[test]
    fn export_as_crops_a_named_slice_and_scales_only_the_chosen_layer() {
        let mut sprite = Sprite::blank(8, 6, Depth::Rgba).unwrap();
        let lower = sprite.layers()[0].id();
        let upper = sprite.add_image_layer().unwrap();
        let red = [255, 0, 0, 255];
        let blue = [0, 0, 255, 255];
        sprite.paint_native(0, lower, &[((2, 1), red)]).unwrap();
        sprite.paint_native(0, upper, &[((2, 1), blue)]).unwrap();
        sprite.set_pixel_ratio(PixelRatio::new(2, 1).unwrap());
        sprite.add_slice(Slice::with_keys(
            "Export",
            vec![SliceKey::new(0, SliceBounds::new(2, 1, 2, 2))],
        ));
        let doc = Document::new(Project::new(sprite));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slice.png");
        let options = Settings {
            area: Area::Slice(0),
            layer: Some(lower),
            scale: 200,
            ..Settings::default()
        };
        options.save(&doc, &path).unwrap();
        let exported = Project::open(&path).unwrap();
        let rendered = exported.sprite.render(0, None, false).unwrap();
        assert_eq!((rendered.width(), rendered.height()), (8, 4));
        assert_eq!(rendered.pixel(3, 1).unwrap(), &red);
        assert_eq!(rendered.pixel(4, 1).unwrap()[3], 0);
        assert_eq!(
            doc.sprite()
                .render(0, None, false)
                .unwrap()
                .pixel(2, 1)
                .unwrap(),
            &blue
        );
        assert!(!doc.session().dirty());
    }

    #[test]
    fn export_as_clips_selection_and_rejects_a_size_above_the_limit() {
        let mut sprite = Sprite::blank(8, 6, Depth::Rgba).unwrap();
        let layer = sprite.layers()[0].id();
        sprite
            .paint_native(0, layer, &[((0, 2), [200, 20, 80, 255])])
            .unwrap();
        let mut doc = Document::new(Project::new(sprite));
        doc.set_selection(Some(Rect {
            x: -1,
            y: 2,
            w: 3,
            h: 2,
        }));
        let opt = Settings {
            area: Area::Selection,
            pixel_ratio: false,
            scale: 50,
            ..Settings::default()
        };
        assert_eq!(
            opt.size(doc.sprite(), opt.area(&doc).unwrap()).unwrap(),
            (1, 1)
        );
        let large = Settings { scale: 1600, ..opt };
        assert!(
            large
                .size(
                    doc.sprite(),
                    Rect {
                        x: 0,
                        y: 0,
                        w: 16000,
                        h: 1
                    }
                )
                .is_err()
        );
    }
}
