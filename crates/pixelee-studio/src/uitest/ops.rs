// SPDX-License-Identifier: GPL-2.0-only

//! The H03 ops of the UI test server: injected input as timed steps, the
//! widget tree, find, the cursor shape, screenshots and the active cel.

use pixelee_ui::{InputEvent, Key, Mods, PointerButton, Screenshot, UiHost, Widget};
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The default pause between injected steps.
const STEP_MS: f64 = 16.0;
/// How long after the request a screenshot is taken.
const SHOT_DELAY: Duration = Duration::from_millis(80);
/// How long the window has to give a screenshot.
const SHOT_TIMEOUT: Duration = Duration::from_secs(2);

pub(super) enum Action {
    Inject(InputEvent),
    Screenshot(PathBuf),
}

/// An op's steps, each run a delay after the one before it.
pub(super) struct Plan {
    steps: VecDeque<(Duration, Action)>,
    next_at: Instant,
    fields: Map<String, Value>,
    shot: Option<(PathBuf, Instant)>,
}

impl Plan {
    fn new(start: Instant, fields: Map<String, Value>, steps: Vec<(Duration, Action)>) -> Self {
        let steps = VecDeque::from(steps);
        let next_at = start + steps.front().map_or(Duration::ZERO, |(delay, _)| *delay);
        Self {
            steps,
            next_at,
            fields,
            shot: None,
        }
    }

    /// Runs the steps that are due; returns the result once every step has run.
    pub(super) fn run(
        &mut self,
        now: Instant,
        host: &mut dyn UiHost,
    ) -> Option<(bool, Map<String, Value>)> {
        loop {
            if let Some((path, deadline)) = &self.shot {
                match host.take_screenshot() {
                    Some(shot) => {
                        let path = path.clone();
                        self.shot = None;
                        match save_screenshot(&path, &shot, host.scale()) {
                            Ok(fields) => {
                                self.fields.insert("screenshot".into(), fields);
                            }
                            Err(error) => return Some((false, error_fields(error))),
                        }
                        self.next_at = now + self.steps.front().map_or(Duration::ZERO, |s| s.0);
                    }
                    None if now >= *deadline => {
                        return Some((false, error_fields("no screenshot".into())));
                    }
                    None => return None,
                }
            }
            if self.steps.is_empty() {
                return Some((true, std::mem::take(&mut self.fields)));
            }
            if now < self.next_at {
                return None;
            }
            let (_, action) = self.steps.pop_front().expect("a step is due");
            match action {
                Action::Inject(event) => host.inject(event),
                Action::Screenshot(path) => {
                    host.request_screenshot();
                    self.shot = Some((path, now + SHOT_TIMEOUT));
                }
            }
            if let Some((delay, _)) = self.steps.front() {
                self.next_at = now + *delay;
            }
        }
    }
}

fn error_fields(error: String) -> Map<String, Value> {
    Map::from_iter([("error".into(), error.into())])
}

/// What an H03 op does: answers at once, or runs a plan.
pub(super) enum Outcome {
    Done(bool, Map<String, Value>),
    Plan(Plan),
}

/// Runs `op` when it is one of the H03 ops.
pub(super) fn run(
    op: &str,
    request: &Map<String, Value>,
    now: Instant,
    host: &mut dyn UiHost,
) -> Option<Outcome> {
    let result = match op {
        "ui" => Ok(Outcome::Done(true, widget_tree(request, host))),
        "find" => find_op(request, host).map(|fields| Outcome::Done(true, fields)),
        "cursor" => Ok(Outcome::Done(
            true,
            Map::from_iter([("shape".into(), host.cursor_shape().into())]),
        )),
        "active_cel_screen" => {
            let mut fields = Map::new();
            if let Some(rect) = host.active_cel_screen() {
                fields.insert("bounds".into(), rect_json(rect));
                fields.insert("scale".into(), host.scale().into());
            }
            Ok(Outcome::Done(true, fields))
        }
        "screenshot" => match request.get("path").and_then(Value::as_str) {
            Some(path) if !path.is_empty() => Ok(Outcome::Plan(Plan::new(
                now,
                Map::new(),
                vec![(SHOT_DELAY, Action::Screenshot(PathBuf::from(path)))],
            ))),
            _ => Err("screenshot needs 'path'".to_owned()),
        },
        "mouse_move" | "mouse_down" | "mouse_up" | "click" | "click_widget" | "double_click"
        | "wheel" => pointer_op(op, request, host)
            .map(|(fields, steps)| Outcome::Plan(Plan::new(now, fields, steps))),
        "drag" => drag_op(request).map(|steps| Outcome::Plan(Plan::new(now, Map::new(), steps))),
        "key" => key_op(request).map(|steps| Outcome::Plan(Plan::new(now, Map::new(), steps))),
        "type" => type_op(request).map(|steps| Outcome::Plan(Plan::new(now, Map::new(), steps))),
        _ => return None,
    };
    Some(result.unwrap_or_else(|error| Outcome::Done(false, error_fields(error))))
}

fn step_ms(request: &Map<String, Value>) -> Duration {
    let ms = request
        .get("stepMs")
        .and_then(Value::as_f64)
        .unwrap_or(STEP_MS);
    Duration::from_secs_f64(ms.max(0.0) / 1000.0)
}

/// `mods` as a string such as `ctrl+shift`, or a list of names, matched by substring.
pub(super) fn mods_of(request: &Map<String, Value>) -> Mods {
    let text = match request.get("mods") {
        Some(Value::String(text)) => text.to_ascii_lowercase(),
        Some(Value::Array(names)) => names
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("+")
            .to_ascii_lowercase(),
        _ => String::new(),
    };
    Mods {
        shift: text.contains("shift"),
        ctrl: text.contains("ctrl"),
        alt: text.contains("alt"),
    }
}

fn button_of(request: &Map<String, Value>) -> Result<PointerButton, String> {
    match request.get("button").and_then(Value::as_str).unwrap_or("") {
        "" | "left" => Ok(PointerButton::Left),
        "right" => Ok(PointerButton::Right),
        "middle" => Ok(PointerButton::Middle),
        other => Err(format!("unknown button '{other}'")),
    }
}

fn number(request: &Map<String, Value>, key: &str) -> Option<f32> {
    request.get(key).and_then(Value::as_f64).map(|n| n as f32)
}

/// A node with the widgets under it, in tree order.
fn walk<'a>(widget: &'a Widget, out: &mut Vec<&'a Widget>) {
    out.push(widget);
    for child in &widget.children {
        walk(child, out);
    }
}

struct Selector<'a> {
    text: Option<&'a str>,
    wid: Option<&'a str>,
    cls: Option<&'a str>,
    nth: usize,
}

impl<'a> Selector<'a> {
    fn of(request: &'a Map<String, Value>) -> Self {
        let text = |key| {
            request
                .get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        };
        Self {
            text: text("text"),
            wid: text("wid"),
            cls: text("cls"),
            nth: request
                .get("nth")
                .and_then(Value::as_u64)
                .map_or(0, |n| n as usize),
        }
    }

    fn given(&self) -> bool {
        self.text.is_some() || self.wid.is_some() || self.cls.is_some()
    }

    fn matches(&self, widget: &Widget) -> bool {
        widget.visible
            && self.given()
            && self.text.is_none_or(|text| widget.text == text)
            && self.wid.is_none_or(|wid| widget.id.to_string() == wid)
            && self.cls.is_none_or(|cls| widget.role.contains(cls))
    }

    fn find<'w>(&self, roots: &'w [Widget]) -> Vec<&'w Widget> {
        let mut all = Vec::new();
        for root in roots {
            walk(root, &mut all);
        }
        all.retain(|widget| self.matches(widget));
        all
    }
}

fn rect_json(rect: [f32; 4]) -> Value {
    json!(rect.map(|n| n.round() as i64))
}

fn widget_json(widget: &Widget, depth: usize, max_depth: usize, all: bool, scale: f32) -> Value {
    let mut node = Map::new();
    node.insert("cls".into(), widget.role.clone().into());
    node.insert("id".into(), widget.id.to_string().into());
    if !widget.text.is_empty() {
        node.insert("text".into(), widget.text.clone().into());
    }
    if let Some(value) = &widget.value {
        node.insert("value".into(), value.clone().into());
    }
    node.insert("rect".into(), rect_json(widget.rect));
    node.insert("screen".into(), rect_json(widget.rect.map(|n| n * scale)));
    node.insert("visible".into(), widget.visible.into());
    node.insert("enabled".into(), widget.enabled.into());
    if widget.selected {
        node.insert("selected".into(), true.into());
    }
    if widget.focus {
        node.insert("focus".into(), true.into());
    }
    if depth < max_depth {
        let children: Vec<Value> = widget
            .children
            .iter()
            .filter(|child| all || child.visible)
            .map(|child| widget_json(child, depth + 1, max_depth, all, scale))
            .collect();
        if !children.is_empty() {
            node.insert("children".into(), children.into());
        }
    }
    Value::Object(node)
}

/// The `ui` op.
fn widget_tree(request: &Map<String, Value>, host: &dyn UiHost) -> Map<String, Value> {
    let all = request.get("all").and_then(Value::as_bool).unwrap_or(false);
    let max_depth = request
        .get("maxDepth")
        .and_then(Value::as_u64)
        .map_or(40, |n| n as usize);
    let scale = host.scale();
    let windows: Vec<Value> = host
        .widgets()
        .iter()
        .filter(|widget| all || widget.visible)
        .map(|widget| widget_json(widget, 0, max_depth, all, scale))
        .collect();
    Map::from_iter([
        ("windows".into(), windows.into()),
        ("shape".into(), host.cursor_shape().into()),
        ("screen".into(), rect_json(host.screen_rect())),
    ])
}

fn find_op(request: &Map<String, Value>, host: &dyn UiHost) -> Result<Map<String, Value>, String> {
    let selector = Selector::of(request);
    if !selector.given() {
        return Err("find needs text, wid or cls".into());
    }
    let widgets = host.widgets();
    let matches: Vec<Value> = selector
        .find(&widgets)
        .into_iter()
        .map(|widget| {
            json!({
                "cls": widget.role,
                "text": widget.text,
                "id": widget.id.to_string(),
                "selected": widget.selected,
                "enabled": widget.enabled,
                "rect": rect_json(widget.rect),
            })
        })
        .collect();
    Ok(Map::from_iter([("matches".into(), matches.into())]))
}

/// The point an op aims at: `x` and `y`, or the centre of the selector's match, with the
/// `widget` field for a match.
fn target(
    request: &Map<String, Value>,
    host: &dyn UiHost,
) -> Result<([f32; 2], Map<String, Value>), String> {
    if let (Some(x), Some(y)) = (number(request, "x"), number(request, "y")) {
        return Ok(([x, y], Map::new()));
    }
    let selector = Selector::of(request);
    let widgets = host.widgets();
    let found = selector.find(&widgets);
    let widget = found
        .get(selector.nth)
        .ok_or_else(|| format!("widget not found (matches: {})", found.len()))?;
    let [x, y, w, h] = widget.rect;
    let fields = Map::from_iter([(
        "widget".into(),
        json!({ "cls": widget.role, "text": widget.text, "rect": rect_json(widget.rect) }),
    )]);
    Ok(([x + w / 2.0, y + h / 2.0], fields))
}

type Steps = Vec<(Duration, Action)>;

fn inject(delay: Duration, event: InputEvent) -> (Duration, Action) {
    (delay, Action::Inject(event))
}

/// Two moves `step` apart, since a first move alone may not refresh hover state.
fn move_twice(pos: [f32; 2], mods: Mods, step: Duration) -> Steps {
    vec![
        inject(Duration::ZERO, InputEvent::PointerMove { pos, mods }),
        inject(step, InputEvent::PointerMove { pos, mods }),
    ]
}

/// Releases modifiers an op held, so they never stick to the next op.
fn release(steps: &mut Steps, mods: Mods) {
    if mods.any() {
        steps.push(inject(
            Duration::ZERO,
            InputEvent::Modifiers(Mods::default()),
        ));
    }
}

fn pointer_op(
    op: &str,
    request: &Map<String, Value>,
    host: &dyn UiHost,
) -> Result<(Map<String, Value>, Steps), String> {
    let mods = mods_of(request);
    let button = button_of(request)?;
    let step = step_ms(request);
    let (pos, fields) = target(request, host)?;
    let press = |pressed| InputEvent::PointerButton {
        pos,
        button,
        pressed,
        mods,
    };
    let mut steps = move_twice(pos, mods, step);
    match op {
        "mouse_down" => steps.push(inject(step, press(true))),
        "mouse_up" => steps.push(inject(step, press(false))),
        "click" | "click_widget" | "double_click" => {
            steps.push(inject(step * 2, press(true)));
            steps.push(inject(step * 2, press(false)));
            if op == "double_click" {
                steps.push(inject(step, press(true)));
                steps.push(inject(step, press(false)));
            }
        }
        "wheel" => {
            let delta = [
                number(request, "dx").unwrap_or(0.0),
                number(request, "dy").unwrap_or(0.0),
            ];
            steps.push(inject(step * 2, InputEvent::Wheel { pos, delta, mods }));
        }
        _ => {}
    }
    release(&mut steps, mods);
    Ok((fields, steps))
}

fn drag_op(request: &Map<String, Value>) -> Result<Steps, String> {
    let mods = mods_of(request);
    let button = button_of(request)?;
    let step = step_ms(request);
    let point = |x: &str, y: &str| {
        [
            number(request, x).unwrap_or(0.0),
            number(request, y).unwrap_or(0.0),
        ]
    };
    let mut points = vec![point("x1", "y1")];
    if let Some(via) = request.get("via").and_then(Value::as_array) {
        for p in via {
            let at = |i: usize| p.get(i).and_then(Value::as_f64).unwrap_or(0.0) as f32;
            points.push([at(0), at(1)]);
        }
    }
    points.push(point("x2", "y2"));
    let per_segment = request
        .get("steps")
        .and_then(Value::as_u64)
        .unwrap_or(8)
        .max(1) as u32;
    let (first, last) = (points[0], points[points.len() - 1]);
    let press = |pos, pressed| InputEvent::PointerButton {
        pos,
        button,
        pressed,
        mods,
    };
    let mut steps = move_twice(first, mods, step);
    steps.push(inject(step * 3, press(first, true)));
    for pair in points.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        for s in 1..=per_segment {
            let t = s as f32 / per_segment as f32;
            let pos = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            steps.push(inject(step, InputEvent::PointerMove { pos, mods }));
        }
    }
    steps.push(inject(step * 3, press(last, false)));
    release(&mut steps, mods);
    Ok(steps)
}

/// The key a name stands for, with the character it types.
pub(super) fn key_from_name(name: &str) -> Option<(Key, Option<char>)> {
    let lower = name.to_ascii_lowercase();
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        let key = match c.to_ascii_lowercase() {
            letter @ 'a'..='z' => Some(Key::Letter(letter)),
            digit @ '0'..='9' => Some(Key::Digit(digit as u8 - b'0')),
            ' ' => Some(Key::Space),
            '-' => Some(Key::Minus),
            '=' => Some(Key::Equals),
            ';' => Some(Key::Semicolon),
            '.' => Some(Key::Period),
            _ => None,
        };
        if let Some(key) = key {
            return Some((key, Some(c)));
        }
    }
    if let Some(number) = lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok())
        && (1..=12).contains(&number)
    {
        return Some((Key::F(number), None));
    }
    let named = match lower.as_str() {
        "enter" | "return" => (Key::Enter, None),
        "esc" | "escape" => (Key::Escape, None),
        "tab" => (Key::Tab, None),
        "space" => (Key::Space, Some(' ')),
        "backspace" => (Key::Backspace, None),
        "delete" | "del" => (Key::Delete, None),
        "home" => (Key::Home, None),
        "end" => (Key::End, None),
        "pageup" => (Key::PageUp, None),
        "pagedown" => (Key::PageDown, None),
        "left" => (Key::Left, None),
        "right" => (Key::Right, None),
        "up" => (Key::Up, None),
        "down" => (Key::Down, None),
        "minus" => (Key::Minus, Some('-')),
        "equals" => (Key::Equals, Some('=')),
        _ => return None,
    };
    Some(named)
}

fn key_op(request: &Map<String, Value>) -> Result<Steps, String> {
    let name = request.get("key").and_then(Value::as_str).unwrap_or("");
    let (key, text) = key_from_name(name).ok_or_else(|| format!("unknown key '{name}'"))?;
    let mut mods = mods_of(request);
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && c.is_ascii_uppercase()
    {
        mods.shift = true;
    }
    let step = step_ms(request);
    let event = |pressed| InputEvent::Key {
        key,
        pressed,
        text,
        mods,
    };
    let mut steps = vec![
        inject(Duration::ZERO, event(true)),
        inject(step * 2, event(false)),
    ];
    release(&mut steps, mods);
    Ok(steps)
}

fn type_op(request: &Map<String, Value>) -> Result<Steps, String> {
    let text = request.get("text").and_then(Value::as_str).unwrap_or("");
    let step = step_ms(request);
    let mut steps = Vec::new();
    let mut held = false;
    for c in text.chars() {
        let key = match c {
            '\n' => Some((Key::Enter, None)),
            '\t' => Some((Key::Tab, None)),
            c if c.is_control() => return Err(format!("cannot type U+{:04X}", c as u32)),
            c => key_from_name(&c.to_string()),
        };
        match key {
            Some((key, text)) => {
                let mods = Mods {
                    shift: c.is_ascii_uppercase(),
                    ..Mods::default()
                };
                held |= mods.any();
                let event = |pressed| InputEvent::Key {
                    key,
                    pressed,
                    text,
                    mods,
                };
                steps.push(inject(step, event(true)));
                steps.push(inject(step, event(false)));
            }
            None => steps.push(inject(step, InputEvent::Text(c.to_string()))),
        }
    }
    if held {
        steps.push(inject(
            Duration::ZERO,
            InputEvent::Modifiers(Mods::default()),
        ));
    }
    Ok(steps)
}

/// Saves the window's picture at `path` in the format of its extension.
fn save_screenshot(path: &Path, shot: &Screenshot, scale: f32) -> Result<Value, String> {
    let (Ok(width), Ok(height)) = (u16::try_from(shot.width), u16::try_from(shot.height)) else {
        return Err("screenshot is too large".into());
    };
    let mut rgba = shot.rgba.clone();
    for pixel in rgba.chunks_exact_mut(4) {
        pixel[3] = 255;
    }
    let image = pixelee_core::Image::from_bytes(width, height, pixelee_core::Depth::Rgba, rgba)
        .map_err(|error| error.to_string())?;
    let sprite = pixelee_core::Sprite::from_image(image).map_err(|error| error.to_string())?;
    pixelee_codecs::Project::new(sprite)
        .save(path)
        .map_err(|error| format!("could not save the screenshot: {error}"))?;
    Ok(json!({
        "path": path.display().to_string(),
        "width": shot.width,
        "height": shot.height,
        "scale": scale,
        "saveResult": 0,
    }))
}
