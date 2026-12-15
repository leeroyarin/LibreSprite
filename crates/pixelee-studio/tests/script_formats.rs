// SPDX-License-Identifier: GPL-2.0-only

//! The bundled script formats (A14), `ppm.js` and `c_array.js`, through the
//! command line: saving and opening files with their extensions runs their
//! codecs.

#![cfg(feature = "scripting")]

use pixelee_codecs::Project;
use pixelee_core::{Cel, Depth, Image, LayerFlag, Sprite};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The studio, with a profile of its own in `dir` so the permissions batch
/// grants stay out of the user's profile.
fn studio(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pixelee-studio"));
    command
        .current_dir(dir)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env("APPDATA", dir)
        .env("XDG_CONFIG_HOME", dir)
        .env("HOME", dir);
    command
}

fn run(dir: &Path, args: &[&str]) -> Output {
    studio(dir).args(args).output().unwrap()
}

fn succeeded(output: &Output) {
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/script_formats")
        .join(name)
}

/// Copies a bundled script format into `dir`.
fn bundled(dir: &Path, name: &str) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../data/scripts/formats")
        .join(name);
    std::fs::copy(source, dir.join(name)).unwrap();
}

/// 2×1 pixels and two frames, as the fixtures README describes.
fn source(dir: &Path) {
    let frame = |pixels: [u8; 8]| Image::from_bytes(2, 1, Depth::Rgba, pixels.to_vec()).unwrap();
    let mut sprite = Sprite::from_image(frame([255, 0, 0, 255, 0, 128, 255, 128])).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    let second = sprite.append_frame(100).unwrap();
    sprite
        .set_cel(
            second,
            layer,
            Cel::image(frame([10, 20, 30, 255, 0, 0, 0, 0])),
        )
        .unwrap();
    Project::new(sprite).save(&dir.join("source.ase")).unwrap();
}

/// Each frame's pixels of the first layer of the project at `path`.
fn frames(path: &Path) -> (Sprite, Vec<Vec<u8>>) {
    let sprite = Project::open(path).unwrap().sprite;
    let layer = sprite.layers()[0].id();
    let pixels = (0..sprite.frames().len() as u16)
        .map(|frame| sprite.image(frame, layer).unwrap().to_bytes())
        .collect();
    (sprite, pixels)
}

fn background(sprite: &Sprite) -> bool {
    sprite.layers()[0].flags().contains(LayerFlag::Background)
}

#[test]
fn ppm_js_saves_the_first_frame_and_opens_ppm_and_pgm() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    source(dir);
    bundled(dir, "ppm.js");
    succeeded(&run(
        dir,
        &[
            "-b",
            "source.ase",
            "--script",
            "ppm.js",
            "--save-as",
            "out.ppm",
            "--save-as",
            "out.pgm",
        ],
    ));
    // Single-frame formats: the first frame, without alpha.
    assert_eq!(
        std::fs::read(dir.join("out.ppm")).unwrap(),
        b"P6\n2 1\n255\n\xff\x00\x00\x00\x80\xff"
    );
    // PGM keeps the Rec. 601 luminance, rounded.
    assert_eq!(
        std::fs::read(dir.join("out.pgm")).unwrap(),
        b"P5\n2 1\n255\n\x4c\x68"
    );

    succeeded(&run(
        dir,
        &[
            "-b",
            "--script",
            "ppm.js",
            "out.ppm",
            "--save-as",
            "ppm.ase",
            "out.pgm",
            "--save-as",
            "pgm.ase",
        ],
    ));
    let (sprite, pixels) = frames(&dir.join("ppm.ase"));
    assert_eq!(pixels, [vec![255, 0, 0, 255, 0, 128, 255, 255]]);
    assert!(background(&sprite), "RGB loads as an opaque background");
    let (sprite, pixels) = frames(&dir.join("pgm.ase"));
    assert_eq!(pixels, [vec![76, 76, 76, 255, 104, 104, 104, 255]]);
    assert!(!background(&sprite), "GRAYA keeps its alpha");
}

#[test]
fn ppm_js_reads_header_comments_and_reports_bad_files() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    bundled(dir, "ppm.js");
    std::fs::copy(fixture("comment.ppm"), dir.join("comment.ppm")).unwrap();
    std::fs::copy(fixture("truncated.ppm"), dir.join("truncated.ppm")).unwrap();
    std::fs::write(dir.join("text.ppm"), b"hello").unwrap();
    succeeded(&run(
        dir,
        &[
            "-b",
            "--script",
            "ppm.js",
            "comment.ppm",
            "--save-as",
            "comment.ase",
        ],
    ));
    let (sprite, pixels) = frames(&dir.join("comment.ase"));
    assert_eq!((sprite.width, sprite.height), (1, 2));
    assert_eq!(pixels, [vec![0, 1, 2, 255, 250, 251, 252, 255]]);

    for (file, message) in [
        ("truncated.ppm", "Error: truncated PPM/PGM data"),
        ("text.ppm", "Error: Error: not a PPM/PGM file (bad magic)"),
    ] {
        let output = run(
            dir,
            &["-b", "--script", "ppm.js", file, "--save-as", "x.ase"],
        );
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(message), "{stderr}");
    }
}

#[test]
fn c_array_js_round_trips_with_stored_options() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    source(dir);
    bundled(dir, "c_array.js");
    succeeded(&run(
        dir,
        &[
            "-b",
            "source.ase",
            "--script",
            "c_array.js",
            "--save-as",
            "ship.c",
        ],
    ));
    assert_eq!(
        std::fs::read_to_string(dir.join("ship.c")).unwrap(),
        std::fs::read_to_string(fixture("ship.c")).unwrap()
    );
    succeeded(&run(
        dir,
        &[
            "-b",
            "source.ase",
            "--set",
            "profile=RGB565",
            "--set",
            "endian=Little-endian",
            "--set",
            "frames=One array per frame",
            "--script",
            "c_array.js",
            "--save-as",
            "ship565.c",
        ],
    ));
    assert_eq!(
        std::fs::read_to_string(dir.join("ship565.c")).unwrap(),
        std::fs::read_to_string(fixture("ship565.c")).unwrap()
    );

    succeeded(&run(
        dir,
        &[
            "-b",
            "--script",
            "c_array.js",
            "ship.c",
            "--save-as",
            "ship.ase",
            "ship565.c",
            "--save-as",
            "ship565.ase",
        ],
    ));
    let (sprite, pixels) = frames(&dir.join("ship.ase"));
    assert!(!background(&sprite));
    assert_eq!(
        pixels,
        [
            vec![255, 0, 0, 255, 0, 128, 255, 128],
            vec![10, 20, 30, 255, 0, 0, 0, 0]
        ]
    );
    // RGB565 keeps 5, 6 and 5 bits and loads opaque.
    let (_, pixels) = frames(&dir.join("ship565.ase"));
    assert_eq!(
        pixels,
        [
            vec![255, 0, 0, 255, 0, 130, 255, 255],
            vec![8, 20, 24, 255, 0, 0, 0, 255]
        ]
    );
}

#[test]
fn extensions_without_a_registered_format_still_fail_as_before() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    source(dir);
    let output = run(dir, &["-b", "source.ase", "--save-as", "out.ppm"]);
    assert!(!output.status.success());
}
