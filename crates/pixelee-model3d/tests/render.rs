// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{Depth, Image, Rgba};
use pixelee_model3d::{
    ColumnLinks, Face, FaceSizes, LIGHT, LinkedSamples, PIVOT_CENTER, PanelGrid, RenderMaps,
    RenderStyle, SheetImage, SheetInputs, SurfaceSamples, View, VolumeCache, WIRE_EDGE, carve,
    clamp_byte, map_side, render, render_cached,
};

const R: Rgba = [255, 0, 0, 255];
const G: Rgba = [0, 255, 0, 255];
const BL: Rgba = [0, 0, 255, 255];
const Y: Rgba = [255, 255, 0, 255];
const M: Rgba = [255, 0, 255, 255];
const W: Rgba = [255, 255, 255, 255];
const T: Rgba = [0, 128, 128, 255];
const CLEAR: Rgba = [0; 4];
const UNLINKED: ColumnLinks = [false; 3];
const ALL_FACES: [Face; 6] = Face::ALL;

type Px = (Face, i32, i32, Rgba);

fn gray(g: u8) -> Rgba {
    [g, g, g, 255]
}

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

fn with(mut pixels: Vec<Px>, changes: &[Px]) -> Vec<Px> {
    pixels.extend_from_slice(changes);
    pixels
}

/// Texels `u0..u1` of every row of a face.
fn columns(sizes: &FaceSizes, face: Face, u0: i32, u1: i32, px: Rgba) -> Vec<Px> {
    let h = sizes.get(face).h as i32;
    (0..h)
        .flat_map(|v| (u0..u1).map(move |u| (face, u, v, px)))
        .collect()
}

fn build(sizes: &FaceSizes, texture: &[Px], depth: Option<&[Px]>) -> SurfaceSamples {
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
    let texture = sheet(texture);
    let depth = depth.map(sheet);
    let inputs = SheetInputs {
        base_layer: false,
        base: None,
        texture: Some(&texture),
        depth: depth.as_ref(),
    };
    SurfaceSamples::sample(&inputs, &rects)
}

fn draw(samples: &SurfaceSamples, links: ColumnLinks, view: &View) -> RenderMaps {
    let linked = LinkedSamples::new(samples, links);
    let volume = carve(&linked, view.pivot);
    render(&linked, &volume, view)
}

/// A view without the outline, so the maps show only hits.
fn view(yaw: i32, pitch: i32, style: RenderStyle) -> View {
    View {
        yaw,
        pitch,
        style,
        outline: false,
        ..View::default()
    }
}

fn px(image: &Image, x: i32, y: i32) -> Rgba {
    let p = image.pixel(x as u16, y as u16).unwrap();
    [p[0], p[1], p[2], p[3]]
}

/// Pixel (`dx`, `dy`) from the map centre.
fn at(image: &Image, dx: i32, dy: i32) -> Rgba {
    let c = i32::from(image.width()) / 2;
    px(image, c + dx, c + dy)
}

fn hits(image: &Image) -> usize {
    let side = i32::from(image.width());
    (0..side)
        .flat_map(|y| (0..side).map(move |x| (x, y)))
        .filter(|&(x, y)| px(image, x, y)[3] != 0)
        .count()
}

/// The mean screen position of the hit pixels.
fn centroid(image: &Image) -> (f32, f32) {
    let side = i32::from(image.width());
    let (mut sx, mut sy, mut n) = (0.0, 0.0, 0.0);
    for y in 0..side {
        for x in 0..side {
            if px(image, x, y)[3] != 0 {
                sx += x as f32;
                sy += y as f32;
                n += 1.0;
            }
        }
    }
    (sx / n, sy / n)
}

/// A 16-cube: Front red | green, Back blue | yellow (by u), Right magenta, Down teal, Left and
/// Top white.
fn marked_cube() -> (FaceSizes, Vec<Px>) {
    let cube = FaceSizes::uniform(16, 16);
    let pixels = [
        columns(&cube, Face::Front, 0, 8, R),
        columns(&cube, Face::Front, 8, 16, G),
        columns(&cube, Face::Back, 0, 8, BL),
        columns(&cube, Face::Back, 8, 16, Y),
        every(&cube, &[Face::Right], M),
        every(&cube, &[Face::Down], T),
        every(&cube, &[Face::Left, Face::Top], W),
    ]
    .concat();
    (cube, pixels)
}

#[test]
fn raymarch_projection_preserves_axis_signs() {
    let (cube, pixels) = marked_cube();
    let samples = build(&cube, &pixels, None);
    let flat = |yaw, pitch| {
        draw(
            &samples,
            UNLINKED,
            &view(yaw, pitch, RenderStyle::TexturedFlat),
        )
    };

    // A 16 box gives 2 × 24 + 16: the box is below the minimum of 24.
    let maps = flat(180, 0);
    assert_eq!(maps.side(), 64);
    for image in [&maps.diffuse, &maps.normal, &maps.depth] {
        assert_eq!((image.width(), image.height()), (64, 64));
        assert_eq!(px(image, 0, 0), CLEAR);
    }

    // Yaw 180 looks at Front with its u to the right; yaw 0 at Back, also unmirrored.
    assert_eq!(at(&maps.diffuse, -4, 0), R);
    assert_eq!(at(&maps.diffuse, 4, 0), G);
    assert_eq!(at(&maps.diffuse, -12, 0), CLEAR);
    assert_eq!(at(&maps.diffuse, 12, 0), CLEAR);
    assert_eq!(hits(&maps.diffuse), 16 * 16);
    let back = flat(0, 0);
    assert_eq!(at(&back.diffuse, -4, 0), BL);
    assert_eq!(at(&back.diffuse, 4, 0), Y);
    // Back's u runs against x, so its last column is hit at x = −8: the mapping clamps it.
    assert_eq!(hits(&back.diffuse), 16 * 16);

    // From the front right (yaw −135) Front is on the left, unmirrored, and Right on the right.
    let corner = flat(-135, 0);
    assert_eq!(at(&corner.diffuse, -9, 0), R);
    assert_eq!(at(&corner.diffuse, -2, 0), G);
    assert_eq!(at(&corner.diffuse, 6, 0), M);
    // The centre ray meets the Front/Right edge voxel, whose gradient ties z and x: z wins.
    assert_eq!(at(&corner.diffuse, 0, 0), G);
    // From the front left (yaw 135) Left is on the left.
    let other = flat(135, 0);
    assert_eq!(at(&other.diffuse, -6, 0), W);
    assert_eq!(at(&other.diffuse, 2, 0), R);

    // The view direction's y is −sin(pitch) in a y-down world: a positive pitch looks up from
    // below, with Down under Front; a negative pitch looks down, with Top above Front.
    let up = flat(180, 30);
    assert_eq!(at(&up.diffuse, 3, 7), T);
    assert_eq!(at(&up.diffuse, 3, -5), G);
    let down = flat(180, -30);
    assert_eq!(at(&down.diffuse, 3, -7), W);
    assert_eq!(at(&down.diffuse, 3, 5), G);

    // The pivot moves the camera: X at 100 % puts the box left of centre, Y at 100 % (the
    // base) puts it above.
    let centred = centroid(&maps.diffuse);
    assert!(
        (centred.0 - 31.5).abs() < 0.01 && (centred.1 - 31.5).abs() < 0.01,
        "{centred:?}"
    );
    for (pivot, shift) in [
        ([100, 50, 50], (-8.0, 0.0)),
        ([50, 100, 50], (0.0, -8.0)),
        ([0, 50, 50], (8.0, 0.0)),
    ] {
        let moved = draw(
            &samples,
            UNLINKED,
            &View {
                pivot,
                ..view(180, 0, RenderStyle::TexturedFlat)
            },
        );
        let c = centroid(&moved.diffuse);
        assert!((c.0 - centred.0 - shift.0).abs() < 0.01, "{pivot:?} {c:?}");
        assert!((c.1 - centred.1 - shift.1).abs() < 0.01, "{pivot:?} {c:?}");
    }
    // An oblique pivot shift moves the image along the screen axes: x at 100 % from yaw 90,
    // pitch 30 is (0, −4) on screen.
    let side_view = view(90, 30, RenderStyle::TexturedFlat);
    let base = centroid(&draw(&samples, UNLINKED, &side_view).diffuse);
    let moved = centroid(
        &draw(
            &samples,
            UNLINKED,
            &View {
                pivot: [100, 50, 50],
                ..side_view
            },
        )
        .diffuse,
    );
    assert!(
        (moved.0 - base.0).abs() < 0.1 && (moved.1 - base.1 + 4.0).abs() < 0.1,
        "{base:?} {moved:?}"
    );
    // Z only moves along the view here.
    let deep = draw(
        &samples,
        UNLINKED,
        &View {
            pivot: [50, 50, 100],
            ..view(180, 0, RenderStyle::TexturedFlat)
        },
    );
    assert!(deep.diffuse == maps.diffuse);

    // The size follows the largest render box side.
    let big = FaceSizes::uniform(40, 40);
    let samples = build(&big, &every(&big, &ALL_FACES, W), None);
    assert_eq!(draw(&samples, UNLINKED, &View::default()).side(), 96);
    let mut long = FaceSizes::uniform(16, 16);
    for face in [Face::Front, Face::Back, Face::Top, Face::Down] {
        long.set(face, 30, 16);
    }
    let samples = build(&long, &every(&long, &ALL_FACES, W), None);
    let linked = LinkedSamples::new(&samples, UNLINKED);
    assert_eq!(map_side(&linked, &carve(&linked, PIVOT_CENTER)), 76);
    // Each axis takes the largest of the four faces that show it.
    for (face, w, h) in [
        (Face::Down, 30, 16),
        (Face::Right, 16, 30),
        (Face::Down, 16, 30),
    ] {
        let mut sizes = FaceSizes::uniform(16, 16);
        sizes.set(face, w, h);
        let samples = build(&sizes, &every(&sizes, &ALL_FACES, W), None);
        let linked = LinkedSamples::new(&samples, UNLINKED);
        assert_eq!(
            map_side(&linked, &carve(&linked, PIVOT_CENTER)),
            76,
            "{face:?} {w}x{h}"
        );
    }
    // Depth growth widens the render box with the volume: 16 + 2 × 5 voxels on z.
    let cube = FaceSizes::uniform(16, 16);
    let depth = with(
        every(&cube, &[Face::Back], gray(128)),
        &[(Face::Back, 3, 3, gray(200))],
    );
    let samples = build(&cube, &every(&cube, &ALL_FACES, W), Some(&depth));
    let linked = LinkedSamples::new(&samples, UNLINKED);
    let volume = carve(&linked, PIVOT_CENTER);
    assert_eq!(volume.size(), [16, 16, 26]);
    assert_eq!(map_side(&linked, &volume), 68);
}

#[test]
fn raymarch_all_styles_match_small_fixtures() {
    // Back seen head on (yaw 0): the normal points at the camera, n·l = 0.66.
    let cube = FaceSizes::uniform(16, 16);
    let tex = [200, 100, 50, 255];
    let pixels = with(
        every(&cube, &ALL_FACES, W),
        &every(&cube, &[Face::Back], tex),
    );
    let samples = build(&cube, &pixels, None);
    let style = |s| draw(&samples, UNLINKED, &view(0, 0, s));
    let lit = style(RenderStyle::TexturedLit);
    let shade = 0.84 + 0.66 * 0.16;
    let expected = [
        clamp_byte(200.0 * shade),
        clamp_byte(100.0 * shade),
        clamp_byte(50.0 * shade),
        255,
    ];
    assert_eq!(expected, [189, 95, 47, 255]);
    assert_eq!(at(&lit.diffuse, 0, 0), expected);
    assert_eq!(at(&lit.normal, 0, 0), [128, 128, 255, 255]);
    // Depth: 35 + (normZ + relief) × 215. Voxel indices truncate toward zero, so the bisection
    // counts points up to a voxel outside the box as inside and stops 7/8 of a step early.
    let depth = at(&lit.depth, 0, 0);
    let step = 16.0 / 16.0 * 0.45;
    let range = 24.0 * 1.732;
    let norm_z = (-8.0 - step * 7.0 / 8.0 + range * 0.5) / range;
    let relief = ((0.299 * 200.0 + 0.587 * 100.0 + 0.114 * 50.0) / 255.0 - 0.5) * 0.14;
    assert_eq!(clamp_byte(35.0 + (norm_z + relief) * 215.0), 99);
    assert_eq!(depth, [99, 99, 99, 255]);

    assert_eq!(at(&style(RenderStyle::TexturedFlat).diffuse, 0, 0), tex);
    // Colored Faces: the face colour × (0.75 + 0.25 n·l).
    let k = 0.75 + 0.66 * 0.25;
    let back = Face::Back.color();
    let colored = [0, 1, 2].map(|c| clamp_byte(f32::from(back[c]) * k));
    assert_eq!(colored, [54, 119, 225]);
    assert_eq!(
        at(&style(RenderStyle::ColoredFaces).diffuse, 0, 0),
        [54, 119, 225, 255]
    );
    assert_eq!(
        at(&style(RenderStyle::NormalShaded).diffuse, 0, 0),
        [128, 128, 255, 255]
    );
    assert_eq!(at(&style(RenderStyle::DepthShaded).diffuse, 0, 0), depth);
    // Every surface voxel of a full box is on the grid edge.
    assert_eq!(
        at(&style(RenderStyle::WireframeTex).diffuse, 0, 0),
        WIRE_EDGE
    );

    // The style changes only Diffuse.
    for s in RenderStyle::ALL {
        let maps = style(s);
        assert!(
            maps.normal == lit.normal && maps.depth == lit.depth,
            "{s:?}"
        );
        assert_eq!(RenderStyle::from_index(s.index()), s);
    }
    for index in [-1, 6, 99] {
        assert_eq!(RenderStyle::from_index(index), RenderStyle::TexturedLit);
    }
    assert_eq!(RenderStyle::default(), RenderStyle::TexturedLit);
    assert_eq!(
        View::default(),
        View {
            yaw: 45,
            pitch: 30,
            pivot: PIVOT_CENTER,
            style: RenderStyle::TexturedLit,
            cutouts: true,
            show_cutouts: false,
            outline: true,
            shades: 0,
            grids: [PanelGrid::default(); 6],
        }
    );

    // Lit everywhere: tex × (0.84 + 0.16 × max(0, n·l)), with n read back from the Normal map.
    for (yaw, pitch) in [(45, 30), (-135, -40), (100, 10)] {
        let (cube, pixels) = marked_cube();
        let samples = build(&cube, &pixels, None);
        let lit = draw(
            &samples,
            UNLINKED,
            &view(yaw, pitch, RenderStyle::TexturedLit),
        );
        let flat = draw(
            &samples,
            UNLINKED,
            &view(yaw, pitch, RenderStyle::TexturedFlat),
        );
        let side = i32::from(lit.side());
        let mut checked = 0;
        for y in 0..side {
            for x in 0..side {
                let (d, f, n) = (
                    px(&lit.diffuse, x, y),
                    px(&flat.diffuse, x, y),
                    px(&lit.normal, x, y),
                );
                assert_eq!(d[3], f[3]);
                if d[3] == 0 {
                    continue;
                }
                let n = [0, 1, 2].map(|c| f32::from(n[c]) / 255.0 * 2.0 - 1.0);
                let ndotl = (n[0] * LIGHT[0] - n[1] * LIGHT[1] + n[2] * LIGHT[2]).max(0.0);
                let shade = 0.84 + 0.16 * ndotl;
                for c in 0..3 {
                    let want = f32::from(f[c]) * shade;
                    assert!(
                        (f32::from(d[c]) - want).abs() <= 1.5,
                        "{yaw} {pitch} {x} {y} {d:?} {f:?}"
                    );
                    assert!(f32::from(d[c]) >= f32::from(f[c]) * 0.84 - 0.5);
                }
                checked += 1;
            }
        }
        assert!(checked > 200);
    }

    // Wireframe: inside a concave corner the hit voxel can have every neighbour solid; it is
    // drawn as the darkened, lit texture instead of an edge.
    let notch: Vec<Px> = (12..16)
        .flat_map(|u| (12..16).map(move |v| (Face::Top, u, v, CLEAR)))
        .collect();
    let pixels = with(
        every(
            &cube,
            &[Face::Top, Face::Front, Face::Back, Face::Right, Face::Left],
            W,
        ),
        &notch,
    );
    let samples = build(&cube, &pixels, None);
    let wire = draw(
        &samples,
        UNLINKED,
        &view(-135, 0, RenderStyle::WireframeTex),
    );
    let lit = draw(&samples, UNLINKED, &view(-135, 0, RenderStyle::TexturedLit));
    let inner: Vec<(Rgba, Rgba)> = (-4..=4)
        .map(|dy| (at(&wire.diffuse, 0, dy), at(&lit.diffuse, 0, dy)))
        .collect();
    assert!(inner.iter().any(|(w, _)| *w != WIRE_EDGE), "{inner:?}");
    for (w, l) in &inner {
        if *w != WIRE_EDGE {
            for c in 0..3 {
                let want = f32::from(l[c]) * 0.75;
                assert!((f32::from(w[c]) - want).abs() <= 1.0, "{w:?} {l:?}");
            }
        }
    }
    assert_eq!(at(&wire.diffuse, -9, 0), WIRE_EDGE);

    // Cutouts: a hit texel at alpha 16 or less is left empty, unless cutouts are off (its colour,
    // opaque) or the style is Colored Faces.
    let hole = with(
        every(&cube, &ALL_FACES, W),
        &[(Face::Back, 8, 8, [90, 60, 30, 16])],
    );
    let samples = build(&cube, &hole, None);
    let cut = draw(&samples, UNLINKED, &view(0, 0, RenderStyle::TexturedFlat));
    for image in [&cut.diffuse, &cut.normal, &cut.depth] {
        assert_eq!(at(image, 0, 0), CLEAR);
    }
    assert_eq!(hits(&cut.diffuse), 16 * 16 - 1);
    let kept = draw(
        &samples,
        UNLINKED,
        &View {
            cutouts: false,
            ..view(0, 0, RenderStyle::TexturedFlat)
        },
    );
    assert_eq!(at(&kept.diffuse, 0, 0), [90, 60, 30, 255]);
    let faces = draw(&samples, UNLINKED, &view(0, 0, RenderStyle::ColoredFaces));
    assert_eq!(at(&faces.diffuse, 0, 0), [54, 119, 225, 255]);
    let faint = with(
        every(&cube, &ALL_FACES, W),
        &[(Face::Back, 8, 8, [90, 60, 30, 17])],
    );
    let samples = build(&cube, &faint, None);
    assert_eq!(
        at(
            &draw(&samples, UNLINKED, &view(0, 0, RenderStyle::TexturedFlat)).diffuse,
            0,
            0
        ),
        [90, 60, 30, 255]
    );
}

#[test]
fn raymarch_maps_use_depth_gradient_and_relief() {
    // Head on at Back (yaw 0), pixel x reads Back u = x − centre + 8 and v = y − centre + 8.
    let cube = FaceSizes::uniform(16, 16);
    let texture = [
        every(
            &cube,
            &[Face::Top, Face::Down, Face::Front, Face::Right, Face::Left],
            W,
        ),
        every(&cube, &[Face::Back], gray(100)),
        columns(&cube, Face::Back, 6, 7, gray(200)),
    ]
    .concat();

    // Without a Depth sheet the gradient reads the texture luma at 0.65: u = 7 has a bright
    // left neighbour.
    let plain = build(&cube, &texture, None);
    let maps = draw(
        &plain,
        UNLINKED,
        &View {
            style: RenderStyle::TexturedLit,
            ..view(0, 0, RenderStyle::TexturedLit)
        },
    );
    assert_eq!(at(&maps.normal, -1, 0), [155, 128, 252, 255]);
    assert_eq!(at(&maps.normal, 2, 0), [128, 128, 255, 255]);
    // and the relief by 0.14: 100 brighter levels of luma lift the depth by about 12.
    let lift = i32::from(at(&maps.depth, -2, 0)[0]) - i32::from(at(&maps.depth, 0, 0)[0]);
    assert!((11..=13).contains(&lift), "{lift}");

    // With a Depth sheet the gradient reads depth at 1.45, ignoring the texture; 135 against 128
    // does not move the surface.
    let depth = [
        every(&cube, &ALL_FACES, gray(128)),
        columns(&cube, Face::Back, 6, 7, gray(135)),
    ]
    .concat();
    let sculpted = build(&cube, &texture, Some(&depth));
    let maps = draw(&sculpted, UNLINKED, &view(0, 0, RenderStyle::TexturedLit));
    assert_eq!(maps.side(), 64);
    assert_eq!(at(&maps.normal, -1, 0), [132, 128, 255, 255]);
    assert_eq!(at(&maps.normal, 2, 0), [128, 128, 255, 255]);
    let lift = i32::from(at(&maps.depth, -2, 0)[0]) - i32::from(at(&maps.depth, 0, 0)[0]);
    assert!((1..=3).contains(&lift), "{lift}");
    assert_eq!(at(&maps.depth, 0, 0), [99, 99, 99, 255]);
    // Vertical gradients go the same way: v = 7 has a deeper texel above.
    let depth = [
        every(&cube, &ALL_FACES, gray(128)),
        vec![(Face::Back, 8, 6, gray(135))],
    ]
    .concat();
    let maps = draw(
        &build(&cube, &texture, Some(&depth)),
        UNLINKED,
        &view(0, 0, RenderStyle::TexturedLit),
    );
    assert_eq!(at(&maps.normal, 0, -1), [128, 123, 255, 255]);
    assert_eq!(at(&maps.normal, 0, 1), [128, 128, 255, 255]);

    // A depth hole reads black: u = 5 has the hole at u = 6 to its right.
    let depth = with(
        every(&cube, &ALL_FACES, gray(128)),
        &[(Face::Back, 6, 8, CLEAR)],
    );
    let holed = build(&cube, &every(&cube, &ALL_FACES, W), Some(&depth));
    let maps = draw(&holed, UNLINKED, &view(0, 0, RenderStyle::TexturedLit));
    assert_eq!(at(&maps.normal, -3, 0), [196, 128, 235, 255]);
    // and the hole goes through: that pixel's column is empty.
    assert_eq!(at(&maps.diffuse, -1, 0), CLEAR);

    // Linked, Back shows Front mirrored: Back u = 5 is Front u = 10.
    let (cube, pixels) = marked_cube();
    let samples = build(&cube, &pixels, None);
    let maps = draw(
        &samples,
        [false, true, false],
        &view(0, 0, RenderStyle::TexturedFlat),
    );
    assert_eq!(at(&maps.diffuse, -3, 0), G);
    assert_eq!(at(&maps.diffuse, 3, 0), R);

    // The cached render is the same render, and a second view reuses the volume.
    let mut cache = VolumeCache::new();
    let linked = LinkedSamples::new(&samples, UNLINKED);
    let v = view(30, 20, RenderStyle::TexturedLit);
    assert!(render_cached(&mut cache, &linked, &v) == draw(&samples, UNLINKED, &v));
    render_cached(
        &mut cache,
        &linked,
        &view(-60, 10, RenderStyle::NormalShaded),
    );
    assert_eq!(cache.len(), 1);
}

/// Quadrant `q` of face `f`: (u < 8, v < 8) is 0, then 1 right, 2 below, 3 diagonal.
fn quad(f: Face, q: u8) -> Rgba {
    [40 * f.index() as u8 + 20, 60 * q + 20, 100, 255]
}

#[test]
fn raymarch_faces_map_texels_unmirrored() {
    let cube = FaceSizes::uniform(16, 16);
    let mut pixels = Vec::new();
    for face in ALL_FACES {
        for v in 0..16 {
            for u in 0..16 {
                let q = u8::from(u >= 8) + 2 * u8::from(v >= 8);
                pixels.push((face, u, v, quad(face, q)));
            }
        }
    }
    let samples = build(&cube, &pixels, None);
    // Each face head on shows its texture as drawn: u to the right, v down. Top is seen from
    // above with Front below it, Down from below with Front above it.
    for (face, yaw, pitch) in [
        (Face::Front, 180, 0),
        (Face::Back, 0, 0),
        (Face::Right, -90, 0),
        (Face::Left, 90, 0),
        (Face::Top, 180, -90),
        (Face::Down, 180, 90),
    ] {
        let maps = draw(
            &samples,
            UNLINKED,
            &view(yaw, pitch, RenderStyle::TexturedFlat),
        );
        for (q, dx, dy) in [(0, -4, -4), (1, 4, -4), (2, -4, 4), (3, 4, 4)] {
            assert_eq!(at(&maps.diffuse, dx, dy), quad(face, q), "{face:?} {q}");
        }
    }

    // A full box is hit exactly where the ray crosses the box, from any view.
    for (yaw, pitch) in [(45, 30), (-135, -40), (100, 10), (-20, 70)] {
        let maps = draw(
            &samples,
            UNLINKED,
            &view(yaw, pitch, RenderStyle::TexturedFlat),
        );
        let (yaw, pitch) = ((yaw as f32).to_radians(), (pitch as f32).to_radians());
        let (cy, sy, cp, sp) = (yaw.cos(), yaw.sin(), pitch.cos(), pitch.sin());
        let right = [-cy, 0.0, sy];
        let down = [sy * sp, cp, cy * sp];
        let dir = [sy * cp, -sp, cy * cp];
        let side = i32::from(maps.side());
        let (mut inside, mut hit) = (0, 0);
        for y in 0..side {
            for x in 0..side {
                let (cx, cy) = (x as f32 - 32.0, y as f32 - 32.0);
                let (mut t0, mut t1) = (f32::NEG_INFINITY, f32::INFINITY);
                for a in 0..3 {
                    let o = cx * right[a] + cy * down[a];
                    if dir[a].abs() > 1e-5 {
                        let (ta, tb) = ((-8.0 - o) / dir[a], (8.0 - o) / dir[a]);
                        t0 = t0.max(ta.min(tb));
                        t1 = t1.min(ta.max(tb));
                    } else if o.abs() > 8.0 {
                        t1 = f32::NEG_INFINITY;
                    }
                }
                // Rays grazing an edge by under a step may miss it.
                let crosses = t1 - t0 > 0.5;
                let grazes = t1 >= t0;
                let was_hit = px(&maps.diffuse, x, y)[3] != 0;
                assert!(!was_hit || grazes, "{x} {y}");
                inside += i32::from(crosses);
                hit += i32::from(was_hit && crosses);
            }
        }
        assert!(inside > 300 && hit == inside, "{hit} of {inside}");
    }

    // The screen normal from an oblique view: Down at yaw 90, pitch 30. Its x keeps the C++
    // gy × ry_x term, and y is flipped into screen up.
    let (cube, pixels) = marked_cube();
    let samples = build(&cube, &pixels, None);
    let maps = draw(&samples, UNLINKED, &view(90, 30, RenderStyle::TexturedFlat));
    assert_eq!(at(&maps.diffuse, 0, 7), T);
    let (s30, c30) = (0.5_f32, 3.0_f32.sqrt() * 0.5);
    let n = [s30, -c30, s30 + 0.15];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let want = n.map(|c| clamp_byte((c / len * 0.5 + 0.5) * 255.0));
    assert_eq!(want, [181, 35, 197]);
    assert_eq!(at(&maps.normal, 0, 7), [181, 35, 197, 255]);

    // The top silhouette row from above (pitch −20) clips the Top/Back edge: its march sample
    // lands below the edge, and the normal comes from the voxel the bisection found, a Top
    // voxel like the row under it.
    let above = draw(
        &samples,
        UNLINKED,
        &view(180, -20, RenderStyle::TexturedLit),
    );
    assert_eq!(at(&above.normal, 0, -11)[3], 0);
    assert_eq!(at(&above.normal, 0, -10), [128, 240, 187, 255]);
    assert_eq!(at(&above.normal, 0, -9), [128, 240, 187, 255]);

    // Wireframe marks Front voxels as edges through their missing z + 1 neighbour.
    let wire = draw(&samples, UNLINKED, &view(180, 0, RenderStyle::WireframeTex));
    assert_eq!(at(&wire.diffuse, 0, 0), WIRE_EDGE);
}

#[test]
fn raymarch_hits_inner_surfaces_and_falls_back() {
    let cube = FaceSizes::uniform(16, 16);
    // A 4 × 4 column cut through the front right corner from Top (Down shows Top mirrored).
    let notch: Vec<Px> = (12..16)
        .flat_map(|u| (12..16).map(move |v| (Face::Top, u, v, CLEAR)))
        .collect();
    let pixels = with(
        every(
            &cube,
            &[Face::Top, Face::Front, Face::Back, Face::Right, Face::Left],
            W,
        ),
        &notch,
    );
    let samples = build(&cube, &pixels, None);
    let maps = draw(&samples, UNLINKED, &view(180, 0, RenderStyle::TexturedLit));
    // At x = 6 the ray passes the cut and meets the wall at z = 4. The march samples every
    // 0.45 from z = 8, and the bisection keeps the first solid sample when every midpoint is
    // empty: the hit is at z = 8 − 9 × 0.45.
    let range = 24.0 * 1.732;
    let norm_z = (-(8.0 - 9.0 * 0.45) + range * 0.5) / range;
    let level = clamp_byte(35.0 + (norm_z + 0.5 * 0.14) * 215.0);
    assert_eq!(level, 137);
    assert_eq!(at(&maps.depth, 6, 0), [137, 137, 137, 255]);

    // A one-voxel plane at x = 15: seen from yaw 90 its voxels have no gradient, so the normal
    // falls back to the hit position from the centre, which points along +x: Right.
    let plane = [
        every(&cube, &[Face::Left], W),
        every(&cube, &[Face::Right], M),
        columns(&cube, Face::Front, 15, 16, R),
        columns(&cube, Face::Top, 15, 16, Y),
        columns(&cube, Face::Down, 15, 16, T),
    ]
    .concat();
    let samples = build(&cube, &plane, None);
    let linked = LinkedSamples::new(&samples, UNLINKED);
    assert_eq!(carve(&linked, PIVOT_CENTER).solid_count(), 16 * 16);
    let maps = draw(&samples, UNLINKED, &view(90, 0, RenderStyle::TexturedFlat));
    assert_eq!(at(&maps.diffuse, 0, 0), M);
    assert_eq!(at(&maps.normal, 0, 0), [128, 128, 255, 255]);

    // With only one active pair the volume is a slab at the pivot, so the cached render must
    // carve with the view's pivot.
    let front = every(&cube, &[Face::Front], W);
    let samples = build(&cube, &front, None);
    let linked = LinkedSamples::new(&samples, UNLINKED);
    let v = View {
        pivot: [50, 50, 100],
        ..view(90, 0, RenderStyle::TexturedFlat)
    };
    let mut cache = VolumeCache::new();
    assert!(render_cached(&mut cache, &linked, &v) == draw(&samples, UNLINKED, &v));
    assert!(draw(&samples, UNLINKED, &v) != draw(&samples, UNLINKED, &View { pivot: [0; 3], ..v }));

    // Depth clamps: from a 32 box with the pivot at the front (z 0 %), Front is 32 nearer than
    // the centre, past the depth range of 32 × 1.732. A white texel adds its relief to 0
    // (35 + 0.07 × 215), a black one is held at 35.
    let big = FaceSizes::uniform(32, 32);
    let pixels = with(
        every(&big, &ALL_FACES, W),
        &columns(&big, Face::Front, 0, 16, [0, 0, 0, 255]),
    );
    let samples = build(&big, &pixels, None);
    let maps = draw(
        &samples,
        UNLINKED,
        &View {
            pivot: [50, 50, 0],
            ..view(180, 0, RenderStyle::TexturedLit)
        },
    );
    assert_eq!(maps.side(), 80);
    assert_eq!(at(&maps.depth, 8, 0), [50, 50, 50, 255]);
    assert_eq!(at(&maps.depth, -8, 0), [35, 35, 35, 255]);
}

#[test]
fn raymarch_gradient_reads_own_and_linked_colors() {
    let cube = FaceSizes::uniform(16, 16);
    let rest = every(
        &cube,
        &[Face::Top, Face::Down, Face::Front, Face::Right, Face::Left],
        W,
    );
    // A cut-out texel reads luma 0: u = 7 has it on the left and grey 100 on the right.
    let pixels = [
        rest.clone(),
        every(&cube, &[Face::Back], gray(100)),
        columns(&cube, Face::Back, 6, 7, [255, 255, 255, 16]),
    ]
    .concat();
    let maps = draw(
        &build(&cube, &pixels, None),
        UNLINKED,
        &view(0, 0, RenderStyle::TexturedLit),
    );
    assert_eq!(at(&maps.normal, -1, 0), [100, 128, 252, 255]);

    // A linked Back reads Front's colours mirrored, not its own: Back u = 6 is Front u = 9.
    let pixels = [
        every(&cube, &[Face::Top, Face::Down, Face::Right, Face::Left], W),
        every(&cube, &[Face::Front], gray(100)),
        columns(&cube, Face::Front, 9, 10, gray(200)),
    ]
    .concat();
    let maps = draw(
        &build(&cube, &pixels, None),
        [false, true, false],
        &view(0, 0, RenderStyle::TexturedLit),
    );
    assert_eq!(at(&maps.normal, -1, 0), [155, 128, 252, 255]);

    // The edge texel's neighbours are clamped after the mapping: at x = −8 Back u = 15 reads
    // u = 14 on its left and itself on its right. The edge voxel's normal is (−1, 0, −1)/√2.
    let depth = [
        every(&cube, &ALL_FACES, gray(128)),
        columns(&cube, Face::Back, 14, 15, gray(135)),
    ]
    .concat();
    let maps = draw(
        &build(&cube, &every(&cube, &ALL_FACES, W), Some(&depth)),
        UNLINKED,
        &view(0, 0, RenderStyle::TexturedLit),
    );
    let du = (135.0 - 128.0) / 255.0 * 1.45;
    let n = [
        std::f32::consts::FRAC_1_SQRT_2 + du,
        0.0,
        std::f32::consts::FRAC_1_SQRT_2 + 0.15,
    ];
    let len = (n[0] * n[0] + n[2] * n[2]).sqrt();
    let want = n.map(|c| clamp_byte((c / len * 0.5 + 0.5) * 255.0));
    assert_eq!(want, [211, 128, 224]);
    assert_eq!(at(&maps.normal, 8, 0), [211, 128, 224, 255]);
}
