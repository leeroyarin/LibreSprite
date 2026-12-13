// SPDX-License-Identifier: GPL-2.0-only

//! Timeline ranges and the cels that multi-cel edits target.

use std::collections::BTreeSet;

use crate::{Layer, LayerFlag, LayerId, Sprite};

/// What a Timeline range selects. Every kind converts to a set of cels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RangeKind {
    /// The selected layers at the selected frames.
    Cels,
    /// Every frame of the selected layers.
    Layers,
    /// Every layer at the selected frames.
    Frames,
}

/// How a selected group adds its descendants to a range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GroupExpansion {
    /// Commands and paint: a group adds its descendants only when none of them is selected,
    /// so selecting a group and one child never reaches the other children.
    WithoutSelectedDescendants,
    /// Move and Smart Object handles: every selected group adds all its descendants.
    All,
}

/// Whether cels sharing linked pixels count once or once per frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkedCels {
    Once,
    EachFrame,
}

/// What a multi-cel operation does to its cels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CelTarget {
    /// The Move tool: visible, editable, movable layers other than the background. Reference
    /// layers move too.
    Move,
    /// Pixel edits such as paint, fill, stroke, shift, flip, rotate and selection transforms:
    /// visible, editable layers other than reference and Smart Object layers. The background is
    /// included.
    Pixels,
}

impl CelTarget {
    pub fn expansion(self) -> GroupExpansion {
        match self {
            Self::Move => GroupExpansion::All,
            Self::Pixels => GroupExpansion::WithoutSelectedDescendants,
        }
    }

    pub fn accepts(self, state: &LayerState<'_>) -> bool {
        let layer = state.layer;
        let flags = layer.flags();
        state.visible
            && state.editable
            && !layer.is_group()
            && match self {
                Self::Move => !layer.background() && !flags.contains(LayerFlag::LockMovement),
                Self::Pixels => !flags.contains(LayerFlag::Reference) && !layer.is_smart_object(),
            }
    }
}

/// One cel slot of a sprite.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CelRef {
    pub layer: LayerId,
    pub frame: u16,
}

/// A Timeline item that a click or drag picks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RangePick {
    Cel(CelRef),
    Layer(LayerId),
    Frame(u16),
}

impl RangePick {
    pub fn kind(self) -> RangeKind {
        match self {
            Self::Cel(_) => RangeKind::Cels,
            Self::Layer(_) => RangeKind::Layers,
            Self::Frame(_) => RangeKind::Frames,
        }
    }

    fn layer(self) -> Option<LayerId> {
        match self {
            Self::Cel(cel) => Some(cel.layer),
            Self::Layer(layer) => Some(layer),
            Self::Frame(_) => None,
        }
    }

    fn frame(self) -> Option<u16> {
        match self {
            Self::Cel(cel) => Some(cel.frame),
            Self::Frame(frame) => Some(frame),
            Self::Layer(_) => None,
        }
    }
}

/// How a pick changes the range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PickMode {
    /// A plain click: the range becomes the picked item.
    Replace,
    /// Ctrl: the picked item joins or leaves the range.
    Toggle,
    /// Shift, or a drag: the range becomes the span from the anchor to the picked item.
    Extend,
    /// Ctrl+Shift: the span from the anchor joins the range.
    ExtendAdd,
}

/// A layer with its visibility and edit lock resolved through its ancestors.
#[derive(Clone, Copy, Debug)]
pub struct LayerState<'a> {
    pub layer: &'a Layer,
    pub visible: bool,
    pub editable: bool,
}

/// A Timeline selection. Layers are kept by ID, so reordering layers keeps the selection.
/// Members that no longer exist are skipped when the range is read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CelRange {
    kind: RangeKind,
    layers: BTreeSet<LayerId>,
    frames: BTreeSet<u16>,
}

impl CelRange {
    pub fn of_cels(
        layers: impl IntoIterator<Item = LayerId>,
        frames: impl IntoIterator<Item = u16>,
    ) -> Self {
        Self {
            kind: RangeKind::Cels,
            layers: layers.into_iter().collect(),
            frames: frames.into_iter().collect(),
        }
    }

    pub fn of_layers(layers: impl IntoIterator<Item = LayerId>) -> Self {
        Self {
            kind: RangeKind::Layers,
            layers: layers.into_iter().collect(),
            frames: BTreeSet::new(),
        }
    }

    pub fn of_frames(frames: impl IntoIterator<Item = u16>) -> Self {
        Self {
            kind: RangeKind::Frames,
            layers: BTreeSet::new(),
            frames: frames.into_iter().collect(),
        }
    }

    /// The range holding only `pick`.
    pub fn of_pick(pick: RangePick) -> Self {
        match pick {
            RangePick::Cel(cel) => Self::of_cels([cel.layer], [cel.frame]),
            RangePick::Layer(layer) => Self::of_layers([layer]),
            RangePick::Frame(frame) => Self::of_frames([frame]),
        }
    }

    /// The range after a Timeline click on `pick`, or `None` when it ends up empty. `anchor` is
    /// where spans start: a Shift span covers the layers between the two items in Timeline order
    /// and the frames between them. A pick of another kind than `current` starts a new range.
    pub fn picked(
        current: Option<&Self>,
        sprite: &Sprite,
        anchor: RangePick,
        pick: RangePick,
        mode: PickMode,
    ) -> Option<Self> {
        let current = current.filter(|range| range.kind == pick.kind() && !range.is_empty());
        let range = match (mode, current) {
            (PickMode::Replace, _) | (PickMode::Toggle, None) => Self::of_pick(pick),
            (PickMode::Toggle, Some(range)) => range.toggled(pick),
            (PickMode::Extend, _) | (PickMode::ExtendAdd, None) => Self::span(sprite, anchor, pick),
            (PickMode::ExtendAdd, Some(range)) => {
                let span = Self::span(sprite, anchor, pick);
                let mut range = range.clone();
                range.layers.extend(span.layers);
                range.frames.extend(span.frames);
                range
            }
        };
        (!range.is_empty()).then_some(range)
    }

    fn toggled(&self, pick: RangePick) -> Self {
        let mut range = self.clone();
        match pick {
            RangePick::Frame(frame) => {
                if !range.frames.remove(&frame) {
                    range.frames.insert(frame);
                }
            }
            RangePick::Layer(layer) => {
                if !range.layers.remove(&layer) {
                    range.layers.insert(layer);
                }
            }
            RangePick::Cel(cel) => {
                if range.layers.contains(&cel.layer) && range.frames.contains(&cel.frame) {
                    if range.frames.len() > 1 {
                        range.frames.remove(&cel.frame);
                    } else {
                        range.layers.remove(&cel.layer);
                    }
                } else {
                    range.layers.insert(cel.layer);
                    range.frames.insert(cel.frame);
                }
            }
        }
        range
    }

    /// The items from `anchor` to `pick`, of `pick`'s kind. A coordinate the anchor lacks, or a
    /// layer that no longer exists, is taken from `pick`.
    fn span(sprite: &Sprite, anchor: RangePick, pick: RangePick) -> Self {
        let layers = pick.layer().map(|to| {
            let index = |id| sprite.layers().iter().position(|layer| layer.id() == id);
            let from = anchor.layer().and_then(index);
            match (from, index(to)) {
                (Some(from), Some(to)) => sprite.layers()[from.min(to)..=from.max(to)]
                    .iter()
                    .map(Layer::id)
                    .collect(),
                _ => BTreeSet::from([to]),
            }
        });
        let frames = pick.frame().map(|to| {
            let from = anchor.frame().unwrap_or(to);
            (from.min(to)..=from.max(to)).collect()
        });
        Self {
            kind: pick.kind(),
            layers: layers.unwrap_or_default(),
            frames: frames.unwrap_or_default(),
        }
    }

    /// The range multi-cel edits use: `None` while the Timeline is hidden or no range is
    /// selected, which means single-cel rules apply. A range of one cel still counts.
    pub fn routed(range: Option<&Self>, timeline_visible: bool) -> Option<&Self> {
        range.filter(|range| timeline_visible && !range.is_empty())
    }

    pub fn kind(&self) -> RangeKind {
        self.kind
    }

    pub fn selected_layers(&self) -> &BTreeSet<LayerId> {
        &self.layers
    }

    pub fn selected_frames(&self) -> &BTreeSet<u16> {
        &self.frames
    }

    pub fn is_empty(&self) -> bool {
        match self.kind {
            RangeKind::Cels => self.layers.is_empty() || self.frames.is_empty(),
            RangeKind::Layers => self.layers.is_empty(),
            RangeKind::Frames => self.frames.is_empty(),
        }
    }

    /// The selected frames that exist, in order.
    pub fn frames_in(&self, sprite: &Sprite) -> Vec<u16> {
        let count = sprite.frames().len();
        match self.kind {
            RangeKind::Layers => (0..count).filter_map(|f| u16::try_from(f).ok()).collect(),
            RangeKind::Cels | RangeKind::Frames => self
                .frames
                .iter()
                .copied()
                .take_while(|&frame| usize::from(frame) < count)
                .collect(),
        }
    }

    /// The selected layers that exist after group expansion, bottom to top. Groups stay listed.
    pub fn layers_in(&self, sprite: &Sprite, expansion: GroupExpansion) -> Vec<LayerId> {
        let picked = self.picked_layers(sprite, expansion);
        sprite
            .layers()
            .iter()
            .zip(picked)
            .filter_map(|(layer, picked)| picked.then_some(layer.id()))
            .collect()
    }

    /// Whether a slot is in the range after group expansion, empty or not.
    pub fn contains(&self, sprite: &Sprite, cel: CelRef, expansion: GroupExpansion) -> bool {
        let selected_frame = match self.kind {
            RangeKind::Layers => usize::from(cel.frame) < sprite.frames().len(),
            RangeKind::Cels | RangeKind::Frames => {
                self.frames.contains(&cel.frame) && usize::from(cel.frame) < sprite.frames().len()
            }
        };
        selected_frame
            && sprite
                .layers()
                .iter()
                .zip(self.picked_layers(sprite, expansion))
                .any(|(layer, picked)| picked && layer.id() == cel.layer)
    }

    /// Existing cels of eligible layers in the range, by layer from bottom to top and then by
    /// frame. Empty slots are skipped.
    pub fn cels_where(
        &self,
        sprite: &Sprite,
        expansion: GroupExpansion,
        links: LinkedCels,
        eligible: impl Fn(&LayerState<'_>) -> bool,
    ) -> Vec<CelRef> {
        let frames = self.frames_in(sprite);
        let picked = self.picked_layers(sprite, expansion);
        let mut sources = BTreeSet::new();
        let mut cels = Vec::new();
        for (state, picked) in sprite.layer_states().iter().zip(picked) {
            if !picked || state.layer.is_group() || !eligible(state) {
                continue;
            }
            let layer = state.layer.id();
            for &frame in &frames {
                if sprite.cel(frame, layer).is_none() {
                    continue;
                }
                if links == LinkedCels::Once {
                    let Some(source) = sprite.cel_source_frame(frame, layer) else {
                        continue;
                    };
                    if !sources.insert((layer, source)) {
                        continue;
                    }
                }
                cels.push(CelRef { layer, frame });
            }
        }
        cels
    }

    /// The cels a target edits, with linked cels counted once.
    pub fn cels_for(&self, sprite: &Sprite, target: CelTarget) -> Vec<CelRef> {
        self.cels_where(sprite, target.expansion(), LinkedCels::Once, |state| {
            target.accepts(state)
        })
    }

    /// The cel a gesture works on directly: the active cel if its layer suits the target and the
    /// slot is in the range, then the first target cel on the current frame, then the first
    /// target cel. A paint target may use an empty active slot; a move needs an existing cel.
    pub fn primary(
        &self,
        sprite: &Sprite,
        active_layer: Option<LayerId>,
        frame: u16,
        target: CelTarget,
    ) -> Option<CelRef> {
        if let Some(layer) = active_layer {
            let active = CelRef { layer, frame };
            let usable = sprite
                .layer_states()
                .iter()
                .any(|state| state.layer.id() == layer && target.accepts(state))
                && self.contains(sprite, active, target.expansion())
                && (target == CelTarget::Pixels || sprite.cel(frame, layer).is_some());
            if usable {
                return Some(active);
            }
        }
        let cels = self.cels_for(sprite, target);
        cels.iter()
            .find(|cel| cel.frame == frame)
            .or_else(|| cels.first())
            .copied()
    }

    fn picked_layers(&self, sprite: &Sprite, expansion: GroupExpansion) -> Vec<bool> {
        let layers = sprite.layers();
        let selected: Vec<bool> = layers
            .iter()
            .map(|layer| self.kind == RangeKind::Frames || self.layers.contains(&layer.id()))
            .collect();
        let mut picked = selected.clone();
        for (at, layer) in layers.iter().enumerate() {
            if !selected[at] || !layer.is_group() {
                continue;
            }
            let descendants = at + 1..sprite.layer_subtree_end(at);
            if expansion == GroupExpansion::WithoutSelectedDescendants
                && selected[descendants.clone()].contains(&true)
            {
                continue;
            }
            picked[descendants].fill(true);
        }
        picked
    }
}

impl Sprite {
    /// Every layer with its visibility and edit lock resolved through its groups, bottom to top.
    pub fn layer_states(&self) -> Vec<LayerState<'_>> {
        let mut groups: Vec<(u16, bool, bool)> = Vec::new();
        let mut states = Vec::with_capacity(self.layers().len());
        for layer in self.layers() {
            while groups
                .last()
                .is_some_and(|(level, _, _)| *level >= layer.level())
            {
                groups.pop();
            }
            let (visible, editable) = groups
                .last()
                .map_or((true, true), |&(_, visible, editable)| (visible, editable));
            let state = LayerState {
                layer,
                visible: visible && layer.visible(),
                editable: editable && layer.editable(),
            };
            if layer.is_group() {
                groups.push((layer.level(), state.visible, state.editable));
            }
            states.push(state);
        }
        states
    }
}
