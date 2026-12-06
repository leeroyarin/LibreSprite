// SPDX-License-Identifier: GPL-2.0-only

//! Expected selections are worked by hand from LibreSprite's selection ink
//! (`src/app/tools/inks.h`), tool loop (`src/app/ui/editor/tool_loop_impl.cpp`
//! and `drawing_state.cpp`) and selection commands (`src/app/commands`).

use pixelee_codecs::Project;
use pixelee_core::{BrushType, Cel, Depth, Image, Modification, Rect, Rgba, SelectionMode, Sprite};
use pixelee_editor::commands::layer::LayerCommand;
use pixelee_editor::commands::select::SelectCommand;
use pixelee_editor::tools::{Brush, Lasso, MagicWand, Marquee, PolygonalLasso, ShapeTool};
use pixelee_editor::{Document, Modifiers, Tool, rect_between};

const RED: Rgba = [255, 0, 0, 255];

fn document(width: u16, height: u16) -> Document {
    let image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
    Document::new(Project::new(Sprite::from_image(image).unwrap()))
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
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

/// The current layer's opaque pixels as rows of `#` and `.`.
fn painted(document: &Document) -> Vec<String> {
    let sprite = document.sprite();
    let layer = document.layer().unwrap();
    let (image, cel) = (
        sprite.image(document.frame(), layer),
        sprite.cel(document.frame(), layer),
    );
    (0..i32::from(sprite.height))
        .map(|y| {
            (0..i32::from(sprite.width))
                .map(|x| {
                    let pixel = image.zip(cel).and_then(|(image, cel)| {
                        let (u, v) = (x - i32::from(cel.x), y - i32::from(cel.y));
                        image.pixel(u16::try_from(u).ok()?, u16::try_from(v).ok()?)
                    });
                    if pixel.is_some_and(|pixel| pixel[3] != 0) {
                        '#'
                    } else {
                        '.'
                    }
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

fn keys(add: bool, subtract: bool) -> Modifiers {
    Modifiers {
        add_selection: add,
        subtract_selection: subtract,
        ..Modifiers::default()
    }
}

#[test]
fn selection_tools_match_libresprite_ids_and_keys() {
    let tools: Vec<Box<dyn Tool>> = vec![
        Box::new(Marquee::rectangle()),
        Box::new(Marquee::ellipse()),
        Box::new(Lasso::default()),
        Box::new(PolygonalLasso::default()),
        Box::new(MagicWand::default()),
    ];
    let ids: Vec<_> = tools.iter().map(|tool| (tool.id(), tool.key())).collect();
    assert_eq!(
        ids,
        [
            ("rectangular_marquee", 'm'),
            ("elliptical_marquee", 'm'),
            ("lasso", 'q'),
            ("polygonal_lasso", 'q'),
            ("magic_wand", 'w'),
        ]
    );
    assert!(
        tools.iter().all(|tool| tool.edits()),
        "each gesture is an undo step"
    );
    let registered: Vec<_> = pixelee_editor::tools::all()
        .iter()
        .map(|tool| tool.id())
        .collect();
    for (id, _) in ids {
        assert!(registered.contains(&id), "{id} is registered");
    }
    let wand = MagicWand::default();
    assert_eq!(
        (wand.mode(), wand.tolerance(), wand.contiguous()),
        (SelectionMode::Replace, 0, true)
    );
}

#[test]
fn a_marquee_drag_selects_and_is_one_undo_step_that_keeps_the_file_clean() {
    let mut document = document(6, 4);
    let mut marquee = Marquee::rectangle();
    drag(&mut document, &mut marquee, (1, 1), &[(2, 1), (3, 2)]);
    assert_eq!(document.selection(), Some(rect(1, 1, 3, 2)));
    assert!(!document.session().dirty());
    // A new drag replaces the selection.
    drag(&mut document, &mut marquee, (4, 0), &[(5, 0)]);
    assert_eq!(document.selection(), Some(rect(4, 0, 2, 1)));
    document.undo().unwrap();
    assert_eq!(document.selection(), Some(rect(1, 1, 3, 2)));
    document.undo().unwrap();
    assert_eq!(document.selection(), None);
    assert!(document.undo().is_none());
}

#[test]
fn a_click_without_moving_deselects_in_the_replace_mode() {
    let mut document = document(6, 4);
    let mut marquee = Marquee::rectangle();
    drag(&mut document, &mut marquee, (1, 1), &[(3, 2)]);
    drag(&mut document, &mut marquee, (5, 3), &[]);
    assert_eq!(document.selection(), None);
    // The click replaced the mask, so it cannot be selected again.
    assert!(document.select(SelectCommand::Reselect).unwrap().is_none());
    document.undo().unwrap();
    assert_eq!(document.selection(), Some(rect(1, 1, 3, 2)));
    // In the add mode a click keeps the selection.
    document.set_modifiers(keys(true, false));
    drag(&mut document, &mut marquee, (5, 3), &[]);
    assert_eq!(document.selection(), Some(rect(1, 1, 3, 2)));
}

#[test]
fn add_and_subtract_come_from_keys_or_the_tool_mode() {
    let mut document = document(6, 4);
    let mut marquee = Marquee::rectangle();
    drag(&mut document, &mut marquee, (0, 0), &[(2, 1)]);
    document.set_modifiers(keys(true, false));
    drag(&mut document, &mut marquee, (4, 2), &[(5, 3)]);
    assert_eq!(
        selected(&document),
        ["###...", "###...", "....##", "....##"]
    );
    // Subtracting wins when both keys are held.
    document.set_modifiers(keys(true, true));
    drag(&mut document, &mut marquee, (1, 0), &[(1, 3)]);
    assert_eq!(
        selected(&document),
        ["#.#...", "#.#...", "....##", "....##"]
    );
    document.set_modifiers(Modifiers::default());
    marquee.set_mode(SelectionMode::Subtract);
    // The press is outside the selection: inside it would move the pixels.
    drag(&mut document, &mut marquee, (1, 0), &[(0, 1)]);
    assert_eq!(
        selected(&document),
        ["..#...", "..#...", "....##", "....##"]
    );
    marquee.set_mode(SelectionMode::Add);
    drag(&mut document, &mut marquee, (0, 3), &[(0, 3)]);
    assert_eq!(
        selected(&document),
        ["..#...", "..#...", "....##", "#...##"]
    );
}

#[test]
fn adding_to_a_hidden_selection_starts_from_nothing() {
    let mut document = document(4, 2);
    let mut marquee = Marquee::rectangle();
    drag(&mut document, &mut marquee, (0, 0), &[(1, 1)]);
    document.select(SelectCommand::Deselect).unwrap();
    marquee.set_mode(SelectionMode::Add);
    drag(&mut document, &mut marquee, (3, 0), &[(3, 1)]);
    assert_eq!(selected(&document), ["...#", "...#"]);
}

#[test]
fn marquees_follow_the_shape_modifiers_and_stay_on_the_canvas() {
    let mut document = document(5, 5);
    drag(&mut document, &mut Marquee::ellipse(), (0, 0), &[(4, 4)]);
    assert_eq!(
        selected(&document),
        [".###.", "#####", "#####", "#####", ".###."]
    );
    document.set_modifiers(Modifiers {
        square_aspect: true,
        ..Modifiers::default()
    });
    drag(&mut document, &mut Marquee::ellipse(), (0, 0), &[(4, 2)]);
    assert_eq!(
        selected(&document),
        [".#...", "###..", ".#...", ".....", "....."]
    );
    document.set_modifiers(Modifiers {
        from_center: true,
        ..Modifiers::default()
    });
    // A press inside a shown selection would move its pixels.
    document.select(SelectCommand::Deselect).unwrap();
    drag(&mut document, &mut Marquee::rectangle(), (1, 1), &[(3, 2)]);
    assert_eq!(
        document.selection(),
        Some(rect(0, 0, 4, 3)),
        "clipped at the left"
    );
}

#[test]
fn the_lasso_selects_inside_its_outline() {
    let mut document = document(7, 5);
    drag(
        &mut document,
        &mut Lasso::default(),
        (3, 0),
        &[(6, 4), (0, 4)],
    );
    assert_eq!(
        selected(&document),
        ["...#...", "..###..", ".#####.", ".#####.", "#######"]
    );
    drag(&mut document, &mut Lasso::default(), (0, 0), &[]);
    assert_eq!(
        document.selection(),
        None,
        "a click outside the selection deselects"
    );
}

#[test]
fn the_polygonal_lasso_takes_several_clicks_in_one_step() {
    let mut document = document(7, 5);
    let mut lasso = PolygonalLasso::default();
    drag(&mut document, &mut lasso, (3, 0), &[(6, 4)]);
    assert!(document.in_tool_gesture());
    document.hover(&mut lasso, (0, 4), RED).unwrap();
    drag(&mut document, &mut lasso, (0, 4), &[(6, 4)]);
    assert!(document.in_tool_gesture());
    drag(&mut document, &mut lasso, (6, 4), &[]);
    assert!(!document.in_tool_gesture());
    assert_eq!(
        selected(&document),
        ["...#...", "..###..", ".#####.", ".#####.", "#######"]
    );
    document.undo().unwrap();
    assert_eq!(document.selection(), None, "one undo step");
    // A first click without moving deselects and ends the gesture.
    document.set_selection(Some(rect(0, 0, 2, 2)));
    drag(&mut document, &mut lasso, (4, 4), &[]);
    assert!(!document.in_tool_gesture());
    assert_eq!(document.selection(), None);
}

#[test]
fn the_magic_wand_selects_matching_pixels_and_ignores_the_selection() {
    let mut document = document(5, 2);
    let mut pencil = Brush::pencil();
    drag(&mut document, &mut pencil, (2, 0), &[(2, 1)]);
    let mut wand = MagicWand::default();
    drag(&mut document, &mut wand, (0, 0), &[]);
    assert_eq!(selected(&document), ["##...", "##..."]);
    // The wand is not limited by the current selection.
    document.set_selection(Some(rect(4, 0, 1, 1)));
    drag(&mut document, &mut wand, (3, 1), &[]);
    assert_eq!(selected(&document), ["...##", "...##"]);
    wand.set_contiguous(false);
    document.set_modifiers(keys(false, true));
    drag(&mut document, &mut wand, (2, 0), &[]);
    assert_eq!(
        selected(&document),
        ["...##", "...##"],
        "subtracting the red line changes nothing"
    );
    document.set_modifiers(Modifiers::default());
    drag(&mut document, &mut wand, (0, 1), &[]);
    assert_eq!(selected(&document), ["##.##", "##.##"]);
}

#[test]
fn select_all_deselect_reselect_and_invert() {
    let mut document = document(4, 3);
    assert!(document.select(SelectCommand::Reselect).unwrap().is_none());
    document.select(SelectCommand::All).unwrap();
    assert_eq!(document.selection(), Some(rect(0, 0, 4, 3)));
    document.select(SelectCommand::Deselect).unwrap();
    assert_eq!(document.selection(), None);
    assert!(document.select(SelectCommand::Deselect).unwrap().is_none());
    document.select(SelectCommand::Reselect).unwrap();
    assert_eq!(document.selection(), Some(rect(0, 0, 4, 3)));
    assert!(document.select(SelectCommand::Reselect).unwrap().is_none());
    document.set_selection(Some(rect(1, 1, 2, 1)));
    document.select(SelectCommand::Invert).unwrap();
    assert_eq!(selected(&document), ["####", "#..#", "####"]);
    assert!(!document.session().dirty());
    // Each command is an undo step.
    document.undo().unwrap();
    assert_eq!(document.selection(), Some(rect(1, 1, 2, 1)));
    document.select(SelectCommand::Deselect).unwrap();
    document.select(SelectCommand::Invert).unwrap();
    assert_eq!(
        document.selection(),
        Some(rect(0, 0, 4, 3)),
        "inverting nothing selects all"
    );
}

#[test]
fn select_by_color_uses_the_current_cel_and_its_position() {
    let mut sprite = Sprite::from_image(Image::blank(6, 3, Depth::Rgba, 0).unwrap()).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    let mut cel = Cel::image(Image::blank(2, 2, Depth::Rgba, 255).unwrap());
    cel.x = 3;
    cel.y = 1;
    sprite.set_cel(0, layer, cel).unwrap();
    let mut document = Document::new(Project::new(sprite));
    document.select_by_color([255; 4], 0).unwrap();
    assert_eq!(selected(&document), ["......", "...##.", "...##."]);
    document.select_by_color([250, 250, 250, 255], 4).unwrap();
    assert_eq!(
        document.selection(),
        None,
        "5 away is outside a tolerance of 4"
    );
    document.select_by_color([250, 250, 250, 255], 5).unwrap();
    assert_eq!(document.selection(), Some(rect(3, 1, 2, 2)));
}

#[test]
fn select_content_frames_the_cel_pixels() {
    let mut document = document(5, 4);
    let mut pencil = Brush::pencil();
    drag(&mut document, &mut pencil, (1, 1), &[]);
    drag(&mut document, &mut pencil, (3, 2), &[]);
    document.select_content().unwrap();
    assert_eq!(document.selection(), Some(rect(1, 1, 3, 2)));
    // A background layer compares with the color at the top-left corner.
    let layer = document.layer().unwrap();
    document
        .edit_layer(LayerCommand::ToBackground {
            layer,
            fill: vec![255; 4],
        })
        .unwrap();
    document.select(SelectCommand::Deselect).unwrap();
    document.select_content().unwrap();
    assert_eq!(document.selection(), Some(rect(1, 1, 3, 2)));
}

#[test]
fn select_content_of_an_empty_cel_selects_the_whole_cel() {
    let mut document = document(3, 2);
    document.select_content().unwrap();
    assert_eq!(document.selection(), Some(rect(0, 0, 3, 2)));
}

#[test]
fn modify_changes_the_shown_selection() {
    let mut document = document(5, 5);
    let modify = |modification, radius| SelectCommand::Modify {
        modification,
        radius,
        brush: BrushType::Square,
    };
    assert!(
        document
            .select(modify(Modification::Expand, 1))
            .unwrap()
            .is_none()
    );
    document.set_selection(Some(rect(2, 2, 1, 1)));
    document.select(modify(Modification::Expand, 1)).unwrap();
    assert_eq!(document.selection(), Some(rect(1, 1, 3, 3)));
    document.select(modify(Modification::Border, 1)).unwrap();
    assert_eq!(
        selected(&document),
        [".....", ".###.", ".#.#.", ".###.", "....."]
    );
    document.undo().unwrap();
    document.select(modify(Modification::Contract, 1)).unwrap();
    assert_eq!(document.selection(), Some(rect(2, 2, 1, 1)));
}

#[test]
fn masks_save_and_load_as_msk_files() {
    let mut document = document(5, 5);
    assert!(document.save_mask().is_err(), "nothing is selected");
    drag(&mut document, &mut Marquee::ellipse(), (0, 0), &[(4, 4)]);
    let bytes = document.save_mask().unwrap();
    let ellipse = document.mask().cloned();
    document.select(SelectCommand::Deselect).unwrap();
    document.load_mask(&bytes).unwrap();
    assert_eq!(document.mask().cloned(), ellipse);
    assert!(document.load_mask(b"not a mask").is_err());
    assert_eq!(
        document.mask().cloned(),
        ellipse,
        "a failed load keeps the selection"
    );
}

#[test]
fn painting_tools_stay_inside_any_selection_shape() {
    let mut document = document(5, 5);
    drag(&mut document, &mut Marquee::ellipse(), (0, 0), &[(4, 4)]);
    let mut fill = ShapeTool::filled_rectangle();
    drag(&mut document, &mut fill, (0, 0), &[(4, 4)]);
    assert_eq!(
        painted(&document),
        [".###.", "#####", "#####", "#####", ".###."]
    );
    document.undo().unwrap();
    let mut pencil = Brush::pencil();
    drag(&mut document, &mut pencil, (0, 0), &[(4, 0), (4, 4)]);
    assert_eq!(
        painted(&document),
        [".###.", "....#", "....#", "....#", "....."]
    );
}

#[test]
fn copying_clears_pixels_outside_the_selection() {
    let mut document = document(5, 5);
    let mut fill = ShapeTool::filled_rectangle();
    drag(&mut document, &mut fill, (0, 0), &[(4, 4)]);
    drag(&mut document, &mut Marquee::ellipse(), (0, 0), &[(4, 4)]);
    let image = document.copy().unwrap();
    assert_eq!((image.width(), image.height()), (5, 5));
    assert_eq!(image.pixel(0, 0), Some(&[0; 4][..]));
    assert_eq!(image.pixel(1, 0), Some(&RED[..]));
    assert_eq!(image.pixel(0, 1), Some(&RED[..]));
    document.set_selection(Some(rect_between((1, 1), (2, 2))));
    let image = document.copy().unwrap();
    assert_eq!((image.width(), image.height()), (2, 2));
}

#[test]
fn undoing_a_selection_keeps_a_saved_document_clean() {
    let mut document = document(4, 4);
    drag(&mut document, &mut Brush::pencil(), (1, 1), &[]);
    assert!(document.session().dirty());
    document.session_mut().mark_saved();
    document.select(SelectCommand::All).unwrap();
    assert!(!document.session().dirty());
    document.undo().unwrap();
    assert!(!document.session().dirty());
    assert_eq!(document.selection(), None);
    // The next undo removes the pixel, which changes the document again.
    document.undo().unwrap();
    assert!(document.session().dirty());
}
