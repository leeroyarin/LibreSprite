// SPDX-License-Identifier: GPL-2.0-only

//! Palette commands, ported from LibreSprite's `cmd_palette_size.cpp`,
//! `cmd_set_palette.cpp`, `cmd_add_color.cpp`, `cmd_change_color.cpp` and
//! `cmd_palette_editor.cpp`, the palette edits of `ui/palette_view.cpp` and
//! `ui/color_bar.cpp`, and `doc/palette.cpp`, `doc/remap.cpp` and
//! `doc/sort_palette.cpp`.
//!
//! As in LibreSprite, editing the palette never changes pixels. Frontends
//! keep the palette from before the first edit, like the color bar's
//! "Remap" button, and call `remap_palette_colors` with it to move indexed
//! pixels to the entries that now hold their colors.

use pixelee_codecs::{Error, Result};
use pixelee_core::ink::find_bestfit;
use pixelee_core::{Depth, PaletteEntry, Rgba, Sprite};

use crate::{Document, Edit, Region, Session};

/// The largest palette the commands make, which bounds memory. ASE stores
/// up to this many entries.
pub const MAX_PALETTE_SIZE: usize = 65_536;

/// The color LibreSprite gives new entries.
const BLACK: Rgba = [0, 0, 0, 255];

/// What `PaletteCommand::Sort` orders entries by, like `SortPaletteBy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteSort {
    Red,
    Green,
    Blue,
    Alpha,
    Hue,
    Saturation,
    Value,
    Lightness,
    Luma,
}

/// The sliders of the palette editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorModel {
    Rgb,
    Hsv,
}

/// One palette editor slider. Red, green and blue belong to the RGB model,
/// hue, saturation and value to the HSV model, and alpha to both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorChannel {
    Red,
    Green,
    Blue,
    Alpha,
    Hue,
    Saturation,
    Value,
}

/// A step of `step_color_index`, like `ChangeColor`'s `increment-index`
/// and `decrement-index`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexStep {
    Next,
    Previous,
}

/// A change to the palette shown at a frame. Each one is an undo step.
/// Picks are entry indices; duplicates are ignored and indices past the end
/// of the palette are an error.
#[derive(Clone, Debug, PartialEq)]
pub enum PaletteCommand {
    /// Replaces the palette, like Set Palette with a loaded palette file
    /// or a preset.
    Set(Vec<PaletteEntry>),
    /// Palette Size and the palette view's resize handle. New entries are
    /// opaque black; sizes below 1 give 1.
    Resize(usize),
    /// Gives the picked entries `color` and keeps their names. The palette
    /// editor's hex field passes an opaque color, and its sliders with one
    /// pick pass the slider color.
    SetEntries { picks: Vec<usize>, color: Rgba },
    /// Add Color: appends `color` unless an entry already has it.
    Add(Rgba),
    /// Clear and Cut in the palette view: removes the picked entries and
    /// closes the gap. A palette keeps at least one entry.
    Remove(Vec<usize>),
    /// Drag and drop: moves the picked entries before `before`. Drops past
    /// the end first grow the palette to `before` entries.
    Move { picks: Vec<usize>, before: usize },
    /// Drag and drop with the copy key: inserts copies of the picked
    /// entries before `before`.
    Copy { picks: Vec<usize>, before: usize },
    /// Paste in the palette view: writes copied entries over the targets in
    /// order, then over the entries after the last target, then appends.
    Paste {
        entries: Vec<PaletteEntry>,
        targets: Vec<usize>,
    },
    /// Reverse Colors. Fewer than two picks reverse the whole palette.
    Reverse(Vec<usize>),
    /// Sort by a channel. Fewer than two picks sort the whole palette.
    Sort {
        picks: Vec<usize>,
        by: PaletteSort,
        ascending: bool,
    },
    /// Gradient: a linear ramp between the first and last pick. The picks
    /// must be one unbroken range.
    Gradient(Vec<usize>),
    /// A palette editor slider in absolute mode with several picks: sets
    /// one channel of each picked entry. RGB values and alpha are 0 to 255,
    /// hue is 0 to 360 degrees, and saturation and value are 0 to 100.
    SetChannel {
        picks: Vec<usize>,
        model: ColorModel,
        channel: ColorChannel,
        value: f64,
    },
    /// Palette editor sliders in relative mode: adds `deltas` to each
    /// picked entry. The deltas are red, green, blue and alpha in the RGB
    /// model, and hue, saturation, value and alpha in the HSV model.
    ShiftChannels {
        picks: Vec<usize>,
        model: ColorModel,
        deltas: [i32; 4],
    },
}

impl Session {
    /// Changes the palette shown at `frame`. Commands that change nothing
    /// return `None`.
    pub fn edit_palette(&mut self, frame: u16, command: PaletteCommand) -> Result<Option<Edit>> {
        self.apply(|sprite| {
            let Some(entries) = next_palette(sprite.palette(frame), command)? else {
                return Ok(None);
            };
            if !sprite.set_palette(frame, entries) {
                return Ok(None);
            }
            Ok(Some(palette_region(sprite)))
        })
    }

    /// The color bar's Remap: moves the indexed pixels of every frame from
    /// the entries of `old` to the entries of the palette shown at `frame`
    /// that hold the same or the closest colors, and moves the transparent
    /// index with them. Other formats do not change.
    pub fn remap_palette_colors(
        &mut self,
        frame: u16,
        old: &[PaletteEntry],
    ) -> Result<Option<Edit>> {
        self.apply(|sprite| {
            if sprite.depth != Depth::Indexed {
                return Ok(None);
            }
            let transparent = usize::from(sprite.transparent);
            let remap = palette_remap(old, sprite.palette(frame), Some(transparent), true);
            let mut changed = sprite.remap_indexed_pixels(&remap);
            let moved = remap.get(transparent).copied().unwrap_or(transparent);
            if let Ok(moved) = u8::try_from(moved)
                && moved != sprite.transparent
            {
                sprite.transparent = moved;
                changed = true;
            }
            Ok(changed.then_some(Region::Document))
        })
    }

    /// Middle click in the palette view: makes `index` the transparent
    /// index of an indexed sprite.
    pub fn set_transparent_index(&mut self, index: u8) -> Result<Option<Edit>> {
        self.apply(|sprite| {
            if sprite.depth != Depth::Indexed || sprite.transparent == index {
                return Ok(None);
            }
            sprite.transparent = index;
            Ok(Some(Region::Document))
        })
    }
}

impl Document {
    /// Changes the palette shown at the current frame as one undo step.
    pub fn edit_palette(&mut self, command: PaletteCommand) -> Result<Option<Edit>> {
        self.finish();
        let frame = self.frame();
        self.session_mut().edit_palette(frame, command)
    }

    /// Remaps indexed pixels from `old` to the current frame's palette.
    pub fn remap_palette_colors(&mut self, old: &[PaletteEntry]) -> Result<Option<Edit>> {
        self.finish();
        let frame = self.frame();
        self.session_mut().remap_palette_colors(frame, old)
    }

    pub fn set_transparent_index(&mut self, index: u8) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().set_transparent_index(index)
    }
}

/// Palette changes repaint indexed sprites only.
fn palette_region(sprite: &Sprite) -> Region {
    if sprite.depth == Depth::Indexed {
        Region::Document
    } else {
        Region::Metadata
    }
}

/// `ChangeColor`: the entry after or before the one that `color` finds, or
/// `None` at the end of the palette. Like `app::Color::getIndex`, a color
/// finds its first exact match, or else its best fit avoiding index 0.
pub fn step_color_index(palette: &[PaletteEntry], color: Rgba, step: IndexStep) -> Option<usize> {
    let index =
        exact_match(palette, color, None).unwrap_or_else(|| bestfit(palette, color, Some(0)));
    match step {
        IndexStep::Next if index + 1 < palette.len() => Some(index + 1),
        IndexStep::Previous if index > 0 => Some(index - 1),
        _ => None,
    }
}

/// `create_remap_to_change_palette`: for each index of `old`, the index of
/// `new` with the same color, or else the closest one. With `remap_mask`,
/// the mask index follows its color when `new` changed that entry.
pub fn palette_remap(
    old: &[PaletteEntry],
    new: &[PaletteEntry],
    old_mask: Option<usize>,
    remap_mask: bool,
) -> Vec<usize> {
    let mut remap = vec![0; old.len().max(new.len())];
    let set = |remap: &mut [usize], from: usize, to: usize| {
        if from < remap.len() {
            remap[from] = to;
        }
    };
    let mut mask = old_mask;
    if let Some(old_mask) = old_mask {
        let color = entry(old, old_mask);
        if remap_mask && color != entry(new, old_mask) {
            mask = exact_match(new, color, None);
            if let Some(found) = mask {
                set(&mut remap, old_mask, found);
            }
        } else {
            set(&mut remap, old_mask, old_mask);
        }
    }
    for (index, old_entry) in old.iter().enumerate() {
        if Some(index) == old_mask {
            continue;
        }
        let color = old_entry.color;
        let target = if color == entry(new, index) {
            index
        } else {
            exact_match(new, color, mask).unwrap_or_else(|| bestfit(new, color, mask))
        };
        set(&mut remap, index, target);
    }
    remap
}

/// `Remap::isFor8bit`: whether no index crosses between 0..=255 and the
/// rest. LibreSprite asks before remapping pixels with other remaps.
pub fn remap_is_for_8bit(remap: &[usize]) -> bool {
    remap
        .iter()
        .enumerate()
        .all(|(from, &to)| (from < 256) == (to < 256))
}

/// `create_remap_to_move_picks`: where each entry goes when the picked
/// entries move before `before`.
pub fn move_picks_remap(picks: &[bool], before: usize) -> Vec<usize> {
    let total = picks.iter().filter(|&&pick| pick).count();
    let before_picked = picks[..before.min(picks.len())]
        .iter()
        .filter(|&&pick| pick)
        .count();
    let start = before - before_picked;
    let (mut picked, mut other) = (0, 0);
    picks
        .iter()
        .map(|&pick| {
            if other == start {
                other += total;
            }
            if pick {
                picked += 1;
                start + picked - 1
            } else {
                other += 1;
                other - 1
            }
        })
        .collect()
}

/// `create_remap_to_expand_palette`: where each entry goes when `count`
/// entries are inserted before `before` in a palette of `size` entries.
pub fn expand_remap(size: usize, count: usize, before: usize) -> Vec<usize> {
    let mut inserted = 0;
    (0..size)
        .map(|index| {
            if index < before {
                index
            } else if index + count < size {
                index + count
            } else {
                inserted += 1;
                before + inserted - 1
            }
        })
        .collect()
}

/// `Palette::getEntry`, which reads transparent black past the end.
fn entry(palette: &[PaletteEntry], index: usize) -> Rgba {
    palette.get(index).map_or([0; 4], |entry| entry.color)
}

fn black() -> PaletteEntry {
    PaletteEntry {
        color: BLACK,
        name: None,
    }
}

/// `Palette::findExactMatch` over every entry.
fn exact_match(palette: &[PaletteEntry], color: Rgba, mask: Option<usize>) -> Option<usize> {
    palette
        .iter()
        .enumerate()
        .position(|(index, entry)| entry.color == color && Some(index) != mask)
}

/// `Palette::findBestfit` with any mask index; it looks at the first 256
/// entries only.
fn bestfit(palette: &[PaletteEntry], color: Rgba, mask: Option<usize>) -> usize {
    match mask {
        Some(mask) if mask > 255 => {
            if color[3] >> 3 == 0 {
                mask
            } else {
                usize::from(find_bestfit(palette, color, None))
            }
        }
        mask => usize::from(find_bestfit(palette, color, mask.map(|mask| mask as u8))),
    }
}

/// `Palette::remap`: entry `i` moves to `remap[i]`.
fn apply_remap(palette: &[PaletteEntry], remap: &[usize]) -> Vec<PaletteEntry> {
    let mut result = vec![black(); palette.len()];
    for (entry, &to) in palette.iter().zip(remap) {
        if let Some(slot) = result.get_mut(to) {
            *slot = entry.clone();
        }
    }
    result
}

fn check_size(size: usize) -> Result<()> {
    if size > MAX_PALETTE_SIZE {
        return Err(Error::Invalid("a palette has at most 65536 entries"));
    }
    Ok(())
}

/// A `PalettePicks` of `size` entries.
fn pick_flags(picks: &[usize], size: usize) -> Result<Vec<bool>> {
    let mut flags = vec![false; size];
    for &pick in picks {
        *flags
            .get_mut(pick)
            .ok_or(Error::Invalid("palette pick out of range"))? = true;
    }
    Ok(flags)
}

/// `PalettePicks::pickAllIfNeeded`.
fn pick_all_if_needed(flags: &mut [bool]) {
    if flags.iter().filter(|&&pick| pick).count() < 2 {
        flags.fill(true);
    }
}

fn picked_indices(flags: &[bool]) -> Vec<usize> {
    (0..flags.len()).filter(|&index| flags[index]).collect()
}

fn next_palette(
    current: &[PaletteEntry],
    command: PaletteCommand,
) -> Result<Option<Vec<PaletteEntry>>> {
    let mut palette = current.to_vec();
    match command {
        PaletteCommand::Set(entries) => {
            if entries.is_empty() {
                return Err(Error::Invalid("a palette needs at least one entry"));
            }
            check_size(entries.len())?;
            return Ok(Some(entries));
        }
        PaletteCommand::Resize(size) => {
            if size == current.len() {
                return Ok(None);
            }
            let size = size.max(1);
            check_size(size)?;
            palette.resize(size, black());
        }
        PaletteCommand::SetEntries { picks, color } => {
            let flags = pick_flags(&picks, palette.len())?;
            for (entry, _) in palette.iter_mut().zip(flags).filter(|(_, pick)| *pick) {
                entry.color = color;
            }
        }
        PaletteCommand::Add(color) => {
            if exact_match(current, color, None).is_some() {
                return Ok(None);
            }
            check_size(palette.len() + 1)?;
            palette.push(PaletteEntry { color, name: None });
        }
        PaletteCommand::Remove(picks) => {
            let flags = pick_flags(&picks, palette.len())?;
            let count = flags.iter().filter(|&&pick| pick).count();
            if count == 0 {
                return Ok(None);
            }
            // `PaletteView::clearSelection`.
            palette.truncate((current.len() - count).max(1));
            let remap = move_picks_remap(&flags, current.len());
            for (index, entry) in current.iter().enumerate() {
                if !flags[index]
                    && let Some(slot) = palette.get_mut(remap[index])
                {
                    *slot = entry.clone();
                }
            }
        }
        PaletteCommand::Move { picks, before } => {
            // `PaletteView::dropColors` without the copy key.
            let flags = pick_flags(&picks, palette.len())?;
            if picks.is_empty() {
                return Ok(None);
            }
            let base = grown(palette, before)?;
            let mut flags = flags;
            flags.resize(base.len(), false);
            let remap = move_picks_remap(&flags, before);
            let mut moved = base.clone();
            for (entry, &to) in base.iter().zip(&remap) {
                if let Some(slot) = moved.get_mut(to) {
                    *slot = entry.clone();
                }
            }
            // LibreSprite compares with the grown palette.
            if moved == base {
                return Ok(None);
            }
            return Ok(Some(moved));
        }
        PaletteCommand::Copy { picks, before } => {
            // `PaletteView::dropColors` with the copy key.
            let flags = pick_flags(&picks, palette.len())?;
            let count = flags.iter().filter(|&&pick| pick).count();
            if count == 0 {
                return Ok(None);
            }
            let base = grown(palette, before)?;
            check_size(base.len() + count)?;
            let remap = expand_remap(base.len() + count, count, before);
            palette = base.clone();
            palette.resize(base.len() + count, black());
            for (entry, &to) in base.iter().zip(&remap) {
                palette[to] = entry.clone();
            }
            for (offset, index) in picked_indices(&flags).into_iter().enumerate() {
                palette[before + offset] = base[index].clone();
            }
        }
        PaletteCommand::Paste { entries, targets } => {
            // `ColorBar::onPaletteViewPasteColors`.
            let mut to = pick_flags(&targets, palette.len())?;
            if entries.is_empty() || targets.is_empty() {
                return Ok(None);
            }
            let first = to.iter().position(|&pick| pick).expect("a target");
            let last = to.iter().rposition(|&pick| pick).expect("a target");
            // Pick more entries after the last target until there is one per
            // pasted entry.
            let missing = entries
                .len()
                .saturating_sub(to.iter().filter(|&&pick| pick).count());
            for pick in to.iter_mut().skip(last + 1).take(missing) {
                *pick = true;
            }
            let mut slot = first;
            for entry in entries {
                if slot < palette.len() {
                    palette[slot] = entry;
                } else {
                    palette.push(entry);
                }
                slot += 1;
                while slot < to.len() && !to[slot] {
                    slot += 1;
                }
            }
            check_size(palette.len())?;
        }
        PaletteCommand::Reverse(picks) => {
            // `ColorBar::onReverseColors`.
            let mut flags = pick_flags(&picks, palette.len())?;
            pick_all_if_needed(&mut flags);
            let originals = picked_indices(&flags);
            let mut reversed = originals.iter().rev();
            let remap: Vec<usize> = (0..palette.len())
                .map(|index| match flags[index] {
                    true => *reversed.next().expect("one per pick"),
                    false => index,
                })
                .collect();
            palette = apply_remap(current, &remap);
        }
        PaletteCommand::Sort {
            picks,
            by,
            ascending,
        } => {
            // `ColorBar::onSortBy` and `doc::sort_palette`.
            let mut flags = pick_flags(&picks, palette.len())?;
            pick_all_if_needed(&mut flags);
            let originals = picked_indices(&flags);
            let mut order: Vec<usize> = (0..originals.len()).collect();
            order.sort_by(|&a, &b| {
                let (a, b) = (
                    sort_key(current[originals[a]].color, by),
                    sort_key(current[originals[b]].color, by),
                );
                if ascending { a.cmp(&b) } else { b.cmp(&a) }
            });
            let mut sorted = vec![0; originals.len()];
            for (position, &index) in order.iter().enumerate() {
                sorted[index] = position;
            }
            let mut next = sorted.iter();
            let remap: Vec<usize> = (0..palette.len())
                .map(|index| match flags[index] {
                    true => originals[*next.next().expect("one per pick")],
                    false => index,
                })
                .collect();
            palette = apply_remap(current, &remap);
        }
        PaletteCommand::Gradient(picks) => {
            let flags = pick_flags(&picks, palette.len())?;
            let Some((from, to)) = selected_range(&flags) else {
                return Ok(None);
            };
            make_gradient(&mut palette, from, to);
        }
        PaletteCommand::SetChannel {
            picks,
            model,
            channel,
            value,
        } => {
            check_channel(model, channel)?;
            let flags = pick_flags(&picks, palette.len())?;
            for (entry, _) in palette.iter_mut().zip(flags).filter(|(_, pick)| *pick) {
                entry.color = set_channel(entry.color, model, channel, value);
            }
        }
        PaletteCommand::ShiftChannels {
            picks,
            model,
            deltas,
        } => {
            let flags = pick_flags(&picks, palette.len())?;
            for (entry, _) in palette.iter_mut().zip(flags).filter(|(_, pick)| *pick) {
                entry.color = shift_channels(entry.color, model, deltas);
            }
        }
    }
    Ok(Some(palette))
}

/// The palette that a drop before `before` starts from: grown to `before`
/// entries when the drop is past the end.
fn grown(mut palette: Vec<PaletteEntry>, before: usize) -> Result<Vec<PaletteEntry>> {
    if before >= palette.len() {
        check_size(before)?;
        palette.resize(before, black());
    }
    Ok(palette)
}

/// `PaletteView::getSelectedRange`: the first and last picks when the picks
/// are one unbroken range.
fn selected_range(flags: &[bool]) -> Option<(usize, usize)> {
    let first = flags.iter().position(|&pick| pick)?;
    let last = flags.iter().rposition(|&pick| pick)?;
    flags[first..=last]
        .iter()
        .all(|&pick| pick)
        .then_some((first, last))
}

/// `Palette::makeGradient`.
fn make_gradient(palette: &mut [PaletteEntry], from: usize, to: usize) {
    let (from, to) = (from.min(to), from.max(to));
    let steps = (to - from) as i32;
    if steps < 2 {
        return;
    }
    let (start, end) = (palette[from].color, palette[to].color);
    for (offset, entry) in (1..).zip(&mut palette[from + 1..to]) {
        entry.color = std::array::from_fn(|channel| {
            let (a, b) = (i32::from(start[channel]), i32::from(end[channel]));
            (a + (b - a) * offset / steps) as u8
        });
    }
}

/// The value that `PalEntryWithIndexPredicate` compares.
fn sort_key([r, g, b, a]: Rgba, by: PaletteSort) -> i32 {
    let (r, g, b, a) = (i32::from(r), i32::from(g), i32::from(b), i32::from(a));
    match by {
        PaletteSort::Red => r,
        PaletteSort::Green => g,
        PaletteSort::Blue => b,
        PaletteSort::Alpha => a,
        PaletteSort::Hue => round(Hsv::from_rgb(r, g, b).hue),
        PaletteSort::Saturation => round(Hsv::from_rgb(r, g, b).saturation * 100.0),
        PaletteSort::Value => round(Hsv::from_rgb(r, g, b).value * 100.0),
        PaletteSort::Lightness => (r.max(g).max(b) + r.min(g).min(b)) / 2,
        // `rgb_luma`.
        PaletteSort::Luma => (r * 2126 + g * 7152 + b * 722 + 5000) / 10000,
    }
}

/// `int(floor(x + 0.5))`, as `Hsv::hueInt` rounds.
fn round(value: f64) -> i32 {
    (value + 0.5).floor() as i32
}

fn check_channel(model: ColorModel, channel: ColorChannel) -> Result<()> {
    let valid = match channel {
        ColorChannel::Alpha => true,
        ColorChannel::Red | ColorChannel::Green | ColorChannel::Blue => model == ColorModel::Rgb,
        ColorChannel::Hue | ColorChannel::Saturation | ColorChannel::Value => {
            model == ColorModel::Hsv
        }
    };
    if !valid {
        return Err(Error::Invalid("the channel is not part of the color model"));
    }
    Ok(())
}

fn byte(value: f64) -> u8 {
    value.clamp(0.0, 255.0) as u8
}

/// `PaletteEntryEditor::setAbsolutePaletteEntryChannel` with several picks.
fn set_channel(color: Rgba, model: ColorModel, channel: ColorChannel, value: f64) -> Rgba {
    let [mut r, mut g, mut b, mut a] = color;
    match model {
        ColorModel::Rgb => match channel {
            ColorChannel::Red => r = byte(value),
            ColorChannel::Green => g = byte(value),
            ColorChannel::Blue => b = byte(value),
            _ => a = byte(value),
        },
        ColorModel::Hsv => {
            // The HSV model converts every entry, so alpha edits can round
            // the color too.
            let mut hsv = Hsv::from_rgb(r.into(), g.into(), b.into());
            match channel {
                ColorChannel::Hue => hsv.hue = value.clamp(0.0, 360.0),
                ColorChannel::Saturation => hsv.saturation = value.clamp(0.0, 100.0) / 100.0,
                ColorChannel::Value => hsv.value = value.clamp(0.0, 100.0) / 100.0,
                _ => a = byte(value),
            }
            [r, g, b] = hsv.to_rgb();
        }
    }
    [r, g, b, a]
}

/// `PaletteEntryEditor::setRelativePaletteEntryChannel`.
fn shift_channels(color: Rgba, model: ColorModel, deltas: [i32; 4]) -> Rgba {
    let shift = |value: u8, delta: i32| (i32::from(value) + delta).clamp(0, 255) as u8;
    let [r, g, b, a] = color;
    match model {
        ColorModel::Rgb => [
            shift(r, deltas[0]),
            shift(g, deltas[1]),
            shift(b, deltas[2]),
            shift(a, deltas[3]),
        ],
        ColorModel::Hsv => {
            let mut hsv = Hsv::from_rgb(r.into(), g.into(), b.into());
            let mut hue = hsv.hue + f64::from(deltas[0]);
            let saturation = 100.0 * hsv.saturation + f64::from(deltas[1]);
            let value = 100.0 * hsv.value + f64::from(deltas[2]);
            if hue < 0.0 {
                hue += 360.0;
            } else if hue > 360.0 {
                hue -= 360.0;
            }
            hsv.hue = hue.clamp(0.0, 360.0);
            hsv.saturation = saturation.clamp(0.0, 100.0) / 100.0;
            hsv.value = value.clamp(0.0, 100.0) / 100.0;
            let [r, g, b] = hsv.to_rgb();
            [r, g, b, shift(a, deltas[3])]
        }
    }
}

/// `gfx::Hsv`: hue in degrees, saturation and value from 0 to 1.
struct Hsv {
    hue: f64,
    saturation: f64,
    value: f64,
}

impl Hsv {
    /// `Hsv::Hsv(const Rgb&)`.
    fn from_rgb(r: i32, g: i32, b: i32) -> Self {
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let chroma = f64::from(max - min) / 255.0;
        let value = f64::from(max) / 255.0;
        if max == min {
            return Self {
                hue: 0.0,
                saturation: 0.0,
                value,
            };
        }
        let (rf, gf, bf) = (
            f64::from(r) / 255.0,
            f64::from(g) / 255.0,
            f64::from(b) / 255.0,
        );
        let hue_prime = if max == r {
            let mut hue_prime = (gf - bf) / chroma;
            while hue_prime < 0.0 {
                hue_prime += 6.0;
            }
            hue_prime % 6.0
        } else if max == g {
            (bf - rf) / chroma + 2.0
        } else {
            (rf - gf) / chroma + 4.0
        };
        Self {
            hue: hue_prime * 60.0,
            saturation: chroma / value,
            value,
        }
    }

    /// `Rgb::Rgb(const Hsv&)`.
    fn to_rgb(&self) -> [u8; 3] {
        let chroma = self.value * self.saturation;
        let hue_prime = self.hue / 60.0;
        let x = chroma * (1.0 - ((hue_prime % 2.0) - 1.0).abs());
        let (r, g, b) = match hue_prime as i32 {
            0 | 6 => (chroma, x, 0.0),
            1 => (x, chroma, 0.0),
            2 => (0.0, chroma, x),
            3 => (0.0, x, chroma),
            4 => (x, 0.0, chroma),
            5 => (chroma, 0.0, x),
            _ => (0.0, 0.0, 0.0),
        };
        let m = self.value - chroma;
        [r, g, b].map(|channel| ((channel + m) * 255.0 + 0.5) as u8)
    }
}
