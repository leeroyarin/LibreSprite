// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{Cel, CelData, Depth, Image, Sprite, Tag, TagDirection};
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
