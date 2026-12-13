// SPDX-License-Identifier: GPL-2.0-only

use std::collections::BTreeSet;

use pixelee_core::{
    Cel, CelRange, CelRef, CelTarget, Depth, GroupExpansion, Image, Layer, LayerId, PickMode,
    RangeKind, RangePick, Sprite,
};

const FRAMES: u16 = 7;

/// A, N { B, C }, D, every image layer filled on every frame. Timeline order is A, N, B, C, D.
struct Doc {
    sprite: Sprite,
    a: LayerId,
    n: LayerId,
    b: LayerId,
    c: LayerId,
    d: LayerId,
}

fn doc() -> Doc {
    let mut sprite = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    for _ in 0..FRAMES {
        sprite.append_frame(100).unwrap();
    }
    let image = |sprite: &mut Sprite, name: &str, level| {
        let layer = sprite.add_layer(Layer::image(name), level).unwrap();
        for frame in 0..FRAMES {
            let cel = Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap());
            sprite.set_cel(frame, layer, cel).unwrap();
        }
        layer
    };
    let a = image(&mut sprite, "A", 0);
    let n = sprite.add_layer(Layer::group("N"), 0).unwrap();
    let b = image(&mut sprite, "B", 1);
    let c = image(&mut sprite, "C", 1);
    let d = image(&mut sprite, "D", 0);
    Doc {
        sprite,
        a,
        n,
        b,
        c,
        d,
    }
}

fn cel(layer: LayerId, frame: u16) -> RangePick {
    RangePick::Cel(CelRef { layer, frame })
}

fn set<T: Ord + Copy>(items: &[T]) -> BTreeSet<T> {
    items.iter().copied().collect()
}

/// Applies a click the way the Timeline does: Replace and Toggle move the anchor to the pick.
struct Clicks<'a> {
    sprite: &'a Sprite,
    range: Option<CelRange>,
    anchor: RangePick,
}

impl Clicks<'_> {
    fn click(&mut self, pick: RangePick, mode: PickMode) -> Option<&CelRange> {
        self.range = CelRange::picked(self.range.as_ref(), self.sprite, self.anchor, pick, mode);
        if matches!(mode, PickMode::Replace | PickMode::Toggle) {
            self.anchor = pick;
        }
        self.range.as_ref()
    }
}

fn clicks(doc: &Doc, first: RangePick) -> Clicks<'_> {
    let mut clicks = Clicks {
        sprite: &doc.sprite,
        range: None,
        anchor: first,
    };
    clicks.click(first, PickMode::Replace);
    clicks
}

#[test]
fn timeline_non_adjacent_selection() {
    let doc = doc();
    let (a, n, b, c, d) = (doc.a, doc.n, doc.b, doc.c, doc.d);

    // Ctrl toggles frames.
    let mut frames = clicks(&doc, RangePick::Frame(1));
    let range = frames.click(RangePick::Frame(3), PickMode::Toggle).unwrap();
    assert_eq!(range.kind(), RangeKind::Frames);
    assert_eq!(range.selected_frames(), &set(&[1, 3]));
    let range = frames.click(RangePick::Frame(5), PickMode::Toggle).unwrap();
    assert_eq!(range.selected_frames(), &set(&[1, 3, 5]));
    let range = frames.click(RangePick::Frame(1), PickMode::Toggle).unwrap();
    assert_eq!(range.selected_frames(), &set(&[3, 5]));
    // Each range command reads exactly the selected frames.
    assert_eq!(range.frames_in(&doc.sprite), vec![3, 5]);
    let cels = range.cels_for(&doc.sprite, CelTarget::Pixels);
    assert!(cels.iter().all(|cel| [3, 5].contains(&cel.frame)));
    assert_eq!(cels.len(), 2 * 4);
    frames.click(RangePick::Frame(3), PickMode::Toggle);
    assert!(
        frames
            .click(RangePick::Frame(5), PickMode::Toggle)
            .is_none()
    );

    // Ctrl toggles layers, and a toggled group expands only without selected children.
    let mut layers = clicks(&doc, RangePick::Layer(a));
    let range = layers.click(RangePick::Layer(c), PickMode::Toggle).unwrap();
    assert_eq!(range.kind(), RangeKind::Layers);
    assert_eq!(range.selected_layers(), &set(&[a, c]));
    let pixels = range.layers_in(&doc.sprite, GroupExpansion::WithoutSelectedDescendants);
    assert_eq!(pixels, vec![a, c]);
    let cels = range.cels_for(&doc.sprite, CelTarget::Pixels);
    assert!(cels.iter().all(|cel| [a, c].contains(&cel.layer)));
    assert_eq!(cels.len(), 2 * usize::from(FRAMES));
    let range = layers.click(RangePick::Layer(n), PickMode::Toggle).unwrap();
    assert_eq!(
        range.layers_in(&doc.sprite, GroupExpansion::WithoutSelectedDescendants),
        vec![a, n, c]
    );
    assert_eq!(
        range.layers_in(&doc.sprite, GroupExpansion::All),
        vec![a, n, b, c]
    );
    layers.click(RangePick::Layer(a), PickMode::Toggle);
    layers.click(RangePick::Layer(n), PickMode::Toggle);
    assert!(
        layers
            .click(RangePick::Layer(c), PickMode::Toggle)
            .is_none()
    );

    // Ctrl on a cel outside the range adds its layer and frame; inside, it drops its frame, or
    // its layer when its frame is the only one.
    let mut cels = clicks(&doc, cel(a, 0));
    let range = cels.click(cel(d, 2), PickMode::Toggle).unwrap();
    assert_eq!(range.kind(), RangeKind::Cels);
    assert_eq!(range.selected_layers(), &set(&[a, d]));
    assert_eq!(range.selected_frames(), &set(&[0, 2]));
    assert!(!range.contains(
        &doc.sprite,
        CelRef { layer: b, frame: 0 },
        GroupExpansion::All
    ));
    assert!(!range.contains(
        &doc.sprite,
        CelRef { layer: a, frame: 1 },
        GroupExpansion::All
    ));
    assert_eq!(
        range.cels_for(&doc.sprite, CelTarget::Move),
        vec![
            CelRef { layer: a, frame: 0 },
            CelRef { layer: a, frame: 2 },
            CelRef { layer: d, frame: 0 },
            CelRef { layer: d, frame: 2 },
        ]
    );
    let range = cels.click(cel(d, 2), PickMode::Toggle).unwrap();
    assert_eq!(range.selected_layers(), &set(&[a, d]));
    assert_eq!(range.selected_frames(), &set(&[0]));
    let range = cels.click(cel(a, 0), PickMode::Toggle).unwrap();
    assert_eq!(range.selected_layers(), &set(&[d]));
    assert_eq!(range.selected_frames(), &set(&[0]));
    assert!(cels.click(cel(d, 0), PickMode::Toggle).is_none());
    // A Ctrl-click on a missing range starts one.
    assert_eq!(
        cels.click(cel(b, 4), PickMode::Toggle),
        Some(&CelRange::of_cels([b], [4]))
    );
}

#[test]
fn timeline_pick_kind_change_starts_a_new_range() {
    let doc = doc();
    let mut clicks = clicks(&doc, RangePick::Frame(2));
    clicks.click(RangePick::Frame(4), PickMode::Toggle);
    assert_eq!(
        clicks.click(RangePick::Layer(doc.b), PickMode::Toggle),
        Some(&CelRange::of_layers([doc.b]))
    );
    assert_eq!(
        clicks
            .click(cel(doc.c, 1), PickMode::ExtendAdd)
            .unwrap()
            .kind(),
        RangeKind::Cels
    );
    assert_eq!(
        clicks.click(RangePick::Frame(6), PickMode::Replace),
        Some(&CelRange::of_frames([6]))
    );
    // An empty range counts as none.
    let empty = CelRange::of_frames([]);
    assert_eq!(
        CelRange::picked(
            Some(&empty),
            &doc.sprite,
            RangePick::Frame(0),
            RangePick::Frame(1),
            PickMode::Toggle
        ),
        Some(CelRange::of_frames([1]))
    );
}

#[test]
fn timeline_shift_extends_from_the_anchor() {
    let doc = doc();
    let (a, n, b, c, d) = (doc.a, doc.n, doc.b, doc.c, doc.d);

    // Shift replaces a non-adjacent range with the span from the anchor, either direction.
    let mut frames = clicks(&doc, RangePick::Frame(0));
    frames.click(RangePick::Frame(6), PickMode::Toggle);
    let range = frames.click(RangePick::Frame(3), PickMode::Extend).unwrap();
    assert_eq!(range.selected_frames(), &set(&[3, 4, 5, 6]));
    // The anchor stays, so a second Shift-click re-spans from it.
    let range = frames.click(RangePick::Frame(5), PickMode::Extend).unwrap();
    assert_eq!(range.selected_frames(), &set(&[5, 6]));

    // Ctrl+Shift adds the span and keeps the rest.
    let mut frames = clicks(&doc, RangePick::Frame(0));
    frames.click(RangePick::Frame(2), PickMode::Toggle);
    let range = frames
        .click(RangePick::Frame(4), PickMode::ExtendAdd)
        .unwrap();
    assert_eq!(range.selected_frames(), &set(&[0, 2, 3, 4]));

    // Layer spans follow Timeline order and include groups between the ends.
    let mut layers = clicks(&doc, RangePick::Layer(c));
    let range = layers.click(RangePick::Layer(a), PickMode::Extend).unwrap();
    assert_eq!(range.selected_layers(), &set(&[a, n, b, c]));
    let range = layers.click(RangePick::Layer(d), PickMode::Extend).unwrap();
    assert_eq!(range.selected_layers(), &set(&[c, d]));

    // A cel span is the rectangle of layers and frames, as a drag selects it.
    let mut cels = clicks(&doc, cel(d, 5));
    let range = cels.click(cel(b, 2), PickMode::Extend).unwrap();
    assert_eq!(range.kind(), RangeKind::Cels);
    assert_eq!(range.selected_layers(), &set(&[b, c, d]));
    assert_eq!(range.selected_frames(), &set(&[2, 3, 4, 5]));
    let range = cels.click(cel(a, 0), PickMode::ExtendAdd).unwrap();
    assert_eq!(range.selected_layers(), &set(&[a, n, b, c, d]));
    assert_eq!(range.selected_frames(), &set(&[0, 1, 2, 3, 4, 5]));
}

#[test]
fn timeline_span_takes_missing_coordinates_from_the_pick() {
    let mut doc = doc();
    let (b, c) = (doc.b, doc.c);
    let span = |sprite: &Sprite, anchor, pick| {
        CelRange::picked(None, sprite, anchor, pick, PickMode::Extend).unwrap()
    };
    // A frame anchor has no layer, a layer anchor no frame.
    let range = span(&doc.sprite, RangePick::Frame(1), cel(b, 3));
    assert_eq!(range.selected_layers(), &set(&[b]));
    assert_eq!(range.selected_frames(), &set(&[1, 2, 3]));
    let range = span(&doc.sprite, RangePick::Layer(c), cel(b, 3));
    assert_eq!(range.selected_layers(), &set(&[b, c]));
    assert_eq!(range.selected_frames(), &set(&[3]));
    // A cel anchor gives a frame span its frame and a layer span its layer.
    let range = span(&doc.sprite, cel(c, 5), RangePick::Frame(2));
    assert_eq!(range, CelRange::of_frames([2, 3, 4, 5]));
    let range = span(&doc.sprite, cel(c, 5), RangePick::Layer(b));
    assert_eq!(range, CelRange::of_layers([b, c]));
    // An anchor layer that was removed spans nothing but the pick.
    doc.sprite.remove_layer(c).unwrap();
    let range = span(&doc.sprite, cel(c, 5), cel(b, 4));
    assert_eq!(range, CelRange::of_cels([b], [4, 5]));
}
