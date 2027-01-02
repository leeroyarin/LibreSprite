// SPDX-License-Identifier: GPL-2.0-only

pub(crate) mod export;
pub(crate) mod output;
pub(crate) mod slice;
pub(crate) mod versions;

use crate::{
    command::{Command, CommandSpec},
    prefs::NewSpriteProfile,
};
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
    color_profile: NewSpriteProfile,
}

impl NewSprite {
    pub(crate) fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            depth: Depth::Rgba,
            color_profile: NewSpriteProfile::default(),
        }
    }

    pub(crate) fn with_depth(mut self, depth: Depth) -> Self {
        self.depth = depth;
        self
    }

    pub(crate) fn with_color_profile(mut self, profile: NewSpriteProfile) -> Self {
        self.color_profile = profile;
        self
    }

    pub(crate) fn sprite(self) -> pixelee_core::Result<Sprite> {
        let mut sprite = Sprite::blank(self.width, self.height, self.depth)?;
        sprite.set_color_profile(self.color_profile.color_profile());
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
    fn new_sprite_assigns_selected_profile_at_creation() {
        for (option, expected) in [
            (NewSpriteProfile::Unspecified, None),
            (NewSpriteProfile::Srgb, Some(ColorProfile::srgb())),
            (
                NewSpriteProfile::LinearSrgb,
                Some(ColorProfile::linear_srgb()),
            ),
        ] {
            let sprite = NewSprite::new(1, 1)
                .with_color_profile(option)
                .sprite()
                .unwrap();
            assert_eq!(sprite.color_profile(), expected.as_ref());
        }
        assert!(
            NewSprite::new(1, 1)
                .sprite()
                .unwrap()
                .color_profile()
                .is_none()
        );
    }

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

use pixelee_core::{
    ColorProfile, ColorProfileKind, PixelRatio, RenderingIntent, Rgba, SpriteGrid,
    quantize::Dithering, resize::ResizeMethod,
};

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
        profile: ProfileDraft,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum ProfileTarget {
    Keep,
    Unspecified,
    Srgb,
    LinearSrgb,
    FixedGamma,
}

impl ProfileTarget {
    fn label(self) -> &'static str {
        match self {
            Self::Keep => "Keep current profile",
            Self::Unspecified => "Unspecified",
            Self::Srgb => "sRGB",
            Self::LinearSrgb => "Linear sRGB",
            Self::FixedGamma => "Fixed-gamma sRGB",
        }
    }
}

pub(crate) struct ProfileDraft {
    open: bool,
    current: Option<ColorProfile>,
    target: ProfileTarget,
    gamma: f64,
    convert: bool,
    intent: RenderingIntent,
}

impl ProfileDraft {
    fn new(current: Option<ColorProfile>) -> Self {
        let gamma = current
            .as_ref()
            .filter(|profile| profile.kind() == ColorProfileKind::Srgb)
            .and_then(ColorProfile::fixed_gamma)
            .unwrap_or(2.2);
        Self {
            open: false,
            current,
            target: ProfileTarget::Keep,
            gamma,
            convert: false,
            intent: RenderingIntent::default(),
        }
    }

    fn target_profile(&self) -> pixelee_core::Result<Option<ColorProfile>> {
        Ok(match self.target {
            ProfileTarget::Keep => self.current.clone(),
            ProfileTarget::Unspecified => None,
            ProfileTarget::Srgb => Some(ColorProfile::srgb()),
            ProfileTarget::LinearSrgb => Some(ColorProfile::linear_srgb()),
            ProfileTarget::FixedGamma => Some(ColorProfile::srgb().with_fixed_gamma(self.gamma)?),
        })
    }

    fn can_apply(&self) -> bool {
        self.target_profile().is_ok_and(|target| {
            !self.convert
                || (self.current.as_ref().is_some_and(ColorProfile::can_convert)
                    && target.as_ref().is_some_and(ColorProfile::can_convert))
        })
    }

    fn show(&mut self, ui: &mut egui::Ui) -> bool {
        let current_label = match self.current.as_ref().map(ColorProfile::kind) {
            None | Some(ColorProfileKind::Unspecified) => "Unspecified".into(),
            Some(ColorProfileKind::Icc) => "Embedded ICC".into(),
            Some(ColorProfileKind::Srgb) => {
                match self.current.as_ref().and_then(ColorProfile::fixed_gamma) {
                    None => "sRGB".into(),
                    Some(1.0) => "Linear sRGB".into(),
                    Some(gamma) => format!("sRGB (gamma {gamma:.5})"),
                }
            }
        };
        ui.label(format!("Current profile: {current_label}"));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.convert, false, "Assign")
                .on_hover_text("Change the profile metadata and keep stored colors");
            ui.selectable_value(&mut self.convert, true, "Convert")
                .on_hover_text("Convert stored colors to the destination profile");
        });
        egui::ComboBox::from_id_salt("sprite_color_profile_target")
            .selected_text(self.target.label())
            .show_ui(ui, |ui| {
                for target in [
                    ProfileTarget::Keep,
                    ProfileTarget::Unspecified,
                    ProfileTarget::Srgb,
                    ProfileTarget::LinearSrgb,
                    ProfileTarget::FixedGamma,
                ] {
                    if !self.convert || target != ProfileTarget::Unspecified {
                        ui.selectable_value(&mut self.target, target, target.label());
                    }
                }
            });
        if self.target == ProfileTarget::FixedGamma {
            ui.horizontal(|ui| {
                ui.label("Gamma");
                ui.add(
                    egui::DragValue::new(&mut self.gamma)
                        .range(ColorProfile::FIXED_GAMMA_RANGE)
                        .speed(0.01)
                        .max_decimals(5),
                )
                .on_hover_text("Set the power used to decode stored RGB channels to linear light");
            });
        }
        if self.convert {
            egui::ComboBox::from_id_salt("sprite_color_profile_intent")
                .selected_text(self.intent.label())
                .show_ui(ui, |ui| {
                    for intent in RenderingIntent::ALL {
                        ui.selectable_value(&mut self.intent, intent, intent.label());
                    }
                })
                .response
                .on_hover_text("How colours outside the destination gamut are mapped when an ICC profile is involved");
        }
        let can_apply = self.can_apply();
        if !can_apply && self.convert {
            ui.label("Conversion needs an sRGB or RGB ICC profile on both sides.");
        }
        can_apply
    }

    fn edit(&self) -> SpriteEdit {
        let target = self
            .target_profile()
            .expect("the destination profile is valid");
        SpriteEdit::Geometry(if self.convert {
            SpriteCommand::ConvertColorProfile(
                target.expect("conversion requires a destination"),
                self.intent,
            )
        } else {
            SpriteCommand::AssignColorProfile(target)
        })
    }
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
                    profile: ProfileDraft::new(sprite.color_profile().cloned()),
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
            Self::Properties { ref profile, .. } if profile.open => profile.edit(),
            Self::Properties {
                pixel_ratio,
                grid_x,
                grid_y,
                grid_width,
                grid_height,
                indexed,
                transparent,
                ..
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
                profile,
            } => {
                ui.heading("Sprite Properties");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut profile.open, false, "Geometry");
                    ui.selectable_value(&mut profile.open, true, "Color profile");
                });
                if profile.open {
                    valid = profile.show(ui);
                } else {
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
fn sprite_dialog_assigns_and_converts_profiles_in_separate_undo_steps() {
    use pixelee_core::{Cel, Image};

    let mut sprite = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    let layer = sprite.layers()[0].id();
    let mut image = Image::blank(1, 1, Depth::Rgba, 0).unwrap();
    assert!(image.set_pixel(0, 0, &[128, 188, 64, 175]));
    sprite.set_cel(0, layer, Cel::image(image)).unwrap();
    let mut doc = Document::new(pixelee_codecs::Project::new(sprite));

    for convert in [false, true] {
        let mut draft = SpriteDraft::new(Command::SpriteProperties, doc.sprite());
        let SpriteDraft::Properties { profile, .. } = &mut draft else {
            unreachable!();
        };
        profile.open = true;
        profile.convert = convert;
        profile.target = if convert {
            ProfileTarget::LinearSrgb
        } else {
            ProfileTarget::Srgb
        };
        assert!(profile.can_apply());
        let expected_profile = profile.target_profile().unwrap();
        assert!(draft.edit([0; 4]).apply(&mut doc).unwrap().is_some());
        assert_eq!(doc.sprite().color_profile(), expected_profile.as_ref());
        assert_eq!(
            doc.session().undo_label(),
            Some(if convert {
                "Convert Color Profile"
            } else {
                "Assign Color Profile"
            })
        );
        let expected = if convert {
            [55, 128, 13, 175]
        } else {
            [128, 188, 64, 175]
        };
        assert_eq!(
            doc.sprite().image(0, layer).unwrap().pixel(0, 0),
            Some(expected.as_slice())
        );
    }

    doc.undo().unwrap();
    assert_eq!(doc.sprite().color_profile(), Some(&ColorProfile::srgb()));
    assert_eq!(
        doc.sprite().image(0, layer).unwrap().pixel(0, 0),
        Some([128, 188, 64, 175].as_slice())
    );
    doc.undo().unwrap();
    assert!(doc.sprite().color_profile().is_none());
    assert!(doc.undo().is_none());
}

#[cfg(test)]
#[test]
fn sprite_dialog_keeps_embedded_profiles_until_another_profile_is_selected() {
    let mut sprite = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    let embedded = ColorProfile::icc(vec![1, 2, 3]).unwrap();
    sprite.set_color_profile(Some(embedded.clone()));
    let mut doc = Document::new(pixelee_codecs::Project::new(sprite));
    let mut draft = SpriteDraft::new(Command::SpriteProperties, doc.sprite());
    let SpriteDraft::Properties { profile, .. } = &mut draft else {
        unreachable!()
    };
    profile.open = true;
    profile.convert = true;
    assert!(!profile.can_apply());
    profile.target = ProfileTarget::Srgb;
    assert!(!profile.can_apply(), "an ICC source cannot be converted");
    profile.target = ProfileTarget::Keep;
    profile.convert = false;
    assert!(draft.edit([0; 4]).apply(&mut doc).unwrap().is_none());

    // Convert needs a convertible destination too, and the dialog starts from the current gamma.
    let mut srgb = ProfileDraft::new(Some(ColorProfile::srgb()));
    srgb.convert = true;
    srgb.target = ProfileTarget::Unspecified;
    assert!(!srgb.can_apply());
    srgb.target = ProfileTarget::LinearSrgb;
    assert!(srgb.can_apply());
    srgb.intent = RenderingIntent::Saturation;
    assert!(matches!(
        srgb.edit(),
        SpriteEdit::Geometry(SpriteCommand::ConvertColorProfile(
            ref target,
            RenderingIntent::Saturation
        )) if *target == ColorProfile::linear_srgb()
    ));
    let gamma = ColorProfile::srgb().with_fixed_gamma(1.8).unwrap();
    assert!((ProfileDraft::new(Some(gamma)).gamma - 1.8).abs() < 1e-4);
    assert_eq!(ProfileDraft::new(None).gamma, 2.2);
    assert_eq!(doc.sprite().color_profile(), Some(&embedded));
    assert!(doc.undo().is_none());
}

#[cfg(test)]
#[test]
fn sprite_dialog_converts_grayscale_to_custom_gamma() {
    use pixelee_core::{Cel, Image};

    let mut sprite = Sprite::blank(1, 1, Depth::Grayscale).unwrap();
    let layer = sprite.layers()[0].id();
    let mut image = Image::blank(1, 1, Depth::Grayscale, 0).unwrap();
    assert!(image.set_pixel(0, 0, &[64, 137]));
    sprite.set_cel(0, layer, Cel::image(image)).unwrap();
    sprite.set_color_profile(Some(ColorProfile::linear_srgb()));
    let mut doc = Document::new(pixelee_codecs::Project::new(sprite));
    let mut draft = SpriteDraft::new(Command::SpriteProperties, doc.sprite());
    let SpriteDraft::Properties { profile, .. } = &mut draft else {
        unreachable!()
    };
    profile.open = true;
    profile.convert = true;
    profile.target = ProfileTarget::FixedGamma;
    profile.gamma = 0.0;
    assert!(!profile.can_apply());
    profile.gamma = 2.0;
    assert!(profile.can_apply());
    assert!(draft.edit([0; 4]).apply(&mut doc).unwrap().is_some());
    assert_eq!(
        doc.sprite().color_profile().unwrap().fixed_gamma(),
        Some(2.0)
    );
    assert_eq!(
        doc.sprite().image(0, layer).unwrap().pixel(0, 0),
        Some([128, 137].as_slice())
    );
    doc.undo().unwrap();
    assert_eq!(
        doc.sprite().color_profile(),
        Some(&ColorProfile::linear_srgb())
    );
    assert_eq!(
        doc.sprite().image(0, layer).unwrap().pixel(0, 0),
        Some([64, 137].as_slice())
    );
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
        profile: ProfileDraft::new(None),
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
