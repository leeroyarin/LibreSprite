// SPDX-License-Identifier: GPL-2.0-only

//! Entering and leaving the Six Surface studio, the panel that is active, and the status tips.

use std::path::{Path, PathBuf};

use pixelee_codecs::Result;
use pixelee_core::{Depth, Mask, Rgba, Selection, Sprite};
use pixelee_editor::easymetric::{ROOT_KEY, Seed, object_layers, unify_tip};
use pixelee_editor::tools::Symmetry;
use pixelee_editor::{Document, Feedback, Point, Tool};
use pixelee_model3d::Face;
use pixelee_model3d::project::has_embedded_model;

use super::layout::StudioLayout;
use super::panel::PanelView;
use super::routing::{face_mask, face_rect, face_symmetry, panel_layer};

/// The Easymetric Studio command, also on Alt+F7.
pub const STUDIO_COMMAND: &str = "Easymetric 6-Surface Live Studio";
pub const STUDIO_MENU: &str = "&Easymetric 6-Surface Mode (Real-Time)";
pub const STUDIO_SHORTCUT: &str = "Alt+F7";
pub const MODEL_STUDIO_COMMAND: &str = "Easymetric Model Studio";
pub const MODEL_STUDIO_MENU: &str = "Easymetric &Model Studio";
pub const ENTRY_TIP: &str = "Easymetric 6-Surface Studio: 4-Column Workspace Grid Active";
pub const CLOSE_TIP: &str = "Easymetric Studio: Switched to standard view";
pub const HIDDEN_BASE_TIP: &str = "Surface_Base is hidden - panels show the depth map only. \
                                   Click its eye in the timeline to show it again.";
pub const CLAMP_TIP: &str = "Views clamped to Base sheet silhouette";
pub const CRASH_REPORT: &str = "previous Easymetric session ended unexpectedly";

/// A status bar tip and how long it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tip {
    pub text: String,
    pub millis: u32,
}

impl Tip {
    fn new(text: impl Into<String>, millis: u32) -> Self {
        Self {
            text: text.into(),
            millis,
        }
    }
}

/// The two studios.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudioKind {
    Surfaces,
    Model,
}

/// What Easymetric Studio does on a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    Open(StudioKind),
    /// Closes the open studio and shows [`CLOSE_TIP`].
    Close,
}

/// Easymetric Studio toggles: it closes an open studio, and otherwise opens the Model Studio
/// for a sprite with an embedded GLB and the Six Surface studio for any other.
pub fn studio_toggle(open: Option<StudioKind>, sprite: &Sprite) -> Toggle {
    match open {
        Some(_) => Toggle::Close,
        None if has_embedded_model(sprite) => Toggle::Open(StudioKind::Model),
        None => Toggle::Open(StudioKind::Surfaces),
    }
}

/// Easymetric Studio needs a document.
pub fn studio_enabled(has_document: bool) -> bool {
    has_document
}

/// Easymetric Model Studio needs the UI and a document. It replaces an open studio.
pub fn model_studio_enabled(ui: bool, has_document: bool) -> bool {
    ui && has_document
}

/// The tip [`CLOSE_TIP`] shows for.
pub fn close_tip() -> Tip {
    Tip::new(CLOSE_TIP, 1200)
}

/// Frontend preferences the studio changes while it is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostPrefs {
    pub zoom_with_wheel: bool,
    pub show_slices: bool,
    pub show_layer_edges: bool,
}

impl HostPrefs {
    /// The values while the studio is open: the wheel zooms, and slices and layer edges hide.
    pub fn in_studio(self) -> Self {
        Self {
            zoom_with_wheel: true,
            show_slices: false,
            show_layer_edges: false,
        }
    }
}

/// What entering the studio produced.
pub struct Entry {
    pub studio: SurfaceStudio,
    /// The preferences to use while the studio is open.
    pub prefs: HostPrefs,
    pub tip: Tip,
    /// [`CRASH_REPORT`] when an earlier session left its marker.
    pub crash: Option<&'static str>,
}

/// What leaving the studio gives back to the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exit {
    /// The preferences from before the studio.
    pub prefs: HostPrefs,
    /// The floating Preview & Fields window was open and is docked.
    pub closed_window: bool,
    /// Linked columns whose lower faces get synced.
    pub sync_columns: Vec<usize>,
}

/// The open Six Surface studio of one document.
pub struct SurfaceStudio {
    pub layout: StudioLayout,
    pub panels: [PanelView; 6],
    object: String,
    active: Option<Face>,
    face_flags: [(bool, bool); 6],
    saved_prefs: HostPrefs,
    saved_symmetry: Symmetry,
    saved_selection: Selection,
    marker: Option<PathBuf>,
    timer: bool,
    exited: bool,
    base_tip_shown: bool,
    silhouette: Option<u64>,
}

impl SurfaceStudio {
    /// Opens the studio on `doc`. The sheets are set up with the starter pattern and older
    /// objects share one model space, as undo steps. `marker` is the crash marker file, and
    /// `now` the text written to it.
    pub fn enter(
        doc: &mut Document,
        prefs: HostPrefs,
        marker: Option<&Path>,
        now: &str,
    ) -> Result<Entry> {
        doc.setup_six_surfaces(Seed::Starter)?;
        let (unified, _) = doc.session_mut().unify_surface_objects()?;
        let tip = match unified {
            Some(model) => Tip::new(unify_tip(model), 4000),
            None => Tip::new(ENTRY_TIP, 1500),
        };
        let mut crash = None;
        if let Some(path) = marker {
            if path.exists() {
                crash = Some(CRASH_REPORT);
            }
            let _ = std::fs::write(path, format!("{now}\n"));
        }
        let symmetry = doc.symmetry();
        let studio = Self {
            layout: StudioLayout::default(),
            panels: Default::default(),
            object: ROOT_KEY.to_owned(),
            active: None,
            face_flags: [(symmetry.horizontal, symmetry.vertical); 6],
            saved_prefs: prefs,
            saved_symmetry: symmetry,
            saved_selection: doc.sprite().selection().clone(),
            marker: marker.map(Path::to_path_buf),
            timer: true,
            exited: false,
            base_tip_shown: false,
            silhouette: None,
        };
        studio.point_panels(doc, false);
        Ok(Entry {
            studio,
            prefs: prefs.in_studio(),
            tip,
            crash,
        })
    }

    /// The object the panels edit.
    pub fn object(&self) -> &str {
        &self.object
    }

    pub fn active_face(&self) -> Option<Face> {
        self.active
    }

    pub fn is_open(&self) -> bool {
        !self.exited
    }

    /// Whether the 33 ms poll timer runs.
    pub fn timer_running(&self) -> bool {
        self.timer
    }

    /// The X and Y symmetry flags of a panel.
    pub fn face_flags(&self, face: Face) -> (bool, bool) {
        self.face_flags[face.index()]
    }

    /// Sets a panel's symmetry flags; the active panel applies them at once.
    pub fn set_face_flags(&mut self, doc: &mut Document, face: Face, flags: (bool, bool)) {
        self.face_flags[face.index()] = flags;
        if self.active == Some(face) {
            let rect = face_rect(doc.sprite(), &self.object, face);
            doc.set_symmetry(face_symmetry(flags, rect));
        }
    }

    /// Points every panel at the sheet the user chose, keeping any other layer.
    pub fn follow_layer(&self, doc: &mut Document) {
        self.point_panels(doc, true);
    }

    /// On entry a layer that is not a sheet gives way to Texture.
    fn point_panels(&self, doc: &mut Document, keep: bool) {
        let face = self.active.unwrap_or(Face::Top);
        let chosen = doc.layer();
        let current = if keep { chosen } else { None };
        if let Some(layer) = panel_layer(doc.sprite(), &self.object, face, chosen, current) {
            doc.set_layer(layer);
        }
    }

    /// Makes `face` the active panel, or none. A new active face sets its rect as the mask
    /// without an undo step, unless the shown mask is already inside it, and applies its
    /// symmetry at the face centre. With no active panel the entry symmetry returns. Nothing
    /// changes while a gesture is open; returns whether the activation happened.
    pub fn activate(&mut self, doc: &mut Document, face: Option<Face>) -> bool {
        if self.exited || doc.gesture_open() {
            return false;
        }
        if face == self.active {
            return true;
        }
        self.active = face;
        let Some(face) = face else {
            doc.set_symmetry(self.saved_symmetry);
            return true;
        };
        let rect = face_rect(doc.sprite(), &self.object, face);
        if let Some(mask) = face_mask(doc.selection(), rect) {
            doc.set_selection_quietly(Selection {
                mask: Mask::from_rect(mask),
                visible: true,
            });
        }
        doc.set_symmetry(face_symmetry(self.face_flags[face.index()], rect));
        true
    }

    /// A press in panel `face`: it becomes active first, so the first click both activates
    /// and draws.
    pub fn press(
        &mut self,
        doc: &mut Document,
        face: Face,
        tool: &mut dyn Tool,
        at: Point,
        color: Rgba,
    ) -> Result<Feedback> {
        self.activate(doc, Some(face));
        doc.press(tool, at, color)
    }

    /// The poll: the hidden-Base reminder once per hide, and the clamp tip when the Base
    /// silhouette changes.
    pub fn poll(&mut self, doc: &Document) -> Vec<Tip> {
        let mut tips = Vec::new();
        if self.exited {
            return tips;
        }
        let sprite = doc.sprite();
        let base = object_layers(sprite, &self.object).base;
        let hidden = base
            .and_then(|id| sprite.layer(id))
            .is_some_and(|layer| !layer.visible());
        if hidden {
            if !self.base_tip_shown {
                tips.push(Tip::new(HIDDEN_BASE_TIP, 4000));
                self.base_tip_shown = true;
            }
        } else {
            self.base_tip_shown = false;
        }
        if let Some(hash) = silhouette_hash(sprite, &self.object, doc.frame()) {
            if self.silhouette.is_some_and(|last| last != hash) {
                tips.push(Tip::new(CLAMP_TIP, 1000));
            }
            self.silhouette = Some(hash);
        }
        tips
    }

    /// Leaves the studio. It runs once: later calls return `None`.
    pub fn exit(&mut self, doc: &mut Document) -> Option<Exit> {
        if self.exited {
            return None;
        }
        self.exited = true;
        self.timer = false;
        let closed_window = self.layout.floating();
        self.layout.dock();
        if let Some(marker) = &self.marker {
            let _ = std::fs::remove_file(marker);
        }
        doc.finish();
        doc.set_symmetry(self.saved_symmetry);
        doc.set_selection_quietly(self.saved_selection.clone());
        self.active = None;
        let linked = self.layout.linked();
        Some(Exit {
            prefs: self.saved_prefs,
            closed_window,
            sync_columns: (0..3).filter(|&c| linked[c]).collect(),
        })
    }
}

/// FNV-1a over "alpha above 16" of the Base sheet in every face, or `None` without Base.
pub fn silhouette_hash(sprite: &Sprite, key: &str, frame: u16) -> Option<u64> {
    let base = object_layers(sprite, key).base?;
    let cel = sprite.cel(frame, base);
    let image = sprite.image(frame, base);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for face in Face::ALL {
        let rect = face_rect(sprite, key, face);
        for v in 0..i32::from(rect.h) {
            for u in 0..i32::from(rect.w) {
                let alpha = cel.zip(image).and_then(|(cel, image)| {
                    let x = u16::try_from(rect.x + u - i32::from(cel.x)).ok()?;
                    let y = u16::try_from(rect.y + v - i32::from(cel.y)).ok()?;
                    let pixel = image.pixel(x, y)?;
                    Some(match image.depth() {
                        Depth::Rgba => pixel[3],
                        Depth::Grayscale => pixel[1],
                        Depth::Indexed => {
                            if pixel[0] == sprite.transparent {
                                0
                            } else {
                                255
                            }
                        }
                    })
                });
                hash ^= u64::from(alpha.unwrap_or(0) > 16);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    Some(hash)
}
