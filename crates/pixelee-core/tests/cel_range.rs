// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{
    Cel, CelData, CelRange, CelRef, CelTarget, Depth, GroupExpansion, Image, Layer, LayerFlag,
    LayerId, LayerState, LinkedCels, RangeKind, Sprite,
};

fn sprite(frames: u16) -> Sprite {
    let mut sprite = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    for _ in 0..frames {
        sprite.append_frame(100).unwrap();
    }
    sprite
}

fn fill(sprite: &mut Sprite, layer: LayerId, frames: impl IntoIterator<Item = u16>) {
    for frame in frames {
        let image = Image::blank(1, 1, Depth::Rgba, 0).unwrap();
        sprite.set_cel(frame, layer, Cel::image(image)).unwrap();
    }
}

fn link(sprite: &mut Sprite, layer: LayerId, frame: u16, to: u16) {
    let mut cel = Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap());
    cel.data = CelData::Link(to);
    sprite.set_cel(frame, layer, cel).unwrap();
}

fn flag(sprite: &mut Sprite, layer: LayerId, flag: LayerFlag, value: bool) {
    sprite
        .edit_layer(layer, |info| info.set_flag(flag, value))
        .unwrap();
}

fn at(layer: LayerId, frame: u16) -> CelRef {
    CelRef { layer, frame }
}

fn image_layer(sprite: &mut Sprite, name: &str, level: u16, frames: u16) -> LayerId {
    let layer = sprite.add_layer(Layer::image(name), level).unwrap();
    fill(sprite, layer, 0..frames);
    layer
}

/// G { A, N { B, C }, D }, Out, every image layer filled on two frames.
struct Tree {
    sprite: Sprite,
    g: LayerId,
    a: LayerId,
    n: LayerId,
    b: LayerId,
    c: LayerId,
    d: LayerId,
    out: LayerId,
}

fn tree() -> Tree {
    let mut sprite = sprite(2);
    let g = sprite.add_layer(Layer::group("G"), 0).unwrap();
    let a = image_layer(&mut sprite, "A", 1, 2);
    let n = sprite.add_layer(Layer::group("N"), 1).unwrap();
    let b = image_layer(&mut sprite, "B", 2, 2);
    let c = image_layer(&mut sprite, "C", 2, 2);
    let d = image_layer(&mut sprite, "D", 1, 2);
    let out = image_layer(&mut sprite, "Out", 0, 2);
    Tree {
        sprite,
        g,
        a,
        n,
        b,
        c,
        d,
        out,
    }
}

fn layers_of(cels: &[CelRef]) -> Vec<LayerId> {
    let mut layers: Vec<LayerId> = cels.iter().map(|cel| cel.layer).collect();
    layers.dedup();
    layers
}

#[test]
fn cel_range_expands_cel_layer_and_frame_selections() {
    let mut sprite = sprite(4);
    let a = image_layer(&mut sprite, "A", 0, 4);
    let b = sprite.add_layer(Layer::image("B"), 0).unwrap();
    fill(&mut sprite, b, [0, 1, 3]);
    let c = image_layer(&mut sprite, "C", 0, 4);

    let cels = CelRange::of_cels([c, a], [2, 1]);
    assert_eq!(cels.kind(), RangeKind::Cels);
    assert_eq!(
        cels.cels_for(&sprite, CelTarget::Pixels),
        [at(a, 1), at(a, 2), at(c, 1), at(c, 2)]
    );

    // A layer range covers every frame; the empty slot is skipped but stays in the range.
    let layers = CelRange::of_layers([b]);
    assert_eq!(layers.kind(), RangeKind::Layers);
    assert_eq!(layers.frames_in(&sprite), [0, 1, 2, 3]);
    assert_eq!(
        layers.cels_for(&sprite, CelTarget::Pixels),
        [at(b, 0), at(b, 1), at(b, 3)]
    );
    assert!(layers.contains(&sprite, at(b, 2), GroupExpansion::All));
    assert!(!layers.contains(&sprite, at(a, 2), GroupExpansion::All));

    // A frame range covers every layer at those frames.
    let frames = CelRange::of_frames([2]);
    assert_eq!(frames.kind(), RangeKind::Frames);
    assert_eq!(frames.layers_in(&sprite, GroupExpansion::All), [a, b, c]);
    assert_eq!(
        frames.cels_for(&sprite, CelTarget::Pixels),
        [at(a, 2), at(c, 2)]
    );

    // Out-of-bounds frames are clipped.
    let past_end = CelRange::of_cels([a], [1, 9]);
    assert_eq!(past_end.frames_in(&sprite), [1]);
    assert_eq!(past_end.cels_for(&sprite, CelTarget::Pixels), [at(a, 1)]);
    assert!(!past_end.contains(&sprite, at(a, 9), GroupExpansion::All));
    assert!(
        CelRange::of_frames([9])
            .cels_for(&sprite, CelTarget::Pixels)
            .is_empty()
    );

    // Layer IDs keep the selection across reordering, and the output follows the new stack.
    sprite.move_layer_before(c, Some(a)).unwrap();
    assert_eq!(
        cels.cels_for(&sprite, CelTarget::Pixels),
        [at(c, 1), at(c, 2), at(a, 1), at(a, 2)]
    );

    // Deleted layers are clipped.
    sprite.remove_layer(c).unwrap();
    assert_eq!(cels.selected_layers().len(), 2);
    assert_eq!(cels.layers_in(&sprite, GroupExpansion::All), [a]);
    assert_eq!(
        cels.cels_for(&sprite, CelTarget::Pixels),
        [at(a, 1), at(a, 2)]
    );
    assert!(!cels.contains(&sprite, at(c, 1), GroupExpansion::All));
}

#[test]
fn cel_range_visibility_and_enabled_state_control_routing() {
    let mut sprite = sprite(2);
    let a = image_layer(&mut sprite, "A", 0, 2);
    let range = CelRange::of_cels([a], [0, 1]);

    assert_eq!(CelRange::routed(Some(&range), true), Some(&range));
    // A hidden Timeline or no range means single-cel rules.
    assert_eq!(CelRange::routed(Some(&range), false), None);
    assert_eq!(CelRange::routed(None, true), None);
    for empty in [
        CelRange::of_cels([], [0]),
        CelRange::of_cels([a], []),
        CelRange::of_layers([]),
        CelRange::of_frames([]),
    ] {
        assert!(empty.is_empty());
        assert_eq!(CelRange::routed(Some(&empty), true), None);
    }

    // Open question 28: one clicked cel is an enabled range, as in aseprite2.
    let one = CelRange::of_cels([a], [1]);
    assert!(!one.is_empty());
    assert_eq!(CelRange::routed(Some(&one), true), Some(&one));
    assert_eq!(one.cels_for(&sprite, CelTarget::Pixels), [at(a, 1)]);
    assert_eq!(
        one.primary(&sprite, Some(a), 1, CelTarget::Pixels),
        Some(at(a, 1))
    );
}

#[test]
fn cel_range_command_groups_expand_only_without_selected_children() {
    let Tree {
        sprite,
        g,
        a,
        n,
        b,
        c,
        d,
        out,
    } = tree();
    let pixels = |layers: &[LayerId]| {
        layers_of(&CelRange::of_layers(layers.iter().copied()).cels_for(&sprite, CelTarget::Pixels))
    };

    // A group alone expands to every descendant; nested groups contribute no cels themselves.
    assert_eq!(pixels(&[g]), [a, b, c, d]);
    assert_eq!(
        CelRange::of_layers([g]).layers_in(&sprite, GroupExpansion::WithoutSelectedDescendants),
        [g, a, n, b, c, d]
    );
    // A selected child keeps its siblings out.
    assert_eq!(pixels(&[g, a]), [a]);
    // The rule looks at every depth: a selected grandchild keeps the outer group closed, and
    // its sibling in the nested group stays out.
    assert_eq!(pixels(&[g, b]), [b]);
    assert_eq!(pixels(&[n]), [b, c]);
    // The outer group has a selected descendant, so only the nested group expands.
    assert_eq!(pixels(&[g, n]), [b, c]);
    assert_eq!(pixels(&[out]), [out]);
    assert_eq!(
        CelTarget::Pixels.expansion(),
        GroupExpansion::WithoutSelectedDescendants
    );
}

#[test]
fn cel_range_move_and_handle_groups_expand_all_selected_descendants() {
    let Tree {
        sprite,
        g,
        a,
        n,
        b,
        c,
        d,
        out,
    } = tree();
    let moved = |layers: &[LayerId]| {
        layers_of(&CelRange::of_layers(layers.iter().copied()).cels_for(&sprite, CelTarget::Move))
    };

    // Open question 26: Move and the handles keep aseprite2's unconditional expansion.
    assert_eq!(CelTarget::Move.expansion(), GroupExpansion::All);
    assert_eq!(moved(&[g]), [a, b, c, d]);
    assert_eq!(moved(&[g, a]), [a, b, c, d]);
    assert_eq!(moved(&[g, b]), [a, b, c, d]);
    assert_eq!(moved(&[n]), [b, c]);
    assert_eq!(moved(&[g, n, out]), [a, b, c, d, out]);
    assert_eq!(
        CelRange::of_layers([g, a]).layers_in(&sprite, GroupExpansion::All),
        [g, a, n, b, c, d]
    );
    assert!(CelRange::of_layers([g, a]).contains(&sprite, at(c, 0), GroupExpansion::All));
    assert!(!CelRange::of_layers([g, a]).contains(
        &sprite,
        at(c, 0),
        GroupExpansion::WithoutSelectedDescendants
    ));
}

/// Layers covering every kind and protection, each with a cel on frame 0 unless noted.
struct Kinds {
    sprite: Sprite,
    background: LayerId,
    reference: LayerId,
    locked: LayerId,
    hidden: LayerId,
    fixed: LayerId,
    in_hidden_group: LayerId,
    in_locked_group: LayerId,
    normal: LayerId,
    empty: LayerId,
}

fn kinds() -> Kinds {
    let mut sprite = sprite(1);
    let background = image_layer(&mut sprite, "Background", 0, 1);
    flag(&mut sprite, background, LayerFlag::Background, true);
    flag(&mut sprite, background, LayerFlag::LockMovement, true);
    let reference = image_layer(&mut sprite, "Reference", 0, 1);
    flag(&mut sprite, reference, LayerFlag::Reference, true);
    let locked = image_layer(&mut sprite, "Locked", 0, 1);
    flag(&mut sprite, locked, LayerFlag::Editable, false);
    let hidden = image_layer(&mut sprite, "Hidden", 0, 1);
    flag(&mut sprite, hidden, LayerFlag::Visible, false);
    let fixed = image_layer(&mut sprite, "Fixed", 0, 1);
    flag(&mut sprite, fixed, LayerFlag::LockMovement, true);
    let hidden_group = sprite.add_layer(Layer::group("Hidden group"), 0).unwrap();
    flag(&mut sprite, hidden_group, LayerFlag::Visible, false);
    let in_hidden_group = image_layer(&mut sprite, "In hidden", 1, 1);
    let locked_group = sprite.add_layer(Layer::group("Locked group"), 0).unwrap();
    flag(&mut sprite, locked_group, LayerFlag::Editable, false);
    let in_locked_group = image_layer(&mut sprite, "In locked", 1, 1);
    let normal = image_layer(&mut sprite, "Normal", 0, 1);
    let empty = sprite.add_layer(Layer::image("Empty"), 0).unwrap();
    Kinds {
        sprite,
        background,
        reference,
        locked,
        hidden,
        fixed,
        in_hidden_group,
        in_locked_group,
        normal,
        empty,
    }
}

#[test]
fn cel_range_movable_targets_respect_layer_kind_and_ancestors() {
    let k = kinds();
    let all = CelRange::of_frames([0]);
    assert_eq!(
        all.cels_for(&k.sprite, CelTarget::Move),
        [at(k.reference, 0), at(k.normal, 0)]
    );

    let states = k.sprite.layer_states();
    let state = |layer| {
        *states
            .iter()
            .find(|state: &&LayerState<'_>| state.layer.id() == layer)
            .unwrap()
    };
    assert!(!state(k.in_hidden_group).visible && state(k.in_hidden_group).editable);
    assert!(state(k.in_locked_group).visible && !state(k.in_locked_group).editable);
    for layer in [
        k.background,
        k.locked,
        k.hidden,
        k.fixed,
        k.in_hidden_group,
        k.in_locked_group,
    ] {
        assert!(!CelTarget::Move.accepts(&state(layer)), "{layer:?}");
    }
    // The empty layer is eligible, but has no cel to move.
    assert!(CelTarget::Move.accepts(&state(k.empty)));
    assert!(
        CelRange::of_layers([k.empty])
            .cels_for(&k.sprite, CelTarget::Move)
            .is_empty()
    );
    // A protected active layer contributes nothing even when it is the only selection.
    assert!(
        CelRange::of_layers([k.locked, k.hidden, k.background])
            .cels_for(&k.sprite, CelTarget::Move)
            .is_empty()
    );
}

#[test]
fn cel_range_pixel_targets_skip_reference_and_smart_objects() {
    let k = kinds();
    let all = CelRange::of_frames([0]);
    assert_eq!(
        all.cels_for(&k.sprite, CelTarget::Pixels),
        [at(k.background, 0), at(k.fixed, 0), at(k.normal, 0)]
    );
    assert!(
        CelRange::of_layers([
            k.reference,
            k.locked,
            k.hidden,
            k.in_hidden_group,
            k.in_locked_group
        ])
        .cels_for(&k.sprite, CelTarget::Pixels)
        .is_empty()
    );
    // An empty slot is not a pixel target, though a gesture may still start on it.
    assert!(
        CelRange::of_layers([k.empty])
            .cels_for(&k.sprite, CelTarget::Pixels)
            .is_empty()
    );
    assert_eq!(
        CelRange::of_layers([k.empty]).primary(&k.sprite, Some(k.empty), 0, CelTarget::Pixels),
        Some(at(k.empty, 0))
    );
}

#[test]
fn cel_range_smart_object_targets_keep_each_selected_frame() {
    // The Smart Object layer kind arrives with O02; a marked image layer stands in for it here
    // to check the per-frame enumeration that Smart Object handles use.
    let mut sprite = sprite(4);
    let group = sprite.add_layer(Layer::group("Rig"), 0).unwrap();
    let smart = image_layer(&mut sprite, "Smart", 1, 1);
    link(&mut sprite, smart, 1, 0);
    link(&mut sprite, smart, 2, 0);
    link(&mut sprite, smart, 3, 0);
    let hidden = image_layer(&mut sprite, "Hidden smart", 1, 4);
    flag(&mut sprite, hidden, LayerFlag::Visible, false);
    let plain = image_layer(&mut sprite, "Plain", 0, 4);
    for layer in [smart, hidden] {
        sprite
            .edit_layer(layer, |info| {
                info.set_user_data(pixelee_core::UserData {
                    text: Some("smart".into()),
                    color: None,
                })
            })
            .unwrap();
    }
    let is_smart = |state: &LayerState<'_>| {
        state.layer.user_data().text.as_deref() == Some("smart")
            && state.visible
            && state.editable
            && !state.layer.background()
            && !state.layer.flags().contains(LayerFlag::LockMovement)
    };

    let range = CelRange::of_cels([group], [1, 2, 3]);
    assert_eq!(
        range.cels_where(
            &sprite,
            GroupExpansion::All,
            LinkedCels::EachFrame,
            is_smart
        ),
        [at(smart, 1), at(smart, 2), at(smart, 3)]
    );
    assert_eq!(
        range.cels_where(&sprite, GroupExpansion::All, LinkedCels::Once, is_smart),
        [at(smart, 1)]
    );
    // Unselected frames are left out, and plain layers never match.
    assert_eq!(
        CelRange::of_cels([group, plain], [2]).cels_where(
            &sprite,
            GroupExpansion::All,
            LinkedCels::EachFrame,
            is_smart
        ),
        [at(smart, 2)]
    );
}

#[test]
fn cel_range_normal_links_are_enumerated_once() {
    let mut sprite = sprite(5);
    let a = image_layer(&mut sprite, "A", 0, 1);
    link(&mut sprite, a, 1, 0);
    link(&mut sprite, a, 2, 0);
    fill(&mut sprite, a, [3]);
    link(&mut sprite, a, 4, 3);
    let b = image_layer(&mut sprite, "B", 0, 1);
    link(&mut sprite, b, 1, 0);
    link(&mut sprite, b, 2, 0);

    for target in [CelTarget::Move, CelTarget::Pixels] {
        // Three frames sharing one image are one target, whatever the order of selection.
        assert_eq!(
            CelRange::of_cels([a], [2, 0, 1]).cels_for(&sprite, target),
            [at(a, 0)]
        );
        assert_eq!(
            CelRange::of_cels([a], [2, 1]).cels_for(&sprite, target),
            [at(a, 1)]
        );
        // Independent data and its own links count separately; unselected frames stay out.
        assert_eq!(
            CelRange::of_cels([a], [1, 2, 3, 4]).cels_for(&sprite, target),
            [at(a, 1), at(a, 3)]
        );
        assert_eq!(
            CelRange::of_cels([a], [4]).cels_for(&sprite, target),
            [at(a, 4)]
        );
        // Links are per layer, so another layer's linked cels are their own target.
        assert_eq!(
            CelRange::of_frames([1, 2]).cels_for(&sprite, target),
            [at(a, 1), at(b, 1)]
        );
    }
    let each = CelRange::of_layers([a]).cels_where(
        &sprite,
        GroupExpansion::All,
        LinkedCels::EachFrame,
        |state| CelTarget::Pixels.accepts(state),
    );
    assert_eq!(each.len(), 5);
}

#[test]
fn cel_range_primary_prioritizes_active_and_current_frame() {
    let mut sprite = sprite(4);
    let a = sprite.add_layer(Layer::image("A"), 0).unwrap();
    fill(&mut sprite, a, [0, 2, 3]);
    let b = image_layer(&mut sprite, "B", 0, 4);
    let c = image_layer(&mut sprite, "C", 0, 4);
    let group = sprite.add_layer(Layer::group("Group"), 0).unwrap();
    let range = CelRange::of_cels([a, b], [1, 2]);

    // A usable active cel in the range wins.
    assert_eq!(
        range.primary(&sprite, Some(b), 2, CelTarget::Pixels),
        Some(at(b, 2))
    );
    assert_eq!(
        range.primary(&sprite, Some(b), 2, CelTarget::Move),
        Some(at(b, 2))
    );
    // An active cel outside the range is not used: first target on the current frame.
    assert_eq!(
        range.primary(&sprite, Some(c), 2, CelTarget::Pixels),
        Some(at(a, 2))
    );
    // So is a group as the active layer.
    assert_eq!(
        range.primary(&sprite, Some(group), 2, CelTarget::Move),
        Some(at(a, 2))
    );
    // A paint gesture may start on an empty active slot; a move needs a cel.
    assert_eq!(
        range.primary(&sprite, Some(a), 1, CelTarget::Pixels),
        Some(at(a, 1))
    );
    assert_eq!(
        range.primary(&sprite, Some(a), 1, CelTarget::Move),
        Some(at(b, 1))
    );
    // Without a target on the current frame, the first range target is used.
    assert_eq!(
        range.primary(&sprite, None, 3, CelTarget::Pixels),
        Some(at(a, 2))
    );

    // A locked active layer falls back to the next eligible layer on the current frame.
    flag(&mut sprite, a, LayerFlag::Editable, false);
    assert_eq!(
        range.primary(&sprite, Some(a), 2, CelTarget::Pixels),
        Some(at(b, 2))
    );
    assert_eq!(
        range.primary(&sprite, None, 3, CelTarget::Move),
        Some(at(b, 1))
    );

    // Nothing eligible means no primary cel.
    flag(&mut sprite, b, LayerFlag::Visible, false);
    assert_eq!(range.primary(&sprite, Some(a), 2, CelTarget::Pixels), None);
}
