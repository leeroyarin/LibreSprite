// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{Project, ase};
use pixelee_core::{
    BlendMode, Cel, CelData, Depth, Image, Layer, LayerFlags, PaletteEntry, Sprite, Tag,
    TagDirection, UserData,
};
use std::io::Cursor;

const SPLASH: &[u8] = include_bytes!("../../../data/splash.ase");

fn sample(depth: Depth) -> Sprite {
    let colors = match depth {
        Depth::Rgba => vec![200, 40, 20, 255, 0, 0, 0, 0, 0, 50, 200, 255],
        Depth::Grayscale => vec![150, 255, 0, 0, 75, 255],
        Depth::Indexed => vec![1, 0, 2],
    };
    let mut sprite = Sprite::blank(5, 4, depth).unwrap();
    let mut highlights = Layer::image("Highlights");
    highlights.set_opacity(190);
    highlights.set_flags(LayerFlags::from_bits_retain(0x8003));
    highlights.set_blend(BlendMode::Screen);
    highlights.set_user_data(UserData {
        text: Some("Layer note".into()),
        color: None,
    });
    let layer = sprite.add_layer(highlights, 0).unwrap();
    let mut cel = Cel::image(Image::from_bytes(3, 1, depth, colors).unwrap());
    cel.x = 1;
    cel.y = 2;
    sprite.set_cel(0, layer, cel.clone()).unwrap();
    sprite.set_frame_duration(0, 80).unwrap();
    cel.x = 2;
    cel.data = CelData::Link(0);
    let frame = sprite.append_frame(130).unwrap();
    sprite.set_cel(frame, layer, cel).unwrap();
    let palette = [[0, 0, 0, 0], [200, 40, 20, 255], [0, 50, 200, 255]]
        .into_iter()
        .enumerate()
        .map(|(i, color)| PaletteEntry {
            color,
            name: Some(format!("Color {i}")),
        })
        .collect();
    sprite.palettes.insert(0, palette);
    let mut tag = Tag::new("Idle", 0, 1, TagDirection::PingPong, 3, [20, 200, 100]).unwrap();
    tag.set_user_data(UserData {
        text: Some("Tag note".into()),
        color: None,
    });
    sprite.add_tag(tag).unwrap();
    sprite
}

fn encode(sprite: &Sprite) -> Vec<u8> {
    let mut output = Cursor::new(Vec::new());
    ase::encode(sprite, &mut output).unwrap();
    output.into_inner()
}

#[test]
fn ase_round_trip_preserves_all_three_depths_and_linked_cels() {
    for depth in [Depth::Rgba, Depth::Grayscale, Depth::Indexed] {
        let sprite = sample(depth);
        let decoded = ase::decode(encode(&sprite)).unwrap();
        assert_eq!(sprite, decoded.sprite);
        assert_eq!(
            sprite.render(1, None, false).unwrap(),
            decoded.sprite.render(1, None, false).unwrap()
        );
    }
}

#[test]
fn ase_reencodes_stable_layer_ids_in_file_order() {
    for depth in [Depth::Rgba, Depth::Grayscale, Depth::Indexed] {
        let mut sprite = sample(depth);
        let original = sprite.layer_id_at(0).unwrap();
        let highlights = sprite.layer_id_at(1).unwrap();
        let third = sprite.append_frame(160).unwrap();
        let mut link = sprite.cel(1, highlights).unwrap().clone();
        link.data = CelData::Link(1);
        sprite.set_cel(third, highlights, link).unwrap();

        let added = sprite.add_layer(Layer::image("Underlay"), 0).unwrap();
        sprite.move_layer_before(added, Some(highlights)).unwrap();
        sprite.remove_layer(original).unwrap();
        assert_eq!(sprite.layer_id_at(1), Some(highlights));

        let bytes = encode(&sprite);
        let decoded = ase::decode(bytes.clone()).unwrap();
        let restored = decoded.sprite.layer_id_at(1).unwrap();
        assert_eq!(decoded.sprite.layers()[0].name(), "Underlay");
        assert_eq!(decoded.sprite.layers()[1].name(), "Highlights");
        assert_eq!(decoded.sprite.layers()[1].flags().bits(), 0x8003);
        assert_eq!(decoded.sprite.layers()[1].blend(), BlendMode::Screen);
        assert_eq!(decoded.sprite.tags()[0].direction(), TagDirection::PingPong);
        assert!(matches!(
            decoded.sprite.cel(third, restored).unwrap().data,
            CelData::Link(1)
        ));
        assert_eq!(
            sprite.image(third, highlights).unwrap(),
            decoded.sprite.image(third, restored).unwrap()
        );
        assert_eq!(
            sprite.render(third, None, false).unwrap(),
            decoded.sprite.render(third, None, false).unwrap()
        );

        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("unchanged.ase");
        decoded.save(&destination).unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), bytes);
    }
}

#[test]
fn splash_round_trips_and_edits_reencode() {
    let directory = tempfile::tempdir().unwrap();
    let destination = directory.path().join("splash.aseprite");
    let mut project = ase::decode(SPLASH.to_vec()).unwrap();
    project.save(&destination).unwrap();
    assert_eq!(std::fs::read(&destination).unwrap(), SPLASH);
    let layer = project.sprite.layer_id_at(0).unwrap();
    project
        .sprite
        .edit_layer(layer, |layer| layer.set_name("Changed layer"))
        .unwrap();
    project.save(&destination).unwrap();
    assert_eq!(Project::open(&destination).unwrap().sprite, project.sprite);
}

#[test]
fn unsupported_chunks_are_preserved_and_protect_an_existing_save() {
    let mut bytes = encode(&sample(Depth::Rgba));
    let frame_size = u32::from_le_bytes(bytes[128..132].try_into().unwrap());
    let chunks = u16::from_le_bytes(bytes[134..136].try_into().unwrap());
    let start_second_frame = 128 + frame_size as usize;
    let chunk = [8, 0, 0, 0, 0xff, 0x7f, 0xde, 0xad];
    bytes.splice(start_second_frame..start_second_frame, chunk);
    let size = bytes.len() as u32;
    bytes[..4].copy_from_slice(&size.to_le_bytes());
    bytes[128..132].copy_from_slice(&(frame_size + 8).to_le_bytes());
    bytes[134..136].copy_from_slice(&(chunks + 1).to_le_bytes());
    let mut project = ase::decode(bytes.clone()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let destination = directory.path().join("protected.ase");
    project.save(&destination).unwrap();
    assert_eq!(std::fs::read(&destination).unwrap(), bytes);
    project.sprite.set_frame_duration(0, 81).unwrap();
    assert!(project.save(&destination).is_err());
    assert_eq!(std::fs::read(&destination).unwrap(), bytes);
}

#[test]
fn encoder_failure_leaves_the_destination_intact() {
    let directory = tempfile::tempdir().unwrap();
    let destination = directory.path().join("existing.ase");
    let original = encode(&sample(Depth::Rgba));
    std::fs::write(&destination, &original).unwrap();
    let mut project = Project::new(sample(Depth::Rgba));
    let layer = project.sprite.layer_id_at(1).unwrap();
    project
        .sprite
        .edit_layer(layer, |layer| layer.set_name("x".repeat(65_536)))
        .unwrap();
    assert!(project.save(&destination).is_err());
    assert_eq!(std::fs::read(&destination).unwrap(), original);
}

#[test]
fn malformed_ase_headers_and_chunks_fail_without_panic() {
    let bytes = encode(&sample(Depth::Indexed));
    for length in [0, 1, 127, 128, 145, bytes.len() - 1] {
        let mut truncated = bytes[..length].to_vec();
        if length >= 4 {
            truncated[..4].copy_from_slice(&(length as u32).to_le_bytes());
        }
        assert!(ase::decode(truncated).is_err());
    }
    let mut chunk = bytes;
    chunk[144..148].copy_from_slice(&5_u32.to_le_bytes());
    assert!(ase::decode(chunk).is_err());
}

#[test]
fn legacy_raster_and_animation_codecs_preserve_pixels() {
    let directory = tempfile::tempdir().unwrap();
    let mut sprite = sample(Depth::Indexed);
    let layer = sprite.layer_id_at(1).unwrap();
    sprite
        .edit_layer(layer, |layer| {
            layer.set_opacity(255);
            layer.set_blend(BlendMode::Normal);
        })
        .unwrap();
    let rendered = sprite.render_indexed(0, None, false).unwrap();
    let pcx = directory.path().join("sample.pcx");
    let flic = directory.path().join("sample.flc");
    let png = directory.path().join("sample.png");
    let webp = directory.path().join("sample.webp");
    let project = Project::new(sprite.clone());
    for path in [&pcx, &flic, &png, &webp] {
        project.save(path).unwrap();
    }
    for path in [&pcx, &flic, &png] {
        let reopened = Project::open(path).unwrap();
        assert_eq!(
            reopened.sprite.render_indexed(0, None, false).unwrap(),
            rendered,
            "{path:?}"
        );
    }
    let reopened = Project::open(&flic).unwrap();
    assert_eq!(
        reopened
            .sprite
            .frames()
            .iter()
            .map(|frame| frame.duration())
            .collect::<Vec<_>>(),
        [80, 130]
    );
    let webp = Project::open(&webp).unwrap();
    assert_eq!(
        webp.sprite.render(0, None, false).unwrap(),
        sprite.render(0, None, false).unwrap()
    );
}

#[test]
fn pixly_keeps_sprite_dimensions_layers_and_frame_timing() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("sprite.anim");
    let mut sprite = sample(Depth::Rgba);
    let layer = sprite.layer_id_at(1).unwrap();
    sprite
        .edit_layer(layer, |layer| {
            layer.set_opacity(255);
            layer.set_blend(BlendMode::Normal);
        })
        .unwrap();
    Project::new(sprite.clone()).save(&path).unwrap();
    let loaded = Project::open(&path).unwrap().sprite;
    assert_eq!((loaded.width, loaded.height), (sprite.width, sprite.height));
    assert_eq!(loaded.layers().len(), sprite.layers().len());
    assert_eq!(loaded.frames().len(), sprite.frames().len());
    for frame in 0..2 {
        assert_eq!(
            loaded.frames()[frame].duration(),
            sprite.frames()[frame].duration()
        );
        assert_eq!(
            loaded.render(frame as u16, None, false).unwrap(),
            sprite.render(frame as u16, None, false).unwrap()
        );
    }
}
