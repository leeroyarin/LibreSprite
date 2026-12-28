// SPDX-License-Identifier: GPL-2.0-only

pub mod formats;
pub mod grants;
pub mod native;
pub mod scripts;
pub(crate) mod thread;
mod tools;

use crate::Result;
use grants::Grants;
use pixelee_codecs::Project;
use pixelee_core::{SmartObject, Sprite};
use pixelee_editor::commands::smart_object::{SmartTransform, TransformFields, TransformScope};
use pixelee_editor::easymetric::SurfaceEnv;
use pixelee_editor::smart_object::{
    LinkStatus, NativeFiles, SourceCache, SourceFiles, Sources, link_status, resolve_source_path,
};
use pixelee_editor::tools::Brush;
use pixelee_editor::{Document, Edit};
use pixelee_scripting::{
    Access, EditHost, LoadedSource, RangeEdit, RangeRequest, SourceLink, SurfaceOutcome,
    SurfaceRequest,
};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, mpsc};

/// The largest script file a run reads.
const MAX_SCRIPT_BYTES: u64 = 1024 * 1024;

/// The stack of the thread a script runs on: the JavaScript engine needs
/// more than a main thread has on some systems.
const SCRIPT_STACK: usize = 16 * 1024 * 1024;

/// Reads a script file, one byte past the limit so the runtime can refuse
/// it.
fn read_script(path: &Path) -> Result<Vec<u8>> {
    let mut source = Vec::new();
    File::open(path)?
        .take(MAX_SCRIPT_BYTES + 1)
        .read_to_end(&mut source)?;
    Ok(source)
}

/// Runs the script at `path` on `document` as one undo step. Without a
/// window to ask in, the permissions the script asks for are granted, as
/// LibreSprite does.
pub fn run(
    path: &Path,
    filename: Option<&Path>,
    document: Option<&mut Document>,
    headless: bool,
    storage: BTreeMap<String, String>,
) -> Result<Option<Edit>> {
    let source = read_script(path)?;
    let script = grants::canonical(path);
    let mut grants = Grants::load(pixelee_ui::user_dir::profile_dir().as_deref());
    let requested = pixelee_scripting::requested(&source);
    let granted = if headless {
        let (granted, warning) = grants::ensure_headless(&mut grants, &script, &requested);
        if let Some(warning) = warning {
            println!("{warning}");
        }
        granted
    } else {
        grants.granted(&script)
    };
    let mut job = Job::new(
        source,
        path.display().to_string(),
        filename,
        document.as_deref(),
        headless,
        storage,
    );
    job.access = Access::Granted(granted);
    job.script = Some(script);
    job.apply(document)
}

/// Runs script `source`, named `name` in errors, on `document` as one undo
/// step, with every host capability: for scripts the user types in, as
/// LibreSprite's console does. `console` receives each console line instead
/// of standard output.
#[cfg(feature = "desktop")]
pub fn run_source(
    source: &[u8],
    name: &str,
    filename: Option<&Path>,
    document: Option<&mut Document>,
    headless: bool,
    storage: BTreeMap<String, String>,
    console: Option<Console>,
) -> Result<Option<Edit>> {
    let mut job = Job::new(
        source.to_vec(),
        name.to_string(),
        filename,
        document.as_deref(),
        headless,
        storage,
    );
    job.access = Access::Unrestricted;
    job.console = console;
    job.apply(document)
}

/// Receives each console line, on the script's thread.
pub type Console = Box<dyn FnMut(&str) + Send>;

/// One script run with everything it needs, for the scripting thread.
pub struct Job {
    source: Vec<u8>,
    /// What errors name the script by.
    name: String,
    target: thread::Target,
    headless: bool,
    storage: BTreeMap<String, String>,
    /// What the script may do; nothing beyond the document by default.
    pub access: Access,
    /// The script file, against whose folder relative paths resolve. A run
    /// with one keeps the script's environment for later events.
    pub script: Option<PathBuf>,
    /// Set from another thread to stop the run.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Receives each console line instead of standard output.
    pub console: Option<Console>,
}

impl Job {
    /// A run of `source` on a copy of `document`'s state.
    pub fn new(
        source: Vec<u8>,
        name: String,
        filename: Option<&Path>,
        document: Option<&Document>,
        headless: bool,
        storage: BTreeMap<String, String>,
    ) -> Self {
        Self {
            source,
            name,
            target: thread::Target::of(document, filename, headless),
            headless,
            storage,
            access: Access::default(),
            script: None,
            cancel: None,
            console: None,
        }
    }

    /// Queues the run on the scripting thread; the outcome arrives on the
    /// returned receiver.
    pub(crate) fn send(self) -> mpsc::Receiver<thread::Outcome> {
        let name = self.name.clone();
        let run = thread::Run {
            source: self.source,
            name: self.name,
            script: self.script,
            access: self.access,
            headless: self.headless,
            storage: self.storage,
            console: self.console,
            target: self.target,
            cancel: self.cancel.unwrap_or_default(),
        };
        thread::with_shared(|scripts| scripts.run(run)).unwrap_or_else(|error| {
            let (sender, outcome) = mpsc::channel();
            let _ = sender.send(Err(format!("{name}: {error}")));
            outcome
        })
    }

    /// Runs the script to its end and returns the sprite it left, when it
    /// changed one.
    pub fn run(self) -> std::result::Result<Option<Sprite>, String> {
        let name = self.name.clone();
        self.send()
            .recv()
            .unwrap_or_else(|_| Err(format!("{name}: the script stopped unexpectedly")))
            .map(|edit| edit.map(|edit| edit.sprite))
    }

    /// Runs the script to its end and puts its sprite in `document`.
    fn apply(self, document: Option<&mut Document>) -> Result<Option<Edit>> {
        match (document, self.run()?) {
            (Some(document), Some(sprite)) => Ok(document.replace_sprite(sprite)?),
            _ => Ok(None),
        }
    }
}

#[cfg(feature = "desktop")]
pub fn missing_permissions(path: &Path) -> Result<pixelee_scripting::Permissions> {
    let requested = pixelee_scripting::requested(&read_script(path)?);
    let grants = Grants::load(pixelee_ui::user_dir::profile_dir().as_deref());
    let granted = grants.granted(&grants::canonical(path));
    Ok(requested.difference(&granted).copied().collect())
}

#[cfg(feature = "desktop")]
mod desktop;
#[cfg(feature = "desktop")]
pub use desktop::runner;

/// Runs a script's range edits with the editor's range commands, on a
/// scratch document holding the script's sprite.
struct StudioEdits {
    cache: SourceCache,
    /// The folder of the document's file, where Smart Object sources resolve.
    folder: Option<PathBuf>,
}

impl EditHost for StudioEdits {
    fn surface_action(
        &mut self,
        request: SurfaceRequest<'_>,
    ) -> std::result::Result<Option<SurfaceOutcome>, String> {
        let SurfaceRequest {
            sprite,
            params,
            frame,
            layer,
            filename,
            ui_available,
        } = request;
        // The actions take the active frame and layer from `env`.
        let mut document = Document::new(Project::new(sprite.clone()));
        let start = std::time::Instant::now();
        let clock = || start.elapsed().as_secs_f64() * 1000.0;
        let temp = std::env::temp_dir();
        let ticks = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let env = SurfaceEnv {
            frame,
            layer,
            filename,
            ui_available,
            sources: Some(Sources {
                cache: &mut self.cache,
                files: &NativeFiles,
                host_folder: self.folder.as_deref(),
            }),
            temp: Some((&temp, ticks)),
            clock: &clock,
        };
        let Some(reply) = document
            .run_surface_action(params, env)
            .map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        // The studio panels that act on focus and pop-out requests are S13 and S15.
        Ok(Some(SurfaceOutcome {
            sprite: (document.sprite() != sprite).then(|| document.sprite().clone()),
            json: reply.json,
            print: reply.print,
            files: reply.files,
        }))
    }

    fn edit_range(
        &mut self,
        request: RangeRequest<'_>,
    ) -> std::result::Result<Option<Sprite>, String> {
        let RangeRequest {
            sprite,
            range,
            layer,
            frame,
            edit,
        } = request;
        let mut document = Document::new(Project::new(sprite.clone()));
        if let Some(layer) = layer {
            document.set_layer(layer);
        }
        document.set_frame(frame);
        let sources = Sources {
            cache: &mut self.cache,
            files: &NativeFiles,
            host_folder: self.folder.as_deref(),
        };
        // A zero turn or a unit scale changes nothing, as a handle drag
        // that ends where it began.
        if matches!(edit, &RangeEdit::Rotate(d) if d == 0.0)
            || matches!(edit, &RangeEdit::Scale(r) if r == 1.0)
        {
            return Ok(None);
        }
        let smart = |change| (TransformScope::Range(range), change);
        let session = document.session_mut();
        let result = match edit {
            &RangeEdit::Move { dx, dy } => session
                .move_range(range, layer, frame, dx, dy, None)
                .map(drop),
            &RangeEdit::Cut { background } => session.cut_range(range, background).map(drop),
            &RangeEdit::Clear { background } => session.clear_range(range, background).map(drop),
            &RangeEdit::Fill(color) => session.fill_range(range, color).map(drop),
            &RangeEdit::Stroke(color) => session.stroke_range(range, color).map(drop),
            &RangeEdit::Shift { dx, dy } => session.shift_range(range, dx, dy).map(drop),
            &RangeEdit::Flip { flip, background } => session
                .flip_range_with_sources(range, flip, background, sources)
                .map(drop),
            &RangeEdit::Rotate(degrees) => session
                .rotate_range_with_sources(range, degrees, sources)
                .map(drop),
            &RangeEdit::Scale(ratio) => {
                let (scope, change) = smart(SmartTransform::Scale(ratio));
                session
                    .transform_smart_objects(scope, change, sources)
                    .map(drop)
            }
            RangeEdit::Transform(fields) => {
                let (scope, change) = smart(SmartTransform::Fields(TransformFields {
                    reset: fields.reset,
                    angle: fields.angle,
                    scale_x: fields.scale_x,
                    scale_y: fields.scale_y,
                    flip_h: fields.flip_h,
                    flip_v: fields.flip_v,
                }));
                session
                    .transform_smart_objects(scope, change, sources)
                    .map(drop)
            }
            RangeEdit::Paint { points, color } => {
                document.set_range(Some(range.clone()));
                paint(&mut document, points, *color)
            }
        };
        result.map_err(|error| error.to_string())?;
        Ok((document.session().revision() > 0).then(|| document.sprite().clone()))
    }

    fn smart_source(&mut self, object: &SmartObject) -> std::result::Result<LoadedSource, String> {
        let path = resolve_source_path(object, self.folder.as_deref(), &NativeFiles);
        self.cache
            .source(&path, &NativeFiles)
            .map_err(|error| error.to_string())
    }

    fn reload_smart_source(
        &mut self,
        object: &SmartObject,
    ) -> std::result::Result<LoadedSource, String> {
        let path = resolve_source_path(object, self.folder.as_deref(), &NativeFiles);
        self.cache
            .reload(&path, &NativeFiles)
            .map_err(|error| error.to_string())
    }

    fn smart_link(&mut self, object: &SmartObject) -> Option<SourceLink> {
        Some(
            match link_status(object, self.folder.as_deref(), &NativeFiles) {
                LinkStatus::Linked => SourceLink::Linked,
                LinkStatus::Outdated => SourceLink::Outdated,
                LinkStatus::Missing => SourceLink::Missing,
                LinkStatus::Broken => SourceLink::Broken,
            },
        )
    }

    fn same_file(&mut self, first: &str, second: &str) -> bool {
        grants::canonical(Path::new(first)) == grants::canonical(Path::new(second))
    }

    fn resolve_link_path(&mut self, path: &str) -> String {
        let canonical = grants::canonical(Path::new(path));
        if NativeFiles
            .info(&canonical)
            .is_some_and(|info| info.is_file)
        {
            canonical.display().to_string()
        } else {
            path.to_owned()
        }
    }
}

/// A pencil stroke through `points`, replayed by the document on its range.
fn paint(
    document: &mut Document,
    points: &[(u16, u16)],
    color: pixelee_core::Rgba,
) -> pixelee_codecs::Result<()> {
    let mut pencil = Brush::pencil();
    let (first, rest) = points.split_first().expect("a stroke has a point");
    document.press(&mut pencil, *first, color)?;
    for &point in rest {
        document.drag(&mut pencil, point, color)?;
    }
    document.release(&mut pencil, color)?;
    Ok(())
}

#[cfg(test)]
mod range_e2e;
#[cfg(test)]
mod residency;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VERSION;
    use pixelee_codecs::Project;
    use pixelee_core::{Depth, Image, Sprite};
    use std::fs;

    #[test]
    fn scripts_commit_once_and_failed_scripts_leave_the_session_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("edit.js");
        let image = Image::blank(4, 4, Depth::Rgba, 0).unwrap();
        let original = Sprite::from_image(image).unwrap();
        let mut document = Document::new(Project::new(original.clone()));

        fs::write(
            &path,
            r#"
            const image = app.activeImage;
            const color = app.pixelColor.rgba(211, 10, 9, 255);
            image.putPixel(0, 0, color);
            image.putPixel(1, 0, image.getPixel(0, 0));
            "#,
        )
        .unwrap();
        let edit = run(&path, None, Some(&mut document), true, BTreeMap::new())
            .unwrap()
            .unwrap();
        assert_eq!(edit.revision, 1);
        let image = document
            .sprite()
            .image(0, document.layer().unwrap())
            .unwrap();
        assert_eq!(image.pixel(0, 0), Some([211, 10, 9, 255].as_slice()));
        assert_eq!(image.pixel(1, 0), image.pixel(0, 0));
        let committed = document.sprite().clone();

        fs::write(
            &path,
            "app.activeImage.putPixel(0, 0, 0); throw new Error('stop');",
        )
        .unwrap();
        assert!(run(&path, None, Some(&mut document), true, BTreeMap::new()).is_err());
        assert_eq!(document.session().revision(), 1);
        assert_eq!(document.sprite(), &committed);

        assert!(document.undo().is_some());
        assert_eq!(document.sprite(), &original);
        assert!(document.undo().is_none());
        assert!(document.redo().is_some());
        assert_eq!(document.sprite(), &committed);
    }

    #[test]
    fn smart_object_scripts_load_link_and_refresh_sources_from_disk() {
        use pixelee_core::{Cel, Layer};
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_string_lossy().replace('\\', "/");
        let mut source = Sprite::empty(2, 2, Depth::Rgba).unwrap();
        let art = source.add_layer(Layer::image("Art"), 0).unwrap();
        for (frame, color) in [[255, 0, 0, 255], [0, 255, 0, 255]].iter().enumerate() {
            source.append_frame(100).unwrap();
            let mut image = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
            image.fill_pixel(color);
            source
                .set_cel(frame as u16, art, Cel::image(image))
                .unwrap();
        }
        let source_path = dir.path().join("src.aseprite");
        Project::new(source).save(&source_path).unwrap();

        let mut host = Sprite::empty(4, 4, Depth::Rgba).unwrap();
        for _ in 0..3 {
            host.append_frame(100).unwrap();
        }
        let object = SmartObject::new(source_path.to_string_lossy());
        let layer = host
            .add_layer(Layer::smart_object("Obj", object), 0)
            .unwrap();
        let mut document = Document::new(Project::new(host.clone()));
        let host_file = dir.path().join("host.aseprite");
        let script = dir.path().join("smart.js");
        fs::write(
            &script,
            format!(
                r#"
                const obj = sprite.layer(0);
                const same = (a, e, what) => {{
                    if (JSON.stringify(a) !== JSON.stringify(e))
                        throw new Error(what + ": " + JSON.stringify(a));
                }};
                same(obj.linkStatus, "Outdated", "never loaded");
                same(obj.isDiskFileNewer, true, "newer");
                same(obj.linkedFrameCount, 2, "source frames");
                same(obj.refreshSmartObject(), true, "first load");
                same(obj.linkStatus, "Linked", "loaded");
                same(obj.refreshSmartObject(), [false, "No changes detected on disk"], "unchanged");
                same(obj.syncTimeline(), 3, "a cel per frame");
                same(obj.mapTimelineFrame(3), 1, "loops");
                let refused = "";
                try {{ obj.sourcePath = "{folder}/host.aseprite"; }} catch (e) {{ refused = e.message; }}
                same(refused, "Cannot link smart object to its own host document", "self link");
                obj.sourcePath = "{folder}/sub/../missing.aseprite";
                same(obj.linkStatus, "Missing", "missing");
                same(obj.sourcePath, "{folder}/sub/../missing.aseprite", "kept as typed");
                same(obj.refreshSmartObject(true), [false, "Linked file missing on disk"], "missing refresh");
                obj.sourcePath = "{folder}/sub/../src.aseprite";
                same(obj.linkStatus, "Linked", "relinked and loaded");
                obj.scale = 2;
                "#
            ),
        )
        .unwrap();
        let edit = run(
            &script,
            Some(&host_file),
            Some(&mut document),
            true,
            BTreeMap::new(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(edit.revision, 1);
        let sprite = document.sprite();
        let object = sprite.layer(layer).unwrap().smart_object_data().unwrap();
        assert_eq!(
            object.filepath(),
            grants::canonical(&source_path).display().to_string()
        );
        let red = sprite.image(0, layer).unwrap();
        assert_eq!((red.width(), red.height()), (4, 4));
        assert_eq!(red.pixel(0, 0), Some([255, 0, 0, 255].as_slice()));
        let green = sprite.image(1, layer).unwrap();
        assert_eq!(green.pixel(3, 3), Some([0, 255, 0, 255].as_slice()));
        assert!(document.undo().is_some());
        assert_eq!(document.sprite(), &host);
    }

    #[test]
    fn easymetric_studio_scripts_run_headless_actions_as_one_step() {
        use pixelee_editor::easymetric::{object_groups, shared_layers};
        let dir = tempfile::tempdir().unwrap();
        let mut host = Sprite::empty(8, 8, Depth::Rgba).unwrap();
        host.append_frame(100).unwrap();
        let mut document = Document::new(Project::new(host.clone()));
        let host_file = dir.path().join("model.aseprite");
        let script = dir.path().join("studio.js");
        fs::write(
            &script,
            r#"
            const same = (a, e, what) => {
                if (JSON.stringify(a) !== JSON.stringify(e))
                    throw new Error(what + ": " + JSON.stringify(a));
            };
            const studio = (params) => command.EasymetricStudio(params);
            same(studio({action: "setupSurfaces"}), 1, "setup");
            same(studio({action: "newObject", name: "Tree", block: true, bw: 2, bh: 2, bd: 2}), 1, "new");
            const state = JSON.parse(studio({action: "state", object: "Tree"}));
            same(state.studio, {open: false}, "closed studio");
            same(state.objects.map(o => o.key), ["", "Tree"], "objects");
            same(state.hasSurfaces, true, "surfaces");
            same(state.modelSize, [8, 8, 8], "model");
            const stats = JSON.parse(studio({action: "previewStats", shades: 3}));
            same(stats.objects.map(o => o.key), ["", "Tree"], "preview objects");
            same(stats.shades, 3, "shades");
            if (!(stats.extractMs >= 0 && stats.renderMs >= 0 && stats.volumeMs >= 0))
                throw new Error("timings");
            let error = "";
            try { studio({action: "deleteObject"}); } catch (e) { error = e.message; }
            same(error, "Object 1 cannot be deleted", "root");
            same(studio({}), 0, "no action");
            "#,
        )
        .unwrap();
        let edit = run(
            &script,
            Some(&host_file),
            Some(&mut document),
            true,
            BTreeMap::new(),
        )
        .unwrap();
        assert!(edit.is_some());
        let sprite = document.sprite();
        assert!(shared_layers(sprite).base.is_some());
        assert_eq!(object_groups(sprite).len(), 1);
        assert!(document.undo().is_some());
        assert!(document.sprite() == &host, "one undo step");
    }

    fn decode_png_data_url(url: &str) -> Vec<u8> {
        let b64 = url
            .strip_prefix("data:image/png;base64,")
            .expect("png data URL prefix");
        let mut out = Vec::new();
        let mut quad = [0_u8; 4];
        let mut count = 0usize;
        let mut pad = 0usize;
        for byte in b64.bytes() {
            if byte == b'=' {
                pad += 1;
                quad[count] = 0;
            } else {
                quad[count] = match byte {
                    b'A'..=b'Z' => byte - b'A',
                    b'a'..=b'z' => byte - b'a' + 26,
                    b'0'..=b'9' => byte - b'0' + 52,
                    b'+' => 62,
                    b'/' => 63,
                    other => panic!("unexpected base64 byte {other}"),
                };
            }
            count += 1;
            if count == 4 {
                out.push((quad[0] << 2) | (quad[1] >> 4));
                if pad < 2 {
                    out.push((quad[1] << 4) | (quad[2] >> 2));
                }
                if pad < 1 {
                    out.push((quad[2] << 6) | quad[3]);
                }
                count = 0;
                pad = 0;
            }
        }
        out
    }

    #[test]
    fn image_get_png_data_decodes_pixel_exact_through_png_codec() {
        use pixelee_core::PaletteEntry;

        // 1. Multi-block DEFLATE (>65535 raw scanline bytes: 130x130 RGBA = 67,730 bytes).
        let mut large = Image::blank(130, 130, Depth::Rgba, 0).unwrap();
        for y in 0..130_u16 {
            for x in 0..130_u16 {
                large.set_pixel(x, y, &[(x & 0xff) as u8, (y & 0xff) as u8, 42, 255]);
            }
        }
        let sprite = Sprite::from_image(large.clone()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let script_path = dir.path().join("png_roundtrip.js");
        fs::write(
            &script_path,
            "storage.set(app.activeImage.getPNGData(), 'png');",
        )
        .unwrap();
        let source = fs::read(&script_path).unwrap();
        let mut doc = Document::new(Project::new(sprite));
        let edited = pixelee_scripting::run(pixelee_scripting::Input {
            source: &source,
            sprite: Some(doc.sprite()),
            filename: "png_roundtrip.js",
            layer: doc.layer(),
            frame: 0,
            version: VERSION,
            headless: true,
            storage: BTreeMap::new(),
        })
        .unwrap()
        .unwrap();
        assert_eq!(edited.image(0, edited.layers()[0].id()).unwrap(), &large);

        // Extract the data URL via a script that stores it in a layer name (cross-boundary check)
        // or verify via storage + sprite together:
        let out_layer_script = br#"
            const url = app.activeImage.getPNGData();
            sprite.layer(0).name = url;
        "#;
        let out_sprite = pixelee_scripting::run(pixelee_scripting::Input {
            source: out_layer_script,
            sprite: Some(doc.sprite()),
            filename: "png_large.js",
            layer: doc.layer(),
            frame: 0,
            version: VERSION,
            headless: true,
            storage: BTreeMap::new(),
        })
        .unwrap()
        .unwrap();
        let png_bytes = decode_png_data_url(out_sprite.layers()[0].name());
        let decoded = Project::from_bytes("png", png_bytes).unwrap();
        let decoded_img = decoded
            .sprite
            .image(0, decoded.sprite.layers()[0].id())
            .unwrap();
        assert_eq!(decoded_img, &large);

        // 2. Grayscale + Indexed transparent/background through PNG codec.
        let mut idx = Sprite::empty(2, 1, Depth::Indexed).unwrap();
        idx.append_frame(100).unwrap();
        let layer = idx.add_layer(pixelee_core::Layer::image("Idx"), 0).unwrap();
        idx.set_palette(
            0,
            vec![
                PaletteEntry {
                    color: [10, 20, 30, 255],
                    name: None,
                },
                PaletteEntry {
                    color: [200, 100, 50, 255],
                    name: None,
                },
            ],
        );
        let mut idx_img = Image::blank(2, 1, Depth::Indexed, 0).unwrap();
        idx_img.set_pixel(1, 0, &[1]);
        idx.set_cel(0, layer, pixelee_core::Cel::image(idx_img))
            .unwrap();
        let idx_out = pixelee_scripting::run(pixelee_scripting::Input {
            source: br#"sprite.layer(0).name = app.activeImage.getPNGData();"#,
            sprite: Some(&idx),
            filename: "png_idx.js",
            layer: Some(layer),
            frame: 0,
            version: VERSION,
            headless: true,
            storage: BTreeMap::new(),
        })
        .unwrap()
        .unwrap();
        let decoded_idx =
            Project::from_bytes("png", decode_png_data_url(idx_out.layers()[0].name())).unwrap();
        let rendered_idx = decoded_idx.sprite.render(0, None, false).unwrap();
        assert_eq!(rendered_idx.pixel(0, 0), Some([0, 0, 0, 0].as_slice()));
        assert_eq!(
            rendered_idx.pixel(1, 0),
            Some([200, 100, 50, 255].as_slice())
        );

        // 3. Grayscale image through PNG codec.
        let mut gray_img = Image::blank(2, 1, Depth::Grayscale, 0).unwrap();
        gray_img.set_pixel(0, 0, &[120, 255]);
        gray_img.set_pixel(1, 0, &[200, 128]);
        let gray = Sprite::from_image(gray_img).unwrap();
        let gray_out = pixelee_scripting::run(pixelee_scripting::Input {
            source: br#"sprite.layer(0).name = app.activeImage.getPNGData();"#,
            sprite: Some(&gray),
            filename: "png_gray.js",
            layer: Some(gray.layers()[0].id()),
            frame: 0,
            version: VERSION,
            headless: true,
            storage: BTreeMap::new(),
        })
        .unwrap()
        .unwrap();
        let decoded_gray =
            Project::from_bytes("png", decode_png_data_url(gray_out.layers()[0].name())).unwrap();
        let rendered_gray = decoded_gray.sprite.render(0, None, false).unwrap();
        assert_eq!(
            rendered_gray.pixel(0, 0),
            Some([120, 120, 120, 255].as_slice())
        );
        assert_eq!(
            rendered_gray.pixel(1, 0),
            Some([200, 200, 200, 128].as_slice())
        );
        let _ = &mut doc;
    }
}
