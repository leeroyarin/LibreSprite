// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::ase;
use pixelee_core::{
    Depth, Image, PropertyValue, Slice, SliceBounds, SliceCenter, SliceKey, SlicePivot, Sprite,
    UserData,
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
    header[8..10].copy_from_slice(&16u16.to_le_bytes());
    header[10..12].copy_from_slice(&16u16.to_le_bytes());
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
fn slice_round_trips_keys_center_and_pivot() {
    let mut sprite = Sprite::from_image(Image::blank(16, 16, Depth::Rgba, 0).unwrap()).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.append_frame(100).unwrap();

    // Flags = 0: plain bounds only.
    let mut plain = Slice::with_keys(
        "Plain",
        vec![
            SliceKey::new(0, SliceBounds::new(-2, 3, 10, 12)),
            SliceKey::new(2, SliceBounds::new(4, 5, 8, 6)),
        ],
    );
    plain.set_color(Some([255, 0, 0, 255]));

    // Flags = 1: 9-patch center only.
    let nine_patch = Slice::with_keys(
        "Button",
        vec![
            SliceKey::new(0, SliceBounds::new(0, 0, 16, 16))
                .with_center(SliceCenter::new(4, 4, 8, 8)),
        ],
    );

    // Flags = 2: pivot only.
    let pivot_only = Slice::with_keys(
        "Anchor",
        vec![SliceKey::new(1, SliceBounds::new(2, 2, 12, 12)).with_pivot(SlicePivot::new(-3, 7))],
    );

    // Flags = 3: both 9-patch center and pivot, plus rich user data.
    let mut both = Slice::with_keys(
        "Card",
        vec![
            SliceKey::new(0, SliceBounds::new(1, 1, 14, 14))
                .with_center(SliceCenter::new(2, 3, 10, 8))
                .with_pivot(SlicePivot::new(7, 14)),
            SliceKey::new(2, SliceBounds::new(0, 0, 16, 16))
                .with_center(SliceCenter::new(3, 3, 10, 10))
                .with_pivot(SlicePivot::new(8, 8)),
        ],
    );
    let mut ud = UserData::new(Some("ui card".into()), Some([10, 20, 30, 255]));
    ud.set_user_property("nine_slice", PropertyValue::Bool(true))
        .unwrap();
    both.set_user_data(ud.clone());

    sprite.add_slice(plain.clone());
    sprite.add_slice(nine_patch.clone());
    sprite.add_slice(pivot_only.clone());
    sprite.add_slice(both.clone());

    let mut bytes = Cursor::new(Vec::new());
    ase::encode(&sprite, &mut bytes).unwrap();

    let project = ase::decode(bytes.into_inner()).unwrap();
    assert!(project.warnings().is_empty());
    assert_eq!(project.sprite.slices().len(), 4);
    assert_eq!(project.sprite.slices()[0], plain);
    assert_eq!(project.sprite.slices()[1], nine_patch);
    assert_eq!(project.sprite.slices()[2], pivot_only);
    assert_eq!(project.sprite.slices()[3], both);

    // Editing and saving re-encodes updated slices cleanly (proves no unhandled chunks).
    let mut edited = project.sprite.clone();
    edited
        .edit_slice(0, |slice| slice.set_name("PlainEdited"))
        .unwrap();
    let resaved = project.to_bytes_sprite(&edited, "ase").unwrap();
    let redecoded = ase::decode(resaved.primary).unwrap();
    assert_eq!(redecoded.sprite.slices()[0].name(), "PlainEdited");
}

#[test]
fn slice_key_lookup_and_hiding() {
    let mut sprite = Sprite::from_image(Image::blank(16, 16, Depth::Rgba, 0).unwrap()).unwrap();
    for _ in 0..5 {
        sprite.append_frame(100).unwrap();
    }

    let slice = Slice::with_keys(
        "Hitbox",
        vec![
            SliceKey::new(3, SliceBounds::new(0, 0, 0, 8)),
            SliceKey::new(1, SliceBounds::new(2, 4, 6, 8)),
            SliceKey::new(5, SliceBounds::new(3, 5, 4, 4)),
        ],
    );
    sprite.add_slice(slice);

    let mut bytes = Cursor::new(Vec::new());
    ase::encode(&sprite, &mut bytes).unwrap();
    let decoded = ase::decode(bytes.into_inner()).unwrap().sprite;
    let slice = &decoded.slices()[0];

    // Before first key -> absent.
    assert_eq!(slice.key_at(0), None);
    assert_eq!(slice.active_key_at(0), None);

    // Frame 1 and frame 2 inherit key at frame 1.
    assert_eq!(slice.key_at(1).map(|k| k.bounds().x()), Some(2));
    assert_eq!(slice.active_key_at(2).map(|k| k.bounds().width()), Some(6));

    // Frame 3 key has width == 0, hiding frame 3 and frame 4.
    assert!(slice.key_at(3).is_some_and(SliceKey::is_hidden));
    assert_eq!(slice.active_key_at(3), None);
    assert_eq!(slice.active_key_at(4), None);

    // Frame 5 key restores non-zero width.
    assert_eq!(slice.active_key_at(5).map(|k| k.bounds().width()), Some(4));
}

#[test]
fn slice_rejects_oversized_counts_and_marks_unknown_flags_unhandled() {
    // Unknown flag bit (4) keeps chunk unhandled instead of failing.
    let mut unknown_flag_body = Vec::new();
    unknown_flag_body.extend_from_slice(&0u32.to_le_bytes());
    unknown_flag_body.extend_from_slice(&4u32.to_le_bytes());
    unknown_flag_body.extend_from_slice(&0u32.to_le_bytes());
    unknown_flag_body.extend_from_slice(&ase_string("Future"));
    let deprecated = chunk(0x2021, &[0u8; 8]);
    let raw = build_ase(&[&[deprecated, chunk(0x2022, &unknown_flag_body)]]);
    let project = ase::decode(raw).unwrap();
    assert!(project.sprite.slices().is_empty());
    // Unedited re-save keeps source bytes intact.
    assert!(project.to_bytes("ase").is_ok());
    // Editing rejects save because unknown-flag 0x2022 was marked unhandled.
    let mut edited = project.sprite.clone();
    edited.set_frame_duration(0, 123).unwrap();
    assert!(project.to_bytes_sprite(&edited, "ase").is_err());

    // Deprecated 0x2021 alone is ignored and stays editable.
    let raw_deprecated = build_ase(&[&[chunk(0x2021, &[0u8; 8])]]);
    let dep_project = ase::decode(raw_deprecated).unwrap();
    let mut dep_edited = dep_project.sprite.clone();
    dep_edited.set_frame_duration(0, 123).unwrap();
    assert!(dep_project.to_bytes_sprite(&dep_edited, "ase").is_ok());

    // Claimed key count larger than chunk bytes is rejected cleanly.
    let mut bogus_count_body = Vec::new();
    bogus_count_body.extend_from_slice(&1_000_000u32.to_le_bytes());
    bogus_count_body.extend_from_slice(&0u32.to_le_bytes());
    bogus_count_body.extend_from_slice(&0u32.to_le_bytes());
    bogus_count_body.extend_from_slice(&ase_string("Bad"));
    let bad = build_ase(&[&[chunk(0x2022, &bogus_count_body)]]);
    assert!(ase::decode(bad).is_err());

    // Unresolved extension ID on a slice triggers an import warning.
    let mut ext_ud = UserData::default();
    ext_ud
        .set_extension_property(99, "tag", PropertyValue::U8(1))
        .unwrap();
    let mut ext_slice = Slice::new("ExtSlice");
    ext_slice.set_user_data(ext_ud);
    let mut sprite = Sprite::from_image(Image::blank(4, 4, Depth::Rgba, 0).unwrap()).unwrap();
    sprite.add_slice(ext_slice);
    let mut encoded = Cursor::new(Vec::new());
    ase::encode(&sprite, &mut encoded).unwrap();
    let warned = ase::decode(encoded.into_inner()).unwrap();
    assert!(warned.warnings().iter().any(|warning| {
        warning.contains("slice \"ExtSlice\"") && warning.contains("extension 99")
    }));
}
