// SPDX-License-Identifier: GPL-2.0-only

//! Paint gestures over a Timeline range. The tool paints the primary cel
//! live, and its recorded pointer steps run again on the other range cels
//! at the release.

use crate::{Modifiers, Position, Tool, ToolGroup};
use pixelee_core::{CelRange, CelRef, CelTarget, Image, Rgba, Sprite};

/// What the pointer did in one recorded step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pointer {
    Press { continues: bool },
    Drag,
    Release,
}

/// One pointer step with the color and keys it had.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Step {
    pub pointer: Pointer,
    pub at: Position,
    pub color: Rgba,
    pub modifiers: Modifiers,
    pub sensor: super::Sensor,
}

/// The recorded steps of a range paint gesture and the cel it paints live.
pub(crate) struct Replay {
    primary: CelRef,
    steps: Vec<Step>,
}

/// Whether `tool` paints, so its gestures over a range are replayed.
/// Selection tools, the picker and the Move tool are never replayed.
pub(crate) fn replays(tool: &dyn Tool) -> bool {
    tool.edits()
        && matches!(
            tool.group(),
            ToolGroup::Paint | ToolGroup::Shape | ToolGroup::Effect
        )
}

/// Frames of `cel`'s layer whose image or tilemap is the one `cel` shows,
/// `cel`'s own frame included; none when the slot is empty.
fn links(sprite: &Sprite, cel: CelRef) -> Vec<u16> {
    if let Some(image) = sprite.image(cel.frame, cel.layer) {
        return (0..sprite.frames().len())
            .filter_map(|frame| u16::try_from(frame).ok())
            .filter(|&frame| {
                sprite
                    .image(frame, cel.layer)
                    .is_some_and(|other| std::ptr::eq::<Image>(other, image))
            })
            .collect();
    }
    if let Some(tilemap) = sprite.tilemap(cel.frame, cel.layer) {
        return (0..sprite.frames().len())
            .filter_map(|frame| u16::try_from(frame).ok())
            .filter(|&frame| {
                sprite
                    .tilemap(frame, cel.layer)
                    .is_some_and(|other| std::ptr::eq(other, tilemap))
            })
            .collect();
    }
    Vec::new()
}

impl Replay {
    pub fn new(primary: CelRef) -> Self {
        Self {
            primary,
            steps: Vec::new(),
        }
    }

    pub fn primary(&self) -> CelRef {
        self.primary
    }

    pub fn record(&mut self, step: Step) {
        self.steps.push(step);
    }

    /// The steps to run on another cel. With `last`, for tools that redraw
    /// from the gesture start, only the final pointer move before each
    /// press and release is kept.
    pub fn steps(&self, last: bool) -> Vec<Step> {
        self.steps
            .iter()
            .enumerate()
            .filter(|(index, step)| {
                !last
                    || step.pointer != Pointer::Drag
                    || self
                        .steps
                        .get(index + 1)
                        .is_none_or(|next| next.pointer != Pointer::Drag)
            })
            .map(|(_, step)| *step)
            .collect()
    }

    /// The other pixel targets of `range` after the live stroke: groups
    /// expanded by the command rule, linked cels once, empty slots skipped,
    /// and without the primary and the cels that show its pixels. Painting
    /// a linked frame gives it its own pixels, so a frame that shared them
    /// at the press is still painted once.
    pub fn targets(&self, sprite: &Sprite, range: &CelRange) -> Vec<CelRef> {
        let shown = links(sprite, self.primary);
        range
            .cels_for(sprite, CelTarget::Pixels)
            .into_iter()
            .filter(|cel| cel.layer != self.primary.layer || !shown.contains(&cel.frame))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(pointer: Pointer, x: i32) -> Step {
        Step {
            pointer,
            at: (x, 0),
            color: [0; 4],
            modifiers: Modifiers::default(),
            sensor: Default::default(),
        }
    }

    #[test]
    fn last_policy_keeps_the_final_move_before_each_click() {
        let image = Image::blank(1, 1, pixelee_core::Depth::Rgba, 0).unwrap();
        let sprite = Sprite::from_image(image).unwrap();
        let mut replay = Replay::new(CelRef {
            layer: sprite.layers()[0].id(),
            frame: 0,
        });
        let recorded = [
            step(Pointer::Press { continues: false }, 0),
            step(Pointer::Drag, 1),
            step(Pointer::Drag, 2),
            step(Pointer::Release, 2),
            step(Pointer::Drag, 3),
            step(Pointer::Drag, 4),
            step(Pointer::Press { continues: true }, 4),
            step(Pointer::Drag, 5),
            step(Pointer::Drag, 6),
        ];
        for recorded in recorded {
            replay.record(recorded);
        }
        let xs = |steps: Vec<Step>| steps.iter().map(|step| step.at.0).collect::<Vec<_>>();
        assert_eq!(xs(replay.steps(false)), [0, 1, 2, 2, 3, 4, 4, 5, 6]);
        assert_eq!(xs(replay.steps(true)), [0, 2, 2, 4, 4, 6]);
    }
}
