// SPDX-License-Identifier: GPL-2.0-only

mod canvas;
mod edit_special;
mod frame_host;
mod handles;
mod layout;
mod script_format;
mod script_menu;
mod script_run;
#[cfg(test)]
mod timeline_range;

use crate::color::{self, ColorPanel};
use crate::command::{COMMANDS, Command, CommandSpec, Group, Modifiers as ShortcutModifiers};
use crate::dialogs::output::{Output, OutputDialog, SheetSettings};
use crate::files::{RecentFiles, open_associated, same_path};
use crate::layers;
use crate::timeline::{self, OnionSkin, Playback, TagDialog, TagDraft};
use crate::view::{
    FullscreenPreviewState, GridSettings, MAX_ZOOM, MIN_ZOOM, PIXEL_GRID_MIN_ZOOM, PreviewState,
    TiledAxis, ViewState, grid_line_coords, visible_tile_ranges,
};
use crate::{APP_ID, NAME, Result, toolbox};
use canvas::Canvas;
use egui::{
    Align2, Color32, DroppedFile, FontData, FontDefinitions, FontFamily, Key, Modifiers, Pos2,
    Rect, Sense, Stroke, StrokeKind, Vec2,
};
use pixelee_codecs::{
    Format, FormatId, Project, encode_frame_bytes, extension, format_by_id, read_extensions,
};
use pixelee_core::{CelRange, Image, LayerId, PickMode, RangePick, Rgba, Sprite, TiledMode};
use pixelee_editor::commands::clipboard::{MemoryClipboard, PasteTarget};
use pixelee_editor::commands::frame::{CelAddress, FrameCommand, TimelineImport};
use pixelee_editor::commands::layer::LayerCommand;
use pixelee_editor::commands::palette::{PaletteCommand, palette_remap, remap_is_for_8bit};
use pixelee_editor::tools::{Sensor, Symmetry, VelocityMeter};
use pixelee_editor::{Button as ToolButton, Feedback, Point, Tool};
use sdl3::VideoSubsystem;
use sdl3::event::{Event, WindowEvent};
use sdl3::keyboard::{Keycode, Mod, Scancode};
use sdl3::mouse::{Cursor, MouseButton, MouseWheelDirection, SystemCursor};
use sdl3::pixels::PixelFormat;
use sdl3::surface::Surface;
use sdl3::video::{GLProfile, SwapInterval, Window};
use std::collections::{HashMap, VecDeque};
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

pub use script_format::{FormatTask, ScriptFormatInfo, ScriptFormats};
pub use script_menu::{DispatchFn, ScriptFolders, ScriptMenuEntry};
pub use script_run::{ScriptRunner, ScriptTask};

pub enum SheetOperation {
    Import(SheetSettings),
    Export(PathBuf, SheetSettings),
}

pub type SheetRunner =
    fn(&mut pixelee_editor::Document, SheetOperation) -> Result<Option<pixelee_editor::Edit>>;

pub fn run(paths: Vec<PathBuf>, script_runner: Option<ScriptRunner>) -> Result<()> {
    run_with_sheets(paths, script_runner, None)
}

pub fn run_with_sheets(
    paths: Vec<PathBuf>,
    script_runner: Option<ScriptRunner>,
    sheet_runner: Option<SheetRunner>,
) -> Result<()> {
    run_with_hook(paths, script_runner, sheet_runner, None)
}

/// [`run_with_sheets`] with a hook that runs at the start of every frame.
pub fn run_with_hook(
    paths: Vec<PathBuf>,
    script_runner: Option<ScriptRunner>,
    sheet_runner: Option<SheetRunner>,
    frame_hook: Option<Box<dyn crate::FrameHook>>,
) -> Result<()> {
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

    let next_repaint: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(Some(Instant::now())));
    let repaint_signal = Arc::clone(&next_repaint);
    egui_ctx.set_request_repaint_callback(move |info| {
        schedule_repaint(&repaint_signal, info.delay, Instant::now());
    });

    let mut editor = Editor::new(paths, Some(video.clone()), script_runner);
    editor.sheet_runner = sheet_runner;
    let (screen_w, screen_h) = window.size_in_pixels();
    editor.attach(
        frame_hook,
        pixelee_recorder::summary::default_root(),
        Some((screen_w, screen_h, f64::from(window.display_scale()))),
    );
    apply_theme(&egui_ctx, editor.preferences.theme, editor.profile.as_ref());
    let imported_font = editor
        .profile
        .as_ref()
        .and_then(crate::profile::Profile::font_path);
    if let Some(warning) = install_fonts(&egui_ctx, imported_font.as_deref()) {
        editor.append_status(&warning);
    }

    let mut event_pump = sdl.event_pump().map_err(|error| error.to_string())?;
    let drop_position = match pixelee_platform::FileDropPosition::watch(&window) {
        Ok(watcher) => Some(watcher),
        Err(error) => {
            editor.append_status(&format!(
                "Could not track native file drop targets. {error}"
            ));
            None
        }
    };
    let start = Instant::now();
    let mut modifiers = Modifiers::NONE;
    let mut raw_input = egui::RawInput::default();
    let mut cursors: HashMap<SystemCursor, Cursor> = HashMap::new();
    let mut active_cursor: Option<SystemCursor> = None;
    let mut text_input_active = false;
    let mut ime_preedit_active = false;
    let mut pending_redraw = true;

    loop {
        let ignore_native = editor.ignores_native_input();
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
        } else if let Some(first) = event_pump
            .wait_event_timeout(wait_timeout)
            .filter(|event| !(ignore_native && is_native_input(event)))
        {
            pending_redraw = true;
            track_pen(&first, &mut editor.pen_pressure);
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
            if ignore_native && is_native_input(&event) {
                continue;
            }
            pending_redraw = true;
            track_pen(&event, &mut editor.pen_pressure);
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
        editor.drop_position = if raw_input.dropped_files.is_empty() {
            None
        } else {
            drop_position
                .as_ref()
                .and_then(|watcher| watcher.take())
                .map(|(x, y)| {
                    let scale = window.pixel_density() / pixels_per_point;
                    Pos2::new(x * scale, y * scale)
                })
        };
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

        editor.window_fullscreen = window.fullscreen_state() != sdl3::video::FullscreenType::Off;
        raw_input.events.append(&mut editor.injected);
        editor.translate_mouse_shortcuts(&egui_ctx, &mut raw_input);
        editor.record_input(&egui_ctx, &raw_input.events, pixels_per_point);
        let mut full_output = egui_ctx.run_ui(raw_input.take(), |ui| {
            editor.ui(ui, Some(&window));
        });
        editor.keep_frame_output(&mut full_output.platform_output);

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
        let reason = editor
            .recorder
            .as_mut()
            .and_then(|recorder| recorder.shot_due());
        if reason.is_some() || editor.screenshot_wanted {
            editor.keep_screen(reason, &painter.read_screen_rgba([w_px, h_px]));
        }
        if let Some(delay) = editor
            .recorder
            .as_ref()
            .and_then(|recorder| recorder.wake_in())
        {
            schedule_repaint(&next_repaint, delay, Instant::now());
        }
        window.gl_swap_window();

        if let Some(fullscreen) = editor.pending_fullscreen.take() {
            if let Err(error) = window.set_fullscreen(fullscreen) {
                editor.append_status(&format!("Could not switch fullscreen. {error}"));
            }
            pending_redraw = true;
        }

        if editor.should_close {
            break;
        }
    }

    editor.stop_recorder();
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

/// Gives every tool with dynamics settings the same `dynamics`.
fn share_dynamics(tools: &mut [Box<dyn Tool>], dynamics: pixelee_editor::tools::Dynamics) {
    for tool in tools {
        if let Some(target) = tool.settings().dynamics {
            *target = dynamics;
        }
    }
}

/// Keeps the pen pressure of the pointer: SDL reports it with pen axis
/// events and also sends mouse events for the pen, which carry the pen
/// mouse ID. Other mouse events, or the pen leaving, mean no pressure.
fn track_pen(event: &Event, pressure: &mut Option<f32>) {
    let pen_mouse = sdl3::sys::pen::SDL_PEN_MOUSEID.0;
    match *event {
        Event::PenAxis {
            axis: sdl3::pen::PenAxis::Pressure,
            value,
            ..
        } => *pressure = Some(value.clamp(0.0, 1.0)),
        Event::PenProximityOut { .. } => *pressure = None,
        Event::MouseMotion { which, .. }
        | Event::MouseButtonDown { which, .. }
        | Event::MouseButtonUp { which, .. }
            if which != pen_mouse =>
        {
            *pressure = None;
        }
        _ => {}
    }
}

/// Whether `event` is the system's pointer, wheel, key, text, touch or pen input.
fn is_native_input(event: &Event) -> bool {
    matches!(
        event,
        Event::MouseMotion { .. }
            | Event::MouseButtonDown { .. }
            | Event::MouseButtonUp { .. }
            | Event::MouseWheel { .. }
            | Event::KeyDown { .. }
            | Event::KeyUp { .. }
            | Event::TextInput { .. }
            | Event::TextEditing { .. }
            | Event::FingerDown { .. }
            | Event::FingerUp { .. }
            | Event::FingerMotion { .. }
            | Event::FingerCanceled { .. }
            | Event::PinchBegin { .. }
            | Event::PinchUpdate { .. }
            | Event::PinchEnd { .. }
            | Event::PenProximityIn { .. }
            | Event::PenProximityOut { .. }
            | Event::PenDown { .. }
            | Event::PenUp { .. }
            | Event::PenMotion { .. }
            | Event::PenButtonDown { .. }
            | Event::PenButtonUp { .. }
            | Event::PenAxis { .. }
            | Event::Window {
                win_event: WindowEvent::MouseEnter | WindowEvent::MouseLeave,
                ..
            }
    )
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

#[cfg(test)]
fn load_fonts(ctx: &egui::Context) -> Option<String> {
    install_fonts(ctx, None)
}

fn install_fonts(ctx: &egui::Context, imported_font: Option<&Path>) -> Option<String> {
    let (mut fonts, warning) = build_font_definitions(
        &bundled_font_candidates(),
        &system_fallback_font_candidates(),
    );
    if let Some(bytes) = imported_font.and_then(read_font_bytes)
        && matches!(bytes.get(..4), Some(b"\0\x01\0\0" | b"OTTO" | b"ttcf"))
    {
        let name = "libresprite_profile".to_owned();
        fonts
            .font_data
            .insert(name.clone(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, name);
    }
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

fn apply_theme(
    ctx: &egui::Context,
    theme: crate::prefs::Theme,
    profile: Option<&crate::profile::Profile>,
) {
    use crate::prefs::Theme;
    match theme {
        Theme::Dark => {
            ctx.set_visuals(egui::Visuals::dark());
            return;
        }
        Theme::Light => {
            ctx.set_visuals(egui::Visuals::light());
            return;
        }
        Theme::LibreSprite => {
            if let Some(colors) = profile.and_then(|profile| profile.skin_colors().ok()) {
                let mut visuals = egui::Visuals::dark();
                let color = |name, fallback| colors.get(name).copied().unwrap_or(fallback);
                visuals.panel_fill = color("face", visuals.panel_fill);
                visuals.window_fill = color("window_face", visuals.window_fill);
                visuals.faint_bg_color = color("background", visuals.faint_bg_color);
                visuals.extreme_bg_color = color("editor_face", visuals.extreme_bg_color);
                visuals.selection.bg_fill =
                    color("menuitem_highlight_face", visuals.selection.bg_fill);
                visuals.override_text_color = colors.get("text").copied();
                visuals.hyperlink_color = color("link_text", visuals.hyperlink_color);
                ctx.set_visuals(visuals);
                return;
            }
        }
        Theme::Pixelee => {}
    }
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
    last_export: Option<PathBuf>,
    export_settings: Option<crate::dialogs::export::Settings>,
    export_destination: String,
    overlays: layout::Overlays,
    editor: pixelee_editor::Document,
    /// The Timeline range, kept while the Timeline is hidden.
    range: Option<CelRange>,
    /// Where Shift spans start: the last plain or Ctrl pick.
    anchor: Option<RangePick>,
    tag_focus: Option<usize>,
    /// The active frame and layer the range was last checked against.
    site: (u16, Option<LayerId>),
}

impl Document {
    fn new(project: Project, path: Option<PathBuf>) -> Self {
        let (width, height) = (project.sprite.width, project.sprite.height);
        let mut editor = pixelee_editor::Document::new(project);
        editor.set_symmetry(Symmetry {
            x: i32::from(width) / 2,
            y: i32::from(height) / 2,
            ..Symmetry::default()
        });
        Self::from_editor(editor, path)
    }

    fn from_editor(editor: pixelee_editor::Document, path: Option<PathBuf>) -> Self {
        let site = (editor.frame(), editor.layer());
        Self {
            path,
            last_export: None,
            export_settings: None,
            export_destination: String::new(),
            overlays: layout::Overlays::default(),
            editor,
            range: None,
            anchor: None,
            tag_focus: None,
            site,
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

struct DocumentEntry {
    id: usize,
    doc: Document,
}

struct ViewTab {
    id: usize,
    doc_id: usize,
    view: ViewState,
    canvas_cache: Canvas,
}

struct CloseDocuments {
    exit: bool,
    pending: VecDeque<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CloseDecision {
    Save,
    Discard,
    Cancel,
}

struct KeyboardPointer {
    key: Key,
    button: egui::PointerButton,
    position: Pos2,
}

struct Editor {
    documents: Vec<DocumentEntry>,
    next_doc_id: usize,
    next_view_id: usize,
    views: Vec<ViewTab>,
    profile: Option<crate::profile::Profile>,
    recent: RecentFiles,
    active_view: usize,
    home_open: bool,
    tools: Vec<Box<dyn Tool>>,
    tool: usize,
    colors: ColorPanel,
    canvas_button: Option<ToolButton>,
    canvas_tool: Option<usize>,
    onion: OnionSkin,
    playback: Option<Playback>,
    layers: layers::Panel,
    tileset: crate::tileset::Panel,
    tag_dialog: Option<(usize, u64, TagDraft)>,
    space_pan_armed: bool,
    space_gesture_used: bool,
    hand_panning: bool,
    drag_remainder: f32,
    drag_target: Option<crate::prefs::DragValue>,
    preview: PreviewState,
    preview_playback: Option<Playback>,
    drop_position: Option<Pos2>,
    fullscreen_preview: FullscreenPreviewState,
    about_open: bool,
    preferences: crate::prefs::Preferences,
    preferences_dialog: Option<crate::prefs::Draft>,
    bindings: crate::prefs::Bindings,
    new_sprite: Option<crate::dialogs::NewSprite>,
    sprite_dialog: Option<crate::dialogs::SpriteDraft>,
    slice_dialog: Option<(usize, crate::dialogs::slice::Dialog)>,
    save_version_dialog: Option<crate::dialogs::versions::SaveVersionDialog>,
    version_history: Option<crate::dialogs::versions::VersionHistory<pixelee_versions::FsStorage>>,
    recorder: Option<crate::recorder::StudioRecorder>,
    problem_dialog: Option<crate::recorder::ProblemDialog>,
    /// Opens a folder in the file manager; tests replace it.
    open_folder: fn(&Path) -> Result<()>,
    output_dialog: OutputDialog,
    sheet_runner: Option<SheetRunner>,
    grid_dialog: Option<GridSettings>,
    pending_close_view: Option<usize>,
    last_viewport_size: Vec2,
    canvas_input_area: Option<(Rect, egui::LayerId)>,
    keyboard_pointer: Option<KeyboardPointer>,
    status: String,
    close_documents: Option<CloseDocuments>,
    close_requested: bool,
    should_close: bool,
    /// The pen pressure while a pen is in use.
    pen_pressure: Option<f32>,
    velocity: VelocityMeter,
    /// The sensor of the next canvas pointer event.
    sensor: Sensor,
    /// Whether a dynamics change applies to every freehand brush tool.
    same_dynamics: bool,
    clipboard: Option<Image>,
    slice_clipboard: Vec<pixelee_core::Slice>,
    video: Option<VideoSubsystem>,
    script_runner: Option<ScriptRunner>,
    script_run: Option<script_run::ScriptRun>,
    #[cfg(feature = "scripting")]
    script_dialogs: script_run::ScriptDialogs,
    /// Script codec requests for files being opened or exported.
    format_tasks: Vec<script_format::Pending>,
    /// The Scripts menu, from the last scan.
    script_menu: Vec<ScriptMenuEntry>,
    /// `///listen` events waiting for their scripts.
    script_events: script_menu::ScriptEvents,
    timeline_visible: bool,
    layout_mode: layout::Mode,
    layout: layout::Preferences,
    window_fullscreen: bool,
    pending_fullscreen: Option<bool>,
    /// The Timeline was clicked after the canvas, so Esc and Cut act on its range.
    timeline_focus: bool,
    handles: handles::HandleState,
    closed_cache: pixelee_editor::recovery::ClosedSpriteCache,
    recovery: Option<pixelee_editor::recovery::SessionRecovery>,
    recoverable_sessions: Vec<pixelee_editor::recovery::RecoverableSession>,
    frame_hook: Option<Box<dyn crate::FrameHook>>,
    /// Input the frame hook injected for the next frame, and the modifiers it holds.
    injected: Vec<egui::Event>,
    injected_mods: Modifiers,
    /// The AccessKit tree of the last frame, built while recording or testing.
    widget_tree: std::rc::Rc<crate::widget_tree::WidgetTree>,
    cursor_icon: egui::CursorIcon,
    /// The frame hook asked for the next drawn frame, and the frame read back.
    screenshot_wanted: bool,
    screenshot: Option<crate::frame_hook::Screenshot>,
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
        Self::with_profile(paths, video, script_runner, profile, profile_error)
    }

    fn with_profile(
        paths: Vec<PathBuf>,
        video: Option<VideoSubsystem>,
        script_runner: Option<ScriptRunner>,
        profile: Option<crate::profile::Profile>,
        profile_error: String,
    ) -> Self {
        let preferences = profile
            .as_ref()
            .map(|profile| profile.preferences)
            .unwrap_or_default();
        let bindings = profile
            .as_ref()
            .map(|profile| profile.bindings.clone())
            .unwrap_or_default();
        let (layout, layout_error) = match profile.as_ref() {
            Some(profile) => match layout::Preferences::load(&profile.path) {
                Ok(layout) => (layout, None),
                Err(error) => (layout::Preferences::default(), Some(error)),
            },
            None => (layout::Preferences::default(), None),
        };
        let mut onion = OnionSkin::with_enabled(preferences.onion);
        if let Some(profile) = &profile {
            profile.legacy.apply_onion(&mut onion);
        }
        let (recoverable_sessions, recovery, recovery_error) = match profile.as_ref() {
            Some(profile) if preferences.recovery.enabled => {
                let root = profile.path.join("recovery");
                let now = pixelee_editor::recovery::unix_now_secs();
                let (found, scan_err) = match pixelee_editor::recovery::scan_recoverable_sessions(
                    &root,
                    now,
                    &preferences.recovery,
                ) {
                    Ok(sessions) => (sessions, None),
                    Err(error) => (
                        Vec::new(),
                        Some(format!("Could not scan recovery sessions. {error}")),
                    ),
                };
                static NEXT_SESSION: std::sync::atomic::AtomicU64 =
                    std::sync::atomic::AtomicU64::new(1);
                let seq = NEXT_SESSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let session_id = format!("sess-{}-{now}-{seq}", std::process::id());
                match pixelee_editor::recovery::SessionRecovery::begin(&root, session_id, now) {
                    Ok(session) => (found, Some(session), scan_err),
                    Err(error) => (
                        found,
                        None,
                        Some(match scan_err {
                            Some(prev) => {
                                format!("{prev} | Could not start recovery session. {error}")
                            }
                            None => format!("Could not start recovery session. {error}"),
                        }),
                    ),
                }
            }
            _ => (Vec::new(), None, None),
        };
        let mut app = Self {
            documents: Vec::new(),
            next_doc_id: 1,
            next_view_id: 1,
            views: Vec::new(),
            profile,
            recent: RecentFiles::default(),
            active_view: 0,
            home_open: false,
            tools: pixelee_editor::tools::all(),
            tool: 0,
            colors: ColorPanel::default(),
            canvas_button: None,
            canvas_tool: None,
            onion,
            playback: None,
            layers: layers::Panel::default(),
            tileset: crate::tileset::Panel::default(),
            tag_dialog: None,
            space_pan_armed: false,
            space_gesture_used: false,
            hand_panning: false,
            drag_remainder: 0.0,
            drag_target: None,
            preview: PreviewState::default(),
            preview_playback: None,
            drop_position: None,
            fullscreen_preview: FullscreenPreviewState::default(),
            about_open: false,
            preferences,
            preferences_dialog: None,
            bindings,
            new_sprite: None,
            sprite_dialog: None,
            slice_dialog: None,
            save_version_dialog: None,
            version_history: None,
            recorder: None,
            problem_dialog: None,
            open_folder: |folder| crate::files::open_associated(folder, false),
            output_dialog: OutputDialog::default(),
            sheet_runner: None,
            grid_dialog: None,
            pending_close_view: None,
            last_viewport_size: Vec2::new(640.0, 480.0),
            canvas_input_area: None,
            keyboard_pointer: None,
            status: profile_error,
            close_documents: None,
            close_requested: false,
            should_close: false,
            pen_pressure: None,
            velocity: VelocityMeter::default(),
            sensor: Sensor::default(),
            same_dynamics: true,
            clipboard: None,
            slice_clipboard: Vec::new(),
            video,
            script_runner,
            script_run: None,
            #[cfg(feature = "scripting")]
            script_dialogs: Default::default(),
            format_tasks: Vec::new(),
            script_menu: Vec::new(),
            script_events: script_menu::ScriptEvents::default(),
            timeline_visible: true,
            layout_mode: layout::Mode::default(),
            layout,
            window_fullscreen: false,
            pending_fullscreen: None,
            timeline_focus: false,
            handles: handles::HandleState::default(),
            closed_cache: pixelee_editor::recovery::ClosedSpriteCache::default(),
            recovery,
            recoverable_sessions,
            frame_hook: None,
            injected: Vec::new(),
            injected_mods: Modifiers::NONE,
            widget_tree: Default::default(),
            cursor_icon: egui::CursorIcon::Default,
            screenshot_wanted: false,
            screenshot: None,
        };
        if let Some(error) = recovery_error {
            app.append_status(&error);
        }
        if let Some(error) = layout_error {
            app.append_status(&format!("Could not load workspace layout. {error}"));
        }
        if let Some(profile) = &app.profile {
            for tool in &mut app.tools {
                profile.legacy.apply_tool(tool.as_mut());
                profile.apply_dynamics(tool.as_mut());
            }
            app.same_dynamics = profile.same_dynamics;
            match RecentFiles::load(&profile.path) {
                Ok(recent) => app.recent = recent,
                Err(error) => app.append_status(&format!("Could not load recent files. {error}")),
            }
        }
        // LibreSprite raises `app_boot` before it opens the command line's
        // files; here the boot scripts run on the next frames.
        app.boot_scripts();
        if !paths.is_empty() {
            app.open_paths(paths);
        }
        if app.documents.is_empty() {
            app.new_document();
        }
        app
    }

    fn default_zoom(&self) -> f32 {
        self.preferences.zoom
    }

    fn append_status(&mut self, note: &str) {
        if self.status.is_empty() {
            self.status = note.to_owned();
        } else {
            self.status.push_str(" | ");
            self.status.push_str(note);
        }
    }

    fn doc_index(&self, doc_id: usize) -> usize {
        self.documents
            .iter()
            .position(|entry| entry.id == doc_id)
            .expect("view references existing document")
    }

    fn doc(&self) -> &Document {
        let doc_id = self.views[self.active_view].doc_id;
        &self.documents[self.doc_index(doc_id)].doc
    }

    fn doc_mut(&mut self) -> &mut Document {
        let doc_id = self.views[self.active_view].doc_id;
        let index = self.doc_index(doc_id);
        &mut self.documents[index].doc
    }

    fn view(&self) -> &ViewTab {
        &self.views[self.active_view]
    }

    fn view_mut(&mut self) -> &mut ViewTab {
        &mut self.views[self.active_view]
    }

    fn record_doc_edit(&mut self, doc_id: usize, edit: pixelee_editor::Edit) {
        for view in &mut self.views {
            if view.doc_id == doc_id {
                view.canvas_cache.record(edit);
            }
        }
    }

    fn record_active_doc_edit(&mut self, edit: pixelee_editor::Edit) {
        let doc_id = self.views[self.active_view].doc_id;
        self.record_doc_edit(doc_id, edit);
    }

    fn alloc_view_id(&mut self) -> usize {
        let id = self.next_view_id;
        self.next_view_id += 1;
        id
    }

    fn view_index_by_id(&self, view_id: usize) -> Option<usize> {
        self.views.iter().position(|view| view.id == view_id)
    }

    fn view_count_for_doc(&self, doc_id: usize) -> usize {
        self.views
            .iter()
            .filter(|view| view.doc_id == doc_id)
            .count()
    }

    fn activate(&mut self, view_index: usize) {
        if !self.views.is_empty() {
            self.cancel_handle_drag();
            self.finish_gesture();
        }
        self.active_view = view_index;
        self.home_open = false;
        self.playback = None;
        self.preview_playback = None;
        self.sync_doc_tiled_mode();
        self.sync_background_color();
    }

    fn sync_doc_tiled_mode(&mut self) {
        if self.views.is_empty() {
            return;
        }
        let tiled = self.views[self.active_view].view.tiled;
        self.doc_mut().editor.set_tiled_mode(TiledMode {
            x: tiled.has_x(),
            y: tiled.has_y(),
        });
    }

    fn push_document(&mut self, mut doc: Document) {
        doc.overlays = self.layout.overlays();
        doc.editor
            .set_range_transforms(self.preferences.range_transforms);
        let doc_id = self.next_doc_id;
        self.next_doc_id += 1;
        let view_id = self.alloc_view_id();
        let mut view = ViewState::with_zoom(self.default_zoom());
        let sprite_grid = doc.editor.sprite().grid();
        if !sprite_grid.is_empty() {
            view.grid = GridSettings::new(
                sprite_grid.x(),
                sprite_grid.y(),
                sprite_grid.width(),
                sprite_grid.height(),
            );
        }
        if let Some(profile) = &self.profile {
            profile.legacy.apply_view(&mut view);
            if let Some(path) = &doc.path {
                match profile.document_settings(path) {
                    Ok(settings) => {
                        settings.apply_view(&mut view);
                        if let Some(frame) = settings.frame() {
                            doc.editor.set_frame(frame);
                        }
                    }
                    Err(error) => self.append_status(&format!(
                        "Could not read LibreSprite document preferences. {error}"
                    )),
                }
            }
        }
        self.documents.push(DocumentEntry { id: doc_id, doc });
        self.views.push(ViewTab {
            id: view_id,
            doc_id,
            view,
            canvas_cache: Canvas::default(),
        });
        self.activate(self.views.len() - 1);
    }

    fn new_sprite_defaults(&self) -> crate::dialogs::NewSprite {
        let (width, height) = self.preferences.dimensions;
        let draft = crate::dialogs::NewSprite::new(width, height)
            .with_color_profile(self.preferences.new_sprite_profile);
        self.profile.as_ref().map_or(draft, |profile| {
            draft.with_depth(profile.legacy.new_sprite_depth())
        })
    }

    fn new_document(&mut self) {
        self.create_sprite(self.new_sprite_defaults());
    }

    fn reopen_closed_file(&mut self) {
        let now = pixelee_editor::recovery::unix_now_secs();
        match self
            .closed_cache
            .reopen_last(now, &self.preferences.recovery)
        {
            Ok(Some(reopened)) => {
                let path = reopened.path;
                let doc = Document::from_editor(reopened.document, path.clone());
                self.push_document(doc);
                self.home_open = false;
                if let Some(ref opened) = path {
                    self.record_recent(opened);
                }
                self.status = if reopened.from_memory {
                    format!("Reopened {} from memory", reopened.title)
                } else {
                    format!("Reopened {}", reopened.title)
                };
            }
            Ok(None) => self.status = String::from("No closed file to reopen"),
            Err(error) => self.status = error.to_string(),
        }
    }

    fn tick_recovery(&mut self) {
        let now = pixelee_editor::recovery::unix_now_secs();
        if !self.preferences.recovery.enabled {
            if let Some(recovery) = self.recovery.take() {
                let _ = recovery.finish_clean(&[], now, &self.preferences.recovery);
            }
            return;
        }
        if self.recovery.is_none()
            && let Some(profile) = &self.profile
        {
            static NEXT_SESSION: std::sync::atomic::AtomicU64 =
                std::sync::atomic::AtomicU64::new(1);
            let seq = NEXT_SESSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let session_id = format!("sess-{}-{now}-{seq}", std::process::id());
            if let Ok(session) = pixelee_editor::recovery::SessionRecovery::begin(
                profile.path.join("recovery"),
                session_id,
                now,
            ) {
                self.recovery = Some(session);
            }
        }
        let Some(recovery) = &mut self.recovery else {
            return;
        };
        for entry in &self.documents {
            let title = entry.doc.name();
            let _ = recovery.snapshot_if_due(
                entry.id as u64,
                &entry.doc.editor,
                entry.doc.path.as_deref(),
                &title,
                now,
                &self.preferences.recovery,
            );
        }
    }

    fn recover_pending_sessions(&mut self) {
        let sessions = std::mem::take(&mut self.recoverable_sessions);
        let mut recovered_count = 0usize;
        let mut last_error = None;
        for session in sessions {
            let mut all_ok = true;
            for entry in &session.documents {
                match session.open_document(entry) {
                    Ok(editor) => {
                        let doc = Document::from_editor(editor, entry.source_path.clone());
                        self.push_document(doc);
                        self.home_open = false;
                        recovered_count += 1;
                    }
                    Err(error) => {
                        all_ok = false;
                        last_error = Some(error.to_string());
                    }
                }
            }
            if all_ok {
                let _ = pixelee_editor::recovery::discard_session(&session.session_dir);
            } else {
                self.recoverable_sessions.push(session);
            }
        }
        if let Some(error) = last_error {
            self.status = error;
        } else if recovered_count > 0 {
            self.status = format!("Recovered {recovered_count} document(s)");
        }
    }

    fn dismiss_pending_sessions(&mut self) {
        for session in self.recoverable_sessions.drain(..) {
            let _ = pixelee_editor::recovery::discard_session(&session.session_dir);
        }
    }

    fn create_sprite(&mut self, draft: crate::dialogs::NewSprite) {
        let mut sprite = match draft.sprite() {
            Ok(sprite) => sprite,
            Err(error) => {
                self.status = error.to_string();
                return;
            }
        };
        if let Some(profile) = &self.profile
            && let Ok(project) = Project::open(&profile.path.join("palettes").join("default.ase"))
            && !project.sprite.palette(0).is_empty()
        {
            sprite
                .palettes
                .insert(0, project.sprite.palette(0).to_vec());
        }
        self.push_document(Document::new(Project::new(sprite), None));
    }

    fn open(&mut self, path: PathBuf) -> bool {
        if let Some(doc_id) = self
            .documents
            .iter()
            .find(|entry| {
                entry
                    .doc
                    .path
                    .as_ref()
                    .is_some_and(|open| same_path(open, &path))
            })
            .map(|entry| entry.id)
            && let Some(view_index) = self.views.iter().position(|view| view.doc_id == doc_id)
        {
            self.activate(view_index);
            self.status.clear();
            self.record_recent(&path);
            return true;
        }
        if self.script_runner.is_some() && extension(&path) == "js" {
            return self.install_script(&path);
        }
        if extension(&path) == "aseprite-extension" {
            return self.install_extension(&path);
        }
        if self.open_with_script_format(&path) {
            return true;
        }
        match Project::open(&path) {
            Ok(project) => {
                self.status.clear();
                self.record_recent(&path);
                self.push_document(Document::new(project, Some(path)));
                true
            }
            Err(error) => {
                self.status = format!("Could not open {}. {error}", path.display());
                false
            }
        }
    }

    fn record_recent(&mut self, path: &Path) {
        self.recent.record(path);
        if let Some(profile) = &self.profile
            && let Err(error) = self.recent.save(&profile.path)
        {
            self.append_status(&format!("Could not save recent files. {error}"));
        }
    }

    fn open_paths(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let mut errors = Vec::new();
        for path in paths {
            if !self.open(path) {
                errors.push(std::mem::take(&mut self.status));
            }
        }
        if !errors.is_empty() {
            self.append_status(&errors.join(" | "));
        }
    }

    fn duplicate_active_view(&mut self) {
        if self.views.is_empty() {
            return;
        }
        self.finish_gesture();
        let view_id = self.alloc_view_id();
        let active = &self.views[self.active_view];
        let duplicate = ViewTab {
            id: view_id,
            doc_id: active.doc_id,
            view: active.view.clone(),
            canvas_cache: Canvas::default(),
        };
        let insert_at = self.active_view + 1;
        self.views.insert(insert_at, duplicate);
        self.activate(insert_at);
    }

    fn close_view(&mut self, view_index: usize) {
        if view_index >= self.views.len() {
            return;
        }
        let view_id = self.views[view_index].id;
        let doc_id = self.views[view_index].doc_id;
        let is_last_view_for_doc = self.view_count_for_doc(doc_id) == 1;
        if view_index == self.active_view {
            self.finish_gesture();
        }
        if is_last_view_for_doc && self.documents[self.doc_index(doc_id)].doc.dirty() {
            self.pending_close_view = Some(view_id);
            return;
        }
        self.force_close_view(view_index);
    }

    fn force_close_view_by_id(&mut self, view_id: usize) {
        if let Some(view_index) = self.view_index_by_id(view_id) {
            self.force_close_view(view_index);
        }
    }

    fn force_close_view(&mut self, view_index: usize) {
        if view_index >= self.views.len() {
            return;
        }
        if view_index == self.active_view {
            self.finish_gesture();
        }
        let removed = self.views.remove(view_index);
        if self.view_count_for_doc(removed.doc_id) == 0 {
            let doc_idx = self.doc_index(removed.doc_id);
            let entry = self.documents.remove(doc_idx);
            self.layers.forget_document(removed.doc_id);
            self.colors.forget_document(removed.doc_id);
            if let Some(recovery) = &mut self.recovery {
                let _ = recovery.remove_document(removed.doc_id as u64);
            }
            if entry.doc.path.is_some() || entry.doc.dirty() {
                let title = entry.doc.name();
                self.closed_cache.record_close(
                    entry.doc.editor,
                    entry.doc.path,
                    title,
                    pixelee_editor::recovery::unix_now_secs(),
                    &self.preferences.recovery,
                );
            }
        }
        if self.views.is_empty() {
            self.new_document();
            self.home_open = true;
            return;
        }
        let next_active = if view_index < self.active_view {
            self.active_view - 1
        } else {
            self.active_view.min(self.views.len() - 1)
        };
        self.active_view = next_active;
        self.sync_doc_tiled_mode();
        self.sync_background_color();
    }

    /// The extensions the Open picker shows, script formats included.
    fn open_dialog_extensions(&self) -> Vec<String> {
        let mut extensions: Vec<String> = open_picker_extensions()
            .into_iter()
            .map(str::to_owned)
            .collect();
        extensions.extend(self.script_open_extensions());
        extensions
    }

    fn open_dialog(&mut self, window: Option<&Window>) {
        let extensions = self.open_dialog_extensions();
        let mut dialog = rfd::FileDialog::new().add_filter("Sprites and images", &extensions);
        if let Some(window) = window {
            dialog = dialog.set_parent(window);
        }
        if let Some(paths) = dialog.pick_files() {
            self.open_paths(paths);
        }
    }

    fn save(&mut self, choose_path: bool, window: Option<&Window>) {
        self.finish_gesture();
        let doc_id = self.views[self.active_view].doc_id;
        self.save_document(doc_id, choose_path, window);
    }

    fn save_document(&mut self, id: usize, choose_path: bool, window: Option<&Window>) -> bool {
        let index = self.doc_index(id);
        let ase = save_picker_format();
        let doc = &self.documents[index].doc;
        let existing = doc
            .path
            .as_ref()
            .filter(|path| ase.supports_extension(&extension(path)));
        let destination = if choose_path || existing.is_none() {
            self.pick_save_path(index, window)
        } else {
            existing.cloned()
        };
        let Some(path) = destination else {
            return false;
        };
        self.save_document_to(id, &path)
    }

    fn pick_save_path(&self, index: usize, window: Option<&Window>) -> Option<PathBuf> {
        let ase = save_picker_format();
        let default_ext = ase.primary_extension();
        let name = self.documents[index]
            .doc
            .path
            .as_deref()
            .and_then(Path::file_stem)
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
    }

    fn check_save_path(&mut self, path: &Path, allowed_doc: Option<usize>) -> bool {
        if !save_picker_format().supports_extension(&extension(path)) {
            self.status = "Choose an ASE or ASEPRITE filename to save the project.".into();
            return false;
        }
        if self.documents.iter().any(|entry| {
            allowed_doc != Some(entry.id)
                && entry
                    .doc
                    .path
                    .as_ref()
                    .is_some_and(|current| same_path(current, path))
        }) {
            self.status = "Choose a destination that is not open in Pixelee Studio.".into();
            return false;
        }
        true
    }

    fn save_document_to(&mut self, id: usize, path: &Path) -> bool {
        if !self.check_save_path(path, Some(id)) {
            return false;
        }
        let index = self.doc_index(id);
        let doc = &mut self.documents[index].doc;
        match doc.editor.session_mut().save_ase(path) {
            Ok(()) => {
                doc.path = Some(path.to_owned());
                let name = doc.name();
                self.status = format!("Saved {name}");
                if let Some(recovery) = &mut self.recovery {
                    let _ = recovery.remove_document(id as u64);
                }
                self.record_recent(path);
                true
            }
            Err(error) => {
                self.status = format!("Could not save {}. {error}", path.display());
                false
            }
        }
    }

    fn save_copy(&mut self, window: Option<&Window>) {
        self.finish_gesture();
        let index = self.doc_index(self.views[self.active_view].doc_id);
        if let Some(path) = self.pick_save_path(index, window) {
            self.save_copy_to(&path);
        }
    }

    fn save_copy_to(&mut self, path: &Path) -> bool {
        if !self.check_save_path(path, None) {
            return false;
        }
        let result =
            pixelee_codecs::atomic_write(path, |file| self.doc().editor.session().write_ase(file));
        match result {
            Ok(()) => {
                self.status = format!("Saved a copy to {}", path.display());
                true
            }
            Err(error) => {
                self.status = format!("Could not save a copy to {}. {error}", path.display());
                false
            }
        }
    }

    fn show_associated(&mut self, folder: bool) {
        if let Some(path) = &self.doc().path
            && let Err(error) = open_associated(path, folder)
        {
            self.status = format!("Could not open {}. {error}", path.display());
        }
    }

    fn run_script(&mut self, window: Option<&Window>) {
        if self.script_runner.is_none() || self.script_run.is_some() {
            return;
        }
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
        self.start_script(path);
    }

    fn apply_output(&mut self, action: Output, window: Option<&Window>) {
        let output_path = |ext: &str| {
            let mut dialog = rfd::FileDialog::new()
                .add_filter(ext, &[ext])
                .set_file_name(format!("sprite.{ext}"));
            if let Some(window) = window {
                dialog = dialog.set_parent(window);
            }
            dialog.save_file().map(|path| path.with_extension(ext))
        };
        let result: Result<Option<pixelee_editor::Edit>> = match action {
            Output::Frame(settings) => {
                let ext = settings.extension();
                let destination = std::mem::take(&mut self.output_dialog.export_destination);
                let doc = self.doc();
                if !destination.trim().is_empty() {
                    match export_destination(&destination, doc.path.as_deref(), ext) {
                        Ok(path) => {
                            if !self.output_is_open(&path)
                                && confirm_export_replacement(&path, window)
                                && self.export_as_to(path, settings)
                            {
                                self.doc_mut().export_destination = destination;
                            }
                        }
                        Err(error) => self.status = error.to_owned(),
                    }
                    return;
                }
                let suggested = doc
                    .last_export
                    .as_ref()
                    .or(doc.path.as_ref())
                    .map(|path| path.with_extension(ext));
                let mut dialog = rfd::FileDialog::new()
                    .add_filter(ext, &[ext])
                    .set_file_name(format!("sprite.{ext}"));
                if let Some(suggested) = &suggested {
                    if let Some(folder) = suggested.parent() {
                        dialog = dialog.set_directory(folder);
                    }
                    if let Some(name) = suggested.file_name().and_then(|name| name.to_str()) {
                        dialog = dialog.set_file_name(name);
                    }
                }
                if let Some(window) = window {
                    dialog = dialog.set_parent(window);
                }
                if let Some(path) = dialog.save_file() {
                    let target = path.with_extension(ext);
                    if (path == target || confirm_export_replacement(&target, window))
                        && self.export_as_to(target, settings)
                    {
                        self.doc_mut().export_destination.clear();
                    }
                }
                return;
            }
            Output::Import(settings) => {
                let Some(run) = self.sheet_runner else { return };
                run(&mut self.doc_mut().editor, SheetOperation::Import(settings))
            }
            Output::Sheet(settings) => {
                let Some(run) = self.sheet_runner else { return };
                let Some(path) = output_path("png") else {
                    return;
                };
                if self.output_is_open(&path)
                    || (settings.metadata && self.output_is_open(&path.with_extension("json")))
                {
                    return;
                }
                match run(
                    &mut self.doc_mut().editor,
                    SheetOperation::Export(path.clone(), settings),
                ) {
                    Ok(edit) => {
                        self.status = format!("Exported {}", path.display());
                        Ok(edit)
                    }
                    Err(error) => Err(error),
                }
            }
            Output::Filter(filter, target) => self
                .doc_mut()
                .editor
                .apply_filter(&filter, target)
                .map_err(Into::into),
        };
        match result {
            Ok(Some(edit)) => self.record_active_doc_edit(edit),
            Ok(None) => {}
            Err(error) => self.status = error.to_string(),
        }
    }

    fn output_is_open(&mut self, path: &Path) -> bool {
        if self.documents.iter().any(|entry| {
            entry
                .doc
                .path
                .as_ref()
                .is_some_and(|current| same_path(current, path))
        }) {
            self.status = "Choose an export destination that is not open in Pixelee Studio.".into();
            return true;
        }
        false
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
        let scripted = self.script_save_formats();
        for format in &scripted {
            dialog = dialog.add_filter(&format.name, &format.extensions);
        }
        if let Some(window) = window {
            dialog = dialog.set_parent(window);
        }
        let Some(path) = dialog.save_file() else {
            return;
        };
        // A script format keeps its own extension; anything else is a PNG.
        let chosen = extension(&path);
        let path = if scripted.iter().any(|format| {
            format
                .extensions
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(&chosen))
        }) {
            path
        } else {
            path.with_extension(ext)
        };
        self.export_frame_to(path);
    }

    fn export_frame_to(&mut self, path: PathBuf) {
        self.finish_gesture();
        if self.documents.iter().any(|entry| {
            entry
                .doc
                .path
                .as_ref()
                .is_some_and(|current| same_path(current, &path))
        }) {
            self.status = "Choose an export destination that is not open in Pixelee Studio.".into();
            return;
        }
        if self.export_with_script_format(&path) {
            return;
        }
        let doc = self.doc();
        match pixelee_codecs::save_frame(doc.editor.sprite(), doc.editor.frame(), &path) {
            Ok(()) => {
                self.status = format!("Exported {}", path.display());
                let doc = self.doc_mut();
                doc.last_export = Some(path);
                doc.export_settings = None;
                doc.export_destination.clear();
            }
            Err(error) => self.status = format!("Could not export PNG. {error}"),
        }
    }

    fn export_as_to(&mut self, path: PathBuf, settings: crate::dialogs::export::Settings) -> bool {
        self.finish_gesture();
        if self.output_is_open(&path) {
            return false;
        }
        let doc = self.doc();
        match settings.save(&doc.editor, doc.range.as_ref(), &path) {
            Ok(()) => {
                self.status = format!("Exported {}", path.display());
                let doc = self.doc_mut();
                doc.last_export = Some(path);
                doc.export_settings = Some(settings);
                true
            }
            Err(error) => {
                self.status = format!("Could not export {}. {error}", path.display());
                false
            }
        }
    }

    fn repeat_last_export(&mut self, window: Option<&Window>) {
        if let Some(path) = self.doc().last_export.clone() {
            if let Some(settings) = self.doc().export_settings {
                self.export_as_to(path, settings);
            } else {
                self.export_frame_to(path);
            }
        } else {
            self.export_png(window);
        }
    }

    fn undo(&mut self, redo: bool) {
        self.undo_by(redo, false);
    }

    /// Undo or Redo one step, or with `whole` the whole scripted action.
    fn undo_by(&mut self, redo: bool, whole: bool) {
        if self.cancel_handle_drag() {
            return;
        }
        // Undo and Redo during a Move drag cancel it, and the drag ends at the release.
        if !self.doc().editor.moving_cels() {
            self.finish_gesture();
        }
        let session = self.doc().editor.session();
        let action = if redo {
            session.next_redo_action()
        } else {
            session.latest_action()
        };
        let edit = {
            let editor = &mut self.doc_mut().editor;
            match (redo, whole) {
                (false, false) => editor.undo(),
                (true, false) => editor.redo(),
                (false, true) => editor.undo_action(),
                (true, true) => editor.redo_action(),
            }
        };
        if let Some(edit) = edit {
            self.record_active_doc_edit(edit);
        }
        if whole {
            self.status = match (action, redo) {
                (Some(action), false) => {
                    format!("Undid the script action \u{201c}{}\u{201d}", action.name)
                }
                (Some(action), true) => {
                    format!("Redid the script action \u{201c}{}\u{201d}", action.name)
                }
                (None, false) => {
                    "The latest change is not a script action. Use Undo to take it back.".into()
                }
                (None, true) => {
                    "The next change to redo is not a script action. Use Redo to put it back."
                        .into()
                }
            };
        }
    }

    fn add_layer(&mut self) {
        self.apply_layer_action(layers::Action::Edit(LayerCommand::New {
            name: None,
            group: false,
            after: self.doc().editor.layer(),
        }));
    }

    fn add_frame(&mut self) {
        self.finish_gesture();
        let result = self.doc_mut().editor.add_frame();
        match result {
            Ok(edit) => self.record_active_doc_edit(edit),
            Err(error) => self.status = error.to_string(),
        }
    }

    fn slice_tool_focused(&self) -> bool {
        !self.timeline_focus && self.tools[self.tool].shows_slices()
    }

    fn copy_selection(&mut self) {
        if self.slice_tool_focused() {
            let slices = self.doc().editor.copy_selected_slices();
            if !slices.is_empty() {
                self.status = format!("Copied {} slice(s)", slices.len());
                self.slice_clipboard = slices;
            }
            return;
        }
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

    /// Ctrl+X: with Timeline focus and a range, clears the range's cels without copying them,
    /// as the Timeline's Cut does; otherwise cuts the selected pixels of the active cel.
    fn cut(&mut self) {
        self.finish_gesture();
        if self.slice_tool_focused() {
            let slices = self.doc().editor.copy_selected_slices();
            if slices.is_empty() {
                return;
            }
            match self.doc_mut().editor.delete_selected_slices() {
                Ok(Some(edit)) => {
                    self.slice_clipboard = slices;
                    self.record_active_doc_edit(edit);
                }
                Ok(None) => {}
                Err(error) => self.status = error.to_string(),
            }
            return;
        }
        let background = self.colors.background();
        if self.timeline_focus
            && let Some(range) = self.doc().editor.range().cloned()
        {
            let editor = &mut self.doc_mut().editor;
            editor.finish();
            match editor.session_mut().cut_range(&range, background) {
                Ok(cut) => {
                    if let Some(edit) = cut.edit {
                        self.record_active_doc_edit(edit);
                    }
                    if cut.locked_layers {
                        self.status = "Locked layers were not cut.".into();
                    }
                }
                Err(error) => self.status = error.to_string(),
            }
            return;
        }
        let copied = self.doc().editor.copy();
        let editor = &mut self.doc_mut().editor;
        editor.set_background_color(background);
        match editor.cut_to(&mut MemoryClipboard::default()) {
            Ok(Some(edit)) => {
                self.record_active_doc_edit(edit);
                if let Ok(image) = copied {
                    if let Some(video) = &self.video
                        && let Ok(items) = encode_clipboard_image(&image)
                    {
                        let _ = pixelee_platform::set_clipboard_mime_data(video, items);
                    }
                    self.clipboard = Some(image);
                }
            }
            Ok(None) => {}
            Err(error) => self.status = error.to_string(),
        }
    }

    /// Esc: cancels a canvas gesture, else clears the range when the Timeline has focus, else
    /// hides the selection.
    fn escape(&mut self) {
        if self.cancel_handle_drag() {
            return;
        }
        if self.canvas_button.is_some() {
            if let Some(edit) = self.doc_mut().editor.cancel() {
                self.record_active_doc_edit(edit);
            }
            return;
        }
        if self.timeline_focus && self.doc().range.is_some() {
            let doc = self.doc_mut();
            doc.range = None;
            doc.anchor = None;
            self.sync_range();
            return;
        }
        self.doc_mut().editor.set_selection(None);
    }

    /// Clears the range when the active frame or layer changed outside the Timeline, except
    /// during playback, and hands the editor the range that multi-cel edits use.
    fn sync_range(&mut self) {
        if self.views.is_empty() {
            return;
        }
        let playing = self.playback.is_some();
        let visible = self.timeline_visible;
        let doc = self.doc_mut();
        let site = (doc.editor.frame(), doc.editor.layer());
        if site != doc.site {
            if !playing {
                doc.range = None;
                doc.anchor = None;
            }
            doc.site = site;
        }
        let routed = CelRange::routed(doc.range.as_ref(), visible).cloned();
        if doc.editor.range() != routed.as_ref() {
            doc.editor.set_range(routed);
        }
    }

    /// Commands that still run during a Move or handle drag: the ones that cancel it, and view
    /// changes.
    fn runs_during_drag(command: Command) -> bool {
        matches!(
            command,
            Command::Undo
                | Command::Redo
                | Command::UndoAction
                | Command::RedoAction
                | Command::Deselect
                | Command::ZoomIn
                | Command::ZoomOut
                | Command::Zoom100
                | Command::ZoomFit
                | Command::ScrollCenter
        )
    }

    fn paste(&mut self) {
        self.finish_gesture();
        if self.slice_tool_focused() {
            let slices = self.slice_clipboard.clone();
            match self.doc_mut().editor.paste_slices(slices) {
                Ok(Some(edit)) => self.record_active_doc_edit(edit),
                Ok(None) => {}
                Err(error) => self.status = error.to_string(),
            }
            return;
        }
        let Some(image) = self.clipboard_image() else {
            return;
        };
        let result = self.doc_mut().editor.paste(image);
        match result {
            Ok(edit) => self.record_active_doc_edit(edit),
            Err(error) => self.status = error.to_string(),
        }
    }

    /// The image to paste: the system clipboard's PNG or BMP image, or else the last image
    /// copied here.
    fn clipboard_image(&self) -> Option<Image> {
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
        image
    }

    fn command_available(&self, command: Command) -> bool {
        if command == Command::ToggleFullscreen {
            return self.video.is_some();
        }
        if command == Command::AdvancedMode {
            return true;
        }
        if matches!(
            command,
            Command::ToggleSessionRecorder | Command::MarkProblem | Command::OpenRecordingsFolder
        ) {
            return self.recorder.is_some();
        }
        if self.home_open {
            return matches!(
                command,
                Command::New
                    | Command::Open
                    | Command::ReopenClosedFile
                    | Command::Home
                    | Command::NextTab
                    | Command::PrevTab
                    | Command::CloseTab
                    | Command::CloseAll
                    | Command::Preferences
            );
        }
        match command {
            Command::OpenWithApp | Command::OpenInFolder => self.doc().path.is_some(),
            Command::Script => self.script_runner.is_some(),
            Command::ImportSheet | Command::ExportSheet => self.sheet_runner.is_some(),
            Command::Filter => self.doc().editor.layer().is_some(),
            Command::DeleteSlices => {
                self.slice_tool_focused() && !self.doc().editor.selected_slices().is_empty()
            }
            Command::SavePalette => {
                let editor = &self.doc().editor;
                !editor.sprite().palette(editor.frame()).is_empty()
            }
            Command::SelectionAsGrid | Command::FillSelection | Command::StrokeSelection => {
                self.doc().editor.selection().is_some()
            }
            Command::NewLayerViaCopy | Command::NewLayerViaCut => {
                self.doc().editor.layer().is_some()
            }
            Command::LayerProperties | Command::LayerVisibility => {
                self.doc().editor.layer().is_some()
            }
            _ => true,
        }
    }

    fn command_checked(&self, command: Command) -> bool {
        if command == Command::ToggleSessionRecorder {
            return self
                .recorder
                .as_ref()
                .is_some_and(|recorder| recorder.prefs().enabled);
        }
        if let Some(checked) = self.layout.enabled(command) {
            return checked;
        }
        if let Some(checked) = self.doc().overlays.enabled(command) {
            return checked;
        }
        let view = &self.view().view;
        match command {
            Command::AdvancedMode => !self.layout_mode.shows_chrome(),
            Command::ToggleFullscreen => self.pending_fullscreen.unwrap_or(self.window_fullscreen),
            Command::Home => self.home_open,
            Command::LayerVisibility => self.current_layer().is_some_and(|layer| layer.visible()),
            Command::ShowGrid => view.show_grid,
            Command::ShowPixelGrid => view.show_pixel_grid,
            Command::SnapToGrid => view.snap_to_grid,
            Command::TiledNone => view.tiled == TiledAxis::None,
            Command::TiledBoth => view.tiled == TiledAxis::Both,
            Command::TiledX => view.tiled == TiledAxis::X,
            Command::TiledY => view.tiled == TiledAxis::Y,
            Command::TogglePreview => self.preview.open,
            Command::Timeline => self.timeline_visible,
            Command::FullscreenPreview => self.fullscreen_preview.active,
            _ => false,
        }
    }

    fn save_layout(&mut self) {
        if let Some(profile) = &self.profile
            && let Err(error) = self.layout.save(&profile.path)
        {
            self.append_status(&format!("Could not save workspace layout. {error}"));
        }
    }

    fn dispatch(&mut self, command: Command, window: Option<&Window>) {
        if self.dragging() && !Self::runs_during_drag(command) {
            return;
        }
        let spec = COMMANDS.iter().find(|spec| spec.command == command);
        if let (Some(recorder), Some(spec)) = (&mut self.recorder, spec) {
            recorder.command(spec.legacy_id, spec.label);
        }
        self.run_command(command, window);
        if let Some(recorder) = &mut self.recorder {
            recorder.command_finished();
        }
    }

    fn run_command(&mut self, command: Command, window: Option<&Window>) {
        match command {
            Command::New => self.new_sprite = Some(self.new_sprite_defaults()),
            Command::Preferences => {
                self.finish_gesture();
                self.preferences_dialog = Some(crate::prefs::Draft::new(
                    crate::prefs::Preferences {
                        onion: self.onion.enabled,
                        zoom: self.view().view.zoom,
                        ..self.preferences
                    },
                    self.bindings.clone(),
                ));
            }
            Command::CanvasSize
            | Command::SpriteSize
            | Command::ColorMode
            | Command::SpriteProperties => {
                self.finish_gesture();
                self.playback = None;
                self.preview_playback = None;
                let sprite = self.doc().editor.sprite();
                self.sprite_dialog = Some(crate::dialogs::SpriteDraft::new(command, sprite));
            }
            Command::SliceProperties => {
                self.finish_gesture();
                self.playback = None;
                self.preview_playback = None;
                let id = self.view().doc_id;
                self.slice_dialog =
                    Some((id, crate::dialogs::slice::Dialog::new(&self.doc().editor)));
            }
            Command::Open => self.open_dialog(window),
            Command::Save => self.save(false, window),
            Command::SaveAs => self.save(true, window),
            Command::Script => self.run_script(window),
            Command::ExportPng => self.export_png(window),
            Command::ExportOptions
            | Command::ImportSheet
            | Command::ExportSheet
            | Command::Filter => {
                self.finish_gesture();
                self.playback = None;
                self.preview_playback = None;
                let index = self.doc_index(self.views[self.active_view].doc_id);
                self.output_dialog
                    .open(command, self.documents[index].doc.editor.sprite());
                if command == Command::ExportOptions
                    && let Some(settings) = self.documents[index].doc.export_settings
                {
                    let doc = &self.documents[index].doc;
                    self.output_dialog.export = settings;
                    self.output_dialog
                        .export_destination
                        .clone_from(&doc.export_destination);
                }
            }
            Command::SaveCopy => self.save_copy(window),
            Command::SaveVersion => self.save_version(window),
            Command::VersionHistory => self.open_version_history(),
            Command::ToggleSessionRecorder => self.toggle_recorder(),
            Command::MarkProblem => self.mark_problem(),
            Command::OpenRecordingsFolder => self.open_recordings_folder(),
            Command::OpenWithApp => self.show_associated(false),
            Command::OpenInFolder => self.show_associated(true),
            Command::RepeatLastExport => self.repeat_last_export(window),
            Command::ReopenClosedFile => self.reopen_closed_file(),
            Command::CloseAll => self.request_close_documents(false),
            Command::Undo => self.undo(false),
            Command::Redo => self.undo(true),
            Command::UndoAction => self.undo_by(false, true),
            Command::RedoAction => self.undo_by(true, true),
            Command::Copy => self.copy_selection(),
            Command::Cut => self.cut(),
            Command::DeleteSlices if self.command_available(command) => {
                match self.doc_mut().editor.delete_selected_slices() {
                    Ok(Some(edit)) => self.record_active_doc_edit(edit),
                    Ok(None) => {}
                    Err(error) => self.status = error.to_string(),
                }
            }
            Command::DeleteSlices => {}
            Command::Paste => self.paste(),
            Command::PasteAsNewSprite => self.paste_special(None),
            Command::PasteAsNewLayer => self.paste_special(Some(PasteTarget::NewLayer)),
            Command::PasteAsNewReferenceLayer => {
                self.paste_special(Some(PasteTarget::ReferenceLayer))
            }
            Command::FillSelection => self.paint_selection(false),
            Command::StrokeSelection => self.paint_selection(true),
            Command::NewLayerViaCopy => self.new_layer_via(false),
            Command::NewLayerViaCut => self.new_layer_via(true),
            Command::Deselect => self.escape(),
            Command::Timeline => {
                self.timeline_visible = !self.timeline_visible;
                self.sync_range();
            }
            Command::Playback => self.toggle_play(),
            Command::AddLayer => self.add_layer(),
            Command::NextLayer => self.goto_layer(true),
            Command::PreviousLayer => self.goto_layer(false),
            Command::LayerProperties => {
                self.finish_gesture();
                let doc_id = self.views[self.active_view].doc_id;
                let doc = self.doc_index(doc_id);
                self.layers
                    .open_properties(doc_id, &self.documents[doc].doc.editor);
            }
            Command::LayerVisibility => {
                if let Some(layer) = self.current_layer() {
                    self.apply_layer_action(layers::Action::Visible(layer.id(), !layer.visible()));
                }
            }
            Command::PaletteEditor => self.open_palette_editor(),
            Command::AddColor => {
                let action = self.colors.add_foreground(&self.doc().editor);
                self.apply_palette_action(action);
            }
            Command::SwapColors => {
                self.finish_gesture();
                self.colors.swap();
                self.sync_background_color();
            }
            Command::LoadPalette => self.load_palette(window),
            Command::SavePalette => self.save_palette(window),
            Command::AddFrame => self.add_frame(),
            Command::ZoomIn => self.view_mut().view.zoom_in(),
            Command::ZoomOut => self.view_mut().view.zoom_out(),
            Command::Zoom100 => self.view_mut().view.set_zoom(1.0),
            Command::ZoomFit => {
                let sprite = self.doc().editor.sprite();
                let (w, h, ratio) = (sprite.width, sprite.height, sprite.pixel_ratio().as_array());
                let vp = self.last_viewport_size;
                self.view_mut().view.fit_to_viewport_with_ratio(
                    w,
                    h,
                    ratio,
                    (vp.x - 32.0).max(1.0),
                    (vp.y - 62.0).max(1.0),
                );
            }
            Command::ScrollCenter => self.view_mut().view.scroll_center(),
            Command::Home => self.home_open = !self.home_open,
            Command::ShowGrid => {
                let view = &mut self.view_mut().view;
                view.show_grid = !view.show_grid;
            }
            Command::ShowPixelGrid => {
                let view = &mut self.view_mut().view;
                view.show_pixel_grid = !view.show_pixel_grid;
            }
            Command::SnapToGrid => {
                let view = &mut self.view_mut().view;
                view.snap_to_grid = !view.snap_to_grid;
            }
            Command::GridSettings => {
                self.grid_dialog = Some(self.view().view.grid);
            }
            Command::SelectionAsGrid => {
                if let Some(bounds) = self.doc().editor.selection() {
                    self.view_mut()
                        .view
                        .set_grid_from_selection(bounds.x, bounds.y, bounds.w, bounds.h);
                } else {
                    self.status = "Select an area first to use it as the grid.".into();
                }
            }
            Command::TiledNone => {
                self.view_mut().view.tiled = TiledAxis::None;
                self.sync_doc_tiled_mode();
            }
            Command::TiledBoth => {
                self.view_mut().view.toggle_tiled(TiledAxis::Both);
                self.sync_doc_tiled_mode();
            }
            Command::TiledX => {
                self.view_mut().view.toggle_tiled(TiledAxis::X);
                self.sync_doc_tiled_mode();
            }
            Command::TiledY => {
                self.view_mut().view.toggle_tiled(TiledAxis::Y);
                self.sync_doc_tiled_mode();
            }
            Command::TogglePreview => {
                self.preview.toggle();
                if !self.preview.open {
                    self.preview.playing = false;
                    self.preview_playback = None;
                }
            }
            Command::AdvancedMode => {
                self.layout_mode = self.layout_mode.next();
                if !self.layout_mode.shows_context() {
                    self.timeline_focus = false;
                }
            }
            Command::ToggleFullscreen => {
                if window.is_some() {
                    self.pending_fullscreen = Some(!self.command_checked(command));
                }
            }
            Command::AlternateTimeline
            | Command::AlternateToolbar
            | Command::AlternateTouchbar
            | Command::ToggleTouchbar
            | Command::ShowExtras => {
                self.layout.toggle(command);
                self.save_layout();
            }
            Command::ShowBrushPreview | Command::ShowLayerEdges | Command::ShowSelectionEdges => {
                let overlays = {
                    let doc = self.doc_mut();
                    doc.overlays.toggle(command);
                    doc.overlays
                };
                self.layout.remember_overlay(command, overlays);
                self.save_layout();
            }
            Command::FullscreenPreview => {
                if self.fullscreen_preview.active {
                    self.fullscreen_preview.close();
                } else {
                    let view = &self.view().view;
                    self.fullscreen_preview.open(view.zoom, view.scroll);
                }
            }
            Command::DuplicateView => self.duplicate_active_view(),
            Command::NextTab => {
                if self.views.len() > 1 {
                    let next = (self.active_view + 1) % self.views.len();
                    self.activate(next);
                }
            }
            Command::PrevTab => {
                if self.views.len() > 1 {
                    let prev = if self.active_view == 0 {
                        self.views.len() - 1
                    } else {
                        self.active_view - 1
                    };
                    self.activate(prev);
                }
            }
            Command::CloseTab => self.close_view(self.active_view),
        }
    }

    fn selection_shortcut_context(&self) -> bool {
        !self.home_open
            && !self.views.is_empty()
            && self.doc().editor.mask().is_some()
            && self.tools[self.tool].group() == pixelee_editor::ToolGroup::Selection
    }

    fn playback_uses_default_space(&self) -> bool {
        if self.custom_binding("PlayAnimation").is_some() {
            return false;
        }
        let Some(profile) = &self.profile else {
            return true;
        };
        let has_override = profile.shortcuts.iter().any(|s| {
            s.action == "PlayAnimation"
                && s.context.applies(self.selection_shortcut_context())
                && (!s.removed || s.key == Key::Space)
        });
        !has_override
    }

    fn modifiers_match_shortcut(mut actual: Modifiers, expected: Modifiers, key: Key) -> bool {
        if matches!(key, Key::Equals | Key::Plus | Key::Minus) && !expected.shift {
            actual.shift = false;
        }
        actual.matches_exact(expected)
    }

    fn selection_binding(&self, id: &str) -> Option<&Option<String>> {
        self.selection_shortcut_context()
            .then(|| crate::prefs::selection_binding_id(id))
            .and_then(|key| self.bindings.get(&key))
    }

    fn custom_binding(&self, id: &str) -> Option<&Option<String>> {
        self.selection_binding(id).or_else(|| self.bindings.get(id))
    }

    fn take_shortcut(
        &self,
        ctx: &egui::Context,
        id: &str,
        defaults: impl IntoIterator<Item = (Modifiers, Key)>,
    ) -> bool {
        if let Some(binding) = self.custom_binding(id) {
            let Some(binding) = binding.as_deref() else {
                return false;
            };
            if binding.ends_with("Mouse X1") || binding.ends_with("Mouse X2") {
                return ctx.input_mut(|input| {
                    let Some(index) = input.events.iter().position(|event| {
                        crate::prefs::mouse_binding(event).is_some_and(|pressed| pressed == binding)
                    }) else {
                        return false;
                    };
                    input.events.remove(index);
                    true
                });
            }
            return crate::profile::parse_shortcut(binding).is_some_and(|(modifiers, key)| {
                ctx.input_mut(|input| {
                    Self::modifiers_match_shortcut(input.modifiers, modifiers, key)
                        && input.consume_key(modifiers, key)
                })
            });
        }
        let overrides = self
            .profile
            .as_ref()
            .map_or(&[][..], |profile| profile.shortcuts.as_slice());
        let selecting = self.selection_shortcut_context();
        let overrides = || {
            overrides
                .iter()
                .filter(|shortcut| shortcut.action == id && shortcut.context.applies(selecting))
        };
        if overrides().any(|shortcut| {
            !shortcut.removed
                && ctx.input_mut(|input| {
                    Self::modifiers_match_shortcut(
                        input.modifiers,
                        shortcut.modifiers,
                        shortcut.key,
                    ) && input.consume_key(shortcut.modifiers, shortcut.key)
                })
        }) {
            return true;
        }
        defaults.into_iter().any(|(modifiers, key)| {
            !overrides().any(|shortcut| {
                shortcut.removed
                    && shortcut.key == key
                    && shortcut.modifiers
                        == if modifiers.command {
                            let primary = if cfg!(target_os = "macos") {
                                Modifiers::MAC_CMD
                            } else {
                                Modifiers::CTRL
                            };
                            primary
                                | Modifiers {
                                    command: false,
                                    ..modifiers
                                }
                        } else {
                            modifiers
                        }
            }) && ctx.input_mut(|input| {
                Self::modifiers_match_shortcut(input.modifiers, modifiers, key)
                    && input.consume_key(modifiers, key)
            })
        })
    }

    fn shortcuts(&mut self, ctx: &egui::Context, window: Option<&Window>) {
        if ctx.egui_wants_keyboard_input() {
            self.space_pan_armed = false;
            self.space_gesture_used = false;
            return;
        }
        let default_space_playback = !self.home_open && self.playback_uses_default_space();
        if default_space_playback {
            let space_down = ctx.input(|input| input.key_down(Key::Space));
            if !self.space_pan_armed && space_down && ctx.input(|input| !input.modifiers.any()) {
                self.space_pan_armed = true;
                self.space_gesture_used = false;
            } else if self.space_pan_armed && !space_down {
                let consumed = self.space_gesture_used;
                self.space_pan_armed = false;
                self.space_gesture_used = false;
                if !consumed {
                    self.dispatch(Command::Playback, window);
                }
            }
        } else {
            self.space_pan_armed = false;
            self.space_gesture_used = false;
        }

        for (spec, priority) in
            (0..=2).flat_map(|priority| COMMANDS.iter().map(move |spec| (spec, priority)))
        {
            let binding_priority = if self.selection_binding(spec.legacy_id).is_some() {
                0
            } else if self.bindings.contains_key(spec.legacy_id) {
                1
            } else {
                2
            };
            if binding_priority != priority {
                continue;
            }
            if spec.command == Command::Playback && default_space_playback {
                continue;
            }
            let defaults = spec.shortcuts.iter().filter_map(|shortcut| {
                let modifiers = match shortcut.modifiers {
                    ShortcutModifiers::None => Modifiers::NONE,
                    ShortcutModifiers::Primary => Modifiers::COMMAND,
                    ShortcutModifiers::PrimaryShift => Modifiers::COMMAND.plus(Modifiers::SHIFT),
                    ShortcutModifiers::Shift => Modifiers::SHIFT,
                    ShortcutModifiers::AltShift => Modifiers::ALT.plus(Modifiers::SHIFT),
                    ShortcutModifiers::PrimaryAlt => Modifiers::COMMAND.plus(Modifiers::ALT),
                    ShortcutModifiers::PrimaryAltShift => Modifiers::COMMAND
                        .plus(Modifiers::ALT)
                        .plus(Modifiers::SHIFT),
                };
                Key::from_name(shortcut.key).map(|key| (modifiers, key))
            });
            if self.command_available(spec.command)
                && self.take_shortcut(ctx, spec.legacy_id, defaults)
            {
                self.dispatch(spec.command, window);
            }
        }
        if !self.home_open
            && !self.dragging()
            && let Some(tool) = (0..self.tools.len())
                .map(|offset| (self.tool + 1 + offset) % self.tools.len())
                .find(|&index| {
                    let tool = &self.tools[index];
                    let name = tool.key().to_ascii_uppercase().to_string();
                    let defaults = Key::from_name(&name).map(|key| (Modifiers::NONE, key));
                    self.take_shortcut(ctx, tool.id(), defaults)
                })
        {
            self.finish_gesture();
            self.tool = tool;
        }
    }

    fn toggle_play(&mut self) {
        self.finish_gesture();
        self.preview_playback = None;
        if let Some(playback) = self.playback.take() {
            playback.stop(&mut self.doc_mut().editor);
        } else {
            let options = self.preferences.playback;
            let doc = self.doc_mut();
            let focus = doc.tag_focus;
            self.playback = Some(Playback::begin(
                &mut doc.editor,
                Instant::now(),
                options,
                focus,
            ));
        }
    }

    fn advance(&mut self, ctx: &egui::Context) {
        let index = self.doc_index(self.views[self.active_view].doc_id);
        if let Some(playback) = &mut self.playback
            && !playback.tick(&mut self.documents[index].doc.editor, ctx, Instant::now())
        {
            self.playback = None;
        }
    }

    fn menu_command(&mut self, ui: &mut egui::Ui, spec: &CommandSpec, window: Option<&Window>) {
        let label = if self.command_checked(spec.command) {
            format!("✓ {}", spec.label)
        } else {
            spec.label.to_owned()
        };
        if ui
            .add_enabled(
                self.command_available(spec.command),
                egui::Button::new(label),
            )
            .clicked()
        {
            self.dispatch(spec.command, window);
            ui.close();
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, window: Option<&Window>) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(NAME)
                    .strong()
                    .color(ui.visuals().hyperlink_color)
                    .size(19.0),
            );
            ui.separator();
            for group in Group::ALL {
                ui.menu_button(group.label(), |ui| {
                    if group == Group::View {
                        ui.menu_button("Layout and overlays", |ui| {
                            for spec in COMMANDS
                                .iter()
                                .filter(|spec| layout::is_command(spec.command))
                            {
                                self.menu_command(ui, spec, window);
                            }
                        });
                    }
                    for spec in COMMANDS
                        .iter()
                        .filter(|spec| spec.group == group && !layout::is_command(spec.command))
                    {
                        self.menu_command(ui, spec, window);
                    }
                    if group == Group::File && !self.recent.paths().is_empty() {
                        ui.menu_button("Recent Files", |ui| {
                            if let Some(path) = self.recent_path_buttons(ui) {
                                self.open(path);
                                ui.close();
                            }
                        });
                    }
                });
            }
            self.scripts_menu(ui);
            ui.separator();
            for spec in COMMANDS.iter().filter(|spec| spec.toolbar) {
                if self.command_available(spec.command)
                    && crate::dialogs::command_button(ui, spec).clicked()
                {
                    self.dispatch(spec.command, window);
                }
            }
            if crate::dialogs::icon_button(
                ui,
                "ⓘ",
                "About",
                "About Pixelee Studio and its contributors",
            )
            .clicked()
            {
                self.about_open = true;
            }
        });
        ui.add_space(4.0);
        egui::ScrollArea::horizontal()
            .id_salt("documents")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.selectable_label(self.home_open, "Home").clicked() {
                        self.home_open = !self.home_open;
                    }
                    ui.separator();
                    let mut counts: HashMap<usize, usize> = HashMap::new();
                    for view in &self.views {
                        *counts.entry(view.doc_id).or_default() += 1;
                    }
                    let mut seen: HashMap<usize, usize> = HashMap::new();
                    let mut activate_view = None;
                    let mut close_view = None;
                    for (index, view) in self.views.iter().enumerate() {
                        let occ = seen.entry(view.doc_id).or_default();
                        *occ += 1;
                        let total = counts[&view.doc_id];
                        let doc = &self.documents[self.doc_index(view.doc_id)].doc;
                        let mut label = doc.name();
                        if total > 1 {
                            label.push_str(&format!(" ({occ})"));
                        }
                        if doc.dirty() {
                            label.push_str(" •");
                        }
                        let selected = !self.home_open && self.active_view == index;
                        let resp = ui.selectable_label(selected, label);
                        if resp.clicked() {
                            activate_view = Some(index);
                        }
                        if resp.middle_clicked() {
                            close_view = Some(index);
                        }
                        if ui.small_button("×").on_hover_text("Close tab").clicked() {
                            close_view = Some(index);
                        }
                    }
                    if ui.small_button("+").on_hover_text("New tab").clicked() {
                        self.dispatch(Command::New, None);
                    }
                    if let Some(index) = activate_view {
                        self.activate(index);
                    }
                    if let Some(index) = close_view {
                        self.close_view(index);
                    }
                });
            });
    }

    fn touchbar(&mut self, ui: &mut egui::Ui, window: Option<&Window>) {
        for (command, icon) in layout::TOUCH_COMMANDS {
            let spec = COMMANDS
                .iter()
                .find(|spec| spec.command == command)
                .unwrap();
            if ui
                .add_enabled(self.command_available(command), egui::Button::new(icon))
                .on_hover_text(spec.label)
                .clicked()
            {
                self.dispatch(command, window);
            }
        }
    }

    fn toolbox(&mut self, ui: &mut egui::Ui) {
        ui.heading("Tools");
        if let Some(selected) = toolbox::select(ui, &self.tools, self.tool) {
            self.finish_gesture();
            self.tool = selected;
        }
    }

    fn inspector(&mut self, ui: &mut egui::Ui, window: Option<&Window>) {
        if self.layout.enabled(Command::AlternateToolbar) != Some(true) {
            self.toolbox(ui);
            ui.add_space(13.0);
        }
        let doc_id = self.views[self.active_view].doc_id;
        let doc_idx = self.doc_index(doc_id);
        let was_open = self.colors.editor_open();
        let old_colors = (self.colors.foreground(), self.colors.background());
        let action = self
            .colors
            .show(ui, doc_id, &self.documents[doc_idx].doc.editor);
        if (!was_open && self.colors.editor_open())
            || old_colors != (self.colors.foreground(), self.colors.background())
        {
            self.finish_gesture();
        }
        self.sync_background_color();
        if let Some(action) = action {
            self.apply_palette_action(action);
        }
        ui.add_space(15.0);
        let doc_id = self.views[self.active_view].doc_id;
        let doc_idx = self.doc_index(doc_id);
        if let Some(action) = self
            .layers
            .show(ui, doc_id, &self.documents[doc_idx].doc.editor)
        {
            self.apply_layer_action(action);
        }
        let doc_id = self.view().doc_id;
        let doc_idx = self.doc_index(doc_id);
        if let Some(action) = self
            .tileset
            .show(ui, doc_id, &self.documents[doc_idx].doc.editor)
        {
            self.apply_tileset_action(action, window);
        }
    }

    fn apply_tileset_action(&mut self, action: crate::tileset::Action, window: Option<&Window>) {
        use crate::tileset::Action;
        self.finish_gesture();
        match action {
            Action::Mode(mode) => self.doc_mut().editor.set_tilemap_mode(mode),
            Action::Pixels(mode) => self.doc_mut().editor.set_tile_pixel_mode(mode),
            Action::Pick(tile, background) => {
                if background {
                    self.doc_mut().editor.set_background_tile(tile);
                } else {
                    self.doc_mut().editor.set_foreground_tile(tile);
                }
                self.doc_mut()
                    .editor
                    .set_tilemap_mode(pixelee_editor::TilemapMode::Tiles);
            }
            Action::Copy(ids) => {
                let doc = &self.doc().editor;
                match doc.copy_tiles(&ids) {
                    Ok(tiles) => {
                        self.tileset.clipboard = Some(tiles);
                        self.status = format!("Copied {} tile(s)", ids.len());
                    }
                    Err(error) => self.status = error.to_string(),
                }
            }
            Action::Paste => {
                let doc_id = self.view().doc_id;
                let index = self.doc_index(doc_id);
                if let Some(clipboard) = &self.tileset.clipboard {
                    let doc = &mut self.documents[index].doc.editor;
                    match doc.paste_tiles(clipboard) {
                        Ok((edit, ids)) => {
                            self.status = format!("Pasted {} tile(s)", ids.len());
                            self.tileset.select_pasted(doc_id, doc, ids);
                            self.record_active_doc_edit(edit);
                        }
                        Err(error) => self.status = error.to_string(),
                    }
                }
            }
            Action::Export => {
                let mut dialog = rfd::FileDialog::new()
                    .add_filter("PNG", &["png"])
                    .set_file_name("tileset.png");
                if let Some(window) = window {
                    dialog = dialog.set_parent(window);
                }
                if let Some(path) = dialog.save_file() {
                    self.export_tileset_to(path);
                }
            }
        }
    }

    fn export_tileset_to(&mut self, path: PathBuf) {
        if pixelee_codecs::extension(&path) != "png" {
            self.status = "Choose a PNG filename for the tileset".into();
            return;
        }
        if self.output_is_open(&path) {
            return;
        }
        let result = pixelee_editor::commands::tileset::export_tileset(&self.doc().editor)
            .and_then(|sprite| pixelee_codecs::save_frame(&sprite, 0, &path));
        match result {
            Ok(()) => self.status = format!("Exported tileset to {}", path.display()),
            Err(error) => self.status = error.to_string(),
        }
    }

    fn sync_background_color(&mut self) {
        let background = self.colors.background();
        self.doc_mut().editor.set_background_color(background);
    }

    fn open_palette_editor(&mut self) {
        self.finish_gesture();
        self.playback = None;
        self.preview_playback = None;
        let doc_id = self.views[self.active_view].doc_id;
        let doc_idx = self.doc_index(doc_id);
        self.colors
            .open_editor(doc_id, &self.documents[doc_idx].doc.editor);
    }

    fn palette_editor(&mut self, ctx: &egui::Context) {
        let doc_id = self.views[self.active_view].doc_id;
        let doc_idx = self.doc_index(doc_id);
        if let Some(action) = self
            .colors
            .dialog(ctx, doc_id, &self.documents[doc_idx].doc.editor)
        {
            self.apply_palette_action(action);
        }
        self.sync_background_color();
    }

    fn apply_palette_action(&mut self, action: color::Action) {
        self.finish_gesture();
        self.playback = None;
        self.preview_playback = None;
        let doc_id = self.views[self.active_view].doc_id;
        let doc_idx = self.doc_index(doc_id);
        let editor = &mut self.documents[doc_idx].doc.editor;
        let result = match action {
            color::Action::Edit(command) => {
                let revision = editor.session().revision();
                let before = editor.sprite().palette(editor.frame()).to_vec();
                let result = editor.edit_palette(command);
                if matches!(result, Ok(Some(_))) {
                    self.colors
                        .track_palette_edit(doc_id, editor, revision, before);
                }
                result
            }
            color::Action::Transparent(index) => editor.set_transparent_index(index),
            color::Action::Remap(old) => {
                let sprite = editor.sprite();
                let remap = palette_remap(
                    &old,
                    sprite.palette(editor.frame()),
                    Some(usize::from(sprite.transparent)),
                    true,
                );
                if !remap_is_for_8bit(&remap) {
                    self.status = "Remap would move colors outside the 8-bit index range.".into();
                    return;
                }
                let result = editor.remap_palette_colors(&old);
                if result.is_ok() {
                    self.colors.clear_remap(doc_id);
                }
                result
            }
        };
        match result {
            Ok(Some(edit)) => self.record_doc_edit(doc_id, edit),
            Ok(None) => {}
            Err(error) => self.status = error.to_string(),
        }
    }

    fn load_palette(&mut self, window: Option<&Window>) {
        self.finish_gesture();
        let mut dialog =
            palette_file_dialog(window).add_filter("Sprites and images", &read_extensions());
        if let Some(parent) = self.doc().path.as_deref().and_then(Path::parent) {
            dialog = dialog.set_directory(parent);
        }
        if let Some(path) = dialog.pick_file() {
            match pixelee_codecs::palette::open(&path) {
                Ok(entries) => {
                    self.apply_palette_action(color::Action::Edit(PaletteCommand::Set(entries)))
                }
                Err(error) => self.status = format!("Could not load palette. {error}"),
            }
        }
    }

    fn save_palette(&mut self, window: Option<&Window>) {
        self.finish_gesture();
        let editor = &self.doc().editor;
        let entries = editor.sprite().palette(editor.frame());
        if let Some(path) = palette_file_dialog(window)
            .set_file_name("palette.gpl")
            .save_file()
        {
            let path = if path.extension().is_none() {
                path.with_extension("gpl")
            } else {
                path
            };
            self.status = match pixelee_codecs::palette::save(&path, entries) {
                Ok(()) => "Palette saved.".into(),
                Err(error) => format!("Could not save palette. {error}"),
            };
        }
    }

    fn apply_layer_action(&mut self, action: layers::Action) {
        self.finish_gesture();
        self.playback = None;
        self.preview_playback = None;
        let editor = &mut self.doc_mut().editor;
        let result = match action {
            layers::Action::Select(layer) => {
                editor.set_layer(layer);
                return;
            }
            layers::Action::Visible(layer, visible) => editor.set_layer_visible(layer, visible),
            layers::Action::Edit(command) => editor.edit_layer(command),
        };
        match result {
            Ok(Some(edit)) => self.record_active_doc_edit(edit),
            Ok(None) => {}
            Err(error) => self.status = error.to_string(),
        }
    }

    fn current_layer(&self) -> Option<&pixelee_core::Layer> {
        let editor = &self.doc().editor;
        editor.sprite().layer(editor.layer()?)
    }

    fn goto_layer(&mut self, next: bool) {
        let editor = &self.doc().editor;
        let layers = editor.sprite().layers();
        let Some(index) = layers
            .iter()
            .position(|layer| Some(layer.id()) == editor.layer())
        else {
            return;
        };
        let index = if next {
            (index + 1) % layers.len()
        } else if index == 0 {
            layers.len() - 1
        } else {
            index - 1
        };
        self.apply_layer_action(layers::Action::Select(layers[index].id()));
    }

    fn layer_properties(&mut self, ctx: &egui::Context) {
        let doc_id = self.views[self.active_view].doc_id;
        let doc_idx = self.doc_index(doc_id);
        if let Some(action) =
            self.layers
                .properties(ctx, doc_id, &self.documents[doc_idx].doc.editor)
        {
            self.apply_layer_action(action);
        }
    }

    fn timeline(&mut self, ui: &mut egui::Ui, files: &mut Vec<PathBuf>) {
        let old_playback = self.preferences.playback;
        ui.horizontal_wrapped(|ui| {
            ui.heading("Timeline");
            let playing = self.playback.is_some();
            if crate::dialogs::icon_button(
                ui,
                if playing { "■" } else { "▶" },
                if playing { "Stop" } else { "Play" },
                "Start or stop timeline playback",
            )
            .clicked()
            {
                self.dispatch(Command::Playback, None);
            }
            ui.menu_button("…", |ui| self.preferences.playback.controls(ui))
                .response
                .on_hover_text("Playback options");
            if ui.button("+ Frame").clicked() {
                self.dispatch(Command::AddFrame, None);
            }
            if ui.button("+ Tag").clicked() {
                self.open_tag_dialog(TagDraft::new(self.doc().editor.frame()));
            }
            self.onion.controls(ui);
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
                Ok(Some(edit)) => self.record_active_doc_edit(edit),
                Ok(None) => {}
                Err(error) => self.status = error.to_string(),
            }
        });
        let doc_id = self.views[self.active_view].doc_id;
        if ui.input(|input| input.pointer.any_pressed()) && ui.ui_contains_pointer() {
            self.timeline_focus = true;
        }
        let doc = self.doc();
        let display = self.preferences.timeline;
        let mut options = timeline::GridOptions {
            display,
            focus: doc.tag_focus,
            drop_position: (!files.is_empty()).then_some(self.drop_position).flatten(),
        };
        let action = timeline::grid(ui, doc_id, &doc.editor, doc.range.as_ref(), &mut options);
        if display != options.display || old_playback != self.preferences.playback {
            self.preferences.timeline = options.display;
            if let Some(profile) = &mut self.profile {
                match profile.save_preferences(self.preferences, &self.bindings) {
                    Ok(()) => profile.preferences = self.preferences,
                    Err(error) => {
                        self.status = format!("Could not save timeline preferences. {error}")
                    }
                }
            }
        }
        match action {
            Some(timeline::Action::Drop(target)) => {
                self.import_timeline(target, std::mem::take(files))
            }
            Some(action) => self.apply_timeline_action(action),
            None => {}
        }
    }

    fn import_timeline(&mut self, target: timeline::DropTarget, paths: Vec<PathBuf>) {
        if self.dragging() {
            self.status = "Finish the current drag before importing files.".to_owned();
            return;
        }
        let doc = &self.doc().editor;
        let target = match target {
            timeline::DropTarget::Cel(at) => TimelineImport::Cels(at),
            timeline::DropTarget::Frames(frame) => {
                let Some(layer) = doc.layer() else {
                    self.status =
                        "Select an editable image layer before dropping files on a frame."
                            .to_owned();
                    return;
                };
                TimelineImport::Frames(CelAddress { frame, layer })
            }
            timeline::DropTarget::Layer(layer) => TimelineImport::Layers(CelAddress {
                frame: doc.frame(),
                layer,
            }),
        };
        let projects = paths
            .iter()
            .map(|path| {
                let project = Project::open(path)
                    .map_err(|error| format!("Could not import {}. {error}", path.display()))?;
                Ok((
                    path.file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    project,
                ))
            })
            .collect::<std::result::Result<Vec<_>, String>>();
        match projects {
            Ok(files) => self.apply_timeline_action(timeline::Action::Edit(FrameCommand::Import {
                target,
                files,
            })),
            Err(error) => self.status = error,
        }
    }

    fn open_tag_dialog(&mut self, draft: TagDraft) {
        self.finish_gesture();
        self.playback = None;
        self.preview_playback = None;
        self.tag_dialog = Some((
            self.views[self.active_view].doc_id,
            self.doc().editor.session().revision(),
            draft,
        ));
    }

    fn apply_timeline_action(&mut self, action: timeline::Action) {
        self.timeline_focus = true;
        // Frame, layer and range changes wait for a Move or handle drag to end.
        if self.dragging() {
            return;
        }
        self.finish_gesture();
        self.playback = None;
        self.preview_playback = None;
        match action {
            timeline::Action::Pick(pick, mode) => self.pick_range(pick, mode),
            timeline::Action::Layer(action) => self.apply_layer_action(action),
            timeline::Action::Edit(command) => match self.doc_mut().editor.edit_frame(command) {
                Ok(Some(edit)) => self.record_active_doc_edit(edit),
                Ok(None) => {}
                Err(error) => self.status = error.to_string(),
            },
            timeline::Action::Tag(index) => {
                let draft = TagDraft::edit(index, &self.doc().editor.sprite().tags()[index]);
                self.open_tag_dialog(draft);
            }
            timeline::Action::NewTag(frame) => self.open_tag_dialog(TagDraft::new(frame)),
            timeline::Action::Focus(band) => {
                let focused = &mut self.doc_mut().tag_focus;
                *focused = (*focused != Some(band)).then_some(band);
            }
            timeline::Action::Drop(_) => {}
        }
    }

    /// A Timeline click or drag: changes the range and makes the picked item active.
    fn pick_range(&mut self, pick: RangePick, mode: PickMode) {
        self.sync_range();
        let doc = self.doc_mut();
        let editor = &mut doc.editor;
        let active = match editor.layer() {
            Some(layer) => RangePick::Cel(pixelee_core::CelRef {
                layer,
                frame: editor.frame(),
            }),
            None => RangePick::Frame(editor.frame()),
        };
        let anchor = doc.anchor.unwrap_or(active);
        doc.range = CelRange::picked(doc.range.as_ref(), editor.sprite(), anchor, pick, mode);
        if matches!(mode, PickMode::Replace | PickMode::Toggle) {
            doc.anchor = Some(pick);
        }
        match pick {
            RangePick::Cel(cel) => {
                editor.set_frame(cel.frame);
                editor.set_layer(cel.layer);
            }
            RangePick::Frame(frame) => editor.set_frame(frame),
            RangePick::Layer(layer) => editor.set_layer(layer),
        }
        doc.site = (editor.frame(), editor.layer());
        self.sync_range();
    }

    fn tag_editor(&mut self, ctx: &egui::Context) {
        let Some((id, revision, mut draft)) = self.tag_dialog.take() else {
            return;
        };
        let doc = &self.doc().editor;
        if id != self.views[self.active_view].doc_id || revision != doc.session().revision() {
            return;
        }
        match draft.show(ctx, doc.sprite().frames().len() as u16) {
            TagDialog::Pending => self.tag_dialog = Some((id, revision, draft)),
            TagDialog::Closed => {}
            TagDialog::Submit(Ok(command)) => {
                self.apply_timeline_action(timeline::Action::Edit(command))
            }
            TagDialog::Submit(Err(error)) => self.status = error.to_string(),
        }
    }

    fn refresh_canvas(&mut self, ctx: &egui::Context) {
        let doc_id = self.views[self.active_view].doc_id;
        let doc_idx = self.doc_index(doc_id);
        let editor = &self.documents[doc_idx].doc.editor;
        let canvas = &mut self.views[self.active_view].canvas_cache;
        if let Err(error) = canvas.refresh(
            ctx,
            editor.sprite(),
            editor.frame(),
            editor.session().revision(),
            self.onion,
        ) {
            self.status = error.to_string();
        }
    }

    fn canvas_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let sprite = self.doc().editor.sprite();
            ui.label(
                egui::RichText::new(format!("{} × {} px", sprite.width, sprite.height))
                    .color(MUTED),
            );
            if ui.small_button("-").on_hover_text("Zoom out").clicked() {
                self.dispatch(Command::ZoomOut, None);
            }
            {
                let view = &mut self.view_mut().view;
                ui.add(
                    egui::Slider::new(&mut view.zoom, MIN_ZOOM..=MAX_ZOOM)
                        .logarithmic(true)
                        .suffix("×"),
                );
            }
            if ui.small_button("+").on_hover_text("Zoom in").clicked() {
                self.dispatch(Command::ZoomIn, None);
            }
            if ui.small_button("1:1").on_hover_text("Zoom 100%").clicked() {
                self.dispatch(Command::Zoom100, None);
            }
            if ui.button("Fit").clicked() {
                self.dispatch(Command::ZoomFit, None);
            }
            if ui.button("Center").clicked() {
                self.dispatch(Command::ScrollCenter, None);
            }
            ui.separator();
            {
                let view = &mut self.view_mut().view;
                ui.toggle_value(&mut view.show_grid, "Grid");
                ui.toggle_value(&mut view.show_pixel_grid, "Px");
                ui.toggle_value(&mut view.snap_to_grid, "Snap");
            }
            let tiled_label = format!("Tiled: {}", self.view().view.tiled.label());
            ui.menu_button(tiled_label, |ui| {
                for (cmd, label) in [
                    (Command::TiledNone, "None"),
                    (Command::TiledBoth, "Both Axes"),
                    (Command::TiledX, "X Axis"),
                    (Command::TiledY, "Y Axis"),
                ] {
                    if ui
                        .selectable_label(self.command_checked(cmd), label)
                        .clicked()
                    {
                        self.dispatch(cmd, None);
                        ui.close();
                    }
                }
            });
            let preview_open = self.preview.open;
            if ui.selectable_label(preview_open, "Preview").clicked() {
                self.dispatch(Command::TogglePreview, None);
            }
            if !self.status.is_empty() {
                ui.label(&self.status);
            }
        });
    }

    fn canvas_wheel_binding(&mut self, ctx: &egui::Context) -> bool {
        let command = ctx.input_mut(|input| {
            let (index, command) = input.events.iter().enumerate().find_map(|(index, event)| {
                let pressed = crate::prefs::wheel_binding(event)?;
                let command = COMMANDS
                    .iter()
                    .filter(|spec| {
                        self.custom_binding(spec.legacy_id)
                            .and_then(Option::as_deref)
                            == Some(pressed.as_str())
                            && self.command_available(spec.command)
                    })
                    .min_by_key(|spec| self.selection_binding(spec.legacy_id).is_none())?
                    .command;
                Some((index, command))
            })?;
            input.events.remove(index);
            Some(command)
        });
        if let Some(command) = command {
            self.dispatch(command, None);
            true
        } else {
            false
        }
    }

    fn imported_wheel(&mut self, ctx: &egui::Context) -> bool {
        use crate::profile::PointerAction;
        let Some(profile) = &self.profile else {
            return false;
        };
        let matched = ctx.input(|input| {
            input.events.iter().find_map(|event| {
                let egui::Event::MouseWheel {
                    delta,
                    modifiers,
                    source: egui::MouseWheelSource::Wheel,
                    ..
                } = event
                else {
                    return None;
                };
                let action = profile
                    .pointer_shortcuts
                    .iter()
                    .rev()
                    .find(|shortcut| {
                        matches!(
                            shortcut.action,
                            PointerAction::WheelZoom
                                | PointerAction::WheelHorizontal
                                | PointerAction::WheelVertical
                        ) && shortcut.matches(input, *modifiers)
                    })?
                    .action;
                Some((
                    action,
                    if delta.y.abs() >= delta.x.abs() {
                        delta.y
                    } else {
                        delta.x
                    },
                ))
            })
        });
        let Some((action, delta)) = matched else {
            return false;
        };
        let view = &mut self.view_mut().view;
        match action {
            PointerAction::WheelZoom => {
                view.zoom_around(view.zoom * 1.15_f32.powf(delta), [0.0; 2])
            }
            PointerAction::WheelHorizontal => view.scroll_by(delta * 24.0, 0.0),
            PointerAction::WheelVertical => view.scroll_by(0.0, delta * 24.0),
            _ => return false,
        }
        true
    }

    fn active_drag_value(
        &self,
        input: &egui::InputState,
    ) -> Option<(crate::prefs::DragValue, f32)> {
        use crate::profile::PointerAction;
        let motion = input.pointer.delta();
        crate::prefs::drag_value_delta(&self.bindings, input.modifiers, motion).or_else(|| {
            self.profile
                .as_ref()?
                .pointer_shortcuts
                .iter()
                .rev()
                .find_map(|shortcut| {
                    let PointerAction::Drag(target, vector) = shortcut.action else {
                        return None;
                    };
                    (!self.bindings.contains_key(target.id())
                        && shortcut.matches(input, input.modifiers))
                    .then(|| (target, 4.0 * motion.dot(vector) / vector.length_sq()))
                })
        })
    }

    fn adjust_drag_value(&mut self, target: crate::prefs::DragValue, delta: f32) {
        use crate::prefs::DragValue;
        if self.drag_target != Some(target) {
            self.drag_target = Some(target);
            self.drag_remainder = 0.0;
        }
        let total = self.drag_remainder + delta;
        let steps = (total / 4.0).trunc();
        self.drag_remainder = total - steps * 4.0;
        if steps == 0.0 {
            return;
        }
        if target == DragValue::Zoom {
            let view = &mut self.view_mut().view;
            view.zoom_around(view.zoom * 1.08_f32.powf(steps), [0.0; 2]);
            return;
        }
        let Some(brush) = self.tools[self.tool].settings().brush else {
            return;
        };
        if brush.kind() == pixelee_core::BrushType::Image {
            return;
        }
        let (size, angle) = if target == DragValue::BrushSize {
            let size = (f32::from(brush.size()) + steps)
                .clamp(1.0, f32::from(pixelee_core::brush::MAX_SIZE)) as u16;
            (size, brush.angle())
        } else {
            (
                brush.size(),
                ((brush.angle() as f32 + steps * 5.0).rem_euclid(360.0)) as i32,
            )
        };
        if (size, angle) != (brush.size(), brush.angle()) {
            let mut changed = pixelee_core::Brush::new(brush.kind(), size, angle);
            changed.set_pattern(brush.pattern());
            changed.set_pattern_origin(brush.pattern_origin());
            *brush = changed;
        }
    }

    fn quick_tool_matches(&self, tool: crate::prefs::QuickTool, input: &egui::InputState) -> bool {
        use crate::prefs::QuickTool;
        use crate::profile::{PointerAction, quick_tool_shortcut};
        if let Some(binding) = self.bindings.get(tool.binding_id()) {
            return binding
                .as_deref()
                .and_then(|text| quick_tool_shortcut(tool, text))
                .is_some_and(|shortcut| shortcut.matches(input, input.modifiers));
        }
        if let Some(profile) = &self.profile {
            return profile.pointer_shortcuts.iter().any(|shortcut| {
                shortcut.action == PointerAction::QuickTool(tool)
                    && shortcut.matches(input, input.modifiers)
            });
        }
        tool == QuickTool::Hand
            && crate::profile::DEFAULT_HAND_SHORTCUT.matches(input, input.modifiers)
    }

    fn canvas_tool_for_input(&self, input: &egui::InputState) -> usize {
        use crate::prefs::{ActionModifier, QuickTool};
        if self.tools[self.tool].group() == pixelee_editor::ToolGroup::Selection
            && self.action_modifier_active(ActionModifier::CopySelection, input)
        {
            return self.tool;
        }
        [QuickTool::Eyedropper, QuickTool::Move]
            .into_iter()
            .find(|&tool| self.quick_tool_matches(tool, input))
            .and_then(|tool| {
                self.tools
                    .iter()
                    .position(|item| item.id() == tool.tool_id())
            })
            .unwrap_or(self.tool)
    }

    fn action_modifier_active(
        &self,
        action: crate::prefs::ActionModifier,
        input: &egui::InputState,
    ) -> bool {
        use crate::profile::{PointerAction, action_modifier_shortcut};
        let (_, _, default) = action.details();
        if let Some(binding) = self.bindings.get(action.binding_id()) {
            return binding
                .as_deref()
                .and_then(|chord| action_modifier_shortcut(action, chord))
                .is_some_and(|shortcut| shortcut.matches(input, input.modifiers));
        }
        if let Some(profile) = &self.profile {
            return profile.pointer_shortcuts.iter().any(|shortcut| {
                shortcut.action == PointerAction::Modifier(action)
                    && shortcut.matches(input, input.modifiers)
            });
        }
        action_modifier_shortcut(action, default)
            .is_some_and(|shortcut| shortcut.matches(input, input.modifiers))
    }

    fn mouse_shortcut(&self, key: Key, modifiers: Modifiers) -> Option<egui::PointerButton> {
        use crate::prefs::ActionModifier::{LeftMouseButton, RightMouseButton};
        use crate::profile::{PointerAction, action_modifier_shortcut};
        [LeftMouseButton, RightMouseButton]
            .into_iter()
            .find_map(|action| {
                let matches = |shortcut: &crate::profile::PointerShortcut| {
                    shortcut.key == Some(key)
                        && Self::modifiers_match_shortcut(modifiers, shortcut.modifiers, key)
                };
                let active = match self.bindings.get(action.binding_id()) {
                    Some(binding) => binding
                        .as_deref()
                        .and_then(|text| action_modifier_shortcut(action, text))
                        .as_ref()
                        .is_some_and(matches),
                    None => self.profile.as_ref().is_some_and(|profile| {
                        profile.pointer_shortcuts.iter().any(|shortcut| {
                            shortcut.action == PointerAction::Modifier(action) && matches(shortcut)
                        })
                    }),
                };
                active.then(|| action.mouse_button()).flatten()
            })
    }

    fn translate_mouse_shortcuts(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let enabled = self.canvas_input_area.is_some()
            && !self.home_open
            && self.preferences_dialog.is_none()
            && !self.fullscreen_preview.active
            && self.pending_close_document().is_none()
            && !ctx.egui_wants_keyboard_input()
            && ctx.memory(|memory| memory.top_modal_layer().is_none());
        let (mut position, mut physical_down) = ctx.input(|input| {
            (
                input.pointer.hover_pos(),
                [input.pointer.primary_down(), input.pointer.secondary_down()],
            )
        });
        if let Some(active) = &self.keyboard_pointer {
            physical_down[usize::from(active.button == egui::PointerButton::Secondary)] = false;
        }
        let release = |active: KeyboardPointer, modifiers| egui::Event::PointerButton {
            pos: active.position,
            button: active.button,
            pressed: false,
            modifiers,
        };
        for event in std::mem::take(&mut raw.events) {
            match event {
                egui::Event::PointerMoved(pos) => {
                    position = Some(pos);
                    if let Some(active) = &mut self.keyboard_pointer {
                        active.position = pos;
                    }
                }
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    ..
                } => {
                    position = Some(pos);
                    if button == egui::PointerButton::Primary
                        || button == egui::PointerButton::Secondary
                    {
                        physical_down[usize::from(button == egui::PointerButton::Secondary)] =
                            pressed;
                    }
                    if self
                        .keyboard_pointer
                        .as_ref()
                        .is_some_and(|active| active.button == button)
                    {
                        continue;
                    }
                }
                egui::Event::PointerGone | egui::Event::WindowFocused(false) => {
                    position = None;
                    if let Some(active) = self.keyboard_pointer.take() {
                        raw.events.push(release(active, Modifiers::NONE));
                    }
                }
                egui::Event::Key {
                    key,
                    pressed,
                    repeat,
                    modifiers,
                    ..
                } => {
                    if self
                        .keyboard_pointer
                        .as_ref()
                        .is_some_and(|active| active.key == key)
                    {
                        if !pressed && let Some(active) = self.keyboard_pointer.take() {
                            raw.events.push(release(active, modifiers));
                        }
                        continue;
                    }
                    if enabled
                        && pressed
                        && !repeat
                        && self.keyboard_pointer.is_none()
                        && !physical_down.into_iter().any(|down| down)
                        && let Some(pos) = position
                        && self.canvas_input_area.is_some_and(|(area, layer)| {
                            area.contains(pos) && ctx.layer_id_at(pos) == Some(layer)
                        })
                        && let Some(button) = self.mouse_shortcut(key, modifiers)
                    {
                        self.keyboard_pointer = Some(KeyboardPointer {
                            key,
                            button,
                            position: pos,
                        });
                        raw.events.push(egui::Event::PointerButton {
                            pos,
                            button,
                            pressed: true,
                            modifiers,
                        });
                        continue;
                    }
                }
                _ => {}
            }
            raw.events.push(event);
        }
    }

    fn canvas_modifiers(&self, input: &egui::InputState) -> pixelee_editor::Modifiers {
        use crate::prefs::ActionModifier::*;
        let active = |action| self.action_modifier_active(action, input);
        pixelee_editor::Modifiers {
            square_aspect: active(SquareAspect),
            move_origin: active(MoveOrigin),
            straight_line: active(StraightLine),
            from_center: active(DrawFromCenter),
            add_selection: active(AddSelection),
            subtract_selection: active(SubtractSelection),
            intersect_selection: input.modifiers.ctrl && input.modifiers.shift,
            copy_selection: active(CopySelection),
            lock_axis: active(LockAxis),
            maintain_aspect: active(MaintainAspect),
            scale_from_pivot: active(ScaleFromPivot),
            angle_snap: active(AngleSnap),
        }
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        if self.home_open {
            self.home_view(ui);
            return;
        }
        self.refresh_canvas(ui.ctx());
        let viewport_size = ui.available_size();
        self.last_viewport_size = viewport_size;
        if self.layout_mode.shows_context() {
            self.canvas_controls(ui);
        }

        let (sprite_w, sprite_h, pixel_ratio) = {
            let sprite = self.doc().editor.sprite();
            (sprite.width, sprite.height, sprite.pixel_ratio().as_array())
        };
        let available_size = ui.available_size().max(Vec2::splat(32.0));
        let (viewport_rect, viewport_resp) =
            ui.allocate_exact_size(available_size, Sense::click_and_drag());
        self.canvas_input_area = Some((viewport_rect, ui.layer_id()));
        if viewport_resp.is_pointer_button_down_on() {
            self.timeline_focus = false;
        }
        let painter = ui.painter_at(viewport_rect);
        painter.rect_filled(viewport_rect, 4.0, CANVAS);

        let accepts_mouse_binding = viewport_resp.hovered()
            && !self.dragging()
            && self.preferences_dialog.is_none()
            && !ui.ctx().egui_wants_keyboard_input();
        if accepts_mouse_binding && self.canvas_wheel_binding(ui.ctx()) {
            self.drag_target = None;
            ui.ctx().request_repaint();
            return;
        }
        let drag_value = accepts_mouse_binding
            .then(|| ui.input(|input| self.active_drag_value(input)))
            .flatten();
        if let Some((target, delta)) = drag_value {
            self.adjust_drag_value(target, delta);
        } else {
            self.drag_target = None;
        }
        let imported_wheel = accepts_mouse_binding && self.imported_wheel(ui.ctx());
        if viewport_resp.hovered() && !imported_wheel {
            let (scroll_delta, zoom_delta, pointer_pos) = ui.input(|input| {
                (
                    input.smooth_scroll_delta,
                    input.zoom_delta(),
                    input.pointer.hover_pos(),
                )
            });
            let anchor = pointer_pos
                .map(|pos| {
                    [
                        pos.x - viewport_rect.center().x,
                        pos.y - viewport_rect.center().y,
                    ]
                })
                .unwrap_or([0.0, 0.0]);
            if (zoom_delta - 1.0).abs() > 1e-4 {
                let next_zoom = self.view().view.zoom * zoom_delta;
                self.view_mut().view.zoom_around(next_zoom, anchor);
            } else if scroll_delta != Vec2::ZERO {
                if ui.input(|input| input.modifiers.shift) {
                    self.view_mut()
                        .view
                        .scroll_by(scroll_delta.y, scroll_delta.x);
                } else {
                    self.view_mut()
                        .view
                        .scroll_by(scroll_delta.x, scroll_delta.y);
                }
            }
        }

        let (primary_down, middle_down, hand, space_down) = ui.input(|input| {
            (
                input.pointer.primary_down(),
                input.pointer.middle_down(),
                self.quick_tool_matches(crate::prefs::QuickTool::Hand, input),
                input.key_down(Key::Space),
            )
        });
        self.hand_panning = primary_down
            && (self.hand_panning
                || (self.canvas_button.is_none()
                    && hand
                    && viewport_resp.is_pointer_button_down_on()));
        let panning = middle_down || self.hand_panning;
        self.space_gesture_used |= self.hand_panning && space_down;
        if panning && viewport_resp.dragged() {
            let delta = viewport_resp.drag_delta();
            self.view_mut().view.scroll_by(delta.x, delta.y);
        }

        let view_state = self.view().view.clone();
        let scale_arr = view_state.pixel_scale(pixel_ratio);
        let scale = Vec2::new(scale_arr[0], scale_arr[1]);
        let visible_rect_in_sprite = view_state.visible_sprite_rect_with_ratio(
            sprite_w,
            sprite_h,
            pixel_ratio,
            viewport_rect.width(),
            viewport_rect.height(),
        );
        self.doc_mut()
            .editor
            .set_view(
                visible_rect_in_sprite.map(|(vx, vy, vw, vh)| pixelee_core::Rect {
                    x: vx,
                    y: vy,
                    w: vw,
                    h: vh,
                }),
            );

        let handle_viewport = crate::canvas_handles::Viewport {
            size: [viewport_rect.width(), viewport_rect.height()],
            zoom: view_state.zoom,
            scroll: view_state.scroll,
            tiled: view_state.tiled,
            gui_scale: 1.0,
        };
        let modifiers = ui.input(|input| self.canvas_modifiers(input));
        self.space_gesture_used |= space_down
            && modifiers.move_origin
            && self.canvas_button.is_some()
            && self.tools[self.canvas_tool.unwrap_or(self.tool)].can_move_origin();
        let grid = view_state.grid;
        let snap_pixels = ui.input(|input| {
            self.action_modifier_active(crate::prefs::ActionModifier::SnapToGrid, input)
        });
        let editor = &mut self.doc_mut().editor;
        editor.set_modifiers(modifiers);
        editor.set_pixel_move_snap(snap_pixels.then_some(pixelee_core::Rect {
            x: grid.x,
            y: grid.y,
            w: grid.width,
            h: grid.height,
        }));
        let handle_drag = !panning
            && !self.colors.editor_open()
            && self.update_handle_drag(ui.ctx(), &viewport_resp, viewport_rect, &handle_viewport);

        let size = Vec2::new(f32::from(sprite_w) * scale.x, f32::from(sprite_h) * scale.y);
        let center = viewport_rect.center() + Vec2::from(view_state.scroll);
        let rect = Rect::from_center_size(center, size);
        let canvas = &self.view().canvas_cache;
        let texture = self.handles.preview().or_else(|| canvas.texture());
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let (tx_range, ty_range) = visible_tile_ranges(
            size.x,
            size.y,
            [rect.min.x, rect.min.y],
            [viewport_rect.min.x, viewport_rect.min.y],
            [viewport_rect.max.x, viewport_rect.max.y],
            view_state.tiled,
        );
        for ty in ty_range {
            for tx in tx_range.clone() {
                let tile_rect = rect.translate(Vec2::new(tx as f32 * size.x, ty as f32 * size.y));
                if !tile_rect.intersects(viewport_rect) {
                    continue;
                }
                checkerboard(
                    &painter,
                    tile_rect,
                    (view_state.zoom * 4.0).clamp(12.0, 28.0),
                );
                let draw_onion = || {
                    for (ghost, opacity) in canvas.onion_textures() {
                        painter.image(ghost, tile_rect, uv, Color32::from_white_alpha(opacity));
                    }
                };
                if !self.onion.front {
                    draw_onion();
                }
                if let Some(texture) = texture {
                    painter.image(texture, tile_rect, uv, Color32::WHITE);
                }
                if self.onion.front {
                    draw_onion();
                }
            }
        }
        painter.rect_stroke(
            rect.expand(1.0),
            0.0,
            Stroke::new(1.0, MUTED),
            StrokeKind::Outside,
        );

        let visible_rect = rect.intersect(viewport_rect);
        let extras = self.layout.enabled(Command::ShowExtras) == Some(true);
        if extras && visible_rect.is_positive() {
            let vis_min_x = ((visible_rect.min.x - rect.min.x) / scale.x)
                .floor()
                .clamp(0.0, f32::from(sprite_w)) as i32;
            let vis_max_x = ((visible_rect.max.x - rect.min.x) / scale.x)
                .ceil()
                .clamp(0.0, f32::from(sprite_w)) as i32;
            let vis_min_y = ((visible_rect.min.y - rect.min.y) / scale.y)
                .floor()
                .clamp(0.0, f32::from(sprite_h)) as i32;
            let vis_max_y = ((visible_rect.max.y - rect.min.y) / scale.y)
                .ceil()
                .clamp(0.0, f32::from(sprite_h)) as i32;

            if view_state.show_pixel_grid && scale.x.min(scale.y) >= PIXEL_GRID_MIN_ZOOM {
                let px_stroke =
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 26));
                for gx in grid_line_coords(0, 1, vis_min_x + 1, vis_max_x - 1) {
                    let sx = rect.min.x + gx as f32 * scale.x;
                    painter.line_segment(
                        [
                            Pos2::new(sx, visible_rect.min.y),
                            Pos2::new(sx, visible_rect.max.y),
                        ],
                        px_stroke,
                    );
                }
                for gy in grid_line_coords(0, 1, vis_min_y + 1, vis_max_y - 1) {
                    let sy = rect.min.y + gy as f32 * scale.y;
                    painter.line_segment(
                        [
                            Pos2::new(visible_rect.min.x, sy),
                            Pos2::new(visible_rect.max.x, sy),
                        ],
                        px_stroke,
                    );
                }
            }

            if view_state.show_grid {
                let grid_stroke =
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(110, 190, 255, 110));
                if f32::from(view_state.grid.width) * scale.x >= 2.0 {
                    for gx in grid_line_coords(
                        view_state.grid.x,
                        view_state.grid.width,
                        vis_min_x,
                        vis_max_x,
                    ) {
                        let sx = rect.min.x + gx as f32 * scale.x;
                        painter.line_segment(
                            [
                                Pos2::new(sx, visible_rect.min.y),
                                Pos2::new(sx, visible_rect.max.y),
                            ],
                            grid_stroke,
                        );
                    }
                }
                if f32::from(view_state.grid.height) * scale.y >= 2.0 {
                    for gy in grid_line_coords(
                        view_state.grid.y,
                        view_state.grid.height,
                        vis_min_y,
                        vis_max_y,
                    ) {
                        let sy = rect.min.y + gy as f32 * scale.y;
                        painter.line_segment(
                            [
                                Pos2::new(visible_rect.min.x, sy),
                                Pos2::new(visible_rect.max.x, sy),
                            ],
                            grid_stroke,
                        );
                    }
                }
            }
        }

        let pointer = if panning {
            None
        } else {
            viewport_resp
                .interact_pointer_pos()
                .or_else(|| ui.input(|input| input.pointer.hover_pos()))
                .filter(|&position| {
                    viewport_rect.contains(position)
                        && (view_state.tiled != TiledAxis::None || rect.contains(position))
                })
        };
        let pointer_info = pointer.map(|position| {
            let offset = Vec2::new(
                (position.x - rect.min.x) / scale.x,
                (position.y - rect.min.y) / scale.y,
            );
            let raw_x = offset.x.floor() as i32;
            let raw_y = offset.y.floor() as i32;
            let tile_x = if view_state.tiled.has_x() {
                raw_x.div_euclid(i32::from(sprite_w))
            } else {
                0
            };
            let tile_y = if view_state.tiled.has_y() {
                raw_y.div_euclid(i32::from(sprite_h))
            } else {
                0
            };
            let mapped_x = if view_state.tiled.has_x() {
                raw_x.rem_euclid(i32::from(sprite_w))
            } else {
                raw_x.clamp(0, i32::from(sprite_w - 1))
            };
            let mapped_y = if view_state.tiled.has_y() {
                raw_y.rem_euclid(i32::from(sprite_h))
            } else {
                raw_y.clamp(0, i32::from(sprite_h - 1))
            };
            let (sx, sy) = if view_state.snap_to_grid {
                let (gx, gy) = view_state.grid.snap_point(mapped_x, mapped_y);
                (
                    gx.clamp(0, i32::from(sprite_w - 1)),
                    gy.clamp(0, i32::from(sprite_h - 1)),
                )
            } else {
                (mapped_x, mapped_y)
            };
            (
                (sx as u16, sy as u16),
                (
                    tile_x * i32::from(sprite_w) + sx,
                    tile_y * i32::from(sprite_h) + sy,
                ),
            )
        });
        let pixel = pointer_info.map(|(pixel, _)| pixel);
        let buttons = [
            (egui::PointerButton::Primary, ToolButton::Primary),
            (egui::PointerButton::Secondary, ToolButton::Secondary),
        ];
        let editing_color = self.colors.editor_open();
        if !panning
            && !editing_color
            && !handle_drag
            && let Some(pixel) = pixel
        {
            let drawing = self.canvas_button.is_some();
            if self.canvas_button.is_none() {
                self.canvas_button = buttons.iter().find_map(|&(pointer, tool)| {
                    (viewport_resp.clicked_by(pointer)
                        || (viewport_resp.is_pointer_button_down_on()
                            && ui.input(|input| input.pointer.button_down(pointer))))
                    .then_some(tool)
                });
                if self.canvas_button.is_some() {
                    let moving_selection = snap_pixels
                        && self.canvas_button == Some(ToolButton::Primary)
                        && self.tools[self.tool].selects()
                        && self.doc().editor.mask().is_some_and(|mask| {
                            mask.contains(i32::from(pixel.0), i32::from(pixel.1))
                        });
                    let tool = if moving_selection {
                        self.tool
                    } else {
                        ui.input(|input| self.canvas_tool_for_input(input))
                    };
                    self.canvas_tool = Some(tool);
                    if self.tools[tool].id() == "move"
                        && ui.input(|input| {
                            self.action_modifier_active(
                                crate::prefs::ActionModifier::AutoSelectLayer,
                                input,
                            )
                        })
                    {
                        self.pick_move_layer(pixel);
                    }
                }
            }
            if self.canvas_button.is_some() {
                let (pointer, time) = ui.input(|input| (input.pointer.latest_pos(), input.time));
                self.measure_sensor(pointer, time, !drawing);
                self.draw_to(pixel);
            }
        }
        let pressed = buttons.iter().any(|&(pointer, tool)| {
            self.canvas_button == Some(tool) && ui.input(|input| input.pointer.button_down(pointer))
        });
        if !pressed || panning || editing_color {
            self.finish_gesture();
        }
        if !panning
            && !editing_color
            && !handle_drag
            && self.tools[self.tool].shows_slices()
            && viewport_resp.double_clicked_by(egui::PointerButton::Primary)
            && let Some(index) = pixel.and_then(|point| self.doc().editor.slice_at(point))
        {
            let doc_id = self.view().doc_id;
            self.slice_dialog = Some((
                doc_id,
                crate::dialogs::slice::Dialog::for_slice(&self.doc().editor, Some(index)),
            ));
        }
        if extras
            && self.doc().overlays.enabled(Command::ShowSelectionEdges) == Some(true)
            && let Some(bounds) = self.doc().editor.selection()
        {
            let selection = Rect::from_min_size(
                rect.min + Vec2::new(bounds.x as f32 * scale.x, bounds.y as f32 * scale.y),
                Vec2::new(f32::from(bounds.w) * scale.x, f32::from(bounds.h) * scale.y),
            );
            painter.rect_stroke(selection, 0.0, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
        }
        if self.tools[self.tool].shows_slices() {
            let doc = &self.doc().editor;
            let paint_outline = |bounds: pixelee_core::SliceBounds, color| {
                let outline = Rect::from_min_size(
                    rect.min + Vec2::new(bounds.x() as f32 * scale.x, bounds.y() as f32 * scale.y),
                    Vec2::new(
                        bounds.width() as f32 * scale.x,
                        bounds.height() as f32 * scale.y,
                    ),
                );
                painter.rect_stroke(outline, 0.0, Stroke::new(1.5, color), StrokeKind::Inside);
            };
            for (index, slice) in doc.sprite().slices().iter().enumerate() {
                if let Some(key) = slice.active_key_at(u32::from(doc.frame())) {
                    let color = if doc.selected_slices().contains(&index) {
                        ACCENT
                    } else {
                        MUTED
                    };
                    paint_outline(key.bounds(), color);
                }
            }
            if let Some(bounds) = doc.selected_slice_bounds() {
                for (_, (x, y)) in pixelee_editor::commands::slice::resize_handles(bounds) {
                    let center = rect.min
                        + Vec2::new((x as f32 + 0.5) * scale.x, (y as f32 + 0.5) * scale.y);
                    painter.rect_filled(
                        Rect::from_center_size(center, Vec2::splat(4.0)),
                        0.0,
                        ACCENT,
                    );
                }
            }
            if doc.in_tool_gesture()
                && let Some(bounds) = self.tools[self.tool].canvas_outline()
            {
                paint_outline(bounds, ACCENT);
            }
        }
        let standby = !pressed && !panning && !editing_color && !handle_drag;
        if standby
            && extras
            && self.doc().overlays.enabled(Command::ShowLayerEdges) == Some(true)
            && let Some(edge) = layout::layer_edge(&self.doc().editor, rect, scale)
        {
            painter.rect_stroke(edge, 0.0, Stroke::new(1.0, MUTED), StrokeKind::Inside);
        }
        if standby
            && self.doc().overlays.enabled(Command::ShowBrushPreview) == Some(true)
            && let Some((_, highlight)) = pointer_info
            && scale.x.min(scale.y) >= PIXEL_GRID_MIN_ZOOM
        {
            let brush = self.tools[self.tool].settings().brush;
            layout::brush_preview(&painter, rect, highlight, scale, brush.as_deref(), ACCENT);
        }

        self.draw_handles(&painter, viewport_rect, &handle_viewport);
        draw_scroll_indicators(&painter, viewport_rect, rect);

        let rev = self.doc().editor.session().revision();
        if self.view().canvas_cache.needs_repaint(rev) {
            ui.ctx().request_repaint();
        }
    }

    fn recent_path_buttons(&self, ui: &mut egui::Ui) -> Option<PathBuf> {
        self.recent.paths().iter().find_map(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            ui.button(name.as_ref())
                .on_hover_text(path.display().to_string())
                .clicked()
                .then(|| path.clone())
        })
    }

    fn home_view(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(28.0);
            ui.heading(
                egui::RichText::new(NAME)
                    .size(26.0)
                    .color(ui.visuals().hyperlink_color),
            );
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("Create a new sprite or resume an open view.")
                    .color(ui.visuals().weak_text_color()),
            );
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if ui.button("New sprite").clicked() {
                    self.dispatch(Command::New, None);
                }
                if ui.button("Return to editor").clicked() {
                    self.home_open = false;
                }
            });
            ui.add_space(20.0);
            ui.heading("Open tabs");
            ui.add_space(6.0);
            let mut target = None;
            for (index, view) in self.views.iter().enumerate() {
                let doc = &self.documents[self.doc_index(view.doc_id)].doc;
                let suffix = if doc.dirty() { " •" } else { "" };
                if ui.button(format!("{}{}", doc.name(), suffix)).clicked() {
                    target = Some(index);
                }
            }
            if let Some(index) = target {
                self.activate(index);
            }
            if !self.recent.paths().is_empty() {
                ui.add_space(16.0);
                ui.heading("Recent files");
                if let Some(path) = self.recent_path_buttons(ui) {
                    self.open(path);
                }
            }
        });
    }

    fn pick_move_layer(&mut self, pixel: Point) {
        self.sync_range();
        let editor = &self.doc().editor;
        let Some(layer) = editor
            .move_layer_at(pixel)
            .filter(|&layer| Some(layer) != editor.layer())
        else {
            return;
        };
        if editor.range().is_some() {
            let cel = pixelee_core::CelRef {
                layer,
                frame: editor.frame(),
            };
            self.pick_range(RangePick::Cel(cel), PickMode::Replace);
        } else {
            self.doc_mut().editor.set_layer(layer);
            self.sync_range();
        }
    }

    /// The pen pressure and pointer velocity for the next canvas event.
    /// `pointer` is in screen points and `time` in seconds.
    fn measure_sensor(&mut self, pointer: Option<Pos2>, time: f64, starting: bool) {
        let velocity = pointer.map(|pointer| {
            let at = (pointer.x, pointer.y);
            if starting {
                self.velocity.press(at, time)
            } else {
                self.velocity.movement(at, time)
            }
        });
        self.sensor = Sensor {
            pressure: self.pen_pressure,
            velocity,
        };
    }

    fn draw_to(&mut self, pixel: Point) {
        self.playback = None;
        let button = self.canvas_button.unwrap_or_default();
        let background = self.colors.background();
        let color = self.colors.foreground();
        let doc_id = self.views[self.active_view].doc_id;
        let doc_idx = self.doc_index(doc_id);
        let tool = self.tools[self.canvas_tool.unwrap_or(self.tool)].as_mut();
        let editor = &mut self.documents[doc_idx].doc.editor;
        editor.set_background_color(background);
        editor.set_button(button);
        editor.set_sensor(self.sensor);
        let rendered = self.views[self.active_view]
            .canvas_cache
            .rendered(editor.frame(), editor.session().revision());
        let result = editor.drag_with_render(tool, pixel, color, rendered);
        self.show(result, button);
    }

    /// Ends the tool gesture and any control gesture as undo steps.
    fn finish_gesture(&mut self) {
        let button = self.canvas_button.take().unwrap_or_default();
        let color = self.colors.foreground();
        let doc_id = self.views[self.active_view].doc_id;
        let doc_idx = self.doc_index(doc_id);
        let tool = self.tools[self.canvas_tool.take().unwrap_or(self.tool)].as_mut();
        let editor = &mut self.documents[doc_idx].doc.editor;
        let result = editor.release(tool, color);
        editor.finish();
        self.show(result, button);
    }

    fn show(&mut self, result: pixelee_codecs::Result<Feedback>, button: ToolButton) {
        match result {
            Ok(feedback) => {
                for edit in feedback.edits {
                    self.record_active_doc_edit(edit);
                }
                if let Some(color) = feedback.picked {
                    match button {
                        ToolButton::Primary => self.colors.set_foreground(color),
                        ToolButton::Secondary => self.colors.set_background(color),
                    }
                    self.sync_background_color();
                }
            }
            Err(error) => self.status = error.to_string(),
        }
    }

    fn advance_preview(&mut self, ctx: &egui::Context) {
        if self.home_open
            || self.fullscreen_preview.active
            || !self.preview.open
            || !self.preview.playing
            || self.playback.is_some()
        {
            return;
        }
        let now = Instant::now();
        let index = self.doc_index(self.views[self.active_view].doc_id);
        let doc = &mut self.documents[index].doc;
        let focus = doc.tag_focus;
        let options = timeline::PlaybackOptions {
            all: false,
            ..self.preferences.playback
        };
        let editor = &mut doc.editor;
        if !self
            .preview_playback
            .get_or_insert_with(|| Playback::begin(editor, now, options, focus))
            .tick(editor, ctx, now)
        {
            self.preview_playback = None;
            self.preview.playing = false;
        }
    }

    fn preview_window(&mut self, ctx: &egui::Context) {
        if !self.preview.open || self.fullscreen_preview.active || self.home_open {
            return;
        }
        self.refresh_canvas(ctx);
        let mut open = self.preview.open;
        let (sprite_w, sprite_h, pixel_ratio) = {
            let sprite = self.doc().editor.sprite();
            (sprite.width, sprite.height, sprite.pixel_ratio().as_array())
        };
        let texture = self.view().canvas_cache.texture();
        let tiled = self.view().view.tiled;
        let preview = &mut self.preview;
        egui::Window::new("Preview")
            .open(&mut open)
            .collapsible(true)
            .resizable(true)
            .default_size([240.0, 200.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let play_label = if preview.playing { "Pause" } else { "Play" };
                    if ui.small_button(play_label).clicked() {
                        preview.playing = !preview.playing;
                    }
                    if ui.small_button("Center").clicked() {
                        preview.center();
                    }
                    if ui.small_button("-").clicked() {
                        preview.zoom_out();
                    }
                    if ui.small_button("1:1").clicked() {
                        preview.zoom = 1.0;
                    }
                    if ui.small_button("+").clicked() {
                        preview.zoom_in();
                    }
                    ui.label(format!("{:.0}%", preview.zoom * 100.0));
                });
                let area_size = ui.available_size().max(Vec2::splat(64.0));
                let (rect, resp) = ui.allocate_exact_size(area_size, Sense::click_and_drag());
                if resp.dragged() {
                    let d = resp.drag_delta();
                    preview.centered = false;
                    preview.scroll[0] += d.x;
                    preview.scroll[1] += d.y;
                }
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, 2.0, CANVAS);
                let size = Vec2::new(
                    f32::from(sprite_w) * f32::from(pixel_ratio[0].max(1)),
                    f32::from(sprite_h) * f32::from(pixel_ratio[1].max(1)),
                ) * preview.zoom;
                let center = if preview.centered {
                    rect.center()
                } else {
                    rect.center() + Vec2::from(preview.scroll)
                };
                let sprite_rect = Rect::from_center_size(center, size);
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                let (tx_range, ty_range) = visible_tile_ranges(
                    size.x,
                    size.y,
                    [sprite_rect.min.x, sprite_rect.min.y],
                    [rect.min.x, rect.min.y],
                    [rect.max.x, rect.max.y],
                    tiled,
                );
                for ty in ty_range {
                    for tx in tx_range.clone() {
                        let tile = sprite_rect
                            .translate(Vec2::new(tx as f32 * size.x, ty as f32 * size.y));
                        if !tile.intersects(rect) {
                            continue;
                        }
                        checkerboard(&painter, tile, (preview.zoom * 4.0).clamp(8.0, 20.0));
                        if let Some(texture) = texture {
                            painter.image(texture, tile, uv, Color32::WHITE);
                        }
                    }
                }
            });
        self.preview.open = open;
        if !open {
            self.preview.playing = false;
        }
        if !self.preview.playing
            && let Some(playback) = self.preview_playback.take()
        {
            playback.stop(&mut self.doc_mut().editor);
        }
    }

    fn fullscreen_preview_overlay(&mut self, ctx: &egui::Context) {
        if !self.fullscreen_preview.active {
            return;
        }
        self.refresh_canvas(ctx);
        if ctx.input_mut(|input| {
            input.consume_key(Modifiers::NONE, Key::Escape)
                || input.consume_key(Modifiers::NONE, Key::F8)
        }) {
            self.fullscreen_preview.close();
            return;
        }
        let palette_len = {
            let doc = self.doc();
            doc.editor.sprite().palette(doc.editor.frame()).len()
        };
        if ctx.input_mut(|input| {
            input.consume_key(Modifiers::NONE, Key::Plus)
                || input.consume_key(Modifiers::NONE, Key::Equals)
        }) {
            self.fullscreen_preview.next_bg(palette_len);
        }
        if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Minus)) {
            self.fullscreen_preview.prev_bg();
        }
        if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowRight)) {
            let editor = &mut self.doc_mut().editor;
            let next = (usize::from(editor.frame()) + 1) % editor.sprite().frames().len();
            editor.set_frame(next as u16);
        }
        if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowLeft)) {
            let editor = &mut self.doc_mut().editor;
            let len = editor.sprite().frames().len();
            let prev = (usize::from(editor.frame()) + len - 1) % len;
            editor.set_frame(prev as u16);
        }

        let (sprite_w, sprite_h, pixel_ratio, bg_color) = {
            let doc = self.doc();
            let sprite = doc.editor.sprite();
            let bg = self
                .fullscreen_preview
                .bg_index
                .and_then(|idx| sprite.palette(doc.editor.frame()).get(idx))
                .map(|entry| to_color(entry.color));
            (
                sprite.width,
                sprite.height,
                sprite.pixel_ratio().as_array(),
                bg,
            )
        };
        let texture = self.view().canvas_cache.texture();
        let tiled = self.view().view.tiled;
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::NULL.with("fullscreen_preview"))
            .fixed_pos(screen.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                if resp.dragged() {
                    let delta = resp.drag_delta();
                    self.fullscreen_preview.scroll[0] += delta.x;
                    self.fullscreen_preview.scroll[1] += delta.y;
                } else if resp.clicked() {
                    self.fullscreen_preview.close();
                }
                let painter = ui.painter_at(rect);
                if let Some(bg) = bg_color {
                    painter.rect_filled(rect, 0.0, bg);
                } else {
                    checkerboard(
                        &painter,
                        rect,
                        (self.fullscreen_preview.zoom * 4.0).clamp(12.0, 28.0),
                    );
                }
                let size = Vec2::new(
                    f32::from(sprite_w) * f32::from(pixel_ratio[0].max(1)),
                    f32::from(sprite_h) * f32::from(pixel_ratio[1].max(1)),
                ) * self.fullscreen_preview.zoom;
                let center = rect.center() + Vec2::from(self.fullscreen_preview.scroll);
                let sprite_rect = Rect::from_center_size(center, size);
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                let (tx_range, ty_range) = visible_tile_ranges(
                    size.x,
                    size.y,
                    [sprite_rect.min.x, sprite_rect.min.y],
                    [rect.min.x, rect.min.y],
                    [rect.max.x, rect.max.y],
                    tiled,
                );
                for ty in ty_range {
                    for tx in tx_range.clone() {
                        let tile = sprite_rect
                            .translate(Vec2::new(tx as f32 * size.x, ty as f32 * size.y));
                        if tile.intersects(rect)
                            && let Some(texture) = texture
                        {
                            painter.image(texture, tile, uv, Color32::WHITE);
                        }
                    }
                }
            });
    }

    fn show_slice_properties(&mut self, ctx: &egui::Context) {
        let Some((doc_id, mut dialog)) = self.slice_dialog.take() else {
            return;
        };
        if doc_id != self.view().doc_id {
            return;
        }
        let (closed, command) = dialog.show(ctx, &self.doc().editor);
        if !closed {
            self.slice_dialog = Some((doc_id, dialog));
        }
        if let Some(command) = command {
            match self.doc_mut().editor.edit_slice(command) {
                Ok(Some(edit)) => self.record_active_doc_edit(edit),
                Ok(None) => {}
                Err(error) => self.status = error.to_string(),
            }
        }
    }

    /// Installs the UI test server's frame hook, then starts the session recorder in `root`,
    /// the usage folder, unless there is none.
    fn attach(
        &mut self,
        frame_hook: Option<Box<dyn crate::FrameHook>>,
        root: Option<PathBuf>,
        screen: Option<(u32, u32, f64)>,
    ) {
        self.set_frame_hook(frame_hook);
        let Some(root) = root else {
            return;
        };
        let prefs = self
            .profile
            .as_ref()
            .map(|profile| crate::recorder::prefs_from_json(&profile.session_recorder))
            .unwrap_or_default();
        self.recorder = Some(crate::recorder::StudioRecorder::new(
            &root,
            prefs,
            pixelee_recorder::blocked_by_env(),
            screen,
            std::rc::Rc::new(crate::recorder::SystemClock::new()),
        ));
    }

    /// Stops the recorder at a normal close, before the frame hook is dropped.
    fn stop_recorder(&mut self) {
        if let Some(recorder) = &mut self.recorder {
            recorder.shutdown();
        }
    }

    /// Where the active canvas was last drawn, for the editor point of recorded input.
    fn recorder_canvas(&self) -> Option<crate::recorder::CanvasMap> {
        let (viewport, _) = self.canvas_input_area?;
        if self.home_open {
            return None;
        }
        let sprite = self.doc().editor.sprite();
        let view = &self.view().view;
        let scale = view.pixel_scale(sprite.pixel_ratio().as_array());
        let size = Vec2::new(
            f32::from(sprite.width) * scale[0],
            f32::from(sprite.height) * scale[1],
        );
        Some(crate::recorder::CanvasMap {
            viewport,
            origin: viewport.center() + Vec2::from(view.scroll) - size / 2.0,
            scale,
            zoom: f64::from(view.zoom),
        })
    }

    /// Records a frame's input, and builds the AccessKit tree only while recording or testing.
    fn record_input(&mut self, ctx: &egui::Context, events: &[egui::Event], pixels_per_point: f32) {
        let canvas = self.recorder_canvas();
        let recording = match &mut self.recorder {
            Some(recorder) if recorder.active() => {
                recorder.input(events, pixels_per_point, canvas);
                true
            }
            _ => false,
        };
        if recording || self.frame_hook.is_some() {
            ctx.enable_accesskit();
        } else {
            ctx.disable_accesskit();
        }
    }

    fn ignores_native_input(&self) -> bool {
        self.frame_hook
            .as_ref()
            .is_some_and(|hook| hook.ignores_native_input())
    }

    /// Keeps the cursor and the AccessKit tree of a finished frame for the recorder and the
    /// frame hook.
    fn keep_frame_output(&mut self, output: &mut egui::PlatformOutput) {
        self.cursor_icon = output.cursor_icon;
        let tree = std::rc::Rc::new(
            output
                .accesskit_update
                .take()
                .map(crate::widget_tree::WidgetTree::new)
                .unwrap_or_default(),
        );
        if let Some(recorder) = &mut self.recorder {
            recorder.set_tree(tree.clone());
        }
        self.widget_tree = tree;
    }

    /// Hands a frame read back to the recorder for `reason` and to the frame hook when it
    /// asked for one.
    fn keep_screen(
        &mut self,
        reason: Option<pixelee_recorder::ShotReason>,
        screen: &egui::ColorImage,
    ) {
        if let (Some(recorder), Some(reason)) = (&mut self.recorder, reason) {
            crate::recorder::submit_screen(recorder, reason, screen);
        }
        if std::mem::take(&mut self.screenshot_wanted) {
            let [width, height] = screen.resolution();
            self.screenshot = Some(crate::frame_hook::Screenshot {
                width: width as u32,
                height: height as u32,
                rgba: screen.as_raw().to_vec(),
            });
        }
    }

    fn recorder_site(&self) -> pixelee_editor::observer::Site {
        let tool = self.tools.get(self.tool).map(|tool| tool.id());
        if self.home_open {
            return pixelee_editor::observer::Site::of(None, None, tool);
        }
        let doc = self.doc();
        pixelee_editor::observer::Site::of(Some(&doc.editor), doc.path.as_deref(), tool)
    }

    /// Reports the active document's edits, the site, the tool and the active view.
    fn observe_for_recorder(&mut self) {
        if !self
            .recorder
            .as_ref()
            .is_some_and(|recorder| recorder.active())
        {
            return;
        }
        let site = self.recorder_site();
        let view = (!self.home_open).then(|| {
            let tab = self.view();
            (
                tab.id as u64,
                f64::from(tab.view.zoom),
                tab.view.scroll.map(|value| value.round() as i32),
            )
        });
        let doc_id = self.view().doc_id;
        let Some(mut recorder) = self.recorder.take() else {
            return;
        };
        let active = (!self.home_open).then(|| (doc_id as u64, self.doc().editor.session()));
        recorder.observe(active, site);
        if let Some((id, zoom, scroll)) = view {
            recorder.poll_view(id, zoom, scroll);
        }
        self.recorder = Some(recorder);
    }

    /// Record Session: flips and saves the preference, also while recording is blocked.
    fn toggle_recorder(&mut self) {
        let Some(recorder) = &mut self.recorder else {
            return;
        };
        let tip = recorder.toggle();
        let prefs = recorder.prefs();
        self.status = tip.to_owned();
        if let Some(profile) = &self.profile
            && let Err(error) = profile.save_recorder(prefs)
        {
            self.append_status(&format!("Could not save the recorder preference. {error}"));
        }
    }

    /// Mark a Problem: asks for the note unless recording is off.
    fn mark_problem(&mut self) {
        let Some(recorder) = &self.recorder else {
            return;
        };
        if recorder.prefs().enabled {
            self.finish_gesture();
            self.problem_dialog = Some(crate::recorder::ProblemDialog::default());
        } else {
            self.status = crate::recorder::RECORDING_IS_OFF.to_owned();
        }
    }

    fn show_problem_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.problem_dialog.take() else {
            return;
        };
        match dialog.show(ctx) {
            None => self.problem_dialog = Some(dialog),
            Some(crate::recorder::ProblemAnswer::Save(text)) => self.save_problem(&text),
            Some(crate::recorder::ProblemAnswer::Cancel) => {}
        }
    }

    fn save_problem(&mut self, text: &str) {
        let site = self.recorder_site();
        if let Some(recorder) = &mut self.recorder {
            self.status = recorder.note(text, &site).to_owned();
        }
    }

    /// Creates the recordings folder if needed and opens it in the file manager.
    fn open_recordings_folder(&mut self) {
        let Some(root) = self
            .recorder
            .as_ref()
            .map(|recorder| recorder.root().to_owned())
        else {
            return;
        };
        let result = match fs::create_dir_all(&root) {
            Ok(()) => (self.open_folder)(&root).map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        };
        if let Err(error) = result {
            self.status = format!("Could not open {}. {error}", root.display());
        }
    }

    /// Save Version: an untitled document is saved first, then the note is asked for.
    fn save_version(&mut self, window: Option<&Window>) {
        self.finish_gesture();
        self.playback = None;
        self.preview_playback = None;
        let doc_id = self.view().doc_id;
        if self.doc().path.is_none() && !self.save_document(doc_id, true, window) {
            return;
        }
        self.save_version_dialog = Some(crate::dialogs::versions::SaveVersionDialog::new(
            doc_id,
            pixelee_editor::commands::versions::SaveVersionParams::default(),
        ));
    }

    fn finish_save_version(
        &mut self,
        doc_id: usize,
        params: &pixelee_editor::commands::versions::SaveVersionParams,
    ) {
        use pixelee_editor::commands::versions;
        let Some(index) = self.documents.iter().position(|entry| entry.id == doc_id) else {
            return;
        };
        let doc = &self.documents[index].doc;
        let saved = versions::document_versions(doc.path.as_deref()).and_then(|mut store| {
            versions::save_version(
                &mut store,
                &doc.editor,
                params,
                crate::dialogs::versions::now_stamp(),
            )
            .ok()
        });
        self.status = saved.map_or_else(
            || versions::SAVE_FAILED.to_owned(),
            |entry| versions::saved_message(entry.id),
        );
    }

    fn show_save_version(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.save_version_dialog.take() else {
            return;
        };
        match dialog.show(ctx) {
            None => self.save_version_dialog = Some(dialog),
            Some(crate::dialogs::versions::SaveAnswer::Save(params)) => {
                self.finish_save_version(dialog.doc_id, &params);
            }
            Some(crate::dialogs::versions::SaveAnswer::Cancel) => {}
        }
    }

    fn open_version_history(&mut self) {
        use pixelee_editor::commands::versions;
        self.finish_gesture();
        self.playback = None;
        self.preview_playback = None;
        let doc_id = self.view().doc_id;
        let doc = self.doc();
        let (Some(path), Some(store)) = (
            doc.path.clone(),
            versions::document_versions(doc.path.as_deref()),
        ) else {
            self.status = versions::SAVE_FIRST.to_owned();
            return;
        };
        match crate::dialogs::versions::VersionHistory::open(doc_id, store, path, &doc.editor) {
            Ok(history) => self.version_history = Some(history),
            Err(error) => self.status = format!("Could not read the version history. {error}"),
        }
    }

    fn show_version_history(&mut self, ctx: &egui::Context) {
        let Some(mut history) = self.version_history.take() else {
            return;
        };
        let Some(index) = self
            .documents
            .iter()
            .position(|entry| entry.id == history.doc_id)
        else {
            return;
        };
        let action = history.show(ctx, &self.documents[index].doc.editor);
        let close = action.is_some_and(|action| self.apply_history_action(&mut history, action));
        if !close {
            self.version_history = Some(history);
        }
    }

    /// Runs a History window action. Restore and Open Copy close the window on success.
    fn apply_history_action(
        &mut self,
        history: &mut crate::dialogs::versions::VersionHistory<pixelee_versions::FsStorage>,
        action: crate::dialogs::versions::HistoryAction,
    ) -> bool {
        use crate::dialogs::versions::HistoryAction;
        use pixelee_editor::commands::versions;
        let Some(index) = self
            .documents
            .iter()
            .position(|entry| entry.id == history.doc_id)
        else {
            return true;
        };
        match action {
            HistoryAction::Close => true,
            HistoryAction::Restore(id) => {
                let doc = &mut self.documents[index].doc.editor;
                match versions::restore_version(
                    history.store_mut(),
                    doc,
                    id,
                    crate::dialogs::versions::now_stamp(),
                ) {
                    Ok(Some(restored)) => {
                        if let Some(edit) = restored.edit {
                            self.record_doc_edit(history.doc_id, edit);
                        }
                        self.status = restored.message();
                        true
                    }
                    Ok(None) => false,
                    Err(_) => {
                        self.status = versions::RESTORE_FAILED.to_owned();
                        false
                    }
                }
            }
            HistoryAction::OpenCopy(id) => {
                match versions::open_version_copy(history.store(), history.path(), id) {
                    Ok(Some(copy)) => {
                        self.push_document(Document::from_editor(copy.document, Some(copy.path)));
                        true
                    }
                    Ok(None) => false,
                    Err(_) => {
                        self.status = versions::OPEN_COPY_FAILED.to_owned();
                        false
                    }
                }
            }
            HistoryAction::Delete(id) => {
                let doc = &self.documents[index].doc.editor;
                let result = versions::delete_version(history.store_mut(), id)
                    .and_then(|_| history.reload(doc));
                history.set_error(
                    result
                        .err()
                        .map(|error| format!("Could not delete version #{id:04}. {error}")),
                );
                false
            }
        }
    }

    fn apply_sprite_edit(&mut self, sprite_edit: crate::dialogs::SpriteEdit) {
        let properties_grid = match &sprite_edit {
            crate::dialogs::SpriteEdit::Geometry(
                pixelee_editor::commands::sprite::SpriteCommand::Properties { grid, .. },
            ) => Some(*grid),
            _ => None,
        };
        let result = sprite_edit.apply(&mut self.doc_mut().editor);
        match result {
            Ok(Some(edit)) => {
                if let Some(grid) = properties_grid {
                    let view = &mut self.view_mut().view;
                    if grid.is_empty() {
                        view.show_grid = false;
                    } else {
                        view.grid =
                            GridSettings::new(grid.x(), grid.y(), grid.width(), grid.height());
                    }
                }
                self.record_active_doc_edit(edit);
            }
            Ok(None) => {}
            Err(error) => self.status = error.to_string(),
        }
    }

    fn grid_settings_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut grid) = self.grid_dialog else {
            return;
        };
        let mut keep_open = true;
        let mut apply = false;
        egui::Window::new("Grid settings")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("X:");
                    ui.add(egui::DragValue::new(&mut grid.x));
                    ui.label("Y:");
                    ui.add(egui::DragValue::new(&mut grid.y));
                });
                ui.horizontal(|ui| {
                    ui.label("Width:");
                    ui.add(egui::DragValue::new(&mut grid.width).range(1..=4096));
                    ui.label("Height:");
                    ui.add(egui::DragValue::new(&mut grid.height).range(1..=4096));
                });
                ui.horizontal(|ui| {
                    if ui.button("Apply").clicked() {
                        apply = true;
                        keep_open = false;
                    }
                    if ui.button("Cancel").clicked() {
                        keep_open = false;
                    }
                });
            });
        if apply {
            self.view_mut()
                .view
                .set_grid(grid.x, grid.y, grid.width, grid.height);
        }
        self.grid_dialog = if keep_open { Some(grid) } else { None };
    }

    fn request_close_documents(&mut self, exit: bool) {
        if self.close_documents.is_some() || self.pending_close_view.is_some() {
            return;
        }
        self.finish_gesture();
        let pending = self
            .documents
            .iter()
            .filter(|entry| entry.doc.dirty())
            .map(|entry| entry.id)
            .collect();
        self.close_documents = Some(CloseDocuments { exit, pending });
        self.finish_close_documents();
    }

    fn finish_close_documents(&mut self) {
        let Some(batch) = &self.close_documents else {
            return;
        };
        if !batch.pending.is_empty() {
            return;
        }
        if batch.exit {
            self.should_close = true;
        } else {
            while self.views.len() > 1 {
                self.force_close_view(self.views.len() - 1);
            }
            self.force_close_view(0);
        }
        self.close_documents = None;
    }

    fn pending_close_document(&self) -> Option<usize> {
        self.pending_close_view
            .and_then(|view| self.view_index_by_id(view))
            .map(|index| self.views[index].doc_id)
            .or_else(|| self.close_documents.as_ref()?.pending.front().copied())
    }

    fn resolve_close(&mut self, decision: CloseDecision, window: Option<&Window>) {
        let Some(doc) = self.pending_close_document() else {
            return;
        };
        let saved = match decision {
            CloseDecision::Save => self.save_document(doc, false, window),
            CloseDecision::Discard => true,
            CloseDecision::Cancel => {
                self.pending_close_view = None;
                self.close_documents = None;
                return;
            }
        };
        if saved {
            self.finish_pending_close();
        }
    }

    fn finish_pending_close(&mut self) {
        if let Some(view_id) = self.pending_close_view.take() {
            self.force_close_view_by_id(view_id);
        } else if let Some(batch) = self.close_documents.as_mut() {
            batch.pending.pop_front();
            self.finish_close_documents();
        }
    }

    fn show_close_prompt(&mut self, ctx: &egui::Context, window: Option<&Window>, id: usize) {
        let name = self.documents[self.doc_index(id)].doc.name();
        let response =
            egui::Modal::new(egui::Id::unique("close_unsaved_document")).show(ctx, |ui| {
                ui.heading(format!("Save changes to {name}?"));
                ui.label("Unsaved changes will be lost if you discard them.");
                if !self.status.is_empty() {
                    ui.label(&self.status);
                }
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        Some(CloseDecision::Save)
                    } else if ui.button("Discard").clicked() {
                        Some(CloseDecision::Discard)
                    } else if ui.button("Cancel").clicked() {
                        Some(CloseDecision::Cancel)
                    } else {
                        None
                    }
                })
                .inner
            });
        if let Some(decision) = response.inner {
            self.resolve_close(decision, window);
        } else if response.should_close() {
            self.resolve_close(CloseDecision::Cancel, window);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, window: Option<&Window>) {
        let ctx = ui.ctx().clone();
        self.observe_for_recorder();
        self.canvas_input_area = None;
        self.run_frame_hook(&ctx);
        let mut files = Vec::new();
        if std::mem::take(&mut self.close_requested) {
            self.request_close_documents(true);
        }
        if let Some(id) = self.pending_close_document() {
            self.space_pan_armed = false;
            self.space_gesture_used = false;
            self.show_close_prompt(&ctx, window, id);
        } else if !self.should_close {
            if let Some(view_id) = self.pending_close_view
                && self.view_index_by_id(view_id).is_none()
            {
                self.pending_close_view = None;
            }
            if self.fullscreen_preview.active
                || self.script_run.is_some()
                || self.preferences_dialog.is_some()
                || self.new_sprite.is_some()
                || self.sprite_dialog.is_some()
                || self.slice_dialog.is_some()
                || self.save_version_dialog.is_some()
                || self.version_history.is_some()
                || self.problem_dialog.is_some()
                || self.output_dialog.kind.is_some()
                || self.layers.properties_open()
                || self.colors.editor_open()
            {
                self.space_pan_armed = false;
                self.space_gesture_used = false;
            } else {
                self.shortcuts(&ctx, window);
                self.advance(&ctx);
                self.advance_preview(&ctx);
                files = ctx.input(|input| {
                    input
                        .raw
                        .dropped_files
                        .iter()
                        .map(|file| file.path().to_path_buf())
                        .collect()
                });
            }
        }
        self.tick_recovery();
        if !self.recoverable_sessions.is_empty() {
            let count: usize = self
                .recoverable_sessions
                .iter()
                .map(|session| session.documents.len())
                .sum();
            egui::Panel::top("recovery_banner").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "Recovery data available for {count} document(s) from a previous session."
                    ));
                    if ui.button("Recover").clicked() {
                        self.recover_pending_sessions();
                    }
                    if ui.button("Dismiss").clicked() {
                        self.dismiss_pending_sessions();
                    }
                });
            });
        }
        let chrome = self.layout_mode.shows_chrome() || self.home_open;
        if chrome {
            egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui, window));
        } else {
            egui::Panel::top("layout_recovery").show(ui, |ui| {
                if crate::dialogs::icon_button(ui, "↔", "Advanced mode", "Cycle workspace layout")
                    .clicked()
                {
                    self.dispatch(Command::AdvancedMode, window);
                }
            });
        }
        if self.layout_mode.shows_context() && !self.home_open && !self.fullscreen_preview.active {
            egui::Panel::top("tool_context").show(ui, |ui| {
                let doc = self.doc_index(self.views[self.active_view].doc_id);
                let changed = toolbox::context(
                    ui,
                    self.tools[self.tool].as_mut(),
                    &mut self.documents[doc].doc.editor,
                    &mut self.same_dynamics,
                );
                if let Some(dynamics) = changed.filter(|_| self.same_dynamics) {
                    share_dynamics(&mut self.tools, dynamics);
                }
            });
        }
        if chrome && !self.home_open && self.layout.enabled(Command::ToggleTouchbar) == Some(true) {
            self.layout
                .touchbar_panel()
                .default_size(38.0)
                .show(ui, |ui| {
                    self.touchbar(ui, window);
                });
        }
        if chrome {
            egui::Panel::right("inspector")
                .default_size(235.0)
                .resizable(true)
                .show(ui, |ui| self.inspector(ui, window));
            if self.layout.enabled(Command::AlternateToolbar) == Some(true) && !self.home_open {
                egui::Panel::left("toolbox_left")
                    .default_size(130.0)
                    .resizable(true)
                    .show(ui, |ui| self.toolbox(ui));
            }
        }
        self.sync_range();
        if self.timeline_visible && self.layout_mode.shows_context() {
            self.layout
                .timeline_panel()
                .show(ui, |ui| self.timeline(ui, &mut files));
        }
        if !files.is_empty() {
            self.open_paths(files);
        }
        egui::CentralPanel::default().show(ui, |ui| self.canvas(ui));
        if self.pending_close_document().is_none()
            && !self.should_close
            && let Some(draft) = crate::dialogs::new_sprite(&ctx, &mut self.new_sprite)
        {
            self.create_sprite(draft);
        }
        if self.pending_close_document().is_none()
            && !self.should_close
            && let Some(sprite_edit) =
                crate::dialogs::sprite_edit(&ctx, &mut self.sprite_dialog, self.colors.background())
        {
            self.apply_sprite_edit(sprite_edit);
        }
        if self.pending_close_document().is_none() && !self.should_close {
            self.show_slice_properties(&ctx);
            self.show_save_version(&ctx);
            self.show_version_history(&ctx);
            self.show_problem_dialog(&ctx);
            let index = self.doc_index(self.views[self.active_view].doc_id);
            let doc = &self.documents[index].doc;
            if let Some(action) = self
                .output_dialog
                .show(&ctx, &doc.editor, doc.range.as_ref())
            {
                self.apply_output(action, window);
            }
        }
        if self.pending_close_document().is_none()
            && !self.should_close
            && let Some(draft) = crate::prefs::show(
                &ctx,
                &mut self.preferences_dialog,
                self.profile
                    .as_ref()
                    .is_some_and(|profile| profile.skin_path().is_some()),
                &self.tools,
            )
        {
            let prefs = draft.preferences;
            self.bindings = draft.bindings;
            self.preferences = prefs;
            for entry in &mut self.documents {
                entry
                    .doc
                    .editor
                    .set_range_transforms(prefs.range_transforms);
            }
            self.onion.enabled = prefs.onion;
            self.view_mut().view.zoom = prefs.zoom;
            apply_theme(&ctx, prefs.theme, self.profile.as_ref());
            if let Some(profile) = &mut self.profile {
                match profile.save_preferences(prefs, &self.bindings) {
                    Ok(()) => {
                        profile.preferences = prefs;
                        profile.bindings.clone_from(&self.bindings);
                    }
                    Err(error) => self.status = format!("Could not save preferences. {error}"),
                }
            }
        }
        if let Some(draft) = self.preferences_dialog.as_mut()
            && std::mem::take(&mut draft.export_keys)
        {
            let mut picker = rfd::FileDialog::new()
                .add_filter("Aseprite keyboard shortcuts", &["aseprite-keys"])
                .set_file_name("pixelee.aseprite-keys");
            if let Some(window) = window {
                picker = picker.set_parent(window);
            }
            if let Some(path) = picker.save_file() {
                let path = path.with_extension("aseprite-keys");
                draft.export_key_status = Some(
                    match crate::profile::export_key_file(
                        self.profile.as_ref(),
                        &path,
                        &draft.bindings,
                    ) {
                        Ok(0) => "Key file exported.".into(),
                        Ok(omitted) => {
                            format!("Key file exported. {omitted} Pixelee overrides were omitted.")
                        }
                        Err(error) => format!("Could not export the key file. {error}"),
                    },
                );
            }
        }
        crate::dialogs::about(&ctx, &mut self.about_open);
        self.script_run_ui(&ctx);
        self.grid_settings_dialog(&ctx);
        self.tag_editor(&ctx);
        self.layer_properties(&ctx);
        self.palette_editor(&ctx);
        if self.layout_mode.shows_chrome() {
            self.preview_window(&ctx);
        }
        self.fullscreen_preview_overlay(&ctx);
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        if let Some(recovery) = self.recovery.take() {
            let now = pixelee_editor::recovery::unix_now_secs();
            let owned: Vec<(u64, &pixelee_editor::Document, Option<&Path>, String)> = self
                .documents
                .iter()
                .map(|entry| {
                    (
                        entry.id as u64,
                        &entry.doc.editor,
                        entry.doc.path.as_deref(),
                        entry.doc.name(),
                    )
                })
                .collect();
            let refs: Vec<(u64, &pixelee_editor::Document, Option<&Path>, &str)> = owned
                .iter()
                .map(|(id, doc, path, title)| (*id, *doc, *path, title.as_str()))
                .collect();
            if let Err(error) = recovery.finish_clean(&refs, now, &self.preferences.recovery) {
                eprintln!("pixelee-studio: could not save recovery data: {error}");
            }
        }
        if let Some(profile) = &self.profile
            && let Err(error) = profile.save_view(
                self.views
                    .get(self.active_view)
                    .map_or(self.preferences.zoom, |tab| tab.view.zoom),
                self.onion.enabled,
            )
        {
            eprintln!("pixelee-studio: could not save the editor view: {error}");
        }
        if let Some(profile) = &self.profile
            && let Err(error) = profile.save_dynamics(&mut self.tools, self.same_dynamics)
        {
            eprintln!("pixelee-studio: could not save the brush dynamics: {error}");
        }
    }
}

fn draw_scroll_indicators(painter: &egui::Painter, viewport: Rect, content: Rect) {
    let color = Color32::from_rgba_unmultiplied(156, 175, 168, 120);
    if content.width() > viewport.width() {
        let ratio = (viewport.width() / content.width()).clamp(0.05, 1.0);
        let thumb_w = (viewport.width() - 12.0) * ratio;
        let offset = ((viewport.min.x - content.min.x) / content.width()).clamp(0.0, 1.0 - ratio);
        let x = viewport.min.x + 6.0 + offset * (viewport.width() - 12.0);
        let bar = Rect::from_min_size(Pos2::new(x, viewport.max.y - 6.0), Vec2::new(thumb_w, 4.0));
        painter.rect_filled(bar, 2.0, color);
    }
    if content.height() > viewport.height() {
        let ratio = (viewport.height() / content.height()).clamp(0.05, 1.0);
        let thumb_h = (viewport.height() - 12.0) * ratio;
        let offset = ((viewport.min.y - content.min.y) / content.height()).clamp(0.0, 1.0 - ratio);
        let y = viewport.min.y + 6.0 + offset * (viewport.height() - 12.0);
        let bar = Rect::from_min_size(Pos2::new(viewport.max.x - 6.0, y), Vec2::new(4.0, thumb_h));
        painter.rect_filled(bar, 2.0, color);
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

fn palette_file_dialog(window: Option<&Window>) -> rfd::FileDialog {
    let mut dialog = rfd::FileDialog::new();
    for format in pixelee_codecs::palette::formats() {
        dialog = dialog.add_filter(format.name(), &[format.extension()]);
    }
    if let Some(window) = window {
        dialog = dialog.set_parent(window);
    }
    dialog
}

fn open_picker_extensions() -> Vec<&'static str> {
    read_extensions()
}

fn save_picker_format() -> &'static Format {
    format_by_id(FormatId::Ase)
}

fn export_destination(
    destination: &str,
    source: Option<&Path>,
    extension: &str,
) -> std::result::Result<PathBuf, &'static str> {
    use std::path::Component;
    let path = Path::new(destination.trim());
    if path.file_name().is_none() {
        return Err("Enter a file name for export.");
    }
    if path.is_absolute() {
        return Ok(path.with_extension(extension));
    }
    if path.has_root() || matches!(path.components().next(), Some(Component::Prefix(_))) {
        return Err("Enter a full absolute path or a path relative to the saved sprite.");
    }
    let folder = source
        .and_then(Path::parent)
        .filter(|path| path.is_absolute())
        .ok_or("Save the sprite before using a relative export path, or enter an absolute path.")?;
    Ok(folder.join(path).with_extension(extension))
}

fn confirm_export_replacement(path: &Path, window: Option<&Window>) -> bool {
    if !path.exists() {
        return true;
    }
    let mut dialog = rfd::MessageDialog::new()
        .set_title("Replace existing export?")
        .set_description(format!("Replace {}?", path.display()))
        .set_level(rfd::MessageLevel::Warning)
        .set_buttons(rfd::MessageButtons::YesNo);
    if let Some(window) = window {
        dialog = dialog.set_parent(window);
    }
    dialog.show() == rfd::MessageDialogResult::Yes
}

fn export_picker_format() -> &'static Format {
    format_by_id(FormatId::Png)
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
    use pixelee_core::Depth;

    fn test_editor(paths: Vec<PathBuf>) -> Editor {
        Editor::with_profile(paths, None, None, None, String::new())
    }

    #[test]
    fn new_sprites_get_the_preferred_color_profile() {
        let mut editor = test_editor(Vec::new());
        editor.preferences.new_sprite_profile = crate::prefs::NewSpriteProfile::LinearSrgb;
        let sprite = editor.new_sprite_defaults().sprite().unwrap();
        assert_eq!(
            sprite.color_profile(),
            Some(&pixelee_core::ColorProfile::linear_srgb())
        );
    }

    #[test]
    fn layout_commands_keep_overlay_defaults_and_document_state_separate() {
        let dir = tempfile::tempdir().unwrap();
        let profile_path = dir.path().join("profile");
        let legacy_path = dir.path().join("legacy");
        let create_editor = || {
            let profile =
                crate::profile::Profile::load_at(profile_path.clone(), &legacy_path).unwrap();
            Editor::with_profile(Vec::new(), None, None, Some(profile), String::new())
        };
        let mut editor = create_editor();
        let original = editor.active_view;
        editor.push_document(Document::new(
            Project::new(Sprite::blank(4, 4, Depth::Rgba).unwrap()),
            None,
        ));
        let second = editor.active_view;
        let revision = editor.doc().editor.session().revision();
        for command in [
            Command::ShowBrushPreview,
            Command::ShowLayerEdges,
            Command::ShowSelectionEdges,
        ] {
            let checked = editor.command_checked(command);
            editor.dispatch(command, None);
            assert_eq!(editor.command_checked(command), !checked);
            editor.activate(original);
            assert_eq!(editor.command_checked(command), checked);
            editor.activate(second);
            assert_eq!(editor.command_checked(command), !checked);
        }
        editor.dispatch(Command::AlternateTimeline, None);
        editor.dispatch(Command::AlternateToolbar, None);
        editor.dispatch(Command::ToggleTouchbar, None);
        editor.dispatch(Command::AlternateTouchbar, None);
        editor.dispatch(Command::ShowExtras, None);
        assert_eq!(editor.doc().editor.session().revision(), revision);

        for mode in [
            layout::Mode::ContextAndTimeline,
            layout::Mode::Canvas,
            layout::Mode::Normal,
        ] {
            editor.dispatch(Command::AdvancedMode, None);
            assert_eq!(editor.layout_mode, mode);
            let ctx = egui::Context::default();
            ctx.run_ui(egui::RawInput::default(), |ui| editor.ui(ui, None))
                .textures_delta
                .clear();
        }
        assert!(!editor.command_available(Command::ToggleFullscreen));
        editor.dispatch(Command::ToggleFullscreen, None);
        assert_eq!(editor.pending_fullscreen, None);
        drop(editor);

        let reopened = create_editor();
        for command in [
            Command::AlternateTimeline,
            Command::AlternateToolbar,
            Command::AlternateTouchbar,
            Command::ToggleTouchbar,
            Command::ShowLayerEdges,
        ] {
            assert!(reopened.command_checked(command), "{command:?}");
        }
        for command in [
            Command::ShowExtras,
            Command::ShowBrushPreview,
            Command::ShowSelectionEdges,
        ] {
            assert!(!reopened.command_checked(command), "{command:?}");
        }
        assert_eq!(reopened.layout_mode, layout::Mode::Normal);
    }

    #[test]
    fn extras_gate_drawn_selection_without_clearing_the_mask() {
        let mut editor = test_editor(Vec::new());
        editor
            .doc_mut()
            .editor
            .set_selection(Some(pixelee_core::Rect {
                x: 2,
                y: 3,
                w: 4,
                h: 5,
            }));
        let frame = |editor: &mut Editor| {
            let ctx = egui::Context::default();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0))),
                    ..Default::default()
                },
                |ui| editor.canvas(ui),
            );
            output.textures_delta.clear();
            output.shapes.into_iter().any(|shape| match shape.shape {
                egui::Shape::Rect(rect) => rect.stroke == Stroke::new(1.5, ACCENT),
                _ => false,
            })
        };
        assert!(frame(&mut editor));
        editor.dispatch(Command::ShowExtras, None);
        assert!(!frame(&mut editor));
        assert!(editor.command_checked(Command::ShowSelectionEdges));
        editor.dispatch(Command::ShowExtras, None);
        assert!(frame(&mut editor));
        editor.dispatch(Command::ShowSelectionEdges, None);
        assert!(!frame(&mut editor));
        assert!(editor.doc().editor.selection().is_some());
    }

    fn write_sprite_file(path: &Path) {
        let sprite = Sprite::blank(4, 4, Depth::Rgba).unwrap();
        Project::new(sprite).save(path).unwrap();
    }

    #[test]
    fn imported_skin_and_scalable_font_are_available_through_the_profile() {
        let root = tempfile::tempdir().unwrap();
        let legacy = root.path().join("libresprite");
        std::fs::create_dir_all(legacy.join("data/skins/example")).unwrap();
        std::fs::create_dir_all(legacy.join("data/fonts")).unwrap();
        std::fs::write(
            legacy.join("libresprite.ini"),
            "[theme]\nselected=example\nfont=custom.ttf",
        )
        .unwrap();
        std::fs::write(
            legacy.join("data/skins/example/skin.xml"),
            r##"<skin><colors><color id="face" value="#192b38"/><color id="text" value="#eeeeee"/></colors></skin>"##,
        ).unwrap();
        let original = bundled_font_candidates()
            .into_iter()
            .find(|file| file.is_file())
            .unwrap();
        std::fs::copy(original, legacy.join("data/fonts/custom.ttf")).unwrap();
        let profile =
            crate::profile::Profile::load_at(root.path().join("pixelee"), &legacy).unwrap();
        assert_eq!(profile.preferences.theme, crate::prefs::Theme::LibreSprite);
        assert!(profile.font_path().unwrap().starts_with(&profile.path));
        let ctx = egui::Context::default();
        apply_theme(&ctx, profile.preferences.theme, Some(&profile));
        assert_eq!(
            ctx.style_of(ctx.theme()).visuals.panel_fill,
            Color32::from_rgb(25, 43, 56)
        );
        install_fonts(&ctx, profile.font_path().as_deref());
        ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.label("Imported font");
        })
        .textures_delta
        .clear();
    }

    #[test]
    fn desktop_restores_legacy_profile_state_without_editing_the_sprite() {
        let root = tempfile::tempdir().unwrap();
        let legacy = root.path().join("libresprite");
        let profile = root.path().join("pixelee");
        std::fs::create_dir_all(legacy.join("files")).unwrap();
        let sprite = root.path().join("existing.ase");
        Project::new(Sprite::blank(8, 8, Depth::Rgba).unwrap())
            .save(&sprite)
            .unwrap();
        let ini = format!(
            "[new_file]\ncolor_mode=1\n[onionskin]\nactive=true\nnext_frames=3\nopacity_base=90\nopacity_step=11\nposition=1\n[grid]\nbounds=-2 3 5 7\n[show]\ngrid=yes\n[tool.pencil]\nfreehand_algorithm=1\n[tool.pencil.brush]\ntype=1\nsize=7\n[RecentFiles]\nFilename00={}",
            sprite.display(),
        );
        std::fs::write(legacy.join("libresprite.ini"), ini).unwrap();
        let sidecar = sprite
            .to_string_lossy()
            .replace([' ', '/', '\\', ':', '.'], "-");
        std::fs::write(
            legacy.join("files").join(format!("{sidecar}.ini")),
            "[grid]\nsnap=true\n[tiled]\nmode=2\n[show]\npixel_grid=true",
        )
        .unwrap();
        let profile = crate::profile::Profile::load_at(profile, &legacy).unwrap();
        let imported = RecentFiles::load(&profile.path).unwrap();
        assert_eq!(imported.paths().len(), 1);
        assert!(same_path(&imported.paths()[0], &sprite));
        let mut editor = Editor::with_profile(
            vec![sprite.clone()],
            None,
            None,
            Some(profile),
            String::new(),
        );
        assert_eq!(editor.recent.paths().len(), 1);
        assert!(same_path(&editor.recent.paths()[0], &sprite));
        let view = &editor.view().view;
        assert_eq!(view.grid, GridSettings::new(-2, 3, 5, 7));
        assert!(view.show_grid && view.show_pixel_grid && view.snap_to_grid);
        assert_eq!(view.tiled, TiledAxis::Y);
        assert!(editor.onion.enabled && editor.onion.front);
        assert!(
            editor
                .onion
                .frames(0, 4)
                .any(|(frame, opacity)| frame == 3 && opacity == 68)
        );
        let tool = editor
            .tools
            .iter_mut()
            .find(|tool| tool.id() == "pencil")
            .unwrap();
        let settings = tool.settings();
        let brush = settings.brush.unwrap();
        assert_eq!(brush.size(), 7);
        assert_eq!(brush.kind(), pixelee_core::BrushType::Square);
        assert_eq!(
            *settings.freehand.unwrap(),
            pixelee_core::FreehandAlgorithm::PixelPerfect
        );
        assert_eq!(
            editor.new_sprite_defaults().sprite().unwrap().depth,
            Depth::Grayscale
        );
        assert!(!editor.doc().dirty());
    }

    fn key_input(key: Key, modifiers: egui::Modifiers) -> egui::RawInput {
        egui::RawInput {
            events: vec![
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
            ],
            ..Default::default()
        }
    }

    fn version_list(path: &Path) -> Vec<pixelee_versions::VersionEntry> {
        pixelee_editor::commands::versions::document_versions(Some(path))
            .unwrap()
            .list()
            .unwrap()
    }

    /// An editor on a saved sprite with one version per note.
    fn versioned_editor(dir: &Path, notes: &[&str]) -> (PathBuf, Editor) {
        let path = dir.join("sprite.ase");
        write_sprite_file(&path);
        let mut editor = test_editor(vec![path.clone()]);
        let doc_id = editor.view().doc_id;
        for note in notes {
            let params =
                pixelee_editor::commands::versions::SaveVersionParams::new(Some(note), None, None);
            editor.finish_save_version(doc_id, &params);
        }
        (path, editor)
    }

    fn open_history(
        editor: &mut Editor,
    ) -> crate::dialogs::versions::VersionHistory<pixelee_versions::FsStorage> {
        editor.dispatch(Command::VersionHistory, None);
        editor.version_history.take().unwrap()
    }

    /// An editor on a saved sprite, recording into `<dir>/usage` with a manual clock.
    fn recording_editor(
        dir: &Path,
        prefs: pixelee_recorder::RecorderPrefs,
        blocked: bool,
    ) -> (Editor, pixelee_recorder::ManualClock) {
        let path = dir.join("sprite.ase");
        write_sprite_file(&path);
        let mut editor = test_editor(vec![path]);
        let (recorder, clock) =
            crate::recorder::tests::recorder(&dir.join("usage"), prefs, blocked);
        editor.recorder = Some(recorder);
        editor.open_folder = |_| Ok(());
        (editor, clock)
    }

    fn recorded_lines(editor: &Editor) -> Vec<serde_json::Value> {
        crate::recorder::tests::lines(editor.recorder.as_ref().unwrap())
    }

    /// One frame as the desktop loop runs it, with a white screen read back for screenshots.
    fn recorded_frame(
        editor: &mut Editor,
        ctx: &egui::Context,
        clock: &pixelee_recorder::ManualClock,
        events: Vec<egui::Event>,
    ) {
        use pixelee_recorder::Clock as _;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
            time: Some(clock.now_ms() as f64 / 1000.0),
            events,
            ..Default::default()
        };
        editor.record_input(ctx, &raw.events, 1.0);
        let mut out = ctx.run_ui(raw, |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        editor.keep_frame_output(&mut out.platform_output);
        let reason = editor
            .recorder
            .as_mut()
            .and_then(|recorder| recorder.shot_due());
        if reason.is_some() || editor.screenshot_wanted {
            let screen = egui::ColorImage::new([4, 3], vec![egui::Color32::WHITE; 12]);
            editor.keep_screen(reason, &screen);
        }
    }

    #[test]
    fn toggle_session_recorder_command() {
        let spec = |command| {
            COMMANDS
                .iter()
                .find(|spec| spec.command == command)
                .unwrap()
        };
        let help: Vec<_> = COMMANDS
            .iter()
            .filter(|spec| spec.group == Group::Help)
            .map(|spec| (spec.label, spec.legacy_id, spec.toolbar))
            .collect();
        assert_eq!(
            help,
            [
                ("Record Session", "ToggleSessionRecorder", false),
                ("Mark a Problem…", "MarkProblem", false),
                (
                    "Open Session Recordings Folder",
                    "OpenRecordingsFolder",
                    false
                ),
            ]
        );
        assert_eq!(Group::ALL.last(), Some(&Group::Help));
        assert_eq!(Group::Help.label(), "Help");
        let primary = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        assert_eq!(
            crate::prefs::shortcut_labels(
                spec(Command::MarkProblem),
                &crate::prefs::Bindings::default(),
                false
            ),
            [format!("{primary}+Alt+M")]
        );
        let plain = test_editor(Vec::new());
        for command in [
            Command::ToggleSessionRecorder,
            Command::MarkProblem,
            Command::OpenRecordingsFolder,
        ] {
            assert!(!plain.command_available(command));
        }
        assert!(!plain.command_checked(Command::ToggleSessionRecorder));

        let dir = tempfile::tempdir().unwrap();
        let (mut editor, clock) = recording_editor(dir.path(), Default::default(), false);
        let profile = crate::profile::Profile::load_at(
            dir.path().join("profile"),
            &dir.path().join("legacy"),
        )
        .unwrap();
        editor.profile = Some(profile);
        assert!(editor.command_available(Command::ToggleSessionRecorder));
        editor.home_open = true;
        assert!(editor.command_available(Command::MarkProblem));
        editor.home_open = false;
        assert!(editor.command_checked(Command::ToggleSessionRecorder));
        let saved = |dir: &Path| {
            let text = fs::read_to_string(dir.join("profile").join("settings.json")).unwrap();
            serde_json::from_str::<serde_json::Value>(&text).unwrap()["session_recorder"].clone()
        };
        editor.dispatch(Command::ToggleSessionRecorder, None);
        assert_eq!(editor.status, crate::recorder::RECORDING_OFF);
        assert!(!editor.command_checked(Command::ToggleSessionRecorder));
        assert_eq!(saved(dir.path())["enabled"], false);
        let lines = recorded_lines(&editor);
        let types = crate::recorder::tests::types(&lines);
        assert_eq!(types, ["session_start", "command", "recorder_off"]);
        assert_eq!(lines[1]["id"], "ToggleSessionRecorder");
        assert_eq!(lines[1]["name"], "Record Session");
        editor.dispatch(Command::ToggleSessionRecorder, None);
        assert_eq!(editor.status, crate::recorder::RECORDING_ON);
        assert_eq!(saved(dir.path())["enabled"], true);
        assert_eq!(
            crate::recorder::tests::types(&recorded_lines(&editor))
                .last()
                .unwrap(),
            "recorder_on"
        );
        // Every command asks for a screenshot when it finishes.
        clock.advance(1_000);
        editor.recorder.as_mut().unwrap().shot_due();
        editor.dispatch(Command::AddFrame, None);
        clock.advance(1_000);
        assert_eq!(
            editor.recorder.as_mut().unwrap().shot_due(),
            Some(pixelee_recorder::ShotReason::Command)
        );
        // A profile that cannot be written still toggles.
        fs::remove_dir_all(dir.path().join("profile")).unwrap();
        editor.dispatch(Command::ToggleSessionRecorder, None);
        assert!(editor.status.starts_with(crate::recorder::RECORDING_OFF));
        assert!(
            editor
                .status
                .contains("Could not save the recorder preference.")
        );
        assert!(!editor.command_checked(Command::ToggleSessionRecorder));
    }

    #[test]
    fn mark_problem_writes_note_and_screenshot() {
        let dir = tempfile::tempdir().unwrap();
        let (mut editor, clock) = recording_editor(dir.path(), Default::default(), false);
        let ctx = egui::Context::default();
        editor.dispatch(Command::MarkProblem, None);
        let dialog = editor.problem_dialog.as_mut().unwrap();
        assert_eq!(dialog.text(), "");
        dialog.set_text(&"x".repeat(600));
        assert_eq!(dialog.text().chars().count(), crate::recorder::NOTE_LIMIT);
        dialog.set_text("the fill leaked");
        ctx.run_ui(egui::RawInput::default(), |_| {
            editor.show_problem_dialog(&ctx)
        })
        .textures_delta
        .clear();
        assert!(editor.problem_dialog.is_some());
        ctx.run_ui(key_input(Key::Enter, egui::Modifiers::NONE), |_| {
            editor.show_problem_dialog(&ctx)
        })
        .textures_delta
        .clear();
        assert!(editor.problem_dialog.is_none());
        assert_eq!(editor.status, crate::recorder::PROBLEM_MARKED);
        let lines = recorded_lines(&editor);
        let note = lines.iter().find(|line| line["type"] == "note").unwrap();
        assert_eq!(note["text"], "the fill leaked");
        assert_eq!(note["context"]["frame"], 1);
        assert_eq!(note["context"]["size"], serde_json::json!([4, 4]));
        assert!(
            note["context"]["file"]
                .as_str()
                .unwrap()
                .ends_with("sprite.ase")
        );
        assert_eq!(
            note["context"]["tool"].as_str(),
            Some(editor.tools[editor.tool].id())
        );
        clock.advance(150);
        assert_eq!(
            editor.recorder.as_mut().unwrap().shot_due(),
            Some(pixelee_recorder::ShotReason::Note)
        );

        // Cancel writes nothing.
        editor.dispatch(Command::MarkProblem, None);
        ctx.run_ui(key_input(Key::Escape, egui::Modifiers::NONE), |_| {
            editor.show_problem_dialog(&ctx)
        })
        .textures_delta
        .clear();
        assert!(editor.problem_dialog.is_none());
        let notes = recorded_lines(&editor)
            .iter()
            .filter(|line| line["type"] == "note")
            .count();
        assert_eq!(notes, 1);
    }

    #[test]
    fn mark_problem_off_and_blocked_messages() {
        let dir = tempfile::tempdir().unwrap();
        let off = pixelee_recorder::RecorderPrefs {
            enabled: false,
            ..Default::default()
        };
        let (mut editor, _) = recording_editor(dir.path(), off, false);
        editor.dispatch(Command::MarkProblem, None);
        assert!(editor.problem_dialog.is_none());
        assert_eq!(editor.status, crate::recorder::RECORDING_IS_OFF);

        let blocked_dir = tempfile::tempdir().unwrap();
        let (mut blocked, _) = recording_editor(blocked_dir.path(), Default::default(), true);
        blocked.dispatch(Command::MarkProblem, None);
        assert!(blocked.problem_dialog.is_some());
        blocked.problem_dialog = None;
        blocked.save_problem("note");
        assert_eq!(blocked.status, crate::recorder::NOTE_FAILED);
        assert!(!blocked_dir.path().join("usage").exists());

        let mut none = test_editor(Vec::new());
        none.status.clear();
        none.dispatch(Command::MarkProblem, None);
        none.save_problem("note");
        none.dispatch(Command::ToggleSessionRecorder, None);
        none.dispatch(Command::OpenRecordingsFolder, None);
        assert!(none.problem_dialog.is_none());
        assert!(none.status.is_empty());
    }

    static OPENED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

    #[test]
    fn open_recordings_folder_creates_it() {
        let dir = tempfile::tempdir().unwrap();
        let (mut editor, _) = recording_editor(dir.path(), Default::default(), false);
        editor.open_folder = |folder| {
            OPENED.lock().unwrap().push(folder.to_owned());
            Ok(())
        };
        let root = dir.path().join("usage");
        assert!(!root.exists());
        editor.status.clear();
        editor.dispatch(Command::OpenRecordingsFolder, None);
        assert!(root.is_dir());
        assert!(OPENED.lock().unwrap().contains(&root));
        assert!(editor.status.is_empty());
        editor.open_folder = |_| Err("no file manager".into());
        editor.dispatch(Command::OpenRecordingsFolder, None);
        assert_eq!(
            editor.status,
            format!("Could not open {}. no file manager", root.display())
        );
        fs::remove_dir_all(&root).unwrap();
        fs::write(&root, b"a file").unwrap();
        editor.open_folder = |_| Ok(());
        editor.status.clear();
        editor.dispatch(Command::OpenRecordingsFolder, None);
        assert!(editor.status.starts_with("Could not open "));
    }

    struct WatchingHook(std::sync::Arc<std::sync::Mutex<Option<PathBuf>>>);

    impl crate::FrameHook for WatchingHook {
        fn frame(&mut self, _: &mut dyn crate::UiHost) -> Option<std::time::Duration> {
            None
        }
    }

    impl Drop for WatchingHook {
        fn drop(&mut self) {
            let dir = self.0.lock().unwrap().clone().unwrap();
            let text = fs::read_to_string(dir.join(pixelee_recorder::EVENTS_FILE)).unwrap();
            assert!(text.trim_end().ends_with(r#""type":"session_end"}"#));
            *self.0.lock().unwrap() = None;
        }
    }

    #[test]
    fn recorder_and_test_server_start_stop_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sprite.ase");
        write_sprite_file(&path);
        let mut editor = test_editor(vec![path]);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
        editor.attach(
            Some(Box::new(WatchingHook(seen.clone()))),
            Some(dir.path().join("usage")),
            Some((10, 20, 1.5)),
        );
        assert!(editor.frame_hook.is_some());
        let recorder = editor.recorder.as_mut().unwrap();
        assert_eq!(recorder.root(), dir.path().join("usage"));
        assert_eq!(
            recorder.active(),
            !pixelee_recorder::blocked_by_env(),
            "the gate follows the environment"
        );
        if !recorder.active() {
            return;
        }
        recorder.toggle();
        recorder.toggle();
        *seen.lock().unwrap() = recorder.session_dir().map(Path::to_owned);
        let start = &crate::recorder::tests::lines(recorder)[0];
        assert_eq!(start["screen"], serde_json::json!([10, 20, 1.5]));
        editor.stop_recorder();
        drop(editor);
        assert!(
            seen.lock().unwrap().is_none(),
            "the hook was dropped after the recorder stopped"
        );

        let mut none = test_editor(Vec::new());
        none.attach(None, None, None);
        assert!(none.recorder.is_none() && none.frame_hook.is_none());
        none.stop_recorder();
    }

    #[test]
    fn recorder_end_to_end_session() {
        let dir = tempfile::tempdir().unwrap();
        let (mut editor, clock) = recording_editor(dir.path(), Default::default(), false);
        editor.tool = editor
            .tools
            .iter()
            .position(|tool| tool.id() == "pencil")
            .unwrap();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            recorded_frame(&mut editor, &ctx, &clock, Vec::new());
        }
        let center = editor.canvas_input_area.unwrap().0.center();
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        recorded_frame(
            &mut editor,
            &ctx,
            &clock,
            vec![egui::Event::PointerMoved(center), button(center, true)],
        );
        let moved = center + Vec2::new(8.0, 0.0);
        clock.advance(70);
        recorded_frame(
            &mut editor,
            &ctx,
            &clock,
            vec![egui::Event::PointerMoved(moved)],
        );
        clock.advance(70);
        recorded_frame(&mut editor, &ctx, &clock, vec![button(moved, false)]);
        clock.advance(600);
        recorded_frame(&mut editor, &ctx, &clock, Vec::new());
        recorded_frame(
            &mut editor,
            &ctx,
            &clock,
            vec![egui::Event::Key {
                key: Key::F12,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        clock.advance(600);
        recorded_frame(&mut editor, &ctx, &clock, Vec::new());
        recorded_frame(
            &mut editor,
            &ctx,
            &clock,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: Vec2::new(0.0, 1.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
            }],
        );
        clock.advance(600);
        recorded_frame(&mut editor, &ctx, &clock, Vec::new());
        editor.dispatch(Command::AddFrame, None);
        clock.advance(600);
        recorded_frame(&mut editor, &ctx, &clock, Vec::new());
        editor.dispatch(Command::MarkProblem, None);
        editor
            .problem_dialog
            .as_mut()
            .unwrap()
            .set_text("the stroke looks shifted");
        recorded_frame(
            &mut editor,
            &ctx,
            &clock,
            vec![egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(editor.problem_dialog.is_none());
        clock.advance(600);
        recorded_frame(&mut editor, &ctx, &clock, Vec::new());
        editor.dispatch(Command::ToggleSessionRecorder, None);
        recorded_frame(
            &mut editor,
            &ctx,
            &clock,
            vec![button(center, true), button(center, false)],
        );
        editor.dispatch(Command::AddFrame, None);
        clock.advance(600);
        recorded_frame(&mut editor, &ctx, &clock, Vec::new());
        editor.stop_recorder();

        let lines = recorded_lines(&editor);
        let types = crate::recorder::tests::types(&lines);
        let mut expected = [
            "session_start",
            "tool",
            "site",
            "mouse_down",
            "drag",
            "mouse_up",
            "edit",
            "shot",
            "key",
            "shot",
            "wheel",
            "shot",
            "command",
            "edit",
            "view",
            "command",
            "key",
            "note",
            "shot",
            "command",
            "recorder_off",
            "session_end",
        ]
        .into_iter()
        .peekable();
        for kind in &types {
            if expected.peek() == Some(&kind.as_str()) {
                expected.next();
            }
        }
        assert_eq!(expected.next(), None, "events out of order: {types:?}");
        let off = types
            .iter()
            .position(|kind| kind == "recorder_off")
            .unwrap();
        assert_eq!(&types[off + 1..], ["session_end"]);
        let down = &lines[types.iter().position(|kind| kind == "mouse_down").unwrap()];
        assert_eq!(down["editor"]["sprite"], serde_json::json!([2, 2]));
        assert!(
            down["widget"]
                .as_str()
                .is_some_and(|path| path.starts_with("Window"))
        );
        assert_eq!(down["editor"]["active"], true);
        let command = lines.iter().find(|line| line["type"] == "command").unwrap();
        assert_eq!(command["id"], "NewFrame");
        let edits: Vec<_> = lines
            .iter()
            .filter(|line| line["type"] == "edit")
            .map(|line| line["label"].as_str().unwrap())
            .collect();
        assert_eq!(edits.last(), Some(&"New Frame"));
        let session = editor
            .recorder
            .as_ref()
            .unwrap()
            .session_dir()
            .unwrap()
            .to_owned();
        for shot in lines.iter().filter(|line| line["type"] == "shot") {
            let png = fs::read(session.join(shot["file"].as_str().unwrap())).unwrap();
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
            assert_eq!(shot["size"], serde_json::json!([4, 3]));
        }
    }

    #[test]
    fn version_menu_items_and_shortcut() {
        let spec = |command| {
            COMMANDS
                .iter()
                .find(|spec| spec.command == command)
                .unwrap()
        };
        let save = spec(Command::SaveVersion);
        let history = spec(Command::VersionHistory);
        assert_eq!(
            (save.label, save.legacy_id, save.group, save.toolbar),
            ("Save Version…", "SaveVersion", Group::File, false)
        );
        assert_eq!(
            (
                history.label,
                history.legacy_id,
                history.group,
                history.toolbar
            ),
            ("Version History…", "VersionHistory", Group::File, false)
        );
        let primary = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        let empty = crate::prefs::Bindings::default();
        assert_eq!(
            crate::prefs::shortcut_labels(save, &empty, false),
            [format!("{primary}+Alt+S")]
        );
        assert!(crate::prefs::shortcut_labels(history, &empty, false).is_empty());

        let mut untitled = test_editor(Vec::new());
        untitled.dispatch(Command::New, None);
        if let Some(draft) = untitled.new_sprite.take() {
            untitled.create_sprite(draft);
        }
        assert!(untitled.command_available(Command::VersionHistory));
        untitled.dispatch(Command::VersionHistory, None);
        assert!(untitled.version_history.is_none());
        assert_eq!(
            untitled.status,
            pixelee_editor::commands::versions::SAVE_FIRST
        );

        let dir = tempfile::tempdir().unwrap();
        let (_, mut editor) = versioned_editor(dir.path(), &[]);
        let ctx = egui::Context::default();
        let mac = cfg!(target_os = "macos");
        let mods = egui::Modifiers {
            alt: true,
            ctrl: !mac,
            shift: false,
            mac_cmd: mac,
            command: true,
        };
        ctx.run_ui(key_input(Key::S, mods), |_| editor.shortcuts(&ctx, None))
            .textures_delta
            .clear();
        let dialog = editor.save_version_dialog.as_ref().unwrap();
        assert_eq!(dialog.doc_id, editor.view().doc_id);
        assert_eq!(dialog.text(), "");
        assert!(!editor.doc().dirty());
    }

    #[test]
    fn save_version_dialog_saves_on_enter_and_cancels_on_escape() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut editor) = versioned_editor(dir.path(), &[]);
        let ctx = egui::Context::default();
        editor.dispatch(Command::SaveVersion, None);
        editor
            .save_version_dialog
            .as_mut()
            .unwrap()
            .set_text("first pass");
        ctx.run_ui(egui::RawInput::default(), |_| {
            editor.show_save_version(&ctx)
        })
        .textures_delta
        .clear();
        assert!(editor.save_version_dialog.is_some());
        ctx.run_ui(key_input(Key::Enter, egui::Modifiers::NONE), |_| {
            editor.show_save_version(&ctx)
        })
        .textures_delta
        .clear();
        assert!(editor.save_version_dialog.is_none());
        assert_eq!(editor.status, "Version #0001 saved");
        let list = version_list(&path);
        assert_eq!(
            list.iter()
                .map(|entry| (entry.note.as_str(), entry.author.as_str()))
                .collect::<Vec<_>>(),
            [("first pass", "user")]
        );
        assert_eq!(
            &list[0].created[..4],
            &format!("{}", crate::dialogs::versions::now_stamp().year)
        );

        editor.status.clear();
        editor.dispatch(Command::SaveVersion, None);
        ctx.run_ui(key_input(Key::Escape, egui::Modifiers::NONE), |_| {
            editor.show_save_version(&ctx)
        })
        .textures_delta
        .clear();
        assert!(editor.save_version_dialog.is_none());
        assert_eq!(version_list(&path).len(), 1);
        assert!(editor.status.is_empty());

        // A document whose versions cannot be written reports the failure.
        let doc_id = editor.view().doc_id;
        let folder = pixelee_versions::versions_dir(&path);
        fs::remove_dir_all(&folder).unwrap();
        fs::write(&folder, b"not a folder").unwrap();
        editor.finish_save_version(doc_id, &Default::default());
        assert_eq!(
            editor.status,
            pixelee_editor::commands::versions::SAVE_FAILED
        );
        editor.finish_save_version(usize::MAX, &Default::default());
        assert_eq!(
            editor.status,
            pixelee_editor::commands::versions::SAVE_FAILED
        );
    }

    #[test]
    fn version_history_restore_confirms() {
        use crate::dialogs::versions::HistoryAction;
        let dir = tempfile::tempdir().unwrap();
        let (path, mut editor) = versioned_editor(dir.path(), &["one frame"]);
        editor.dispatch(Command::AddFrame, None);
        assert_eq!(editor.doc().editor.sprite().frames().len(), 2);
        let mut history = open_history(&mut editor);
        assert_eq!(history.selected_id(), Some(1));
        history.ask_restore();
        assert_eq!(history.answer(false), None);
        assert_eq!(version_list(&path).len(), 1);
        history.ask_restore();
        let action = history.answer(true).unwrap();
        assert_eq!(action, HistoryAction::Restore(1));
        assert!(editor.apply_history_action(&mut history, action));
        assert_eq!(editor.status, "Restored v0001 (backup v0002 created)");
        assert_eq!(editor.doc().editor.sprite().frames().len(), 1);
        assert!(editor.doc().dirty());
        editor.dispatch(Command::Undo, None);
        assert_eq!(editor.doc().editor.sprite().frames().len(), 2);

        // A missing snapshot keeps the window open and reports the failure.
        history.reload(&editor.doc().editor).unwrap();
        let entry = history.entries()[0].clone();
        fs::remove_file(pixelee_versions::versions_dir(&path).join(&entry.file)).unwrap();
        assert!(!editor.apply_history_action(&mut history, HistoryAction::Restore(1)));
        assert_eq!(
            editor.status,
            pixelee_editor::commands::versions::RESTORE_FAILED
        );
        assert!(!editor.apply_history_action(&mut history, HistoryAction::Restore(0)));
        assert!(editor.apply_history_action(&mut history, HistoryAction::Close));
    }

    #[test]
    fn version_history_delete_confirms() {
        use crate::dialogs::versions::HistoryAction;
        let dir = tempfile::tempdir().unwrap();
        let (path, mut editor) = versioned_editor(dir.path(), &["a", "b"]);
        let mut history = open_history(&mut editor);
        history.ask_delete();
        assert_eq!(history.answer(false), None);
        assert_eq!(history.entries().len(), 2);
        history.ask_delete();
        let action = history.answer(true).unwrap();
        assert!(!editor.apply_history_action(&mut history, action));
        assert_eq!(history.labels().len(), 1);
        assert_eq!(history.selected_id(), Some(1));
        assert_eq!(version_list(&path).len(), 1);
        assert_eq!(history.error(), None);
        assert!(!editor.apply_history_action(&mut history, HistoryAction::Delete(9)));
        assert!(
            history
                .error()
                .unwrap()
                .starts_with("Could not delete version #0009.")
        );
        assert!(!editor.apply_history_action(&mut history, HistoryAction::Delete(1)));
        assert_eq!(history.error(), None);
        assert!(history.entries().is_empty());
    }

    #[test]
    fn version_history_open_copy_and_close() {
        use crate::dialogs::versions::HistoryAction;
        let dir = tempfile::tempdir().unwrap();
        let (path, mut editor) = versioned_editor(dir.path(), &["a"]);
        let original = editor.view().doc_id;
        let mut history = open_history(&mut editor);
        let action = history.open_copy().unwrap();
        assert!(editor.apply_history_action(&mut history, action));
        assert_eq!(editor.views.len(), 2);
        assert_ne!(editor.view().doc_id, original);
        assert_eq!(
            editor.doc().path.as_deref(),
            Some(dir.path().join("sprite (v0001).ase").as_path())
        );
        assert!(editor.doc().dirty());
        assert!(!editor.apply_history_action(&mut history, HistoryAction::OpenCopy(0)));
        assert!(!editor.apply_history_action(&mut history, HistoryAction::OpenCopy(5)));
        assert_eq!(
            editor.status,
            pixelee_editor::commands::versions::OPEN_COPY_FAILED
        );
        assert_eq!(history.path(), path.as_path());

        // The window draws, and Close and Escape close it.
        editor.activate(0);
        let ctx = egui::Context::default();
        for input in [
            egui::RawInput::default(),
            key_input(Key::Escape, egui::Modifiers::NONE),
        ] {
            if editor.version_history.is_none() {
                editor.dispatch(Command::VersionHistory, None);
            }
            ctx.run_ui(input, |_| editor.show_version_history(&ctx))
                .textures_delta
                .clear();
        }
        assert!(editor.version_history.is_none());
        editor.dispatch(Command::VersionHistory, None);
        editor.version_history.as_mut().unwrap().ask_delete();
        ctx.run_ui(key_input(Key::Escape, egui::Modifiers::NONE), |_| {
            editor.show_version_history(&ctx)
        })
        .textures_delta
        .clear();
        let history = editor.version_history.as_ref().unwrap();
        assert_eq!(history.confirm(), None);
        assert_eq!(history.entries().len(), 1);
    }

    #[test]
    fn mixed_drops_keep_valid_documents_and_reopen_the_same_dirty_tab() {
        let dir = tempfile::tempdir().unwrap();
        let sprite = dir.path().join("sprite.ase");
        let bad = dir.path().join("unsupported.txt");
        write_sprite_file(&sprite);
        let mut editor = test_editor(Vec::new());
        editor.open_paths([bad, sprite.clone()]);
        assert!(editor.status.contains("unsupported.txt"));
        assert_eq!(editor.recent.paths().len(), 1);
        assert!(same_path(&editor.recent.paths()[0], &sprite));
        editor.dispatch(Command::AddFrame, None);
        assert!(editor.doc().dirty());
        let tabs = editor.views.len();
        editor.open(fs::canonicalize(&sprite).unwrap());
        assert_eq!(editor.views.len(), tabs);
        assert!(editor.doc().dirty());
        assert_eq!(editor.doc().editor.sprite().frames().len(), 2);
    }

    #[test]
    fn close_all_saves_the_prompted_document_and_cancel_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.ase");
        let second = dir.path().join("second.ase");
        write_sprite_file(&first);
        write_sprite_file(&second);
        let mut editor = test_editor(vec![first.clone(), second.clone()]);
        let first_id = editor.views[0].doc_id;
        let second_id = editor.views[1].doc_id;
        editor.activate(0);
        editor.dispatch(Command::AddFrame, None);
        editor.activate(1);
        editor.dispatch(Command::AddFrame, None);
        editor.dispatch(Command::CloseAll, None);
        assert_eq!(editor.pending_close_document(), Some(first_id));
        assert_eq!(editor.views[editor.active_view].doc_id, second_id);
        editor.resolve_close(CloseDecision::Save, None);
        assert_eq!(Project::open(&first).unwrap().sprite.frames().len(), 2);
        assert_eq!(editor.pending_close_document(), Some(second_id));
        editor.resolve_close(CloseDecision::Cancel, None);
        assert_eq!(editor.views.len(), 2);
        assert!(editor.doc().dirty());
        assert_eq!(Project::open(&second).unwrap().sprite.frames().len(), 1);
        editor.dispatch(Command::CloseAll, None);
        editor.resolve_close(CloseDecision::Discard, None);
        assert!(editor.pending_close_document().is_none());
        assert!(editor.home_open);
        assert!(editor.doc().path.is_none());
    }

    #[test]
    fn failed_save_during_quit_keeps_the_prompt_and_document() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sprite.ase");
        write_sprite_file(&path);
        let mut editor = test_editor(vec![path.clone()]);
        editor.dispatch(Command::AddFrame, None);
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        editor.request_close_documents(true);
        let target = editor.pending_close_document();
        editor.resolve_close(CloseDecision::Save, None);
        assert_eq!(editor.pending_close_document(), target);
        assert!(editor.doc().dirty());
        assert!(!editor.should_close);
        assert!(editor.status.contains("Could not save"));
        editor.resolve_close(CloseDecision::Discard, None);
        assert!(editor.should_close);
    }

    #[test]
    fn save_copy_keeps_the_original_path_and_dirty_edit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sprite.ase");
        let copy = dir.path().join("copy.ase");
        write_sprite_file(&path);
        let mut editor = test_editor(vec![path.clone()]);
        editor.dispatch(Command::AddFrame, None);
        assert!(!editor.save_copy_to(&path));
        assert_eq!(Project::open(&path).unwrap().sprite.frames().len(), 1);
        assert!(editor.save_copy_to(&copy));
        assert_eq!(Project::open(&copy).unwrap().sprite.frames().len(), 2);
        assert_eq!(editor.doc().path.as_deref(), Some(path.as_path()));
        assert!(editor.doc().dirty());
    }

    #[test]
    fn repeat_export_renders_current_pixels_to_the_same_document_destination() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sprite.ase");
        let export = dir.path().join("repeated.png");
        write_sprite_file(&path);
        let mut editor = test_editor(vec![path]);
        editor.export_frame_to(export.clone());
        editor.colors.set_foreground([210, 20, 10, 255]);
        editor.draw_to((1, 1));
        editor.finish_gesture();
        editor.dispatch(Command::RepeatLastExport, None);
        let output = Project::open(&export)
            .unwrap()
            .sprite
            .render(0, None, false)
            .unwrap();
        assert_eq!(output.pixel(1, 1).unwrap(), &[210, 20, 10, 255]);
        assert!(editor.doc().dirty());
        let source_tab = editor.active_view;
        let original = fs::read(&export).unwrap();
        editor.open(export.clone());
        editor.activate(source_tab);
        editor.colors.set_foreground([40, 50, 255, 255]);
        editor.draw_to((1, 1));
        editor.finish_gesture();
        editor.dispatch(Command::RepeatLastExport, None);
        assert_eq!(fs::read(&export).unwrap(), original);
        assert!(editor.status.contains("not open"));
        editor.new_document();
        assert!(editor.doc().last_export.is_none());
        assert!(!editor.command_available(Command::OpenWithApp));
        assert!(!editor.command_available(Command::OpenInFolder));
    }

    #[test]
    fn export_destination_accepts_absolute_and_document_relative_paths() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.ase");
        let nested = dir.path().join("animation").join("walk.gif");
        assert_eq!(
            export_destination("animation/walk", Some(&source), "gif"),
            Ok(nested.clone())
        );
        assert_eq!(
            export_destination(nested.to_str().unwrap(), None, "webp"),
            Ok(nested.with_extension("webp"))
        );
        assert!(export_destination("walk", None, "gif").is_err());
        assert!(export_destination("..", Some(&source), "gif").is_err());
    }

    #[test]
    fn registered_slice_tool_creates_metadata_without_painting() {
        let mut editor = test_editor(Vec::new());
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: Key::J,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            },
            |_| editor.shortcuts(&ctx, None),
        );
        output.textures_delta.clear();
        assert_eq!(editor.tools[editor.tool].id(), "slice");
        editor.draw_to((1, 1));
        editor.draw_to((3, 2));
        assert!(editor.doc().editor.sprite().slices().is_empty());
        editor.finish_gesture();
        let sprite = editor.doc().editor.sprite();
        assert_eq!(
            sprite.slices()[0].keys()[0].bounds(),
            pixelee_core::SliceBounds::new(1, 1, 3, 2)
        );
        assert!(
            sprite
                .render(0, None, false)
                .unwrap()
                .bounds_where(|pixel| pixel[3] > 0)
                .is_none()
        );
        editor.dispatch(Command::Undo, None);
        assert!(editor.doc().editor.sprite().slices().is_empty());
    }

    #[test]
    fn slice_clipboard_and_delete_route_through_the_edit_menu() {
        let mut editor = test_editor(Vec::new());
        editor.tool = editor
            .tools
            .iter()
            .position(|tool| tool.id() == "slice")
            .unwrap();
        editor.draw_to((1, 1));
        editor.draw_to((3, 3));
        editor.finish_gesture();
        editor.dispatch(Command::Copy, None);
        editor.dispatch(Command::Paste, None);
        assert_eq!(editor.doc().editor.selected_slices(), &[1]);
        let slices = editor.doc().editor.sprite().slices();
        assert_eq!(slices[1].name(), "Slice 2");
        assert_eq!(slices[0].keys(), slices[1].keys());
        editor.dispatch(Command::DeleteSlices, None);
        assert_eq!(editor.doc().editor.sprite().slices().len(), 1);
        editor.dispatch(Command::Undo, None);
        assert_eq!(editor.doc().editor.sprite().slices().len(), 2);
        editor.dispatch(Command::Undo, None);
        assert_eq!(editor.doc().editor.sprite().slices().len(), 1);
        editor.new_document();
        editor.dispatch(Command::Paste, None);
        assert_eq!(editor.doc().editor.sprite().slices()[0].name(), "Slice");
    }

    #[test]
    fn tileset_panel_routes_brush_clipboard_and_png_export() {
        use crate::tileset::Action;
        use pixelee_core::{Layer, TileEntry, Tileset, UserData};
        use pixelee_editor::{TilePixelMode, TilemapMode};

        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.ase");
        let dest = dir.path().join("destination.ase");
        let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
        sprite.append_frame(100).unwrap();
        let mut tileset = Tileset::new(0, "Tiles", 2, 2, Depth::Rgba).unwrap();
        let mut image = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
        image.set_pixel(0, 0, &[240, 20, 40, 255]);
        image.set_pixel(1, 1, &[10, 170, 200, 255]);
        tileset.push_tile(image).unwrap();
        tileset
            .set_tile_user_data(1, UserData::with_text("Copy me"))
            .unwrap();
        let index = sprite.add_tileset(tileset).unwrap();
        sprite
            .add_layer(Layer::tilemap("Layer", index as u32), 0)
            .unwrap();
        let project = Project::new(sprite);
        project.save(&source).unwrap();
        project.save(&dest).unwrap();

        let mut editor = test_editor(vec![source.clone(), dest.clone()]);
        let entry = TileEntry::new(1, false, false, false);
        editor.apply_tileset_action(Action::Pick(entry, true), None);
        assert_eq!(editor.doc().editor.background_tile(), entry);
        assert_eq!(editor.doc().editor.tilemap_mode(), TilemapMode::Tiles);
        editor.apply_tileset_action(Action::Mode(TilemapMode::Pixels), None);
        editor.apply_tileset_action(Action::Pixels(TilePixelMode::Stack), None);
        assert_eq!(editor.doc().editor.tile_pixel_mode(), TilePixelMode::Stack);

        // The native Aseprite export of this pixel pattern is 4x2, with the empty slot first.
        let png = dir.path().join("tiles.png");
        editor.export_tileset_to(png.clone());
        let exported = Project::open(&png)
            .unwrap()
            .sprite
            .render(0, None, false)
            .unwrap();
        assert_eq!((exported.width(), exported.height()), (4, 2));
        assert_eq!(exported.pixel(2, 0).unwrap(), &[240, 20, 40, 255]);
        assert_eq!(exported.pixel(3, 1).unwrap(), &[10, 170, 200, 255]);
        assert_eq!(exported.pixel(0, 0).unwrap(), &[0; 4]);
        assert!(!editor.doc().editor.session().dirty());

        editor.apply_tileset_action(Action::Pick(entry, false), None);
        editor.apply_tileset_action(Action::Copy(vec![1]), None);
        let current = editor.active_view;
        let other = if current == 0 { 1 } else { 0 };
        editor.activate(other);
        editor.apply_tileset_action(Action::Paste, None);
        let (_, tileset) = editor.doc().editor.active_tileset().unwrap();
        assert_eq!(tileset.tiles().len(), 3);
        assert_eq!(tileset.tiles()[2], tileset.tiles()[1]);
        assert_eq!(editor.doc().editor.foreground_tile().id(), 2);
        editor.dispatch(Command::Undo, None);
        assert_eq!(
            editor
                .doc()
                .editor
                .active_tileset()
                .unwrap()
                .1
                .tiles()
                .len(),
            2
        );
        editor.activate(current);
        assert_eq!(
            editor
                .doc()
                .editor
                .active_tileset()
                .unwrap()
                .1
                .tiles()
                .len(),
            2
        );
    }

    #[test]
    fn tileset_panel_multi_tile_copy_paste_undoes_as_one_step() {
        use crate::tileset::Action;
        use pixelee_core::{Layer, Tileset, UserData};

        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.ase");
        let dest = dir.path().join("destination.ase");
        let mut src_sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
        src_sprite.append_frame(100).unwrap();
        let mut src_tileset = Tileset::new(0, "Tiles", 2, 2, Depth::Rgba).unwrap();
        for (label, color) in [
            ("First", [240, 20, 40, 255]),
            ("Middle", [7, 200, 28, 255]),
            ("Third", [155, 40, 99, 255]),
        ] {
            let mut image = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
            image.set_pixel(0, 0, &color);
            let id = src_tileset.push_tile(image).unwrap();
            src_tileset
                .set_tile_user_data(id as usize, UserData::with_text(label))
                .unwrap();
        }
        let src_index = src_sprite.add_tileset(src_tileset).unwrap();
        src_sprite
            .add_layer(Layer::tilemap("Layer", src_index as u32), 0)
            .unwrap();
        Project::new(src_sprite).save(&source).unwrap();

        let mut dst_sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
        dst_sprite.append_frame(100).unwrap();
        let mut dst_tileset = Tileset::new(0, "Dest", 2, 2, Depth::Rgba).unwrap();
        let mut existing = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
        existing.set_pixel(1, 1, &[10, 20, 30, 255]);
        dst_tileset.push_tile(existing).unwrap();
        let dst_index = dst_sprite.add_tileset(dst_tileset).unwrap();
        dst_sprite
            .add_layer(Layer::tilemap("Layer", dst_index as u32), 0)
            .unwrap();
        Project::new(dst_sprite).save(&dest).unwrap();

        let mut editor = test_editor(vec![source, dest]);
        editor.activate(0);
        editor.apply_tileset_action(Action::Copy(vec![1, 3]), None);
        assert_eq!(editor.status, "Copied 2 tile(s)");

        editor.activate(1);
        editor.apply_tileset_action(Action::Paste, None);
        assert_eq!(editor.status, "Pasted 2 tile(s)");
        assert_eq!(editor.doc().editor.foreground_tile().id(), 2);
        assert_eq!(
            editor.tileset.selected_ids(),
            Some(&std::collections::BTreeSet::from([2, 3]))
        );
        let (_, dst) = editor.doc().editor.active_tileset().unwrap();
        assert_eq!(dst.tiles().len(), 4);
        assert_eq!(dst.tiles()[2].user_data().text.as_deref(), Some("First"));
        assert_eq!(dst.tiles()[3].user_data().text.as_deref(), Some("Third"));

        editor.dispatch(Command::Undo, None);
        assert_eq!(
            editor
                .doc()
                .editor
                .active_tileset()
                .unwrap()
                .1
                .tiles()
                .len(),
            2
        );
        editor.dispatch(Command::Redo, None);
        let (_, dst) = editor.doc().editor.active_tileset().unwrap();
        assert_eq!(dst.tiles().len(), 4);
        assert_eq!(dst.tiles()[2].user_data().text.as_deref(), Some("First"));
        assert_eq!(dst.tiles()[3].user_data().text.as_deref(), Some("Third"));
        editor.activate(0);
        assert_eq!(
            editor
                .doc()
                .editor
                .active_tileset()
                .unwrap()
                .1
                .tiles()
                .len(),
            4
        );
    }

    #[test]
    fn double_click_opens_the_slice_at_the_canvas_pointer() {
        use pixelee_core::{Slice, SliceBounds, SliceKey};
        use pixelee_editor::commands::slice::SliceCommand;
        let mut editor = test_editor(Vec::new());
        editor.tool = editor
            .tools
            .iter()
            .position(|tool| tool.id() == "slice")
            .unwrap();
        let sprite = editor.doc().editor.sprite();
        let (x, y) = (i32::from(sprite.width / 2), i32::from(sprite.height / 2));
        for name in ["Bottom", "Top"] {
            let slice = Slice::with_keys(
                name,
                vec![SliceKey::new(0, SliceBounds::new(x - 3, y - 3, 7, 7))],
            );
            editor
                .doc_mut()
                .editor
                .edit_slice(SliceCommand::Create(slice))
                .unwrap();
        }

        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 480.0));
        let input = |time, events| egui::RawInput {
            screen_rect: Some(screen),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input(0.0, Vec::new()), |ui| editor.canvas(ui));
        output.textures_delta.clear();
        let point = editor.canvas_input_area.unwrap().0.center();
        for (time, pressed) in [(0.1, true), (0.12, false), (0.2, true), (0.22, false)] {
            let events = vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ];
            let mut output = ctx.run_ui(input(time, events), |ui| editor.canvas(ui));
            output.textures_delta.clear();
        }

        assert!(editor.slice_dialog.is_some());
        assert_eq!(editor.doc().editor.selected_slices(), &[1]);
        assert_eq!(editor.doc().editor.sprite().slices().len(), 2);
    }

    #[test]
    fn sprite_menu_opens_a_slice_dialog_for_the_active_document() {
        let mut editor = test_editor(Vec::new());
        let active = editor.view().doc_id;
        assert!(editor.command_available(Command::SliceProperties));
        editor.dispatch(Command::SliceProperties, None);
        assert_eq!(
            editor.slice_dialog.as_ref().map(|(id, _)| *id),
            Some(active)
        );
        assert!(editor.doc().editor.sprite().slices().is_empty());
    }

    #[test]
    fn repeat_export_as_keeps_the_document_settings() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.ase");
        let export = dir.path().join("output.png");
        let mut sprite = Sprite::blank(4, 3, Depth::Rgba).unwrap();
        sprite.set_pixel_ratio(pixelee_core::PixelRatio::new(2, 1).unwrap());
        Project::new(sprite).save(&source).unwrap();
        let mut editor = test_editor(vec![source]);
        editor.export_as_to(export.clone(), crate::dialogs::export::Settings::default());
        editor.colors.set_foreground([210, 20, 10, 255]);
        editor.draw_to((1, 1));
        editor.finish_gesture();
        editor.dispatch(Command::RepeatLastExport, None);
        let sprite = Project::open(&export).unwrap().sprite;
        assert_eq!((sprite.width, sprite.height), (8, 3));
        assert_eq!(
            sprite.render(0, None, false).unwrap().pixel(3, 1).unwrap(),
            &[210, 20, 10, 255]
        );
        assert_eq!(editor.doc().editor.sprite().width, 4);
    }

    #[test]
    fn portable_commands_map_to_native_shortcuts_and_document_edits() {
        let mut editor = test_editor(Vec::new());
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
    fn layer_menu_navigation_wraps_and_visibility_undoes() {
        let mut editor = test_editor(Vec::new());
        let bottom = editor.current_layer().unwrap().id();
        editor.dispatch(Command::AddLayer, None);
        let top = editor.current_layer().unwrap().id();
        assert_ne!(bottom, top);

        editor.dispatch(Command::NextLayer, None);
        assert_eq!(editor.current_layer().unwrap().id(), bottom);
        editor.dispatch(Command::PreviousLayer, None);
        assert_eq!(editor.current_layer().unwrap().id(), top);

        editor.dispatch(Command::LayerVisibility, None);
        assert!(!editor.command_checked(Command::LayerVisibility));
        editor.dispatch(Command::Undo, None);
        assert!(editor.command_checked(Command::LayerVisibility));

        editor.dispatch(Command::LayerProperties, None);
        assert!(editor.layers.properties_open());
    }

    #[test]
    fn secondary_canvas_click_paints_background_in_one_undo_step() {
        let mut editor = test_editor(Vec::new());
        let sprite = Sprite::blank(16, 16, Depth::Rgba).unwrap();
        editor.push_document(Document::new(Project::new(sprite), None));
        editor.view_mut().view.set_zoom(8.0);
        let foreground = [245, 20, 48, 255];
        let background = [24, 108, 224, 255];
        editor.colors.set_foreground(foreground);
        editor.colors.set_background(background);
        let ctx = egui::Context::default();
        let mut run = |events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 480.0))),
                    events,
                    ..Default::default()
                },
                |ui| editor.canvas(ui),
            )
        };
        let mut first = run(Vec::new());
        let center = first
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.fill == CANVAS => Some(rect.rect.center()),
                _ => None,
            })
            .unwrap();
        first.textures_delta.clear();
        let pointer = center + Vec2::splat(1.0);
        let click = |pressed| egui::Event::PointerButton {
            pos: pointer,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run(vec![egui::Event::PointerMoved(pointer), click(true)])
            .textures_delta
            .clear();
        run(vec![click(false)]).textures_delta.clear();

        let pixel = |editor: &Editor| {
            let sprite = editor.doc().editor.sprite();
            let rendered = sprite.render(0, None, false).unwrap();
            Rgba::try_from(rendered.pixel(8, 8).unwrap()).unwrap()
        };
        assert_eq!(pixel(&editor), background);
        assert_eq!(editor.colors.foreground(), foreground);
        editor.dispatch(Command::Undo, None);
        assert_eq!(pixel(&editor), [0; 4]);
        assert!(!editor.doc().dirty());

        editor.dispatch(Command::SwapColors, None);
        assert_eq!(editor.colors.foreground(), background);
        assert_eq!(editor.colors.background(), foreground);
        assert!(!editor.doc().dirty());
    }

    #[test]
    fn palette_edits_use_document_history_and_preserve_entry_alpha() {
        let mut editor = test_editor(Vec::new());
        let initial = editor.doc().editor.sprite().palette(0).to_vec();
        let entry = pixelee_core::PaletteEntry {
            color: [18, 29, 32, 75],
            name: Some("Ink".into()),
        };
        editor.apply_palette_action(color::Action::Edit(PaletteCommand::Set(vec![
            entry.clone(),
        ])));
        assert_eq!(editor.doc().editor.sprite().palette(0), &[entry]);
        assert!(editor.doc().dirty());
        editor.dispatch(Command::Undo, None);
        assert_eq!(editor.doc().editor.sprite().palette(0), initial);
        assert!(!editor.doc().dirty());
        editor.dispatch(Command::PaletteEditor, None);
        assert!(editor.colors.editor_open());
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
        let mut editor = test_editor(Vec::new());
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
        let mut editor = test_editor(vec![file.clone()]);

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
                save_rect = find_text(&s.shape, "Save").or_else(|| find_text(&s.shape, "💾"));
            }
            if undo_rect.is_none() {
                undo_rect = find_text(&s.shape, "Undo").or_else(|| find_text(&s.shape, "↩"));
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
        assert_eq!(
            rendered.pixel(5, 5),
            Some(&ColorPanel::default().foreground()[..])
        );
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

    #[test]
    fn view_commands_duplicate_tabs_grids_tiled_and_previews() {
        let mut editor = test_editor(Vec::new());
        editor.last_viewport_size = Vec2::new(640.0, 480.0);

        // Zoom ladder, fit, and scroll center.
        editor.dispatch(Command::Zoom100, None);
        assert_eq!(editor.view().view.zoom, 1.0);
        editor.dispatch(Command::ZoomIn, None);
        assert_eq!(editor.view().view.zoom, 2.0);
        editor.dispatch(Command::ZoomOut, None);
        assert_eq!(editor.view().view.zoom, 1.0);
        editor.view_mut().view.scroll_by(24.0, -18.0);
        assert_eq!(editor.view().view.scroll, [24.0, -18.0]);
        editor.dispatch(Command::ScrollCenter, None);
        assert_eq!(editor.view().view.scroll, [0.0, 0.0]);
        editor.dispatch(Command::ZoomFit, None);
        assert!(editor.view().view.zoom > 1.0);

        // Grids and selection-as-grid.
        assert!(!editor.command_available(Command::SelectionAsGrid));
        editor
            .doc_mut()
            .editor
            .set_selection(Some(pixelee_core::Rect {
                x: 2,
                y: 3,
                w: 8,
                h: 6,
            }));
        assert!(editor.command_available(Command::SelectionAsGrid));
        editor.dispatch(Command::SelectionAsGrid, None);
        assert!(editor.view().view.show_grid);
        assert_eq!(editor.view().view.grid, GridSettings::new(2, 3, 8, 6));
        editor.dispatch(Command::ShowPixelGrid, None);
        assert!(editor.view().view.show_pixel_grid);
        editor.dispatch(Command::SnapToGrid, None);
        assert!(editor.view().view.snap_to_grid);

        // Tiled view syncs with Document::tiled_mode and toggles off on repeat.
        editor.dispatch(Command::TiledBoth, None);
        assert_eq!(editor.view().view.tiled, TiledAxis::Both);
        assert_eq!(
            editor.doc().editor.tiled_mode(),
            TiledMode { x: true, y: true }
        );
        editor.dispatch(Command::TiledBoth, None);
        assert_eq!(editor.view().view.tiled, TiledAxis::None);
        assert_eq!(
            editor.doc().editor.tiled_mode(),
            TiledMode { x: false, y: false }
        );
        editor.dispatch(Command::TiledX, None);
        assert_eq!(
            editor.doc().editor.tiled_mode(),
            TiledMode { x: true, y: false }
        );

        // Duplicate view shares the same document with independent view state.
        editor.dispatch(Command::DuplicateView, None);
        assert_eq!(editor.documents.len(), 1);
        assert_eq!(editor.views.len(), 2);
        assert_eq!(editor.active_view, 1);
        editor.view_mut().view.set_zoom(4.0);
        editor.view_mut().view.tiled = TiledAxis::None;
        editor.sync_doc_tiled_mode();

        // Next/Prev tab cycling & paint visibility across duplicated views.
        editor.dispatch(Command::PrevTab, None);
        assert_eq!(editor.active_view, 0);
        assert_eq!(editor.view().view.tiled, TiledAxis::X);
        editor.draw_to((3, 4));
        editor.finish_gesture();
        assert!(editor.doc().dirty());
        let rev = editor.doc().editor.session().revision();
        assert!(editor.views[1].canvas_cache.needs_repaint(rev));

        // Closing one duplicate view of a dirty document does NOT prompt; closing the last DOES.
        editor.dispatch(Command::NextTab, None);
        assert_eq!(editor.active_view, 1);
        editor.dispatch(Command::CloseTab, None);
        assert_eq!(editor.views.len(), 1);
        assert!(editor.pending_close_view.is_none());

        editor.dispatch(Command::CloseTab, None);
        assert_eq!(editor.pending_close_view, Some(editor.views[0].id));
        editor.pending_close_view = None;

        // Home, Preview window, Grid settings, and Fullscreen preview render cleanly in egui.
        let ctx = egui::Context::default();
        assert!(load_fonts(&ctx).is_none());
        let raw = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
            ..Default::default()
        };

        editor.dispatch(Command::TogglePreview, None);
        assert!(editor.preview.open);
        editor.dispatch(Command::GridSettings, None);
        assert!(editor.grid_dialog.is_some());
        let mut out = ctx.run_ui(raw(), |ui| editor.ui(ui, None));
        assert!(!out.shapes.is_empty());
        out.textures_delta.clear();

        editor.dispatch(Command::Home, None);
        assert!(editor.home_open);
        let mut out = ctx.run_ui(raw(), |ui| editor.ui(ui, None));
        assert!(!out.shapes.is_empty());
        out.textures_delta.clear();
        editor.dispatch(Command::Home, None);
        assert!(!editor.home_open);

        editor.dispatch(Command::FullscreenPreview, None);
        assert!(editor.fullscreen_preview.active);
        let mut out = ctx.run_ui(raw(), |ui| editor.ui(ui, None));
        assert!(!out.shapes.is_empty());
        out.textures_delta.clear();
        editor.dispatch(Command::FullscreenPreview, None);
        assert!(!editor.fullscreen_preview.active);
    }

    #[test]
    fn space_drag_pan_does_not_toggle_playback_while_space_tap_does() {
        let mut editor = test_editor(Vec::new());
        let ctx = egui::Context::default();
        assert!(load_fonts(&ctx).is_none());
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw.clone(), |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        let initial_scroll = editor.view().view.scroll;

        // Hold Space + Primary drag -> pans without toggling playback
        raw.events = vec![
            egui::Event::Key {
                key: Key::Space,
                physical_key: Some(Key::Space),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
            egui::Event::PointerMoved(Pos2::new(400.0, 300.0)),
            egui::Event::PointerButton {
                pos: Pos2::new(400.0, 300.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ];
        let mut out = ctx.run_ui(raw.clone(), |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        raw.events = vec![egui::Event::PointerMoved(Pos2::new(450.0, 330.0))];
        let mut out = ctx.run_ui(raw.clone(), |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        raw.events = vec![
            egui::Event::PointerButton {
                pos: Pos2::new(450.0, 330.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
            egui::Event::Key {
                key: Key::Space,
                physical_key: Some(Key::Space),
                pressed: false,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
        ];
        let mut out = ctx.run_ui(raw.clone(), |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        assert!(editor.playback.is_none());
        assert_ne!(editor.view().view.scroll, initial_scroll);

        // Tap Space (press + release without drag) -> toggles playback ON
        raw.events = vec![egui::Event::Key {
            key: Key::Space,
            physical_key: Some(Key::Space),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }];
        let mut out = ctx.run_ui(raw.clone(), |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        raw.events = vec![egui::Event::Key {
            key: Key::Space,
            physical_key: Some(Key::Space),
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        }];
        let mut out = ctx.run_ui(raw, |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        assert!(editor.playback.is_some());
    }

    #[test]
    fn keyboard_mouse_actions_share_canvas_drag_and_release_on_focus_loss() {
        use crate::prefs::ActionModifier::{LeftMouseButton, RightMouseButton};
        let mut editor = test_editor(Vec::new());
        editor.new_document();
        editor
            .bindings
            .insert(LeftMouseButton.binding_id().into(), Some("Ctrl+F7".into()));
        editor
            .bindings
            .insert(RightMouseButton.binding_id().into(), Some("F8".into()));
        let ctx = egui::Context::default();
        assert!(load_fonts(&ctx).is_none());
        let frame = |editor: &mut Editor, events| {
            let mut raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
                events,
                ..Default::default()
            };
            editor.translate_mouse_shortcuts(&ctx, &mut raw);
            ctx.run_ui(raw, |ui| editor.ui(ui, None))
                .textures_delta
                .clear();
        };
        let key = |key, pressed, repeat, modifiers| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat,
            modifiers,
        };
        frame(&mut editor, Vec::new());
        frame(
            &mut editor,
            vec![
                egui::Event::PointerMoved(Pos2::new(20.0, 5.0)),
                key(Key::F7, true, false, Modifiers::CTRL),
            ],
        );
        assert!(editor.keyboard_pointer.is_none());

        frame(
            &mut editor,
            vec![
                egui::Event::PointerMoved(Pos2::new(400.0, 300.0)),
                key(Key::F7, true, false, Modifiers::CTRL),
            ],
        );
        assert_eq!(editor.canvas_button, Some(ToolButton::Primary));
        frame(
            &mut editor,
            vec![
                egui::Event::PointerMoved(Pos2::new(445.0, 310.0)),
                key(Key::F7, true, true, Modifiers::CTRL),
            ],
        );
        frame(
            &mut editor,
            vec![key(Key::F7, false, false, Modifiers::NONE)],
        );
        assert!(editor.canvas_button.is_none());
        assert!(editor.keyboard_pointer.is_none());
        assert!(editor.doc().dirty());
        frame(
            &mut editor,
            vec![
                egui::Event::PointerMoved(Pos2::new(450.0, 348.0)),
                key(Key::F8, true, false, Modifiers::NONE),
            ],
        );
        assert_eq!(editor.canvas_button, Some(ToolButton::Secondary));
        frame(&mut editor, vec![egui::Event::WindowFocused(false)]);
        assert!(editor.canvas_button.is_none());
        assert!(editor.keyboard_pointer.is_none());
        editor.undo(false);
        assert!(editor.doc().dirty());
        editor.undo(false);
        assert!(!editor.doc().dirty());
    }

    #[test]
    fn space_during_shape_drag_does_not_pan_or_toggle_playback() {
        let mut editor = test_editor(Vec::new());
        editor.new_document();
        editor.tool = editor
            .tools
            .iter()
            .position(|tool| tool.id() == "rectangle")
            .unwrap();
        let ctx = egui::Context::default();
        assert!(load_fonts(&ctx).is_none());
        let frame = |editor: &mut Editor, events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
                    events,
                    ..Default::default()
                },
                |ui| editor.ui(ui, None),
            )
            .textures_delta
            .clear();
        };
        let space = |pressed| egui::Event::Key {
            key: Key::Space,
            physical_key: Some(Key::Space),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        let start = Pos2::new(400.0, 300.0);
        let size = Pos2::new(420.0, 320.0);
        let end = Pos2::new(450.0, 350.0);
        frame(&mut editor, Vec::new());
        let scroll = editor.view().view.scroll;
        frame(
            &mut editor,
            vec![egui::Event::PointerMoved(start), button(start, true)],
        );
        frame(&mut editor, vec![egui::Event::PointerMoved(size)]);
        frame(
            &mut editor,
            vec![space(true), egui::Event::PointerMoved(end)],
        );
        assert!(editor.space_gesture_used);
        assert!(!editor.hand_panning);
        frame(&mut editor, vec![space(false), button(end, false)]);
        assert_eq!(editor.view().view.scroll, scroll);
        assert!(editor.playback.is_none());
        assert!(editor.doc().dirty());
    }

    #[test]
    fn imported_hand_stays_active_until_pointer_release_and_preserves_space_playback() {
        let mut editor = test_editor(Vec::new());
        let folder = tempfile::tempdir().unwrap();
        let profile = folder.path().join("profile");
        fs::create_dir_all(&profile).unwrap();
        fs::write(
            profile.join("user.aseprite-keys"),
            br#"<keyboard version="1"><quicktools>
                <key tool="hand" shortcut="Space" removed="true"/>
                <key tool="hand" shortcut="F6"/>
            </quicktools></keyboard>"#,
        )
        .unwrap();
        editor.profile = Some(
            crate::profile::Profile::load_at(profile, &folder.path().join("missing")).unwrap(),
        );
        let ctx = egui::Context::default();
        assert!(load_fonts(&ctx).is_none());
        let frame = |editor: &mut Editor, events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
                    events,
                    ..Default::default()
                },
                |ui| editor.ui(ui, None),
            )
            .textures_delta
            .clear();
        };
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        let start = Pos2::new(400.0, 300.0);
        let end = Pos2::new(450.0, 330.0);
        frame(&mut editor, Vec::new());
        let before = editor.view().view.scroll;
        let revision = editor.doc().editor.session().revision();
        frame(
            &mut editor,
            vec![
                key(Key::F6, true),
                egui::Event::PointerMoved(start),
                button(start, true),
            ],
        );
        assert!(editor.hand_panning);
        frame(
            &mut editor,
            vec![key(Key::F6, false), egui::Event::PointerMoved(end)],
        );
        assert!(editor.hand_panning);
        assert_ne!(editor.view().view.scroll, before);
        frame(&mut editor, vec![button(end, false)]);
        assert!(!editor.hand_panning);
        assert_eq!(editor.doc().editor.session().revision(), revision);
        assert!(editor.playback.is_none());

        frame(&mut editor, vec![key(Key::Space, true)]);
        assert!(
            !ctx.input(|input| editor.quick_tool_matches(crate::prefs::QuickTool::Hand, input))
        );
        frame(&mut editor, vec![key(Key::Space, false)]);
        assert!(editor.playback.is_some());

        editor
            .bindings
            .insert(crate::prefs::QuickTool::Hand.binding_id().into(), None);
        frame(&mut editor, vec![key(Key::F6, true)]);
        assert!(
            !ctx.input(|input| editor.quick_tool_matches(crate::prefs::QuickTool::Hand, input))
        );
    }

    #[test]
    fn middle_mouse_drag_pans_canvas() {
        let mut editor = test_editor(Vec::new());
        let ctx = egui::Context::default();
        assert!(load_fonts(&ctx).is_none());
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw.clone(), |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        let before = editor.view().view.scroll;

        raw.events = vec![
            egui::Event::PointerMoved(Pos2::new(400.0, 300.0)),
            egui::Event::PointerButton {
                pos: Pos2::new(400.0, 300.0),
                button: egui::PointerButton::Middle,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ];
        let mut out = ctx.run_ui(raw.clone(), |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        raw.events = vec![egui::Event::PointerMoved(Pos2::new(440.0, 325.0))];
        let mut out = ctx.run_ui(raw, |ui| editor.ui(ui, None));
        out.textures_delta.clear();

        assert_ne!(editor.view().view.scroll, before);
    }

    #[test]
    fn close_unsaved_tab_tracks_stable_view_id_across_other_closes() {
        let mut editor = test_editor(Vec::new()); // tab 0 (clean)
        editor.new_document(); // tab 1 (dirty)
        editor.draw_to((1, 1));
        editor.finish_gesture();
        let dirty_doc_id = editor.views[1].doc_id;
        editor.new_document(); // tab 2 (clean)
        let tab2_doc_id = editor.views[2].doc_id;

        editor.close_view(1);
        let pending_id = editor
            .pending_close_view
            .expect("dirty view should pend close");
        editor.close_view(0);
        editor.pending_close_view = None;
        editor.force_close_view_by_id(pending_id);

        assert!(editor.views.iter().all(|v| v.doc_id != dirty_doc_id));
        assert!(editor.views.iter().any(|v| v.doc_id == tab2_doc_id));
    }

    #[test]
    fn duplicate_view_receives_partial_region_updates_without_full_reupload() {
        let mut editor = test_editor(Vec::new());
        let ctx = egui::Context::default();
        assert!(load_fonts(&ctx).is_none());
        let raw = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw(), |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        editor.dispatch(Command::DuplicateView, None);
        let mut out = ctx.run_ui(raw(), |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        ctx.tex_manager().write().take_delta().clear();

        editor.dispatch(Command::PrevTab, None);
        editor.draw_to((5, 5));
        editor.finish_gesture();
        let mut out = ctx.run_ui(raw(), |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        ctx.tex_manager().write().take_delta().clear();

        editor.dispatch(Command::NextTab, None);
        let mut out = ctx.run_ui(raw(), |ui| editor.ui(ui, None));
        let patches: Vec<_> = out
            .textures_delta
            .set
            .values()
            .flat_map(|ps| ps.iter())
            .collect();
        assert!(!patches.is_empty());
        assert!(patches.iter().all(|d| d.pos.is_some()));
        out.textures_delta.clear();
    }

    #[test]
    fn offscreen_scroll_clears_stale_editor_view() {
        use pixelee_editor::commands::clipboard::{
            Clipboard, ClipboardContent, ClipboardImage, MemoryClipboard, PasteTarget,
        };
        let mut editor = test_editor(Vec::new());
        let ctx = egui::Context::default();
        assert!(load_fonts(&ctx).is_none());
        let raw = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
            ..Default::default()
        };
        editor.view_mut().view.set_zoom(64.0);
        editor.view_mut().view.scroll = [900.0, 900.0];
        let mut out = ctx.run_ui(raw(), |ui| editor.ui(ui, None));
        out.textures_delta.clear();

        editor.view_mut().view.scroll_by(50_000.0, 50_000.0);
        let mut out = ctx.run_ui(raw(), |ui| editor.ui(ui, None));
        out.textures_delta.clear();

        let img = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
        let mut clipboard = MemoryClipboard::default();
        clipboard.set(ClipboardContent::Image(
            ClipboardImage::from_rgba(img).unwrap(),
        ));
        editor
            .doc_mut()
            .editor
            .paste_from(&mut clipboard, PasteTarget::NewLayer)
            .unwrap();
        let bounds = editor.doc().editor.selection().expect("pasted selection");
        assert!(
            bounds.x > 10 && bounds.y > 10,
            "selection landed at ({}, {})",
            bounds.x,
            bounds.y
        );
    }

    #[test]
    fn command_shortcut_override_wins_over_a_default_and_can_be_disabled() {
        let mut editor = test_editor(Vec::new());
        editor.new_document();
        let ctx = egui::Context::default();
        let id = COMMANDS
            .iter()
            .find(|spec| spec.command == Command::ShowGrid)
            .unwrap()
            .legacy_id;
        let key = Key::G;
        let mods = Modifiers::ALT | Modifiers::SHIFT;
        let raw = egui::RawInput {
            events: vec![
                egui::Event::ModifiersChanged(mods),
                egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed: true,
                    repeat: false,
                    modifiers: mods,
                },
            ],
            ..Default::default()
        };
        editor
            .bindings
            .insert(id.into(), Some("Alt+Shift+G".into()));
        ctx.run_ui(raw.clone(), |_| editor.shortcuts(&ctx, None))
            .textures_delta
            .clear();
        assert!(editor.view().view.show_grid);
        assert!(!editor.view().view.show_pixel_grid);
        editor.bindings.insert(id.into(), None);
        ctx.run_ui(raw, |_| editor.shortcuts(&ctx, None))
            .textures_delta
            .clear();
        assert!(editor.view().view.show_grid);
        assert!(editor.view().view.show_pixel_grid);
    }

    #[test]
    fn selection_context_binding_overrides_and_falls_back() {
        let mut editor = test_editor(Vec::new());
        editor.new_document();
        let global = "Ctrl+G";
        let contextual = "Shift+G";
        let ctx_key = crate::prefs::selection_binding_id("ShowGrid");
        editor
            .bindings
            .insert("ShowGrid".into(), Some(global.into()));
        editor
            .bindings
            .insert(ctx_key.clone(), Some(contextual.into()));
        assert_eq!(
            editor.custom_binding("ShowGrid").unwrap().as_deref(),
            Some(global)
        );
        editor.tool = editor
            .tools
            .iter()
            .position(|tool| tool.group() == pixelee_editor::ToolGroup::Selection)
            .unwrap();
        editor
            .doc_mut()
            .editor
            .set_selection(Some(pixelee_core::Rect {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            }));
        assert_eq!(
            editor.custom_binding("ShowGrid").unwrap().as_deref(),
            Some(contextual)
        );
        editor.bindings.insert(ctx_key, None);
        assert_eq!(editor.custom_binding("ShowGrid"), Some(&None));
        editor.doc_mut().editor.set_selection(None);
        assert_eq!(
            editor.custom_binding("ShowGrid").unwrap().as_deref(),
            Some(global)
        );
    }

    #[test]
    fn imported_pointer_bindings_reach_the_canvas_and_honor_local_disable() {
        let mut editor = test_editor(Vec::new());
        editor.new_document();
        let folder = tempfile::tempdir().unwrap();
        let profile_path = folder.path().join("profile");
        std::fs::create_dir(&profile_path).unwrap();
        std::fs::write(
            profile_path.join("user.aseprite-keys"),
            br#"<keyboard version="1">
            <wheel><key action="Zoom" shortcut="Alt"/></wheel>
            <drag><key action="BrushSize" vector="-8,0" shortcut="Alt"/></drag>
        </keyboard>"#,
        )
        .unwrap();
        editor.profile = Some(
            crate::profile::Profile::load_at(profile_path, &folder.path().join("missing")).unwrap(),
        );
        let ctx = egui::Context::default();
        let zoom = editor.view().view.zoom;
        let events = vec![
            egui::Event::ModifiersChanged(Modifiers::ALT),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: Vec2::Y,
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::ALT,
                source: egui::MouseWheelSource::Wheel,
            },
        ];
        ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |_| {
                assert!(editor.imported_wheel(&ctx));
                let drag = ctx.input(|input| editor.active_drag_value(input));
                assert!(matches!(
                    drag,
                    Some((crate::prefs::DragValue::BrushSize, _))
                ));
                editor
                    .bindings
                    .insert(crate::prefs::DragValue::BrushSize.id().into(), None);
                assert!(ctx.input(|input| editor.active_drag_value(input)).is_none());
            },
        )
        .textures_delta
        .clear();
        assert!(editor.view().view.zoom > zoom);
    }

    #[test]
    fn canvas_wheel_dispatches_the_configured_command_once() {
        let mut editor = test_editor(Vec::new());
        editor.new_document();
        let ctx = egui::Context::default();
        let grid = COMMANDS
            .iter()
            .find(|spec| spec.command == Command::ShowGrid)
            .unwrap();
        editor
            .bindings
            .insert(grid.legacy_id.into(), Some("Alt+Wheel Up".into()));
        let initial = editor.view().view.show_grid;
        let event = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: Vec2::Y,
            modifiers: Modifiers::ALT,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        };
        ctx.run_ui(
            egui::RawInput {
                events: vec![event],
                ..Default::default()
            },
            |_| {
                assert!(editor.canvas_wheel_binding(&ctx));
                assert!(!editor.canvas_wheel_binding(&ctx));
            },
        )
        .textures_delta
        .clear();
        assert_ne!(editor.view().view.show_grid, initial);
    }

    #[test]
    fn brush_drag_accumulates_motion_in_four_point_steps() {
        let mut editor = test_editor(Vec::new());
        editor.new_document();
        let index = editor
            .tools
            .iter_mut()
            .position(|tool| tool.settings().brush.is_some())
            .unwrap();
        editor.tool = index;
        let size = editor.tools[index].settings().brush.unwrap().size();
        editor.adjust_drag_value(crate::prefs::DragValue::BrushSize, 2.0);
        assert_eq!(editor.tools[index].settings().brush.unwrap().size(), size);
        editor.adjust_drag_value(crate::prefs::DragValue::BrushSize, 3.0);
        assert_eq!(
            editor.tools[index].settings().brush.unwrap().size(),
            size + 1
        );
        assert_eq!(editor.drag_remainder, 1.0);
        editor.adjust_drag_value(crate::prefs::DragValue::BrushSize, -1000.0);
        assert_eq!(editor.tools[index].settings().brush.unwrap().size(), 1);
    }

    #[test]
    fn drag_angle_and_zoom_have_independent_motion_and_keep_brush_settings() {
        use crate::prefs::DragValue;
        let mut editor = test_editor(Vec::new());
        editor.new_document();
        editor.tool = editor
            .tools
            .iter_mut()
            .position(|tool| tool.settings().brush.is_some())
            .unwrap();
        let brush = editor.tools[editor.tool].settings().brush.unwrap();
        brush.set_pattern_origin((7, 3));
        let angle = brush.angle();
        let zoom = editor.view().view.zoom;
        editor.adjust_drag_value(DragValue::Zoom, 3.0);
        assert_eq!(editor.view().view.zoom, zoom);
        editor.adjust_drag_value(DragValue::BrushAngle, 1.0);
        assert_eq!(
            editor.tools[editor.tool].settings().brush.unwrap().angle(),
            angle
        );
        editor.adjust_drag_value(DragValue::BrushAngle, 3.0);
        let brush = editor.tools[editor.tool].settings().brush.unwrap();
        assert_eq!(brush.angle(), (angle + 5).rem_euclid(360));
        assert_eq!(brush.pattern_origin(), (7, 3));
        editor.adjust_drag_value(DragValue::Zoom, 4.0);
        assert!(editor.view().view.zoom > zoom);
    }

    #[test]
    fn move_layer_pick_retargets_the_single_timeline_cel() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("layers.ase");
        let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
        sprite.append_frame(100).unwrap();
        let bottom = sprite.add_image_layer().unwrap();
        let top = sprite.add_image_layer().unwrap();
        let red = [255, 0, 0, 255];
        let green = [0, 255, 0, 255];
        sprite.paint_native(0, bottom, &[((1, 1), red)]).unwrap();
        sprite.paint_native(0, top, &[((1, 1), green)]).unwrap();
        Project::new(sprite).save(&path).unwrap();
        let mut editor = test_editor(vec![path]);
        editor.timeline_visible = true;
        let pick = RangePick::Cel(pixelee_core::CelRef {
            layer: bottom,
            frame: 0,
        });
        editor.pick_range(pick, PickMode::Replace);
        editor.pick_move_layer((1, 1));
        assert_eq!(editor.doc().editor.layer(), Some(top));
        let range = editor.doc().editor.range().unwrap();
        assert_eq!(
            range.selected_layers().iter().copied().collect::<Vec<_>>(),
            [top]
        );
        editor.tool = editor
            .tools
            .iter()
            .position(|tool| tool.id() == "move")
            .unwrap();
        editor.draw_to((1, 1));
        editor.draw_to((3, 1));
        editor.finish_gesture();
        let render = |editor: &Editor| editor.doc().editor.sprite().render(0, None, false).unwrap();
        assert_eq!(render(&editor).pixel(1, 1).unwrap(), &red);
        assert_eq!(render(&editor).pixel(3, 1).unwrap(), &green);
        editor.undo(false);
        assert_eq!(render(&editor).pixel(1, 1).unwrap(), &green);
        assert_eq!(render(&editor).pixel(3, 1).unwrap()[3], 0);
    }

    #[test]
    fn action_modifier_remap_reaches_move_tool_and_preserves_undo() {
        use crate::prefs::ActionModifier::LockAxis;
        let mut editor = test_editor(Vec::new());
        editor.new_document();
        editor.colors.set_foreground([200, 30, 70, 255]);
        editor.draw_to((1, 1));
        editor.finish_gesture();
        editor.tool = editor
            .tools
            .iter()
            .position(|tool| tool.id() == "move")
            .unwrap();
        let ctx = egui::Context::default();
        let folder = tempfile::tempdir().unwrap();
        let profile = folder.path().join("profile");
        fs::create_dir_all(&profile).unwrap();
        fs::write(
            profile.join("user.aseprite-keys"),
            br#"<keyboard version="1"><actions>
                <key action="LockAxis" shortcut="Shift" removed="true"/>
                <key action="LockAxis" shortcut="Alt"/>
            </actions></keyboard>"#,
        )
        .unwrap();
        editor.profile = Some(
            crate::profile::Profile::load_at(profile, &folder.path().join("missing")).unwrap(),
        );
        ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::ModifiersChanged(
                    Modifiers::ALT | Modifiers::CTRL,
                )],
                ..Default::default()
            },
            |_| {
                let modifiers = ctx.input(|input| editor.canvas_modifiers(input));
                assert!(modifiers.lock_axis);
                assert!(modifiers.copy_selection);
                editor.doc_mut().editor.set_modifiers(modifiers);
                editor.draw_to((1, 1));
                editor.draw_to((5, 3));
                editor.finish_gesture();
                editor.bindings.insert(LockAxis.details().0.into(), None);
                assert!(!ctx.input(|input| editor.canvas_modifiers(input)).lock_axis);
            },
        )
        .textures_delta
        .clear();
        let render = |editor: &Editor| editor.doc().editor.sprite().render(0, None, false).unwrap();
        assert_eq!(render(&editor).pixel(5, 1).unwrap(), &[200, 30, 70, 255]);
        assert_eq!(render(&editor).pixel(5, 3).unwrap()[3], 0);
        editor.undo(false);
        assert_eq!(render(&editor).pixel(1, 1).unwrap(), &[200, 30, 70, 255]);
    }

    #[test]
    fn quick_eyedropper_keeps_the_selected_tool() {
        use crate::prefs::QuickTool;
        let mut editor = test_editor(Vec::new());
        editor.new_document();
        let ctx = egui::Context::default();
        let selected = editor.tool;
        let choose = |editor: &Editor, modifiers| {
            let mut chosen = selected;
            ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::ModifiersChanged(modifiers)],
                    ..Default::default()
                },
                |_| chosen = ctx.input(|input| editor.canvas_tool_for_input(input)),
            )
            .textures_delta
            .clear();
            chosen
        };
        assert_eq!(choose(&editor, Modifiers::ALT), selected);
        editor.bindings.insert(
            QuickTool::Eyedropper.binding_id().into(),
            Some("Alt".into()),
        );
        let picker = choose(&editor, Modifiers::ALT);
        assert_eq!(editor.tools[picker].id(), "eyedropper");
        assert_eq!(choose(&editor, Modifiers::ALT | Modifiers::SHIFT), selected);
        editor.canvas_tool = Some(picker);
        editor.finish_gesture();
        assert_eq!(editor.canvas_tool, None);
        assert_eq!(editor.tool, selected);
    }

    #[test]
    fn quick_move_routes_one_undoable_cel_gesture_and_honors_local_disable() {
        use crate::prefs::QuickTool;
        let mut editor = test_editor(Vec::new());
        editor.new_document();
        editor.colors.set_foreground([200, 30, 70, 255]);
        editor.draw_to((1, 1));
        editor.finish_gesture();
        let selected = editor.tool;
        let folder = tempfile::tempdir().unwrap();
        let profile_path = folder.path().join("profile");
        fs::create_dir_all(&profile_path).unwrap();
        fs::write(
            profile_path.join("user.aseprite-keys"),
            br#"<keyboard version="1"><quicktools><key tool="move" shortcut="Ctrl"/></quicktools></keyboard>"#,
        ).unwrap();
        editor.profile = Some(
            crate::profile::Profile::load_at(profile_path, &folder.path().join("missing")).unwrap(),
        );
        let ctx = egui::Context::default();
        ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::ModifiersChanged(Modifiers::CTRL)],
                ..Default::default()
            },
            |_| {
                let tool = ctx.input(|input| editor.canvas_tool_for_input(input));
                assert_eq!(editor.tools[tool].id(), "move");
                editor.canvas_button = Some(ToolButton::Primary);
                editor.canvas_tool = Some(tool);
                editor.draw_to((1, 1));
                editor.draw_to((3, 2));
                editor.finish_gesture();
                assert_eq!(editor.tool, selected);
                assert!(editor.canvas_tool.is_none());
                editor
                    .bindings
                    .insert(QuickTool::Move.binding_id().into(), None);
                assert_eq!(
                    ctx.input(|input| editor.canvas_tool_for_input(input)),
                    selected
                );
                editor.bindings.remove(QuickTool::Move.binding_id());
                editor.tool = editor
                    .tools
                    .iter()
                    .position(|tool| tool.group() == pixelee_editor::ToolGroup::Selection)
                    .unwrap();
                assert_eq!(
                    ctx.input(|input| editor.canvas_tool_for_input(input)),
                    editor.tool
                );
            },
        )
        .textures_delta
        .clear();
        let rendered =
            |editor: &Editor| editor.doc().editor.sprite().render(0, None, false).unwrap();
        assert_eq!(rendered(&editor).pixel(3, 2).unwrap(), &[200, 30, 70, 255]);
        assert_eq!(rendered(&editor).pixel(1, 1).unwrap()[3], 0);
        editor.undo(false);
        assert_eq!(rendered(&editor).pixel(1, 1).unwrap(), &[200, 30, 70, 255]);
        assert_eq!(rendered(&editor).pixel(3, 2).unwrap()[3], 0);
    }

    #[test]
    fn side_buttons_respect_event_modifiers_and_consume_one_press() {
        let mut editor = test_editor(Vec::new());
        editor.new_document();
        let ctx = egui::Context::default();
        editor
            .bindings
            .insert("ShowGrid".into(), Some("Shift+Mouse X1".into()));
        for (button, pressed, modifiers, expected) in [
            (egui::PointerButton::Extra2, true, Modifiers::SHIFT, false),
            (egui::PointerButton::Extra1, false, Modifiers::SHIFT, false),
            (egui::PointerButton::Extra1, true, Modifiers::NONE, false),
            (egui::PointerButton::Extra1, true, Modifiers::SHIFT, true),
        ] {
            let event = egui::Event::PointerButton {
                pos: Pos2::ZERO,
                button,
                pressed,
                modifiers,
            };
            ctx.run_ui(
                egui::RawInput {
                    events: vec![event],
                    ..Default::default()
                },
                |_| {
                    assert_eq!(editor.take_shortcut(&ctx, "ShowGrid", []), expected);
                    assert!(!editor.take_shortcut(&ctx, "ShowGrid", []));
                },
            )
            .textures_delta
            .clear();
        }
    }

    #[test]
    fn tools_with_a_shared_binding_cycle_from_the_active_tool() {
        let mut editor = test_editor(Vec::new());
        editor.new_document();
        let tools = [
            editor.tools[0].id().to_owned(),
            editor.tools[1].id().to_owned(),
        ];
        for id in tools {
            editor.bindings.insert(id, Some("Shift+F9".into()));
        }
        editor.tool = 0;
        let ctx = egui::Context::default();
        for expected in [1, 0, 1] {
            ctx.run_ui(
                egui::RawInput {
                    events: vec![
                        egui::Event::ModifiersChanged(Modifiers::SHIFT),
                        egui::Event::Key {
                            key: Key::F9,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: Modifiers::SHIFT,
                        },
                        egui::Event::Key {
                            key: Key::F9,
                            physical_key: None,
                            pressed: false,
                            repeat: false,
                            modifiers: Modifiers::SHIFT,
                        },
                    ],
                    ..Default::default()
                },
                |_| editor.shortcuts(&ctx, None),
            )
            .textures_delta
            .clear();
            assert_eq!(editor.tool, expected);
        }
    }

    #[test]
    fn home_view_blocks_hidden_doc_shortcuts_and_modifier_specificity_works() {
        let mut editor = test_editor(Vec::new());
        editor.new_document();
        editor.new_document();
        editor.activate(0);
        let ctx = egui::Context::default();
        assert!(load_fonts(&ctx).is_none());

        // Ctrl+Shift+Tab selects PrevTab (2), not NextTab (1)
        let mods = Modifiers::COMMAND | Modifiers::SHIFT;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
            events: vec![
                egui::Event::ModifiersChanged(mods),
                egui::Event::Key {
                    key: Key::Tab,
                    physical_key: Some(Key::Tab),
                    pressed: true,
                    repeat: false,
                    modifiers: mods,
                },
            ],
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        assert_eq!(editor.active_view, 2);

        // Alt+Shift+G toggles ShowPixelGrid without toggling ShowGrid
        let mods = Modifiers::ALT | Modifiers::SHIFT;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
            events: vec![
                egui::Event::ModifiersChanged(mods),
                egui::Event::Key {
                    key: Key::G,
                    physical_key: Some(Key::G),
                    pressed: true,
                    repeat: false,
                    modifiers: mods,
                },
            ],
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        assert!(editor.view().view.show_pixel_grid);
        assert!(!editor.view().view.show_grid);

        // Home screen isolates hidden document from ZoomIn shortcut
        editor.dispatch(Command::Home, None);
        assert!(editor.home_open);
        let before_zoom = editor.view().view.zoom;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
            events: vec![
                egui::Event::ModifiersChanged(Modifiers::COMMAND),
                egui::Event::Key {
                    key: Key::Equals,
                    physical_key: Some(Key::Equals),
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
                },
            ],
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        assert_eq!(editor.view().view.zoom, before_zoom);
    }

    #[test]
    fn sprite_properties_modal_syncs_grid_and_renders_in_egui() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("custom_grid.ase");
        let mut sprite = Sprite::blank(16, 16, Depth::Rgba).unwrap();
        sprite.set_grid(pixelee_core::SpriteGrid::new(2, -1, 10, 12));
        sprite.set_pixel_ratio(pixelee_core::PixelRatio::new(2, 1).unwrap());
        Project::new(sprite).save(&path).unwrap();

        let mut editor = test_editor(vec![path]);
        assert_eq!(editor.view().view.grid, GridSettings::new(2, -1, 10, 12));
        assert_eq!(
            editor.doc().editor.sprite().pixel_ratio(),
            pixelee_core::PixelRatio::new(2, 1).unwrap()
        );

        let ctx = egui::Context::default();
        assert!(load_fonts(&ctx).is_none());
        let raw = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
            ..Default::default()
        };

        editor.dispatch(Command::SpriteProperties, None);
        assert!(matches!(
            editor.sprite_dialog,
            Some(crate::dialogs::SpriteDraft::Properties { .. })
        ));
        let mut out = ctx.run_ui(raw(), |ui| editor.ui(ui, None));
        assert!(!out.shapes.is_empty());
        out.textures_delta.clear();

        // Cancel via Escape closes the modal without modifying the sprite.
        let esc = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 624.0))),
            events: vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: Some(Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut out = ctx.run_ui(esc, |ui| editor.ui(ui, None));
        out.textures_delta.clear();
        assert!(editor.sprite_dialog.is_none());
        assert_eq!(
            editor.doc().editor.sprite().grid(),
            pixelee_core::SpriteGrid::new(2, -1, 10, 12)
        );

        // Applying SpriteProperties syncs non-empty grid to view.grid and clears show_grid when empty.
        editor.view_mut().view.show_grid = true;
        editor.apply_sprite_edit(crate::dialogs::SpriteEdit::Geometry(
            pixelee_editor::commands::sprite::SpriteCommand::Properties {
                pixel_ratio: pixelee_core::PixelRatio::new(1, 2).unwrap(),
                grid: pixelee_core::SpriteGrid::new(-4, 3, 6, 8),
                transparent: None,
            },
        ));
        assert_eq!(
            editor.doc().editor.sprite().pixel_ratio(),
            pixelee_core::PixelRatio::new(1, 2).unwrap()
        );
        assert_eq!(editor.view().view.grid, GridSettings::new(-4, 3, 6, 8));
        assert!(editor.view().view.show_grid);

        editor.apply_sprite_edit(crate::dialogs::SpriteEdit::Geometry(
            pixelee_editor::commands::sprite::SpriteCommand::Properties {
                pixel_ratio: pixelee_core::PixelRatio::new(1, 2).unwrap(),
                grid: pixelee_core::SpriteGrid::NONE,
                transparent: None,
            },
        ));
        assert!(!editor.view().view.show_grid);
        assert_eq!(
            editor.doc().editor.sprite().grid(),
            pixelee_core::SpriteGrid::NONE
        );
        editor.undo(false);
        assert_eq!(
            editor.doc().editor.sprite().grid(),
            pixelee_core::SpriteGrid::new(-4, 3, 6, 8)
        );
    }

    #[test]
    fn reopen_closed_file_restores_memory_history_and_disk_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("saved.png");
        let mut sprite = pixelee_core::Sprite::blank(2, 2, pixelee_core::Depth::Rgba).unwrap();
        let layer = sprite.layers()[0].id();
        sprite
            .paint_native(0, layer, &[((0, 0), [255, 0, 0, 255])])
            .unwrap();
        pixelee_codecs::save_frame(&sprite, 0, &file).unwrap();

        let mut editor = test_editor(Vec::new());
        assert!(editor.open(file.clone()));
        assert!(editor.documents.len() == 2);
        let active_id = editor.views[editor.active_view].id;
        let doc_layer = editor.doc().editor.layer().unwrap();
        editor
            .doc_mut()
            .editor
            .session_mut()
            .paint(0, doc_layer, &[(1, 1)], [0, 255, 0, 255])
            .unwrap();
        editor.force_close_view_by_id(active_id);
        assert_eq!(editor.documents.len(), 1);

        // Reopen from memory preserves unsaved edit and undo history.
        editor.dispatch(Command::ReopenClosedFile, None);
        assert_eq!(editor.documents.len(), 2);
        assert_eq!(editor.doc().path.as_deref(), Some(file.as_path()));
        assert!(editor.doc().dirty());
        assert_eq!(
            editor
                .doc()
                .editor
                .sprite()
                .render(0, None, false)
                .unwrap()
                .pixel(1, 1),
            Some([0, 255, 0, 255].as_slice())
        );
        editor.undo(false);
        assert_eq!(
            editor
                .doc()
                .editor
                .sprite()
                .render(0, None, false)
                .unwrap()
                .pixel(1, 1),
            Some([0, 0, 0, 0].as_slice())
        );

        // With memory caching disabled, closing and reopening reads the file back from disk.
        editor.preferences.recovery.keep_closed_in_memory = false;
        let view_id = editor.views[editor.active_view].id;
        editor.force_close_view_by_id(view_id);
        editor.dispatch(Command::ReopenClosedFile, None);
        assert_eq!(editor.documents.len(), 2);
        assert!(!editor.doc().dirty());
        assert_eq!(
            editor
                .doc()
                .editor
                .sprite()
                .render(0, None, false)
                .unwrap()
                .pixel(0, 0),
            Some([255, 0, 0, 255].as_slice())
        );

        // Closing all open documents lands on Home screen, and ReopenClosedFile remains available there.
        while editor.views.len() > 1 {
            let vid = editor.views[editor.active_view].id;
            editor.force_close_view_by_id(vid);
        }
        let last_vid = editor.views[editor.active_view].id;
        editor.force_close_view_by_id(last_vid);
        assert!(editor.home_open);
        assert!(editor.command_available(Command::ReopenClosedFile));
        editor.dispatch(Command::ReopenClosedFile, None);
        assert!(!editor.home_open);
        assert_eq!(editor.doc().path.as_deref(), Some(file.as_path()));
    }

    #[test]
    fn desktop_session_recovery_snapshots_cleans_and_restores_across_restart() {
        let dir = tempfile::tempdir().unwrap();
        let profile_path = dir.path().join("profile");
        let legacy_path = dir.path().join("legacy");

        {
            let profile =
                crate::profile::Profile::load_at(profile_path.clone(), &legacy_path).unwrap();
            let mut editor =
                Editor::with_profile(Vec::new(), None, None, Some(profile), String::new());
            let layer = editor.doc().editor.layer().unwrap();
            editor
                .doc_mut()
                .editor
                .session_mut()
                .paint(0, layer, &[(2, 3)], [255, 0, 0, 255])
                .unwrap();
            editor.tick_recovery();
            // On Drop, finish_clean retains dirty edited document because keep_edited_sprite_data is true.
        }

        let profile = crate::profile::Profile::load_at(profile_path.clone(), &legacy_path).unwrap();
        let mut restarted =
            Editor::with_profile(Vec::new(), None, None, Some(profile), String::new());
        assert_eq!(restarted.recoverable_sessions.len(), 1);
        restarted.recover_pending_sessions();
        assert!(restarted.recoverable_sessions.is_empty());
        assert!(restarted.doc().dirty());
        assert_eq!(
            restarted
                .doc()
                .editor
                .sprite()
                .render(0, None, false)
                .unwrap()
                .pixel(2, 3),
            Some([255, 0, 0, 255].as_slice())
        );

        // Saving the recovered document clears its active snapshot so closing cleanly keeps nothing.
        let save_path = dir.path().join("recovered.ase");
        let active_doc_id = restarted.views[restarted.active_view].doc_id;
        assert!(restarted.save_document_to(active_doc_id, &save_path));
        restarted.tick_recovery();
        drop(restarted);

        let profile = crate::profile::Profile::load_at(profile_path, &legacy_path).unwrap();
        let clean = Editor::with_profile(Vec::new(), None, None, Some(profile), String::new());
        assert!(clean.recoverable_sessions.is_empty());
    }

    #[test]
    fn pen_pressure_follows_sdl_pen_events() {
        use sdl3::mouse::MouseState;
        let pen_mouse = sdl3::sys::pen::SDL_PEN_MOUSEID.0;
        let axis = |axis, value| Event::PenAxis {
            timestamp: 0,
            which: 1,
            window: 1,
            x: 0.0,
            y: 0.0,
            axis,
            value,
        };
        let motion = |which| Event::MouseMotion {
            timestamp: 0,
            window_id: 1,
            which,
            mousestate: MouseState::from_sdl_state(0),
            x: 0.0,
            y: 0.0,
            xrel: 0.0,
            yrel: 0.0,
        };
        let down = |which| Event::MouseButtonDown {
            timestamp: 0,
            window_id: 1,
            which,
            mouse_btn: MouseButton::Left,
            clicks: 1,
            x: 0.0,
            y: 0.0,
        };
        let up = |which| Event::MouseButtonUp {
            timestamp: 0,
            window_id: 1,
            which,
            mouse_btn: MouseButton::Left,
            clicks: 1,
            x: 0.0,
            y: 0.0,
        };
        let mut pressure = None;
        track_pen(&axis(sdl3::pen::PenAxis::Pressure, 0.4), &mut pressure);
        assert_eq!(pressure, Some(0.4));
        track_pen(&axis(sdl3::pen::PenAxis::Pressure, 1.5), &mut pressure);
        assert_eq!(pressure, Some(1.0));
        track_pen(&axis(sdl3::pen::PenAxis::XTilt, 0.2), &mut pressure);
        assert_eq!(pressure, Some(1.0));
        // Mouse events that SDL sends for the pen keep the pressure.
        for event in [motion(pen_mouse), down(pen_mouse), up(pen_mouse)] {
            track_pen(&event, &mut pressure);
            assert_eq!(pressure, Some(1.0));
        }
        // A real mouse, or the pen leaving, has no pressure.
        for event in [
            motion(0),
            down(0),
            up(0),
            Event::PenProximityOut {
                timestamp: 0,
                which: 1,
                window: 1,
            },
        ] {
            pressure = Some(0.5);
            track_pen(&event, &mut pressure);
            assert_eq!(pressure, None);
        }
    }

    #[test]
    fn canvas_strokes_pass_pen_pressure_and_velocity_to_the_document() {
        use pixelee_editor::tools::{Dynamics, DynamicsSource};
        let mut editor = test_editor(Vec::new());
        editor.push_document(Document::new(
            Project::new(Sprite::blank(8, 8, Depth::Rgba).unwrap()),
            None,
        ));
        editor.tool = editor
            .tools
            .iter()
            .position(|tool| tool.id() == "pencil")
            .unwrap();
        let pencil = editor.tools[editor.tool].settings();
        *pencil.brush.unwrap() = pixelee_core::Brush::new(pixelee_core::BrushType::Square, 3, 0);
        let mut dynamics = Dynamics::default();
        dynamics.set_size(DynamicsSource::Pressure);
        *pencil.dynamics.unwrap() = dynamics;

        editor.pen_pressure = Some(0.0);
        editor.measure_sensor(Some(Pos2::new(0.0, 0.0)), 1.0, true);
        assert_eq!(
            editor.sensor,
            Sensor {
                pressure: Some(0.0),
                velocity: Some(0.0),
            }
        );
        editor.draw_to((4, 4));
        assert_eq!(editor.doc().editor.sensor(), editor.sensor);
        editor.finish_gesture();
        let painted = |editor: &Editor| {
            let sprite = editor.doc().editor.sprite();
            let image = sprite
                .image(0, editor.doc().editor.layer().unwrap())
                .unwrap();
            let (width, height) = (image.width(), image.height());
            (0..height)
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    let pixel: pixelee_core::Rgba = image.pixel(x, y).unwrap().try_into().unwrap();
                    pixel[3] != 0
                })
                .count()
        };
        assert_eq!(painted(&editor), 1);

        // Velocity is measured in screen points per second, and a new
        // stroke starts again at no velocity.
        editor.pen_pressure = Some(1.0);
        editor.measure_sensor(Some(Pos2::new(1000.0, 0.0)), 1.5, false);
        assert_eq!(editor.sensor.velocity, Some(0.5));
        editor.measure_sensor(Some(Pos2::new(0.0, 0.0)), 2.0, true);
        assert_eq!(editor.sensor.velocity, Some(0.0));
        editor.measure_sensor(Some(Pos2::new(300.0, 400.0)), 3.0, false);
        assert_eq!(
            editor.sensor,
            Sensor {
                pressure: Some(1.0),
                velocity: Some(0.25),
            }
        );
        editor.draw_to((1, 1));
        editor.finish_gesture();
        assert_eq!(painted(&editor), 10);
        // Without a pointer position there is no velocity reading.
        editor.pen_pressure = None;
        editor.measure_sensor(None, 4.0, false);
        assert_eq!(editor.sensor, Sensor::default());
    }

    #[test]
    fn dynamics_can_apply_to_every_freehand_brush_tool() {
        use pixelee_editor::tools::{Dynamics, DynamicsSource};
        let mut editor = test_editor(Vec::new());
        let mut dynamics = Dynamics::default();
        dynamics.set_gradient(DynamicsSource::Velocity);
        share_dynamics(&mut editor.tools, dynamics);
        let mut shared = Vec::new();
        for tool in &mut editor.tools {
            let id = tool.id();
            if let Some(target) = tool.settings().dynamics {
                assert_eq!(*target, dynamics, "{id}");
                shared.push(id);
            }
        }
        assert_eq!(shared, ["pencil", "eraser", "blur", "jumble"]);
        assert!(editor.same_dynamics);
    }

    #[test]
    fn brush_dynamics_are_kept_between_sessions() {
        use pixelee_editor::tools::{Dynamics, DynamicsSource};
        let folder = tempfile::tempdir().unwrap();
        let profile_path = folder.path().join("profile");
        let legacy = folder.path().join("missing");
        let open = || {
            let profile = crate::profile::Profile::load_at(profile_path.clone(), &legacy).unwrap();
            Editor::with_profile(Vec::new(), None, None, Some(profile), String::new())
        };
        let mut dynamics = Dynamics::default();
        dynamics.set_stabilizer(true);
        dynamics.set_stabilizer_distance(12);
        dynamics.set_angle(DynamicsSource::Pressure);
        {
            let mut editor = open();
            assert!(editor.same_dynamics);
            let eraser = editor
                .tools
                .iter_mut()
                .find(|tool| tool.id() == "eraser")
                .unwrap();
            *eraser.settings().dynamics.unwrap() = dynamics;
            editor.same_dynamics = false;
        }
        let mut editor = open();
        assert!(!editor.same_dynamics);
        for tool in &mut editor.tools {
            let id = tool.id();
            if let Some(target) = tool.settings().dynamics {
                let expected = if id == "eraser" {
                    dynamics
                } else {
                    Dynamics::default()
                };
                assert_eq!(*target, expected, "{id}");
            }
        }
    }
}
