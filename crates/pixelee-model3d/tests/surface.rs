// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{Depth, Rect, Slice, SliceBounds, SliceKey, Sprite};
use pixelee_model3d::{
    Axis, CameraPreset, FACE_SIZE_MAX, Face, FaceSize, FaceSizes, MODEL_SIZE_MAX, ModelSize,
};

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

fn size(w: u32, h: u32) -> FaceSize {
    FaceSize { w, h }
}

fn slice(name: &str, keys: &[(u32, i32, i32, u32, u32)]) -> Slice {
    Slice::with_keys(
        name,
        keys.iter()
            .map(|&(frame, x, y, w, h)| SliceKey::new(frame, SliceBounds::new(x, y, w, h)))
            .collect(),
    )
}

#[test]
fn face_table_preserves_six_orientations() {
    let expected = [
        (
            Face::Top,
            "TOP",
            "Top",
            (0, 0),
            [168, 85, 247],
            (45, 60),
            Face::Down,
        ),
        (
            Face::Down,
            "DOWN",
            "Bottom",
            (0, 1),
            [244, 63, 94],
            (45, -60),
            Face::Top,
        ),
        (
            Face::Front,
            "FRONT",
            "Front",
            (1, 0),
            [0, 229, 255],
            (0, 0),
            Face::Back,
        ),
        (
            Face::Back,
            "BACK",
            "Back",
            (1, 1),
            [59, 130, 246],
            (180, 0),
            Face::Front,
        ),
        (
            Face::Right,
            "RIGHT",
            "Right",
            (2, 0),
            [245, 158, 11],
            (-90, 0),
            Face::Left,
        ),
        (
            Face::Left,
            "LEFT",
            "Left",
            (2, 1),
            [16, 185, 129],
            (90, 0),
            Face::Right,
        ),
    ];
    assert_eq!(Face::ALL.len(), expected.len());
    for (index, (face, slice_name, display, grid, [r, g, b], (yaw, pitch), opposite)) in
        expected.into_iter().enumerate()
    {
        assert_eq!(Face::ALL[index], face);
        assert_eq!(face.index(), index);
        assert_eq!(face.slice_name(), slice_name);
        assert_eq!(face.display_name(), display);
        assert_eq!(face.grid(), grid, "{face:?}");
        assert_eq!(face.color(), [r, g, b, 255], "{face:?}");
        assert_eq!(face.camera(), CameraPreset { yaw, pitch }, "{face:?}");
        assert_eq!(face.opposite(), opposite);
    }
}

/// The documented mapping as fractions of the model: Top X=u Z=v, Down X=u Z=1−v, Front X=u Y=v,
/// Back X=1−u Y=v, Right Z=1−u Y=v, Left Z=u Y=v.
fn documented_fractions(face: Face, u: f64, v: f64) -> [Option<f64>; 3] {
    match face {
        Face::Top => [Some(u), None, Some(v)],
        Face::Down => [Some(u), None, Some(1.0 - v)],
        Face::Front => [Some(u), Some(v), None],
        Face::Back => [Some(1.0 - u), Some(v), None],
        Face::Right => [None, Some(v), Some(1.0 - u)],
        Face::Left => [None, Some(v), Some(u)],
    }
}

#[test]
fn face_axes_and_aliases_resolve() {
    let mut sizes = FaceSizes::uniform(1, 1);
    sizes.set_model_size(ModelSize { x: 5, y: 3, z: 2 });
    let extent = [5, 3, 2];

    // A pixel in an asymmetric corner lands in the documented model corner.
    let corners = [
        (Face::Top, (0, 0), [Some(0), None, Some(0)]),
        (Face::Top, (4, 1), [Some(4), None, Some(1)]),
        (Face::Down, (0, 0), [Some(0), None, Some(1)]),
        (Face::Down, (4, 1), [Some(4), None, Some(0)]),
        (Face::Front, (0, 0), [Some(0), Some(0), None]),
        (Face::Front, (4, 2), [Some(4), Some(2), None]),
        (Face::Back, (0, 0), [Some(4), Some(0), None]),
        (Face::Back, (4, 2), [Some(0), Some(2), None]),
        (Face::Right, (0, 0), [None, Some(0), Some(1)]),
        (Face::Right, (1, 2), [None, Some(2), Some(0)]),
        (Face::Left, (0, 0), [None, Some(0), Some(0)]),
        (Face::Left, (1, 2), [None, Some(2), Some(1)]),
    ];
    for (face, (u, v), cell) in corners {
        let FaceSize { w, h } = sizes.get(face);
        assert_eq!(face.model_cell(u, v, w, h), cell, "{face:?} ({u}, {v})");
    }

    // Every pixel matches the fraction formula at its centre, and no two pixels share a cell.
    for face in Face::ALL {
        let FaceSize { w, h } = sizes.get(face);
        let mut seen = std::collections::HashSet::new();
        for v in 0..h {
            for u in 0..w {
                let cell = face.model_cell(u, v, w, h);
                let fu = (f64::from(u) + 0.5) / f64::from(w);
                let fv = (f64::from(v) + 0.5) / f64::from(h);
                let expected = documented_fractions(face, fu, fv);
                for axis in 0..3 {
                    let want = expected[axis].map(|f| (f * f64::from(extent[axis])).floor() as u32);
                    assert_eq!(cell[axis], want, "{face:?} ({u}, {v}) axis {axis}");
                }
                assert!(seen.insert(cell), "{face:?} ({u}, {v})");
            }
        }
        let depth = match face.depth_axis() {
            Axis::X => 0,
            Axis::Y => 1,
            Axis::Z => 2,
        };
        assert_eq!(face.model_cell(0, 0, w, h)[depth], None, "{face:?}");
        assert_eq!(face.depth_axis(), face.opposite().depth_axis());
    }
    assert_eq!(Face::Top.depth_axis(), Axis::Y);
    assert_eq!(Face::Front.depth_axis(), Axis::Z);
    assert_eq!(Face::Right.depth_axis(), Axis::X);

    for face in Face::ALL {
        let lower = face.slice_name().to_lowercase();
        for name in [
            face.slice_name().to_string(),
            face.display_name().to_string(),
            lower.clone(),
            format!("surface_{lower}"),
            format!("Surface_{}", face.slice_name()),
            format!("SURFACE_{lower}"),
            format!("face_{lower}"),
            format!("Face_{}", face.display_name()),
            lower
                .chars()
                .enumerate()
                .map(|(i, c)| {
                    if i % 2 == 0 {
                        c.to_ascii_uppercase()
                    } else {
                        c
                    }
                })
                .collect(),
        ] {
            assert_eq!(Face::from_name(&name), Some(face), "{name}");
        }
    }
    for name in [
        "bottom",
        "BOTTOM",
        "Surface_Bottom",
        "face_BoTtOm",
        "Bottom",
    ] {
        assert_eq!(Face::from_name(name), Some(Face::Down), "{name}");
    }
    for name in [
        "",
        "surface_",
        "face_",
        "middle",
        "tops",
        " top",
        "top ",
        "surface_face_top",
        "face_surface_top",
        "surfacetop",
        "Head:TOP",
        "Surface_TOP_Base",
        "up",
    ] {
        assert_eq!(Face::from_name(name), None, "{name:?}");
    }
}

#[test]
fn face_rect_uses_zero_key_or_grid() {
    // Without slices every face is a sixth of the canvas.
    let mut sprite = Sprite::blank(91, 41, Depth::Rgba).unwrap();
    let sizes = FaceSizes::from_sprite(&sprite);
    let layout = sizes.layout();
    for face in Face::ALL {
        assert_eq!(sizes.get(face), size(30, 20), "{face:?}");
    }
    assert_eq!(layout.face_rect(Face::Top), rect(0, 0, 30, 20));
    assert_eq!(layout.face_rect(Face::Down), rect(0, 20, 30, 20));
    assert_eq!(layout.face_rect(Face::Front), rect(30, 0, 30, 20));
    assert_eq!(layout.face_rect(Face::Back), rect(30, 20, 30, 20));
    assert_eq!(layout.face_rect(Face::Right), rect(60, 0, 30, 20));
    assert_eq!(layout.face_rect(Face::Left), rect(60, 20, 30, 20));
    assert_eq!(layout.sheet_size(), size(90, 40));

    // A canvas smaller than the grid still gives one-pixel faces.
    let tiny = Sprite::blank(2, 1, Depth::Rgba).unwrap();
    assert_eq!(FaceSizes::from_sprite(&tiny), FaceSizes::uniform(1, 1));
    assert_eq!(FaceSizes::from_slices(&[], 0, 0), FaceSizes::uniform(1, 1));

    // Frame-zero keys set the sizes; the key position does not matter.
    sprite.add_slice(slice(
        "Surface_Front",
        &[(0, 70, 3, 12, 9), (3, 0, 0, 40, 40)],
    ));
    sprite.add_slice(slice("bottom", &[(0, 0, 0, 8, 6)]));
    // No key at frame zero, an empty key and an unrelated slice all fall back.
    sprite.add_slice(slice("TOP", &[(2, 0, 0, 5, 5)]));
    sprite.add_slice(slice("BACK", &[(0, 0, 0, 0, 0)]));
    sprite.add_slice(slice("RIGHT", &[(0, 0, 0, 7, 0)]));
    sprite.add_slice(slice("Head:LEFT", &[(0, 0, 0, 3, 3)]));
    // The first matching slice wins.
    sprite.add_slice(slice("face_front", &[(0, 0, 0, 2, 2)]));
    let sizes = FaceSizes::from_sprite(&sprite);
    assert_eq!(sizes.get(Face::Front), size(12, 9));
    assert_eq!(sizes.get(Face::Down), size(8, 6));
    for face in [Face::Top, Face::Back, Face::Right, Face::Left] {
        assert_eq!(sizes.get(face), size(30, 20), "{face:?}");
    }
    // Each rect is the face's own size inside the exact grid, not the slice position.
    let layout = sizes.layout();
    assert_eq!(layout.columns(), [30, 30, 30]);
    assert_eq!(layout.rows(), [20, 20]);
    assert_eq!(layout.face_rect(Face::Front), rect(30, 0, 12, 9));
    assert_eq!(layout.face_rect(Face::Down), rect(0, 20, 8, 6));
}

#[test]
fn face_layout_uses_exact_sheet_bounds() {
    let mut sizes = FaceSizes::uniform(1, 1);
    for (face, w, h) in [
        (Face::Top, 5, 3),
        (Face::Down, 2, 7),
        (Face::Front, 4, 4),
        (Face::Back, 6, 1),
        (Face::Right, 3, 2),
        (Face::Left, 1, 5),
    ] {
        sizes.set(face, w, h);
    }
    let layout = sizes.layout();
    assert_eq!(layout.columns(), [5, 6, 3]);
    assert_eq!(layout.rows(), [4, 7]);
    assert_eq!(layout.sheet_size(), size(14, 11));
    let expected = [
        (Face::Top, rect(0, 0, 5, 3)),
        (Face::Down, rect(0, 4, 2, 7)),
        (Face::Front, rect(5, 0, 4, 4)),
        (Face::Back, rect(5, 4, 6, 1)),
        (Face::Right, rect(11, 0, 3, 2)),
        (Face::Left, rect(11, 4, 1, 5)),
    ];
    for (face, want) in expected {
        let got = layout.face_rect(face);
        assert_eq!(got, want, "{face:?}");
        // Each face starts its own cell and stays inside it.
        let (column, row) = face.grid();
        assert!(u32::from(got.w) <= layout.columns()[column]);
        assert!(u32::from(got.h) <= layout.rows()[row]);
    }
    assert_eq!(sizes.model_size(), ModelSize { x: 4, y: 4, z: 3 });

    // Face data keeps 1..=1024.
    sizes.set(Face::Top, 0, FACE_SIZE_MAX + 1);
    assert_eq!(sizes.get(Face::Top), size(1, FACE_SIZE_MAX));
    sizes.set(Face::Top, FACE_SIZE_MAX, 1);
    assert_eq!(sizes.get(Face::Top), size(FACE_SIZE_MAX, 1));
    assert_eq!(
        FaceSizes::uniform(0, 5000).get(Face::Left),
        size(1, FACE_SIZE_MAX)
    );
    let wide = [slice("front", &[(0, 0, 0, 2000, 1025)])];
    assert_eq!(
        FaceSizes::from_slices(&wide, 9, 4).get(Face::Front),
        size(FACE_SIZE_MAX, FACE_SIZE_MAX)
    );
    let largest = FaceSizes::uniform(FACE_SIZE_MAX, FACE_SIZE_MAX).layout();
    assert_eq!(
        largest.sheet_size(),
        size(3 * FACE_SIZE_MAX, 2 * FACE_SIZE_MAX)
    );
    assert_eq!(largest.face_rect(Face::Left), rect(2048, 1024, 1024, 1024));

    // Model fields keep 1..=256 and size all six faces from W, H and D.
    let mut sizes = FaceSizes::uniform(1, 1);
    sizes.set_model_size(ModelSize {
        x: 0,
        y: MODEL_SIZE_MAX + 1,
        z: MODEL_SIZE_MAX,
    });
    assert_eq!(
        sizes.model_size(),
        ModelSize {
            x: 1,
            y: MODEL_SIZE_MAX,
            z: MODEL_SIZE_MAX
        }
    );
    sizes.set_model_size(ModelSize { x: 7, y: 5, z: 3 });
    let linked = [
        (Face::Top, size(7, 3)),
        (Face::Down, size(7, 3)),
        (Face::Front, size(7, 5)),
        (Face::Back, size(7, 5)),
        (Face::Right, size(3, 5)),
        (Face::Left, size(3, 5)),
    ];
    for (face, want) in linked {
        assert_eq!(sizes.get(face), want, "{face:?}");
    }

    // A linked resize changes the sides the face shows and keeps the third.
    for (face, model) in [
        (Face::Top, ModelSize { x: 9, y: 5, z: 4 }),
        (Face::Down, ModelSize { x: 9, y: 5, z: 4 }),
        (Face::Front, ModelSize { x: 9, y: 4, z: 3 }),
        (Face::Back, ModelSize { x: 9, y: 4, z: 3 }),
        (Face::Right, ModelSize { x: 7, y: 4, z: 9 }),
        (Face::Left, ModelSize { x: 7, y: 4, z: 9 }),
    ] {
        let mut linked = sizes;
        linked.link(face, 9, 4);
        assert_eq!(linked.model_size(), model, "{face:?}");
        let mut expected = FaceSizes::uniform(1, 1);
        expected.set_model_size(model);
        assert_eq!(linked, expected, "{face:?}");
    }
    let mut linked = sizes;
    linked.link(Face::Front, 0, MODEL_SIZE_MAX + 44);
    assert_eq!(
        linked.model_size(),
        ModelSize {
            x: 1,
            y: MODEL_SIZE_MAX,
            z: 3
        }
    );
    linked.link(Face::Front, MODEL_SIZE_MAX, 1);
    assert_eq!(
        linked.model_size(),
        ModelSize {
            x: MODEL_SIZE_MAX,
            y: 1,
            z: 3
        }
    );
    linked.link(Face::Right, MODEL_SIZE_MAX + 1, 2);
    assert_eq!(
        linked.model_size(),
        ModelSize {
            x: MODEL_SIZE_MAX,
            y: 2,
            z: MODEL_SIZE_MAX
        }
    );

    // Only the new sides are clamped to the model limit; a larger kept side stays as it was.
    let mut large = FaceSizes::uniform(1, 1);
    large.set(Face::Front, 500, 300);
    large.set(Face::Right, 400, 300);
    large.link(Face::Right, 6, 2);
    assert_eq!(large.model_size(), ModelSize { x: 500, y: 2, z: 6 });
    assert_eq!(large.get(Face::Top), size(500, 6));
}
