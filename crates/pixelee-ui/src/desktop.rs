// SPDX-License-Identifier: GPL-2.0-only

mod canvas;

use crate::command::{COMMANDS, Command, Group, Modifiers as ShortcutModifiers};
use crate::{APP_ID, NAME, Result};
use canvas::Canvas;
use egui::{
    Align2, Color32, DroppedFile, FontData, FontDefinitions, FontFamily, Key, Modifiers, Pos2,
    Rect, Sense, Stroke, StrokeKind, Vec2,
};
use pixelee_codecs::{
    Format, FormatId, Project, encode_frame_bytes, extension, format_by_id, read_extensions,
};
use pixelee_core::{Depth, Image, Rgba, Sprite};
use pixelee_editor::{Feedback, Point, Tool};
use sdl3::VideoSubsystem;
use sdl3::event::{Event, WindowEvent};
use sdl3::keyboard::{Keycode, Mod, Scancode};
use sdl3::mouse::{Cursor, MouseButton, MouseWheelDirection, SystemCursor};
use sdl3::pixels::PixelFormat;
use sdl3::surface::Surface;
use sdl3::video::{GLProfile, SwapInterval, Window};
use std::collections::HashMap;
use std::ffi::CString;
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ACCENT: Color32 = Color32::from_rgb(169, 236, 164);
const MUTED: Color32 = Color32::from_rgb(156, 175, 168);
const CANVAS: Color32 = Color32::from_rgb(17, 25, 23);
const MAX_FONT_BYTES: u64 = 32 * 1024 * 1024;
const COLORS: [Rgba; 16] = [
    [23, 32, 40, 255],
    [48, 62, 66, 255],
    [91, 113, 105, 255],
    [239, 238, 224, 255],
    [169, 236, 164, 255],
    [74, 157, 120, 255],
    [50, 100, 92, 255],
    [95, 163, 191, 255],
    [91, 112, 185, 255],
    [115, 84, 149, 255],
    [181, 111, 160, 255],
    [237, 136, 128, 255],
    [195, 87, 91, 255],
    [252, 173, 122, 255],
    [245, 212, 135, 255],
    [178, 131, 89, 255],
];

#[derive(Debug)]
struct SdlDroppedFile(PathBuf);

impl DroppedFile for SdlDroppedFile {
    fn path(&self) -> &Path {
        &self.0
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn bytes(&self) -> std::result::Result<Vec<u8>, String> {
        fs::read(&self.0).map_err(|error| error.to_string())
    }
}

/// Runs a script using the studio host and returns any editor change.
pub type ScriptRunner =
    fn(&Path, Option<&Path>, &mut pixelee_editor::Document) -> Result<Option<pixelee_editor::Edit>>;

pub fn run(paths: Vec<PathBuf>, script_runner: Option<ScriptRunner>) -> Result<()> {
    let _ = sdl3::hint::set("SDL_APP_ID", APP_ID);
    let _ = sdl3::hint::set("SDL_APP_NAME", NAME);

    let sdl = sdl3::init().map_err(|error| error.to_string())?;
    let video = sdl.video().map_err(|error| error.to_string())?;
    video
        .gl_load_library_default()
        .map_err(|error| error.to_string())?;

    let (mut window, _gl_context) = create_gl_window(&video)?;
    let _ = video.gl_set_swap_interval(SwapInterval::VSync);

    let gl = pixelee_platform::create_glow_context(&video)
        .map_err(|error| format!("OpenGL initialization failed: {error}"))?;
    let mut painter = egui_glow::Painter::new(Arc::clone(&gl), "", None, true)
        .map_err(|error| format!("egui_glow initialization failed: {error}"))?;

    let egui_ctx = egui::Context::default();
    let font_warning = load_fonts(&egui_ctx);
    apply_theme(&egui_ctx);

    let next_repaint: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(Some(Instant::now())));
    let repaint_signal = Arc::clone(&next_repaint);
    egui_ctx.set_request_repaint_callback(move |info| {
        schedule_repaint(&repaint_signal, info.delay, Instant::now());
    });

    let mut editor = Editor::new(paths, Some(video.clone()), script_runner);
    if let Some(warning) = font_warning {
        editor.append_status(&warning);
    }

    let mut event_pump = sdl.event_pump().map_err(|error| error.to_string())?;
    let start = Instant::now();
    let mut modifiers = Modifiers::NONE;
    let mut raw_input = egui::RawInput::default();
    let mut cursors: HashMap<SystemCursor, Cursor> = HashMap::new();
    let mut active_cursor: Option<SystemCursor> = None;
    let mut text_input_active = false;
    let mut ime_preedit_active = false;
    let mut pending_redraw = true;

    loop {
        let now = Instant::now();
        let due = next_repaint.lock().ok().and_then(|guard| *guard);
        if due.is_some_and(|target| target <= now) {
            pending_redraw = true;
        }
        let wait_timeout = if pending_redraw {
            Duration::ZERO
        } else if let Some(target) = due {
            target
                .saturating_duration_since(now)
                .min(Duration::from_millis(250))
        } else {
            Duration::from_millis(250)
        };

        if wait_timeout.is_zero() {
            event_pump.pump_events();
        } else if let Some(first) = event_pump.wait_event_timeout(wait_timeout) {
            pending_redraw = true;
            handle_sdl_event(
                first,
                &window,
                &video,
                &mut modifiers,
                &mut raw_input,
                &mut editor.close_requested,
                &mut ime_preedit_active,
            );
        }

        for event in event_pump.poll_iter() {
            pending_redraw = true;
            handle_sdl_event(
                event,
                &window,
                &video,
                &mut modifiers,
                &mut raw_input,
                &mut editor.close_requested,
                &mut ime_preedit_active,
            );
        }

        if next_repaint
            .lock()
            .ok()
            .and_then(|guard| *guard)
            .is_some_and(|target| target <= Instant::now())
        {
            pending_redraw = true;
        }

        if !pending_redraw {
            continue;
        }
        pending_redraw = false;
        if let Ok(mut guard) = next_repaint.lock() {
            *guard = None;
        }

        let pixels_per_point = window.display_scale().max(1.0);
        let (w_px, h_px) = window.size_in_pixels();
        let w_px = w_px.max(1);
        let h_px = h_px.max(1);
        raw_input.screen_rect = Some(Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(
                w_px as f32 / pixels_per_point,
                h_px as f32 / pixels_per_point,
            ),
        ));
        raw_input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(pixels_per_point);
        raw_input.time = Some(start.elapsed().as_secs_f64());

        let full_output = egui_ctx.run_ui(raw_input.take(), |ui| {
            editor.ui(ui, Some(&window));
        });

        let now = Instant::now();
        for output in full_output.viewport_output.values() {
            schedule_repaint(&next_repaint, output.repaint_delay, now);
            if output.repaint_delay.is_zero() {
                pending_redraw = true;
            }
        }

        handle_platform_output(
            &sdl,
            &video,
            &mut window,
            &full_output.platform_output,
            &mut cursors,
            &mut active_cursor,
            &mut text_input_active,
        );

        let clipped_primitives =
            egui_ctx.tessellate(full_output.shapes, full_output.pixels_per_point);
        let mut textures_delta = full_output.textures_delta;
        painter.clear(
            [w_px, h_px],
            [17.0 / 255.0, 25.0 / 255.0, 23.0 / 255.0, 1.0],
        );
        painter.paint_and_update_textures(
            [w_px, h_px],
            full_output.pixels_per_point,
            &clipped_primitives,
            &mut textures_delta,
        );
        window.gl_swap_window();

        if editor.should_close {
            break;
        }
    }

    painter.destroy();
    Ok(())
}

fn schedule_repaint(slot: &Mutex<Option<Instant>>, delay: Duration, now: Instant) {
    if delay > Duration::from_secs(3600) {
        return;
    }
    let due = now + delay;
    if let Ok(mut guard) = slot.lock() {
        *guard = Some(guard.map_or(due, |prev| prev.min(due)));
    }
}

fn create_gl_window(video: &VideoSubsystem) -> Result<(Window, sdl3::video::GLContext)> {
    let apply_gl_attrs = |core: bool| {
        let gl_attr = video.gl_attr();
        gl_attr.reset();
        gl_attr.set_double_buffer(true);
        gl_attr.set_depth_size(0);
        gl_attr.set_stencil_size(0);
        if core {
            gl_attr.set_context_profile(GLProfile::Core);
            gl_attr.set_context_version(3, 2);
            #[cfg(target_os = "macos")]
            gl_attr.set_context_flags().forward_compatible().set();
        }
    };

    let build_window = || -> Result<Window> {
        let mut window = video
            .window(NAME, 1200, 780)
            .opengl()
            .resizable()
            .high_pixel_density()
            .build()
            .map_err(|error| error.to_string())?;
        let _ = window.set_minimum_size(750, 540);
        let mut rgba = icon_rgba();
        if let Ok(surface) = Surface::from_data(&mut rgba, 32, 32, 32 * 4, PixelFormat::RGBA32) {
            window.set_icon(&surface);
        }
        Ok(window)
    };

    apply_gl_attrs(true);
    let window = build_window()?;
    if let Ok(ctx) = window.gl_create_context() {
        window
            .gl_make_current(&ctx)
            .map_err(|error| error.to_string())?;
        return Ok((window, ctx));
    }

    drop(window);
    apply_gl_attrs(false);
    let window = build_window()?;
    let ctx = window
        .gl_create_context()
        .map_err(|error| error.to_string())?;
    window
        .gl_make_current(&ctx)
        .map_err(|error| error.to_string())?;
    Ok((window, ctx))
}

fn handle_sdl_event(
    event: Event,
    window: &Window,
    video: &VideoSubsystem,
    modifiers: &mut Modifiers,
    raw_input: &mut egui::RawInput,
    close_requested: &mut bool,
    ime_preedit_active: &mut bool,
) {
    let pointer_scale = window.pixel_density() / window.display_scale().max(1.0);
    let scale_pos = |x: f32, y: f32| Pos2::new(x * pointer_scale, y * pointer_scale);

    match event {
        Event::Quit { .. } => {
            *close_requested = true;
        }
        Event::Window {
            win_event: WindowEvent::CloseRequested,
            ..
        } => {
            *close_requested = true;
        }
        Event::Window {
            win_event: WindowEvent::MouseLeave,
            ..
        } => {
            raw_input.events.push(egui::Event::PointerGone);
        }
        Event::Window {
            win_event: WindowEvent::FocusGained,
            ..
        } => {
            raw_input.focused = true;
            raw_input.events.push(egui::Event::WindowFocused(true));
        }
        Event::Window {
            win_event: WindowEvent::FocusLost,
            ..
        } => {
            raw_input.focused = false;
            if *modifiers != Modifiers::NONE {
                *modifiers = Modifiers::NONE;
                raw_input
                    .events
                    .push(egui::Event::ModifiersChanged(*modifiers));
            }
            raw_input.events.push(egui::Event::WindowFocused(false));
        }
        Event::MouseMotion { x, y, .. } => {
            raw_input
                .events
                .push(egui::Event::PointerMoved(scale_pos(x, y)));
        }
        Event::MouseButtonDown {
            mouse_btn, x, y, ..
        } => {
            if let Some(button) = sdl_mouse_button_to_egui(mouse_btn) {
                raw_input.events.push(egui::Event::PointerButton {
                    pos: scale_pos(x, y),
                    button,
                    pressed: true,
                    modifiers: *modifiers,
                });
            }
        }
        Event::MouseButtonUp {
            mouse_btn, x, y, ..
        } => {
            if let Some(button) = sdl_mouse_button_to_egui(mouse_btn) {
                raw_input.events.push(egui::Event::PointerButton {
                    pos: scale_pos(x, y),
                    button,
                    pressed: false,
                    modifiers: *modifiers,
                });
            }
        }
        Event::MouseWheel {
            x, y, direction, ..
        } => {
            let (dx, dy) = match direction {
                MouseWheelDirection::Flipped => (-x, -y),
                _ => (x, y),
            };
            raw_input.events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: Vec2::new(dx, dy),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: *modifiers,
            });
        }
        Event::KeyDown {
            keycode,
            scancode,
            keymod,
            repeat,
            ..
        } => {
            let next_modifiers = sdl_modifiers_to_egui(keymod);
            if next_modifiers != *modifiers {
                *modifiers = next_modifiers;
                raw_input
                    .events
                    .push(egui::Event::ModifiersChanged(*modifiers));
            }
            let mapped = keycode
                .and_then(sdl_keycode_to_egui)
                .or_else(|| scancode.and_then(sdl_scancode_to_egui));
            let physical_key = scancode.and_then(sdl_scancode_to_egui);
            if let Some(key) = mapped {
                if !repeat && modifiers.command && !modifiers.shift && !modifiers.alt {
                    match key {
                        Key::C => raw_input.events.push(egui::Event::Copy),
                        Key::X => raw_input.events.push(egui::Event::Cut),
                        Key::V => {
                            if let Ok(Some(text)) = pixelee_platform::get_clipboard_text(video) {
                                raw_input.events.push(egui::Event::Paste(text));
                            }
                        }
                        _ => {}
                    }
                }
                raw_input.events.push(egui::Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    repeat,
                    modifiers: *modifiers,
                });
            }
        }
        Event::KeyUp {
            keycode,
            scancode,
            keymod,
            repeat,
            ..
        } => {
            let next_modifiers = sdl_modifiers_to_egui(keymod);
            if next_modifiers != *modifiers {
                *modifiers = next_modifiers;
                raw_input
                    .events
                    .push(egui::Event::ModifiersChanged(*modifiers));
            }
            let mapped = keycode
                .and_then(sdl_keycode_to_egui)
                .or_else(|| scancode.and_then(sdl_scancode_to_egui));
            let physical_key = scancode.and_then(sdl_scancode_to_egui);
            if let Some(key) = mapped {
                raw_input.events.push(egui::Event::Key {
                    key,
                    physical_key,
                    pressed: false,
                    repeat,
                    modifiers: *modifiers,
                });
            }
        }
        Event::TextInput { text, .. } => {
            if *ime_preedit_active {
                *ime_preedit_active = false;
                raw_input
                    .events
                    .push(egui::Event::Ime(egui::ImeEvent::Commit(text)));
            } else if !text.chars().all(char::is_control) {
                raw_input.events.push(egui::Event::Text(text));
            }
        }
        Event::TextEditing {
            text,
            start,
            length,
            ..
        } => {
            *ime_preedit_active = !text.is_empty();
            let active_range_chars = if start >= 0 && length >= 0 {
                let s = start as usize;
                let e = s.saturating_add(length as usize);
                (e <= text.chars().count()).then_some(s..e)
            } else {
                None
            };
            raw_input
                .events
                .push(egui::Event::Ime(egui::ImeEvent::Preedit {
                    text,
                    active_range_chars,
                }));
        }
        Event::DropFile { filename, .. } => {
            raw_input
                .dropped_files
                .push(Arc::new(SdlDroppedFile(PathBuf::from(filename))));
        }
        _ => {}
    }
}

fn handle_platform_output(
    sdl: &sdl3::Sdl,
    video: &VideoSubsystem,
    window: &mut Window,
    output: &egui::PlatformOutput,
    cursors: &mut HashMap<SystemCursor, Cursor>,
    active_cursor: &mut Option<SystemCursor>,
    text_input_active: &mut bool,
) {
    for command in &output.commands {
        if let egui::OutputCommand::CopyText(text) = command {
            let _ = pixelee_platform::set_clipboard_text(video, text);
        }
    }

    let mouse = sdl.mouse();
    if let Some(system_cursor) = egui_cursor_to_sdl(output.cursor_icon) {
        if !mouse.is_cursor_showing() {
            mouse.show_cursor(true);
        }
        if *active_cursor != Some(system_cursor) {
            if !cursors.contains_key(&system_cursor)
                && let Ok(cursor) = Cursor::from_system(system_cursor)
            {
                cursors.insert(system_cursor, cursor);
            }
            if let Some(cursor) = cursors.get(&system_cursor) {
                cursor.set();
                *active_cursor = Some(system_cursor);
            }
        }
    } else if mouse.is_cursor_showing() {
        mouse.show_cursor(false);
    }

    if let Some(ime) = output.ime {
        if !*text_input_active {
            video.text_input().start(window);
            *text_input_active = true;
        }
        let scale = window.display_scale().max(1.0) / window.pixel_density().max(1.0);
        let r = ime.cursor_rect;
        let rect = sdl3::rect::Rect::new(
            (r.min.x * scale).round() as i32,
            (r.min.y * scale).round() as i32,
            (r.width() * scale).round().max(1.0) as u32,
            (r.height() * scale).round().max(1.0) as u32,
        );
        video.text_input().set_rect(window, rect, 0);
    } else if *text_input_active {
        video.text_input().stop(window);
        *text_input_active = false;
    }
}

fn sdl_mouse_button_to_egui(button: MouseButton) -> Option<egui::PointerButton> {
    match button {
        MouseButton::Left => Some(egui::PointerButton::Primary),
        MouseButton::Right => Some(egui::PointerButton::Secondary),
        MouseButton::Middle => Some(egui::PointerButton::Middle),
        MouseButton::X1 => Some(egui::PointerButton::Extra1),
        MouseButton::X2 => Some(egui::PointerButton::Extra2),
        MouseButton::Unknown => None,
    }
}

fn sdl_modifiers_to_egui(keymod: Mod) -> Modifiers {
    let alt = keymod.intersects(Mod::LALTMOD | Mod::RALTMOD);
    let ctrl = keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
    let shift = keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
    let gui = keymod.intersects(Mod::LGUIMOD | Mod::RGUIMOD);
    Modifiers {
        alt,
        ctrl,
        shift,
        mac_cmd: cfg!(target_os = "macos") && gui,
        command: if cfg!(target_os = "macos") { gui } else { ctrl },
    }
}

fn sdl_keycode_to_egui(keycode: Keycode) -> Option<Key> {
    match keycode {
        Keycode::Down => Some(Key::ArrowDown),
        Keycode::Left => Some(Key::ArrowLeft),
        Keycode::Right => Some(Key::ArrowRight),
        Keycode::Up => Some(Key::ArrowUp),
        Keycode::Escape => Some(Key::Escape),
        Keycode::Tab => Some(Key::Tab),
        Keycode::Backspace => Some(Key::Backspace),
        Keycode::Return | Keycode::KpEnter | Keycode::Return2 => Some(Key::Enter),
        Keycode::Space | Keycode::KpSpace => Some(Key::Space),
        Keycode::Insert => Some(Key::Insert),
        Keycode::Delete => Some(Key::Delete),
        Keycode::Home => Some(Key::Home),
        Keycode::End => Some(Key::End),
        Keycode::PageUp => Some(Key::PageUp),
        Keycode::PageDown => Some(Key::PageDown),
        Keycode::Copy => Some(Key::Copy),
        Keycode::Cut => Some(Key::Cut),
        Keycode::Paste => Some(Key::Paste),
        Keycode::Colon | Keycode::KpColon => Some(Key::Colon),
        Keycode::Comma | Keycode::KpComma => Some(Key::Comma),
        Keycode::Backslash => Some(Key::Backslash),
        Keycode::Slash | Keycode::KpDivide => Some(Key::Slash),
        Keycode::Pipe | Keycode::KpVerticalBar => Some(Key::Pipe),
        Keycode::Question => Some(Key::Questionmark),
        Keycode::Exclaim | Keycode::KpExclam => Some(Key::Exclamationmark),
        Keycode::LeftBracket => Some(Key::OpenBracket),
        Keycode::RightBracket => Some(Key::CloseBracket),
        Keycode::LeftBrace | Keycode::KpLeftBrace => Some(Key::OpenCurlyBracket),
        Keycode::RightBrace | Keycode::KpRightBrace => Some(Key::CloseCurlyBracket),
        Keycode::Grave => Some(Key::Backtick),
        Keycode::Minus | Keycode::KpMinus => Some(Key::Minus),
        Keycode::Period | Keycode::KpPeriod => Some(Key::Period),
        Keycode::Plus | Keycode::KpPlus => Some(Key::Plus),
        Keycode::Equals | Keycode::KpEquals => Some(Key::Equals),
        Keycode::Semicolon => Some(Key::Semicolon),
        Keycode::Apostrophe => Some(Key::Quote),
        Keycode::_0 | Keycode::Kp0 => Some(Key::Num0),
        Keycode::_1 | Keycode::Kp1 => Some(Key::Num1),
        Keycode::_2 | Keycode::Kp2 => Some(Key::Num2),
        Keycode::_3 | Keycode::Kp3 => Some(Key::Num3),
        Keycode::_4 | Keycode::Kp4 => Some(Key::Num4),
        Keycode::_5 | Keycode::Kp5 => Some(Key::Num5),
        Keycode::_6 | Keycode::Kp6 => Some(Key::Num6),
        Keycode::_7 | Keycode::Kp7 => Some(Key::Num7),
        Keycode::_8 | Keycode::Kp8 => Some(Key::Num8),
        Keycode::_9 | Keycode::Kp9 => Some(Key::Num9),
        Keycode::A | Keycode::KpA => Some(Key::A),
        Keycode::B | Keycode::KpB => Some(Key::B),
        Keycode::C | Keycode::KpC => Some(Key::C),
        Keycode::D | Keycode::KpD => Some(Key::D),
        Keycode::E | Keycode::KpE => Some(Key::E),
        Keycode::F | Keycode::KpF => Some(Key::F),
        Keycode::G => Some(Key::G),
        Keycode::H => Some(Key::H),
        Keycode::I => Some(Key::I),
        Keycode::J => Some(Key::J),
        Keycode::K => Some(Key::K),
        Keycode::L => Some(Key::L),
        Keycode::M => Some(Key::M),
        Keycode::N => Some(Key::N),
        Keycode::O => Some(Key::O),
        Keycode::P => Some(Key::P),
        Keycode::Q => Some(Key::Q),
        Keycode::R => Some(Key::R),
        Keycode::S => Some(Key::S),
        Keycode::T => Some(Key::T),
        Keycode::U => Some(Key::U),
        Keycode::V => Some(Key::V),
        Keycode::W => Some(Key::W),
        Keycode::X => Some(Key::X),
        Keycode::Y => Some(Key::Y),
        Keycode::Z => Some(Key::Z),
        Keycode::F1 => Some(Key::F1),
        Keycode::F2 => Some(Key::F2),
        Keycode::F3 => Some(Key::F3),
        Keycode::F4 => Some(Key::F4),
        Keycode::F5 => Some(Key::F5),
        Keycode::F6 => Some(Key::F6),
        Keycode::F7 => Some(Key::F7),
        Keycode::F8 => Some(Key::F8),
        Keycode::F9 => Some(Key::F9),
        Keycode::F10 => Some(Key::F10),
        Keycode::F11 => Some(Key::F11),
        Keycode::F12 => Some(Key::F12),
        Keycode::F13 => Some(Key::F13),
        Keycode::F14 => Some(Key::F14),
        Keycode::F15 => Some(Key::F15),
        Keycode::F16 => Some(Key::F16),
        Keycode::F17 => Some(Key::F17),
        Keycode::F18 => Some(Key::F18),
        Keycode::F19 => Some(Key::F19),
        Keycode::F20 => Some(Key::F20),
        Keycode::F21 => Some(Key::F21),
        Keycode::F22 => Some(Key::F22),
        Keycode::F23 => Some(Key::F23),
        Keycode::F24 => Some(Key::F24),
        Keycode::AcBack => Some(Key::BrowserBack),
        _ => None,
    }
}

fn sdl_scancode_to_egui(scancode: Scancode) -> Option<Key> {
    match scancode {
        Scancode::Down => Some(Key::ArrowDown),
        Scancode::Left => Some(Key::ArrowLeft),
        Scancode::Right => Some(Key::ArrowRight),
        Scancode::Up => Some(Key::ArrowUp),
        Scancode::Escape => Some(Key::Escape),
        Scancode::Tab => Some(Key::Tab),
        Scancode::Backspace => Some(Key::Backspace),
        Scancode::Return | Scancode::KpEnter | Scancode::Return2 => Some(Key::Enter),
        Scancode::Space | Scancode::KpSpace => Some(Key::Space),
        Scancode::Insert => Some(Key::Insert),
        Scancode::Delete => Some(Key::Delete),
        Scancode::Home => Some(Key::Home),
        Scancode::End => Some(Key::End),
        Scancode::PageUp => Some(Key::PageUp),
        Scancode::PageDown => Some(Key::PageDown),
        Scancode::Comma | Scancode::KpComma => Some(Key::Comma),
        Scancode::Backslash => Some(Key::Backslash),
        Scancode::Slash | Scancode::KpDivide => Some(Key::Slash),
        Scancode::LeftBracket => Some(Key::OpenBracket),
        Scancode::RightBracket => Some(Key::CloseBracket),
        Scancode::Grave => Some(Key::Backtick),
        Scancode::Minus | Scancode::KpMinus => Some(Key::Minus),
        Scancode::Period | Scancode::KpPeriod => Some(Key::Period),
        Scancode::KpPlus => Some(Key::Plus),
        Scancode::Equals | Scancode::KpEquals => Some(Key::Equals),
        Scancode::Semicolon => Some(Key::Semicolon),
        Scancode::Apostrophe => Some(Key::Quote),
        Scancode::_0 | Scancode::Kp0 => Some(Key::Num0),
        Scancode::_1 | Scancode::Kp1 => Some(Key::Num1),
        Scancode::_2 | Scancode::Kp2 => Some(Key::Num2),
        Scancode::_3 | Scancode::Kp3 => Some(Key::Num3),
        Scancode::_4 | Scancode::Kp4 => Some(Key::Num4),
        Scancode::_5 | Scancode::Kp5 => Some(Key::Num5),
        Scancode::_6 | Scancode::Kp6 => Some(Key::Num6),
        Scancode::_7 | Scancode::Kp7 => Some(Key::Num7),
        Scancode::_8 | Scancode::Kp8 => Some(Key::Num8),
        Scancode::_9 | Scancode::Kp9 => Some(Key::Num9),
        Scancode::A => Some(Key::A),
        Scancode::B => Some(Key::B),
        Scancode::C => Some(Key::C),
        Scancode::D => Some(Key::D),
        Scancode::E => Some(Key::E),
        Scancode::F => Some(Key::F),
        Scancode::G => Some(Key::G),
        Scancode::H => Some(Key::H),
        Scancode::I => Some(Key::I),
        Scancode::J => Some(Key::J),
        Scancode::K => Some(Key::K),
        Scancode::L => Some(Key::L),
        Scancode::M => Some(Key::M),
        Scancode::N => Some(Key::N),
        Scancode::O => Some(Key::O),
        Scancode::P => Some(Key::P),
        Scancode::Q => Some(Key::Q),
        Scancode::R => Some(Key::R),
        Scancode::S => Some(Key::S),
        Scancode::T => Some(Key::T),
        Scancode::U => Some(Key::U),
        Scancode::V => Some(Key::V),
        Scancode::W => Some(Key::W),
        Scancode::X => Some(Key::X),
        Scancode::Y => Some(Key::Y),
        Scancode::Z => Some(Key::Z),
        Scancode::F1 => Some(Key::F1),
        Scancode::F2 => Some(Key::F2),
        Scancode::F3 => Some(Key::F3),
        Scancode::F4 => Some(Key::F4),
        Scancode::F5 => Some(Key::F5),
        Scancode::F6 => Some(Key::F6),
        Scancode::F7 => Some(Key::F7),
        Scancode::F8 => Some(Key::F8),
        Scancode::F9 => Some(Key::F9),
        Scancode::F10 => Some(Key::F10),
        Scancode::F11 => Some(Key::F11),
        Scancode::F12 => Some(Key::F12),
        Scancode::F13 => Some(Key::F13),
        Scancode::F14 => Some(Key::F14),
        Scancode::F15 => Some(Key::F15),
        Scancode::F16 => Some(Key::F16),
        Scancode::F17 => Some(Key::F17),
        Scancode::F18 => Some(Key::F18),
        Scancode::F19 => Some(Key::F19),
        Scancode::F20 => Some(Key::F20),
        Scancode::F21 => Some(Key::F21),
        Scancode::F22 => Some(Key::F22),
        Scancode::F23 => Some(Key::F23),
        Scancode::F24 => Some(Key::F24),
        _ => None,
    }
}

fn egui_cursor_to_sdl(icon: egui::CursorIcon) -> Option<SystemCursor> {
    match icon {
        egui::CursorIcon::None => None,
        egui::CursorIcon::Text => Some(SystemCursor::IBeam),
        egui::CursorIcon::PointingHand => Some(SystemCursor::Hand),
        egui::CursorIcon::Crosshair => Some(SystemCursor::Crosshair),
        egui::CursorIcon::Wait => Some(SystemCursor::Wait),
        egui::CursorIcon::Progress => Some(SystemCursor::WaitArrow),
        egui::CursorIcon::ResizeHorizontal | egui::CursorIcon::ResizeColumn => {
            Some(SystemCursor::SizeWE)
        }
        egui::CursorIcon::ResizeVertical | egui::CursorIcon::ResizeRow => {
            Some(SystemCursor::SizeNS)
        }
        egui::CursorIcon::ResizeNeSw
        | egui::CursorIcon::ResizeNorthEast
        | egui::CursorIcon::ResizeSouthWest => Some(SystemCursor::SizeNESW),
        egui::CursorIcon::ResizeNwSe
        | egui::CursorIcon::ResizeNorthWest
        | egui::CursorIcon::ResizeSouthEast => Some(SystemCursor::SizeNWSE),
        egui::CursorIcon::Move | egui::CursorIcon::AllScroll => Some(SystemCursor::SizeAll),
        egui::CursorIcon::NotAllowed | egui::CursorIcon::NoDrop => Some(SystemCursor::No),
        _ => Some(SystemCursor::Arrow),
    }
}

fn read_font_bytes(path: &Path) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_FONT_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_FONT_BYTES {
        return None;
    }
    Some(bytes)
}

fn bundled_font_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("data").join("fonts").join("font.ttf"));
        candidates.push(
            dir.join("..")
                .join("share")
                .join("pixelee-studio")
                .join("data")
                .join("fonts")
                .join("font.ttf"),
        );
        candidates.push(
            dir.join("..")
                .join("Resources")
                .join("data")
                .join("fonts")
                .join("font.ttf"),
        );
        for ancestor in dir.ancestors().take(6) {
            candidates.push(ancestor.join("data").join("fonts").join("font.ttf"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors().take(6) {
            candidates.push(ancestor.join("data").join("fonts").join("font.ttf"));
        }
    }
    candidates
}

fn system_fallback_font_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    #[cfg(target_os = "windows")]
    {
        let root = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:\\Windows"));
        let fonts = root.join("Fonts");
        paths.push(fonts.join("segoeui.ttf"));
        paths.push(fonts.join("arial.ttf"));
        paths.push(fonts.join("tahoma.ttf"));
    }
    #[cfg(target_os = "macos")]
    {
        paths.push(PathBuf::from("/System/Library/Fonts/SFNS.ttf"));
        paths.push(PathBuf::from(
            "/System/Library/Fonts/Supplemental/Arial.ttf",
        ));
        paths.push(PathBuf::from("/System/Library/Fonts/Helvetica.ttc"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        paths.push(PathBuf::from(
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ));
        paths.push(PathBuf::from("/usr/share/fonts/TTF/DejaVuSans.ttf"));
        paths.push(PathBuf::from(
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ));
        paths.push(PathBuf::from(
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        ));
    }
    paths
}

fn build_font_definitions(
    bundled_candidates: &[PathBuf],
    system_candidates: &[PathBuf],
) -> (FontDefinitions, Option<String>) {
    let mut fonts = FontDefinitions::default();

    let bundled = bundled_candidates
        .iter()
        .find_map(|path| read_font_bytes(path).map(|bytes| (path.clone(), bytes)));
    let system = system_candidates
        .iter()
        .find_map(|path| read_font_bytes(path));

    let mut installed = Vec::new();
    if let Some((_path, bytes)) = bundled {
        fonts.font_data.insert(
            "pixelee_ui".to_owned(),
            Arc::new(FontData::from_owned(bytes)),
        );
        installed.push("pixelee_ui".to_owned());
    }
    if let Some(bytes) = system {
        fonts.font_data.insert(
            "system_fallback".to_owned(),
            Arc::new(FontData::from_owned(bytes)),
        );
        installed.push("system_fallback".to_owned());
    }

    let warning = if !fonts.font_data.contains_key("pixelee_ui") {
        if installed.is_empty() {
            Some("Could not find data/fonts/font.ttf or a system fallback font.".to_owned())
        } else {
            Some("Using system fallback font (data/fonts/font.ttf not found on disk).".to_owned())
        }
    } else {
        None
    };

    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.insert(family, installed.clone());
    }
    (fonts, warning)
}

fn load_fonts(ctx: &egui::Context) -> Option<String> {
    let (fonts, warning) = build_font_definitions(
        &bundled_font_candidates(),
        &system_fallback_font_candidates(),
    );
    ctx.set_fonts(fonts);
    warning
}

fn icon_rgba() -> Vec<u8> {
    let glyph = [
        "........", ".#####..", ".##..##.", ".##..##.", ".#####..", ".##.....", ".##.....",
        "........",
    ];
    let mut rgba = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32_usize {
        for x in 0..32_usize {
            let color = if glyph[y / 4].as_bytes()[x / 4] == b'#' {
                [169, 236, 164, 255]
            } else {
                [27, 41, 36, 255]
            };
            rgba.extend_from_slice(&color);
        }
    }
    rgba
}

fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(28, 39, 35);
    visuals.window_fill = visuals.panel_fill;
    visuals.faint_bg_color = Color32::from_rgb(35, 49, 43);
    visuals.extreme_bg_color = CANVAS;
    visuals.selection.bg_fill = Color32::from_rgb(53, 98, 74);
    visuals.selection.stroke.color = ACCENT;
    visuals.hyperlink_color = ACCENT;
    ctx.set_visuals(visuals);
}

struct Document {
    path: Option<PathBuf>,
    editor: pixelee_editor::Document,
}

impl Document {
    fn new(project: Project, path: Option<PathBuf>) -> Self {
        Self {
            path,
            editor: pixelee_editor::Document::new(project),
        }
    }

    fn dirty(&self) -> bool {
        self.editor.session().dirty()
    }

    fn name(&self) -> String {
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_owned())
    }
}

struct Editor {
    documents: Vec<Document>,
    profile: Option<crate::profile::Profile>,
    active: usize,
    tools: Vec<Box<dyn Tool>>,
    tool: usize,
    color: Rgba,
    zoom: f32,
    canvas_cache: Canvas,
    onion: bool,
    playback: Option<Instant>,
    status: String,
    confirm_close: bool,
    close_approved: bool,
    close_requested: bool,
    should_close: bool,
    clipboard: Option<Image>,
    video: Option<VideoSubsystem>,
    script_runner: Option<ScriptRunner>,
}

impl Editor {
    fn new(
        paths: Vec<PathBuf>,
        video: Option<VideoSubsystem>,
        script_runner: Option<ScriptRunner>,
    ) -> Self {
        let (profile, profile_error) = match crate::profile::Profile::load() {
            Ok(profile) => (profile, String::new()),
            Err(error) => (
                None,
                format!("Could not import the editor profile. {error}"),
            ),
        };
        let zoom = profile.as_ref().map_or(8.0, |profile| profile.zoom);
        let onion = profile.as_ref().is_some_and(|profile| profile.onion);
        let mut app = Self {
            documents: Vec::new(),
            profile,
            active: 0,
            tools: pixelee_editor::tools::all(),
            tool: 0,
            color: COLORS[4],
            zoom,
            canvas_cache: Canvas::default(),
            onion,
            playback: None,
            status: profile_error,
            confirm_close: false,
            close_approved: false,
            close_requested: false,
            should_close: false,
            clipboard: None,
            video,
            script_runner,
        };
        for path in paths {
            app.open(path);
        }
        if app.documents.is_empty() {
            app.new_document();
        }
        app
    }

    fn append_status(&mut self, note: &str) {
        if self.status.is_empty() {
            self.status = note.to_owned();
        } else {
            self.status.push_str(" | ");
            self.status.push_str(note);
        }
    }

    fn doc(&self) -> &Document {
        &self.documents[self.active]
    }

    fn doc_mut(&mut self) -> &mut Document {
        &mut self.documents[self.active]
    }

    fn activate(&mut self, index: usize) {
        self.finish_gesture();
        self.active = index;
        self.playback = None;
        self.canvas_cache = Canvas::default();
    }

    fn new_document(&mut self) {
        let (width, height) = self
            .profile
            .as_ref()
            .map_or((32, 32), |profile| profile.dimensions);
        let mut sprite =
            Sprite::blank(width, height, Depth::Rgba).expect("configured canvas is valid");
        if let Some(profile) = &self.profile
            && let Ok(project) = Project::open(&profile.path.join("palettes").join("default.ase"))
            && !project.sprite.palette(0).is_empty()
        {
            sprite
                .palettes
                .insert(0, project.sprite.palette(0).to_vec());
        }
        self.documents
            .push(Document::new(Project::new(sprite), None));
        self.activate(self.documents.len() - 1);
    }

    fn open(&mut self, path: PathBuf) {
        if let Some(index) = self
            .documents
            .iter()
            .position(|doc| doc.path.as_ref() == Some(&path))
        {
            self.activate(index);
            return;
        }
        match Project::open(&path) {
            Ok(project) => {
                self.documents.push(Document::new(project, Some(path)));
                self.status.clear();
                self.activate(self.documents.len() - 1);
            }
            Err(error) => self.status = format!("Could not open {}. {error}", path.display()),
        }
    }

    fn open_dialog(&mut self, window: Option<&Window>) {
        let extensions = open_picker_extensions();
        let mut dialog = rfd::FileDialog::new().add_filter("Sprites and images", &extensions);
        if let Some(window) = window {
            dialog = dialog.set_parent(window);
        }
        if let Some(path) = dialog.pick_file() {
            self.open(path);
        }
    }

    fn save(&mut self, choose_path: bool, window: Option<&Window>) {
        self.finish_gesture();
        let ase = save_picker_format();
        let default_ext = ase.primary_extension();
        let existing = self
            .doc()
            .path
            .clone()
            .filter(|path| ase.supports_extension(&extension(path)));
        let destination = if choose_path || existing.is_none() {
            let name = self
                .doc()
                .path
                .as_ref()
                .and_then(|path| path.file_stem())
                .map_or_else(|| "sprite".into(), |name| name.to_string_lossy());
            let mut dialog = rfd::FileDialog::new()
                .add_filter(ase.name(), ase.extensions())
                .set_file_name(format!("{name}.{default_ext}"));
            if let Some(window) = window {
                dialog = dialog.set_parent(window);
            }
            dialog.save_file().map(|path| {
                if path.extension().is_none() {
                    path.with_extension(default_ext)
                } else {
                    path
                }
            })
        } else {
            existing
        };
        let Some(path) = destination else { return };
        if !ase.supports_extension(&extension(&path)) {
            self.status = "Choose an ASE or ASEPRITE filename to save the project.".into();
            return;
        }
        let doc = self.doc_mut();
        match doc.editor.session_mut().save_ase(&path) {
            Ok(()) => {
                doc.path = Some(path);
                self.status = format!("Saved {}", self.doc().name());
            }
            Err(error) => self.status = format!("Could not save {}. {error}", path.display()),
        }
    }

    fn run_script(&mut self, window: Option<&Window>) {
        let Some(run) = self.script_runner else {
            return;
        };
        self.finish_gesture();
        let mut dialog = rfd::FileDialog::new().add_filter("JavaScript", &["js"]);
        if let Some(window) = window {
            dialog = dialog.set_parent(window);
        }
        if let Some(profile) = &self.profile {
            dialog = dialog.set_directory(profile.path.join("scripts"));
        }
        let Some(path) = dialog.pick_file() else {
            return;
        };
        let doc = self.doc_mut();
        let result = run(&path, doc.path.as_deref(), &mut doc.editor);
        match result {
            Ok(edit) => {
                if let Some(edit) = edit {
                    self.canvas_cache.record(edit);
                }
                self.status = format!(
                    "Ran {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
            }
            Err(error) => self.status = error.to_string(),
        }
    }

    fn export_png(&mut self, window: Option<&Window>) {
        let png = export_picker_format();
        let ext = png.primary_extension();
        let name = self
            .doc()
            .path
            .as_ref()
            .and_then(|path| path.file_stem())
            .map_or_else(|| "sprite".into(), |name| name.to_string_lossy());
        let mut dialog = rfd::FileDialog::new()
            .add_filter(png.name(), png.extensions())
            .set_file_name(format!("{name}.{ext}"));
        if let Some(window) = window {
            dialog = dialog.set_parent(window);
        }
        let Some(path) = dialog.save_file() else {
            return;
        };
        let path = path.with_extension(ext);
        let doc = self.doc();
        match pixelee_codecs::save_frame(doc.editor.sprite(), doc.editor.frame(), &path) {
            Ok(()) => self.status = format!("Exported {}", path.display()),
            Err(error) => self.status = format!("Could not export PNG. {error}"),
        }
    }

    fn undo(&mut self, redo: bool) {
        self.finish_gesture();
        let doc = self.doc_mut();
        let edit = if redo {
            doc.editor.redo()
        } else {
            doc.editor.undo()
        };
        if let Some(edit) = edit {
            self.canvas_cache.record(edit);
        }
    }

    fn add_layer(&mut self) {
        self.finish_gesture();
        let doc = self.doc_mut();
        match doc.editor.add_layer() {
            Ok(edit) => self.canvas_cache.record(edit),
            Err(error) => self.status = error.to_string(),
        }
    }

    fn add_frame(&mut self) {
        self.finish_gesture();
        let doc = self.doc_mut();
        match doc.editor.add_frame() {
            Ok(edit) => self.canvas_cache.record(edit),
            Err(error) => self.status = error.to_string(),
        }
    }

    fn copy_selection(&mut self) {
        match self.doc().editor.copy() {
            Ok(image) => {
                if let Some(video) = &self.video
                    && let Ok(items) = encode_clipboard_image(&image)
                {
                    let _ = pixelee_platform::set_clipboard_mime_data(video, items);
                }
                self.status = format!("Copied {} × {} pixels", image.width(), image.height());
                self.clipboard = Some(image);
            }
            Err(error) => self.status = error.to_string(),
        }
    }

    fn paste(&mut self) {
        self.finish_gesture();
        let mut image = self.clipboard.clone();
        if let Some(video) = &self.video {
            let decoded = [("png", c"image/png"), ("bmp", c"image/bmp")]
                .into_iter()
                .find_map(|(ext, mime)| {
                    pixelee_platform::get_clipboard_mime_data(video, mime)
                        .and_then(|bytes| decode_clipboard_image(ext, bytes).ok())
                });
            if decoded.is_some() {
                image = decoded;
            }
        }
        let Some(image) = image else { return };
        match self.doc_mut().editor.paste(image) {
            Ok(edit) => self.canvas_cache.record(edit),
            Err(error) => self.status = error.to_string(),
        }
    }

    fn command_available(&self, command: Command) -> bool {
        command != Command::Script || self.script_runner.is_some()
    }

    fn dispatch(&mut self, command: Command, window: Option<&Window>) {
        match command {
            Command::New => self.new_document(),
            Command::Open => self.open_dialog(window),
            Command::Save => self.save(false, window),
            Command::SaveAs => self.save(true, window),
            Command::Script => self.run_script(window),
            Command::ExportPng => self.export_png(window),
            Command::Undo => self.undo(false),
            Command::Redo => self.undo(true),
            Command::Copy => self.copy_selection(),
            Command::Paste => self.paste(),
            Command::Deselect => self.doc_mut().editor.set_selection(None),
            Command::Playback => self.toggle_play(),
            Command::AddLayer => self.add_layer(),
            Command::AddFrame => self.add_frame(),
        }
    }

    fn take_shortcut(
        &self,
        ctx: &egui::Context,
        id: &str,
        defaults: impl IntoIterator<Item = (Modifiers, Key)>,
    ) -> bool {
        let overrides = self
            .profile
            .as_ref()
            .map_or(&[][..], |profile| profile.shortcuts.as_slice());
        if overrides.iter().any(|shortcut| {
            shortcut.action == id
                && !shortcut.removed
                && ctx.input_mut(|input| input.consume_key(shortcut.modifiers, shortcut.key))
        }) {
            return true;
        }
        defaults.into_iter().any(|(modifiers, key)| {
            !overrides.iter().any(|shortcut| {
                shortcut.action == id
                    && shortcut.removed
                    && shortcut.key == key
                    && (shortcut.modifiers == modifiers
                        || (modifiers == Modifiers::COMMAND
                            && shortcut.modifiers == Modifiers::CTRL))
            }) && ctx.input_mut(|input| input.consume_key(modifiers, key))
        })
    }

    fn shortcuts(&mut self, ctx: &egui::Context, window: Option<&Window>) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        for spec in COMMANDS {
            let defaults = spec.shortcuts.iter().filter_map(|shortcut| {
                let modifiers = match shortcut.modifiers {
                    ShortcutModifiers::None => Modifiers::NONE,
                    ShortcutModifiers::Primary => Modifiers::COMMAND,
                    ShortcutModifiers::PrimaryShift => Modifiers::COMMAND.plus(Modifiers::SHIFT),
                };
                Key::from_name(shortcut.key).map(|key| (modifiers, key))
            });
            if self.command_available(spec.command)
                && self.take_shortcut(ctx, spec.legacy_id, defaults)
            {
                self.dispatch(spec.command, window);
            }
        }
        if let Some(tool) = self.tools.iter().position(|tool| {
            let name = tool.key().to_ascii_uppercase().to_string();
            let defaults = Key::from_name(&name).map(|key| (Modifiers::NONE, key));
            self.take_shortcut(ctx, tool.id(), defaults)
        }) {
            self.finish_gesture();
            self.tool = tool;
        }
    }

    fn toggle_play(&mut self) {
        self.finish_gesture();
        self.playback = if self.playback.is_some() {
            None
        } else {
            Some(Instant::now() + frame_delay(self.doc()))
        };
    }

    fn advance(&mut self, ctx: &egui::Context) {
        if let Some(next) = self.playback {
            let now = Instant::now();
            if now >= next {
                let editor = &mut self.doc_mut().editor;
                let next = (usize::from(editor.frame()) + 1) % editor.sprite().frames().len();
                editor.set_frame(next as u16);
                self.playback = Some(now + frame_delay(self.doc()));
            }
            if let Some(next) = self.playback {
                ctx.request_repaint_after(next.saturating_duration_since(now));
            }
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, window: Option<&Window>) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(NAME).strong().color(ACCENT).size(19.0));
            ui.separator();
            for group in Group::ALL {
                ui.menu_button(group.label(), |ui| {
                    for spec in COMMANDS.iter().filter(|spec| spec.group == group) {
                        if ui
                            .add_enabled(
                                self.command_available(spec.command),
                                egui::Button::new(spec.label),
                            )
                            .clicked()
                        {
                            self.dispatch(spec.command, window);
                            ui.close();
                        }
                    }
                });
            }
            ui.separator();
            for spec in COMMANDS.iter().filter(|spec| spec.toolbar) {
                if self.command_available(spec.command) && ui.button(spec.label).clicked() {
                    self.dispatch(spec.command, window);
                }
            }
        });
        ui.add_space(4.0);
        egui::ScrollArea::horizontal()
            .id_salt("documents")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for index in 0..self.documents.len() {
                        let doc = &self.documents[index];
                        let label = if doc.dirty() {
                            format!("{} •", doc.name())
                        } else {
                            doc.name()
                        };
                        if ui.selectable_label(self.active == index, label).clicked() {
                            self.activate(index);
                        }
                    }
                });
            });
    }

    fn inspector(&mut self, ui: &mut egui::Ui) {
        ui.heading("Tools");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (index, tool) in self.tools.iter().enumerate() {
                ui.selectable_value(&mut self.tool, index, tool.label());
            }
        });
        ui.add_space(13.0);
        ui.horizontal(|ui| {
            ui.heading("Palette");
            ui.color_edit_button_srgba_unmultiplied(&mut self.color);
        });
        let doc = self.doc();
        let source = doc.editor.sprite().palette(doc.editor.frame());
        let colors: Vec<Rgba> = if source.is_empty() {
            COLORS.to_vec()
        } else {
            source.iter().take(256).map(|entry| entry.color).collect()
        };
        egui::ScrollArea::vertical()
            .id_salt("palette")
            .max_height(170.0)
            .show(ui, |ui| {
                for row in colors.chunks(8) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for &color in row {
                            let (rect, response) =
                                ui.allocate_exact_size(Vec2::splat(19.0), Sense::click());
                            ui.painter().rect_filled(rect, 3.0, to_color(color));
                            if self.color == color || response.hovered() {
                                ui.painter().rect_stroke(
                                    rect,
                                    3.0,
                                    Stroke::new(1.5, ACCENT),
                                    StrokeKind::Inside,
                                );
                            }
                            if response.clicked() {
                                self.color = color;
                            }
                        }
                    });
                }
            });
        ui.add_space(15.0);
        ui.horizontal(|ui| {
            ui.heading("Layers");
            if ui.button("+").on_hover_text("Add layer").clicked() {
                self.dispatch(Command::AddLayer, None);
            }
        });
        let doc = &mut self.documents[self.active];
        let canvas = &mut self.canvas_cache;
        let mut status = None;
        egui::ScrollArea::vertical()
            .id_salt("layers")
            .show(ui, |ui| {
                for index in (0..doc.editor.sprite().layers().len()).rev() {
                    let item = &doc.editor.sprite().layers()[index];
                    let id = item.id();
                    let mut visible = item.visible();
                    let was_visible = visible;
                    let label = item.name().to_owned();
                    let level = item.level();
                    let group = item.is_group();
                    ui.horizontal(|ui| {
                        ui.add_space(f32::from(level.min(8)) * 7.0);
                        ui.checkbox(&mut visible, "")
                            .on_hover_text("Layer visibility");
                        let label = if group { format!("▸ {label}") } else { label };
                        if ui
                            .selectable_label(doc.editor.layer() == Some(id), label)
                            .clicked()
                        {
                            doc.editor.set_layer(id);
                        }
                    });
                    if visible != was_visible {
                        match doc.editor.set_layer_visible(id, visible) {
                            Ok(Some(edit)) => canvas.record(edit),
                            Ok(None) => {}
                            Err(error) => status = Some(error.to_string()),
                        }
                    }
                }
            });
        if let Some(status) = status {
            self.status = status;
        }
    }

    fn timeline(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Timeline");
            let label = if self.playback.is_some() {
                "Pause"
            } else {
                "Play"
            };
            if ui.button(label).clicked() {
                self.dispatch(Command::Playback, None);
            }
            if ui.button("+ Frame").clicked() {
                self.dispatch(Command::AddFrame, None);
            }
            ui.checkbox(&mut self.onion, "Onion skin");
            ui.separator();
            let editor = &self.doc().editor;
            let mut ms = editor.sprite().frames()[usize::from(editor.frame())].duration();
            let response = ui.add(
                egui::DragValue::new(&mut ms)
                    .range(1..=u16::MAX)
                    .suffix(" ms"),
            );
            // A drag is one undo step that ends however the drag stops.
            let editor = &mut self.doc_mut().editor;
            if response.dragged() {
                editor.begin_control();
            }
            let result = if response.changed() {
                editor.set_frame_duration(ms)
            } else {
                Ok(None)
            };
            if !response.dragged() {
                editor.end_control();
            }
            match result {
                Ok(Some(edit)) => self.canvas_cache.record(edit),
                Ok(None) => {}
                Err(error) => self.status = error.to_string(),
            }
        });
        let mut clicked = None;
        egui::ScrollArea::horizontal()
            .id_salt("frames")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let doc = self.doc();
                    for frame in 0..doc.editor.sprite().frames().len() {
                        if ui
                            .selectable_label(
                                usize::from(doc.editor.frame()) == frame,
                                format!("{:02}", frame + 1),
                            )
                            .clicked()
                        {
                            clicked = Some(frame as u16);
                        }
                    }
                });
            });
        if let Some(frame) = clicked {
            self.finish_gesture();
            self.doc_mut().editor.set_frame(frame);
            self.playback = None;
        }
    }

    fn refresh_canvas(&mut self, ctx: &egui::Context) {
        let editor = &self.documents[self.active].editor;
        if let Err(error) = self.canvas_cache.refresh(
            ctx,
            editor.sprite(),
            editor.frame(),
            editor.session().revision(),
            self.onion,
        ) {
            self.status = error.to_string();
        }
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        self.refresh_canvas(ui.ctx());
        let viewport_size = ui.available_size();
        ui.horizontal(|ui| {
            let sprite = self.doc().editor.sprite();
            ui.label(
                egui::RichText::new(format!("{} × {} px", sprite.width, sprite.height))
                    .color(MUTED),
            );
            ui.add(
                egui::Slider::new(&mut self.zoom, 0.25..=32.0)
                    .logarithmic(true)
                    .suffix("×"),
            );
            if ui.button("Fit").clicked() {
                let sprite = self.doc().editor.sprite();
                self.zoom = ((viewport_size.x - 32.0) / f32::from(sprite.width))
                    .min((viewport_size.y - 62.0) / f32::from(sprite.height))
                    .clamp(0.25, 32.0);
            }
            if !self.status.is_empty() {
                ui.label(&self.status);
            }
        });
        let sprite = self.doc().editor.sprite();
        let size = Vec2::new(f32::from(sprite.width), f32::from(sprite.height)) * self.zoom;
        let (texture, previous) = self.canvas_cache.textures();
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let available_size = ui.available_size().max(size + Vec2::splat(32.0));
                let (available, _) = ui.allocate_exact_size(available_size, Sense::hover());
                let rect = Rect::from_center_size(available.center(), size);
                let response =
                    ui.interact(rect, ui.scope_id().with("pixels"), Sense::click_and_drag());
                ui.painter().rect_filled(available, 4.0, CANVAS);
                checkerboard(ui.painter(), rect, (self.zoom * 4.0).clamp(12.0, 28.0));
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                if let Some(previous) = previous {
                    ui.painter()
                        .image(previous, rect, uv, Color32::from_white_alpha(70));
                }
                if let Some(texture) = texture {
                    ui.painter().image(texture, rect, uv, Color32::WHITE);
                }
                ui.painter().rect_stroke(
                    rect.expand(1.0),
                    0.0,
                    Stroke::new(1.0, MUTED),
                    StrokeKind::Outside,
                );

                let pointer = response
                    .interact_pointer_pos()
                    .filter(|&position| rect.contains(position));
                let pixel = pointer.map(|position| {
                    let offset = (position - rect.min) / self.zoom;
                    let sprite = self.doc().editor.sprite();
                    (
                        (offset.x as u16).min(sprite.width - 1),
                        (offset.y as u16).min(sprite.height - 1),
                    )
                });
                let pressed = ui.input(|input| input.pointer.primary_down());
                if let Some(pixel) = pixel
                    && (response.is_pointer_button_down_on()
                        || response.clicked()
                        || self.doc().editor.in_tool_gesture())
                {
                    self.draw_to(pixel);
                }
                if !pressed {
                    self.finish_gesture();
                }
                if let Some(bounds) = self.doc().editor.selection() {
                    let selection = Rect::from_min_size(
                        rect.min + Vec2::new(bounds.x as f32, bounds.y as f32) * self.zoom,
                        Vec2::new(f32::from(bounds.w), f32::from(bounds.h)) * self.zoom,
                    );
                    ui.painter().rect_stroke(
                        selection,
                        0.0,
                        Stroke::new(1.5, ACCENT),
                        StrokeKind::Inside,
                    );
                }
                if let Some(pixel) = pixel
                    && self.zoom >= 4.0
                {
                    let start =
                        rect.min + Vec2::new(f32::from(pixel.0), f32::from(pixel.1)) * self.zoom;
                    ui.painter().rect_stroke(
                        Rect::from_min_size(start, Vec2::splat(self.zoom)),
                        0.0,
                        Stroke::new(1.0, ACCENT),
                        StrokeKind::Inside,
                    );
                }
            });
        if self
            .canvas_cache
            .needs_repaint(self.doc().editor.session().revision())
        {
            ui.ctx().request_repaint();
        }
    }

    fn draw_to(&mut self, pixel: Point) {
        self.playback = None;
        let color = self.color;
        let tool = self.tools[self.tool].as_mut();
        let editor = &mut self.documents[self.active].editor;
        let rendered = self
            .canvas_cache
            .rendered(editor.frame(), editor.session().revision());
        let result = editor.drag_with_render(tool, pixel, color, rendered);
        self.show(result);
    }

    /// Ends the tool gesture and any control gesture as undo steps.
    fn finish_gesture(&mut self) {
        let color = self.color;
        let tool = self.tools[self.tool].as_mut();
        let editor = &mut self.documents[self.active].editor;
        let result = editor.release(tool, color);
        editor.finish();
        self.show(result);
    }

    fn show(&mut self, result: pixelee_codecs::Result<Feedback>) {
        match result {
            Ok(feedback) => {
                for edit in feedback.edits {
                    self.canvas_cache.record(edit);
                }
                if let Some(color) = feedback.picked {
                    self.color = color;
                }
            }
            Err(error) => self.status = error.to_string(),
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, window: Option<&Window>) {
        let ctx = ui.ctx().clone();
        if std::mem::take(&mut self.close_requested) {
            if !self.close_approved && self.documents.iter().any(Document::dirty) {
                self.confirm_close = true;
            } else {
                self.should_close = true;
            }
        }
        if self.confirm_close {
            egui::Window::new("Unsaved changes")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(&ctx, |ui| {
                    ui.label("Closing Pixelee Studio will discard unsaved edits.");
                    ui.horizontal(|ui| {
                        if ui.button("Keep editing").clicked() {
                            self.confirm_close = false;
                        }
                        if ui.button("Discard and close").clicked() {
                            self.close_approved = true;
                            self.should_close = true;
                        }
                    });
                });
        } else {
            self.shortcuts(&ctx, window);
            self.advance(&ctx);
            for file in ctx.input(|input| input.raw.dropped_files.clone()) {
                self.open(file.path().to_path_buf());
            }
        }
        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui, window));
        egui::Panel::right("inspector")
            .default_size(235.0)
            .resizable(true)
            .show(ui, |ui| self.inspector(ui));
        egui::Panel::bottom("timeline")
            .default_size(92.0)
            .resizable(true)
            .show(ui, |ui| self.timeline(ui));
        egui::CentralPanel::default().show(ui, |ui| self.canvas(ui));
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        if let Some(profile) = &self.profile
            && let Err(error) = profile.save_view(self.zoom, self.onion)
        {
            eprintln!("pixelee-studio: could not save the editor view: {error}");
        }
    }
}

fn encode_clipboard_image(image: &Image) -> pixelee_codecs::Result<Vec<(CString, Vec<u8>)>> {
    let sprite = Sprite::from_image(image.clone())?;
    let png = encode_frame_bytes(&sprite, 0, "png")?;
    let bmp = encode_frame_bytes(&sprite, 0, "bmp")?;
    Ok(vec![
        (CString::new("image/png").expect("valid MIME"), png),
        (CString::new("image/bmp").expect("valid MIME"), bmp),
    ])
}

fn decode_clipboard_image(ext: &str, bytes: Vec<u8>) -> pixelee_codecs::Result<Image> {
    let project = Project::from_bytes(ext, bytes)?;
    Ok(project.sprite.render(0, None, false)?)
}

fn open_picker_extensions() -> Vec<&'static str> {
    read_extensions()
}

fn save_picker_format() -> &'static Format {
    format_by_id(FormatId::Ase)
}

fn export_picker_format() -> &'static Format {
    format_by_id(FormatId::Png)
}

fn frame_delay(doc: &Document) -> Duration {
    Duration::from_millis(u64::from(
        doc.editor.sprite().frames()[usize::from(doc.editor.frame())]
            .duration()
            .max(1),
    ))
}

fn to_color([r, g, b, a]: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn checkerboard(painter: &egui::Painter, rect: Rect, square: f32) {
    painter.rect_filled(rect, 0.0, Color32::from_rgb(53, 65, 60));
    let visible = painter.clip_rect().intersect(rect);
    let start_row = ((visible.top() - rect.top()) / square).floor().max(0.0) as usize;
    let end_row = ((visible.bottom() - rect.top()) / square).ceil().max(0.0) as usize;
    let start_column = ((visible.left() - rect.left()) / square).floor().max(0.0) as usize;
    let end_column = ((visible.right() - rect.left()) / square).ceil().max(0.0) as usize;
    for row in start_row..end_row {
        for column in start_column..end_column {
            if (row + column) % 2 == 1 {
                let min = rect.min + Vec2::new(column as f32, row as f32) * square;
                let tile = Rect::from_min_size(min, Vec2::splat(square)).intersect(rect);
                painter.rect_filled(tile, 0.0, Color32::from_rgb(68, 82, 76));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_commands_map_to_native_shortcuts_and_document_edits() {
        let mut editor = Editor::new(Vec::new(), None, None);
        for spec in COMMANDS {
            for shortcut in spec.shortcuts {
                assert!(Key::from_name(shortcut.key).is_some(), "{}", spec.legacy_id);
            }
        }
        assert!(!editor.command_available(Command::Script));
        editor.dispatch(Command::AddFrame, None);
        assert_eq!(editor.doc().editor.sprite().frames().len(), 2);
        editor.dispatch(Command::Undo, None);
        assert_eq!(editor.doc().editor.sprite().frames().len(), 1);
    }

    #[test]
    fn picker_filters_come_from_the_codec_registry() {
        assert_eq!(open_picker_extensions(), pixelee_codecs::read_extensions());
        assert_eq!(save_picker_format().id(), FormatId::Ase);
        assert_eq!(export_picker_format().id(), FormatId::Png);
        assert!(save_picker_format().supports_extension("ASEPRITE"));
        assert!(export_picker_format().supports_extension("png"));
    }

    #[test]
    fn paths_returned_from_the_picker_use_the_registry_content_fallback() {
        let temp = tempfile::tempdir().unwrap();
        let png = include_bytes!("../../../data/splash.png");
        let expected = Project::from_bytes("png", png.to_vec()).unwrap().sprite;
        let mut editor = Editor::new(Vec::new(), None, None);
        for (name, bytes, accepted) in [
            ("sprite", png.as_slice(), true),
            ("sprite.other", png.as_slice(), true),
            ("sprite.ase", png.as_slice(), false),
            ("bad", b"not a sprite".as_slice(), false),
        ] {
            let path = temp.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            let before = editor.documents.len();
            editor.open(path.clone());
            if accepted {
                assert_eq!(editor.documents.len(), before + 1);
                assert_eq!(editor.doc().path.as_ref(), Some(&path));
                assert_eq!(editor.doc().editor.sprite(), &expected);
            } else {
                assert_eq!(editor.documents.len(), before);
                assert!(
                    editor.status.contains("Could not open"),
                    "{}",
                    editor.status
                );
            }
        }
    }

    #[test]
    fn clipboard_image_round_trips_via_png_and_bmp() {
        let mut image = Image::blank(4, 3, Depth::Rgba, 0).unwrap();
        assert!(image.set_pixel(0, 0, &[255, 10, 20, 255]));
        assert!(image.set_pixel(3, 2, &[5, 200, 100, 128]));

        let encoded = encode_clipboard_image(&image).unwrap();
        assert_eq!(encoded.len(), 2);
        assert_eq!(encoded[0].0.as_c_str(), c"image/png");
        assert_eq!(encoded[1].0.as_c_str(), c"image/bmp");

        let from_png = decode_clipboard_image("png", encoded[0].1.clone()).unwrap();
        assert_eq!(from_png, image);

        let from_bmp = decode_clipboard_image("bmp", encoded[1].1.clone()).unwrap();
        assert_eq!(from_bmp.width(), 4);
        assert_eq!(from_bmp.height(), 3);
        assert_eq!(from_bmp.pixel(0, 0), Some(&[255, 10, 20, 255][..]));
    }

    #[test]
    fn font_loading_uses_disk_font_and_falls_back_cleanly_when_missing() {
        let missing = PathBuf::from("nonexistent/pixelee/font.ttf");
        let (empty_fonts, empty_warning) = build_font_definitions(
            std::slice::from_ref(&missing),
            std::slice::from_ref(&missing),
        );
        assert!(empty_fonts.font_data.is_empty());
        assert!(empty_warning.is_some());

        let repo_font = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("fonts")
            .join("font.ttf");
        assert!(
            repo_font.is_file(),
            "expected repo font at {}",
            repo_font.display()
        );
        let (fonts, warning) = build_font_definitions(&[repo_font], &[]);
        assert!(fonts.font_data.contains_key("pixelee_ui"));
        assert!(warning.is_none());
    }

    #[test]
    fn sdl_keycode_and_modifier_mappings_match_shortcut_keys() {
        assert_eq!(sdl_keycode_to_egui(Keycode::B), Some(Key::B));
        assert_eq!(sdl_keycode_to_egui(Keycode::Z), Some(Key::Z));
        assert_eq!(sdl_keycode_to_egui(Keycode::Space), Some(Key::Space));
        assert_eq!(sdl_keycode_to_egui(Keycode::Escape), Some(Key::Escape));
        assert_eq!(sdl_keycode_to_egui(Keycode::Return), Some(Key::Enter));
        assert_eq!(sdl_scancode_to_egui(Scancode::S), Some(Key::S));

        let mods = sdl_modifiers_to_egui(Mod::LCTRLMOD | Mod::LSHIFTMOD);
        assert!(mods.ctrl);
        assert!(mods.shift);
        assert!(!mods.alt);
    }

    #[test]
    fn editor_ui_renders_and_supports_paint_undo_save_and_reopen() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("ui_smoke.ase");
        let sprite = Sprite::blank(16, 16, Depth::Rgba).unwrap();
        Project::new(sprite).save(&file).unwrap();

        let ctx = egui::Context::default();
        assert!(load_fonts(&ctx).is_none());
        let mut editor = Editor::new(vec![file.clone()], None, None);

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| editor.ui(ui, None));
        assert!(!out.shapes.is_empty());
        assert!(!out.textures_delta.set.is_empty());
        let mut save_rect = None;
        let mut undo_rect = None;
        fn find_text(shape: &egui::epaint::Shape, target: &str) -> Option<Rect> {
            match shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == target => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()))
                }
                egui::epaint::Shape::Vec(v) => v.iter().find_map(|s| find_text(s, target)),
                _ => None,
            }
        }
        for s in &out.shapes {
            if save_rect.is_none() {
                save_rect = find_text(&s.shape, "Save");
            }
            if undo_rect.is_none() {
                undo_rect = find_text(&s.shape, "Undo");
            }
        }
        assert!(
            save_rect.is_some() && undo_rect.is_some(),
            "save={save_rect:?} undo={undo_rect:?}"
        );
        out.textures_delta.clear();
        assert!(!editor.doc().dirty());

        editor.draw_to((4, 4));
        editor.finish_gesture();
        assert!(editor.doc().dirty());

        editor.undo(false);
        assert!(!editor.doc().dirty());

        editor.draw_to((5, 5));
        editor.finish_gesture();
        assert!(editor.doc().dirty());

        editor.save(false, None);
        assert!(!editor.doc().dirty());

        let reopened = Project::open(&file).unwrap();
        let rendered = reopened.sprite.render(0, None, false).unwrap();
        assert_eq!(rendered.pixel(5, 5), Some(&COLORS[4][..]));
    }

    #[test]
    fn repaint_schedule_keeps_earliest_finite_deadline_and_ignores_max() {
        let slot = Mutex::new(None);
        let base = Instant::now();
        schedule_repaint(&slot, Duration::MAX, base);
        assert_eq!(*slot.lock().unwrap(), None);

        schedule_repaint(&slot, Duration::from_millis(120), base);
        assert_eq!(
            *slot.lock().unwrap(),
            Some(base + Duration::from_millis(120))
        );

        schedule_repaint(&slot, Duration::from_millis(40), base);
        assert_eq!(
            *slot.lock().unwrap(),
            Some(base + Duration::from_millis(40))
        );

        schedule_repaint(&slot, Duration::from_millis(200), base);
        assert_eq!(
            *slot.lock().unwrap(),
            Some(base + Duration::from_millis(40))
        );
    }
}
