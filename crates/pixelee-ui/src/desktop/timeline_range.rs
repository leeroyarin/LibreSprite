// SPDX-License-Identifier: GPL-2.0-only

//! The Timeline range in the desktop editor: picking, routing, Esc, Cut and Move drag guards.

use super::*;
use pixelee_core::{Cel, CelRef, Depth, Layer, Rect as SpriteRect};
use pixelee_editor::commands::layer::LayerCommand;

const RED: [u8; 4] = [255, 0, 0, 255];
const FRAMES: u16 = 3;

/// An editor with one saved sprite: layers A (bottom) and B, each with a red 4×4 cel on every
/// frame.
struct Fixture {
    editor: Editor,
    a: LayerId,
    b: LayerId,
    _temp: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let mut sprite = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    for _ in 0..FRAMES {
        sprite.append_frame(100).unwrap();
    }
    let mut add = |name: &str| {
        let layer = sprite.add_layer(Layer::image(name), 0).unwrap();
        for frame in 0..FRAMES {
            let mut image = Image::blank(4, 4, Depth::Rgba, 0).unwrap();
            image.fill_pixel(&RED);
            sprite.set_cel(frame, layer, Cel::image(image)).unwrap();
        }
        layer
    };
    let a = add("A");
    let b = add("B");
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("range.ase");
    Project::new(sprite).save(&file).unwrap();
    let editor = Editor::with_profile(vec![file], None, None, None, String::new());
    Fixture {
        editor,
        a,
        b,
        _temp: temp,
    }
}

fn cel(layer: LayerId, frame: u16) -> RangePick {
    RangePick::Cel(CelRef { layer, frame })
}

fn pick(editor: &mut Editor, pick: RangePick, mode: PickMode) {
    editor.apply_timeline_action(timeline::Action::Pick(pick, mode));
}

fn has_cel(editor: &Editor, layer: LayerId, frame: u16) -> bool {
    editor.doc().editor.sprite().cel(frame, layer).is_some()
}

fn routed(editor: &Editor) -> Option<CelRange> {
    editor.doc().editor.range().cloned()
}

#[test]
fn cel_range_timeline_focus_routes_cut_to_range_or_canvas() {
    let Fixture {
        mut editor, a, b, ..
    } = fixture();

    // A non-adjacent pick: Ctrl-clicks on cels A1 and A3.
    pick(&mut editor, cel(a, 0), PickMode::Replace);
    pick(&mut editor, cel(a, 2), PickMode::Toggle);
    assert!(editor.timeline_focus);
    assert_eq!(routed(&editor), Some(CelRange::of_cels([a], [0, 2])));
    editor.dispatch(Command::Cut, None);
    // Exactly the selected cels are cleared, in one step, and nothing is copied.
    assert!(!has_cel(&editor, a, 0) && !has_cel(&editor, a, 2));
    assert!(has_cel(&editor, a, 1));
    assert!((0..FRAMES).all(|frame| has_cel(&editor, b, frame)));
    assert!(editor.clipboard.is_none());
    assert!(editor.doc().dirty());
    editor.dispatch(Command::Undo, None);
    assert!((0..FRAMES).all(|frame| has_cel(&editor, a, frame)));
    assert!(!editor.doc().dirty());
    editor.dispatch(Command::Redo, None);
    assert!(!has_cel(&editor, a, 0) && !has_cel(&editor, a, 2));
    editor.dispatch(Command::Undo, None);

    // A press on the canvas takes the focus, and Ctrl+X cuts the selected pixels of the active
    // cel instead, keeping the range.
    editor.timeline_focus = false;
    editor.doc_mut().editor.set_selection(Some(SpriteRect {
        x: 0,
        y: 0,
        w: 2,
        h: 2,
    }));
    editor.dispatch(Command::Cut, None);
    let sprite = editor.doc().editor.sprite();
    let image = sprite.image(2, a).unwrap();
    assert_eq!(image.pixel(0, 0), Some(&[0, 0, 0, 0][..]));
    assert!((0..FRAMES).all(|frame| has_cel(&editor, a, frame)));
    assert_eq!(editor.clipboard.as_ref().map(Image::width), Some(2));
    assert_eq!(editor.doc().editor.selection(), None);
    assert_eq!(routed(&editor), Some(CelRange::of_cels([a], [0, 2])));
    editor.dispatch(Command::Undo, None);
    assert_eq!(
        editor
            .doc()
            .editor
            .sprite()
            .image(2, a)
            .unwrap()
            .pixel(0, 0),
        Some(&RED[..])
    );

    // With Timeline focus but no range, Cut is the canvas Cut.
    editor.clipboard = None;
    editor.timeline_focus = true;
    editor.dispatch(Command::Deselect, None);
    assert_eq!(routed(&editor), None);
    editor.doc_mut().editor.set_selection(Some(SpriteRect {
        x: 1,
        y: 1,
        w: 3,
        h: 3,
    }));
    editor.dispatch(Command::Cut, None);
    assert!((0..FRAMES).all(|frame| has_cel(&editor, a, frame)));
    assert_eq!(editor.clipboard.as_ref().map(Image::width), Some(3));
}

#[test]
fn cel_range_timeline_visibility_controls_multi_cel_actions() {
    let Fixture {
        mut editor, a, b, ..
    } = fixture();
    let ctx = egui::Context::default();
    let frame = |editor: &mut Editor| {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| editor.ui(ui, None))
            .textures_delta
            .clear();
    };
    frame(&mut editor);
    assert_eq!(routed(&editor), None);

    // A single clicked cel is a range, and the cel becomes active.
    pick(&mut editor, cel(b, 1), PickMode::Replace);
    assert_eq!(routed(&editor), Some(CelRange::of_cels([b], [1])));
    assert_eq!(
        (editor.doc().editor.frame(), editor.doc().editor.layer()),
        (1, Some(b))
    );
    // Frame and layer ranges; Shift extends from the last plain or Ctrl pick.
    pick(&mut editor, RangePick::Frame(0), PickMode::Replace);
    pick(&mut editor, RangePick::Frame(2), PickMode::Extend);
    assert_eq!(routed(&editor), Some(CelRange::of_frames([0, 1, 2])));
    assert_eq!(editor.doc().editor.frame(), 2);
    // The anchor stays on the plain click, so a second Shift-click spans from it again.
    pick(&mut editor, RangePick::Frame(1), PickMode::Extend);
    assert_eq!(routed(&editor), Some(CelRange::of_frames([0, 1])));
    pick(&mut editor, RangePick::Layer(a), PickMode::Replace);
    pick(&mut editor, RangePick::Layer(b), PickMode::ExtendAdd);
    assert_eq!(routed(&editor), Some(CelRange::of_layers([a, b])));
    assert_eq!(editor.doc().editor.layer(), Some(b));
    frame(&mut editor);
    assert_eq!(routed(&editor), Some(CelRange::of_layers([a, b])));

    // Hiding the Timeline routes no range, so single-cel rules apply; showing it again restores
    // the range.
    editor.dispatch(Command::Timeline, None);
    assert!(!editor.timeline_visible && !editor.command_checked(Command::Timeline));
    frame(&mut editor);
    assert_eq!(routed(&editor), None);
    assert_eq!(editor.doc().range, Some(CelRange::of_layers([a, b])));
    editor.dispatch(Command::Timeline, None);
    frame(&mut editor);
    assert_eq!(routed(&editor), Some(CelRange::of_layers([a, b])));

    // Painting keeps the range.
    editor.tool = editor
        .tools
        .iter()
        .position(|tool| tool.id() == "pencil")
        .unwrap();
    editor.canvas_button = Some(ToolButton::Primary);
    editor.draw_to((1, 1));
    editor.finish_gesture();
    frame(&mut editor);
    assert_eq!(routed(&editor), Some(CelRange::of_layers([a, b])));

    // Playback changes the frame and keeps the range.
    editor.playback = Some(Playback::start(&editor.doc().editor, Instant::now()));
    editor.doc_mut().editor.set_frame(0);
    frame(&mut editor);
    assert_eq!(routed(&editor), Some(CelRange::of_layers([a, b])));
    editor.playback = None;

    // Esc without Timeline focus hides the selection and keeps the range.
    editor.doc_mut().editor.set_selection(Some(SpriteRect {
        x: 0,
        y: 0,
        w: 1,
        h: 1,
    }));
    // A press on the canvas takes the focus from the Timeline.
    assert!(editor.timeline_focus);
    let (canvas, _) = editor.handles.shown.unwrap();
    let press = |pressed| egui::Event::PointerButton {
        pos: canvas.center(),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let raw = |events| egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
        events,
        ..Default::default()
    };
    let events = vec![egui::Event::PointerMoved(canvas.center()), press(true)];
    ctx.run_ui(raw(events), |ui| editor.ui(ui, None))
        .textures_delta
        .clear();
    ctx.run_ui(raw(vec![press(false)]), |ui| editor.ui(ui, None))
        .textures_delta
        .clear();
    assert!(!editor.timeline_focus);
    editor.doc_mut().editor.set_selection(Some(SpriteRect {
        x: 0,
        y: 0,
        w: 1,
        h: 1,
    }));
    editor.dispatch(Command::Deselect, None);
    assert_eq!(editor.doc().editor.selection(), None);
    assert_eq!(routed(&editor), Some(CelRange::of_layers([a, b])));
    // With Timeline focus, Esc clears the range.
    editor.timeline_focus = true;
    editor.dispatch(Command::Deselect, None);
    assert_eq!(routed(&editor), None);
    assert_eq!(editor.doc().range, None);

    // Changing the layer from outside the Timeline clears the range.
    pick(&mut editor, cel(a, 1), PickMode::Replace);
    editor.dispatch(Command::NextLayer, None);
    frame(&mut editor);
    assert_eq!(editor.doc().editor.layer(), Some(b));
    assert_eq!(routed(&editor), None);
    // So does changing the frame.
    pick(&mut editor, cel(a, 1), PickMode::Replace);
    editor.doc_mut().editor.set_frame(2);
    frame(&mut editor);
    assert_eq!(routed(&editor), None);
}

#[test]
fn cel_range_timeline_move_drag_swallows_commands_and_undo_cancels() {
    let Fixture {
        mut editor, a, b, ..
    } = fixture();
    pick(&mut editor, cel(a, 0), PickMode::Replace);
    pick(&mut editor, cel(b, 1), PickMode::Extend);
    let mover = editor
        .tools
        .iter()
        .position(|tool| tool.id() == "move")
        .unwrap();
    editor.tool = mover;
    let position = |editor: &Editor, layer, frame| {
        let cel = editor.doc().editor.sprite().cel(frame, layer).unwrap();
        (cel.x, cel.y)
    };

    let drag = |editor: &mut Editor| {
        editor.canvas_button = Some(ToolButton::Primary);
        editor.draw_to((1, 1));
        editor.draw_to((3, 2));
        assert!(editor.doc().editor.moving_cels());
        assert_eq!(position(editor, a, 0), (2, 1));
        assert_eq!(position(editor, b, 1), (2, 1));
    };
    drag(&mut editor);
    // Other commands, range picks and tool changes are ignored mid-drag; zoom still works.
    editor.dispatch(Command::TiledBoth, None);
    assert_eq!(editor.view().view.tiled, TiledAxis::None);
    editor.view_mut().view.tiled = TiledAxis::Both;
    let zoom = editor.view().view.zoom;
    editor.dispatch(Command::AddFrame, None);
    assert_eq!(
        editor.doc().editor.sprite().frames().len(),
        usize::from(FRAMES)
    );
    editor.dispatch(Command::Cut, None);
    assert!(has_cel(&editor, a, 0));
    editor.dispatch(Command::ZoomIn, None);
    assert!(editor.view().view.zoom > zoom);
    editor.dispatch(Command::ScrollCenter, None);
    assert_eq!(editor.view().view.tiled, TiledAxis::Both);
    pick(&mut editor, RangePick::Frame(2), PickMode::Replace);
    assert_eq!(routed(&editor), Some(CelRange::of_cels([a, b], [0, 1])));
    assert_eq!(editor.tool, mover);

    // Undo cancels the drag: the cels return and nothing is recorded, even at the release.
    editor.dispatch(Command::Undo, None);
    assert!(!editor.doc().editor.moving_cels());
    assert_eq!(position(&editor, a, 0), (0, 0));
    editor.draw_to((4, 4));
    editor.finish_gesture();
    assert_eq!(position(&editor, a, 0), (0, 0));
    assert!(!editor.doc().dirty());

    // Redo and Esc cancel the same way.
    drag(&mut editor);
    editor.dispatch(Command::Redo, None);
    editor.finish_gesture();
    assert_eq!(position(&editor, b, 1), (0, 0));
    drag(&mut editor);
    editor.dispatch(Command::Deselect, None);
    editor.finish_gesture();
    assert_eq!(position(&editor, b, 1), (0, 0));
    assert!(!editor.doc().dirty());
    assert_eq!(routed(&editor), Some(CelRange::of_cels([a, b], [0, 1])));

    // A finished drag is one undo step.
    drag(&mut editor);
    editor.finish_gesture();
    assert!(editor.doc().dirty());
    editor.dispatch(Command::Undo, None);
    assert_eq!(position(&editor, a, 0), (0, 0));
    assert_eq!(position(&editor, b, 1), (0, 0));
    assert!(!editor.doc().dirty());
}

/// A saved 12×10 host with two frames: a plain layer and the Smart Object "Obj" at (2, 3),
/// linked to a 3×2 source saved next to it. "Obj" is active.
struct SmartFixture {
    editor: Editor,
    obj: LayerId,
    _temp: tempfile::TempDir,
}

fn smart_fixture() -> SmartFixture {
    use pixelee_core::SmartObject;

    let temp = tempfile::tempdir().unwrap();
    let mut source = Sprite::empty(3, 2, Depth::Rgba).unwrap();
    source.append_frame(100).unwrap();
    let art = source.add_layer(Layer::image("Art"), 0).unwrap();
    let mut image = Image::blank(3, 2, Depth::Rgba, 0).unwrap();
    for y in 0..2u8 {
        for x in 0..3u8 {
            image.set_pixel(x.into(), y.into(), &[10 + 40 * x, 10 + 90 * y, 7, 255]);
        }
    }
    source.set_cel(0, art, Cel::image(image)).unwrap();
    let source_path = temp.path().join("obj.ase");
    Project::new(source.clone()).save(&source_path).unwrap();

    let mut sprite = Sprite::empty(12, 10, Depth::Rgba).unwrap();
    for _ in 0..2 {
        sprite.append_frame(100).unwrap();
    }
    let plain = sprite.add_layer(Layer::image("Plain"), 0).unwrap();
    for frame in 0..2 {
        let image = Image::blank(12, 10, Depth::Rgba, 0).unwrap();
        sprite.set_cel(frame, plain, Cel::image(image)).unwrap();
    }
    let mut object = SmartObject::new(source_path.to_string_lossy());
    let mut transform = object.transform();
    transform.frame.position = (2.0, 3.0);
    object.set_transform(transform).unwrap();
    let obj = sprite
        .add_layer(Layer::smart_object("Obj", object), 0)
        .unwrap();
    sprite.sync_smart_object_timeline(obj, &source).unwrap();
    let file = temp.path().join("host.ase");
    Project::new(sprite).save(&file).unwrap();

    let mut editor = Editor::with_profile(vec![file], None, None, None, String::new());
    editor.doc_mut().editor.set_layer(obj);
    editor.tool = editor
        .tools
        .iter()
        .position(|tool| tool.id() == "move")
        .unwrap();
    SmartFixture {
        editor,
        obj,
        _temp: temp,
    }
}

fn run_frame(editor: &mut Editor, ctx: &egui::Context, events: Vec<egui::Event>) {
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
        events,
        ..Default::default()
    };
    ctx.run_ui(raw, |ui| editor.ui(ui, None))
        .textures_delta
        .clear();
}

fn button(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// The handles drawn in the last frame, in screen coordinates.
fn shown(editor: &Editor) -> Option<[Option<Rect>; 3]> {
    let (rect, viewport) = editor.handles.shown?;
    let handles = crate::canvas_handles::handles(
        &editor.doc().editor,
        editor.handle_context(),
        &viewport,
        editor.handles.drag.as_ref(),
    )?;
    let screen = |area: Option<crate::canvas_handles::ScreenRect>| {
        area.map(|area| {
            Rect::from_min_max(Pos2::from(area.min), Pos2::from(area.max))
                .translate(rect.min.to_vec2())
        })
    };
    Some([
        screen(handles.body),
        screen(handles.rotate),
        screen(handles.scale),
    ])
}

fn zoom(editor: &Editor) -> f32 {
    editor.handles.shown.unwrap().1.zoom
}

fn object_frame(editor: &Editor, layer: LayerId) -> pixelee_core::smart_object::FrameTransform {
    editor
        .doc()
        .editor
        .sprite()
        .layer(layer)
        .unwrap()
        .smart_object_data()
        .unwrap()
        .frame_transform(0)
        .frame
}

/// Presses at `from`, moves to `to`, checks `during` and releases there.
fn drag(
    editor: &mut Editor,
    ctx: &egui::Context,
    from: Pos2,
    to: Pos2,
    during: impl FnOnce(&mut Editor),
) {
    run_frame(
        editor,
        ctx,
        vec![egui::Event::PointerMoved(from), button(from, true)],
    );
    run_frame(editor, ctx, vec![egui::Event::PointerMoved(to)]);
    run_frame(editor, ctx, Vec::new());
    during(editor);
    run_frame(editor, ctx, vec![button(to, false)]);
    run_frame(editor, ctx, Vec::new());
}

#[test]
fn cel_range_timeline_handles_and_tips_reflect_active_layer() {
    let SmartFixture {
        mut editor,
        obj,
        _temp,
    } = smart_fixture();
    let ctx = egui::Context::default();
    // The panels settle over the first frames.
    for _ in 0..3 {
        run_frame(&mut editor, &ctx, Vec::new());
    }
    let [body, rotate, scale] = shown(&editor).expect("the Move tool shows the handles");
    assert!(rotate.is_some() && scale.is_some());
    let body = body.expect("without a range the body is the Move handle");
    let step = zoom(&editor);

    // Other tools show no handles.
    let mover = editor.tool;
    editor.tool = editor
        .tools
        .iter()
        .position(|tool| tool.id() == "pencil")
        .unwrap();
    run_frame(&mut editor, &ctx, Vec::new());
    assert!(shown(&editor).is_none());
    editor.tool = mover;
    run_frame(&mut editor, &ctx, Vec::new());

    // Dragging the body moves the Smart Object's transform, with the Move status.
    let start = body.center();
    drag(
        &mut editor,
        &ctx,
        start,
        start + Vec2::new(2.0 * step, step),
        |editor| {
            assert!(editor.handles.drag.is_some());
            assert!(editor.status.starts_with("Position"), "{}", editor.status);
            assert!(editor.status.ends_with("Delta 2 1"), "{}", editor.status);
        },
    );
    assert!(editor.handles.drag.is_none() && editor.status.is_empty());
    assert_eq!(object_frame(&editor, obj).position, (4.0, 4.0));
    editor.dispatch(Command::Undo, None);
    assert_eq!(object_frame(&editor, obj).position, (2.0, 3.0));
    assert!(!editor.doc().dirty());

    // With a range the body is no handle; dragging it moves the range's cels with the tool.
    pick(&mut editor, cel(obj, 0), PickMode::Replace);
    run_frame(&mut editor, &ctx, Vec::new());
    let [body, rotate, _] = shown(&editor).unwrap();
    assert!(body.is_none() && rotate.is_some());
    // A hidden Timeline's range is not in use, so the body is the Move handle again.
    editor.dispatch(Command::Timeline, None);
    run_frame(&mut editor, &ctx, Vec::new());
    assert!(shown(&editor).unwrap()[0].is_some());
    editor.dispatch(Command::Timeline, None);
    for _ in 0..3 {
        run_frame(&mut editor, &ctx, Vec::new());
    }
    assert!(shown(&editor).unwrap()[0].is_none());
    let mut moving = false;
    drag(
        &mut editor,
        &ctx,
        start,
        start + Vec2::new(step, 0.0),
        |editor| {
            moving = editor.doc().editor.moving_cels();
            assert!(editor.handles.drag.is_none());
        },
    );
    assert!(moving);
    assert_eq!(object_frame(&editor, obj).position, (3.0, 3.0));
    editor.dispatch(Command::Undo, None);

    // Rotate turns it, with the angle in the status.
    let rotate = rotate.unwrap().center();
    drag(
        &mut editor,
        &ctx,
        rotate,
        rotate + Vec2::new(3.0 * step, 2.0 * step),
        |editor| assert!(editor.status.starts_with("Angle"), "{}", editor.status),
    );
    assert_ne!(object_frame(&editor, obj).angle, 0.0);
    editor.dispatch(Command::Undo, None);
    assert_eq!(object_frame(&editor, obj).angle, 0.0);

    // A locked Smart Object has no handles, and the range Move shows the tip.
    editor
        .doc_mut()
        .editor
        .edit_layer(LayerCommand::SetLocked {
            layer: obj,
            locked: true,
        })
        .unwrap();
    run_frame(&mut editor, &ctx, Vec::new());
    assert!(shown(&editor).is_none());
    drag(
        &mut editor,
        &ctx,
        start,
        start + Vec2::new(step, 0.0),
        |_| {},
    );
    assert!(
        editor.status.contains("Layer 'Obj' is locked"),
        "{}",
        editor.status
    );
    assert_eq!(object_frame(&editor, obj).position, (2.0, 3.0));
}

#[test]
fn cel_range_timeline_status_preserves_zoom_and_drag_feedback() {
    use crate::canvas_handles::{HandleDrag, WheelAction};

    let SmartFixture {
        mut editor,
        obj,
        _temp,
    } = smart_fixture();
    let ctx = egui::Context::default();
    // The panels settle over the first frames.
    for _ in 0..3 {
        run_frame(&mut editor, &ctx, Vec::new());
    }
    let [_, rotate, scale] = shown(&editor).unwrap();
    assert!(rotate.is_some());
    let scale = scale.unwrap().center();
    let step = zoom(&editor);
    let frames = editor.doc().editor.sprite().frames().len();

    // Mid-drag: the status follows, zoom and scrolling work, and frame, range, tool and other
    // commands wait.
    run_frame(
        &mut editor,
        &ctx,
        vec![egui::Event::PointerMoved(scale), button(scale, true)],
    );
    let to = scale + Vec2::new(2.0 * step, 2.0 * step);
    run_frame(&mut editor, &ctx, vec![egui::Event::PointerMoved(to)]);
    assert!(editor.handles.drag.is_some());
    assert!(editor.status.starts_with("Scale") && editor.status.ends_with('%'));
    let zoomed = editor.view().view.zoom;
    editor.dispatch(Command::ZoomIn, None);
    assert!(editor.view().view.zoom > zoomed);
    let scroll = editor.view().view.scroll;
    run_frame(
        &mut editor,
        &ctx,
        vec![
            egui::Event::PointerMoved(to),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, 40.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    assert_ne!(editor.view().view.scroll, scroll);
    assert!(editor.handles.drag.is_some());
    editor.dispatch(Command::AddFrame, None);
    assert_eq!(editor.doc().editor.sprite().frames().len(), frames);
    pick(&mut editor, RangePick::Frame(1), PickMode::Replace);
    assert_eq!((editor.doc().editor.frame(), routed(&editor)), (0, None));
    let tool = editor.tool;
    run_frame(
        &mut editor,
        &ctx,
        vec![egui::Event::Key {
            key: Key::B,
            physical_key: Some(Key::B),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert_eq!(editor.tool, tool);
    assert!(
        HandleDrag::wheel_allowed(WheelAction::Zoom)
            && HandleDrag::wheel_allowed(WheelAction::Scroll)
    );
    assert!(
        [WheelAction::Frame, WheelAction::Layer, WheelAction::Tool]
            .into_iter()
            .all(|action| !HandleDrag::wheel_allowed(action))
    );

    // Esc ends the drag with nothing recorded, even at the release.
    editor.dispatch(Command::Deselect, None);
    assert!(editor.handles.drag.is_none() && editor.status.is_empty());
    run_frame(&mut editor, &ctx, vec![button(to, false)]);
    assert_eq!(object_frame(&editor, obj).scale, (1.0, 1.0));
    assert!(!editor.doc().dirty());

    // The Rotate status shows the angle to one decimal.
    editor.view_mut().view.set_zoom(zoomed);
    run_frame(&mut editor, &ctx, Vec::new());
    let rotate = shown(&editor).unwrap()[1].unwrap().center();
    let mut status = String::new();
    drag(
        &mut editor,
        &ctx,
        rotate,
        rotate + Vec2::new(3.0 * step, step),
        |editor| status = editor.status.clone(),
    );
    let angle = status.strip_prefix("Angle ").expect("a Rotate status");
    assert_eq!(
        angle.split_once('.').map(|(_, decimals)| decimals.len()),
        Some(1)
    );
    assert!(editor.doc().dirty());

    // At high zoom the handles are clipped to the canvas.
    editor.view_mut().view.set_zoom(60.0);
    run_frame(&mut editor, &ctx, Vec::new());
    let (area, _) = editor.handles.shown.unwrap();
    for handle in shown(&editor).unwrap().into_iter().flatten() {
        assert!(
            area.expand(0.5).contains_rect(handle),
            "{handle:?} in {area:?}"
        );
    }
}
