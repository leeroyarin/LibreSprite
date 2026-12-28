// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{
    Capabilities, EncodedFile, Error, ExportOptions, FormatId, GifOptions, IcoOptions, JpegOptions,
    Project, WebpOptions, encode_frame_bytes, encode_frame_bytes_with_options, format_by_extension,
    format_by_id, format_for_path, formats, frame_export_extensions, pixly, read_extensions,
    save_frame, write_extensions,
};
use pixelee_core::{BlendMode, Cel, Depth, Image, Layer, PaletteEntry, Sprite};
use std::collections::HashSet;
use std::path::Path;

fn opaque_rgba_sprite() -> Sprite {
    let mut sprite = Sprite::blank(4, 3, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    let pixels = [200, 80, 40, 255].repeat(12);
    sprite
        .set_cel(
            0,
            layer,
            Cel::image(Image::from_bytes(4, 3, Depth::Rgba, pixels).unwrap()),
        )
        .unwrap();
    sprite
}

fn transparent_rgba_sprite() -> Sprite {
    let mut sprite = opaque_rgba_sprite();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite.paint(0, layer, &[(1, 1)], [0, 0, 0, 0]).unwrap();
    sprite
}

fn opaque_grayscale_sprite() -> Sprite {
    let mut sprite = Sprite::blank(4, 3, Depth::Grayscale).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    let pixels = [120, 255].repeat(12);
    sprite
        .set_cel(
            0,
            layer,
            Cel::image(Image::from_bytes(4, 3, Depth::Grayscale, pixels).unwrap()),
        )
        .unwrap();
    sprite
}

fn indexed_sprite() -> Sprite {
    let mut sprite = Sprite::blank(4, 3, Depth::Indexed).unwrap();
    sprite.palettes.insert(
        0,
        vec![
            PaletteEntry {
                color: [0, 0, 0, 0],
                name: None,
            },
            PaletteEntry {
                color: [220, 40, 60, 255],
                name: None,
            },
            PaletteEntry {
                color: [20, 120, 200, 255],
                name: None,
            },
        ],
    );
    let layer = sprite.layer_id_at(0).unwrap();
    let mut pixels = vec![1; 12];
    pixels[0] = 0;
    pixels[5] = 2;
    sprite
        .set_cel(
            0,
            layer,
            Cel::image(Image::from_bytes(4, 3, Depth::Indexed, pixels).unwrap()),
        )
        .unwrap();
    sprite
}

#[test]
fn registry_lists_each_format_and_extension_once() {
    let all = formats();
    assert_eq!(all.len(), 13);

    let mut seen_ids = HashSet::new();
    let mut seen_extensions = HashSet::new();
    for format in all {
        assert!(seen_ids.insert(format.id()), "duplicate format id");
        assert!(!format.extensions().is_empty());
        assert_eq!(format_by_id(format.id()).id(), format.id());
        for &ext in format.extensions() {
            assert_eq!(ext, ext.to_ascii_lowercase());
            assert!(
                seen_extensions.insert(ext),
                "duplicate extension {ext} in registry"
            );
            assert_eq!(
                format_by_extension(ext).map(|found| found.id()),
                Some(format.id())
            );
            assert_eq!(
                format_by_extension(&format!(".{}", ext.to_ascii_uppercase()))
                    .map(|found| found.id()),
                Some(format.id())
            );
            assert_eq!(
                format_for_path(Path::new(&format!("sprite.{ext}"))).map(|found| found.id()),
                Some(format.id())
            );
        }
    }

    assert!(format_by_extension("").is_none());
    assert!(format_by_extension("unknown").is_none());
    assert!(format_for_path(Path::new("no_extension")).is_none());

    let expected_read: Vec<_> = all
        .iter()
        .filter(|format| format.capabilities().can_read())
        .flat_map(|format| format.extensions().iter().copied())
        .collect();
    let expected_write: Vec<_> = all
        .iter()
        .filter(|format| format.capabilities().can_write())
        .flat_map(|format| format.extensions().iter().copied())
        .collect();
    let expected_frame_export: Vec<_> = all
        .iter()
        .filter(|format| format.capabilities().contains(Capabilities::FRAME_EXPORT))
        .flat_map(|format| format.extensions().iter().copied())
        .collect();
    assert_eq!(read_extensions(), expected_read);
    assert_eq!(write_extensions(), expected_write);
    assert_eq!(frame_export_extensions(), expected_frame_export);
}

#[test]
fn capabilities_reflect_format_constraints() {
    let ase = format_by_id(FormatId::Ase);
    assert!(ase.capabilities().contains(
        Capabilities::READ
            | Capabilities::WRITE
            | Capabilities::RGBA
            | Capabilities::GRAYSCALE
            | Capabilities::INDEXED
            | Capabilities::ALPHA
            | Capabilities::LAYERS
            | Capabilities::FRAMES
            | Capabilities::PALETTES
            | Capabilities::TAGS
    ));
    assert!(!ase.capabilities().contains(Capabilities::SEQUENCES));
    assert!(!ase.capabilities().contains(Capabilities::SIDECAR));
    assert!(!ase.capabilities().contains(Capabilities::FRAME_EXPORT));

    let pixly = format_by_id(FormatId::Pixly);
    assert_eq!(pixly.sidecar_extension(), Some("png"));
    assert!(pixly.capabilities().supports_depth(Depth::Rgba));
    assert!(!pixly.capabilities().supports_depth(Depth::Grayscale));
    assert!(!pixly.capabilities().supports_depth(Depth::Indexed));
    assert!(
        pixly
            .capabilities()
            .contains(Capabilities::LAYERS | Capabilities::FRAMES | Capabilities::SIDECAR)
    );
    assert!(!pixly.capabilities().contains(Capabilities::FRAME_EXPORT));

    let flic = format_by_id(FormatId::Flic);
    assert!(flic.capabilities().supports_depth(Depth::Rgba));
    assert!(flic.capabilities().supports_depth(Depth::Grayscale));
    assert!(flic.capabilities().supports_depth(Depth::Indexed));
    assert!(flic.capabilities().contains(Capabilities::FRAMES));
    assert!(!flic.capabilities().contains(Capabilities::SEQUENCES));
    assert!(!flic.capabilities().contains(Capabilities::FRAME_EXPORT));

    let gif = format_by_id(FormatId::Gif);
    assert!(gif.capabilities().contains(Capabilities::FRAMES));
    assert!(!gif.capabilities().contains(Capabilities::SEQUENCES));
    assert!(!gif.capabilities().contains(Capabilities::FRAME_EXPORT));

    let webp = format_by_id(FormatId::Webp);
    assert!(webp.capabilities().contains(Capabilities::ANIMATED_READ));
    assert!(webp.capabilities().contains(Capabilities::FRAMES));
    assert!(!webp.capabilities().contains(Capabilities::SEQUENCES));
    assert!(webp.capabilities().contains(Capabilities::FRAME_EXPORT));

    let jpeg = format_by_id(FormatId::Jpeg);
    assert!(!jpeg.capabilities().contains(Capabilities::ALPHA));
    assert!(jpeg.capabilities().contains(Capabilities::SEQUENCES));

    let pcx = format_by_id(FormatId::Pcx);
    assert!(!pcx.capabilities().contains(Capabilities::ALPHA));
    assert!(pcx.capabilities().contains(Capabilities::PALETTES));
    assert!(pcx.capabilities().contains(Capabilities::SEQUENCES));
}

#[test]
fn every_registered_format_round_trips_through_bytes() {
    let rgba = opaque_rgba_sprite();
    let indexed = indexed_sprite();

    // SVG is write-only; its own tests check what it writes.
    for format in formats()
        .iter()
        .filter(|format| format.capabilities().can_read())
    {
        let source = if format.capabilities().supports_depth(Depth::Rgba) {
            &rgba
        } else {
            &indexed
        };
        let encoded: EncodedFile = format.write_sprite(source).unwrap();
        let reopened = Project::from_bytes_with_sidecar(
            format.primary_extension(),
            encoded.primary,
            encoded.sidecar.as_ref().map(|(_, bytes)| bytes.as_slice()),
        )
        .unwrap();

        assert_eq!(
            (reopened.sprite.width, reopened.sprite.height),
            (source.width, source.height),
            "size mismatch for {}",
            format.name()
        );
        if format.id() == FormatId::Flic {
            assert_eq!(
                reopened.sprite.render(0, None, false).unwrap(),
                source.render(0, None, false).unwrap(),
                "RGBA pixel mismatch for quantized {}",
                format.name()
            );
            let indexed_encoded = format.write_sprite(&indexed).unwrap();
            let indexed_reopened = Project::from_bytes("flc", indexed_encoded.primary).unwrap();
            assert_eq!(
                indexed_reopened
                    .sprite
                    .render_indexed(0, None, false)
                    .unwrap(),
                indexed.render_indexed(0, None, false).unwrap(),
                "indexed pixel mismatch for {}",
                format.name()
            );
        } else if format.id() != FormatId::Jpeg {
            assert_eq!(
                reopened.sprite.render(0, None, false).unwrap(),
                source.render(0, None, false).unwrap(),
                "pixel mismatch for {}",
                format.name()
            );
        }
    }

    let transparent = transparent_rgba_sprite();
    for format in formats()
        .iter()
        .filter(|format| format.capabilities().can_read())
    {
        if format.capabilities().contains(Capabilities::ALPHA)
            && format.capabilities().contains(Capabilities::WRITE)
        {
            let encoded = format.write_sprite(&transparent).unwrap();
            let reopened = Project::from_bytes_with_sidecar(
                format.primary_extension(),
                encoded.primary,
                encoded.sidecar.as_ref().map(|(_, bytes)| bytes.as_slice()),
            )
            .unwrap();
            let rendered = reopened.sprite.render(0, None, false).unwrap();
            assert_eq!(
                rendered.pixel(1, 1),
                Some([0, 0, 0, 0].as_slice()),
                "{} dropped transparent pixel alpha via write_sprite",
                format.name()
            );
        }
        if format.capabilities().contains(Capabilities::ALPHA)
            && format.capabilities().contains(Capabilities::FRAME_EXPORT)
        {
            let bytes = format.write_frame(&transparent, 0).unwrap();
            let reopened = Project::from_bytes(format.primary_extension(), bytes).unwrap();
            let rendered = reopened.sprite.render(0, None, false).unwrap();
            assert_eq!(
                rendered.pixel(1, 1),
                Some([0, 0, 0, 0].as_slice()),
                "{} dropped transparent pixel alpha via write_frame",
                format.name()
            );
        }
    }

    let gray = opaque_grayscale_sprite();
    for ext in ["pcx", "png", "bmp", "qoi", "tga", "webp"] {
        let bytes = encode_frame_bytes(&gray, 0, ext).unwrap();
        let reopened = Project::from_bytes(ext, bytes).unwrap();
        assert_eq!(
            reopened.sprite.render(0, None, false).unwrap(),
            gray.render(0, None, false).unwrap(),
            "opaque grayscale round-trip mismatch for {ext}"
        );
    }
    assert!(encode_frame_bytes(&gray, 0, "jpg").is_ok());

    let splash_bytes = include_bytes!("../../../data/splash.ase");
    let splash_project = Project::from_bytes("ase", splash_bytes.to_vec()).unwrap();
    assert_eq!(
        splash_project.to_bytes("ase").unwrap().primary,
        splash_bytes
    );

    let mut unknown_bytes = Project::new(opaque_rgba_sprite())
        .to_bytes("ase")
        .unwrap()
        .primary;
    let frame_size = u32::from_le_bytes(unknown_bytes[128..132].try_into().unwrap());
    let chunks = u16::from_le_bytes(unknown_bytes[134..136].try_into().unwrap());
    let insert_at = 128 + frame_size as usize;
    unknown_bytes.splice(insert_at..insert_at, [8, 0, 0, 0, 0x17, 0x20, 0xde, 0xad]);
    let total_size = unknown_bytes.len() as u32;
    unknown_bytes[..4].copy_from_slice(&total_size.to_le_bytes());
    unknown_bytes[128..132].copy_from_slice(&(frame_size + 8).to_le_bytes());
    unknown_bytes[134..136].copy_from_slice(&(chunks + 1).to_le_bytes());
    let mut protected = Project::from_bytes("ase", unknown_bytes.clone()).unwrap();
    assert_eq!(protected.to_bytes("ase").unwrap().primary, unknown_bytes);
    protected.sprite.append_frame(100).unwrap();
    assert!(matches!(
        protected.to_bytes("ase"),
        Err(Error::Unsupported(_))
    ));
}

#[test]
fn byte_based_pixly_round_trips_and_validates_sidecar_bytes() {
    let mut sprite = transparent_rgba_sprite();
    sprite.add_image_layer().unwrap();
    let top = sprite.layer_id_at(1).unwrap();
    sprite.paint(0, top, &[(2, 2)], [10, 200, 90, 255]).unwrap();
    let second = sprite.append_frame(140).unwrap();
    sprite.set_frame_duration(0, 75).unwrap();
    sprite
        .paint(second, top, &[(0, 0)], [30, 40, 220, 255])
        .unwrap();

    let project = Project::new(sprite.clone());
    let encoded = project.to_bytes("anim").unwrap();
    let (sidecar_ext, sidecar_bytes) = encoded.sidecar.as_ref().unwrap();
    assert_eq!(*sidecar_ext, "png");

    let decoded =
        Project::from_bytes_with_sidecar("anim", encoded.primary.clone(), Some(sidecar_bytes))
            .unwrap();
    assert_eq!(decoded.sprite.layers().len(), 2);
    assert_eq!(decoded.sprite.frames().len(), 2);
    assert_eq!(decoded.sprite.frames()[0].duration(), 75);
    assert_eq!(decoded.sprite.frames()[1].duration(), 140);
    for frame in 0..2 {
        assert_eq!(
            decoded.sprite.render(frame, None, false).unwrap(),
            sprite.render(frame, None, false).unwrap()
        );
    }

    let direct = pixly::decode(&encoded.primary, sidecar_bytes).unwrap();
    assert_eq!(direct.sprite, decoded.sprite);

    let missing_sidecar = Project::from_bytes("anim", encoded.primary.clone());
    assert!(matches!(missing_sidecar, Err(Error::Invalid(_))));

    let bad_sidecar = Project::from_bytes_with_sidecar("anim", encoded.primary, Some(b"not a png"));
    assert!(bad_sidecar.is_err());

    let unexpected_sidecar = Project::from_bytes_with_sidecar(
        "png",
        encode_frame_bytes(&sprite, 0, "png").unwrap(),
        Some(sidecar_bytes),
    );
    assert!(matches!(unexpected_sidecar, Err(Error::Invalid(_))));
}

#[test]
fn unsupported_data_fails_with_clear_errors() {
    let transparent = transparent_rgba_sprite();
    let dir = tempfile::tempdir().unwrap();

    // JPEG and RGB/Grayscale PCX refuse alpha transparency rather than silently dropping it.
    let jpg_path = dir.path().join("alpha.jpg");
    assert!(matches!(
        Project::new(transparent.clone()).save(&jpg_path),
        Err(Error::Unsupported(_))
    ));
    assert!(!jpg_path.exists());

    let pcx_path = dir.path().join("alpha.pcx");
    assert!(matches!(
        Project::new(transparent.clone()).save(&pcx_path),
        Err(Error::Unsupported(_))
    ));
    assert!(!pcx_path.exists());

    let gray_alpha = Sprite::blank(2, 2, Depth::Grayscale).unwrap();
    assert!(matches!(
        encode_frame_bytes(&gray_alpha, 0, "pcx"),
        Err(Error::Unsupported(_))
    ));

    // FLIC allows RGBA/grayscale via quantization, and still refuses >256-entry indexed palettes.
    assert!(Project::new(transparent.clone()).to_bytes("flc").is_ok());
    let mut big_palette = indexed_sprite();
    let entries = vec![
        PaletteEntry {
            color: [10, 20, 30, 255],
            name: None
        };
        257
    ];
    big_palette.palettes.insert(0, entries);
    assert!(matches!(
        encode_frame_bytes(&big_palette, 0, "flc"),
        Err(Error::Unsupported(_))
    ));
    assert!(matches!(
        encode_frame_bytes(&big_palette, 0, "pcx"),
        Err(Error::Unsupported(_))
    ));

    // Pixly refuses non-RGBA, grouped layers, non-normal blend modes, and non-255 opacity.
    assert!(matches!(
        Project::new(indexed_sprite()).to_bytes("anim"),
        Err(Error::Invalid(_))
    ));

    let mut grouped = opaque_rgba_sprite();
    grouped.add_layer(Layer::group("Group"), 0).unwrap();
    assert!(matches!(
        Project::new(grouped).to_bytes("anim"),
        Err(Error::Invalid(_))
    ));

    let mut blended = opaque_rgba_sprite();
    let layer = blended.layer_id_at(0).unwrap();
    blended
        .edit_layer(layer, |layer| layer.set_blend(BlendMode::Multiply))
        .unwrap();
    assert!(matches!(
        Project::new(blended).to_bytes("anim"),
        Err(Error::Unsupported(_))
    ));

    let mut semi = opaque_rgba_sprite();
    let layer = semi.layer_id_at(0).unwrap();
    semi.edit_layer(layer, |layer| layer.set_opacity(128))
        .unwrap();
    assert!(matches!(
        Project::new(semi).to_bytes("anim"),
        Err(Error::Unsupported(_))
    ));

    let mut cel_opacity = opaque_rgba_sprite();
    let layer = cel_opacity.layer_id_at(0).unwrap();
    let mut cel = cel_opacity.cel(0, layer).unwrap().clone();
    cel.opacity = 128;
    cel_opacity.set_cel(0, layer, cel).unwrap();
    assert!(matches!(
        Project::new(cel_opacity).to_bytes("anim"),
        Err(Error::Unsupported(_))
    ));

    let mut cel_z = opaque_rgba_sprite();
    let layer = cel_z.layer_id_at(0).unwrap();
    let mut cel = cel_z.cel(0, layer).unwrap().clone();
    cel.z = 2;
    cel_z.set_cel(0, layer, cel).unwrap();
    assert!(matches!(
        Project::new(cel_z).to_bytes("anim"),
        Err(Error::Unsupported(_))
    ));

    // Single-frame export rejects project and multi-frame animation formats, as well as missing frames.
    for ext in ["ase", "anim", "gif", "flc"] {
        assert!(matches!(
            save_frame(&transparent, 0, &dir.path().join(format!("frame.{ext}"))),
            Err(Error::Unsupported(_))
        ));
        assert!(matches!(
            encode_frame_bytes(&transparent, 0, ext),
            Err(Error::Unsupported(_))
        ));
    }
    assert!(matches!(
        encode_frame_bytes(&transparent, 3, "png"),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        Project::from_bytes("xyz", vec![1, 2, 3]),
        Err(Error::Unsupported(_))
    ));
    assert!(matches!(
        Project::from_bytes_with_sidecar("anim", vec![0; pixly::MAX_METADATA_BYTES + 1], Some(&[])),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn failed_saves_leave_existing_files_intact() {
    let dir = tempfile::tempdir().unwrap();
    let jpg_path = dir.path().join("existing.jpg");
    let opaque = opaque_rgba_sprite();
    Project::new(opaque).save(&jpg_path).unwrap();
    let original = std::fs::read(&jpg_path).unwrap();

    let transparent = transparent_rgba_sprite();
    assert!(save_frame(&transparent, 0, &jpg_path).is_err());
    assert_eq!(std::fs::read(&jpg_path).unwrap(), original);
}

#[test]
fn content_fallback_uses_the_same_registered_decoder_as_the_extension() {
    let directory = tempfile::tempdir().unwrap();
    let rgba = opaque_rgba_sprite();
    let indexed = indexed_sprite();
    for format in formats()
        .iter()
        .filter(|format| format.capabilities().can_read())
    {
        let id = format.id();
        let source = if id == FormatId::Flic {
            &indexed
        } else {
            &rgba
        };
        let bytes = format.write_sprite(source).unwrap();
        if id == FormatId::Pixly {
            let (_, sidecar) = bytes.sidecar.unwrap();
            assert!(
                Project::from_bytes_with_sidecar("unrecognized", bytes.primary, Some(&sidecar))
                    .is_err()
            );
            continue;
        }
        let expected = Project::from_bytes(format.primary_extension(), bytes.primary.clone())
            .unwrap()
            .sprite;
        for extension in ["", "unrecognized"] {
            let success = !extension.is_empty()
                || !matches!(id, FormatId::Ase | FormatId::Flic | FormatId::Tga);
            let input = if extension.is_empty() {
                directory.path().join("sprite")
            } else {
                directory.path().join("sprite.unrecognized")
            };
            std::fs::write(&input, &bytes.primary).unwrap();
            let by_path = Project::open(&input);
            let by_bytes = Project::from_bytes(extension, bytes.primary.clone());
            if success {
                assert_eq!(
                    by_path.unwrap().sprite,
                    expected,
                    "{} path fallback",
                    format.name()
                );
                assert_eq!(
                    by_bytes.unwrap().sprite,
                    expected,
                    "{} byte fallback",
                    format.name()
                );
            } else {
                assert!(
                    by_path.is_err() && by_bytes.is_err(),
                    "{} requires a suffix",
                    format.name()
                );
            }
        }
    }
}

#[test]
fn registered_extensions_stay_authoritative_for_bad_or_mismatched_data() {
    let sprite = Project::new(opaque_rgba_sprite());
    let png = sprite.to_bytes("png").unwrap().primary;
    let ase = sprite.to_bytes("ase").unwrap().primary;
    let tmp = tempfile::tempdir().unwrap();
    let invalid = b"plain text is not a sprite";
    for (name, extension, bytes) in [
        ("png.ase", "ase", png.as_slice()),
        ("ase.png", "png", ase.as_slice()),
        ("bad.png", "png", invalid.as_slice()),
        ("bad.other", "other", invalid.as_slice()),
        ("bad", "", invalid.as_slice()),
    ] {
        let file = tmp.path().join(name);
        std::fs::write(&file, bytes).unwrap();
        assert!(Project::open(&file).is_err(), "{name}");
        assert!(
            Project::from_bytes(extension, bytes.to_vec()).is_err(),
            "{name}"
        );
    }
    assert!(sprite.to_bytes("new-extension").is_err());
    assert!(sprite.save(&tmp.path().join("new.unknown")).is_err());
}

#[test]
fn export_options_validate_bounds_and_reject_mismatched_formats() {
    assert!(matches!(JpegOptions::new(101), Err(Error::Invalid(_))));
    assert!(matches!(
        WebpOptions::default().with_quality(101),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        WebpOptions::default().with_method(7),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        IcoOptions::with_sizes(vec![(0, 16)]),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        IcoOptions::with_sizes(vec![(257, 16)]),
        Err(Error::Invalid(_))
    ));

    let mut multi_frame = opaque_rgba_sprite();
    let f1 = multi_frame.append_frame(120).unwrap();
    let layer = multi_frame.layer_id_at(0).unwrap();
    multi_frame
        .paint(f1, layer, &[(0, 0)], [20, 220, 40, 255])
        .unwrap();
    let project = Project::new(multi_frame.clone());

    // Mismatched options must never be silently ignored.
    let gif_opts = ExportOptions::Gif(GifOptions::default());
    let webp_opts = ExportOptions::Webp(WebpOptions::default());
    let jpg_opts = ExportOptions::Jpeg(JpegOptions::default());
    let ico_opts = ExportOptions::Ico(IcoOptions::default());

    for (ext, wrong) in [
        ("png", &gif_opts),
        ("bmp", &ico_opts),
        ("tga", &jpg_opts),
        ("qoi", &webp_opts),
        ("flc", &gif_opts),
        ("ase", &gif_opts),
        ("gif", &jpg_opts),
        ("webp", &gif_opts),
        ("jpg", &ico_opts),
        ("ico", &webp_opts),
    ] {
        assert!(
            matches!(
                project.to_bytes_with_options(ext, wrong),
                Err(Error::Invalid(_))
            ),
            "expected error for mismatched options on {ext}"
        );
    }

    assert!(matches!(
        encode_frame_bytes_with_options(&multi_frame, 0, "png", &gif_opts),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        encode_frame_bytes_with_options(&multi_frame, 0, "webp", &jpg_opts),
        Err(Error::Invalid(_))
    ));

    // Multi-frame WebP rejects lossy mode clearly, while single-frame export accepts it.
    let lossy_webp = ExportOptions::Webp(WebpOptions {
        lossless: false,
        quality: 50,
        ..WebpOptions::default()
    });
    assert!(matches!(
        project.to_bytes_with_options("webp", &lossy_webp),
        Err(Error::Unsupported(_))
    ));
    assert!(encode_frame_bytes_with_options(&multi_frame, 1, "webp", &lossy_webp).is_ok());
}
