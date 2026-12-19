// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{Slice, SliceBounds, SliceKey};

use crate::commands::slice::SliceCommand;
use crate::{Button, Command, Position, Tool, ToolContext};

#[derive(Default)]
pub(super) struct SliceTool {
    drag: Option<Drag>,
    outline: Option<SliceBounds>,
}

struct Drag {
    start: Position,
    move_indices: Vec<usize>,
    marquee_only: bool,
}

fn bounds_between(a: Position, b: Position) -> SliceBounds {
    let extent = |a: i32, b: i32| a.abs_diff(b).saturating_add(1);
    SliceBounds::new(
        a.0.min(b.0),
        a.1.min(b.1),
        extent(a.0, b.0),
        extent(a.1, b.1),
    )
}

fn touches(a: SliceBounds, b: SliceBounds) -> bool {
    let overlap = |a: i32, a_size: u32, b: i32, b_size: u32| {
        i64::from(a) < i64::from(b) + i64::from(b_size)
            && i64::from(b) < i64::from(a) + i64::from(a_size)
    };
    !a.is_empty()
        && !b.is_empty()
        && overlap(a.x(), a.width(), b.x(), b.width())
        && overlap(a.y(), a.height(), b.y(), b.height())
}

fn touched<'a>(
    context: &'a ToolContext<'_>,
    bounds: SliceBounds,
) -> impl Iterator<Item = usize> + 'a {
    context
        .sprite
        .slices()
        .iter()
        .enumerate()
        .filter_map(move |(index, slice)| {
            let key = slice.active_key_at(u32::from(context.frame))?;
            touches(key.bounds(), bounds).then_some(index)
        })
}

impl Tool for SliceTool {
    fn id(&self) -> &'static str {
        "slice"
    }
    fn label(&self) -> &'static str {
        "Slice"
    }
    fn key(&self) -> char {
        'j'
    }
    fn shows_slices(&self) -> bool {
        true
    }
    fn edits(&self) -> bool {
        true
    }

    fn canvas_outline(&self) -> Option<SliceBounds> {
        self.outline
    }

    fn press(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        self.outline = None;
        self.drag = None;
        if context.button != Button::Primary {
            return Vec::new();
        }
        let marquee_only = context.modifiers.add_selection;
        let mut move_indices = Vec::new();
        if !marquee_only && let Some(index) = touched(context, bounds_between(at, at)).last() {
            move_indices = if context.selected_slices.contains(&index) {
                context.selected_slices.to_vec()
            } else {
                vec![index]
            };
        }
        self.drag = Some(Drag {
            start: at,
            move_indices,
            marquee_only,
        });
        Vec::new()
    }

    fn drag(&mut self, _: &ToolContext, at: Position) -> Vec<Command> {
        self.outline = self
            .drag
            .as_ref()
            .filter(|drag| drag.move_indices.is_empty())
            .map(|drag| bounds_between(drag.start, at));
        Vec::new()
    }

    fn release(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        self.outline = None;
        let Some(drag) = self.drag.take() else {
            return Vec::new();
        };
        let frame = u32::from(context.frame);
        if !drag.move_indices.is_empty() {
            let offset = (
                at.0.saturating_sub(drag.start.0),
                at.1.saturating_sub(drag.start.1),
            );
            let indices = drag.move_indices;
            let mut commands = Vec::new();
            if offset != (0, 0) {
                commands.push(Command::Slice(SliceCommand::Move {
                    frame,
                    indices: indices.clone(),
                    offset,
                }));
            }
            commands.push(Command::SelectSlices(indices));
            return commands;
        }

        let bounds = bounds_between(drag.start, at);
        let mut hits: Vec<_> = touched(context, bounds).collect();
        if drag.marquee_only {
            hits.extend_from_slice(context.selected_slices);
            hits.sort_unstable();
            hits.dedup();
        }
        if drag.marquee_only || !hits.is_empty() || drag.start == at {
            return vec![Command::SelectSlices(hits)];
        }
        let slice = Slice::with_keys("Slice", vec![SliceKey::new(frame, bounds)]);
        vec![
            Command::Slice(SliceCommand::Create(slice)),
            Command::SelectSlices(vec![context.sprite.slices().len()]),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, Modifiers, Point};
    use pixelee_codecs::Project;
    use pixelee_core::{Depth, Rgba, Sprite};

    fn drag(doc: &mut Document, tool: &mut SliceTool, from: Point, to: Point) {
        const COLOR: Rgba = [0; 4];
        doc.press(tool, from, COLOR).unwrap();
        doc.drag(tool, to, COLOR).unwrap();
        doc.release(tool, COLOR).unwrap();
    }

    #[test]
    fn marquee_and_group_move_share_one_metadata_edit() {
        let mut sprite = Sprite::blank(20, 20, Depth::Rgba).unwrap();
        sprite.append_frame(80).unwrap();
        let mut doc = Document::new(Project::new(sprite));
        let mut tool = SliceTool::default();
        drag(&mut doc, &mut tool, (1, 3), (4, 5));
        drag(&mut doc, &mut tool, (10, 3), (13, 5));
        let before = doc.sprite().slices().to_vec();
        assert_eq!(doc.selected_slices(), &[1]);

        doc.set_frame(1);
        let revision = doc.session().revision();
        drag(&mut doc, &mut tool, (0, 0), (11, 3));
        assert_eq!(doc.selected_slices(), &[0, 1]);
        assert_eq!(doc.session().revision(), revision);
        drag(&mut doc, &mut tool, (2, 4), (3, 6));
        assert_eq!(doc.selected_slices(), &[0, 1]);
        for (index, x) in [2, 11].into_iter().enumerate() {
            let slice = &doc.sprite().slices()[index];
            assert_eq!(slice.keys()[0], before[index].keys()[0]);
            assert_eq!(
                slice.keys()[1],
                SliceKey::new(1, SliceBounds::new(x, 5, 4, 3))
            );
        }
        doc.undo().unwrap();
        assert_eq!(doc.sprite().slices(), before);
        assert!(doc.selected_slices().is_empty());
        doc.undo().unwrap();
        assert_eq!(doc.sprite().slices().len(), 1);
    }

    #[test]
    fn additive_marquee_does_not_create_a_slice() {
        let mut doc = Document::new(Project::new(Sprite::blank(12, 12, Depth::Rgba).unwrap()));
        let mut tool = SliceTool::default();
        drag(&mut doc, &mut tool, (1, 1), (3, 3));
        let revision = doc.session().revision();
        doc.set_modifiers(Modifiers {
            add_selection: true,
            ..Modifiers::default()
        });
        drag(&mut doc, &mut tool, (8, 8), (10, 10));
        assert_eq!(doc.sprite().slices().len(), 1);
        assert_eq!(doc.selected_slices(), &[0]);
        assert_eq!(doc.session().revision(), revision);
    }
}
