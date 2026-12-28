// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{Project, png_codec};
use pixelee_core::{Cel, Depth, Image, Layer, PaletteEntry, Rect, Sprite, Tag, TagDirection};
use pixelee_studio::Session;
use pixelee_studio::atlas::{GridImport, GridLayout, Input, Layout, Options, export, import_grid};
use serde_json::{Value, json};
use std::path::Path;

fn rgba_sheet() -> Sprite {
    let pixels = (1..=15).flat_map(|value| [value, 0, 0, 255]).collect();
    Sprite::from_image(Image::from_bytes(5, 3, Depth::Rgba, pixels).unwrap()).unwrap()
}

fn frame_marker(sprite: &Sprite, frame: u16) -> u8 {
    let layer = sprite.layer_id_at(0).unwrap();
    sprite.image(frame, layer).unwrap().pixel(0, 0).unwrap()[0]
}

fn grid(layout: GridLayout, partial_tiles: bool) -> GridImport {
    GridImport {
        frame: 0,
        tile: Rect {
            x: 0,
            y: 0,
            w: 2,
            h: 1,
        },
        layout,
        partial_tiles,
    }
}

#[test]
fn grid_import_follows_each_libresprite_traversal_order() {
    let cases: &[(GridLayout, bool, &[u8])] = &[
        (GridLayout::Horizontal, true, &[1, 3, 5]),
        (GridLayout::Vertical, false, &[1, 6, 11]),
        (GridLayout::Rows, true, &[1, 3, 5, 6, 8, 10, 11, 13, 15]),
        (GridLayout::Columns, true, &[1, 6, 11, 3, 8, 13]),
    ];
    for (layout, partial, markers) in cases {
        let mut document = Session::new(Project::new(rgba_sheet()));
        import_grid(&mut document, grid(*layout, *partial))
            .unwrap()
            .unwrap();
        let sprite = document.sprite();
        assert_eq!(
            (sprite.width, sprite.height, sprite.layers()[0].name()),
            (2, 1, "Sprite Sheet")
        );
        assert_eq!(sprite.frames().len(), markers.len());
        let actual: Vec<_> = (0..markers.len() as u16)
            .map(|frame| frame_marker(sprite, frame))
            .collect();
        assert_eq!(&actual, markers);
    }
}

#[test]
fn indexed_grid_import_retains_palette_clips_edges_and_undoes_in_one_step() {
    let pixels = Image::from_bytes(3, 2, Depth::Indexed, vec![1, 2, 3, 3, 2, 1]).unwrap();
    let mut original = Sprite::from_image(pixels.clone()).unwrap();
    let layer = original.layer_id_at(0).unwrap();
    let frame = original.append_frame(175).unwrap();
    original.set_cel(frame, layer, Cel::image(pixels)).unwrap();
    original.set_frame_duration(0, 80).unwrap();
    original.transparent = 2;
    let palette = vec![
        PaletteEntry {
            color: [50, 12, 1, 255],
            name: None,
        },
        PaletteEntry {
            color: [20, 45, 10, 255],
            name: None,
        },
        PaletteEntry {
            color: [0, 0, 0, 0],
            name: None,
        },
        PaletteEntry {
            color: [12, 20, 60, 255],
            name: Some("Blue".into()),
        },
    ];
    original.palettes.insert(1, palette.clone());
    let mut session = Session::new(Project::new(original.clone()));
    let spec = GridImport {
        frame: 1,
        tile: Rect {
            x: 0,
            y: 0,
            w: 2,
            h: 2,
        },
        ..grid(GridLayout::Rows, true)
    };
    import_grid(&mut session, spec).unwrap().unwrap();
    let sprite = session.sprite();
    assert_eq!(sprite.palette(0), palette);
    let layer = sprite.layer_id_at(0).unwrap();
    assert_eq!(sprite.image(1, layer).unwrap().to_bytes(), [3, 2, 1, 2]);
    assert_eq!(sprite.frames()[0].duration(), 80);
    assert_eq!(sprite.frames()[1].duration(), 175);
    assert!(session.dirty());
    session.undo().unwrap();
    assert_eq!(session.sprite(), &original);
    assert!(session.undo().is_none());
    session.redo().unwrap();
    assert_eq!(session.sprite().frames().len(), 2);
}

#[test]
fn empty_grid_and_invalid_frame_do_not_change_a_document() {
    let original = rgba_sheet();
    let mut document = Session::new(Project::new(original.clone()));
    let no_tiles = GridImport {
        tile: Rect {
            x: 5,
            y: 0,
            w: 2,
            h: 2,
        },
        ..grid(GridLayout::Rows, false)
    };
    assert!(import_grid(&mut document, no_tiles).is_err());
    let bad_frame = GridImport {
        frame: 1,
        ..grid(GridLayout::Rows, false)
    };
    assert!(import_grid(&mut document, bad_frame).is_err());
    let oversized = GridImport {
        tile: Rect {
            x: i32::MIN,
            y: 0,
            w: 1,
            h: 1,
        },
        ..grid(GridLayout::Rows, false)
    };
    assert!(import_grid(&mut document, oversized).is_err());
    assert_eq!(document.sprite(), &original);
    assert_eq!(document.revision(), 0);
    assert!(document.undo().is_none());
}

fn animation() -> Sprite {
    let mut sprite = Sprite::blank(2, 1, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    for (frame, value) in (0..4).zip([40, 70, 90, 150]) {
        if frame > 0 {
            sprite.append_frame(100).unwrap();
        }
        let pixels = [value, 0, 0, 255].repeat(2);
        let image = Image::from_bytes(2, 1, Depth::Rgba, pixels).unwrap();
        sprite.set_cel(frame, layer, Cel::image(image)).unwrap();
    }
    sprite
}

fn export_metadata(sprite: &Sprite, frames: (u16, u16), options: Options) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let options = Options {
        image: Some(dir.path().join("sheet.png")),
        data: Some(dir.path().join("sheet.json")),
        ..options
    };
    let entry = Input {
        path: Path::new("walk.ase"),
        sprite,
        layer: None,
        frames,
        tag: None,
        slice: None,
    };
    export(&[entry], &options).unwrap();
    let json: Value =
        serde_json::from_slice(&std::fs::read(options.data.unwrap()).unwrap()).unwrap();
    let image = png_codec::decode(&std::fs::read(options.image.unwrap()).unwrap()).unwrap();
    assert_eq!(
        json["meta"]["size"],
        json!({"w": image.width, "h": image.height})
    );
    json
}

#[test]
fn single_axis_sheet_constraints_wrap_and_tighten_to_the_contents() {
    let sprite = animation();
    for (layout, limits, expected, second) in [
        (Layout::Rows, (3, 0), (2, 4), (0, 1)),
        (Layout::Columns, (0, 3), (4, 3), (0, 1)),
        (Layout::Vertical, (0, 0), (8, 1), (2, 0)),
        (Layout::Vertical, (2, 4), (2, 4), (0, 1)),
    ] {
        let data = export_metadata(
            &sprite,
            (0, 3),
            Options {
                layout,
                width: limits.0,
                height: limits.1,
                array: true,
                ..Options::default()
            },
        );
        assert_eq!(
            data["meta"]["size"],
            json!({"w": expected.0, "h": expected.1})
        );
        assert_eq!(
            data["frames"][1]["frame"],
            json!({"x": second.0, "y": second.1, "w": 2, "h": 1})
        );
    }
}

#[test]
fn per_tag_layout_breaks_at_tag_boundaries_and_clips_the_selected_range() {
    let mut sprite = animation();
    for (name, from, to) in [("Idle", 0, 1), ("Run", 2, 3)] {
        sprite
            .add_tag(Tag::new(name, from, to, TagDirection::Forward, 0, [0; 3]).unwrap())
            .unwrap();
    }
    let data = export_metadata(
        &sprite,
        (1, 3),
        Options {
            per_tag: true,
            array: true,
            border: 1,
            shape: 1,
            ..Options::default()
        },
    );
    let frames = data["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0]["filename"], "walk #Idle.ase");
    assert_eq!(frames[1]["filename"], "walk #Run 0.ase");
    assert_eq!(frames[0]["frame"], json!({"x": 1, "y": 1, "w": 2, "h": 1}));
    assert_eq!(frames[1]["frame"], json!({"x": 4, "y": 1, "w": 2, "h": 1}));
    assert_eq!(frames[2]["frame"], json!({"x": 4, "y": 3, "w": 2, "h": 1}));
}

#[test]
fn layer_metadata_reports_stored_opacity_for_legacy_sprite_flags() {
    let mut sprite = animation();
    let top = sprite.add_layer(Layer::image("Overlay"), 0).unwrap();
    sprite
        .edit_layer(top, |layer| layer.set_opacity(171))
        .unwrap();
    sprite.layer_opacity_valid = false;
    let data = export_metadata(
        &sprite,
        (0, 3),
        Options {
            list_layers: true,
            ..Options::default()
        },
    );
    assert_eq!(data["meta"]["layers"][1]["opacity"], 171);
}

#[test]
fn invalid_export_range_fails_without_publishing_files() {
    let sprite = animation();
    let tempfile = tempfile::tempdir().unwrap();
    let image = tempfile.path().join("sheet.png");
    let options = Options {
        image: Some(image.clone()),
        ..Options::default()
    };
    let input = Input {
        path: Path::new("walk.ase"),
        sprite: &sprite,
        layer: None,
        frames: (0, 4),
        tag: None,
        slice: None,
    };
    assert!(export(&[input], &options).is_err());
    assert!(!image.exists());
}

#[test]
fn grayscale_grid_import_preserves_value_and_alpha() {
    let sheet = Image::from_bytes(3, 1, Depth::Grayscale, vec![55, 255, 40, 150, 70, 255]).unwrap();
    let mut session = Session::new(Project::new(Sprite::from_image(sheet).unwrap()));
    let import = GridImport {
        tile: Rect {
            x: 1,
            y: 0,
            w: 1,
            h: 1,
        },
        ..grid(GridLayout::Horizontal, false)
    };
    import_grid(&mut session, import).unwrap().unwrap();
    let sprite = session.sprite();
    let layer = sprite.layer_id_at(0).unwrap();
    assert_eq!(sprite.depth, Depth::Grayscale);
    assert_eq!(sprite.image(0, layer).unwrap().to_bytes(), [40, 150]);
    assert_eq!(sprite.image(1, layer).unwrap().to_bytes(), [70, 255]);
}

#[test]
fn hash_metadata_preserves_capture_order_and_rejects_duplicate_names() {
    let mut sprite = animation();
    for _ in 4..12 {
        sprite.append_frame(100).unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sheet.json");
    let mut options = Options {
        data: Some(path.clone()),
        ..Options::default()
    };
    let input = Input {
        path: Path::new("walk.ase"),
        sprite: &sprite,
        layer: None,
        frames: (0, 11),
        tag: None,
        slice: None,
    };
    export(&[input], &options).unwrap();
    let raw = std::fs::read_to_string(&path).unwrap();
    for (a, b) in [(0, 1), (2, 9), (9, 10), (10, 11)] {
        assert!(
            raw.find(&format!("\"walk {a}.ase\"")).unwrap()
                < raw.find(&format!("\"walk {b}.ase\"")).unwrap()
        );
    }
    let json: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(json["frames"].as_object().unwrap().len(), 12);
    options.filename = "duplicate".into();
    assert!(export(&[input], &options).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
}

#[test]
fn sprite_sheet_export_excludes_reference_layer_pixels() {
    let mut sprite = Sprite::blank(2, 1, Depth::Rgba).unwrap();
    let base = sprite.layer_id_at(0).unwrap();
    sprite.paint(0, base, &[(0, 0)], [10, 20, 30, 255]).unwrap();
    let ref_id = sprite.add_reference_layer().unwrap();
    sprite
        .init_reference_pixels(
            0,
            ref_id,
            &[((0, 0), [255, 0, 0, 255]), ((1, 0), [0, 255, 0, 255])],
        )
        .unwrap();

    let dir = tempfile::tempdir().unwrap();
    let sheet_path = dir.path().join("sheet.png");
    let options = Options {
        image: Some(sheet_path.clone()),
        ..Options::default()
    };
    let input = Input {
        path: Path::new("ref.ase"),
        sprite: &sprite,
        layer: None,
        frames: (0, 0),
        tag: None,
        slice: None,
    };
    export(&[input], &options).unwrap();
    let exported = png_codec::decode(&std::fs::read(&sheet_path).unwrap()).unwrap();
    let exported_img = exported.render(0, None, false).unwrap();
    assert_eq!(exported_img.pixel(0, 0), Some([10, 20, 30, 255].as_slice()));
    assert_eq!(exported_img.pixel(1, 0), Some([0, 0, 0, 0].as_slice()));
}
