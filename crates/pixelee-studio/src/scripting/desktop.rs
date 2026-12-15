// SPDX-License-Identifier: GPL-2.0-only

//! The editor's script runner: permissions from the grant store, and runs
//! on the scripting thread that a Cancel stops.

use super::grants::{self, Grants};
use super::thread::{self, Target};
use super::{Job, read_script};
use pixelee_editor::tools::ToolPresets;
use pixelee_editor::{Document, ScriptEdit};
use pixelee_scripting::{Access, DialogChange, DialogInput, Permission};
use pixelee_ui::{
    FormatTask, ScriptFolders, ScriptFormatInfo, ScriptFormats, ScriptMenuEntry, ScriptRunner,
    ScriptTask,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

pub fn runner() -> ScriptRunner {
    ScriptRunner {
        missing,
        grant,
        start,
        dialog_changes,
        dialog_input,
        formats: ScriptFormats {
            list: format_list,
            open: |path| {
                super::formats::start_load(path).map(|job| Box::new(job) as Box<dyn FormatTask>)
            },
            save: |sprite, path| {
                super::formats::start_save(sprite, path)
                    .map(|job| Box::new(job) as Box<dyn FormatTask>)
            },
        },
        folders: ScriptFolders {
            rescan: || menu(super::scripts::scan(&super::scripts::folders(true))),
            folder: || {
                let folder = super::scripts::user_folder()?;
                std::fs::create_dir_all(&folder).ok()?;
                Some(folder)
            },
            install: super::scripts::install,
            listeners: super::scripts::listeners,
            loaded: super::scripts::is_loaded,
            dispatch,
            install_extension,
        },
    }
}

fn menu(entries: Vec<super::scripts::Entry>) -> Vec<ScriptMenuEntry> {
    entries
        .into_iter()
        .map(|entry| ScriptMenuEntry {
            name: entry.name,
            path: entry.path,
            children: entry.children.map(menu),
        })
        .collect()
}

/// Sends `event` to the loaded `script` on the scripting thread, against a
/// copy of the document resolved now.
fn dispatch(
    script: &Path,
    event: &str,
    document: Option<(&Document, Option<&Path>)>,
    presets: &ToolPresets,
) -> Box<dyn ScriptTask> {
    let target = input_target(document, presets);
    let cancel = Arc::new(AtomicBool::new(false));
    let event = vec![thread::Event::Str(event.to_owned())];
    let result = thread::with_shared(|scripts| {
        scripts.dispatch(&grants::canonical(script), event, target, cancel.clone())
    })
    .unwrap_or_else(|error| {
        let (reply, result) = mpsc::channel();
        let _ = reply.send(Err(format!("the scripting thread did not start: {error}")));
        result
    });
    Box::new(Running { result, cancel })
}

/// Unpacks an `.aseprite-extension` into the profile's skins folder, as
/// LibreSprite does for theme extensions, unless it is there already.
fn install_extension(path: &Path) -> Result<PathBuf, String> {
    let profile = pixelee_ui::user_dir::profile_dir()
        .ok_or("there is no profile folder to install extensions into")?;
    install_extension_into(path, &profile)
}

fn install_extension_into(path: &Path, profile: &Path) -> Result<PathBuf, String> {
    let name = path
        .file_stem()
        .ok_or_else(|| format!("{} is not a file", path.display()))?;
    let destination = profile.join("skins").join(name);
    if destination.is_dir() {
        return Ok(destination);
    }
    extract_extension(path, &destination)?;
    Ok(destination)
}

#[cfg(feature = "extensions")]
fn extract_extension(path: &Path, destination: &Path) -> Result<(), String> {
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    crate::extensions::extract(path, destination).map_err(|error| error.to_string())
}

#[cfg(not(feature = "extensions"))]
fn extract_extension(_: &Path, _: &Path) -> Result<(), String> {
    Err("extensions need a build with --features extensions".into())
}

fn format_list() -> Vec<ScriptFormatInfo> {
    super::formats::formats()
        .into_iter()
        .map(|format| ScriptFormatInfo {
            name: format.name,
            extensions: format.extensions,
            load: format.load,
            save: format.save,
        })
        .collect()
}

impl FormatTask for super::formats::FormatJob {
    fn poll(&mut self) -> Option<Result<Option<pixelee_core::Sprite>, String>> {
        super::formats::FormatJob::poll(self)
    }
}

fn dialog_changes() -> Vec<(PathBuf, Vec<DialogChange>)> {
    thread::take_presented()
        .into_iter()
        .map(|presented| (presented.script, presented.changes))
        .collect()
}

/// Sends dialog input to its script on the scripting thread, against a
/// copy of the document resolved now.
fn dialog_input(
    script: &Path,
    input: DialogInput,
    document: Option<(&Document, Option<&Path>)>,
    presets: &ToolPresets,
) -> Box<dyn ScriptTask> {
    let target = input_target(document, presets);
    let cancel = Arc::new(AtomicBool::new(false));
    let result =
        thread::with_shared(|scripts| scripts.input(script, input, target, cancel.clone()))
            .unwrap_or_else(|error| {
                let (reply, result) = mpsc::channel();
                let _ = reply.send(Err(format!("the scripting thread did not start: {error}")));
                result
            });
    Box::new(Running { result, cancel })
}

/// What dialog input runs against: the document, its file and the tools.
fn input_target(document: Option<(&Document, Option<&Path>)>, presets: &ToolPresets) -> Target {
    let mut target = match document {
        Some((document, filename)) => Target::of(Some(document), filename, false),
        None => Target::default(),
    };
    target.tools = presets.clone();
    target
}

fn profile_grants() -> Grants {
    Grants::load(pixelee_ui::user_dir::profile_dir().as_deref())
}

fn missing(path: &Path) -> crate::Result<Vec<&'static str>> {
    Ok(super::missing_permissions(path)?
        .into_iter()
        .map(Permission::name)
        .collect())
}

fn grant(path: &Path, names: &[&'static str]) -> crate::Result<()> {
    let permissions = names
        .iter()
        .filter_map(|name| Permission::from_name(name))
        .collect();
    profile_grants().grant(&grants::canonical(path), &permissions)?;
    Ok(())
}

fn start(
    path: &Path,
    filename: Option<&Path>,
    document: &Document,
    presets: &ToolPresets,
) -> crate::Result<Box<dyn ScriptTask>> {
    let source = read_script(path)?;
    let script = grants::canonical(path);
    let granted = profile_grants().granted(&script);
    let mut job = Job::new(
        source,
        path.display().to_string(),
        filename,
        Some(document),
        false,
        Default::default(),
    );
    job.access = Access::Granted(granted);
    job.script = Some(script);
    job.target.tools = presets.clone();
    Ok(Box::new(Running::new(job)))
}

/// A job on the scripting thread.
pub(crate) struct Running {
    result: mpsc::Receiver<Result<Option<ScriptEdit>, String>>,
    cancel: Arc<AtomicBool>,
}

impl Running {
    pub(crate) fn new(mut job: Job) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        job.cancel = Some(cancel.clone());
        Self {
            result: job.send(),
            cancel,
        }
    }
}

impl ScriptTask for Running {
    fn poll(&mut self) -> Option<Result<Option<ScriptEdit>, String>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("the script stopped unexpectedly".into()))
            }
        }
    }

    fn cancel(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_codecs::Project;
    use pixelee_core::{Depth, Image, Sprite};
    use std::time::{Duration, Instant};

    fn document() -> Document {
        let image = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
        Document::new(Project::new(Sprite::from_image(image).unwrap()))
    }

    fn finish(task: &mut Running) -> Result<Option<ScriptEdit>, String> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(result) = task.poll() {
                return result;
            }
            assert!(Instant::now() < deadline, "the run did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn job(source: &str, access: Access) -> Job {
        let mut job = Job::new(
            source.as_bytes().to_vec(),
            "job.js".into(),
            None,
            Some(&document()),
            false,
            Default::default(),
        );
        job.access = access;
        job
    }

    #[test]
    fn runs_settle_off_thread_with_the_native_host() {
        let curl = std::process::Command::new("curl")
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success());
        if !curl {
            eprintln!("curl is not installed; skipping");
            return;
        }
        // The run lasts until the server it started is stopped.
        let source = r#"
            const server = new HTTPServer({ onGet(req) { return "hi " + req.query.name; } });
            const port = server.start();
            setTimeout(() => {
                fetch("http://127.0.0.1:" + port + "/x?name=pixelee")
                    .then((response) => response.text())
                    .then((text) => { sprite.layer(0).name = text; })
                    .finally(() => server.stop());
            }, 1);
        "#;
        let access = Access::Granted([Permission::NetServe, Permission::NetFetch].into());
        let mut task = Running::new(job(source, access));
        let sprite = finish(&mut task).unwrap().unwrap().sprite;
        assert_eq!(sprite.layers()[0].name(), "hi pixelee");

        // Without the permissions the same calls are refused.
        let mut task = Running::new(job(
            "const s = new HTTPServer({}); s.start(); sprite.layer(0).name = s.error;",
            Access::default(),
        ));
        let sprite = finish(&mut task).unwrap().unwrap().sprite;
        assert_eq!(
            sprite.layers()[0].name(),
            Permission::NetServe.deny_message()
        );
    }

    #[test]
    fn a_cancel_stops_a_run_that_would_never_end() {
        let mut task = Running::new(job(
            "sprite.layer(0).name = 'changed'; setInterval(() => {}, 5);",
            Access::default(),
        ));
        std::thread::sleep(Duration::from_millis(50));
        assert!(task.poll().is_none());
        task.cancel();
        let error = finish(&mut task).unwrap_err();
        assert!(error.starts_with("job.js: "), "{error}");
        assert!(error.contains("script cancelled"), "{error}");
    }

    #[test]
    fn the_menu_keeps_folders_and_their_scripts() {
        let script = |name: &str| super::super::scripts::Entry {
            name: name.into(),
            path: PathBuf::from(name),
            children: None,
        };
        let entries = vec![
            super::super::scripts::Entry {
                name: "tools".into(),
                path: PathBuf::from("tools"),
                children: Some(vec![script("a.js")]),
            },
            script("b.js"),
        ];
        let entry = |name: &str, children| ScriptMenuEntry {
            name: String::from(name),
            path: PathBuf::from(name),
            children,
        };
        assert_eq!(
            menu(entries),
            [
                entry("tools", Some(vec![entry("a.js", None)])),
                entry("b.js", None)
            ]
        );
    }

    #[test]
    fn extensions_install_into_the_profile_skins_once() {
        let profile = tempfile::tempdir().unwrap();
        let archive = profile.path().join("theme.aseprite-extension");
        std::fs::write(&archive, "not an archive").unwrap();
        let skins = profile.path().join("skins").join("theme");
        let error = install_extension_into(&archive, profile.path()).unwrap_err();
        #[cfg(not(feature = "extensions"))]
        assert!(error.contains("--features extensions"), "{error}");
        #[cfg(feature = "extensions")]
        assert!(!error.is_empty());
        assert!(!skins.exists());
        // One already there is kept as it is.
        std::fs::create_dir_all(&skins).unwrap();
        assert_eq!(install_extension_into(&archive, profile.path()), Ok(skins));
    }

    #[test]
    fn runs_and_dialog_input_take_the_presets_they_are_given() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("draw.js");
        std::fs::write(&path, "tools.line({x1: 0, y1: 0, x2: 3, y2: 0});").unwrap();
        let presets = ToolPresets {
            foreground: [0, 0, 255, 255],
            ..ToolPresets::default()
        };
        let document = document();
        let mut task = start(&path, None, &document, &presets).unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        let edit = loop {
            if let Some(result) = task.poll() {
                break result.unwrap().unwrap();
            }
            assert!(Instant::now() < deadline, "the run did not end");
            std::thread::sleep(Duration::from_millis(5));
        };
        let layer = edit.sprite.layers()[0].id();
        let image = edit.sprite.image(0, layer).unwrap();
        assert_eq!(image.pixel(1, 0).unwrap(), [0, 0, 255, 255]);
        assert_eq!(
            input_target(Some((&document, None)), &presets).tools,
            presets
        );
        assert_eq!(input_target(None, &presets).tools, presets);
    }
}
