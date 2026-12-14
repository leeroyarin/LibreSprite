// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::quantize::DitheringMatrix;
use pixelee_core::{Depth, InkType, Mask, PaletteEntry, Rect, Rgba, Sprite, SpriteGrid};
use pixelee_editor::commands::select::SelectCommand;
use pixelee_editor::tools::{
    Gradient, GradientDither, GradientOptions, GradientShape, GradientSpace, InkOptions,
};
use pixelee_editor::{Button, Document, Modifiers, TilemapMode};

const BLACK: Rgba = [0, 0, 0, 255];
const WHITE: Rgba = [255, 255, 255, 255];
const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const MAGENTA: Rgba = [255, 0, 255, 255];
const YELLOW: Rgba = [255, 255, 0, 255];
const CLEAR: Rgba = [0, 0, 0, 0];

fn document(width: u16, height: u16) -> Document {
    let mut sprite = Sprite::blank(width, height, Depth::Rgba).unwrap();
    let palette: Vec<PaletteEntry> = [CLEAR, BLACK, WHITE, RED, GREEN, BLUE, MAGENTA, YELLOW]
        .into_iter()
        .map(|color| PaletteEntry { color, name: None })
        .collect();
    sprite.set_palette(0, palette);
    Document::new(Project::new(sprite))
}

fn pixel(doc: &Document, x: u16, y: u16) -> Rgba {
    let layer = doc.layer().unwrap();
    let Some(cel) = doc.sprite().cel(doc.frame(), layer) else {
        return CLEAR;
    };
    let Some(img) = doc.sprite().image(doc.frame(), layer) else {
        return CLEAR;
    };
    let Ok(lx) = u16::try_from(i32::from(x) - i32::from(cel.x)) else {
        return CLEAR;
    };
    let Ok(ly) = u16::try_from(i32::from(y) - i32::from(cel.y)) else {
        return CLEAR;
    };
    img.pixel(lx, ly)
        .map(|slice| [slice[0], slice[1], slice[2], slice[3]])
        .unwrap_or(CLEAR)
}

#[test]
fn gradient_tool_shapes_spaces_and_dithering() {
    // 1. Linear RGB gradient with endpoint clamping before start and after end.
    let mut doc = document(6, 2);
    doc.set_background_color(WHITE);
    let mut tool = Gradient::default();
    doc.press(&mut tool, (1, 0), BLACK).unwrap();
    doc.drag(&mut tool, (4, 0), BLACK).unwrap();
    doc.release(&mut tool, BLACK).unwrap();

    // x <= 1 clamps to FG (BLACK), x = 2 -> 85, x = 3 -> 170, x >= 4 clamps to BG (WHITE).
    assert_eq!(pixel(&doc, 0, 0), BLACK);
    assert_eq!(pixel(&doc, 1, 0), BLACK);
    assert_eq!(pixel(&doc, 2, 0), [85, 85, 85, 255]);
    assert_eq!(pixel(&doc, 3, 0), [170, 170, 170, 255]);
    assert_eq!(pixel(&doc, 4, 0), WHITE);
    assert_eq!(pixel(&doc, 5, 0), WHITE);
    assert_eq!(pixel(&doc, 2, 1), [85, 85, 85, 255]);

    // 2. Radial RGB gradient from center (4, 4) to radius 3 at (7, 4).
    let mut doc = document(9, 9);
    doc.set_background_color(WHITE);
    tool.set_shape(GradientShape::Radial);
    doc.press(&mut tool, (4, 4), BLACK).unwrap();
    doc.drag(&mut tool, (7, 4), BLACK).unwrap();
    doc.release(&mut tool, BLACK).unwrap();

    assert_eq!(pixel(&doc, 4, 4), BLACK);
    assert_eq!(pixel(&doc, 5, 4), [85, 85, 85, 255]);
    assert_eq!(pixel(&doc, 4, 3), [85, 85, 85, 255]);
    assert_eq!(pixel(&doc, 6, 4), [170, 170, 170, 255]);
    assert_eq!(pixel(&doc, 7, 4), WHITE);
    assert_eq!(pixel(&doc, 0, 0), WHITE);

    // 3. Linear RGB vs HSL interpolation (Red -> Blue, and Red -> Green).
    let mut rgb_doc = document(3, 1);
    rgb_doc.set_background_color(BLUE);
    let mut rgb_tool = Gradient::new(GradientOptions {
        shape: GradientShape::Linear,
        space: GradientSpace::Rgb,
        dither: GradientDither::None,
        ink: InkOptions::default(),
    });
    rgb_doc.press(&mut rgb_tool, (0, 0), RED).unwrap();
    rgb_doc.drag(&mut rgb_tool, (2, 0), RED).unwrap();
    rgb_doc.release(&mut rgb_tool, RED).unwrap();
    assert_eq!(pixel(&rgb_doc, 0, 0), RED);
    assert_eq!(pixel(&rgb_doc, 1, 0), [128, 0, 128, 255]);
    assert_eq!(pixel(&rgb_doc, 2, 0), BLUE);

    let mut hsl_doc = document(3, 1);
    hsl_doc.set_background_color(BLUE);
    let mut hsl_tool = Gradient::new(GradientOptions {
        shape: GradientShape::Linear,
        space: GradientSpace::Hsl,
        dither: GradientDither::None,
        ink: InkOptions::default(),
    });
    hsl_doc.press(&mut hsl_tool, (0, 0), RED).unwrap();
    hsl_doc.drag(&mut hsl_tool, (2, 0), RED).unwrap();
    hsl_doc.release(&mut hsl_tool, RED).unwrap();
    assert_eq!(pixel(&hsl_doc, 0, 0), RED);
    assert_eq!(pixel(&hsl_doc, 1, 0), MAGENTA);
    assert_eq!(pixel(&hsl_doc, 2, 0), BLUE);

    let mut hsl_rg = document(3, 1);
    hsl_rg.set_background_color(GREEN);
    hsl_rg.press(&mut hsl_tool, (0, 0), RED).unwrap();
    hsl_rg.drag(&mut hsl_tool, (2, 0), RED).unwrap();
    hsl_rg.release(&mut hsl_tool, RED).unwrap();
    assert_eq!(pixel(&hsl_rg, 1, 0), YELLOW);

    // Achromatic endpoint keeps the chromatic hue rather than introducing false chroma.
    let mut hsl_bw = document(3, 1);
    hsl_bw.set_background_color(BLUE);
    hsl_bw.press(&mut hsl_bw_tool(), (0, 0), WHITE).unwrap();
    let mut bw_tool = Gradient::new(GradientOptions {
        space: GradientSpace::Hsl,
        ..GradientOptions::default()
    });
    hsl_bw.undo();
    hsl_bw.press(&mut bw_tool, (0, 0), WHITE).unwrap();
    hsl_bw.drag(&mut bw_tool, (2, 0), WHITE).unwrap();
    hsl_bw.release(&mut bw_tool, WHITE).unwrap();
    let mid = pixel(&hsl_bw, 1, 0);
    assert!(mid[2] > mid[0] && mid[2] > mid[1]);

    // 4. Ordered dithering with every built-in Bayer matrix and a custom extension matrix.
    for name in DitheringMatrix::NAMES {
        let matrix = DitheringMatrix::named(name).unwrap();
        let mut ddoc = document(9, 8);
        ddoc.set_background_color(WHITE);
        let mut dtool = Gradient::new(GradientOptions {
            shape: GradientShape::Linear,
            space: GradientSpace::Rgb,
            dither: GradientDither::Ordered(matrix),
            ink: InkOptions::default(),
        });
        ddoc.press(&mut dtool, (0, 0), BLACK).unwrap();
        ddoc.drag(&mut dtool, (8, 0), BLACK).unwrap();
        ddoc.release(&mut dtool, BLACK).unwrap();
        for y in 0..8 {
            assert_eq!(pixel(&ddoc, 0, y), BLACK, "{name} start");
            assert_eq!(pixel(&ddoc, 8, y), WHITE, "{name} end");
            for x in 0..9 {
                let c = pixel(&ddoc, x, y);
                assert!(c == BLACK || c == WHITE, "{name} pixel ({x},{y}) = {c:?}");
            }
        }
        // Midpoint x=4 (t=0.5) should mix foreground and background pixels across rows.
        let blacks = (0..8).filter(|&y| pixel(&ddoc, 4, y) == BLACK).count();
        assert_eq!(blacks, 4, "{name} midpoint balance");
    }

    // Custom extension matrix (non-square 3x2, arbitrary integer range).
    let custom = DitheringMatrix::new(3, 2, vec![0, 5, 2, 4, 1, 3]).unwrap();
    let mut custom_doc = document(5, 2);
    custom_doc.set_background_color(WHITE);
    let mut custom_tool = Gradient::new(GradientOptions {
        shape: GradientShape::Radial,
        space: GradientSpace::Rgb,
        dither: GradientDither::Ordered(custom),
        ink: InkOptions::default(),
    });
    custom_doc.press(&mut custom_tool, (0, 0), BLACK).unwrap();
    custom_doc.drag(&mut custom_tool, (4, 0), BLACK).unwrap();
    custom_doc.release(&mut custom_tool, BLACK).unwrap();
    assert_eq!(pixel(&custom_doc, 0, 0), BLACK);
    assert_eq!(pixel(&custom_doc, 4, 0), WHITE);
    for y in 0..2 {
        for x in 0..5 {
            let c = pixel(&custom_doc, x, y);
            assert!(c == BLACK || c == WHITE);
        }
    }

    // 5. Zero-length drag leaves sprite unchanged and records no undo step.
    let mut zero_doc = document(4, 3);
    let layer = zero_doc.layer().unwrap();
    zero_doc
        .session_mut()
        .paint(0, layer, &[(1, 1)], RED)
        .unwrap();
    zero_doc.session_mut().mark_saved();
    zero_doc.set_background_color(WHITE);
    let mut zero_tool = Gradient::default();
    zero_doc.press(&mut zero_tool, (1, 1), BLUE).unwrap();
    zero_doc.release(&mut zero_tool, BLUE).unwrap();
    assert!(!zero_doc.session().dirty());
    assert_eq!(pixel(&zero_doc, 1, 1), RED);
    assert_eq!(pixel(&zero_doc, 0, 0), CLEAR);

    // Dragging out and dragging back to start cleanly restores the original pixels.
    zero_doc.press(&mut zero_tool, (1, 1), BLUE).unwrap();
    zero_doc.drag(&mut zero_tool, (3, 1), BLUE).unwrap();
    assert_eq!(pixel(&zero_doc, 3, 1), WHITE);
    zero_doc.drag(&mut zero_tool, (1, 1), BLUE).unwrap();
    zero_doc.release(&mut zero_tool, BLUE).unwrap();
    assert_eq!(pixel(&zero_doc, 1, 1), RED);
    assert_eq!(pixel(&zero_doc, 3, 1), CLEAR);
}

fn hsl_bw_tool() -> Gradient {
    Gradient::new(GradientOptions {
        space: GradientSpace::Hsl,
        ..GradientOptions::default()
    })
}

#[test]
fn gradient_honors_selection_button_alpha_undo_and_guards() {
    let mut doc = document(5, 3);
    let layer = doc.layer().unwrap();
    doc.session_mut()
        .paint(0, layer, &[(0, 0), (4, 2)], GREEN)
        .unwrap();
    doc.select(SelectCommand::Set(Mask::from_rect(Rect {
        x: 1,
        y: 0,
        w: 3,
        h: 2,
    })))
    .unwrap();

    // Secondary button swaps background -> foreground, and drag -> release is one undo step.
    doc.set_background_color(WHITE);
    doc.set_button(Button::Secondary);
    let mut tool = Gradient::default();
    doc.press(&mut tool, (1, 0), RED).unwrap();
    doc.drag(&mut tool, (2, 0), RED).unwrap();
    doc.drag(&mut tool, (3, 0), RED).unwrap();
    doc.release(&mut tool, RED).unwrap();

    assert_eq!(pixel(&doc, 0, 0), GREEN);
    assert_eq!(pixel(&doc, 4, 2), GREEN);
    assert_eq!(pixel(&doc, 1, 0), WHITE);
    assert_eq!(pixel(&doc, 2, 0), [255, 128, 128, 255]);
    assert_eq!(pixel(&doc, 3, 0), RED);
    assert_eq!(pixel(&doc, 1, 2), CLEAR);

    assert!(doc.undo().is_some());
    assert_eq!(pixel(&doc, 1, 0), CLEAR);
    assert_eq!(pixel(&doc, 0, 0), GREEN);

    // Angle snapping with Shift snaps diagonal drag to 2:1 / 45° / axis.
    let mut snap_doc = document(4, 4);
    snap_doc.set_background_color(WHITE);
    snap_doc.set_modifiers(Modifiers {
        square_aspect: true,
        ..Modifiers::default()
    });
    snap_doc.press(&mut tool, (0, 0), BLACK).unwrap();
    snap_doc.drag(&mut tool, (3, 1), BLACK).unwrap();
    snap_doc.release(&mut tool, BLACK).unwrap();
    // Angle atan(1/3) ~ 18.4° falls in 2:1 snap -> endpoint snaps to (3, 1) (dx=3, dy=1), not (3, 0).
    assert_ne!(pixel(&snap_doc, 2, 0), pixel(&snap_doc, 2, 2));
    // With (4, 1) -> angle 14° < 18° snaps strictly horizontal to y = 0 so vertical pixels stay constant.
    let mut snap_horiz = document(5, 3);
    snap_horiz.set_background_color(WHITE);
    snap_horiz.set_modifiers(Modifiers {
        square_aspect: true,
        ..Modifiers::default()
    });
    snap_horiz.press(&mut tool, (0, 0), BLACK).unwrap();
    snap_horiz.drag(&mut tool, (4, 1), BLACK).unwrap();
    snap_horiz.release(&mut tool, BLACK).unwrap();
    assert_eq!(pixel(&snap_horiz, 2, 0), pixel(&snap_horiz, 2, 2));

    // Empty selection mask is a clean no-op and LockAlpha preserves destination alpha.
    let mut empty_mask_doc = document(4, 4);
    empty_mask_doc.set_background_color(WHITE);
    empty_mask_doc
        .select(SelectCommand::Set(Mask::from_spans(&[])))
        .unwrap();
    let mut lock_tool = Gradient::new(GradientOptions {
        ink: InkOptions {
            ink: InkType::LockAlpha,
            opacity: 255,
        },
        ..GradientOptions::default()
    });
    empty_mask_doc.press(&mut lock_tool, (0, 0), BLACK).unwrap();
    empty_mask_doc.drag(&mut lock_tool, (3, 0), BLACK).unwrap();
    empty_mask_doc.release(&mut lock_tool, BLACK).unwrap();
    assert_eq!(pixel(&empty_mask_doc, 1, 1), CLEAR);

    let mut lock_doc = document(3, 1);
    let lock_layer = lock_doc.layer().unwrap();
    lock_doc
        .session_mut()
        .paint(0, lock_layer, &[(0, 0), (1, 0)], [0, 0, 0, 128])
        .unwrap();
    lock_doc.set_background_color(WHITE);
    lock_doc.press(&mut lock_tool, (0, 0), RED).unwrap();
    lock_doc.drag(&mut lock_tool, (2, 0), RED).unwrap();
    lock_doc.release(&mut lock_tool, RED).unwrap();
    assert_eq!(pixel(&lock_doc, 0, 0)[3], 128);
    assert_eq!(pixel(&lock_doc, 2, 0), CLEAR);

    // Semi-transparent gradient composites over backdrop with Simple ink instead of erasing it.
    let mut alpha_doc = document(3, 1);
    let alayer = alpha_doc.layer().unwrap();
    alpha_doc
        .session_mut()
        .paint(0, alayer, &[(2, 0)], GREEN)
        .unwrap();
    alpha_doc.set_background_color(CLEAR);
    alpha_doc.press(&mut tool, (0, 0), RED).unwrap();
    alpha_doc.drag(&mut tool, (2, 0), RED).unwrap();
    alpha_doc.release(&mut tool, RED).unwrap();
    assert_eq!(pixel(&alpha_doc, 0, 0), RED);
    assert_eq!(pixel(&alpha_doc, 2, 0), GREEN);

    // Tilemap Draw Tiles refuses pixel gradients; Draw Pixels accepts them.
    let mut tile_sprite = Sprite::blank(4, 4, Depth::Rgba).unwrap();
    tile_sprite.set_grid(SpriteGrid::new(0, 0, 4, 4));
    let base = tile_sprite.layers()[0].id();
    tile_sprite
        .edit_image::<()>(0, base, |img| {
            img.set_pixel(0, 0, &BLACK);
            Ok(())
        })
        .unwrap();
    tile_sprite.convert_to_tilemap(base).unwrap();
    let mut tile_doc = Document::new(Project::new(tile_sprite));
    tile_doc.set_tilemap_mode(TilemapMode::Tiles);
    tile_doc.set_background_color(WHITE);
    tile_doc.press(&mut tool, (0, 0), RED).unwrap();
    assert!(tile_doc.drag(&mut tool, (3, 0), RED).is_err());

    // Reference layer refuses pixel painting via Gradient.
    let mut ref_sprite = Sprite::blank(4, 2, Depth::Rgba).unwrap();
    let ref_id = ref_sprite.add_reference_layer().unwrap();
    let mut ref_doc = Document::new(Project::new(ref_sprite));
    ref_doc.set_layer(ref_id);
    ref_doc.set_background_color(WHITE);
    ref_doc.press(&mut tool, (0, 0), RED).unwrap();
    assert!(ref_doc.drag(&mut tool, (3, 0), RED).is_err());

    // Grayscale and Indexed color modes work through InkOptions (`CopyColor` / `Simple`).
    let mut gray = Document::new(Project::new(Sprite::blank(3, 1, Depth::Grayscale).unwrap()));
    gray.set_background_color(WHITE);
    tool.set_ink(InkOptions {
        ink: InkType::CopyColor,
        opacity: 255,
    });
    gray.press(&mut tool, (0, 0), BLACK).unwrap();
    gray.drag(&mut tool, (2, 0), BLACK).unwrap();
    gray.release(&mut tool, BLACK).unwrap();
    let g_img = gray.sprite().image(0, gray.layer().unwrap()).unwrap();
    assert_eq!(g_img.pixel(0, 0), Some([0, 255].as_slice()));
    assert_eq!(g_img.pixel(1, 0), Some([128, 255].as_slice()));
    assert_eq!(g_img.pixel(2, 0), Some([255, 255].as_slice()));

    let mut idx_sprite = Sprite::blank(3, 1, Depth::Indexed).unwrap();
    idx_sprite.set_palette(
        0,
        [CLEAR, BLACK, [128, 128, 128, 255], WHITE]
            .into_iter()
            .map(|color| PaletteEntry { color, name: None })
            .collect(),
    );
    let mut idx = Document::new(Project::new(idx_sprite));
    idx.set_background_color(WHITE);
    idx.press(&mut tool, (0, 0), BLACK).unwrap();
    idx.drag(&mut tool, (2, 0), BLACK).unwrap();
    idx.release(&mut tool, BLACK).unwrap();
    let i_img = idx.sprite().image(0, idx.layer().unwrap()).unwrap();
    assert_eq!(i_img.pixel(0, 0), Some([1].as_slice()));
    assert_eq!(i_img.pixel(1, 0), Some([2].as_slice()));
    assert_eq!(i_img.pixel(2, 0), Some([3].as_slice()));

    // HSL shortest-arc wrap across 360° -> 0° (Magenta 300° -> Yellow 60° crosses Red 0°).
    let mut wrap_doc = document(3, 1);
    wrap_doc.set_background_color(YELLOW);
    let mut wrap_tool = Gradient::new(GradientOptions {
        space: GradientSpace::Hsl,
        ..GradientOptions::default()
    });
    wrap_doc.press(&mut wrap_tool, (0, 0), MAGENTA).unwrap();
    wrap_doc.drag(&mut wrap_tool, (2, 0), MAGENTA).unwrap();
    wrap_doc.release(&mut wrap_tool, MAGENTA).unwrap();
    assert_eq!(pixel(&wrap_doc, 1, 0), RED);

    // Tilemap Draw Pixels paints tiles on tilemap layers.
    tile_doc.set_tilemap_mode(TilemapMode::Pixels);
    let mut ttool = Gradient::default();
    tile_doc.press(&mut ttool, (0, 0), RED).unwrap();
    tile_doc.drag(&mut ttool, (3, 0), RED).unwrap();
    tile_doc.release(&mut ttool, RED).unwrap();
    let trendered = tile_doc.sprite().render(0, None, false).unwrap();
    assert_eq!(trendered.pixel(0, 0), Some(RED.as_slice()));
    assert_eq!(trendered.pixel(3, 0), Some(WHITE.as_slice()));

    // Partial opacity blends over backdrop.
    let mut op_doc = document(3, 1);
    let op_layer = op_doc.layer().unwrap();
    op_doc
        .session_mut()
        .paint(0, op_layer, &[(0, 0), (1, 0), (2, 0)], BLUE)
        .unwrap();
    op_doc.set_background_color(WHITE);
    let mut op_tool = Gradient::new(GradientOptions {
        ink: InkOptions {
            ink: InkType::AlphaCompositing,
            opacity: 128,
        },
        ..GradientOptions::default()
    });
    op_doc.press(&mut op_tool, (0, 0), RED).unwrap();
    op_doc.drag(&mut op_tool, (2, 0), RED).unwrap();
    op_doc.release(&mut op_tool, RED).unwrap();
    assert_eq!(pixel(&op_doc, 0, 0), [128, 0, 127, 255]);

    // Multi-frame CelRange replay applies gradient across selected frames with cels in one undo step.
    let mut range_sprite = Sprite::blank(3, 1, Depth::Rgba).unwrap();
    range_sprite.append_frame(100).unwrap();
    let rlayer = range_sprite.layers()[0].id();
    let mut rdoc = Document::new(Project::new(range_sprite));
    rdoc.session_mut()
        .paint(1, rlayer, &[(0, 0), (1, 0), (2, 0)], BLUE)
        .unwrap();
    rdoc.set_range(Some(pixelee_core::CelRange::of_frames([0, 1])));
    rdoc.set_background_color(WHITE);
    let mut rtool = Gradient::default();
    rdoc.press(&mut rtool, (0, 0), BLACK).unwrap();
    rdoc.drag(&mut rtool, (2, 0), BLACK).unwrap();
    rdoc.release(&mut rtool, BLACK).unwrap();
    let f0 = rdoc.sprite().render(0, Some(rlayer), false).unwrap();
    let f1 = rdoc.sprite().render(1, Some(rlayer), false).unwrap();
    assert_eq!(f0.pixel(1, 0), Some([128, 128, 128, 255].as_slice()));
    assert_eq!(f1.pixel(1, 0), Some([128, 128, 128, 255].as_slice()));
    assert!(rdoc.undo().is_some());
    let f1_undone = rdoc.sprite().render(1, Some(rlayer), false).unwrap();
    assert_eq!(f1_undone.pixel(1, 0), Some(BLUE.as_slice()));
}
