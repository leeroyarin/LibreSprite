// SPDX-License-Identifier: GPL-2.0-only

use std::path::Path;

use egui::{ComboBox, DragValue, Ui};
use pixelee_codecs::{Error, ExportOptions, JpegOptions, Result, WebpOptions};
use pixelee_core::{CelRange, LayerId, RangeKind, Rect, Sprite, TagDirection};
use pixelee_editor::Document;

const FORMATS: [(&str, &str); 4] = [
    ("PNG", "png"),
    ("JPEG", "jpg"),
    ("WebP", "webp"),
    ("GIF", "gif"),
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Frames {
    #[default]
    Current,
    All,
    Selected,
    Tag(usize),
}

#[derive(Default)]
struct FrameSource {
    tag: Option<usize>,
    bounds: Option<(u16, u16)>,
}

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
    frames: Frames,
    direction: Option<TagDirection>,
    play_subtags: bool,
    ignore_empty: bool,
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
            frames: Frames::Current,
            direction: None,
            play_subtags: false,
            ignore_empty: false,
        }
    }
}

impl Settings {
    pub(crate) fn extension(self) -> &'static str {
        FORMATS[self.format].1
    }

    fn animated(self) -> bool {
        match self.extension() {
            "gif" => true,
            "webp" => self.frames != Frames::Current,
            _ => false,
        }
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, doc: &Document, range: Option<&CelRange>) -> bool {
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
            if self.extension() == "jpg" || (self.extension() == "webp" && !self.animated()) {
                ui.label("Quality");
                ui.add(DragValue::new(&mut self.quality).range(1..=100));
            }
        });
        ui.checkbox(&mut self.pixel_ratio, "Apply pixel ratio");
        if matches!(self.extension(), "gif" | "webp") {
            self.show_frames(ui, sprite, range);
        }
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
        match self.area(doc).and_then(|area| {
            if self.animated() {
                self.frame_source(sprite, doc.frame(), range)?;
            }
            self.size(sprite, area)
        }) {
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

    fn show_frames(&mut self, ui: &mut Ui, sprite: &Sprite, range: Option<&CelRange>) {
        ComboBox::from_id_salt("export-as-frames")
            .selected_text(match self.frames {
                Frames::Current => "Current frame",
                Frames::All => "All frames",
                Frames::Selected => "Selected frames",
                Frames::Tag(index) => sprite
                    .tags()
                    .get(index)
                    .map_or("Missing tag", |tag| tag.name()),
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.frames, Frames::Current, "Current frame");
                ui.selectable_value(&mut self.frames, Frames::All, "All frames");
                ui.add_enabled_ui(range.is_some_and(has_selected_frames), |ui| {
                    ui.selectable_value(&mut self.frames, Frames::Selected, "Selected frames");
                })
                .response
                .on_disabled_hover_text("Select frames or cels in the Timeline.");
                for (index, tag) in sprite.tags().iter().enumerate() {
                    ui.selectable_value(&mut self.frames, Frames::Tag(index), tag.name());
                }
            });
        if self.frames != Frames::Current {
            ComboBox::from_id_salt("export-as-direction")
                .selected_text(direction_label(self.direction))
                .show_ui(ui, |ui| {
                    for direction in [
                        None,
                        Some(TagDirection::Forward),
                        Some(TagDirection::Reverse),
                        Some(TagDirection::PingPong),
                        Some(TagDirection::PingPongReverse),
                    ] {
                        ui.selectable_value(
                            &mut self.direction,
                            direction,
                            direction_label(direction),
                        );
                    }
                });
            ui.checkbox(&mut self.play_subtags, "Play subtags")
                .on_hover_text(
                    "Use the direction and repeat count of tags inside the export range.",
                );
        }
        if self.animated() {
            ui.checkbox(&mut self.ignore_empty, "Skip empty frames")
                .on_hover_text("Leave out frames that have no visible pixels in the export area.");
        }
    }

    fn frame_source(
        self,
        sprite: &Sprite,
        current: u16,
        range: Option<&CelRange>,
    ) -> Result<FrameSource> {
        match self.frames {
            Frames::Current => Ok(FrameSource {
                bounds: Some((current, current)),
                ..FrameSource::default()
            }),
            Frames::All => Ok(FrameSource::default()),
            Frames::Tag(index) if sprite.tags().get(index).is_some() => Ok(FrameSource {
                tag: Some(index),
                ..FrameSource::default()
            }),
            Frames::Tag(_) => Err(Error::Invalid("The animation tag no longer exists")),
            Frames::Selected => {
                let frames = range
                    .filter(|range| has_selected_frames(range))
                    .ok_or(Error::Invalid("Select frames or cels in the Timeline"))?
                    .selected_frames();
                let from = frames
                    .first()
                    .copied()
                    .ok_or(Error::Invalid("No selected frames"))?;
                let last = u16::try_from(sprite.frames().len() - 1)
                    .map_err(|_| Error::Invalid("Too many frames"))?;
                let to = frames
                    .range(..=last)
                    .next_back()
                    .copied()
                    .ok_or(Error::Invalid("The selected frames no longer exist"))?;
                Ok(FrameSource {
                    bounds: Some((from, to)),
                    ..FrameSource::default()
                })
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

    pub(crate) fn save(self, doc: &Document, range: Option<&CelRange>, path: &Path) -> Result<()> {
        let sprite = doc.sprite();
        let area = self.area(doc)?;
        let (width, height) = self.size(sprite, area)?;
        if self.layer.is_some_and(|id| sprite.layer(id).is_none()) {
            return Err(Error::Invalid("The export layer no longer exists"));
        }
        if self.animated() {
            let source = self.frame_source(sprite, doc.frame(), range)?;
            let multi_frame = self.frames != Frames::Current;
            let mut playback = sprite.export_playback(
                source.tag,
                source.bounds,
                self.direction.filter(|_| multi_frame),
                self.play_subtags && multi_frame,
            )?;
            let mut frames: Vec<_> = playback.by_ref().take(usize::from(u16::MAX)).collect();
            if playback.next().is_some() {
                return Err(Error::Invalid("Export playback has too many frames"));
            }
            if self.frames == Frames::Selected
                && let Some(range) = range
            {
                frames.retain(|frame| range.selected_frames().contains(frame));
            }
            let mut output = pixelee_editor::export::flatten_animation(
                sprite,
                frames,
                self.layer,
                area,
                (width, height),
                self.ignore_empty,
            )?;
            if !self.pixel_ratio {
                output.set_pixel_ratio(sprite.pixel_ratio());
            }
            // The registry's animated WebP writer defaults to lossless.
            return pixelee_codecs::Project::new(output).save(path);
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

fn has_selected_frames(range: &CelRange) -> bool {
    range.kind() != RangeKind::Layers && !range.selected_frames().is_empty()
}

fn direction_label(direction: Option<TagDirection>) -> &'static str {
    match direction {
        None => "Default direction",
        Some(TagDirection::Forward) => "Forward",
        Some(TagDirection::Reverse) => "Backward",
        Some(TagDirection::PingPong) => "Ping-pong",
        Some(TagDirection::PingPongReverse) => "Reverse ping-pong",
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
        options.save(&doc, None, &path).unwrap();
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

    fn animation() -> Document {
        let mut sprite = Sprite::blank(2, 1, Depth::Rgba).unwrap();
        let layer = sprite.layers()[0].id();
        sprite.set_frame_duration(0, 30).unwrap();
        for frame in 0..6 {
            if frame > 0 {
                sprite.append_frame(30 + 10 * frame).unwrap();
            }
            if frame != 3 {
                sprite
                    .paint_native(
                        frame,
                        layer,
                        &[((0, 0), [40 * (frame as u8 + 1), 0, 0, 255])],
                    )
                    .unwrap();
            }
        }
        sprite
            .add_tag(
                pixelee_core::Tag::new("Outer", 1, 5, TagDirection::Forward, 0, [0; 3]).unwrap(),
            )
            .unwrap();
        sprite
            .add_tag(
                pixelee_core::Tag::new("Inner", 2, 4, TagDirection::Reverse, 0, [0; 3]).unwrap(),
            )
            .unwrap();
        Document::new(Project::new(sprite))
    }

    #[test]
    fn gif_uses_only_selected_frames_in_reverse_and_skips_empty_output() {
        let doc = animation();
        let range = CelRange::of_frames([0, 2, 3, 5]);
        let options = Settings {
            format: 3,
            frames: Frames::Selected,
            direction: Some(TagDirection::Reverse),
            ignore_empty: true,
            ..Settings::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("selection.gif");
        options.save(&doc, Some(&range), &path).unwrap();
        let output = Project::open(&path).unwrap().sprite;
        assert_eq!(
            output
                .frames()
                .iter()
                .map(|frame| frame.duration())
                .collect::<Vec<_>>(),
            [80, 50, 30]
        );
        for (frame, red) in [240, 120, 40].into_iter().enumerate() {
            let image = output.render(frame as u16, None, false).unwrap();
            assert_eq!(image.pixel(0, 0).unwrap(), &[red, 0, 0, 255]);
        }
        let empty = CelRange::of_frames([3]);
        let before = std::fs::read(&path).unwrap();
        assert!(options.save(&doc, Some(&empty), &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(doc.sprite().frames().len(), 6);
        assert!(!doc.session().dirty());
    }

    #[test]
    fn animated_webp_keeps_native_durations_in_nested_tag_playback() {
        let doc = animation();
        let options = Settings {
            format: 2,
            frames: Frames::Tag(0),
            play_subtags: true,
            ..Settings::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested.webp");
        options.save(&doc, None, &path).unwrap();
        let output = Project::open(&path).unwrap().sprite;
        assert_eq!(
            output
                .frames()
                .iter()
                .map(|frame| frame.duration())
                .collect::<Vec<_>>(),
            [40, 70, 60, 50, 80]
        );
        assert_eq!(
            output.render(1, None, false).unwrap().pixel(0, 0).unwrap(),
            &[200, 0, 0, 255]
        );
        assert_eq!(
            output.render(2, None, false).unwrap().pixel(0, 0).unwrap()[3],
            0
        );
        let ping_pong: Vec<_> = doc
            .sprite()
            .export_playback(None, Some((1, 4)), Some(TagDirection::PingPong), false)
            .unwrap()
            .collect();
        assert_eq!(ping_pong, [1, 2, 3, 4, 3, 2]);
    }

    #[test]
    fn gif_ping_pong_matches_the_reference_loop_timing() {
        let mut sprite = Sprite::blank(8, 8, Depth::Rgba).unwrap();
        sprite.set_frame_duration(0, 120).unwrap();
        sprite.append_frame(200).unwrap();
        sprite.append_frame(400).unwrap();
        let layer = sprite.layers()[0].id();
        for (frame, rgba) in [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]]
            .into_iter()
            .enumerate()
        {
            sprite
                .paint_native(frame as u16, layer, &[((0, 0), rgba)])
                .unwrap();
        }
        let doc = Document::new(Project::new(sprite));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("loop.gif");
        for (direction, expected) in [
            (TagDirection::PingPong, [120, 200, 400, 200]),
            (TagDirection::PingPongReverse, [400, 200, 120, 200]),
        ] {
            let settings = Settings {
                format: 3,
                frames: Frames::All,
                direction: Some(direction),
                ..Settings::default()
            };
            settings.save(&doc, None, &path).unwrap();
            let saved = Project::open(&path).unwrap().sprite;
            assert_eq!(
                saved
                    .frames()
                    .iter()
                    .map(|frame| frame.duration())
                    .collect::<Vec<_>>(),
                expected
            );
            let two_frame_loop: Vec<_> = doc
                .sprite()
                .export_playback(None, Some((1, 2)), Some(direction), false)
                .unwrap()
                .collect();
            assert_eq!(
                two_frame_loop,
                if direction == TagDirection::PingPong {
                    [1, 2]
                } else {
                    [2, 1]
                }
            );
        }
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
