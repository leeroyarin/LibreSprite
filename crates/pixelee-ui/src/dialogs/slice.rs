// SPDX-License-Identifier: GPL-2.0-only

use egui::{ComboBox, Context, DragValue, Ui};
use pixelee_core::{Slice, SliceBounds, SliceCenter, SliceKey, SlicePivot};
use pixelee_editor::{
    Document,
    commands::slice::{SliceCommand, validate_geometry},
};

use super::icon_button;

pub(crate) struct Dialog {
    index: Option<usize>,
    frame: u32,
    name: String,
    text: String,
    color: Option<[u8; 4]>,
    bounds: [i32; 2],
    size: [u32; 2],
    center: Option<([i32; 2], [u32; 2])>,
    pivot: Option<[i32; 2]>,
}

impl Dialog {
    pub(crate) fn new(doc: &Document) -> Self {
        let frame = u32::from(doc.frame());
        let slices = doc.sprite().slices();
        let index = doc
            .selected_slices()
            .iter()
            .copied()
            .find(|&index| {
                slices
                    .get(index)
                    .is_some_and(|slice| slice.active_key_at(frame).is_some())
            })
            .or_else(|| {
                slices
                    .iter()
                    .position(|slice| slice.active_key_at(frame).is_some())
            });
        Self::for_slice(doc, index)
    }

    pub(crate) fn for_slice(doc: &Document, index: Option<usize>) -> Self {
        let frame = u32::from(doc.frame());
        let slice = index.and_then(|index| doc.sprite().slices().get(index));
        let key = slice.and_then(|slice| slice.active_key_at(frame));
        let selection = doc.selection();
        let bounds = key.map_or_else(
            || {
                selection.map_or_else(
                    || {
                        SliceBounds::new(
                            0,
                            0,
                            u32::from(doc.sprite().width),
                            u32::from(doc.sprite().height),
                        )
                    },
                    |area| SliceBounds::new(area.x, area.y, u32::from(area.w), u32::from(area.h)),
                )
            },
            SliceKey::bounds,
        );
        Self {
            index,
            frame,
            name: slice.map_or("Slice", Slice::name).to_owned(),
            text: slice
                .and_then(|slice| slice.user_data().text.clone())
                .unwrap_or_default(),
            color: slice.and_then(Slice::color),
            bounds: [bounds.x(), bounds.y()],
            size: [bounds.width(), bounds.height()],
            center: key
                .and_then(editable_center)
                .map(|center| ([center.x(), center.y()], [center.width(), center.height()])),
            pivot: key
                .and_then(SliceKey::pivot)
                .map(|pivot| [pivot.x(), pivot.y()]),
        }
    }

    fn key(&self) -> SliceKey {
        let mut key = SliceKey::new(
            self.frame,
            SliceBounds::new(self.bounds[0], self.bounds[1], self.size[0], self.size[1]),
        );
        key.set_center(
            self.center
                .map(|([x, y], [w, h])| SliceCenter::new(x, y, w, h)),
        );
        key.set_pivot(self.pivot.map(|[x, y]| SlicePivot::new(x, y)));
        key
    }

    fn geometry_changed(&self, original: Option<&Slice>) -> bool {
        original
            .and_then(|slice| slice.active_key_at(self.frame))
            .is_none_or(|original| {
                let key = self.key();
                original.bounds() != key.bounds()
                    || editable_center(original) != key.center()
                    || original.pivot() != key.pivot()
            })
    }

    fn command(&self, original: Option<&Slice>) -> SliceCommand {
        let mut slice = original.cloned().unwrap_or_else(|| Slice::new(&self.name));
        slice.set_name(&self.name);
        if self.geometry_changed(original) {
            slice.set_key(self.key());
        }
        slice.set_color(self.color);
        if slice.user_data().text.as_deref().unwrap_or_default() != self.text {
            slice.user_data_mut().text = (!self.text.is_empty()).then(|| self.text.clone());
        }
        match self.index {
            Some(index) => SliceCommand::Replace { index, slice },
            None => SliceCommand::Create(slice),
        }
    }

    pub(crate) fn show(&mut self, ctx: &Context, doc: &Document) -> (bool, Option<SliceCommand>) {
        let response = egui::Modal::new(egui::Id::unique("slice-properties")).show(ctx, |ui| {
            ui.heading("Slice Properties");
            let slices = doc.sprite().slices();
            let mut index = self.index;
            ComboBox::from_id_salt("slice")
                .selected_text(
                    index
                        .and_then(|index| slices.get(index))
                        .map_or("New slice", Slice::name),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut index, None, "New slice");
                    for (i, slice) in slices.iter().enumerate() {
                        ui.selectable_value(&mut index, Some(i), slice.name());
                    }
                });
            if index != self.index {
                *self = Self::for_slice(doc, index);
            }
            let original = index.and_then(|index| slices.get(index));
            ui.horizontal(|ui| {
                ui.label("Name");
                ui.text_edit_singleline(&mut self.name);
            });
            ui.label(format!("Frame {}", self.frame + 1));
            point(ui, &mut self.bounds);
            size(ui, &mut self.size);
            if toggle(ui, "Nine-patch center", &mut self.center, ([0, 0], [1, 1]))
                && let Some((origin, dimensions)) = &mut self.center
            {
                point(ui, origin);
                size(ui, dimensions);
            }
            if toggle(ui, "Pivot", &mut self.pivot, [0, 0])
                && let Some(pivot) = &mut self.pivot
            {
                point(ui, pivot);
            }
            ui.add(egui::TextEdit::singleline(&mut self.text).hint_text("User data"));
            if toggle(ui, "Slice color", &mut self.color, [100, 180, 255, 255])
                && let Some(color) = &mut self.color
            {
                ui.color_edit_button_srgba_unmultiplied(color);
            }
            let valid_name = !self.name.trim().is_empty()
                || original.is_some_and(|slice| slice.name() == self.name);
            let valid_geometry = !self.geometry_changed(original)
                || match validate_geometry(self.key()) {
                    Ok(()) => true,
                    Err(error) => {
                        ui.colored_label(ui.visuals().warn_fg_color, error.to_string());
                        false
                    }
                };
            ui.horizontal(|ui| {
                if ui
                    .add_enabled_ui(valid_name && valid_geometry, |ui| {
                        icon_button(ui, "✓", "Apply", "Apply slice properties").clicked()
                    })
                    .inner
                {
                    return (true, Some(self.command(original)));
                }
                if let Some(index) = index {
                    if icon_button(
                        ui,
                        "⧉",
                        "Duplicate",
                        "Duplicate the saved slice and its frame keys",
                    )
                    .clicked()
                    {
                        return (true, Some(SliceCommand::Duplicate(index)));
                    }
                    if icon_button(ui, "−", "Delete", "Delete the selected slice").clicked() {
                        return (true, Some(SliceCommand::Remove(index)));
                    }
                }
                (
                    icon_button(ui, "×", "Cancel", "Close without applying changes").clicked(),
                    None,
                )
            })
            .inner
        });
        (
            response.should_close() || response.inner.0,
            response.inner.1,
        )
    }
}

// The ASE chunk flags apply to all of a slice's keys. An omitted center is stored as zeroes.
fn editable_center(key: &SliceKey) -> Option<SliceCenter> {
    key.center()
        .filter(|center| *center != SliceCenter::default())
}

fn point(ui: &mut Ui, [x, y]: &mut [i32; 2]) {
    ui.horizontal(|ui| {
        ui.add(DragValue::new(x).prefix("X "));
        ui.add(DragValue::new(y).prefix("Y "));
    });
}

fn size(ui: &mut Ui, [width, height]: &mut [u32; 2]) {
    ui.horizontal(|ui| {
        ui.add(DragValue::new(width).range(1..=u32::MAX).prefix("W "));
        ui.add(DragValue::new(height).range(1..=u32::MAX).prefix("H "));
    });
}

fn toggle<T>(ui: &mut Ui, label: &str, value: &mut Option<T>, initial: T) -> bool {
    let mut enabled = value.is_some();
    if ui.checkbox(&mut enabled, label).changed() {
        *value = enabled.then_some(initial);
    }
    enabled
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_codecs::Project;
    use pixelee_core::{Depth, Rect, Sprite};

    #[test]
    fn properties_only_add_a_key_when_geometry_changes() {
        let mut sprite = Sprite::blank(12, 12, Depth::Rgba).unwrap();
        sprite.append_frame(100).unwrap();
        sprite.append_frame(100).unwrap();
        let key = SliceKey::new(0, SliceBounds::new(2, 3, 5, 6));
        let later_key = SliceKey::new(2, SliceBounds::new(5, 3, 5, 6));
        sprite.add_slice(Slice::with_keys("Icon", vec![key, later_key]));
        let mut doc = Document::new(Project::new(sprite));
        doc.go_to_frame(pixelee_editor::commands::frame::FrameDestination::Next);
        let mut draft = Dialog::new(&doc);
        let unchanged = draft.command(doc.sprite().slices().first());
        assert!(doc.edit_slice(unchanged).unwrap().is_none());

        draft.name = "Header".into();
        draft.color = Some([50, 60, 70, 255]);
        draft.text = "Mobile".into();
        let rename = draft.command(doc.sprite().slices().first());
        doc.edit_slice(rename).unwrap().unwrap();
        assert_eq!(doc.sprite().slices()[0].keys(), &[key, later_key]);

        draft.pivot = Some([2, 3]);
        draft.center = Some(([1, 1], [2, 3]));
        let insert_key = draft.command(doc.sprite().slices().first());
        doc.edit_slice(insert_key).unwrap().unwrap();
        let edited = &doc.sprite().slices()[0];
        assert_eq!(edited.keys()[1].frame(), 1);
        assert_eq!(
            edited.keys()[1].center(),
            Some(SliceCenter::new(1, 1, 2, 3))
        );
        assert_eq!(edited.keys()[1].pivot(), Some(SlicePivot::new(2, 3)));

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slices.ase");
        Project::new(doc.sprite().clone()).save(&path).unwrap();
        let saved = Project::open(&path).unwrap();
        let reopened = &saved.sprite.slices()[0];
        assert_eq!(reopened.name(), edited.name());
        assert_eq!(reopened.user_data(), edited.user_data());
        assert_eq!(reopened.keys().len(), edited.keys().len());
        assert_eq!(reopened.keys()[1], edited.keys()[1]);
        assert_eq!(reopened.keys()[0].bounds(), key.bounds());
        assert_eq!(reopened.keys()[2].bounds(), later_key.bounds());
        assert_eq!(reopened.keys()[0].center(), Some(SliceCenter::default()));
        assert_eq!(reopened.keys()[0].pivot(), Some(SlicePivot::default()));
        let mut reopened = Document::new(saved);
        let draft = Dialog::new(&reopened);
        assert!(draft.center.is_none());
        let unchanged = draft.command(reopened.sprite().slices().first());
        assert!(reopened.edit_slice(unchanged).unwrap().is_none());

        doc.undo().unwrap();
        assert_eq!(doc.sprite().slices()[0].keys(), &[key, later_key]);
        assert_eq!(doc.sprite().slices()[0].name(), "Header");
        doc.undo().unwrap();
        assert_eq!(doc.sprite().slices()[0].name(), "Icon");
    }

    #[test]
    fn new_slice_defaults_to_the_current_selection() {
        let sprite = Sprite::blank(12, 12, Depth::Rgba).unwrap();
        let mut doc = Document::new(Project::new(sprite));
        doc.set_selection(Some(Rect {
            x: 1,
            y: 2,
            w: 6,
            h: 7,
        }));
        let draft = Dialog::new(&doc);
        doc.edit_slice(draft.command(None)).unwrap().unwrap();
        assert_eq!(
            doc.sprite().slices()[0].keys()[0].bounds(),
            SliceBounds::new(1, 2, 6, 7)
        );
    }
}
