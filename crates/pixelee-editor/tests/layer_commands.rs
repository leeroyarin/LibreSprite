// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{BlendMode, Cel, CelData, Depth, Image, Layer, LayerFlag, Rect, Sprite};
use pixelee_editor::commands::{
    clipboard::{ClipboardImage, PasteTarget},
    frame::{CelAddress, FrameCommand},
    layer::LayerCommand,
    select::SelectCommand,
};
use pixelee_editor::tools::Brush;
use pixelee_editor::{Document, Region};

#[test]
fn group_edits_preserve_ids_links_and_undo() {
    let mut sprite = Sprite::blank(2, 1, Depth::Rgba).unwrap();
    let base = sprite.layer_id_at(0).unwrap();
    let group = sprite.add_layer(Layer::group("Inks"), 0).unwrap();
    let ink = sprite.add_layer(Layer::image("Ink"), 1).unwrap();
    sprite.paint(0, ink, &[(0, 0)], [255; 4]).unwrap();
    let frame = sprite.append_frame(100).unwrap();
    let mut link = sprite.cel(0, ink).unwrap().clone();
    link.data = CelData::Link(0);
    sprite.set_cel(frame, ink, link).unwrap();
    let mut doc = Document::new(Project::new(sprite.clone()));
    doc.edit_layer(LayerCommand::New {
        name: None,
        group: true,
        after: Some(group),
    })
    .unwrap();
    let dest = doc.layer().unwrap();
    assert_eq!(doc.sprite().layer(dest).unwrap().name(), "Group 1");
    doc.edit_layer(LayerCommand::Duplicate(group)).unwrap();
    let copy = doc.layer().unwrap();
    let child = doc.sprite().layer_id_at(4).unwrap();
    assert_ne!(child, ink);
    assert_eq!(doc.sprite().layer(copy).unwrap().name(), "Inks Copy");
    assert!(matches!(
        doc.sprite().cel(frame, child).unwrap().data,
        CelData::Link(0)
    ));
    doc.session_mut()
        .paint(0, child, &[(0, 0)], [9, 8, 7, 255])
        .unwrap();
    assert_eq!(
        doc.sprite().image(frame, child).unwrap().to_bytes(),
        [9, 8, 7, 255]
    );
    assert_eq!(doc.sprite().image(frame, ink).unwrap().to_bytes(), [255; 4]);
    doc.edit_layer(LayerCommand::Move {
        layer: copy,
        parent: Some(dest),
        before: None,
    })
    .unwrap();
    assert_eq!(doc.sprite().layer(child).unwrap().level(), 2);
    assert!(
        doc.edit_layer(LayerCommand::Move {
            layer: dest,
            parent: Some(copy),
            before: None
        })
        .is_err()
    );
    assert!(
        doc.edit_layer(LayerCommand::Move {
            layer: copy,
            parent: Some(dest),
            before: None
        })
        .unwrap()
        .is_none()
    );
    doc.edit_layer(LayerCommand::Remove(dest)).unwrap();
    assert!(doc.sprite().layer(child).is_none());
    doc.undo().unwrap();
    assert_eq!(doc.sprite().layer(child).unwrap().level(), 2);
    doc.redo().unwrap();
    doc.edit_layer(LayerCommand::Remove(group)).unwrap();
    assert_eq!(doc.layer(), Some(base));
    assert!(doc.edit_layer(LayerCommand::Remove(base)).is_err());
}

#[test]
fn properties_distinguish_rename_and_render_changes() {
    let mut doc = Document::new(Project::new(Sprite::blank(1, 1, Depth::Rgba).unwrap()));
    let layer = doc.layer().unwrap();
    let args = |name: &str, opacity, blend| LayerCommand::Properties {
        layer,
        name: name.into(),
        opacity,
        blend,
    };
    assert!(
        doc.edit_layer(args("Layer 1", 255, BlendMode::Normal))
            .unwrap()
            .is_none()
    );
    assert_eq!(
        doc.edit_layer(args("Ink", 255, BlendMode::Normal))
            .unwrap()
            .unwrap()
            .region,
        Region::Metadata
    );
    assert_eq!(
        doc.edit_layer(args("Ink", 123, BlendMode::Multiply))
            .unwrap()
            .unwrap()
            .region,
        Region::Document
    );
    assert_eq!(
        doc.sprite().layer(layer).unwrap().blend(),
        BlendMode::Multiply
    );
    doc.undo().unwrap();
    assert_eq!(doc.sprite().layer(layer).unwrap().opacity(), 255);
    doc.undo().unwrap();
    assert!(!doc.session().dirty());
}

#[test]
fn layer_lock_is_a_metadata_edit_that_blocks_paint_and_supports_undo() {
    let mut sprite = Sprite::blank(2, 1, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite
        .edit_layer(layer, |target| {
            target.set_flag(LayerFlag::PreferLinkedCels, true);
            target.set_flag(LayerFlag::LockMovement, true);
        })
        .unwrap();
    let original = sprite.layer(layer).unwrap().flags();
    let mut doc = Document::new(Project::new(sprite));
    let lock = |locked| LayerCommand::SetLocked { layer, locked };

    let initial_revision = doc.session().revision();
    assert!(doc.edit_layer(lock(false)).unwrap().is_none());
    assert_eq!(doc.session().revision(), initial_revision);
    assert!(!doc.session().dirty());

    let edit = doc.edit_layer(lock(true)).unwrap().unwrap();
    assert_eq!(edit.region, Region::Metadata);
    assert!(doc.session().dirty());
    let mut expected = original;
    expected.set(LayerFlag::Editable, false);
    assert_eq!(doc.sprite().layer(layer).unwrap().flags(), expected);
    assert!(doc.edit_layer(lock(true)).unwrap().is_none());
    assert!(
        doc.session_mut()
            .paint(0, layer, &[(0, 0)], [255; 4])
            .is_err()
    );
    assert!(doc.sprite().cel(0, layer).is_none());
    assert_eq!(doc.session().revision(), edit.revision);

    assert_eq!(doc.undo().unwrap().region, Region::Metadata);
    assert_eq!(doc.sprite().layer(layer).unwrap().flags(), original);
    assert!(!doc.session().dirty());
    assert!(doc.undo().is_none());
    assert_eq!(doc.redo().unwrap().region, Region::Metadata);
    assert_eq!(doc.sprite().layer(layer).unwrap().flags(), expected);
    assert!(doc.edit_layer(lock(false)).unwrap().is_some());
    assert!(
        doc.session_mut()
            .paint(0, layer, &[(0, 0)], [255; 4])
            .unwrap()
            .is_some()
    );
}

#[test]
fn merge_down_preserves_frames_with_no_upper_cel() {
    let mut sprite = Sprite::blank(4, 1, Depth::Rgba).unwrap();
    let group = sprite.add_layer(Layer::group("Group"), 0).unwrap();
    let lower = sprite.add_layer(Layer::image("Lower"), 1).unwrap();
    let upper = sprite.add_layer(Layer::image("Upper"), 1).unwrap();
    let red = [200, 0, 0, 255];
    let blue = [0, 0, 180, 255];
    sprite.paint(0, lower, &[(1, 0)], red).unwrap();
    sprite.paint(0, upper, &[(2, 0)], blue).unwrap();
    let next = sprite.append_frame(100).unwrap();
    let mut link = sprite.cel(0, lower).unwrap().clone();
    link.data = CelData::Link(0);
    sprite.set_cel(next, lower, link).unwrap();
    let mut doc = Document::new(Project::new(sprite.clone()));
    assert!(doc.edit_layer(LayerCommand::MergeDown(group)).is_err());
    doc.edit_layer(LayerCommand::MergeDown(upper)).unwrap();
    assert_eq!(doc.layer(), Some(lower));
    assert_eq!(
        doc.sprite().image(0, lower).unwrap().to_bytes(),
        [red, blue].concat()
    );
    assert_eq!(doc.sprite().image(next, lower).unwrap().to_bytes(), red);
    assert!(doc.sprite().layer(upper).is_none());
    doc.undo().unwrap();
    assert_eq!(doc.sprite(), &sprite);
}

#[test]
fn background_conversion_reparents_and_fills_missing_frames() {
    let mut sprite = Sprite::blank(2, 1, Depth::Rgba).unwrap();
    let base = sprite.layer_id_at(0).unwrap();
    let group = sprite.add_layer(Layer::group("Group"), 0).unwrap();
    let ink = sprite.add_layer(Layer::image("Ink"), 1).unwrap();
    sprite.paint(0, ink, &[(1, 0)], [200, 100, 0, 255]).unwrap();
    let next = sprite.append_frame(140).unwrap();
    let mut doc = Document::new(Project::new(sprite));
    let fill = [6, 7, 8, 255];
    let to_background = |layer| LayerCommand::ToBackground {
        layer,
        fill: fill.to_vec(),
    };
    assert!(doc.edit_layer(to_background(group)).is_err());
    doc.edit_layer(to_background(ink)).unwrap();
    assert_eq!(doc.sprite().layer_id_at(0), Some(ink));
    assert!(
        doc.sprite()
            .layer(ink)
            .unwrap()
            .flags()
            .contains(LayerFlag::LockMovement)
    );
    assert!(doc.edit_layer(to_background(base)).is_err());
    assert_eq!(
        doc.sprite().image(0, ink).unwrap().pixel(0, 0),
        Some(fill.as_slice())
    );
    assert_eq!(
        doc.sprite().image(next, ink).unwrap().to_bytes(),
        [fill, fill].concat()
    );
    doc.edit_layer(LayerCommand::FromBackground(ink)).unwrap();
    assert_eq!(doc.sprite().layer(ink).unwrap().name(), "Layer 0");
    assert!(!doc.sprite().layer(ink).unwrap().background());
}

#[test]
fn flatten_uses_visible_pixels_at_every_depth() {
    for (depth, pixel) in [
        (Depth::Rgba, vec![200, 20, 30, 255]),
        (Depth::Grayscale, vec![120, 255]),
        (Depth::Indexed, vec![3]),
    ] {
        let mut sprite =
            Sprite::from_image(Image::from_bytes(1, 1, depth, pixel.clone()).unwrap()).unwrap();
        let mut hidden = Layer::image("Hidden");
        hidden.set_visible(false);
        let hidden = sprite.add_layer(hidden, 0).unwrap();
        sprite
            .set_cel(
                0,
                hidden,
                Cel::image(Image::blank(1, 1, depth, 255).unwrap()),
            )
            .unwrap();
        let mut doc = Document::new(Project::new(sprite.clone()));
        doc.edit_layer(LayerCommand::Flatten).unwrap();
        let layer = doc.layer().unwrap();
        assert_eq!(doc.sprite().layers().len(), 1);
        assert_eq!(doc.sprite().image(0, layer).unwrap().to_bytes(), pixel);
        doc.undo().unwrap();
        assert_eq!(doc.sprite(), &sprite);
    }
}

#[test]
fn indexed_flatten_matches_the_libresprite_splash_reference() {
    let ase = include_bytes!("../../../data/splash.ase");
    let png = include_bytes!("../../../data/splash.png");
    let mut doc = Document::new(Project::from_bytes("ase", ase.to_vec()).unwrap());
    doc.edit_layer(LayerCommand::Flatten).unwrap();
    let reference = Project::from_bytes("png", png.to_vec()).unwrap();
    assert_eq!(
        doc.sprite().render(0, None, false).unwrap(),
        reference.sprite.render(0, None, false).unwrap()
    );
}

#[test]
fn locked_or_hidden_parent_group_blocks_editor_edits_while_preserving_child_flags() {
    let mut sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    let group = sprite.add_layer(Layer::group("Group"), 0).unwrap();
    let child = sprite.add_layer(Layer::image("Child"), 1).unwrap();
    sprite.paint(0, child, &[(0, 0)], [255, 0, 0, 255]).unwrap();

    let mut doc = Document::new(Project::new(sprite));
    doc.set_layer(child);

    // Lock parent group via LayerCommand::SetLocked: child stays editable=true in flags,
    // yet drawing, cel property edit, transform, and move are refused.
    doc.edit_layer(LayerCommand::SetLocked {
        layer: group,
        locked: true,
    })
    .unwrap();
    assert!(doc.sprite().layer(child).unwrap().editable());
    let mut pencil = Brush::pencil();
    assert!(doc.press(&mut pencil, (1, 1), [0, 255, 0, 255]).is_err());
    assert!(
        doc.session_mut()
            .edit_frame(FrameCommand::CelProperties {
                at: CelAddress {
                    frame: 0,
                    layer: child,
                },
                position: (1, 0),
                z: 0,
                opacity: 200,
                user_data: Default::default(),
            })
            .is_err()
    );
    assert!(doc.session_mut().move_cel(0, child, 1, 0).is_err());

    // Unlock parent and hide parent: child keeps visible=true, yet cut & in-place paste refuse.
    doc.edit_layer(LayerCommand::SetLocked {
        layer: group,
        locked: false,
    })
    .unwrap();
    doc.session_mut().set_layer_visible(group, false).unwrap();
    assert!(doc.sprite().layer(child).unwrap().visible());
    doc.session_mut().select(SelectCommand::All).unwrap();
    let copied = ClipboardImage::copy(doc.sprite(), 0, Some(child), true)
        .unwrap()
        .unwrap();
    assert!(doc.session_mut().cut(0, child, [0; 4]).unwrap().is_none());
    assert!(
        doc.session_mut()
            .paste_image(
                0,
                Some(child),
                &copied,
                PasteTarget::InPlace,
                Rect {
                    x: 0,
                    y: 0,
                    w: 2,
                    h: 2,
                },
            )
            .is_err()
    );
}
