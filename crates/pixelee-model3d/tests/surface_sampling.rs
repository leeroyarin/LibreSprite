// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{Cel, CelData, Depth, Image, Layer, PaletteEntry, Rect, Rgba, Sprite};
use pixelee_model3d::{
    BOX_DIM_MAX, BOX_DIM_MIN, DRAWN_ALPHA, DepthTexel, FLAT_GRAY, Face, FaceSizes, SheetImage,
    SheetInputs, SurfaceSamples, box_dims, composite, decode_depth, depth_gray, depth_half_extent,
    depth_offset,
};

const R: Rgba = [255, 0, 0, 255];
const G: Rgba = [0, 255, 0, 255];
const BL: Rgba = [0, 0, 255, 255];
const W: Rgba = [255, 255, 255, 255];
const CLEAR: Rgba = [0; 4];
const FLAT: DepthTexel = DepthTexel::Gray(FLAT_GRAY);

/// Rects of 2 × 2 faces in the exact layout, and the canvas size.
fn layout(w: u32, h: u32) -> ([Rect; 6], (u16, u16)) {
    let layout = FaceSizes::uniform(w, h).layout();
    let sheet = layout.sheet_size();
    (
        Face::ALL.map(|f| layout.face_rect(f)),
        (sheet.w as u16, sheet.h as u16),
    )
}

/// A canvas-sized sheet with the given face pixels.
fn sheet(rects: &[Rect; 6], size: (u16, u16), pixels: &[(Face, i32, i32, Rgba)]) -> SheetImage {
    let mut image = Image::blank(size.0, size.1, Depth::Rgba, 0).unwrap();
    for &(face, u, v, px) in pixels {
        let r = rects[face.index()];
        image.set_pixel((r.x + u) as u16, (r.y + v) as u16, &px);
    }
    SheetImage::new(image, 0, 0).unwrap()
}

/// Every pixel of a 2 × 2 face.
fn whole(face: Face, px: Rgba) -> Vec<(Face, i32, i32, Rgba)> {
    (0..2)
        .flat_map(|v| (0..2).map(move |u| (face, u, v, px)))
        .collect()
}

/// The 2 × 2 pattern R G / Bl W.
fn pattern(face: Face) -> Vec<(Face, i32, i32, Rgba)> {
    vec![
        (face, 0, 0, R),
        (face, 1, 0, G),
        (face, 0, 1, BL),
        (face, 1, 1, W),
    ]
}

fn colors(samples: &SurfaceSamples, face: Face) -> [Rgba; 4] {
    [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(u, v)| samples.color(face, u, v))
}

#[test]
fn surface_sampling_follows_base_silhouette() {
    // Texture mixes over Base by its alpha, rounding down, keeping the Base alpha.
    let b = [200, 100, 50, 255];
    assert_eq!(
        composite(b, Some([0, 0, 255, 128]), true),
        [99, 49, 152, 255]
    );
    assert_eq!(
        composite(W, Some([0, 0, 0, 128]), true),
        [127, 127, 127, 255]
    );
    let faint = [120, 120, 120, 17];
    assert_eq!(
        composite(faint, Some([255, 0, 0, 128]), true),
        [187, 59, 59, 17]
    );
    // An opaque Texture takes over the colour and still keeps the Base alpha.
    assert_eq!(composite(faint, Some(R), true), [255, 0, 0, 17]);
    // Base alpha 16 clips everything; no Texture leaves Base; a transparent Texture too.
    assert_eq!(composite([120, 120, 120, 16], Some(R), true), CLEAR);
    assert_eq!(composite([120, 120, 120, 16], None, true), CLEAR);
    assert_eq!(composite(faint, None, true), faint);
    assert_eq!(
        composite([120, 120, 120, 200], Some([9, 9, 9, 0]), true),
        [120, 120, 120, 200]
    );
    // Texture outside Base is dropped.
    assert_eq!(composite(CLEAR, Some(R), true), CLEAR);
    // Without a Base layer, Texture as it is, with no clip; alpha 0 is all zero.
    assert_eq!(
        composite(CLEAR, Some([255, 0, 0, 200]), false),
        [255, 0, 0, 200]
    );
    assert_eq!(
        composite(CLEAR, Some([255, 0, 0, 16]), false),
        [255, 0, 0, 16]
    );
    assert_eq!(composite(CLEAR, Some([9, 9, 9, 0]), false), CLEAR);
    assert_eq!(composite(CLEAR, None, false), CLEAR);
    assert_eq!(composite(W, None, false), CLEAR);

    // Sampling a document: Base alpha 16 vs 17, Texture inside and outside Base.
    let (rects, size) = layout(2, 2);
    let base = sheet(
        &rects,
        size,
        &[
            (Face::Front, 0, 0, [200, 100, 50, 255]),
            (Face::Front, 1, 0, [120, 120, 120, 16]),
            (Face::Front, 0, 1, faint),
        ],
    );
    let texture = sheet(
        &rects,
        size,
        &[
            (Face::Front, 0, 0, [0, 0, 255, 128]),
            (Face::Front, 1, 0, R),
            (Face::Front, 1, 1, R),
            (Face::Top, 0, 0, R),
        ],
    );
    let inputs = SheetInputs {
        base_layer: true,
        base: Some(&base),
        texture: Some(&texture),
        depth: None,
    };
    let s = SurfaceSamples::sample(&inputs, &rects);
    assert!(s.base_layer());
    assert_eq!(
        colors(&s, Face::Front),
        [[99, 49, 152, 255], CLEAR, faint, CLEAR]
    );
    assert_eq!(s.face(Face::Front).base_alpha, [255, 16, 17, 0]);
    // Base defines solidity, whatever Texture holds.
    let solid: Vec<_> = [(0, 0), (1, 0), (0, 1), (1, 1)]
        .iter()
        .map(|&(u, v)| s.is_solid(Face::Front, u, v))
        .collect();
    assert_eq!(solid, [true, false, true, false]);
    // A face with Texture but no Base is not drawn.
    assert!(s.is_drawn(Face::Front));
    assert!(!s.is_drawn(Face::Top));
    assert_eq!(s.face(Face::Top).color, [CLEAR; 4]);

    // A Base layer with no cel clips everything.
    let no_cel = SheetInputs {
        base_layer: true,
        base: None,
        texture: Some(&texture),
        depth: None,
    };
    let s = SurfaceSamples::sample(&no_cel, &rects);
    assert!(Face::ALL.iter().all(|&f| !s.is_drawn(f)));
    assert!(!s.is_solid(Face::Front, 1, 1));
    // No Base layer: Texture shows unclipped and gives solidity.
    let no_base = SheetInputs {
        base_layer: false,
        ..no_cel
    };
    let s = SurfaceSamples::sample(&no_base, &rects);
    assert!(!s.base_layer());
    assert_eq!(s.color(Face::Front, 1, 1), R);
    assert!(s.is_solid(Face::Front, 1, 1));
    assert!(!s.is_solid(Face::Front, 0, 1));
    // No Texture layer: Base as it is.
    let base_only = SheetInputs {
        base_layer: true,
        base: Some(&base),
        texture: None,
        depth: None,
    };
    let s = SurfaceSamples::sample(&base_only, &rects);
    assert_eq!(
        colors(&s, Face::Front),
        [[200, 100, 50, 255], CLEAR, faint, CLEAR]
    );

    // Cel positions: each sheet is read at its own offset.
    let one = |px: Rgba, w: u16| {
        let mut image = Image::blank(w, 1, Depth::Rgba, 0).unwrap();
        for x in 0..w {
            image.set_pixel(x, 0, &px);
        }
        image
    };
    let front = rects[Face::Front.index()];
    let base = SheetImage::new(one(W, 1), front.x + 1, front.y + 1).unwrap();
    let texture = SheetImage::new(one([0, 0, 0, 128], 2), front.x, front.y + 1).unwrap();
    assert_eq!(base.pixel(front.x + 1, front.y + 1), W);
    assert_eq!(base.pixel(front.x, front.y + 1), CLEAR);
    assert_eq!(base.pixel(front.x + 1, front.y), CLEAR);
    let s = SurfaceSamples::sample(
        &SheetInputs {
            base_layer: true,
            base: Some(&base),
            texture: Some(&texture),
            depth: None,
        },
        &rects,
    );
    assert_eq!(
        colors(&s, Face::Front),
        [CLEAR, CLEAR, CLEAR, [127, 127, 127, 255]]
    );
    assert_eq!(DRAWN_ALPHA, 16);
}

#[test]
fn empty_face_mirrors_only_its_opposite() {
    let (rects, size) = layout(2, 2);
    let sample = |pixels: Vec<(Face, i32, i32, Rgba)>| {
        let base = sheet(&rects, size, &pixels);
        SurfaceSamples::sample(
            &SheetInputs {
                base_layer: true,
                base: Some(&base),
                texture: None,
                depth: None,
            },
            &rects,
        )
    };
    // Top and Down flip v; Front and Back, Right and Left flip u.
    for (full, empty, expected) in [
        (Face::Top, Face::Down, [BL, W, R, G]),
        (Face::Down, Face::Top, [BL, W, R, G]),
        (Face::Front, Face::Back, [G, R, W, BL]),
        (Face::Back, Face::Front, [G, R, W, BL]),
        (Face::Right, Face::Left, [G, R, W, BL]),
        (Face::Left, Face::Right, [G, R, W, BL]),
    ] {
        let s = sample(pattern(full));
        assert_eq!(s.source_face(empty), full);
        assert_eq!(s.source_face(full), full);
        assert_eq!(colors(&s, empty), expected);
        assert_eq!(colors(&s, full), [R, G, BL, W]);
        // Only colour is mirrored: with a Base layer the empty face stays hollow, and its
        // depth is its own.
        assert!(!s.is_solid(empty, 0, 0));
        assert_eq!(s.depth(empty, 0, 0), FLAT);
        // Clamped coordinates.
        assert_eq!(s.color(empty, -1, 5), s.color(empty, 0, 1));
        assert_eq!(s.color(full, 9, -3), s.color(full, 1, 0));
    }
    // Both populated: each shows itself.
    let mut both = pattern(Face::Top);
    both.extend(whole(Face::Down, G));
    let s = sample(both);
    assert_eq!(colors(&s, Face::Down), [G; 4]);
    assert_eq!(colors(&s, Face::Top), [R, G, BL, W]);
    // Never another face: Front and Back empty with Top drawn stay empty; both empty too.
    let s = sample(pattern(Face::Top));
    assert_eq!(s.source_face(Face::Front), Face::Front);
    assert_eq!(colors(&s, Face::Front), [CLEAR; 4]);
    assert_eq!(colors(&s, Face::Right), [CLEAR; 4]);

    // Different sizes map by texel centre: Top 4 × 2, Down 2 × 1.
    let mut rects2 = rects;
    rects2[Face::Top.index()] = Rect {
        x: 0,
        y: 0,
        w: 4,
        h: 2,
    };
    rects2[Face::Down.index()] = Rect {
        x: 0,
        y: 2,
        w: 2,
        h: 1,
    };
    let mut image = Image::blank(8, 4, Depth::Rgba, 0).unwrap();
    for v in 0..2u16 {
        for u in 0..4u16 {
            image.set_pixel(u, v, &[(u * 60) as u8, (v * 100) as u8, 0, 255]);
        }
    }
    let base = SheetImage::new(image, 0, 0).unwrap();
    let s = SurfaceSamples::sample(
        &SheetInputs {
            base_layer: true,
            base: Some(&base),
            texture: None,
            depth: None,
        },
        &rects2,
    );
    assert_eq!(s.color(Face::Down, 0, 0), [60, 100, 0, 255]);
    assert_eq!(s.color(Face::Down, 1, 0), [180, 100, 0, 255]);
    // Out-of-face positions are clamped before mapping.
    assert_eq!(s.color(Face::Down, 0, 3), [60, 100, 0, 255]);
    assert_eq!(s.color(Face::Down, -4, -1), [60, 100, 0, 255]);
    // Right and Left of different sizes: Left 3 wide shows Right 2 wide.
    let mut rects3 = rects;
    rects3[Face::Left.index()] = Rect {
        w: 3,
        ..rects[Face::Left.index()]
    };
    let mut image = Image::blank(size.0 + 1, size.1, Depth::Rgba, 0).unwrap();
    let right = rects[Face::Right.index()];
    image.set_pixel(right.x as u16, right.y as u16, &R);
    image.set_pixel(right.x as u16 + 1, right.y as u16, &G);
    let base = SheetImage::new(image, 0, 0).unwrap();
    let s = SurfaceSamples::sample(
        &SheetInputs {
            base_layer: true,
            base: Some(&base),
            texture: None,
            depth: None,
        },
        &rects3,
    );
    let row: Vec<_> = (0..3).map(|u| s.color(Face::Left, u, 0)).collect();
    assert_eq!(row, [G, G, R]);

    // Without a Base layer, a face of faint Texture counts as empty and its solidity follows
    // the mirrored colour.
    let mut pixels = whole(Face::Front, [1, 2, 3, 16]);
    pixels.extend(pattern(Face::Back));
    let texture = sheet(&rects, size, &pixels);
    let s = SurfaceSamples::sample(
        &SheetInputs {
            base_layer: false,
            base: None,
            texture: Some(&texture),
            depth: None,
        },
        &rects,
    );
    assert!(!s.is_drawn(Face::Front));
    assert_eq!(s.source_face(Face::Front), Face::Back);
    assert_eq!(colors(&s, Face::Front), [G, R, W, BL]);
    assert!(s.is_solid(Face::Front, 0, 0));
    assert_eq!(s.face(Face::Front).color[0], [1, 2, 3, 16]);
}

#[test]
fn surface_depth_distinguishes_flat_and_holes() {
    // Decoding single pixels.
    assert_eq!(decode_depth([128, 128, 128, 255]), DepthTexel::Gray(128));
    assert_eq!(decode_depth([0, 0, 0, 255]), DepthTexel::Gray(0));
    assert_eq!(decode_depth([255, 255, 255, 255]), DepthTexel::Gray(255));
    assert_eq!(decode_depth([200, 200, 200, 16]), DepthTexel::Hole);
    assert_eq!(decode_depth([200, 200, 200, 17]), DepthTexel::Gray(200));
    assert_eq!(decode_depth([0, 0, 0, 0]), DepthTexel::Hole);
    assert_eq!(decode_depth(R), DepthTexel::Gray(76));
    assert_eq!(depth_gray([0, 255, 0]), 150);
    assert_eq!(depth_gray([0, 0, 255]), 29);
    // Integer luma rounds halves up: 0.299 * 0 + 0.587 * 0 + 0.114 * 25 = 2.85 -> 3, and
    // 114 * 5 = 570 -> 0.57 -> 1, 114 * 4 = 456 -> 0.456 -> 0.
    assert_eq!(depth_gray([0, 0, 25]), 3);
    assert_eq!(depth_gray([0, 0, 5]), 1);
    assert_eq!(depth_gray([0, 0, 4]), 0);
    // 0.299 * 5 + 0.587 * 0 + 0.114 * 0 = 1.495 -> 1; with 0.5 more it would be 2 only above.
    assert_eq!(depth_gray([5, 0, 0]), 1);
    assert_eq!(depth_gray([255, 255, 255]), 255);
    // An exact tie, 0.114 * 250 = 28.5, rounds up.
    assert_eq!(depth_gray([0, 0, 250]), 29);

    // Offsets: outward above 128, inward below, rounding halves away from zero.
    assert_eq!(depth_offset(0, 12), -12);
    assert_eq!(depth_offset(0, 4), -4);
    assert_eq!(depth_offset(128, 12), 0);
    assert_eq!(depth_offset(255, 12), 12);
    assert_eq!(depth_offset(255, 64), 64);
    assert_eq!(depth_offset(255, 4), 4);
    assert_eq!(depth_offset(144, 4), 1);
    assert_eq!(depth_offset(112, 4), -1);
    assert_eq!(depth_offset(129, 12), 0);
    assert_eq!(depth_offset(192, 12), 6);
    assert_eq!(depth_offset(18, 12), -10);

    // D: half the box side along the normal; box sides from four faces, clamped to 8..128.
    assert_eq!((BOX_DIM_MIN, BOX_DIM_MAX), (8, 128));
    let cube = FaceSizes::uniform(24, 24);
    assert_eq!(box_dims(&cube), [24, 24, 24]);
    for face in Face::ALL {
        assert_eq!(depth_half_extent(face, &cube), 12);
    }
    assert_eq!(box_dims(&FaceSizes::uniform(5, 5)), [8, 8, 8]);
    assert_eq!(depth_half_extent(Face::Front, &FaceSizes::uniform(5, 5)), 4);
    let mut sizes = FaceSizes::uniform(20, 20);
    sizes.set(Face::Front, 300, 20);
    assert_eq!(box_dims(&sizes), [128, 20, 20]);
    assert_eq!(depth_half_extent(Face::Right, &sizes), 64);
    assert_eq!(depth_half_extent(Face::Left, &sizes), 64);
    assert_eq!(depth_half_extent(Face::Top, &sizes), 10);
    // Each box side takes the largest of its four faces.
    for (face, wide, dims) in [
        (Face::Back, true, [40, 20, 20]),
        (Face::Top, true, [40, 20, 20]),
        (Face::Down, true, [40, 20, 20]),
        (Face::Back, false, [20, 40, 20]),
        (Face::Left, false, [20, 40, 20]),
        (Face::Right, false, [20, 40, 20]),
        (Face::Left, true, [20, 20, 40]),
        (Face::Right, true, [20, 20, 40]),
        (Face::Top, false, [20, 20, 40]),
        (Face::Down, false, [20, 20, 40]),
    ] {
        let mut sizes = FaceSizes::uniform(20, 20);
        if wide {
            sizes.set(face, 40, 20);
        } else {
            sizes.set(face, 20, 40);
        }
        assert_eq!(box_dims(&sizes), dims, "{face:?} {wide}");
    }
    let mut sizes = FaceSizes::uniform(20, 20);
    sizes.set(Face::Front, 20, 30);
    sizes.set(Face::Right, 50, 20);
    assert_eq!(depth_half_extent(Face::Top, &sizes), 15);
    assert_eq!(depth_half_extent(Face::Front, &sizes), 25);

    // Sampled documents.
    let (rects, size) = layout(2, 2);
    let base = sheet(&rects, size, &[]);
    let depth = sheet(
        &rects,
        size,
        &[
            (Face::Front, 0, 0, [128, 128, 128, 255]),
            (Face::Front, 0, 1, [0, 0, 0, 255]),
            (Face::Front, 1, 1, [255, 255, 255, 17]),
            (Face::Front, 1, 0, [200, 200, 200, 16]),
            (Face::Back, 0, 0, [9, 9, 9, 16]),
        ],
    );
    let inputs = SheetInputs {
        base_layer: true,
        base: Some(&base),
        texture: None,
        depth: Some(&depth),
    };
    let s = SurfaceSamples::sample(&inputs, &rects);
    assert!(s.depth_present());
    assert_eq!(
        s.face(Face::Front).depth,
        [
            DepthTexel::Gray(128),
            DepthTexel::Hole,
            DepthTexel::Gray(0),
            DepthTexel::Gray(255)
        ]
    );
    // A face with no depth pixel above alpha 16 is flat, not holes.
    assert_eq!(s.face(Face::Back).depth, [FLAT; 4]);
    assert_eq!(s.face(Face::Top).depth, [FLAT; 4]);
    assert_eq!(s.depth(Face::Front, 5, -2), DepthTexel::Hole);
    assert_eq!(s.depth(Face::Front, 0, 7), DepthTexel::Gray(0));
    // Absent depth: flat everywhere.
    let s = SurfaceSamples::sample(
        &SheetInputs {
            depth: None,
            ..inputs
        },
        &rects,
    );
    assert!(!s.depth_present());
    for face in Face::ALL {
        assert_eq!(s.face(face).depth, [FLAT; 4]);
    }
    // A depth cel at an offset is read where it is.
    let mut one = Image::blank(1, 1, Depth::Rgba, 0).unwrap();
    one.set_pixel(0, 0, &[64, 64, 64, 255]);
    let front = rects[Face::Front.index()];
    let moved = SheetImage::new(one, front.x + 1, front.y).unwrap();
    let s = SurfaceSamples::sample(
        &SheetInputs {
            depth: Some(&moved),
            ..inputs
        },
        &rects,
    );
    assert_eq!(
        s.face(Face::Front).depth,
        [
            DepthTexel::Hole,
            DepthTexel::Gray(64),
            DepthTexel::Hole,
            DepthTexel::Hole
        ]
    );
    // D from the sampled sizes.
    let (rects, size) = layout(24, 24);
    let base = sheet(&rects, size, &[]);
    let s = SurfaceSamples::sample(
        &SheetInputs {
            base_layer: true,
            base: Some(&base),
            texture: None,
            depth: None,
        },
        &rects,
    );
    assert_eq!(s.half_extent(Face::Front), 12);
    assert_eq!(s.sizes(), FaceSizes::uniform(24, 24));
    // Face sides are clamped to 1.
    let mut flat = rects;
    flat[Face::Top.index()].w = 0;
    let s = SurfaceSamples::sample(
        &SheetInputs {
            base_layer: true,
            base: Some(&base),
            texture: None,
            depth: None,
        },
        &flat,
    );
    assert_eq!((s.face(Face::Top).w, s.face(Face::Top).h), (1, 24));
}

#[test]
fn surface_sheets_read_cels_in_any_colour_mode() {
    // RGBA cels, at their position, following links.
    let mut sprite = Sprite::empty(4, 2, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.append_frame(100).unwrap();
    let layer = sprite.add_layer(Layer::image("Surface_Base"), 0).unwrap();
    let mut image = Image::blank(2, 1, Depth::Rgba, 0).unwrap();
    image.set_pixel(1, 0, &R);
    let cel = Cel {
        x: 1,
        y: 1,
        ..Cel::image(image)
    };
    sprite.set_cel(0, layer, cel).unwrap();
    let linked = Cel {
        data: CelData::Link(0),
        ..Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap())
    };
    sprite.set_cel(1, layer, linked).unwrap();
    for frame in [0, 1] {
        let sheet = SheetImage::from_cel(&sprite, layer, frame).unwrap();
        assert_eq!(sheet.pixel(2, 1), R);
        assert_eq!(sheet.pixel(1, 1), CLEAR);
        assert_eq!(sheet.pixel(2, 0), CLEAR);
        let depth = SheetImage::depth_from_cel(&sprite, layer, frame).unwrap();
        assert_eq!(depth, sheet);
    }
    assert!(SheetImage::from_cel(&sprite, layer, 2).is_none());
    assert!(SheetImage::depth_from_cel(&sprite, layer, 2).is_none());

    // Grayscale becomes (v, v, v, a); not usable as depth.
    let mut gray = Sprite::empty(2, 1, Depth::Grayscale).unwrap();
    gray.append_frame(100).unwrap();
    let layer = gray.add_layer(Layer::image("Surface_Base"), 0).unwrap();
    let mut image = Image::blank(2, 1, Depth::Grayscale, 0).unwrap();
    image.set_pixel(0, 0, &[90, 200]);
    gray.set_cel(0, layer, Cel::image(image.clone())).unwrap();
    let sheet = SheetImage::from_cel(&gray, layer, 0).unwrap();
    assert_eq!(sheet.pixel(0, 0), [90, 90, 90, 200]);
    assert_eq!(sheet.pixel(1, 0), CLEAR);
    assert!(SheetImage::depth_from_cel(&gray, layer, 0).is_none());
    assert!(SheetImage::new(image, 0, 0).is_none());

    // Indexed takes the frame's palette; the transparent index is transparent.
    let mut indexed = Sprite::empty(3, 1, Depth::Indexed).unwrap();
    indexed.append_frame(100).unwrap();
    indexed.transparent = 2;
    let entry = |color| PaletteEntry { color, name: None };
    indexed.set_palette(0, vec![entry(R), entry([1, 2, 3, 128]), entry(G)]);
    let layer = indexed.add_layer(Layer::image("Surface_Base"), 0).unwrap();
    let mut image = Image::blank(3, 1, Depth::Indexed, 0).unwrap();
    image.set_pixel(1, 0, &[1]);
    image.set_pixel(2, 0, &[2]);
    indexed.set_cel(0, layer, Cel::image(image)).unwrap();
    let sheet = SheetImage::from_cel(&indexed, layer, 0).unwrap();
    let row: Vec<_> = (0..3).map(|x| sheet.pixel(x, 0)).collect();
    assert_eq!(row, [R, [1, 2, 3, 128], CLEAR]);
    // Each frame reads its own palette.
    indexed.append_frame(100).unwrap();
    indexed
        .palettes
        .insert(1, vec![entry(G), entry(BL), entry(R)]);
    let mut image = Image::blank(3, 1, Depth::Indexed, 0).unwrap();
    image.set_pixel(1, 0, &[1]);
    indexed.set_cel(1, layer, Cel::image(image)).unwrap();
    let sheet = SheetImage::from_cel(&indexed, layer, 1).unwrap();
    let row: Vec<_> = (0..3).map(|x| sheet.pixel(x, 0)).collect();
    assert_eq!(row, [G, BL, G]);
    // An index past the palette is transparent.
    indexed.set_palette(0, vec![entry(R)]);
    let sheet = SheetImage::from_cel(&indexed, layer, 0).unwrap();
    assert_eq!(sheet.pixel(1, 0), CLEAR);
}
