// SPDX-License-Identifier: GPL-2.0-only

//! Frame playback ordering for editor preview and export.

use crate::{Error, Result, Sprite, Tag, TagDirection};

/// Selects how tag repeat count, direction, and nested subtags are expanded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlaybackMode {
    /// Interactive editor playback: `repeat == 0` loops indefinitely.
    Editor,
    /// Export playback: `repeat == 0` plays once (one pass for Forward/Reverse, two legs for Ping-pong).
    Export { play_subtags: bool },
}

impl TagDirection {
    /// Returns the reverse-order counterpart used when a parent ping-pong leg plays backwards.
    pub fn reversed(self) -> Self {
        match self {
            Self::Forward => Self::Reverse,
            Self::Reverse => Self::Forward,
            Self::PingPong => Self::PingPongReverse,
            Self::PingPongReverse => Self::PingPong,
        }
    }

    pub fn is_ping_pong(self) -> bool {
        matches!(self, Self::PingPong | Self::PingPongReverse)
    }

    pub fn starts_descending(self) -> bool {
        matches!(self, Self::Reverse | Self::PingPongReverse)
    }
}

/// Interactive step-by-step playback state for one range or tag.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TagPlayer {
    from: u16,
    to: u16,
    direction: TagDirection,
    repeat: u16,
    descending: bool,
    remaining_legs: Option<u16>,
    finished: bool,
}

impl TagPlayer {
    /// Starts interactive editor playback at `starting_frame` (`repeat == 0` loops forever).
    pub fn new(
        from: u16,
        to: u16,
        direction: TagDirection,
        repeat: u16,
        starting_frame: u16,
    ) -> Self {
        let (from, to) = if from <= to { (from, to) } else { (to, from) };
        let mut descending = direction.starts_descending();
        if from < to && direction.is_ping_pong() {
            if starting_frame <= from {
                descending = false;
            } else if starting_frame >= to {
                descending = true;
            }
        }
        Self {
            from,
            to,
            direction,
            repeat,
            descending,
            remaining_legs: (repeat > 0).then_some(repeat),
            finished: false,
        }
    }

    /// Starts interactive editor playback for `tag` at `starting_frame`.
    pub fn from_tag(tag: &Tag, starting_frame: u16) -> Self {
        Self::new(
            tag.from(),
            tag.to(),
            tag.direction(),
            tag.repeat(),
            starting_frame,
        )
    }

    pub fn from(&self) -> u16 {
        self.from
    }

    pub fn to(&self) -> u16 {
        self.to
    }

    pub fn direction(&self) -> TagDirection {
        self.direction
    }

    pub fn repeat(&self) -> u16 {
        self.repeat
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Advances from `frame` within `0..=last_frame`, returning `None` when finite repeats finish.
    pub fn next_frame(&mut self, frame: u16, last_frame: u16) -> Option<u16> {
        if self.finished {
            return None;
        }
        let from = self.from.min(last_frame);
        let to = self.to.min(last_frame).max(from);
        if from == to {
            if let Some(rem) = &mut self.remaining_legs {
                *rem = rem.saturating_sub(1);
                if *rem == 0 {
                    self.finished = true;
                    return None;
                }
            }
            return Some(from);
        }
        if frame < from || frame > to {
            return Some(if self.descending { to } else { from });
        }
        match self.direction {
            TagDirection::Forward => {
                if frame == to {
                    if self.consume_leg() { Some(from) } else { None }
                } else {
                    Some(frame + 1)
                }
            }
            TagDirection::Reverse => {
                if frame == from {
                    if self.consume_leg() { Some(to) } else { None }
                } else {
                    Some(frame - 1)
                }
            }
            TagDirection::PingPong | TagDirection::PingPongReverse => {
                if frame == from && self.descending {
                    if !self.consume_leg() {
                        return None;
                    }
                    self.descending = false;
                } else if frame == to && !self.descending {
                    if !self.consume_leg() {
                        return None;
                    }
                    self.descending = true;
                }
                Some(if self.descending {
                    frame - 1
                } else {
                    frame + 1
                })
            }
        }
    }

    fn consume_leg(&mut self) -> bool {
        let Some(rem) = &mut self.remaining_legs else {
            return true;
        };
        *rem = rem.saturating_sub(1);
        if *rem == 0 {
            self.finished = true;
            false
        } else {
            true
        }
    }
}

#[derive(Clone, Debug)]
struct TagSpec {
    from: u16,
    to: u16,
    direction: TagDirection,
    repeat: u16,
}

#[derive(Clone, Debug)]
struct StackEntry {
    tag_index: Option<usize>,
    from: u16,
    to: u16,
    direction: TagDirection,
    /// `None` means infinite (editor `repeat == 0`).
    total_legs: Option<u16>,
    leg: u16,
    cursor: u16,
    end: u16,
    ascending: bool,
    leg_done: bool,
    omit_loop_endpoint: bool,
}

impl StackEntry {
    fn new(
        tag_index: Option<usize>,
        from: u16,
        to: u16,
        direction: TagDirection,
        total_legs: Option<u16>,
    ) -> Self {
        let mut entry = Self {
            tag_index,
            from,
            to,
            direction,
            total_legs,
            leg: 0,
            cursor: from,
            end: to,
            ascending: !direction.starts_descending(),
            leg_done: false,
            omit_loop_endpoint: false,
        };
        entry.init_leg(0);
        entry
    }

    fn init_leg(&mut self, leg: u16) {
        self.leg = leg;
        self.leg_done = false;
        self.ascending = match self.direction {
            TagDirection::Forward => true,
            TagDirection::Reverse => false,
            TagDirection::PingPong => leg.is_multiple_of(2),
            TagDirection::PingPongReverse => !leg.is_multiple_of(2),
        };
        if self.from == self.to {
            self.cursor = self.from;
            self.end = self.from;
            return;
        }
        let skip_turnaround = self.direction.is_ping_pong() && leg > 0;
        if self.ascending {
            self.cursor = if skip_turnaround {
                self.from + 1
            } else {
                self.from
            };
            self.end = self.to;
        } else {
            self.cursor = if skip_turnaround {
                self.to - 1
            } else {
                self.to
            };
            self.end = self.from;
        }
        if self.omit_loop_endpoint && leg == 1 {
            if self.ascending {
                self.end -= 1;
                self.leg_done = self.cursor > self.end;
            } else {
                self.end += 1;
                self.leg_done = self.cursor < self.end;
            }
        }
    }

    fn advance_cursor(&mut self, target: u16) {
        if self.ascending {
            if target >= self.end {
                self.leg_done = true;
            } else {
                self.cursor = target + 1;
            }
        } else if target <= self.end {
            self.leg_done = true;
        } else {
            self.cursor = target - 1;
        }
    }

    fn advance_leg(&mut self) -> bool {
        let next_leg = self.leg + 1;
        if let Some(total) = self.total_legs
            && next_leg >= total
        {
            return false;
        }
        let next_leg = if self.total_legs.is_none() {
            // Keep parity for infinite Ping-pong without overflowing u16.
            if self.direction.is_ping_pong() {
                if next_leg % 2 == 1 { 1 } else { 2 }
            } else {
                1
            }
        } else {
            next_leg
        };
        self.init_leg(next_leg);
        true
    }
}

/// Lazy iterator yielding zero-based frame indices in playback order.
#[derive(Clone, Debug)]
pub struct PlaybackIter {
    tags: Vec<TagSpec>,
    play_subtags: bool,
    stack: Vec<StackEntry>,
}

impl PlaybackIter {
    fn from_parts(
        from: u16,
        to: u16,
        direction: TagDirection,
        repeat: u16,
        tags: Vec<TagSpec>,
        root_tag_index: Option<usize>,
        mode: PlaybackMode,
    ) -> Self {
        let (effective_dir, total_legs, play_subtags) = match mode {
            PlaybackMode::Editor => {
                let legs = (repeat > 0).then_some(repeat);
                (direction, legs, false)
            }
            PlaybackMode::Export {
                play_subtags: false,
            } => (TagDirection::Forward, Some(1), false),
            PlaybackMode::Export { play_subtags: true } => {
                let legs = match repeat {
                    0 if direction.is_ping_pong() => 2,
                    0 => 1,
                    n => n,
                };
                (direction, Some(legs), true)
            }
        };
        let entry = StackEntry::new(root_tag_index, from, to, effective_dir, total_legs);
        Self {
            tags,
            play_subtags,
            stack: vec![entry],
        }
    }

    fn find_subtag(&self, parent_idx: usize, frame: u16) -> Option<usize> {
        let parent = &self.stack[parent_idx];
        let mut best: Option<(usize, u16)> = None;
        for (idx, tag) in self.tags.iter().enumerate() {
            if frame < tag.from || frame > tag.to {
                continue;
            }
            if tag.from < parent.from || tag.to > parent.to {
                continue;
            }
            if parent.tag_index.is_some() && tag.from == parent.from && tag.to == parent.to {
                continue;
            }
            if self.stack.iter().any(|entry| entry.tag_index == Some(idx)) {
                continue;
            }
            let span = tag.to - tag.from;
            if best.is_none_or(|(_, best_span)| span > best_span) {
                best = Some((idx, span));
            }
        }
        best.map(|(idx, _)| idx)
    }
}

impl Iterator for PlaybackIter {
    type Item = u16;

    fn next(&mut self) -> Option<u16> {
        loop {
            let top_idx = self.stack.len().checked_sub(1)?;
            if self.stack[top_idx].leg_done {
                if !self.stack[top_idx].advance_leg() {
                    self.stack.pop();
                }
                continue;
            }
            let cursor = self.stack[top_idx].cursor;
            if self.play_subtags
                && let Some(sub_idx) = self.find_subtag(top_idx, cursor)
            {
                let sub = &self.tags[sub_idx];
                let parent_ascending = self.stack[top_idx].ascending;
                let sub_dir = if parent_ascending {
                    sub.direction
                } else {
                    sub.direction.reversed()
                };
                let sub_legs = match sub.repeat {
                    0 if sub_dir.is_ping_pong() => 2,
                    0 => 1,
                    n => n,
                };
                let boundary = if parent_ascending { sub.to } else { sub.from };
                self.stack[top_idx].advance_cursor(boundary);
                self.stack.push(StackEntry::new(
                    Some(sub_idx),
                    sub.from,
                    sub.to,
                    sub_dir,
                    Some(sub_legs),
                ));
                continue;
            }
            self.stack[top_idx].advance_cursor(cursor);
            return Some(cursor);
        }
    }
}

/// Returns a playback-order iterator for a single standalone `tag`.
pub fn tag_frames(tag: &Tag, mode: PlaybackMode) -> PlaybackIter {
    PlaybackIter::from_parts(
        tag.from(),
        tag.to(),
        tag.direction(),
        tag.repeat(),
        Vec::new(),
        Some(0),
        mode,
    )
}

impl Sprite {
    /// Returns a playback-order iterator for either one `tag` or the full sprite.
    pub fn playback_frames(&self, tag: Option<usize>, mode: PlaybackMode) -> Result<PlaybackIter> {
        self.playback_in(tag, None, None, mode)
    }

    /// Plays a tag or frame range with an optional override for the outer direction.
    pub fn export_playback(
        &self,
        tag: Option<usize>,
        range: Option<(u16, u16)>,
        direction: Option<TagDirection>,
        play_subtags: bool,
    ) -> Result<PlaybackIter> {
        let mut playback =
            self.playback_in(tag, range, direction, PlaybackMode::Export { play_subtags })?;
        if let Some(direction) = direction.filter(|_| !play_subtags) {
            let root = &mut playback.stack[0];
            let legs = if direction.is_ping_pong() && root.from < root.to {
                2
            } else {
                1
            };
            *root = StackEntry::new(root.tag_index, root.from, root.to, direction, Some(legs));
            // A looping image already displays the first endpoint at the start of the next cycle.
            root.omit_loop_endpoint = direction.is_ping_pong();
        }
        Ok(playback)
    }

    fn playback_in(
        &self,
        tag: Option<usize>,
        range: Option<(u16, u16)>,
        direction: Option<TagDirection>,
        mode: PlaybackMode,
    ) -> Result<PlaybackIter> {
        let count = self.frames().len();
        if count == 0 {
            return Err(Error::Invalid("sprite has no frames"));
        }
        let last = (count - 1) as u16;
        let specs: Vec<TagSpec> = self
            .tags()
            .iter()
            .map(|t| TagSpec {
                from: t.from().min(last),
                to: t.to().min(last).max(t.from().min(last)),
                direction: t.direction(),
                repeat: t.repeat(),
            })
            .collect();
        match tag {
            Some(index) => {
                let spec = specs
                    .get(index)
                    .ok_or(Error::Invalid("missing animation tag"))?;
                Ok(PlaybackIter::from_parts(
                    spec.from,
                    spec.to,
                    direction.unwrap_or(spec.direction),
                    spec.repeat,
                    specs,
                    Some(index),
                    mode,
                ))
            }
            None => {
                let (from, to) = range.unwrap_or((0, last));
                if from > to || to > last {
                    return Err(Error::Invalid("invalid playback frame range"));
                }
                Ok(PlaybackIter::from_parts(
                    from,
                    to,
                    direction.unwrap_or(TagDirection::Forward),
                    0,
                    specs,
                    None,
                    mode,
                ))
            }
        }
    }
}
