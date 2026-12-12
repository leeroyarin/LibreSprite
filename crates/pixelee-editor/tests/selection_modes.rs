// SPDX-License-Identifier: GPL-2.0-only

//! Replace, Add, Subtract and Intersect for every selection tool and for
//! Select > Color Range (P26). Each tool's shape comes from a Replace run
//! on an empty selection; the other modes are worked as set operations on
//! the `#` rows, independently of `Mask::combine`.

use pixelee_codecs::Project;
use pixelee_core::{Cel, Depth, Image, Rect, Rgba, SelectionMode, Sprite};
use pixelee_editor::commands::select::SelectCommand;
use pixelee_editor::tools::{Brush, Lasso, MagicWand, Marquee, PolygonalLasso};
use pixelee_editor::{Document, Modifiers, Tool};

const RED: Rgba = [255, 0, 0, 255];
const WHITE: Rgba = [255, 255, 255, 255];
const MODES: [SelectionMode; 4] = [
    SelectionMode::Replace,
    SelectionMode::Add,
    SelectionMode::Subtract,
    SelectionMode::Intersect,
];

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

/// A 6×4 document whose cel is red where the shape `(2, 1)–(4, 2)` is, so
/// the magic wand and Color Range find the same shape as the other tools.
fn fixture() -> Document {
    let mut image = Image::blank(6, 4, Depth::Rgba, 0).unwrap();
    for y in 1..=2 {
        for x in 2..=4 {
            assert!(image.set_pixel(x, y, &RED));
        }
    }
    let mut sprite = Sprite::from_image(Image::blank(6, 4, Depth::Rgba, 0).unwrap()).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite.set_cel(0, layer, Cel::image(image)).unwrap();
    Document::new(Project::new(sprite))
}

/// The shown selection as rows of `#` and `.`.
fn selected(document: &Document) -> Vec<String> {
    let sprite = document.sprite();
    (0..i32::from(sprite.height))
        .map(|y| {
            (0..i32::from(sprite.width))
                .map(|x| {
                    if document.mask().is_some_and(|mask| mask.contains(x, y)) {
                        '#'
                    } else {
                        '.'
                    }
                })
                .collect()
        })
        .collect()
}

/// `a` and `b` combined pixel by pixel by `mode`.
fn expected(a: &[String], b: &[String], mode: SelectionMode) -> Vec<String> {
    a.iter()
        .zip(b)
        .map(|(a, b)| {
            a.chars()
                .zip(b.chars())
                .map(|(a, b)| {
                    let (a, b) = (a == '#', b == '#');
                    let on = match mode {
                        SelectionMode::Replace => b,
                        SelectionMode::Add => a || b,
                        SelectionMode::Subtract => a && !b,
                        SelectionMode::Intersect => a && b,
                    };
                    if on { '#' } else { '.' }
                })
                .collect()
        })
        .collect()
}

fn drag(document: &mut Document, tool: &mut dyn Tool, from: (u16, u16), points: &[(u16, u16)]) {
    document.press(tool, from, RED).unwrap();
    for &point in points {
        document.drag(tool, point, RED).unwrap();
    }
    document.release(tool, RED).unwrap();
}

/// A selection tool with its mode setter and the gesture that draws the
/// shape. Every gesture starts outside the start selection, where a press
/// would otherwise catch the selected pixels.
struct Case {
    name: &'static str,
    make: fn() -> Box<dyn ModeTool>,
    gesture: fn(&mut Document, &mut dyn Tool),
}

trait ModeTool: Tool {
    fn set(&mut self, mode: SelectionMode);
    fn tool(&mut self) -> &mut dyn Tool;
}

macro_rules! mode_tool {
    ($($ty:ty),*) => {$(
        impl ModeTool for $ty {
            fn set(&mut self, mode: SelectionMode) {
                self.set_mode(mode);
            }
            fn tool(&mut self) -> &mut dyn Tool {
                self
            }
        }
    )*};
}
mode_tool!(Marquee, Lasso, PolygonalLasso, MagicWand);

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "rectangular marquee",
            make: || Box::new(Marquee::rectangle()),
            gesture: |d, t| drag(d, t, (4, 2), &[(3, 2), (2, 1)]),
        },
        Case {
            name: "elliptical marquee",
            make: || Box::new(Marquee::ellipse()),
            gesture: |d, t| drag(d, t, (5, 3), &[(4, 2), (1, 0)]),
        },
        Case {
            name: "lasso",
            make: || Box::new(Lasso::default()),
            gesture: |d, t| drag(d, t, (4, 1), &[(4, 2), (2, 2), (2, 1)]),
        },
        Case {
            name: "polygonal lasso",
            make: || Box::new(PolygonalLasso::default()),
            gesture: |d, t| {
                drag(d, t, (4, 1), &[(4, 3)]);
                drag(d, t, (4, 3), &[(1, 3)]);
                drag(d, t, (1, 3), &[(4, 1)]);
                drag(d, t, (4, 1), &[]);
            },
        },
        Case {
            name: "magic wand",
            make: || Box::new(MagicWand::default()),
            gesture: |d, t| drag(d, t, (4, 2), &[]),
        },
    ]
}

fn start(document: &mut Document) {
    document.set_selection(Some(rect(0, 0, 3, 2)));
}

#[test]
fn selection_modes_with_every_tool() {
    for case in cases() {
        // The shape on its own.
        let mut document = fixture();
        let mut tool = (case.make)();
        (case.gesture)(&mut document, tool.tool());
        let shape = selected(&document);
        assert!(shape.iter().any(|row| row.contains('#')), "{}", case.name);

        let mut base = fixture();
        start(&mut base);
        let before = selected(&base);
        for mode in MODES {
            // The tool's own mode.
            let mut document = fixture();
            start(&mut document);
            let mut tool = (case.make)();
            tool.set(mode);
            (case.gesture)(&mut document, tool.tool());
            assert_eq!(
                selected(&document),
                expected(&before, &shape, mode),
                "{} in mode {mode:?}",
                case.name
            );
            assert!(!document.moving_pixels(), "{}", case.name);
            // The same mode from the keys, over a Replace tool.
            if mode != SelectionMode::Replace {
                let mut document = fixture();
                start(&mut document);
                document.set_modifiers(Modifiers {
                    add_selection: mode == SelectionMode::Add,
                    subtract_selection: mode == SelectionMode::Subtract,
                    intersect_selection: mode == SelectionMode::Intersect,
                    ..Modifiers::default()
                });
                let mut tool = (case.make)();
                (case.gesture)(&mut document, tool.tool());
                assert_eq!(
                    selected(&document),
                    expected(&before, &shape, mode),
                    "{} with keys for {mode:?}",
                    case.name
                );
            }
        }
    }
}

#[test]
fn intersect_starts_from_the_shown_selection_only() {
    for case in cases() {
        // Nothing selected: the intersection is empty.
        let mut document = fixture();
        let mut tool = (case.make)();
        tool.set(SelectionMode::Intersect);
        (case.gesture)(&mut document, tool.tool());
        assert_eq!(document.mask(), None, "{} with no selection", case.name);
        // A hidden selection counts as nothing selected.
        let mut document = fixture();
        start(&mut document);
        document.select(SelectCommand::Deselect).unwrap();
        let mut tool = (case.make)();
        tool.set(SelectionMode::Intersect);
        (case.gesture)(&mut document, tool.tool());
        assert_eq!(
            document.mask(),
            None,
            "{} over a hidden selection",
            case.name
        );
    }
}

#[test]
fn intersect_keys_select_inside_the_selection_and_take_their_turn() {
    let intersect = Modifiers {
        intersect_selection: true,
        ..Modifiers::default()
    };
    // Pressing inside the selection with the intersect keys selects
    // instead of catching the pixels.
    let mut document = fixture();
    start(&mut document);
    document.set_modifiers(intersect);
    drag(&mut document, &mut Marquee::rectangle(), (1, 1), &[(4, 3)]);
    assert!(!document.moving_pixels());
    assert_eq!(
        selected(&document),
        ["......", ".##...", "......", "......"]
    );
    assert!(!document.session().dirty());
    document.undo().unwrap();
    assert_eq!(
        document.selection(),
        Some(rect(0, 0, 3, 2)),
        "one undo step"
    );

    // A click without moving keeps the selection, as Add and Subtract do.
    document.set_modifiers(intersect);
    drag(&mut document, &mut Marquee::rectangle(), (5, 3), &[]);
    assert_eq!(document.selection(), Some(rect(0, 0, 3, 2)));

    // Subtract wins over intersect, and intersect wins over add.
    let shape = (4, 2);
    let mut subtract = fixture();
    start(&mut subtract);
    subtract.set_modifiers(Modifiers {
        intersect_selection: true,
        subtract_selection: true,
        add_selection: true,
        ..Modifiers::default()
    });
    drag(&mut subtract, &mut Marquee::rectangle(), shape, &[(2, 1)]);
    assert_eq!(
        selected(&subtract),
        ["###...", "##....", "......", "......"]
    );
    let mut over_add = fixture();
    start(&mut over_add);
    over_add.set_modifiers(Modifiers {
        intersect_selection: true,
        add_selection: true,
        ..Modifiers::default()
    });
    drag(&mut over_add, &mut Marquee::rectangle(), shape, &[(2, 1)]);
    assert_eq!(
        selected(&over_add),
        ["......", "..#...", "......", "......"]
    );
}

#[test]
fn color_range_honours_every_selection_mode() {
    let mut shape_doc = fixture();
    shape_doc.select_by_color(RED, 0).unwrap();
    let shape = selected(&shape_doc);
    assert_eq!(shape, ["......", "..###.", "..###.", "......"]);
    let mut base = fixture();
    start(&mut base);
    let before = selected(&base);
    for mode in MODES {
        let mut document = fixture();
        start(&mut document);
        document.select_by_color_with(RED, 0, mode).unwrap();
        assert_eq!(
            selected(&document),
            expected(&before, &shape, mode),
            "{mode:?}"
        );
    }
    // Replace through the old entry point is unchanged.
    let mut document = fixture();
    start(&mut document);
    document.select_by_color(RED, 0).unwrap();
    assert_eq!(selected(&document), shape);
    // A hidden selection counts as empty.
    let mut document = fixture();
    start(&mut document);
    document.select(SelectCommand::Deselect).unwrap();
    document
        .select_by_color_with(RED, 0, SelectionMode::Intersect)
        .unwrap();
    assert_eq!(document.mask(), None);
    document
        .select_by_color_with(WHITE, 0, SelectionMode::Add)
        .unwrap();
    assert_eq!(document.mask(), None, "no white pixels");
    // Each Color Range is one undo step.
    let mut document = fixture();
    start(&mut document);
    document
        .select_by_color_with(RED, 0, SelectionMode::Add)
        .unwrap();
    document.undo().unwrap();
    assert_eq!(document.selection(), Some(rect(0, 0, 3, 2)));
}

#[test]
fn the_pencil_still_paints_with_intersect_keys() {
    // The keys only change selection tools.
    let mut document = fixture();
    document.set_modifiers(Modifiers {
        intersect_selection: true,
        ..Modifiers::default()
    });
    drag(&mut document, &mut Brush::pencil(), (0, 3), &[]);
    let layer = document.layer().unwrap();
    assert!(document.sprite().image(0, layer).is_some());
    assert!(document.session().dirty());
}
