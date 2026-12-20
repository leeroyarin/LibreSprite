// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{Slice, SliceBounds, SliceKey};

use crate::commands::slice::{SliceCommand, group_bounds, resize_handles};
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
    resize: Option<(SliceBounds, (i8, i8))>,
}

impl Drag {
    fn resize_to(&self, at: Position) -> Option<(SliceBounds, SliceBounds)> {
        let (before, (dx, dy)) = self.resize?;
        let axis = |start: i32, size: u32, side: i8, delta: i64| {
            let mut first = i64::from(start);
            let mut end = first + i64::from(size);
            match side {
                -1 => first = (first + delta).min(end - 1),
                1 => end = (end + delta).max(first + 1),
                _ => {}
            }
            Some((i32::try_from(first).ok()?, u32::try_from(end - first).ok()?))
        };
        let (x, w) = axis(
            before.x(),
            before.width(),
            dx,
            i64::from(at.0) - i64::from(self.start.0),
        )?;
        let (y, h) = axis(
            before.y(),
            before.height(),
            dy,
            i64::from(at.1) - i64::from(self.start.1),
        )?;
        Some((before, SliceBounds::new(x, y, w, h)))
    }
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
        let resize = if marquee_only {
            None
        } else {
            group_bounds(context.sprite, context.frame, context.selected_slices).and_then(
                |bounds| {
                    resize_handles(bounds)
                        .find_map(|(axis, point)| (point == at).then_some((bounds, axis)))
                },
            )
        };
        if resize.is_some() {
            move_indices = context.selected_slices.to_vec();
        } else if !marquee_only && let Some(index) = touched(context, bounds_between(at, at)).last()
        {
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
            resize,
        });
        Vec::new()
    }

    fn drag(&mut self, _: &ToolContext, at: Position) -> Vec<Command> {
        self.outline = self.drag.as_ref().and_then(|drag| {
            if drag.resize.is_some() {
                drag.resize_to(at).map(|(_, after)| after)
            } else {
                drag.move_indices
                    .is_empty()
                    .then(|| bounds_between(drag.start, at))
            }
        });
        Vec::new()
    }

    fn release(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        self.outline = None;
        let Some(drag) = self.drag.take() else {
            return Vec::new();
        };
        let frame = u32::from(context.frame);
        if drag.resize.is_some() {
            let Some((before, after)) = drag.resize_to(at) else {
                return Vec::new();
            };
            let selected = drag.move_indices;
            return vec![
                Command::Slice(SliceCommand::Resize {
                    frame,
                    indices: selected.clone(),
                    before,
                    after,
                }),
                Command::SelectSlices(selected),
            ];
        }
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
    fn resize_handle_scales_both_slices_and_undo_restores_them() {
        let mut sprite = Sprite::blank(40, 40, Depth::Rgba).unwrap();
        sprite.append_frame(70).unwrap();
        let key = SliceKey::new(0, SliceBounds::new(1, 3, 4, 3))
            .with_center(pixelee_core::SliceCenter::new(1, 1, 2, 1))
            .with_pivot(pixelee_core::SlicePivot::new(2, 2));
        sprite.add_slice(Slice::with_keys("First", vec![key]));
        sprite.add_slice(Slice::with_keys(
            "Second",
            vec![SliceKey::new(0, SliceBounds::new(10, 3, 4, 3))],
        ));
        let mut doc = Document::new(Project::new(sprite));
        let mut tool = SliceTool::default();
        doc.set_frame(1);
        drag(&mut doc, &mut tool, (0, 0), (13, 5));
        assert_eq!(doc.selected_slices(), &[0, 1]);
        let before = doc.sprite().slices().to_vec();
        drag(&mut doc, &mut tool, (13, 5), (26, 8));
        let slices = doc.sprite().slices();
        assert_eq!(slices[0].keys()[0], key);
        assert_eq!(slices[0].keys()[1].bounds(), SliceBounds::new(1, 3, 8, 6));
        assert_eq!(
            slices[0].keys()[1].center(),
            Some(pixelee_core::SliceCenter::new(2, 2, 4, 2))
        );
        assert_eq!(
            slices[0].keys()[1].pivot(),
            Some(pixelee_core::SlicePivot::new(4, 4))
        );
        assert_eq!(slices[1].keys()[1].bounds(), SliceBounds::new(19, 3, 8, 6));
        doc.undo().unwrap();
        assert_eq!(doc.sprite().slices(), before);
        assert!(doc.undo().is_none());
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
