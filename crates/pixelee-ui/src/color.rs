// SPDX-License-Identifier: GPL-2.0-only

mod selector;

use std::collections::{BTreeSet, HashMap};

use egui::{Color32, Context, Id, Modal, PointerButton, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use pixelee_core::{Depth, PaletteEntry, Rgba};
use pixelee_editor::{
    Document,
    commands::palette::{MAX_PALETTE_SIZE, PaletteCommand},
};
use selector::Selector;

pub(crate) const COLORS: [Rgba; 16] = [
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

pub(crate) enum Action {
    Edit(PaletteCommand),
    Transparent(u8),
    Remap(Vec<PaletteEntry>),
}

pub(crate) struct ColorPanel {
    foreground: Rgba,
    background: Rgba,
    picks: HashMap<usize, (u16, usize)>,
    remap: HashMap<usize, Remap>,
    dialog: Option<Dialog>,
    selector: Selector,
}

impl Default for ColorPanel {
    fn default() -> Self {
        Self {
            foreground: COLORS[4],
            background: [0, 0, 0, 255],
            picks: HashMap::new(),
            remap: HashMap::new(),
            dialog: None,
            selector: Selector::default(),
        }
    }
}

impl ColorPanel {
    pub(crate) fn foreground(&self) -> Rgba {
        self.foreground
    }

    pub(crate) fn background(&self) -> Rgba {
        self.background
    }

    pub(crate) fn set_foreground(&mut self, color: Rgba) {
        self.foreground = color;
    }

    pub(crate) fn set_background(&mut self, color: Rgba) {
        self.background = color;
    }

    pub(crate) fn swap(&mut self) {
        std::mem::swap(&mut self.foreground, &mut self.background);
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, doc_id: usize, doc: &Document) -> Option<Action> {
        let mut action = None;
        let palette = doc.sprite().palette(doc.frame());
        let fallback = default_palette();
        let use_fallback = palette.is_empty();
        let entries = if use_fallback { &fallback[..] } else { palette };
        let mut foreground = self.foreground;
        let mut background = self.background;
        ui.horizontal_wrapped(|ui| {
            ui.heading("Palette");
            if ui
                .small_button("Edit")
                .on_hover_text("Edit palette")
                .clicked()
            {
                self.open_editor(doc_id, doc);
            }
            if ui
                .small_button("+ Color")
                .on_hover_text("Add foreground color")
                .clicked()
            {
                action = Some(self.add_foreground(doc));
            }
        });
        ui.horizontal_wrapped(|ui| {
            if color_button(ui, "Foreground", self.foreground) {
                self.dialog = Some(Dialog::Pick(ColorDraft::new(
                    doc_id,
                    false,
                    self.foreground,
                )));
            }
            if color_button(ui, "Background", self.background) {
                self.dialog = Some(Dialog::Pick(ColorDraft::new(doc_id, true, self.background)));
            }
            if ui.small_button("Swap").clicked() {
                self.swap();
                foreground = self.foreground;
                background = self.background;
            }
        });
        let transparent = (!use_fallback && doc.sprite().depth == Depth::Indexed)
            .then_some(usize::from(doc.sprite().transparent));
        let hit = swatches(ui, ("palette", doc_id), entries, 126.0, |index, entry| {
            Mark {
                primary: entry.color == foreground,
                secondary: entry.color == background,
                transparent: transparent == Some(index),
            }
        });
        if let Some(hit) = hit {
            self.picks
                .insert(doc_id, (doc.sprite().palette_frame(doc.frame()), hit.index));
            match hit.button {
                PointerButton::Primary => self.set_foreground(entries[hit.index].color),
                PointerButton::Secondary => self.set_background(entries[hit.index].color),
                PointerButton::Middle if transparent.is_some() => {
                    action = u8::try_from(hit.index).ok().map(Action::Transparent);
                }
                _ => {}
            }
        }
        if let Some(remap) = self.remap.get(&doc_id)
            && remap.matches(doc, doc.session().revision())
            && ui.small_button("Remap indexed pixels").clicked()
        {
            action = Some(Action::Remap(remap.before.clone()));
        }
        action
    }

    pub(crate) fn add_foreground(&self, doc: &Document) -> Action {
        let color = self.foreground;
        let command = if doc.sprite().palette(doc.frame()).is_empty() {
            let mut entries = default_palette().to_vec();
            if !entries.iter().any(|entry| entry.color == color) {
                entries.push(PaletteEntry { color, name: None });
            }
            PaletteCommand::Set(entries)
        } else {
            PaletteCommand::Add(color)
        };
        Action::Edit(command)
    }

    pub(crate) fn track_palette_edit(
        &mut self,
        doc_id: usize,
        doc: &Document,
        previous_revision: u64,
        before: Vec<PaletteEntry>,
    ) {
        if doc.sprite().depth != Depth::Indexed {
            self.clear_remap(doc_id);
            return;
        }
        if let Some(remap) = self.remap.get_mut(&doc_id)
            && remap.matches(doc, previous_revision)
        {
            remap.revision = doc.session().revision();
        } else if before.is_empty() {
            self.clear_remap(doc_id);
        } else {
            self.remap.insert(
                doc_id,
                Remap {
                    palette_frame: doc.sprite().palette_frame(doc.frame()),
                    revision: doc.session().revision(),
                    before,
                },
            );
        }
    }

    pub(crate) fn clear_remap(&mut self, doc_id: usize) {
        self.remap.remove(&doc_id);
    }

    pub(crate) fn editor_open(&self) -> bool {
        self.dialog.is_some()
    }

    pub(crate) fn open_editor(&mut self, doc_id: usize, doc: &Document) {
        let frame = doc.frame();
        let selected = self
            .picks
            .get(&doc_id)
            .filter(|(key, _)| *key == doc.sprite().palette_frame(frame))
            .map(|&(_, index)| index)
            .or_else(|| {
                doc.sprite()
                    .palette(frame)
                    .iter()
                    .position(|entry| entry.color == self.foreground)
            })
            .unwrap_or(0);
        self.dialog = Some(Dialog::Palette(PaletteDraft::new(doc_id, doc, selected)));
    }

    pub(crate) fn forget_document(&mut self, doc_id: usize) {
        self.picks.remove(&doc_id);
        self.clear_remap(doc_id);
        if self
            .dialog
            .as_ref()
            .is_some_and(|dialog| dialog.document() == doc_id)
        {
            self.dialog = None;
        }
    }

    pub(crate) fn dialog(
        &mut self,
        ctx: &Context,
        doc_id: usize,
        doc: &Document,
    ) -> Option<Action> {
        let mut dialog = self.dialog.take()?;
        if !dialog.matches(doc_id, doc) {
            return None;
        }
        let title = match &dialog {
            Dialog::Palette(_) => "Edit palette",
            Dialog::Pick(draft) if draft.background => "Background color",
            Dialog::Pick(_) => "Foreground color",
        };
        let response = Modal::new(Id::unique("palette_color_editor")).show(ctx, |ui| {
            ui.set_min_width(245.0);
            ui.heading(title);
            egui::ScrollArea::vertical()
                .auto_shrink([false, true])
                .max_height((ctx.content_rect().height() - 145.0).clamp(80.0, 465.0))
                .show(ui, |ui| match &mut dialog {
                    Dialog::Palette(draft) => draft.show(ui, &mut self.selector, self.foreground),
                    Dialog::Pick(draft) => {
                        self.selector.show(ui, &mut draft.color);
                    }
                });
            ui.horizontal(|ui| {
                let apply = ui.button("Apply").clicked();
                if ui.button("Cancel").clicked() {
                    ui.close();
                }
                apply
            })
            .inner
        });
        if response.inner {
            return match dialog {
                Dialog::Palette(draft) => draft.apply(doc).map(Action::Edit),
                Dialog::Pick(draft) => {
                    if draft.background {
                        self.set_background(draft.color);
                    } else {
                        self.set_foreground(draft.color);
                    }
                    None
                }
            };
        }
        if !response.should_close() {
            self.dialog = Some(dialog);
        }
        None
    }
}

struct Remap {
    palette_frame: u16,
    revision: u64,
    before: Vec<PaletteEntry>,
}

impl Remap {
    fn matches(&self, doc: &Document, revision: u64) -> bool {
        (self.palette_frame, self.revision) == (doc.sprite().palette_frame(doc.frame()), revision)
    }
}

enum Dialog {
    Palette(PaletteDraft),
    Pick(ColorDraft),
}

impl Dialog {
    fn document(&self) -> usize {
        match self {
            Self::Palette(draft) => draft.document,
            Self::Pick(draft) => draft.document,
        }
    }

    fn matches(&self, document: usize, doc: &Document) -> bool {
        self.document() == document
            && match self {
                Self::Palette(draft) => {
                    (draft.revision, draft.frame) == (doc.session().revision(), doc.frame())
                }
                Self::Pick(_) => true,
            }
    }
}

struct ColorDraft {
    document: usize,
    background: bool,
    color: Rgba,
}

impl ColorDraft {
    fn new(document: usize, background: bool, color: Rgba) -> Self {
        Self {
            document,
            background,
            color,
        }
    }
}

struct PaletteDraft {
    document: usize,
    revision: u64,
    frame: u16,
    entries: Vec<PaletteEntry>,
    selected: BTreeSet<usize>,
    anchor: usize,
    size: usize,
}

impl PaletteDraft {
    fn new(document: usize, doc: &Document, selected: usize) -> Self {
        let frame = doc.frame();
        let palette = doc.sprite().palette(frame);
        let entries = if palette.is_empty() {
            default_palette().to_vec()
        } else {
            palette.to_vec()
        };
        let size = entries.len();
        let anchor = selected.min(size - 1);
        Self {
            document,
            revision: doc.session().revision(),
            frame,
            entries,
            selected: BTreeSet::from([anchor]),
            anchor,
            size,
        }
    }

    fn show(&mut self, ui: &mut Ui, selector: &mut Selector, foreground: Rgba) {
        if let Some(hit) = swatches(
            ui,
            "palette_draft_entries",
            &self.entries,
            104.0,
            |index, _| Mark {
                primary: self.selected.contains(&index),
                ..Mark::default()
            },
        ) && hit.button == PointerButton::Primary
        {
            let modifiers = ui.input(|input| input.modifiers);
            self.select(hit.index, modifiers.shift, modifiers.command);
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    self.entries.len() < MAX_PALETTE_SIZE,
                    egui::Button::new("Add"),
                )
                .clicked()
            {
                self.entries.push(PaletteEntry {
                    color: foreground,
                    name: None,
                });
                self.size = self.entries.len();
                self.select(self.size - 1, false, false);
            }
            if ui
                .add_enabled(
                    !self.selected.is_empty() && self.entries.len() > 1,
                    egui::Button::new("Remove"),
                )
                .clicked()
            {
                self.remove();
            }
            ui.add(
                egui::DragValue::new(&mut self.size)
                    .range(1..=MAX_PALETTE_SIZE)
                    .prefix("Size "),
            );
            if ui
                .add_enabled(self.size != self.entries.len(), egui::Button::new("Resize"))
                .clicked()
            {
                self.resize();
            }
        });
        let Some(index) = self.selected.first().copied() else {
            return;
        };
        if self.selected.len() == 1 {
            ui.horizontal(|ui| {
                ui.label("Entry name");
                let mut name = self.entries[index].name.clone().unwrap_or_default();
                if ui.text_edit_singleline(&mut name).changed() {
                    self.entries[index].name = (!name.is_empty()).then_some(name);
                }
            });
        } else {
            ui.label(format!("{} entries selected", self.selected.len()));
        }
        let mut color = self.entries[index].color;
        if selector.show(ui, &mut color) {
            for &index in &self.selected {
                self.entries[index].color = color;
            }
        }
    }

    fn select(&mut self, index: usize, range: bool, toggle: bool) {
        if range {
            self.selected = (self.anchor.min(index)..=self.anchor.max(index)).collect();
        } else if toggle {
            if !self.selected.remove(&index) {
                self.selected.insert(index);
            }
            self.anchor = index;
        } else {
            self.selected = BTreeSet::from([index]);
            self.anchor = index;
        }
    }

    fn remove(&mut self) {
        let mut index = 0;
        self.entries.retain(|_| {
            let keep = !self.selected.contains(&index);
            index += 1;
            keep
        });
        if self.entries.is_empty() {
            self.entries.push(black_entry());
        }
        self.size = self.entries.len();
        self.select(self.anchor.min(self.size - 1), false, false);
    }

    fn resize(&mut self) {
        self.entries.resize_with(self.size, black_entry);
        self.selected.retain(|&index| index < self.size);
        self.anchor = self.anchor.min(self.size - 1);
        if self.selected.is_empty() {
            self.select(self.anchor, false, false);
        }
    }

    fn apply(self, doc: &Document) -> Option<PaletteCommand> {
        let entries = doc.sprite().palette(self.frame);
        let fallback = default_palette();
        let baseline = if entries.is_empty() {
            &fallback[..]
        } else {
            entries
        };
        (self.entries != baseline).then_some(PaletteCommand::Set(self.entries))
    }
}

fn default_palette() -> [PaletteEntry; COLORS.len()] {
    COLORS.map(|color| PaletteEntry { color, name: None })
}

fn black_entry() -> PaletteEntry {
    PaletteEntry {
        color: [0, 0, 0, 255],
        name: None,
    }
}

fn color_button(ui: &mut Ui, label: &str, color: Rgba) -> bool {
    ui.horizontal(|ui| {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::click());
        paint_color(ui, rect, color);
        let swatch = response.on_hover_text(label).clicked();
        ui.small_button(label).clicked() || swatch
    })
    .inner
}

#[derive(Default)]
struct Mark {
    primary: bool,
    secondary: bool,
    transparent: bool,
}

struct Hit {
    index: usize,
    button: PointerButton,
}

fn swatches(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    entries: &[PaletteEntry],
    max_height: f32,
    mut mark: impl FnMut(usize, &PaletteEntry) -> Mark,
) -> Option<Hit> {
    const SIZE: f32 = 19.0;
    const GAP: f32 = 3.0;
    let columns = ((ui.available_width() / (SIZE + GAP)).floor() as usize).max(1);
    let mut hit = None;
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(max_height)
        .show_rows(ui, SIZE, entries.len().div_ceil(columns), |ui, rows| {
            for row in rows {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    let start = row * columns;
                    let end = (start + columns).min(entries.len());
                    for (offset, entry) in entries[start..end].iter().enumerate() {
                        let index = start + offset;
                        let (rect, response) =
                            ui.allocate_exact_size(Vec2::splat(SIZE), Sense::click());
                        paint_color(ui, rect, entry.color);
                        let mark = mark(index, entry);
                        if mark.primary || response.hovered() {
                            ui.painter().rect_stroke(
                                rect,
                                0,
                                ui.visuals().selection.stroke,
                                StrokeKind::Inside,
                            );
                        }
                        if mark.secondary {
                            ui.painter().rect_filled(
                                Rect::from_min_size(
                                    rect.left_bottom() - Vec2::new(0.0, 4.0),
                                    Vec2::splat(4.0),
                                ),
                                0,
                                ui.visuals().text_color(),
                            );
                        }
                        if mark.transparent {
                            ui.painter().line_segment(
                                [rect.left_bottom(), rect.right_top()],
                                Stroke::new(1.5, ui.visuals().text_color()),
                            );
                        }
                        for button in [
                            PointerButton::Primary,
                            PointerButton::Secondary,
                            PointerButton::Middle,
                        ] {
                            if response.clicked_by(button) {
                                hit = Some(Hit { index, button });
                                break;
                            }
                        }
                        response.on_hover_text(format!(
                            "{index}  {}  #{:02X}{:02X}{:02X}{:02X}",
                            entry.name.as_deref().unwrap_or(""),
                            entry.color[0],
                            entry.color[1],
                            entry.color[2],
                            entry.color[3],
                        ));
                    }
                });
            }
        });
    hit
}

fn paint_color(ui: &Ui, rect: Rect, [red, green, blue, alpha]: Rgba) {
    let painter = ui.painter();
    if alpha < 255 {
        painter.rect_filled(rect, 0, Color32::from_gray(185));
        let half = rect.size() * 0.5;
        painter.rect_filled(
            Rect::from_min_size(rect.min, half),
            0,
            Color32::from_gray(92),
        );
        painter.rect_filled(
            Rect::from_min_size(rect.center(), half),
            0,
            Color32::from_gray(92),
        );
    }
    painter.rect_filled(
        rect,
        0,
        Color32::from_rgba_unmultiplied(red, green, blue, alpha),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_codecs::Project;
    use pixelee_core::Sprite;

    const RED: Rgba = [178, 4, 3, 255];
    const BLUE: Rgba = [13, 51, 175, 255];

    fn document(depth: Depth) -> Document {
        let mut sprite = Sprite::blank(2, 2, depth).unwrap();
        sprite.append_frame(100).unwrap();
        sprite.set_palette(
            0,
            vec![
                PaletteEntry {
                    color: RED,
                    name: Some("Red ink".into()),
                },
                PaletteEntry {
                    color: BLUE,
                    name: Some("Blue ink".into()),
                },
            ],
        );
        Document::new(Project::new(sprite))
    }

    #[test]
    fn foreground_add_seeds_the_fallback_palette_in_one_edit() {
        let sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
        let mut doc = Document::new(Project::new(sprite));
        let mut panel = ColorPanel::default();
        panel.set_foreground(RED);
        panel.set_background(BLUE);
        panel.swap();
        assert_eq!((panel.foreground(), panel.background()), (BLUE, RED));

        let Action::Edit(cmd) = panel.add_foreground(&doc) else {
            panic!("missing add command")
        };
        doc.edit_palette(cmd).unwrap().unwrap();
        let palette = doc.sprite().palette(0);
        assert_eq!(palette.len(), COLORS.len() + 1);
        assert_eq!(palette.last().unwrap().color, BLUE);
        assert!(doc.undo().is_some());
        assert!(doc.sprite().palette(0).is_empty());
        assert!(doc.undo().is_none());
    }

    #[test]
    fn swatch_mouse_buttons_set_foreground_background_and_transparency() {
        use egui::{Event, Modifiers, RawInput, Shape};

        let doc = document(Depth::Indexed);
        let mut panel = ColorPanel::default();
        let ctx = Context::default();
        let mouse = |pos, pressed, button| Event::PointerButton {
            pos,
            pressed,
            button,
            modifiers: Modifiers::NONE,
        };
        let mut draw = |events| {
            let mut action = None;
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(280.0, 330.0),
                    )),
                    events,
                    ..RawInput::default()
                },
                |ui| action = panel.show(ui, 1, &doc),
            );
            let find = |color: Rgba| {
                let fill = Color32::from_rgb(color[0], color[1], color[2]);
                output
                    .shapes
                    .iter()
                    .find_map(|clipped| match &clipped.shape {
                        Shape::Rect(shape) if shape.fill == fill => Some(shape.rect.center()),
                        _ => None,
                    })
            };
            let positions = (find(RED), find(BLUE));
            output.textures_delta.clear();
            (action, positions)
        };
        let (_, (red, blue)) = draw(Vec::new());
        let (red, blue) = (red.unwrap(), blue.unwrap());
        draw(vec![
            Event::PointerMoved(red),
            mouse(red, true, PointerButton::Primary),
        ]);
        draw(vec![mouse(red, false, PointerButton::Primary)]);
        draw(vec![
            Event::PointerMoved(blue),
            mouse(blue, true, PointerButton::Secondary),
        ]);
        draw(vec![mouse(blue, false, PointerButton::Secondary)]);
        draw(vec![mouse(blue, true, PointerButton::Middle)]);
        assert!(matches!(
            draw(vec![mouse(blue, false, PointerButton::Middle)]).0,
            Some(Action::Transparent(1))
        ));
        assert_eq!((panel.foreground(), panel.background()), (RED, BLUE));
        assert_eq!(doc.sprite().transparent, 0);
    }

    #[test]
    fn palette_draft_guards_frame_and_revision_and_keeps_entry_names() {
        let mut doc = document(Depth::Rgba);
        let mut draft = PaletteDraft::new(1, &doc, 0);
        draft.select(1, true, false);
        assert_eq!(draft.selected, BTreeSet::from([0, 1]));
        draft.entries[0].color = BLUE;
        draft.size = 3;
        draft.resize();
        assert_eq!(draft.entries[2], black_entry());
        assert_eq!(doc.sprite().palette(0)[0].color, RED);
        assert_eq!(draft.entries[0].name.as_deref(), Some("Red ink"));
        assert_eq!(draft.entries[1].name.as_deref(), Some("Blue ink"));
        let changed = draft.apply(&doc).unwrap();
        doc.edit_palette(changed).unwrap().unwrap();
        doc.undo().unwrap();
        assert_eq!(doc.sprite().palette(0)[0].color, RED);
        assert!(doc.undo().is_none());

        let draft = Dialog::Palette(PaletteDraft::new(1, &doc, 0));
        assert!(draft.matches(1, &doc));
        assert!(!draft.matches(2, &doc));
        doc.set_frame(1);
        assert!(!draft.matches(1, &doc));
        doc.set_frame(0);
        doc.edit_palette(PaletteCommand::Resize(1))
            .unwrap()
            .unwrap();
        assert!(!draft.matches(1, &doc));
    }

    #[test]
    fn indexed_remap_keeps_first_palette_until_a_different_revision() {
        let mut doc = document(Depth::Indexed);
        let mut panel = ColorPanel::default();
        let original = doc.sprite().palette(0).to_vec();
        let edit = |panel: &mut ColorPanel, doc: &mut Document, command| {
            let before = doc.sprite().palette(doc.frame()).to_vec();
            let revision = doc.session().revision();
            doc.edit_palette(command).unwrap().unwrap();
            panel.track_palette_edit(1, doc, revision, before);
        };
        edit(&mut panel, &mut doc, PaletteCommand::Reverse(Vec::new()));
        edit(&mut panel, &mut doc, PaletteCommand::Resize(3));
        assert_eq!(panel.remap[&1].before, original);
        assert!(panel.remap[&1].matches(&doc, doc.session().revision()));
        doc.undo().unwrap();
        assert!(!panel.remap[&1].matches(&doc, doc.session().revision()));
        let reversed = doc.sprite().palette(0).to_vec();
        edit(&mut panel, &mut doc, PaletteCommand::Resize(3));
        assert_eq!(panel.remap[&1].before, reversed);
        panel.clear_remap(1);
        assert!(!panel.remap.contains_key(&1));
    }
}
