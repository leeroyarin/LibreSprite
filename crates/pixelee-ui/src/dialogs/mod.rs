// SPDX-License-Identifier: GPL-2.0-only

pub(crate) mod export;
pub(crate) mod output;
pub(crate) mod slice;

use crate::command::{Command, CommandSpec};
use egui::{Button, Context, Response, Role, Ui, Vec2, WidgetInfo};

pub(crate) fn icon_button(ui: &mut Ui, icon: &str, label: &str, description: &str) -> Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let icon = if ui.fonts_mut(|fonts| fonts.has_glyphs(&font, icon)) {
        icon
    } else {
        label
    };
    let response = ui.add(Button::new(icon).min_size(Vec2::splat(28.0)));
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), description));
    response.on_hover_text(description)
}

pub(crate) fn command_button(ui: &mut Ui, spec: &CommandSpec) -> Response {
    let (icon, description) = match spec.command {
        Command::New => ("+", "New sprite: create a blank document"),
        Command::Open => ("📂", "Open a sprite or image from disk"),
        Command::Save => ("💾", "Save the current document"),
        Command::Script => ("▷", "Run a script in the editor"),
        Command::ExportPng => ("⇧", "Export the current frame as a PNG"),
        Command::Redo => ("↪", "Redo the last undone edit"),
        Command::Undo => ("↩", "Undo the last edit"),
        _ => return ui.button(spec.label).on_hover_text(spec.label),
    };
    icon_button(ui, icon, spec.label, description)
}

pub(crate) fn about(ctx: &Context, open: &mut bool) {
    if !*open {
        return;
    }
    egui::Window::new("About Pixelee Studio")
        .open(open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.heading(crate::NAME);
            ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
            ui.label("Built on LibreSprite and the original Aseprite project.");
            ui.hyperlink_to(
                "Source and license",
                "https://github.com/leeroyarin/LibreSprite",
            );
        });
}

use pixelee_core::{Depth, MAX_IMAGE_DIMENSION, PaletteEntry, Sprite};

#[derive(Clone, Copy)]
pub(crate) struct NewSprite {
    width: u16,
    height: u16,
    depth: Depth,
}

impl NewSprite {
    pub(crate) fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            depth: Depth::Rgba,
        }
    }

    pub(crate) fn with_depth(mut self, depth: Depth) -> Self {
        self.depth = depth;
        self
    }

    pub(crate) fn sprite(self) -> pixelee_core::Result<Sprite> {
        let mut sprite = Sprite::blank(self.width, self.height, self.depth)?;
        if self.depth == Depth::Indexed {
            let palette = crate::color::COLORS.map(|color| PaletteEntry { color, name: None });
            sprite.palettes.insert(0, palette.to_vec());
        }
        Ok(sprite)
    }
}

pub(crate) fn new_sprite(ctx: &Context, pending: &mut Option<NewSprite>) -> Option<NewSprite> {
    let draft = pending.as_mut()?;
    let mut submitted = false;
    let mut cancelled = false;
    let response = egui::Modal::new(egui::Id::unique("new_sprite")).show(ctx, |ui| {
        ui.heading("New sprite");
        ui.horizontal(|ui| {
            ui.label("Width");
            ui.add(
                egui::DragValue::new(&mut draft.width)
                    .range(1..=MAX_IMAGE_DIMENSION)
                    .suffix(" px"),
            );
            ui.label("Height");
            ui.add(
                egui::DragValue::new(&mut draft.height)
                    .range(1..=MAX_IMAGE_DIMENSION)
                    .suffix(" px"),
            );
        });
        ui.horizontal(|ui| {
            ui.label("Color mode");
            ui.selectable_value(&mut draft.depth, Depth::Rgba, "RGB");
            ui.selectable_value(&mut draft.depth, Depth::Grayscale, "Grayscale");
            ui.selectable_value(&mut draft.depth, Depth::Indexed, "Indexed");
        });
        submitted = icon_button(ui, "+", "Create", "Create sprite with these settings").clicked();
        if icon_button(ui, "×", "Cancel", "Cancel sprite creation").clicked() {
            cancelled = true;
        }
    });
    if submitted {
        pending.take()
    } else {
        if cancelled || response.should_close() {
            *pending = None;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_sprite_preserves_size_and_color_mode_and_validates_dimensions() {
        for depth in [Depth::Rgba, Depth::Grayscale, Depth::Indexed] {
            let mut draft = NewSprite::new(42, 17);
            draft.depth = depth;
            let sprite = draft.sprite().unwrap();
            assert_eq!((sprite.width, sprite.height, sprite.depth), (42, 17, depth));
            assert_eq!(sprite.frames().len(), 1);
            assert_eq!(sprite.layers().len(), 1);
            assert_eq!(sprite.palette(0).is_empty(), depth != Depth::Indexed);
        }
        assert!(NewSprite::new(0, 17).sprite().is_err());
    }
}

use pixelee_core::{PixelRatio, Rgba, SpriteGrid, quantize::Dithering, resize::ResizeMethod};

/// Standard Aseprite Sprite Properties pixel ratio presets (`width:height`);
/// custom ratios up to `255:255` are also accepted.
pub(crate) const PIXEL_RATIO_PRESETS: [([u8; 2], &str); 3] =
    [([1, 1], "1:1"), ([2, 1], "2:1"), ([1, 2], "1:2")];
use pixelee_editor::{Document, Edit, commands::sprite::SpriteCommand};

pub(crate) enum SpriteDraft {
    Canvas {
        size: [u16; 2],
        edges: [i32; 4],
    },
    Resize {
        size: [u16; 2],
        method: ResizeMethod,
    },
    ColorMode(Depth),
    Properties {
        pixel_ratio: [u8; 2],
        grid_x: i32,
        grid_y: i32,
        grid_width: u16,
        grid_height: u16,
        indexed: bool,
        transparent: u8,
    },
}

pub(crate) enum SpriteEdit {
    Geometry(SpriteCommand),
    ColorMode(Depth),
}

impl SpriteEdit {
    pub(crate) fn apply(self, doc: &mut Document) -> pixelee_codecs::Result<Option<Edit>> {
        match self {
            Self::Geometry(command) => doc.edit_sprite(command),
            Self::ColorMode(depth) => doc.set_color_mode(depth, Dithering::default()),
        }
    }
}

impl SpriteDraft {
    pub(crate) fn new(command: Command, sprite: &Sprite) -> Self {
        let size = [sprite.width, sprite.height];
        match command {
            Command::CanvasSize => Self::Canvas {
                size,
                edges: [0; 4],
            },
            Command::SpriteSize => Self::Resize {
                size,
                method: ResizeMethod::default(),
            },
            Command::ColorMode => Self::ColorMode(sprite.depth),
            Command::SpriteProperties => {
                let grid = sprite.grid();
                Self::Properties {
                    pixel_ratio: sprite.pixel_ratio().as_array(),
                    grid_x: grid.x(),
                    grid_y: grid.y(),
                    grid_width: grid.width(),
                    grid_height: grid.height(),
                    indexed: sprite.depth == Depth::Indexed,
                    transparent: sprite.transparent,
                }
            }
            _ => unreachable!("only sprite dialog commands open a draft"),
        }
    }

    fn edit(&self, background: Rgba) -> SpriteEdit {
        match *self {
            Self::Canvas {
                edges: [left, top, right, bottom],
                ..
            } => SpriteEdit::Geometry(SpriteCommand::CanvasSize {
                left,
                top,
                right,
                bottom,
                background,
            }),
            Self::Resize {
                size: [width, height],
                method,
            } => SpriteEdit::Geometry(SpriteCommand::Resize {
                width,
                height,
                method,
            }),
            Self::ColorMode(depth) => SpriteEdit::ColorMode(depth),
            Self::Properties {
                pixel_ratio,
                grid_x,
                grid_y,
                grid_width,
                grid_height,
                indexed,
                transparent,
            } => SpriteEdit::Geometry(SpriteCommand::Properties {
                pixel_ratio: PixelRatio::new(pixel_ratio[0].max(1), pixel_ratio[1].max(1))
                    .unwrap_or(PixelRatio::SQUARE),
                grid: SpriteGrid::new(grid_x, grid_y, grid_width, grid_height),
                transparent: indexed.then_some(transparent),
            }),
        }
    }
}

pub(crate) fn sprite_edit(
    ctx: &Context,
    pending: &mut Option<SpriteDraft>,
    background: Rgba,
) -> Option<SpriteEdit> {
    let draft = pending.as_mut()?;
    let response = egui::Modal::new(egui::Id::unique("sprite_edit")).show(ctx, |ui| {
        let mut valid = true;
        match draft {
            SpriteDraft::Canvas { size, edges } => {
                ui.heading("Canvas Size");
                let limit = i32::from(MAX_IMAGE_DIMENSION);
                for (label, value) in ["Left", "Top", "Right", "Bottom"]
                    .into_iter()
                    .zip(edges.iter_mut())
                {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        ui.add(
                            egui::DragValue::new(value)
                                .range(-limit..=limit)
                                .suffix(" px"),
                        )
                        .on_hover_text("Positive adds space. Negative crops this edge.");
                    });
                }
                let width = i32::from(size[0]) + edges[0] + edges[2];
                let height = i32::from(size[1]) + edges[1] + edges[3];
                valid = (1..=limit).contains(&width) && (1..=limit).contains(&height);
                ui.label(format!("Canvas: {width} × {height} px"));
            }
            SpriteDraft::Resize { size, method } => {
                ui.heading("Sprite Size");
                for (label, dimension) in ["Width", "Height"].into_iter().zip(size) {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        ui.add(
                            egui::DragValue::new(dimension)
                                .range(1..=MAX_IMAGE_DIMENSION)
                                .suffix(" px"),
                        );
                    });
                }
                ui.horizontal(|ui| {
                    ui.selectable_value(method, ResizeMethod::NearestNeighbor, "Nearest neighbor")
                        .on_hover_text("Keep sharp pixel edges");
                    ui.selectable_value(method, ResizeMethod::Bilinear, "Bilinear")
                        .on_hover_text("Blend neighboring pixels");
                    ui.selectable_value(method, ResizeMethod::RotSprite, "RotSprite")
                        .on_hover_text("Scale while retaining pixel-art shapes");
                });
            }
            SpriteDraft::ColorMode(depth) => {
                ui.heading("Color Mode");
                ui.horizontal(|ui| {
                    ui.selectable_value(depth, Depth::Rgba, "RGB");
                    ui.selectable_value(depth, Depth::Grayscale, "Grayscale");
                    ui.selectable_value(depth, Depth::Indexed, "Indexed");
                });
            }
            SpriteDraft::Properties {
                pixel_ratio,
                grid_x,
                grid_y,
                grid_width,
                grid_height,
                indexed,
                transparent,
            } => {
                ui.heading("Sprite Properties");
                ui.horizontal(|ui| {
                    ui.label("Pixel ratio:");
                    for (ratio, label) in PIXEL_RATIO_PRESETS {
                        ui.selectable_value(pixel_ratio, ratio, label);
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Width:");
                    ui.add(egui::DragValue::new(&mut pixel_ratio[0]).range(1..=u8::MAX));
                    ui.label("Height:");
                    ui.add(egui::DragValue::new(&mut pixel_ratio[1]).range(1..=u8::MAX));
                });
                ui.horizontal(|ui| {
                    ui.label("Grid X:");
                    ui.add(
                        egui::DragValue::new(grid_x)
                            .range(i32::from(i16::MIN)..=i32::from(i16::MAX)),
                    );
                    ui.label("Y:");
                    ui.add(
                        egui::DragValue::new(grid_y)
                            .range(i32::from(i16::MIN)..=i32::from(i16::MAX)),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Grid width:");
                    ui.add(egui::DragValue::new(grid_width).range(0..=u16::MAX));
                    ui.label("height:");
                    ui.add(egui::DragValue::new(grid_height).range(0..=u16::MAX));
                });
                if *indexed {
                    ui.horizontal(|ui| {
                        ui.label("Transparent index:");
                        ui.add(egui::DragValue::new(transparent).range(0..=u8::MAX));
                    });
                }
                valid = pixel_ratio[0] > 0 && pixel_ratio[1] > 0;
            }
        }
        ui.horizontal(|ui| {
            let apply = ui
                .add_enabled_ui(valid, |ui| {
                    icon_button(ui, "✓", "Apply", "Apply settings as one undoable edit").clicked()
                })
                .inner;
            let cancel =
                icon_button(ui, "×", "Cancel", "Close without changing the sprite").clicked();
            (apply, cancel)
        })
        .inner
    });
    let (apply, cancel) = response.inner;
    if apply {
        pending.take().map(|draft| draft.edit(background))
    } else {
        if cancel || response.should_close() {
            *pending = None;
        }
        None
    }
}

#[cfg(test)]
#[test]
fn sprite_dialog_edits_apply_once_and_undo_independently() {
    let sprite = Sprite::blank(8, 6, Depth::Rgba).unwrap();
    let mut doc = Document::new(pixelee_codecs::Project::new(sprite));
    let canvas = SpriteDraft::Canvas {
        size: [8, 6],
        edges: [1, 0, 2, 1],
    };
    canvas
        .edit([0, 0, 0, 255])
        .apply(&mut doc)
        .unwrap()
        .unwrap();
    assert_eq!((doc.sprite().width, doc.sprite().height), (11, 7));
    let resize = SpriteDraft::Resize {
        size: [16, 12],
        method: ResizeMethod::NearestNeighbor,
    };
    resize.edit([0; 4]).apply(&mut doc).unwrap().unwrap();
    assert_eq!((doc.sprite().width, doc.sprite().height), (16, 12));
    SpriteDraft::ColorMode(Depth::Grayscale)
        .edit([0; 4])
        .apply(&mut doc)
        .unwrap()
        .unwrap();
    assert_eq!(doc.sprite().depth, Depth::Grayscale);
    let props = SpriteDraft::Properties {
        pixel_ratio: [2, 1],
        grid_x: -2,
        grid_y: 4,
        grid_width: 0,
        grid_height: 0,
        indexed: false,
        transparent: 0,
    };
    props.edit([0; 4]).apply(&mut doc).unwrap().unwrap();
    assert_eq!(doc.sprite().pixel_ratio(), PixelRatio::new(2, 1).unwrap());
    assert_eq!(doc.sprite().grid(), SpriteGrid::new(-2, 4, 0, 0));
    doc.undo().unwrap();
    assert_eq!(doc.sprite().pixel_ratio(), PixelRatio::SQUARE);
    assert_eq!(doc.sprite().grid(), SpriteGrid::default());
    doc.undo().unwrap();
    assert_eq!(doc.sprite().depth, Depth::Rgba);
    doc.undo().unwrap();
    assert_eq!((doc.sprite().width, doc.sprite().height), (11, 7));
    doc.undo().unwrap();
    assert_eq!((doc.sprite().width, doc.sprite().height), (8, 6));
    assert!(doc.undo().is_none());
}
