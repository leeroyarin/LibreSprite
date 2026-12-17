// SPDX-License-Identifier: GPL-2.0-only

use std::sync::Arc;

use pixelee_core::{Depth, Image, Rgba};
use pixelee_model3d::{
    ColumnLinks, Face, FaceSizes, LinkedSamples, PIVOT_CENTER, Pivot, SheetImage, SheetInputs,
    SurfaceSamples, VOLUME_CACHE_SIZE, Volume, VolumeCache, carve, column_of, is_upper, volume_key,
};

const W: Rgba = [255, 255, 255, 255];
const CLEAR: Rgba = [0; 4];
const UNLINKED: ColumnLinks = [false; 3];

type Px = (Face, i32, i32, Rgba);

fn gray(g: u8) -> Rgba {
    [g, g, g, 255]
}

/// Every pixel of the faces, in `px`.
fn every(sizes: &FaceSizes, faces: &[Face], px: Rgba) -> Vec<Px> {
    let mut out = Vec::new();
    for &face in faces {
        let s = sizes.get(face);
        for v in 0..s.h as i32 {
            for u in 0..s.w as i32 {
                out.push((face, u, v, px));
            }
        }
    }
    out
}

/// `pixels` with the listed texels replaced (later entries win).
fn with(mut pixels: Vec<Px>, changes: &[Px]) -> Vec<Px> {
    pixels.extend_from_slice(changes);
    pixels
}

/// Samples of sheets in the exact layout for `sizes`.
fn build(
    sizes: &FaceSizes,
    base_layer: bool,
    base: &[Px],
    texture: &[Px],
    depth: Option<&[Px]>,
) -> SurfaceSamples {
    let layout = sizes.layout();
    let rects = Face::ALL.map(|f| layout.face_rect(f));
    let size = layout.sheet_size();
    let sheet = |pixels: &[Px]| {
        let mut image = Image::blank(size.w as u16, size.h as u16, Depth::Rgba, 0).unwrap();
        for &(face, u, v, px) in pixels {
            let r = rects[face.index()];
            image.set_pixel((r.x + u) as u16, (r.y + v) as u16, &px);
        }
        SheetImage::new(image, 0, 0).unwrap()
    };
    let (base, texture) = (sheet(base), sheet(texture));
    let depth = depth.map(sheet);
    let inputs = SheetInputs {
        base_layer,
        base: Some(&base),
        texture: Some(&texture),
        depth: depth.as_ref(),
    };
    SurfaceSamples::sample(&inputs, &rects)
}

/// Texture-only samples.
fn painted(sizes: &FaceSizes, texture: &[Px]) -> SurfaceSamples {
    build(sizes, false, &[], texture, None)
}

fn volume(samples: &SurfaceSamples, links: ColumnLinks, pivot: Pivot) -> Volume {
    carve(&LinkedSamples::new(samples, links), pivot)
}

/// The voxels along `axis` through the other two coordinates, as solid flags.
fn line(vol: &Volume, axis: usize, a: i64, b: i64) -> Vec<bool> {
    (0..i64::from(vol.size()[axis]))
        .map(|t| match axis {
            0 => vol.is_solid(t, a, b),
            1 => vol.is_solid(a, t, b),
            _ => vol.is_solid(a, b, t),
        })
        .collect()
}

/// Indices of the solid voxels in a line.
fn solid_at(line: &[bool]) -> Vec<usize> {
    (0..line.len()).filter(|&i| line[i]).collect()
}

const ALL_FACES: [Face; 6] = Face::ALL;

#[test]
fn active_pairs_choose_cube_or_slab() {
    let cube = FaceSizes::uniform(8, 8);

    // No face drawn: a solid cube, with or without a Base layer.
    for samples in [
        painted(&cube, &[]),
        build(&cube, true, &[], &every(&cube, &ALL_FACES, W), None),
    ] {
        let vol = volume(&samples, UNLINKED, PIVOT_CENTER);
        assert_eq!(vol.size(), [8, 8, 8]);
        assert_eq!(vol.box_dims(), [8, 8, 8]);
        assert_eq!(vol.pad(), [0, 0, 0]);
        assert_eq!(vol.solid_count(), 512);
    }

    // One pair: a 3-voxel slab around the pivot on that pair's axis, either face drawing it.
    for (face, axis) in [
        (Face::Top, 1),
        (Face::Down, 1),
        (Face::Front, 2),
        (Face::Back, 2),
        (Face::Right, 0),
        (Face::Left, 0),
    ] {
        let samples = painted(&cube, &every(&cube, &[face], W));
        for (percent, slab) in [
            (50, [2, 3, 4].as_slice()),
            (10, &[0, 1]),
            (0, &[0, 1]),
            (90, &[5, 6, 7]),
            (100, &[6, 7]),
            (-20, &[0, 1]),
            (150, &[6, 7]),
        ] {
            let mut pivot = PIVOT_CENTER;
            pivot[axis] = percent;
            let vol = volume(&samples, UNLINKED, pivot);
            assert_eq!(vol.solid_count(), slab.len() * 64, "{face:?} {percent}");
            for a in 0..8 {
                for b in 0..8 {
                    let l = line(&vol, axis, a, b);
                    assert_eq!(solid_at(&l), slab, "{face:?} {percent} {a} {b}");
                }
            }
        }
    }

    // The slab keeps the face's silhouette: Top drawn only at u = 0 keeps x = 0.
    let top_edge: Vec<Px> = (0..8).map(|v| (Face::Top, 0, v, W)).collect();
    let vol = volume(&painted(&cube, &top_edge), UNLINKED, PIVOT_CENTER);
    assert_eq!(vol.solid_count(), 24);
    for z in 0..8 {
        assert_eq!(solid_at(&line(&vol, 1, 0, z)), [2, 3, 4]);
        assert!(line(&vol, 1, 1, z).iter().all(|s| !s));
    }

    // Two active pairs: no slab.
    let two = painted(&cube, &every(&cube, &[Face::Top, Face::Front], W));
    assert_eq!(volume(&two, UNLINKED, [0, 0, 0]).solid_count(), 512);
}

#[test]
fn linked_and_base_first_faces_preserve_holes() {
    let cube = FaceSizes::uniform(8, 8);
    // Top and Right are full throughout so that Front/Back is never the only pair.
    let top = every(&cube, &[Face::Top, Face::Right], W);
    let front_hole = with(
        every(&cube, &[Face::Front], W),
        &[(Face::Front, 1, 3, CLEAR)],
    );
    let back = every(&cube, &[Face::Back], W);
    // Back u runs the other way: Back u = 6 is the column x = 1.
    let back_hole = with(back.clone(), &[(Face::Back, 6, 3, CLEAR)]);
    let hollow = |vol: &Volume, x: i64, y: i64| line(vol, 2, x, y).iter().all(|s| !s);
    let full = |vol: &Volume, x: i64, y: i64| line(vol, 2, x, y).iter().all(|&s| s);
    let texture = |parts: &[&[Px]]| painted(&cube, &parts.concat());

    // An empty second face: the first face's hole goes through.
    let vol = volume(&texture(&[&top, &front_hole]), UNLINKED, PIVOT_CENTER);
    assert_eq!(vol.solid_count(), 504);
    assert!(hollow(&vol, 1, 3));

    // Unlinked: the second face is joined in, filling the hole.
    let both = texture(&[&top, &front_hole, &back]);
    assert_eq!(volume(&both, UNLINKED, PIVOT_CENTER).solid_count(), 512);

    // Linked: the second face is the first mirrored, its own paint unused, so the hole stays and
    // no mirrored voxel appears.
    for links in [[false, true, false], [true, true, true]] {
        let vol = volume(&both, links, PIVOT_CENTER);
        assert_eq!(vol.solid_count(), 504, "{links:?}");
        assert!(hollow(&vol, 1, 3));
        assert!(full(&vol, 6, 3));
    }
    let linked = LinkedSamples::new(&both, [false, true, false]);
    assert_eq!(linked.color(Face::Back, 6, 3), CLEAR);
    assert_eq!(linked.color(Face::Back, 1, 3), W);
    assert!(!linked.is_solid(Face::Back, 6, 3));

    // Unlinked union is mirrored: holes in the same column stay, others fill.
    let back_two = with(back_hole.clone(), &[(Face::Back, 0, 0, CLEAR)]);
    let vol = volume(
        &texture(&[&top, &front_hole, &back_two]),
        UNLINKED,
        PIVOT_CENTER,
    );
    assert_eq!(vol.solid_count(), 504);
    assert!(hollow(&vol, 1, 3));
    assert!(full(&vol, 7, 0));

    // Only the second face drawn: it alone cuts, mirrored.
    let vol = volume(&texture(&[&top, &back_hole]), UNLINKED, PIVOT_CENTER);
    assert_eq!(vol.solid_count(), 504);
    assert!(hollow(&vol, 1, 3));
    assert!(full(&vol, 6, 3));

    // Linked with only the second face drawn: the copy of the empty first face leaves the pair
    // inactive.
    let only_back = texture(&[&top, &back_hole]);
    assert_eq!(
        volume(&only_back, [false, true, false], PIVOT_CENTER).solid_count(),
        512
    );
    assert!(!LinkedSamples::new(&only_back, [false, true, false]).is_drawn(Face::Back));

    // Base first: with a Base layer and Base on the first face, the second face is not joined.
    let base = [top.as_slice(), &front_hole, &back].concat();
    let with_base = build(&cube, true, &base, &[], None);
    let vol = volume(&with_base, UNLINKED, PIVOT_CENTER);
    assert_eq!(vol.solid_count(), 504);
    assert!(hollow(&vol, 1, 3));
    // Texture outside Base does not fill it either.
    let over = build(&cube, true, &base, &[(Face::Front, 1, 3, W)], None);
    assert_eq!(volume(&over, UNLINKED, PIVOT_CENTER).solid_count(), 504);
    // With a Base layer but no Base on the first face, the second face alone cuts.
    let base_back = build(
        &cube,
        true,
        &[top.as_slice(), &back_hole].concat(),
        &[],
        None,
    );
    let vol = volume(&base_back, UNLINKED, PIVOT_CENTER);
    assert_eq!(vol.solid_count(), 504);
    assert!(hollow(&vol, 1, 3));
    let base_full_back = build(&cube, true, &[top.as_slice(), &back].concat(), &[], None);
    assert_eq!(
        volume(&base_full_back, UNLINKED, PIVOT_CENTER).solid_count(),
        512
    );
    // Linked with a Base layer: the mirrored Base alpha.
    let linked = LinkedSamples::new(&with_base, [false, true, false]);
    assert!(!linked.is_solid(Face::Back, 6, 3));
    assert!(linked.is_solid(Face::Back, 1, 3));
    assert_eq!(
        volume(&with_base, [false, true, false], PIVOT_CENTER).solid_count(),
        504
    );

    // The same holds for the other columns. Top/Down flips v; Right/Left flips u.
    let front = every(&cube, &[Face::Front], W);
    let top_hole = with(top.clone(), &[(Face::Top, 2, 5, CLEAR)]);
    let down = every(&cube, &[Face::Down], W);
    let down_hole = with(down.clone(), &[(Face::Down, 2, 2, CLEAR)]);
    let column = |vol: &Volume, x: i64, z: i64| line(vol, 1, x, z).iter().all(|s| !s);
    let vol = volume(&texture(&[&front, &top_hole]), UNLINKED, PIVOT_CENTER);
    assert!(column(&vol, 2, 5));
    assert_eq!(
        volume(
            &texture(&[&front, &top_hole, &down]),
            UNLINKED,
            PIVOT_CENTER
        )
        .solid_count(),
        512
    );
    let vol = volume(
        &texture(&[&front, &top_hole, &down]),
        [true, false, false],
        PIVOT_CENTER,
    );
    assert!(column(&vol, 2, 5));
    assert_eq!(vol.solid_count(), 504);
    let vol = volume(&texture(&[&front, &down_hole]), UNLINKED, PIVOT_CENTER);
    assert!(column(&vol, 2, 5));
    assert_eq!(vol.solid_count(), 504);

    let right_hole = with(
        every(&cube, &[Face::Right], W),
        &[(Face::Right, 1, 4, CLEAR)],
    );
    let left = every(&cube, &[Face::Left], W);
    let left_hole = with(left.clone(), &[(Face::Left, 6, 4, CLEAR)]);
    // Right u = 1 is z = 6, and so is Left u = 6.
    let across = |vol: &Volume, y: i64, z: i64| (0..8).all(|x| !vol.is_solid(x, y, z));
    let vol = volume(&texture(&[&front, &right_hole]), UNLINKED, PIVOT_CENTER);
    assert!(across(&vol, 4, 6));
    assert_eq!(
        volume(
            &texture(&[&front, &right_hole, &left]),
            UNLINKED,
            PIVOT_CENTER
        )
        .solid_count(),
        512
    );
    let vol = volume(
        &texture(&[&front, &right_hole, &left]),
        [false, false, true],
        PIVOT_CENTER,
    );
    assert!(across(&vol, 4, 6));
    let vol = volume(&texture(&[&front, &left_hole]), UNLINKED, PIVOT_CENTER);
    assert!(across(&vol, 4, 6));
    assert_eq!(vol.solid_count(), 504);
}

#[test]
fn depth_sculpt_clips_or_pads_volume() {
    let cube = FaceSizes::uniform(8, 8);
    let solid = every(&cube, &ALL_FACES, W);
    let front_flat = every(&cube, &[Face::Front], gray(128));
    let sculpt = |depth: &[Px]| {
        volume(
            &build(&cube, false, &[], &solid, Some(depth)),
            UNLINKED,
            PIVOT_CENTER,
        )
    };
    let front_at = |g: Rgba| sculpt(&with(front_flat.clone(), &[(Face::Front, 2, 3, g)]));

    // A Depth sheet with nothing on it, or 128, changes nothing.
    for depth in [
        vec![],
        front_flat.clone(),
        every(&cube, &ALL_FACES, gray(128)),
    ] {
        let vol = sculpt(&depth);
        assert_eq!(vol.size(), [8, 8, 8]);
        assert_eq!(vol.solid_count(), 512);
    }

    // Darker carves inward from the face: 64 is 2 of D = 4, black reaches the centre.
    let vol = front_at(gray(64));
    assert_eq!(vol.solid_count(), 510);
    assert_eq!(solid_at(&line(&vol, 2, 2, 3)), (0..6).collect::<Vec<_>>());
    let vol = front_at(gray(0));
    assert_eq!(vol.solid_count(), 508);
    assert_eq!(solid_at(&line(&vol, 2, 2, 3)), [0, 1, 2, 3]);
    // Colour depth reads as its grey (29 here), not its red channel.
    assert!(front_at([0, 0, 255, 255]) == front_at(gray(29)));
    assert!(front_at([0, 0, 255, 255]) != front_at(gray(0)));

    // Transparent is a hole through the volume.
    let vol = front_at(CLEAR);
    assert_eq!(vol.solid_count(), 504);
    assert!(line(&vol, 2, 2, 3).iter().all(|s| !s));
    let vol = front_at([90, 90, 90, 16]);
    assert_eq!(vol.solid_count(), 504);

    // Lighter grows outward and pads the grid on both sides of that axis.
    let vol = front_at(gray(255));
    assert_eq!(vol.size(), [8, 8, 16]);
    assert_eq!(vol.box_dims(), [8, 8, 8]);
    assert_eq!(vol.pad(), [0, 0, 4]);
    assert_eq!(vol.solid_count(), 516);
    assert_eq!(solid_at(&line(&vol, 2, 2, 3)), (4..16).collect::<Vec<_>>());
    assert_eq!(solid_at(&line(&vol, 2, 0, 0)), (4..12).collect::<Vec<_>>());

    // Offsets round halves away from zero.
    let vol = front_at(gray(144));
    assert_eq!((vol.size(), vol.solid_count()), ([8, 8, 10], 513));
    assert_eq!(solid_at(&line(&vol, 2, 2, 3)), (1..10).collect::<Vec<_>>());
    assert_eq!(front_at(gray(143)).solid_count(), 512);
    let vol = front_at(gray(112));
    assert_eq!(vol.solid_count(), 511);
    assert_eq!(solid_at(&line(&vol, 2, 2, 3)), (0..7).collect::<Vec<_>>());
    assert_eq!(front_at(gray(113)).solid_count(), 512);

    // Back is the low side of z: Back u = 5 is x = 2.
    let back = |g: u8| {
        with(
            every(&cube, &[Face::Back], gray(128)),
            &[(Face::Back, 5, 3, gray(g))],
        )
    };
    let vol = sculpt(&back(255));
    assert_eq!(vol.size(), [8, 8, 16]);
    assert_eq!(solid_at(&line(&vol, 2, 2, 3)), (0..12).collect::<Vec<_>>());
    let vol = sculpt(&back(0));
    assert_eq!(solid_at(&line(&vol, 2, 2, 3)), [4, 5, 6, 7]);
    // Both sides grow.
    let vol = sculpt(
        &[
            back(255),
            with(front_flat.clone(), &[(Face::Front, 2, 3, gray(255))]),
        ]
        .concat(),
    );
    assert_eq!(solid_at(&line(&vol, 2, 2, 3)), (0..16).collect::<Vec<_>>());
    assert_eq!(vol.solid_count(), 520);
    // The deeper of two growths sets the padding.
    let vol = sculpt(
        &[
            back(144),
            with(front_flat.clone(), &[(Face::Front, 2, 3, gray(255))]),
        ]
        .concat(),
    );
    assert_eq!(vol.size(), [8, 8, 16]);

    // Top is the low side of y; Down u is x and its v runs back from Front.
    let top = |u, v, g| {
        with(
            every(&cube, &[Face::Top], gray(128)),
            &[(Face::Top, u, v, gray(g))],
        )
    };
    let vol = sculpt(&top(1, 6, 0));
    assert_eq!(solid_at(&line(&vol, 1, 1, 6)), [4, 5, 6, 7]);
    let vol = sculpt(&top(1, 6, 255));
    assert_eq!(vol.size(), [8, 16, 8]);
    assert_eq!(solid_at(&line(&vol, 1, 1, 6)), (0..12).collect::<Vec<_>>());
    let down = with(
        every(&cube, &[Face::Down], gray(128)),
        &[(Face::Down, 1, 1, gray(0))],
    );
    assert_eq!(solid_at(&line(&sculpt(&down), 1, 1, 6)), [0, 1, 2, 3]);

    // Left is the low side of x; Right u runs back from Front, Left u forward.
    let right = with(
        every(&cube, &[Face::Right], gray(128)),
        &[(Face::Right, 0, 2, gray(255))],
    );
    let vol = sculpt(&right);
    assert_eq!(vol.size(), [16, 8, 8]);
    assert_eq!(solid_at(&line(&vol, 0, 2, 7)), (4..16).collect::<Vec<_>>());
    let left = with(
        every(&cube, &[Face::Left], gray(128)),
        &[(Face::Left, 7, 2, gray(0))],
    );
    assert_eq!(solid_at(&line(&sculpt(&left), 0, 2, 7)), [4, 5, 6, 7]);

    // D is half the box side along the normal: 8 on a 16-high box.
    let mut tall = FaceSizes::uniform(8, 8);
    for face in [Face::Front, Face::Back, Face::Right, Face::Left] {
        tall.set(face, 8, 16);
    }
    let all = every(&tall, &ALL_FACES, W);
    let depth = with(
        every(&tall, &[Face::Top], gray(128)),
        &[(Face::Top, 1, 1, gray(0))],
    );
    let vol = volume(
        &build(&tall, false, &[], &all, Some(&depth)),
        UNLINKED,
        PIVOT_CENTER,
    );
    assert_eq!(vol.size(), [8, 16, 8]);
    assert_eq!(solid_at(&line(&vol, 1, 1, 1)), (8..16).collect::<Vec<_>>());

    // Growth stops at the grid cap; the box stays centred in what is left.
    let mut wide = FaceSizes::uniform(8, 8);
    for face in [Face::Front, Face::Back, Face::Top, Face::Down] {
        wide.set(face, 100, 8);
    }
    let all = every(&wide, &ALL_FACES, W);
    let depth = with(
        every(&wide, &[Face::Right], gray(128)),
        &[(Face::Right, 0, 0, gray(255))],
    );
    let vol = volume(
        &build(&wide, false, &[], &all, Some(&depth)),
        UNLINKED,
        PIVOT_CENTER,
    );
    assert_eq!(vol.size(), [128, 8, 8]);
    assert_eq!(vol.pad(), [14, 0, 0]);
    assert_eq!(
        solid_at(&line(&vol, 0, 0, 7)),
        (14..128).collect::<Vec<_>>()
    );
    assert_eq!(vol.solid_count(), 6400 + 14);

    // Faces map onto the box inside the padding: a Top hole at v = 0 is the box's first row.
    let grown = with(front_flat.clone(), &[(Face::Front, 5, 5, gray(255))]);
    let no_down = [Face::Top, Face::Front, Face::Back, Face::Right, Face::Left];
    let texture = with(every(&cube, &no_down, W), &[(Face::Top, 2, 0, CLEAR)]);
    let vol = volume(
        &build(&cube, false, &[], &texture, Some(&grown)),
        UNLINKED,
        PIVOT_CENTER,
    );
    assert_eq!(vol.pad(), [0, 0, 4]);
    assert!(line(&vol, 1, 2, 4).iter().all(|s| !s));
    assert!(line(&vol, 1, 2, 5).iter().all(|&s| s));
    // The pivot slab is placed inside the padding too.
    let front_only = every(&cube, &[Face::Front], W);
    let vol = volume(
        &build(&cube, false, &[], &front_only, Some(&grown)),
        UNLINKED,
        PIVOT_CENTER,
    );
    assert_eq!(solid_at(&line(&vol, 2, 0, 0)), [6, 7, 8]);
    assert_eq!(solid_at(&line(&vol, 2, 5, 5)), [6, 7, 8]);

    // A linked column sculpts with the mirrored upper depth on the lower side.
    let depth = with(front_flat.clone(), &[(Face::Front, 2, 3, gray(0))]);
    let samples = build(&cube, false, &[], &solid, Some(&depth));
    let vol = volume(&samples, [false, true, false], PIVOT_CENTER);
    assert!(line(&vol, 2, 2, 3).iter().all(|s| !s));
    let depth = with(front_flat, &[(Face::Front, 2, 3, gray(255))]);
    let samples = build(&cube, false, &[], &solid, Some(&depth));
    let vol = volume(&samples, [false, true, false], PIVOT_CENTER);
    assert_eq!(solid_at(&line(&vol, 2, 2, 3)), (0..16).collect::<Vec<_>>());

    // Without a Depth sheet, depth is never read.
    let vol = volume(
        &build(&cube, false, &[], &solid, None),
        UNLINKED,
        PIVOT_CENTER,
    );
    assert_eq!(vol.solid_count(), 512);
}

#[test]
fn opposite_black_depth_follows_decision() {
    // Both faces black: the interval is [D, dim − 1 − D]. On an even side it is empty, a
    // through-pinch; on an odd side only the centre voxel stays.
    let cube = FaceSizes::uniform(8, 8);
    let solid = every(&cube, &ALL_FACES, W);
    let depth = [
        with(
            every(&cube, &[Face::Front], gray(128)),
            &[(Face::Front, 2, 3, gray(0))],
        ),
        with(
            every(&cube, &[Face::Back], gray(128)),
            &[(Face::Back, 5, 3, gray(0))],
        ),
    ]
    .concat();
    let vol = volume(
        &build(&cube, false, &[], &solid, Some(&depth)),
        UNLINKED,
        PIVOT_CENTER,
    );
    assert!(line(&vol, 2, 2, 3).iter().all(|s| !s));
    assert_eq!(vol.solid_count(), 504);

    let mut odd = FaceSizes::uniform(8, 8);
    for face in [Face::Right, Face::Left] {
        odd.set(face, 9, 8);
    }
    for face in [Face::Top, Face::Down] {
        odd.set(face, 8, 9);
    }
    let solid = every(&odd, &ALL_FACES, W);
    let vol = volume(
        &build(&odd, false, &[], &solid, Some(&depth)),
        UNLINKED,
        PIVOT_CENTER,
    );
    assert_eq!(vol.size(), [8, 8, 9]);
    assert_eq!(solid_at(&line(&vol, 2, 2, 3)), [4]);
    assert_eq!(vol.solid_count(), 576 - 8);
}

#[test]
fn voxel_bounds_and_volume_cache() {
    // Small faces give the minimum grid of 8.
    let tiny = FaceSizes::uniform(2, 2);
    let vol = volume(
        &painted(&tiny, &every(&tiny, &ALL_FACES, W)),
        UNLINKED,
        PIVOT_CENTER,
    );
    assert_eq!(vol.size(), [8, 8, 8]);
    assert_eq!(vol.solid_count(), 512);

    // Each side is the largest of the four faces that show it.
    let mut sizes = FaceSizes::uniform(1, 1);
    sizes.set(Face::Front, 10, 12);
    sizes.set(Face::Back, 9, 12);
    sizes.set(Face::Top, 11, 14);
    sizes.set(Face::Down, 10, 13);
    sizes.set(Face::Right, 14, 12);
    sizes.set(Face::Left, 14, 11);
    let vol = volume(
        &painted(&sizes, &every(&sizes, &ALL_FACES, W)),
        UNLINKED,
        PIVOT_CENTER,
    );
    assert_eq!(vol.size(), [11, 12, 14]);
    assert_eq!(vol.solid_count(), 11 * 12 * 14);
    // Outside the grid nothing is solid.
    for (x, y, z) in [
        (-1, 0, 0),
        (0, -1, 0),
        (0, 0, -1),
        (11, 0, 0),
        (0, 12, 0),
        (0, 0, 14),
    ] {
        assert!(!vol.is_solid(x, y, z), "{x} {y} {z}");
    }
    assert!(vol.is_solid(10, 11, 13));

    // A linked lower face takes the upper face's size.
    let empty = painted(&sizes, &[]);
    let linked = LinkedSamples::new(&empty, [true, true, true]);
    assert_eq!(linked.size(Face::Down).w, 11);
    assert_eq!(linked.size(Face::Down).h, 14);
    assert_eq!(linked.size(Face::Back).w, 10);
    assert_eq!(linked.size(Face::Left).h, 12);
    assert_eq!(linked.sizes().get(Face::Left).h, 12);
    let samples = painted(&sizes, &every(&sizes, &ALL_FACES, W));
    assert_eq!(
        volume(&samples, [true, true, true], PIVOT_CENTER).size(),
        [11, 12, 14]
    );

    // A 256-wide model is capped at 128 voxels, sampling every second pixel.
    let mut wide = FaceSizes::uniform(8, 8);
    for face in [Face::Front, Face::Back, Face::Top, Face::Down] {
        wide.set(face, 256, 8);
    }
    // Back stays empty so that Front alone cuts.
    let all = every(
        &wide,
        &[Face::Top, Face::Down, Face::Front, Face::Right, Face::Left],
        W,
    );
    let vol = volume(
        &painted(&wide, &with(all.clone(), &[(Face::Front, 2, 3, CLEAR)])),
        UNLINKED,
        PIVOT_CENTER,
    );
    assert_eq!(vol.size(), [128, 8, 8]);
    assert_eq!(vol.solid_count(), 128 * 64);
    let vol = volume(
        &painted(&wide, &with(all, &[(Face::Front, 3, 3, CLEAR)])),
        UNLINKED,
        PIVOT_CENTER,
    );
    assert_eq!(vol.solid_count(), 128 * 64 - 8);
    assert!(line(&vol, 2, 1, 3).iter().all(|s| !s));
    // Linked, the mirrored lower face is not joined in: on a downsampled face its texel is a
    // neighbour of the upper one, so joining it would fill the hole.
    let all = every(&wide, &ALL_FACES, W);
    let holed = painted(&wide, &with(all, &[(Face::Front, 3, 3, CLEAR)]));
    let vol = volume(&holed, [false, true, false], PIVOT_CENTER);
    assert!(line(&vol, 2, 1, 3).iter().all(|s| !s));
    assert_eq!(vol.solid_count(), 128 * 64 - 8);

    // The cache reuses a volume for the same input (a camera move changes nothing here).
    let cube = FaceSizes::uniform(8, 8);
    let first = painted(&cube, &every(&cube, &[Face::Top, Face::Front], W));
    let first = LinkedSamples::new(&first, UNLINKED);
    let mut cache = VolumeCache::new();
    assert!(cache.is_empty());
    let a = cache.volume(&first, PIVOT_CENTER);
    assert_eq!(*a, carve(&first, PIVOT_CENTER));
    assert!(Arc::ptr_eq(&a, &cache.volume(&first, PIVOT_CENTER)));
    assert_eq!(cache.len(), 1);

    // A content change carves again.
    let changed = painted(
        &cube,
        &with(
            every(&cube, &[Face::Top, Face::Front], W),
            &[(Face::Top, 0, 0, CLEAR)],
        ),
    );
    let changed = LinkedSamples::new(&changed, UNLINKED);
    let b = cache.volume(&changed, PIVOT_CENTER);
    assert!(!Arc::ptr_eq(&a, &b));
    assert_eq!(cache.len(), 2);
    assert_eq!(b.solid_count(), 504);

    // The key covers the pivot, the links, colours, Base alpha, the Base flag and depth.
    let key = volume_key(&first, PIVOT_CENTER);
    assert_ne!(key, volume_key(&first, [50, 50, 51]));
    assert_ne!(
        key,
        volume_key(
            &LinkedSamples::new(first.samples(), [false, false, true]),
            PIVOT_CENTER
        )
    );
    let pixels = every(&cube, &[Face::Top, Face::Front], W);
    let variants = [
        painted(
            &cube,
            &with(pixels.clone(), &[(Face::Top, 0, 0, [255, 255, 254, 255])]),
        ),
        build(
            &cube,
            false,
            &[(Face::Top, 0, 0, [0, 0, 0, 9])],
            &pixels,
            None,
        ),
        build(&cube, true, &pixels, &pixels, None),
        build(&cube, false, &[], &pixels, Some(&[])),
    ];
    for samples in &variants {
        assert_ne!(
            key,
            volume_key(&LinkedSamples::new(samples, UNLINKED), PIVOT_CENTER)
        );
    }
    let depth_a = build(
        &cube,
        false,
        &[],
        &pixels,
        Some(&every(&cube, &[Face::Front], gray(128))),
    );
    let depth_b = build(
        &cube,
        false,
        &[],
        &pixels,
        Some(&every(&cube, &[Face::Front], gray(129))),
    );
    assert_ne!(
        volume_key(&LinkedSamples::new(&depth_a, UNLINKED), PIVOT_CENTER),
        volume_key(&LinkedSamples::new(&depth_b, UNLINKED), PIVOT_CENTER)
    );
    let mut bigger = FaceSizes::uniform(8, 8);
    bigger.set(Face::Front, 8, 9);
    let sized = painted(&bigger, &pixels);
    assert_ne!(
        key,
        volume_key(&LinkedSamples::new(&sized, UNLINKED), PIVOT_CENTER)
    );

    // The Base flag counts even when colours and Base alpha are the same: Base first changes
    // the shape.
    let hull = [
        every(&cube, &[Face::Top, Face::Back], W),
        with(
            every(&cube, &[Face::Front], W),
            &[(Face::Front, 1, 3, CLEAR)],
        ),
    ]
    .concat();
    let plain = build(&cube, false, &hull, &hull, None);
    let based = build(&cube, true, &hull, &hull, None);
    assert!(Face::ALL.iter().all(|&f| plain.face(f) == based.face(f)));
    let (plain, based) = (
        LinkedSamples::new(&plain, UNLINKED),
        LinkedSamples::new(&based, UNLINKED),
    );
    assert_eq!(carve(&plain, PIVOT_CENTER).solid_count(), 512);
    assert_eq!(carve(&based, PIVOT_CENTER).solid_count(), 504);
    assert_ne!(
        volume_key(&plain, PIVOT_CENTER),
        volume_key(&based, PIVOT_CENTER)
    );
    // So do face sizes with the same number of texels.
    let (mut tall, mut flat) = (FaceSizes::uniform(8, 8), FaceSizes::uniform(8, 8));
    tall.set(Face::Front, 4, 16);
    flat.set(Face::Front, 16, 4);
    let (tall, flat) = (painted(&tall, &[]), painted(&flat, &[]));
    assert_eq!(tall.face(Face::Front).color, flat.face(Face::Front).color);
    let (tall, flat) = (
        LinkedSamples::new(&tall, UNLINKED),
        LinkedSamples::new(&flat, UNLINKED),
    );
    assert_eq!(carve(&tall, PIVOT_CENTER).size(), [8, 16, 8]);
    assert_eq!(carve(&flat, PIVOT_CENTER).size(), [16, 8, 8]);
    assert_ne!(
        volume_key(&tall, PIVOT_CENTER),
        volume_key(&flat, PIVOT_CENTER)
    );

    // A ninth distinct volume drops the least recently used.
    cache.clear();
    assert!(cache.is_empty());
    for p in 0..VOLUME_CACHE_SIZE as i32 {
        cache.volume(&first, [p, 50, 50]);
    }
    assert_eq!(cache.len(), VOLUME_CACHE_SIZE);
    let kept = cache.volume(&first, [0, 50, 50]);
    cache.volume(&first, [100, 50, 50]);
    assert_eq!(cache.len(), VOLUME_CACHE_SIZE);
    assert!(cache.contains(&first, [0, 50, 50]));
    assert!(!cache.contains(&first, [1, 50, 50]));
    assert!(cache.contains(&first, [2, 50, 50]));
    assert!(Arc::ptr_eq(&kept, &cache.volume(&first, [0, 50, 50])));
}

#[test]
fn columns_pair_upper_and_lower_faces() {
    assert_eq!(Face::ALL.map(column_of), [0, 0, 1, 1, 2, 2]);
    assert_eq!(
        Face::ALL.map(is_upper),
        [true, false, true, false, true, false]
    );
    let cube = FaceSizes::uniform(2, 2);
    let px = [
        [1, 2, 3, 255],
        [4, 5, 6, 255],
        [7, 8, 9, 255],
        [10, 11, 12, 255],
    ];
    let pattern = |face: Face| -> Vec<Px> {
        vec![
            (face, 0, 0, px[0]),
            (face, 1, 0, px[1]),
            (face, 0, 1, px[2]),
            (face, 1, 1, px[3]),
        ]
    };
    let samples = painted(
        &cube,
        &[
            pattern(Face::Top),
            pattern(Face::Front),
            pattern(Face::Right),
        ]
        .concat(),
    );
    let linked = LinkedSamples::new(&samples, [true, true, true]);
    assert_eq!(linked.links(), [true, true, true]);
    let read = |face| [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(u, v)| linked.color(face, u, v));
    // Down flips v; Back and Left flip u. The upper faces are unchanged.
    assert_eq!(read(Face::Down), [px[2], px[3], px[0], px[1]]);
    assert_eq!(read(Face::Back), [px[1], px[0], px[3], px[2]]);
    assert_eq!(read(Face::Left), [px[1], px[0], px[3], px[2]]);
    for face in [Face::Top, Face::Front, Face::Right] {
        assert_eq!(read(face), px);
        assert!(linked.is_linked(face));
    }
    // Lookups clamp into the face.
    assert_eq!(linked.color(Face::Down, -5, 9), px[0]);
    // Unlinked, an empty lower face shows the fallback, mirrored the same way.
    let unlinked = LinkedSamples::new(&samples, UNLINKED);
    assert!(!unlinked.is_linked(Face::Down));
    assert_eq!(unlinked.color(Face::Down, 0, 0), px[2]);
    assert!(unlinked.is_solid(Face::Down, 0, 0));
    assert!(!unlinked.is_drawn(Face::Down));
    // A linked texel is solid above alpha 16.
    let faint = painted(
        &cube,
        &[
            (Face::Top, 0, 0, [9, 9, 9, 16]),
            (Face::Top, 1, 0, [9, 9, 9, 17]),
        ],
    );
    let linked = LinkedSamples::new(&faint, [true, false, false]);
    assert!(!linked.is_solid(Face::Down, 0, 1));
    assert!(linked.is_solid(Face::Down, 1, 1));
    // Linked, an empty upper face shows nothing even when the lower face is painted.
    let lower = painted(&cube, &pattern(Face::Down));
    let linked = LinkedSamples::new(&lower, [true, false, false]);
    assert_eq!(linked.color(Face::Top, 0, 0), CLEAR);
    assert!(!linked.is_solid(Face::Top, 0, 0));
    assert!(!linked.is_drawn(Face::Down));
    assert_eq!(
        LinkedSamples::new(&lower, UNLINKED).color(Face::Top, 0, 0),
        px[2]
    );
}
