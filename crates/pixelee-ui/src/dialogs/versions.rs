// SPDX-License-Identifier: GPL-2.0-only

//! The Save Version dialog and the Version History window.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use egui::{Color32, Context, Key, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2};
use pixelee_core::{Image, Sprite};
use pixelee_editor::Document;
use pixelee_editor::commands::versions::{NOTE_LIMIT, SaveVersionParams};
use pixelee_versions::{Stamp, VersionDiff, VersionEntry, VersionStorage, VersionStore};

/// How many diffs the History window keeps.
pub(crate) const DIFF_CACHE: usize = 32;
const PANEL: f32 = 160.0;
const CHECKER: f32 = 8.0;

/// The local time from SDL, or UTC from the system clock where SDL cannot give it.
pub(crate) fn now_stamp() -> Stamp {
    pixelee_platform::local_time()
        .and_then(|time| {
            Some(Stamp {
                year: u16::try_from(time.year).ok()?,
                month: time.month,
                day: time.day,
                hour: time.hour,
                minute: time.minute,
                second: time.second,
            })
        })
        .unwrap_or_else(|| {
            let seconds = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs());
            utc_stamp(seconds)
        })
}

/// The UTC date and time `seconds` after 1970-01-01.
pub(crate) fn utc_stamp(seconds: u64) -> Stamp {
    let days = i64::try_from(seconds / 86_400).unwrap_or(0);
    let rest = seconds % 86_400;
    // Days to a civil date, with March as the first month of the year.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    Stamp {
        year: u16::try_from(year).unwrap_or(u16::MAX),
        month: month as u8,
        day: day as u8,
        hour: (rest / 3_600) as u8,
        minute: (rest % 3_600 / 60) as u8,
        second: (rest % 60) as u8,
    }
}

/// What the Save Version dialog was answered with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SaveAnswer {
    Save(SaveVersionParams),
    Cancel,
}

/// The Save Version dialog of one document.
pub(crate) struct SaveVersionDialog {
    pub(crate) doc_id: usize,
    params: SaveVersionParams,
    text: String,
    focused: bool,
}

impl SaveVersionDialog {
    pub(crate) fn new(doc_id: usize, params: SaveVersionParams) -> Self {
        let mut dialog = Self {
            doc_id,
            text: String::new(),
            params,
            focused: false,
        };
        let text = dialog.params.dialog_text().to_owned();
        dialog.set_text(&text);
        dialog
    }

    #[cfg(test)]
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Types into the entry, which takes at most [`NOTE_LIMIT`] characters.
    pub(crate) fn set_text(&mut self, text: &str) {
        self.text = text.chars().take(NOTE_LIMIT).collect();
    }

    /// The parameters with the entry's text as the note.
    pub(crate) fn confirm(&self) -> SaveVersionParams {
        let mut params = self.params.clone();
        params.confirm_dialog(&self.text);
        params
    }

    pub(crate) fn show(&mut self, ctx: &Context) -> Option<SaveAnswer> {
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("save-version")).show(ctx, |ui| {
            ui.heading("Save Version");
            ui.label("Note / description for this version:");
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
                if ui.button("OK").clicked() {
                    answer = Some(SaveAnswer::Save(self.confirm()));
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(SaveAnswer::Cancel);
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
            answer = Some(SaveAnswer::Save(self.confirm()));
        }
        if answer.is_none() && escape {
            answer = Some(SaveAnswer::Cancel);
        }
        answer
    }
}

/// What the History window asks the desktop to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HistoryAction {
    Restore(i64),
    OpenCopy(i64),
    Delete(i64),
    Close,
}

/// A question the History window asks before acting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Confirm {
    Restore(i64),
    Delete(i64),
}

impl Confirm {
    pub(crate) fn text(self) -> String {
        match self {
            Self::Restore(id) => format!(
                "Restore version #{id:04}? Current unsaved changes will be backed up automatically before restoring."
            ),
            Self::Delete(id) => format!("Are you sure you want to delete version #{id:04}?"),
        }
    }

    fn button(self) -> &'static str {
        match self {
            Self::Restore(_) => "Restore",
            Self::Delete(_) => "Delete",
        }
    }
}

/// The key of a cached diff: version, frame and document revision.
type DiffKey = (i64, usize, u64);

struct CachedDiff {
    key: DiffKey,
    diff: VersionDiff,
    textures: Option<[TextureHandle; 3]>,
}

/// The Version History window of one saved document.
pub(crate) struct VersionHistory<S> {
    pub(crate) doc_id: usize,
    store: VersionStore<S>,
    path: PathBuf,
    entries: Vec<VersionEntry>,
    selected: Option<usize>,
    /// The compared frame, 0-based.
    frame: usize,
    snapshot: Option<(i64, Sprite)>,
    diffs: VecDeque<CachedDiff>,
    confirm: Option<Confirm>,
    error: Option<String>,
}

impl<S: VersionStorage> VersionHistory<S> {
    /// Opens the window on the versions in `store`, with the newest selected and the
    /// document's current frame compared.
    pub(crate) fn open(
        doc_id: usize,
        store: VersionStore<S>,
        path: PathBuf,
        doc: &Document,
    ) -> pixelee_codecs::Result<Self> {
        let mut history = Self {
            doc_id,
            store,
            path,
            entries: Vec::new(),
            selected: None,
            frame: usize::from(doc.frame()),
            snapshot: None,
            diffs: VecDeque::new(),
            confirm: None,
            error: None,
        };
        history.reload(doc)?;
        Ok(history)
    }

    /// Reads the list again, selects the newest version and clears the cache.
    pub(crate) fn reload(&mut self, doc: &Document) -> pixelee_codecs::Result<()> {
        self.entries = self.store.list()?;
        self.snapshot = None;
        self.diffs.clear();
        self.selected = None;
        if let Some(last) = self.entries.len().checked_sub(1) {
            self.select(last, doc);
        }
        Ok(())
    }

    pub(crate) fn store(&self) -> &VersionStore<S> {
        &self.store
    }

    pub(crate) fn store_mut(&mut self) -> &mut VersionStore<S> {
        &mut self.store
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    #[cfg(test)]
    pub(crate) fn entries(&self) -> &[VersionEntry] {
        &self.entries
    }

    pub(crate) fn labels(&self) -> Vec<String> {
        self.entries.iter().map(list_label).collect()
    }

    pub(crate) fn selected(&self) -> Option<&VersionEntry> {
        self.selected.and_then(|index| self.entries.get(index))
    }

    pub(crate) fn selected_id(&self) -> Option<i64> {
        self.selected().map(|entry| entry.id)
    }

    /// Selects row `index` and clamps the frame to the new count.
    pub(crate) fn select(&mut self, index: usize, doc: &Document) {
        if index < self.entries.len() {
            self.selected = Some(index);
            self.frame = self.frame.min(self.frame_count(doc) - 1);
        }
    }

    #[cfg(test)]
    pub(crate) fn frame(&self) -> usize {
        self.frame
    }

    /// The larger of the document's frame count, at least 1, and the selected version's.
    pub(crate) fn frame_count(&self, doc: &Document) -> usize {
        let version = self
            .selected()
            .map_or(0, |entry| usize::try_from(entry.frames).unwrap_or(0));
        doc.sprite().frames().len().max(version)
    }

    /// Moves the frame by `delta`, wrapping at both ends.
    pub(crate) fn step(&mut self, delta: isize, doc: &Document) {
        let count = self.frame_count(doc);
        self.frame = (self.frame + count).wrapping_add_signed(delta) % count;
    }

    pub(crate) fn stepper_label(&self, doc: &Document) -> String {
        format!("{} / {}", self.frame + 1, self.frame_count(doc))
    }

    #[cfg(test)]
    pub(crate) fn cached_diffs(&self) -> Vec<DiffKey> {
        self.diffs.iter().map(|cached| cached.key).collect()
    }

    #[cfg(test)]
    pub(crate) fn snapshot_id(&self) -> Option<i64> {
        self.snapshot.as_ref().map(|(id, _)| *id)
    }

    fn diff_index(&mut self, doc: &Document) -> pixelee_codecs::Result<Option<usize>> {
        let Some(id) = self.selected_id() else {
            return Ok(None);
        };
        let key = (id, self.frame, doc.session().revision());
        if let Some(index) = self.diffs.iter().position(|cached| cached.key == key) {
            return Ok(Some(index));
        }
        let version = match self.snapshot.take() {
            Some((loaded, sprite)) if loaded == id => sprite,
            _ => self.store.load_snapshot(id)?.sprite,
        };
        let diff = pixelee_versions::diff_sprites(&version, doc.sprite(), self.frame);
        self.snapshot = Some((id, version));
        let diff = diff?;
        if self.diffs.len() == DIFF_CACHE {
            self.diffs.pop_front();
        }
        self.diffs.push_back(CachedDiff {
            key,
            diff,
            textures: None,
        });
        Ok(Some(self.diffs.len() - 1))
    }

    /// The diff of the selected version against the document's current state at the compared
    /// frame, from the cache when it holds one.
    #[cfg(test)]
    pub(crate) fn diff(&mut self, doc: &Document) -> pixelee_codecs::Result<Option<&VersionDiff>> {
        let index = self.diff_index(doc)?;
        Ok(index.map(|index| &self.diffs[index].diff))
    }

    /// The titles of the version, current and diff panels.
    pub(crate) fn panel_titles(&self, diff: &VersionDiff) -> [String; 3] {
        let id = self.selected_id().unwrap_or_default();
        let frame = diff.compared_frame + 1;
        [
            format!("v{id:04} [F{frame}]"),
            format!("Now [F{frame}]"),
            format!("Diff ({}px)", diff.counts.changed),
        ]
    }

    /// The details under the panels, or the empty message.
    pub(crate) fn details(&self, diff: Option<&VersionDiff>) -> Vec<String> {
        let Some(entry) = self.selected() else {
            return vec!["No versions saved for this file yet.".into()];
        };
        let mut lines = vec![
            format!(
                "v{:04} ({}) [{}] | {}x{} | {}f/{}L | {:.1}KB",
                entry.id,
                entry.created,
                entry.author,
                entry.width,
                entry.height,
                entry.frames,
                entry.layers,
                entry.bytes as f64 / 1024.0
            ),
            format!("Note: {}", note_summary(&entry.note)),
        ];
        if let Some(diff) = diff {
            let counts = diff.counts;
            let percent = if counts.total == 0 {
                0.0
            } else {
                counts.changed as f64 * 100.0 / counts.total as f64
            };
            lines.push(format!(
                "Frame {} Diff: {} px ({percent:.1}%) [+{}/-{}/~{}]",
                diff.compared_frame + 1,
                counts.changed,
                counts.added,
                counts.removed,
                counts.modified
            ));
        }
        lines
    }

    #[cfg(test)]
    pub(crate) fn confirm(&self) -> Option<Confirm> {
        self.confirm
    }

    /// Asks before restoring the selected version.
    pub(crate) fn ask_restore(&mut self) {
        self.confirm = self.selected_id().map(Confirm::Restore);
    }

    /// Asks before deleting the selected version.
    pub(crate) fn ask_delete(&mut self) {
        self.confirm = self.selected_id().map(Confirm::Delete);
    }

    /// Answers the open question: yes gives its action, no changes nothing.
    pub(crate) fn answer(&mut self, yes: bool) -> Option<HistoryAction> {
        let confirm = self.confirm.take()?;
        yes.then_some(match confirm {
            Confirm::Restore(id) => HistoryAction::Restore(id),
            Confirm::Delete(id) => HistoryAction::Delete(id),
        })
    }

    /// Open Copy on the selected version.
    pub(crate) fn open_copy(&self) -> Option<HistoryAction> {
        self.selected_id().map(HistoryAction::OpenCopy)
    }

    /// A message shown in the window, such as a failed delete.
    pub(crate) fn set_error(&mut self, error: Option<String>) {
        self.error = error;
    }

    #[cfg(test)]
    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(crate) fn show(&mut self, ctx: &Context, doc: &Document) -> Option<HistoryAction> {
        let mut action = None;
        egui::Modal::new(egui::Id::unique("version-history")).show(ctx, |ui| {
            ui.heading("Version History & Visual Diff");
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(240.0);
                    egui::ScrollArea::vertical()
                        .max_height(PANEL + 120.0)
                        .show(ui, |ui| {
                            for (index, label) in self.labels().into_iter().enumerate() {
                                if ui
                                    .selectable_label(self.selected == Some(index), label)
                                    .clicked()
                                {
                                    self.select(index, doc);
                                }
                            }
                        });
                });
                ui.vertical(|ui| self.show_compare(ui, doc));
            });
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.separator();
            if let Some(confirm) = self.confirm {
                ui.label(confirm.text());
                ui.horizontal(|ui| {
                    if ui.button(confirm.button()).clicked() {
                        action = self.answer(true);
                    }
                    if ui.button("Cancel").clicked() {
                        self.answer(false);
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    let any = self.selected.is_some();
                    if ui.add_enabled(any, egui::Button::new("Restore")).clicked() {
                        self.ask_restore();
                    }
                    if ui
                        .add_enabled(any, egui::Button::new("Open Copy"))
                        .clicked()
                    {
                        action = self.open_copy();
                    }
                    if ui.add_enabled(any, egui::Button::new("Delete")).clicked() {
                        self.ask_delete();
                    }
                    if ui.button("Close").clicked() {
                        action = Some(HistoryAction::Close);
                    }
                });
            }
        });
        if action.is_none() && ctx.input(|input| input.key_pressed(Key::Escape)) {
            if self.confirm.is_some() {
                self.answer(false);
            } else {
                action = Some(HistoryAction::Close);
            }
        }
        action
    }

    fn show_compare(&mut self, ui: &mut Ui, doc: &Document) {
        let count = self.frame_count(doc);
        ui.horizontal(|ui| {
            if ui.add_enabled(count > 1, egui::Button::new("<")).clicked() {
                self.step(-1, doc);
            }
            ui.label(self.stepper_label(doc));
            if ui.add_enabled(count > 1, egui::Button::new(">")).clicked() {
                self.step(1, doc);
            }
        });
        let index = match self.diff_index(doc) {
            Ok(index) => index,
            Err(error) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("Could not compare: {error}"),
                );
                None
            }
        };
        let Some(index) = index else {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(PANEL * 3.0, PANEL), Sense::hover());
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Select version to compare",
                egui::TextStyle::Body.resolve(ui.style()),
                ui.visuals().weak_text_color(),
            );
            for line in self.details(None) {
                ui.label(line);
            }
            return;
        };
        let titles = self.panel_titles(&self.diffs[index].diff);
        let cached = &mut self.diffs[index];
        let textures = cached.textures.get_or_insert_with(|| {
            let diff = &cached.diff;
            [
                texture(ui.ctx(), "version_panel", &diff.version),
                texture(ui.ctx(), "current_panel", &diff.current),
                texture(ui.ctx(), "diff_panel", &diff.diff),
            ]
        });
        let textures = textures.clone();
        ui.horizontal(|ui| {
            for (title, texture) in titles.iter().zip(&textures) {
                ui.vertical(|ui| {
                    ui.label(title);
                    panel(ui, texture);
                });
            }
        });
        for line in self.details(Some(&self.diffs[index].diff)) {
            ui.label(line);
        }
    }
}

/// `vNNNN MM-DDTHH:MM - note`, or without ` - note` when there is none.
pub(crate) fn list_label(entry: &VersionEntry) -> String {
    let when = entry.created.get(5..16).unwrap_or(&entry.created);
    if entry.note.is_empty() {
        format!("v{:04} {when}", entry.id)
    } else {
        format!("v{:04} {when} - {}", entry.id, entry.note)
    }
}

/// The note, or "(none)", cut to 33 characters and "..." when longer than 36.
pub(crate) fn note_summary(note: &str) -> String {
    if note.is_empty() {
        "(none)".into()
    } else if note.chars().count() > 36 {
        format!("{}...", note.chars().take(33).collect::<String>())
    } else {
        note.into()
    }
}

/// The scale that fits a `width`×`height` picture in a square of `side`: down to fit, or up
/// by a whole number.
pub(crate) fn fit_scale(width: f32, height: f32, side: f32) -> f32 {
    if width <= 0.0 || height <= 0.0 {
        return 1.0;
    }
    let fit = (side / width).min(side / height);
    if fit >= 1.0 { fit.floor() } else { fit }
}

fn texture(ctx: &Context, name: &str, image: &Image) -> TextureHandle {
    let size = [usize::from(image.width()), usize::from(image.height())];
    ctx.load_texture(
        name,
        egui::ColorImage::from_rgba_unmultiplied(size, &image.to_bytes()),
        TextureOptions::NEAREST,
    )
}

fn panel(ui: &mut Ui, texture: &TextureHandle) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(PANEL), Sense::hover());
    let painter = ui.painter_at(rect);
    let cells = (PANEL / CHECKER) as usize;
    for y in 0..cells {
        for x in 0..cells {
            let color = if (x + y) % 2 == 0 {
                Color32::from_gray(0x99)
            } else {
                Color32::from_gray(0x66)
            };
            let min = rect.min + Vec2::new(x as f32, y as f32) * CHECKER;
            painter.rect_filled(Rect::from_min_size(min, Vec2::splat(CHECKER)), 0.0, color);
        }
    }
    let size = texture.resolution_vec2();
    let shown = size * fit_scale(size.x, size.y, PANEL);
    painter.image(
        texture.id(),
        Rect::from_center_size(rect.center(), shown),
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_codecs::Project;
    use pixelee_core::{Depth, Rgba};
    use pixelee_editor::commands::versions::save_version;
    use pixelee_versions::MemoryStorage;

    const RED: Rgba = [255, 0, 0, 255];
    const BLUE: Rgba = [0, 0, 255, 255];

    fn filled(color: Rgba, frames: usize) -> Sprite {
        let mut image = Image::blank(4, 3, Depth::Rgba, 0).unwrap();
        image.fill_pixel(&color);
        let mut sprite = Sprite::from_image(image).unwrap();
        for index in 1..frames {
            sprite.insert_frame(index as u16, 100, Some(0)).unwrap();
        }
        sprite
    }

    fn at(second: u8) -> Stamp {
        Stamp {
            year: 2026,
            month: 12,
            day: 28,
            hour: 10,
            minute: 5,
            second,
        }
    }

    fn save(store: &mut VersionStore<MemoryStorage>, doc: &Document, note: &str) -> i64 {
        let params = SaveVersionParams::new(Some(note), None, Some("false"));
        save_version(store, doc, &params, at(1)).unwrap().id
    }

    fn history(doc: &Document, notes: &[&str]) -> VersionHistory<MemoryStorage> {
        let mut store = VersionStore::new(MemoryStorage::new(), "doc.aseprite");
        for note in notes {
            save(&mut store, doc, note);
        }
        VersionHistory::open(7, store, PathBuf::from("doc.aseprite"), doc).unwrap()
    }

    #[test]
    fn version_history_list_labels_and_selection() {
        let doc = Document::new(Project::new(filled(RED, 1)));
        let long = "a note that is much longer than thirty-six characters";
        let history = history(&doc, &["", "shading", long]);
        assert_eq!(
            history.labels(),
            [
                "v0001 12-28T10:05".to_owned(),
                "v0002 12-28T10:05 - shading".to_owned(),
                format!("v0003 12-28T10:05 - {long}"),
            ]
        );
        assert_eq!(history.selected_id(), Some(3));
        assert_eq!(note_summary(""), "(none)");
        assert_eq!(note_summary(&"b".repeat(36)), "b".repeat(36));
        assert_eq!(
            note_summary(&"b".repeat(37)),
            format!("{}...", "b".repeat(33))
        );
        let entry = VersionEntry {
            created: "short".into(),
            ..history.entries()[0].clone()
        };
        assert_eq!(list_label(&entry), "v0001 short");
    }

    #[test]
    fn version_history_diff_panel_titles() {
        let mut doc = Document::new(Project::new(filled(RED, 1)));
        let mut history = history(&doc, &["red"]);
        doc.replace_sprite(filled(BLUE, 1)).unwrap().unwrap();
        let diff = history.diff(&doc).unwrap().unwrap().clone();
        assert_eq!(diff.counts.changed, 12);
        assert_eq!(
            history.panel_titles(&diff),
            ["v0001 [F1]", "Now [F1]", "Diff (12px)"].map(String::from)
        );
        let details = history.details(Some(&diff));
        let entry = &history.entries()[0];
        assert_eq!(
            details[0],
            format!(
                "v0001 (2026-12-28T10:05:01) [user] | 4x3 | 1f/1L | {:.1}KB",
                entry.bytes as f64 / 1024.0
            )
        );
        assert_eq!(details[1], "Note: red");
        assert_eq!(details[2], "Frame 1 Diff: 12 px (100.0%) [+0/-0/~12]");
        let mut half = diff.clone();
        half.counts.changed = 1;
        half.counts.total = 8;
        half.counts.added = 2;
        half.counts.removed = 3;
        half.counts.modified = 4;
        half.compared_frame = 2;
        assert_eq!(
            history.details(Some(&half))[2],
            "Frame 3 Diff: 1 px (12.5%) [+2/-3/~4]"
        );
        half.counts.total = 0;
        assert!(history.details(Some(&half))[2].contains("(0.0%)"));
        assert_eq!(history.details(None).len(), 2);
    }

    #[test]
    fn version_history_frame_stepper_wraps() {
        let mut doc = Document::new(Project::new(filled(RED, 3)));
        doc.set_frame(2);
        let mut history = history(&doc, &["three"]);
        assert_eq!(history.stepper_label(&doc), "3 / 3");
        history.step(1, &doc);
        assert_eq!(history.stepper_label(&doc), "1 / 3");
        history.step(-1, &doc);
        assert_eq!(history.stepper_label(&doc), "3 / 3");
        history.step(-1, &doc);
        assert_eq!(history.frame(), 1);
        // A shorter document still steps through the version's frames.
        let short = Document::new(Project::new(filled(RED, 1)));
        assert_eq!(history.frame_count(&short), 3);
        let mut one = self::history(&short, &["one"]);
        assert_eq!(one.stepper_label(&short), "1 / 1");
        one.step(1, &short);
        one.step(-1, &short);
        assert_eq!(one.frame(), 0);
        // Selecting a version with fewer frames clamps the frame.
        let mut store = VersionStore::new(MemoryStorage::new(), "doc.aseprite");
        save(&mut store, &doc, "three");
        save(&mut store, &short, "one");
        let mut mixed = VersionHistory::open(1, store, PathBuf::new(), &short).unwrap();
        mixed.select(0, &short);
        mixed.step(-1, &short);
        assert_eq!(mixed.frame(), 2);
        mixed.select(1, &short);
        assert_eq!(mixed.stepper_label(&short), "1 / 1");
        mixed.select(5, &short);
        assert_eq!(mixed.selected_id(), Some(2));
    }

    #[test]
    fn version_history_diff_cache_evicts_oldest() {
        let doc = Document::new(Project::new(filled(RED, 40)));
        let mut history = history(&doc, &["a", "b"]);
        let revision = doc.session().revision();
        history.diff(&doc).unwrap();
        assert_eq!(history.snapshot_id(), Some(2));
        assert_eq!(history.cached_diffs(), [(2, 0, revision)]);
        history.diff(&doc).unwrap();
        assert_eq!(history.cached_diffs().len(), 1);
        for _ in 0..DIFF_CACHE {
            history.step(1, &doc);
            history.diff(&doc).unwrap();
        }
        let keys = history.cached_diffs();
        assert_eq!(keys.len(), DIFF_CACHE);
        assert_eq!(keys[0], (2, 1, revision));
        assert_eq!(keys[DIFF_CACHE - 1], (2, DIFF_CACHE, revision));
        history.select(0, &doc);
        history.diff(&doc).unwrap();
        assert_eq!(history.snapshot_id(), Some(1));
        history.reload(&doc).unwrap();
        assert!(history.cached_diffs().is_empty());
        assert_eq!(history.snapshot_id(), None);
    }

    #[test]
    fn version_history_uses_unsaved_state() {
        let mut doc = Document::new(Project::new(filled(RED, 1)));
        let mut history = history(&doc, &["red"]);
        assert_eq!(history.diff(&doc).unwrap().unwrap().counts.changed, 0);
        doc.replace_sprite(filled(BLUE, 1)).unwrap().unwrap();
        assert_eq!(history.diff(&doc).unwrap().unwrap().counts.changed, 12);
        assert_eq!(history.cached_diffs().len(), 2);
        // Each version is compared with its own snapshot.
        let params = SaveVersionParams::new(Some("blue"), None, Some("false"));
        save_version(history.store_mut(), &doc, &params, at(2)).unwrap();
        history.reload(&doc).unwrap();
        assert_eq!(history.diff(&doc).unwrap().unwrap().counts.changed, 0);
        history.select(0, &doc);
        assert_eq!(history.diff(&doc).unwrap().unwrap().counts.changed, 12);
        assert_eq!(history.snapshot_id(), Some(1));
    }

    #[test]
    fn version_history_confirmations() {
        let doc = Document::new(Project::new(filled(RED, 1)));
        let mut history = history(&doc, &["a", "b"]);
        history.ask_restore();
        assert_eq!(history.confirm(), Some(Confirm::Restore(2)));
        assert_eq!(
            Confirm::Restore(2).text(),
            "Restore version #0002? Current unsaved changes will be backed up automatically before restoring."
        );
        assert_eq!(history.answer(false), None);
        assert_eq!(history.confirm(), None);
        history.ask_restore();
        assert_eq!(history.answer(true), Some(HistoryAction::Restore(2)));
        history.select(0, &doc);
        history.ask_delete();
        assert_eq!(
            history.confirm().map(Confirm::text).as_deref(),
            Some("Are you sure you want to delete version #0001?")
        );
        assert_eq!(history.answer(true), Some(HistoryAction::Delete(1)));
        assert_eq!(history.answer(true), None);
        assert_eq!(history.open_copy(), Some(HistoryAction::OpenCopy(1)));
        assert_eq!(history.path(), Path::new("doc.aseprite"));
    }

    #[test]
    fn version_history_empty_store() {
        let doc = Document::new(Project::new(filled(RED, 1)));
        let mut history = history(&doc, &[]);
        assert!(history.labels().is_empty());
        assert_eq!(history.selected_id(), None);
        assert_eq!(
            history.details(None),
            ["No versions saved for this file yet.".to_owned()]
        );
        assert!(history.diff(&doc).unwrap().is_none());
        history.ask_restore();
        history.ask_delete();
        assert_eq!(history.confirm(), None);
        assert_eq!(history.open_copy(), None);
        assert_eq!(history.frame_count(&doc), 1);
    }

    #[test]
    fn save_version_dialog_entry_limits() {
        let mut dialog = SaveVersionDialog::new(3, SaveVersionParams::default());
        assert_eq!(dialog.text(), "");
        dialog.set_text(&"n".repeat(300));
        assert_eq!(dialog.text().chars().count(), NOTE_LIMIT);
        assert_eq!(dialog.confirm().note, "n".repeat(NOTE_LIMIT));
        let given = SaveVersionParams::new(Some("from script"), Some("agent"), None);
        let dialog = SaveVersionDialog::new(3, given);
        assert_eq!(dialog.text(), "from script");
        assert_eq!(dialog.confirm().author, "agent");
    }

    #[test]
    fn fit_scale_fits_down_and_whole_numbers_up() {
        assert_eq!(fit_scale(4.0, 3.0, 160.0), 40.0);
        assert_eq!(fit_scale(50.0, 30.0, 160.0), 3.0);
        assert_eq!(fit_scale(320.0, 160.0, 160.0), 0.5);
        assert_eq!(fit_scale(160.0, 160.0, 160.0), 1.0);
        assert_eq!(fit_scale(0.0, 3.0, 160.0), 1.0);
        assert_eq!(fit_scale(3.0, 0.0, 160.0), 1.0);
    }

    #[test]
    fn utc_stamp_converts_epoch_seconds() {
        let stamp = |s| {
            let t = utc_stamp(s);
            (t.year, t.month, t.day, t.hour, t.minute, t.second)
        };
        assert_eq!(stamp(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(stamp(951_782_400), (2000, 2, 29, 0, 0, 0));
        assert_eq!(stamp(1_798_761_599), (2026, 12, 31, 23, 59, 59));
        assert_eq!(stamp(1_709_251_199), (2024, 2, 29, 23, 59, 59));
        let now = now_stamp();
        assert!(now.year >= 2024 && (1..=12).contains(&now.month));
    }
}
