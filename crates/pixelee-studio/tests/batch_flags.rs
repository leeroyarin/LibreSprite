// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{
    Cel, Depth, Image, Layer, Slice, SliceBounds, SliceKey, Sprite, SpriteGrid, Tag, TagDirection,
    Tileset,
};
use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};

const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 200, 0, 255];

fn studio(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pixelee-studio"))
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .current_dir(dir)
        .arg("--batch")
        .args(args)
        .output()
        .unwrap()
}

fn run(dir: &Path, args: &[&str]) -> String {
    let output = studio(dir, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn fail(dir: &Path, args: &[&str]) -> String {
    let output = studio(dir, args);
    assert!(!output.status.success(), "{args:?} should fail");
    String::from_utf8(output.stderr).unwrap()
}

fn red(frame: u16) -> [u8; 4] {
    [60 * (frame as u8 + 1), 0, 0, 255]
}

fn dot(color: [u8; 4], x: i16, y: i16) -> Cel {
    let mut cel = Cel::image(Image::from_bytes(1, 1, Depth::Rgba, color.to_vec()).unwrap());
    cel.x = x;
    cel.y = y;
    cel
}

/// A 4×4 sprite with three frames, a grid of 2×2 cells, a group, nested tags
/// and a slice. Back draws a frame-coloured dot at (0, 0), Front a blue dot at
/// (3, 3) inside Group, and Extra a green dot at (1, 0).
fn hero(path: &Path) {
    let mut sprite = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    sprite.set_grid(SpriteGrid::new(0, 0, 2, 2));
    for duration in [100, 110, 120] {
        sprite.append_frame(duration).unwrap();
    }
    let back = sprite.add_layer(Layer::image("Back"), 0).unwrap();
    sprite.add_layer(Layer::group("Group"), 0).unwrap();
    let front = sprite.add_layer(Layer::image("Front"), 1).unwrap();
    let extra = sprite.add_layer(Layer::image("Extra"), 0).unwrap();
    for frame in 0..3 {
        sprite.set_cel(frame, back, dot(red(frame), 0, 0)).unwrap();
        sprite.set_cel(frame, front, dot(BLUE, 3, 3)).unwrap();
        sprite.set_cel(frame, extra, dot(GREEN, 1, 0)).unwrap();
    }
    for tag in [
        Tag::new("all", 0, 2, TagDirection::Forward, 0, [0; 3]).unwrap(),
        Tag::new("walk", 0, 1, TagDirection::Forward, 2, [0; 3]).unwrap(),
        Tag::new("jump", 2, 2, TagDirection::Forward, 0, [0; 3]).unwrap(),
    ] {
        sprite.add_tag(tag).unwrap();
    }
    sprite.add_slice(Slice::with_keys(
        "hit",
        vec![SliceKey::new(0, SliceBounds::new(1, 1, 2, 2))],
    ));
    Project::new(sprite).save(path).unwrap();
}

fn open(path: &Path) -> Sprite {
    Project::open(path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .sprite
}

fn pixel(sprite: &Sprite, frame: u16, x: u16, y: u16) -> [u8; 4] {
    let image = sprite.render(frame, None, false).unwrap();
    image.pixel(x, y).unwrap().try_into().unwrap()
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn setup() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    hero(&directory.path().join("hero.ase"));
    directory
}

#[test]
fn cli_upstream_flags_shape_the_sheet() {
    let directory = setup();
    let dir = directory.path();

    let sheet = |args: &[&str]| {
        let mut all = vec!["hero.ase"];
        all.extend_from_slice(args);
        all.extend_from_slice(&["--sheet", "sheet.png", "--format", "json-array"]);
        json(&run(dir, &all))
    };
    let size = |data: &Value| {
        (
            data["meta"]["size"]["w"].clone(),
            data["meta"]["size"]["h"].clone(),
        )
    };

    let data = sheet(&["--sheet-columns", "2"]);
    assert_eq!(size(&data), (8.into(), 8.into()));
    assert_eq!(data["frames"][2]["frame"]["y"], 4);
    let data = sheet(&["--sheet-rows", "2"]);
    assert_eq!(size(&data), (8.into(), 8.into()));
    assert_eq!(data["frames"][2]["frame"]["x"], 4);
    let data = sheet(&["--sheet-rows", "1"]);
    assert_eq!(size(&data), (12.into(), 4.into()));
    let data = json(&run(
        dir,
        &[
            "hero.ase",
            "hero.ase",
            "--sheet-columns",
            "2",
            "--sheet",
            "sheet.png",
            "--format",
            "json-array",
        ],
    ));
    assert_eq!(size(&data), (8.into(), 12.into()));
    assert_eq!(data["frames"][4]["frame"]["y"], 8);

    let data = sheet(&["--power-of-two-size"]);
    assert_eq!(size(&data), (16.into(), 4.into()));
    let data = sheet(&["--extrude"]);
    assert_eq!(data["frames"][0]["frame"]["x"], 1);

    let data = json(&run(
        dir,
        &[
            "--ignore-layer",
            "Front",
            "hero.ase",
            "--trim-sprite",
            "--sheet",
            "sheet.png",
            "--format",
            "json-array",
        ],
    ));
    assert_eq!(data["frames"][0]["frame"]["w"], 2);
    assert_eq!(data["frames"][0]["frame"]["h"], 1);
    let data = json(&run(
        dir,
        &[
            "--ignore-layer",
            "Front",
            "hero.ase",
            "--trim-sprite",
            "--trim-by-grid",
            "--sheet",
            "sheet.png",
            "--format",
            "json-array",
        ],
    ));
    assert_eq!(data["frames"][0]["frame"]["h"], 2);

    let data = json(&run(
        dir,
        &[
            "hero.ase",
            "hero.ase",
            "--merge-duplicates",
            "--sheet",
            "sheet.png",
            "--format",
            "json-array",
        ],
    ));
    assert_eq!(data["frames"][3]["frame"], data["frames"][0]["frame"]);
    assert_eq!(size(&data), (12.into(), 4.into()));

    let data = json(&run(
        dir,
        &[
            "--tag",
            "jump",
            "hero.ase",
            "--sheet",
            "sheet.png",
            "--format",
            "json-array",
        ],
    ));
    assert_eq!(data["frames"].as_array().unwrap().len(), 1);
    assert_eq!(data["frames"][0]["duration"], 120);

    let data = sheet(&["--list-tags", "--tagname-format", "{title}-{tag}"]);
    assert_eq!(data["meta"]["frameTags"][1]["name"], "hero-walk");
}

#[test]
fn cli_upstream_flags_list_layers_groups_and_slices() {
    let directory = setup();
    let dir = directory.path();
    let output = run(
        dir,
        &[
            "--list-layer-hierarchy",
            "--list-slices",
            "--noinapp",
            "hero.ase",
            "--data",
            "data.json",
        ],
    );
    assert_eq!(output, "Back\nGroup\nGroup/Front\nExtra\nhit\n");
    let data = json(&std::fs::read_to_string(dir.join("data.json")).unwrap());
    let layers = data["meta"]["layers"].as_array().unwrap();
    assert_eq!(layers[2]["name"], "Front");
    assert_eq!(layers[2]["group"], "Group");
    assert!(layers[0].get("group").is_none());
    assert_eq!(data["meta"]["slices"][0]["name"], "hit");

    // Hidden layers stay out of the printed hierarchy.
    let output = run(
        dir,
        &[
            "--ignore-layer",
            "Front",
            "--list-layer-hierarchy",
            "hero.ase",
            "--list-layers",
            "hero.ase",
            "--data",
            "data.json",
            "--format",
            "json-array",
        ],
    );
    assert_eq!(output, "Back\nGroup\nExtra\nBack\nGroup\nFront\nExtra\n");

    // A plain layer list names no group.
    run(dir, &["--list-layers", "hero.ase", "--data", "plain.json"]);
    let data = json(&std::fs::read_to_string(dir.join("plain.json")).unwrap());
    assert!(data["meta"]["layers"][2].get("group").is_none());
}

#[test]
fn cli_upstream_flags_pick_layers_and_frames() {
    let directory = setup();
    let dir = directory.path();

    run(
        dir,
        &[
            "--ignore-layer",
            "Back",
            "hero.ase",
            "--save-as",
            "ignored.ase",
        ],
    );
    let sprite = open(&dir.join("ignored.ase"));
    assert_eq!(pixel(&sprite, 0, 0, 0), [0; 4]);
    assert_eq!(pixel(&sprite, 0, 3, 3), BLUE);
    assert_eq!(pixel(&sprite, 0, 1, 0), GREEN);

    run(
        dir,
        &[
            "--layer",
            "Back",
            "--layer",
            "Front",
            "hero.ase",
            "--save-as",
            "two.png",
        ],
    );
    let sprite = open(&dir.join("two1.png"));
    assert_eq!(pixel(&sprite, 0, 0, 0), red(0));
    assert_eq!(pixel(&sprite, 0, 3, 3), BLUE);
    assert_eq!(pixel(&sprite, 0, 1, 0), [0; 4]);

    // --split-layers with several --layer flags splits only the chosen layers.
    run(
        dir,
        &[
            "--oneframe",
            "--layer",
            "Back",
            "--layer",
            "Front",
            "--split-layers",
            "hero.ase",
            "--save-as",
            "pick.png",
        ],
    );
    assert_eq!(pixel(&open(&dir.join("pick (Back).png")), 0, 3, 3), [0; 4]);
    assert_eq!(pixel(&open(&dir.join("pick (Front).png")), 0, 3, 3), BLUE);
    assert!(!dir.join("pick (Extra).png").exists());

    run(
        dir,
        &["--layer", "Front", "hero.ase", "--save-as", "one.ase"],
    );
    let sprite = open(&dir.join("one.ase"));
    assert_eq!(pixel(&sprite, 0, 0, 0), [0; 4]);
    assert_eq!(pixel(&sprite, 0, 3, 3), BLUE);

    run(dir, &["--oneframe", "hero.ase", "--save-as", "still.ase"]);
    assert_eq!(open(&dir.join("still.ase")).frames().len(), 1);

    let original = open(&dir.join("hero.ase"));
    let order = original
        .export_playback(None, None, None, true)
        .unwrap()
        .collect::<Vec<_>>();
    assert!(order.len() > 3, "{order:?}");
    run(
        dir,
        &["hero.ase", "--play-subtags", "--save-as", "played.ase"],
    );
    let sprite = open(&dir.join("played.ase"));
    let colors = (0..sprite.frames().len() as u16)
        .map(|frame| pixel(&sprite, frame, 0, 0))
        .collect::<Vec<_>>();
    let expected = order.iter().map(|&frame| red(frame)).collect::<Vec<_>>();
    assert_eq!(colors, expected);
    assert!(sprite.tags().is_empty());

    for (args, message) in [
        (
            &["--ignore-layer", "Nope", "hero.ase"][..],
            "layer \"Nope\"",
        ),
        (&["--layer", "A", "--layer", "B", "hero.ase"], "layer \"A\""),
        (&["--sheet-columns", "0"], "positive"),
        (
            &["--script-param", "novalue"],
            "--script-param requires KEY=VALUE",
        ),
        (
            &["hero.ase", "--export-tileset", "--save-as", "t.png"],
            "no visible tilemap layer",
        ),
    ] {
        let error = fail(dir, args);
        assert!(error.contains(message), "{args:?}: {error}");
    }
}

#[test]
fn cli_upstream_flags_split_tags_and_grid() {
    let directory = setup();
    let dir = directory.path();

    run(dir, &["hero.ase", "--split-tags", "--save-as", "out.ase"]);
    let walk = open(&dir.join("out #walk.ase"));
    assert_eq!(walk.frames().len(), 2);
    assert_eq!(pixel(&walk, 1, 0, 0), red(1));
    assert!(walk.tags().iter().any(|tag| tag.name() == "walk"));
    let jump = open(&dir.join("out #jump.ase"));
    assert_eq!(jump.frames().len(), 1);
    assert_eq!(pixel(&jump, 0, 0, 0), red(2));
    assert_eq!(open(&dir.join("out #all.ase")).frames().len(), 3);

    run(dir, &["hero.ase", "--split-tags", "--save-as", "seq.png"]);
    assert_eq!(pixel(&open(&dir.join("seq #walk 1.png")), 0, 0, 0), red(1));
    assert_eq!(pixel(&open(&dir.join("seq #all 2.png")), 0, 0, 0), red(2));
    assert_eq!(pixel(&open(&dir.join("seq #jump.png")), 0, 0, 0), red(2));

    run(
        dir,
        &[
            "hero.ase",
            "--split-tags",
            "--play-subtags",
            "--save-as",
            "loop.ase",
        ],
    );
    let walk = open(&dir.join("loop #walk.ase"));
    assert_eq!(walk.frames().len(), 4, "walk repeats twice");
    assert_eq!(pixel(&walk, 2, 0, 0), red(0));

    let output = run(
        dir,
        &[
            "hero.ase",
            "--split-tags",
            "--sheet",
            "sheet.png",
            "--data",
            "data-{tag}.json",
        ],
    );
    assert!(output.is_empty());
    let walk = json(&std::fs::read_to_string(dir.join("data-walk.json")).unwrap());
    assert_eq!(walk["frames"].as_object().unwrap().len(), 2);
    assert_eq!(walk["meta"]["image"], "./sheet #walk.png");
    assert_eq!(open(&dir.join("sheet #jump.png")).width, 4);

    // Tags outside the selected frames make no sheet.
    run(
        dir,
        &[
            "--frame-range",
            "0,1",
            "hero.ase",
            "--split-tags",
            "--sheet",
            "r.png",
            "--data",
            "r-{tag}.json",
        ],
    );
    assert!(dir.join("r-walk.json").exists());
    assert!(!dir.join("r-jump.json").exists());

    // A sprite without tags is saved and exported whole.
    run(dir, &["--oneframe", "hero.ase", "--save-as", "plain.png"]);
    run(
        dir,
        &[
            "plain.png",
            "--split-tags",
            "--save-as",
            "plain-copy.png",
            "--sheet",
            "plain-sheet.png",
        ],
    );
    assert!(dir.join("plain-copy.png").exists());
    assert!(dir.join("plain-sheet.png").exists());

    run(
        dir,
        &[
            "--oneframe",
            "hero.ase",
            "--split-grid",
            "--save-as",
            "cell.png",
        ],
    );
    for (cell, x, y, color) in [
        (0, 0, 0, red(0)),
        (1, 1, 0, [0; 4]),
        (2, 0, 0, [0; 4]),
        (3, 1, 1, BLUE),
    ] {
        let sprite = open(&dir.join(format!("cell-{cell}.png")));
        assert_eq!((sprite.width, sprite.height), (2, 2));
        assert_eq!(pixel(&sprite, 0, x, y), color, "cell {cell}");
    }
    assert!(!dir.join("cell-4.png").exists());

    run(dir, &["hero.ase", "--split-grid", "--save-as", "anim.png"]);
    assert_eq!(pixel(&open(&dir.join("anim3-0.png")), 0, 0, 0), red(2));

    // A grid that starts inside the canvas cuts partial cells at the edges.
    let mut strip = Sprite::blank(4, 1, Depth::Rgba).unwrap();
    strip.set_grid(SpriteGrid::new(1, 0, 2, 1));
    let layer = strip.layer_id_at(0).unwrap();
    let image =
        Image::from_bytes(4, 1, Depth::Rgba, [red(0), GREEN, BLUE, red(1)].concat()).unwrap();
    strip.set_cel(0, layer, Cel::image(image)).unwrap();
    Project::new(strip.clone())
        .save(&dir.join("strip.ase"))
        .unwrap();
    run(
        dir,
        &["strip.ase", "--split-grid", "--save-as", "strip.png"],
    );
    let first = open(&dir.join("strip-0.png"));
    assert_eq!((first.width, first.height), (1, 1));
    assert_eq!(pixel(&first, 0, 0, 0), red(0));
    let second = open(&dir.join("strip-1.png"));
    assert_eq!((second.width, second.height), (2, 1));
    assert_eq!(pixel(&second, 0, 1, 0), BLUE);
    let third = open(&dir.join("strip-2.png"));
    assert_eq!((third.width, third.height), (1, 1));
    assert_eq!(pixel(&third, 0, 0, 0), red(1));
    assert!(!dir.join("strip-3.png").exists());

    strip.set_grid(SpriteGrid::NONE);
    Project::new(strip).save(&dir.join("gridless.ase")).unwrap();
    let error = fail(dir, &["gridless.ase", "--split-grid", "--save-as", "g.png"]);
    assert!(
        error.contains("--split-grid requires a sprite grid"),
        "{error}"
    );
}

#[test]
fn cli_upstream_flags_preview_writes_nothing() {
    let directory = setup();
    let dir = directory.path();
    let output = run(
        dir,
        &[
            "--preview",
            "hero.ase",
            "--save-as",
            "out.ase",
            "--script",
            "missing.js",
            "--state-json=state.json",
            "--split-tags",
            "--save-as",
            "tag.ase",
            "--split-grid",
            "--save-as",
            "cell.ase",
            "--sheet",
            "sheet.png",
            "--data",
            "data.json",
        ],
    );
    let lines = output.lines().collect::<Vec<_>>();
    assert_eq!(
        lines[..3],
        [
            "Would write out.ase",
            "Would run script missing.js",
            "Would write state.json",
        ]
    );
    assert!(lines.contains(&"Would write ./tag #walk.ase"));
    assert!(lines.contains(&"Would write ./cell #jump-3.ase"));
    assert!(lines.contains(&"Would write ./sheet #all.png"));
    assert!(lines.contains(&"Would write ./data #all.json"));
    let written = std::fs::read_dir(dir).unwrap().count();
    assert_eq!(written, 1, "only hero.ase exists");

    // Each tag name makes one sheet, however many sprites carry it.
    let output = run(
        dir,
        &[
            "--preview",
            "hero.ase",
            "hero.ase",
            "--split-tags",
            "--sheet",
            "s.png",
        ],
    );
    assert_eq!(output.matches("Would write ./s #walk.png").count(), 1);

    let output = run(dir, &["hero.ase", "--preview", "--save-as", "seq.png"]);
    assert_eq!(
        output,
        "Would write seq1.png\nWould write seq2.png\nWould write seq3.png\n"
    );
}

#[test]
fn cli_upstream_flags_export_tilesets() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let mut sprite = Sprite::empty(4, 2, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    for (name, color) in [("ground", GREEN), ("sky", BLUE)] {
        let tileset = Tileset::new(0, name, 2, 2, Depth::Rgba).unwrap();
        let index = sprite.add_tileset(tileset).unwrap();
        sprite
            .add_layer(Layer::tilemap(name, index as u32), 0)
            .unwrap();
        let tile = Image::from_bytes(2, 2, Depth::Rgba, color.repeat(4)).unwrap();
        sprite
            .edit_tileset(index, |tiles| tiles.push_tile(tile))
            .unwrap()
            .unwrap();
    }
    Project::new(sprite).save(&dir.join("map.ase")).unwrap();

    run(
        dir,
        &[
            "--ignore-layer",
            "sky",
            "map.ase",
            "--export-tileset",
            "--save-as",
            "tiles.png",
        ],
    );
    let tiles = open(&dir.join("tiles.png"));
    assert_eq!((tiles.width, tiles.height), (4, 2));
    assert_eq!(pixel(&tiles, 0, 0, 0), [0; 4], "slot zero stays empty");
    assert_eq!(pixel(&tiles, 0, 2, 0), GREEN);

    let output = run(
        dir,
        &[
            "--preview",
            "map.ase",
            "--export-tileset",
            "--save-as",
            "p.png",
        ],
    );
    assert_eq!(
        output,
        "Would write ./p (ground).png\nWould write ./p (sky).png\n"
    );
    assert!(!dir.join("p (ground).png").exists());

    run(
        dir,
        &["map.ase", "--export-tileset", "--save-as", "set.png"],
    );
    assert_eq!(pixel(&open(&dir.join("set (ground).png")), 0, 3, 1), GREEN);
    assert_eq!(pixel(&open(&dir.join("set (sky).png")), 0, 3, 1), BLUE);
}

#[test]
fn cli_argument_order_and_placeholders() {
    let directory = setup();
    let dir = directory.path();
    hero(&dir.join("other.ase"));

    // Filters apply to the next sprite; --save-as saves the one before it.
    run(
        dir,
        &[
            "--layer",
            "Front",
            "hero.ase",
            "other.ase",
            "--save-as",
            "other-copy.ase",
            "--save-as",
            "{path}/{title}-{extension}-{name}.ase",
        ],
    );
    let copy = open(&dir.join("other-copy.ase"));
    assert_eq!(
        pixel(&copy, 0, 0, 0),
        red(0),
        "the layer filter skipped other.ase"
    );
    assert!(dir.join("other-ase-other.ase.ase").exists());

    // A --save-as path with placeholders names each part after the opened file.
    run(
        dir,
        &[
            "--oneframe",
            "--split-layers",
            "hero.ase",
            "--save-as",
            "{title}-{layer}.png",
        ],
    );
    assert_eq!(pixel(&open(&dir.join("hero-Back.png")), 0, 0, 0), red(0));
    assert_eq!(pixel(&open(&dir.join("hero-Front.png")), 0, 3, 3), BLUE);
    run(
        dir,
        &["hero.ase", "--split-tags", "--save-as", "tag-{tag}.ase"],
    );
    assert_eq!(open(&dir.join("tag-jump.ase")).frames().len(), 1);
    run(dir, &["hero.ase", "--save-as", "frame-{frame}.png"]);
    assert_eq!(pixel(&open(&dir.join("frame-2.png")), 0, 0, 0), red(2));

    run(
        dir,
        &[
            "--split-layers",
            "hero.ase",
            "--filename-format",
            "{path}/{title}~{layer}~{tag}~{innertag}~{outertag}~{frame01}~{tagframe}.{extension}",
            "--save-as",
            "parts.png",
        ],
    );
    for name in [
        "parts~Back~walk~walk~all~01~0.png",
        "parts~Back~walk~walk~all~02~1.png",
        "parts~Back~jump~jump~all~03~0.png",
        "parts~Front~jump~jump~all~03~0.png",
        "parts~Extra~walk~walk~all~01~0.png",
    ] {
        assert!(dir.join(name).exists(), "{name}");
    }

    run(
        dir,
        &[
            "hero.ase",
            "--filename-format",
            "{fullname}",
            "--save-as",
            "full.ase",
        ],
    );
    assert!(dir.join("full.ase").exists());
}
