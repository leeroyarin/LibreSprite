// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{
    BlendMode, Cel, CelData, Depth, Image, Layer, LayerFlag, LayerFlags, PreviewPass,
    RenderPreviews, Sprite, Tag, TagDirection, UserData,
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

#[test]
fn cel_z_index_draw_order() {
    let pixel = |rgba: [u8; 4]| Image::from_bytes(1, 1, Depth::Rgba, rgba.to_vec()).unwrap();
    let red = [255, 0, 0, 255];
    let green = [0, 255, 0, 255];
    let blue = [0, 0, 255, 255];

    // 1. Tie-breaking: (index + z, z). L0(idx 0, z=+2) ties L2(idx 2, z=0) -> higher z wins.
    let mut tie = Sprite::from_image(pixel(red)).unwrap();
    let l0 = tie.layer_id_at(0).unwrap();
    tie.add_image_layer().unwrap();
    let l2 = tie.add_image_layer().unwrap();
    let mut c0 = tie.cel(0, l0).unwrap().clone();
    c0.z = 2;
    tie.set_cel(0, l0, c0).unwrap();
    let mut c2 = Cel::image(pixel(blue));
    c2.z = 0;
    tie.set_cel(0, l2, c2).unwrap();
    assert_eq!(
        tie.render(0, None, false).unwrap().pixel(0, 0),
        Some(red.as_slice())
    );

    // 2. Negative z: L1(idx 1, z=-1) ties L0(idx 0, z=0) on idx+z=0 -> L0(z=0 > -1) draws on top.
    let mut neg = Sprite::from_image(pixel(red)).unwrap();
    let n1 = neg.add_image_layer().unwrap();
    let mut cn = Cel::image(pixel(green));
    cn.z = -1;
    neg.set_cel(0, n1, cn).unwrap();
    assert_eq!(
        neg.render(0, None, false).unwrap().pixel(0, 0),
        Some(red.as_slice())
    );

    // 3. Ends of the 16-bit range: i16::MAX (32767) on L0 beats i16::MIN (-32768) on L1.
    let mut ext = Sprite::from_image(pixel(red)).unwrap();
    let e0 = ext.layer_id_at(0).unwrap();
    let e1 = ext.add_image_layer().unwrap();
    let mut ce0 = ext.cel(0, e0).unwrap().clone();
    ce0.z = i16::MAX;
    ext.set_cel(0, e0, ce0).unwrap();
    let mut ce1 = Cel::image(pixel(blue));
    ce1.z = i16::MIN;
    ext.set_cel(0, e1, ce1).unwrap();
    assert_eq!(
        ext.render(0, None, false).unwrap().pixel(0, 0),
        Some(red.as_slice())
    );

    // 4. Linked cels keep per-frame cel.z; frame 0 draws bottom (z=-2), frame 1 draws top (z=+2).
    let mut linked = Sprite::from_image(pixel(red)).unwrap();
    let la = linked.layer_id_at(0).unwrap();
    let lb = linked.add_image_layer().unwrap();
    linked.append_frame(100).unwrap();
    linked.set_cel(0, lb, Cel::image(pixel(blue))).unwrap();
    let mut link_b = Cel::image(pixel(blue));
    link_b.data = CelData::Link(0);
    linked.set_cel(1, lb, link_b).unwrap();
    let mut ca0 = linked.cel(0, la).unwrap().clone();
    ca0.z = 0;
    linked.set_cel(0, la, ca0).unwrap();
    let mut ca1 = Cel::image(pixel(red));
    ca1.data = CelData::Link(0);
    ca1.z = 2;
    linked.set_cel(1, la, ca1).unwrap();
    assert_eq!(
        linked.render(0, None, false).unwrap().pixel(0, 0),
        Some(blue.as_slice())
    );
    assert_eq!(
        linked.render(1, None, false).unwrap().pixel(0, 0),
        Some(red.as_slice())
    );

    // 5. Indexed depth uses the same z-index draw order in render_indexed.
    let idx_img = |val: u8| Image::from_bytes(1, 1, Depth::Indexed, vec![val]).unwrap();
    let mut idx = Sprite::from_image(idx_img(1)).unwrap();
    idx.transparent = 0;
    let il0 = idx.layer_id_at(0).unwrap();
    let il1 = idx.add_image_layer().unwrap();
    let mut ic0 = idx.cel(0, il0).unwrap().clone();
    ic0.z = 5;
    idx.set_cel(0, il0, ic0).unwrap();
    idx.set_cel(0, il1, Cel::image(idx_img(2))).unwrap();
    assert_eq!(
        idx.render_indexed(0, None, false).unwrap().pixel(0, 0),
        Some([1].as_slice())
    );
}

#[test]
fn cel_z_index_with_groups() {
    let pixel = |rgba: [u8; 4]| Image::from_bytes(1, 1, Depth::Rgba, rgba.to_vec()).unwrap();
    let red = [255, 0, 0, 255];
    let yellow = [255, 255, 0, 255];
    let blue = [0, 0, 255, 255];

    // 1. Pass-through group occupies flat layer indices and allows crossing group boundaries:
    // Group(0), Child(1, z=+10, Yellow), Above(2, z=0, Blue) -> Child jumps above Above.
    let mut up = Sprite::empty(1, 1, Depth::Rgba).unwrap();
    up.append_frame(100).unwrap();
    up.add_layer(Layer::group("G"), 0).unwrap();
    let up_c = up.add_layer(Layer::image("Child"), 1).unwrap();
    let up_a = up.add_layer(Layer::image("Above"), 0).unwrap();
    let mut cel_c = Cel::image(pixel(yellow));
    cel_c.z = 10;
    up.set_cel(0, up_c, cel_c).unwrap();
    up.set_cel(0, up_a, Cel::image(pixel(blue))).unwrap();
    assert_eq!(
        up.render(0, None, false).unwrap().pixel(0, 0),
        Some(yellow.as_slice())
    );

    // 2. Downward jump across group boundary & group header index counting:
    // L0(idx 0, Red, z=0), Group(idx 1), Child(idx 2, Yellow, z=-10) -> Child jumps below L0.
    let mut down = Sprite::from_image(pixel(red)).unwrap();
    down.add_layer(Layer::group("G"), 0).unwrap();
    let dn_c = down.add_layer(Layer::image("Child"), 1).unwrap();
    let mut cel_dn = Cel::image(pixel(yellow));
    cel_dn.z = -10;
    down.set_cel(0, dn_c, cel_dn.clone()).unwrap();
    assert_eq!(
        down.render(0, None, false).unwrap().pixel(0, 0),
        Some(red.as_slice())
    );

    // Setting Child(idx=2) z=-1 yields 2+(-1)=1 > 0 -> Yellow stays above L0(0).
    cel_dn.z = -1;
    down.set_cel(0, dn_c, cel_dn).unwrap();
    assert_eq!(
        down.render(0, None, false).unwrap().pixel(0, 0),
        Some(yellow.as_slice())
    );

    // 3. Isolated group (opacity < 255): children sort by z-index inside the isolated buffer
    // while keeping the group's off-screen opacity composite intact; external layer with z=+10
    // can still draw over the isolated group.
    let mut iso = Sprite::from_image(pixel([200, 100, 50, 255])).unwrap();
    let below = iso.layer_id_at(0).unwrap();
    let g = iso.add_layer(Layer::group("Iso"), 0).unwrap();
    iso.edit_layer(g, |l| l.set_opacity(128)).unwrap();
    let c_top = iso.add_layer(Layer::image("C0"), 1).unwrap();
    let c_bot = iso.add_layer(Layer::image("C1"), 1).unwrap();
    let mut ct = Cel::image(pixel(yellow));
    ct.z = 2;
    iso.set_cel(0, c_top, ct).unwrap();
    iso.set_cel(0, c_bot, Cel::image(pixel(blue))).unwrap();
    // Inside Iso, c_top(z=2) draws over c_bot(z=0) -> yellow, blended at 128 over below.
    let px_inside = iso.render(0, None, false).unwrap();
    assert_eq!(px_inside.pixel(0, 0), Some([227, 177, 25, 255].as_slice()));

    // Lifting `below` above Iso (idx 1) with z=+5 renders `below` on top of Iso.
    let mut cb = iso.cel(0, below).unwrap().clone();
    cb.z = 5;
    iso.set_cel(0, below, cb).unwrap();
    assert_eq!(
        iso.render(0, None, false).unwrap().pixel(0, 0),
        Some([200, 100, 50, 255].as_slice())
    );
}

#[test]
fn reference_layer_exclusions_and_locking_in_core() {
    let pixel = |rgba: [u8; 4]| Image::from_bytes(1, 1, Depth::Rgba, rgba.to_vec()).unwrap();
    let red = [255, 0, 0, 255];
    let green = [0, 255, 0, 255];
    let blue = [0, 0, 255, 255];

    // Layer::reference defaults: flag 64, opacity 255, visible, editable, is_reference=true.
    let ref_layer = Layer::reference("Ref");
    assert!(ref_layer.is_reference());
    assert_eq!(ref_layer.flags().bits() & 64, 64);
    assert_eq!(ref_layer.opacity(), 255);
    assert!(ref_layer.visible() && ref_layer.editable());

    let mut sprite = Sprite::empty(2, 1, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let base = sprite.add_image_layer().unwrap();
    sprite.paint(0, base, &[(0, 0)], blue).unwrap();
    let guide = sprite.add_reference_layer().unwrap();
    sprite
        .init_reference_pixels(0, guide, &[((0, 0), green), ((1, 0), red)])
        .unwrap();

    // Subsequent drawing on an existing reference layer fails.
    assert!(sprite.paint(0, guide, &[(0, 0)], red).is_err());
    assert!(sprite.paint_native(0, guide, &[((0, 0), red)]).is_err());
    assert!(
        sprite
            .init_reference_pixels(0, guide, &[((0, 0), red)])
            .is_err()
    );
    assert!(sprite.merge_layer_down(guide).is_err());
    assert!(
        sprite
            .convert_to_background(guide, &[0, 0, 0, 255])
            .is_err()
    );
    assert!(sprite.convert_to_tilemap(guide).is_err());

    // Export render & flatten exclude reference layers (even with show_all=true), while
    // canvas preview / render_with_reference(..., true) include them and OnionSkin excludes them.
    let exported = sprite.render(0, None, false).unwrap();
    assert_eq!(exported.pixel(0, 0), Some(blue.as_slice()));
    assert_eq!(exported.pixel(1, 0), Some([0, 0, 0, 0].as_slice()));
    let exported_all = sprite.render(0, None, true).unwrap();
    assert_eq!(exported_all.pixel(1, 0), Some([0, 0, 0, 0].as_slice()));

    let canvas = sprite.render_with_reference(0, None, false, true).unwrap();
    assert_eq!(canvas.pixel(0, 0), Some(green.as_slice()));
    assert_eq!(canvas.pixel(1, 0), Some(red.as_slice()));

    let previews = RenderPreviews::new(&sprite);
    assert_eq!(
        previews
            .render(0, None, false, PreviewPass::Canvas)
            .unwrap(),
        canvas
    );
    assert_eq!(
        previews
            .render(0, None, false, PreviewPass::OnionSkin)
            .unwrap(),
        exported
    );

    // Indexed render_indexed excludes reference layers.
    let idx_img = |v: u8| Image::from_bytes(1, 1, Depth::Indexed, vec![v]).unwrap();
    let mut idx = Sprite::from_image(idx_img(1)).unwrap();
    idx.transparent = 0;
    let idx_ref = idx.add_reference_layer().unwrap();
    idx.init_reference_pixels(0, idx_ref, &[((0, 0), [2, 0, 0, 0])])
        .unwrap();
    assert_eq!(
        idx.render_indexed(0, None, false).unwrap().pixel(0, 0),
        Some([1].as_slice())
    );

    // Flatten excludes reference pixels.
    let mut flat = sprite.clone();
    let flat_id = flat.flatten_layers().unwrap();
    assert_eq!(flat.layers().len(), 1);
    assert_eq!(
        flat.image(0, flat_id).unwrap().pixel(0, 0),
        Some(blue.as_slice())
    );
    assert_eq!(
        flat.image(0, flat_id).unwrap().pixel(1, 0),
        Some([0, 0, 0, 0].as_slice())
    );

    // Explicitly passing pixel-edit Image cel via set_cel is ignored when guide hidden for canvas too.
    sprite.set_layer_visible(guide, false).unwrap();
    let hidden_canvas = sprite.render_with_reference(0, None, false, true).unwrap();
    assert_eq!(hidden_canvas.pixel(1, 0), Some([0, 0, 0, 0].as_slice()));
    let _ = pixel;
}
