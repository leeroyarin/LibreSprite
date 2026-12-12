// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::rotate::{Flip, Turn};
use pixelee_core::smart_object::{
    BACKGROUND_REFUSED, FLATTEN_REFUSED, MERGE_REFUSED, lockout_status,
};
use pixelee_core::{
    Cel, CelRange, Depth, Image, Layer, LayerFlag, LayerId, Mask, Rect, Selection, SmartObject,
    Sprite,
};
use pixelee_editor::Document;
use pixelee_editor::commands::brush::BrushSlots;
use pixelee_editor::commands::clipboard::{MemoryClipboard, PasteTarget};
use pixelee_editor::commands::frame::{CelAddress, FrameCommand};
use pixelee_editor::commands::layer::LayerCommand;
use pixelee_editor::commands::smart_object::{
    ConvertTarget, background_blocked, flatten_blocked, merge_down_blocked,
};
use pixelee_editor::filters::{CelTarget, Channels, Filter, FilterTarget};
use pixelee_editor::smart_object::lockout_tip;
use pixelee_editor::tools::{Brush, Marquee, MoveTool, PaintBucket, Picker};

const RED: [u8; 4] = [255, 0, 0, 255];

fn solid(rgba: [u8; 4]) -> Image {
    let mut image = Image::blank(4, 4, Depth::Rgba, 0).unwrap();
    image.fill_pixel(&rgba);
    image
}

/// A 4x4 sprite with a plain layer below a Smart Object named "Obj", both
/// with a full cel, and the Smart Object current.
fn scene() -> (Document, LayerId, LayerId) {
    scene_with(None)
}

/// [`scene`] with `selection` shown, without an undo step for it.
fn scene_with(selection: Option<Rect>) -> (Document, LayerId, LayerId) {
    let mut sprite = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let plain = sprite.add_layer(Layer::image("Plain"), 0).unwrap();
    let object = SmartObject::new("obj.ase");
    let smart = sprite
        .add_layer(Layer::smart_object("Obj", object), 0)
        .unwrap();
    sprite
        .set_cel(0, plain, Cel::image(solid([0, 0, 90, 255])))
        .unwrap();
    sprite
        .set_cel(0, smart, Cel::image(solid([0, 120, 0, 255])))
        .unwrap();
    if let Some(area) = selection {
        sprite.set_selection(Selection {
            mask: Mask::from_rect(area),
            visible: true,
        });
    }
    let mut document = Document::new(Project::new(sprite));
    document.set_layer(smart);
    (document, plain, smart)
}

fn area() -> Rect {
    Rect {
        x: 1,
        y: 1,
        w: 2,
        h: 2,
    }
}

#[test]
fn smart_object_paint_and_filters_refuse_direct_pixel_writes() {
    let (mut document, plain, smart) = scene();
    let tip = lockout_status("Obj");
    assert_eq!(
        tip,
        "Layer \"Obj\" is a smart object and direct pixel editing is disabled"
    );
    assert_eq!(lockout_tip(document.sprite(), smart), Some(tip.clone()));
    assert_eq!(lockout_tip(document.sprite(), plain), None);
    let before = document.sprite().clone();

    // Drawing tools show the status tip and change nothing.
    let mut pencil = Brush::pencil();
    let error = document.press(&mut pencil, (1, 1), RED).unwrap_err();
    assert_eq!(error.to_string(), tip);
    document.release(&mut pencil, RED).ok();
    let mut bucket = PaintBucket::default();
    let error = document.press(&mut bucket, (1, 1), RED).unwrap_err();
    assert_eq!(error.to_string(), tip);
    document.release(&mut bucket, RED).ok();
    let session = document.session_mut();
    assert_eq!(
        session
            .paint(0, smart, &[(0, 0)], RED)
            .unwrap_err()
            .to_string(),
        tip
    );
    // Flip, rotate and shift of the cel refuse too.
    let refused = [
        session.flip_cel(0, smart, Flip::Horizontal, RED),
        session.turn_cel(0, smart, Turn::Clockwise),
        session.shift_cel(0, smart, 1, 0),
    ];
    for result in refused {
        assert_eq!(result.unwrap_err().to_string(), tip);
    }

    // Fill and Stroke skip the Smart Object.
    let range = CelRange::of_cels([smart], [0]);
    document.set_selection(Some(area()));
    let session = document.session_mut();
    for result in [
        session.fill_range(&range, RED),
        session.stroke_range(&range, RED),
    ] {
        let error = result.unwrap_err().to_string();
        assert_eq!(error, "All selected layers are locked");
    }

    // A filter on the Smart Object refuses; over all layers it skips it.
    let invert = |cels| FilterTarget {
        channels: Channels::ALL,
        cels,
    };
    let error = session
        .apply_filter(0, smart, &Filter::InvertColor, invert(CelTarget::Current))
        .unwrap_err();
    assert_eq!(error.to_string(), tip);
    // With the Smart Object current, both all-layer scopes still run.
    for cels in [CelTarget::AllLayers, CelTarget::AllFramesAllLayers] {
        assert!(
            session
                .apply_filter(0, smart, &Filter::InvertColor, invert(cels))
                .unwrap()
                .is_some()
        );
    }
    let sprite = document.sprite();
    assert_eq!(sprite.image(0, smart), before.image(0, smart));
    // Inverted twice.
    assert_eq!(sprite.image(0, plain), before.image(0, plain));
    let session = document.session_mut();
    session
        .apply_filter(0, smart, &Filter::InvertColor, invert(CelTarget::AllLayers))
        .unwrap();
    let sprite = document.sprite();
    assert_eq!(sprite.image(0, smart), before.image(0, smart));
    assert_ne!(sprite.image(0, plain), before.image(0, plain));
}

#[test]
fn smart_object_clipboard_and_moving_pixels_preserve_protected_layer() {
    let mut clipboard = MemoryClipboard::default();
    let (mut source, plain, _) = scene_with(Some(area()));
    source.set_layer(plain);
    assert!(source.copy_to(&mut clipboard).unwrap());
    for selected in [None, Some(area())] {
        let (fresh, plain, smart) = scene_with(selected);
        let before = fresh.sprite().clone();
        // Clear and Cut do nothing, so the pixels, the selection and the
        // history stay as they were.
        let scene = || scene_with(selected).0;

        let mut document = scene();
        let cleared = document.clear().unwrap();
        assert!(!cleared.locked_layers);
        assert!(cleared.edit.is_none());
        assert_eq!(document.sprite(), &before);
        assert!(document.undo().is_none());

        let mut document = scene();
        assert!(document.cut_to(&mut clipboard).unwrap().is_none());
        assert_eq!(document.sprite(), &before);
        assert!(document.undo().is_none());

        let mut document = scene();
        let error = document
            .paste_from(&mut clipboard, PasteTarget::InPlace)
            .unwrap_err();
        assert_eq!(error.to_string(), "choose a shown, editable image layer");
        assert_eq!(document.sprite(), &before);

        // New Brush with clearing keeps the Smart Object's pixels.
        let mut document = scene();
        let made = document
            .new_brush_from_rect(area(), Some([0, 0, 0, 255]), &mut BrushSlots::default())
            .unwrap();
        assert!(made.is_none_or(|brush| brush.edit.is_none()));
        assert_eq!(document.sprite(), &before);

        // Catching the selected pixels to move them refuses.
        if selected.is_some() {
            let mut document = scene();
            let mut marquee = Marquee::rectangle();
            let error = document.press(&mut marquee, (1, 1), RED).unwrap_err();
            assert_eq!(error.to_string(), lockout_status("Obj"));
            assert_eq!(document.sprite(), &before);
            assert!(document.undo().is_none());
        }

        // A range with a plain layer clears only that layer.
        if selected.is_some() {
            let mut document = scene();
            let range = CelRange::of_cels([plain, smart], [0]);
            let cleared = document
                .session_mut()
                .clear_range(&range, [0, 0, 0, 255])
                .unwrap();
            assert!(cleared.edit.is_some());
            let sprite = document.sprite();
            assert_eq!(sprite.image(0, smart), before.image(0, smart));
            assert_ne!(sprite.image(0, plain), before.image(0, plain));
        }

        // Paste goes to a plain image layer.
        let mut document = scene();
        let edit = document
            .paste_from(&mut clipboard, PasteTarget::NewLayer)
            .unwrap();
        assert!(edit.is_some());
        let pasted = document.layer().unwrap();
        assert_ne!(pasted, smart);
        assert!(!document.sprite().layer(pasted).unwrap().is_smart_object());
        assert_eq!(document.sprite().image(0, smart), before.image(0, smart));
    }
}

#[test]
fn smart_object_allowed_editor_tools_keep_expected_behavior() {
    let (mut document, _, smart) = scene();
    // The eyedropper reads the Smart Object's pixels.
    let mut picker = Picker;
    let picked = document.press(&mut picker, (1, 1), RED).unwrap();
    document.release(&mut picker, RED).unwrap();
    assert_eq!(picked.picked, Some([0, 120, 0, 255]));

    // The marquee selects.
    let mut marquee = Marquee::rectangle();
    document.press(&mut marquee, (0, 0), RED).unwrap();
    document.drag(&mut marquee, (1, 1), RED).unwrap();
    document.release(&mut marquee, RED).unwrap();
    assert!(document.selection().is_some());
    document.set_selection(None);

    // The Move tool moves the cel.
    let mut mover = MoveTool::default();
    document.press(&mut mover, (0, 0), RED).unwrap();
    document.drag(&mut mover, (1, 2), RED).unwrap();
    document.release(&mut mover, RED).unwrap();
    let cel = document.sprite().cel(0, smart).unwrap();
    assert_eq!((cel.x, cel.y), (1, 2));

    // Cel properties may move it too, and ClearCel empties the slot.
    document
        .edit_frame(FrameCommand::CelProperties {
            at: CelAddress {
                frame: 0,
                layer: smart,
            },
            position: (0, 0),
            z: 0,
            opacity: 255,
            user_data: Default::default(),
        })
        .unwrap();
    assert_eq!(document.sprite().cel(0, smart).unwrap().x, 0);
    document
        .edit_frame(FrameCommand::ClearCel {
            at: CelAddress {
                frame: 0,
                layer: smart,
            },
            background_fill: None,
        })
        .unwrap();
    assert!(document.sprite().cel(0, smart).is_none());
}

#[test]
fn smart_object_flatten_refuses_each_ineligible_scope() {
    let (mut document, _, smart) = scene();
    assert!(flatten_blocked(document.sprite()));
    let before = document.sprite().clone();
    let edit = document.edit_layer(LayerCommand::Flatten).unwrap();
    assert!(edit.is_none());
    assert_eq!(document.sprite(), &before);
    let error = before.clone().flatten_layers().unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("invalid sprite: {FLATTEN_REFUSED}")
    );

    // Hidden or inside a group, a Smart Object still blocks Flatten.
    let mut hidden = before.clone();
    hidden.set_layer_visible(smart, false).unwrap();
    assert!(flatten_blocked(&hidden));
    let mut grouped = Sprite::empty(2, 2, Depth::Rgba).unwrap();
    grouped.append_frame(100).unwrap();
    grouped.add_layer(Layer::image("Plain"), 0).unwrap();
    grouped.add_layer(Layer::group("Group"), 0).unwrap();
    let nested = grouped
        .add_layer(Layer::smart_object("Inner", SmartObject::new("a.ase")), 1)
        .unwrap();
    assert!(flatten_blocked(&grouped));
    assert!(grouped.clone().flatten_layers().is_err());

    // Without Smart Objects, Flatten works.
    grouped.remove_layer(nested).unwrap();
    assert!(!flatten_blocked(&grouped));
    let mut document = Document::new(Project::new(grouped));
    let edit = document.edit_layer(LayerCommand::Flatten).unwrap();
    assert!(edit.is_some());
    assert_eq!(document.sprite().layers().len(), 1);
}

#[test]
fn smart_object_merge_down_and_background_conversions_refuse_invalid_kinds() {
    let mut sprite = Sprite::empty(2, 2, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let mut add = |name: &str, layer: Layer| {
        let id = sprite.add_layer(layer, 0).unwrap();
        let mut image = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
        image.fill_pixel(&[name.len() as u8 * 20, 0, 0, 255]);
        sprite.set_cel(0, id, Cel::image(image)).unwrap();
        id
    };
    let a = add("A", Layer::image("A"));
    let b = add("B", Layer::image("B"));
    let smart = add("Obj", Layer::smart_object("Obj", SmartObject::new("a.ase")));
    let d = add("D", Layer::image("D"));
    let mut reference = Layer::image("Ref");
    reference.set_flag(LayerFlag::Reference, true);
    let reference = add("Ref", reference);
    let e = add("E", Layer::image("E"));
    let f = add("F", Layer::image("F"));

    // Either side being a Smart Object or reference layer blocks the merge.
    for (layer, blocked) in [
        (a, false),
        (b, false),
        (smart, true),
        (d, true),
        (reference, true),
        (e, true),
        (f, false),
    ] {
        assert_eq!(merge_down_blocked(&sprite, layer), blocked, "{layer:?}");
        if blocked {
            let error = sprite.clone().merge_layer_down(layer).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("invalid sprite: {MERGE_REFUSED}")
            );
        }
    }
    let mut document = Document::new(Project::new(sprite.clone()));
    for layer in [smart, d, reference, e] {
        let edit = document.edit_layer(LayerCommand::MergeDown(layer)).unwrap();
        assert!(edit.is_none());
        assert_eq!(document.sprite(), &sprite);
    }
    let edit = document.edit_layer(LayerCommand::MergeDown(f)).unwrap();
    assert!(edit.is_some());

    // Only the sibling directly below counts: not a layer inside the group
    // below, nor one in another group.
    let mut grouped = Sprite::empty(2, 2, Depth::Rgba).unwrap();
    grouped.append_frame(100).unwrap();
    grouped.add_layer(Layer::group("G1"), 0).unwrap();
    let inner = Layer::smart_object("Inner", SmartObject::new("a.ase"));
    grouped.add_layer(inner, 1).unwrap();
    let above_group = grouped.add_layer(Layer::image("P"), 0).unwrap();
    grouped.add_layer(Layer::group("G2"), 0).unwrap();
    let lowest_child = grouped.add_layer(Layer::image("Q"), 1).unwrap();
    for layer in [above_group, lowest_child] {
        assert!(!merge_down_blocked(&grouped, layer), "{layer:?}");
    }

    // Background conversions refuse Smart Objects and reference layers.
    let mut document = Document::new(Project::new(sprite.clone()));
    assert!(!background_blocked(&sprite, a));
    for layer in [smart, reference] {
        assert!(background_blocked(&sprite, layer));
        let error = document
            .edit_layer(LayerCommand::ToBackground {
                layer,
                fill: vec![0, 0, 0, 255],
            })
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("invalid sprite: {BACKGROUND_REFUSED}")
        );
        assert_eq!(document.sprite(), &sprite);
    }

    // No command turns a Smart Object into plain pixels except Convert to
    // Group: a duplicate stays a Smart Object.
    document.edit_layer(LayerCommand::Duplicate(smart)).unwrap();
    let copy = document.layer().unwrap();
    assert_ne!(copy, smart);
    assert!(document.sprite().layer(copy).unwrap().is_smart_object());
    assert!(ConvertTarget::Group.available(document.sprite(), &[smart]));
}
