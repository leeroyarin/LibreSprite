// SPDX-License-Identifier: GPL-2.0-only

//! Brush dynamics and the stabilizer (P25). Expected values follow the
//! decisions in docs/migration/tasks/P25.md.

use pixelee_codecs::Project;
use pixelee_core::{Brush as Shape, BrushType, Cel, CelRange, Depth, Image, Rgba, Sprite};
use pixelee_editor::tools::{
    Brush, Dynamics, DynamicsSource, Sensor, Stabilizer, Threshold, VelocityMeter,
};
use pixelee_editor::{Button, Document, Modifiers, Tool};

const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];

fn document(width: u16, height: u16) -> Document {
    let image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
    Document::new(Project::new(Sprite::from_image(image).unwrap()))
}

fn pixels(document: &Document, frame: u16) -> Vec<Rgba> {
    let sprite = document.sprite();
    let Some(image) = sprite.image(frame, document.layer().unwrap()) else {
        return Vec::new();
    };
    (0..sprite.height)
        .flat_map(|y| (0..sprite.width).map(move |x| (x, y)))
        .map(|(x, y)| image.pixel(x, y).unwrap().try_into().unwrap())
        .collect()
}

fn painted(document: &Document) -> Vec<String> {
    let sprite = document.sprite();
    let image = sprite
        .image(document.frame(), document.layer().unwrap())
        .unwrap();
    (0..sprite.height)
        .map(|y| {
            (0..sprite.width)
                .map(|x| {
                    let pixel: Rgba = image.pixel(x, y).unwrap().try_into().unwrap();
                    if pixel[3] == 0 { '.' } else { '#' }
                })
                .collect()
        })
        .collect()
}

fn pressure(value: f32) -> Sensor {
    Sensor {
        pressure: Some(value),
        velocity: None,
    }
}

fn velocity(value: f32) -> Sensor {
    Sensor {
        pressure: None,
        velocity: Some(value),
    }
}

/// Presses and releases once at `at` with `sensor`.
fn dab(document: &mut Document, tool: &mut Brush, at: (u16, u16), sensor: Sensor) {
    document.set_sensor(sensor);
    document.press(tool, at, RED).unwrap();
    document.release(tool, RED).unwrap();
}

fn stroke(document: &mut Document, tool: &mut Brush, points: &[(u16, u16)]) {
    document.press(tool, points[0], RED).unwrap();
    for &point in &points[1..] {
        document.drag(tool, point, RED).unwrap();
    }
    document.release(tool, RED).unwrap();
}

fn pencil(shape: Shape, change: impl FnOnce(&mut Dynamics)) -> Brush {
    let mut pencil = Brush::pencil();
    pencil.set_shape(shape);
    let mut dynamics = Dynamics::default();
    change(&mut dynamics);
    pencil.set_dynamics(dynamics);
    pencil
}

/// The pixels a plain pencil with `shape` paints at `at`.
fn reference(width: u16, height: u16, shape: Shape, at: (u16, u16)) -> Vec<String> {
    let mut document = document(width, height);
    let mut plain = Brush::pencil();
    plain.set_shape(shape);
    dab(&mut document, &mut plain, at, Sensor::default());
    painted(&document)
}

#[test]
fn thresholds_clamp_order_and_map_input() {
    let threshold = Threshold::new(0.75, 0.25);
    assert_eq!((threshold.low(), threshold.high()), (0.25, 0.75));
    let clamped = Threshold::new(-1.0, 2.0);
    assert_eq!((clamped.low(), clamped.high()), (0.0, 1.0));
    assert_eq!(Threshold::new(f32::NAN, 0.5).low(), 0.0);
    assert_eq!(threshold.apply(0.1), 0.0);
    assert_eq!(threshold.apply(0.25), 0.0);
    assert_eq!(threshold.apply(0.5), 0.5);
    assert_eq!(threshold.apply(0.625), 0.75);
    assert_eq!(threshold.apply(0.75), 1.0);
    assert_eq!(threshold.apply(0.9), 1.0);
    let switch = Threshold::new(0.5, 0.5);
    assert_eq!(switch.apply(0.49), 0.0);
    assert_eq!(switch.apply(0.5), 1.0);
    assert_eq!(Threshold::default(), Threshold::new(0.0, 1.0));
}

#[test]
fn dynamics_map_pressure_and_velocity() {
    let mut dynamics = Dynamics::default();
    assert!(!dynamics.uses_sensor());
    assert!(!dynamics.stabilizer());
    assert_eq!(dynamics.stabilizer_distance(), 8);
    assert_eq!((dynamics.min_size(), dynamics.min_angle()), (1, 0));

    // A row that is off, or whose sensor has no reading, gives the maximum.
    assert_eq!(dynamics.level(DynamicsSource::Off, pressure(0.0)), 1.0);
    assert_eq!(dynamics.level(DynamicsSource::Pressure, velocity(0.0)), 1.0);
    assert_eq!(dynamics.level(DynamicsSource::Velocity, pressure(0.0)), 1.0);

    dynamics.set_pressure_threshold(Threshold::new(0.25, 0.75));
    dynamics.set_velocity_threshold(Threshold::new(0.5, 1.0));
    assert_eq!(dynamics.pressure_threshold(), Threshold::new(0.25, 0.75));
    assert_eq!(dynamics.velocity_threshold(), Threshold::new(0.5, 1.0));
    assert_eq!(dynamics.level(DynamicsSource::Pressure, pressure(0.5)), 0.5);
    assert_eq!(
        dynamics.level(DynamicsSource::Velocity, velocity(0.75)),
        0.5
    );
    assert_eq!(dynamics.level(DynamicsSource::Velocity, velocity(0.4)), 0.0);
    let both = Sensor {
        pressure: Some(0.25),
        velocity: Some(1.0),
    };
    assert_eq!(dynamics.level(DynamicsSource::Pressure, both), 0.0);
    assert_eq!(dynamics.level(DynamicsSource::Velocity, both), 1.0);

    // Size goes from the minimum to the brush size.
    dynamics.set_min_size(2);
    assert_eq!(dynamics.brush_size(10, pressure(0.5)), 10);
    dynamics.set_size(DynamicsSource::Pressure);
    assert!(dynamics.uses_sensor());
    assert_eq!(dynamics.brush_size(10, pressure(0.0)), 2);
    assert_eq!(dynamics.brush_size(10, pressure(0.5)), 6);
    assert_eq!(dynamics.brush_size(10, pressure(1.0)), 10);
    assert_eq!(dynamics.brush_size(10, velocity(0.0)), 10);
    // Sizes and angles round to the nearest whole value.
    assert_eq!(dynamics.brush_size(5, pressure(0.5)), 4);
    assert_eq!(dynamics.brush_size(3, pressure(0.5)), 3);

    // Angle goes from the minimum angle to the brush angle.
    dynamics.set_min_angle(-30);
    assert_eq!(dynamics.brush_angle(90, velocity(0.75)), 90);
    dynamics.set_angle(DynamicsSource::Velocity);
    assert_eq!(dynamics.brush_angle(90, velocity(0.75)), 30);
    assert_eq!(dynamics.brush_angle(90, velocity(0.0)), -30);
    assert_eq!(dynamics.brush_angle(90, pressure(0.0)), 90);
    assert_eq!(dynamics.brush_angle(-25, velocity(0.75)), -28);
    assert_eq!(dynamics.brush_angle(-27, velocity(0.75)), -29);

    // The gradient mixes every channel.
    assert_eq!(dynamics.color(BLUE, RED, pressure(0.5)), RED);
    dynamics.set_gradient(DynamicsSource::Pressure);
    assert_eq!(dynamics.color(BLUE, RED, pressure(0.5)), [128, 0, 128, 255]);
    assert_eq!(
        dynamics.color([0, 0, 0, 0], [200, 100, 50, 255], pressure(0.375)),
        [50, 25, 13, 64]
    );

    // Each row turns off on its own.
    dynamics.set_size(DynamicsSource::Off);
    dynamics.set_angle(DynamicsSource::Off);
    assert!(dynamics.uses_sensor());
    dynamics.set_gradient(DynamicsSource::Off);
    assert!(!dynamics.uses_sensor());
    dynamics.set_angle(DynamicsSource::Pressure);
    assert!(dynamics.uses_sensor());
}

#[test]
fn dynamics_settings_are_clamped() {
    let mut dynamics = Dynamics::default();
    dynamics.set_stabilizer(true);
    assert!(dynamics.stabilizer());
    dynamics.set_stabilizer_distance(0);
    assert_eq!(dynamics.stabilizer_distance(), 1);
    dynamics.set_stabilizer_distance(65);
    assert_eq!(dynamics.stabilizer_distance(), 64);
    dynamics.set_stabilizer_distance(20);
    assert_eq!(dynamics.stabilizer_distance(), 20);
    dynamics.set_min_size(0);
    assert_eq!(dynamics.min_size(), 1);
    dynamics.set_min_size(300);
    assert_eq!(dynamics.min_size(), 256);
    dynamics.set_min_angle(181);
    assert_eq!(dynamics.min_angle(), 180);
    dynamics.set_min_angle(-181);
    assert_eq!(dynamics.min_angle(), -180);
    dynamics.set_min_angle(45);
    assert_eq!(dynamics.min_angle(), 45);
}

#[test]
fn freehand_brush_tools_carry_dynamics_settings() {
    for mut tool in [
        Brush::pencil(),
        Brush::eraser(),
        Brush::blur(),
        Brush::jumble(),
    ] {
        assert_eq!(tool.dynamics(), Dynamics::default());
        let mut dynamics = Dynamics::default();
        dynamics.set_size(DynamicsSource::Velocity);
        dynamics.set_min_size(3);
        *tool.settings().dynamics.unwrap() = dynamics;
        assert_eq!(tool.dynamics(), dynamics);
    }
    let mut pencil = Brush::pencil();
    let mut dynamics = Dynamics::default();
    dynamics.set_stabilizer(true);
    pencil.set_dynamics(dynamics);
    assert_eq!(*pencil.settings().dynamics.unwrap(), dynamics);
}

#[test]
fn pressure_scales_the_brush_size() {
    let square = Shape::new(BrushType::Square, 5, 0);
    let mut tool = pencil(square.clone(), |dynamics| {
        dynamics.set_size(DynamicsSource::Pressure);
        dynamics.set_min_size(1);
    });
    let mut light = document(9, 9);
    dab(&mut light, &mut tool, (4, 4), pressure(0.0));
    assert_eq!(
        painted(&light),
        reference(9, 9, Shape::new(BrushType::Square, 1, 0), (4, 4))
    );
    let mut middle = document(9, 9);
    dab(&mut middle, &mut tool, (4, 4), pressure(0.5));
    assert_eq!(
        painted(&middle),
        reference(9, 9, Shape::new(BrushType::Square, 3, 0), (4, 4))
    );
    let mut full = document(9, 9);
    dab(&mut full, &mut tool, (4, 4), pressure(1.0));
    assert_eq!(painted(&full), reference(9, 9, square.clone(), (4, 4)));
    // A mouse has no pressure, so the row gives the brush size.
    let mut mouse = document(9, 9);
    dab(&mut mouse, &mut tool, (4, 4), Sensor::default());
    assert_eq!(painted(&mouse), reference(9, 9, square, (4, 4)));
    // The tool's own brush is unchanged.
    assert_eq!(tool.shape().size(), 5);
}

#[test]
fn each_pointer_event_uses_its_own_sensor_value() {
    let mut tool = pencil(Shape::new(BrushType::Square, 3, 0), |dynamics| {
        dynamics.set_size(DynamicsSource::Pressure);
    });
    let mut document = document(12, 5);
    document.set_sensor(pressure(0.0));
    document.press(&mut tool, (1, 2), RED).unwrap();
    assert_eq!(
        painted(&document),
        [
            "............",
            "............",
            ".#..........",
            "............",
            "............"
        ]
    );
    // The drag stamps 3×3 squares along the whole line from the press.
    document.set_sensor(pressure(1.0));
    document.drag(&mut tool, (9, 2), RED).unwrap();
    document.release(&mut tool, RED).unwrap();
    assert_eq!(
        painted(&document),
        [
            "............",
            "###########.",
            "###########.",
            "###########.",
            "............"
        ]
    );
}

#[test]
fn velocity_turns_the_brush_angle() {
    let line = Shape::new(BrushType::Line, 5, 90);
    let mut tool = pencil(line.clone(), |dynamics| {
        dynamics.set_angle(DynamicsSource::Velocity);
        dynamics.set_min_angle(0);
    });
    let mut slow = document(9, 9);
    dab(&mut slow, &mut tool, (4, 4), velocity(0.0));
    assert_eq!(
        painted(&slow),
        reference(9, 9, Shape::new(BrushType::Line, 5, 0), (4, 4))
    );
    let mut fast = document(9, 9);
    dab(&mut fast, &mut tool, (4, 4), velocity(1.0));
    assert_eq!(painted(&fast), reference(9, 9, line, (4, 4)));
    assert_ne!(painted(&slow), painted(&fast));
}

#[test]
fn the_gradient_row_mixes_the_background_into_the_paint_color() {
    let mut tool = pencil(Shape::default(), |dynamics| {
        dynamics.set_gradient(DynamicsSource::Pressure);
    });
    let mut document = document(4, 1);
    document.set_background_color(BLUE);
    dab(&mut document, &mut tool, (0, 0), pressure(0.0));
    dab(&mut document, &mut tool, (1, 0), pressure(0.5));
    dab(&mut document, &mut tool, (2, 0), pressure(1.0));
    // The secondary button paints the background color, so the gradient
    // starts from the foreground color.
    document.set_button(Button::Secondary);
    dab(&mut document, &mut tool, (3, 0), pressure(0.0));
    assert_eq!(pixels(&document, 0), [BLUE, [128, 0, 128, 255], RED, RED]);
    document.set_button(Button::Primary);

    // Only the pencil uses the gradient: the eraser still clears.
    let mut eraser = Brush::eraser();
    let mut dynamics = Dynamics::default();
    dynamics.set_gradient(DynamicsSource::Pressure);
    eraser.set_dynamics(dynamics);
    dab(&mut document, &mut eraser, (1, 0), pressure(0.0));
    assert_eq!(pixels(&document, 0)[1], [0, 0, 0, 0]);
}

#[test]
fn the_eraser_and_effect_tools_size_their_brush_by_the_sensor() {
    let mut eraser = Brush::eraser();
    eraser.set_shape(Shape::new(BrushType::Square, 3, 0));
    let mut dynamics = Dynamics::default();
    dynamics.set_size(DynamicsSource::Pressure);
    eraser.set_dynamics(dynamics);
    let mut document = document(5, 5);
    let mut fill = Brush::pencil();
    fill.set_shape(Shape::new(BrushType::Square, 5, 0));
    dab(&mut document, &mut fill, (2, 2), Sensor::default());
    dab(&mut document, &mut eraser, (2, 2), pressure(0.0));
    assert_eq!(painted(&document)[2], "##.##");
    assert_eq!(painted(&document)[1], "#####");
    dab(&mut document, &mut eraser, (2, 2), pressure(1.0));
    assert_eq!(painted(&document)[1], "#...#");
}

#[test]
fn image_brushes_keep_their_pixels() {
    let mut image = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
    assert!(image.set_pixel(0, 0, &RED));
    assert!(image.set_pixel(1, 1, &BLUE));
    let run = |dynamics: Dynamics| {
        let mut tool = Brush::pencil();
        tool.set_image_brush(Some(Shape::from_image(image.clone(), 0)));
        tool.set_dynamics(dynamics);
        let mut document = document(4, 4);
        dab(&mut document, &mut tool, (1, 1), pressure(0.0));
        pixels(&document, 0)
    };
    let mut dynamics = Dynamics::default();
    dynamics.set_size(DynamicsSource::Pressure);
    dynamics.set_angle(DynamicsSource::Pressure);
    dynamics.set_min_size(1);
    assert_eq!(run(dynamics), run(Dynamics::default()));
}

#[test]
fn stabilizer_follows_the_pointer_like_a_rope() {
    let mut stabilizer = Stabilizer::new(4, (0, 0));
    assert_eq!(stabilizer.position(), (0, 0));
    assert_eq!(stabilizer.follow((3, 0)), None);
    assert_eq!(stabilizer.follow((4, 0)), None);
    assert_eq!(stabilizer.follow((10, 0)), Some((6, 0)));
    assert_eq!(stabilizer.follow((10, 0)), None);
    assert_eq!(stabilizer.follow((6, 8)), Some((6, 4)));
    assert_eq!(stabilizer.position(), (6, 4));
    // A pull shorter than half a pixel keeps the painted pixel.
    assert_eq!(stabilizer.follow((7, 0)), None);
    assert_eq!(stabilizer.position(), (6, 4));
    assert_eq!(stabilizer.follow((6, -1)), Some((6, 3)));
}

#[test]
fn stabilizer_smooths_strokes() {
    let plain = {
        let mut document = document(12, 3);
        let mut tool = Brush::pencil();
        stroke(&mut document, &mut tool, &[(0, 1), (9, 1)]);
        painted(&document)
    };
    assert_eq!(plain[1], "##########..");

    let mut tool = pencil(Shape::default(), |dynamics| {
        dynamics.set_stabilizer(true);
        dynamics.set_stabilizer_distance(3);
    });
    let mut document = document(12, 3);
    // The painted point trails three pixels behind and does not jump to
    // the pointer on release.
    stroke(&mut document, &mut tool, &[(0, 1), (2, 1), (9, 1)]);
    assert_eq!(painted(&document)[1], "#######.....");

    // A jittery path inside the distance paints nothing more.
    let mut jitter = document_with_dot();
    stroke(
        &mut jitter,
        &mut tool,
        &[(5, 1), (6, 0), (4, 2), (7, 1), (3, 1), (5, 2)],
    );
    assert_eq!(
        painted(&jitter),
        ["............", ".....#......", "............"]
    );

    // A Shift straight line ignores the stabilizer.
    let mut straight = document_with_dot();
    straight.set_modifiers(Modifiers {
        straight_line: true,
        ..Modifiers::default()
    });
    stroke(&mut straight, &mut tool, &[(1, 1)]);
    stroke(&mut straight, &mut tool, &[(9, 1)]);
    assert_eq!(painted(&straight)[1], ".#########..");
}

fn document_with_dot() -> Document {
    document(12, 3)
}

#[test]
fn velocity_meter_measures_smoothed_screen_speed() {
    let mut meter = VelocityMeter::default();
    // Without a press, the first sample starts the stroke.
    assert_eq!(meter.movement((0.0, 0.0), 1.0), 0.0);
    assert_eq!(meter.press((0.0, 0.0), 0.0), 0.0);
    // 500 points a second is half speed; each sample moves halfway.
    assert_eq!(meter.movement((300.0, 400.0), 1.0), 0.25);
    assert_eq!(meter.movement((300.0, 900.0), 2.0), 0.375);
    // No time passed: the value stays.
    assert_eq!(meter.movement((900.0, 900.0), 2.0), 0.375);
    // Speeds above full count as full.
    assert_eq!(meter.movement((5900.0, 900.0), 3.0), 0.6875);
    assert_eq!(VelocityMeter::FULL_SPEED, 1000.0);
    // A first sample without a press is where speed is measured from.
    let mut fresh = VelocityMeter::default();
    assert_eq!(fresh.movement((0.0, 0.0), 0.0), 0.0);
    assert_eq!(fresh.movement((500.0, 0.0), 1.0), 0.25);
    // A new press starts again at no velocity.
    assert_eq!(meter.press((0.0, 0.0), 4.0), 0.0);
    assert_eq!(meter.movement((0.0, 0.0), 5.0), 0.0);
}

#[test]
fn range_painting_replays_the_recorded_sensor() {
    let image = Image::blank(9, 5, Depth::Rgba, 0).unwrap();
    let mut sprite = Sprite::from_image(image).unwrap();
    sprite.append_frame(100).unwrap();
    let layer = Document::new(Project::new(sprite.clone())).layer().unwrap();
    let blank = Image::blank(9, 5, Depth::Rgba, 0).unwrap();
    sprite.set_cel(1, layer, Cel::image(blank)).unwrap();
    let mut document = Document::new(Project::new(sprite));
    document.set_range(Some(CelRange::of_frames([0, 1])));
    let mut tool = pencil(Shape::new(BrushType::Square, 3, 0), |dynamics| {
        dynamics.set_size(DynamicsSource::Pressure);
    });
    document.set_sensor(pressure(0.0));
    document.press(&mut tool, (1, 2), RED).unwrap();
    document.drag(&mut tool, (7, 2), RED).unwrap();
    // The sensor at release differs from the recorded steps.
    document.set_sensor(pressure(1.0));
    document.release(&mut tool, RED).unwrap();
    assert_eq!(document.sensor(), pressure(1.0));
    let first = pixels(&document, 0);
    assert_eq!(first.iter().filter(|pixel| pixel[3] != 0).count(), 7);
    assert_eq!(pixels(&document, 1), first);
}
