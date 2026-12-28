// SPDX-License-Identifier: GPL-2.0-only

//! The session recorder: a local log of what the user did, with screenshots, kept in a
//! `usage` folder so a problem can be compared with what led up to it. Frontends feed it
//! events and screenshots; the `summary` module and the `pixelee-session-summary` binary read
//! the recordings back.

mod clock;
mod event;
mod gate;
mod prefs;
mod prune;
mod recorder;
mod schedule;
pub mod summary;
mod worker;

pub use clock::{Clock, LocalTime, ManualClock};
pub use event::{
    Button, EditorPoint, Event, Mods, MouseKind, ShotReason, SiteContext, WidgetLevel, widget_path,
};
pub use gate::{RECORD_VAR, UITEST_DIR_VAR, blocked_by, blocked_by_env};
pub use prefs::{DEFAULT_MAX_SIZE_MB, MIN_SIZE_MB, RecorderPrefs};
pub use prune::{is_session_name, prune_sessions};
pub use recorder::{EVENTS_FILE, Recorder, SHOTS_DIR, SessionInfo};
pub use schedule::{DRAG_EVERY_MS, SHOT_DELAY_MS, SHOT_MIN_GAP_MS, ShotSchedule};
pub use worker::SHOT_QUEUE;
