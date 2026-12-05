// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{Brush as Shape, BrushType, Depth, FreehandAlgorithm, Image, Rgba, Sprite};
use pixelee_editor::tools::Brush;
use pixelee_editor::{Document, Tool, rect_between};

const RED: Rgba = [255, 0, 0, 255];

fn document(width: u16, height: u16) -> Document {
    let image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
    Document::new(Project::new(Sprite::from_image(image).unwrap()))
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

fn stroke(document: &mut Document, tool: &mut Brush, points: &[(u16, u16)]) {
    document.press(tool, points[0], RED).unwrap();
    for &point in &points[1..] {
        document.drag(tool, point, RED).unwrap();
    }
    document.release(tool, RED).unwrap();
}

#[test]
fn the_defaults_match_libresprite() {
    let pencil = Brush::pencil();
    assert_eq!(pencil.shape(), &Shape::new(BrushType::Circle, 1, 0));
    assert_eq!(pencil.algorithm(), FreehandAlgorithm::Regular);
    assert_eq!((pencil.id(), pencil.key()), ("pencil", 'b'));
    let eraser = Brush::eraser();
    assert_eq!((eraser.id(), eraser.key()), ("eraser", 'e'));
}

#[test]
fn a_circle_brush_stamps_its_mask_along_the_line() {
    let mut document = document(9, 5);
    let mut pencil = Brush::pencil();
    pencil.set_shape(Shape::new(BrushType::Circle, 3, 0));
    stroke(&mut document, &mut pencil, &[(1, 2), (6, 2)]);
    assert_eq!(
        painted(&document),
        [
            ".........",
            ".######..",
            "########.",
            ".######..",
            ".........",
        ]
    );
}

#[test]
fn brushes_are_clipped_at_the_canvas_edges() {
    let mut document = document(4, 4);
    let mut pencil = Brush::pencil();
    pencil.set_shape(Shape::new(BrushType::Square, 4, 0));
    stroke(&mut document, &mut pencil, &[(0, 0)]);
    assert_eq!(painted(&document), ["##..", "##..", "....", "...."]);
}

#[test]
fn a_rotated_square_stamps_a_diamond() {
    let mut document = document(7, 7);
    let mut pencil = Brush::pencil();
    pencil.set_shape(Shape::new(BrushType::Square, 4, 45));
    stroke(&mut document, &mut pencil, &[(3, 3)]);
    assert_eq!(
        painted(&document),
        [
            ".......", "...#...", "..###..", ".#####.", "..###..", "...#...", ".......",
        ]
    );
}

#[test]
fn pixel_perfect_strokes_drop_corner_pixels() {
    let samples = [(0, 0), (1, 0), (1, 1), (2, 1), (2, 2), (3, 2)];
    let mut regular = document(4, 3);
    stroke(&mut regular, &mut Brush::pencil(), &samples);
    assert_eq!(painted(&regular), ["##..", ".##.", "..##"]);

    let mut perfect = document(4, 3);
    let mut pencil = Brush::pencil();
    pencil.set_algorithm(FreehandAlgorithm::PixelPerfect);
    stroke(&mut perfect, &mut pencil, &samples);
    assert_eq!(painted(&perfect), ["#...", ".#..", "..##"]);
    perfect.undo().unwrap();
    assert_eq!(painted(&perfect), ["...."; 3], "one undo step");
}

#[test]
fn the_end_pixel_is_drawn_on_release() {
    let mut document = document(3, 2);
    let mut pencil = Brush::pencil();
    pencil.set_algorithm(FreehandAlgorithm::PixelPerfect);
    document.press(&mut pencil, (0, 0), RED).unwrap();
    document.drag(&mut pencil, (2, 0), RED).unwrap();
    assert_eq!(painted(&document), ["##.", "..."]);
    let feedback = document.release(&mut pencil, RED).unwrap();
    assert_eq!(feedback.edits.len(), 1);
    assert_eq!(painted(&document), ["###", "..."]);
}

#[test]
fn dots_skip_the_gaps_between_samples() {
    let mut document = document(7, 1);
    let mut pencil = Brush::pencil();
    pencil.set_algorithm(FreehandAlgorithm::Dots);
    stroke(&mut document, &mut pencil, &[(0, 0), (3, 0), (6, 0)]);
    assert_eq!(painted(&document), ["#..#..#"]);
}

#[test]
fn the_eraser_uses_the_brush_and_the_selection_limits_it() {
    let mut document = document(5, 5);
    let mut pencil = Brush::pencil();
    pencil.set_shape(Shape::new(BrushType::Square, 5, 0));
    stroke(&mut document, &mut pencil, &[(2, 2)]);
    document.set_selection(Some(rect_between((0, 0), (4, 1))));
    let mut eraser = Brush::eraser();
    eraser.set_shape(Shape::new(BrushType::Line, 5, 90));
    stroke(&mut document, &mut eraser, &[(2, 2)]);
    assert_eq!(
        painted(&document),
        ["##.##", "##.##", "#####", "#####", "#####"]
    );
}
