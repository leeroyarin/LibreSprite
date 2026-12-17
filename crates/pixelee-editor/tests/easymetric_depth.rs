// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{
    Brush as Shape, BrushType, Cel, CelData, Depth, Image, Layer, LayerId, Rect, Rgba, Slice,
    SliceBounds, SliceKey, Sprite,
};
use pixelee_editor::easymetric::{
    BASE, DEPTH, DEPTH_LAYER_COLOR, DEPTH_SIZE_MAX, DepthStroke, DepthTool, DepthValue, FLAT_DEPTH,
    GENERATE_DEPTH_LABEL, GENERATED_DEPTH_TIP, NewObject, ROOT_KEY, TEXTURE, box_face_sizes,
    depth_footprint, depth_key, depth_line, depth_normal_size, depth_step, depth_value,
    object_layers, object_rects, object_sizes,
};
use pixelee_editor::tools::{
    self, STUDIO_EXIT_TOOL, STUDIO_GROUP, StudioTool, is_studio_tool, tool_after_studio,
};
use pixelee_editor::{Button, Document, Tool, ToolGroup};
use pixelee_model3d::Face;

const C: Rgba = [200, 10, 20, 255];
const TEX: Rgba = [1, 2, 3, 255];
const CLEAR: Rgba = [0; 4];
const WHITE: Rgba = [255; 4];
const BLACK: Rgba = [0, 0, 0, 255];

#[derive(Clone, Copy)]
enum Sheet {
    Base,
    Texture,
    Depth,
}

fn bounds(rect: Rect) -> SliceBounds {
    SliceBounds::new(rect.x, rect.y, u32::from(rect.w), u32::from(rect.h))
}

fn add_slices(sprite: &mut Sprite, model: [u32; 3]) {
    let layout = box_face_sizes(model).layout();
    for face in Face::ALL {
        let rect = layout.face_rect(face);
        let slice = Slice::with_keys(face.slice_name(), vec![SliceKey::new(0, bounds(rect))]);
        sprite.add_slice(slice);
    }
}

/// A set-up model whose sheets `names` (bottom to top) are blank on `frames` frames.
fn sheets(model: [u32; 3], frames: usize, names: &[&str]) -> Sprite {
    let sheet = box_face_sizes(model).layout().sheet_size();
    let (w, h) = (sheet.w as u16, sheet.h as u16);
    let mut sprite = Sprite::empty(w, h, Depth::Rgba).unwrap();
    for _ in 0..frames {
        sprite.append_frame(100).unwrap();
    }
    for name in names {
        let id = sprite.add_layer(Layer::image(*name), 0).unwrap();
        for frame in 0..frames as u16 {
            let blank = Image::blank(w, h, Depth::Rgba, 0).unwrap();
            sprite.set_cel(frame, id, Cel::image(blank)).unwrap();
        }
    }
    add_slices(&mut sprite, model);
    sprite
}

/// A model with blank Depth under Base and Texture.
fn blank(model: [u32; 3]) -> Sprite {
    sheets(model, 1, &[DEPTH, BASE, TEXTURE])
}

/// A model whose Base covers every face and whose Depth is flat 128.
fn block(model: [u32; 3]) -> Sprite {
    let mut sprite = blank(model);
    for face in Face::ALL {
        fill_face(&mut sprite, ROOT_KEY, Sheet::Base, face, C);
        fill_face(&mut sprite, ROOT_KEY, Sheet::Texture, face, TEX);
        fill_face(&mut sprite, ROOT_KEY, Sheet::Depth, face, gray(128));
    }
    sprite
}

fn gray(g: u8) -> Rgba {
    [g, g, g, 255]
}

fn open_doc(sprite: &Sprite) -> Document {
    Document::new(Project::new(sprite.clone()))
}

fn layer(sprite: &Sprite, key: &str, sheet: Sheet) -> LayerId {
    let layers = object_layers(sprite, key);
    match sheet {
        Sheet::Base => layers.base,
        Sheet::Texture => layers.texture,
        Sheet::Depth => layers.depth,
    }
    .unwrap()
}

fn rect(sprite: &Sprite, key: &str, face: Face) -> Rect {
    object_rects(sprite, key)[face.index()]
}

/// Writes a face pixel on frame 0's cel, keeping the cel position.
#[allow(clippy::too_many_arguments)]
fn put_at(sprite: &mut Sprite, key: &str, sheet: Sheet, face: Face, u: i32, v: i32, px: Rgba) {
    let id = layer(sprite, key, sheet);
    let r = rect(sprite, key, face);
    let cel = sprite.cel(0, id).unwrap().clone();
    let CelData::Pixels(mut image) = cel.data.clone() else {
        panic!("not a pixel cel");
    };
    let x = (r.x + u - i32::from(cel.x)) as u16;
    let y = (r.y + v - i32::from(cel.y)) as u16;
    assert!(image.pixel(x, y).is_some());
    image.set_pixel(x, y, &px);
    let cel = Cel {
        data: CelData::Pixels(image),
        ..cel
    };
    sprite.set_cel(0, id, cel).unwrap();
}

fn fill_face(sprite: &mut Sprite, key: &str, sheet: Sheet, face: Face, px: Rgba) {
    let r = rect(sprite, key, face);
    for v in 0..i32::from(r.h) {
        for u in 0..i32::from(r.w) {
            put_at(sprite, key, sheet, face, u, v, px);
        }
    }
}

/// A face pixel on `frame`, through links and cel positions; transparent outside the cel.
fn px(sprite: &Sprite, key: &str, sheet: Sheet, frame: u16, face: Face, u: i32, v: i32) -> Rgba {
    let id = layer(sprite, key, sheet);
    let r = rect(sprite, key, face);
    let source = sprite.cel_source_frame(frame, id).unwrap();
    let cel = sprite.cel(source, id).unwrap();
    let CelData::Pixels(image) = &cel.data else {
        panic!("not a pixel cel");
    };
    let (x, y) = (r.x + u - i32::from(cel.x), r.y + v - i32::from(cel.y));
    match (u16::try_from(x), u16::try_from(y)) {
        (Ok(x), Ok(y)) => image
            .pixel(x, y)
            .map_or(CLEAR, |p| [p[0], p[1], p[2], p[3]]),
        _ => CLEAR,
    }
}

fn depth(sprite: &Sprite, face: Face, u: i32, v: i32) -> Rgba {
    px(sprite, ROOT_KEY, Sheet::Depth, 0, face, u, v)
}

fn base(sprite: &Sprite, face: Face, u: i32, v: i32) -> Rgba {
    px(sprite, ROOT_KEY, Sheet::Base, 0, face, u, v)
}

/// The red channel of each pixel of a face row on Depth; `-1` for a transparent pixel.
fn depth_row(sprite: &Sprite, key: &str, face: Face, v: i32) -> Vec<i32> {
    let r = rect(sprite, key, face);
    (0..i32::from(r.w))
        .map(|u| {
            let p = px(sprite, key, Sheet::Depth, 0, face, u, v);
            if p[3] > 16 { i32::from(p[0]) } else { -1 }
        })
        .collect()
}

fn brush(tool: DepthTool, face: Face, button: Button, size: u16) -> DepthStroke {
    DepthStroke {
        tool,
        face,
        frame: 0,
        button,
        size,
        square: false,
        foreground: WHITE,
        background: BLACK,
    }
}

/// Canvas points of face-local points.
fn at(sprite: &Sprite, face: Face, points: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let r = rect(sprite, ROOT_KEY, face);
    points.iter().map(|&(u, v)| (r.x + u, r.y + v)).collect()
}

fn run(doc: &mut Document, stroke: &DepthStroke, points: &[(i32, i32)]) -> bool {
    let canvas = at(doc.sprite(), stroke.face, points);
    doc.depth_stroke(ROOT_KEY, stroke, &canvas)
        .unwrap()
        .is_some()
}

fn raise(doc: &mut Document, face: Face, points: &[(i32, i32)]) -> bool {
    run(
        doc,
        &brush(DepthTool::Brush, face, Button::Primary, 1),
        points,
    )
}

fn carve(doc: &mut Document, face: Face, points: &[(i32, i32)]) -> bool {
    run(
        doc,
        &brush(DepthTool::Brush, face, Button::Secondary, 1),
        points,
    )
}

/// The face pixels whose Depth differs between two sprites.
fn changed(a: &Sprite, b: &Sprite, face: Face) -> Vec<(i32, i32)> {
    let r = rect(a, ROOT_KEY, face);
    let mut out = Vec::new();
    for v in 0..i32::from(r.h) {
        for u in 0..i32::from(r.w) {
            if depth(a, face, u, v) != depth(b, face, u, v) {
                out.push((u, v));
            }
        }
    }
    out
}

fn layer_index(sprite: &Sprite, id: LayerId) -> usize {
    sprite.layers().iter().position(|l| l.id() == id).unwrap()
}

#[test]
fn surface_depth_tool_group_and_defaults() {
    // Three studio tools in toolbar order, apart from the normal toolbox.
    let studio = tools::studio();
    let ids: Vec<_> = studio.iter().map(|t| t.id()).collect();
    assert_eq!(ids, ["depth_brush", "depth_pencil", "depth_fill"]);
    let labels: Vec<_> = studio.iter().map(|t| t.label()).collect();
    assert_eq!(
        labels,
        [
            "Depth Brush (Easymetric)",
            "Depth Pencil (Easymetric)",
            "Depth Fill (Easymetric)"
        ]
    );
    assert_eq!(STUDIO_GROUP, "easymetric_depth_tools");
    assert!(studio.iter().all(|t| t.group() == ToolGroup::Paint));
    assert!(studio.iter().all(|t| t.key() == '\0'));
    let normal: Vec<_> = tools::all().iter().map(|t| t.id()).collect();
    assert!(ids.iter().all(|id| !normal.contains(id)));
    assert!(ids.iter().all(|id| is_studio_tool(id)));
    assert!(!is_studio_tool("pencil"));
    for tool in DepthTool::ALL {
        assert_eq!(DepthTool::from_id(tool.id()), Some(tool));
    }
    assert_eq!(DepthTool::from_id("pencil"), None);

    // Closing the studio swaps an active depth tool for the pencil and keeps any other tool.
    assert_eq!(STUDIO_EXIT_TOOL, "pencil");
    for id in ids {
        assert_eq!(tool_after_studio(id), "pencil");
    }
    assert_eq!(tool_after_studio("eraser"), "eraser");

    // Default brush sizes: 5 and 1; the fill has no brush.
    let mut sizes = Vec::new();
    for mut tool in tools::studio() {
        sizes.push(tool.settings().brush.map(|b| b.size()));
    }
    assert_eq!(sizes, [Some(5), Some(1), None]);
    assert_eq!(DepthTool::Brush.default_size(), Some(5));
    assert_eq!(DepthTool::Pencil.default_size(), Some(1));
    assert_eq!(DepthTool::Fill.default_size(), None);
    assert_eq!(depth_footprint(5, false).len(), 13);
    assert_eq!(depth_footprint(1, false), [(0, 0)]);

    // The stroke comes from the tool's brush: size and square.
    let mut pencil = StudioTool::new(DepthTool::Pencil);
    assert_eq!(pencil.kind(), DepthTool::Pencil);
    assert_eq!(pencil.shape().size(), 1);
    let stroke = pencil.stroke(Face::Left, 3, Button::Secondary, C, TEX);
    assert_eq!(
        stroke,
        DepthStroke {
            tool: DepthTool::Pencil,
            face: Face::Left,
            frame: 3,
            button: Button::Secondary,
            size: 1,
            square: false,
            foreground: C,
            background: TEX,
        }
    );
    *pencil.settings().brush.unwrap() = Shape::new(BrushType::Square, 7, 0);
    let stroke = pencil.stroke(Face::Top, 0, Button::Primary, C, TEX);
    assert_eq!((stroke.size, stroke.square), (7, true));
    let mut line = StudioTool::new(DepthTool::Brush);
    *line.settings().brush.unwrap() = Shape::new(BrushType::Line, 3, 0);
    assert!(!line.stroke(Face::Top, 0, Button::Primary, C, TEX).square);

    // The depth ink is a no-op: the normal tool path changes nothing and records no step.
    let sprite = block([8, 8, 8]);
    let mut doc = open_doc(&sprite);
    doc.set_layer(layer(&sprite, ROOT_KEY, Sheet::Depth));
    let r = rect(&sprite, ROOT_KEY, Face::Front);
    let p = (r.x as u16 + 2, r.y as u16 + 2);
    for mut tool in tools::studio() {
        assert!(!tool.edits());
        doc.press(tool.as_mut(), p, WHITE).unwrap();
        doc.drag(tool.as_mut(), (p.0 + 2, p.1), WHITE).unwrap();
        doc.release(tool.as_mut(), WHITE).unwrap();
    }
    assert!(*doc.sprite() == sprite);
    assert!(doc.session().undo_label().is_none());

    // Tooltips and the tips shown when a tool is picked.
    assert!(
        DepthTool::Brush
            .tooltip()
            .starts_with("* Left Button: raise the surface (bump)\n")
    );
    assert!(
        DepthTool::Pencil
            .tooltip()
            .ends_with("A transparent color cuts a hole.")
    );
    assert!(
        DepthTool::Fill
            .tooltip()
            .starts_with("Fills the connected area of equal depth")
    );
    assert_eq!(
        DepthTool::Brush.tip(),
        "Depth Brush: left click raises, right click lowers the surface. Brush size = the normal brush size."
    );
    assert!(DepthTool::Pencil.tip().ends_with("Transparent = hole."));
    assert!(
        DepthTool::Fill
            .tip()
            .starts_with("Depth Fill: fills the connected area")
    );
    let undo: Vec<_> = DepthTool::ALL.iter().map(|t| t.undo_label()).collect();
    assert_eq!(undo, ["Depth Brush", "Depth Pencil", "Depth Fill"]);
}

#[test]
fn surface_depth_footprint_and_line() {
    // A disc of radius (size - 1) / 2; even sizes act like the odd size below.
    let counts: Vec<_> = (1..=8).map(|s| depth_footprint(s, false).len()).collect();
    assert_eq!(counts, [1, 1, 5, 5, 13, 13, 29, 29]);
    let squares: Vec<_> = (1..=8).map(|s| depth_footprint(s, true).len()).collect();
    assert_eq!(squares, [1, 1, 9, 9, 25, 25, 49, 49]);
    assert_eq!(
        depth_footprint(3, false),
        [(0, -1), (-1, 0), (0, 0), (1, 0), (0, 1)]
    );
    // Size clamps to 1..=64.
    assert_eq!(depth_footprint(0, false), [(0, 0)]);
    assert_eq!(DEPTH_SIZE_MAX, 64);
    assert_eq!(
        depth_footprint(500, true).len(),
        depth_footprint(64, true).len()
    );
    assert_eq!(depth_footprint(64, true).len(), 63 * 63);

    // The line from the last point, rounding halves away from zero.
    assert_eq!(
        depth_line((0, 0), (5, 2)),
        [(1, 0), (2, 1), (3, 1), (4, 2), (5, 2)]
    );
    assert_eq!(depth_line((0, 0), (4, 2)), [(1, 1), (2, 1), (3, 2), (4, 2)]);
    assert_eq!(
        depth_line((0, 0), (-4, -2)),
        [(-1, -1), (-2, -1), (-3, -2), (-4, -2)]
    );
    assert_eq!(depth_line((3, 3), (3, 3)), []);
    assert_eq!(depth_line((2, 5), (2, 2)), [(2, 4), (2, 3), (2, 2)]);
    assert_eq!(depth_line((0, 0), (2, 4)), [(1, 1), (1, 2), (2, 3), (2, 4)]);
}

#[test]
fn surface_depth_brush_changes_each_pixel_once() {
    // N, D and the step per face; a 6 x 10 x 14 model.
    let sizes = box_face_sizes([6, 10, 14]);
    let normals: Vec<_> = Face::ALL
        .iter()
        .map(|&f| depth_normal_size(f, &sizes))
        .collect();
    assert_eq!(normals, [10, 10, 14, 14, 6, 6]);
    assert_eq!(depth_step(0), 128.0);
    assert_eq!(depth_step(1), 128.0);
    assert_eq!(depth_step(3), 128.0);
    assert_eq!(depth_step(6), 128.0 / 3.0);
    assert_eq!(depth_step(7), 128.0 / 3.0);
    assert_eq!(depth_step(16), 16.0);
    assert_eq!(depth_step(25), 128.0 / 12.0);
    assert_eq!(depth_step(32), 8.0);

    // A 16-cube steps by 16. A stroke over the same pixels back and forth changes each once.
    let sprite = block([16, 16, 16]);
    let mut doc = open_doc(&sprite);
    assert!(raise(
        &mut doc,
        Face::Front,
        &[(3, 3), (6, 3), (3, 3), (6, 3)]
    ));
    assert_eq!(doc.session().undo_label(), Some("Depth Brush"));
    let once = doc.sprite().clone();
    let row: Vec<_> = (2..8).map(|u| depth(&once, Face::Front, u, 3)[0]).collect();
    assert_eq!(row, [128, 144, 144, 144, 144, 128]);
    assert_eq!(depth(&once, Face::Front, 4, 3), gray(144));
    assert_eq!(changed(&sprite, &once, Face::Front).len(), 4);
    // Overlapping dabs of a big brush change each pixel once too.
    let wide = brush(DepthTool::Brush, Face::Front, Button::Primary, 5);
    assert!(run(&mut doc, &wide, &[(8, 8), (9, 8), (10, 9), (8, 8)]));
    assert_eq!(depth(doc.sprite(), Face::Front, 9, 8), gray(144));
    assert_eq!(depth(doc.sprite(), Face::Front, 8, 10), gray(144));
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == once);

    // A second stroke steps again; the right button lowers.
    assert!(raise(&mut doc, Face::Front, &[(3, 3)]));
    assert_eq!(depth(doc.sprite(), Face::Front, 3, 3), gray(160));
    assert!(carve(&mut doc, Face::Top, &[(0, 0)]));
    assert_eq!(depth(doc.sprite(), Face::Top, 0, 0), gray(112));
    // Raising clamps at 255; transparent depth inside Base counts as 128.
    let mut sprite = block([16, 16, 16]);
    put_at(
        &mut sprite,
        ROOT_KEY,
        Sheet::Depth,
        Face::Back,
        0,
        0,
        gray(250),
    );
    put_at(&mut sprite, ROOT_KEY, Sheet::Depth, Face::Back, 1, 0, CLEAR);
    put_at(
        &mut sprite,
        ROOT_KEY,
        Sheet::Depth,
        Face::Back,
        2,
        0,
        [128, 9, 9, 16],
    );
    let mut doc = open_doc(&sprite);
    assert!(raise(&mut doc, Face::Back, &[(0, 0), (2, 0)]));
    assert_eq!(depth(doc.sprite(), Face::Back, 0, 0), gray(255));
    assert_eq!(depth(doc.sprite(), Face::Back, 1, 0), gray(144));
    assert_eq!(depth(doc.sprite(), Face::Back, 2, 0), gray(144));
    // Raising 255 again changes nothing and records no step.
    assert!(!raise(&mut doc, Face::Back, &[(0, 0)]));
    assert_eq!(depth(doc.sprite(), Face::Back, 0, 0), gray(255));

    // Rounding each step: D = 12 (a Front height of 24 or 25 for Top).
    for height in [24, 25] {
        let mut doc = open_doc(&block([4, height, 4]));
        let mut ups = Vec::new();
        for _ in 0..12 {
            raise(&mut doc, Face::Top, &[(1, 1)]);
            ups.push(depth(doc.sprite(), Face::Top, 1, 1)[0]);
        }
        assert_eq!(
            ups,
            [139, 150, 161, 172, 183, 194, 205, 216, 227, 238, 249, 255]
        );
        let mut doc = open_doc(&block([4, height, 4]));
        let mut downs = Vec::new();
        for _ in 0..12 {
            carve(&mut doc, Face::Top, &[(1, 1)]);
            downs.push(depth(doc.sprite(), Face::Top, 1, 1)[0]);
        }
        assert_eq!(downs, [117, 106, 95, 84, 73, 62, 51, 40, 29, 18, 7, 0]);
        assert_eq!(depth(doc.sprite(), Face::Top, 1, 1), BLACK);
        assert_eq!(base(doc.sprite(), Face::Top, 1, 1), C);
        carve(&mut doc, Face::Top, &[(1, 1)]);
        assert_eq!(depth(doc.sprite(), Face::Top, 1, 1), CLEAR);
    }
    // D = 7 rounds 109.71 up to 110; a depth of 1 lowers to black, not a hole.
    let mut doc = open_doc(&block([4, 4, 14]));
    carve(&mut doc, Face::Front, &[(1, 1)]);
    assert_eq!(depth(doc.sprite(), Face::Front, 1, 1), gray(110));
    let mut one = block([16, 16, 16]);
    put_at(&mut one, ROOT_KEY, Sheet::Depth, Face::Front, 0, 0, gray(1));
    let mut doc = open_doc(&one);
    assert!(carve(&mut doc, Face::Front, &[(0, 0)]));
    assert_eq!(depth(doc.sprite(), Face::Front, 0, 0), BLACK);
    assert_eq!(base(doc.sprite(), Face::Front, 0, 0), C);
    // D = 3 (a Right width of 6 or 7 for Front).
    let mut doc = open_doc(&block([4, 4, 7]));
    let mut ups = Vec::new();
    for _ in 0..3 {
        raise(&mut doc, Face::Front, &[(1, 1)]);
        ups.push(depth(doc.sprite(), Face::Front, 1, 1)[0]);
    }
    assert_eq!(ups, [171, 214, 255]);

    // Lowering a black pixel clears Depth and Base, keeps Texture; one undo restores both.
    // With D = 1 one stroke goes 128 -> 0, and the hole needs a second stroke.
    let sprite = block([4, 4, 2]);
    let mut doc = open_doc(&sprite);
    assert!(carve(&mut doc, Face::Front, &[(1, 1), (2, 1), (1, 1)]));
    assert_eq!(depth(doc.sprite(), Face::Front, 1, 1), BLACK);
    assert_eq!(base(doc.sprite(), Face::Front, 1, 1), C);
    let black = doc.sprite().clone();
    assert!(carve(&mut doc, Face::Front, &[(1, 1)]));
    assert_eq!(depth(doc.sprite(), Face::Front, 1, 1), CLEAR);
    assert_eq!(base(doc.sprite(), Face::Front, 1, 1), CLEAR);
    assert_eq!(
        px(doc.sprite(), ROOT_KEY, Sheet::Texture, 0, Face::Front, 1, 1),
        TEX
    );
    // The hole now blocks the brush.
    assert!(!raise(&mut doc, Face::Front, &[(1, 1)]));
    assert_eq!(depth(doc.sprite(), Face::Front, 1, 1), CLEAR);
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == black);

    // The line fills gaps between distant points; leaving the face breaks it.
    let sprite = block([16, 16, 16]);
    let mut doc = open_doc(&sprite);
    raise(&mut doc, Face::Front, &[(0, 0), (5, 2)]);
    assert_eq!(
        changed(&sprite, doc.sprite(), Face::Front),
        [(0, 0), (1, 0), (2, 1), (3, 1), (4, 2), (5, 2)]
    );
    let mut doc = open_doc(&sprite);
    raise(&mut doc, Face::Front, &[(1, 5), (-1, 5), (-3, 9), (1, 9)]);
    assert_eq!(
        changed(&sprite, doc.sprite(), Face::Front),
        [(1, 5), (1, 9)]
    );
    // Points before the face are skipped; the stroke starts inside.
    let mut doc = open_doc(&sprite);
    raise(&mut doc, Face::Front, &[(-2, 0), (0, 0), (2, 0)]);
    assert_eq!(
        changed(&sprite, doc.sprite(), Face::Front),
        [(0, 0), (1, 0), (2, 0)]
    );
    // A stroke that never enters the face, or touches nothing, records nothing.
    let mut doc = open_doc(&sprite);
    assert!(!raise(&mut doc, Face::Front, &[(-1, 0), (16, 3)]));
    assert!(!raise(&mut doc, Face::Front, &[]));
    assert!(doc.session().undo_label().is_none());
}

#[test]
fn surface_depth_pencil_and_fill_respect_face_and_base() {
    // The colour's brightness; alpha 16 or less is a hole.
    assert_eq!(depth_value([255, 0, 0, 255]), DepthValue::Gray(76));
    assert_eq!(depth_value([0, 255, 0, 255]), DepthValue::Gray(150));
    assert_eq!(depth_value([0, 0, 255, 255]), DepthValue::Gray(29));
    assert_eq!(depth_value(WHITE), DepthValue::Gray(255));
    assert_eq!(depth_value(BLACK), DepthValue::Gray(0));
    assert_eq!(depth_value([128, 128, 128, 255]), DepthValue::Gray(128));
    assert_eq!(depth_value([255, 255, 255, 16]), DepthValue::Hole);
    assert_eq!(depth_value([255, 255, 255, 17]), DepthValue::Gray(255));
    assert_eq!(depth_key([7, 1, 1, 17]), 7);
    assert_eq!(depth_key([7, 1, 1, 16]), FLAT_DEPTH);
    assert_eq!(FLAT_DEPTH, 128);

    let sprite = block([8, 8, 8]);
    let pencil = |button, foreground, background| DepthStroke {
        foreground,
        background,
        ..brush(DepthTool::Pencil, Face::Front, button, 1)
    };
    // Left paints the foreground's brightness, right the background's.
    let mut doc = open_doc(&sprite);
    let red_green = pencil(Button::Primary, [255, 0, 0, 255], [0, 255, 0, 255]);
    assert!(run(&mut doc, &red_green, &[(1, 1), (3, 1)]));
    assert_eq!(doc.session().undo_label(), Some("Depth Pencil"));
    let row: Vec<_> = (0..5)
        .map(|u| depth(doc.sprite(), Face::Front, u, 1)[0])
        .collect();
    assert_eq!(row, [128, 76, 76, 76, 128]);
    let right = DepthStroke {
        button: Button::Secondary,
        ..red_green
    };
    assert!(run(&mut doc, &right, &[(1, 2)]));
    assert_eq!(depth(doc.sprite(), Face::Front, 1, 2), gray(150));
    // The pencil writes absolutely, so passing twice is the same as once.
    assert!(run(&mut doc, &red_green, &[(5, 5), (6, 5), (5, 5)]));
    assert_eq!(depth(doc.sprite(), Face::Front, 5, 5), gray(76));
    // Painting the same value changes nothing.
    assert!(!run(&mut doc, &red_green, &[(5, 5)]));
    // Alpha 16 cuts a hole in Depth and Base; alpha 17 paints opaque grey.
    let hole = pencil(Button::Primary, [255, 255, 255, 16], BLACK);
    assert!(run(&mut doc, &hole, &[(2, 6)]));
    assert_eq!(depth(doc.sprite(), Face::Front, 2, 6), CLEAR);
    assert_eq!(base(doc.sprite(), Face::Front, 2, 6), CLEAR);
    let faint = pencil(Button::Primary, [255, 255, 255, 17], BLACK);
    assert!(run(&mut doc, &faint, &[(3, 6)]));
    assert_eq!(depth(doc.sprite(), Face::Front, 3, 6), WHITE);
    assert_eq!(base(doc.sprite(), Face::Front, 3, 6), C);
    // The hole now blocks the pencil.
    assert!(!run(&mut doc, &faint, &[(2, 6)]));
    // A hole over a black pixel still removes Base.
    let mut doc = open_doc(&sprite);
    let black = pencil(Button::Primary, BLACK, BLACK);
    run(&mut doc, &black, &[(4, 4)]);
    assert!(run(&mut doc, &hole, &[(4, 4)]));
    assert_eq!(base(doc.sprite(), Face::Front, 4, 4), CLEAR);

    // Clipping: a big dab at the face edge stays inside, and pixels where Base alpha is 16
    // are skipped while alpha 17 is painted.
    let mut clipped = sprite.clone();
    put_at(
        &mut clipped,
        ROOT_KEY,
        Sheet::Base,
        Face::Front,
        1,
        0,
        [9, 9, 9, 16],
    );
    put_at(
        &mut clipped,
        ROOT_KEY,
        Sheet::Base,
        Face::Front,
        0,
        1,
        [9, 9, 9, 17],
    );
    for tool in [DepthTool::Brush, DepthTool::Pencil] {
        let mut doc = open_doc(&clipped);
        let wide = DepthStroke {
            square: true,
            ..brush(tool, Face::Front, Button::Primary, 7)
        };
        assert!(run(&mut doc, &wide, &[(0, 0)]));
        let edited = changed(&clipped, doc.sprite(), Face::Front);
        assert_eq!(edited.len(), 15);
        assert!(!edited.contains(&(1, 0)));
        assert!(edited.contains(&(0, 1)));
        for face in Face::ALL.into_iter().filter(|&f| f != Face::Front) {
            assert!(changed(&clipped, doc.sprite(), face).is_empty());
        }
    }

    // Fill: 4-connected over equal depth, transparent counting as 128, bounded by Base gaps
    // and the face; left uses the foreground, right the background.
    let mut field = sprite.clone();
    for v in 0..8 {
        put_at(
            &mut field,
            ROOT_KEY,
            Sheet::Depth,
            Face::Front,
            4,
            v,
            gray(50),
        );
    }
    put_at(&mut field, ROOT_KEY, Sheet::Depth, Face::Front, 0, 0, CLEAR);
    put_at(
        &mut field,
        ROOT_KEY,
        Sheet::Depth,
        Face::Front,
        1,
        1,
        [128, 7, 7, 200],
    );
    put_at(
        &mut field,
        ROOT_KEY,
        Sheet::Base,
        Face::Front,
        6,
        3,
        [9, 9, 9, 16],
    );
    put_at(
        &mut field,
        ROOT_KEY,
        Sheet::Base,
        Face::Front,
        6,
        4,
        [9, 9, 9, 17],
    );
    let fill = |button| DepthStroke {
        foreground: [0, 255, 0, 255],
        background: [0, 0, 255, 255],
        ..brush(DepthTool::Fill, Face::Front, button, 1)
    };
    let mut doc = open_doc(&field);
    assert!(run(&mut doc, &fill(Button::Primary), &[(2, 2), (6, 6)]));
    assert_eq!(doc.session().undo_label(), Some("Depth Fill"));
    let s = doc.sprite().clone();
    assert_eq!(
        depth_row(&s, ROOT_KEY, Face::Front, 0),
        [150, 150, 150, 150, 50, 128, 128, 128]
    );
    assert_eq!(depth(&s, Face::Front, 1, 1), gray(150));
    assert_eq!(depth(&s, Face::Front, 6, 6), gray(128));
    assert_eq!(base(&s, Face::Front, 6, 3)[3], 16);
    assert!(changed(&field, &s, Face::Top).is_empty());
    assert!(changed(&field, &s, Face::Right).is_empty());
    // On the other side of the wall the Base gap at (6, 3) is skipped, alpha 17 is filled.
    let mut doc = open_doc(&field);
    assert!(run(&mut doc, &fill(Button::Secondary), &[(7, 0)]));
    let s = doc.sprite().clone();
    assert_eq!(depth(&s, Face::Front, 6, 3), gray(128));
    assert_eq!(depth(&s, Face::Front, 6, 4), gray(29));
    assert_eq!(depth(&s, Face::Front, 5, 7), gray(29));
    assert_eq!(depth(&s, Face::Front, 3, 7), gray(128));
    // Diagonal neighbours do not join.
    let mut checker = sprite.clone();
    fill_face(&mut checker, ROOT_KEY, Sheet::Depth, Face::Front, gray(60));
    put_at(
        &mut checker,
        ROOT_KEY,
        Sheet::Depth,
        Face::Front,
        0,
        0,
        gray(128),
    );
    put_at(
        &mut checker,
        ROOT_KEY,
        Sheet::Depth,
        Face::Front,
        1,
        1,
        gray(128),
    );
    let mut doc = open_doc(&checker);
    assert!(run(&mut doc, &fill(Button::Primary), &[(0, 0)]));
    assert_eq!(changed(&checker, doc.sprite(), Face::Front), [(0, 0)]);
    // A transparent fill cuts the whole area out of Depth and Base.
    let mut doc = open_doc(&checker);
    let cut = DepthStroke {
        foreground: CLEAR,
        ..fill(Button::Primary)
    };
    assert!(run(&mut doc, &cut, &[(5, 5)]));
    assert_eq!(base(doc.sprite(), Face::Front, 5, 5), CLEAR);
    assert_eq!(base(doc.sprite(), Face::Front, 0, 0), C);
    assert_eq!(changed(&checker, doc.sprite(), Face::Front).len(), 62);
    // The fill works only at the press, inside the face and on Base.
    let mut doc = open_doc(&field);
    assert!(!run(&mut doc, &fill(Button::Primary), &[(-1, 2), (2, 2)]));
    assert!(!run(&mut doc, &fill(Button::Primary), &[(6, 3)]));
    assert!(!run(&mut doc, &fill(Button::Primary), &[]));
    assert!(doc.session().undo_label().is_none());
}

#[test]
fn surface_depth_generates_and_restacks() {
    // No Depth layer: the first stroke creates it directly below Base, visible and coloured,
    // with a cel on the stroked frame only, and strokes it, as one step.
    let mut sprite = sheets([4, 4, 4], 2, &[BASE, TEXTURE]);
    for face in Face::ALL {
        fill_face(&mut sprite, ROOT_KEY, Sheet::Base, face, C);
    }
    let mut doc = open_doc(&sprite);
    let active = layer(&sprite, ROOT_KEY, Sheet::Texture);
    doc.set_layer(active);
    let stroke = DepthStroke {
        frame: 1,
        ..brush(DepthTool::Brush, Face::Front, Button::Primary, 1)
    };
    let canvas = at(&sprite, Face::Front, &[(-1, 1), (1, 1)]);
    // Without a Base cel on the frame nothing happens.
    let b = layer(&sprite, ROOT_KEY, Sheet::Base);
    sprite.clear_timeline_cel((1, b), None).unwrap();
    let mut doc = open_doc(&sprite);
    doc.set_layer(active);
    assert!(
        doc.depth_stroke(ROOT_KEY, &stroke, &canvas)
            .unwrap()
            .is_none()
    );
    let stroke = DepthStroke { frame: 0, ..stroke };
    assert!(
        doc.depth_stroke(ROOT_KEY, &stroke, &canvas)
            .unwrap()
            .is_some()
    );
    assert_eq!(doc.session().undo_label(), Some("Depth Brush"));
    assert_eq!(doc.layer(), Some(active));
    let s = doc.sprite().clone();
    let d = layer(&s, ROOT_KEY, Sheet::Depth);
    let b = layer(&s, ROOT_KEY, Sheet::Base);
    assert_eq!(layer_index(&s, d) + 1, layer_index(&s, b));
    let depth_layer = s.layer(d).unwrap();
    assert_eq!(depth_layer.name(), DEPTH);
    assert!(depth_layer.visible());
    assert_eq!(depth_layer.user_data().color, Some(DEPTH_LAYER_COLOR));
    assert_eq!(DEPTH_LAYER_COLOR, [148, 163, 184, 255]);
    assert!(s.cel(1, d).is_none());
    // A full block generates flat 128, and the stroke raised one step (64) from it.
    assert_eq!(
        depth_row(&s, ROOT_KEY, Face::Front, 1),
        [128, 192, 128, 128]
    );
    assert_eq!(depth_row(&s, ROOT_KEY, Face::Back, 3), [128; 4]);
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == sprite);

    // A blank Depth sheet counts as missing; one opaque pixel anywhere in the object does not.
    let mut sprite = blank([4, 4, 4]);
    for face in Face::ALL {
        fill_face(&mut sprite, ROOT_KEY, Sheet::Base, face, C);
    }
    let mut doc = open_doc(&sprite);
    assert!(raise(&mut doc, Face::Top, &[(0, 0)]));
    assert_eq!(
        depth_row(doc.sprite(), ROOT_KEY, Face::Top, 0),
        [192, 128, 128, 128]
    );
    assert_eq!(depth_row(doc.sprite(), ROOT_KEY, Face::Left, 2), [128; 4]);
    put_at(
        &mut sprite,
        ROOT_KEY,
        Sheet::Depth,
        Face::Left,
        3,
        3,
        [128, 0, 0, 17],
    );
    let mut doc = open_doc(&sprite);
    assert!(raise(&mut doc, Face::Top, &[(0, 0)]));
    assert_eq!(
        depth_row(doc.sprite(), ROOT_KEY, Face::Top, 0),
        [192, -1, -1, -1]
    );
    // Faint depth outside the faces does not count either.
    let mut faint = sprite.clone();
    put_at(
        &mut faint,
        ROOT_KEY,
        Sheet::Depth,
        Face::Left,
        3,
        3,
        [128, 0, 0, 16],
    );
    let mut doc = open_doc(&faint);
    assert!(raise(&mut doc, Face::Top, &[(0, 0)]));
    assert_eq!(
        depth_row(doc.sprite(), ROOT_KEY, Face::Top, 0),
        [192, 128, 128, 128]
    );

    // Depth above Base, hidden: a stroke moves it directly below Base in the same step and
    // leaves it hidden.
    let mut sprite = sheets([4, 4, 4], 1, &[BASE, TEXTURE, DEPTH]);
    for face in Face::ALL {
        fill_face(&mut sprite, ROOT_KEY, Sheet::Base, face, C);
        fill_face(&mut sprite, ROOT_KEY, Sheet::Depth, face, gray(128));
    }
    let d = layer(&sprite, ROOT_KEY, Sheet::Depth);
    sprite.set_layer_visible(d, false).unwrap();
    let mut doc = open_doc(&sprite);
    assert!(raise(&mut doc, Face::Right, &[(2, 2)]));
    let s = doc.sprite().clone();
    assert_eq!(
        layer_index(&s, d) + 1,
        layer_index(&s, layer(&s, ROOT_KEY, Sheet::Base))
    );
    assert!(!s.layer(d).unwrap().visible());
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == sprite);
    // A stroke that changes no pixel still moves the layer.
    let mut holed = sprite.clone();
    put_at(&mut holed, ROOT_KEY, Sheet::Base, Face::Right, 2, 2, CLEAR);
    let mut doc2 = open_doc(&holed);
    assert!(raise(&mut doc2, Face::Right, &[(2, 2)]));
    assert!(changed(&holed, doc2.sprite(), Face::Right).is_empty());

    // In an object, Depth is created in the object's group, below its Base.
    let sprite = block([4, 4, 4]);
    let mut doc = open_doc(&sprite);
    let (key, _) = doc.new_surface_object(&NewObject::default()).unwrap();
    let mut objects = doc.sprite().clone();
    let object_depth = layer(&objects, &key, Sheet::Depth);
    objects.remove_layer(object_depth).unwrap();
    for face in Face::ALL {
        fill_face(&mut objects, &key, Sheet::Base, face, C);
    }
    let mut doc = open_doc(&objects);
    let r = rect(&objects, &key, Face::Front);
    let stroke = brush(DepthTool::Brush, Face::Front, Button::Primary, 1);
    assert!(
        doc.depth_stroke(&key, &stroke, &[(r.x + 1, r.y + 1)])
            .unwrap()
            .is_some()
    );
    let s = doc.sprite().clone();
    let d = layer(&s, &key, Sheet::Depth);
    let b = layer(&s, &key, Sheet::Base);
    assert_eq!(layer_index(&s, d) + 1, layer_index(&s, b));
    assert_eq!(s.layer(d).unwrap().level(), s.layer(b).unwrap().level());
    let step = depth_step(depth_normal_size(Face::Front, &object_sizes(&s, &key)));
    let raised = (128.0 + step).round().min(255.0) as u8;
    assert_eq!(
        px(&s, &key, Sheet::Depth, 0, Face::Front, 1, 1),
        gray(raised)
    );
    assert_eq!(px(&s, &key, Sheet::Depth, 0, Face::Front, 0, 1), gray(128));
    assert_eq!(px(&s, &key, Sheet::Depth, 0, Face::Front, 2, 1), gray(128));
    // The root's Depth is untouched.
    assert!(changed(&objects, &s, Face::Front).is_empty());
}

/// Which face pixels hold Base.
type Solid = dyn Fn(i32, i32) -> bool;

/// A 4-cube with Base painted on the given face pixels.
fn shaped(faces: &[(Face, &Solid)]) -> Sprite {
    shaped_in(blank([4, 4, 4]), faces)
}

/// `sprite` with Base painted on the given face pixels.
fn shaped_in(mut sprite: Sprite, faces: &[(Face, &Solid)]) -> Sprite {
    for (face, solid) in faces {
        let r = rect(&sprite, ROOT_KEY, *face);
        for v in 0..i32::from(r.h) {
            for u in 0..i32::from(r.w) {
                if solid(u, v) {
                    put_at(&mut sprite, ROOT_KEY, Sheet::Base, *face, u, v, C);
                }
            }
        }
    }
    sprite
}

fn generated(sprite: &Sprite) -> Sprite {
    let mut doc = open_doc(sprite);
    assert!(doc.generate_depth_from_base(ROOT_KEY, 0).unwrap().is_some());
    assert_eq!(doc.session().undo_label(), Some(GENERATE_DEPTH_LABEL));
    doc.sprite().clone()
}

fn rows(sprite: &Sprite, face: Face) -> Vec<Vec<i32>> {
    (0..4)
        .map(|v| depth_row(sprite, ROOT_KEY, face, v))
        .collect()
}

#[test]
fn surface_depth_generation_follows_the_other_views() {
    assert_eq!(GENERATE_DEPTH_LABEL, "Generate Depth from Base");
    assert_eq!(
        GENERATED_DEPTH_TIP,
        "Generated depth map from Base (128 surface, clipped by Base)"
    );
    let full = |_: i32, _: i32| true;
    // Top columns 1 and 2 full, columns 0 and 3 only rows 1 and 2.
    let top = |u: i32, v: i32| (1..=2).contains(&u) || (1..=2).contains(&v);
    let s = generated(&shaped(&[
        (Face::Front, &full),
        (Face::Right, &full),
        (Face::Top, &top),
    ]));
    assert_eq!(rows(&s, Face::Front), vec![vec![112, 144, 144, 112]; 4]);
    assert_eq!(rows(&s, Face::Right), vec![vec![112, 144, 144, 112]; 4]);
    assert_eq!(
        rows(&s, Face::Top),
        [
            [-1, 128, 128, -1],
            [128, 128, 128, 128],
            [128, 128, 128, 128],
            [-1, 128, 128, -1]
        ]
    );
    for face in [Face::Down, Face::Back, Face::Left] {
        assert_eq!(rows(&s, face), vec![vec![-1; 4]; 4]);
    }
    // Outside the faces stays transparent.
    let d = layer(&s, ROOT_KEY, Sheet::Depth);
    let image = s.image(0, d).unwrap();
    assert_eq!((image.width(), image.height()), (s.width, s.height));

    // Top only in column 0: Front is thick on its left, Back (mirrored X) on its right.
    let column = |u: i32, _: i32| u == 0;
    let s = generated(&shaped(&[
        (Face::Front, &full),
        (Face::Back, &full),
        (Face::Right, &full),
        (Face::Left, &full),
        (Face::Top, &column),
    ]));
    assert_eq!(
        depth_row(&s, ROOT_KEY, Face::Front, 2),
        [176, 112, 112, 112]
    );
    assert_eq!(depth_row(&s, ROOT_KEY, Face::Back, 2), [112, 112, 112, 176]);

    // Top only in row 0 (the back): Right (Z flipped) is thick on its right, Left on its left.
    let row = |_: i32, v: i32| v == 0;
    let s = generated(&shaped(&[
        (Face::Front, &full),
        (Face::Right, &full),
        (Face::Left, &full),
        (Face::Top, &row),
    ]));
    assert_eq!(
        depth_row(&s, ROOT_KEY, Face::Right, 1),
        [112, 112, 112, 176]
    );
    assert_eq!(depth_row(&s, ROOT_KEY, Face::Left, 1), [176, 112, 112, 112]);
    assert_eq!(depth_row(&s, ROOT_KEY, Face::Top, 0), [128; 4]);

    // Right only in column 0 (the front, Z flipped): Top is thick in its last row, Down
    // (Z flipped) in its first row.
    let back = |u: i32, _: i32| u == 0;
    let s = generated(&shaped(&[
        (Face::Front, &full),
        (Face::Right, &back),
        (Face::Top, &full),
        (Face::Down, &full),
    ]));
    let top_rows: Vec<_> = rows(&s, Face::Top).iter().map(|r| r[0]).collect();
    assert_eq!(top_rows, [112, 112, 112, 176]);
    let down_rows: Vec<_> = rows(&s, Face::Down).iter().map(|r| r[0]).collect();
    assert_eq!(down_rows, [176, 112, 112, 112]);

    // Thickness is a share of the model along the normal: an 8-deep model counts Top columns
    // out of 8 and Right rows out of 8.
    let s = generated(&shaped_in(
        blank([4, 4, 8]),
        &[
            (Face::Front, &full),
            (Face::Right, &full),
            (Face::Top, &column),
        ],
    ));
    assert_eq!(
        depth_row(&s, ROOT_KEY, Face::Front, 0),
        [176, 112, 112, 112]
    );

    // Faces of different sizes map positions by scale: Top twice as wide as Front.
    let mut wide = Sprite::empty(16, 8, Depth::Rgba).unwrap();
    wide.append_frame(100).unwrap();
    for name in [DEPTH, BASE] {
        let id = wide.add_layer(Layer::image(name), 0).unwrap();
        let blank = Image::blank(16, 8, Depth::Rgba, 0).unwrap();
        wide.set_cel(0, id, Cel::image(blank)).unwrap();
    }
    for (face, x, y, w) in [
        (Face::Top, 0, 0, 8),
        (Face::Down, 0, 4, 4),
        (Face::Front, 8, 0, 4),
        (Face::Back, 8, 4, 4),
        (Face::Right, 12, 0, 4),
        (Face::Left, 12, 4, 4),
    ] {
        let bounds = SliceBounds::new(x, y, w, 4);
        let slice = Slice::with_keys(face.slice_name(), vec![SliceKey::new(0, bounds)]);
        wide.add_slice(slice);
    }
    let first_two = |u: i32, _: i32| u < 2;
    let s = generated(&shaped_in(
        wide,
        &[
            (Face::Front, &full),
            (Face::Right, &full),
            (Face::Top, &first_two),
        ],
    ));
    assert_eq!(
        depth_row(&s, ROOT_KEY, Face::Front, 0),
        [176, 112, 112, 112]
    );

    // Base is read at its cel position.
    let reference = shaped(&[
        (Face::Front, &full),
        (Face::Back, &full),
        (Face::Right, &full),
        (Face::Left, &full),
        (Face::Top, &column),
    ]);
    let expected = generated(&reference);
    for (dx, dy) in [(1, 0), (0, 1)] {
        let mut moved = reference.clone();
        let b = layer(&moved, ROOT_KEY, Sheet::Base);
        let mut cel = moved.cel(0, b).unwrap().clone();
        let CelData::Pixels(image) = &cel.data else {
            panic!("not a pixel cel");
        };
        let mut bigger =
            Image::blank(image.width() + dx, image.height() + dy, Depth::Rgba, 0).unwrap();
        bigger.blit(image, i32::from(dx), i32::from(dy)).unwrap();
        cel.data = CelData::Pixels(bigger);
        (cel.x, cel.y) = (-(dx as i16), -(dy as i16));
        moved.set_cel(0, b, cel).unwrap();
        let s = generated(&moved);
        for face in Face::ALL {
            assert_eq!(rows(&s, face), rows(&expected, face));
        }
    }
}

#[test]
fn surface_depth_generate_replaces_and_keeps_the_active_layer() {
    // Generate alone also puts Depth directly below Base.
    let mut above = sheets([4, 4, 4], 1, &[BASE, TEXTURE, DEPTH]);
    fill_face(&mut above, ROOT_KEY, Sheet::Base, Face::Front, C);
    let s = generated(&above);
    let (d, b) = (
        layer(&s, ROOT_KEY, Sheet::Depth),
        layer(&s, ROOT_KEY, Sheet::Base),
    );
    assert_eq!(layer_index(&s, d) + 1, layer_index(&s, b));

    // Generate overwrites a sculpted map as one step; the active layer stays.
    let sprite = block([4, 4, 4]);
    let mut doc = open_doc(&sprite);
    let active = layer(&sprite, ROOT_KEY, Sheet::Base);
    doc.set_layer(active);
    raise(&mut doc, Face::Front, &[(1, 1)]);
    let sculpted = doc.sprite().clone();
    let d = layer(&sculpted, ROOT_KEY, Sheet::Depth);
    let mut hidden = sculpted.clone();
    hidden.set_layer_visible(d, false).unwrap();
    let mut doc = open_doc(&hidden);
    doc.set_layer(active);
    assert!(doc.generate_depth_from_base(ROOT_KEY, 0).unwrap().is_some());
    assert_eq!(doc.layer(), Some(active));
    assert_eq!(depth(doc.sprite(), Face::Front, 1, 1), gray(128));
    assert!(doc.sprite().layer(d).unwrap().visible());
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == hidden);
    // Generating again on an unchanged map records nothing.
    let mut doc = open_doc(&sprite);
    assert!(doc.generate_depth_from_base(ROOT_KEY, 0).unwrap().is_some());
    assert!(doc.generate_depth_from_base(ROOT_KEY, 0).unwrap().is_none());
    // Without a Base cel on the frame nothing happens.
    let mut no_cel = sheets([4, 4, 4], 2, &[BASE]);
    let b = layer(&no_cel, ROOT_KEY, Sheet::Base);
    no_cel.clear_timeline_cel((1, b), None).unwrap();
    let mut doc = open_doc(&no_cel);
    assert!(doc.generate_depth_from_base(ROOT_KEY, 1).unwrap().is_none());
    assert!(object_layers(doc.sprite(), ROOT_KEY).depth.is_none());
}

#[test]
fn surface_depth_edge_cases() {
    // A lone image layer is not taken as Base, so nothing is created next to it.
    let mut lone = Sprite::empty(16, 8, Depth::Rgba).unwrap();
    lone.append_frame(100).unwrap();
    let id = lone.add_layer(Layer::image("Layer 1"), 0).unwrap();
    lone.set_cel(
        0,
        id,
        Cel::image(Image::blank(16, 8, Depth::Rgba, 255).unwrap()),
    )
    .unwrap();
    add_slices(&mut lone, [4, 4, 4]);
    let mut doc = open_doc(&lone);
    let stroke = brush(DepthTool::Brush, Face::Front, Button::Primary, 1);
    let r = rect(&lone, ROOT_KEY, Face::Front);
    let error = doc
        .depth_stroke(ROOT_KEY, &stroke, &[(r.x, r.y)])
        .unwrap_err();
    assert_eq!(error.to_string(), "Run Six Surface setup first");
    assert!(doc.generate_depth_from_base(ROOT_KEY, 0).is_err());
    assert!(*doc.sprite() == lone);
    // A layer named Base works.
    let mut named = lone.clone();
    named.edit_layer(id, |l| l.set_name("Base")).unwrap();
    let mut doc = open_doc(&named);
    assert!(
        doc.depth_stroke(ROOT_KEY, &stroke, &[(r.x, r.y)])
            .unwrap()
            .is_some()
    );
    let s = doc.sprite().clone();
    assert!(object_layers(&s, ROOT_KEY).base == Some(id));
    assert_eq!(depth(&s, Face::Front, 0, 0), gray(192));
    // A second stroke finds the same Base.
    let mut doc = open_doc(&s);
    assert!(
        doc.depth_stroke(ROOT_KEY, &stroke, &[(r.x, r.y)])
            .unwrap()
            .is_some()
    );
    // Without Base: an error.
    let mut doc = open_doc(&sheets([4, 4, 4], 1, &[TEXTURE, DEPTH]));
    assert!(doc.depth_stroke(ROOT_KEY, &stroke, &[(r.x, r.y)]).is_err());
    assert!(doc.generate_depth_from_base(ROOT_KEY, 0).is_err());

    // Another colour mode is refused.
    let mut gray_sprite = Sprite::empty(16, 8, Depth::Grayscale).unwrap();
    gray_sprite.append_frame(100).unwrap();
    let g = gray_sprite.add_layer(Layer::image(BASE), 0).unwrap();
    gray_sprite
        .set_cel(
            0,
            g,
            Cel::image(Image::blank(16, 8, Depth::Grayscale, 255).unwrap()),
        )
        .unwrap();
    add_slices(&mut gray_sprite, [4, 4, 4]);
    let mut doc = open_doc(&gray_sprite);
    let error = doc
        .depth_stroke(ROOT_KEY, &stroke, &[(r.x, r.y)])
        .unwrap_err();
    assert_eq!(error.to_string(), "Depth tools need an RGB sprite");

    // Cel positions count: Base and Depth cels that do not cover the face are read where they
    // are and grow to the canvas when written.
    let mut offset = block([4, 4, 4]);
    for sheet in [Sheet::Base, Sheet::Depth] {
        let id = layer(&offset, ROOT_KEY, sheet);
        let r = rect(&offset, ROOT_KEY, Face::Front);
        let mut small = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
        let fill = match sheet {
            Sheet::Base => C,
            _ => gray(100),
        };
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            small.set_pixel(x, y, &fill);
        }
        let cel = Cel {
            x: (r.x + 1) as i16,
            y: (r.y + 1) as i16,
            ..Cel::image(small)
        };
        offset.set_cel(0, id, cel).unwrap();
    }
    let mut doc = open_doc(&offset);
    assert!(raise(&mut doc, Face::Front, &[(0, 1), (3, 1)]));
    let s = doc.sprite().clone();
    assert_eq!(depth_row(&s, ROOT_KEY, Face::Front, 1), [-1, 164, 164, -1]);
    let d = s.cel(0, layer(&s, ROOT_KEY, Sheet::Depth)).unwrap();
    assert_eq!((d.x, d.y), (0, 0));
    // Base did not change, so its small cel stays.
    let b = s.cel(0, layer(&s, ROOT_KEY, Sheet::Base)).unwrap();
    assert_eq!(b.x, (rect(&s, ROOT_KEY, Face::Front).x + 1) as i16);
    // A Depth cel that covers the face keeps its position.
    let mut shifted = block([4, 4, 4]);
    let d = layer(&shifted, ROOT_KEY, Sheet::Depth);
    let mut cel = shifted.cel(0, d).unwrap().clone();
    let CelData::Pixels(image) = &cel.data else {
        panic!("not a pixel cel");
    };
    let mut moved = Image::blank(image.width(), image.height(), Depth::Rgba, 0).unwrap();
    moved.blit(image, -1, 0).unwrap();
    cel.data = CelData::Pixels(moved);
    cel.x = 1;
    shifted.set_cel(0, d, cel).unwrap();
    let mut doc = open_doc(&shifted);
    assert!(raise(&mut doc, Face::Front, &[(2, 2)]));
    let s = doc.sprite().clone();
    assert_eq!(s.cel(0, d).unwrap().x, 1);
    assert_eq!(depth(&s, Face::Front, 2, 2), gray(192));
    assert_eq!(depth(&s, Face::Front, 1, 2), gray(128));

    // A linked Depth cel edits the cel it links to, so both frames change.
    let mut linked = block([4, 4, 4]);
    linked.append_frame(100).unwrap();
    for sheet in [Sheet::Base, Sheet::Depth] {
        let id = layer(&linked, ROOT_KEY, sheet);
        linked
            .set_cel(
                1,
                id,
                Cel {
                    data: CelData::Link(0),
                    ..Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap())
                },
            )
            .unwrap();
    }
    let mut doc = open_doc(&linked);
    let stroke = DepthStroke {
        frame: 1,
        ..brush(DepthTool::Brush, Face::Front, Button::Primary, 1)
    };
    let r = rect(&linked, ROOT_KEY, Face::Front);
    assert!(
        doc.depth_stroke(ROOT_KEY, &stroke, &[(r.x + 3, r.y)])
            .unwrap()
            .is_some()
    );
    let s = doc.sprite().clone();
    for frame in [0, 1] {
        assert_eq!(
            px(&s, ROOT_KEY, Sheet::Depth, frame, Face::Front, 3, 0),
            gray(192)
        );
    }
    let d = layer(&s, ROOT_KEY, Sheet::Depth);
    assert!(matches!(s.cel(1, d).unwrap().data, CelData::Link(0)));
    // Generating on the linked frame rewrites the shared cel too.
    assert!(doc.generate_depth_from_base(ROOT_KEY, 1).unwrap().is_some());
    let s = doc.sprite().clone();
    assert!(matches!(s.cel(1, d).unwrap().data, CelData::Link(0)));
    assert_eq!(depth(&s, Face::Front, 3, 0), gray(128));

    // A Depth cel off by one on any side of the face grows to the canvas; one that still
    // covers it keeps its position. Generate puts the map back at the origin.
    for (face, dx, dy, grows) in [
        (Face::Top, 1, 0, true),
        (Face::Top, 0, 1, true),
        (Face::Left, -1, 0, true),
        (Face::Left, 0, -1, true),
        (Face::Top, -1, -1, false),
        (Face::Left, 1, 1, false),
    ] {
        let mut sprite = block([4, 4, 4]);
        let d = layer(&sprite, ROOT_KEY, Sheet::Depth);
        let mut cel = sprite.cel(0, d).unwrap().clone();
        let CelData::Pixels(image) = &cel.data else {
            panic!("not a pixel cel");
        };
        let mut moved = Image::blank(image.width(), image.height(), Depth::Rgba, 0).unwrap();
        moved.blit(image, -dx, -dy).unwrap();
        cel.data = CelData::Pixels(moved);
        (cel.x, cel.y) = (dx as i16, dy as i16);
        sprite.set_cel(0, d, cel).unwrap();
        let mut doc = open_doc(&sprite);
        assert!(raise(&mut doc, face, &[(1, 1)]));
        let s = doc.sprite().clone();
        let cel = s.cel(0, d).unwrap();
        let expected = if grows {
            (0, 0)
        } else {
            (dx as i16, dy as i16)
        };
        assert_eq!((cel.x, cel.y), expected);
        assert_eq!(depth(&s, face, 1, 1), gray(192));
        assert_eq!(depth(&s, face, 2, 2), gray(128));
        assert!(doc.generate_depth_from_base(ROOT_KEY, 0).unwrap().is_some());
        let cel = doc.sprite().cel(0, d).unwrap();
        assert_eq!((cel.x, cel.y), (0, 0));
    }

    // A Depth layer without a cel on the stroked frame gets one generated there.
    let mut later = block([4, 4, 4]);
    later.append_frame(100).unwrap();
    let b = layer(&later, ROOT_KEY, Sheet::Base);
    let base_cel = later.cel(0, b).unwrap().clone();
    later.set_cel(1, b, base_cel).unwrap();
    let mut doc = open_doc(&later);
    let stroke = DepthStroke {
        frame: 1,
        ..brush(DepthTool::Brush, Face::Front, Button::Primary, 1)
    };
    let r = rect(&later, ROOT_KEY, Face::Front);
    assert!(
        doc.depth_stroke(ROOT_KEY, &stroke, &[(r.x + 1, r.y + 1)])
            .unwrap()
            .is_some()
    );
    let s = doc.sprite().clone();
    assert_eq!(
        px(&s, ROOT_KEY, Sheet::Depth, 1, Face::Front, 1, 1),
        gray(192)
    );
    assert_eq!(
        px(&s, ROOT_KEY, Sheet::Depth, 1, Face::Front, 0, 0),
        gray(128)
    );
    assert_eq!(
        px(&s, ROOT_KEY, Sheet::Depth, 0, Face::Front, 1, 1),
        gray(128)
    );
}
