// SPDX-License-Identifier: GPL-2.0-only

//! Studio frontend entry points and the shared editor API.

#![forbid(unsafe_code)]

pub use pixelee_editor::{Edit, Region, Session};

pub mod atlas;
mod batch;
#[cfg(feature = "extensions")]
mod extensions;
#[cfg(feature = "scripting")]
mod scripting;
#[cfg(feature = "desktop")]
mod uitest;

use std::ffi::OsString;
use std::path::PathBuf;

pub use pixelee_ui::{APP_ID, NAME};
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn run(args: Vec<OsString>) -> Result<()> {
    if args.first().is_some_and(|arg| arg == "--extract-extension") {
        return extract_extension(args);
    }
    let arguments = batch::parse(args)?;
    let result = match arguments {
        batch::Invocation::Help => {
            print!("{}", batch::HELP);
            Ok(())
        }
        batch::Invocation::Version => {
            println!("{NAME} {VERSION}");
            Ok(())
        }
        batch::Invocation::Batch(actions) => batch::run(actions),
        batch::Invocation::Thumbnail(input, output, size) => {
            batch::thumbnail(&input, &output, size)
        }
        batch::Invocation::Editor(files) => launch(files),
    };
    // Scripts that are still loaded are dropped and a running one is
    // cancelled before the process ends.
    #[cfg(feature = "scripting")]
    scripting::thread::shut_down();
    result
}

#[cfg(feature = "desktop")]
fn launch(files: Vec<PathBuf>) -> Result<()> {
    #[cfg(feature = "scripting")]
    let runner = Some(scripting::runner());
    #[cfg(not(feature = "scripting"))]
    let runner = None;
    let hook = uitest::from_env()?.map(|server| Box::new(server) as Box<dyn pixelee_ui::FrameHook>);
    pixelee_ui::run_with_hook(files, runner, Some(run_sheet), hook)
}

#[cfg(feature = "desktop")]
fn run_sheet(
    doc: &mut pixelee_editor::Document,
    operation: pixelee_ui::SheetOperation,
) -> Result<Option<Edit>> {
    use pixelee_ui::{SheetLayout, SheetOperation};
    match operation {
        SheetOperation::Import(settings) => {
            let layout = match settings.layout {
                SheetLayout::Rows | SheetLayout::Packed => atlas::GridLayout::Rows,
                SheetLayout::Columns => atlas::GridLayout::Columns,
                SheetLayout::Horizontal => atlas::GridLayout::Horizontal,
                SheetLayout::Vertical => atlas::GridLayout::Vertical,
            };
            let frame = doc.frame();
            let edit = atlas::import_grid(
                doc.session_mut(),
                atlas::GridImport {
                    frame,
                    tile: settings.tile,
                    layout,
                    partial_tiles: settings.partial,
                },
            )?;
            if edit.is_some() {
                doc.set_frame(0);
                if let Some(layer) = doc.sprite().layer_id_at(0) {
                    doc.set_layer(layer);
                }
            }
            Ok(edit)
        }
        SheetOperation::Export(path, settings) => {
            let layout = match settings.layout {
                SheetLayout::Rows => atlas::Layout::Rows,
                SheetLayout::Columns => atlas::Layout::Columns,
                SheetLayout::Horizontal => atlas::Layout::Horizontal,
                SheetLayout::Vertical => atlas::Layout::Vertical,
                SheetLayout::Packed => atlas::Layout::Packed,
            };
            let sprite = doc.sprite();
            let input = atlas::Input {
                path: std::path::Path::new("sprite.ase"),
                sprite,
                layer: None,
                frames: (0, (sprite.frames().len() - 1) as u16),
                tag: None,
                slice: None,
            };
            let options = atlas::Options {
                data: settings.metadata.then(|| path.with_extension("json")),
                image: Some(path),
                layout,
                trim: settings.trim,
                shape: settings.spacing,
                ..atlas::Options::default()
            };
            atlas::export(&[input], &options)?;
            Ok(None)
        }
    }
}

#[cfg(not(feature = "desktop"))]
fn launch(_files: Vec<PathBuf>) -> Result<()> {
    Err("the desktop editor requires a build with --features desktop; use --batch for headless commands".into())
}

#[cfg(feature = "extensions")]
fn extract_extension(args: Vec<OsString>) -> Result<()> {
    let [_, archive, output]: [OsString; 3] = args
        .try_into()
        .map_err(|_| "--extract-extension requires an archive and a new directory")?;
    extensions::extract(
        std::path::Path::new(&archive),
        std::path::Path::new(&output),
    )
}

#[cfg(not(feature = "extensions"))]
fn extract_extension(_args: Vec<OsString>) -> Result<()> {
    Err("--extract-extension requires a build with --features extensions".into())
}

#[cfg(all(test, feature = "desktop"))]
#[test]
fn desktop_sheet_host_imports_and_exports_with_metadata() {
    use pixelee_core::{Depth, Image, Rect, Sprite};
    use pixelee_ui::{SheetLayout, SheetOperation, SheetSettings};

    let mut source = Image::blank(4, 2, Depth::Rgba, 0).unwrap();
    source.set_pixel(0, 0, &[220, 10, 20, 255]);
    source.set_pixel(2, 0, &[20, 220, 10, 255]);
    let original = Sprite::from_image(source).unwrap();
    let mut doc = pixelee_editor::Document::new(pixelee_codecs::Project::new(original.clone()));
    let settings = SheetSettings {
        tile: Rect {
            x: 0,
            y: 0,
            w: 2,
            h: 2,
        },
        layout: SheetLayout::Horizontal,
        partial: false,
        trim: false,
        metadata: true,
        spacing: 0,
    };
    assert!(
        run_sheet(&mut doc, SheetOperation::Import(settings))
            .unwrap()
            .is_some()
    );
    assert_eq!(doc.sprite().frames().len(), 2);
    let out = tempfile::tempdir().unwrap();
    let png = out.path().join("sheet.png");
    assert!(
        run_sheet(&mut doc, SheetOperation::Export(png.clone(), settings))
            .unwrap()
            .is_none()
    );
    let exported = pixelee_codecs::Project::open(&png).unwrap();
    assert_eq!(
        exported.sprite.render(0, None, false).unwrap(),
        original.render(0, None, false).unwrap()
    );
    let metadata: serde_json::Value =
        serde_json::from_slice(&std::fs::read(png.with_extension("json")).unwrap()).unwrap();
    assert_eq!(metadata["frames"].as_object().unwrap().len(), 2);
    doc.undo().unwrap();
    assert_eq!(doc.sprite(), &original);
}
