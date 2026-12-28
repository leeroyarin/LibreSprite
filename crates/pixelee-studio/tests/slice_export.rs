// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{Cel, Depth, Image, Layer, Slice, SliceBounds, SliceKey, Sprite};
use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};

const WHITE: [u8; 4] = [255; 4];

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

/// The colour Body paints at (`x`, `y`) on `frame`.
fn color(x: u16, y: u16, frame: u16) -> [u8; 4] {
    [x as u8 * 40, y as u8 * 60, frame as u8 * 100, 255]
}

/// A 6×4 sprite with two frames. Body fills the canvas with a colour per
/// pixel and frame; Hat paints one white pixel at (2, 2). Slices: door at
/// (1, 1, 2, 2), sign at (4, 0, 2, 1), ghost hidden on frame 0, and edge
/// reaching past the canvas from (5, 3).
fn hero(path: &Path) {
    let mut sprite = Sprite::empty(6, 4, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.append_frame(150).unwrap();
    let body = sprite.add_layer(Layer::image("Body"), 0).unwrap();
    let hat = sprite.add_layer(Layer::image("Hat"), 0).unwrap();
    for frame in 0..2 {
        let mut pixels = Vec::new();
        for y in 0..4 {
            for x in 0..6 {
                pixels.extend_from_slice(&color(x, y, frame));
            }
        }
        let image = Image::from_bytes(6, 4, Depth::Rgba, pixels).unwrap();
        sprite.set_cel(frame, body, Cel::image(image)).unwrap();
        let mut cel = Cel::image(Image::from_bytes(1, 1, Depth::Rgba, WHITE.to_vec()).unwrap());
        cel.x = 2;
        cel.y = 2;
        sprite.set_cel(frame, hat, cel).unwrap();
    }
    for (name, bounds) in [
        ("door", SliceBounds::new(1, 1, 2, 2)),
        ("sign", SliceBounds::new(4, 0, 2, 1)),
        ("ghost", SliceBounds::new(0, 0, 0, 0)),
        ("edge", SliceBounds::new(5, 3, 4, 4)),
    ] {
        sprite.add_slice(Slice::with_keys(name, vec![SliceKey::new(0, bounds)]));
    }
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

fn setup() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    hero(&directory.path().join("hero.ase"));
    directory
}

#[test]
fn slice_export_json_and_cli() {
    let directory = setup();
    let dir = directory.path();
    let output = run(
        dir,
        &[
            "--list-slices",
            "--split-slices",
            "hero.ase",
            "--sheet",
            "sheet.png",
            "--format",
            "json-array",
        ],
    );
    let (listed, json) = output.split_at(output.find('{').unwrap());
    assert_eq!(listed, "door\nsign\nghost\nedge\n");
    let data: Value = serde_json::from_str(json).unwrap();
    let frames = data["frames"].as_array().unwrap();
    let names = frames
        .iter()
        .map(|frame| frame["filename"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "hero (door) 0.ase",
            "hero (door) 1.ase",
            "hero (sign) 0.ase",
            "hero (sign) 1.ase",
            "hero (edge) 0.ase",
            "hero (edge) 1.ase",
        ]
    );
    let size = |index: usize| {
        let frame = &frames[index]["frame"];
        (frame["w"].as_u64().unwrap(), frame["h"].as_u64().unwrap())
    };
    assert_eq!([size(0), size(2), size(4)], [(2, 2), (2, 1), (1, 1)]);
    assert_eq!(frames[3]["sourceSize"]["w"], 2);
    let sheet = open(&dir.join("sheet.png"));
    let at = |index: usize| {
        let frame = &frames[index]["frame"];
        (
            frame["x"].as_u64().unwrap() as u16,
            frame["y"].as_u64().unwrap() as u16,
        )
    };
    let (x, y) = at(1);
    assert_eq!(pixel(&sheet, 0, x, y), color(1, 1, 1));
    assert_eq!(pixel(&sheet, 0, x + 1, y + 1), WHITE);
    let (x, y) = at(4);
    assert_eq!(pixel(&sheet, 0, x, y), color(5, 3, 0));

    // meta.slices lists each slice once, with its own bounds, not the cut.
    let slices = data["meta"]["slices"].as_array().unwrap();
    assert_eq!(slices.len(), 4);
    assert_eq!(slices[0]["name"], "door");
    assert_eq!(slices[0]["keys"][0]["bounds"]["x"], 1);
    assert!(slices[2]["keys"].as_array().unwrap().is_empty());

    // --slice cuts the sheet to one slice and still names it.
    let data: Value = serde_json::from_str(&run(
        dir,
        &[
            "--slice",
            "sign",
            "hero.ase",
            "--sheet",
            "one.png",
            "--format",
            "json-array",
        ],
    ))
    .unwrap();
    assert_eq!(data["frames"].as_array().unwrap().len(), 2);
    assert_eq!(data["frames"][0]["filename"], "hero (sign) 0.ase");
    assert_eq!(data["frames"][0]["frame"]["w"], 2);
    assert_eq!(pixel(&open(&dir.join("one.png")), 0, 1, 0), color(5, 0, 0));
}

#[test]
fn slice_options_cut_saves() {
    let directory = setup();
    let dir = directory.path();

    run(
        dir,
        &["--slice", "door", "hero.ase", "--save-as", "door.ase"],
    );
    let door = open(&dir.join("door.ase"));
    assert_eq!((door.width, door.height, door.frames().len()), (2, 2, 2));
    assert_eq!(pixel(&door, 1, 0, 0), color(1, 1, 1));
    assert_eq!(pixel(&door, 0, 1, 1), WHITE);

    // Filters apply to the next sprite only.
    run(
        dir,
        &[
            "--slice",
            "door",
            "hero.ase",
            "hero.ase",
            "--save-as",
            "whole.ase",
        ],
    );
    assert_eq!(open(&dir.join("whole.ase")).width, 6);
    run(
        dir,
        &[
            "--split-slices",
            "hero.ase",
            "hero.ase",
            "--save-as",
            "next.ase",
        ],
    );
    assert_eq!(open(&dir.join("next.ase")).width, 6);
    assert!(!dir.join("next (door).ase").exists());

    // A slice starting left of or above the canvas is clipped to it.
    let mut west = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    west.add_slice(Slice::with_keys(
        "west",
        vec![SliceKey::new(0, SliceBounds::new(-1, -1, 2, 2))],
    ));
    Project::new(west).save(&dir.join("west.ase")).unwrap();
    run(dir, &["--slice", "west", "west.ase", "--save-as", "w.ase"]);
    let cut = open(&dir.join("w.ase"));
    assert_eq!((cut.width, cut.height), (1, 1));
    let data: Value = serde_json::from_str(&run(
        dir,
        &[
            "--slice",
            "west",
            "west.ase",
            "--sheet",
            "w.png",
            "--format",
            "json-array",
        ],
    ))
    .unwrap();
    assert_eq!(data["frames"][0]["filename"], "west (west).ase");

    run(
        dir,
        &["--split-slices", "hero.ase", "--save-as", "part.ase"],
    );
    assert_eq!(open(&dir.join("part (door).ase")).width, 2);
    let sign = open(&dir.join("part (sign).ase"));
    assert_eq!((sign.width, sign.height), (2, 1));
    assert_eq!(pixel(&sign, 0, 0, 0), color(4, 0, 0));
    assert_eq!(open(&dir.join("part (edge).ase")).width, 1);
    assert!(!dir.join("part (ghost).ase").exists());

    // Sequences number each slice's frames; --slice with --split-slices keeps one slice.
    run(
        dir,
        &[
            "--split-slices",
            "--slice",
            "sign",
            "hero.ase",
            "--save-as",
            "seq.png",
        ],
    );
    assert_eq!(
        pixel(&open(&dir.join("seq (sign) 1.png")), 0, 1, 0),
        color(5, 0, 1)
    );
    assert!(!dir.join("seq (door) 0.png").exists());

    // {slice} works in name patterns, and split layers multiply with slices.
    run(
        dir,
        &[
            "--split-layers",
            "--split-slices",
            "hero.ase",
            "--save-as",
            "{slice}-{layer}.png",
        ],
    );
    assert_eq!(pixel(&open(&dir.join("door-Hat1.png")), 0, 1, 1), WHITE);
    assert_eq!(
        pixel(&open(&dir.join("door-Body1.png")), 0, 1, 1),
        color(2, 2, 1)
    );
    assert!(dir.join("edge-Hat1.png").exists());
    run(
        dir,
        &[
            "--slice",
            "door",
            "hero.ase",
            "--filename-format",
            "{path}/{slice}.{extension}",
            "--save-as",
            "x.ase",
        ],
    );
    assert_eq!(open(&dir.join("door.ase")).width, 2);

    for (args, message) in [
        (
            &["--slice", "nope", "hero.ase"][..],
            "slice \"nope\" is missing",
        ),
        (
            &["--slice", "ghost", "hero.ase"],
            "slice \"ghost\" has no visible bounds",
        ),
    ] {
        let error = fail(dir, args);
        assert!(error.contains(message), "{args:?}: {error}");
    }
    let mut plain = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    plain.add_slice(Slice::with_keys(
        "off",
        vec![SliceKey::new(0, SliceBounds::new(5, 5, 2, 2))],
    ));
    Project::new(plain).save(&dir.join("plain.ase")).unwrap();
    let error = fail(dir, &["--split-slices", "plain.ase", "--save-as", "p.png"]);
    assert!(error.contains("--split-slices found no slice"), "{error}");
}

#[test]
fn split_layers_crop_once_per_save() {
    let directory = setup();
    let dir = directory.path();
    run(
        dir,
        &[
            "--split-layers",
            "hero.ase",
            "--crop",
            "1,1,3,2",
            "--save-as",
            "cut.ase",
        ],
    );
    for name in ["cut (Body).ase", "cut (Hat).ase"] {
        let sprite = open(&dir.join(name));
        assert_eq!((sprite.width, sprite.height), (3, 2), "{name}");
    }
    assert_eq!(
        pixel(&open(&dir.join("cut (Body).ase")), 0, 0, 0),
        color(1, 1, 0)
    );
    assert_eq!(pixel(&open(&dir.join("cut (Hat).ase")), 0, 1, 1), WHITE);
}
