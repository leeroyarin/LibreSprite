// SPDX-License-Identifier: GPL-2.0-only

use egui::{Button, ComboBox, Context, Id, Modal, Response, Sense, StrokeKind, Ui};
use pixelee_core::{BlendMode, Layer, LayerFlag, LayerId};
use pixelee_editor::{Document, commands::layer::LayerCommand};

pub(crate) enum Action {
    Select(LayerId),
    Visible(LayerId, bool),
    Edit(LayerCommand),
}

#[derive(Default)]
pub(crate) struct Panel {
    draft: Option<Properties>,
}

impl Panel {
    pub(crate) fn show(&mut self, ui: &mut Ui, doc_id: usize, doc: &Document) -> Option<Action> {
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            ui.heading("Layers");
            for (label, group) in [("+ Layer", false), ("+ Group", true)] {
                if ui.small_button(label).clicked() {
                    action = Some(Action::Edit(LayerCommand::New {
                        name: None,
                        group,
                        after: doc.layer(),
                    }));
                }
            }
            if ui
                .add_enabled(doc.layer().is_some(), Button::new("Properties").small())
                .clicked()
            {
                self.open_properties(doc_id, doc);
            }
        });

        let layers = doc.sprite().layers();
        let rows = rows(layers);
        let revision = doc.session().revision();
        egui::ScrollArea::vertical()
            .id_salt(("layers", doc_id))
            .show(ui, |ui| {
                for row in rows {
                    let layer = &layers[row.index];
                    let id = layer.id();
                    ui.push_id(id, |ui| {
                        ui.horizontal(|ui| {
                            ui.add_space(f32::from(layer.level().min(8)) * 7.0);
                            if layer.is_group() {
                                let (symbol, tip) = if row.collapsed {
                                    ("▸", "Expand group")
                                } else {
                                    ("▾", "Collapse group")
                                };
                                if ui.small_button(symbol).on_hover_text(tip).clicked() {
                                    action = Some(Action::Edit(LayerCommand::SetCollapsed {
                                        layer: id,
                                        collapsed: !row.collapsed,
                                    }));
                                }
                            }
                            let mut visible = layer.visible();
                            if ui
                                .checkbox(&mut visible, "")
                                .on_hover_text("Layer visibility")
                                .changed()
                            {
                                action = Some(Action::Visible(id, visible));
                            }
                            let lock = if layer.editable() { "Lock" } else { "Unlock" };
                            if ui
                                .small_button(lock)
                                .on_hover_text("Toggle layer editing")
                                .clicked()
                            {
                                action = Some(Action::Edit(LayerCommand::SetLocked {
                                    layer: id,
                                    locked: layer.editable(),
                                }));
                            }
                            let can_move = Row::can_move(layer);
                            let response = ui.add_sized(
                                [ui.available_width().max(1.0), ui.spacing().interact_size.y],
                                Button::new(layer.name())
                                    .selected(doc.layer() == Some(id))
                                    .truncate()
                                    .sense(if can_move {
                                        Sense::click_and_drag()
                                    } else {
                                        Sense::click()
                                    }),
                            );
                            row.start_drag(&response, layers, doc_id, revision);
                            if let Some(command) =
                                row.drop_at(ui, &response, layer, doc_id, revision)
                            {
                                action = Some(Action::Edit(command));
                            } else if response.clicked() {
                                action = Some(Action::Select(id));
                            }
                            if response.double_clicked() {
                                self.draft = Some(Properties::new(doc_id, revision, layer));
                            }
                            response.on_hover_text(layer.name()).context_menu(|ui| {
                                if ui.button("Layer properties").clicked() {
                                    self.draft = Some(Properties::new(doc_id, revision, layer));
                                    ui.close();
                                }
                            });
                        });
                    });
                }
            });
        action
    }

    pub(crate) fn properties_open(&self) -> bool {
        self.draft.is_some()
    }

    pub(crate) fn open_properties(&mut self, doc_id: usize, doc: &Document) {
        if let Some(layer) = doc.layer().and_then(|id| doc.sprite().layer(id)) {
            self.draft = Some(Properties::new(doc_id, doc.session().revision(), layer));
        }
    }

    pub(crate) fn properties(
        &mut self,
        ctx: &Context,
        doc_id: usize,
        doc: &Document,
    ) -> Option<Action> {
        let draft = self.draft.as_mut()?;
        if (draft.document, draft.revision) != (doc_id, doc.session().revision())
            || doc.sprite().layer(draft.layer).is_none()
        {
            self.draft = None;
            return None;
        }
        let modal = Modal::new(Id::unique("layer_properties")).show(ctx, |ui| {
            ui.set_min_width(240.0);
            ui.heading("Layer properties");
            ui.label("Name");
            ui.text_edit_singleline(&mut draft.name);
            if draft.can_style {
                ui.add(egui::Slider::new(&mut draft.opacity, 0..=255).text("Opacity"));
                ComboBox::from_label("Blend mode")
                    .selected_text(blend_label(draft.blend))
                    .show_ui(ui, |ui| {
                        for (mode, label) in BLEND_MODES {
                            ui.selectable_value(&mut draft.blend, mode, label);
                        }
                    });
            }
            ui.horizontal(|ui| {
                let confirm = ui.button("Apply").clicked();
                if ui.button("Cancel").clicked() {
                    ui.close();
                }
                confirm
            })
            .inner
        });
        if modal.inner {
            return self.draft.take().map(|draft| Action::Edit(draft.command()));
        }
        if modal.should_close() {
            self.draft = None;
        }
        None
    }

    pub(crate) fn forget_document(&mut self, doc_id: usize) {
        if self
            .draft
            .as_ref()
            .is_some_and(|draft| draft.document == doc_id)
        {
            self.draft = None;
        }
    }
}

pub(crate) fn rows(layers: &[Layer]) -> Vec<Row> {
    // The model orders siblings bottom to top and stores groups before their children.
    let root = layers.len();
    let mut children = vec![Vec::new(); root + 1];
    let mut groups: Vec<usize> = Vec::new();
    for (index, layer) in layers.iter().enumerate() {
        while groups
            .last()
            .is_some_and(|&group| layers[group].level() >= layer.level())
        {
            groups.pop();
        }
        children[groups.last().copied().unwrap_or(root)].push(index);
        if layer.is_group() {
            groups.push(index);
        }
    }

    let mut pending = Vec::new();
    let mut rows = Vec::new();
    let append = |pending: &mut Vec<Row>, parent: usize| {
        let siblings = &children[parent];
        for (offset, &index) in siblings.iter().enumerate() {
            let layer = &layers[index];
            let collapsed = layer.flags().contains(LayerFlag::Collapsed);
            pending.push(Row {
                index,
                collapsed,
                parent: layers.get(parent).map(Layer::id),
                above: siblings.get(offset + 1).map(|&index| layers[index].id()),
            });
        }
    };
    append(&mut pending, root);
    while let Some(row) = pending.pop() {
        if !row.collapsed {
            append(&mut pending, row.index);
        }
        rows.push(row);
    }
    rows
}

pub(crate) struct Row {
    pub(crate) index: usize,
    pub(crate) collapsed: bool,
    parent: Option<LayerId>,
    above: Option<LayerId>,
}

#[derive(Clone, Copy)]
struct Drag {
    document: usize,
    revision: u64,
    layer: LayerId,
    start: usize,
    end: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placement {
    Above,
    Inside,
    Below,
}

impl Row {
    pub(crate) fn can_move(layer: &Layer) -> bool {
        !layer.background() && !layer.flags().contains(LayerFlag::LockMovement)
    }

    pub(crate) fn start_drag(
        &self,
        response: &Response,
        layers: &[Layer],
        document: usize,
        revision: u64,
    ) {
        let layer = &layers[self.index];
        if Self::can_move(layer) && response.drag_started() {
            let end = layers[self.index + 1..]
                .iter()
                .position(|next| next.level() <= layer.level())
                .map_or(layers.len(), |offset| self.index + 1 + offset);
            response.dnd_set_drag_payload(Drag {
                document,
                revision,
                layer: layer.id(),
                start: self.index,
                end,
            });
        }
    }

    pub(crate) fn drop_at(
        &self,
        ui: &Ui,
        response: &Response,
        layer: &Layer,
        document: usize,
        revision: u64,
    ) -> Option<LayerCommand> {
        let drag = response.dnd_hover_payload::<Drag>()?;
        let pointer = ui.input(|input| input.pointer.interact_pos())?;
        let rect = response.rect;
        let fraction = (pointer.y - rect.top()) / rect.height();
        let placement = if layer.is_group() && (0.25..=0.75).contains(&fraction) {
            Placement::Inside
        } else if fraction < 0.5 {
            Placement::Above
        } else {
            Placement::Below
        };
        let command = self.move_command(&drag, layer, document, revision, placement)?;
        let stroke = ui.visuals().selection.stroke;
        match placement {
            Placement::Inside => {
                ui.painter()
                    .rect_stroke(rect, 3.0, stroke, StrokeKind::Inside);
            }
            Placement::Above => {
                ui.painter()
                    .line_segment([rect.left_top(), rect.right_top()], stroke);
            }
            Placement::Below => {
                ui.painter()
                    .line_segment([rect.left_bottom(), rect.right_bottom()], stroke);
            }
        };
        response.dnd_release_payload::<Drag>().map(|_| command)
    }

    fn move_command(
        &self,
        drag: &Drag,
        layer: &Layer,
        document: usize,
        revision: u64,
        placement: Placement,
    ) -> Option<LayerCommand> {
        if (drag.document, drag.revision) != (document, revision)
            || (drag.start..drag.end).contains(&self.index)
        {
            return None;
        }
        let (parent, before) = match placement {
            Placement::Above => (self.parent, self.above),
            Placement::Inside => (Some(layer.id()), None),
            Placement::Below if layer.background() => return None,
            Placement::Below => (self.parent, Some(layer.id())),
        };
        if before == Some(drag.layer) {
            return None;
        }
        Some(LayerCommand::Move {
            layer: drag.layer,
            parent,
            before,
        })
    }
}

struct Properties {
    document: usize,
    revision: u64,
    layer: LayerId,
    name: String,
    opacity: u8,
    blend: BlendMode,
    can_style: bool,
}

impl Properties {
    fn new(document: usize, revision: u64, layer: &Layer) -> Self {
        Self {
            document,
            revision,
            layer: layer.id(),
            name: layer.name().to_owned(),
            opacity: layer.opacity(),
            blend: layer.blend(),
            can_style: !layer.is_group() && !layer.background(),
        }
    }

    fn command(self) -> LayerCommand {
        LayerCommand::Properties {
            layer: self.layer,
            name: self.name,
            opacity: self.opacity,
            blend: self.blend,
        }
    }
}

const BLEND_MODES: [(BlendMode, &str); 19] = [
    (BlendMode::Normal, "Normal"),
    (BlendMode::Multiply, "Multiply"),
    (BlendMode::Screen, "Screen"),
    (BlendMode::Overlay, "Overlay"),
    (BlendMode::Darken, "Darken"),
    (BlendMode::Lighten, "Lighten"),
    (BlendMode::ColorDodge, "Color dodge"),
    (BlendMode::ColorBurn, "Color burn"),
    (BlendMode::HardLight, "Hard light"),
    (BlendMode::SoftLight, "Soft light"),
    (BlendMode::Difference, "Difference"),
    (BlendMode::Exclusion, "Exclusion"),
    (BlendMode::Hue, "Hue"),
    (BlendMode::Saturation, "Saturation"),
    (BlendMode::Color, "Color"),
    (BlendMode::Luminosity, "Luminosity"),
    (BlendMode::Addition, "Addition"),
    (BlendMode::Subtract, "Subtract"),
    (BlendMode::Divide, "Divide"),
];

fn blend_label(blend: BlendMode) -> &'static str {
    BLEND_MODES
        .iter()
        .find(|(mode, _)| *mode == blend)
        .map_or(blend.name(), |(_, label)| label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Vec2;
    use pixelee_codecs::Project;
    use pixelee_core::{Depth, Sprite};

    fn fixture() -> (Sprite, [LayerId; 5]) {
        let mut sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
        let base = sprite.layer_id_at(0).unwrap();
        let group = sprite
            .insert_layer_after(Layer::group("Group"), None)
            .unwrap();
        let inner = sprite
            .insert_layer_after(Layer::group("Inner"), None)
            .unwrap();
        let child = sprite
            .insert_layer_after(Layer::image("Child"), None)
            .unwrap();
        let top = sprite
            .insert_layer_after(Layer::image("Top"), None)
            .unwrap();
        sprite.restack_layer(inner, Some(group), None).unwrap();
        sprite.restack_layer(child, Some(inner), None).unwrap();
        (sprite, [base, group, inner, child, top])
    }

    #[test]
    fn group_expand_collapse() {
        let (sprite, [base, group, inner, child, top]) = fixture();
        let mut doc = Document::new(pixelee_codecs::Project::new(sprite));
        let ids = |doc: &Document| {
            rows(doc.sprite().layers())
                .iter()
                .map(|row| doc.sprite().layer_id_at(row.index).unwrap())
                .collect::<Vec<_>>()
        };
        let collapse = |doc: &mut Document, layer, collapsed| {
            doc.edit_layer(LayerCommand::SetCollapsed { layer, collapsed })
                .unwrap();
        };
        assert_eq!(ids(&doc), [top, group, inner, child, base]);
        collapse(&mut doc, inner, true);
        assert_eq!(ids(&doc), [top, group, inner, base]);
        collapse(&mut doc, group, true);
        assert_eq!(ids(&doc), [top, group, base]);
        collapse(&mut doc, group, false);
        assert_eq!(ids(&doc), [top, group, inner, base]);
        assert!(doc.sprite().layer(child).unwrap().visible());
        assert!(doc.undo().is_some());
        assert_eq!(ids(&doc), [top, group, base]);
    }

    #[test]
    fn new_group_wraps_selected_range() {
        let (sprite, [base, group, inner, child, top]) = fixture();
        let mut doc = Document::new(pixelee_codecs::Project::new(sprite));
        doc.edit_layer(LayerCommand::Group {
            layers: vec![],
            after: Some(top),
        })
        .unwrap();
        let empty = doc.layer().unwrap();
        assert_eq!(doc.sprite().layer(empty).unwrap().level(), 0);
        assert_eq!(doc.sprite().layers().len(), 6);
        doc.undo().unwrap();

        doc.edit_layer(LayerCommand::Group {
            layers: vec![top, group, child],
            after: Some(base),
        })
        .unwrap();
        let wrapped = doc.layer().unwrap();
        let ids = doc
            .sprite()
            .layers()
            .iter()
            .map(Layer::id)
            .collect::<Vec<_>>();
        assert_eq!(ids, [base, wrapped, group, inner, child, top]);
        for (id, depth) in [(group, 1), (inner, 2), (child, 3), (top, 1)] {
            assert_eq!(doc.sprite().layer(id).unwrap().level(), depth);
        }
        doc.undo().unwrap();
        assert_eq!(doc.sprite().layers().len(), 5);
        assert!(
            doc.edit_layer(LayerCommand::Group {
                layers: vec![top, child],
                after: None,
            })
            .is_err()
        );
        assert_eq!(doc.sprite().layers().len(), 5);
    }

    #[test]
    fn group_toggle_children_visibility() {
        let (mut sprite, [_, group, inner, child, _]) = fixture();
        sprite.set_layer_visible(inner, false).unwrap();
        let mut doc = Document::new(pixelee_codecs::Project::new(sprite));
        doc.set_layer_visible(group, false).unwrap();
        assert!(!doc.sprite().layer_effectively_visible(child));
        assert!(doc.sprite().layer(child).unwrap().visible());
        doc.set_layer_visible(group, true).unwrap();
        assert!(!doc.sprite().layer_effectively_visible(child));
        assert!(!doc.sprite().layer(inner).unwrap().visible());
        doc.set_layer_visible(inner, true).unwrap();
        assert!(doc.sprite().layer_effectively_visible(child));
        doc.edit_layer(LayerCommand::SetLocked {
            layer: group,
            locked: true,
        })
        .unwrap();
        assert!(!doc.sprite().layer_effectively_editable(child));
        assert!(doc.sprite().layer(child).unwrap().editable());
    }

    #[test]
    fn drag_layers_into_and_out_of_groups() {
        let (sprite, [base, group, _, _, top]) = fixture();
        let mut doc = Document::new(pixelee_codecs::Project::new(sprite));
        for (target, placement, level) in
            [(group, Placement::Inside, 1), (base, Placement::Above, 0)]
        {
            let sprite = doc.sprite();
            let rows = rows(sprite.layers());
            let find = |id| {
                rows.iter()
                    .find(|row| sprite.layer_id_at(row.index) == Some(id))
                    .unwrap()
            };
            let start = find(top).index;
            let drag = Drag {
                document: 1,
                revision: 0,
                layer: top,
                start,
                end: start + 1,
            };
            let command = find(target)
                .move_command(&drag, sprite.layer(target).unwrap(), 1, 0, placement)
                .unwrap();
            doc.edit_layer(command).unwrap();
            assert_eq!(doc.sprite().layer(top).unwrap().level(), level);
        }
        doc.undo().unwrap();
        assert_eq!(doc.sprite().layer(top).unwrap().level(), 1);
        doc.undo().unwrap();
        assert_eq!(doc.sprite().layer(top).unwrap().level(), 0);
    }

    #[test]
    fn drop_routes_above_below_and_into_groups_by_stable_id() {
        let (sprite, [base, group, inner, child, top]) = fixture();
        let rows = rows(sprite.layers());
        let row = |id| {
            rows.iter()
                .find(|row| sprite.layer_id_at(row.index) == Some(id))
                .unwrap()
        };
        let drag = Drag {
            document: 7,
            revision: 9,
            layer: top,
            start: row(top).index,
            end: row(top).index + 1,
        };
        let command =
            |id, placement| row(id).move_command(&drag, sprite.layer(id).unwrap(), 7, 9, placement);
        assert!(matches!(
            command(base, Placement::Above),
            Some(LayerCommand::Move { layer, parent: None, before: Some(before) })
                if layer == top && before == group
        ));
        assert!(matches!(
            command(group, Placement::Below),
            Some(LayerCommand::Move { layer, parent: None, before: Some(before) })
                if layer == top && before == group
        ));
        let cmd = command(inner, Placement::Inside).unwrap();
        let mut doc = Document::new(Project::new(sprite.clone()));
        doc.edit_layer(cmd).unwrap();
        assert_eq!(doc.sprite().layer(top).unwrap().level(), 2);
        assert_eq!(doc.sprite().layer(child).unwrap().level(), 2);
        doc.undo().unwrap();
        assert_eq!(doc.sprite().layer(top).unwrap().level(), 0);

        let moving_group = Drag {
            layer: group,
            start: row(group).index,
            end: row(child).index + 1,
            ..drag
        };
        let target = sprite.layer(inner).unwrap();
        assert!(
            row(inner)
                .move_command(&moving_group, target, 7, 9, Placement::Inside)
                .is_none()
        );
        assert!(
            row(inner)
                .move_command(&drag, target, 8, 9, Placement::Inside)
                .is_none()
        );
        assert!(
            row(inner)
                .move_command(&drag, target, 7, 10, Placement::Inside)
                .is_none()
        );
    }

    #[test]
    fn drop_keeps_the_background_at_the_bottom() {
        let (mut sprite, [base, _, _, _, top]) = fixture();
        sprite.convert_to_background(base, &[0, 0, 0, 255]).unwrap();
        let rows = rows(sprite.layers());
        let find = |id| {
            rows.iter()
                .find(|row| sprite.layer_id_at(row.index) == Some(id))
                .unwrap()
        };
        let drag = Drag {
            document: 1,
            revision: 0,
            layer: top,
            start: find(top).index,
            end: find(top).index + 1,
        };
        let row = find(base);
        let background = sprite.layer(base).unwrap();
        assert!(
            row.move_command(&drag, background, 1, 0, Placement::Below)
                .is_none()
        );
        assert!(
            row.move_command(&drag, background, 1, 0, Placement::Above)
                .is_some()
        );
    }

    #[test]
    fn dragging_the_layer_widget_into_a_group_moves_the_layer() {
        use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape};

        let (sprite, [_, group, _, _, top]) = fixture();
        let mut doc = Document::new(Project::new(sprite));
        let mut panel = Panel::default();
        let ctx = Context::default();
        let mouse = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        let mut run = |events| {
            let mut action = None;
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 400.0))),
                    events,
                    ..RawInput::default()
                },
                |ui| action = panel.show(ui, 1, &doc),
            );
            let center = |label| {
                output
                    .shapes
                    .iter()
                    .find_map(|clipped| match &clipped.shape {
                        Shape::Text(text) if text.galley.text() == label => {
                            Some(text.visual_bounding_rect().center())
                        }
                        _ => None,
                    })
            };
            let positions = (center("Top"), center("Group"));
            output.textures_delta.clear();
            (action, positions)
        };

        let (_, (source, target)) = run(Vec::new());
        let (source, target) = (source.unwrap(), target.unwrap());
        assert!(
            run(vec![Event::PointerMoved(source), mouse(source, true)])
                .0
                .is_none()
        );
        assert!(run(vec![Event::PointerMoved(target)]).0.is_none());
        let Some(Action::Edit(
            command @ LayerCommand::Move {
                layer,
                parent: Some(parent),
                ..
            },
        )) = run(vec![mouse(target, false)]).0
        else {
            panic!("dropping the Top row onto the Group row should issue a layer move");
        };
        assert_eq!((layer, parent), (top, group));
        assert!(doc.edit_layer(command).unwrap().is_some());
        assert_eq!(doc.sprite().layer(top).unwrap().level(), 1);
    }

    #[test]
    fn properties_draft_does_not_mutate_until_applied_and_undoes_as_one_edit() {
        let (sprite, [base, group, ..]) = fixture();
        let mut doc = Document::new(Project::new(sprite));
        let mut panel = Panel::default();
        doc.set_layer(group);
        panel.open_properties(5, &doc);
        assert!(!panel.draft.as_ref().unwrap().can_style);
        doc.set_layer(base);
        panel.open_properties(5, &doc);
        let mut draft = panel.draft.take().unwrap();
        assert!(draft.can_style);
        let original = doc.sprite().layer(base).unwrap().clone();
        draft.name = "Ink".into();
        draft.opacity = 145;
        draft.blend = BlendMode::Multiply;
        assert_eq!(doc.sprite().layer(base).unwrap(), &original);
        doc.edit_layer(draft.command()).unwrap();
        let changed = doc.sprite().layer(base).unwrap();
        assert_eq!(
            (changed.name(), changed.opacity(), changed.blend()),
            ("Ink", 145, BlendMode::Multiply)
        );
        doc.undo().unwrap();
        assert_eq!(doc.sprite().layer(base).unwrap(), &original);
        assert!(doc.undo().is_none());
    }

    #[test]
    fn properties_closes_on_revision_or_document_change_and_escape() {
        use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect};

        let (sprite, [base, ..]) = fixture();
        let mut doc = Document::new(Project::new(sprite));
        let mut panel = Panel::default();
        let ctx = Context::default();
        panel.open_properties(7, &doc);
        assert!(panel.properties(&ctx, 8, &doc).is_none());
        assert!(!panel.properties_open());
        panel.open_properties(7, &doc);
        doc.set_layer_visible(base, false).unwrap();
        assert!(panel.properties(&ctx, 7, &doc).is_none());
        assert!(!panel.properties_open());

        panel.open_properties(7, &doc);
        for events in [
            Vec::new(),
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        ] {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0))),
                    events,
                    ..RawInput::default()
                },
                |_| assert!(panel.properties(&ctx, 7, &doc).is_none()),
            );
            output.textures_delta.clear();
        }
        assert!(!panel.properties_open());
    }
}
