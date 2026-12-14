// SPDX-License-Identifier: GPL-2.0-only

//! The editor's script runner: permissions from the grant store, and runs
//! on the scripting thread that a Cancel stops.

use super::grants::{self, Grants};
use super::thread::{self, Target};
use super::{Job, read_script};
use pixelee_editor::{Document, ScriptEdit};
use pixelee_scripting::{Access, DialogChange, DialogInput, Permission};
use pixelee_ui::{ScriptRunner, ScriptTask};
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
) -> Box<dyn ScriptTask> {
    let target = match document {
        Some((document, filename)) => Target::of(Some(document), filename, false),
        None => Target::default(),
    };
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
}
