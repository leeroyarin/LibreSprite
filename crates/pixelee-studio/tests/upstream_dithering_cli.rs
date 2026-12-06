// SPDX-License-Identifier: GPL-2.0-only

//! Clean-room tests for the `--color-mode`, `--dithering-algorithm` and
//! `--dithering-matrix` batch options (P23), from Aseprite's public CLI
//! documentation.

use pixelee_codecs::Project;
use pixelee_core::quantize::{
    ColorModeOptions, DitheringAlgorithm, DitheringMatrix, DitheringOptions,
};
use pixelee_core::{Cel, Depth, Image, PaletteEntry, Rgba, Sprite};
use std::path::Path;
use std::process::{Command, Output};

const BLACK: Rgba = [0, 0, 0, 255];
const WHITE: Rgba = [255, 255, 255, 255];

fn studio(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pixelee-studio"))
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn succeed(dir: &Path, args: &[&str]) -> Output {
    let output = studio(dir, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn fail(dir: &Path, args: &[&str], diagnostic: &str) {
    let output = studio(dir, args);
    assert!(!output.status.success(), "{args:?} succeeded");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(diagnostic), "{args:?}: {stderr}");
}

/// An 8x8 RGBA sprite of gray 64 on a transparent layer. With `palette` it
/// has index 0 as the transparent index, then black and white.
fn source(palette: bool) -> Sprite {
    let mut sprite = Sprite::blank(8, 8, Depth::Rgba).unwrap();
    let pixels = [[64, 64, 64, 255]; 64].concat();
    let image = Image::from_bytes(8, 8, Depth::Rgba, pixels).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite.set_cel(0, layer, Cel::image(image)).unwrap();
    if palette {
        let entries = [BLACK, BLACK, WHITE]
            .map(|color| PaletteEntry { color, name: None })
            .to_vec();
        sprite.palettes.insert(0, entries);
    }
    sprite
}

fn pixels(path: &Path) -> (Depth, Vec<u8>) {
    let sprite = Project::open(path).unwrap().sprite;
    let layer = sprite.layer_id_at(0).unwrap();
    (sprite.depth, sprite.image(0, layer).unwrap().to_bytes())
}

/// The core conversion of the source with `algorithm` and `matrix`.
fn expected(algorithm: DitheringAlgorithm, matrix: &str) -> Vec<u8> {
    let mut sprite = source(true);
    let options = ColorModeOptions::new().with_dithering(
        DitheringOptions::new(algorithm).with_matrix(DitheringMatrix::named(matrix).unwrap()),
    );
    assert!(
        sprite
            .set_color_mode_with(Depth::Indexed, &options)
            .unwrap()
    );
    let layer = sprite.layer_id_at(0).unwrap();
    sprite.image(0, layer).unwrap().to_bytes()
}

#[test]
fn cli_color_mode_and_dithering_flags() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    Project::new(source(true))
        .save(&dir.join("source.ase"))
        .unwrap();

    // The documented example: dithering options, then the conversion.
    succeed(
        dir,
        &[
            "-b",
            "source.ase",
            "--dithering-algorithm",
            "ordered",
            "--dithering-matrix",
            "bayer2x2",
            "--color-mode",
            "indexed",
            "--save-as",
            "ordered.ase",
        ],
    );
    let (depth, ordered) = pixels(&dir.join("ordered.ase"));
    assert_eq!(depth, Depth::Indexed);
    assert_eq!(ordered, expected(DitheringAlgorithm::Ordered, "bayer2x2"));
    // A quarter of gray 64 becomes white.
    assert_eq!(ordered.iter().filter(|&&index| index == 2).count(), 16);

    // Each algorithm and matrix reaches the conversion. Without
    // --dithering-matrix the matrix is bayer8x8.
    for (algorithm, matrix, args) in [
        (DitheringAlgorithm::None, "bayer8x8", vec![]),
        (
            DitheringAlgorithm::None,
            "bayer8x8",
            vec!["--dithering-algorithm", "none"],
        ),
        (
            DitheringAlgorithm::Old,
            "bayer8x8",
            vec!["--dithering-algorithm", "old"],
        ),
        (
            DitheringAlgorithm::Old,
            "bayer4x4",
            vec!["--dithering-matrix=bayer4x4", "--dithering-algorithm=old"],
        ),
        (
            DitheringAlgorithm::Ordered,
            "bayer8x8",
            vec![
                "--dithering-algorithm",
                "ordered",
                "--dithering-matrix",
                "bayer8x8",
            ],
        ),
        (
            DitheringAlgorithm::Ordered,
            "bayer4x4",
            vec![
                "--dithering-algorithm",
                "ordered",
                "--dithering-matrix",
                "bayer4x4",
            ],
        ),
        (
            DitheringAlgorithm::ErrorDiffusion,
            "bayer8x8",
            vec!["--dithering-algorithm", "error-diffusion"],
        ),
    ] {
        let mut command = vec!["-b", "source.ase"];
        command.extend(&args);
        command.extend(["--color-mode", "indexed", "--save-as", "out.ase"]);
        succeed(dir, &command);
        assert_eq!(
            pixels(&dir.join("out.ase")),
            (Depth::Indexed, expected(algorithm, matrix)),
            "{args:?}"
        );
    }
    assert_ne!(
        expected(DitheringAlgorithm::None, "bayer8x8"),
        expected(DitheringAlgorithm::Old, "bayer8x8")
    );

    // Options after --color-mode do not change that conversion, and the
    // conversion applies to the sprites opened before it.
    let output = succeed(
        dir,
        &[
            "-b",
            "-v",
            "source.ase",
            "--save-as",
            "rgb.ase",
            "--color-mode",
            "indexed",
            "--dithering-algorithm",
            "ordered",
            "--save-as",
            "plain.ase",
            "rgb.ase",
            "--color-mode",
            "grayscale",
            "--save-as",
            "gray.ase",
        ],
    );
    assert_eq!(
        pixels(&dir.join("plain.ase")),
        (
            Depth::Indexed,
            expected(DitheringAlgorithm::None, "bayer8x8")
        )
    );
    assert_eq!(
        pixels(&dir.join("gray.ase")),
        (Depth::Grayscale, [64, 255].repeat(64))
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stderr.matches("Changing the color mode of").count(), 3);
    assert_eq!(
        stderr
            .matches(&format!("Changing the color mode of {}", "rgb.ase"))
            .count(),
        1
    );

    // Back to RGB.
    succeed(
        dir,
        &[
            "-b",
            "ordered.ase",
            "--color-mode",
            "rgb",
            "--save-as",
            "back.ase",
        ],
    );
    let (depth, back) = pixels(&dir.join("back.ase"));
    assert_eq!(depth, Depth::Rgba);
    let colors: Vec<u8> = ordered
        .iter()
        .flat_map(|&index| if index == 2 { WHITE } else { BLACK })
        .collect();
    assert_eq!(back, colors);

    // Invalid values.
    for (args, diagnostic) in [
        (
            vec!["-b", "source.ase", "--color-mode", "cmyk"],
            "--color-mode requires rgb, grayscale, or indexed",
        ),
        (
            vec!["-b", "source.ase", "--color-mode", "RGB"],
            "--color-mode requires rgb, grayscale, or indexed",
        ),
        (
            vec!["-b", "source.ase", "--color-mode"],
            "--color-mode requires a value",
        ),
        (
            vec![
                "-b",
                "--dithering-algorithm",
                "floyd-steinberg",
                "source.ase",
            ],
            "--dithering-algorithm requires none, ordered, old, or error-diffusion",
        ),
        (
            vec!["-b", "--dithering-algorithm"],
            "--dithering-algorithm requires a value",
        ),
        (
            vec!["-b", "--dithering-matrix", "bayer3x3", "source.ase"],
            "unknown dithering matrix \"bayer3x3\"; --dithering-matrix requires bayer8x8, bayer4x4, or bayer2x2",
        ),
        (
            vec!["-b", "--dithering-matrix"],
            "--dithering-matrix requires a value",
        ),
    ] {
        fail(dir, &args, diagnostic);
    }

    // A sprite without a palette cannot become indexed.
    Project::new(source(false))
        .save(&dir.join("bare.ase"))
        .unwrap();
    fail(
        dir,
        &[
            "-b",
            "bare.ase",
            "--color-mode",
            "indexed",
            "--save-as",
            "x.ase",
        ],
        "indexed color needs a palette",
    );
    assert!(!dir.join("x.ase").exists());

    // The help lists the options.
    let help = succeed(dir, &["--help"]);
    let help = String::from_utf8_lossy(&help.stdout);
    for option in [
        "--color-mode",
        "--dithering-algorithm",
        "--dithering-matrix",
    ] {
        assert!(help.contains(option), "{option}");
    }
}
