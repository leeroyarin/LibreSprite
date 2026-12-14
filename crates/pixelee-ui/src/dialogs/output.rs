// SPDX-License-Identifier: GPL-2.0-only

use super::icon_button;
use egui::{Context, DragValue, Ui};
use pixelee_core::{Rect, Sprite};
use pixelee_editor::{
    Document,
    filters::{
        BrightnessContrast, CelTarget, ColorCurve, ColorModel, ConvolutionMatrix, Despeckle,
        Filter, FilterTarget, HueSaturation, Outline, OutlineMatrix, OutlinePlace, ReplaceColor,
    },
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SheetLayout {
    #[default]
    Rows,
    Columns,
    Horizontal,
    Vertical,
    Packed,
}

#[derive(Clone, Copy)]
pub struct SheetSettings {
    pub tile: Rect,
    pub layout: SheetLayout,
    pub partial: bool,
    pub trim: bool,
    pub metadata: bool,
    pub spacing: u16,
}

pub(crate) enum Output {
    Frame(&'static str, u8, bool),
    Import(SheetSettings),
    Sheet(SheetSettings),
    Filter(Filter, FilterTarget),
}

#[derive(Default)]
pub(crate) struct OutputDialog {
    pub(crate) kind: Option<crate::command::Command>,
    format: usize,
    quality: u8,
    apply_pixel_ratio: bool,
    sheet: Option<SheetSettings>,
    filter: usize,
    brightness: i32,
    contrast: i32,
    radius: u16,
    hue: i32,
    saturation: i32,
    lightness: i32,
    curve_midpoint: i32,
    tolerance: u8,
    colors: [[u8; 4]; 2],
    matrices: Vec<ConvolutionMatrix>,
    matrix: usize,
    target: CelTarget,
    preview: Option<(Filter, egui::TextureHandle)>,
}

impl OutputDialog {
    pub(crate) fn open(&mut self, kind: crate::command::Command, sprite: &Sprite) {
        *self = Self {
            kind: Some(kind),
            quality: 90,
            apply_pixel_ratio: true,
            radius: 1,
            curve_midpoint: 128,
            colors: [[0, 0, 0, 255], [255; 4]],
            matrices: if kind == crate::command::Command::Filter {
                ConvolutionMatrix::stock()
            } else {
                Vec::new()
            },
            sheet: Some(SheetSettings {
                tile: Rect {
                    x: 0,
                    y: 0,
                    w: sprite.width.min(32),
                    h: sprite.height.min(32),
                },
                layout: SheetLayout::Rows,
                partial: false,
                trim: false,
                metadata: true,
                spacing: 0,
            }),
            ..Self::default()
        };
    }

    pub(crate) fn show(&mut self, ctx: &Context, doc: &Document) -> Option<Output> {
        use crate::command::Command;
        let kind = self.kind?;
        let response = egui::Modal::new(egui::Id::unique("output_dialog")).show(ctx, |ui| {
            let action = match kind {
                Command::ExportOptions => {
                    ui.heading("Export Frame");
                    let formats = [("PNG", "png"), ("JPEG", "jpg"), ("WebP", "webp")];
                    for (index, (label, _)) in formats.iter().enumerate() {
                        ui.selectable_value(&mut self.format, index, *label);
                    }
                    if self.format != 0 {
                        number(ui, "Quality", &mut self.quality, 1..=100);
                    }
                    ui.checkbox(&mut self.apply_pixel_ratio, "Apply pixel ratio");
                    Some(Output::Frame(
                        formats[self.format].1,
                        self.quality,
                        self.apply_pixel_ratio,
                    ))
                }
                Command::ImportSheet | Command::ExportSheet => {
                    let importing = kind == Command::ImportSheet;
                    let sheet = self.sheet.as_mut().expect("sheet settings initialized");
                    ui.heading(if importing {
                        "Import Sprite Sheet"
                    } else {
                        "Export Sprite Sheet"
                    });
                    ui.horizontal_wrapped(|ui| {
                        for (layout, label) in [
                            (SheetLayout::Rows, "Rows"),
                            (SheetLayout::Columns, "Columns"),
                            (SheetLayout::Horizontal, "Horizontal"),
                            (SheetLayout::Vertical, "Vertical"),
                            (SheetLayout::Packed, "Packed"),
                        ] {
                            if !importing || layout != SheetLayout::Packed {
                                ui.selectable_value(&mut sheet.layout, layout, label);
                            }
                        }
                    });
                    if importing {
                        number(ui, "Start X", &mut sheet.tile.x, -32768..=32767);
                        number(ui, "Start Y", &mut sheet.tile.y, -32768..=32767);
                        number(
                            ui,
                            "Tile width",
                            &mut sheet.tile.w,
                            1..=pixelee_core::MAX_IMAGE_DIMENSION,
                        );
                        number(
                            ui,
                            "Tile height",
                            &mut sheet.tile.h,
                            1..=pixelee_core::MAX_IMAGE_DIMENSION,
                        );
                        ui.add_enabled(
                            sheet.layout != SheetLayout::Columns,
                            egui::Checkbox::new(&mut sheet.partial, "Include partial tiles"),
                        );
                        Some(Output::Import(*sheet))
                    } else {
                        number(ui, "Spacing", &mut sheet.spacing, 0..=256);
                        ui.checkbox(&mut sheet.trim, "Trim transparent margins");
                        ui.checkbox(&mut sheet.metadata, "Save JSON metadata");
                        Some(Output::Sheet(*sheet))
                    }
                }
                Command::Filter => self.filters(ui, doc),
                _ => unreachable!("only output commands open this dialog"),
            };
            let apply = ui
                .add_enabled_ui(action.is_some(), |ui| {
                    icon_button(ui, "✓", "Apply", "Apply these settings").clicked()
                })
                .inner;
            let cancel = icon_button(ui, "×", "Cancel", "Close without applying changes").clicked();
            (if apply { action } else { None }, cancel)
        });
        let dismissed = response.should_close();
        let (action, cancel) = response.inner;
        if action.is_some() || cancel || dismissed {
            self.kind = None;
            self.preview = None;
        }
        action
    }

    fn filters(&mut self, ui: &mut Ui, doc: &Document) -> Option<Output> {
        ui.heading("Filters");
        ui.horizontal_wrapped(|ui| {
            for (index, name) in [
                "Invert Color",
                "Median Blur",
                "Brightness / Contrast",
                "Hue / Saturation",
                "Color Curve",
                "Replace Color",
                "Convolution Matrix",
                "Outline",
            ]
            .into_iter()
            .enumerate()
            {
                ui.selectable_value(&mut self.filter, index, name);
            }
        });
        let native = |color| {
            let bytes = doc.sprite().native_color(doc.frame(), color).ok()?;
            let mut pixel = [0; 4];
            pixel[..bytes.len()].copy_from_slice(&bytes);
            Some(pixel)
        };
        let filter = match self.filter {
            0 => Filter::InvertColor,
            1 => {
                number(ui, "Radius", &mut self.radius, 1..=8);
                let diameter = self.radius * 2 + 1;
                Filter::Despeckle(Despeckle::new(diameter, diameter, doc.tiled_mode()).ok()?)
            }
            2 => {
                number(ui, "Brightness", &mut self.brightness, -100..=100);
                number(ui, "Contrast", &mut self.contrast, -100..=100);
                Filter::BrightnessContrast(BrightnessContrast::new(self.brightness, self.contrast))
            }
            3 => {
                number(ui, "Hue", &mut self.hue, -180..=180);
                number(ui, "Saturation", &mut self.saturation, -100..=100);
                number(ui, "Lightness", &mut self.lightness, -100..=100);
                Filter::HueSaturation(HueSaturation::new(
                    ColorModel::Hsl,
                    self.hue,
                    self.saturation,
                    self.lightness,
                    0,
                ))
            }
            4 => {
                number(ui, "Midtone output", &mut self.curve_midpoint, 0..=255);
                let mut curve = ColorCurve::identity();
                curve.add_point(128, self.curve_midpoint);
                Filter::ColorCurve(curve)
            }
            5 => {
                ui.horizontal(|ui| {
                    for (label, color) in ["From", "To"].into_iter().zip(&mut self.colors) {
                        ui.label(label);
                        ui.color_edit_button_srgba_unmultiplied(color);
                    }
                });
                number(ui, "Tolerance", &mut self.tolerance, 0..=255);
                Filter::ReplaceColor(ReplaceColor {
                    from: native(self.colors[0])?,
                    to: native(self.colors[1])?,
                    tolerance: self.tolerance,
                })
            }
            6 => {
                egui::ComboBox::from_label("Matrix")
                    .selected_text(self.matrices.get(self.matrix)?.name())
                    .show_ui(ui, |ui| {
                        for (index, matrix) in self.matrices.iter().enumerate() {
                            ui.selectable_value(&mut self.matrix, index, matrix.name());
                        }
                    });
                Filter::ConvolutionMatrix {
                    matrix: self.matrices.get(self.matrix)?.clone(),
                    tiled: doc.tiled_mode(),
                }
            }
            _ => {
                ui.horizontal(|ui| {
                    ui.label("Outline color");
                    ui.color_edit_button_srgba_unmultiplied(&mut self.colors[1]);
                });
                Filter::Outline(Outline {
                    color: native(self.colors[1])?,
                    background: Outline::default_background(
                        doc.sprite(),
                        doc.frame(),
                        doc.layer()?,
                    ),
                    place: OutlinePlace::Outside,
                    matrix: OutlineMatrix::default(),
                    tiled: doc.tiled_mode(),
                })
            }
        };
        ui.horizontal_wrapped(|ui| {
            for (cels, label) in [
                (CelTarget::Current, "Current cel"),
                (CelTarget::AllFrames, "All frames"),
                (CelTarget::AllLayers, "All layers"),
                (CelTarget::AllFramesAllLayers, "All cels"),
            ] {
                ui.selectable_value(&mut self.target, cels, label);
            }
        });
        let layer = doc.layer()?;
        if self
            .preview
            .as_ref()
            .is_none_or(|(last, _)| last != &filter)
        {
            self.preview = preview_image(doc, layer, &filter).ok().map(|image| {
                let texture =
                    ui.ctx()
                        .load_texture("filter_preview", image, egui::TextureOptions::NEAREST);
                (filter.clone(), texture)
            });
        }
        if let Some((_, texture)) = &self.preview {
            ui.label("Preview · current cel, top-left 128 × 128");
            ui.image((texture.id(), texture.resolution_vec2()));
        }
        let target = FilterTarget {
            cels: self.target,
            channels: filter.default_channels(),
        };
        Some(Output::Filter(filter, target))
    }
}

fn preview_image(
    doc: &Document,
    layer: pixelee_core::LayerId,
    filter: &Filter,
) -> pixelee_core::Result<egui::ColorImage> {
    let mut sprite = doc.sprite().clone();
    let area = Rect {
        x: 0,
        y: 0,
        w: sprite.width.min(128),
        h: sprite.height.min(128),
    };
    let pixels = doc.filter_preview(filter, filter.default_channels(), area);
    if !pixels.is_empty() {
        sprite.paint_native(doc.frame(), layer, &pixels)?;
    }
    let image = sprite.render_region(doc.frame(), None, false, area)?;
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [usize::from(area.w), usize::from(area.h)],
        &image.to_bytes(),
    ))
}

fn number<T: egui::emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(DragValue::new(value).range(range));
    });
}

#[cfg(test)]
#[test]
fn preview_matches_applied_current_cel_without_mutating_the_document() {
    use pixelee_core::{Depth, Image};
    let mut image = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
    image.set_pixel(0, 0, &[10, 20, 30, 255]);
    let sprite = Sprite::from_image(image).unwrap();
    let mut doc = Document::new(pixelee_codecs::Project::new(sprite.clone()));
    let filter = Filter::InvertColor;
    let preview = preview_image(&doc, doc.layer().unwrap(), &filter).unwrap();
    assert_eq!(doc.sprite(), &sprite);
    assert!(doc.undo().is_none());
    doc.apply_filter(
        &filter,
        FilterTarget {
            channels: filter.default_channels(),
            cels: CelTarget::Current,
        },
    )
    .unwrap()
    .unwrap();
    let applied = doc.sprite().render(0, None, false).unwrap();
    let after = egui::ColorImage::from_rgba_unmultiplied([2, 2], &applied.to_bytes());
    assert_eq!(preview.pixels(), after.pixels());
    assert!(doc.undo().is_some());
}

#[cfg(test)]
#[test]
fn export_dialog_exposes_apply_pixel_ratio_toggle() {
    use pixelee_core::{Depth, PixelRatio};
    let mut sprite = Sprite::blank(4, 3, Depth::Rgba).unwrap();
    sprite.set_pixel_ratio(PixelRatio::new(2, 1).unwrap());
    let doc = Document::new(pixelee_codecs::Project::new(sprite));
    let mut dialog = OutputDialog::default();
    dialog.open(crate::command::Command::ExportOptions, doc.sprite());
    assert!(dialog.apply_pixel_ratio);
    dialog.apply_pixel_ratio = false;
    assert!(!dialog.apply_pixel_ratio);
    assert_eq!(
        crate::dialogs::PIXEL_RATIO_PRESETS.map(|(r, _)| r),
        [[1, 1], [2, 1], [1, 2]]
    );
}
