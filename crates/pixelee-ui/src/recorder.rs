// SPDX-License-Identifier: GPL-2.0-only

//! The session recorder in the desktop: input, widget paths, commands, edits, site, tool,
//! views and screenshots go to a [`pixelee_recorder::Recorder`], and Help > Mark a Problem
//! adds notes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use egui::accesskit::{Node, NodeId, Role, TreeUpdate};
use egui::{Context, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect};
use pixelee_core::Image;
use pixelee_editor::Session;
use pixelee_editor::observer::{self, Observer};
use pixelee_recorder::{
    Button, Clock, EditorPoint, Event, LocalTime, Mods, MouseKind, Recorder, RecorderPrefs,
    SessionInfo, ShotReason, SiteContext, WidgetLevel, widget_path,
};
use serde_json::{Value, json};

/// The longest note Mark a Problem takes, in characters.
pub(crate) const NOTE_LIMIT: usize = 512;
pub(crate) const RECORDING_ON: &str =
    "Session recording ON (local only, Help > Open Session Recordings Folder)";
pub(crate) const RECORDING_OFF: &str = "Session recording OFF";
pub(crate) const PROBLEM_MARKED: &str = "Problem marked in the session recording";
pub(crate) const NOTE_FAILED: &str = "Could not write the note (recording is off)";
pub(crate) const RECORDING_IS_OFF: &str = "Session recording is off (Help > Record Session)";
/// How often views are polled.
pub(crate) const VIEW_POLL_MS: u64 = 100;
/// How long after the last input views are still polled.
pub(crate) const IDLE_STOP_MS: u64 = 1500;

/// The monotonic clock and the local time from SDL, or UTC where SDL cannot give it.
pub(crate) struct SystemClock {
    start: Instant,
}

impl SystemClock {
    pub(crate) fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn local(&self) -> LocalTime {
        let stamp = crate::dialogs::versions::now_stamp();
        LocalTime {
            year: stamp.year,
            month: stamp.month,
            day: stamp.day,
            hour: stamp.hour,
            minute: stamp.minute,
            second: stamp.second,
        }
    }
}

/// A clock of any kind, shared with the desktop, so tests can give a manual one.
pub(crate) struct AnyClock(Rc<dyn Clock>);

impl Clock for AnyClock {
    fn now_ms(&self) -> u64 {
        self.0.now_ms()
    }

    fn local(&self) -> LocalTime {
        self.0.local()
    }
}

/// The recorder's preferences from settings.json's `session_recorder`, with the defaults for
/// what is missing.
pub(crate) fn prefs_from_json(value: &Value) -> RecorderPrefs {
    let defaults = RecorderPrefs::default();
    RecorderPrefs {
        enabled: value["enabled"].as_bool().unwrap_or(defaults.enabled),
        screenshots: value["screenshots"]
            .as_bool()
            .unwrap_or(defaults.screenshots),
        max_size_mb: value["max_size_mb"]
            .as_i64()
            .and_then(|size| i32::try_from(size).ok())
            .unwrap_or(defaults.max_size_mb),
    }
}

pub(crate) fn prefs_to_json(prefs: RecorderPrefs) -> Value {
    json!({
        "enabled": prefs.enabled,
        "screenshots": prefs.screenshots,
        "max_size_mb": prefs.max_size_mb,
    })
}

/// The site as the recorder writes it.
pub(crate) fn site_context(site: &observer::Site) -> SiteContext {
    SiteContext {
        file: site.file.clone(),
        size: site.size.map(|(width, height)| [width, height]),
        layer: site.layer.clone(),
        frame: site.frame,
        tool: site.tool.clone(),
    }
}

/// Where the active canvas is, in points, to find the sprite pixel under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CanvasMap {
    /// The canvas area.
    pub(crate) viewport: Rect,
    /// The sprite's top-left corner.
    pub(crate) origin: Pos2,
    /// Points per sprite pixel on each axis.
    pub(crate) scale: [f32; 2],
    pub(crate) zoom: f64,
}

impl CanvasMap {
    /// The editor point at `pos`, when it is over the canvas. The pixel is not clamped to the
    /// sprite.
    pub(crate) fn point(&self, pos: Pos2) -> Option<EditorPoint> {
        self.viewport.contains(pos).then(|| EditorPoint {
            sprite: [
                ((pos.x - self.origin.x) / self.scale[0]).floor() as i32,
                ((pos.y - self.origin.y) / self.scale[1]).floor() as i32,
            ],
            zoom: self.zoom,
            active: true,
            face: None,
        })
    }
}

/// The AccessKit tree of the last frame, for widget paths.
#[derive(Debug, Default)]
pub(crate) struct WidgetTree {
    nodes: HashMap<NodeId, Node>,
    parents: HashMap<NodeId, NodeId>,
    focus: Option<NodeId>,
}

impl WidgetTree {
    pub(crate) fn new(update: TreeUpdate) -> Self {
        let mut parents = HashMap::new();
        for (id, node) in &update.nodes {
            for child in node.children() {
                parents.insert(*child, *id);
            }
        }
        Self {
            focus: Some(update.focus),
            nodes: update.nodes.into_iter().collect(),
            parents,
        }
    }

    fn depth(&self, mut id: NodeId) -> usize {
        let mut depth = 0;
        while let Some(parent) = self.parents.get(&id) {
            id = *parent;
            depth += 1;
        }
        depth
    }

    /// The deepest node whose bounds hold `pos`, the smallest when two are as deep.
    fn at(&self, pos: Pos2) -> Option<NodeId> {
        self.nodes
            .iter()
            .filter_map(|(id, node)| {
                let bounds = node.bounds()?;
                let (x, y) = (f64::from(pos.x), f64::from(pos.y));
                (bounds.x0 <= x && x < bounds.x1 && bounds.y0 <= y && y < bounds.y1).then(|| {
                    let area = (bounds.x1 - bounds.x0) * (bounds.y1 - bounds.y0);
                    (self.depth(*id), -area, *id)
                })
            })
            .max_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|(_, _, id)| id)
    }

    /// The path of `id` and its named ancestors, up to four levels.
    fn path(&self, id: NodeId) -> Option<String> {
        let mut names = Vec::new();
        let mut current = Some(id);
        while let Some(id) = current {
            if let Some(node) = self.nodes.get(&id) {
                let label = node.label().unwrap_or_default();
                let container = matches!(node.role(), Role::GenericContainer | Role::Unknown);
                if !(container && label.is_empty()) {
                    names.push((
                        format!("{:?}", node.role()),
                        label.to_owned(),
                        is_entry(node),
                    ));
                }
            }
            current = self.parents.get(&id).copied();
        }
        let levels: Vec<WidgetLevel<'_>> = names
            .iter()
            .map(|(class, text, entry)| WidgetLevel {
                class,
                id: "",
                text,
                entry: *entry,
            })
            .collect();
        (!levels.is_empty()).then(|| widget_path(&levels))
    }

    pub(crate) fn path_at(&self, pos: Pos2) -> Option<String> {
        self.at(pos).and_then(|id| self.path(id))
    }

    pub(crate) fn focus_path(&self) -> Option<String> {
        self.focus
            .filter(|id| self.parents.contains_key(id))
            .and_then(|id| self.path(id))
    }
}

fn is_entry(node: &Node) -> bool {
    matches!(
        node.role(),
        Role::TextInput
            | Role::MultilineTextInput
            | Role::SearchInput
            | Role::PasswordInput
            | Role::EmailInput
            | Role::NumberInput
            | Role::PhoneNumberInput
            | Role::UrlInput
    )
}

fn mods(modifiers: Modifiers) -> Mods {
    Mods {
        ctrl: modifiers.ctrl,
        shift: modifiers.shift,
        alt: modifiers.alt,
        cmd: modifiers.mac_cmd,
    }
}

fn button(button: PointerButton) -> Button {
    match button {
        PointerButton::Primary => Button::Left,
        PointerButton::Secondary => Button::Right,
        PointerButton::Middle => Button::Middle,
        PointerButton::Extra1 => Button::X1,
        PointerButton::Extra2 => Button::X2,
    }
}

/// The shortcut text of `key` with `modifiers`, such as `Ctrl+Z`.
fn key_text(modifiers: Modifiers, key: Key) -> String {
    egui::KeyboardShortcut::new(modifiers, key)
        .format(&egui::ModifierNames::NAMES, cfg!(target_os = "macos"))
}

/// The modifiers held in `modifiers`, such as `Ctrl+Shift`.
fn modifier_text(modifiers: Modifiers) -> String {
    let mac = cfg!(target_os = "macos");
    [
        (modifiers.ctrl && !(mac && modifiers.command), "Ctrl"),
        (modifiers.mac_cmd, "Cmd"),
        (modifiers.alt, "Alt"),
        (modifiers.shift, "Shift"),
    ]
    .into_iter()
    .filter_map(|(held, name)| held.then_some(name))
    .collect::<Vec<_>>()
    .join("+")
}

/// What the desktop asks of the recorder after a frame's input.
pub(crate) struct StudioRecorder {
    recorder: Recorder<AnyClock>,
    root: PathBuf,
    clock: Rc<dyn Clock>,
    observer: Observer,
    tree: WidgetTree,
    pointer: Option<Pos2>,
    modifiers: Modifiers,
    last_input: Option<u64>,
    last_poll: Option<u64>,
}

impl StudioRecorder {
    /// A recorder writing under `root`, reading the time from `clock`.
    pub(crate) fn new(
        root: &Path,
        prefs: RecorderPrefs,
        blocked: bool,
        screen: Option<(u32, u32, f64)>,
        clock: Rc<dyn Clock>,
    ) -> Self {
        let info = SessionInfo {
            app: crate::NAME.to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            screen,
        };
        Self {
            recorder: Recorder::new(root, prefs, blocked, info, AnyClock(clock.clone())),
            root: root.to_owned(),
            clock,
            observer: Observer::new(),
            tree: WidgetTree::default(),
            pointer: None,
            modifiers: Modifiers::NONE,
            last_input: None,
            last_poll: None,
        }
    }

    pub(crate) fn prefs(&self) -> RecorderPrefs {
        self.recorder.prefs()
    }

    /// Whether events are recorded now.
    pub(crate) fn active(&self) -> bool {
        self.recorder.active()
    }

    /// The usage folder sessions are written in.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    #[cfg(test)]
    pub(crate) fn session_dir(&self) -> Option<&Path> {
        self.recorder.session_dir()
    }

    /// Record Session: flips the preference and gives the tip.
    pub(crate) fn toggle(&mut self) -> &'static str {
        let on = !self.recorder.prefs().enabled;
        self.recorder.set_enabled(on);
        if on { RECORDING_ON } else { RECORDING_OFF }
    }

    /// Writes a marked problem with the site as its context and gives the tip.
    pub(crate) fn note(&mut self, text: &str, site: &observer::Site) -> &'static str {
        if self.recorder.note(text, &site_context(site)) {
            PROBLEM_MARKED
        } else {
            NOTE_FAILED
        }
    }

    /// Keeps the frame's AccessKit tree for the next frame's widget paths.
    pub(crate) fn set_tree(&mut self, update: Option<TreeUpdate>) {
        self.tree = update.map(WidgetTree::new).unwrap_or_default();
    }

    /// Records a frame's input, given in points, before the frame runs.
    pub(crate) fn input(
        &mut self,
        events: &[egui::Event],
        pixels_per_point: f32,
        canvas: Option<CanvasMap>,
    ) {
        if !self.active() {
            return;
        }
        let pixels = |pos: Pos2| {
            [
                (pos.x * pixels_per_point).round() as i32,
                (pos.y * pixels_per_point).round() as i32,
            ]
        };
        let editor = |pos: Pos2| canvas.and_then(|canvas| canvas.point(pos));
        let now = self.clock.now_ms();
        for (index, event) in events.iter().enumerate() {
            let recorded = match event {
                egui::Event::PointerButton {
                    pos,
                    button: which,
                    pressed,
                    modifiers,
                } => {
                    self.pointer = Some(*pos);
                    Some(Event::Mouse {
                        kind: if *pressed {
                            MouseKind::Down
                        } else {
                            MouseKind::Up
                        },
                        button: button(*which),
                        pos: pixels(*pos),
                        mods: mods(*modifiers),
                        widget: self.tree.path_at(*pos),
                        editor: editor(*pos),
                    })
                }
                egui::Event::PointerMoved(pos) => {
                    self.pointer = Some(*pos);
                    Some(Event::Drag {
                        pos: pixels(*pos),
                        widget: self.tree.path_at(*pos),
                        editor: editor(*pos),
                    })
                }
                egui::Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } => self.pointer.map(|pos| Event::Wheel {
                    delta: [delta.x.round() as i32, delta.y.round() as i32],
                    precise: *unit == MouseWheelUnit::Point,
                    pos: pixels(pos),
                    mods: mods(*modifiers),
                    widget: self.tree.path_at(pos),
                    editor: editor(pos),
                }),
                egui::Event::Zoom(factor) => Some(Event::Magnify {
                    amount: f64::from(*factor) - 1.0,
                }),
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } => Some(Event::Key {
                    key: key_text(*modifiers, *key),
                    char: typed_char(&events[index + 1..]),
                    repeat: u32::from(*repeat),
                    focus: self.tree.focus_path(),
                    modifier_only: false,
                }),
                egui::Event::ModifiersChanged(modifiers) => {
                    let pressed = modifiers.ctrl && !self.modifiers.ctrl
                        || modifiers.shift && !self.modifiers.shift
                        || modifiers.alt && !self.modifiers.alt
                        || modifiers.mac_cmd && !self.modifiers.mac_cmd;
                    self.modifiers = *modifiers;
                    pressed.then(|| Event::Key {
                        key: modifier_text(*modifiers),
                        char: None,
                        repeat: 0,
                        focus: self.tree.focus_path(),
                        modifier_only: true,
                    })
                }
                _ => None,
            };
            if let Some(recorded) = recorded {
                if !matches!(recorded, Event::Drag { .. }) {
                    self.last_input = Some(now);
                }
                self.recorder.record(recorded);
            }
        }
    }

    /// Reports a command about to run.
    pub(crate) fn command(&mut self, id: &str, name: &str) {
        if self.active() {
            self.observer.command(id, name, &[], false);
            self.flush();
        }
    }

    /// A command finished: asks for a screenshot.
    pub(crate) fn command_finished(&mut self) {
        if self.active() {
            self.last_input = Some(self.clock.now_ms());
        }
        self.recorder.command_finished();
    }

    /// Follows the active document's edits, the site and the tool.
    pub(crate) fn observe(&mut self, active: Option<(u64, &Session)>, site: observer::Site) {
        if let Some(tool) = &site.tool {
            self.observer.tool(tool);
        }
        self.observer.follow(active);
        self.observer.site(site);
        self.flush();
    }

    fn flush(&mut self) {
        for event in self.observer.take() {
            let recorded = match event {
                observer::Event::Command {
                    id,
                    name,
                    params,
                    canceled,
                } => Event::Command {
                    id,
                    name,
                    params: params.into_iter().collect(),
                    canceled,
                },
                observer::Event::Edit { label } => Event::Edit { label },
                observer::Event::Site(site) => Event::Site(site_context(&site)),
                observer::Event::Tool { tool } => Event::Tool { tool },
                observer::Event::View(view) => Event::View {
                    editor: 0,
                    zoom: view.zoom,
                    scroll: [view.scroll.0, view.scroll.1],
                    face: view.face,
                },
            };
            self.recorder.record(recorded);
        }
    }

    /// Polls the active view's zoom and scroll, at most every [`VIEW_POLL_MS`]. The first
    /// sighting of each view is its baseline.
    pub(crate) fn poll_view(&mut self, view: u64, zoom: f64, scroll: [i32; 2]) {
        let now = self.clock.now_ms();
        if !self.active()
            || self
                .last_poll
                .is_some_and(|last| now.saturating_sub(last) < VIEW_POLL_MS)
        {
            return;
        }
        self.last_poll = Some(now);
        self.recorder.record(Event::View {
            editor: view,
            zoom,
            scroll,
            face: None,
        });
    }

    /// The screenshot due now, if any.
    pub(crate) fn shot_due(&mut self) -> Option<ShotReason> {
        self.recorder.shot_due()
    }

    pub(crate) fn submit_shot(&mut self, reason: ShotReason, image: Image) -> bool {
        self.recorder.submit_shot(reason, image)
    }

    /// How soon the desktop should run again with no input: soon while a screenshot is
    /// pending, every [`VIEW_POLL_MS`] for [`IDLE_STOP_MS`] after input, else never.
    pub(crate) fn wake_in(&self) -> Option<Duration> {
        if !self.active() {
            return None;
        }
        if self.recorder.shot_pending() {
            return Some(Duration::from_millis(50));
        }
        let now = self.clock.now_ms();
        self.last_input
            .filter(|last| now.saturating_sub(*last) <= IDLE_STOP_MS)
            .map(|_| Duration::from_millis(VIEW_POLL_MS))
    }

    /// Ends the run: drains the screenshots and writes `session_end`.
    pub(crate) fn shutdown(&mut self) {
        self.recorder.shutdown();
    }
}

/// The character typed with a key: the next text event's, when it is one character and comes
/// before the next key.
fn typed_char(rest: &[egui::Event]) -> Option<char> {
    for event in rest {
        match event {
            egui::Event::Text(text) => {
                let mut chars = text.chars();
                return match (chars.next(), chars.next()) {
                    (Some(c), None) => Some(c),
                    _ => None,
                };
            }
            egui::Event::Key { pressed: true, .. } => return None,
            _ => {}
        }
    }
    None
}

/// What the Mark a Problem dialog was answered with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ProblemAnswer {
    Save(String),
    Cancel,
}

/// The Mark a Problem dialog.
#[derive(Debug, Default)]
pub(crate) struct ProblemDialog {
    text: String,
    focused: bool,
}

impl ProblemDialog {
    #[cfg(test)]
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Types into the entry, which takes at most [`NOTE_LIMIT`] characters.
    #[cfg(test)]
    pub(crate) fn set_text(&mut self, text: &str) {
        self.text = text.chars().take(NOTE_LIMIT).collect();
    }

    pub(crate) fn show(&mut self, ctx: &Context) -> Option<ProblemAnswer> {
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("mark-problem")).show(ctx, |ui| {
            ui.heading("Mark a Problem");
            ui.label("What did you expect, and what happened instead?");
            let entry = ui.add(
                egui::TextEdit::singleline(&mut self.text)
                    .char_limit(NOTE_LIMIT)
                    .desired_width(320.0),
            );
            if !self.focused {
                entry.request_focus();
                self.focused = true;
            }
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    answer = Some(ProblemAnswer::Save(self.text.clone()));
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(ProblemAnswer::Cancel);
                }
            });
        });
        let (enter, escape) = ctx.input(|input| {
            (
                input.key_pressed(Key::Enter),
                input.key_pressed(Key::Escape),
            )
        });
        if answer.is_none() && enter {
            answer = Some(ProblemAnswer::Save(self.text.clone()));
        }
        if answer.is_none() && escape {
            answer = Some(ProblemAnswer::Cancel);
        }
        answer
    }
}

/// Submits a screenshot read back from the window.
pub(crate) fn submit_screen(
    recorder: &mut StudioRecorder,
    reason: ShotReason,
    screen: &egui::ColorImage,
) -> bool {
    let (Ok(width), Ok(height)) = (
        u16::try_from(screen.resolution()[0]),
        u16::try_from(screen.resolution()[1]),
    ) else {
        return false;
    };
    let bytes = screen.as_raw().to_vec();
    match Image::from_bytes(width, height, pixelee_core::Depth::Rgba, bytes) {
        Ok(image) => recorder.submit_shot(reason, image),
        Err(_) => false,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use egui::accesskit::{Rect as NodeRect, TreeId, TreeInfo};
    use pixelee_recorder::ManualClock;

    pub(crate) fn clock() -> ManualClock {
        ManualClock::new(
            1_000,
            LocalTime {
                year: 2027,
                month: 1,
                day: 2,
                hour: 9,
                minute: 30,
                second: 0,
            },
        )
    }

    pub(crate) fn recorder(
        root: &Path,
        prefs: RecorderPrefs,
        blocked: bool,
    ) -> (StudioRecorder, ManualClock) {
        let clock = clock();
        let recorder = StudioRecorder::new(
            root,
            prefs,
            blocked,
            Some((800, 600, 1.0)),
            Rc::new(clock.clone()),
        );
        (recorder, clock)
    }

    /// The lines written so far, by type and value.
    pub(crate) fn lines(recorder: &StudioRecorder) -> Vec<Value> {
        let Some(dir) = recorder.session_dir() else {
            return Vec::new();
        };
        std::fs::read_to_string(dir.join(pixelee_recorder::EVENTS_FILE))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    pub(crate) fn types(lines: &[Value]) -> Vec<String> {
        lines
            .iter()
            .map(|line| line["type"].as_str().unwrap().to_owned())
            .collect()
    }

    fn key(key: Key, modifiers: Modifiers, repeat: bool, pressed: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat,
            modifiers,
        }
    }

    fn press(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers {
                alt: false,
                ctrl: true,
                shift: true,
                mac_cmd: false,
                command: true,
            },
        }
    }

    #[test]
    fn recorder_input_filter_rules() {
        let dir = tempfile::tempdir().unwrap();
        let (mut recorder, clock) = recorder(dir.path(), RecorderPrefs::default(), false);
        let at = Pos2::new(10.0, 20.0);
        recorder.input(
            &[
                egui::Event::PointerMoved(at),
                key(Key::A, Modifiers::NONE, false, false),
            ],
            2.0,
            None,
        );
        assert!(lines(&recorder).is_empty());
        recorder.input(&[press(at, true)], 2.0, None);
        for step in [0, 30, 70] {
            clock.advance(step);
            recorder.input(
                &[egui::Event::PointerMoved(Pos2::new(11.3, 20.4))],
                2.0,
                None,
            );
        }
        recorder.input(&[press(at, false)], 2.0, None);
        recorder.input(
            &[
                egui::Event::ModifiersChanged(Modifiers::CTRL),
                key(Key::Z, Modifiers::CTRL, false, true),
                egui::Event::ModifiersChanged(Modifiers::NONE),
                key(Key::B, Modifiers::NONE, false, true),
                egui::Event::Text("b".into()),
                key(Key::B, Modifiers::NONE, true, true),
                key(Key::B, Modifiers::NONE, false, false),
                egui::Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, -0.6),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Modifiers::NONE,
                },
                egui::Event::Zoom(1.5),
            ],
            2.0,
            None,
        );
        let lines = lines(&recorder);
        assert_eq!(
            types(&lines),
            [
                "session_start",
                "mouse_down",
                "drag",
                "drag",
                "mouse_up",
                "key",
                "key",
                "key",
                "key",
                "wheel",
                "magnify"
            ]
        );
        assert_eq!(lines[1]["pos"], json!([20, 40]));
        assert_eq!(lines[1]["button"], "left");
        assert_eq!(lines[1]["mods"], json!(["ctrl", "shift"]));
        assert_eq!(lines[2]["pos"], json!([23, 41]));
        assert_eq!(lines[5]["key"], "Ctrl");
        assert_eq!(lines[6]["key"], key_text(Modifiers::CTRL, Key::Z));
        assert_eq!(lines[7]["key"], "B");
        assert_eq!(lines[7]["char"], "b");
        assert_eq!(lines[8]["repeat"], 1);
        assert_eq!(lines[8].get("char"), None);
        assert_eq!(lines[9]["delta"], json!([0, -1]));
        assert_eq!(lines[9]["precise"], false);
        assert_eq!(lines[9]["pos"], json!([20, 40]));
        assert_eq!(lines[10]["amount"], 0.5);

        // Modifier-only keys and repeats ask for no screenshot.
        let dir = tempfile::tempdir().unwrap();
        let (mut recorder, clock) = self::recorder(dir.path(), RecorderPrefs::default(), false);
        recorder.input(
            &[
                egui::Event::ModifiersChanged(Modifiers::SHIFT),
                egui::Event::ModifiersChanged(Modifiers::SHIFT | Modifiers::ALT),
                egui::Event::ModifiersChanged(Modifiers::ALT),
                key(Key::B, Modifiers::NONE, true, true),
            ],
            1.0,
            None,
        );
        assert_eq!(
            self::lines(&recorder)
                .iter()
                .filter_map(|line| line["key"].as_str().map(str::to_owned))
                .collect::<Vec<_>>(),
            ["Shift", "Alt+Shift", "B"]
        );
        clock.advance(1_000);
        assert_eq!(recorder.shot_due(), None);
        recorder.input(&[key(Key::B, Modifiers::NONE, false, true)], 1.0, None);
        clock.advance(1_000);
        assert_eq!(recorder.shot_due(), Some(ShotReason::Key));
        // A wheel turn before the pointer was seen has no position and is not recorded.
        let dir = tempfile::tempdir().unwrap();
        let (mut fresh, _) = self::recorder(dir.path(), RecorderPrefs::default(), false);
        fresh.input(
            &[egui::Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: egui::vec2(1.0, 2.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            }],
            1.0,
            None,
        );
        assert!(self::lines(&fresh).is_empty());
    }

    #[test]
    fn typed_char_takes_the_next_single_character() {
        let text = |t: &str| egui::Event::Text(t.into());
        assert_eq!(typed_char(&[text("x")]), Some('x'));
        assert_eq!(typed_char(&[text("xy")]), None);
        assert_eq!(
            typed_char(&[egui::Event::PointerGone, text("é")]),
            Some('é')
        );
        assert_eq!(
            typed_char(&[key(Key::C, Modifiers::NONE, false, true), text("c")]),
            None
        );
        assert_eq!(
            typed_char(&[key(Key::C, Modifiers::NONE, false, false), text("c")]),
            Some('c')
        );
        assert_eq!(typed_char(&[]), None);
    }

    fn node(role: Role, label: &str, bounds: [f64; 4], children: &[u64]) -> Node {
        let mut node = Node::new(role);
        if !label.is_empty() {
            node.set_label(label);
        }
        node.set_bounds(NodeRect {
            x0: bounds[0],
            y0: bounds[1],
            x1: bounds[2],
            y1: bounds[3],
        });
        node.set_children(children.iter().map(|id| NodeId(*id)).collect::<Vec<_>>());
        node
    }

    pub(crate) fn tree(focus: u64) -> TreeUpdate {
        TreeUpdate {
            nodes: vec![
                (
                    NodeId(1),
                    node(Role::Window, "", [0.0, 0.0, 800.0, 600.0], &[2]),
                ),
                (
                    NodeId(2),
                    node(
                        Role::GenericContainer,
                        "",
                        [0.0, 0.0, 400.0, 300.0],
                        &[3, 6],
                    ),
                ),
                (
                    NodeId(3),
                    node(Role::Group, "Options", [0.0, 0.0, 300.0, 200.0], &[4, 5]),
                ),
                (
                    NodeId(4),
                    node(
                        Role::Button,
                        "Confirm the long-winded dialog now",
                        [10.0, 10.0, 90.0, 30.0],
                        &[],
                    ),
                ),
                (
                    NodeId(5),
                    node(Role::TextInput, "secret", [10.0, 40.0, 190.0, 60.0], &[7]),
                ),
                (
                    NodeId(6),
                    node(Role::CheckBox, "Grid", [0.0, 0.0, 400.0, 300.0], &[]),
                ),
                (
                    NodeId(7),
                    node(Role::GenericContainer, "", [12.0, 42.0, 20.0, 50.0], &[]),
                ),
            ],
            tree: Some(TreeInfo::new(NodeId(1))),
            tree_id: TreeId::ROOT,
            focus: NodeId(focus),
        }
    }

    #[test]
    fn recorder_widget_path_format() {
        let tree = WidgetTree::new(tree(5));
        assert_eq!(
            tree.path_at(Pos2::new(20.0, 20.0)).as_deref(),
            Some("Window > Group:Options > Button:Confirm the long-winded ...")
        );
        assert_eq!(
            tree.path_at(Pos2::new(15.0, 45.0)).as_deref(),
            Some("Window > Group:Options > TextInput")
        );
        assert_eq!(
            tree.focus_path().as_deref(),
            Some("Window > Group:Options > TextInput")
        );
        // The smaller of two nodes as deep wins; the window has no parent.
        assert_eq!(
            tree.path_at(Pos2::new(350.0, 250.0)).as_deref(),
            Some("Window > CheckBox:Grid")
        );
        assert_eq!(
            tree.path_at(Pos2::new(700.0, 500.0)).as_deref(),
            Some("Window")
        );
        assert_eq!(tree.path_at(Pos2::new(900.0, 500.0)), None);
        assert_eq!(WidgetTree::new(self::tree(1)).focus_path(), None);
        assert_eq!(WidgetTree::default().path_at(Pos2::ZERO), None);
        // Depth wins over area: a child can be larger than its parent.
        let layered = WidgetTree::new(TreeUpdate {
            nodes: vec![
                (
                    NodeId(1),
                    node(Role::Window, "", [0.0, 0.0, 100.0, 100.0], &[2, 3, 5]),
                ),
                (
                    NodeId(2),
                    node(Role::Group, "Small", [0.0, 0.0, 10.0, 10.0], &[4]),
                ),
                (
                    NodeId(3),
                    node(Role::Group, "Wide", [0.0, 0.0, 40.0, 40.0], &[]),
                ),
                (
                    NodeId(4),
                    node(Role::Button, "Big", [0.0, 0.0, 60.0, 12.0], &[]),
                ),
                (
                    NodeId(5),
                    node(Role::Group, "Corner", [15.0, 15.0, 25.0, 25.0], &[]),
                ),
            ],
            tree: Some(TreeInfo::new(NodeId(1))),
            tree_id: TreeId::ROOT,
            focus: NodeId(1),
        });
        assert_eq!(
            layered.path_at(Pos2::new(5.0, 5.0)).as_deref(),
            Some("Window > Group:Small > Button:Big")
        );
        assert_eq!(
            layered.path_at(Pos2::new(20.0, 20.0)).as_deref(),
            Some("Window > Group:Corner")
        );
        let deep = WidgetTree::new(TreeUpdate {
            nodes: (1..=6)
                .map(|id| {
                    let children: Vec<u64> = if id < 6 { vec![id + 1] } else { vec![] };
                    (
                        NodeId(id),
                        node(
                            Role::Group,
                            &format!("g{id}"),
                            [0.0, 0.0, 9.0, 9.0],
                            &children,
                        ),
                    )
                })
                .collect(),
            tree: Some(TreeInfo::new(NodeId(1))),
            tree_id: TreeId::ROOT,
            focus: NodeId(1),
        });
        assert_eq!(
            deep.path_at(Pos2::new(1.0, 1.0)).as_deref(),
            Some("Group:g3 > Group:g4 > Group:g5 > Group:g6")
        );
        // Input uses the tree of the last frame.
        let dir = tempfile::tempdir().unwrap();
        let (mut recorder, _) = recorder(dir.path(), RecorderPrefs::default(), false);
        recorder.set_tree(Some(self::tree(5)));
        recorder.input(
            &[
                press(Pos2::new(20.0, 20.0), true),
                key(Key::A, Modifiers::NONE, false, true),
            ],
            1.0,
            None,
        );
        let lines = lines(&recorder);
        assert_eq!(
            lines[1]["widget"],
            "Window > Group:Options > Button:Confirm the long-winded ..."
        );
        assert_eq!(lines[2]["focus"], "Window > Group:Options > TextInput");
        recorder.set_tree(None);
        recorder.input(&[press(Pos2::new(20.0, 20.0), false)], 1.0, None);
        assert_eq!(self::lines(&recorder)[3].get("widget"), None);
    }

    #[test]
    fn recorder_editor_point_over_the_canvas() {
        let canvas = CanvasMap {
            viewport: Rect::from_min_max(Pos2::new(100.0, 50.0), Pos2::new(500.0, 450.0)),
            origin: Pos2::new(200.0, 100.0),
            scale: [4.0, 8.0],
            zoom: 4.0,
        };
        let point = canvas.point(Pos2::new(110.0, 118.0)).unwrap();
        assert_eq!(point.sprite, [-23, 2]);
        assert_eq!((point.zoom, point.active, point.face), (4.0, true, None));
        assert_eq!(canvas.point(Pos2::new(99.0, 118.0)), None);
        let dir = tempfile::tempdir().unwrap();
        let (mut recorder, _) = recorder(dir.path(), RecorderPrefs::default(), false);
        recorder.input(&[press(Pos2::new(210.0, 110.0), true)], 1.0, Some(canvas));
        assert_eq!(
            lines(&recorder)[1]["editor"],
            json!({"active": true, "sprite": [2, 1], "zoom": 4.0})
        );
    }

    #[test]
    fn recorder_view_events_poll_with_baseline() {
        let dir = tempfile::tempdir().unwrap();
        let (mut recorder, clock) = recorder(dir.path(), RecorderPrefs::default(), false);
        recorder.poll_view(3, 2.0, [0, 0]);
        clock.advance(50);
        recorder.poll_view(3, 4.0, [0, 0]);
        assert!(lines(&recorder).is_empty());
        clock.advance(50);
        recorder.poll_view(3, 4.0, [5, -6]);
        assert_eq!(types(&lines(&recorder)), ["session_start", "view"]);
        clock.advance(100);
        recorder.poll_view(3, 4.0, [5, -6]);
        clock.advance(100);
        recorder.poll_view(4, 1.0, [0, 0]);
        let lines = lines(&recorder);
        assert_eq!(types(&lines), ["session_start", "view"]);
        assert_eq!(lines[1]["zoom"], 4.0);
        assert_eq!(lines[1]["scroll"], json!([5, -6]));
    }

    #[test]
    fn recorder_wakes_for_screenshots_and_recent_input() {
        let dir = tempfile::tempdir().unwrap();
        let (mut recorder, clock) = recorder(dir.path(), RecorderPrefs::default(), false);
        assert_eq!(recorder.wake_in(), None);
        recorder.input(&[press(Pos2::ZERO, true)], 1.0, None);
        assert_eq!(
            recorder.wake_in(),
            Some(Duration::from_millis(VIEW_POLL_MS))
        );
        clock.advance(IDLE_STOP_MS);
        assert_eq!(
            recorder.wake_in(),
            Some(Duration::from_millis(VIEW_POLL_MS))
        );
        clock.advance(1);
        assert_eq!(recorder.wake_in(), None);
        recorder.input(&[press(Pos2::ZERO, false)], 1.0, None);
        assert_eq!(recorder.wake_in(), Some(Duration::from_millis(50)));
        clock.advance(10_000);
        assert_eq!(recorder.shot_due(), Some(ShotReason::MouseUp));
        assert_eq!(recorder.wake_in(), None);
        // A drag alone does not keep views polling.
        recorder.input(&[egui::Event::PointerMoved(Pos2::ZERO)], 1.0, None);
        assert_eq!(recorder.wake_in(), None);
        clock.advance(10_000);
        recorder.command_finished();
        assert_eq!(recorder.wake_in(), Some(Duration::from_millis(50)));
        // A command keeps views polling after its screenshot.
        clock.advance(pixelee_recorder::SHOT_DELAY_MS);
        assert_eq!(recorder.shot_due(), Some(ShotReason::Command));
        assert_eq!(
            recorder.wake_in(),
            Some(Duration::from_millis(VIEW_POLL_MS))
        );
        recorder.toggle();
        assert_eq!(recorder.wake_in(), None);
        recorder.command_finished();
        recorder.input(&[press(Pos2::ZERO, true)], 1.0, None);
        assert_eq!(types(&lines(&recorder)).last().unwrap(), "recorder_off");
    }

    #[test]
    fn recorder_prefs_round_trip_through_settings() {
        assert_eq!(prefs_from_json(&Value::Null), RecorderPrefs::default());
        let prefs = RecorderPrefs {
            enabled: false,
            screenshots: false,
            max_size_mb: 60,
        };
        assert_eq!(prefs_from_json(&prefs_to_json(prefs)), prefs);
        assert_eq!(
            prefs_to_json(prefs),
            json!({"enabled": false, "screenshots": false, "max_size_mb": 60})
        );
        assert_eq!(
            prefs_from_json(&json!({"max_size_mb": 1e12, "enabled": "no"})),
            RecorderPrefs::default()
        );
    }

    #[test]
    fn screenshots_are_read_back_as_rgba_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let (mut recorder, _) = recorder(dir.path(), RecorderPrefs::default(), false);
        let screen = egui::ColorImage::new([3, 2], vec![egui::Color32::RED; 6]);
        assert!(submit_screen(&mut recorder, ShotReason::Key, &screen));
        let wide = egui::ColorImage::new([70_000, 1], vec![egui::Color32::RED; 70_000]);
        assert!(!submit_screen(&mut recorder, ShotReason::Key, &wide));
        let lines = lines(&recorder);
        assert_eq!(lines[1]["size"], json!([3, 2]));
        recorder.shutdown();
        let png = std::fs::read(recorder.session_dir().unwrap().join("shots/000001.png")).unwrap();
        let sprite = pixelee_codecs::Project::from_bytes("png", png)
            .unwrap()
            .sprite;
        assert_eq!((sprite.width, sprite.height), (3, 2));
        let clock = SystemClock::new();
        assert!(clock.local().year >= 2024);
        assert!(clock.now_ms() < 60_000);
    }
}
