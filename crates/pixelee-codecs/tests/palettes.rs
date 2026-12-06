// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{palette, png_codec};
use pixelee_core::{Depth, Image, PaletteEntry, Rgba};

fn entry(color: Rgba) -> PaletteEntry {
    PaletteEntry { color, name: None }
}

fn load(extension: &str, bytes: &[u8]) -> Vec<PaletteEntry> {
    palette::from_bytes(extension, bytes.to_vec(), None).unwrap()
}

#[test]
fn palette_registry_and_bundled_gpl_round_trip() {
    let extensions: Vec<_> = palette::formats()
        .iter()
        .map(|format| format.extension())
        .collect();
    assert_eq!(extensions, ["gpl", "pal", "act", "col", "hex"]);
    assert!(palette::format_by_extension(".GpL").is_some());
    assert!(palette::format_by_extension("png").is_none());

    let bundled = include_bytes!("../../../data/palettes/aap-16.gpl");
    let entries = load("gpl", bundled);
    assert_eq!(entries.len(), 16);
    assert_eq!(entries[0].color, [7, 7, 8, 255]);
    assert_eq!(entries[0].name.as_deref(), Some("070708"));
    assert_eq!(entries[1].color, [51, 34, 34, 255]);
    let mut entries = entries;
    entries[1].name = Some("Ombre claire".into());
    assert_eq!(
        load("gpl", &palette::to_bytes(".GPL", &entries).unwrap()),
        entries
    );
    let bom = "\u{feff}GIMP Palette\r\nName: Test\r\nColumns: 2\r\n1 2 3 Forest green\r\n";
    assert_eq!(
        load("gpl", bom.as_bytes())[0].name.as_deref(),
        Some("Forest green")
    );
}

#[test]
fn jasc_pal_declared_count_and_channels_round_trip() {
    let entries = [entry([1, 2, 3, 255]), entry([230, 64, 8, 255])];
    let reference = b"JASC-PAL\r\n0100\r\n2\r\n1 2 3\r\n230 64 8\r\n";
    assert_eq!(load("PAL", reference), entries);
    let encoded = palette::to_bytes("pal", &entries).unwrap();
    assert_eq!(encoded, b"JASC-PAL\n0100\n2\n1 2 3\n230 64 8\n");
    assert_eq!(load("pal", &encoded), entries);
}

#[test]
fn act_footer_preserves_count_and_transparent_color() {
    let entries = [entry([12, 34, 56, 255]), entry([77, 99, 111, 0])];
    let bytes = palette::to_bytes("act", &entries).unwrap();
    assert_eq!(bytes.len(), 772);
    assert_eq!(&bytes[..6], &[12, 34, 56, 77, 99, 111]);
    assert_eq!(&bytes[768..], &[0, 2, 0, 1]);
    assert_eq!(load("act", &bytes), entries);
    let full = vec![entry([12, 34, 56, 255]); 256];
    let bytes = palette::to_bytes("act", &full).unwrap();
    assert_eq!(bytes.len(), 768);
    assert_eq!(load("act", &bytes), full);
    assert!(palette::to_bytes("act", &[entries[1].clone(), entries[1].clone()]).is_err());
    assert!(palette::to_bytes("act", &[entry([1, 2, 3, 128])]).is_err());
}

#[test]
fn animator_col_reads_both_layouts_and_pads_pro_output() {
    let mut raw = vec![0; 768];
    raw[..6].copy_from_slice(&[1, 16, 31, 63, 64, 32]);
    let values = load("col", &raw);
    assert_eq!(values.len(), 256);
    assert_eq!(values[0].color, [4, 65, 125, 255]);
    assert_eq!(values[1].color, [255, 255, 130, 255]);

    let short_pro = [14, 0, 0, 0, 0x23, 0xB1, 0, 0, 4, 65, 125, 255, 255, 130];
    assert_eq!(load("col", &short_pro), values[..2]);
    let bytes = palette::to_bytes("col", &values[..2]).unwrap();
    assert_eq!(bytes.len(), 776);
    assert_eq!(&bytes[..8], &[8, 3, 0, 0, 0x23, 0xB1, 0, 0]);
    assert_eq!(&bytes[8..14], &short_pro[8..]);
    assert!(bytes[14..].iter().all(|byte| *byte == 0));
    assert_eq!(load("COL", &bytes), values);
}

#[test]
fn hex_accepts_optional_hashes_and_writes_six_digits() {
    let values = load("hex", b"#CAFE01\r\n\n123456\n");
    assert_eq!(
        values,
        [entry([202, 254, 1, 255]), entry([18, 52, 86, 255])]
    );
    assert_eq!(
        palette::to_bytes("hex", &values).unwrap(),
        b"cafe01\n123456\n"
    );
}

#[test]
fn image_import_uses_registry_and_embedded_alpha() {
    let image = Image::from_bytes(2, 1, Depth::Indexed, vec![0, 1]).unwrap();
    let entries = [
        entry([8, 22, 44, 0]),
        entry([24, 66, 100, 255]),
        entry([44, 77, 110, 255]),
    ];
    let mut bytes = Vec::new();
    png_codec::encode(&image, &entries, Some(0), &mut bytes).unwrap();
    assert_eq!(load(".PNG", &bytes), entries);
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("colors.PNG");
    std::fs::write(&path, &bytes).unwrap();
    assert_eq!(palette::open(&path).unwrap(), entries);
}

#[test]
fn opaque_png_import_preserves_the_embedded_table() {
    let image = Image::from_bytes(1, 1, Depth::Indexed, vec![0]).unwrap();
    let colors: Vec<_> = (0..=255).map(|value| entry([value, 0, 0, 255])).collect();
    for len in [3, 256] {
        let mut bytes = Vec::new();
        png_codec::encode(&image, &colors[..len], None, &mut bytes).unwrap();
        assert_eq!(load("png", &bytes), colors[..len]);
    }
}

#[test]
fn truecolor_image_import_uses_first_occurrence_order() {
    let red = [255, 0, 0, 255];
    let green = [0, 255, 0, 255];
    let transparent = [0, 0, 0, 0];
    let image =
        Image::from_bytes(2, 2, Depth::Rgba, [red, green, red, transparent].concat()).unwrap();
    let mut bytes = Vec::new();
    png_codec::encode(&image, &[], None, &mut bytes).unwrap();
    assert_eq!(
        load("png", &bytes),
        [entry(red), entry(green), entry(transparent)]
    );
}

#[test]
fn malformed_inputs_and_lossy_saves_fail_before_replacing_files() {
    let cases: &[(&str, &[u8])] = &[
        ("gpl", b"GIMP Palette\n1 2 256\n"),
        ("gpl", b"GIMP Palette\nChannels: RGBA\n1 2 3 4\n"),
        ("pal", b"JASC-PAL\n0100\n2\n1 2 3\n"),
        ("pal", b"JASC-PAL\n0100\n1\n1 2 3 extra\n"),
        ("pal", b"JASC-PAL\n0100\n1\n1 2 3\n4 5 6\n"),
        ("act", &[0; 771]),
        ("col", &[8, 0, 0, 0, 0x23, 0xB1, 1, 0, 1, 2, 3]),
        ("hex", b"#12345\n"),
        ("hex", b"#12345678\n"),
    ];
    for (extension, bytes) in cases {
        assert!(
            palette::from_bytes(extension, bytes.to_vec(), None).is_err(),
            "{extension}"
        );
    }
    let mut bad_act = vec![0; 772];
    bad_act[769] = 1;
    bad_act[771] = 1;
    assert!(palette::from_bytes("act", bad_act, None).is_err());
    let oversized = vec![entry([1, 2, 3, 255]); 257];
    assert!(palette::to_bytes("act", &oversized).is_err());
    assert!(palette::to_bytes("col", &oversized).is_err());
    let named = PaletteEntry {
        color: [1, 2, 3, 255],
        name: Some("Name".into()),
    };
    assert!(palette::to_bytes("pal", &[named]).is_err());
    assert!(palette::from_bytes("hex", b"123456".to_vec(), Some(&[])).is_err());

    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("replace.HeX");
    std::fs::write(&path, b"bada55\n").unwrap();
    assert!(palette::save(&path, &[entry([0, 0, 0, 0])]).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"bada55\n");
    let expected = [entry([2, 3, 4, 255])];
    palette::save(&path, &expected).unwrap();
    assert_eq!(palette::open(&path).unwrap(), expected);
    assert!(palette::save(&tmp.path().join("palette.png"), &expected).is_err());
}
