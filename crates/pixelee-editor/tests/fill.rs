// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{Cel, Depth, Image, Mask, Rgba, Sprite};
use pixelee_editor::commands::select::SelectCommand;
use pixelee_editor::tools::{Brush, FillReference, PaintBucket};
use pixelee_editor::{Document, Tool, rect_between};

const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];

fn document(width: u16, height: u16) -> Document {
    let image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
    Document::new(Project::new(Sprite::from_image(image).unwrap()))
}

/// The current layer's pixels in canvas coordinates: `.` transparent, `r` red, `b` blue.
fn pixels(document: &Document) -> Vec<String> {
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
                    match pixel {
                        Some([255, 0, 0, 255]) => 'r',
                        Some([0, 0, 255, 255]) => 'b',
                        Some([.., 0]) | None => '.',
                        Some(_) => '?',
                    }
                })
                .collect()
        })
        .collect()
}

fn draw(document: &mut Document, points: &[(u16, u16)], color: Rgba) {
    let mut pencil = Brush::pencil();
    document.press(&mut pencil, points[0], color).unwrap();
    for &point in &points[1..] {
        document.drag(&mut pencil, point, color).unwrap();
    }
    document.release(&mut pencil, color).unwrap();
}

fn click(document: &mut Document, tool: &mut PaintBucket, at: (u16, u16), color: Rgba) {
    document.press(tool, at, color).unwrap();
    document.release(tool, color).unwrap();
}

#[test]
fn the_defaults_match_libresprite() {
    let bucket = PaintBucket::default();
    assert_eq!(
        (bucket.tolerance(), bucket.contiguous(), bucket.reference()),
        (0, true, FillReference::ActiveLayer)
    );
    assert_eq!((bucket.id(), bucket.key()), ("paint_bucket", 'g'));
}

#[test]
fn a_contiguous_fill_stops_at_other_colors() {
    let mut document = document(5, 4);
    draw(&mut document, &[(2, 0), (2, 3)], RED);
    click(&mut document, &mut PaintBucket::default(), (0, 0), BLUE);
    assert_eq!(pixels(&document), ["bbr..", "bbr..", "bbr..", "bbr.."]);
    // One click is one undo step.
    document.undo().unwrap();
    assert_eq!(pixels(&document), ["..r.."; 4]);
}

#[test]
fn a_non_contiguous_fill_replaces_every_match() {
    let mut document = document(5, 2);
    draw(&mut document, &[(2, 0), (2, 1)], RED);
    let mut bucket = PaintBucket::default();
    bucket.set_contiguous(false);
    click(&mut document, &mut bucket, (0, 0), BLUE);
    assert_eq!(pixels(&document), ["bbrbb", "bbrbb"]);
}

#[test]
fn tolerance_compares_with_the_pressed_pixel() {
    let mut document = document(4, 1);
    draw(&mut document, &[(1, 0)], [240, 0, 0, 255]);
    draw(&mut document, &[(2, 0)], [250, 0, 0, 255]);
    draw(&mut document, &[(3, 0)], RED);
    let mut bucket = PaintBucket::default();
    bucket.set_tolerance(10);
    click(&mut document, &mut bucket, (3, 0), BLUE);
    // 240 is 15 away from the pressed 255, although only 10 from its neighbour.
    assert_eq!(pixels(&document), [".?bb"]);
}

#[test]
fn pixels_outside_the_cel_count_as_transparent() {
    let mut sprite = Sprite::from_image(Image::blank(6, 3, Depth::Rgba, 0).unwrap()).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    let mut cel = Cel::image(Image::blank(2, 2, Depth::Rgba, 255).unwrap());
    cel.x = 2;
    sprite.set_cel(0, layer, cel).unwrap();
    let mut document = Document::new(Project::new(sprite));
    click(&mut document, &mut PaintBucket::default(), (0, 1), RED);
    let sprite = document.sprite();
    let image = sprite.image(0, layer).unwrap();
    let cel = sprite.cel(0, layer).unwrap();
    // The fill went around the opaque cel area, which kept its pixels.
    assert_eq!((cel.x, image.width(), image.height()), (0, 6, 3));
    assert_eq!(image.pixel(0, 1), Some(&RED[..]));
    assert_eq!(image.pixel(5, 1), Some(&RED[..]));
    assert_eq!(image.pixel(2, 2), Some(&RED[..]));
    assert_eq!(image.pixel(2, 1), Some(&[255, 255, 255, 255][..]));
}

#[test]
fn all_layers_compares_the_composited_frame() {
    let mut document = document(5, 1);
    draw(&mut document, &[(2, 0)], RED);
    document.add_layer().unwrap();
    let mut bucket = PaintBucket::default();
    click(&mut document, &mut bucket, (0, 0), BLUE);
    assert_eq!(pixels(&document), ["bbbbb"], "the new layer is empty");
    document.undo().unwrap();
    bucket.set_reference(FillReference::AllLayers);
    click(&mut document, &mut bucket, (0, 0), BLUE);
    assert_eq!(pixels(&document), ["bb..."]);
}

#[test]
fn the_fill_stops_at_the_selection_edge() {
    let mut document = document(4, 2);
    document.set_selection(Some(rect_between((1, 0), (2, 1))));
    // As in LibreSprite, a press outside the selection fills nothing.
    click(&mut document, &mut PaintBucket::default(), (0, 0), BLUE);
    assert_eq!(pixels(&document), ["....", "...."]);
    click(&mut document, &mut PaintBucket::default(), (2, 1), BLUE);
    assert_eq!(pixels(&document), [".bb.", ".bb."]);
}

#[test]
fn selected_parts_joined_outside_the_selection_fill_separately() {
    let mut document = document(5, 2);
    // Two selected columns, joined only through unselected pixels.
    let left = Mask::from_rect(rect_between((0, 0), (0, 1)));
    let right = Mask::from_rect(rect_between((4, 0), (4, 1)));
    document
        .select(SelectCommand::Set(left.union(&right)))
        .unwrap();
    click(&mut document, &mut PaintBucket::default(), (0, 0), BLUE);
    assert_eq!(pixels(&document), ["b....", "b...."]);
}

#[test]
fn indexed_fills_compare_palette_indices() {
    use pixelee_core::PaletteEntry;
    let mut sprite = Sprite::blank(4, 1, Depth::Indexed).unwrap();
    let entry = |color| PaletteEntry { color, name: None };
    sprite.palettes.insert(
        0,
        vec![
            entry([0, 0, 0, 0]),
            entry(RED),
            entry([254, 0, 0, 255]),
            entry(BLUE),
        ],
    );
    let mut document = Document::new(Project::new(sprite));
    draw(&mut document, &[(1, 0)], [254, 0, 0, 255]);
    let mut bucket = PaintBucket::default();
    click(&mut document, &mut bucket, (3, 0), BLUE);
    let image = |document: &Document| {
        let sprite = document.sprite();
        let layer = document.layer().unwrap();
        let (image, cel) = (
            sprite.image(0, layer).unwrap(),
            sprite.cel(0, layer).unwrap(),
        );
        (0..4)
            .map(|x| {
                u16::try_from(x - i32::from(cel.x))
                    .ok()
                    .and_then(|u| image.pixel(u, 0))
                    .map_or(sprite.transparent, |pixel| pixel[0])
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(image(&document), [0, 2, 3, 3]);
    document.undo().unwrap();
    bucket.set_tolerance(2);
    click(&mut document, &mut bucket, (3, 0), BLUE);
    assert_eq!(
        image(&document),
        [3, 3, 3, 3],
        "indices 0 to 2 are within 2 of 0"
    );
}
