// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{Error, Project};
use pixelee_core::{ColorProfile, ColorProfileKind, Depth, Image, Sprite};
use std::borrow::Cow;
use std::io::Cursor;

fn sprite() -> Sprite {
    Sprite::from_image(
        Image::from_bytes(2, 1, Depth::Rgba, vec![72, 80, 96, 255, 128, 144, 160, 255]).unwrap(),
    )
    .unwrap()
}

fn synthetic_profile(length: usize) -> Vec<u8> {
    let mut bytes = vec![0; length];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = (index % 251) as u8;
    }
    bytes[..4].copy_from_slice(&(length as u32).to_be_bytes());
    bytes[36..40].copy_from_slice(b"acsp");
    bytes
}

fn color_chunk(bytes: &[u8]) -> Option<&[u8]> {
    let frame_length = u32::from_le_bytes(bytes[128..132].try_into().unwrap()) as usize;
    let mut chunks = &bytes[144..128 + frame_length];
    while !chunks.is_empty() {
        let length = u32::from_le_bytes(chunks[..4].try_into().unwrap()) as usize;
        if chunks[4..6] == [0x07, 0x20] {
            return Some(&chunks[6..length]);
        }
        chunks = &chunks[length..];
    }
    None
}

#[test]
fn color_profile_chunk_round_trips() {
    let icc = synthetic_profile(144);
    let cases = [
        (None, None, 0, 0),
        (Some(ColorProfile::unspecified()), Some(0), 0, 0),
        (Some(ColorProfile::srgb()), Some(1), 0, 0),
        (
            Some(ColorProfile::srgb().with_fixed_gamma(1.0).unwrap()),
            Some(1),
            1,
            65_536,
        ),
        (
            Some(ColorProfile::icc(icc.as_slice()).unwrap()),
            Some(2),
            0,
            0,
        ),
        (
            Some(
                ColorProfile::icc(icc.as_slice())
                    .unwrap()
                    .with_fixed_gamma(2.25)
                    .unwrap(),
            ),
            Some(2),
            1,
            147_456,
        ),
    ];
    for (profile, expected_kind, expected_flags, expected_gamma) in cases {
        let mut sprite = sprite();
        sprite.set_color_profile(profile.clone());
        let primary = Project::new(sprite).to_bytes("aseprite").unwrap().primary;
        let chunk = color_chunk(&primary);
        assert_eq!(
            chunk.map(|chunk| u16::from_le_bytes(chunk[..2].try_into().unwrap())),
            expected_kind
        );
        if let Some(chunk) = chunk {
            assert_eq!(
                u16::from_le_bytes(chunk[2..4].try_into().unwrap()),
                expected_flags
            );
            assert_eq!(
                u32::from_le_bytes(chunk[4..8].try_into().unwrap()),
                expected_gamma
            );
            assert_eq!(chunk[8..16], [0; 8]);
            if expected_kind == Some(2) {
                assert_eq!(
                    u32::from_le_bytes(chunk[16..20].try_into().unwrap()) as usize,
                    icc.len()
                );
                assert_eq!(&chunk[20..], icc);
            }
        }
        let project = Project::from_bytes("aseprite", primary.clone()).unwrap();
        assert_eq!(project.sprite.color_profile(), profile.as_ref());
        assert_eq!(project.to_bytes("ase").unwrap().primary, primary);
        let mut edited = project.sprite.clone();
        edited.set_frame_duration(0, 35).unwrap();
        let save = project.to_bytes_sprite(&edited, "ase").unwrap();
        let reopened = Project::from_bytes("ase", save.primary).unwrap().sprite;
        assert_eq!(reopened.frames()[0].duration(), 35);
        assert_eq!(reopened.color_profile(), profile.as_ref());
    }
}

#[test]
fn unsupported_color_profile_payload_is_retained_until_edit() {
    let mut sprite = sprite();
    sprite.set_color_profile(Some(ColorProfile::srgb()));
    let original = Project::new(sprite).to_bytes("ase").unwrap().primary;
    let offset = color_chunk(&original).unwrap().as_ptr() as usize - original.as_ptr() as usize;
    for (pos, value) in [(0, 3), (2, 2), (8, 1)] {
        let mut bytes = original.clone();
        bytes[offset + pos] = value;
        let project = Project::from_bytes("ase", bytes.clone()).unwrap();
        assert_eq!(project.sprite.color_profile(), None);
        assert_eq!(project.to_bytes("ase").unwrap().primary, bytes);
        let mut edited = project.sprite.clone();
        edited.set_frame_duration(0, 35).unwrap();
        assert!(matches!(
            project.to_bytes_sprite(&edited, "ase"),
            Err(Error::Unsupported(_))
        ));
    }
}

#[test]
fn malformed_color_profile_data_returns_an_error() {
    let mut sprite = sprite();
    assert!(ColorProfile::icc(&[][..]).is_err());
    for gamma in [0.0, -1.0, f64::INFINITY, f64::NAN, 65_536.0] {
        assert!(ColorProfile::srgb().with_fixed_gamma(gamma).is_err());
    }
    sprite.set_color_profile(Some(ColorProfile::icc(synthetic_profile(144)).unwrap()));
    let mut bytes = Project::new(sprite).to_bytes("ase").unwrap().primary;
    let offset = color_chunk(&bytes).unwrap().as_ptr() as usize - bytes.as_ptr() as usize;
    bytes[offset + 16..offset + 20].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        Project::from_bytes("ase", bytes),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn png_jpeg_embedded_icc_round_trips() {
    use image::codecs::jpeg::JpegEncoder;
    use image::{ExtendedColorType, ImageDecoder, ImageEncoder, ImageFormat, ImageReader};

    // Larger than a JPEG APP2 segment, so the profile must span multiple segments.
    let icc = synthetic_profile(71_200);
    let mut png = Vec::new();
    let mut info = png::Info::with_size(1, 1);
    info.color_type = png::ColorType::Rgb;
    info.icc_profile = Some(Cow::Borrowed(&icc));
    let mut png_writer = png::Encoder::with_info(&mut png, info)
        .unwrap()
        .write_header()
        .unwrap();
    png_writer.write_image_data(&[80, 96, 112]).unwrap();
    png_writer.finish().unwrap();
    let mut jpeg = Vec::new();
    let mut jpeg_writer = JpegEncoder::new(&mut jpeg);
    jpeg_writer.set_icc_profile(icc.clone()).unwrap();
    jpeg_writer
        .write_image(&[80, 96, 112], 1, 1, ExtendedColorType::Rgb8)
        .unwrap();

    for (ext, format, input) in [
        ("png", ImageFormat::Png, png),
        ("jpg", ImageFormat::Jpeg, jpeg),
    ] {
        let project = Project::from_bytes(ext, input).unwrap();
        let profile = project.sprite.color_profile().unwrap();
        assert_eq!(profile.kind(), ColorProfileKind::Icc);
        assert_eq!(profile.icc_bytes(), Some(icc.as_slice()));
        let out = project.to_bytes(ext).unwrap().primary;
        let output_profile = ImageReader::with_format(Cursor::new(out), format)
            .into_decoder()
            .unwrap()
            .icc_profile()
            .unwrap();
        assert_eq!(output_profile.as_deref(), Some(icc.as_slice()));
    }
}

#[test]
fn expanded_opaque_indexed_png_keeps_icc() {
    let mut png = Vec::new();
    let icc = synthetic_profile(144);
    let mut info = png::Info::with_size(1, 1);
    info.color_type = png::ColorType::Indexed;
    info.palette = Some(Cow::Owned(vec![80; 256 * 3]));
    info.icc_profile = Some(Cow::Borrowed(&icc));
    let mut writer = png::Encoder::with_info(&mut png, info)
        .unwrap()
        .write_header()
        .unwrap();
    writer.write_image_data(&[250]).unwrap();
    writer.finish().unwrap();
    let project = Project::from_bytes("png", png).unwrap();
    assert_eq!(project.sprite.depth, Depth::Rgba);
    assert_eq!(
        project.sprite.color_profile().unwrap().icc_bytes(),
        Some(icc.as_slice())
    );
}
