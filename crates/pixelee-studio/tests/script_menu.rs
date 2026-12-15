// SPDX-License-Identifier: GPL-2.0-only

//! Boot-time scripts (A15) through the command line: batch runs scan the
//! user's and the bundled scripts folders and raise `app_boot` first, so the
//! formats those scripts register are ready for the batch.

#![cfg(feature = "scripting")]

use pixelee_codecs::Project;
use pixelee_core::{Depth, Image, Sprite};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The studio at `exe`, with a profile of its own in `dir`.
fn studio(exe: &Path, dir: &Path, args: &[&str]) -> Output {
    Command::new(exe)
        .current_dir(dir)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env("APPDATA", dir)
        .env("XDG_CONFIG_HOME", dir)
        .env("HOME", dir)
        .args(args)
        .output()
        .unwrap()
}

fn built() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_pixelee-studio"))
}

/// The user's scripts folder in the profile `dir` stands for.
fn user_scripts(dir: &Path) -> PathBuf {
    let profile = if cfg!(target_os = "windows") {
        dir.join("Pixelee Studio")
    } else if cfg!(target_os = "macos") {
        dir.join("Library/Application Support/Pixelee Studio")
    } else {
        dir.join("pixelee-studio")
    };
    profile.join("scripts")
}

fn succeeded(output: &Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
}

fn source(dir: &Path) {
    let image = Image::from_bytes(2, 1, Depth::Rgba, vec![255, 0, 0, 255, 0, 128, 255, 128]);
    let sprite = Sprite::from_image(image.unwrap()).unwrap();
    Project::new(sprite).save(&dir.join("source.ase")).unwrap();
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn batch_runs_raise_app_boot_for_listening_user_scripts_first() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    source(dir);
    let scripts = user_scripts(dir);
    write(
        &scripts.join("formats").join("boot.js"),
        r#"///listen app_boot
///permission fs.write
console.log("loaded");
file.registerFormat({name: "Boot", extensions: "tstboot", save: true});
setEventHandler((name, id, path, frames) => {
  if (name === "app_boot") console.log("booted");
  if (name === "format_save") file.onSave(id, new Uint8Array([frames.length, frames[0].width]));
});"#,
    );
    write(&scripts.join("idle.js"), r#"console.log("idle ran");"#);

    let stdout = succeeded(&studio(
        &built(),
        dir,
        &["-b", "source.ase", "--save-as", "out.tstboot"],
    ));
    assert_eq!(std::fs::read(dir.join("out.tstboot")).unwrap(), [1, 2]);
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(
        lines[0]
            .starts_with("Warning: no UI to prompt for permissions; auto-granted fs.write for "),
        "{stdout}"
    );
    assert_eq!(lines[1..], ["loaded", "booted"], "{stdout}");

    // The grant is kept, and scripts without listen lines never run.
    let stdout = succeeded(&studio(
        &built(),
        dir,
        &["-b", "source.ase", "--save-as", "again.tstboot"],
    ));
    assert_eq!(stdout.lines().collect::<Vec<_>>(), ["loaded", "booted"]);
    assert!(dir.join("again.tstboot").is_file());
}

#[test]
fn bundled_formats_beside_the_executable_register_at_startup() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    source(dir);
    let bin = dir.join("bin");
    let exe = bin.join(built().file_name().unwrap());
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::copy(built(), &exe).unwrap();
    let formats = bin.join("data/scripts/formats");
    std::fs::create_dir_all(&formats).unwrap();
    let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/scripts/formats/ppm.js");
    std::fs::copy(bundled, formats.join("ppm.js")).unwrap();

    succeeded(&studio(
        &exe,
        dir,
        &["-b", "source.ase", "--save-as", "out.ppm"],
    ));
    assert_eq!(
        std::fs::read(dir.join("out.ppm")).unwrap(),
        b"P6\n2 1\n255\n\xff\x00\x00\x00\x80\xff"
    );
    assert!(
        !user_scripts(dir).exists(),
        "batch runs do not create the user scripts folder"
    );
    // Without the bundled folder the extension is unknown.
    let output = studio(
        &built(),
        dir,
        &["-b", "source.ase", "--save-as", "plain.ppm"],
    );
    assert!(!output.status.success());
}
