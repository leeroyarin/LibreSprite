// SPDX-License-Identifier: GPL-2.0-only

//! Paint stroke replay over a Timeline range (C08). Expected values are
//! worked from the MC8 and F8/F9 behaviour in docs/migration/import-own.md
//! and the decisions in the C08 task record. Each replayed cel is compared
//! with the same gesture run on that cel alone, without a range.

use pixelee_codecs::Project;
use pixelee_core::{
    Cel, CelData, CelRange, Depth, FreehandAlgorithm, Image, Layer, LayerFlag, LayerId, Mask, Rect,
    Rgba, Selection, Sprite, TiledMode,
};
use pixelee_editor::tools::{
    Brush, Curve, FillReference, Marquee, PaintBucket, Picker, Polygon, ShapeTool, Symmetry,
};
use pixelee_editor::{
    Button, Command, Document, Modifiers, Point, Position, Tool, ToolContext, ToolGroup,
};
use std::cell::RefCell;
use std::rc::Rc;

const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const LOCKED: &str = "All selected layers are locked";

fn layer(sprite: &mut Sprite, name: &str, level: u16) -> LayerId {
    sprite.add_layer(Layer::image(name), level).unwrap()
}

fn flag(sprite: &mut Sprite, layer: LayerId, flag: LayerFlag, value: bool) {
    sprite
        .edit_layer(layer, |info| info.set_flag(flag, value))
        .unwrap();
}

/// A `size`×`size` cel at the origin whose pixels differ by `seed` and
/// position, so blur and fill boundaries show.
fn put(sprite: &mut Sprite, layer: LayerId, frame: u16, seed: u8, size: u16) {
    let mut image = Image::blank(size, size, Depth::Rgba, 0).unwrap();
    for y in 0..size {
        for x in 0..size {
            let pixel = [seed, 30 * x as u8 + 10, 30 * y as u8 + 10, 255];
            assert!(image.set_pixel(x, y, &pixel));
        }
    }
    sprite.set_cel(frame, layer, Cel::image(image)).unwrap();
}

fn link(sprite: &mut Sprite, layer: LayerId, frame: u16, to: u16) {
    let mut cel = sprite.cel(to, layer).unwrap().clone();
    cel.data = CelData::Link(to);
    sprite.set_cel(frame, layer, cel).unwrap();
}

/// Bg (background, 8×8 cels on frames 0-2), A (frames 0 and 2, frame 1
/// linked to 0), B (frames 0-2), Lock (not editable), Ref (reference), Hid
/// (hidden) and G { C } (frames 0 and 1). Frame 3 has no cels.
struct Fixture {
    sprite: Sprite,
    bg: LayerId,
    a: LayerId,
    b: LayerId,
    lock: LayerId,
    r: LayerId,
    hid: LayerId,
    g: LayerId,
    c: LayerId,
}

fn fixture() -> Fixture {
    let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
    for _ in 0..4 {
        sprite.append_frame(100).unwrap();
    }
    let bg = layer(&mut sprite, "Bg", 0);
    flag(&mut sprite, bg, LayerFlag::Background, true);
    let a = layer(&mut sprite, "A", 0);
    let b = layer(&mut sprite, "B", 0);
    let lock = layer(&mut sprite, "Lock", 0);
    flag(&mut sprite, lock, LayerFlag::Editable, false);
    let r = layer(&mut sprite, "Ref", 0);
    flag(&mut sprite, r, LayerFlag::Reference, true);
    let hid = layer(&mut sprite, "Hid", 0);
    flag(&mut sprite, hid, LayerFlag::Visible, false);
    let g = sprite.add_layer(Layer::group("G"), 0).unwrap();
    let c = layer(&mut sprite, "C", 1);
    for frame in 0..3 {
        put(&mut sprite, bg, frame, 5 + frame as u8, 8);
        put(&mut sprite, b, frame, 40 + frame as u8, 4);
        for (seed, id) in [(60, lock), (70, r), (80, hid)] {
            put(&mut sprite, id, frame, seed + frame as u8, 4);
        }
    }
    put(&mut sprite, a, 0, 20, 4);
    link(&mut sprite, a, 1, 0);
    put(&mut sprite, a, 2, 30, 4);
    put(&mut sprite, c, 0, 90, 4);
    put(&mut sprite, c, 1, 100, 4);
    Fixture {
        sprite,
        bg,
        a,
        b,
        lock,
        r,
        hid,
        g,
        c,
    }
}

fn open(sprite: &Sprite, frame: u16, active: LayerId, range: Option<CelRange>) -> Document {
    let mut document = Document::new(Project::new(sprite.clone()));
    document.set_frame(frame);
    document.set_layer(active);
    document.set_range(range);
    document
}

/// A cel's pixels on the canvas, transparent outside the cel, so cels
/// that differ only in transparent margins compare equal.
fn cel(sprite: &Sprite, frame: u16, layer: LayerId) -> Option<Vec<Rgba>> {
    let cel = sprite.cel(frame, layer)?;
    let image = sprite.image(frame, layer)?;
    let mut pixels = Vec::new();
    for y in 0..i32::from(sprite.height) {
        for x in 0..i32::from(sprite.width) {
            let u = u16::try_from(x - i32::from(cel.x)).ok();
            let v = u16::try_from(y - i32::from(cel.y)).ok();
            let pixel = u
                .zip(v)
                .and_then(|(u, v)| image.pixel(u, v))
                .map_or([0; 4], |pixel| pixel.try_into().unwrap());
            pixels.push(pixel);
        }
    }
    Some(pixels)
}

/// A gesture: a tool, the document settings it runs with, and its clicks,
/// each a press at the first point and drags to the others.
struct Case {
    name: &'static str,
    tool: fn() -> Box<dyn Tool>,
    setup: fn(&mut Document),
    clicks: &'static [&'static [Point]],
}

fn plain(_: &mut Document) {}

fn run(document: &mut Document, case: &Case) {
    run_with(document, case, (case.tool)().as_mut());
}

fn run_with(document: &mut Document, case: &Case, tool: &mut dyn Tool) {
    (case.setup)(document);
    for click in case.clicks {
        document.press(tool, click[0], RED).unwrap();
        for &at in &click[1..] {
            document.drag(tool, at, RED).unwrap();
        }
        document.release(tool, RED).unwrap();
    }
    assert!(!document.in_tool_gesture(), "{}", case.name);
}

/// The cel after `case` runs on it alone, without a range.
fn alone(sprite: &Sprite, frame: u16, layer: LayerId, case: &Case) -> Option<Vec<Rgba>> {
    let mut document = open(sprite, frame, layer, None);
    run(&mut document, case);
    cel(document.sprite(), frame, layer)
}

/// A cel slot: frame and layer.
type Slot = (u16, LayerId);

/// Every cel slot of the sprite.
fn slots(sprite: &Sprite) -> Vec<(u16, LayerId)> {
    let frames = sprite.frames().len() as u16;
    sprite
        .layers()
        .iter()
        .flat_map(|layer| (0..frames).map(move |frame| (frame, layer.id())))
        .collect()
}

/// Checks that `case` changed each cel of `targets` as it changes that cel
/// alone, and left every other slot as it was, apart from `linked` slots,
/// which must show the cel they link to.
fn assert_replayed(
    original: &Sprite,
    after: &Sprite,
    targets: &[(u16, LayerId)],
    linked: &[(Slot, Slot)],
    case: &Case,
) {
    for &(frame, layer) in targets {
        let expected = alone(original, frame, layer, case);
        assert_ne!(
            expected,
            cel(original, frame, layer),
            "{}: the gesture changes frame {frame}",
            case.name
        );
        assert_eq!(
            cel(after, frame, layer),
            expected,
            "{}: frame {frame} {layer:?}",
            case.name
        );
    }
    for &((frame, layer), (to_frame, to_layer)) in linked {
        assert_eq!(
            after.image(frame, layer),
            after.image(to_frame, to_layer),
            "{}: link",
            case.name
        );
    }
    for slot in slots(original) {
        if targets.contains(&slot) || linked.iter().any(|(from, _)| *from == slot) {
            continue;
        }
        assert_eq!(
            cel(after, slot.0, slot.1),
            cel(original, slot.0, slot.1),
            "{}: untouched frame {} {:?}",
            case.name,
            slot.0,
            slot.1
        );
    }
}

fn pencil() -> Box<dyn Tool> {
    Box::new(Brush::pencil())
}

fn pixel(document: &Document, frame: u16, layer: LayerId, x: u16, y: u16) -> Option<Rgba> {
    let cel = document.sprite().cel(frame, layer)?;
    let image = document.sprite().image(frame, layer)?;
    let x = u16::try_from(i32::from(x) - i32::from(cel.x)).ok()?;
    let y = u16::try_from(i32::from(y) - i32::from(cel.y)).ok()?;
    image.pixel(x, y)?.try_into().ok()
}

#[test]
fn paints_one_live_cel_and_replays_on_release() {
    let f = fixture();
    let range = CelRange::of_cels([f.a, f.b], [0, 2]);
    let mut document = open(&f.sprite, 0, f.a, Some(range.clone()));
    let mut tool = Brush::pencil();
    document.press(&mut tool, (0, 0), RED).unwrap();
    document.drag(&mut tool, (3, 0), RED).unwrap();

    // Only the primary cel, A at frame 0, paints live.
    assert_eq!(pixel(&document, 0, f.a, 3, 0), Some(RED));
    for (frame, layer) in [(2, f.a), (0, f.b), (2, f.b)] {
        assert_eq!(
            cel(document.sprite(), frame, layer),
            cel(&f.sprite, frame, layer)
        );
    }

    let feedback = document.release(&mut tool, RED).unwrap();
    assert!(!feedback.edits.is_empty());
    let case = Case {
        name: "pencil",
        tool: pencil,
        setup: plain,
        clicks: &[&[(0, 0), (3, 0)]],
    };
    let targets = [(0, f.a), (2, f.a), (0, f.b), (2, f.b)];
    assert_replayed(
        &f.sprite,
        document.sprite(),
        &targets,
        &[((1, f.a), (0, f.a))],
        &case,
    );
    assert_eq!(document.range(), Some(&range), "the range stays set");

    // One undo step restores every cel, and redo brings them all back.
    let after = document.sprite().clone();
    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), &f.sprite);
    assert!(document.undo().is_none());
    assert!(document.redo().is_some());
    assert_eq!(document.sprite(), &after);
}

/// Jumble reads each step's result, so painting a cel twice shows. A and
/// its links: frame 1 links to 0, frame 3 links to 2.
#[test]
fn replay_deduplicates_primary_and_other_links() {
    let mut f = fixture();
    link(&mut f.sprite, f.a, 3, 2);
    let case = Case {
        name: "jumble",
        tool: || Box::new(Brush::jumble()),
        setup: plain,
        clicks: &[&[(1, 1), (3, 2), (0, 3)]],
    };
    let range = CelRange::of_cels([f.a], [0, 1, 2, 3]);
    let mut document = open(&f.sprite, 1, f.a, Some(range));
    run(&mut document, &case);

    // The primary, frame 1, gets its own pixels when painted, so frame 0,
    // which shared them, is replayed. Frame 3 shares frame 2's pixels, so
    // those are replayed once and frame 3 shows them. The replay continues
    // the tool's seed: one tool paints frames 1, 0 and 2 in turn.
    let mut tool = Brush::jumble();
    let mut expected = Vec::new();
    for frame in [1, 0, 2] {
        let mut alone = open(&f.sprite, frame, f.a, None);
        run_with(&mut alone, &case, &mut tool);
        let painted = cel(alone.sprite(), frame, f.a);
        assert_ne!(painted, cel(&f.sprite, frame, f.a), "frame {frame}");
        expected.push((frame, painted));
    }
    for (frame, painted) in expected {
        assert_eq!(cel(document.sprite(), frame, f.a), painted, "frame {frame}");
    }
    assert_eq!(
        document.sprite().image(2, f.a),
        document.sprite().image(3, f.a)
    );
    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), &f.sprite);
}

#[test]
fn primary_falls_back_when_active_layer_is_unusable() {
    let f = fixture();
    let case = Case {
        name: "fallback",
        tool: pencil,
        setup: plain,
        clicks: &[&[(1, 1), (2, 1)]],
    };
    let live = |document: &mut Document| {
        let mut tool = Brush::pencil();
        document.press(&mut tool, (1, 1), RED).unwrap();
        document.drag(&mut tool, (2, 1), RED).unwrap();
        let painted: Vec<_> = slots(&f.sprite)
            .into_iter()
            .filter(|&(frame, layer)| {
                cel(document.sprite(), frame, layer) != cel(&f.sprite, frame, layer)
            })
            .collect();
        document.release(&mut tool, RED).unwrap();
        painted
    };

    // A group, hidden, locked or reference active layer, or one outside the
    // range: the first range cel on the current frame paints live, B's.
    let range = CelRange::of_cels([f.b, f.lock, f.r, f.hid, f.g], [1, 2]);
    for active in [f.g, f.hid, f.lock, f.r, f.a] {
        let mut document = open(&f.sprite, 1, active, Some(range.clone()));
        assert_eq!(live(&mut document), [(1, f.b)], "active {active:?}");
        let targets = [(1, f.b), (2, f.b), (1, f.c)];
        assert_replayed(&f.sprite, document.sprite(), &targets, &[], &case);
    }

    // With no range cel on the current frame, the first range cel paints.
    let range = CelRange::of_cels([f.b, f.c], [1, 3]);
    let mut document = open(&f.sprite, 3, f.lock, Some(range));
    assert_eq!(live(&mut document), [(1, f.b)]);
    assert_eq!(document.frame(), 3);
    assert_replayed(
        &f.sprite,
        document.sprite(),
        &[(1, f.b), (1, f.c)],
        &[],
        &case,
    );

    // An empty active slot in the range is painted and gets a cel; the other
    // empty slots stay empty.
    let range = CelRange::of_cels([f.b, f.c], [2, 3]);
    let mut document = open(&f.sprite, 3, f.b, Some(range));
    assert_eq!(live(&mut document), [(3, f.b)]);
    assert_eq!(pixel(&document, 3, f.b, 2, 1), Some(RED));
    assert!(document.sprite().cel(3, f.c).is_none());
    assert!(document.sprite().cel(2, f.c).is_none());
    let replayed = alone(&f.sprite, 2, f.b, &case);
    assert_eq!(cel(document.sprite(), 2, f.b), replayed);
    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), &f.sprite);

    // With no pixel target the press fails and nothing changes.
    let range = CelRange::of_cels([f.lock, f.r, f.hid], [0, 1]);
    let mut document = open(&f.sprite, 0, f.a, Some(range));
    let mut tool = Brush::pencil();
    let error = document.press(&mut tool, (1, 1), RED).unwrap_err();
    assert_eq!(error.to_string(), LOCKED);
    assert!(!document.in_tool_gesture());
    document.release(&mut tool, RED).unwrap();
    assert_eq!(document.sprite(), &f.sprite);
    assert!(document.undo().is_none());
}

#[test]
fn ignores_nonpaint_inks_and_cancelled_steps() {
    let f = fixture();
    let range = CelRange::of_frames([0, 3]);

    // Selection and picking change no cel.
    let mut document = open(&f.sprite, 0, f.a, Some(range.clone()));
    let mut marquee = Marquee::rectangle();
    document.press(&mut marquee, (1, 1), RED).unwrap();
    document.drag(&mut marquee, (3, 3), RED).unwrap();
    document.release(&mut marquee, RED).unwrap();
    assert!(document.mask().is_some());
    let picked = document.press(&mut Picker, (1, 1), RED).unwrap().picked;
    assert!(picked.is_some());
    document.release(&mut Picker, RED).unwrap();
    for (frame, layer) in slots(&f.sprite) {
        assert_eq!(
            cel(document.sprite(), frame, layer),
            cel(&f.sprite, frame, layer)
        );
    }

    // Selection does not need a pixel target.
    let locked = CelRange::of_cels([f.lock, f.r, f.hid], [0]);
    let mut document = open(&f.sprite, 0, f.lock, Some(locked));
    document.press(&mut marquee, (1, 1), RED).unwrap();
    document.drag(&mut marquee, (2, 2), RED).unwrap();
    document.set_frame(2);
    document.release(&mut marquee, RED).unwrap();
    assert!(document.mask().is_some());
    assert_eq!(
        document.frame(),
        2,
        "a selection drag does not hold the site"
    );

    // Esc during a stroke on an empty primary removes its new cel, records
    // nothing and ignores the rest of the gesture.
    let mut document = open(&f.sprite, 3, f.a, Some(range.clone()));
    let mut tool = Brush::pencil();
    document.press(&mut tool, (1, 1), RED).unwrap();
    document.drag(&mut tool, (2, 2), RED).unwrap();
    assert!(document.sprite().cel(3, f.a).is_some());
    assert!(document.session().dirty());
    assert!(document.cancel().is_some());
    assert!(document.sprite().cel(3, f.a).is_none());
    assert!(!document.session().dirty());
    document.drag(&mut tool, (4, 4), RED).unwrap();
    document.release(&mut tool, RED).unwrap();
    assert_eq!(document.sprite(), &f.sprite);
    assert!(document.undo().is_none());
    assert_eq!(document.cancel(), None, "nothing is left to cancel");

    // Undo or redo during the stroke cancels it, and site changes wait.
    for way in ["undo", "redo"] {
        let mut document = open(&f.sprite, 0, f.a, Some(range.clone()));
        let mut tool = Brush::pencil();
        document.press(&mut tool, (1, 1), RED).unwrap();
        document.set_frame(2);
        document.set_layer(f.b);
        document.set_range(None);
        assert_eq!((document.frame(), document.layer()), (0, Some(f.a)));
        assert_eq!(document.range(), Some(&range));
        let edit = match way {
            "undo" => document.undo(),
            _ => document.redo(),
        };
        assert!(edit.is_some(), "{way}");
        document.release(&mut tool, RED).unwrap();
        assert_eq!(document.sprite(), &f.sprite, "{way}");
        assert!(document.undo().is_none(), "{way}");
    }

    // A curve waiting for its next click is cancelled by another command.
    let mut document = open(&f.sprite, 0, f.a, Some(range));
    let mut curve = Curve::default();
    document.press(&mut curve, (0, 0), RED).unwrap();
    document.drag(&mut curve, (3, 3), RED).unwrap();
    document.release(&mut curve, RED).unwrap();
    assert!(document.in_tool_gesture());
    assert_ne!(document.sprite(), &f.sprite);
    document.set_frame(2);
    assert_eq!(document.frame(), 2);
    assert_eq!(document.sprite(), &f.sprite);
    assert!(document.undo().is_none());
}

#[test]
fn replay_preserves_masks_and_timeline_range() {
    let mut f = fixture();
    f.sprite.set_selection(Selection {
        mask: Mask::from_rect(Rect {
            x: 1,
            y: 1,
            w: 3,
            h: 3,
        }),
        visible: true,
    });
    let range = CelRange::of_frames([0, 2]);
    let targets = [
        (0, f.bg),
        (2, f.bg),
        (0, f.a),
        (2, f.a),
        (0, f.b),
        (2, f.b),
        (0, f.c),
    ];
    for case in [
        Case {
            name: "masked pencil",
            tool: pencil,
            setup: plain,
            clicks: &[&[(0, 2), (7, 2)]],
        },
        Case {
            name: "masked eraser",
            tool: || Box::new(Brush::eraser()),
            setup: |document| document.set_background_color(BLUE),
            clicks: &[&[(0, 2), (7, 2)]],
        },
    ] {
        let mut document = open(&f.sprite, 0, f.a, Some(range.clone()));
        run(&mut document, &case);
        assert_replayed(
            &f.sprite,
            document.sprite(),
            &targets,
            &[((1, f.a), (0, f.a))],
            &case,
        );
        assert_eq!(document.range(), Some(&range), "{}", case.name);
        for (frame, layer) in targets {
            for x in [0, 4, 7] {
                let before = cel(&f.sprite, frame, layer).map(|pixels| pixels[16 + x]);
                let now = cel(document.sprite(), frame, layer).map(|pixels| pixels[16 + x]);
                assert_eq!(now, before, "{}: outside the mask", case.name);
            }
        }
        // The background is erased to the background color and other layers
        // to transparent.
        if case.name == "masked eraser" {
            assert_eq!(pixel(&document, 2, f.bg, 2, 2), Some(BLUE));
            assert_eq!(pixel(&document, 2, f.b, 2, 2), Some([0; 4]));
        } else {
            assert_eq!(pixel(&document, 2, f.bg, 2, 2), Some(RED));
        }
    }
}

#[test]
fn replays_pencil_bucket_blur_and_shape_options() {
    let f = fixture();
    let range = CelRange::of_frames([0, 2]);
    let targets = [
        (0, f.bg),
        (2, f.bg),
        (0, f.a),
        (2, f.a),
        (0, f.b),
        (2, f.b),
        (0, f.c),
    ];
    let cases = [
        Case {
            name: "pencil",
            tool: pencil,
            setup: plain,
            clicks: &[&[(0, 0), (3, 1), (5, 5)]],
        },
        Case {
            name: "right pencil",
            tool: pencil,
            setup: |document| {
                document.set_button(Button::Secondary);
                document.set_background_color(BLUE);
            },
            clicks: &[&[(0, 0), (3, 1)]],
        },
        Case {
            name: "pixel perfect",
            tool: || {
                let mut brush = Brush::pencil();
                brush.set_algorithm(FreehandAlgorithm::PixelPerfect);
                Box::new(brush)
            },
            setup: plain,
            clicks: &[&[(0, 0), (1, 0), (1, 1), (2, 1), (2, 2), (3, 2)]],
        },
        Case {
            name: "blur",
            tool: || Box::new(Brush::blur()),
            setup: plain,
            clicks: &[&[(2, 2), (3, 3)]],
        },
        Case {
            name: "bucket",
            tool: || Box::new(PaintBucket::default()),
            setup: plain,
            clicks: &[&[(1, 1)]],
        },
        Case {
            name: "line with symmetry",
            tool: || Box::new(ShapeTool::line()),
            setup: |document| {
                document.set_symmetry(Symmetry {
                    horizontal: true,
                    x: 4,
                    ..Symmetry::default()
                })
            },
            clicks: &[&[(0, 0), (1, 1), (2, 3)]],
        },
        Case {
            name: "tiled line",
            tool: || Box::new(ShapeTool::line()),
            setup: |document| document.set_tiled_mode(TiledMode { x: true, y: true }),
            clicks: &[&[(6, 6), (7, 7), (1, 0)]],
        },
        Case {
            name: "shift line",
            tool: || Box::new(ShapeTool::line()),
            setup: |document| {
                document.set_modifiers(Modifiers {
                    square_aspect: true,
                    ..Modifiers::default()
                })
            },
            clicks: &[&[(0, 0), (2, 1), (3, 1)]],
        },
        Case {
            name: "filled rectangle",
            tool: || Box::new(ShapeTool::filled_rectangle()),
            setup: plain,
            clicks: &[&[(1, 1), (5, 5), (2, 3)]],
        },
        Case {
            name: "curve",
            tool: || Box::new(Curve::default()),
            setup: plain,
            clicks: &[&[(0, 0), (6, 0)], &[(1, 5)], &[(5, 6)]],
        },
        Case {
            name: "polygon",
            tool: || Box::new(Polygon::default()),
            setup: plain,
            clicks: &[&[(0, 0), (5, 0)], &[(5, 5), (2, 6)], &[(2, 6)]],
        },
    ];
    for tool in [
        Box::new(ShapeTool::line()) as Box<dyn Tool>,
        Box::new(ShapeTool::filled_ellipse()),
        Box::new(Curve::default()),
        Box::new(Polygon::default()),
    ] {
        assert!(tool.traces_last(), "{}", tool.id());
    }
    for tool in [pencil(), Box::new(PaintBucket::default())] {
        assert!(!tool.traces_last(), "{}", tool.id());
    }
    for case in &cases {
        let mut document = open(&f.sprite, 0, f.a, Some(range.clone()));
        run(&mut document, case);
        if case.name == "filled rectangle" {
            // Only the final rectangle is replayed, so the dragged-over
            // corner at (5, 5) never grew the other cels.
            let image = document.sprite().image(2, f.b).unwrap();
            assert_eq!((image.width(), image.height()), (4, 4));
        }
        assert_replayed(
            &f.sprite,
            document.sprite(),
            &targets,
            &[((1, f.a), (0, f.a))],
            case,
        );
        assert!(document.undo().is_some(), "{}", case.name);
        assert_eq!(document.sprite(), &f.sprite, "{}", case.name);
    }
}

/// A line drawn with Shift held only for its drag.
fn shift_line(document: &mut Document) {
    let mut line = ShapeTool::line();
    document.press(&mut line, (0, 0), RED).unwrap();
    document.set_modifiers(Modifiers {
        square_aspect: true,
        ..Modifiers::default()
    });
    document.drag(&mut line, (4, 3), RED).unwrap();
    document.set_modifiers(Modifiers::default());
    document.release(&mut line, RED).unwrap();
}

#[test]
fn replay_keeps_each_steps_modifiers() {
    let f = fixture();
    let range = CelRange::of_cels([f.a, f.b], [0]);
    let mut document = open(&f.sprite, 0, f.a, Some(range));
    shift_line(&mut document);
    let mut alone = open(&f.sprite, 0, f.b, None);
    shift_line(&mut alone);
    let mut plain_line = open(&f.sprite, 0, f.b, None);
    let mut line = ShapeTool::line();
    plain_line.press(&mut line, (0, 0), RED).unwrap();
    plain_line.drag(&mut line, (4, 3), RED).unwrap();
    plain_line.release(&mut line, RED).unwrap();
    let shifted = cel(alone.sprite(), 0, f.b);
    assert_ne!(shifted, cel(plain_line.sprite(), 0, f.b));
    assert_eq!(cel(document.sprite(), 0, f.b), shifted);
}

/// A pointer call: the cel's frame and layer, the kind and the x position.
type Call = (u16, LayerId, char, i32);

/// Logs every pointer call with the cel it works on.
struct Logger {
    last: bool,
    log: Rc<RefCell<Vec<Call>>>,
}

impl Logger {
    fn note(&self, context: &ToolContext, kind: char, at: Position) -> Vec<Command> {
        let layer = context.layer.unwrap();
        self.log
            .borrow_mut()
            .push((context.frame, layer, kind, at.0));
        Vec::new()
    }
}

impl Tool for Logger {
    fn id(&self) -> &'static str {
        "logger"
    }
    fn label(&self) -> &'static str {
        "Logger"
    }
    fn group(&self) -> ToolGroup {
        ToolGroup::Shape
    }
    fn key(&self) -> char {
        'z'
    }
    fn edits(&self) -> bool {
        true
    }
    fn traces_last(&self) -> bool {
        self.last
    }
    fn press(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        self.note(context, 'p', at)
    }
    fn drag(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        self.note(context, 'd', at)
    }
    fn release(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        self.note(context, 'r', at)
    }
}

#[test]
fn last_policy_tools_replay_only_the_final_step() {
    let f = fixture();
    for last in [false, true] {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut tool = Logger {
            last,
            log: log.clone(),
        };
        let range = CelRange::of_cels([f.a, f.b], [0]);
        let mut document = open(&f.sprite, 0, f.a, Some(range));
        document.press(&mut tool, (0, 0), RED).unwrap();
        for x in 1..=3 {
            document.drag(&mut tool, (x, 0), RED).unwrap();
        }
        document.release(&mut tool, RED).unwrap();
        let calls = |layer| -> Vec<_> {
            log.borrow()
                .iter()
                .filter(|call| call.1 == layer)
                .map(|call| (call.2, call.3))
                .collect()
        };
        let all = vec![('p', 0), ('d', 1), ('d', 2), ('d', 3), ('r', 3)];
        assert_eq!(calls(f.a), all, "live steps");
        let replayed = if last {
            vec![('p', 0), ('d', 3), ('r', 3)]
        } else {
            all
        };
        assert_eq!(calls(f.b), replayed, "last {last}");
    }
}

#[test]
fn flood_fill_reads_each_targets_boundary() {
    // P: frame 0 has a ring around (2, 2), frame 1 a dot. Q: frame 0 has a
    // 3×3 cel at (4, 4), so (2, 2) lies outside it, frame 1 a full cel.
    let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.append_frame(100).unwrap();
    let p = layer(&mut sprite, "P", 0);
    let q = layer(&mut sprite, "Q", 0);
    let mut ring = Image::blank(5, 5, Depth::Rgba, 0).unwrap();
    for i in 0..5 {
        for (x, y) in [(i, 0), (i, 4), (0, i), (4, i)] {
            ring.set_pixel(x, y, &BLUE);
        }
    }
    sprite.set_cel(0, p, Cel::image(ring)).unwrap();
    let mut dot = Image::blank(1, 1, Depth::Rgba, 0).unwrap();
    assert!(dot.set_pixel(0, 0, &BLUE));
    let mut cel_at = Cel::image(dot);
    cel_at.x = 6;
    cel_at.y = 6;
    sprite.set_cel(1, p, cel_at).unwrap();
    let mut small = Cel::image(Image::blank(3, 3, Depth::Rgba, 0).unwrap());
    small.x = 4;
    small.y = 4;
    sprite.set_cel(0, q, small).unwrap();
    put(&mut sprite, q, 1, 50, 8);

    let range = CelRange::of_frames([0, 1]);
    let targets = [(0, p), (1, p), (0, q), (1, q)];
    let active = Case {
        name: "bucket on each cel",
        tool: || Box::new(PaintBucket::default()),
        setup: plain,
        clicks: &[&[(2, 2)]],
    };
    let mut document = open(&sprite, 0, p, Some(range.clone()));
    run(&mut document, &active);
    assert_replayed(&sprite, document.sprite(), &targets, &[], &active);
    // The hole inside the ring fills, but not past it; without a ring the
    // fill reaches the edge.
    assert_eq!(pixel(&document, 0, p, 2, 2), Some(RED));
    assert_eq!(pixel(&document, 0, p, 0, 0), Some(BLUE));
    assert_ne!(pixel(&document, 0, p, 6, 6), Some(RED));
    assert_eq!(pixel(&document, 1, p, 0, 0), Some(RED));
    assert_eq!(pixel(&document, 1, p, 6, 6), Some(BLUE));
    assert_eq!(pixel(&document, 0, q, 0, 0), Some(RED));

    // With All Layers each cel uses its own frame's composite from the
    // gesture start: the ring's hole on frame 0, one textured pixel on
    // frame 1.
    let all = Case {
        name: "bucket on all layers",
        tool: || {
            let mut bucket = PaintBucket::default();
            bucket.set_reference(FillReference::AllLayers);
            Box::new(bucket)
        },
        setup: plain,
        clicks: &[&[(2, 2)]],
    };
    let mut document = open(&sprite, 0, p, Some(range.clone()));
    run(&mut document, &all);
    assert_replayed(&sprite, document.sprite(), &targets, &[], &all);
    assert_eq!(pixel(&document, 0, q, 3, 3), Some(RED));
    assert_eq!(pixel(&document, 1, q, 2, 2), Some(RED));
    assert_eq!(pixel(&document, 1, q, 3, 3), cel_pixel(&sprite, 1, q, 3, 3));

    // Filling with the ring's color joins the hole to the ring on the
    // primary, but the other cels still read the composite from the start.
    let mut document = open(&sprite, 0, p, Some(range));
    let mut bucket = PaintBucket::default();
    bucket.set_reference(FillReference::AllLayers);
    document.press(&mut bucket, (2, 2), BLUE).unwrap();
    document.release(&mut bucket, BLUE).unwrap();
    assert_eq!(pixel(&document, 0, q, 2, 2), Some(BLUE));
    assert_eq!(pixel(&document, 0, q, 1, 1), Some(BLUE));
    assert_ne!(pixel(&document, 0, q, 0, 0), Some(BLUE));

    // A render of the current frame is not used for a primary elsewhere.
    let shown = sprite.render(0, None, false).unwrap();
    let mut document = open(&sprite, 0, p, Some(CelRange::of_cels([q], [1])));
    let mut bucket = PaintBucket::default();
    bucket.set_reference(FillReference::AllLayers);
    document
        .drag_with_render(&mut bucket, (2, 2), RED, Some(&shown))
        .unwrap();
    document.release(&mut bucket, RED).unwrap();
    assert_eq!(pixel(&document, 1, q, 2, 2), Some(RED));
    assert_eq!(
        pixel(&document, 1, q, 3, 3),
        cel_pixel(&sprite, 1, q, 3, 3),
        "frame 1's own composite bounds the fill"
    );
}

fn cel_pixel(sprite: &Sprite, frame: u16, layer: LayerId, x: u16, y: u16) -> Option<Rgba> {
    sprite.image(frame, layer)?.pixel(x, y)?.try_into().ok()
}

#[test]
fn mixed_raster_and_reference_targets() {
    // Tilemap and Smart Object targets wait for P18/P19 and O02.
    let f = fixture();
    let case = Case {
        name: "mixed",
        tool: pencil,
        setup: plain,
        clicks: &[&[(0, 1), (3, 1)]],
    };
    let range = CelRange::of_cels([f.r, f.a, f.b], [0, 2]);
    let mut document = open(&f.sprite, 0, f.r, Some(range));
    run(&mut document, &case);
    assert_replayed(
        &f.sprite,
        document.sprite(),
        &[(0, f.a), (2, f.a), (0, f.b), (2, f.b)],
        &[((1, f.a), (0, f.a))],
        &case,
    );
}
