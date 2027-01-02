// SPDX-License-Identifier: GPL-2.0-only

#![cfg(feature = "desktop")]

use egui::{Rect, Vec2, pos2, vec2};
use pixelee_codecs::Project;
use pixelee_core::{
    CelRange, Depth, LayerFlag, LayerId, Mask, PropertyValue, Rgba, Selection, SliceBounds,
    SliceKey, Sprite,
};
use pixelee_editor::Document;
use pixelee_editor::easymetric::{
    BASE, NewObject, OBJECT_PROPERTY, TEXTURE, band_y, box_face_sizes, object_groups,
    object_layers, object_meta, unify_tip,
};
use pixelee_editor::tools::{Brush, MoveTool, ShapeTool, Symmetry};
use pixelee_model3d::Face;
use pixelee_model3d::project::{encode_asset, set_asset};
use pixelee_ui::easymetric::*;
use pixelee_ui::view::{ZOOM_SCALES, closest_zoom_index, zoom_value};

const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const NOW: &str = "2026-12-29T10:00:00";

fn blank(width: u16, height: u16) -> Sprite {
    let mut sprite = Sprite::empty(width, height, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    sprite
}

fn open(sprite: Sprite) -> Document {
    Document::new(Project::new(sprite))
}

fn enter(doc: &mut Document) -> SurfaceStudio {
    SurfaceStudio::enter(doc, HostPrefs::default(), None, NOW)
        .unwrap()
        .studio
}

fn sheet(doc: &Document, name: &str) -> LayerId {
    let layers = object_layers(doc.sprite(), "");
    match name {
        BASE => layers.base,
        TEXTURE => layers.texture,
        _ => layers.depth,
    }
    .unwrap()
}

fn pixel(doc: &Document, layer: LayerId, (x, y): (i32, i32)) -> Rgba {
    let sprite = doc.sprite();
    let (Some(cel), Some(image)) = (sprite.cel(0, layer), sprite.image(0, layer)) else {
        return [0; 4];
    };
    let (Ok(x), Ok(y)) = (
        u16::try_from(x - i32::from(cel.x)),
        u16::try_from(y - i32::from(cel.y)),
    ) else {
        return [0; 4];
    };
    image
        .pixel(x, y)
        .map_or([0; 4], |p| [p[0], p[1], p[2], p[3]])
}

fn center(rect: pixelee_core::Rect) -> (u16, u16) {
    (
        (rect.x + i32::from(rect.w) / 2) as u16,
        (rect.y + i32::from(rect.h) / 2) as u16,
    )
}

fn stroke(studio: &mut SurfaceStudio, doc: &mut Document, face: Face, points: &[(u16, u16)]) {
    let mut pencil = Brush::pencil();
    studio
        .press(doc, face, &mut pencil, points[0], RED)
        .unwrap();
    for &point in &points[1..] {
        doc.drag(&mut pencil, point, RED).unwrap();
    }
    doc.release(&mut pencil, RED).unwrap();
}

/// Gives object `key` the faces of `size` and the offset `offset`, as in a file from before
/// the shared model size.
fn make_legacy(sprite: &mut Sprite, key: &str, size: [u32; 3], offset: [i32; 3]) {
    let band = band_y(sprite, key);
    let layout = box_face_sizes(size).layout();
    for face in Face::ALL {
        let name = format!("{key}:{}", face.slice_name());
        let index = sprite
            .slices()
            .iter()
            .position(|slice| slice.name() == name)
            .unwrap();
        let rect = layout.face_rect(face);
        let bounds = SliceBounds::new(rect.x, rect.y + band, u32::from(rect.w), u32::from(rect.h));
        sprite
            .edit_slice(index, |slice| slice.set_key(SliceKey::new(0, bounds)))
            .unwrap();
    }
    let (id, mut meta) = object_groups(sprite)
        .into_iter()
        .find(|(_, meta)| meta.key == key)
        .unwrap();
    meta.offset = offset;
    let mut data = sprite.layer(id).unwrap().user_data().clone();
    data.set_user_property(OBJECT_PROPERTY, PropertyValue::String(meta.to_string()))
        .unwrap();
    sprite
        .edit_layer(id, |layer| layer.set_user_data(data))
        .unwrap();
    assert!(object_meta(sprite.layer(id).unwrap()).is_some());
}

#[test]
fn easymetric_studio_switches_by_document() {
    assert_eq!(STUDIO_SHORTCUT, "Alt+F7");
    assert_eq!(STUDIO_COMMAND, "Easymetric 6-Surface Live Studio");
    assert_eq!(STUDIO_MENU, "&Easymetric 6-Surface Mode (Real-Time)");
    assert_eq!(MODEL_STUDIO_COMMAND, "Easymetric Model Studio");
    assert_eq!(MODEL_STUDIO_MENU, "Easymetric &Model Studio");
    assert!(studio_enabled(true) && !studio_enabled(false));
    assert!(model_studio_enabled(true, true));
    assert!(
        !model_studio_enabled(false, true),
        "the Model Studio needs the UI"
    );
    assert!(!model_studio_enabled(true, false), "and a document");

    let plain = blank(24, 24);
    let mut model = plain.clone();
    set_asset(&mut model, encode_asset("box.glb", &[0; 24], [7; 16])).unwrap();
    assert_eq!(
        studio_toggle(None, &plain),
        Toggle::Open(StudioKind::Surfaces)
    );
    assert_eq!(studio_toggle(None, &model), Toggle::Open(StudioKind::Model));
    for open in [StudioKind::Surfaces, StudioKind::Model] {
        assert_eq!(studio_toggle(Some(open), &plain), Toggle::Close);
        assert_eq!(studio_toggle(Some(open), &model), Toggle::Close);
    }
    assert_eq!(
        close_tip(),
        Tip {
            text: CLOSE_TIP.into(),
            millis: 1200
        }
    );
    assert_eq!(CLOSE_TIP, "Easymetric Studio: Switched to standard view");

    // Entering sets up the sheets with the starter pattern, and the studio preferences apply.
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("easymetric-session");
    let mut doc = open(plain.clone());
    let prefs = HostPrefs {
        zoom_with_wheel: false,
        show_slices: true,
        show_layer_edges: true,
    };
    let entry = SurfaceStudio::enter(&mut doc, prefs, Some(&marker), NOW).unwrap();
    assert_eq!(
        entry.tip,
        Tip {
            text: ENTRY_TIP.into(),
            millis: 1500
        }
    );
    assert_eq!(
        entry.prefs,
        HostPrefs {
            zoom_with_wheel: true,
            show_slices: false,
            show_layer_edges: false
        }
    );
    assert_eq!(entry.crash, None);
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap(),
        format!("{NOW}\n")
    );
    let layers = object_layers(doc.sprite(), "");
    assert!(layers.base.is_some() && layers.texture.is_some() && layers.depth.is_some());
    assert_eq!(doc.layer(), layers.texture, "the panels show Texture");
    let mut studio = entry.studio;
    assert!(studio.is_open() && studio.timer_running());
    assert_eq!(studio.object(), "");

    // A marker left behind is a crash report; entering again works after an exit.
    let again = SurfaceStudio::enter(&mut open(plain.clone()), prefs, Some(&marker), "later");
    assert_eq!(again.unwrap().crash, Some(CRASH_REPORT));
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "later\n");
    assert!(studio.exit(&mut doc).is_some());
    assert!(!marker.exists(), "a clean exit removes the marker");
    let reopened = SurfaceStudio::enter(&mut doc, prefs, Some(&marker), NOW).unwrap();
    assert_eq!(reopened.crash, None);
    assert_eq!(reopened.tip.text, ENTRY_TIP);

    // A chosen sheet stays; another layer gives way to Texture only on entry.
    let mut doc = open(plain.clone());
    enter(&mut doc);
    let base = sheet(&doc, BASE);
    doc.set_layer(base);
    let studio = enter(&mut doc);
    assert_eq!(doc.layer(), Some(base));
    studio.follow_layer(&mut doc);
    assert_eq!(doc.layer(), Some(base));
    let mut sprite = doc.sprite().clone();
    let other = sprite.add_image_layer().unwrap();
    let mut doc = open(sprite);
    doc.set_layer(other);
    let studio = enter(&mut doc);
    assert_eq!(doc.layer(), object_layers(doc.sprite(), "").texture);
    doc.set_layer(other);
    studio.follow_layer(&mut doc);
    assert_eq!(
        doc.layer(),
        Some(other),
        "later the chosen layer is followed"
    );

    // Objects from before the shared model size are unified, with their own tip.
    let mut doc = open(plain);
    enter(&mut doc);
    doc.new_surface_object(&NewObject {
        name: "Hat".into(),
        block: None,
    })
    .unwrap();
    let mut sprite = doc.sprite().clone();
    make_legacy(&mut sprite, "Hat", [4, 4, 4], [30, 0, 0]);
    let mut doc = open(sprite);
    let entry = SurfaceStudio::enter(&mut doc, prefs, None, NOW).unwrap();
    assert_eq!(entry.tip.millis, 4000);
    assert!(entry.tip.text.starts_with("Objects now share one "));
    let (unified, _) = doc.session_mut().unify_surface_objects().unwrap();
    assert_eq!(unified, None, "entry already unified");
    assert_ne!(entry.tip.text, unify_tip([0, 0, 0]));
}

#[test]
fn surface_shell_maintains_four_column_layout() {
    for (id, splitter) in [
        (1, Splitter::Column(1)),
        (3, Splitter::Column(3)),
        (10, Splitter::Row(0)),
        (13, Splitter::Row(3)),
    ] {
        assert_eq!(splitter.id(), id);
        assert_eq!(Splitter::from_id(id), Some(splitter));
    }
    for id in [0, 4, 9, 14] {
        assert_eq!(Splitter::from_id(id), None);
    }
    assert!(Splitter::Column(2).is_column() && !Splitter::Row(2).is_column());
    assert_eq!(
        Face::ALL.map(face_pane).map(pane_column),
        [0, 0, 1, 1, 2, 2]
    );
    assert_eq!(pane_column(PREVIEW_PANE), 3);
    assert_eq!(pane_column(FIELDS_PANE), 3);
    assert_eq!(PANE_COUNT, 8);

    // First layout: quarter widths and half heights, gaps of 6.
    let content = Bounds::new(10, 20, 1018, 606);
    let mut layout = StudioLayout::default();
    let g = layout.geometry(content, 1);
    assert_eq!(g.col_w, [250, 250, 250, 250]);
    assert_eq!(g.col_x, [10, 266, 522, 778]);
    assert_eq!(g.top_h, [300; 4]);
    assert_eq!(g.bottom_y, [326; 4]);
    assert_eq!(g.bottom_h, [300; 4]);
    assert_eq!(g.pane(0), Some(Bounds::new(10, 20, 250, 300)));
    assert_eq!(g.pane(1), Some(Bounds::new(10, 326, 250, 300)));
    assert_eq!(g.pane(5), Some(Bounds::new(522, 326, 250, 300)));
    assert_eq!(g.pane(PREVIEW_PANE), Some(Bounds::new(778, 20, 250, 300)));
    assert_eq!(g.pane(FIELDS_PANE), Some(Bounds::new(778, 326, 250, 300)));

    // The hit area is the gap only.
    assert_eq!(g.splitter_at((260, 100)), Some(Splitter::Column(1)));
    assert_eq!(g.splitter_at((265, 100)), Some(Splitter::Column(1)));
    assert_eq!(g.splitter_at((259, 100)), None);
    assert_eq!(g.splitter_at((266, 100)), None);
    assert_eq!(g.splitter_at((772, 100)), Some(Splitter::Column(3)));
    assert_eq!(g.splitter_at((100, 320)), Some(Splitter::Row(0)));
    assert_eq!(g.splitter_at((800, 325)), Some(Splitter::Row(3)));
    assert_eq!(g.splitter_at((100, 319)), None);
    assert_eq!(g.splitter_at((100, 326)), None);
    assert_eq!(g.splitter_at((5, 320)), None, "outside the content");
    assert_eq!(g.splitters().len(), 7);

    // A window resize only changes the Preview column.
    let wide = Bounds::new(10, 20, 1218, 606);
    let g = layout.geometry(wide, 1);
    assert_eq!(g.col_w, [250, 250, 250, 450]);

    // A smaller window clamps every column and row to what fits, keeping the stored sizes.
    let mut shrunk = StudioLayout::default();
    shrunk.geometry(content, 1);
    let short = Bounds::new(10, 20, 400, 100);
    let g = shrunk.geometry(short, 1);
    assert_eq!(g.col_w, [142, 80, 80, 80]);
    assert_eq!(g.col_x, [10, 158, 244, 330]);
    assert_eq!(
        g.top_h, [47; 4],
        "the row minimum is capped at half the height"
    );
    assert_eq!(g.bottom_y, [73; 4]);
    assert_eq!(g.bottom_h, [47; 4]);
    assert_eq!(shrunk.geometry(content, 1).col_w, [250, 250, 250, 250]);

    // Bars outside a tiny content area are not hit.
    let tiny = Bounds::new(0, 0, 20, 100);
    let g = StudioLayout::default().geometry(tiny, 1);
    assert_eq!(g.col_x[3], 30);
    assert_eq!(g.splitter_at((25, 50)), None);

    // Dragging a column border changes only its two columns, down to the minimum.
    assert!(layout.press((262, 100), wide, 1, true, false));
    assert_eq!(layout.dragging(), Some(Splitter::Column(1)));
    assert!(layout.drag_to((302, 100), wide, 1, true, false));
    assert_eq!(layout.geometry(wide, 1).col_w, [290, 210, 250, 450]);
    assert!(layout.drag_to((-500, 100), wide, 1, true, false));
    assert_eq!(layout.geometry(wide, 1).col_w, [80, 420, 250, 450]);
    assert!(layout.drag_to((5000, 100), wide, 1, true, false));
    assert_eq!(layout.geometry(wide, 1).col_w, [420, 80, 250, 450]);
    assert!(layout.release());
    assert!(!layout.release());
    assert!(!layout.drag_to((300, 100), wide, 1, true, false));

    // The Preview border trades with Preview, which stays the remainder.
    let g = layout.geometry(wide, 1);
    let at = g.col_x[3] - 3;
    assert!(layout.press((at, 100), wide, 1, true, false));
    assert!(layout.drag_to((at + 50, 100), wide, 1, true, false));
    assert!(layout.release());
    assert_eq!(layout.geometry(wide, 1).col_w, [420, 80, 300, 400]);

    // Each column has its own row split, kept between the minimums.
    let mut layout = StudioLayout::default();
    let g = layout.geometry(content, 1);
    let row = g.bottom_y[3] - 3;
    assert!(layout.press((800, row), content, 1, true, false));
    assert!(layout.drag_to((800, row + 50), content, 1, true, false));
    let g = layout.geometry(content, 1);
    assert_eq!(g.top_h, [300, 300, 300, 350]);
    assert_eq!(g.bottom_h[3], 250);
    assert!(layout.drag_to((800, row + 5000), content, 1, true, false));
    assert_eq!(layout.geometry(content, 1).top_h[3], 520);
    let tall = Bounds::new(10, 20, 1018, 806);
    assert_eq!(
        layout.geometry(tall, 1).top_h[3],
        520,
        "the drag stored the clamped split"
    );
    assert!(layout.drag_to((800, row - 5000), content, 1, true, false));
    assert_eq!(layout.geometry(content, 1).top_h[3], 80);
    layout.leave();
    assert_eq!(layout.dragging(), None);

    // No drag while a panel is busy, with another button, or outside a gap. A busy panel or
    // a lost capture cancels a drag in progress.
    assert!(!layout.press((262, 100), content, 1, true, true));
    assert!(!layout.press((262, 100), content, 1, false, false));
    assert!(!layout.press((200, 100), content, 1, true, false));
    assert!(layout.press((262, 100), content, 1, true, false));
    assert!(layout.drag_to((300, 100), content, 1, true, true));
    assert_eq!(layout.dragging(), None);
    let before = layout.geometry(content, 1);
    assert!(layout.press((262, 100), content, 1, true, false));
    assert!(layout.drag_to((300, 100), content, 1, false, false));
    assert_eq!(layout.dragging(), None);
    assert_eq!(
        layout.geometry(content, 1),
        before,
        "a cancelled drag changes nothing"
    );

    // Hover follows the gaps.
    assert!(layout.hover_at((262, 100), content, 1));
    assert_eq!(layout.hover(), Some(Splitter::Column(1)));
    assert!(!layout.hover_at((263, 100), content, 1));
    assert!(layout.hover_at((200, 100), content, 1));
    assert_eq!(layout.hover(), None);

    // Docking a docked layout changes nothing, not even a drag in progress.
    assert!(layout.press((262, 100), content, 1, true, false));
    layout.dock();
    assert_eq!(layout.dragging(), Some(Splitter::Column(1)));
    assert!(layout.release());

    // The minimum scales with the GUI and is capped by the space.
    let mut layout = StudioLayout::default();
    let small = Bounds::new(0, 0, 400, 300);
    let g = layout.geometry(small, 2);
    assert_eq!(g.col_w, [91, 91, 91, 91], "a quarter of 364, below 160");
    assert!(layout.press((93, 50), small, 2, true, false));
    assert!(layout.drag_to((0, 50), small, 2, true, false));
    assert_eq!(
        layout.geometry(small, 2).col_w[0],
        91,
        "the minimum is a quarter"
    );
    let mut layout = StudioLayout::default();
    let big = Bounds::new(0, 0, 2018, 1012);
    layout.geometry(big, 2);
    assert!(layout.press((502, 50), big, 2, true, false));
    assert!(layout.drag_to((0, 50), big, 2, true, false));
    assert_eq!(layout.geometry(big, 2).col_w[0], 160, "80 at scale 2");

    // A linked column shows its upper face over the whole height and has no row border.
    let mut layout = StudioLayout::default();
    layout.set_linked(1, true);
    layout.set_linked(7, true);
    assert_eq!(layout.linked(), [false, true, false]);
    let g = layout.geometry(content, 1);
    assert_eq!(g.pane(2), Some(Bounds::new(266, 20, 250, 606)));
    assert_eq!(g.pane(3), None);
    assert_eq!(g.splitter_at((300, 320)), None);
    assert_eq!(g.splitters().len(), 6);

    // Popping out reflows to three columns in proportion; docking restores the widths.
    let mut layout = StudioLayout::default();
    layout.geometry(content, 1);
    assert!(layout.press((262, 100), content, 1, true, false));
    assert!(layout.drag_to((362, 100), content, 1, true, false));
    layout.release();
    assert_eq!(layout.geometry(content, 1).col_w, [350, 150, 250, 250]);
    layout.pop_out();
    assert!(layout.floating());
    let g = layout.geometry(content, 1);
    assert_eq!(g.col_w, [469, 201, 336, 0], "1006 shared as 350:150:250");
    assert_eq!(g.pane(PREVIEW_PANE), None);
    assert_eq!(g.pane(FIELDS_PANE), None);
    assert_eq!(g.splitters().len(), 5);
    assert_eq!(
        g.splitter_at((g.col_x[2] + 10, g.bottom_y[2] - 3)),
        Some(Splitter::Row(2))
    );
    assert!(layout.press((g.col_x[1] - 3, 100), content, 1, true, false));
    assert!(layout.drag_to((g.col_x[1] + 7, 100), content, 1, true, false));
    layout.release();
    assert_eq!(layout.geometry(content, 1).col_w, [479, 191, 336, 0]);
    layout.pop_out();
    assert_eq!(
        layout.geometry(content, 1).col_w,
        [479, 191, 336, 0],
        "popping out again keeps the floating widths"
    );
    layout.dock();
    assert!(!layout.floating());
    assert_eq!(layout.geometry(content, 1).col_w, [350, 150, 250, 250]);
    layout.dock();
    layout.pop_out();
    layout.pop_out();
    assert_eq!(layout.geometry(content, 1).col_w, [469, 201, 336, 0]);

    // A narrower window keeps the third column as the remainder.
    let narrow = Bounds::new(10, 20, 700, 606);
    assert_eq!(layout.geometry(narrow, 1).col_w, [448, 80, 160, 0]);
}

#[test]
fn surface_panel_routing_preserves_face_bounds() {
    let mut doc = open(blank(24, 24));
    let mut studio = enter(&mut doc);
    let texture = sheet(&doc, TEXTURE);
    let top = face_rect(doc.sprite(), "", Face::Top);
    let front = face_rect(doc.sprite(), "", Face::Front);
    let steps = doc.session().committed();

    // The first click activates the panel and paints its face; the mask costs no undo step.
    stroke(&mut studio, &mut doc, Face::Front, &[center(front)]);
    assert_eq!(studio.active_face(), Some(Face::Front));
    let (x, y) = center(front);
    assert_eq!(pixel(&doc, texture, (i32::from(x), i32::from(y))), RED);
    assert_eq!(doc.selection(), Some(front));
    assert_eq!(
        doc.session().committed(),
        steps + 1,
        "only the stroke is a step"
    );

    // A stroke into a neighbouring face stays inside the active one.
    let left = (front.x - 1).max(0) as u16;
    stroke(&mut studio, &mut doc, Face::Front, &[(x, y), (left, y)]);
    assert_eq!(
        pixel(&doc, texture, (i32::from(left), i32::from(y))),
        [0; 4]
    );
    assert_eq!(pixel(&doc, texture, (front.x, i32::from(y))), RED);

    // Switching panels moves the mask without a step or a change mark.
    doc.session_mut().mark_saved();
    let steps = doc.session().committed();
    assert!(studio.activate(&mut doc, Some(Face::Top)));
    assert_eq!(doc.selection(), Some(top));
    assert_eq!(doc.session().committed(), steps);
    assert!(!doc.session().dirty());
    doc.undo().unwrap();
    assert_eq!(
        doc.selection(),
        Some(front),
        "undoing a step drops the quiet mask"
    );
    doc.redo().unwrap();
    assert_eq!(doc.selection(), Some(top));

    // A user sub-selection inside the face is kept on activation.
    let inner = pixelee_core::Rect {
        x: top.x + 1,
        y: top.y + 1,
        w: 2,
        h: 2,
    };
    assert_eq!(face_mask(Some(inner), top), None);
    assert_eq!(face_mask(Some(front), top), Some(top));
    assert_eq!(face_mask(None, top), Some(top));
    assert_eq!(face_mask(Some(top), top), None);
    let taller = pixelee_core::Rect {
        h: top.h + 1,
        ..top
    };
    assert_eq!(face_mask(Some(taller), top), Some(top));
    doc.set_selection(Some(inner));
    assert!(studio.activate(&mut doc, Some(Face::Front)));
    assert_eq!(doc.selection(), Some(front));
    doc.set_selection(Some(inner));
    assert!(studio.activate(&mut doc, Some(Face::Top)));
    assert_eq!(doc.selection(), Some(inner), "the sub-selection stays");
    doc.set_selection(Some(front));
    assert!(
        studio.activate(&mut doc, Some(Face::Top)),
        "the same face again"
    );
    assert_eq!(
        doc.selection(),
        Some(front),
        "the same face changes nothing"
    );

    // Move moves only a user sub-selection under the press.
    let mask = Mask::from_rect(inner);
    let face_only = Mask::from_rect(top);
    let inside = ((inner.x) as u16, (inner.y) as u16);
    let outside = ((top.x) as u16, (top.y) as u16);
    assert_eq!(panel_move(Some(&mask), top, inside), PanelMove::Pixels);
    assert_eq!(panel_move(Some(&mask), top, outside), PanelMove::Nothing);
    assert_eq!(
        panel_move(Some(&face_only), top, inside),
        PanelMove::Nothing
    );
    assert_eq!(panel_move(None, top, inside), PanelMove::Nothing);

    // Symmetry follows the active panel, with axes at the face centre.
    studio.set_face_flags(&mut doc, Face::Right, (true, false));
    assert_eq!(studio.face_flags(Face::Right), (true, false));
    assert!(studio.activate(&mut doc, Some(Face::Right)));
    let right = face_rect(doc.sprite(), "", Face::Right);
    let symmetry = doc.symmetry();
    assert!(symmetry.horizontal && !symmetry.vertical);
    assert_eq!(symmetry.x, right.x + i32::from(right.w) / 2);
    assert_eq!(symmetry.y, right.y + i32::from(right.h) / 2);
    studio.set_face_flags(&mut doc, Face::Right, (false, true));
    assert!(doc.symmetry().vertical && !doc.symmetry().horizontal);
    studio.set_face_flags(&mut doc, Face::Top, (true, true));
    assert!(
        !doc.symmetry().horizontal,
        "only the active panel applies its flags"
    );
    let odd = pixelee_core::Rect {
        x: 3,
        y: 5,
        w: 7,
        h: 4,
    };
    let s = face_symmetry((true, true), odd);
    assert_eq!((s.x, s.y), (6, 7));
    assert!(!s.diagonal_45 && !s.diagonal_135);
    assert!(studio.activate(&mut doc, None));
    assert_eq!(
        doc.symmetry(),
        Symmetry::default(),
        "the entry symmetry returns"
    );
    assert_eq!(studio.active_face(), None);

    // Nothing changes during a gesture.
    let mut pencil = Brush::pencil();
    doc.press(&mut pencil, center(front), BLUE).unwrap();
    assert!(!studio.activate(&mut doc, Some(Face::Back)));
    assert_eq!(studio.active_face(), None);
    doc.release(&mut pencil, BLUE).unwrap();

    // Move auto-select skips hidden and locked layers.
    let base = sheet(&doc, BASE);
    let at = center(front);
    assert_eq!(auto_select_layer(doc.sprite(), 0, at), Some(texture));
    let mut sprite = doc.sprite().clone();
    sprite
        .edit_layer(texture, |layer| layer.set_flag(LayerFlag::Editable, false))
        .unwrap();
    assert_eq!(auto_select_layer(&sprite, 0, at), Some(base));
    sprite
        .edit_layer(texture, |layer| {
            layer.set_flag(LayerFlag::Editable, true);
            layer.set_visible(false);
        })
        .unwrap();
    assert_eq!(auto_select_layer(&sprite, 0, at), Some(base));
    sprite
        .edit_layer(base, |layer| layer.set_visible(false))
        .unwrap();
    assert_eq!(auto_select_layer(&sprite, 0, at), None);
    assert_eq!(auto_select_layer(&sprite, 0, (200, 200)), None);

    // A pixel counts as opaque from alpha 128.
    let mut sprite = doc.sprite().clone();
    let cel = sprite.cel(0, texture).unwrap().clone();
    let (cx, cy) = (at.0 - cel.x as u16, at.1 - cel.y as u16);
    sprite
        .edit_image(0, texture, |image| {
            image.set_pixel(cx, cy, &[0, 0, 255, 127]);
            Ok::<(), ()>(())
        })
        .unwrap();
    assert_eq!(auto_select_layer(&sprite, 0, at), Some(base));

    // The panel layer is the chosen sheet, then the current layer, then Texture.
    let sprite = doc.sprite();
    assert_eq!(
        panel_layer(sprite, "", Face::Top, Some(texture), Some(base)),
        Some(texture)
    );
    assert_eq!(
        panel_layer(sprite, "", Face::Top, None, Some(base)),
        Some(base)
    );
    assert_eq!(
        panel_layer(sprite, "", Face::Top, None, None),
        Some(texture)
    );

    // A quiet mask is skipped when it changes nothing or a gesture is open.
    let quiet = |rect| Selection {
        mask: Mask::from_rect(rect),
        visible: true,
    };
    doc.set_selection(None);
    doc.set_range(Some(CelRange::of_frames([0])));
    let mut mover = MoveTool::default();
    let (x, y) = center(front);
    doc.press(&mut mover, (x, y), BLUE).unwrap();
    doc.drag(&mut mover, (x + 2, y), BLUE).unwrap();
    assert!(doc.moving_cels());
    doc.cancel().unwrap();
    assert!(doc.gesture_open(), "a cancelled drag waits for the release");
    assert!(doc.set_selection_quietly(quiet(front)).is_none());
    doc.release(&mut mover, BLUE).unwrap();
    doc.set_range(None);
    assert_eq!(doc.selection(), None);
    doc.set_selection(Some(top));
    let steps = doc.session().committed();
    assert!(doc.set_selection_quietly(quiet(top)).is_none());
    doc.session_mut().begin_gesture();
    assert!(
        doc.session_mut()
            .set_selection_quietly(quiet(front))
            .is_none()
    );
    doc.session_mut().end_gesture();
    assert_eq!(doc.selection(), Some(top));
    assert_eq!(doc.session().committed(), steps);
}

#[test]
fn surface_non_brush_edit_uses_documented_sheet() {
    for name in [BASE, TEXTURE] {
        let mut doc = open(blank(24, 24));
        let mut studio = enter(&mut doc);
        let target = sheet(&doc, name);
        let other = sheet(&doc, if name == BASE { TEXTURE } else { BASE });
        doc.set_layer(target);
        studio.follow_layer(&mut doc);
        assert_eq!(doc.layer(), Some(target));
        let front = face_rect(doc.sprite(), "", Face::Front);
        let before_other = doc.sprite().image(0, other).cloned();

        // A rectangle dragged across the face border fills only the face, on the chosen sheet.
        let mut rect = ShapeTool::filled_rectangle();
        let (x, y) = center(front);
        studio
            .press(&mut doc, Face::Front, &mut rect, (x, y), BLUE)
            .unwrap();
        doc.drag(&mut rect, (0, 0), BLUE).unwrap();
        doc.release(&mut rect, BLUE).unwrap();
        assert_eq!(pixel(&doc, target, (front.x, front.y)), BLUE);
        assert_eq!(pixel(&doc, target, (i32::from(x), i32::from(y))), BLUE);
        if front.x > 0 {
            assert_ne!(pixel(&doc, target, (front.x - 1, front.y)), BLUE);
        }
        assert!(
            doc.sprite().image(0, other).cloned() == before_other,
            "{name}"
        );

        // A keyboard clear empties the face of the chosen sheet only.
        doc.clear().unwrap();
        assert_eq!(pixel(&doc, target, (i32::from(x), i32::from(y)))[3], 0);
        assert!(
            doc.sprite().image(0, other).cloned() == before_other,
            "{name}"
        );
    }
}

#[test]
fn surface_panel_wheel_and_resize_preserve_zoom() {
    let index = |zoom: f32| closest_zoom_index(zoom);
    let mut panel = PanelView::default();
    panel.view.set_zoom(4.0);
    let start = index(4.0);

    // One notch is one zoom step whatever its size, anchored at the mouse.
    let notch = |dy| Wheel {
        dy,
        ..Wheel::default()
    };
    let anchor = vec2(40.0, -20.0);
    assert_eq!(
        panel.wheel(notch(3.0), anchor),
        WheelOutcome::Zoomed(zoom_value(ZOOM_SCALES[start + 1]))
    );
    let ratio = zoom_value(ZOOM_SCALES[start + 1]) / 4.0;
    assert_eq!(
        panel.view.scroll,
        [40.0 - 40.0 * ratio, -20.0 + 20.0 * ratio]
    );
    assert!(panel.user_zoomed());
    panel.wheel(notch(-0.1), Vec2::ZERO);
    panel.wheel(notch(-120.0), Vec2::ZERO);
    assert_eq!(index(panel.view.zoom), start - 1);
    assert_eq!(panel.wheel(notch(0.0), Vec2::ZERO), WheelOutcome::Swallowed);

    // Precise deltas add up to steps; partial steps are swallowed and never scroll.
    let precise = |dy| Wheel {
        dy,
        precise: true,
        ..Wheel::default()
    };
    let scroll = panel.view.scroll;
    let zoom = panel.view.zoom;
    assert_eq!(
        panel.wheel(precise(1.5), Vec2::ZERO),
        WheelOutcome::Swallowed
    );
    assert_eq!(
        panel.wheel(precise(1.5), Vec2::ZERO),
        WheelOutcome::Swallowed
    );
    assert_eq!((panel.view.scroll, panel.view.zoom), (scroll, zoom));
    assert!(matches!(
        panel.wheel(precise(1.5), Vec2::ZERO),
        WheelOutcome::Zoomed(_)
    ));
    assert_eq!(
        index(panel.view.zoom),
        start,
        "4.5 units: one step, 0.5 left"
    );
    panel.wheel(precise(3.5), Vec2::ZERO);
    assert_eq!(index(panel.view.zoom), start + 1);
    panel.wheel(precise(-9.0), Vec2::ZERO);
    assert_eq!(
        index(panel.view.zoom),
        start - 1,
        "two steps at once, -0.25 left"
    );
    assert_eq!(
        panel.wheel(precise(-2.9), Vec2::ZERO),
        WheelOutcome::Swallowed
    );
    assert!(matches!(
        panel.wheel(precise(-0.2), Vec2::ZERO),
        WheelOutcome::Zoomed(_)
    ));
    assert_eq!(index(panel.view.zoom), start - 2);
    assert_eq!(PRECISE_UNITS_PER_STEP, 4.0);

    // The zoom stops at both ends of the table.
    let mut edge = PanelView::default();
    edge.view.set_zoom(64.0);
    edge.wheel(notch(1.0), Vec2::ZERO);
    assert_eq!(edge.view.zoom, 64.0);
    edge.view.set_zoom(1.0 / 64.0);
    edge.wheel(notch(-1.0), Vec2::ZERO);
    assert_eq!(index(edge.view.zoom), 0);

    // Shift or a horizontal delta scrolls; Alt changes the colour.
    let mut panel = PanelView::default();
    let zoom = panel.view.zoom;
    let shifted = Wheel {
        dy: 5.0,
        shift: true,
        ..Wheel::default()
    };
    assert_eq!(
        panel.wheel(shifted, Vec2::ZERO),
        WheelOutcome::Scrolled(5.0)
    );
    let sideways = Wheel {
        dx: -3.0,
        dy: 9.0,
        ..Wheel::default()
    };
    assert_eq!(
        panel.wheel(sideways, Vec2::ZERO),
        WheelOutcome::Scrolled(-3.0)
    );
    assert_eq!(panel.view.scroll, [2.0, 0.0]);
    assert_eq!(panel.view.zoom, zoom);
    assert!(!panel.user_zoomed());
    let alt = |dx, dy| Wheel {
        dx,
        dy,
        alt: true,
        shift: true,
        ..Wheel::default()
    };
    assert_eq!(
        panel.wheel(alt(0.0, 2.0), Vec2::ZERO),
        WheelOutcome::Color(1)
    );
    assert_eq!(
        panel.wheel(alt(0.0, -2.0), Vec2::ZERO),
        WheelOutcome::Color(-1)
    );
    assert_eq!(
        panel.wheel(alt(4.0, 0.0), Vec2::ZERO),
        WheelOutcome::Color(1)
    );
    assert_eq!(
        panel.wheel(alt(0.0, 0.0), Vec2::ZERO),
        WheelOutcome::Swallowed
    );
    assert_eq!(panel.view.scroll, [2.0, 0.0]);

    // Auto-fit runs only for a new viewport size before the user zooms.
    let mut panel = PanelView::default();
    assert_eq!(
        panel.resize(vec2(200.0, 100.0), (10, 10), false),
        Resized::Fitted
    );
    assert_eq!(panel.view.zoom, 10.0);
    assert_eq!(
        panel.resize(vec2(200.0, 100.0), (10, 10), false),
        Resized::Unchanged
    );
    assert_eq!(
        panel.resize(vec2(400.0, 300.0), (10, 10), true),
        Resized::Unchanged
    );
    assert_eq!(panel.view.zoom, 10.0, "a busy panel keeps its zoom");
    assert_eq!(
        panel.resize(vec2(400.0, 300.0), (10, 10), false),
        Resized::Fitted
    );
    assert_eq!(panel.view.zoom, 30.0);
    panel.wheel(notch(1.0), vec2(30.0, 30.0));
    let zoom = panel.view.zoom;
    assert_eq!(
        panel.resize(vec2(100.0, 100.0), (10, 10), false),
        Resized::Centered
    );
    assert_eq!(panel.view.zoom, zoom, "a manual zoom stays");
    assert_eq!(panel.view.scroll, [0.0, 0.0]);
    panel.view.scroll = [5.0, 5.0];
    assert!(!panel.recenter(true));
    assert_eq!(panel.view.scroll, [5.0, 5.0]);
    assert!(panel.recenter(false));
    assert_eq!(panel.view.scroll, [0.0, 0.0]);
    panel.refit(vec2(50.0, 50.0), (10, 10));
    assert_eq!(panel.view.zoom, 5.0);
    assert!(!panel.user_zoomed());
    assert_eq!(
        panel.resize(vec2(100.0, 100.0), (10, 10), false),
        Resized::Fitted
    );

    // The area outside the face is covered.
    let viewport = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 80.0));
    let mut panel = PanelView::default();
    panel.view.set_zoom(4.0);
    panel.view.scroll = [10.0, -5.0];
    let face = panel.face_rect(viewport, (10, 6));
    assert_eq!(
        face,
        Rect::from_min_size(pos2(40.0, 23.0), vec2(40.0, 24.0))
    );
    let strips = cover_strips(viewport, face);
    assert_eq!(
        strips,
        [
            Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 23.0)),
            Rect::from_min_max(pos2(0.0, 47.0), pos2(100.0, 80.0)),
            Rect::from_min_max(pos2(0.0, 23.0), pos2(40.0, 47.0)),
            Rect::from_min_max(pos2(80.0, 23.0), pos2(100.0, 47.0)),
        ]
    );
    let covered = |p| strips.iter().any(|strip: &Rect| strip.contains(p));
    assert!(covered(pos2(39.5, 30.0)) && covered(pos2(80.5, 30.0)));
    assert!(!covered(pos2(60.0, 30.0)));
    let big = Rect::from_min_max(pos2(-10.0, 0.0), pos2(120.0, 90.0));
    assert_eq!(cover_strips(viewport, big), Vec::<Rect>::new());
    let view = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 100.0));
    let below = Rect::from_min_max(pos2(10.0, 150.0), pos2(50.0, 200.0));
    assert_eq!(
        cover_strips(view, below),
        vec![view],
        "a face below covers the whole view"
    );
}

#[test]
fn surface_exit_restores_previous_document_view() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("marker");
    let mut doc = open(blank(24, 24));
    let entry_symmetry = Symmetry {
        horizontal: true,
        diagonal_45: true,
        x: 3,
        y: 4,
        ..Symmetry::default()
    };
    doc.set_symmetry(entry_symmetry);
    let saved = pixelee_core::Rect {
        x: 0,
        y: 0,
        w: 23,
        h: 23,
    };
    doc.set_selection(Some(saved));
    doc.set_selection(None);
    let entry_selection = doc.sprite().selection().clone();
    assert!(
        entry_selection.active().is_none(),
        "a hidden mask is kept too"
    );
    let prefs = HostPrefs {
        zoom_with_wheel: false,
        show_slices: true,
        show_layer_edges: false,
    };
    let entry = SurfaceStudio::enter(&mut doc, prefs, Some(&marker), NOW).unwrap();
    let mut studio = entry.studio;
    assert_eq!(studio.face_flags(Face::Left), (true, false));

    // Tips: hidden Base once per hide, the clamp tip when the silhouette changes.
    assert_eq!(studio.poll(&doc), Vec::<Tip>::new());
    let base = sheet(&doc, BASE);
    doc.set_layer_visible(base, false).unwrap();
    assert_eq!(
        studio.poll(&doc),
        [Tip {
            text: HIDDEN_BASE_TIP.into(),
            millis: 4000
        }]
    );
    assert_eq!(studio.poll(&doc), Vec::<Tip>::new());
    doc.set_layer_visible(base, true).unwrap();
    assert_eq!(studio.poll(&doc), Vec::<Tip>::new());
    doc.set_layer_visible(base, false).unwrap();
    assert_eq!(studio.poll(&doc).len(), 1, "re-armed after showing");
    doc.set_layer_visible(base, true).unwrap();
    studio.poll(&doc);
    let hash = silhouette_hash(doc.sprite(), "", 0).unwrap();
    doc.set_layer(base);
    let front = face_rect(doc.sprite(), "", Face::Front);
    let mut eraser = Brush::eraser();
    let at = (front.x as u16, front.y as u16);
    studio
        .press(&mut doc, Face::Front, &mut eraser, at, RED)
        .unwrap();
    doc.release(&mut eraser, RED).unwrap();
    let erased = silhouette_hash(doc.sprite(), "", 0);
    assert_ne!(erased, Some(hash));
    let mut faint = doc.sprite().clone();
    let cel = faint.cel(0, base).unwrap().clone();
    faint
        .edit_image(0, base, |image| {
            image.set_pixel(at.0 - cel.x as u16, at.1 - cel.y as u16, &[9, 9, 9, 16]);
            Ok::<(), ()>(())
        })
        .unwrap();
    assert_eq!(silhouette_hash(&faint, "", 0), erased, "alpha 16 is empty");
    assert_eq!(
        studio.poll(&doc),
        [Tip {
            text: CLAMP_TIP.into(),
            millis: 1000
        }]
    );
    assert_eq!(studio.poll(&doc), Vec::<Tip>::new());
    assert_eq!(silhouette_hash(&blank(4, 4), "", 0), None);

    // Exit while popped out, with a linked column, part-way through a stroke.
    studio.layout.pop_out();
    studio.layout.set_linked(2, true);
    let mut pencil = Brush::pencil();
    doc.press(&mut pencil, center(front), RED).unwrap();
    let exit = studio.exit(&mut doc).unwrap();
    assert_eq!(
        exit,
        Exit {
            prefs,
            closed_window: true,
            sync_columns: vec![2],
        }
    );
    assert!(!doc.gesture_open());
    assert!(!studio.layout.floating());
    assert!(!studio.timer_running() && !studio.is_open());
    assert!(!marker.exists());
    assert_eq!(doc.symmetry(), entry_symmetry);
    assert!(*doc.sprite().selection() == entry_selection);
    assert_eq!(studio.active_face(), None);

    // A second exit does nothing, and a closed studio ignores the panels.
    doc.set_symmetry(Symmetry::default());
    assert_eq!(studio.exit(&mut doc), None);
    assert_eq!(doc.symmetry(), Symmetry::default());
    assert!(!studio.activate(&mut doc, Some(Face::Top)));
    doc.set_layer_visible(base, false).unwrap();
    assert_eq!(studio.poll(&doc), Vec::<Tip>::new());

    // Exit without a pop-out, a link or a marker; a shown entry mask comes back.
    let mut doc = open(blank(24, 24));
    doc.set_selection(Some(saved));
    let mut studio = enter(&mut doc);
    assert!(studio.activate(&mut doc, Some(Face::Front)));
    assert_ne!(doc.selection(), Some(saved));
    let steps = doc.session().committed();
    let exit = studio.exit(&mut doc).unwrap();
    assert_eq!(
        exit,
        Exit {
            prefs: HostPrefs::default(),
            closed_window: false,
            sync_columns: vec![],
        }
    );
    assert_eq!(doc.selection(), Some(saved));
    assert_eq!(
        doc.session().committed(),
        steps,
        "restoring costs no undo step"
    );
    let _ = Selection::default();
}
