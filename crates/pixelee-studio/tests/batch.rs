// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{Cel, CelData, Depth, Image, Layer, Sprite, Tag, TagDirection};
use serde_json::Value;
use std::path::Path;
use std::process::Command;

fn studio() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pixelee-studio"));
    command.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY");
    command
}

fn fixture(destination: &Path) {
    let mut sprite = Sprite::blank(8, 6, Depth::Rgba).unwrap();
    let mut cel = Cel::image(
        Image::from_bytes(2, 1, Depth::Rgba, vec![220, 60, 20, 255, 240, 80, 90, 255]).unwrap(),
    );
    cel.x = 2;
    cel.y = 3;
    let layer = sprite.layer_id_at(0).unwrap();
    sprite.set_cel(0, layer, cel.clone()).unwrap();
    sprite.set_frame_duration(0, 80).unwrap();
    let frame = sprite.append_frame(125).unwrap();
    cel.data = CelData::Link(0);
    sprite.set_cel(frame, layer, cel).unwrap();
    sprite
        .add_tag(Tag::new("Idle", 0, 1, TagDirection::PingPong, 0, [0; 3]).unwrap())
        .unwrap();
    Project::new(sprite).save(destination).unwrap();
}

#[test]
fn batch_operations_follow_command_line_order() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fixture(&dir.join("source.ase"));
    let status = studio()
        .current_dir(dir)
        .args([
            "--batch",
            "source.ase",
            "--save-as",
            "before.ase",
            "--scale",
            "2",
            "--save-as",
            "after.ase",
        ])
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(
        Project::open(&dir.join("before.ase")).unwrap().sprite.width,
        8
    );
    assert_eq!(
        Project::open(&dir.join("after.ase")).unwrap().sprite.width,
        16
    );
}

#[test]
fn grouped_flags_and_sheet_only_metadata_work_together() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fixture(&dir.join("source.ase"));
    let output = studio()
        .current_dir(dir)
        .args(["-bv", "source.ase", "--sheet", "sheet.png"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("Opening source.ase"));
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["meta"]["size"], serde_json::json!({"w": 16, "h": 6}));
    assert!(dir.join("sheet.png").is_file());
}

#[test]
fn each_save_crop_affects_later_actions_and_the_sprite_sheet() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fixture(&dir.join("source.ase"));
    let output = studio()
        .current_dir(dir)
        .args([
            "-b",
            "source.ase",
            "--crop",
            "1,1,4,4",
            "--save-as",
            "first.png",
            "--save-as",
            "second.png",
            "--sheet",
            "sheet.png",
            "--data",
            "sheet.json",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let read = |path| {
        Project::open(&dir.join(path))
            .unwrap()
            .sprite
            .render(0, None, false)
            .unwrap()
    };
    let first = read("first1.png");
    let second = read("second1.png");
    assert_eq!((first.width(), first.height()), (4, 4));
    assert_eq!(first.pixel(1, 2).unwrap(), &[220, 60, 20, 255]);
    assert_eq!(second.pixel(0, 1).unwrap(), &[220, 60, 20, 255]);
    assert_eq!(second.pixel(1, 2).unwrap(), &[0, 0, 0, 0]);
    let sheet = read("sheet.png");
    assert_eq!((sheet.width(), sheet.height()), (8, 4));
    assert_eq!(sheet.pixel(0, 1).unwrap(), second.pixel(0, 1).unwrap());
    assert!(output.stdout.is_empty());
}

#[test]
fn sequence_filenames_follow_legacy_bases_padding_and_tag_frames() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fixture(&dir.join("source.ase"));
    for (args, expected) in [
        (
            vec!["-b", "source.ase", "--save-as", "frame007.png"],
            ["frame007.png", "frame008.png"],
        ),
        (
            vec![
                "-b",
                "--filename-format",
                "{title}-{frame00}.{extension}",
                "source.ase",
                "--save-as",
                "named.png",
            ],
            ["named-00.png", "named-01.png"],
        ),
        (
            vec![
                "-b",
                "--filename-format",
                "{tag}-{tagframe00}.{extension}",
                "source.ase",
                "--save-as",
                "tagged.png",
            ],
            ["Idle-00.png", "Idle-01.png"],
        ),
        (
            vec![
                "-b",
                "--split-layers",
                "source.ase",
                "--save-as",
                "split.png",
            ],
            ["split (Layer 1) 0.png", "split (Layer 1) 1.png"],
        ),
    ] {
        let status = studio().current_dir(dir).args(args).status().unwrap();
        assert!(status.success());
        for filename in expected {
            assert!(dir.join(filename).is_file(), "{filename}");
        }
    }
    for name in ["frame0071.png", "named-02.png", "split (Layer 1)1.png"] {
        assert!(!dir.join(name).exists(), "{name}");
    }
}

#[test]
fn unsupported_legacy_startup_modes_report_their_flag() {
    for (args, diagnostic) in [
        (
            vec!["--palette", "colors.gpl"],
            "--palette startup defaults are unavailable",
        ),
        (
            vec!["--shell"],
            "--shell is unavailable; use --batch --script FILE",
        ),
    ] {
        let output = studio().args(args).output().unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(diagnostic));
    }
}

#[test]
fn sheets_include_trim_padding_tag_and_link_metadata() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fixture(&dir.join("source.ase"));
    let output = studio()
        .current_dir(dir)
        .args([
            "--batch",
            "--layer",
            "Layer 1",
            "--frame-tag",
            "Idle",
            "--list-tags",
            "source.ase",
            "--trim",
            "--border-padding",
            "1",
            "--inner-padding",
            "1",
            "--format",
            "json-array",
            "--sheet",
            "sheet.png",
            "--data",
            "sheet.json",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: Value =
        serde_json::from_slice(&std::fs::read(dir.join("sheet.json")).unwrap()).unwrap();
    assert_eq!(json["frames"][0]["frame"], json["frames"][1]["frame"]);
    assert_eq!(json["frames"][1]["duration"], 125);
    assert_eq!(
        json["frames"][0]["spriteSourceSize"],
        serde_json::json!({ "x": 2, "y": 3, "w": 2, "h": 1 })
    );
    assert_eq!(json["meta"]["frameTags"][0]["name"], "Idle");
    let sheet = Project::open(&dir.join("sheet.png")).unwrap();
    let image = sheet.sprite.render(0, None, false).unwrap();
    assert_eq!(image.pixel(2, 2).unwrap(), [220, 60, 20, 255]);
}

#[test]
fn brand_and_errors_are_visible_from_the_cli() {
    let output = studio().arg("--version").output().unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("Pixelee Studio "));
    let failure = studio()
        .args(["--batch", "--save-as", "missing.png"])
        .output()
        .unwrap();
    assert!(!failure.status.success());
    assert!(String::from_utf8_lossy(&failure.stderr).contains("open a sprite before --save-as"));
}

#[cfg(feature = "scripting")]
#[test]
fn scripts_receive_storage_and_edit_native_sprite_pixels() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fixture(&dir.join("source.ase"));
    std::fs::write(
        dir.join("paint.js"),
        r#"
        app.transaction(() => {
            const image = app.activeImage;
            const rgb = app.pixelColor.rgba(Number(storage.get("red")), 10, 9, 255);
            image.putPixel(0, 0, rgb);
        });
    "#,
    )
    .unwrap();
    let output = studio()
        .current_dir(dir)
        .args([
            "-b",
            "source.ase",
            "--set",
            "red=217",
            "--script",
            "paint.js",
            "--save-as",
            "painted.ase",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result = Project::open(&dir.join("painted.ase")).unwrap();
    let layer = result.sprite.layer_id_at(0).unwrap();
    assert_eq!(
        result.sprite.image(0, layer).unwrap().pixel(0, 0),
        Some([217, 10, 9, 255].as_slice())
    );

    std::fs::write(
        dir.join("failure.js"),
        "app.activeImage.clear(0); throw new Error('stop');",
    )
    .unwrap();
    let output = studio()
        .current_dir(dir)
        .args([
            "-b",
            "source.ase",
            "--script",
            "failure.js",
            "--save-as",
            "failed.ase",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!dir.join("failed.ase").exists());
}

#[cfg(feature = "scripting")]
#[test]
fn batch_scripts_are_granted_what_they_ask_for_and_settle() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let profile = dir.join("profile");
    fixture(&dir.join("source.ase"));
    std::fs::create_dir(dir.join("scripts")).unwrap();
    std::fs::write(dir.join("scripts").join("name.txt"), "From file").unwrap();
    std::fs::write(
        dir.join("scripts").join("rename.js"),
        r#"/// Renames the layer from a file next to the script.
/// permission fs.read
/// permission fs.write
fs.readFile("name.txt").then((name) => {
    setTimeout(() => {
        sprite.layer(0).name = name;
        fs.writeFile("done.txt", "ok");
    }, 5);
});
"#,
    )
    .unwrap();
    let run = || {
        studio()
            .current_dir(dir)
            .env("APPDATA", &profile)
            .env("XDG_CONFIG_HOME", &profile)
            .env("HOME", &profile)
            .args([
                "-b",
                "source.ase",
                "--script",
                "scripts/rename.js",
                "--save-as",
                "renamed.ase",
            ])
            .output()
            .unwrap()
    };
    let output = run();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(
            "Warning: no UI to prompt for permissions; auto-granted fs.read fs.write for "
        ),
        "{stdout}"
    );
    let result = Project::open(&dir.join("renamed.ase")).unwrap();
    assert_eq!(result.sprite.layers()[0].name(), "From file");
    assert_eq!(
        std::fs::read_to_string(dir.join("scripts").join("done.txt")).unwrap(),
        "ok"
    );
    let grants = std::fs::read_dir(&profile)
        .unwrap()
        .flatten()
        .flat_map(|entry| {
            std::fs::read_dir(entry.path())
                .into_iter()
                .flatten()
                .flatten()
        })
        .find(|entry| entry.file_name() == "script_permissions.json")
        .expect("the grants are saved in the profile");
    let saved: Value = serde_json::from_slice(&std::fs::read(grants.path()).unwrap()).unwrap();
    let entry = saved.as_object().unwrap().values().next().unwrap();
    assert_eq!(entry["granted"], serde_json::json!(["fs.read", "fs.write"]));

    // The grant is kept, so a second run needs no warning.
    let output = run();
    assert!(output.status.success());
    assert!(!String::from_utf8_lossy(&output.stdout).contains("auto-granted"));

    // A script that asks for nothing is granted nothing.
    std::fs::write(
        dir.join("scripts").join("sneak.js"),
        r#"const denied = (error) => { sprite.layer(0).name = String(error.message || error); };
try {
    fs.writeFile("sneak.txt", "x").then(() => { sprite.layer(0).name = "wrote"; }, denied);
} catch (error) {
    denied(error);
}
"#,
    )
    .unwrap();
    let output = studio()
        .current_dir(dir)
        .env("APPDATA", &profile)
        .env("XDG_CONFIG_HOME", &profile)
        .env("HOME", &profile)
        .args([
            "-b",
            "source.ase",
            "--script",
            "scripts/sneak.js",
            "--save-as",
            "sneaked.ase",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let result = Project::open(&dir.join("sneaked.ase")).unwrap();
    assert!(
        result.sprite.layers()[0]
            .name()
            .contains("Permission denied: 'fs.write' permission not granted to this script"),
        "{}",
        result.sprite.layers()[0].name()
    );
    assert!(!dir.join("scripts").join("sneak.txt").exists());
}

#[cfg(feature = "extensions")]
#[test]
fn archive_extraction_only_publishes_safe_complete_extensions() {
    use libarchive_oxide::{
        ArchiveWriter,
        libarchive_oxide_core::{ArchivePath, EntryKind, EntryMetadata},
    };

    fn archive(path: &str) -> Vec<u8> {
        let body = b"Pixelee extension fixture";
        let entry = EntryMetadata::builder(
            EntryKind::File,
            ArchivePath::from_bytes(path.as_bytes().to_vec()),
        )
        .size(Some(body.len() as u64))
        .build();
        let mut archive = ArchiveWriter::new(Vec::new());
        archive.start_entry(&entry).unwrap();
        archive.write_data(body).unwrap();
        archive.end_entry().unwrap();
        archive.finish().unwrap()
    }

    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    std::fs::write(
        dir.join("theme.aseprite-extension"),
        archive("theme/skin.xml"),
    )
    .unwrap();
    let output = studio()
        .current_dir(dir)
        .args([
            "--extract-extension",
            "theme.aseprite-extension",
            "extracted",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read(dir.join("extracted/theme/skin.xml")).unwrap(),
        b"Pixelee extension fixture"
    );

    std::fs::write(
        dir.join("invalid.aseprite-extension"),
        archive("../elsewhere"),
    )
    .unwrap();
    let output = studio()
        .current_dir(dir)
        .args([
            "--extract-extension",
            "invalid.aseprite-extension",
            "rejected",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!dir.join("elsewhere").exists());
    assert!(!dir.join("rejected").exists());
}

#[cfg(feature = "extensions")]
#[test]
fn extension_readers_open_zip_and_rar_archives() {
    use libarchive_oxide::{
        ArchiveWriter,
        libarchive_oxide_core::{ArchivePath, EntryKind, EntryMetadata, FormatId, Limits},
    };
    use rar_rs::{ArchiveWriter as RarWriter, EntryWriteOptions};

    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let member = "theme/theme.xml";
    let content = b"<theme/>";

    let meta = EntryMetadata::builder(
        EntryKind::File,
        ArchivePath::from_bytes(member.as_bytes().to_vec()),
    )
    .size(Some(content.len() as u64))
    .build();
    let mut zip =
        ArchiveWriter::with_format_and_limits(Vec::new(), FormatId::Zip, Limits::safe()).unwrap();
    zip.start_entry(&meta).unwrap();
    zip.write_data(content).unwrap();
    zip.end_entry().unwrap();
    std::fs::write(dir.join("zip.aseprite-extension"), zip.finish().unwrap()).unwrap();

    let mut rar = RarWriter::create(dir.join("rar.aseprite-extension")).unwrap();
    rar.add_bytes(member, content, EntryWriteOptions::new())
        .unwrap();
    rar.finish().unwrap();

    for kind in ["zip", "rar"] {
        let output = studio()
            .current_dir(dir)
            .args([
                "--extract-extension",
                &format!("{kind}.aseprite-extension"),
                kind,
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(std::fs::read(dir.join(kind).join(member)).unwrap(), content);
    }

    #[cfg(feature = "extensions-7z")]
    {
        use libarchive_oxide::SeekArchiveWriter;
        use std::io::Cursor;

        let mut sevenzip = SeekArchiveWriter::with_format(
            Cursor::new(Vec::new()),
            FormatId::SevenZip,
            Limits::safe(),
        )
        .unwrap();
        sevenzip.start_entry(&meta).unwrap();
        sevenzip.write_data(content).unwrap();
        sevenzip.end_entry().unwrap();
        std::fs::write(
            dir.join("7z.aseprite-extension"),
            sevenzip.finish().unwrap().into_inner(),
        )
        .unwrap();
        let output = studio()
            .current_dir(dir)
            .args(["--extract-extension", "7z.aseprite-extension", "7z"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(std::fs::read(dir.join("7z").join(member)).unwrap(), content);
    }
}

#[test]
fn batch_save_without_edits_preserves_the_original_ase_bytes() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let source = include_bytes!("../../../data/splash.ase");
    std::fs::write(dir.join("source.ase"), source).unwrap();
    let output = studio()
        .current_dir(dir)
        .args(["-b", "source.ase", "--save-as", "copy.ase"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read(dir.join("copy.ase")).unwrap(), source);
}

#[test]
fn cli_save_as_uses_registry_sequence_capabilities_and_rejects_unsupported_alpha() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fixture(&dir.join("source.ase"));

    let sequence = studio()
        .current_dir(dir)
        .args(["-b", "source.ase", "--save-as", "frame.qoi"])
        .output()
        .unwrap();
    assert!(
        sequence.status.success(),
        "{}",
        String::from_utf8_lossy(&sequence.stderr)
    );
    assert!(dir.join("frame1.qoi").exists());
    assert!(dir.join("frame2.qoi").exists());
    assert!(!dir.join("frame.qoi").exists());

    let animated = studio()
        .current_dir(dir)
        .args(["-b", "source.ase", "--save-as", "anim.gif"])
        .output()
        .unwrap();
    assert!(
        animated.status.success(),
        "{}",
        String::from_utf8_lossy(&animated.stderr)
    );
    assert!(dir.join("anim.gif").exists());
    assert!(!dir.join("anim1.gif").exists());

    let unsupported = studio()
        .current_dir(dir)
        .args(["-b", "source.ase", "--save-as", "alpha.jpg"])
        .output()
        .unwrap();
    assert!(!unsupported.status.success());
    assert!(!dir.join("alpha1.jpg").exists());
    assert!(!dir.join("alpha.jpg").exists());
}

#[test]
fn cli_content_import_keeps_known_extensions_strict() {
    let temp = tempfile::tempdir().unwrap();
    let png = include_bytes!("../../../data/splash.png");
    let expected = Project::from_bytes("png", png.to_vec())
        .unwrap()
        .sprite
        .render(0, None, false)
        .unwrap();
    for (name, bytes, accepted) in [
        ("sprite", png.as_slice(), true),
        ("sprite.other", png.as_slice(), true),
        ("sprite.ase", png.as_slice(), false),
        ("bad", b"not a sprite".as_slice(), false),
    ] {
        let input = temp.path().join(name);
        let output = temp.path().join(format!("{name}-out.png"));
        std::fs::write(&input, bytes).unwrap();
        let result = studio()
            .args(["--batch"])
            .arg(&input)
            .arg("--save-as")
            .arg(&output)
            .output()
            .unwrap();
        assert_eq!(
            result.status.success(),
            accepted,
            "{}: {}",
            name,
            String::from_utf8_lossy(&result.stderr)
        );
        if accepted {
            let actual = Project::open(&output)
                .unwrap()
                .sprite
                .render(0, None, false)
                .unwrap();
            assert_eq!(actual, expected);
        } else {
            assert!(!output.exists());
        }
    }
}

#[test]
fn sheet_json_includes_user_properties() {
    let dir = tempfile::tempdir().unwrap();
    let mut sprite = Sprite::from_image(Image::blank(4, 4, Depth::Rgba, 0).unwrap()).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();

    let mut layer_ud = pixelee_core::UserData::new(Some("layer-note".into()), Some([1, 2, 3, 255]));
    layer_ud
        .set_user_property("solid", pixelee_core::PropertyValue::Bool(true))
        .unwrap();
    layer_ud
        .set_user_property("scale", pixelee_core::PropertyValue::Fixed(0x0001_8000))
        .unwrap();
    layer_ud
        .set_user_property(
            "origin",
            pixelee_core::PropertyValue::Point(pixelee_core::PropertyPoint { x: -2, y: 5 }),
        )
        .unwrap();
    layer_ud
        .set_user_property(
            "bounds",
            pixelee_core::PropertyValue::Rect(pixelee_core::PropertyRect {
                x: 1,
                y: 2,
                w: 3,
                h: 4,
            }),
        )
        .unwrap();
    layer_ud
        .set_user_property(
            "uuid",
            pixelee_core::PropertyValue::Uuid([
                0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
                0xee, 0xff,
            ]),
        )
        .unwrap();
    let mut ext_map = pixelee_core::PropertyMap::new();
    ext_map.insert("id".into(), pixelee_core::PropertyValue::I32(7));
    let mut nested = pixelee_core::PropertyMap::new();
    nested.insert(
        "size".into(),
        pixelee_core::PropertyValue::Size(pixelee_core::PropertySize { w: 8, h: 16 }),
    );
    ext_map.insert("nested".into(), pixelee_core::PropertyValue::Map(nested));
    layer_ud.set_property_map(1, ext_map).unwrap();
    sprite
        .edit_layer(layer, |info| info.set_user_data(layer_ud))
        .unwrap();

    let mut cel_ud = pixelee_core::UserData::default();
    cel_ud
        .set_user_property("damage", pixelee_core::PropertyValue::I16(15))
        .unwrap();
    cel_ud
        .set_user_property(
            "tags",
            pixelee_core::PropertyValue::Vector(vec![
                pixelee_core::PropertyValue::String("hit".into()),
                pixelee_core::PropertyValue::U64(99),
            ]),
        )
        .unwrap();
    sprite.set_cel_user_data(0, layer, cel_ud).unwrap();

    let mut tag = Tag::new("Attack", 0, 0, TagDirection::Forward, 0, [10, 20, 30]).unwrap();
    let mut tag_ud = pixelee_core::UserData::with_color([200, 100, 50, 255]);
    tag_ud
        .set_user_property("combo", pixelee_core::PropertyValue::U8(3))
        .unwrap();
    tag.set_user_data(tag_ud);
    sprite.add_tag(tag).unwrap();

    let src = dir.path().join("props.ase");
    Project::new(sprite).save(&src).unwrap();

    for format in ["json-hash", "json-array"] {
        let data_path = dir.path().join(format!("sheet-{format}.json"));
        let sheet_path = dir.path().join(format!("sheet-{format}.png"));
        let output = studio()
            .current_dir(dir.path())
            .args([
                "-b",
                src.to_str().unwrap(),
                "--format",
                format,
                "--sheet",
                sheet_path.to_str().unwrap(),
                "--data",
                data_path.to_str().unwrap(),
                "--list-layers",
                "--list-tags",
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let json: Value = serde_json::from_slice(&std::fs::read(&data_path).unwrap()).unwrap();
        assert_eq!(json["meta"]["layers"][0]["data"], "layer-note");
        assert_eq!(json["meta"]["layers"][0]["color"], "#010203ff");
        assert_eq!(json["meta"]["layers"][0]["properties"]["solid"], true);
        assert_eq!(json["meta"]["layers"][0]["properties"]["scale"], 1.5);
        assert_eq!(
            json["meta"]["layers"][0]["properties"]["origin"],
            serde_json::json!({ "x": -2, "y": 5 })
        );
        assert_eq!(
            json["meta"]["layers"][0]["properties"]["bounds"],
            serde_json::json!({ "x": 1, "y": 2, "w": 3, "h": 4 })
        );
        assert_eq!(
            json["meta"]["layers"][0]["properties"]["uuid"],
            "00112233-4455-6677-8899-aabbccddeeff"
        );
        assert_eq!(json["meta"]["layers"][0]["properties"]["1"]["id"], 7);
        assert_eq!(
            json["meta"]["layers"][0]["properties"]["1"]["nested"]["size"],
            serde_json::json!({ "w": 8, "h": 16 })
        );
        assert_eq!(
            json["meta"]["layers"][0]["cels"][0]["properties"]["damage"],
            15
        );
        assert_eq!(
            json["meta"]["layers"][0]["cels"][0]["properties"]["tags"],
            serde_json::json!(["hit", 99])
        );
        assert_eq!(json["meta"]["frameTags"][0]["color"], "#c86432ff");
        assert_eq!(json["meta"]["frameTags"][0]["properties"]["combo"], 3);
    }
}

#[test]
fn state_json_headless_cli_output() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("scene.ase");
    let out_file = dir.path().join("state.json");
    let out_inline = dir.path().join("state_inline.json");

    let mut sprite = Sprite::empty(10, 6, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.append_frame(150).unwrap();
    sprite
        .add_tag(Tag::new("Second", 1, 1, TagDirection::Forward, 0, [0; 3]).unwrap())
        .unwrap();
    let bg = sprite.add_layer(Layer::image("BG"), 0).unwrap();
    let fg = sprite.add_layer(Layer::image("FG"), 0).unwrap();
    let mut cel = Cel::image(Image::blank(4, 3, Depth::Rgba, 0).unwrap());
    cel.x = 2;
    cel.y = 1;
    sprite.set_cel(0, bg, cel).unwrap();
    sprite
        .set_cel(
            1,
            fg,
            Cel::image(Image::blank(2, 2, Depth::Rgba, 0).unwrap()),
        )
        .unwrap();
    Project::new(sprite).save(&input).unwrap();

    // 1. No open document: sprite is null and layers is empty on stdout.
    let empty_out = studio().args(["-b", "--state-json"]).output().unwrap();
    assert!(
        empty_out.status.success(),
        "{}",
        String::from_utf8_lossy(&empty_out.stderr)
    );
    let empty_json: Value = serde_json::from_slice(&empty_out.stdout).unwrap();
    assert_eq!(empty_json["version"], 1);
    assert_eq!(empty_json["uiAvailable"], false);
    assert!(empty_json["sprite"].is_null());
    assert_eq!(empty_json["layers"], serde_json::json!([]));

    // 2. Open sprite with stdout output.
    let stdout_run = studio()
        .args([
            "-b",
            "--layer",
            "FG",
            "--frame-range",
            "1,1",
            input.to_str().unwrap(),
            "--state-json",
        ])
        .output()
        .unwrap();
    assert!(
        stdout_run.status.success(),
        "{}",
        String::from_utf8_lossy(&stdout_run.stderr)
    );
    let stdout_json: Value = serde_json::from_slice(&stdout_run.stdout).unwrap();
    assert_eq!(stdout_json["version"], 1);
    assert_eq!(stdout_json["uiAvailable"], false);
    assert_eq!(stdout_json["sprite"]["width"], 10);
    assert_eq!(stdout_json["sprite"]["height"], 6);
    assert_eq!(stdout_json["sprite"]["frames"], 2);
    assert_eq!(stdout_json["sprite"]["frame"], 1);
    assert_eq!(stdout_json["activeLayer"], "FG");
    assert_eq!(stdout_json["layers"][0]["hasCel"], false);
    assert_eq!(stdout_json["layers"][1]["active"], true);
    assert_eq!(
        stdout_json["layers"][1]["cel"],
        serde_json::json!([0, 0, 2, 2])
    );

    // 3. Same JSON written to file via --state-out and via --state-json=FILE.
    let file_run = studio()
        .args([
            "-b",
            "--layer",
            "FG",
            "--frame-range",
            "1,1",
            input.to_str().unwrap(),
            "--state-out",
            out_file.to_str().unwrap(),
            "--state-json",
        ])
        .output()
        .unwrap();
    assert!(
        file_run.status.success(),
        "{}",
        String::from_utf8_lossy(&file_run.stderr)
    );
    assert!(file_run.stdout.is_empty());
    let file_json: Value = serde_json::from_slice(&std::fs::read(&out_file).unwrap()).unwrap();
    assert_eq!(file_json, stdout_json);

    let inline_flag = format!("--state-json={}", out_inline.display());
    let inline_run = studio()
        .args([
            "-b",
            "--layer",
            "FG",
            "--frame-range",
            "1,1",
            input.to_str().unwrap(),
            &inline_flag,
        ])
        .output()
        .unwrap();
    assert!(
        inline_run.status.success(),
        "{}",
        String::from_utf8_lossy(&inline_run.stderr)
    );
    assert!(inline_run.stdout.is_empty());
    let inline_json: Value = serde_json::from_slice(&std::fs::read(&out_inline).unwrap()).unwrap();
    assert_eq!(inline_json, stdout_json);

    // 4. --frame-tag selects the tag's starting frame, and empty --state-out= / bad range fail cleanly.
    let tag_run = studio()
        .args([
            "-b",
            "--layer",
            "FG",
            "--frame-tag",
            "Second",
            input.to_str().unwrap(),
            "--state-json",
        ])
        .output()
        .unwrap();
    assert!(
        tag_run.status.success(),
        "{}",
        String::from_utf8_lossy(&tag_run.stderr)
    );
    let tag_json: Value = serde_json::from_slice(&tag_run.stdout).unwrap();
    assert_eq!(tag_json, stdout_json);

    let empty_out_flag = studio()
        .args(["-b", "--state-out=", "--state-json"])
        .output()
        .unwrap();
    assert!(!empty_out_flag.status.success());

    let bad_range = studio()
        .args([
            "-b",
            "--frame-range",
            "0,9",
            input.to_str().unwrap(),
            "--state-json",
        ])
        .output()
        .unwrap();
    assert!(!bad_range.status.success());
}
