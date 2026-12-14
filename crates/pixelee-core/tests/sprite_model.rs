// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{
    BlendMode, Cel, CelData, Depth, Image, Layer, LayerFlag, LayerFlags, Sprite, Tag, TagDirection,
    UserData,
};

#[test]
fn group_visibility_and_layer_selection_follow_the_hierarchy() {
    let mut sprite = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    let group = sprite.add_layer(Layer::group("Group"), 0).unwrap();
    let child = sprite.add_layer(Layer::image("Child"), 1).unwrap();
    let nested = sprite.add_layer(Layer::group("Nested"), 1).unwrap();
    sprite.add_layer(Layer::image("Grandchild"), 2).unwrap();
    sprite.add_layer(Layer::image("Outside"), 0).unwrap();

    assert!(sprite.set_layer_visible(group, false).unwrap());
    assert!(!sprite.set_layer_visible(group, false).unwrap());
    assert_eq!(
        sprite.visible_layers(None, false),
        [true, false, false, false, false, true]
    );
    assert_eq!(sprite.visible_layers(None, true), [true; 6]);
    assert_eq!(
        sprite.visible_layers(Some(group), false),
        [false, true, true, true, true, false]
    );
    assert_eq!(
        sprite.visible_layers(Some(child), false),
        [false, false, true, false, false, false]
    );
    assert_eq!(
        sprite.visible_layers(Some(nested), false),
        [false, false, false, true, true, false]
    );
    assert!(sprite.show_all_layers());
    assert!(!sprite.show_all_layers());
}

#[test]
fn layer_edits_reject_invalid_hierarchy_and_preserve_group_subtrees() {
    let mut sprite = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    let base = sprite.layer_id_at(0).unwrap();
    assert!(sprite.add_layer(Layer::image("Orphan"), 1).is_err());
    let group = sprite.add_layer(Layer::group("Group"), 0).unwrap();
    let child = sprite.add_layer(Layer::image("Child"), 1).unwrap();
    let other = sprite.add_layer(Layer::image("Other"), 1).unwrap();
    let top = sprite.add_layer(Layer::image("Top"), 0).unwrap();

    let before = sprite.clone();
    assert!(
        sprite
            .edit_layer(group, |layer| *layer = Layer::image("Replacement"))
            .is_err()
    );
    assert!(sprite.move_layer_before(base, Some(child)).is_err());
    assert!(!sprite.move_layer_before(base, Some(base)).unwrap());
    assert_eq!(sprite, before);

    assert!(sprite.move_layer_before(child, None).unwrap());
    assert!(sprite.move_layer_before(group, None).unwrap());
    let ids: Vec<_> = sprite.layers().iter().map(Layer::id).collect();
    assert_eq!(ids, [base, top, group, other, child]);
    sprite.remove_layer(group).unwrap();
    assert!(sprite.remove_layer(other).is_err());
    assert!(sprite.set_layer_visible(child, true).is_err());
    assert_eq!(sprite.layer_id_at(1), Some(top));
}

#[test]
fn frame_durations_tags_and_data_are_validated() {
    let mut sprite = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    assert_eq!(sprite.frame(0).unwrap().duration(), 100);
    assert!(!sprite.set_frame_duration(0, 100).unwrap());
    assert!(sprite.set_frame_duration(0, 90).unwrap());
    assert!(sprite.set_frame_duration(1, 70).is_err());
    assert!(Tag::new("Inverted", 1, 0, TagDirection::Forward, 0, [0; 3]).is_err());
    let mut tag = Tag::new("Cycle", 0, 1, TagDirection::PingPongReverse, 2, [1, 2, 3]).unwrap();
    assert!(sprite.add_tag(tag.clone()).is_err());
    assert!(sprite.tags().is_empty());
    assert_eq!(sprite.append_frame(70).unwrap(), 1);
    let data = UserData::new(Some("Cycle note".into()), Some([1, 2, 3, 4]));
    tag.set_user_data(data.clone());
    sprite.add_tag(tag).unwrap();
    let tag = &sprite.tags()[0];
    assert_eq!(
        (tag.name(), tag.from(), tag.to(), tag.repeat()),
        ("Cycle", 0, 1, 2)
    );
    assert_eq!(tag.direction(), TagDirection::PingPongReverse);
    assert_eq!(tag.color(), [1, 2, 3]);
    assert_eq!(tag.user_data(), &data);
}

#[test]
fn frame_count_limit_preserves_existing_frames() {
    let mut sprite = Sprite::empty(1, 1, Depth::Rgba).unwrap();
    for frame in 0..u16::MAX {
        assert_eq!(sprite.append_frame(frame).unwrap(), frame);
    }
    assert!(sprite.append_frame(1).is_err());
    assert_eq!(sprite.frames().len(), usize::from(u16::MAX));
    assert_eq!(sprite.frame(u16::MAX - 1).unwrap().duration(), u16::MAX - 1);
}

#[test]
fn linked_image_edits_publish_only_successful_changes() {
    let mut sprite = Sprite::from_image(Image::blank(1, 1, Depth::Rgba, 0).unwrap()).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    let group = sprite.add_layer(Layer::group("Group"), 0).unwrap();
    let frame = sprite.append_frame(100).unwrap();
    let mut link = sprite.cel(0, layer).unwrap().clone();
    link.data = CelData::Link(0);
    link.x = 2;
    sprite.set_cel(frame, layer, link.clone()).unwrap();
    let data = UserData::with_text("Link");
    assert!(sprite.set_cel_user_data(0, group, data.clone()).is_err());
    sprite
        .set_cel_user_data(frame, layer, data.clone())
        .unwrap();
    assert_eq!(sprite.cel(frame, layer).unwrap().user_data, data);
    assert_eq!(sprite.cel(frame, layer).unwrap().x, 2);

    let before = sprite.clone();
    assert!(sprite.set_cel(0, group, link.clone()).is_err());
    assert!(sprite.set_cel(frame + 1, layer, link).is_err());
    let wrong_depth = Image::blank(1, 1, Depth::Indexed, 0).unwrap();
    assert!(
        sprite
            .set_cel(frame, layer, Cel::image(wrong_depth.clone()))
            .is_err()
    );
    assert!(
        !sprite
            .edit_image::<()>(frame, group, |_| panic!("missing cel"))
            .unwrap()
    );
    assert_eq!(
        sprite.edit_image(frame, layer, |image| {
            image.set_pixel(0, 0, &[255; 4]);
            Err("discard")
        }),
        Err("discard")
    );
    assert!(
        !sprite
            .edit_image::<()>(frame, layer, |image| {
                *image = wrong_depth;
                Ok(())
            })
            .unwrap()
    );
    assert_eq!(sprite, before);

    assert!(
        sprite
            .edit_image::<()>(frame, layer, |image| {
                assert!(image.set_pixel(0, 0, &[255; 4]));
                Ok(())
            })
            .unwrap()
    );
    assert_eq!(sprite.image(0, layer), sprite.image(frame, layer));
    assert_eq!(
        sprite.image(frame, layer).unwrap().pixel(0, 0),
        Some([255; 4].as_slice())
    );
    assert_eq!(sprite.frame(frame).unwrap().cels().len(), 1);
}

#[test]
fn layer_metadata_edits_keep_identity_and_uninterpreted_flags() {
    let mut sprite = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    let data = UserData::new(Some("Ink note".into()), Some([1, 2, 3, 255]));
    sprite
        .edit_layer(layer, |layer| {
            layer.set_name("Ink");
            layer.set_flags(LayerFlags::from_bits_retain(0x8003));
            layer.set_flag(LayerFlag::LockMovement, true);
            layer.set_flag(LayerFlag::Editable, false);
            layer.set_user_data(data.clone());
        })
        .unwrap();
    let updated = sprite.layer(layer).unwrap();
    assert_eq!(updated.id(), layer);
    assert_eq!(updated.name(), "Ink");
    assert_eq!(updated.flags().bits(), 0x8005);
    assert!(updated.flags().contains(LayerFlag::LockMovement));
    assert!(updated.visible());
    assert!(!updated.editable());
    assert_eq!(updated.user_data(), &data);
}

#[test]
fn blend_and_tag_names_keep_the_existing_export_spellings() {
    for (mode, name) in [
        (BlendMode::Normal, "normal"),
        (BlendMode::Multiply, "multiply"),
        (BlendMode::Screen, "screen"),
        (BlendMode::Overlay, "overlay"),
        (BlendMode::Darken, "darken"),
        (BlendMode::Lighten, "lighten"),
        (BlendMode::ColorDodge, "color_dodge"),
        (BlendMode::ColorBurn, "color_burn"),
        (BlendMode::HardLight, "hard_light"),
        (BlendMode::SoftLight, "soft_light"),
        (BlendMode::Difference, "difference"),
        (BlendMode::Exclusion, "exclusion"),
        (BlendMode::Hue, "hsl_hue"),
        (BlendMode::Saturation, "hsl_saturation"),
        (BlendMode::Color, "hsl_color"),
        (BlendMode::Luminosity, "hsl_luminosity"),
    ] {
        assert_eq!(mode.name(), name);
    }
    for (direction, name) in [
        (TagDirection::Forward, "forward"),
        (TagDirection::Reverse, "reverse"),
        (TagDirection::PingPong, "pingpong"),
        (TagDirection::PingPongReverse, "pingpong_reverse"),
    ] {
        assert_eq!(direction.name(), name);
    }
}

#[test]
fn layer_group_parent_flags_apply_to_children() {
    let mut sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    let base = sprite.layer_id_at(0).unwrap();
    sprite.paint(0, base, &[(0, 0)], [10, 20, 30, 255]).unwrap();

    let outer = sprite.add_layer(Layer::group("Outer"), 0).unwrap();
    let inner = sprite.add_layer(Layer::group("Inner"), 1).unwrap();
    let child = sprite.add_layer(Layer::image("Child"), 2).unwrap();
    sprite.paint(0, child, &[(0, 0)], [250, 0, 0, 255]).unwrap();

    // Child starts visible and editable.
    assert!(sprite.layer_effectively_visible(child));
    assert!(sprite.layer_effectively_editable(child));
    assert_eq!(
        sprite.render(0, None, false).unwrap().pixel(0, 0),
        Some([250, 0, 0, 255].as_slice())
    );

    // Hide outer group: child stays visible=true in its own flags, yet effective visibility & render hide it.
    sprite.set_layer_visible(outer, false).unwrap();
    assert!(sprite.layer(child).unwrap().visible());
    assert!(!sprite.layer_effectively_visible(inner));
    assert!(!sprite.layer_effectively_visible(child));
    assert_eq!(
        sprite.visible_layers(None, false),
        [true, false, false, false]
    );
    assert_eq!(
        sprite.render(0, None, false).unwrap().pixel(0, 0),
        Some([10, 20, 30, 255].as_slice())
    );
    assert!(
        sprite
            .convert_to_background(child, &[0, 0, 0, 255])
            .is_err()
    );

    // Restore visibility, then lock outer group: child stays editable=true, yet drawing/editing fails.
    sprite.set_layer_visible(outer, true).unwrap();
    sprite
        .edit_layer(outer, |l| l.set_flag(LayerFlag::Editable, false))
        .unwrap();
    assert!(sprite.layer(child).unwrap().editable());
    assert!(!sprite.layer_effectively_editable(inner));
    assert!(!sprite.layer_effectively_editable(child));
    assert!(sprite.paint(0, child, &[(1, 1)], [0, 255, 0, 255]).is_err());
    assert!(sprite.delete_layer(child).is_err());
    assert!(sprite.clear_timeline_cel((0, child), None).is_err());
    assert!(sprite.convert_to_tilemap(child).is_err());

    // Unlocking outer restores editability without touching child's flags.
    sprite
        .edit_layer(outer, |l| l.set_flag(LayerFlag::Editable, true))
        .unwrap();
    assert!(sprite.layer_effectively_editable(child));
    assert!(sprite.paint(0, child, &[(1, 1)], [0, 255, 0, 255]).unwrap());
}
