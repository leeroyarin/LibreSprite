// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{Capabilities, Project, format_by_extension, save_frame, svg};
use pixelee_core::{Cel, Depth, Image, PaletteEntry, Sprite};

fn sprite(width: u16, pixels: &[[u8; 4]]) -> Sprite {
    let height = (pixels.len() / usize::from(width)) as u16;
    let mut sprite = Sprite::blank(width, height, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    let image = Image::from_bytes(width, height, Depth::Rgba, pixels.concat()).unwrap();
    sprite.set_cel(0, layer, Cel::image(image)).unwrap();
    sprite
}

fn rects(svg: &str) -> Vec<&str> {
    svg.lines()
        .filter(|line| line.starts_with("<rect"))
        .collect()
}

const RED: [u8; 4] = [255, 0, 0, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

#[test]
fn svg_save_pixels_and_transparency() {
    let half = [16, 32, 48, 128];
    let source = sprite(
        4,
        &[
            RED,
            RED,
            CLEAR,
            half,
            CLEAR,
            [0, 0, 255, 255],
            [0, 0, 255, 255],
            [0, 0, 255, 255],
        ],
    );
    let text = String::from_utf8(svg::encode_frame(&source, 0).unwrap()).unwrap();
    assert!(text.starts_with("<?xml version=\"1.0\""));
    assert!(text.contains(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" version=\"1.1\" width=\"4\" height=\"2\" viewBox=\"0 0 4 2\" shape-rendering=\"crispEdges\">"
    ));
    assert!(text.ends_with("</svg>\n"));
    assert_eq!(
        rects(&text),
        [
            "<rect x=\"0\" y=\"0\" width=\"2\" height=\"1\" fill=\"#ff0000\"/>",
            "<rect x=\"3\" y=\"0\" width=\"1\" height=\"1\" fill=\"#102030\" fill-opacity=\"0.502\"/>",
            "<rect x=\"1\" y=\"1\" width=\"3\" height=\"1\" fill=\"#0000ff\"/>",
        ]
    );

    // Equal colours with different alpha are separate runs; whole fractions drop their zeros.
    let source = sprite(3, &[[0, 0, 0, 51], [0, 0, 0, 51], [0, 0, 0, 255]]);
    let text = String::from_utf8(svg::encode_frame(&source, 0).unwrap()).unwrap();
    assert_eq!(
        rects(&text),
        [
            "<rect x=\"0\" y=\"0\" width=\"2\" height=\"1\" fill=\"#000000\" fill-opacity=\"0.2\"/>",
            "<rect x=\"2\" y=\"0\" width=\"1\" height=\"1\" fill=\"#000000\"/>",
        ]
    );

    let empty = sprite(2, &[CLEAR, CLEAR]);
    let text = String::from_utf8(svg::encode_frame(&empty, 0).unwrap()).unwrap();
    assert!(rects(&text).is_empty());
}

#[test]
fn svg_writes_indexed_frames_and_sequences_but_never_reads() {
    let mut indexed = Sprite::blank(2, 1, Depth::Indexed).unwrap();
    indexed.set_palette(
        0,
        vec![
            PaletteEntry {
                color: [0, 0, 0, 0],
                name: None,
            },
            PaletteEntry {
                color: [10, 200, 30, 255],
                name: None,
            },
        ],
    );
    let layer = indexed.layer_id_at(0).unwrap();
    let image = Image::from_bytes(2, 1, Depth::Indexed, vec![0, 1]).unwrap();
    indexed.set_cel(0, layer, Cel::image(image)).unwrap();
    let frame = indexed.append_frame(100).unwrap();
    let image = Image::from_bytes(2, 1, Depth::Indexed, vec![1, 1]).unwrap();
    indexed.set_cel(frame, layer, Cel::image(image)).unwrap();

    let format = format_by_extension("svg").unwrap();
    assert_eq!(format.name(), "SVG");
    let capabilities = format.capabilities();
    assert!(capabilities.can_write() && !capabilities.can_read());
    assert!(capabilities.contains(Capabilities::SEQUENCES | Capabilities::FRAME_EXPORT));

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("art.svg");
    Project::new(indexed.clone()).save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        rects(&text),
        ["<rect x=\"1\" y=\"0\" width=\"1\" height=\"1\" fill=\"#0ac81e\"/>"]
    );
    let second = directory.path().join("art2.svg");
    save_frame(&indexed, 1, &second).unwrap();
    let text = std::fs::read_to_string(&second).unwrap();
    assert_eq!(
        rects(&text),
        ["<rect x=\"0\" y=\"0\" width=\"2\" height=\"1\" fill=\"#0ac81e\"/>"]
    );

    let error = Project::open(&path).err().unwrap().to_string();
    assert!(error.contains("unsupported file format"), "{error}");
    let error = format
        .read(text.into_bytes(), None)
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("does not support reading"), "{error}");
}
