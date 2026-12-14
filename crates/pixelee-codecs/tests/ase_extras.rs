// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{AseOptions, Error, ExportOptions, Project, ase};
use pixelee_core::{
    BlendMode, Cel, CelData, CelExtra, Depth, Image, Layer, LayerFlag, PixelRatio, Sprite,
    SpriteGrid, Tag, TagDirection, TileEntry, Tilemap, Tileset, UnknownChunk, UserData,
};

fn build_ase(width: u16, height: u16, depth: u16, frames: &[Vec<Vec<u8>>]) -> Vec<u8> {
    let mut file = Vec::new();
    file.extend_from_slice(&0_u32.to_le_bytes());
    file.extend_from_slice(&0xa5e0_u16.to_le_bytes());
    file.extend_from_slice(&(frames.len() as u16).to_le_bytes());
    file.extend_from_slice(&width.to_le_bytes());
    file.extend_from_slice(&height.to_le_bytes());
    file.extend_from_slice(&depth.to_le_bytes());
    file.extend_from_slice(&1_u32.to_le_bytes());
    file.extend_from_slice(&100_u16.to_le_bytes());
    file.extend_from_slice(&[0; 8]);
    file.extend_from_slice(&[0; 4]);
    file.extend_from_slice(&256_u16.to_le_bytes());
    file.extend_from_slice(&[1, 1]);
    file.extend_from_slice(&[0; 8]);
    file.resize(128, 0);

    for chunks in frames {
        let mut body = Vec::new();
        for chunk in chunks {
            body.extend_from_slice(chunk);
        }
        let frame_size = (16 + body.len()) as u32;
        file.extend_from_slice(&frame_size.to_le_bytes());
        file.extend_from_slice(&0xf1fa_u16.to_le_bytes());
        file.extend_from_slice(&(chunks.len() as u16).to_le_bytes());
        file.extend_from_slice(&100_u16.to_le_bytes());
        file.extend_from_slice(&[0; 2]);
        file.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
        file.extend_from_slice(&body);
    }

    let total_len = file.len() as u32;
    file[0..4].copy_from_slice(&total_len.to_le_bytes());
    file
}

fn chunk(kind: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(6 + payload.len());
    out.extend_from_slice(&((6 + payload.len()) as u32).to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn ase_string(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + text.len());
    out.extend_from_slice(&(text.len() as u16).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    out
}

fn layer_chunk(name: &str) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&3_u16.to_le_bytes());
    payload.extend_from_slice(&0_u16.to_le_bytes());
    payload.extend_from_slice(&0_u16.to_le_bytes());
    payload.extend_from_slice(&[0; 4]);
    payload.extend_from_slice(&0_u16.to_le_bytes());
    payload.extend_from_slice(&[255, 0, 0, 0]);
    payload.extend_from_slice(&ase_string(name));
    chunk(0x2004, &payload)
}

fn raw_cel_chunk(layer: u16, x: i16, y: i16, width: u16, height: u16, pixels: &[u8]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&layer.to_le_bytes());
    payload.extend_from_slice(&x.to_le_bytes());
    payload.extend_from_slice(&y.to_le_bytes());
    payload.push(255);
    payload.extend_from_slice(&0_u16.to_le_bytes());
    payload.extend_from_slice(&0_i16.to_le_bytes());
    payload.extend_from_slice(&[0; 5]);
    payload.extend_from_slice(&width.to_le_bytes());
    payload.extend_from_slice(&height.to_le_bytes());
    payload.extend_from_slice(pixels);
    chunk(0x2005, &payload)
}

fn cel_extra_chunk(flags: u32, x: i32, y: i32, w: i32, h: i32, reserved: [u8; 16]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&flags.to_le_bytes());
    payload.extend_from_slice(&x.to_le_bytes());
    payload.extend_from_slice(&y.to_le_bytes());
    payload.extend_from_slice(&w.to_le_bytes());
    payload.extend_from_slice(&h.to_le_bytes());
    payload.extend_from_slice(&reserved);
    chunk(0x2006, &payload)
}

fn user_data_chunk(text: Option<&str>, color: Option<[u8; 4]>) -> Vec<u8> {
    let flags = u32::from(text.is_some()) | (u32::from(color.is_some()) << 1);
    let mut payload = Vec::new();
    payload.extend_from_slice(&flags.to_le_bytes());
    if let Some(text) = text {
        payload.extend_from_slice(&ase_string(text));
    }
    if let Some(color) = color {
        payload.extend_from_slice(&color);
    }
    chunk(0x2020, &payload)
}

type TagChunkEntry<'a> = (u16, u16, u8, u16, [u8; 3], &'a str);

fn tags_chunk(entries: &[TagChunkEntry<'_>]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    payload.extend_from_slice(&[0; 8]);
    for &(from, to, dir, repeat, rgb, name) in entries {
        payload.extend_from_slice(&from.to_le_bytes());
        payload.extend_from_slice(&to.to_le_bytes());
        payload.push(dir);
        payload.extend_from_slice(&repeat.to_le_bytes());
        payload.extend_from_slice(&[0; 6]);
        payload.extend_from_slice(&rgb);
        payload.push(0);
        payload.extend_from_slice(&ase_string(name));
    }
    chunk(0x2018, &payload)
}

fn parse_frame_chunks(bytes: &[u8]) -> Vec<Vec<(u16, Vec<u8>)>> {
    let frames = u16::from_le_bytes([bytes[6], bytes[7]]);
    let mut pos = 128;
    let mut all = Vec::with_capacity(usize::from(frames));
    for _ in 0..frames {
        let frame_size = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        let old_count = u16::from_le_bytes([bytes[pos + 6], bytes[pos + 7]]);
        let ext_count = u32::from_le_bytes(bytes[pos + 12..pos + 16].try_into().unwrap());
        let count = if old_count == u16::MAX && ext_count > 0 {
            ext_count
        } else {
            u32::from(old_count)
        };
        let mut cpos = pos + 16;
        let mut chunks = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let chunk_size = u32::from_le_bytes(bytes[cpos..cpos + 4].try_into().unwrap()) as usize;
            let kind = u16::from_le_bytes([bytes[cpos + 4], bytes[cpos + 5]]);
            chunks.push((kind, bytes[cpos + 6..cpos + chunk_size].to_vec()));
            cpos += chunk_size;
        }
        assert_eq!(cpos, pos + frame_size);
        all.push(chunks);
        pos += frame_size;
    }
    assert_eq!(pos, bytes.len());
    all
}

#[test]
fn unknown_chunks_are_preserved() {
    let payload_f0 = b"\x01\x02\x03\x04\xaa\xbb";
    let payload_f1_a = b"custom-chunk-1";
    let payload_f1_b = b"\x00\xff\x7f";
    let raw = build_ase(
        4,
        4,
        32,
        &[
            vec![
                layer_chunk("L0"),
                raw_cel_chunk(0, 0, 0, 1, 1, &[10, 20, 30, 255]),
                chunk(0x7123, payload_f0),
            ],
            vec![
                chunk(0x7456, payload_f1_a),
                raw_cel_chunk(0, 1, 1, 1, 1, &[40, 50, 60, 255]),
                chunk(0x7789, payload_f1_b),
            ],
        ],
    );

    let project = Project::from_bytes("ase", raw).unwrap();
    assert_eq!(project.sprite.unknown_chunks(0).len(), 1);
    assert_eq!(project.sprite.unknown_chunks(0)[0].kind(), 0x7123);
    assert_eq!(project.sprite.unknown_chunks(0)[0].data(), payload_f0);
    assert_eq!(project.sprite.unknown_chunks(1).len(), 2);
    assert_eq!(project.sprite.unknown_chunks(1)[0].kind(), 0x7456);
    assert_eq!(project.sprite.unknown_chunks(1)[0].data(), payload_f1_a);
    assert_eq!(project.sprite.unknown_chunks(1)[1].kind(), 0x7789);
    assert_eq!(project.sprite.unknown_chunks(1)[1].data(), payload_f1_b);

    let mut edited = project.sprite.clone();
    edited.set_frame_duration(1, 250).unwrap();
    let encoded = project.to_bytes_sprite(&edited, "ase").unwrap();
    let frame_chunks = parse_frame_chunks(&encoded.primary);
    assert!(
        frame_chunks[0]
            .iter()
            .any(|(kind, data)| *kind == 0x7123 && data == payload_f0)
    );
    assert!(
        !frame_chunks[0]
            .iter()
            .any(|(kind, _)| *kind == 0x7456 || *kind == 0x7789)
    );
    assert!(
        frame_chunks[1]
            .iter()
            .any(|(kind, data)| *kind == 0x7456 && data == payload_f1_a)
    );
    assert!(
        frame_chunks[1]
            .iter()
            .any(|(kind, data)| *kind == 0x7789 && data == payload_f1_b)
    );

    let reopened = Project::from_bytes("ase", encoded.primary).unwrap();
    assert_eq!(reopened.sprite, edited);

    // Moving frame 1 to frame 0 moves its unknown chunks with the frame.
    let mut moved = reopened.sprite.clone();
    assert!(moved.move_timeline_frame(1, 0).unwrap());
    let moved_bytes = project.to_bytes_sprite(&moved, "ase").unwrap().primary;
    let moved_reopened = Project::from_bytes("ase", moved_bytes).unwrap();
    assert_eq!(moved_reopened.sprite.unknown_chunks(0).len(), 2);
    assert_eq!(moved_reopened.sprite.unknown_chunks(1).len(), 1);
    assert_eq!(moved_reopened.sprite.unknown_chunks(1)[0].kind(), 0x7123);

    // Empty unknown chunk payload and missing frame validation.
    let empty_unknown = build_ase(
        2,
        2,
        32,
        &[vec![
            layer_chunk("L0"),
            raw_cel_chunk(0, 0, 0, 1, 1, &[1, 2, 3, 255]),
            chunk(0x7abc, &[]),
        ]],
    );
    let p_empty = Project::from_bytes("ase", empty_unknown).unwrap();
    let mut s_empty = p_empty.sprite.clone();
    s_empty.set_frame_duration(0, 111).unwrap();
    let saved_empty = p_empty.to_bytes_sprite(&s_empty, "ase").unwrap().primary;
    let r_empty = Project::from_bytes("ase", saved_empty).unwrap();
    assert_eq!(r_empty.sprite.unknown_chunks(0).len(), 1);
    assert_eq!(r_empty.sprite.unknown_chunks(0)[0].kind(), 0x7abc);
    assert!(r_empty.sprite.unknown_chunks(0)[0].data().is_empty());

    // Combining an unknown chunk with an unsupported chunk (0x2017) still blocks edited save.
    let mixed = build_ase(
        2,
        2,
        32,
        &[vec![
            layer_chunk("L0"),
            raw_cel_chunk(0, 0, 0, 1, 1, &[1, 2, 3, 255]),
            chunk(0x7abc, b"ok"),
            chunk(0x2017, &[]),
        ]],
    );
    let p_mixed = Project::from_bytes("ase", mixed).unwrap();
    let mut s_mixed = p_mixed.sprite.clone();
    s_mixed.set_frame_duration(0, 111).unwrap();
    assert!(matches!(
        p_mixed.to_bytes_sprite(&s_mixed, "ase"),
        Err(Error::Unsupported(_))
    ));

    let mut invalid_sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    assert!(
        invalid_sprite
            .add_unknown_chunk(9, UnknownChunk::new(0x7000, vec![1]).unwrap())
            .is_err()
    );
    assert!(UnknownChunk::new(0x7000, vec![1, 2, 3]).is_ok());
}

#[test]
fn deprecated_slice_chunk_is_ignored() {
    let mut deprecated_payload = Vec::new();
    deprecated_payload.extend_from_slice(&0_u32.to_le_bytes());
    deprecated_payload.extend_from_slice(&[0; 16]);
    deprecated_payload.extend_from_slice(&ase_string("LegacySlice"));

    let raw = build_ase(
        4,
        4,
        32,
        &[vec![
            layer_chunk("L0"),
            raw_cel_chunk(0, 0, 0, 1, 1, &[1, 2, 3, 255]),
            chunk(0x2021, &deprecated_payload),
        ]],
    );

    let project = Project::from_bytes("ase", raw).unwrap();
    assert!(project.sprite.unknown_chunks(0).is_empty());

    let mut edited = project.sprite.clone();
    edited.set_frame_duration(0, 150).unwrap();
    let saved = project.to_bytes_sprite(&edited, "ase").unwrap().primary;
    let frame_chunks = parse_frame_chunks(&saved);
    assert!(
        frame_chunks[0].iter().all(|(kind, _)| *kind != 0x2021),
        "0x2021 must not be written"
    );

    let reopened = Project::from_bytes("ase", saved).unwrap();
    assert_eq!(reopened.sprite, edited);
}

#[test]
fn cel_extra_round_trips() {
    let extra_a = CelExtra::precise_bounds(0x0001_8000, 0x0002_4000, 0x0003_2000, 0x0004_1000);
    let extra_b = CelExtra::new(0, -0x0001_0000, 0, 0x0002_0000, 0x0002_0000).unwrap();
    let raw = build_ase(
        8,
        8,
        32,
        &[vec![
            layer_chunk("L0"),
            layer_chunk("L1"),
            raw_cel_chunk(0, 1, 2, 1, 1, &[10, 20, 30, 255]),
            cel_extra_chunk(
                extra_a.flags(),
                extra_a.precise_x(),
                extra_a.precise_y(),
                extra_a.precise_width(),
                extra_a.precise_height(),
                [0; 16],
            ),
            user_data_chunk(Some("cel0"), Some([1, 2, 3, 4])),
            raw_cel_chunk(1, 3, 4, 1, 1, &[40, 50, 60, 255]),
            user_data_chunk(Some("cel1"), None),
            cel_extra_chunk(
                extra_b.flags(),
                extra_b.precise_x(),
                extra_b.precise_y(),
                extra_b.precise_width(),
                extra_b.precise_height(),
                [0; 16],
            ),
        ]],
    );

    let project = Project::from_bytes("ase", raw).unwrap();
    let l0 = project.sprite.layer_id_at(0).unwrap();
    let l1 = project.sprite.layer_id_at(1).unwrap();
    assert_eq!(project.sprite.cel_extra(0, l0), Some(&extra_a));
    assert_eq!(
        project.sprite.cel(0, l0).unwrap().user_data.text.as_deref(),
        Some("cel0")
    );
    assert_eq!(project.sprite.cel_extra(0, l1), Some(&extra_b));
    assert_eq!(
        project.sprite.cel(0, l1).unwrap().user_data.text.as_deref(),
        Some("cel1")
    );

    let mut edited = project.sprite.clone();
    edited.set_frame_duration(0, 140).unwrap();
    let saved = project.to_bytes_sprite(&edited, "ase").unwrap().primary;
    let frame_chunks = parse_frame_chunks(&saved);
    let cel_extra_positions: Vec<_> = frame_chunks[0]
        .iter()
        .enumerate()
        .filter_map(|(idx, (kind, _))| (*kind == 0x2006).then_some(idx))
        .collect();
    assert_eq!(cel_extra_positions.len(), 2);
    for pos in cel_extra_positions {
        assert_eq!(frame_chunks[0][pos - 1].0, 0x2005);
    }

    let reopened = Project::from_bytes("ase", saved).unwrap();
    assert_eq!(reopened.sprite, edited);
    assert_eq!(reopened.sprite.cel_extra(0, l0), Some(&extra_a));
    assert_eq!(reopened.sprite.cel_extra(0, l1), Some(&extra_b));

    // Orphan or non-zero-reserved 0x2006 refuses edited save rather than dropping silently.
    let orphan = build_ase(
        4,
        4,
        32,
        &[vec![
            layer_chunk("L0"),
            cel_extra_chunk(1, 0, 0, 1, 1, [0; 16]),
        ]],
    );
    let orphan_proj = Project::from_bytes("ase", orphan).unwrap();
    let mut orphan_edit = orphan_proj.sprite.clone();
    orphan_edit.set_frame_duration(0, 120).unwrap();
    assert!(matches!(
        orphan_proj.to_bytes_sprite(&orphan_edit, "ase"),
        Err(Error::Unsupported(_))
    ));

    let bad_reserved = build_ase(
        4,
        4,
        32,
        &[vec![
            layer_chunk("L0"),
            raw_cel_chunk(0, 0, 0, 1, 1, &[1, 2, 3, 255]),
            cel_extra_chunk(1, 0, 0, 1, 1, [1; 16]),
        ]],
    );
    let bad_proj = Project::from_bytes("ase", bad_reserved).unwrap();
    let mut bad_edit = bad_proj.sprite.clone();
    bad_edit.set_frame_duration(0, 120).unwrap();
    assert!(matches!(
        bad_proj.to_bytes_sprite(&bad_edit, "ase"),
        Err(Error::Unsupported(_))
    ));

    assert!(CelExtra::new(2, 0, 0, 0, 0).is_err());

    // Truncated 0x2006 fails decode cleanly; duplicate 0x2006 on the same cel blocks edited save.
    let truncated_extra = build_ase(
        4,
        4,
        32,
        &[vec![
            layer_chunk("L0"),
            raw_cel_chunk(0, 0, 0, 1, 1, &[1, 2, 3, 255]),
            chunk(0x2006, &[1, 0, 0, 0]),
        ]],
    );
    assert!(matches!(
        Project::from_bytes("ase", truncated_extra),
        Err(Error::Invalid(_))
    ));

    let duplicate_extra = build_ase(
        4,
        4,
        32,
        &[vec![
            layer_chunk("L0"),
            raw_cel_chunk(0, 0, 0, 1, 1, &[1, 2, 3, 255]),
            cel_extra_chunk(1, 0, 0, 1, 1, [0; 16]),
            cel_extra_chunk(1, 0, 0, 2, 2, [0; 16]),
        ]],
    );
    let dup_proj = Project::from_bytes("ase", duplicate_extra).unwrap();
    let mut dup_edit = dup_proj.sprite.clone();
    dup_edit.set_frame_duration(0, 120).unwrap();
    assert!(matches!(
        dup_proj.to_bytes_sprite(&dup_edit, "ase"),
        Err(Error::Unsupported(_))
    ));

    // Replacing or removing the cel clears stale CelExtra metadata.
    let mut cleared = reopened.sprite.clone();
    cleared
        .set_cel(
            0,
            l0,
            Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap()),
        )
        .unwrap();
    assert_eq!(cleared.cel_extra(0, l0), None);
    assert!(cleared.set_cel_extra(0, l0, Some(extra_a)).is_ok());
    cleared.remove_layer(l0).unwrap();
    assert_eq!(cleared.cel_extra(0, l0), None);
}

#[test]
fn ase_writes_raw_or_compressed_cels() {
    use pixelee_core::PaletteEntry;

    for depth in [Depth::Rgba, Depth::Grayscale, Depth::Indexed] {
        let mut sprite = Sprite::empty(6, 5, depth).unwrap();
        sprite.append_frame(100).unwrap();
        sprite.append_frame(120).unwrap();
        if depth == Depth::Indexed {
            sprite.set_palette(
                0,
                vec![
                    PaletteEntry {
                        color: [0, 0, 0, 0],
                        name: None,
                    },
                    PaletteEntry {
                        color: [255, 0, 0, 255],
                        name: None,
                    },
                    PaletteEntry {
                        color: [0, 255, 0, 255],
                        name: None,
                    },
                    PaletteEntry {
                        color: [0, 0, 255, 255],
                        name: None,
                    },
                ],
            );
        }
        let layer = sprite.add_layer(Layer::image("Paint"), 0).unwrap();

        let mut img = Image::blank(4, 3, depth, 0).unwrap();
        let pixel: &[u8] = match depth {
            Depth::Rgba => &[10, 200, 30, 255],
            Depth::Grayscale => &[180, 255],
            Depth::Indexed => &[3],
        };
        img.set_pixel(1, 1, pixel);
        img.set_pixel(2, 2, pixel);
        sprite.set_cel(0, layer, Cel::image(img.clone())).unwrap();
        sprite
            .set_cel(
                1,
                layer,
                Cel {
                    x: 1,
                    y: 2,
                    z: 0,
                    opacity: 200,
                    data: CelData::Link(0),
                    user_data: UserData::default(),
                },
            )
            .unwrap();

        let project = Project::new(sprite.clone());
        let compressed = project.to_bytes("ase").unwrap().primary;
        let raw = project
            .to_bytes_with_options("ase", &ExportOptions::Ase(AseOptions { raw_cels: true }))
            .unwrap()
            .primary;

        let cel_types = |bytes: &[u8]| -> Vec<u16> {
            parse_frame_chunks(bytes)
                .into_iter()
                .flatten()
                .filter_map(|(kind, data)| {
                    (kind == 0x2005).then(|| u16::from_le_bytes([data[7], data[8]]))
                })
                .collect()
        };

        assert_eq!(cel_types(&compressed), vec![2, 1]);
        assert_eq!(cel_types(&raw), vec![0, 1]);

        let dir = tempfile::tempdir().unwrap();
        let raw_path = dir.path().join("raw.aseprite");
        project
            .save_with_options(
                &raw_path,
                &ExportOptions::Ase(AseOptions { raw_cels: true }),
            )
            .unwrap();
        assert_eq!(std::fs::read(&raw_path).unwrap(), raw);

        let reopened_compressed = Project::from_bytes("ase", compressed).unwrap();
        let reopened_raw = Project::open(&raw_path).unwrap();
        assert_eq!(reopened_compressed.sprite, sprite);
        assert_eq!(reopened_raw.sprite, sprite);
        assert_eq!(
            reopened_raw.sprite.render(0, None, false).unwrap(),
            reopened_compressed.sprite.render(0, None, false).unwrap()
        );
        assert_eq!(
            reopened_raw.sprite.render(1, None, false).unwrap(),
            reopened_compressed.sprite.render(1, None, false).unwrap()
        );

        // Saving an unedited raw project with ExportOptions::Ase(raw_cels: false) re-encodes compressed.
        let recompressed = reopened_raw
            .to_bytes_with_options("ase", &ExportOptions::Ase(AseOptions { raw_cels: false }))
            .unwrap()
            .primary;
        assert_eq!(cel_types(&recompressed), vec![2, 1]);
        assert_eq!(
            Project::from_bytes("ase", recompressed).unwrap().sprite,
            sprite
        );
    }

    // Mismatched AseOptions on non-ASE formats must fail cleanly, while registry write_with_options honors AseOptions.
    let mut rgba_sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    let layer_id = rgba_sprite.add_layer(Layer::image("Paint"), 0).unwrap();
    let mut img = Image::blank(1, 1, Depth::Rgba, 0).unwrap();
    img.set_pixel(0, 0, &[10, 20, 30, 255]);
    rgba_sprite.set_cel(0, layer_id, Cel::image(img)).unwrap();
    let rgba = Project::new(rgba_sprite.clone());
    assert!(matches!(
        rgba.to_bytes_with_options("png", &ExportOptions::Ase(AseOptions { raw_cels: true })),
        Err(Error::Invalid(_))
    ));
    let raw_via_format = pixelee_codecs::format_by_id(pixelee_codecs::FormatId::Ase)
        .write_sprite_with_options(
            &rgba_sprite,
            &ExportOptions::Ase(AseOptions { raw_cels: true }),
        )
        .unwrap()
        .primary;
    let first_cel_kind = parse_frame_chunks(&raw_via_format)[0]
        .iter()
        .find_map(|(kind, data)| (*kind == 0x2005).then(|| u16::from_le_bytes([data[7], data[8]])))
        .unwrap();
    assert_eq!(first_cel_kind, 0);
}

#[test]
fn tag_user_data_attaches_to_tags_not_layers() {
    let raw = build_ase(
        4,
        4,
        32,
        &[vec![
            layer_chunk("LayerA"),
            user_data_chunk(Some("layer-a-note"), Some([10, 20, 30, 255])),
            layer_chunk("LayerB"),
            user_data_chunk(Some("layer-b-note"), Some([40, 50, 60, 255])),
            tags_chunk(&[
                (0, 0, 0, 0, [255, 0, 0], "Idle"),
                (0, 0, 1, 2, [0, 255, 0], "Walk"),
                (0, 0, 2, 3, [0, 0, 255], "Jump"),
            ]),
            user_data_chunk(Some("tag-idle"), Some([1, 2, 3, 255])),
            user_data_chunk(None, None),
            user_data_chunk(Some("tag-jump"), Some([4, 5, 6, 255])),
            raw_cel_chunk(0, 0, 0, 1, 1, &[1, 1, 1, 255]),
            raw_cel_chunk(1, 0, 0, 1, 1, &[2, 2, 2, 255]),
            user_data_chunk(Some("cel-1-note"), Some([70, 80, 90, 255])),
        ]],
    );

    let project = Project::from_bytes("ase", raw).unwrap();
    let s = &project.sprite;
    assert_eq!(
        s.layers()[0].user_data().text.as_deref(),
        Some("layer-a-note")
    );
    assert_eq!(
        s.layers()[1].user_data().text.as_deref(),
        Some("layer-b-note")
    );
    assert_eq!(
        s.cel(0, s.layers()[0].id()).unwrap().user_data,
        UserData::default()
    );
    assert_eq!(
        s.cel(0, s.layers()[1].id())
            .unwrap()
            .user_data
            .text
            .as_deref(),
        Some("cel-1-note")
    );
    assert_eq!(s.tags().len(), 3);
    assert_eq!(s.tags()[0].user_data().text.as_deref(), Some("tag-idle"));
    assert_eq!(s.tags()[0].user_data().color, Some([1, 2, 3, 255]));
    assert_eq!(*s.tags()[1].user_data(), UserData::default());
    assert_eq!(s.tags()[2].user_data().text.as_deref(), Some("tag-jump"));
    assert_eq!(s.tags()[2].user_data().color, Some([4, 5, 6, 255]));

    // Extra user-data chunks on tags after the cel chunk do not touch layers or cels either.
    let tags_after_cel = build_ase(
        4,
        4,
        32,
        &[vec![
            layer_chunk("LayerOnly"),
            user_data_chunk(Some("keep-layer"), None),
            raw_cel_chunk(0, 0, 0, 1, 1, &[9, 9, 9, 255]),
            user_data_chunk(Some("keep-cel"), None),
            tags_chunk(&[(0, 0, 0, 0, [100, 100, 100], "OnlyTag")]),
            user_data_chunk(Some("tag-owned"), Some([200, 100, 50, 255])),
        ]],
    );
    let p2 = Project::from_bytes("ase", tags_after_cel).unwrap();
    assert_eq!(
        p2.sprite.layers()[0].user_data().text.as_deref(),
        Some("keep-layer")
    );
    assert_eq!(
        p2.sprite
            .cel(0, p2.sprite.layers()[0].id())
            .unwrap()
            .user_data
            .text
            .as_deref(),
        Some("keep-cel")
    );
    assert_eq!(
        p2.sprite.tags()[0].user_data().text.as_deref(),
        Some("tag-owned")
    );
    assert_eq!(p2.sprite.tags()[0].direction(), TagDirection::Forward);
    ase::encode(&p2.sprite, &mut std::io::Cursor::new(Vec::new())).unwrap();
    let _ = Tag::new("x", 0, 0, TagDirection::Forward, 0, [0; 3]).unwrap();
}

#[test]
fn p02_edge_cases_cel_extra_lifecycle_and_decode_guards() {
    use pixelee_core::Rect;

    let extra_a = CelExtra::precise_bounds(0x0001_0000, 0x0002_0000, 0x0001_0000, 0x0001_0000);
    let extra_b = CelExtra::precise_bounds(0x0003_0000, 0x0004_0000, 0x0002_0000, 0x0002_0000);

    // 1. Background layer clear_timeline_cel must clear CelExtra.
    let mut bg_sprite = Sprite::blank(4, 4, Depth::Rgba).unwrap();
    let bg = bg_sprite.layer_id_at(0).unwrap();
    bg_sprite
        .set_cel(
            0,
            bg,
            Cel::image(Image::blank(4, 4, Depth::Rgba, 0).unwrap()),
        )
        .unwrap();
    bg_sprite
        .convert_to_background(bg, &[0, 0, 0, 255])
        .unwrap();
    bg_sprite.paint(0, bg, &[(0, 0)], [255, 0, 0, 255]).unwrap();
    bg_sprite.set_cel_extra(0, bg, Some(extra_a)).unwrap();
    assert!(bg_sprite.clear_timeline_cel((0, bg), None).unwrap());
    assert_eq!(bg_sprite.cel_extra(0, bg), None);

    // 2. copy_timeline_cel / move_timeline_cel / put_timeline_cel must not leave stale CelExtra.
    let mut tl = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    tl.append_frame(100).unwrap();
    let l0 = tl.add_layer(Layer::image("L0"), 0).unwrap();
    let l1 = tl.add_layer(Layer::image("L1"), 0).unwrap();
    tl.set_cel(
        0,
        l0,
        Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap()),
    )
    .unwrap();
    tl.set_cel(
        0,
        l1,
        Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap()),
    )
    .unwrap();
    tl.set_cel_extra(0, l0, Some(extra_a)).unwrap();
    tl.set_cel_extra(0, l1, Some(extra_b)).unwrap();
    assert!(tl.move_timeline_cel((0, l0), (0, l1), None).unwrap());
    assert_eq!(tl.cel_extra(0, l0), None);
    assert_eq!(tl.cel_extra(0, l1), Some(&extra_a));

    // Overwriting with put_timeline_cel (no extra) clears existing CelExtra.
    assert!(
        tl.put_timeline_cel(
            (0, l1),
            Cel::image(Image::blank(2, 2, Depth::Rgba, 0).unwrap()),
            false,
            None,
        )
        .unwrap()
    );
    assert_eq!(tl.cel_extra(0, l1), None);

    // 3. duplicate_layer, merge_layer_down, convert_to_background maintain CelExtra.
    let mut ls = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    ls.append_frame(100).unwrap();
    let base = ls.add_layer(Layer::image("Base"), 0).unwrap();
    let top = ls.add_layer(Layer::image("Top"), 0).unwrap();
    let mut img_top = Image::blank(1, 1, Depth::Rgba, 0).unwrap();
    img_top.set_pixel(0, 0, &[200, 10, 10, 255]);
    let mut cel_top = Cel::image(img_top);
    cel_top.x = 2;
    cel_top.y = 2;
    ls.set_cel(
        0,
        base,
        Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap()),
    )
    .unwrap();
    ls.set_cel(0, top, cel_top).unwrap();
    ls.set_cel_extra(0, base, Some(extra_a)).unwrap();
    let dup = ls.duplicate_layer(base).unwrap();
    assert_eq!(ls.cel_extra(0, dup), Some(&extra_a));
    ls.merge_layer_down(top).unwrap();
    assert_eq!(ls.cel_extra(0, dup), None);
    assert_eq!(ls.cel_extra(0, base), Some(&extra_a));
    ls.convert_to_background(base, &[0, 0, 0, 255]).unwrap();
    assert_eq!(ls.cel_extra(0, base), None);

    // 4. scale, crop, paint (growing cel), and edit_image (resizing) clear stale CelExtra.
    let mut tr = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    tr.append_frame(100).unwrap();
    let layer = tr.add_layer(Layer::image("L"), 0).unwrap();
    tr.set_cel(
        0,
        layer,
        Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap()),
    )
    .unwrap();
    tr.set_cel_extra(0, layer, Some(extra_a)).unwrap();
    let mut scaled = tr.clone();
    scaled.scale(2.0).unwrap();
    assert_eq!(scaled.cel_extra(0, layer), None);

    let mut cropped = tr.clone();
    cropped
        .crop(Rect {
            x: 1,
            y: 1,
            w: 2,
            h: 2,
        })
        .unwrap();
    assert_eq!(cropped.cel_extra(0, layer), None);

    let mut painted = tr.clone();
    assert!(
        painted
            .paint(0, layer, &[(3, 3)], [255, 0, 0, 255])
            .unwrap()
    );
    assert_eq!(painted.cel_extra(0, layer), None);

    let mut edited_img = tr.clone();
    assert!(
        edited_img
            .edit_image(0, layer, |img| {
                *img = Image::blank(3, 3, Depth::Rgba, 0).unwrap();
                Ok::<_, ()>(())
            })
            .unwrap()
    );
    assert_eq!(edited_img.cel_extra(0, layer), None);

    // 5. Stray USER_DATA must not allow a following CEL_EXTRA to attach to an earlier CEL.
    let stray_ud_then_extra = build_ase(
        4,
        4,
        32,
        &[vec![
            layer_chunk("L0"),
            raw_cel_chunk(0, 0, 0, 1, 1, &[1, 2, 3, 255]),
            user_data_chunk(Some("cel0"), None),
            user_data_chunk(Some("stray"), None),
            cel_extra_chunk(1, 0, 0, 1, 1, [0; 16]),
        ]],
    );
    let stray_proj = Project::from_bytes("ase", stray_ud_then_extra).unwrap();
    let stray_layer = stray_proj.sprite.layer_id_at(0).unwrap();
    assert_eq!(stray_proj.sprite.cel_extra(0, stray_layer), None);

    // 6. Raw cel (kind 0) and linked cel (kind 1) with trailing bytes must fail decode.
    let mut raw_trailing = raw_cel_chunk(0, 0, 0, 1, 1, &[1, 2, 3, 255, 0xaa, 0xbb]);
    let _ = &mut raw_trailing;
    let bad_raw = build_ase(4, 4, 32, &[vec![layer_chunk("L0"), raw_trailing]]);
    assert!(matches!(
        Project::from_bytes("ase", bad_raw),
        Err(Error::Invalid(_))
    ));

    let mut link_payload = Vec::new();
    link_payload.extend_from_slice(&0_u16.to_le_bytes());
    link_payload.extend_from_slice(&0_i16.to_le_bytes());
    link_payload.extend_from_slice(&0_i16.to_le_bytes());
    link_payload.push(255);
    link_payload.extend_from_slice(&1_u16.to_le_bytes());
    link_payload.extend_from_slice(&0_i16.to_le_bytes());
    link_payload.extend_from_slice(&[0; 5]);
    link_payload.extend_from_slice(&0_u16.to_le_bytes());
    link_payload.extend_from_slice(&[0xde, 0xad]);
    let bad_link = build_ase(
        4,
        4,
        32,
        &[
            vec![
                layer_chunk("L0"),
                raw_cel_chunk(0, 0, 0, 1, 1, &[1, 2, 3, 255]),
            ],
            vec![chunk(0x2005, &link_payload)],
        ],
    );
    assert!(matches!(
        Project::from_bytes("ase", bad_link),
        Err(Error::Invalid(_))
    ));

    // 7. Reserved ASE chunk kind in unknown_chunks must be rejected on encode.
    let mut reserved_unknown = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    reserved_unknown
        .add_unknown_chunk(0, UnknownChunk::new(0x2021, vec![1, 2]).unwrap())
        .unwrap();
    assert!(matches!(
        ase::encode(&reserved_unknown, &mut std::io::Cursor::new(Vec::new())),
        Err(Error::Invalid(_))
    ));

    // 8. insert_frame (empty and duplicate), delete_frame_range, reverse_frame_range with unknown_chunks & cel_extras.
    let mut f_sprite = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    f_sprite.append_frame(100).unwrap();
    f_sprite.append_frame(100).unwrap();
    let fl = f_sprite.add_layer(Layer::image("FL"), 0).unwrap();
    f_sprite
        .set_cel(
            0,
            fl,
            Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap()),
        )
        .unwrap();
    f_sprite.set_cel_extra(0, fl, Some(extra_a)).unwrap();
    f_sprite
        .add_unknown_chunk(0, UnknownChunk::new(0x7001, b"f0".to_vec()).unwrap())
        .unwrap();
    f_sprite
        .add_unknown_chunk(1, UnknownChunk::new(0x7002, b"f1".to_vec()).unwrap())
        .unwrap();
    // Insert empty frame at 0: old frame 0 moves to 1, old frame 1 moves to 2.
    f_sprite.insert_frame(0, 100, None).unwrap();
    assert!(f_sprite.unknown_chunks(0).is_empty());
    assert_eq!(f_sprite.unknown_chunks(1)[0].kind(), 0x7001);
    assert_eq!(f_sprite.cel_extra(1, fl), Some(&extra_a));
    assert_eq!(f_sprite.unknown_chunks(2)[0].kind(), 0x7002);
    // Duplicate frame 1 into frame 3: cel + cel_extra copy, unknown_chunks stay only on original frame 1.
    f_sprite.insert_frame(3, 100, Some(1)).unwrap();
    assert_eq!(f_sprite.cel_extra(3, fl), Some(&extra_a));
    assert!(f_sprite.unknown_chunks(3).is_empty());
    assert_eq!(f_sprite.unknown_chunks(1)[0].kind(), 0x7001);
    // Reverse frames 1..=2 swaps their unknown chunks.
    assert!(f_sprite.reverse_frame_range(1..=2).unwrap());
    assert_eq!(f_sprite.unknown_chunks(1)[0].kind(), 0x7002);
    assert_eq!(f_sprite.unknown_chunks(2)[0].kind(), 0x7001);
    // Delete frame 0 shifts unaffected frames back cleanly.
    f_sprite.delete_frame_range(0..=0).unwrap();
    assert_eq!(f_sprite.unknown_chunks(0)[0].kind(), 0x7002);
    assert_eq!(f_sprite.unknown_chunks(1)[0].kind(), 0x7001);
    assert_eq!(f_sprite.cel_extra(1, fl), Some(&extra_a));

    // 9. Linked copy clears stale CelExtra on destination; linked edit_image resize clears linked CelExtra.
    let mut link_sprite = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    link_sprite.append_frame(100).unwrap();
    link_sprite.append_frame(100).unwrap();
    let ll = link_sprite.add_layer(Layer::image("LL"), 0).unwrap();
    link_sprite
        .set_cel(
            0,
            ll,
            Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap()),
        )
        .unwrap();
    link_sprite
        .set_cel(
            1,
            ll,
            Cel::image(Image::blank(2, 2, Depth::Rgba, 0).unwrap()),
        )
        .unwrap();
    link_sprite.set_cel_extra(0, ll, Some(extra_a)).unwrap();
    link_sprite.set_cel_extra(1, ll, Some(extra_b)).unwrap();
    assert!(
        link_sprite
            .copy_timeline_cel((0, ll), (1, ll), true, None)
            .unwrap()
    );
    assert_eq!(link_sprite.cel_extra(1, ll), None);
    link_sprite.set_cel_extra(1, ll, Some(extra_b)).unwrap();
    assert!(
        link_sprite
            .edit_image(0, ll, |img| {
                *img = Image::blank(3, 3, Depth::Rgba, 0).unwrap();
                Ok::<_, ()>(())
            })
            .unwrap()
    );
    assert_eq!(link_sprite.cel_extra(0, ll), None);
    assert_eq!(link_sprite.cel_extra(1, ll), None);
}

#[test]
fn pixel_ratio_round_trips() {
    assert!(PixelRatio::new(0, 1).is_err());
    assert!(PixelRatio::new(1, 0).is_err());
    assert!(PixelRatio::new(0, 0).is_err());

    for (w, h) in [(1, 1), (2, 1), (1, 2)] {
        let mut sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
        let ratio = PixelRatio::new(w, h).unwrap();
        sprite.set_pixel_ratio(ratio);
        let bytes = Project::new(sprite.clone())
            .to_bytes("ase")
            .unwrap()
            .primary;
        assert_eq!(&bytes[34..36], &[w, h]);
        let reopened = Project::from_bytes("ase", bytes).unwrap();
        assert_eq!(reopened.sprite.pixel_ratio(), ratio);
        assert_eq!(reopened.sprite, sprite);
    }

    // Any zero byte in the ASE header pixel ratio decodes as 1:1.
    for raw_ratio in [[0_u8, 0], [0, 2], [2, 0]] {
        let mut raw = build_ase(
            2,
            2,
            32,
            &[vec![
                layer_chunk("Layer 1"),
                raw_cel_chunk(0, 0, 0, 1, 1, &[1, 2, 3, 255]),
            ]],
        );
        raw[34..36].copy_from_slice(&raw_ratio);
        let project = Project::from_bytes("ase", raw.clone()).unwrap();
        assert_eq!(project.sprite.pixel_ratio(), PixelRatio::SQUARE);
        assert_eq!(project.to_bytes("ase").unwrap().primary, raw);
    }
}

#[test]
fn grid_round_trips_and_defaults() {
    let blank = Sprite::blank(4, 4, Depth::Rgba).unwrap();
    assert_eq!(blank.grid(), SpriteGrid::new(0, 0, 16, 16));
    assert!(!blank.grid().is_empty());

    let empty = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    assert_eq!(empty.grid(), SpriteGrid::new(0, 0, 16, 16));

    // Negative and positive origins and arbitrary sizes round-trip through ASE.
    let custom = SpriteGrid::new(-4, 7, 32, 24);
    let mut sprite = Sprite::blank(4, 4, Depth::Rgba).unwrap();
    sprite.set_grid(custom);
    let bytes = Project::new(sprite.clone())
        .to_bytes("ase")
        .unwrap()
        .primary;
    let reopened = Project::from_bytes("ase", bytes).unwrap();
    assert_eq!(reopened.sprite.grid(), custom);
    assert!(!reopened.sprite.grid().is_empty());

    // Size 0 means no grid and round-trips cleanly.
    for none_grid in [
        SpriteGrid::NONE,
        SpriteGrid::new(3, -5, 0, 8),
        SpriteGrid::new(-2, 4, 8, 0),
    ] {
        assert!(none_grid.is_empty());
        let mut s = Sprite::blank(4, 4, Depth::Rgba).unwrap();
        s.set_grid(none_grid);
        let bytes = Project::new(s.clone()).to_bytes("ase").unwrap().primary;
        let decoded = Project::from_bytes("ase", bytes).unwrap();
        assert_eq!(decoded.sprite.grid(), none_grid);
        assert!(decoded.sprite.grid().is_empty());
    }

    // Out-of-i16 grid origin fails cleanly on ASE encode rather than truncating.
    for bad_grid in [
        SpriteGrid::new(i32::from(i16::MAX) + 1, 0, 16, 16),
        SpriteGrid::new(0, i32::from(i16::MIN) - 1, 16, 16),
    ] {
        let mut s = Sprite::blank(4, 4, Depth::Rgba).unwrap();
        s.set_grid(bad_grid);
        assert!(matches!(
            Project::new(s).to_bytes("ase"),
            Err(Error::Invalid(_))
        ));
    }
}

#[test]
fn tag_directions_and_repeat_round_trip() {
    let mut sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    for _ in 0..3 {
        sprite.append_frame(80).unwrap();
    }
    let expected = [
        ("fwd", 0, 2, TagDirection::Forward, 0),
        ("rev", 1, 3, TagDirection::Reverse, 1),
        ("pp", 0, 3, TagDirection::PingPong, 4),
        ("ppr", 2, 2, TagDirection::PingPongReverse, u16::MAX),
    ];
    for &(name, from, to, dir, repeat) in &expected {
        sprite
            .add_tag(Tag::new(name, from, to, dir, repeat, [12, 34, 56]).unwrap())
            .unwrap();
    }
    let bytes = Project::new(sprite).to_bytes("ase").unwrap().primary;
    let reopened = Project::from_bytes("ase", bytes).unwrap().sprite;
    assert_eq!(reopened.tags().len(), expected.len());
    for (tag, &(name, from, to, dir, repeat)) in reopened.tags().iter().zip(&expected) {
        assert_eq!(tag.name(), name);
        assert_eq!(tag.from(), from);
        assert_eq!(tag.to(), to);
        assert_eq!(tag.direction(), dir);
        assert_eq!(tag.repeat(), repeat);
    }
}

#[test]
fn layer_groups_nest_and_round_trip() {
    let mut sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    let bg = sprite.layer_id_at(0).unwrap();
    sprite.paint(0, bg, &[(0, 0)], [200, 100, 50, 255]).unwrap();

    let mut g0 = Layer::group("RootGroup");
    g0.set_flag(LayerFlag::Collapsed, true);
    g0.set_opacity(180);
    g0.set_blend(BlendMode::Screen);

    let mut g1 = Layer::group("MidGroup");
    g1.set_flag(LayerFlag::Collapsed, true);

    let mut g2 = Layer::group("LeafGroup");
    g2.set_opacity(128);
    g2.set_blend(BlendMode::Multiply);

    let mut leaf = Layer::image("DeepLeaf");
    leaf.set_user_data(UserData::new(Some("deep".into()), Some([9, 8, 7, 255])));

    let ids = sprite
        .insert_layer_tree_after(vec![(g0, 0), (g1, 1), (g2, 2), (leaf, 3)], Some(bg))
        .unwrap();
    sprite
        .paint(0, ids[3], &[(0, 0)], [100, 200, 250, 255])
        .unwrap();

    let bytes = Project::new(sprite.clone())
        .to_bytes("ase")
        .unwrap()
        .primary;
    // Header flag 2 (group opacity & blend valid) must be set at offset 14.
    let header_flags = u32::from_le_bytes(bytes[14..18].try_into().unwrap());
    assert_ne!(header_flags & 2, 0);

    let reopened = Project::from_bytes("ase", bytes).unwrap().sprite;
    assert_eq!(reopened, sprite);
    assert_eq!(
        reopened.render(0, None, false).unwrap(),
        sprite.render(0, None, false).unwrap()
    );
    assert!(reopened.group_opacity_valid);
    assert_eq!(reopened.layers()[1].level(), 0);
    assert!(reopened.layers()[1].flags().contains(LayerFlag::Collapsed));
    assert_eq!(reopened.layers()[2].level(), 1);
    assert!(reopened.layers()[2].flags().contains(LayerFlag::Collapsed));
    assert_eq!(reopened.layers()[3].level(), 2);
    assert!(!reopened.layers()[3].flags().contains(LayerFlag::Collapsed));
    assert_eq!(reopened.layers()[4].level(), 3);

    // Group opacity & blend header flag 2 cleared on open keeps group_opacity_valid == false on save.
    let mut without_flag2 = sprite.clone();
    without_flag2.group_opacity_valid = false;
    let raw_no_flag2 = Project::new(without_flag2.clone())
        .to_bytes("ase")
        .unwrap()
        .primary;
    let flags_no_flag2 = u32::from_le_bytes(raw_no_flag2[14..18].try_into().unwrap());
    assert_eq!(flags_no_flag2 & 2, 0);
    let reopened_no_flag2 = Project::from_bytes("ase", raw_no_flag2).unwrap().sprite;
    assert!(!reopened_no_flag2.group_opacity_valid);
    assert_eq!(reopened_no_flag2, without_flag2);

    // Invalid group child level jump in ASE returns an error cleanly.
    let mut bad_layer = Vec::new();
    bad_layer.extend_from_slice(&3_u16.to_le_bytes());
    bad_layer.extend_from_slice(&0_u16.to_le_bytes());
    bad_layer.extend_from_slice(&2_u16.to_le_bytes()); // level=2 without parent group!
    bad_layer.extend_from_slice(&[0; 4]);
    bad_layer.extend_from_slice(&0_u16.to_le_bytes());
    bad_layer.push(255);
    bad_layer.extend_from_slice(&[0; 3]);
    bad_layer.extend_from_slice(&ase_string("BadJump"));
    let bad_ase = build_ase(2, 2, 32, &[vec![chunk(0x2004, &bad_layer)]]);
    assert!(ase::decode(bad_ase).is_err());
}

#[test]
fn cel_z_index_round_trips() {
    let z_values = [0_i16, 1, 5, -1, -5, i16::MIN, i16::MAX];
    let mut sprite = Sprite::empty(2, 2, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.append_frame(100).unwrap();

    // Compressed pixel cels across all target z-index values + a linked cel + a tilemap cel.
    let tileset_idx = sprite
        .add_tileset({
            let mut ts = Tileset::new(0, "ts", 2, 2, Depth::Rgba).unwrap();
            let mut tile = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
            tile.set_pixel(0, 0, &[10, 20, 30, 255]);
            ts.push_tile(tile).unwrap();
            ts
        })
        .unwrap();

    for (idx, &z) in z_values.iter().enumerate() {
        let layer = sprite
            .add_layer(Layer::image(format!("L{idx}")), 0)
            .unwrap();
        let mut cel = Cel::image(
            Image::from_bytes(1, 1, Depth::Rgba, vec![20 + idx as u8, 40, 60, 255]).unwrap(),
        );
        cel.z = z;
        sprite.set_cel(0, layer, cel).unwrap();

        let mut link = Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap());
        link.data = CelData::Link(0);
        link.z = -z.clamp(-32767, 32767);
        sprite.set_cel(1, layer, link).unwrap();
    }

    let tm_layer = sprite
        .add_layer(Layer::tilemap("TM", tileset_idx as u32), 0)
        .unwrap();
    let mut tm_cel =
        Cel::tilemap(Tilemap::new(1, 1, vec![TileEntry::new(1, false, false, false)]).unwrap());
    tm_cel.z = -17;
    sprite.set_cel(0, tm_layer, tm_cel).unwrap();

    // Compressed ASE round-trip
    let compressed = Project::new(sprite.clone())
        .to_bytes("ase")
        .unwrap()
        .primary;
    let reopened = Project::from_bytes("ase", compressed).unwrap().sprite;
    assert_eq!(reopened, sprite);
    for (idx, &z) in z_values.iter().enumerate() {
        let lid = reopened.layer_id_at(idx).unwrap();
        assert_eq!(reopened.cel(0, lid).unwrap().z, z);
        assert_eq!(reopened.cel(1, lid).unwrap().z, -z.clamp(-32767, 32767));
    }
    assert_eq!(
        reopened
            .cel(0, reopened.layer_id_at(z_values.len()).unwrap())
            .unwrap()
            .z,
        -17
    );
    assert_eq!(
        reopened.render(0, None, false).unwrap(),
        sprite.render(0, None, false).unwrap()
    );

    // Raw cel (type 0) ASE round-trip
    let mut raw_buf = std::io::Cursor::new(Vec::new());
    ase::encode_with_options(&sprite, &AseOptions { raw_cels: true }, &mut raw_buf).unwrap();
    let reopened_raw = ase::decode(raw_buf.into_inner()).unwrap().sprite;
    assert_eq!(reopened_raw, sprite);
}

#[test]
fn reference_layer_flag_round_trips() {
    let mut sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    let base = sprite.layer_id_at(0).unwrap();
    sprite.paint(0, base, &[(0, 0)], [10, 20, 30, 255]).unwrap();
    let ref_id = sprite.add_reference_layer().unwrap();
    sprite
        .init_reference_pixels(0, ref_id, &[((1, 1), [255, 0, 0, 255])])
        .unwrap();

    let bytes = Project::new(sprite.clone())
        .to_bytes("ase")
        .unwrap()
        .primary;
    let reopened = Project::from_bytes("ase", bytes).unwrap().sprite;
    assert_eq!(reopened, sprite);
    let guide = reopened.layer(ref_id).unwrap();
    assert!(guide.is_reference());
    assert_eq!(guide.flags().bits() & LayerFlag::Reference as u16, 64);
    assert_eq!(guide.opacity(), 255);
    // Exported render excludes the reference layer even after ASE reopen.
    assert_eq!(
        reopened.render(0, None, false).unwrap().pixel(1, 1),
        Some([0, 0, 0, 0].as_slice())
    );
    assert_eq!(
        reopened
            .render_with_reference(0, None, false, true)
            .unwrap()
            .pixel(1, 1),
        Some([255, 0, 0, 255].as_slice())
    );
}
