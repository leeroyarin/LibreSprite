// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{
    ExportOptions, GifOptions, IcoOptions, JpegOptions, Project, WebpOptions, ase,
    decode_ico_entries, encode_frame_bytes_with_options,
};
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

fn push_ase_str(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&(text.len() as u16).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
}

fn ase_chunk(kind: u16, body: &[u8]) -> Vec<u8> {
    let mut chunk = Vec::with_capacity(6 + body.len());
    chunk.extend_from_slice(&((body.len() + 6) as u32).to_le_bytes());
    chunk.extend_from_slice(&kind.to_le_bytes());
    chunk.extend_from_slice(body);
    chunk
}

fn ase_user_data_chunk(text: Option<&str>, color: Option<[u8; 4]>) -> Vec<u8> {
    let flags = u32::from(text.is_some()) | (u32::from(color.is_some()) << 1);
    let mut body = Vec::new();
    body.extend_from_slice(&flags.to_le_bytes());
    if let Some(text) = text {
        push_ase_str(&mut body, text);
    }
    if let Some(color) = color {
        body.extend_from_slice(&color);
    }
    ase_chunk(0x2020, &body)
}

fn ase_layer_chunk(
    flags: u16,
    layer_type: u16,
    level: u16,
    blend: u16,
    opacity: u8,
    name: &str,
) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&flags.to_le_bytes());
    body.extend_from_slice(&layer_type.to_le_bytes());
    body.extend_from_slice(&level.to_le_bytes());
    body.extend_from_slice(&0_u16.to_le_bytes());
    body.extend_from_slice(&0_u16.to_le_bytes());
    body.extend_from_slice(&blend.to_le_bytes());
    body.push(opacity);
    body.extend_from_slice(&[0; 3]);
    push_ase_str(&mut body, name);
    ase_chunk(0x2004, &body)
}

fn ase_cel_chunk(
    layer: u16,
    pos: [i16; 2],
    opacity: u8,
    z: i16,
    size: [u16; 2],
    compressed: bool,
    pixels: &[u8],
) -> Vec<u8> {
    use std::io::Write;
    let mut body = Vec::new();
    body.extend_from_slice(&layer.to_le_bytes());
    body.extend_from_slice(&pos[0].to_le_bytes());
    body.extend_from_slice(&pos[1].to_le_bytes());
    body.push(opacity);
    body.extend_from_slice(&(if compressed { 2_u16 } else { 0_u16 }).to_le_bytes());
    body.extend_from_slice(&z.to_le_bytes());
    body.extend_from_slice(&[0; 5]);
    body.extend_from_slice(&size[0].to_le_bytes());
    body.extend_from_slice(&size[1].to_le_bytes());
    if compressed {
        let mut encoder =
            flate2::write::ZlibEncoder::new(&mut body, flate2::Compression::default());
        encoder.write_all(pixels).unwrap();
        encoder.finish().unwrap();
    } else {
        body.extend_from_slice(pixels);
    }
    ase_chunk(0x2005, &body)
}

fn ase_link_cel_chunk(layer: u16, x: i16, y: i16, opacity: u8, z: i16, link_frame: u16) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&layer.to_le_bytes());
    body.extend_from_slice(&x.to_le_bytes());
    body.extend_from_slice(&y.to_le_bytes());
    body.push(opacity);
    body.extend_from_slice(&1_u16.to_le_bytes());
    body.extend_from_slice(&z.to_le_bytes());
    body.extend_from_slice(&[0; 5]);
    body.extend_from_slice(&link_frame.to_le_bytes());
    ase_chunk(0x2005, &body)
}

fn ase_old_palette_chunk(kind: u16, packets: &[(u8, Vec<[u8; 3]>)]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&(packets.len() as u16).to_le_bytes());
    for (skip, colors) in packets {
        body.push(*skip);
        body.push(if colors.len() == 256 {
            0
        } else {
            colors.len() as u8
        });
        for rgb in colors {
            body.extend_from_slice(rgb);
        }
    }
    ase_chunk(kind, &body)
}

fn ase_modern_palette_chunk(
    total_size: u32,
    from: u32,
    to: u32,
    entries: &[([u8; 4], Option<&str>)],
) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&total_size.to_le_bytes());
    body.extend_from_slice(&from.to_le_bytes());
    body.extend_from_slice(&to.to_le_bytes());
    body.extend_from_slice(&[0; 8]);
    for (rgba, name) in entries {
        body.extend_from_slice(&u16::from(name.is_some()).to_le_bytes());
        body.extend_from_slice(rgba);
        if let Some(name) = name {
            push_ase_str(&mut body, name);
        }
    }
    ase_chunk(0x2019, &body)
}

struct AseTagSpec<'a> {
    name: &'a str,
    from: u16,
    to: u16,
    direction: u8,
    repeat: u16,
    color: [u8; 3],
}

fn ase_tags_chunk(tags: &[AseTagSpec<'_>]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&(tags.len() as u16).to_le_bytes());
    body.extend_from_slice(&[0; 8]);
    for tag in tags {
        body.extend_from_slice(&tag.from.to_le_bytes());
        body.extend_from_slice(&tag.to.to_le_bytes());
        body.push(tag.direction);
        body.extend_from_slice(&tag.repeat.to_le_bytes());
        body.extend_from_slice(&[0; 6]);
        body.extend_from_slice(&tag.color);
        body.push(0);
        push_ase_str(&mut body, tag.name);
    }
    ase_chunk(0x2018, &body)
}

struct AseFileHeaderSpec {
    width: u16,
    height: u16,
    depth_bpp: u16,
    flags: u32,
    ncolors: u16,
    pixel_ratio: [u8; 2],
    grid: [u16; 4],
}

fn ase_file_from_frames(header: AseFileHeaderSpec, frames: &[(u16, Vec<Vec<u8>>)]) -> Vec<u8> {
    let mut frames_bytes = Vec::new();
    for (duration, chunks) in frames {
        let payload_len: usize = chunks.iter().map(Vec::len).sum();
        let frame_len = (16 + payload_len) as u32;
        frames_bytes.extend_from_slice(&frame_len.to_le_bytes());
        frames_bytes.extend_from_slice(&0xf1fa_u16.to_le_bytes());
        let count = chunks.len();
        frames_bytes.extend_from_slice(&(u16::try_from(count).unwrap_or(u16::MAX)).to_le_bytes());
        frames_bytes.extend_from_slice(&duration.to_le_bytes());
        frames_bytes.extend_from_slice(&0_u16.to_le_bytes());
        frames_bytes.extend_from_slice(&(count as u32).to_le_bytes());
        for chunk in chunks {
            frames_bytes.extend_from_slice(chunk);
        }
    }
    let total_len = (128 + frames_bytes.len()) as u32;
    let mut out = vec![0; 128];
    out[0..4].copy_from_slice(&total_len.to_le_bytes());
    out[4..6].copy_from_slice(&0xa5e0_u16.to_le_bytes());
    out[6..8].copy_from_slice(&(frames.len() as u16).to_le_bytes());
    out[8..10].copy_from_slice(&header.width.to_le_bytes());
    out[10..12].copy_from_slice(&header.height.to_le_bytes());
    out[12..14].copy_from_slice(&header.depth_bpp.to_le_bytes());
    out[14..18].copy_from_slice(&header.flags.to_le_bytes());
    out[18..20].copy_from_slice(&frames[0].0.to_le_bytes());
    out[28] = 0;
    out[32..34].copy_from_slice(&header.ncolors.to_le_bytes());
    out[34..36].copy_from_slice(&header.pixel_ratio);
    for (i, val) in header.grid.iter().enumerate() {
        out[36 + i * 2..38 + i * 2].copy_from_slice(&val.to_le_bytes());
    }
    out.extend_from_slice(&frames_bytes);
    out
}

fn assert_edited_ase_round_trips(raw_ase: Vec<u8>, label: &str) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(format!("{label}.ase"));
    let mut project = Project::from_bytes("ase", raw_ase.clone()).unwrap();
    assert_eq!(
        project.to_bytes("ase").unwrap().primary,
        raw_ase,
        "{label}: unchanged ASE must preserve exact input bytes"
    );
    let current = project.sprite.frames()[0].duration();
    project
        .sprite
        .set_frame_duration(0, current.saturating_add(15))
        .unwrap();
    project
        .save(&path)
        .unwrap_or_else(|err| panic!("{label}: edited save failed: {err}"));
    let reopened = Project::open(&path).unwrap();
    assert_eq!(
        reopened.sprite, project.sprite,
        "{label}: edited ASE round-trip mismatch"
    );
    assert_eq!(
        reopened.sprite.render(0, None, false).unwrap(),
        project.sprite.render(0, None, false).unwrap(),
        "{label}: rendered frame 0 mismatch"
    );
}

#[test]
fn ase_round_trips_edited_files_for_every_libresprite_chunk_type() {
    // 1. Legacy 0x0004 (FLI_COLOR2) 256-entry opaque palette (no 0x2019), raw cel (0x2005 type 0),
    //    nested group layers (0x2004), sprite/layer/cel/sparse-tag user data (0x2020), and tags (0x2018).
    let pal_256: Vec<[u8; 3]> = (0..256).map(|i| [i as u8, 255 - i as u8, 40]).collect();
    let f0_chunks = vec![
        ase_user_data_chunk(Some("Sprite note"), Some([10, 20, 30, 255])),
        ase_old_palette_chunk(0x0004, &[(0, pal_256)]),
        ase_layer_chunk(0x000b, 0, 0, 0, 255, "Background"),
        ase_layer_chunk(0x0003, 1, 0, 0, 0, "Group"),
        ase_user_data_chunk(None, Some([90, 80, 70, 255])),
        ase_layer_chunk(0x0003, 0, 1, 5, 180, "Lighten Child"),
        ase_user_data_chunk(Some("Child note"), None),
        ase_tags_chunk(&[
            AseTagSpec {
                name: "Intro",
                from: 0,
                to: 0,
                direction: 0,
                repeat: 0,
                color: [255, 0, 0],
            },
            AseTagSpec {
                name: "Loop",
                from: 0,
                to: 1,
                direction: 3,
                repeat: 2,
                color: [0, 255, 128],
            },
        ]),
        ase_user_data_chunk(None, None),
        ase_user_data_chunk(Some("Second tag"), Some([1, 2, 3, 255])),
        ase_cel_chunk(0, [0, 0], 255, 0, [4, 3], false, &[1; 12]),
        ase_cel_chunk(2, [-1, 1], 200, -2, [2, 2], false, &[2, 3, 4, 5]),
        ase_user_data_chunk(Some("Raw cel"), Some([40, 50, 60, 255])),
    ];
    let f1_chunks = vec![ase_link_cel_chunk(2, 1, 1, 150, 4, 0)];
    let legacy_indexed = ase_file_from_frames(
        AseFileHeaderSpec {
            width: 4,
            height: 3,
            depth_bpp: 8,
            flags: 1,
            ncolors: 0,
            pixel_ratio: [2, 1],
            grid: [4, 4, 16, 16],
        },
        &[(80, f0_chunks), (120, f1_chunks)],
    );
    assert_edited_ase_round_trips(legacy_indexed, "legacy_0x0004_raw_group_tags_userdata");

    // 2. Legacy 6-bit 0x000b (FLI_COLOR) and 0x0011 multi-packet skip palettes + header flags=0.
    for kind in [0x000b_u16, 0x0011_u16] {
        let six_bit = ase_file_from_frames(
            AseFileHeaderSpec {
                width: 2,
                height: 2,
                depth_bpp: 8,
                flags: 0,
                ncolors: 8,
                pixel_ratio: [1, 1],
                grid: [0; 4],
            },
            &[(
                100,
                vec![
                    ase_old_palette_chunk(kind, &[(1, vec![[63, 0, 31]]), (2, vec![[0, 42, 63]])]),
                    ase_layer_chunk(0x0003, 0, 0, 1, 128, "OpaqueLayer"),
                    ase_cel_chunk(0, [0, 0], 255, 0, [2, 2], false, &[1, 4, 1, 4]),
                ],
            )],
        );
        let decoded = ase::decode(six_bit.clone()).unwrap();
        assert!(!decoded.sprite.layer_opacity_valid);
        assert_eq!(decoded.sprite.palette(0)[1].color, [255, 0, 125, 255]);
        assert_eq!(decoded.sprite.palette(0)[4].color, [0, 170, 255, 255]);
        assert_edited_ase_round_trips(six_bit, &format!("legacy_{kind:#06x}"));
    }

    // 3. Modern 0x2019 palette >256 entries, compressed cel, partial frame-1 update, and all 16 BlendModes.
    let big_palette: Vec<([u8; 4], Option<&str>)> = (0..300)
        .map(|i| {
            (
                [(i & 0xff) as u8, ((i >> 1) & 0xff) as u8, 120, 255],
                (i % 50 == 0).then_some("Swatch"),
            )
        })
        .collect();
    let mut blend_layers = Vec::new();
    for blend in 0..16_u16 {
        blend_layers.push(ase_layer_chunk(0x0003, 0, 0, blend, 220, "Layer"));
    }
    let mut f0_modern = vec![ase_modern_palette_chunk(300, 0, 299, &big_palette)];
    f0_modern.extend(blend_layers);
    f0_modern.push(ase_cel_chunk(
        0,
        [0, 0],
        255,
        0,
        [2, 2],
        false,
        &[
            10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 0, 0, 0, 0,
        ],
    ));
    f0_modern.push(ase_cel_chunk(
        1,
        [0, 0],
        200,
        1,
        [2, 2],
        true,
        &[1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255],
    ));
    let f1_modern = vec![
        ase_modern_palette_chunk(
            300,
            2,
            3,
            &[([255, 1, 2, 128], Some("Updated")), ([3, 4, 5, 255], None)],
        ),
        ase_link_cel_chunk(0, 0, 0, 255, 0, 0),
    ];
    let modern_rgba = ase_file_from_frames(
        AseFileHeaderSpec {
            width: 2,
            height: 2,
            depth_bpp: 32,
            flags: 1,
            ncolors: 300,
            pixel_ratio: [1, 1],
            grid: [0; 4],
        },
        &[(90, f0_modern), (110, f1_modern)],
    );
    assert_edited_ase_round_trips(modern_rgba, "modern_0x2019_partial_blends");
}

#[test]
fn stray_user_data_is_not_silently_dropped_on_edited_save() {
    let mut f0 = vec![
        ase_layer_chunk(0x0003, 0, 0, 0, 255, "Layer 1"),
        ase_user_data_chunk(Some("Valid"), None),
        ase_user_data_chunk(Some("Duplicate"), None),
        ase_cel_chunk(0, [0, 0], 255, 0, [1, 1], false, &[1, 2, 3, 255]),
    ];
    let bytes = ase_file_from_frames(
        AseFileHeaderSpec {
            width: 1,
            height: 1,
            depth_bpp: 32,
            flags: 1,
            ncolors: 0,
            pixel_ratio: [1, 1],
            grid: [0; 4],
        },
        &[(100, std::mem::take(&mut f0))],
    );
    let mut project = Project::from_bytes("ase", bytes.clone()).unwrap();
    assert_eq!(
        project.sprite.layers()[0].user_data().text.as_deref(),
        Some("Valid")
    );
    assert_eq!(project.to_bytes("ase").unwrap().primary, bytes);
    project.sprite.set_frame_duration(0, 120).unwrap();
    assert!(project.to_bytes("ase").is_err());

    let frame1_stray = ase_file_from_frames(
        AseFileHeaderSpec {
            width: 1,
            height: 1,
            depth_bpp: 32,
            flags: 1,
            ncolors: 0,
            pixel_ratio: [1, 1],
            grid: [0; 4],
        },
        &[
            (
                100,
                vec![
                    ase_user_data_chunk(Some("Sprite"), None),
                    ase_layer_chunk(0x0003, 0, 0, 0, 255, "Layer 1"),
                    ase_cel_chunk(0, [0, 0], 255, 0, [1, 1], false, &[1, 2, 3, 255]),
                ],
            ),
            (100, vec![ase_user_data_chunk(Some("StrayInFrame1"), None)]),
        ],
    );
    let mut frame1_project = Project::from_bytes("ase", frame1_stray).unwrap();
    assert_eq!(
        frame1_project.sprite.user_data.text.as_deref(),
        Some("Sprite")
    );
    frame1_project.sprite.set_frame_duration(0, 120).unwrap();
    assert!(frame1_project.to_bytes("ase").is_err());
}

#[test]
fn blend_new_modes_round_trip() {
    // 1. Model -> ASE -> Model round-trip for Addition (16), Subtract (17), and Divide (18).
    let mut sprite =
        Sprite::from_image(Image::from_bytes(1, 1, Depth::Rgba, vec![100, 150, 200, 255]).unwrap())
            .unwrap();
    for (name, mode) in [
        ("Add", BlendMode::Addition),
        ("Sub", BlendMode::Subtract),
        ("Div", BlendMode::Divide),
    ] {
        let mut layer = Layer::image(name);
        layer.set_blend(mode);
        let id = sprite.add_layer(layer, 0).unwrap();
        sprite
            .set_cel(
                0,
                id,
                Cel::image(Image::from_bytes(1, 1, Depth::Rgba, vec![50, 100, 200, 255]).unwrap()),
            )
            .unwrap();
    }
    let encoded = Project::new(sprite.clone()).to_bytes("ase").unwrap();
    let decoded = Project::from_bytes("ase", encoded.primary).unwrap();
    assert_eq!(decoded.sprite, sprite);
    assert_eq!(
        decoded.sprite.render(0, None, false).unwrap(),
        sprite.render(0, None, false).unwrap()
    );

    // 2. Raw ASE layer blend values 16, 17, 18 decode to Addition, Subtract, Divide and round-trip.
    let raw = ase_file_from_frames(
        AseFileHeaderSpec {
            width: 1,
            height: 1,
            depth_bpp: 32,
            flags: 1,
            ncolors: 0,
            pixel_ratio: [1, 1],
            grid: [0; 4],
        },
        &[(
            100,
            vec![
                ase_layer_chunk(0x0003, 0, 0, 16, 255, "Addition"),
                ase_layer_chunk(0x0003, 0, 0, 17, 255, "Subtract"),
                ase_layer_chunk(0x0003, 0, 0, 18, 255, "Divide"),
                ase_cel_chunk(0, [0, 0], 255, 0, [1, 1], false, &[10, 20, 30, 255]),
            ],
        )],
    );
    let opened = Project::from_bytes("ase", raw).unwrap();
    let modes: Vec<_> = opened.sprite.layers().iter().map(Layer::blend).collect();
    assert_eq!(
        modes,
        vec![BlendMode::Addition, BlendMode::Subtract, BlendMode::Divide]
    );
    let mut edited = opened.sprite.clone();
    edited.set_frame_duration(0, 120).unwrap();
    let resaved = opened.to_bytes_sprite(&edited, "ase").unwrap();
    let reopened = Project::from_bytes("ase", resaved.primary).unwrap();
    assert_eq!(reopened.sprite, edited);
}

#[test]
fn gif_options_disposal_and_color_promotion_match_libresprite() {
    // 1. Multi-frame sprite where frame 0 has opaque pixels cleared in frame 1 (disposal=2)
    //    and restored in frame 2.
    let mut sprite = Sprite::blank(6, 4, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite.set_frame_duration(0, 80).unwrap();
    sprite
        .paint(0, layer, &[(0, 0), (1, 0), (2, 1)], [220, 40, 30, 255])
        .unwrap();
    let f1 = sprite.append_frame(140).unwrap();
    sprite
        .paint(f1, layer, &[(4, 2), (5, 3)], [30, 180, 220, 255])
        .unwrap();
    let f2 = sprite.append_frame(60).unwrap();
    sprite
        .paint(f2, layer, &[(0, 0), (4, 2)], [240, 220, 40, 255])
        .unwrap();

    let looped = Project::new(sprite.clone())
        .to_bytes_with_options(
            "gif",
            &ExportOptions::Gif(GifOptions {
                interlaced: false,
                loop_animation: true,
            }),
        )
        .unwrap()
        .primary;
    assert!(
        looped.windows(11).any(|w| w == b"NETSCAPE2.0"),
        "loop_animation=true must write NETSCAPE2.0 extension"
    );

    let unlooped_interlaced = Project::new(sprite.clone())
        .to_bytes_with_options(
            "gif",
            &ExportOptions::Gif(GifOptions {
                interlaced: true,
                loop_animation: false,
            }),
        )
        .unwrap()
        .primary;
    assert!(
        !unlooped_interlaced.windows(11).any(|w| w == b"NETSCAPE2.0"),
        "loop_animation=false must omit NETSCAPE2.0 extension"
    );

    for (label, bytes) in [
        ("looped", looped),
        ("unlooped_interlaced", unlooped_interlaced),
    ] {
        let decoded = Project::from_bytes("gif", bytes).unwrap();
        assert_eq!(decoded.sprite.depth, Depth::Indexed, "{label}");
        assert_eq!(decoded.sprite.frames().len(), 3, "{label}");
        assert_eq!(decoded.sprite.frames()[0].duration(), 80, "{label}");
        assert_eq!(decoded.sprite.frames()[1].duration(), 140, "{label}");
        assert_eq!(decoded.sprite.frames()[2].duration(), 60, "{label}");
        for f in 0..3 {
            assert_eq!(
                decoded.sprite.render(f, None, false).unwrap(),
                sprite.render(f, None, false).unwrap(),
                "{label} frame {f} mismatch"
            );
        }
    }

    // 2. Two-frame GIF whose combined local color tables exceed 256 colors promotes to RGBA.
    let mut raw_gif = Vec::new();
    raw_gif.extend_from_slice(b"GIF89a");
    raw_gif.extend_from_slice(&16u16.to_le_bytes());
    raw_gif.extend_from_slice(&16u16.to_le_bytes());
    raw_gif.push(0x70); // no global color table
    raw_gif.push(0);
    raw_gif.push(0);
    for frame in 0..2u8 {
        raw_gif.extend_from_slice(&[0x21, 0xF9, 0x04, 0x04, 0x0A, 0x00, 0x00, 0x00]);
        raw_gif.push(0x2C);
        raw_gif.extend_from_slice(&0u16.to_le_bytes());
        raw_gif.extend_from_slice(&0u16.to_le_bytes());
        raw_gif.extend_from_slice(&16u16.to_le_bytes());
        raw_gif.extend_from_slice(&16u16.to_le_bytes());
        raw_gif.push(0x87); // local CT of 256 entries
        for i in 0..256usize {
            let r = if frame == 0 { i as u8 } else { 255 - i as u8 };
            let g = if frame == 0 { (i / 2) as u8 } else { i as u8 };
            let b = frame * 120;
            raw_gif.extend_from_slice(&[r, g, b]);
        }
        // Encode 256 pixels 0..=255 with min_code_size = 8 cleanly via uncompressed LZW clear+codes.
        raw_gif.push(8); // min_code_size
        // Pack 9-bit codes: CLEAR(256), 0..=255, CLEAR, ... -> actually emit 128 codes per clear
        let mut bit_buf = 0u32;
        let mut bit_len = 0u32;
        let mut stream = Vec::new();
        let mut push_code = |code: u16, bits: u32| {
            bit_buf |= u32::from(code) << bit_len;
            bit_len += bits;
            while bit_len >= 8 {
                stream.push((bit_buf & 0xFF) as u8);
                bit_buf >>= 8;
                bit_len -= 8;
            }
        };
        push_code(256, 9);
        for px in 0..256u16 {
            if px == 128 {
                push_code(256, 9);
            }
            push_code(px, 9);
        }
        push_code(257, 9);
        if bit_len > 0 {
            stream.push((bit_buf & 0xFF) as u8);
        }
        for chunk in stream.chunks(255) {
            raw_gif.push(chunk.len() as u8);
            raw_gif.extend_from_slice(chunk);
        }
        raw_gif.push(0);
    }
    raw_gif.push(0x3B);

    let promoted = Project::from_bytes("gif", raw_gif).unwrap();
    assert_eq!(promoted.sprite.depth, Depth::Rgba);
    assert_eq!(promoted.sprite.frames().len(), 2);
}

#[test]
fn animated_webp_and_still_quality_options_round_trip() {
    let mut sprite = Sprite::blank(8, 6, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite.set_frame_duration(0, 75).unwrap();
    sprite
        .paint(0, layer, &[(1, 1), (2, 1)], [250, 40, 20, 255])
        .unwrap();
    let f1 = sprite.append_frame(165).unwrap();
    sprite
        .paint(f1, layer, &[(5, 4), (6, 4)], [20, 120, 240, 180])
        .unwrap();

    let encoded = Project::new(sprite.clone())
        .to_bytes_with_options(
            "webp",
            &ExportOptions::Webp(WebpOptions::default().with_loop_count(2)),
        )
        .unwrap()
        .primary;
    let decoded = Project::from_bytes("webp", encoded).unwrap();
    assert_eq!(decoded.sprite.frames().len(), 2);
    assert_eq!(decoded.sprite.frames()[0].duration(), 75);
    assert_eq!(decoded.sprite.frames()[1].duration(), 165);
    for f in 0..2 {
        assert_eq!(
            decoded.sprite.render(f, None, false).unwrap(),
            sprite.render(f, None, false).unwrap()
        );
    }

    // Still gradient image lossy vs lossless WebP.
    let mut grad = Sprite::blank(32, 32, Depth::Rgba).unwrap();
    let glayer = grad.layer_id_at(0).unwrap();
    let mut bytes = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32u8 {
        for x in 0..32u8 {
            bytes.extend_from_slice(&[x * 8, y * 8, (x ^ y) * 7, 255]);
        }
    }
    grad.set_cel(
        0,
        glayer,
        Cel::image(Image::from_bytes(32, 32, Depth::Rgba, bytes).unwrap()),
    )
    .unwrap();
    let low = encode_frame_bytes_with_options(
        &grad,
        0,
        "webp",
        &ExportOptions::Webp(WebpOptions {
            lossless: false,
            quality: 10,
            ..WebpOptions::default()
        }),
    )
    .unwrap();
    let high = encode_frame_bytes_with_options(
        &grad,
        0,
        "webp",
        &ExportOptions::Webp(WebpOptions {
            lossless: false,
            quality: 95,
            ..WebpOptions::default()
        }),
    )
    .unwrap();
    assert!(low.len() < high.len());
    let decoded_still = Project::from_bytes("webp", high).unwrap();
    assert_eq!(
        (decoded_still.sprite.width, decoded_still.sprite.height),
        (32, 32)
    );
}

#[test]
fn flic_exports_rgba_and_grayscale_through_e10_quantization() {
    let mut rgba = Sprite::blank(16, 12, Depth::Rgba).unwrap();
    let layer = rgba.layer_id_at(0).unwrap();
    rgba.set_frame_duration(0, 60).unwrap();
    let mut f0_bytes = Vec::with_capacity(16 * 12 * 4);
    for y in 0..12u8 {
        for x in 0..16u8 {
            f0_bytes.extend_from_slice(&[x * 16, y * 20, 40, 255]);
        }
    }
    rgba.set_cel(
        0,
        layer,
        Cel::image(Image::from_bytes(16, 12, Depth::Rgba, f0_bytes).unwrap()),
    )
    .unwrap();
    let f1 = rgba.append_frame(120).unwrap();
    let mut f1_bytes = Vec::with_capacity(16 * 12 * 4);
    for y in 0..12u8 {
        for x in 0..16u8 {
            f1_bytes.extend_from_slice(&[30, x * 15, y * 21, 255]);
        }
    }
    rgba.set_cel(
        f1,
        layer,
        Cel::image(Image::from_bytes(16, 12, Depth::Rgba, f1_bytes).unwrap()),
    )
    .unwrap();

    for ext in ["flc", "fli"] {
        let encoded = Project::new(rgba.clone()).to_bytes(ext).unwrap().primary;
        let decoded = Project::from_bytes(ext, encoded).unwrap();
        assert_eq!(decoded.sprite.depth, Depth::Indexed);
        assert_eq!(decoded.sprite.frames().len(), 2);
        assert_eq!(decoded.sprite.frames()[0].duration(), 60);
        assert_eq!(decoded.sprite.frames()[1].duration(), 120);
        assert!(decoded.sprite.palette(0).len() <= 256);
    }

    let mut gray = Sprite::blank(8, 8, Depth::Grayscale).unwrap();
    let gl = gray.layer_id_at(0).unwrap();
    let gbytes: Vec<u8> = (0..64u8).flat_map(|i| [i * 4, 255]).collect();
    gray.set_cel(
        0,
        gl,
        Cel::image(Image::from_bytes(8, 8, Depth::Grayscale, gbytes).unwrap()),
    )
    .unwrap();
    let flc_gray = Project::new(gray).to_bytes("flc").unwrap().primary;
    let decoded_gray = Project::from_bytes("flc", flc_gray).unwrap();
    assert_eq!(decoded_gray.sprite.depth, Depth::Indexed);
    assert_eq!(
        (decoded_gray.sprite.width, decoded_gray.sprite.height),
        (8, 8)
    );
}

#[test]
fn ico_multi_size_and_24bpp_entries_decode() {
    let mut sprite = Sprite::blank(32, 32, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite
        .paint(0, layer, &[(0, 0), (15, 15)], [210, 60, 40, 255])
        .unwrap();

    let ico = Project::new(sprite)
        .to_bytes_with_options(
            "ico",
            &ExportOptions::Ico(
                IcoOptions::with_sizes(vec![(16, 16), (32, 32), (48, 48)]).unwrap(),
            ),
        )
        .unwrap()
        .primary;
    let entries = decode_ico_entries(&ico).unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(
        entries
            .iter()
            .map(|e| (e.width, e.height))
            .collect::<Vec<_>>(),
        vec![(16, 16), (32, 32), (48, 48)]
    );
    assert_eq!(
        entries[1]
            .sprite
            .render(0, None, false)
            .unwrap()
            .pixel(0, 0),
        Some([210, 60, 40, 255].as_slice())
    );
    assert_eq!(
        entries[1]
            .sprite
            .render(0, None, false)
            .unwrap()
            .pixel(1, 0),
        Some([0, 0, 0, 0].as_slice())
    );

    // Bundled LibreSprite icons parse all entries cleanly.
    let ase_ico = include_bytes!("../../../data/icons/ase.ico");
    let doc_ico = include_bytes!("../../../data/icons/doc.ico");
    assert!(!decode_ico_entries(ase_ico).unwrap().is_empty());
    assert!(!decode_ico_entries(doc_ico).unwrap().is_empty());

    // Synthetic 2x2 24bpp BGR + 1bpp AND-mask ICO entry decodes cleanly via fallback.
    let mut ico24 = Vec::new();
    ico24.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    let mut dib = Vec::new();
    dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
    dib.extend_from_slice(&2i32.to_le_bytes()); // biWidth
    dib.extend_from_slice(&4i32.to_le_bytes()); // biHeight (2 * 2)
    dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    dib.extend_from_slice(&24u16.to_le_bytes()); // biBitCount
    dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    dib.extend_from_slice(&[0u8; 20]); // rest of BITMAPINFOHEADER
    // Bottom-up row 1 (y=1): [10,20,30], [40,50,60] + 2 pad bytes
    dib.extend_from_slice(&[30, 20, 10, 60, 50, 40, 0, 0]);
    // Bottom-up row 0 (y=0): [70,80,90], [100,110,120] + 2 pad bytes
    dib.extend_from_slice(&[90, 80, 70, 120, 110, 100, 0, 0]);
    // AND mask bottom-up: y=1 bit0=0 (opaque), bit1=1 (transparent); y=0 both opaque
    dib.extend_from_slice(&[0b0100_0000, 0, 0, 0]);
    dib.extend_from_slice(&[0b0000_0000, 0, 0, 0]);
    ico24.extend_from_slice(&[2, 2, 0, 0, 1, 0, 24, 0]);
    ico24.extend_from_slice(&(dib.len() as u32).to_le_bytes());
    ico24.extend_from_slice(&22u32.to_le_bytes());
    ico24.extend_from_slice(&dib);

    let decoded24 = decode_ico_entries(&ico24).unwrap();
    assert_eq!(decoded24.len(), 1);
    assert_eq!(decoded24[0].bits_per_pixel, 24);
    let rendered = decoded24[0].sprite.render(0, None, false).unwrap();
    assert_eq!(rendered.pixel(0, 0), Some([70, 80, 90, 255].as_slice()));
    assert_eq!(rendered.pixel(1, 1), Some([0, 0, 0, 0].as_slice()));
    let via_project = Project::from_bytes("ico", ico24).unwrap();
    assert_eq!(via_project.sprite.render(0, None, false).unwrap(), rendered);

    // Non-RGBA (indexed) PNG embedded in an ICO container decodes via png_codec fallback.
    let mut idx_img = Sprite::blank(2, 2, Depth::Indexed).unwrap();
    idx_img.palettes.insert(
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
    let il = idx_img.layer_id_at(0).unwrap();
    idx_img
        .set_cel(
            0,
            il,
            Cel::image(Image::from_bytes(2, 2, Depth::Indexed, vec![1, 0, 0, 1]).unwrap()),
        )
        .unwrap();
    let idx_png = Project::new(idx_img).to_bytes("png").unwrap().primary;
    let mut ico_idx_png = vec![0, 0, 1, 0, 1, 0, 2, 2, 0, 0, 1, 0, 8, 0];
    ico_idx_png.extend_from_slice(&(idx_png.len() as u32).to_le_bytes());
    ico_idx_png.extend_from_slice(&22u32.to_le_bytes());
    ico_idx_png.extend_from_slice(&idx_png);
    let decoded_idx_ico = Project::from_bytes("ico", ico_idx_png).unwrap();
    let idx_rendered = decoded_idx_ico.sprite.render(0, None, false).unwrap();
    assert_eq!(
        idx_rendered.pixel(0, 0),
        Some([10, 200, 30, 255].as_slice())
    );
    assert_eq!(idx_rendered.pixel(1, 0), Some([0, 0, 0, 0].as_slice()));

    // Crafted multi-entry ICO claiming >256 MiB total decoded pixels fails before OOM.
    let mut huge_ico = Vec::new();
    let fake_entries: u16 = 2000; // 2000 * 256 * 256 * 4 = 500 MiB > 256 MiB
    huge_ico.extend_from_slice(&[0, 0, 1, 0]);
    huge_ico.extend_from_slice(&fake_entries.to_le_bytes());
    for _ in 0..fake_entries {
        huge_ico.extend_from_slice(&[0, 0, 0, 0, 1, 0, 32, 0]);
        huge_ico.extend_from_slice(&0u32.to_le_bytes());
        huge_ico.extend_from_slice(&0u32.to_le_bytes());
    }
    assert!(decode_ico_entries(&huge_ico).is_err());
}

#[test]
fn jpeg_quality_grayscale_and_bmp_tga_encoding_match_parity() {
    let mut grad = Sprite::blank(32, 32, Depth::Rgba).unwrap();
    let gl = grad.layer_id_at(0).unwrap();
    let mut bytes = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32u8 {
        for x in 0..32u8 {
            bytes.extend_from_slice(&[x * 8, y * 8, ((x + y) * 4) % 255, 255]);
        }
    }
    grad.set_cel(
        0,
        gl,
        Cel::image(Image::from_bytes(32, 32, Depth::Rgba, bytes.clone()).unwrap()),
    )
    .unwrap();

    let low = Project::new(grad.clone())
        .to_bytes_with_options("jpg", &ExportOptions::Jpeg(JpegOptions::new(10).unwrap()))
        .unwrap()
        .primary;
    let high = Project::new(grad)
        .to_bytes_with_options("jpg", &ExportOptions::Jpeg(JpegOptions::new(95).unwrap()))
        .unwrap()
        .primary;
    assert!(low.len() < high.len());

    let diff_sum = |jpg: &[u8]| -> u64 {
        let dec = Project::from_bytes("jpg", jpg.to_vec()).unwrap();
        let out = dec.sprite.render(0, None, false).unwrap().to_bytes();
        bytes
            .iter()
            .zip(out.iter())
            .map(|(&a, &b)| u64::from(a.abs_diff(b)))
            .sum()
    };
    assert!(diff_sum(&high) < diff_sum(&low));

    // Grayscale JPEG round-trip preserves Depth::Grayscale.
    let mut gray = Sprite::blank(16, 16, Depth::Grayscale).unwrap();
    let g_layer = gray.layer_id_at(0).unwrap();
    let g_bytes: Vec<u8> = (0..256u16).flat_map(|i| [(i as u8), 255]).collect();
    gray.set_cel(
        0,
        g_layer,
        Cel::image(Image::from_bytes(16, 16, Depth::Grayscale, g_bytes).unwrap()),
    )
    .unwrap();
    let jpg_gray = Project::new(gray).to_bytes("jpg").unwrap().primary;
    let dec_gray = Project::from_bytes("jpg", jpg_gray).unwrap();
    assert_eq!(dec_gray.sprite.depth, Depth::Grayscale);

    // Opaque BMP writes 24bpp BITMAPINFOHEADER (size 40); uncompressed TGA uses image_type=2.
    let mut opaque = Sprite::blank(4, 3, Depth::Rgba).unwrap();
    let ol = opaque.layer_id_at(0).unwrap();
    opaque
        .set_cel(
            0,
            ol,
            Cel::image(
                Image::from_bytes(4, 3, Depth::Rgba, [120, 80, 40, 255].repeat(12)).unwrap(),
            ),
        )
        .unwrap();
    let bmp = Project::new(opaque.clone())
        .to_bytes("bmp")
        .unwrap()
        .primary;
    assert_eq!(u32::from_le_bytes(bmp[14..18].try_into().unwrap()), 40);
    assert_eq!(u16::from_le_bytes(bmp[28..30].try_into().unwrap()), 24);
    let tga = Project::new(opaque).to_bytes("tga").unwrap().primary;
    assert_eq!(tga[2], 2);
}

fn push_uncompressed_lzw(out: &mut Vec<u8>, min_code_size: u8, pixels: &[u8]) {
    out.push(min_code_size);
    let clear = 1u16 << min_code_size;
    let eoi = clear + 1;
    let bits = u32::from(min_code_size) + 1;
    let period = (1usize << bits) - usize::from(eoi) - 1;
    let mut bit_buf = 0u32;
    let mut bit_len = 0u32;
    let mut stream = Vec::new();
    let mut push_code = |code: u16| {
        bit_buf |= u32::from(code) << bit_len;
        bit_len += bits;
        while bit_len >= 8 {
            stream.push((bit_buf & 0xFF) as u8);
            bit_buf >>= 8;
            bit_len -= 8;
        }
    };
    push_code(clear);
    let mut since_clear = 0usize;
    for &px in pixels {
        if since_clear >= period {
            push_code(clear);
            since_clear = 0;
        }
        push_code(u16::from(px));
        since_clear += 1;
    }
    push_code(eoi);
    if bit_len > 0 {
        stream.push((bit_buf & 0xFF) as u8);
    }
    for chunk in stream.chunks(255) {
        out.push(chunk.len() as u8);
        out.extend_from_slice(chunk);
    }
    out.push(0);
}

#[test]
fn gif_disposal_restore_to_previous_clipping_hidden_groups_and_oom_bounds() {
    // 1. Disposal 3 (RestoreToPrevious) on Frame 0 (opaque) + Frame 1 (partial) + Frame 2 (>256 colors).
    let mut gif_d3 = Vec::new();
    gif_d3.extend_from_slice(b"GIF89a");
    gif_d3.extend_from_slice(&16u16.to_le_bytes());
    gif_d3.extend_from_slice(&16u16.to_le_bytes());
    gif_d3.extend_from_slice(&[0x70, 0, 0]);
    // Frame 0: 16x16 opaque Red with disposal = 3 (0x0C)
    gif_d3.extend_from_slice(&[0x21, 0xF9, 0x04, 0x0C, 0x0A, 0x00, 0x00, 0x00]);
    gif_d3.push(0x2C);
    gif_d3.extend_from_slice(&[0, 0, 0, 0, 16, 0, 16, 0, 0x80]);
    gif_d3.extend_from_slice(&[255, 0, 0, 0, 255, 0]);
    push_uncompressed_lzw(&mut gif_d3, 2, &vec![0; 256]);
    // Frame 1: 1x1 Blue at (0,0) with disposal = 1
    gif_d3.extend_from_slice(&[0x21, 0xF9, 0x04, 0x04, 0x0A, 0x00, 0x00, 0x00]);
    gif_d3.push(0x2C);
    gif_d3.extend_from_slice(&[0, 0, 0, 0, 1, 0, 1, 0, 0x80]);
    gif_d3.extend_from_slice(&[0, 0, 255, 0, 0, 0]);
    push_uncompressed_lzw(&mut gif_d3, 2, &[0]);
    // Frame 2: 256 distinct colors -> forces RGBA promotion
    gif_d3.extend_from_slice(&[0x21, 0xF9, 0x04, 0x04, 0x0A, 0x00, 0x00, 0x00]);
    gif_d3.push(0x2C);
    gif_d3.extend_from_slice(&[0, 0, 0, 0, 16, 0, 16, 0, 0x87]);
    for i in 0..256usize {
        gif_d3.extend_from_slice(&[i as u8, ((i * 3) % 256) as u8, 200]);
    }
    let indices: Vec<u8> = (0..=255).collect();
    push_uncompressed_lzw(&mut gif_d3, 8, &indices);
    gif_d3.push(0x3B);

    let decoded_d3 = Project::from_bytes("gif", gif_d3).unwrap();
    let f1_img = decoded_d3.sprite.render(1, None, false).unwrap();
    assert_eq!(f1_img.pixel(0, 0), Some([0, 0, 255, 255].as_slice()));
    assert_eq!(f1_img.pixel(1, 0), Some([0, 0, 0, 0].as_slice()));

    // 2. Indexed-only disposal 3 (RestoreToPrevious) on middle frame + out-of-bounds clipping.
    let mut gif_clip = Vec::new();
    gif_clip.extend_from_slice(b"GIF89a");
    gif_clip.extend_from_slice(&4u16.to_le_bytes());
    gif_clip.extend_from_slice(&4u16.to_le_bytes());
    gif_clip.extend_from_slice(&[0x81, 0, 0]); // 4-color GCT
    gif_clip.extend_from_slice(&[0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]);
    // Frame 0: 4x4 all Red (index 1), disposal = 1
    gif_clip.extend_from_slice(&[0x21, 0xF9, 0x04, 0x04, 0x05, 0x00, 0x00, 0x00]);
    gif_clip.push(0x2C);
    gif_clip.extend_from_slice(&[0, 0, 0, 0, 4, 0, 4, 0, 0x00]);
    push_uncompressed_lzw(&mut gif_clip, 2, &[1; 16]);
    // Frame 1: 4x4 Green (index 2) placed at (2,2) extending outside 4x4 screen, disposal = 3
    gif_clip.extend_from_slice(&[0x21, 0xF9, 0x04, 0x0C, 0x05, 0x00, 0x00, 0x00]);
    gif_clip.push(0x2C);
    gif_clip.extend_from_slice(&[2, 0, 2, 0, 4, 0, 4, 0, 0x00]);
    push_uncompressed_lzw(&mut gif_clip, 2, &[2; 16]);
    // Frame 2: 1x1 Blue (index 3) at (0,0) -> (2,2) must be restored to Frame 0's Red
    gif_clip.extend_from_slice(&[0x21, 0xF9, 0x04, 0x04, 0x05, 0x00, 0x00, 0x00]);
    gif_clip.push(0x2C);
    gif_clip.extend_from_slice(&[0, 0, 0, 0, 1, 0, 1, 0, 0x00]);
    push_uncompressed_lzw(&mut gif_clip, 2, &[3]);
    gif_clip.push(0x3B);

    let decoded_clip = Project::from_bytes("gif", gif_clip).unwrap();
    assert_eq!(decoded_clip.sprite.depth, Depth::Indexed);
    assert_eq!(
        decoded_clip
            .sprite
            .render(1, None, false)
            .unwrap()
            .pixel(3, 3),
        Some([0, 255, 0, 255].as_slice())
    );
    let f2_clip = decoded_clip.sprite.render(2, None, false).unwrap();
    assert_eq!(f2_clip.pixel(0, 0), Some([0, 0, 255, 255].as_slice()));
    assert_eq!(f2_clip.pixel(3, 3), Some([255, 0, 0, 255].as_slice()));

    // 3. Hidden group with visible child must NOT leak into indexed GIF export.
    let mut grp_sprite = Sprite::blank(2, 2, Depth::Indexed).unwrap();
    grp_sprite.palettes.insert(
        0,
        vec![
            PaletteEntry {
                color: [0, 0, 0, 0],
                name: None,
            },
            PaletteEntry {
                color: [220, 20, 20, 255],
                name: None,
            },
            PaletteEntry {
                color: [20, 40, 220, 255],
                name: None,
            },
        ],
    );
    let base = grp_sprite.layer_id_at(0).unwrap();
    grp_sprite
        .set_cel(
            0,
            base,
            Cel::image(Image::from_bytes(2, 2, Depth::Indexed, vec![1; 4]).unwrap()),
        )
        .unwrap();
    let mut hidden_group = Layer::group("Hidden");
    hidden_group.set_visible(false);
    grp_sprite.add_layer(hidden_group, 0).unwrap();
    let child = grp_sprite.add_layer(Layer::image("Child"), 1).unwrap();
    grp_sprite
        .set_cel(
            0,
            child,
            Cel::image(Image::from_bytes(2, 2, Depth::Indexed, vec![2; 4]).unwrap()),
        )
        .unwrap();
    let grp_gif = Project::new(grp_sprite.clone())
        .to_bytes("gif")
        .unwrap()
        .primary;
    let grp_reopened = Project::from_bytes("gif", grp_gif).unwrap();
    assert_eq!(
        grp_reopened.sprite.render(0, None, false).unwrap(),
        grp_sprite.render(0, None, false).unwrap()
    );

    // 4. OOM / dimension guards on malformed GIF screen and frame descriptors.
    let mut oom_frame = Vec::from(*b"GIF89a");
    oom_frame.extend_from_slice(&1u16.to_le_bytes());
    oom_frame.extend_from_slice(&1u16.to_le_bytes());
    oom_frame.extend_from_slice(&[0x80, 0, 0, 0, 0, 0, 255, 0, 0]);
    oom_frame.push(0x2C);
    oom_frame.extend_from_slice(&0u16.to_le_bytes());
    oom_frame.extend_from_slice(&0u16.to_le_bytes());
    oom_frame.extend_from_slice(&u16::MAX.to_le_bytes());
    oom_frame.extend_from_slice(&u16::MAX.to_le_bytes());
    oom_frame.extend_from_slice(&[0x00, 0x02, 0x02, 0x44, 0x01, 0x00, 0x3B]);
    assert!(Project::from_bytes("gif", oom_frame).is_err());

    let mut huge_screen = Vec::from(*b"GIF89a");
    huge_screen.extend_from_slice(&u16::MAX.to_le_bytes());
    huge_screen.extend_from_slice(&10u16.to_le_bytes());
    huge_screen.extend_from_slice(&[0x80, 0, 0, 0, 0, 0, 255, 0, 0, 0x3B]);
    assert!(Project::from_bytes("gif", huge_screen).is_err());
}
