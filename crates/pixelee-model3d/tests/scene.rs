// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{Depth, Image, Rgba};
use pixelee_model3d::{
    CUTOUT_TINT, ColumnLinks, Face, FaceSizes, GRID_LINE, LinkedSamples, OUTLINE_DEPTH,
    OUTLINE_DIFFUSE, OUTLINE_NORMAL, PIVOT_CENTER, PanelGrid, PriorityInput, RenderStyle,
    SceneObject, SheetImage, SheetInputs, SurfaceSamples, TOP_EDGE_TINT, View, Volume, WIRE_EDGE,
    band_shade, carve, clamp_byte, grid_lines, object_priorities, on_grid_line, render,
    render_scene,
};

const R: Rgba = [255, 0, 0, 255];
const G: Rgba = [0, 255, 0, 255];
const BL: Rgba = [0, 0, 255, 255];
const Y: Rgba = [255, 255, 0, 255];
const W: Rgba = [255, 255, 255, 255];
const CLEAR: Rgba = [0; 4];
const UNLINKED: ColumnLinks = [false; 3];

type Px = (Face, i32, i32, Rgba);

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

fn build(sizes: &FaceSizes, texture: &[Px]) -> SurfaceSamples {
    let layout = sizes.layout();
    let rects = Face::ALL.map(|f| layout.face_rect(f));
    let size = layout.sheet_size();
    let mut image = Image::blank(size.w as u16, size.h as u16, Depth::Rgba, 0).unwrap();
    for &(face, u, v, px) in texture {
        let r = rects[face.index()];
        image.set_pixel((r.x + u) as u16, (r.y + v) as u16, &px);
    }
    let texture = SheetImage::new(image, 0, 0).unwrap();
    let inputs = SheetInputs {
        base_layer: false,
        base: None,
        texture: Some(&texture),
        depth: None,
    };
    SurfaceSamples::sample(&inputs, &rects)
}

/// A 16 cube painted `px` on every face.
fn cube(px: Rgba) -> SurfaceSamples {
    let cube = FaceSizes::uniform(16, 16);
    build(&cube, &every(&cube, &Face::ALL, px))
}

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

fn at(image: &Image, dx: i32, dy: i32) -> Rgba {
    let c = i32::from(image.width()) / 2;
    px(image, c + dx, c + dy)
}

fn pixels(image: &Image) -> Vec<(i32, i32, Rgba)> {
    let side = i32::from(image.width());
    (0..side)
        .flat_map(|y| (0..side).map(move |x| (x, y)))
        .map(|(x, y)| (x, y, px(image, x, y)))
        .collect()
}

/// A carved object: the samples linked as given, and their volume.
struct Built<'a> {
    linked: LinkedSamples<'a>,
    volume: Volume,
}

fn carved(samples: &SurfaceSamples) -> Built<'_> {
    let linked = LinkedSamples::new(samples, UNLINKED);
    let volume = carve(&linked, PIVOT_CENTER);
    Built { linked, volume }
}

fn object<'a>(built: &'a Built<'a>, center: [f32; 3], priority: i32) -> SceneObject<'a> {
    SceneObject {
        samples: &built.linked,
        volume: &built.volume,
        center,
        priority,
        grids: true,
    }
}

#[test]
fn raymarch_cutouts_count_and_tint() {
    assert_eq!(CUTOUT_TINT, [255, 0, 255, 255]);
    // Back head on (yaw 0) with a 4 × 4 patch of faint texels at Back u, v 6..10.
    let sizes = FaceSizes::uniform(16, 16);
    let patch = |alpha: u8| -> Vec<Px> {
        (6..10)
            .flat_map(|v| (6..10).map(move |u| (Face::Back, u, v, [90, 60, 30, alpha])))
            .collect()
    };
    let with_patch = |alpha| [every(&sizes, &Face::ALL, W), patch(alpha)].concat();
    let faint = build(&sizes, &with_patch(16));
    let faint = carved(&faint);
    let scene = |v: &View| render_scene(&[object(&faint, [0.0; 3], 0)], v);

    let cut = scene(&view(0, 0, RenderStyle::TexturedFlat));
    assert_eq!(cut.cutout_px, 16);
    assert_eq!(at(&cut.maps.diffuse, 0, 0), CLEAR);
    assert_eq!(cut.object_px, vec![16 * 16 - 16]);
    // Counted with every style that cuts, not with Colored Faces or with cutouts off.
    for style in RenderStyle::ALL {
        let counted = scene(&view(0, 0, style)).cutout_px;
        let want = if style == RenderStyle::ColoredFaces {
            0
        } else {
            16
        };
        assert_eq!(counted, want, "{style:?}");
    }
    let kept = scene(&View {
        cutouts: false,
        ..view(0, 0, RenderStyle::TexturedFlat)
    });
    assert_eq!(kept.cutout_px, 0);
    assert_eq!(at(&kept.maps.diffuse, 0, 0), [90, 60, 30, 255]);
    // Show cut voxels: magenta in Diffuse only; the pixel counts as the object's.
    let shown = scene(&View {
        show_cutouts: true,
        ..view(0, 0, RenderStyle::TexturedLit)
    });
    assert_eq!(shown.cutout_px, 16);
    assert_eq!(at(&shown.maps.diffuse, 0, 0), CUTOUT_TINT);
    assert_eq!(at(&shown.maps.normal, 0, 0), CLEAR);
    assert_eq!(at(&shown.maps.depth, 0, 0), CLEAR);
    assert_eq!(shown.object_px, vec![16 * 16]);
    // At alpha 17 nothing is cut.
    let drawn = build(&sizes, &with_patch(17));
    let drawn = carved(&drawn);
    let solid = render_scene(
        &[object(&drawn, [0.0; 3], 0)],
        &view(0, 0, RenderStyle::TexturedFlat),
    );
    assert_eq!(solid.cutout_px, 0);
    assert_eq!(at(&solid.maps.diffuse, 0, 0), [90, 60, 30, 255]);

    // A hidden cut leaves the pixel to an object behind it; a shown one hides it.
    let behind = cube(G);
    let behind = carved(&behind);
    let pair = |v: &View| {
        render_scene(
            &[
                object(&faint, [0.0, 0.0, 0.0], 0),
                object(&behind, [0.0, 0.0, 20.0], 0),
            ],
            v,
        )
    };
    let through = pair(&view(0, 0, RenderStyle::TexturedFlat));
    assert_eq!(at(&through.maps.diffuse, 0, 0), G);
    assert_eq!(through.cutout_px, 16);
    assert_eq!(through.object_px, vec![16 * 16 - 16, 16]);
    let hidden = pair(&View {
        show_cutouts: true,
        ..view(0, 0, RenderStyle::TexturedFlat)
    });
    assert_eq!(at(&hidden.maps.diffuse, 0, 0), CUTOUT_TINT);
    assert_eq!(hidden.object_px, vec![16 * 16, 0]);
}

#[test]
fn raymarch_shades_only_quantize_diffuse() {
    // The band light: n·l made perceptual (^1/2.2), rounded to N levels, mapped into 0.55..1.
    for levels in 2..=8 {
        assert_eq!(band_shade(0.0, levels), 0.55);
        assert_eq!(band_shade(1.0, levels), 1.0);
    }
    let mid = 0.5_f32.powf(2.2);
    assert!((band_shade(mid, 3) - (0.55 + 0.5_f32.powf(2.2) * 0.45)).abs() < 1e-6);
    assert_eq!(band_shade(mid * 0.9, 2), 0.55);
    assert_eq!(band_shade(mid * 1.1, 2), 1.0);

    let white = cube(W);
    let white = carved(&white);
    let draw = |v: &View| render(&white.linked, &white.volume, v);
    let base = view(45, -30, RenderStyle::TexturedLit);
    let smooth = draw(&base);
    let mut smooth_levels: Vec<u8> = pixels(&smooth.diffuse)
        .iter()
        .filter(|p| p.2[3] != 0)
        .map(|p| p.2[0])
        .collect();
    smooth_levels.sort_unstable();
    smooth_levels.dedup();
    assert!(smooth_levels.len() > 8, "{smooth_levels:?}");
    for levels in 2..=8_u8 {
        let banded = draw(&View {
            shades: levels,
            ..base
        });
        assert!(banded.normal == smooth.normal && banded.depth == smooth.depth);
        assert!(banded.diffuse != smooth.diffuse, "{levels}");
        let allowed: Vec<u8> = (0..levels)
            .map(|k| {
                let band = f32::from(k) / f32::from(levels - 1);
                clamp_byte(255.0 * (0.55 + band.powf(2.2) * 0.45))
            })
            .collect();
        for (x, y, p) in pixels(&banded.diffuse) {
            if p[3] != 0 {
                assert!(
                    allowed.contains(&p[0]),
                    "{levels} {x} {y} {p:?} {allowed:?}"
                );
            }
        }
    }

    // Colored Faces takes the band shade too. Back head on: n·l = 0.66 is in the top band.
    let back = Face::Back.color();
    let colored = |shades| {
        at(
            &draw(&View {
                shades,
                ..view(0, 0, RenderStyle::ColoredFaces)
            })
            .diffuse,
            0,
            0,
        )
    };
    assert_eq!(colored(3), back);
    let k = 0.75 + 0.66 * 0.25;
    assert_eq!(
        colored(0),
        [0, 1, 2, 3].map(|c| if c == 3 {
            255
        } else {
            clamp_byte(f32::from(back[c]) * k)
        })
    );
    // As the C++, 9 or more is not banded, but Colored Faces then takes the smooth lit shade.
    let lit = 0.84 + 0.66 * 0.16;
    assert_eq!(
        colored(9),
        [0, 1, 2, 3].map(|c| if c == 3 {
            255
        } else {
            clamp_byte(f32::from(back[c]) * lit)
        })
    );
    // Wireframe's inner voxels take the band shade × 0.75. A notch cut from Top's corner (Down
    // shows Top mirrored) gives inner voxels from the front right.
    let sizes = FaceSizes::uniform(16, 16);
    let notch: Vec<Px> = (12..16)
        .flat_map(|u| (12..16).map(move |v| (Face::Top, u, v, CLEAR)))
        .collect();
    let notched = build(
        &sizes,
        &[
            every(
                &sizes,
                &[Face::Top, Face::Front, Face::Back, Face::Right, Face::Left],
                W,
            ),
            notch,
        ]
        .concat(),
    );
    let notched = carved(&notched);
    let wire = render(
        &notched.linked,
        &notched.volume,
        &View {
            shades: 3,
            ..view(-135, 0, RenderStyle::WireframeTex)
        },
    );
    let allowed: Vec<u8> = [0.0_f32, 0.5, 1.0]
        .iter()
        .map(|band| clamp_byte(255.0 * ((0.55 + band.powf(2.2) * 0.45) * 0.75)))
        .collect();
    assert_eq!(allowed, [105, 124, 191]);
    let inner: Vec<Rgba> = pixels(&wire.diffuse)
        .into_iter()
        .map(|p| p.2)
        .filter(|&p| p[3] != 0 && p != WIRE_EDGE)
        .collect();
    assert!(!inner.is_empty());
    for p in inner {
        assert!(allowed.contains(&p[0]), "{p:?}");
    }
    // A count of 1 is smooth.
    assert!(draw(&View { shades: 1, ..base }) == smooth);
}

#[test]
fn raymarch_outline_and_grids_preserve_maps() {
    assert_eq!(
        [OUTLINE_DIFFUSE, OUTLINE_NORMAL, OUTLINE_DEPTH, GRID_LINE],
        [
            [15, 23, 42, 255],
            [128, 128, 255, 255],
            [28, 28, 28, 255],
            [240, 240, 240, 255]
        ]
    );
    assert_eq!(TOP_EDGE_TINT, [253.0, 230.0, 138.0]);
    assert_eq!(
        PanelGrid::default(),
        PanelGrid {
            on: false,
            count_h: 4,
            spacing_h: 2,
            count_v: 4,
            spacing_v: 2,
        }
    );
    // The outline: empty pixels with a hit among their four neighbours, inside the outer ring.
    let sizes = FaceSizes::uniform(16, 16);
    let faces = [
        every(&sizes, &Face::ALL, BL),
        every(&sizes, &[Face::Top], Y),
        every(&sizes, &[Face::Front], R),
    ]
    .concat();
    let samples = build(&sizes, &faces);
    let built = carved(&samples);
    let draw = |v: &View| render(&built.linked, &built.volume, v);
    for (yaw, pitch, pivot) in [
        (0, 0, PIVOT_CENTER),
        (45, 30, PIVOT_CENTER),
        (0, 0, [-150, 50, 50]),
    ] {
        let plain = View {
            pivot,
            ..view(yaw, pitch, RenderStyle::TexturedFlat)
        };
        let bare = draw(&plain);
        let lined = draw(&View {
            outline: true,
            ..plain
        });
        let side = i32::from(bare.side());
        let hit = |x: i32, y: i32| {
            (0..side).contains(&x) && (0..side).contains(&y) && px(&bare.diffuse, x, y)[3] != 0
        };
        let mut outlined = 0;
        for (x, y, p) in pixels(&lined.diffuse) {
            let border = x == 0 || y == 0 || x == side - 1 || y == side - 1;
            let ring = !hit(x, y)
                && !border
                && (hit(x - 1, y) || hit(x + 1, y) || hit(x, y - 1) || hit(x, y + 1));
            if ring {
                assert_eq!(p, OUTLINE_DIFFUSE, "{x} {y}");
                assert_eq!(px(&lined.normal, x, y), OUTLINE_NORMAL);
                assert_eq!(px(&lined.depth, x, y), OUTLINE_DEPTH);
                outlined += 1;
            } else if !hit(x, y) {
                assert_eq!(p, CLEAR, "{x} {y}");
                assert_eq!(px(&lined.normal, x, y), CLEAR);
            } else {
                assert_eq!(px(&lined.normal, x, y), px(&bare.normal, x, y));
                assert_eq!(px(&lined.depth, x, y), px(&bare.depth, x, y));
            }
        }
        // Half the box is off the map when the pivot pushes it to the edge.
        assert!(outlined >= 32, "{yaw} {pitch} {outlined}");
        if pivot != PIVOT_CENTER {
            // The box reaches the left edge; the edge column itself is never outlined.
            assert!(hit(0, side / 2));
            assert!(!hit(0, side / 2 - 9) && px(&lined.diffuse, 0, side / 2 - 9) == CLEAR);
            assert!(
                !hit(1, side / 2 - 9) && px(&lined.diffuse, 1, side / 2 - 9) == OUTLINE_DIFFUSE
            );
        }
    }
    // Head on, the outline is the square's four sides without its corners.
    let lined = draw(&View {
        outline: true,
        ..view(0, 0, RenderStyle::TexturedFlat)
    });
    let ring = pixels(&lined.diffuse)
        .iter()
        .filter(|p| p.2 == OUTLINE_DIFFUSE)
        .count();
    assert_eq!(ring, 4 * 16);

    // Top pixels just above another face are tinted 32 % toward (253, 230, 138).
    let from_above = view(180, -30, RenderStyle::TexturedFlat);
    let bare = draw(&from_above);
    let lined = draw(&View {
        outline: true,
        ..from_above
    });
    let tint = |c: u8, t: f32| clamp_byte(f32::from(c) * 0.68 + t * 0.32);
    let edge = [
        tint(255, TOP_EDGE_TINT[0]),
        tint(255, TOP_EDGE_TINT[1]),
        tint(0, TOP_EDGE_TINT[2]),
        255,
    ];
    assert_eq!(edge, [254, 247, 44, 255]);
    let mut edges = 0;
    for (x, y, p) in pixels(&bare.diffuse) {
        if p == Y {
            let below = px(&bare.diffuse, x, y + 1);
            let want = if below == R { edge } else { Y };
            assert_eq!(px(&lined.diffuse, x, y), want, "{x} {y}");
            edges += usize::from(below == R);
        }
    }
    assert_eq!(edges, 16);

    // Grids: on Back (yaw 0), 4 cells with spacing 2 across 16 give cells of 2.5 and lines at
    // 2.5, 7 and 11.5: u = 2, 6, 7 and 11. Rows use the horizontal settings, here 2 cells, 0
    // spacing: a line at 8 lights v = 7 and 8.
    assert_eq!(grid_lines(16, 4, 2), Some(vec![2.5, 7.0, 11.5]));
    assert_eq!(grid_lines(16, 2, 0), Some(vec![8.0]));
    assert_eq!(grid_lines(16, 1, 5), Some(vec![]));
    assert_eq!(grid_lines(16, 9, 2), None);
    assert_eq!(grid_lines(16, 0, 2), None);
    assert_eq!(grid_lines(16, 3, -1), None);
    assert!(on_grid_line(2, 2.5) && !on_grid_line(1, 2.5) && !on_grid_line(3, 2.5));
    assert!(on_grid_line(6, 7.0) && on_grid_line(7, 7.0) && !on_grid_line(8, 7.0));
    let mut grids = [PanelGrid::default(); 6];
    grids[Face::Back.index()] = PanelGrid {
        on: true,
        count_h: 2,
        spacing_h: 0,
        count_v: 4,
        spacing_v: 2,
    };
    let plain = view(0, 0, RenderStyle::TexturedLit);
    let bare = draw(&plain);
    let gridded = draw(&View { grids, ..plain });
    assert!(gridded.normal == bare.normal && gridded.depth == bare.depth);
    // Head on at Back, pixel x shows u = x − centre + 8 and y shows v = y − centre + 8. Column
    // u = 0 lies on the box edge x = 8 and is not hit (S04), so the check starts at u = 1.
    for u in 1..16 {
        for v in 0..16 {
            let line = [2, 6, 7, 11].contains(&u) || [7, 8].contains(&v);
            let want = if line {
                GRID_LINE
            } else {
                at(&bare.diffuse, u - 8, v - 8)
            };
            assert_eq!(at(&gridded.diffuse, u - 8, v - 8), want, "{u} {v}");
        }
    }
    // Other faces keep their own grid; an off grid or one that does not fit draws nothing.
    let mut off = grids;
    off[Face::Back.index()].on = false;
    off[Face::Front.index()].on = true;
    assert!(
        draw(&View {
            grids: off,
            ..plain
        }) == bare
    );
    let mut unfit = grids;
    unfit[Face::Back.index()].count_v = 9;
    unfit[Face::Back.index()].count_h = 0;
    assert!(
        draw(&View {
            grids: unfit,
            ..plain
        }) == bare
    );
    // Only objects that take grids draw them.
    let no_grid = SceneObject {
        grids: false,
        ..object(&built, [0.0; 3], 0)
    };
    assert!(render_scene(&[no_grid], &View { grids, ..plain }).maps == bare);
    // With two objects, lines come from the first that takes grids and go on those only. A
    // 24 box without grids beside the 16 one: from 16 the lines are u = 2, 6, 7 and 11, all 16
    // rows (from 24 they would be u = 4, 10, 11 and 17).
    let big_sizes = FaceSizes::uniform(24, 24);
    let big = build(&big_sizes, &every(&big_sizes, &Face::ALL, BL));
    let big = carved(&big);
    let mut columns = [PanelGrid::default(); 6];
    columns[Face::Back.index()] = PanelGrid {
        on: true,
        count_h: 1,
        ..PanelGrid::default()
    };
    let pair = render_scene(
        &[
            SceneObject {
                grids: false,
                ..object(&big, [-20.0, 0.0, 0.0], 0)
            },
            object(&built, [12.0, 0.0, 0.0], 0),
        ],
        &View {
            grids: columns,
            ..plain
        },
    );
    let lines = pixels(&pair.maps.diffuse)
        .iter()
        .filter(|p| p.2 == GRID_LINE)
        .count();
    assert_eq!(lines, 4 * 16);
}

#[test]
fn raymarch_visibility_uses_depth_then_priority() {
    // Red at the origin and green along z, seen from yaw 180 (Front, the camera on +z).
    let red = cube(R);
    let red = carved(&red);
    let green = cube(G);
    let green = carved(&green);
    let front = view(180, 0, RenderStyle::TexturedFlat);
    let pair = |z: f32, red_prio: i32, green_prio: i32| {
        render_scene(
            &[
                object(&red, [0.0; 3], red_prio),
                object(&green, [0.0, 0.0, z], green_prio),
            ],
            &front,
        )
    };
    // A real depth gap: the nearer wins whatever the priority.
    let ahead = pair(4.0, 5, 0);
    assert_eq!(at(&ahead.maps.diffuse, 0, 0), G);
    assert_eq!(ahead.object_px, vec![0, 16 * 16]);
    let back = pair(-4.0, 0, 5);
    assert_eq!(at(&back.maps.diffuse, 0, 0), R);
    assert_eq!(back.object_px, vec![16 * 16, 0]);
    assert_eq!(at(&pair(1.0, 5, 0).maps.diffuse, 0, 0), G);
    // Within 0.5 the higher priority wins; on equal priority the first object stays.
    assert_eq!(at(&pair(0.3, 0, 1).maps.diffuse, 0, 0), G);
    assert_eq!(at(&pair(0.3, 1, 0).maps.diffuse, 0, 0), R);
    assert_eq!(at(&pair(0.3, 2, 1).maps.diffuse, 0, 0), R);
    assert_eq!(at(&pair(0.0, 0, 0).maps.diffuse, 0, 0), R);
    assert_eq!(at(&pair(-0.3, 0, 1).maps.diffuse, 0, 0), G);
    let swapped = render_scene(
        &[object(&green, [0.0; 3], 0), object(&red, [0.0; 3], 0)],
        &front,
    );
    assert_eq!(at(&swapped.maps.diffuse, 0, 0), G);

    // Side by side, each object keeps its own pixels and the camera frames both.
    let apart = render_scene(
        &[
            object(&red, [-10.0, 0.0, 0.0], 0),
            object(&green, [10.0, 0.0, 0.0], 0),
        ],
        &front,
    );
    assert_eq!(apart.object_px, vec![16 * 16, 16 * 16]);
    assert_eq!(apart.maps.side(), 2 * 36 + 16);
    assert_eq!(at(&apart.maps.diffuse, -10, 0), R);
    assert_eq!(at(&apart.maps.diffuse, 10, 0), G);
    let reversed = render_scene(
        &[
            object(&green, [10.0, 0.0, 0.0], 0),
            object(&red, [-10.0, 0.0, 0.0], 0),
        ],
        &front,
    );
    assert!(reversed.maps == apart.maps);
    assert_eq!(reversed.object_px, vec![16 * 16, 16 * 16]);
    // The camera centres on the objects: one object anywhere renders as at the origin.
    let alone = |center| render_scene(&[object(&red, center, 0)], &front).maps;
    assert!(alone([10.0, 4.0, 0.0]) == alone([0.0; 3]));
    // With no objects the map has the smallest size, 64, and nothing in it.
    let empty = render_scene(&[], &View::default());
    assert_eq!(empty.maps.side(), 64);
    assert!(pixels(&empty.maps.diffuse).iter().all(|p| p.2 == CLEAR));
    assert_eq!((empty.cutout_px, empty.object_px.len()), (0, 0));

    // Priorities: a manual rank beats Auto and the higher rank wins; among Auto the smaller
    // volume is in front, then the later created.
    let auto = |volume, order| PriorityInput {
        rank: None,
        volume,
        order,
    };
    let ranked = |rank, volume, order| PriorityInput {
        rank: Some(rank),
        volume,
        order,
    };
    assert_eq!(
        object_priorities(&[auto(100, 0), auto(50, 1), auto(50, 2)]),
        vec![0, 1, 2]
    );
    assert_eq!(
        object_priorities(&[auto(50, 2), auto(50, 1), auto(100, 0)]),
        vec![2, 1, 0]
    );
    assert_eq!(
        object_priorities(&[ranked(0, 1000, 0), auto(1, 1)]),
        vec![1, 0]
    );
    assert_eq!(
        object_priorities(&[ranked(5, 1, 0), ranked(2, 1, 1)]),
        vec![1, 0]
    );
    assert_eq!(
        object_priorities(&[ranked(3, 10, 0), ranked(3, 5, 1), ranked(3, 5, 2)]),
        vec![0, 1, 2]
    );
    assert!(object_priorities(&[]).is_empty());
    // and they decide the tie: the later-created of two equal Auto objects is in front.
    let p = object_priorities(&[auto(4096, 0), auto(4096, 1)]);
    assert_eq!(at(&pair(0.0, p[0], p[1]).maps.diffuse, 0, 0), G);
}
