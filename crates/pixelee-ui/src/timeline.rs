// SPDX-License-Identifier: GPL-2.0-only

use std::time::{Duration, Instant};

use egui::{
    Align2, Color32, ComboBox, Context, DragValue, FontId, Pos2, Rect, Sense, StrokeKind, Ui, Vec2,
};
use pixelee_codecs::Result;
use pixelee_core::{CelData, Sprite, Tag, TagDirection, UserData};
use pixelee_editor::{
    Document,
    commands::frame::{CelAddress, FrameCommand},
};

const CELL_WIDTH: f32 = 36.0;
const ROW_HEIGHT: f32 = 22.0;
const LABEL_WIDTH: f32 = 130.0;
const ONION_LIMIT: u8 = 5;

pub(crate) enum Action {
    SelectFrame(u16),
    SelectCel(CelAddress),
    Edit(FrameCommand),
    Tag(usize),
}

#[derive(Clone, Copy)]
struct FrameDrag {
    document: usize,
    revision: u64,
    source: u16,
}

pub(crate) fn grid(ui: &mut Ui, document: usize, doc: &Document) -> Option<Action> {
    let mut action = None;
    let sprite = doc.sprite();
    let tag_count = sprite.tags().len();
    let layer_count = sprite.layers().len();
    let frame_count = sprite.frames().len();

    egui::ScrollArea::both().id_salt("cel_grid").show(ui, |ui| {
        let (_, rect) = ui.allocate_space(Vec2::new(
            LABEL_WIDTH + CELL_WIDTH * frame_count as f32,
            ROW_HEIGHT * (1 + tag_count + layer_count) as f32,
        ));
        let clip = ui.clip_rect().intersect(rect);
        let first_frame = ((clip.left() - rect.left() - LABEL_WIDTH) / CELL_WIDTH)
            .floor()
            .max(0.0) as usize;
        let last_frame = (((clip.right() - rect.left() - LABEL_WIDTH) / CELL_WIDTH)
            .ceil()
            .max(0.0) as usize)
            .min(frame_count);
        let first_row = ((clip.top() - rect.top()) / ROW_HEIGHT).floor().max(0.0) as usize;
        let last_row = (((clip.bottom() - rect.top()) / ROW_HEIGHT).ceil().max(0.0) as usize)
            .min(1 + tag_count + layer_count);
        for row in first_row..last_row {
            let y = rect.top() + ROW_HEIGHT * row as f32;
            let slot = |frame: usize| {
                Rect::from_min_size(
                    Pos2::new(rect.left() + LABEL_WIDTH + CELL_WIDTH * frame as f32, y),
                    Vec2::new(CELL_WIDTH, ROW_HEIGHT),
                )
            };
            if row == 0 {
                for frame in first_frame..last_frame {
                    let cell = slot(frame);
                    let frame = frame as u16;
                    let response = ui.interact(
                        cell,
                        ui.scope_id().with(("frame", frame)),
                        Sense::click_and_drag(),
                    );
                    let revision = doc.session().revision();
                    response.dnd_set_drag_payload(FrameDrag {
                        document,
                        revision,
                        source: frame,
                    });
                    if let Some(drag) = response.dnd_release_payload::<FrameDrag>() {
                        if drag.source != frame
                            && drag.document == document
                            && drag.revision == revision
                        {
                            action = Some(Action::Edit(FrameCommand::Move {
                                from: drag.source,
                                to: frame,
                            }));
                        }
                    } else if response.clicked() {
                        action = Some(Action::SelectFrame(frame));
                    }
                    paint_cell(
                        ui,
                        cell,
                        frame == doc.frame(),
                        response.hovered(),
                        &(frame + 1).to_string(),
                    );
                }
            } else if row <= tag_count {
                let index = row - 1;
                let tag = &sprite.tags()[index];
                let cell = slot(usize::from(tag.from()))
                    .union(slot(usize::from(tag.to())))
                    .shrink(1.0);
                if cell.intersects(clip) {
                    let response =
                        ui.interact(cell, ui.scope_id().with(("tag", index)), Sense::click());
                    let [r, g, b] = tag.color();
                    ui.painter().rect_filled(
                        cell,
                        3.0,
                        Color32::from_rgb(r, g, b).gamma_multiply(0.48),
                    );
                    let label_clip = cell.intersect(clip);
                    ui.painter().with_clip_rect(label_clip).text(
                        label_clip.left_center() + Vec2::new(4.0, 0.0),
                        Align2::LEFT_CENTER,
                        tag.name(),
                        FontId::proportional(12.0),
                        Color32::WHITE,
                    );
                    if response.on_hover_text("Edit animation tag").clicked() {
                        action = Some(Action::Tag(index));
                    }
                }
            } else {
                let layer = &sprite.layers()[layer_count - (row - tag_count)];
                let layer_label = Rect::from_min_size(
                    Pos2::new(rect.left(), y),
                    Vec2::new(LABEL_WIDTH, ROW_HEIGHT),
                );
                ui.painter()
                    .with_clip_rect(clip.intersect(layer_label))
                    .text(
                        layer_label.left_center() + Vec2::new(4.0, 0.0),
                        Align2::LEFT_CENTER,
                        layer.name(),
                        FontId::proportional(12.0),
                        ui.visuals().text_color(),
                    );
                if layer.is_group() {
                    continue;
                }
                for frame in first_frame..last_frame {
                    let cell = slot(frame);
                    let at = CelAddress {
                        frame: frame as u16,
                        layer: layer.id(),
                    };
                    let cel = sprite.cel(at.frame, at.layer);
                    let response = ui.interact(
                        cell,
                        ui.scope_id().with(("cel", layer.id(), frame)),
                        Sense::click(),
                    );
                    let (label, detail) = match cel.map(|cel| &cel.data) {
                        Some(CelData::Link(previous)) => {
                            ("↪", format!("Linked to frame {}", previous + 1))
                        }
                        Some(CelData::Pixels(_) | CelData::Tilemap(_)) => {
                            ("●", format!("Cel on frame {}", frame + 1))
                        }
                        None => ("", format!("Empty cel on frame {}", frame + 1)),
                    };
                    paint_cell(
                        ui,
                        cell,
                        doc.frame() == at.frame && doc.layer() == Some(at.layer),
                        response.hovered(),
                        label,
                    );
                    if response.clicked() {
                        action = Some(Action::SelectCel(at));
                    }
                    response.on_hover_text(detail).context_menu(|ui| {
                        if let Some(active) = doc.layer() {
                            let from = CelAddress {
                                frame: doc.frame(),
                                layer: active,
                            };
                            if from.layer == at.layer
                                && from.frame < at.frame
                                && sprite.cel(from.frame, from.layer).is_some()
                                && ui.button("Link to active cel").clicked()
                            {
                                action = Some(Action::Edit(FrameCommand::LinkCel { from, to: at }));
                                ui.close();
                            }
                        }
                        if matches!(cel.map(|cel| &cel.data), Some(CelData::Link(_)))
                            && ui.button("Unlink cel").clicked()
                        {
                            action = Some(Action::Edit(FrameCommand::UnlinkCel(at)));
                            ui.close();
                        }
                    });
                }
            }
        }
    });
    action
}

fn paint_cell(ui: &Ui, rect: Rect, selected: bool, hovered: bool, label: &str) {
    let visuals = ui.visuals();
    let fill = if selected {
        visuals.selection.bg_fill
    } else if hovered {
        visuals.widgets.hovered.bg_fill
    } else {
        visuals.widgets.inactive.weak_bg_fill
    };
    let painter = ui.painter();
    let inset = rect.shrink(1.0);
    painter.rect_filled(inset, 2.0, fill);
    if selected {
        painter.rect_stroke(inset, 2.0, visuals.selection.stroke, StrokeKind::Inside);
    }
    painter.text(
        inset.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.0),
        visuals.text_color(),
    );
}

pub(crate) enum TagDialog {
    Pending,
    Closed,
    Submit(Result<FrameCommand>),
}

pub(crate) struct TagDraft {
    index: Option<usize>,
    name: String,
    from: u16,
    to: u16,
    direction: TagDirection,
    repeat: u16,
    color: [u8; 3],
    initial_color: [u8; 3],
    legacy_color: [u8; 3],
    user_data: UserData,
}

impl TagDraft {
    pub(crate) fn new(frame: u16) -> Self {
        let color = [107, 200, 143];
        Self {
            index: None,
            name: String::new(),
            from: frame + 1,
            to: frame + 1,
            direction: TagDirection::Forward,
            repeat: 0,
            color,
            initial_color: color,
            legacy_color: color,
            user_data: UserData::default(),
        }
    }

    pub(crate) fn edit(index: usize, tag: &Tag) -> Self {
        let color = tag.color();
        Self {
            index: Some(index),
            name: tag.name().into(),
            from: tag.from() + 1,
            to: tag.to() + 1,
            direction: tag.direction(),
            repeat: tag.repeat(),
            color,
            initial_color: color,
            legacy_color: tag.legacy_color(),
            user_data: tag.user_data().clone(),
        }
    }

    fn command(&self) -> Result<FrameCommand> {
        let mut user_data = self.user_data.clone();
        let color_changed = self.color != self.initial_color;
        let legacy_color = if color_changed || user_data.color.is_none() {
            if let Some([_, _, _, alpha]) = user_data.color {
                user_data.color = Some([self.color[0], self.color[1], self.color[2], alpha]);
            }
            self.color
        } else {
            self.legacy_color
        };
        let mut tag = Tag::new(
            self.name.trim(),
            self.from - 1,
            self.to - 1,
            self.direction,
            self.repeat,
            legacy_color,
        )?;
        tag.set_user_data(user_data);
        Ok(match self.index {
            Some(index) => FrameCommand::EditTag { index, tag },
            None => FrameCommand::AddTag(tag),
        })
    }

    pub(crate) fn show(&mut self, ctx: &Context, frame_count: u16) -> TagDialog {
        let mut outcome = TagDialog::Pending;
        let mut open = true;
        egui::Window::new(if self.index.is_some() {
            "Edit animation tag"
        } else {
            "New animation tag"
        })
        .id(egui::Id::unique("timeline_tag"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.label("Name");
            ui.text_edit_singleline(&mut self.name);
            ui.horizontal(|ui| {
                ui.label("From");
                ui.add(DragValue::new(&mut self.from).range(1..=frame_count));
                ui.label("To");
                ui.add(DragValue::new(&mut self.to).range(1..=frame_count));
            });
            ComboBox::from_label("Direction")
                .selected_text(direction_label(self.direction))
                .show_ui(ui, |ui| {
                    for direction in [
                        TagDirection::Forward,
                        TagDirection::Reverse,
                        TagDirection::PingPong,
                        TagDirection::PingPongReverse,
                    ] {
                        ui.selectable_value(
                            &mut self.direction,
                            direction,
                            direction_label(direction),
                        );
                    }
                });
            ui.horizontal(|ui| {
                ui.label("Repeat");
                ui.add(DragValue::new(&mut self.repeat));
                ui.color_edit_button_srgb(&mut self.color);
            });
            ui.horizontal(|ui| {
                let valid = !self.name.trim().is_empty()
                    && self.from != 0
                    && self.from <= self.to
                    && self.to <= frame_count;
                if ui.add_enabled(valid, egui::Button::new("Save")).clicked() {
                    outcome = TagDialog::Submit(self.command());
                }
                if let Some(index) = self.index
                    && ui.button("Delete tag").clicked()
                {
                    outcome = TagDialog::Submit(Ok(FrameCommand::DeleteTag(index)));
                }
                if ui.button("Cancel").clicked() {
                    outcome = TagDialog::Closed;
                }
            });
        });
        if open { outcome } else { TagDialog::Closed }
    }
}

fn direction_label(direction: TagDirection) -> &'static str {
    match direction {
        TagDirection::Forward => "Forward",
        TagDirection::Reverse => "Reverse",
        TagDirection::PingPong => "Ping-pong",
        TagDirection::PingPongReverse => "Reverse ping-pong",
    }
}

pub(crate) struct Playback {
    from: u16,
    to: u16,
    direction: TagDirection,
    descending: bool,
    due: Instant,
}

impl Playback {
    pub(crate) fn start(doc: &Document, now: Instant) -> Self {
        let frame = doc.frame();
        let sprite = doc.sprite();
        let tag = sprite
            .tags()
            .iter()
            .filter(|tag| tag.from() <= frame && frame <= tag.to())
            .min_by_key(|tag| tag.to() - tag.from())
            .or_else(|| sprite.tags().iter().find(|tag| tag.name() == "Loop"));
        let (from, to, direction) = tag
            .map_or((0, last_frame(sprite), TagDirection::Forward), |tag| {
                (tag.from(), tag.to(), tag.direction())
            });
        Self {
            from,
            to,
            direction,
            descending: matches!(
                direction,
                TagDirection::Reverse | TagDirection::PingPongReverse
            ),
            due: now + frame_delay(doc),
        }
    }

    fn next(&mut self, frame: u16, last: u16) -> u16 {
        let (from, to) = (self.from.min(last), self.to.min(last));
        if from == to {
            return from;
        }
        if frame < from || frame > to {
            return if self.descending { to } else { from };
        }
        match self.direction {
            TagDirection::Forward => {
                if frame == to {
                    from
                } else {
                    frame + 1
                }
            }
            TagDirection::Reverse => {
                if frame == from {
                    to
                } else {
                    frame - 1
                }
            }
            TagDirection::PingPong | TagDirection::PingPongReverse => {
                if frame == from {
                    self.descending = false;
                }
                if frame == to {
                    self.descending = true;
                }
                if self.descending {
                    frame - 1
                } else {
                    frame + 1
                }
            }
        }
    }

    pub(crate) fn tick(&mut self, doc: &mut Document, ctx: &Context, now: Instant) {
        if now >= self.due {
            doc.set_frame(self.next(doc.frame(), last_frame(doc.sprite())));
            self.due = now + frame_delay(doc);
        }
        ctx.request_repaint_after(self.due.saturating_duration_since(now));
    }
}

fn last_frame(sprite: &Sprite) -> u16 {
    (sprite.frames().len() - 1) as u16
}

fn frame_delay(doc: &Document) -> Duration {
    Duration::from_millis(u64::from(
        doc.sprite().frames()[usize::from(doc.frame())]
            .duration()
            .max(1),
    ))
}

#[derive(Clone, Copy)]
pub(crate) struct OnionSkin {
    pub enabled: bool,
    pub front: bool,
    previous: u8,
    next: u8,
    opacity: u8,
    falloff: u8,
}

impl Default for OnionSkin {
    fn default() -> Self {
        Self {
            enabled: false,
            front: false,
            previous: 1,
            next: 0,
            opacity: 70,
            falloff: 28,
        }
    }
}

impl OnionSkin {
    pub(crate) fn with_enabled(enabled: bool) -> Self {
        Self {
            enabled,
            ..Self::default()
        }
    }

    pub(crate) fn apply_options(
        &mut self,
        previous: Option<u8>,
        next: Option<u8>,
        opacity: Option<u8>,
        falloff: Option<u8>,
        front: Option<bool>,
    ) {
        self.previous = previous.unwrap_or(self.previous).min(ONION_LIMIT);
        self.next = next.unwrap_or(self.next).min(ONION_LIMIT);
        self.opacity = opacity.unwrap_or(self.opacity);
        self.falloff = falloff.unwrap_or(self.falloff);
        self.front = front.unwrap_or(self.front);
    }

    pub(crate) fn controls(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.enabled, "Onion skin");
        ui.menu_button("Onion settings", |ui| {
            ui.horizontal(|ui| {
                ui.label("Previous");
                ui.add(DragValue::new(&mut self.previous).range(0..=ONION_LIMIT));
                ui.label("Next");
                ui.add(DragValue::new(&mut self.next).range(0..=ONION_LIMIT));
            });
            ui.horizontal(|ui| {
                ui.label("Opacity");
                ui.add(DragValue::new(&mut self.opacity));
                ui.label("Falloff");
                ui.add(DragValue::new(&mut self.falloff));
            });
            ui.checkbox(&mut self.front, "Draw in front");
        });
    }

    pub(crate) fn frames(self, frame: u16, last: u16) -> impl Iterator<Item = (u16, u8)> {
        (1..=ONION_LIMIT).rev().flat_map(move |distance| {
            let delta = u16::from(distance);
            let opacity = self
                .opacity
                .saturating_sub(self.falloff.saturating_mul(distance - 1));
            [
                frame
                    .checked_sub(delta)
                    .filter(|_| distance <= self.previous),
                frame
                    .checked_add(delta)
                    .filter(|&next| distance <= self.next && next <= last),
            ]
            .into_iter()
            .flatten()
            .filter(move |_| self.enabled && opacity != 0)
            .map(move |other| (other, opacity))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_codecs::Project;
    use pixelee_core::Depth;

    fn document(direction: TagDirection) -> Document {
        let mut sprite = Sprite::blank(4, 4, Depth::Rgba).unwrap();
        for ms in [80, 90, 120, 160] {
            sprite.append_frame(ms).unwrap();
        }
        sprite
            .add_tag(Tag::new("Walk", 1, 3, direction, 0, [80; 3]).unwrap())
            .unwrap();
        let mut doc = Document::new(Project::new(sprite));
        doc.set_frame(2);
        doc
    }

    #[test]
    fn playback_respects_each_tag_direction_and_avoids_repeated_endpoints() {
        for (direction, expected) in [
            (TagDirection::Forward, [3, 1, 2, 3, 1]),
            (TagDirection::Reverse, [1, 3, 2, 1, 3]),
            (TagDirection::PingPong, [3, 2, 1, 2, 3]),
            (TagDirection::PingPongReverse, [1, 2, 3, 2, 1]),
        ] {
            let doc = document(direction);
            let mut playback = Playback::start(&doc, Instant::now());
            let mut frame = doc.frame();
            for next in expected {
                frame = playback.next(frame, 4);
                assert_eq!(frame, next, "{direction:?}");
            }
        }
    }

    #[test]
    fn playback_uses_innermost_tag_and_schedules_frame_durations() {
        let mut doc = document(TagDirection::Forward);
        let tag = Tag::new("Pause", 2, 2, TagDirection::PingPongReverse, 0, [90; 3]).unwrap();
        doc.edit_frame(FrameCommand::AddTag(tag)).unwrap();
        let now = Instant::now();
        let mut playback = Playback::start(&doc, now);
        assert_eq!(playback.due, now + Duration::from_millis(90));
        assert_eq!(playback.next(2, 4), 2);
        doc.edit_frame(FrameCommand::Loop(Some((1, 3)))).unwrap();
        doc.set_frame(4);
        let mut playback = Playback::start(&doc, now);
        playback.tick(
            &mut doc,
            &Context::default(),
            now + Duration::from_millis(160),
        );
        assert_eq!(doc.frame(), 1);
        assert_eq!(playback.due, now + Duration::from_millis(240));
    }

    #[test]
    fn onion_neighbors_are_bounded_and_fade_from_nearest_to_farthest() {
        let settings = OnionSkin {
            enabled: true,
            previous: 3,
            next: 2,
            opacity: 70,
            falloff: 28,
            ..OnionSkin::default()
        };
        assert_eq!(
            settings.frames(2, 4).collect::<Vec<_>>(),
            [(0, 42), (4, 42), (1, 70), (3, 70)]
        );
        assert_eq!(settings.frames(0, 1).collect::<Vec<_>>(), [(1, 70)]);
        assert_eq!(
            settings.frames(4, 4).collect::<Vec<_>>(),
            [(1, 14), (2, 42), (3, 70)]
        );
        assert_eq!(OnionSkin::default().frames(2, 4).next(), None);
    }

    #[test]
    fn tag_draft_edits_metadata_without_dropping_user_data() {
        let mut doc = document(TagDirection::Forward);
        let mut tag = doc.sprite().tags()[0].clone();
        tag.set_user_data(UserData::with_text("Animation note"));
        doc.edit_frame(FrameCommand::EditTag { index: 0, tag })
            .unwrap();
        let before = doc.sprite().tags()[0].clone();
        let mut draft = TagDraft::edit(0, &before);
        draft.name = "Run".into();
        draft.direction = TagDirection::Reverse;
        doc.edit_frame(draft.command().unwrap()).unwrap();
        assert_eq!(doc.sprite().tags()[0].name(), "Run");
        assert_eq!(doc.sprite().tags()[0].direction(), TagDirection::Reverse);
        assert_eq!(doc.sprite().tags()[0].user_data(), before.user_data());
        doc.undo().unwrap();
        assert_eq!(&doc.sprite().tags()[0], &before);
    }

    #[test]
    fn tag_draft_edits_color_when_user_data_color_is_present() {
        let mut doc = document(TagDirection::Forward);
        let mut tag = Tag::new("Idle", 0, 1, TagDirection::Forward, 0, [10, 20, 30]).unwrap();
        tag.set_user_data(UserData::new(
            Some("Note".into()),
            Some([200, 100, 50, 180]),
        ));
        doc.edit_frame(FrameCommand::EditTag { index: 0, tag })
            .unwrap();

        // Editing non-color fields keeps legacy_color and user_data.color intact.
        let mut rename = TagDraft::edit(0, &doc.sprite().tags()[0]);
        rename.name = "Walk".into();
        doc.edit_frame(rename.command().unwrap()).unwrap();
        assert_eq!(doc.sprite().tags()[0].color(), [200, 100, 50]);
        assert_eq!(doc.sprite().tags()[0].legacy_color(), [10, 20, 30]);
        assert_eq!(doc.sprite().tags()[0].rgba(), [200, 100, 50, 180]);

        // Editing the color updates user_data.color (preserving alpha) so tag.color() changes.
        let mut recolor = TagDraft::edit(0, &doc.sprite().tags()[0]);
        recolor.color = [15, 225, 90];
        doc.edit_frame(recolor.command().unwrap()).unwrap();
        assert_eq!(doc.sprite().tags()[0].color(), [15, 225, 90]);
        assert_eq!(doc.sprite().tags()[0].rgba(), [15, 225, 90, 180]);
    }

    #[test]
    fn cel_grid_delivers_frame_drag_and_cel_clicks() {
        use egui::{Event, Modifiers, PointerButton, RawInput};
        use std::cell::Cell;

        let doc = document(TagDirection::Forward);
        let context = Context::default();
        let origin = Cell::new(Pos2::ZERO);
        let document = Cell::new(1);
        let run = |events: Vec<Event>| {
            let mut action = None;
            let mut output = context.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 240.0))),
                    events,
                    ..RawInput::default()
                },
                |ui| {
                    origin.set(ui.cursor().min);
                    action = grid(ui, document.get(), &doc);
                },
            );
            output.textures_delta.clear();
            action
        };
        let mouse = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        run(Vec::new());
        let left = origin.get() + Vec2::new(LABEL_WIDTH + CELL_WIDTH / 2.0, ROW_HEIGHT / 2.0);
        let right = left + Vec2::new(3.0 * CELL_WIDTH, 0.0);
        assert!(run(vec![Event::PointerMoved(left), mouse(left, true)]).is_none());
        assert!(run(vec![Event::PointerMoved(right)]).is_none());
        let Some(Action::Edit(FrameCommand::Move { from: 0, to: 3 })) =
            run(vec![mouse(right, false)])
        else {
            panic!("dropping the first frame onto the fourth should issue a frame move");
        };
        let cel = left + Vec2::new(CELL_WIDTH, 2.0 * ROW_HEIGHT);
        run(vec![Event::PointerMoved(cel), mouse(cel, true)]);
        let Some(Action::SelectCel(at)) = run(vec![mouse(cel, false)]) else {
            panic!("clicking a cel should select its slot");
        };
        assert_eq!(at.frame, 1);
        assert_eq!(Some(at.layer), doc.layer());

        run(vec![Event::PointerMoved(left), mouse(left, true)]);
        run(vec![Event::PointerMoved(right)]);
        document.set(2);
        assert!(run(vec![mouse(right, false)]).is_none());
    }
}
