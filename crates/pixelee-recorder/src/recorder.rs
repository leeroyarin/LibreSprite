// SPDX-License-Identifier: GPL-2.0-only

//! The recorder: one session folder per run, created on the first event.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use pixelee_core::Image;
use serde_json::{Map, Value, json};

use crate::clock::Clock;
use crate::event::{Event, MouseKind, ShotReason, SiteContext};
use crate::prefs::RecorderPrefs;
use crate::prune::prune_sessions;
use crate::schedule::{DRAG_EVERY_MS, ShotSchedule};
use crate::worker::{ShotJob, ShotWorker};

/// The event log in a session folder.
pub const EVENTS_FILE: &str = "events.jsonl";
/// The screenshot folder in a session folder.
pub const SHOTS_DIR: &str = "shots";

/// What `session_start` says about the app.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionInfo {
    pub app: String,
    pub version: String,
    /// The window's width, height and scale, when known.
    pub screen: Option<(u32, u32, f64)>,
}

/// A line with its keys sorted, as json11 writes them.
fn sorted(map: Map<String, Value>) -> Value {
    let map: BTreeMap<String, Value> = map.into_iter().collect();
    Value::Object(map.into_iter().collect())
}

fn kind(kind: &str) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("type".into(), kind.into());
    map
}

/// Records one run into a session folder under `root`, the `usage` folder.
pub struct Recorder<C: Clock> {
    root: PathBuf,
    prefs: RecorderPrefs,
    blocked: bool,
    info: SessionInfo,
    clock: C,
    session: Option<PathBuf>,
    failed: bool,
    shutdown: bool,
    start_ms: u64,
    last_t: u64,
    schedule: ShotSchedule,
    shots: u32,
    worker: Option<ShotWorker>,
    pause_worker: bool,
    button_down: bool,
    last_drag: Option<u64>,
    last_site: Option<Value>,
    views: HashMap<u64, (f64, [i32; 2])>,
}

impl<C: Clock> Recorder<C> {
    /// A recorder writing under `root`. `blocked` is [`crate::blocked_by_env`] for a
    /// frontend. Nothing is written until the first event.
    pub fn new(
        root: impl Into<PathBuf>,
        prefs: RecorderPrefs,
        blocked: bool,
        info: SessionInfo,
        clock: C,
    ) -> Self {
        Self {
            root: root.into(),
            prefs,
            blocked,
            info,
            clock,
            session: None,
            failed: false,
            shutdown: false,
            start_ms: 0,
            last_t: 0,
            schedule: ShotSchedule::default(),
            shots: 0,
            worker: None,
            pause_worker: false,
            button_down: false,
            last_drag: None,
            last_site: None,
            views: HashMap::new(),
        }
    }

    pub fn prefs(&self) -> RecorderPrefs {
        self.prefs
    }

    pub fn blocked(&self) -> bool {
        self.blocked
    }

    /// Whether events are recorded: enabled, not blocked and not shut down.
    pub fn active(&self) -> bool {
        !self.shutdown && !self.blocked && self.prefs.enabled
    }

    /// Whether the session folder could not be created, which stops recording for the run.
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// The session folder, once created.
    pub fn session_dir(&self) -> Option<&Path> {
        self.session.as_deref()
    }

    /// Turns recording on or off. The preference changes even while blocked; the caller saves
    /// it. Turning on writes `recorder_on`, opening a session if needed. Turning off clears the
    /// pending screenshot and writes `recorder_off` only into an open session.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.prefs.enabled = enabled;
        if enabled {
            self.write(kind("recorder_on"));
        } else {
            self.schedule.clear();
            if !self.shutdown {
                self.write_line(kind("recorder_off"));
            }
        }
    }

    /// Turns screenshots on or off; off clears the pending one.
    pub fn set_screenshots(&mut self, screenshots: bool) {
        self.prefs.screenshots = screenshots;
        if !screenshots {
            self.schedule.clear();
        }
    }

    /// Changes the size limit, used when the next session starts.
    pub fn set_max_size_mb(&mut self, max_size_mb: i32) {
        self.prefs.max_size_mb = max_size_mb;
    }

    /// Records `event` when active. Drags are kept only while a button is held, at most every
    /// [`DRAG_EVERY_MS`]; a site already recorded and an editor's first view are skipped.
    /// Mouse up, a key press that is neither modifier-only nor a repeat, and wheel turns ask
    /// for a screenshot.
    pub fn record(&mut self, event: Event) {
        if !self.active() {
            return;
        }
        let now = self.clock.now_ms();
        match &event {
            Event::Mouse { kind, .. } => match kind {
                MouseKind::Down => self.button_down = true,
                MouseKind::Up => self.button_down = false,
                MouseKind::DoubleClick => {}
            },
            Event::Drag { .. } => {
                if !self.button_down
                    || self
                        .last_drag
                        .is_some_and(|last| now.saturating_sub(last) < DRAG_EVERY_MS)
                {
                    return;
                }
                self.last_drag = Some(now);
            }
            Event::Site(context) => {
                let key = context.to_json();
                if self.last_site.as_ref() == Some(&key) {
                    return;
                }
                self.last_site = Some(key);
            }
            Event::View {
                editor,
                zoom,
                scroll,
                ..
            } => {
                let seen = self.views.insert(*editor, (*zoom, *scroll));
                if seen.is_none_or(|last| last == (*zoom, *scroll)) {
                    return;
                }
            }
            _ => {}
        }
        self.write(event.to_json());
        match event {
            Event::Mouse {
                kind: MouseKind::Up,
                ..
            } => self.request_shot(ShotReason::MouseUp, false),
            Event::Key {
                repeat: 0,
                modifier_only: false,
                ..
            } => self.request_shot(ShotReason::Key, false),
            Event::Wheel { .. } => self.request_shot(ShotReason::Wheel, false),
            _ => {}
        }
    }

    /// A command finished: asks for a screenshot.
    pub fn command_finished(&mut self) {
        if self.active() {
            self.request_shot(ShotReason::Command, false);
        }
    }

    /// Writes a marked problem and forces a screenshot. Returns `false` when not recording.
    pub fn note(&mut self, text: &str, context: &SiteContext) -> bool {
        if !self.active() {
            return false;
        }
        let mut line = kind("note");
        line.insert("text".into(), text.into());
        line.insert("context".into(), context.to_json());
        self.write(line);
        self.request_shot(ShotReason::Note, true);
        true
    }

    fn request_shot(&mut self, reason: ShotReason, force: bool) {
        if self.prefs.screenshots {
            self.schedule.request(self.clock.now_ms(), reason, force);
        }
    }

    /// Whether a screenshot is pending.
    pub fn shot_pending(&self) -> bool {
        self.schedule.due().is_some()
    }

    /// The reason of the screenshot due now, if any; the frontend then captures its window
    /// and calls [`Self::submit_shot`]. Nothing is pending while not recording.
    pub fn shot_due(&mut self) -> Option<ShotReason> {
        self.schedule.take(self.clock.now_ms())
    }

    /// Writes the `shot` event and queues `image` to be written as `shots/NNNNNN.png`. When
    /// [`crate::SHOT_QUEUE`] screenshots are waiting, it is dropped without an event and
    /// returns `false`.
    pub fn submit_shot(&mut self, reason: ShotReason, image: Image) -> bool {
        if !self.active() || !self.ensure_session() {
            return false;
        }
        let (Some(dir), Some(worker)) = (&self.session, &self.worker) else {
            return false;
        };
        let number = self.shots + 1;
        let name = format!("{number:06}.png");
        let size = [image.width(), image.height()];
        let job = ShotJob {
            path: dir.join(SHOTS_DIR).join(&name),
            image,
        };
        if !worker.submit(job) {
            return false;
        }
        self.shots = number;
        let mut line = kind("shot");
        line.insert("file".into(), format!("{SHOTS_DIR}/{name}").into());
        line.insert("reason".into(), reason.name().into());
        line.insert("size".into(), json!(size));
        self.write_line(line);
        true
    }

    /// Ends the run: writes every queued screenshot, then `session_end` last. Nothing is
    /// recorded afterwards.
    pub fn shutdown(&mut self) {
        if self.shutdown {
            return;
        }
        self.shutdown = true;
        self.schedule.clear();
        if let Some(mut worker) = self.worker.take() {
            worker.finish();
        }
        self.write_line(kind("session_end"));
    }

    fn write(&mut self, line: Map<String, Value>) {
        if self.active() && self.ensure_session() {
            self.write_line(line);
        }
    }

    /// Opens the session on first use: prunes old sessions, creates the folder with a unique
    /// name, and writes `session_start`. A failure stops recording for the run.
    fn ensure_session(&mut self) -> bool {
        if self.session.is_some() {
            return true;
        }
        if self.failed {
            return false;
        }
        match self.create_session() {
            Some(dir) => {
                self.session = Some(dir);
                self.start_ms = self.clock.now_ms();
                self.last_t = 0;
                let mut worker = ShotWorker::paused();
                if !self.pause_worker {
                    worker.resume();
                }
                self.worker = Some(worker);
                let mut start = kind("session_start");
                start.insert("app".into(), self.info.app.clone().into());
                start.insert("version".into(), self.info.version.clone().into());
                if let Some((w, h, scale)) = self.info.screen {
                    start.insert("screen".into(), json!([w, h, scale]));
                }
                self.write_line(start);
                true
            }
            None => {
                self.failed = true;
                false
            }
        }
    }

    fn create_session(&self) -> Option<PathBuf> {
        prune_sessions(&self.root, self.prefs.limit_bytes());
        let name = self.clock.local().folder_name();
        let mut dir = self.root.join(&name);
        let mut n = 2;
        while dir.exists() {
            dir = self.root.join(format!("{name}-{n}"));
            n += 1;
        }
        // Creates the root as well.
        fs::create_dir_all(dir.join(SHOTS_DIR)).ok()?;
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(EVENTS_FILE))
            .ok()?;
        Some(dir)
    }

    /// Appends one line with `t` and `time` to the open session, if any. Errors are ignored.
    fn write_line(&mut self, mut line: Map<String, Value>) {
        let Some(dir) = &self.session else {
            return;
        };
        let t = self
            .clock
            .now_ms()
            .saturating_sub(self.start_ms)
            .max(self.last_t);
        self.last_t = t;
        line.insert("t".into(), t.into());
        line.insert("time".into(), self.clock.local().clock_text().into());
        let mut text = sorted(line).to_string();
        text.push('\n');
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(EVENTS_FILE))
        {
            let _ = file.write_all(text.as_bytes());
            let _ = file.flush();
        }
    }
}

impl<C: Clock> Drop for Recorder<C> {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{LocalTime, ManualClock};
    use crate::worker::SHOT_QUEUE;
    use pixelee_core::Depth;

    fn info() -> SessionInfo {
        SessionInfo {
            app: "Pixelee Studio".into(),
            version: "1.0".into(),
            screen: None,
        }
    }

    fn lines(dir: &Path) -> Vec<Value> {
        fs::read_to_string(dir.join(EVENTS_FILE))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn recorder_screenshot_queue_limit() {
        let root = tempfile::tempdir().unwrap();
        let clock = ManualClock::new(1000, LocalTime::default());
        let mut recorder =
            Recorder::new(root.path(), RecorderPrefs::default(), false, info(), clock);
        // The writer is held, so nothing leaves the queue.
        recorder.pause_worker = true;
        let image = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
        for _ in 0..SHOT_QUEUE {
            assert!(recorder.submit_shot(ShotReason::Key, image.clone()));
        }
        assert_eq!(SHOT_QUEUE, 8);
        // The ninth is dropped: no event, and no file number used.
        assert!(!recorder.submit_shot(ShotReason::Note, image.clone()));
        let dir = recorder.session_dir().unwrap().to_owned();
        let shots: Vec<Value> = lines(&dir)
            .into_iter()
            .filter(|line| line["type"] == "shot")
            .collect();
        assert_eq!(shots.len(), 8);
        assert_eq!(shots[7]["file"], "shots/000008.png");
        assert!(shots.iter().all(|shot| shot["reason"] == "key"));
        // Shutting down writes the eight queued files, then `session_end`.
        recorder.shutdown();
        let names: Vec<String> = fs::read_dir(dir.join(SHOTS_DIR))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 8);
        assert_eq!(lines(&dir).last().unwrap()["type"], "session_end");
    }
}
