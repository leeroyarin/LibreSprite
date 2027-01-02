// SPDX-License-Identifier: GPL-2.0-only

use super::*;
use crate::scripting::Job;
use pixelee_core::{Depth, Image, Rect, Sprite};
use pixelee_editor::tools::{Brush as BrushTool, Curve, ShapeTool};
use pixelee_scripting::PointerEvent;

const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const FONT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/fonts/font.ttf");

fn sprite() -> Sprite {
    Sprite::from_image(Image::blank(8, 8, Depth::Rgba, 0).unwrap()).unwrap()
}

fn presets() -> ToolPresets {
    ToolPresets {
        foreground: RED,
        background: BLUE,
        ..ToolPresets::default()
    }
}

fn run(
    presets: ToolPresets,
    sprite: &Sprite,
    call: &ToolCall,
) -> Result<Option<ToolOutcome>, String> {
    StudioTools::new(presets).run_tool(ToolRequest {
        method: "tools.test",
        sprite,
        layer: sprite.layers()[0].id(),
        frame: 0,
        call,
    })
}

fn drawn(presets: ToolPresets, sprite: &Sprite, gesture: Gesture) -> ToolOutcome {
    run(presets, sprite, &ToolCall::Gesture(gesture))
        .unwrap()
        .expect("the gesture changed the sprite")
}

fn event(pointer: Pointer, (x, y): (i32, i32)) -> PointerEvent {
    PointerEvent {
        pointer,
        x,
        y,
        pressure: 1.0,
    }
}

fn gesture(tool: &str, events: Vec<PointerEvent>) -> Gesture {
    Gesture {
        tool: tool.to_owned(),
        ink: None,
        brush: BrushOptions::default(),
        color: None,
        opacity: None,
        filled: None,
        tolerance: None,
        contiguous: None,
        events,
    }
}

fn two_points(tool: &str, from: (i32, i32), to: (i32, i32)) -> Gesture {
    gesture(
        tool,
        vec![
            event(Pointer::Down, from),
            event(Pointer::Move, to),
            event(Pointer::Up, to),
        ],
    )
}

/// The sprite after a frontend's gesture with `tool` on a document of
/// `sprite`.
fn manual(
    sprite: &Sprite,
    tool: &mut dyn Tool,
    gesture: impl FnOnce(&mut Document, &mut dyn Tool),
) -> Sprite {
    let mut document = Document::new(Project::new(sprite.clone()));
    document.set_background_color(BLUE);
    gesture(&mut document, tool);
    document.finish();
    document.sprite().clone()
}

fn drag(document: &mut Document, tool: &mut dyn Tool, points: &[Point], color: Rgba) {
    document.press(tool, points[0], color).unwrap();
    for &point in &points[1..] {
        document.drag(tool, point, color).unwrap();
    }
    document.release(tool, color).unwrap();
}

fn pixel(sprite: &Sprite, x: u16, y: u16) -> Rgba {
    let layer = sprite.layers()[0].id();
    let image = sprite.image(0, layer).unwrap();
    image.pixel(x, y).unwrap().try_into().unwrap()
}

#[test]
fn shapes_match_the_same_manual_gesture() {
    let start = sprite();
    let line = drawn(presets(), &start, two_points("line", (1, 1), (6, 4)));
    let expected = manual(&start, &mut ShapeTool::line(), |document, tool| {
        drag(document, tool, &[(1, 1), (6, 4)], RED);
    });
    assert!(line.sprite == expected, "differs from the manual gesture");
    assert_eq!(line.label, ShapeTool::line().label());

    // `filled` picks the filled tool.
    let mut filled = two_points("rectangle", (1, 1), (5, 6));
    filled.filled = Some(true);
    let outcome = drawn(presets(), &start, filled);
    let expected = manual(
        &start,
        &mut ShapeTool::filled_rectangle(),
        |document, tool| {
            drag(document, tool, &[(1, 1), (5, 6)], RED);
        },
    );
    assert!(
        outcome.sprite == expected,
        "differs from the manual gesture"
    );
    assert_eq!(outcome.label, ShapeTool::filled_rectangle().label());

    let mut outline = two_points("ellipse", (0, 0), (7, 5));
    outline.filled = Some(false);
    let outcome = drawn(presets(), &start, outline);
    let expected = manual(&start, &mut ShapeTool::ellipse(), |document, tool| {
        drag(document, tool, &[(0, 0), (7, 5)], RED);
    });
    assert!(
        outcome.sprite == expected,
        "differs from the manual gesture"
    );

    let mut solid = two_points("ellipse", (0, 0), (7, 5));
    solid.filled = Some(true);
    let outcome = drawn(presets(), &start, solid);
    let expected = manual(
        &start,
        &mut ShapeTool::filled_ellipse(),
        |document, tool| {
            drag(document, tool, &[(0, 0), (7, 5)], RED);
        },
    );
    assert!(
        outcome.sprite == expected,
        "differs from the manual gesture"
    );
}

#[test]
fn a_curve_matches_a_drag_and_two_clicks() {
    use Pointer::{Down, Move, Up};
    let start = sprite();
    let (p1, p2, p3, p4) = ((0, 7), (1, 0), (6, 0), (7, 7));
    let outcome = drawn(
        presets(),
        &start,
        gesture(
            "curve",
            vec![
                event(Down, p1),
                event(Move, p4),
                event(Up, p4),
                event(Down, p2),
                event(Move, p2),
                event(Up, p2),
                event(Move, p3),
                event(Down, p3),
                event(Up, p3),
            ],
        ),
    );
    let point = |(x, y): (i32, i32)| (x as u16, y as u16);
    let expected = manual(&start, &mut Curve::default(), |document, tool| {
        drag(document, tool, &[point(p1), point(p4)], RED);
        // The pointer moves to each control point before it clicks there.
        document.hover(tool, point(p2), RED).unwrap();
        document.press(tool, point(p2), RED).unwrap();
        document.release(tool, RED).unwrap();
        document.hover(tool, point(p3), RED).unwrap();
        document.press(tool, point(p3), RED).unwrap();
        document.release(tool, RED).unwrap();
    });
    assert!(
        outcome.sprite == expected,
        "differs from the manual gesture"
    );
    assert!(outcome.sprite != start, "the curve drew nothing");
}

#[test]
fn strokes_use_the_presets_and_the_script_options() {
    let start = sprite();
    let mut tools = pixelee_editor::tools::all();
    let pencil = tools.iter_mut().find(|tool| tool.id() == "pencil").unwrap();
    *pencil.settings().brush.unwrap() = Brush::new(BrushType::Square, 3, 0);
    let presets = ToolPresets::capture(&mut tools, 0, RED, BLUE);
    let points = [(1, 1), (5, 2), (6, 6)];
    let events = points
        .iter()
        .enumerate()
        .map(|(index, &at)| {
            event(
                if index == 0 {
                    Pointer::Down
                } else {
                    Pointer::Move
                },
                at,
            )
        })
        .chain([event(Pointer::Up, (6, 6))])
        .collect();
    let outcome = drawn(presets.clone(), &start, gesture("pencil", events));
    let mut pencil = BrushTool::pencil();
    presets.apply(&mut pencil);
    let expected = manual(&start, &mut pencil, |document, tool| {
        drag(document, tool, &[(1, 1), (5, 2), (6, 6)], RED);
    });
    assert!(
        outcome.sprite == expected,
        "differs from the manual gesture"
    );
    // The 3×3 brush covers the neighbours of the first point.
    assert_eq!(pixel(&outcome.sprite, 0, 0), RED);

    // A script brush and color replace the presets for this call only.
    let mut dot = gesture(
        "pencil",
        vec![event(Pointer::Down, (4, 4)), event(Pointer::Up, (4, 4))],
    );
    dot.brush.size = Some(1);
    dot.color = Some(BLUE);
    let outcome = drawn(presets, &start, dot);
    assert_eq!(pixel(&outcome.sprite, 4, 4), BLUE);
    assert_eq!(pixel(&outcome.sprite, 3, 4), [0; 4]);
}

#[test]
fn inks_map_to_paint_inks_or_must_be_the_tools_own() {
    let start = sprite();
    let red = drawn(presets(), &start, two_points("line", (0, 0), (7, 0))).sprite;
    let half = [0, 255, 0, 128];
    // Copy replaces the red pixels where blending would mix them.
    let mut copy = two_points("line", (0, 0), (3, 0));
    copy.ink = Some("paint_copy".into());
    copy.color = Some(half);
    let outcome = drawn(presets(), &red, copy);
    assert_eq!(pixel(&outcome.sprite, 1, 0), half);

    let mut picker = two_points("line", (0, 0), (3, 0));
    picker.ink = Some("pick_fg".into());
    assert_eq!(
        run(presets(), &start, &ToolCall::Gesture(picker)).unwrap_err(),
        "tools.test: the 'pick_fg' ink cannot be used with the 'line' tool in Pixelee"
    );

    let mut eraser = two_points("eraser", (0, 0), (2, 0));
    eraser.ink = Some("eraser".into());
    let outcome = drawn(presets(), &red, eraser);
    assert_eq!(pixel(&outcome.sprite, 1, 0), [0; 4]);
    assert_eq!(pixel(&outcome.sprite, 5, 0), RED);
    let mut blur = two_points("eraser", (0, 0), (2, 0));
    blur.ink = Some("blur".into());
    assert!(run(presets(), &red, &ToolCall::Gesture(blur)).is_err());
}

#[test]
fn fill_takes_its_tolerance_and_contiguous_options() {
    // A red column splits the sprite in two.
    let start = drawn(presets(), &sprite(), two_points("line", (3, 0), (3, 7))).sprite;
    let fill = |contiguous: Option<bool>| {
        let mut fill = gesture(
            "paint_bucket",
            vec![event(Pointer::Down, (0, 0)), event(Pointer::Up, (0, 0))],
        );
        fill.contiguous = contiguous;
        fill.color = Some(BLUE);
        drawn(presets(), &start, fill).sprite
    };
    let contiguous = fill(None);
    assert_eq!(pixel(&contiguous, 0, 0), BLUE);
    assert_eq!(pixel(&contiguous, 6, 6), [0; 4]);
    let everywhere = fill(Some(false));
    assert_eq!(pixel(&everywhere, 6, 6), BLUE);
    assert_eq!(pixel(&everywhere, 3, 3), RED);
    let expected = manual(&start, &mut PaintBucket::default(), |document, tool| {
        document.press(tool, (0, 0), BLUE).unwrap();
        document.release(tool, BLUE).unwrap();
    });
    assert!(contiguous == expected, "differs from the manual gesture");
}

#[test]
fn points_off_the_canvas_stop_at_its_edge_and_view_tools_change_nothing() {
    let start = sprite();
    let off = drawn(presets(), &start, two_points("line", (-5, 2), (4, 2))).sprite;
    let on = drawn(presets(), &start, two_points("line", (0, 2), (4, 2))).sprite;
    assert!(off == on, "off-canvas points stop at the edge");
    for tool in ["zoom", "hand", "slice"] {
        assert!(matches!(
            run(
                presets(),
                &start,
                &ToolCall::Gesture(two_points(tool, (0, 0), (1, 1)))
            ),
            Ok(None)
        ));
    }
    // Tools that only select or pick change no pixels.
    let picked = run(
        presets(),
        &start,
        &ToolCall::Gesture(two_points("eyedropper", (0, 0), (1, 1))),
    )
    .unwrap();
    assert!(picked.is_none());
}

fn text(x: i32, y: i32) -> ToolCall {
    ToolCall::Text(Text {
        x,
        y,
        text: "Hi".into(),
        font: FONT.into(),
        size: 12,
        antialias: None,
        color: None,
    })
}

#[test]
fn text_copies_into_the_cel_clipped_to_the_sprite_and_selection() {
    let start = Sprite::from_image(Image::blank(32, 32, Depth::Rgba, 0).unwrap()).unwrap();
    let image = render_text(
        &std::fs::read(FONT).unwrap(),
        &TextOptions {
            text: "Hi".into(),
            size: 12,
            antialias: false,
            color: RED,
        },
    )
    .unwrap();
    let outcome = run(presets(), &start, &text(2, 3)).unwrap().unwrap();
    assert_eq!(outcome.label, "Paste Text");
    for y in 0..image.height() {
        for x in 0..image.width() {
            assert_eq!(
                pixel(&outcome.sprite, x + 2, y + 3),
                Rgba::try_from(image.pixel(x, y).unwrap()).unwrap()
            );
        }
    }
    // Wholly outside the sprite, nothing changes.
    assert!(matches!(run(presets(), &start, &text(-100, 0)), Ok(None)));
    assert!(matches!(run(presets(), &start, &text(40, 0)), Ok(None)));

    // A selection keeps the text out of everything else.
    let mut document = Document::new(Project::new(start.clone()));
    document.set_selection(Some(Rect {
        x: 0,
        y: 0,
        w: 32,
        h: 6,
    }));
    let selected = document.sprite().clone();
    let outcome = run(presets(), &selected, &text(2, 3)).unwrap().unwrap();
    let below = (6..32).all(|y| (0..32).all(|x| pixel(&outcome.sprite, x, y) == [0; 4]));
    assert!(below, "the text stays inside the selection");
    let missing = ToolCall::Text(Text {
        font: "missing.ttf".into(),
        ..match text(0, 0) {
            ToolCall::Text(text) => text,
            ToolCall::Gesture(_) => unreachable!(),
        }
    });
    assert_eq!(
        run(presets(), &start, &missing).unwrap_err(),
        "Error loading font face"
    );
}

#[test]
fn scripted_calls_draw_with_the_presets_and_undo_one_call_at_a_time() {
    let start = sprite();
    let mut document = Document::new(Project::new(start.clone()));
    let mut job = Job::new(
        br#"
        tools.line({x1: 0, y1: 0, x2: 7, y2: 0});
        tools.rectangle({x1: 1, y1: 2, x2: 5, y2: 6, filled: true, color: 0xffff0000});
        "#
        .to_vec(),
        "draw.js".into(),
        None,
        Some(&document),
        false,
        Default::default(),
    );
    job.target.tools = presets();
    let edit = job.send().recv().unwrap().unwrap().unwrap();
    assert_eq!(pixel(&edit.sprite, 3, 0), RED);
    assert_eq!(pixel(&edit.sprite, 3, 4), BLUE);
    document.record_script_action("draw.js", edit).unwrap();
    document.undo().unwrap();
    let after_undo = document.sprite().clone();
    assert_eq!(pixel(&after_undo, 3, 0), RED);
    assert_eq!(pixel(&after_undo, 3, 4), [0; 4]);
    document.undo().unwrap();
    assert!(document.sprite() == &start, "both calls undone");
}

#[test]
fn strokes_draw_without_pixel_perfect_as_libresprites_script_loop() {
    let mut tools = pixelee_editor::tools::all();
    let pencil = tools.iter_mut().find(|tool| tool.id() == "pencil").unwrap();
    *pencil.settings().freehand.unwrap() = FreehandAlgorithm::PixelPerfect;
    let presets = ToolPresets::capture(&mut tools, 0, RED, BLUE);
    let corner = gesture(
        "pencil",
        vec![
            event(Pointer::Down, (0, 0)),
            event(Pointer::Move, (1, 0)),
            event(Pointer::Move, (1, 1)),
            event(Pointer::Up, (1, 1)),
        ],
    );
    let outcome = drawn(presets, &sprite(), corner);
    // Pixel-perfect strokes drop the corner of an L.
    assert_eq!(pixel(&outcome.sprite, 1, 0), RED);
}

#[test]
fn opacity_and_tolerance_reach_the_tool() {
    let start = sprite();
    let mut faint = two_points("line", (0, 0), (3, 0));
    faint.ink = Some("paint".into());
    faint.opacity = Some(128);
    let alpha = pixel(&drawn(presets(), &start, faint).sprite, 1, 0)[3];
    assert!(alpha > 0 && alpha < 255, "{alpha}");

    // Two close reds in rows 0 and 1.
    let mut near = two_points("line", (0, 1), (7, 1));
    near.color = Some([205, 0, 0, 255]);
    let mut far = two_points("line", (0, 0), (7, 0));
    far.color = Some([200, 0, 0, 255]);
    let rows = drawn(presets(), &drawn(presets(), &start, near).sprite, far).sprite;
    let fill = |tolerance: u8| {
        let mut fill = gesture(
            "paint_bucket",
            vec![event(Pointer::Down, (0, 0)), event(Pointer::Up, (0, 0))],
        );
        fill.tolerance = Some(tolerance);
        fill.color = Some(BLUE);
        drawn(presets(), &rows, fill).sprite
    };
    assert_eq!(pixel(&fill(0), 0, 1), [205, 0, 0, 255]);
    assert_eq!(pixel(&fill(20), 0, 1), BLUE);
}

#[test]
fn scripted_pressure_drives_the_dynamics_of_the_presets() {
    let start = sprite();
    let mut tools = pixelee_editor::tools::all();
    let pencil = tools.iter_mut().find(|tool| tool.id() == "pencil").unwrap();
    let settings = pencil.settings();
    *settings.brush.unwrap() = Brush::new(BrushType::Square, 3, 0);
    let mut dynamics = pixelee_editor::tools::Dynamics::default();
    dynamics.set_size(pixelee_editor::tools::DynamicsSource::Pressure);
    dynamics.set_angle(pixelee_editor::tools::DynamicsSource::Velocity);
    *settings.dynamics.unwrap() = dynamics;
    let presets = ToolPresets::capture(&mut tools, 0, RED, BLUE);
    let dab = |pressure: f32| {
        let down = PointerEvent {
            pressure,
            ..event(Pointer::Down, (4, 4))
        };
        let outcome = drawn(
            presets.clone(),
            &start,
            gesture("pencil", vec![down, event(Pointer::Up, (4, 4))]),
        );
        (0..8)
            .flat_map(|y| (0..8).map(move |x| (x, y)))
            .filter(|&(x, y)| pixel(&outcome.sprite, x, y)[3] != 0)
            .count()
    };
    // A light press paints one pixel, a full press the 3×3 square; with no
    // velocity in a script the angle row keeps the brush angle.
    assert_eq!(dab(0.0), 1);
    assert_eq!(dab(1.0), 9);
}
