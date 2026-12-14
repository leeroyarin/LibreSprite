// SPDX-License-Identifier: GPL-2.0-only

//! The editor's script runner: permissions from the grant store, and runs
//! on a worker thread that a Cancel stops.

use super::grants::{self, Grants};
use super::{Job, read_script};
use pixelee_core::Sprite;
use pixelee_editor::Document;
use pixelee_scripting::{Access, Permission};
use pixelee_ui::{ScriptRunner, ScriptTask};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

pub fn runner() -> ScriptRunner {
    ScriptRunner {
        missing,
        grant,
        start,
    }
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
    Ok(Box::new(Running::spawn(job)?))
}

/// A job on its own thread.
pub(crate) struct Running {
    result: mpsc::Receiver<Result<Option<Sprite>, String>>,
    cancel: Arc<AtomicBool>,
}

impl Running {
    pub(crate) fn spawn(mut job: Job) -> std::io::Result<Self> {
        let cancel = Arc::new(AtomicBool::new(false));
        job.cancel = Some(cancel.clone());
        let (sender, result) = mpsc::channel();
        job.spawn(move |outcome| {
            let _ = sender.send(outcome);
        })?;
        Ok(Self { result, cancel })
    }
}

impl ScriptTask for Running {
    fn poll(&mut self) -> Option<Result<Option<Sprite>, String>> {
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
    use pixelee_core::{Depth, Image};
    use std::time::{Duration, Instant};

    fn document() -> Document {
        let image = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
        Document::new(Project::new(Sprite::from_image(image).unwrap()))
    }

    fn finish(task: &mut Running) -> Result<Option<Sprite>, String> {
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
        let mut task = Running::spawn(job(source, access)).unwrap();
        let sprite = finish(&mut task).unwrap().unwrap();
        assert_eq!(sprite.layers()[0].name(), "hi pixelee");

        // Without the permissions the same calls are refused.
        let mut task = Running::spawn(job(
            "const s = new HTTPServer({}); s.start(); sprite.layer(0).name = s.error;",
            Access::default(),
        ))
        .unwrap();
        let sprite = finish(&mut task).unwrap().unwrap();
        assert_eq!(
            sprite.layers()[0].name(),
            Permission::NetServe.deny_message()
        );
    }

    #[test]
    fn a_cancel_stops_a_run_that_would_never_end() {
        let mut task = Running::spawn(job(
            "sprite.layer(0).name = 'changed'; setInterval(() => {}, 5);",
            Access::default(),
        ))
        .unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(task.poll().is_none());
        task.cancel();
        let error = finish(&mut task).unwrap_err();
        assert!(error.starts_with("job.js: "), "{error}");
        assert!(error.contains("script cancelled"), "{error}");
    }
}
