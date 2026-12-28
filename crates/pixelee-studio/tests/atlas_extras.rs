// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{Project, png_codec};
use pixelee_core::{
    CelData, Depth, Image, Rect, Rgba, Slice, SliceBounds, SliceCenter, SliceKey, SlicePivot,
    Sprite, SpriteGrid, Tag, TagDirection,
};
use pixelee_studio::Session;
use pixelee_studio::atlas::{
    GridImport, GridLayout, GridSpacing, Input, Options, export, import_grid, import_grid_with,
};
use serde_json::{Value, json};
use std::path::Path;

const RED: Rgba = [200, 30, 30, 255];
const BLUE: Rgba = [30, 30, 200, 255];
const CLEAR: Rgba = [0; 4];

/// A 6 × 4 sprite: a red 2 × 2 square at 1,1, a blue pixel at 3,1, the red square again (not
/// linked), and an empty frame.
fn frames() -> Sprite {
    let mut sprite = Sprite::blank(6, 4, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    for duration in [250, 100, 100] {
        sprite.append_frame(duration).unwrap();
    }
    let square = [(1, 1), (2, 1), (1, 2), (2, 2)];
    for (frame, pixels, color) in [
        (0, &square[..], RED),
        (1, &[(3, 1)][..], BLUE),
        (2, &square[..], RED),
    ] {
        sprite.paint(frame, layer, pixels, color).unwrap();
    }
    sprite
}

struct Sheet {
    data: Value,
    image: Image,
}

impl Sheet {
    fn frames(&self) -> &Vec<Value> {
        self.data["frames"].as_array().unwrap()
    }

    fn rect(&self, index: usize, key: &str) -> Value {
        self.frames()[index][key].clone()
    }

    fn pixel(&self, x: u16, y: u16) -> Rgba {
        self.image.pixel(x, y).unwrap().try_into().unwrap()
    }
}

fn sheet_of(inputs: &[Input<'_>], options: Options) -> Sheet {
    let dir = tempfile::tempdir().unwrap();
    let options = Options {
        image: Some(dir.path().join("sheet.png")),
        data: Some(dir.path().join("sheet.json")),
        array: true,
        ..options
    };
    export(inputs, &options).unwrap();
    let data: Value =
        serde_json::from_slice(&std::fs::read(options.data.as_ref().unwrap()).unwrap()).unwrap();
    let decoded = png_codec::decode(&std::fs::read(options.image.as_ref().unwrap()).unwrap());
    let image = decoded.unwrap().render(0, None, false).unwrap();
    assert_eq!(
        data["meta"]["size"],
        json!({"w": image.width(), "h": image.height()})
    );
    Sheet { data, image }
}

fn input<'a>(sprite: &'a Sprite, path: &'a str) -> Input<'a> {
    Input {
        path: Path::new(path),
        sprite,
        layer: None,
        frames: (0, sprite.frames().len() as u16 - 1),
        tag: None,
        slice: None,
    }
}

fn sheet(sprite: &Sprite, options: Options) -> Sheet {
    sheet_of(&[input(sprite, "hero.ase")], options)
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Value {
    json!({"x": x, "y": y, "w": w, "h": h})
}

fn sources(sheet: &Sheet) -> Vec<Value> {
    (0..sheet.frames().len())
        .map(|index| sheet.rect(index, "spriteSourceSize"))
        .collect()
}

#[test]
fn sprite_sheet_extra_options_trim_cels_or_the_whole_sprite() {
    let sprite = frames();
    // Trimming cels cuts each frame to its content and leaves the empty one out.
    let cels = sheet(
        &sprite,
        Options {
            trim: true,
            ..Options::default()
        },
    );
    assert_eq!(
        sources(&cels),
        [rect(1, 1, 2, 2), rect(3, 1, 1, 1), rect(1, 1, 2, 2)]
    );
    assert!(cels.frames().iter().all(|frame| frame["trimmed"] == true));
    assert_eq!(cels.rect(1, "frame"), rect(2, 0, 1, 1));
    assert_eq!(cels.pixel(2, 0), BLUE);
    // Trimming the sprite cuts every frame to the union and keeps the empty one.
    let whole = sheet(
        &sprite,
        Options {
            trim_sprite: true,
            ..Options::default()
        },
    );
    assert_eq!(sources(&whole), vec![rect(1, 1, 3, 2); 4]);
    assert_eq!(whole.rect(1, "frame"), rect(3, 0, 3, 2));
    assert_eq!(whole.pixel(5, 0), BLUE);
    assert_eq!(whole.pixel(3, 0), CLEAR);
    assert_eq!(whole.rect(0, "sourceSize"), json!({"w": 6, "h": 4}));
    // Ignoring empty frames drops it; trimming cels as well wins.
    let ignored = sheet(
        &sprite,
        Options {
            trim_sprite: true,
            ignore_empty: true,
            ..Options::default()
        },
    );
    assert_eq!(sources(&ignored), vec![rect(1, 1, 3, 2); 3]);
    let both = sheet(
        &sprite,
        Options {
            trim: true,
            trim_sprite: true,
            ..Options::default()
        },
    );
    assert_eq!(sources(&both), sources(&cels));
    // The union spans every frame, whichever comes first.
    let first_two = Input {
        frames: (0, 1),
        ..input(&sprite, "hero.ase")
    };
    let union = sheet_of(
        &[first_two],
        Options {
            trim_sprite: true,
            ..Options::default()
        },
    );
    assert_eq!(sources(&union), vec![rect(1, 1, 3, 2); 2]);
    // A linked cel shares its source's trimmed place.
    let mut linked = frames();
    let layer = linked.layer_id_at(0).unwrap();
    let mut cel = linked.cel(0, layer).unwrap().clone();
    cel.data = CelData::Link(0);
    linked.set_cel(3, layer, cel).unwrap();
    let of_layer = Input {
        layer: Some(layer),
        ..input(&linked, "hero.ase")
    };
    let shared = sheet_of(
        &[of_layer],
        Options {
            trim: true,
            ..Options::default()
        },
    );
    assert_eq!(shared.rect(3, "spriteSourceSize"), rect(1, 1, 2, 2));
    assert_eq!(shared.rect(3, "frame"), shared.rect(0, "frame"));
    // A sprite with nothing drawn keeps its whole canvas.
    let empty = Sprite::blank(3, 2, Depth::Rgba).unwrap();
    let blank = sheet(
        &empty,
        Options {
            trim_sprite: true,
            ..Options::default()
        },
    );
    assert_eq!(sources(&blank), [rect(0, 0, 3, 2)]);
}

#[test]
fn sprite_sheet_extra_options_trim_by_grid() {
    let mut sprite = frames();
    let trim = |sprite: &Sprite, trim_sprite: bool| {
        sources(&sheet(
            sprite,
            Options {
                trim: !trim_sprite,
                trim_sprite,
                trim_by_grid: true,
                ..Options::default()
            },
        ))
    };
    // An empty grid trims as without it.
    sprite.set_grid(SpriteGrid::NONE);
    assert_eq!(
        trim(&sprite, false),
        [rect(1, 1, 2, 2), rect(3, 1, 1, 1), rect(1, 1, 2, 2)]
    );
    // Bounds grow to whole cells, clamped to the canvas.
    sprite.set_grid(SpriteGrid::new(0, 0, 4, 4));
    assert_eq!(
        trim(&sprite, false),
        [rect(0, 0, 4, 4), rect(0, 0, 4, 4), rect(0, 0, 4, 4)]
    );
    sprite.set_grid(SpriteGrid::new(1, 1, 2, 2));
    assert_eq!(
        trim(&sprite, false),
        [rect(1, 1, 2, 2), rect(3, 1, 2, 2), rect(1, 1, 2, 2)]
    );
    sprite.set_grid(SpriteGrid::new(0, 0, 4, 3));
    assert_eq!(trim(&sprite, false), vec![rect(0, 0, 4, 3); 3]);
    assert_eq!(trim(&sprite, true), vec![rect(0, 0, 4, 3); 4]);
    sprite.set_grid(SpriteGrid::new(0, 0, 5, 5));
    assert_eq!(trim(&sprite, false), vec![rect(0, 0, 5, 4); 3]);
    sprite.set_grid(SpriteGrid::new(2, 0, 2, 2));
    assert_eq!(
        trim(&sprite, false),
        [rect(0, 0, 4, 4), rect(2, 0, 2, 2), rect(0, 0, 4, 4)]
    );
    sprite.set_grid(SpriteGrid::new(-1, 0, 3, 2));
    assert_eq!(trim(&sprite, true), vec![rect(0, 0, 5, 4); 4]);
    // Without a trim the grid changes nothing.
    let plain = sheet(
        &sprite,
        Options {
            trim_by_grid: true,
            ..Options::default()
        },
    );
    assert_eq!(sources(&plain), vec![rect(0, 0, 6, 4); 4]);
}

#[test]
fn sprite_sheet_extra_options_extrude_edges() {
    let mut sprite = Sprite::blank(2, 1, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite.paint(0, layer, &[(0, 0)], RED).unwrap();
    sprite.paint(0, layer, &[(1, 0)], BLUE).unwrap();
    let extruded = sheet(
        &sprite,
        Options {
            extrude: true,
            ..Options::default()
        },
    );
    assert_eq!(extruded.rect(0, "frame"), rect(1, 1, 2, 1));
    assert_eq!((extruded.image.width(), extruded.image.height()), (4, 3));
    for y in 0..3 {
        let row: Vec<Rgba> = (0..4).map(|x| extruded.pixel(x, y)).collect();
        assert_eq!(row, [RED, RED, BLUE, BLUE], "row {y}");
    }
    // Cells keep their borders and spacing outside the extrusion.
    let mut two = sprite.clone();
    two.append_frame(100).unwrap();
    two.paint(1, layer, &[(0, 0), (1, 0)], BLUE).unwrap();
    let spaced = sheet(
        &two,
        Options {
            extrude: true,
            border: 1,
            shape: 2,
            ..Options::default()
        },
    );
    assert_eq!(spaced.rect(0, "frame"), rect(2, 2, 2, 1));
    assert_eq!(spaced.rect(1, "frame"), rect(8, 2, 2, 1));
    assert_eq!((spaced.image.width(), spaced.image.height()), (12, 5));
    assert_eq!(spaced.pixel(1, 1), RED);
    assert_eq!(spaced.pixel(0, 0), CLEAR);
    assert_eq!(spaced.pixel(10, 3), BLUE);
    assert_eq!(spaced.pixel(5, 2), CLEAR);
    // Inner padding sits inside the frame rect, so its clear edge is what extrudes.
    let padded = sheet(
        &sprite,
        Options {
            extrude: true,
            inner: 1,
            ..Options::default()
        },
    );
    assert_eq!(padded.rect(0, "frame"), rect(1, 1, 4, 3));
    assert_eq!(padded.pixel(2, 2), RED);
    assert_eq!(padded.pixel(0, 2), CLEAR);
    // Trimmed frames extrude their trimmed edges.
    let sprite = frames();
    let trimmed = sheet(
        &sprite,
        Options {
            trim: true,
            extrude: true,
            ..Options::default()
        },
    );
    assert_eq!(trimmed.rect(0, "frame"), rect(1, 1, 2, 2));
    assert_eq!(trimmed.rect(1, "frame"), rect(5, 1, 1, 1));
    assert_eq!(trimmed.rect(2, "frame"), rect(8, 1, 2, 2));
    assert_eq!((trimmed.image.width(), trimmed.image.height()), (11, 4));
    for (x, y, color) in [(0, 0, RED), (3, 3, RED), (4, 0, BLUE), (6, 2, BLUE)] {
        assert_eq!(trimmed.pixel(x, y), color, "{x},{y}");
    }
}

#[test]
fn sprite_sheet_extra_options_merge_duplicates() {
    let sprite = frames();
    let plain = sheet(&sprite, Options::default());
    assert_eq!(plain.image.width(), 24);
    let merged = sheet(
        &sprite,
        Options {
            merge_duplicates: true,
            ..Options::default()
        },
    );
    assert_eq!(merged.frames().len(), 4);
    assert_eq!(merged.rect(2, "frame"), merged.rect(0, "frame"));
    assert_eq!(merged.rect(3, "frame"), rect(12, 0, 6, 4));
    assert_eq!(merged.image.width(), 18);
    // Equal pixels at different places still share one cell, each keeping its own source rect.
    let mut moved = frames();
    let layer = moved.layer_id_at(0).unwrap();
    moved
        .paint(3, layer, &[(3, 2), (4, 2), (3, 3), (4, 3)], RED)
        .unwrap();
    let options = || Options {
        trim: true,
        merge_duplicates: true,
        ..Options::default()
    };
    let trimmed = sheet(&moved, options());
    assert_eq!(trimmed.rect(3, "frame"), trimmed.rect(0, "frame"));
    assert_eq!(trimmed.rect(3, "spriteSourceSize"), rect(3, 2, 2, 2));
    assert_eq!(trimmed.image.width(), 3);
    // Packed sheets and extruded cells merge the same way.
    let packed = sheet(
        &sprite,
        Options {
            layout: pixelee_studio::atlas::Layout::Packed,
            ..options()
        },
    );
    assert_eq!(packed.rect(2, "frame"), packed.rect(0, "frame"));
    let extruded = sheet(
        &moved,
        Options {
            extrude: true,
            ..options()
        },
    );
    assert_eq!(extruded.rect(3, "frame"), extruded.rect(0, "frame"));
    assert_eq!(extruded.image.width(), 7);
    // Different pixels of the same size stay apart.
    let mut recolored = frames();
    recolored.paint(2, layer, &[(1, 1)], BLUE).unwrap();
    let apart = sheet(
        &recolored,
        Options {
            merge_duplicates: true,
            ..Options::default()
        },
    );
    assert_ne!(apart.rect(2, "frame"), apart.rect(0, "frame"));
}

#[test]
fn sprite_sheet_extra_options_power_of_two_and_names() {
    let sprite = frames();
    let rounded = sheet(
        &sprite,
        Options {
            power_of_two: true,
            ..Options::default()
        },
    );
    assert_eq!(rounded.data["meta"]["size"], json!({"w": 32, "h": 4}));
    assert_eq!(rounded.rect(1, "frame"), rect(6, 0, 6, 4));
    let mut odd = Sprite::blank(3, 3, Depth::Rgba).unwrap();
    odd.append_frame(100).unwrap();
    let rounded = sheet(
        &odd,
        Options {
            power_of_two: true,
            border: 1,
            ..Options::default()
        },
    );
    assert_eq!(rounded.data["meta"]["size"], json!({"w": 8, "h": 8}));
    // `{duration}` is each frame's duration in milliseconds.
    let named = sheet(
        &sprite,
        Options {
            filename: "{title}-{frame}-{duration}ms".to_owned(),
            ..Options::default()
        },
    );
    let names: Vec<&str> = named
        .frames()
        .iter()
        .map(|frame| frame["filename"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "hero-0-100ms",
            "hero-1-250ms",
            "hero-2-100ms",
            "hero-3-100ms"
        ]
    );
}

fn tagged() -> Sprite {
    let mut sprite = frames();
    for (name, from, to, repeat) in [("walk", 0, 1, 2), ("idle", 2, 3, 0)] {
        let tag = Tag::new(name, from, to, TagDirection::PingPong, repeat, [0; 3]).unwrap();
        sprite.add_tag(tag).unwrap();
    }
    sprite
}

#[test]
fn sprite_sheet_json_schema_lists_tags_with_repeat_and_names() {
    let sprite = tagged();
    let listed = sheet(
        &sprite,
        Options {
            list_tags: true,
            ..Options::default()
        },
    );
    assert_eq!(
        listed.data["meta"]["frameTags"],
        json!([
            {"name": "walk", "from": 0, "to": 1, "direction": "pingpong", "repeat": "2"},
            {"name": "idle", "from": 2, "to": 3, "direction": "pingpong"},
        ])
    );
    let formatted = sheet(
        &sprite,
        Options {
            list_tags: true,
            tagname_format: "{title}/{tag}/{outertag}{duration}".to_owned(),
            ..Options::default()
        },
    );
    let names: Vec<&Value> = formatted.data["meta"]["frameTags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tag| &tag["name"])
        .collect();
    assert_eq!(names, [&json!("hero/walk/walk"), &json!("hero/idle/idle")]);
}

#[test]
fn sprite_sheet_json_schema_lists_slices_once() {
    let mut sprite = frames();
    let key = SliceKey::new(0, SliceBounds::new(1, 1, 3, 2))
        .with_center(SliceCenter::new(1, 0, 1, 2))
        .with_pivot(SlicePivot::new(2, 1));
    let mut door = Slice::with_keys("door", vec![key]);
    door.set_key(SliceKey::new(2, SliceBounds::new(0, 0, 2, 2)));
    door.set_key(SliceKey::new(3, SliceBounds::EMPTY));
    sprite.add_slice(door);
    let mut sign = Slice::with_keys("sign", vec![SliceKey::new(1, SliceBounds::new(4, 0, 2, 1))]);
    sign.set_color(Some([255, 128, 0, 255]));
    sign.user_data_mut().text = Some("exit".to_owned());
    sprite.add_slice(sign);
    let both = [input(&sprite, "hero.ase"), input(&sprite, "hero.ase")];
    let listed = sheet_of(
        &both,
        Options {
            list_slices: true,
            ..Options::default()
        },
    );
    assert_eq!(
        listed.data["meta"]["slices"],
        json!([
            {
                "name": "door",
                "color": "#0000ffff",
                "keys": [
                    {
                        "frame": 0,
                        "bounds": {"x": 1, "y": 1, "w": 3, "h": 2},
                        "center": {"x": 1, "y": 0, "w": 1, "h": 2},
                        "pivot": {"x": 2, "y": 1},
                    },
                    {"frame": 2, "bounds": {"x": 0, "y": 0, "w": 2, "h": 2}},
                ],
            },
            {
                "name": "sign",
                "color": "#ff8000ff",
                "data": "exit",
                "keys": [{"frame": 1, "bounds": {"x": 4, "y": 0, "w": 2, "h": 1}}],
            },
        ])
    );
    let unlisted = sheet(&sprite, Options::default());
    assert!(unlisted.data["meta"].get("slices").is_none());
}

#[test]
fn sprite_sheet_json_schema_keeps_the_documented_fields() {
    let sprite = tagged();
    let full = sheet(
        &sprite,
        Options {
            list_tags: true,
            list_layers: true,
            list_slices: true,
            ..Options::default()
        },
    );
    let frame = full.frames()[0].as_object().unwrap();
    let mut keys: Vec<&str> = frame.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "duration",
            "filename",
            "frame",
            "rotated",
            "sourceSize",
            "spriteSourceSize",
            "trimmed"
        ]
    );
    let meta = full.data["meta"].as_object().unwrap();
    for key in [
        "app",
        "version",
        "image",
        "format",
        "size",
        "scale",
        "frameTags",
        "layers",
        "slices",
    ] {
        assert!(meta.contains_key(key), "{key}");
    }
    assert_eq!(full.data["meta"]["format"], "RGBA8888");
    assert_eq!(full.data["meta"]["scale"], "1");
    assert_eq!(
        full.data["meta"]["layers"][0],
        json!({"name": "Layer 1", "opacity": 255, "blendMode": "normal"})
    );
}

/// A 5 × 3 sheet whose pixel at x,y has red 1 + x + 5y.
fn numbered() -> Sprite {
    let pixels = (1..=15).flat_map(|value| [value, 0, 0, 255]).collect();
    Sprite::from_image(Image::from_bytes(5, 3, Depth::Rgba, pixels).unwrap()).unwrap()
}

fn import(tile: (u16, u16), layout: GridLayout, partial: bool, spacing: GridSpacing) -> Vec<u8> {
    let mut session = Session::new(Project::new(numbered()));
    let grid = GridImport {
        frame: 0,
        tile: Rect {
            x: 0,
            y: 0,
            w: tile.0,
            h: tile.1,
        },
        layout,
        partial_tiles: partial,
    };
    import_grid_with(&mut session, grid, spacing)
        .unwrap()
        .unwrap();
    let sprite = session.sprite();
    let layer = sprite.layer_id_at(0).unwrap();
    (0..sprite.frames().len() as u16)
        .map(|frame| sprite.image(frame, layer).unwrap().pixel(0, 0).unwrap()[0])
        .collect()
}

#[test]
fn sprite_sheet_import_options_pad_and_limit_tiles() {
    let padded = GridSpacing {
        padding_x: 1,
        padding_y: 1,
        ..GridSpacing::default()
    };
    // Padding skips the pixels between tiles, for each sheet type.
    for (layout, expected) in [
        (GridLayout::Rows, &[1, 3, 5, 11, 13, 15][..]),
        (GridLayout::Columns, &[1, 11, 3, 13, 5, 15]),
        (GridLayout::Horizontal, &[1, 3, 5]),
        (GridLayout::Vertical, &[1, 11]),
    ] {
        assert_eq!(
            import((1, 1), layout, false, padded),
            expected,
            "{layout:?}"
        );
    }
    // Columns and rows limit the tiles taken; 0 takes all that fit.
    let limited = GridSpacing {
        columns: 2,
        rows: 1,
        ..padded
    };
    assert_eq!(import((1, 1), GridLayout::Rows, false, limited), [1, 3]);
    let wide = GridSpacing {
        columns: 9,
        ..padded
    };
    assert_eq!(
        import((1, 1), GridLayout::Rows, false, wide),
        [1, 3, 5, 11, 13, 15]
    );
    let rows = GridSpacing {
        rows: 2,
        ..GridSpacing::default()
    };
    assert_eq!(
        import((2, 1), GridLayout::Columns, false, rows),
        [1, 6, 3, 8]
    );
    // A last tile must fit whole unless partial tiles are taken.
    let gap = GridSpacing {
        padding_x: 2,
        ..GridSpacing::default()
    };
    assert_eq!(import((2, 3), GridLayout::Horizontal, false, gap), [1]);
    assert_eq!(import((2, 3), GridLayout::Horizontal, true, gap), [1, 5]);
    let fits = GridSpacing {
        padding_x: 1,
        ..GridSpacing::default()
    };
    assert_eq!(import((2, 3), GridLayout::Horizontal, false, fits), [1, 4]);
    // No spacing imports as `import_grid` does.
    let mut session = Session::new(Project::new(numbered()));
    let grid = GridImport {
        frame: 0,
        tile: Rect {
            x: 0,
            y: 0,
            w: 2,
            h: 1,
        },
        layout: GridLayout::Rows,
        partial_tiles: true,
    };
    import_grid(&mut session, grid).unwrap();
    let mut spaced = Session::new(Project::new(numbered()));
    import_grid_with(&mut spaced, grid, GridSpacing::default()).unwrap();
    assert!(session.sprite() == spaced.sprite());
}
