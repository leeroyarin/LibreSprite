// SPDX-License-Identifier: GPL-2.0-only

use std::collections::HashMap;
use std::sync::Arc;

use egui::{
    Button, ColorImage, ComboBox, DragValue, Id, Pos2, Rect, Role, TextureHandle, TextureOptions,
    Ui, Vec2, WidgetInfo,
};
use pixelee_codecs::png_codec;
use pixelee_core::floodfill::Connectivity;
use pixelee_core::{Brush, BrushTransform, BrushType, FreehandAlgorithm, InkType, brush::MAX_SIZE};
use pixelee_editor::tools::{
    Dynamics, DynamicsSource, MIN_ANGLE, Rotation, STABILIZER_DISTANCE, Threshold,
};
use pixelee_editor::{Document, Tool, ToolGroup, ToolInk};
use quick_xml::{Reader, events::Event};

const GROUPS: [(ToolGroup, &str); 5] = [
    (ToolGroup::Paint, "Paint"),
    (ToolGroup::Shape, "Shapes"),
    (ToolGroup::Selection, "Selection"),
    (ToolGroup::Effect, "Effects"),
    (ToolGroup::Utility, "Utilities"),
];

const TOOL_SHEET: &[u8] = include_bytes!("../../../data/skins/default/sheet.png");
const TOOL_SKIN: &str = include_str!("../../../data/skins/default/skin.xml");
const BUTTON_SIZE: Vec2 = Vec2::splat(28.0);
const ICON_SIZE: Vec2 = Vec2::splat(20.0);

struct ToolIcons {
    texture: TextureHandle,
    bounds: HashMap<String, Rect>,
}

impl ToolIcons {
    fn load(ctx: &egui::Context) -> Option<Self> {
        let sheet = png_codec::decode(TOOL_SHEET)
            .ok()?
            .render(0, None, false)
            .ok()?;
        let resolution = [usize::from(sheet.width()), usize::from(sheet.height())];
        let bounds = tool_icon_bounds(Vec2::new(
            f32::from(sheet.width()),
            f32::from(sheet.height()),
        ))?;
        let image = ColorImage::from_rgba_unmultiplied(resolution, &sheet.to_bytes());
        let texture = ctx.load_texture("tool-icons", image, TextureOptions::NEAREST);
        Some(Self { texture, bounds })
    }

    fn image(&self, id: &str) -> Option<egui::Image<'static>> {
        let uv = *self.bounds.get(id)?;
        Some(egui::Image::new((self.texture.id(), ICON_SIZE)).uv(uv))
    }
}

fn tool_icon_bounds(sheet: Vec2) -> Option<HashMap<String, Rect>> {
    let mut reader = Reader::from_str(TOOL_SKIN);
    let mut bounds = HashMap::new();
    loop {
        match reader.read_event().ok()? {
            Event::Empty(element) if element.name().as_ref() == "tool" => {
                let id = element.try_get_attribute("id").ok()??;
                let id = id.value.into_owned();
                let number = |key: &str| {
                    let attr = element.try_get_attribute(key).ok()??;
                    attr.value.parse::<u16>().ok().map(f32::from)
                };
                let min = Vec2::new(number("x")?, number("y")?);
                let size = Vec2::new(number("w")?, number("h")?);
                bounds.insert(
                    id,
                    Rect::from_min_max(
                        Pos2::new(min.x / sheet.x, min.y / sheet.y),
                        Pos2::new((min.x + size.x) / sheet.x, (min.y + size.y) / sheet.y),
                    ),
                );
            }
            Event::Eof => return Some(bounds),
            _ => {}
        }
    }
}

fn tool_button(
    ui: &mut Ui,
    tool: &dyn Tool,
    selected: bool,
    icons: Option<&ToolIcons>,
) -> egui::Response {
    let button = match icons.and_then(|icons| icons.image(tool.id())) {
        Some(image) => Button::image(image),
        None => Button::new("?"),
    };
    let response = ui.add(button.selected(selected).min_size(BUTTON_SIZE));
    response.widget_info(|| {
        WidgetInfo::selected(Role::Button, ui.is_enabled(), selected, tool.label())
    });
    response.on_hover_text(tool.label())
}

pub(crate) fn select(ui: &mut Ui, tools: &[Box<dyn Tool>], current: usize) -> Option<usize> {
    let atlas_id = Id::unique("toolbox-icon-atlas");
    let icons = ui
        .ctx()
        .data(|data| data.get_temp::<Option<Arc<ToolIcons>>>(atlas_id));
    let icons = icons.unwrap_or_else(|| {
        let loaded = ToolIcons::load(ui.ctx()).map(Arc::new);
        ui.ctx()
            .data_mut(|data| data.insert_temp(atlas_id, loaded.clone()));
        loaded
    });
    let mut selected = current;
    for (group, label) in GROUPS {
        if !tools.iter().any(|tool| tool.group() == group) {
            continue;
        }
        ui.label(label);
        ui.horizontal_wrapped(|ui| {
            for (index, tool) in tools
                .iter()
                .enumerate()
                .filter(|(_, tool)| tool.group() == group)
            {
                if tool_button(ui, tool.as_ref(), selected == index, icons.as_deref()).clicked() {
                    selected = index;
                }
            }
        });
    }
    (selected != current).then_some(selected)
}

/// Shows the current tool's settings. Returns the tool's new dynamics when
/// the Dynamics popup changed them.
pub(crate) fn context(
    ui: &mut Ui,
    tool: &mut dyn Tool,
    doc: &mut Document,
    same_dynamics: &mut bool,
) -> Option<Dynamics> {
    let mut changed = None;
    ui.add_enabled_ui(!doc.in_tool_gesture(), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong(tool.label());
            let settings = tool.settings();
            if let Some(brush) = settings.brush {
                brush_controls(ui, brush);
            }
            if let Some(radius) = settings.corner_radius {
                ui.label("Corner radius");
                ui.add(DragValue::new(radius).range(0..=MAX_SIZE).suffix(" px"));
            }
            if let Some(angle) = settings.shape_angle {
                ui.label("Rotation");
                ui.add(DragValue::new(angle).range(-180..=180).suffix("°"));
            }
            if let Some(algorithm) = settings.freehand {
                choice(
                    ui,
                    "Freehand",
                    algorithm,
                    &[
                        (FreehandAlgorithm::Regular, "Regular"),
                        (FreehandAlgorithm::PixelPerfect, "Pixel-perfect"),
                        (FreehandAlgorithm::Dots, "Dots"),
                    ],
                );
            }
            if let Some(dynamics) = settings.dynamics
                && dynamics_controls(ui, dynamics, same_dynamics)
            {
                changed = Some(*dynamics);
            }
            let paints = settings.ink.is_some();
            match settings.ink {
                Some(ToolInk::Paint(options)) => {
                    choice(
                        ui,
                        "Ink",
                        &mut options.ink,
                        &[
                            (InkType::Simple, "Simple"),
                            (InkType::AlphaCompositing, "Alpha compositing"),
                            (InkType::CopyColor, "Copy color"),
                            (InkType::LockAlpha, "Lock alpha"),
                            (InkType::Shading, "Shading"),
                        ],
                    );
                    if options.ink.has_opacity() {
                        opacity(ui, &mut options.opacity);
                    }
                }
                Some(ToolInk::Effect(value)) => opacity(ui, value),
                None => {}
            }
            if let Some(tolerance) = settings.tolerance {
                ui.label("Tolerance");
                ui.add(DragValue::new(tolerance).range(0..=255));
            }
            if let Some(contiguous) = settings.contiguous {
                ui.checkbox(contiguous, "Contiguous");
            }
            if let Some(connectivity) = settings.connectivity {
                choice(
                    ui,
                    "Pixel connectivity",
                    connectivity,
                    &[
                        (Connectivity::Four, "4-connected"),
                        (Connectivity::Eight, "8-connected"),
                    ],
                );
            }
            if let Some(stop_at_grid) = settings.stop_at_grid {
                ui.checkbox(stop_at_grid, "Stop at grid");
            }
            if paints {
                symmetry_controls(ui, doc);
            }
        });
    });
    changed
}

/// A row's sensor after its `choice` button is pressed: the selected
/// sensor turns the row off.
fn toggled(current: DynamicsSource, choice: DynamicsSource) -> DynamicsSource {
    if current == choice {
        DynamicsSource::Off
    } else {
        choice
    }
}

/// A threshold from whole percentages.
fn percent_threshold(low: u8, high: u8) -> Threshold {
    Threshold::new(f32::from(low) / 100.0, f32::from(high) / 100.0)
}

fn percent(value: f32) -> u8 {
    (value * 100.0).round() as u8
}

/// The Dynamics popup. Returns whether it changed `dynamics`.
fn dynamics_controls(ui: &mut Ui, dynamics: &mut Dynamics, same: &mut bool) -> bool {
    let before = *dynamics;
    let button = Button::new("Dynamics").selected(dynamics.uses_sensor());
    let config = egui::containers::menu::MenuConfig::new()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let (response, _) = egui::containers::menu::MenuButton::from_button(button)
        .config(config)
        .ui(ui, |ui| {
            ui.horizontal(|ui| {
                let mut on = dynamics.stabilizer();
                if ui.checkbox(&mut on, "Stabilizer").changed() {
                    dynamics.set_stabilizer(on);
                }
                let mut distance = dynamics.stabilizer_distance();
                let field = DragValue::new(&mut distance)
                    .range(STABILIZER_DISTANCE)
                    .suffix(" px");
                if ui
                    .add_enabled(on, field)
                    .on_hover_text("How far the stroke trails the pointer")
                    .changed()
                {
                    dynamics.set_stabilizer_distance(distance);
                }
            });
            ui.separator();
            type Row = (
                &'static str,
                DynamicsSource,
                fn(&mut Dynamics, DynamicsSource),
            );
            let rows: [Row; 3] = [
                ("Size", dynamics.size(), Dynamics::set_size),
                ("Angle", dynamics.angle(), Dynamics::set_angle),
                ("Gradient", dynamics.gradient(), Dynamics::set_gradient),
            ];
            egui::Grid::new("dynamics_rows").show(ui, |ui| {
                for (label, current, set) in rows {
                    ui.label(label);
                    for (choice, name) in [
                        (DynamicsSource::Pressure, "Pressure"),
                        (DynamicsSource::Velocity, "Velocity"),
                    ] {
                        if ui.selectable_label(current == choice, name).clicked() {
                            set(dynamics, toggled(current, choice));
                        }
                    }
                    ui.end_row();
                }
            });
            ui.separator();
            ui.label("Sensor threshold");
            egui::Grid::new("dynamics_thresholds").show(ui, |ui| {
                type ThresholdRow = (&'static str, Threshold, fn(&mut Dynamics, Threshold));
                let thresholds: [ThresholdRow; 2] = [
                    (
                        "Pressure",
                        dynamics.pressure_threshold(),
                        Dynamics::set_pressure_threshold,
                    ),
                    (
                        "Velocity",
                        dynamics.velocity_threshold(),
                        Dynamics::set_velocity_threshold,
                    ),
                ];
                for (label, threshold, set) in thresholds {
                    ui.label(label);
                    let (mut low, mut high) = (percent(threshold.low()), percent(threshold.high()));
                    let low_changed = ui
                        .add(DragValue::new(&mut low).range(0..=high).suffix("%"))
                        .on_hover_text("Input at or below this gives the minimum")
                        .changed();
                    let high_changed = ui
                        .add(DragValue::new(&mut high).range(low..=100).suffix("%"))
                        .on_hover_text("Input at or above this gives the maximum")
                        .changed();
                    if low_changed || high_changed {
                        set(dynamics, percent_threshold(low, high));
                    }
                    ui.end_row();
                }
            });
            ui.separator();
            egui::Grid::new("dynamics_minimums").show(ui, |ui| {
                ui.label("Minimum size");
                let mut size = dynamics.min_size();
                if ui
                    .add(DragValue::new(&mut size).range(1..=MAX_SIZE).suffix(" px"))
                    .on_hover_text("The size at the lowest input; the brush size is the maximum")
                    .changed()
                {
                    dynamics.set_min_size(size);
                }
                ui.end_row();
                ui.label("Minimum angle");
                let mut angle = dynamics.min_angle();
                if ui
                    .add(DragValue::new(&mut angle).range(MIN_ANGLE).suffix("°"))
                    .on_hover_text("The angle at the lowest input; the brush angle is the maximum")
                    .changed()
                {
                    dynamics.set_min_angle(angle);
                }
                ui.end_row();
            });
            ui.label("The gradient goes from the background to the foreground color.");
            ui.separator();
            ui.checkbox(same, "Same in all tools")
                .on_hover_text("Apply changes to the pencil, eraser, blur and jumble tools");
        });
    response.on_hover_text("Pressure and velocity dynamics, and the stabilizer");
    *dynamics != before
}

fn brush_controls(ui: &mut Ui, brush: &mut Brush) {
    let (mut kind, mut size, mut angle) = (brush.kind(), brush.size(), brush.angle());
    choice(
        ui,
        "Brush shape",
        &mut kind,
        &[
            (BrushType::Circle, "Circle"),
            (BrushType::Square, "Square"),
            (BrushType::Line, "Line"),
        ],
    );
    ui.label("Size");
    ui.add(DragValue::new(&mut size).range(1..=MAX_SIZE).suffix(" px"));
    if size > 1 && matches!(kind, BrushType::Square | BrushType::Line) {
        ui.label("Angle");
        ui.add(DragValue::new(&mut angle).range(0..=360).suffix("°"));
    }
    if (kind, size, angle) != (brush.kind(), brush.size(), brush.angle()) {
        *brush = Brush::new(kind, size, angle);
    }
    if brush.kind() == BrushType::Image {
        for (transform, label, hint) in [
            (
                BrushTransform::FlipX,
                "Flip X",
                "Flip the brush horizontally",
            ),
            (BrushTransform::FlipY, "Flip Y", "Flip the brush vertically"),
            (
                BrushTransform::FlipDiagonal,
                "Flip D",
                "Flip the brush across its diagonal",
            ),
            (
                BrushTransform::Rotate,
                "Rotate",
                "Turn the brush a quarter clockwise",
            ),
        ] {
            if ui.button(label).on_hover_text(hint).clicked() {
                // A flip or turn keeps the pixel count, so it cannot fail.
                let _ = brush.transform(transform);
            }
        }
    }
}

fn opacity(ui: &mut Ui, value: &mut u8) {
    ui.label("Opacity");
    ui.add(DragValue::new(value).range(0..=255));
}

fn symmetry_controls(ui: &mut Ui, doc: &mut Document) {
    let before = doc.symmetry();
    let mut symmetry = before;
    ui.menu_button("Symmetry", |ui| {
        choice(
            ui,
            "Rotation",
            &mut symmetry.rotation,
            &[
                (Rotation::None, "None"),
                (Rotation::Half, "180°"),
                (Rotation::Quarter, "90°"),
            ],
        );
        ui.add_enabled_ui(symmetry.rotation == Rotation::None, |ui| {
            ui.checkbox(&mut symmetry.horizontal, "Left and right");
            ui.checkbox(&mut symmetry.vertical, "Above and below");
            ui.checkbox(&mut symmetry.diagonal_45, "Rising diagonal");
            ui.checkbox(&mut symmetry.diagonal_135, "Falling diagonal");
        });
        ui.horizontal(|ui| {
            ui.label("Axis X");
            ui.add(DragValue::new(&mut symmetry.x).range(0..=i32::from(doc.sprite().width)));
            ui.label("Axis Y");
            ui.add(DragValue::new(&mut symmetry.y).range(0..=i32::from(doc.sprite().height)));
        });
    });
    if symmetry != before {
        doc.set_symmetry(symmetry);
    }
}

fn choice<T: Copy + PartialEq>(ui: &mut Ui, label: &str, value: &mut T, options: &[(T, &str)]) {
    let selected = options.iter().find(|(option, _)| option == value);
    ComboBox::from_label(label)
        .selected_text(selected.map_or("", |(_, name)| *name))
        .show_ui(ui, |ui| {
            for &(option, name) in options {
                ui.selectable_value(value, option, name);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_codecs::Project;
    use pixelee_core::{Depth, Image, Rect, Rgba, Sprite};
    use pixelee_editor::tools::{self, Symmetry};

    const RED: Rgba = [255, 0, 0, 255];
    const BLUE: Rgba = [0, 0, 255, 255];

    fn document(width: u16, height: u16, mut color: impl FnMut(u16, u16) -> Rgba) -> Document {
        let mut image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
        for y in 0..height {
            for x in 0..width {
                image.set_pixel(x, y, &color(x, y));
            }
        }
        Document::new(Project::new(Sprite::from_image(image).unwrap()))
    }

    fn pixel(doc: &Document, x: u16, y: u16) -> Rgba {
        doc.sprite()
            .image(doc.frame(), doc.layer().unwrap())
            .unwrap()
            .pixel(x, y)
            .unwrap()
            .try_into()
            .unwrap()
    }

    #[test]
    fn toolbox_icons_cover_every_builtin_tool() {
        let sheet = png_codec::decode(TOOL_SHEET)
            .unwrap()
            .render(0, None, false)
            .unwrap();
        let size = Vec2::new(f32::from(sheet.width()), f32::from(sheet.height()));
        let bounds = tool_icon_bounds(size).unwrap();
        let mut used = Vec::new();
        for tool in tools::all() {
            let rect = bounds
                .get(tool.id())
                .unwrap_or_else(|| panic!("missing icon for {}", tool.id()));
            assert!(!used.contains(rect), "reused icon bounds for {}", tool.id());
            used.push(*rect);
            let left = (rect.min.x * size.x).round() as u16;
            let top = (rect.min.y * size.y).round() as u16;
            let right = (rect.max.x * size.x).round() as u16;
            let bottom = (rect.max.y * size.y).round() as u16;
            assert!(right <= sheet.width() && bottom <= sheet.height());
            assert!(
                (top..bottom).any(|y| (left..right).any(|x| sheet.pixel(x, y).unwrap()[3] > 0)),
                "blank icon for {}",
                tool.id()
            );
        }
    }

    #[test]
    fn every_builtin_tool_has_a_group_and_a_renderable_context() {
        let mut tools = tools::all();
        let counts = GROUPS.map(|(group, _)| tools.iter().filter(|t| t.group() == group).count());
        assert_eq!(counts, [5, 7, 5, 2, 3]);
        assert_eq!(counts.iter().sum::<usize>(), tools.len());

        let mut doc = document(4, 4, |_, _| BLUE);
        let egui = egui::Context::default();
        for index in 0..tools.len() {
            let mut frame = egui.run_ui(egui::RawInput::default(), |ui| {
                assert!(select(ui, &tools, index).is_none());
                context(ui, tools[index].as_mut(), &mut doc, &mut true);
            });
            frame.textures_delta.clear();
        }
        assert!(!doc.session().dirty());
    }

    #[test]
    fn context_settings_configure_the_live_stroke_and_preserve_undo() {
        let mut doc = document(12, 8, |_, _| BLUE);
        let mut tools = tools::all();
        let pencil = tools.iter_mut().find(|tool| tool.id() == "pencil").unwrap();
        let settings = pencil.settings();
        *settings.brush.unwrap() = Brush::new(BrushType::Line, 5, 90);
        let Some(ToolInk::Paint(ink)) = settings.ink else {
            panic!("pencil should expose ink and opacity");
        };
        ink.ink = InkType::AlphaCompositing;
        ink.opacity = 128;
        doc.set_symmetry(Symmetry {
            horizontal: true,
            x: 6,
            ..Symmetry::default()
        });
        doc.press(pencil.as_mut(), (2, 3), RED).unwrap();
        doc.release(pencil.as_mut(), RED).unwrap();

        for y in 0..8 {
            for x in 0..12 {
                let expected = if (x == 2 || x == 9) && (1..=5).contains(&y) {
                    [128, 0, 127, 255]
                } else {
                    BLUE
                };
                assert_eq!(pixel(&doc, x, y), expected, "pixel ({x}, {y})");
            }
        }
        assert!(doc.undo().is_some());
        assert_eq!(pixel(&doc, 9, 3), BLUE);
        assert!(doc.undo().is_none());
    }

    #[test]
    fn context_freehand_setting_changes_corner_pixels() {
        let mut doc = document(4, 3, |_, _| [0; 4]);
        let mut pencil = tools::Brush::pencil();
        *pencil.settings().freehand.unwrap() = FreehandAlgorithm::PixelPerfect;
        doc.press(&mut pencil, (0, 0), RED).unwrap();
        for point in [(1, 0), (1, 1), (2, 1), (2, 2), (3, 2)] {
            doc.drag(&mut pencil, point, RED).unwrap();
        }
        doc.release(&mut pencil, RED).unwrap();

        assert_eq!(pixel(&doc, 0, 0), RED);
        assert_eq!(pixel(&doc, 1, 0), [0; 4]);
        assert_eq!(pixel(&doc, 1, 1), RED);
        assert_eq!(pixel(&doc, 2, 1), [0; 4]);
        assert_eq!(pixel(&doc, 3, 2), RED);
    }

    #[test]
    fn context_tolerance_applies_to_bucket_and_wand() {
        let source = |x, _| match x {
            0 => [100, 0, 0, 255],
            1 => [105, 0, 0, 255],
            _ => BLUE,
        };
        let mut doc = document(3, 1, source);
        let mut bucket = tools::PaintBucket::default();
        *bucket.settings().tolerance.unwrap() = 10;
        doc.press(&mut bucket, (0, 0), RED).unwrap();
        doc.release(&mut bucket, RED).unwrap();
        assert_eq!([0, 1, 2].map(|x| pixel(&doc, x, 0)), [RED, RED, BLUE]);

        let mut doc = document(3, 1, source);
        let mut wand = tools::MagicWand::default();
        *wand.settings().tolerance.unwrap() = 10;
        doc.press(&mut wand, (0, 0), RED).unwrap();
        doc.release(&mut wand, RED).unwrap();
        assert_eq!(
            doc.selection(),
            Some(Rect {
                x: 0,
                y: 0,
                w: 2,
                h: 1
            })
        );
        assert!(!doc.session().dirty());
    }

    #[test]
    fn context_fill_options_reach_the_bucket() {
        // A diagonal pair of red pixels, split by a grid line at x = 2.
        let source = |x, y| if x == y { RED } else { BLUE };
        let mut bucket = tools::PaintBucket::default();
        let settings = bucket.settings();
        *settings.connectivity.unwrap() = Connectivity::Eight;
        *settings.contiguous.unwrap() = true;
        *settings.stop_at_grid.unwrap() = true;
        let mut doc = document(4, 4, source);
        let mut sprite = doc.sprite().clone();
        sprite.set_grid(pixelee_core::SpriteGrid::new(0, 0, 2, 2));
        doc.replace_sprite(sprite).unwrap();
        doc.press(&mut bucket, (0, 0), [0, 255, 0, 255]).unwrap();
        doc.release(&mut bucket, [0, 255, 0, 255]).unwrap();
        let green = [0, 255, 0, 255];
        assert_eq!(
            [0, 1, 2, 3].map(|i| pixel(&doc, i, i)),
            [green, green, RED, RED]
        );
        assert!(tools::MagicWand::default().settings().contiguous.is_some());
    }

    #[test]
    fn context_shape_options_reach_the_rectangle() {
        let mut doc = document(7, 7, |_, _| [0; 4]);
        let mut rectangle = tools::ShapeTool::rectangle();
        let settings = rectangle.settings();
        *settings.corner_radius.unwrap() = 2;
        *settings.shape_angle.unwrap() = 90;
        doc.press(&mut rectangle, (0, 1), RED).unwrap();
        doc.drag(&mut rectangle, (6, 5), RED).unwrap();
        doc.release(&mut rectangle, RED).unwrap();
        // The 7 by 5 outline stands upright as 5 by 7, without its corner
        // pixels.
        assert_eq!(pixel(&doc, 3, 0), RED);
        assert_eq!(pixel(&doc, 1, 3), RED);
        assert_eq!(pixel(&doc, 1, 0), [0; 4]);
        assert_eq!(pixel(&doc, 5, 6), [0; 4]);
        assert_eq!(pixel(&doc, 0, 3), [0; 4]);
        let ellipse = &mut tools::ShapeTool::ellipse();
        assert!(ellipse.settings().corner_radius.is_none());
        assert!(ellipse.settings().shape_angle.is_some());
    }

    #[test]
    fn dynamics_rows_toggle_and_thresholds_use_percentages() {
        use pixelee_editor::tools::DynamicsSource::{Off, Pressure, Velocity};
        assert_eq!(toggled(Off, Pressure), Pressure);
        assert_eq!(toggled(Off, Velocity), Velocity);
        assert_eq!(toggled(Pressure, Pressure), Off);
        assert_eq!(toggled(Pressure, Velocity), Velocity);
        assert_eq!(toggled(Velocity, Velocity), Off);
        assert_eq!(toggled(Velocity, Pressure), Pressure);
        let threshold = percent_threshold(25, 75);
        assert_eq!((threshold.low(), threshold.high()), (0.25, 0.75));
        assert_eq!(percent(0.254), 25);
        assert_eq!(percent(0.256), 26);
        assert_eq!(percent(1.0), 100);
    }

    #[test]
    fn the_context_bar_reports_no_dynamics_change_without_input() {
        let ctx = egui::Context::default();
        let mut doc = document(4, 4, |_, _| [0; 4]);
        let mut same = true;
        for mut tool in [
            Box::new(tools::Brush::pencil()) as Box<dyn Tool>,
            Box::new(tools::PaintBucket::default()),
        ] {
            let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert_eq!(context(ui, tool.as_mut(), &mut doc, &mut same), None);
            });
            frame.textures_delta.clear();
        }
        assert!(same);
    }

    /// The centre of the first text shape that reads `text`.
    fn text_center(output: &egui::FullOutput, text: &str) -> Option<Pos2> {
        output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(shape) if shape.galley.text() == text => {
                    Some(shape.visual_bounding_rect().center())
                }
                _ => None,
            })
    }

    #[test]
    fn the_dynamics_popup_changes_the_tool_and_reports_it() {
        let ctx = egui::Context::default();
        let mut doc = document(4, 4, |_, _| [0; 4]);
        let mut pencil = tools::Brush::pencil();
        let mut same = true;
        let mut frame = |events: Vec<egui::Event>, changed: &mut Option<Dynamics>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    if let Some(dynamics) = context(ui, &mut pencil, &mut doc, &mut same) {
                        *changed = Some(dynamics);
                    }
                },
            );
            output.textures_delta.clear();
            output
        };
        let click = |at: Pos2| {
            [
                vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                }],
            ]
        };
        let mut changed = None;
        let output = frame(Vec::new(), &mut changed);
        let button = text_center(&output, "Dynamics").expect("the Dynamics button");
        for events in click(button) {
            frame(events, &mut changed);
        }
        let output = frame(Vec::new(), &mut changed);
        assert_eq!(changed, None);
        // The first Pressure choice is the Size row.
        let pressure = text_center(&output, "Pressure").expect("the open popup");
        for events in click(pressure) {
            frame(events, &mut changed);
        }
        let mut expected = Dynamics::default();
        expected.set_size(DynamicsSource::Pressure);
        assert_eq!(changed, Some(expected));
        assert_eq!(pencil.dynamics(), expected);
    }
}
