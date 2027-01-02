// SPDX-License-Identifier: GPL-2.0-only

//! Platform FFI isolation for OpenGL and SDL3 desktop integration.

#![deny(unsafe_code)]

use glow::HasContext as _;
use sdl3::VideoSubsystem;
use sdl3::sys::clipboard::{
    SDL_ClearClipboardData, SDL_GetClipboardData, SDL_GetClipboardText, SDL_HasClipboardData,
    SDL_HasClipboardText, SDL_SetClipboardData, SDL_SetClipboardText,
};
use sdl3::sys::stdinc::SDL_free;
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr;
use std::sync::{Arc, Mutex};

/// Observes SDL file-drop coordinates, which the Rust event wrapper omits.
pub struct FileDropPosition {
    state: Box<DropPositionState>,
}

struct DropPositionState {
    window: u32,
    position: Mutex<Option<(f32, f32)>>,
}

#[allow(unsafe_code)]
impl FileDropPosition {
    pub fn watch(window: &sdl3::video::Window) -> Result<Self, String> {
        let watcher = Self {
            state: Box::new(DropPositionState {
                window: window.id(),
                position: Mutex::new(None),
            }),
        };
        // SAFETY: The callback state lives at a stable address until the watch is removed.
        if unsafe { sdl3::sys::events::SDL_AddEventWatch(Some(Self::capture), watcher.userdata()) }
        {
            Ok(watcher)
        } else {
            Err(sdl3::get_error().to_string())
        }
    }

    pub fn take(&self) -> Option<(f32, f32)> {
        self.state.position.lock().ok()?.take()
    }

    fn userdata(&self) -> *mut c_void {
        std::ptr::from_ref(self.state.as_ref()).cast_mut().cast()
    }

    unsafe extern "C" fn capture(
        userdata: *mut c_void,
        event: *mut sdl3::sys::events::SDL_Event,
    ) -> bool {
        use sdl3::sys::events::SDL_EVENT_DROP_FILE;

        // SAFETY: SDL provides a valid event and the registered watcher state.
        let event = unsafe { &*event };
        if unsafe { event.r#type } == SDL_EVENT_DROP_FILE.0 {
            // SAFETY: The checked event type selects the drop member of the union.
            let drop = unsafe { event.drop };
            let state = unsafe { &*userdata.cast::<DropPositionState>() };
            if drop.windowID.0 == state.window
                && let Ok(mut position) = state.position.lock()
            {
                *position = Some((drop.x, drop.y));
            }
        }
        true
    }
}

#[allow(unsafe_code)]
impl Drop for FileDropPosition {
    fn drop(&mut self) {
        // SAFETY: SDL removes the callback before the boxed state is dropped.
        unsafe { sdl3::sys::events::SDL_RemoveEventWatch(Some(Self::capture), self.userdata()) };
    }
}

/// Creates a `glow::Context` using SDL3's active OpenGL procedure loader.
#[allow(unsafe_code)]
pub fn create_glow_context(video: &VideoSubsystem) -> Result<Arc<glow::Context>, String> {
    video
        .gl_get_current_window_id()
        .map_err(|error| format!("no current OpenGL context: {error}"))?;
    // SAFETY: An OpenGL context is current on this thread (verified above) and
    // `SDL_GL_GetProcAddress` returns valid OpenGL entry points or null for `glow` to inspect.
    let gl = unsafe {
        glow::Context::from_loader_function(|name| match video.gl_get_proc_address(name) {
            Some(func) => func as *const c_void,
            None => ptr::null(),
        })
    };
    Ok(Arc::new(gl))
}

/// Blocks until previously submitted OpenGL commands complete.
#[allow(unsafe_code)]
pub fn gl_finish(gl: &glow::Context) {
    // SAFETY: `gl` represents an initialized OpenGL context current on this thread.
    unsafe {
        gl.finish();
    }
}

/// Queries `(vendor, renderer, version)` from the active OpenGL context.
#[allow(unsafe_code)]
pub fn gl_info(gl: &glow::Context) -> (String, String, String) {
    // SAFETY: `gl` represents an initialized OpenGL context current on this thread.
    unsafe {
        (
            gl.get_parameter_string(glow::VENDOR),
            gl.get_parameter_string(glow::RENDERER),
            gl.get_parameter_string(glow::VERSION),
        )
    }
}

/// A calendar date and time to the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// The local date and time from SDL, or `None` when SDL cannot give it.
#[allow(unsafe_code)]
pub fn local_time() -> Option<LocalTime> {
    use sdl3::sys::time::{SDL_DateTime, SDL_GetCurrentTime, SDL_TimeToDateTime};
    let mut ticks = 0;
    let mut date = SDL_DateTime::default();
    // SAFETY: both calls only write through the pointers to these locals.
    let ok =
        unsafe { SDL_GetCurrentTime(&mut ticks) && SDL_TimeToDateTime(ticks, &mut date, true) };
    let byte = |value: std::ffi::c_int| u8::try_from(value).ok();
    ok.then_some(())?;
    Some(LocalTime {
        year: date.year,
        month: byte(date.month)?,
        day: byte(date.day)?,
        hour: byte(date.hour)?,
        minute: byte(date.minute)?,
        second: byte(date.second)?,
    })
}

/// Sets UTF-8 text on the system clipboard.
#[allow(unsafe_code)]
pub fn set_clipboard_text(_video: &VideoSubsystem, text: &str) -> Result<(), String> {
    let c_text = CString::new(text)
        .map_err(|_| "clipboard text contains an interior NUL byte".to_owned())?;
    // SAFETY: Video subsystem is initialized on this thread and `c_text` is NUL-terminated.
    let ok = unsafe { SDL_SetClipboardText(c_text.as_ptr()) };
    if ok {
        Ok(())
    } else {
        Err(sdl3::get_error().to_string())
    }
}

/// Reads UTF-8 text from the system clipboard, returning `None` if no text is present.
#[allow(unsafe_code)]
pub fn get_clipboard_text(_video: &VideoSubsystem) -> Result<Option<String>, String> {
    // SAFETY: Video subsystem is initialized on this thread.
    let has_text = unsafe { SDL_HasClipboardText() };
    if !has_text {
        return Ok(None);
    }
    // SAFETY: Video subsystem is initialized on this thread; returned buffer is freed with `SDL_free`.
    let buf = unsafe { SDL_GetClipboardText() };
    if buf.is_null() {
        return Err(sdl3::get_error().to_string());
    }
    // SAFETY: `buf` is non-null and NUL-terminated per SDL_GetClipboardText contract.
    let text = unsafe { CStr::from_ptr(buf) }
        .to_string_lossy()
        .into_owned();
    // SAFETY: `buf` was allocated by SDL and must be released with `SDL_free`.
    unsafe {
        SDL_free(buf.cast());
    }
    Ok(Some(text))
}

struct ClipboardPayload {
    items: Vec<(CString, Vec<u8>)>,
}

/// Offers one or more MIME-typed payloads on the system clipboard.
#[allow(unsafe_code)]
pub fn set_clipboard_mime_data(
    _video: &VideoSubsystem,
    items: Vec<(CString, Vec<u8>)>,
) -> Result<(), String> {
    if items.is_empty() {
        return Err("at least one MIME payload is required".to_owned());
    }
    let payload = Box::new(ClipboardPayload { items });
    let mime_ptrs: Vec<*const c_char> = payload
        .items
        .iter()
        .map(|(mime, _)| mime.as_ptr())
        .collect();
    let count = mime_ptrs.len();
    let userdata = Box::into_raw(payload).cast::<c_void>();

    // SAFETY: Video subsystem is initialized (`_video`), `userdata` owns the `ClipboardPayload`
    // until `clipboard_cleanup_callback` frees it, and `mime_ptrs` stays valid for this call
    // (`SDL_SetClipboardData` copies the MIME list synchronously).
    let ok = unsafe {
        SDL_SetClipboardData(
            Some(clipboard_data_callback),
            Some(clipboard_cleanup_callback),
            userdata,
            mime_ptrs.as_ptr(),
            count,
        )
    };
    if ok {
        Ok(())
    } else {
        let error = sdl3::get_error().to_string();
        // SAFETY: Ensures any partially registered `clipboard_userdata` is cleaned up via callback.
        unsafe {
            SDL_ClearClipboardData();
        }
        Err(error)
    }
}

/// Returns `true` if the system clipboard has data for `mime_type`.
#[allow(unsafe_code)]
pub fn has_clipboard_mime_data(_video: &VideoSubsystem, mime_type: &CStr) -> bool {
    // SAFETY: Video subsystem is initialized and `mime_type` is NUL-terminated.
    unsafe { SDL_HasClipboardData(mime_type.as_ptr()) }
}

/// Retrieves clipboard bytes for `mime_type`, if available.
#[allow(unsafe_code)]
pub fn get_clipboard_mime_data(_video: &VideoSubsystem, mime_type: &CStr) -> Option<Vec<u8>> {
    let mut size: usize = 0;
    // SAFETY: Video subsystem is initialized, `mime_type` is NUL-terminated, and `size` is valid.
    let data = unsafe { SDL_GetClipboardData(mime_type.as_ptr(), &mut size) };
    if data.is_null() {
        return None;
    }
    let bytes = if size == 0 {
        Vec::new()
    } else {
        // SAFETY: `data` points to `size` readable bytes returned by `SDL_GetClipboardData`.
        unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) }.to_vec()
    };
    // SAFETY: `data` was allocated by SDL and must be freed via `SDL_free`.
    unsafe {
        SDL_free(data);
    }
    Some(bytes)
}

#[allow(unsafe_code)]
unsafe extern "C" fn clipboard_data_callback(
    userdata: *mut c_void,
    mime_type: *const c_char,
    size: *mut usize,
) -> *const c_void {
    if !size.is_null() {
        // SAFETY: `size` was checked non-null.
        unsafe { *size = 0 };
    }
    if userdata.is_null() || mime_type.is_null() || size.is_null() {
        return ptr::null();
    }
    // SAFETY: `userdata` is a live `ClipboardPayload` pointer until `clipboard_cleanup_callback` runs.
    let payload = unsafe { &*(userdata as *const ClipboardPayload) };
    // SAFETY: `mime_type` is non-null and NUL-terminated per SDL_ClipboardDataCallback contract.
    let requested = unsafe { CStr::from_ptr(mime_type) };
    for (mime, bytes) in &payload.items {
        if mime.as_c_str() == requested {
            // SAFETY: `size` was checked non-null.
            unsafe { *size = bytes.len() };
            return if bytes.is_empty() {
                ptr::null()
            } else {
                bytes.as_ptr().cast()
            };
        }
    }
    ptr::null()
}

#[allow(unsafe_code)]
unsafe extern "C" fn clipboard_cleanup_callback(userdata: *mut c_void) {
    if !userdata.is_null() {
        // SAFETY: `userdata` came from `Box::into_raw` in `set_clipboard_mime_data` and is freed once.
        unsafe {
            drop(Box::from_raw(userdata as *mut ClipboardPayload));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(unsafe_code)]
    fn clipboard_callbacks_return_matching_mime_and_free_once() {
        let payload = Box::new(ClipboardPayload {
            items: vec![
                (CString::new("image/png").unwrap(), vec![1, 2, 3, 4]),
                (CString::new("image/bmp").unwrap(), vec![5, 6]),
            ],
        });
        let raw = Box::into_raw(payload).cast::<c_void>();
        let mut size = 999usize;

        let png = CString::new("image/png").unwrap();
        let ptr = unsafe { clipboard_data_callback(raw, png.as_ptr(), &mut size) };
        assert!(!ptr.is_null());
        assert_eq!(size, 4);
        let slice = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), size) };
        assert_eq!(slice, &[1, 2, 3, 4]);

        let missing = CString::new("text/plain").unwrap();
        let missing_ptr = unsafe { clipboard_data_callback(raw, missing.as_ptr(), &mut size) };
        assert!(missing_ptr.is_null());
        assert_eq!(size, 0);

        let null_mime = unsafe { clipboard_data_callback(raw, ptr::null(), &mut size) };
        assert!(null_mime.is_null());
        assert_eq!(size, 0);

        unsafe {
            clipboard_cleanup_callback(raw);
            clipboard_cleanup_callback(ptr::null_mut());
        }
    }
}

#[cfg(test)]
mod time_tests {
    #[test]
    fn local_time_is_a_calendar_date() {
        let now = super::local_time().expect("SDL gives the local time");
        assert!(now.year >= 2024);
        assert!((1..=12).contains(&now.month));
        assert!((1..=31).contains(&now.day));
        assert!(now.hour < 24 && now.minute < 60 && now.second <= 60);
    }
}
