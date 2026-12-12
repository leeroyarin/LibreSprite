// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{AseOptions, Error, ExportOptions, Project, ase};
use pixelee_core::{
    Cel, CelData, CelExtra, Depth, Image, Layer, Sprite, Tag, TagDirection, UnknownChunk, UserData,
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
