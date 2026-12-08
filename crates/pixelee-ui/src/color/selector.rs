// SPDX-License-Identifier: GPL-2.0-only

use std::f32::consts::TAU;

use egui::{
    Color32, ComboBox, Mesh, Pos2, Rect, Response, Sense, Shape, Slider, Ui, Vec2,
    ecolor::{hsv_from_rgb, rgb_from_hsv},
};
use pixelee_core::Rgba;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Spectrum,
    Wheel,
    #[default]
    Rgb,
    Hsv,
    Gray,
}

impl Mode {
    const ALL: [Self; 5] = [
        Self::Spectrum,
        Self::Wheel,
        Self::Rgb,
        Self::Hsv,
        Self::Gray,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Spectrum => "Spectrum",
            Self::Wheel => "Wheel",
            Self::Rgb => "RGB",
            Self::Hsv => "HSV",
            Self::Gray => "Gray",
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Hsv {
    hue: f32,
    saturation: f32,
    value: f32,
}

impl Hsv {
    fn sync(&mut self, rgb: [u8; 3]) {
        let (hue, saturation, value) = hsv_from_rgb(rgb.map(|channel| f32::from(channel) / 255.0));
        if saturation > 0.0 {
            self.hue = hue;
        }
        self.saturation = saturation;
        self.value = value;
    }

    fn rgb(self) -> [u8; 3] {
        rgb_from_hsv((self.hue, self.saturation, self.value))
            .map(|channel| (channel * 255.0).round() as u8)
    }

    fn preview(self) -> Color32 {
        let [r, g, b] = self.rgb();
        Color32::from_rgb(r, g, b)
    }
}

#[derive(Default)]
pub(super) struct Selector {
    mode: Mode,
    hsv: Hsv,
    last_rgb: Option<[u8; 3]>,
}

impl Selector {
    pub(super) fn show(&mut self, ui: &mut Ui, color: &mut Rgba) -> bool {
        let before = *color;
        self.sync(color);
        ComboBox::from_label("Color selector")
            .selected_text(self.mode.label())
            .show_ui(ui, |ui| {
                for mode in Mode::ALL {
                    ui.selectable_value(&mut self.mode, mode, mode.label());
                }
            });

        match self.mode {
            Mode::Spectrum => {
                if let Some(hsv) = spectrum(ui, self.hsv) {
                    self.apply_hsv(color, hsv);
                }
            }
            Mode::Wheel => {
                let mut hsv = wheel(ui, self.hsv).unwrap_or(self.hsv);
                percent(ui, "Value", &mut hsv.value);
                self.apply_hsv(color, hsv);
            }
            Mode::Rgb => {
                for (label, channel) in ["Red", "Green", "Blue"].into_iter().zip(color.iter_mut()) {
                    ui.add(Slider::new(channel, 0..=255).text(label));
                }
            }
            Mode::Hsv => {
                let mut hsv = self.hsv;
                let mut degrees = hsv.hue * 360.0;
                if ui
                    .add(
                        Slider::new(&mut degrees, 0.0..=360.0)
                            .fixed_decimals(0)
                            .suffix("°")
                            .text("Hue"),
                    )
                    .changed()
                {
                    hsv.hue = (degrees / 360.0).rem_euclid(1.0);
                }
                percent(ui, "Saturation", &mut hsv.saturation);
                percent(ui, "Value", &mut hsv.value);
                self.apply_hsv(color, hsv);
            }
            Mode::Gray => {
                let mut gray = color[0].max(color[1]).max(color[2]);
                if ui
                    .add(Slider::new(&mut gray, 0..=255).text("Gray"))
                    .changed()
                {
                    color[..3].fill(gray);
                }
            }
        }
        ui.add(Slider::new(&mut color[3], 0..=255).text("Alpha"));
        *color != before
    }

    fn sync(&mut self, &[r, g, b, _]: &Rgba) {
        let rgb = [r, g, b];
        if self.last_rgb != Some(rgb) {
            self.hsv.sync(rgb);
            self.last_rgb = Some(rgb);
        }
    }

    fn apply_hsv(&mut self, color: &mut Rgba, hsv: Hsv) {
        let rgb = hsv.rgb();
        color[..3].copy_from_slice(&rgb);
        self.hsv = hsv;
        self.last_rgb = Some(rgb);
    }
}

fn percent(ui: &mut Ui, label: &str, value: &mut f32) {
    let mut percent = *value * 100.0;
    if ui
        .add(
            Slider::new(&mut percent, 0.0..=100.0)
                .fixed_decimals(0)
                .suffix("%")
                .text(label),
        )
        .changed()
    {
        *value = percent / 100.0;
    }
}

fn pick_position(response: &Response) -> Option<Pos2> {
    (response.clicked() || response.is_pointer_button_down_on())
        .then(|| response.interact_pointer_pos())
        .flatten()
}

// Match LibreSprite's white to saturated hues to black spectrum.
fn spectrum_sample(horizontal: f32, vertical: f32) -> Hsv {
    Hsv {
        hue: horizontal.clamp(0.0, 1.0),
        saturation: (2.0 * vertical).clamp(0.0, 1.0),
        value: (2.0 * (1.0 - vertical)).clamp(0.0, 1.0),
    }
}

fn spectrum(ui: &mut Ui, hsv: Hsv) -> Option<Hsv> {
    let size = Vec2::new(ui.available_width().clamp(1.0, 320.0), 72.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let selected = pick_position(&response).map(|position| {
        spectrum_sample(
            (position.x - rect.left()) / rect.width(),
            (position.y - rect.top()) / rect.height(),
        )
    });
    if ui.is_rect_visible(rect) {
        let mut mesh = Mesh::default();
        for row in 0..=2 {
            let vertical = row as f32 / 2.0;
            for col in 0..=6 {
                let horizontal = col as f32 / 6.0;
                mesh.colored_vertex(
                    rect.min + Vec2::new(horizontal * rect.width(), vertical * rect.height()),
                    spectrum_sample(horizontal, vertical).preview(),
                );
            }
        }
        for row in 0..2 {
            for col in 0..6 {
                let top = row * 7 + col;
                mesh.add_triangle(top, top + 1, top + 7);
                mesh.add_triangle(top + 1, top + 8, top + 7);
            }
        }
        ui.painter().add(Shape::mesh(mesh));
        let hsv = selected.unwrap_or(hsv);
        let lightness = (1.0 - hsv.saturation / 2.0) * hsv.value;
        let position =
            rect.min + Vec2::new(hsv.hue * rect.width(), (1.0 - lightness) * rect.height());
        marker(ui, position);
    }
    selected
}

const WHEEL_HUE_OFFSET: f32 = 1.0 / 12.0;

fn wheel_sample(offset: Vec2, radius: f32, center_hue: f32) -> Hsv {
    let distance = offset.length();
    let hue = if distance < 0.001 {
        center_hue
    } else {
        ((-offset.y).atan2(offset.x) / TAU + WHEEL_HUE_OFFSET).rem_euclid(1.0)
    };
    Hsv {
        hue,
        saturation: (distance / radius).min(1.0),
        value: 1.0,
    }
}

fn wheel_offset(hsv: Hsv, radius: f32) -> Vec2 {
    let angle = (hsv.hue - WHEEL_HUE_OFFSET) * TAU;
    Vec2::new(angle.cos(), -angle.sin()) * (hsv.saturation * radius)
}

fn wheel(ui: &mut Ui, hsv: Hsv) -> Option<Hsv> {
    let diameter = ui.available_width().clamp(1.0, 144.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click_and_drag());
    let center = rect.center();
    let radius = diameter / 2.0;
    let selected = pick_position(&response)
        .filter(|position| {
            ui.input(|input| input.pointer.press_origin())
                .unwrap_or(*position)
                .distance(center)
                <= radius
        })
        .map(|position| wheel_sample(position - center, radius, hsv.hue));
    if ui.is_rect_visible(rect) {
        wheel_mesh(ui, rect, radius);
        marker(ui, center + wheel_offset(selected.unwrap_or(hsv), radius));
    }
    selected
}

fn wheel_mesh(ui: &Ui, rect: Rect, radius: f32) {
    const SEGMENTS: u32 = 72;
    let mut mesh = Mesh::default();
    let center = rect.center();
    mesh.colored_vertex(center, Color32::WHITE);
    for segment in 0..SEGMENTS {
        let hue = segment as f32 / SEGMENTS as f32;
        let hsv = Hsv {
            hue,
            saturation: 1.0,
            value: 1.0,
        };
        mesh.colored_vertex(center + wheel_offset(hsv, radius), hsv.preview());
        mesh.add_triangle(0, segment + 1, (segment + 1) % SEGMENTS + 1);
    }
    ui.painter().add(Shape::mesh(mesh));
}

fn marker(ui: &Ui, position: Pos2) {
    ui.painter()
        .circle_stroke(position, 4.0, (2.0, Color32::BLACK));
    ui.painter()
        .circle_stroke(position, 4.0, (1.0, Color32::WHITE));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectrum_click_changes_rgb_without_changing_alpha() {
        use egui::{Context, Event, Modifiers, PointerButton, RawInput};

        let context = Context::default();
        let mut color = [23, 45, 67, 108];
        let mut selector = Selector {
            mode: Mode::Spectrum,
            ..Selector::default()
        };
        let mut pass = |events| {
            let mut changed = false;
            let mut output = context.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 240.0))),
                    events,
                    ..RawInput::default()
                },
                |ui| changed = selector.show(ui, &mut color),
            );
            let spectrum = output.shapes.iter().find_map(|shape| match &shape.shape {
                Shape::Mesh(mesh) if mesh.vertices.len() == 21 => Some(mesh.calc_bounds()),
                _ => None,
            });
            output.textures_delta.clear();
            (changed, spectrum, color)
        };

        let (changed, spectrum, original) = pass(Vec::new());
        assert!(!changed);
        assert_eq!(original, [23, 45, 67, 108]);
        let spectrum = spectrum.unwrap();
        let pos = Pos2::new(
            spectrum.left() + spectrum.width() / 3.0,
            spectrum.center().y,
        );
        let click = |pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        let (pressed, _, _) = pass(vec![Event::PointerMoved(pos), click(true)]);
        let (released, _, result) = pass(vec![click(false)]);
        assert!(pressed || released);
        assert_eq!(result, [0, 255, 0, 108]);
    }

    #[test]
    fn hsv_roundtrip_preserves_srgb_bytes_and_alpha() {
        let mut selector = Selector::default();
        for r in [0, 1, 62, 126, 255] {
            for g in [0, 2, 85, 191, 255] {
                for b in [0, 3, 109, 245, 255] {
                    let expected = [r, g, b, 37];
                    let mut color = expected;
                    selector.sync(&color);
                    selector.apply_hsv(&mut color, selector.hsv);
                    assert_eq!(color, expected);
                }
            }
        }
    }

    #[test]
    fn keeps_hsv_controls_through_gray_black_and_alpha_only_changes() {
        let mut selector = Selector::default();
        let mut color = [255, 0, 255, 42];
        selector.sync(&color);
        let hue = selector.hsv.hue;
        let gray = Hsv {
            saturation: 0.0,
            value: 0.5,
            ..selector.hsv
        };
        selector.apply_hsv(&mut color, gray);
        assert_eq!(color, [128, 128, 128, 42]);
        assert_eq!(selector.hsv.hue, hue);
        let black = Hsv {
            saturation: 1.0,
            value: 0.0,
            ..selector.hsv
        };
        selector.apply_hsv(&mut color, black);
        color[3] = 0;
        selector.sync(&color);
        assert_eq!(selector.hsv.saturation, 1.0);
        let magenta = Hsv {
            value: 1.0,
            ..selector.hsv
        };
        selector.apply_hsv(&mut color, magenta);
        assert_eq!(color, [255, 0, 255, 0]);
    }

    #[test]
    fn graphical_pick_coordinates_match_spectrum_and_wheel_anchors() {
        assert_eq!(spectrum_sample(0.0, 0.0).rgb(), [255; 3]);
        assert_eq!(spectrum_sample(1.0 / 3.0, 0.5).rgb(), [0, 255, 0]);
        assert_eq!(spectrum_sample(0.25, 1.0).rgb(), [0; 3]);
        assert_eq!(
            wheel_sample(Vec2::new(0.0, -10.0), 10.0, 0.0).rgb(),
            [0, 255, 0]
        );
        assert_eq!(wheel_sample(Vec2::ZERO, 10.0, 0.8).rgb(), [255; 3]);
        assert_eq!(wheel_sample(Vec2::ZERO, 10.0, 0.8).hue, 0.8);
        let hsv = Hsv {
            hue: 0.6,
            saturation: 0.7,
            value: 1.0,
        };
        assert_eq!(
            wheel_sample(wheel_offset(hsv, 10.0), 10.0, 0.0).rgb(),
            hsv.rgb()
        );
    }
}
