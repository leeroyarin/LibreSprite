// SPDX-License-Identifier: GPL-2.0-only

//! Tag states: cues that play a source tag from a host frame on.
//!
//! Cues are separated by `;`. `N=Tag` is a legacy cue that plays `Tag`
//! from host frame `N` until the next cue. `A-BL=Tag` loops `Tag` over host
//! frames `A` to `B`, and `A-BH=Tag` plays it once, then holds its last
//! frame. Host frames are one-based.

use super::TimelineMapping;
use crate::{Error, Result, Sprite, TagDirection};

/// How a cue plays its tag.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CueKind {
    /// Plays until the next cue, stopping after the tag's repeat count.
    Legacy,
    /// Loops until one-based host frame `last`, ignoring the repeat count.
    Loop { last: u16 },
    /// Plays once, then holds the last frame until host frame `last`.
    Hold { last: u16 },
}

/// One cue of a tag-state string.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cue {
    /// The one-based host frame the cue starts at.
    pub first: u16,
    pub kind: CueKind,
    pub tag: String,
}

impl Cue {
    /// The last one-based host frame the cue covers, if it is bounded.
    fn last(&self) -> Option<u16> {
        match self.kind {
            CueKind::Legacy => None,
            CueKind::Loop { last } | CueKind::Hold { last } => Some(last),
        }
    }
}

/// Parses `states`, checking only its syntax. The empty string has no cues.
pub fn parse(states: &str) -> Result<Vec<Cue>> {
    if states.is_empty() {
        return Ok(Vec::new());
    }
    let mut cues: Vec<Cue> = Vec::new();
    for text in states.split(';') {
        let (frames, tag) = text
            .split_once('=')
            .ok_or(Error::Invalid("each animation state needs frame=Tag"))?;
        if tag.is_empty() {
            return Err(Error::Invalid("an animation state has an empty tag name"));
        }
        let cue = match frames.split_once('-') {
            None => Cue {
                first: frame(frames)?,
                kind: CueKind::Legacy,
                tag: tag.to_owned(),
            },
            Some((first, rest)) => {
                let (last, kind) = match rest.as_bytes().last() {
                    Some(b'L') => (&rest[..rest.len() - 1], CueKind::Loop { last: 0 }),
                    Some(b'H') => (&rest[..rest.len() - 1], CueKind::Hold { last: 0 }),
                    _ => return Err(Error::Invalid("an animation state range needs L or H")),
                };
                let (first, last) = (frame(first)?, frame(last)?);
                if last < first {
                    return Err(Error::Invalid(
                        "an animation state range ends before it starts",
                    ));
                }
                let kind = match kind {
                    CueKind::Loop { .. } => CueKind::Loop { last },
                    _ => CueKind::Hold { last },
                };
                Cue {
                    first,
                    kind,
                    tag: tag.to_owned(),
                }
            }
        };
        match cues.last() {
            None if cue.kind == CueKind::Legacy && cue.first != 1 => {
                return Err(Error::Invalid(
                    "the first animation state without a range must start at frame 1",
                ));
            }
            Some(previous) if cue.first <= previous.last().unwrap_or(previous.first) => {
                return Err(Error::Invalid(
                    "each animation state must start after the previous one",
                ));
            }
            _ => {}
        }
        cues.push(cue);
    }
    Ok(cues)
}

/// Parses `states` and checks that every cue names a tag of `source`.
pub fn validate(states: &str, source: &Sprite) -> Result<Vec<Cue>> {
    let cues = parse(states)?;
    if cues
        .iter()
        .any(|cue| !source.tags().iter().any(|tag| tag.name() == cue.tag))
    {
        return Err(Error::Invalid(
            "each animation state must name an existing source tag",
        ));
    }
    Ok(cues)
}

fn frame(text: &str) -> Result<u16> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::Invalid("animation state frames must be numbers"));
    }
    text.parse()
        .ok()
        .filter(|&frame| frame > 0)
        .ok_or(Error::Invalid("animation state frames start at 1"))
}

/// The cue that plays at zero-based host frame `host`: the last cue
/// starting at or before it that is a legacy cue or a range still running.
/// After a range ends, the previous legacy cue resumes from its own start.
pub fn active_cue(cues: &[Cue], host: u16) -> Option<&Cue> {
    cues.iter()
        .rev()
        .find(|cue| cue.first - 1 <= host && cue.last().is_none_or(|last| host < last))
}

/// The zero-based source frame shown at host frame `host`, or `None` when
/// no cue is active and the plain mapping applies. A cue whose tag the
/// source lacks shows source frame 0.
pub fn source_frame(
    cues: &[Cue],
    host: u16,
    mapping: TimelineMapping,
    source: &Sprite,
) -> Option<u16> {
    let cue = active_cue(cues, host)?;
    let count = source.frames().len() as u16;
    let Some(tag) = source.tags().iter().find(|tag| tag.name() == cue.tag) else {
        return Some(0);
    };
    if count == 0 {
        return Some(0);
    }
    let from = tag.from().min(count - 1);
    let to = tag.to().min(count - 1).max(from);
    let length = u32::from(to - from) + 1;
    let ping_pong = matches!(
        tag.direction(),
        TagDirection::PingPong | TagDirection::PingPongReverse
    );
    let period = if ping_pong && length > 1 {
        2 * (length - 1)
    } else {
        length
    };
    let step = u32::from(host - (cue.first - 1));
    let step = match cue.kind {
        CueKind::Hold { .. } => step.min(period - 1),
        CueKind::Loop { .. } => step,
        CueKind::Legacy => match mapping {
            TimelineMapping::Fixed => 0,
            TimelineMapping::Hold => step.min(period - 1),
            TimelineMapping::Loop if tag.repeat() > 0 => {
                step.min(period * u32::from(tag.repeat()) - 1)
            }
            TimelineMapping::Loop => step,
        },
    };
    let phase = step % period;
    let offset = if phase < length {
        phase
    } else {
        period - phase
    };
    let offset = match tag.direction() {
        TagDirection::Forward | TagDirection::PingPong => offset,
        TagDirection::Reverse | TagDirection::PingPongReverse => length - 1 - offset,
    };
    Some(from + offset as u16)
}
