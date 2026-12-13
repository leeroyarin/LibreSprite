// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{Project, ase};
use pixelee_core::{
    Cel, CelData, Depth, ExternalFile, ExternalKind, ExternalTileset, Image, Layer, PaletteEntry,
    PropertyValue, Sprite, TILESET_FLAG_EMBEDDED, TILESET_FLAG_EXTERNAL, TILESET_FLAG_MATCH_DIAG,
    TILESET_FLAG_MATCH_X, TILESET_FLAG_MATCH_Y, TILESET_FLAG_ZERO_EMPTY, Tile, TileEntry,
    TileMasks, Tilemap, Tileset, UserData,
};
use std::io::Cursor;

fn build_ase(frames: &[&[Vec<u8>]]) -> Vec<u8> {
    let mut frame_bytes = Vec::new();
    for chunks in frames {
        let joined: Vec<u8> = chunks.iter().flat_map(|c| c.iter().copied()).collect();
        let chunk_count = chunks.len() as u32;
        let frame_size = 16u32 + joined.len() as u32;
        frame_bytes.extend_from_slice(&frame_size.to_le_bytes());
        frame_bytes.extend_from_slice(&0xf1fau16.to_le_bytes());
        let old_count = u16::try_from(chunk_count).unwrap_or(u16::MAX);
        frame_bytes.extend_from_slice(&old_count.to_le_bytes());
        frame_bytes.extend_from_slice(&100u16.to_le_bytes());
        frame_bytes.extend_from_slice(&[0u8; 2]);
        frame_bytes.extend_from_slice(&chunk_count.to_le_bytes());
        frame_bytes.extend_from_slice(&joined);
    }

    let total_size = 128u32 + frame_bytes.len() as u32;
    let mut header = vec![0u8; 128];
    header[0..4].copy_from_slice(&total_size.to_le_bytes());
    header[4..6].copy_from_slice(&0xa5e0u16.to_le_bytes());
    header[6..8].copy_from_slice(&(frames.len() as u16).to_le_bytes());
    header[8..10].copy_from_slice(&8u16.to_le_bytes());
    header[10..12].copy_from_slice(&8u16.to_le_bytes());
    header[12..14].copy_from_slice(&32u16.to_le_bytes());
    header[14..18].copy_from_slice(&1u32.to_le_bytes());
    header[18..20].copy_from_slice(&100u16.to_le_bytes());
    header.extend_from_slice(&frame_bytes);
    header
}

fn chunk(kind: u16, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(6 + body.len());
    out.extend_from_slice(&((6 + body.len()) as u32).to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(body);
    out
}

fn ase_string(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + text.len());
    out.extend_from_slice(&(text.len() as u16).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    out
}

#[test]
fn tileset_round_trips() {
    let mut sprite = Sprite::from_image(Image::blank(8, 8, Depth::Rgba, 0).unwrap()).unwrap();
    sprite
        .external_files_mut()
        .insert(ExternalFile {
            id: 7,
            kind: ExternalKind::Tileset,
            name: "world.aseprite".into(),
        })
        .unwrap();

    // 1. Embedded + external + match flags, tile 0 empty, tiles 1..2 populated.
    let tile1 = Image::from_bytes(
        2,
        2,
        Depth::Rgba,
        vec![
            255, 0, 0, 255, 0, 255, 0, 255, //
            0, 0, 255, 255, 255, 255, 0, 255,
        ],
    )
    .unwrap();
    let tile2 = Image::from_bytes(2, 2, Depth::Rgba, vec![99; 16]).unwrap();
    let mut embedded = Tileset::from_parts(
        0,
        "Ground",
        TILESET_FLAG_EXTERNAL
            | TILESET_FLAG_EMBEDDED
            | TILESET_FLAG_ZERO_EMPTY
            | TILESET_FLAG_MATCH_X
            | TILESET_FLAG_MATCH_Y
            | TILESET_FLAG_MATCH_DIAG,
        1,
        2,
        2,
        Depth::Rgba,
        Some(ExternalTileset {
            file_id: 7,
            tileset_id: 3,
        }),
        vec![
            Tile::empty(2, 2, Depth::Rgba).unwrap(),
            Tile::new(tile1),
            Tile::new(tile2),
        ],
    )
    .unwrap();
    let mut ts_ud = UserData::new(Some("ground set".into()), Some([10, 20, 30, 255]));
    ts_ud
        .set_user_property("atlas", PropertyValue::Bool(true))
        .unwrap();
    embedded.set_user_data(ts_ud);
    embedded
        .set_tile_user_data(2, UserData::with_text("stone"))
        .unwrap();

    // 2. External-only tileset (no embedded pixels, metadata slots only).
    let external_only = Tileset::from_parts(
        1,
        "LinkedOnly",
        TILESET_FLAG_EXTERNAL | TILESET_FLAG_ZERO_EMPTY,
        0,
        4,
        4,
        Depth::Rgba,
        Some(ExternalTileset {
            file_id: 7,
            tileset_id: 9,
        }),
        vec![Tile::metadata_only(), Tile::metadata_only()],
    )
    .unwrap();

    sprite.add_tileset(embedded.clone()).unwrap();
    sprite.add_tileset(external_only.clone()).unwrap();

    let mut encoded = Cursor::new(Vec::new());
    ase::encode(&sprite, &mut encoded).unwrap();
    let project = ase::decode(encoded.into_inner()).unwrap();
    assert!(project.warnings().is_empty());
    assert_eq!(project.sprite.tilesets().len(), 2);
    assert_eq!(project.sprite.tilesets()[0], embedded);
    assert_eq!(project.sprite.tilesets()[1], external_only);
    assert_eq!(
        project.sprite.tilesets()[0].tiles()[0]
            .image()
            .unwrap()
            .to_bytes(),
        vec![0u8; 16]
    );

    // Editable re-save works cleanly (no unhandled chunks).
    let mut edited = project.sprite.clone();
    edited
        .edit_tileset(0, |ts| ts.set_name("GroundV2"))
        .unwrap();
    let resaved = project.to_bytes_sprite(&edited, "ase").unwrap();
    let reopened = ase::decode(resaved.primary).unwrap();
    assert_eq!(reopened.sprite.tilesets()[0].name(), "GroundV2");

    // Unknown 0x2023 flag bit keeps chunk unhandled without crashing open.
    let mut future_body = Vec::new();
    future_body.extend_from_slice(&0u32.to_le_bytes());
    future_body.extend_from_slice(&0x80u32.to_le_bytes());
    future_body.extend_from_slice(&0u32.to_le_bytes());
    future_body.extend_from_slice(&4u16.to_le_bytes());
    future_body.extend_from_slice(&4u16.to_le_bytes());
    future_body.extend_from_slice(&1i16.to_le_bytes());
    future_body.extend_from_slice(&[0u8; 14]);
    future_body.extend_from_slice(&ase_string("Future"));
    let future_raw = build_ase(&[&[chunk(0x2023, &future_body)]]);
    let future_proj = ase::decode(future_raw).unwrap();
    assert!(future_proj.sprite.tilesets().is_empty());
    let mut future_edited = future_proj.sprite.clone();
    future_edited.set_frame_duration(0, 123).unwrap();
    assert!(future_proj.to_bytes_sprite(&future_edited, "ase").is_err());

    // Unresolved extension property on a tile produces an import warning.
    let mut warn_sprite = Sprite::from_image(Image::blank(4, 4, Depth::Rgba, 0).unwrap()).unwrap();
    let mut warn_ts = Tileset::new(0, "WarnSet", 2, 2, Depth::Rgba).unwrap();
    let mut ext_ud = UserData::default();
    ext_ud
        .set_extension_property(55, "k", PropertyValue::U8(1))
        .unwrap();
    warn_ts.set_tile_user_data(0, ext_ud).unwrap();
    warn_sprite.add_tileset(warn_ts).unwrap();
    let mut warn_bytes = Cursor::new(Vec::new());
    ase::encode(&warn_sprite, &mut warn_bytes).unwrap();
    let warned = ase::decode(warn_bytes.into_inner()).unwrap();
    assert!(
        warned
            .warnings()
            .iter()
            .any(|w| w.contains("tile 0 of tileset \"WarnSet\"") && w.contains("extension 55"))
    );
}

#[test]
fn tilemap_cel_round_trips_with_flips() {
    let mut sprite = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.append_frame(100).unwrap();

    let mut tileset = Tileset::new(0, "Tiles", 2, 2, Depth::Rgba).unwrap();
    // Asymmetric 2x2 tile so all flip combinations produce distinct pixels.
    let tile1 = Image::from_bytes(
        2,
        2,
        Depth::Rgba,
        vec![
            10, 0, 0, 255, 20, 0, 0, 255, //
            30, 0, 0, 255, 40, 0, 0, 255,
        ],
    )
    .unwrap();
    assert_eq!(tileset.push_tile(tile1).unwrap(), 1);
    let ts_idx = sprite.add_tileset(tileset).unwrap() as u32;

    let layer_id = sprite.add_layer(Layer::tilemap("Map", ts_idx), 0).unwrap();

    // Frame 0: standard 32-bit masks with empty + X/Y/D flips.
    let map0 = Tilemap::new(
        2,
        2,
        vec![
            TileEntry::EMPTY,
            TileEntry::new(1, true, false, false),
            TileEntry::new(1, false, true, false),
            TileEntry::new(1, true, true, true),
        ],
    )
    .unwrap();
    sprite.set_cel(0, layer_id, Cel::tilemap(map0)).unwrap();

    // Frame 1: linked tilemap cel pointing to frame 0.
    let mut link = Cel::tilemap(Tilemap::new(0, 0, vec![]).unwrap());
    link.data = CelData::Link(0);
    sprite.set_cel(1, layer_id, link).unwrap();

    // Custom non-default 16-bit and 8-bit masks stored in the file.
    let masks16 = TileMasks::new(16, 0x03ff, 0x1000, 0x2000, 0x4000).unwrap();
    let map1 = Tilemap::with_masks(
        2,
        1,
        masks16,
        vec![
            TileEntry::new(1, false, false, true),
            TileEntry::new(1, true, true, false),
        ],
    )
    .unwrap();
    let layer16 = sprite
        .add_layer(Layer::tilemap("Map16", ts_idx), 0)
        .unwrap();
    sprite.set_cel(0, layer16, Cel::tilemap(map1)).unwrap();

    let masks8 = TileMasks::new(8, 0x0f, 0x10, 0x20, 0x40).unwrap();
    let map8 =
        Tilemap::with_masks(1, 1, masks8, vec![TileEntry::new(1, true, false, true)]).unwrap();
    let layer8 = sprite.add_layer(Layer::tilemap("Map8", ts_idx), 0).unwrap();
    sprite.set_cel(0, layer8, Cel::tilemap(map8)).unwrap();

    // Incompatible cel/layer combinations are rejected.
    let img_layer = sprite.add_image_layer().unwrap();
    assert!(
        sprite
            .set_cel(
                0,
                img_layer,
                Cel::tilemap(Tilemap::new(0, 0, vec![]).unwrap()),
            )
            .is_err()
    );
    assert!(
        sprite
            .set_cel(
                0,
                layer_id,
                Cel::image(Image::blank(2, 2, Depth::Rgba, 0).unwrap()),
            )
            .is_err()
    );

    let mut encoded = Cursor::new(Vec::new());
    ase::encode(&sprite, &mut encoded).unwrap();
    let decoded = ase::decode(encoded.into_inner()).unwrap().sprite;
    assert_eq!(decoded, sprite);
    assert_eq!(decoded.tilemap(1, layer_id), decoded.tilemap(0, layer_id));
    assert_eq!(decoded.tilemap(0, layer16).unwrap().masks(), masks16);
    assert_eq!(decoded.tilemap(0, layer8).unwrap().masks(), masks8);

    // Rendering composes tiles and respects empty tile 0 and flip bits.
    let rendered = decoded.render(0, Some(layer_id), false).unwrap();
    let bytes = rendered.to_bytes();
    // Top-left 2x2 (empty tile 0) stays transparent; top-right (flip_x) swaps [10,20] -> [20,10].
    assert_eq!(&bytes[0..8], &[0; 8]);
    assert_eq!(&bytes[8..16], &[20, 0, 0, 255, 10, 0, 0, 255]);
}

#[test]
fn tileset_base_index_numbering() {
    let mut sprite_b1 = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    sprite_b1.append_frame(100).unwrap();
    let mut ts1 = Tileset::new(0, "Base1", 2, 2, Depth::Rgba).unwrap();
    ts1.set_base_index(1);
    let tile = Image::from_bytes(2, 2, Depth::Rgba, vec![42; 16]).unwrap();
    let id1 = ts1.push_tile(tile.clone()).unwrap();
    assert_eq!(id1, 1);
    let idx1 = sprite_b1.add_tileset(ts1).unwrap() as u32;
    let l1 = sprite_b1.add_layer(Layer::tilemap("Map", idx1), 0).unwrap();
    sprite_b1
        .set_cel(
            0,
            l1,
            Cel::tilemap(
                Tilemap::new(
                    2,
                    1,
                    vec![TileEntry::EMPTY, TileEntry::new(1, false, false, false)],
                )
                .unwrap(),
            ),
        )
        .unwrap();

    let mut sprite_b0 = sprite_b1.clone();
    sprite_b0
        .edit_tileset(0, |ts| ts.set_base_index(0))
        .unwrap();

    let mut bytes1 = Cursor::new(Vec::new());
    ase::encode(&sprite_b1, &mut bytes1).unwrap();
    let dec1 = ase::decode(bytes1.into_inner()).unwrap().sprite;

    let mut bytes0 = Cursor::new(Vec::new());
    ase::encode(&sprite_b0, &mut bytes0).unwrap();
    let dec0 = ase::decode(bytes0.into_inner()).unwrap().sprite;

    // Tile ID 0 remains empty and tile ID 1 keeps identical cel IDs and pixels.
    assert_eq!(dec1.tilesets()[0].base_index(), 1);
    assert_eq!(dec0.tilesets()[0].base_index(), 0);
    assert_eq!(dec1.tilesets()[0].display_index(0), None);
    assert_eq!(dec0.tilesets()[0].display_index(0), None);
    assert_eq!(dec1.tilesets()[0].display_index(1), Some(1));
    assert_eq!(dec0.tilesets()[0].display_index(1), Some(0));
    assert_eq!(dec1.tilemap(0, l1), dec0.tilemap(0, l1));
    assert_eq!(
        dec1.render(0, None, false).unwrap(),
        dec0.render(0, None, false).unwrap()
    );
}

#[test]
fn tilemap_guards_rendering_and_timeline_edits() {
    let mut sprite = Sprite::empty(4, 2, Depth::Indexed).unwrap();
    sprite.palettes.insert(
        0,
        vec![
            PaletteEntry {
                color: [0, 0, 0, 0],
                name: None,
            },
            PaletteEntry {
                color: [200, 30, 40, 255],
                name: None,
            },
            PaletteEntry {
                color: [30, 180, 70, 255],
                name: None,
            },
            PaletteEntry {
                color: [40, 90, 220, 255],
                name: None,
            },
        ],
    );
    sprite.append_frame(100).unwrap();
    sprite.append_frame(100).unwrap();

    let base = sprite.add_image_layer().unwrap();
    let mut tileset = Tileset::new(0, "IndexedTiles", 2, 2, Depth::Indexed).unwrap();
    let tile1 = Image::from_bytes(2, 2, Depth::Indexed, vec![1, 2, 3, 0]).unwrap();
    assert_eq!(tileset.push_tile(tile1).unwrap(), 1);
    let ts_idx = sprite.add_tileset(tileset).unwrap() as u32;
    let map_layer = sprite.add_layer(Layer::tilemap("Map", ts_idx), 0).unwrap();

    let map = Tilemap::new(
        2,
        1,
        vec![TileEntry::EMPTY, TileEntry::new(1, true, false, false)],
    )
    .unwrap();
    sprite
        .set_cel(0, map_layer, Cel::tilemap(map.clone()))
        .unwrap();
    let mut link = Cel::tilemap(Tilemap::new(0, 0, vec![]).unwrap());
    link.data = CelData::Link(0);
    sprite.set_cel(1, map_layer, link).unwrap();

    // Direct pixel painting, layer type mutation, merge down, and background conversion reject tilemaps.
    assert!(
        sprite
            .paint(0, map_layer, &[(0, 0)], [200, 30, 40, 255])
            .is_err()
    );
    assert!(matches!(
        sprite.cel(0, map_layer).unwrap().data,
        CelData::Tilemap(_)
    ));
    assert!(
        sprite
            .edit_layer(map_layer, |layer| {
                let mut replacement = Layer::image("NotTilemap");
                replacement.set_name("NotTilemap");
                *layer = replacement;
            })
            .is_err()
    );
    assert!(sprite.merge_layer_down(map_layer).is_err());
    assert!(sprite.convert_to_background(map_layer, &[1]).is_err());

    // put_timeline_cel validates tilemap vs image cels; unlink_timeline_cel detaches linked tilemaps.
    assert!(
        sprite
            .put_timeline_cel(
                (0, map_layer),
                Cel::image(Image::blank(2, 2, Depth::Indexed, 0).unwrap()),
                false,
                None,
            )
            .is_err()
    );
    assert!(
        sprite
            .put_timeline_cel((1, base), Cel::tilemap(map.clone()), false, None)
            .is_err()
    );
    assert!(sprite.unlink_timeline_cel((1, map_layer)).unwrap());
    assert_eq!(
        sprite.cel(1, map_layer).unwrap().data,
        CelData::Tilemap(map)
    );

    // Indexed rendering and GIF export include the visible tilemap layer with flipped tiles.
    let indexed = sprite.render_indexed(0, None, false).unwrap();
    assert_eq!(
        indexed.to_bytes(),
        vec![
            0, 0, 2, 1, //
            0, 0, 0, 3,
        ]
    );
    let gif_bytes = Project::new(sprite.clone())
        .to_bytes("gif")
        .unwrap()
        .primary;
    let gif_sprite = Project::from_bytes("gif", gif_bytes).unwrap().sprite;
    let gif_rendered = gif_sprite.render(0, None, false).unwrap();
    assert_eq!(
        gif_rendered.to_bytes(),
        sprite.render(0, None, false).unwrap().to_bytes()
    );
}

#[test]
fn tileset_validation_and_malformed_ase_cases() {
    assert!(Tileset::new(0, "BadW", 0, 2, Depth::Rgba).is_err());
    assert!(Tileset::new(0, "BadH", 2, 0, Depth::Rgba).is_err());
    assert!(
        Tileset::from_parts(
            0,
            "Mismatch",
            TILESET_FLAG_EMBEDDED,
            1,
            2,
            2,
            Depth::Rgba,
            None,
            vec![Tile::metadata_only()],
        )
        .is_err()
    );
    assert!(
        Tileset::from_parts(
            0,
            "BadExtFlag",
            TILESET_FLAG_EXTERNAL,
            1,
            2,
            2,
            Depth::Rgba,
            None,
            vec![],
        )
        .is_err()
    );
    assert!(TileMasks::new(12, 0xff, 0, 0, 0).is_err());
    assert!(TileMasks::new(8, 0x01ff, 0, 0, 0).is_err());
    assert!(TileMasks::new(32, 0xff, 0x80, 0, 0).is_err());
    assert!(
        TileMasks::DEFAULT
            .encode_word(TileEntry::new(0x2000_0000, false, false, false))
            .is_err()
    );
    let no_flip = TileMasks::new(8, 0xff, 0, 0, 0).unwrap();
    assert!(
        no_flip
            .encode_word(TileEntry::new(1, true, false, false))
            .is_err()
    );

    // Malformed ASE cel type 3 with wrong compressed payload size is rejected.
    let mut ts_body = Vec::new();
    ts_body.extend_from_slice(&0u32.to_le_bytes());
    ts_body.extend_from_slice(&4u32.to_le_bytes());
    ts_body.extend_from_slice(&2u32.to_le_bytes());
    ts_body.extend_from_slice(&2u16.to_le_bytes());
    ts_body.extend_from_slice(&2u16.to_le_bytes());
    ts_body.extend_from_slice(&1i16.to_le_bytes());
    ts_body.extend_from_slice(&[0u8; 14]);
    ts_body.extend_from_slice(&ase_string("Tiles"));

    let mut layer_body = Vec::new();
    layer_body.extend_from_slice(&3u16.to_le_bytes());
    layer_body.extend_from_slice(&2u16.to_le_bytes());
    layer_body.extend_from_slice(&0u16.to_le_bytes());
    layer_body.extend_from_slice(&[0u8; 4]);
    layer_body.extend_from_slice(&0u16.to_le_bytes());
    layer_body.extend_from_slice(&[255, 0, 0, 0]);
    layer_body.extend_from_slice(&ase_string("Map"));
    layer_body.extend_from_slice(&0u32.to_le_bytes());

    let mut bad_cel = Vec::new();
    bad_cel.extend_from_slice(&0u16.to_le_bytes());
    bad_cel.extend_from_slice(&0i16.to_le_bytes());
    bad_cel.extend_from_slice(&0i16.to_le_bytes());
    bad_cel.push(255);
    bad_cel.extend_from_slice(&3u16.to_le_bytes());
    bad_cel.extend_from_slice(&0i16.to_le_bytes());
    bad_cel.extend_from_slice(&[0u8; 7]);
    bad_cel.extend_from_slice(&2u16.to_le_bytes());
    bad_cel.extend_from_slice(&2u16.to_le_bytes());
    bad_cel.extend_from_slice(&32u16.to_le_bytes());
    bad_cel.extend_from_slice(&0x1fff_ffffu32.to_le_bytes());
    bad_cel.extend_from_slice(&0x2000_0000u32.to_le_bytes());
    bad_cel.extend_from_slice(&0x4000_0000u32.to_le_bytes());
    bad_cel.extend_from_slice(&0x8000_0000u32.to_le_bytes());
    bad_cel.extend_from_slice(&[0u8; 10]);
    // Invalid zlib stream:
    bad_cel.extend_from_slice(&[0x00, 0x01, 0x02]);

    let raw = build_ase(&[&[
        chunk(0x2023, &ts_body),
        chunk(0x2004, &layer_body),
        chunk(0x2005, &bad_cel),
    ]]);
    assert!(ase::decode(raw).is_err());

    // Malformed: layer_type == 2 with SmartObject (0x80) or Background (0x08) flag.
    for invalid_flag in [0x80u16, 0x08u16] {
        let mut bad_layer = layer_body.clone();
        bad_layer[0..2].copy_from_slice(&(3u16 | invalid_flag).to_le_bytes());
        let raw = build_ase(&[&[chunk(0x2023, &ts_body), chunk(0x2004, &bad_layer)]]);
        assert!(
            ase::decode(raw).is_err(),
            "layer_type == 2 with flag {invalid_flag:#x} must be rejected"
        );
    }

    // Malformed: layer_type == 2 referencing missing/out-of-range tileset index.
    let mut bad_ref_layer = layer_body.clone();
    let len = bad_ref_layer.len();
    bad_ref_layer[len - 4..len].copy_from_slice(&99u32.to_le_bytes());
    let raw = build_ase(&[&[chunk(0x2023, &ts_body), chunk(0x2004, &bad_ref_layer)]]);
    assert!(ase::decode(raw).is_err());

    // Malformed: external-only tileset exceeding MAX_IMAGE_DIMENSION.
    let mut huge_ts = Vec::new();
    huge_ts.extend_from_slice(&0u32.to_le_bytes());
    huge_ts.extend_from_slice(&TILESET_FLAG_EXTERNAL.to_le_bytes());
    huge_ts.extend_from_slice(&1u32.to_le_bytes());
    huge_ts.extend_from_slice(&u16::MAX.to_le_bytes());
    huge_ts.extend_from_slice(&2u16.to_le_bytes());
    huge_ts.extend_from_slice(&1i16.to_le_bytes());
    huge_ts.extend_from_slice(&[0u8; 14]);
    huge_ts.extend_from_slice(&ase_string("Huge"));
    huge_ts.extend_from_slice(&0u32.to_le_bytes());
    huge_ts.extend_from_slice(&0u32.to_le_bytes());
    assert!(ase::decode(build_ase(&[&[chunk(0x2023, &huge_ts)]])).is_err());
    assert!(
        Tileset::from_parts(
            0,
            "Huge",
            0,
            1,
            u16::MAX,
            2,
            Depth::Rgba,
            None,
            vec![Tile::metadata_only()],
        )
        .is_err()
    );
}

#[test]
fn tileset_color_mode_conversion_and_nonsquare_indexed_flip() {
    use pixelee_core::quantize::Dithering;

    let mut sprite = Sprite::empty(4, 2, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.transparent = 2;
    sprite.palettes.insert(
        0,
        vec![
            PaletteEntry {
                color: [200, 30, 40, 255],
                name: None,
            },
            PaletteEntry {
                color: [30, 180, 70, 255],
                name: None,
            },
            PaletteEntry {
                color: [0, 0, 0, 0],
                name: None,
            },
        ],
    );

    let mut tileset = Tileset::new(0, "Converted", 4, 2, Depth::Rgba).unwrap();
    let tile1 = Image::from_bytes(
        4,
        2,
        Depth::Rgba,
        vec![
            200, 30, 40, 255, 30, 180, 70, 255, 200, 30, 40, 255, 0, 0, 0, 0, //
            30, 180, 70, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
    )
    .unwrap();
    assert_eq!(tileset.push_tile(tile1).unwrap(), 1);
    tileset
        .set_tile_user_data(1, UserData::with_text("keep-ud"))
        .unwrap();
    let ext = Tileset::from_parts(
        1,
        "External",
        TILESET_FLAG_EXTERNAL,
        1,
        2,
        2,
        Depth::Rgba,
        Some(ExternalTileset {
            file_id: 1,
            tileset_id: 0,
        }),
        vec![Tile::metadata_only()],
    )
    .unwrap();
    let ts_idx = sprite.add_tileset(tileset).unwrap() as u32;
    sprite.add_tileset(ext).unwrap();

    let map_layer = sprite.add_layer(Layer::tilemap("Map", ts_idx), 0).unwrap();
    let map = Tilemap::new(1, 1, vec![TileEntry::new(1, false, false, true)]).unwrap();
    sprite.set_cel(0, map_layer, Cel::tilemap(map)).unwrap();

    assert!(
        sprite
            .set_color_mode(Depth::Indexed, Dithering::None)
            .unwrap()
    );
    assert_eq!(sprite.tilesets()[0].depth(), Depth::Indexed);
    assert_eq!(sprite.tilesets()[1].depth(), Depth::Indexed);
    assert_eq!(
        sprite.tilesets()[0].tiles()[1].user_data().text.as_deref(),
        Some("keep-ud")
    );

    // Non-square 4x2 indexed tile with flip_d: out-of-range mapped pixels keep transparent index 2, not 0.
    let indexed = sprite.render_indexed(0, None, false).unwrap();
    assert_eq!(
        indexed.to_bytes(),
        vec![
            0, 1, 2, 2, //
            1, 2, 2, 2,
        ]
    );

    let mut encoded = Cursor::new(Vec::new());
    ase::encode(&sprite, &mut encoded).unwrap();
    let reopened = ase::decode(encoded.into_inner()).unwrap().sprite;
    assert_eq!(reopened, sprite);

    assert!(
        sprite
            .set_color_mode(Depth::Grayscale, Dithering::None)
            .unwrap()
    );
    assert_eq!(sprite.tilesets()[0].depth(), Depth::Grayscale);
    assert!(sprite.set_color_mode(Depth::Rgba, Dithering::None).unwrap());
    assert_eq!(sprite.tilesets()[0].depth(), Depth::Rgba);
}
