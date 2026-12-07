// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{
    Cel, CelData, Depth, Image, LayerFlag, PaletteEntry, Sprite, Tag, TagDirection, UserData,
};
use pixelee_editor::{
    Document, Region,
    commands::frame::{CelAddress, FrameCommand, FrameDestination},
};

#[test]
fn frame_reversal_and_removal_reanchor_linked_pixels() {
    let mut sprite = Sprite::blank(2, 1, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    let red = [180, 10, 20, 255];
    let green = [8, 150, 22, 255];
    sprite.paint(0, layer, &[(0, 0)], red).unwrap();
    sprite.append_frame(210).unwrap();
    sprite.append_frame(320).unwrap();
    let mut link = sprite.cel(0, layer).unwrap().clone();
    link.x = 1;
    link.data = CelData::Link(0);
    sprite.set_cel(2, layer, link).unwrap();
    sprite.paint(1, layer, &[(0, 0)], green).unwrap();
    let mut doc = Document::new(Project::new(sprite.clone()));
    let original: Vec<_> = (0..3)
        .map(|frame| doc.sprite().render(frame, None, false).unwrap())
        .collect();

    doc.edit_frame(FrameCommand::Reverse(0..=2))
        .unwrap()
        .unwrap();
    assert_eq!(doc.sprite().frame(0).unwrap().duration(), 320);
    assert_eq!(doc.sprite().render(0, None, false).unwrap(), original[2]);
    assert_eq!(doc.sprite().render(2, None, false).unwrap(), original[0]);
    assert!(matches!(
        doc.sprite().cel(2, layer).unwrap().data,
        CelData::Link(0)
    ));
    doc.edit_frame(FrameCommand::Remove(0..=0))
        .unwrap()
        .unwrap();
    assert_eq!(doc.sprite().render(1, None, false).unwrap(), original[0]);
    assert!(matches!(
        doc.sprite().cel(1, layer).unwrap().data,
        CelData::Pixels(_)
    ));
    assert!(doc.edit_frame(FrameCommand::Remove(0..=1)).is_err());
    doc.undo().unwrap();
    doc.undo().unwrap();
    assert_eq!(doc.sprite(), &sprite);
}

#[test]
fn duplicate_and_insert_keep_durations_and_indexed_palettes() {
    let mut sprite = Sprite::blank(1, 1, Depth::Indexed).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    let set_palette = |sprite: &mut Sprite, frame, name: &str| {
        sprite.palettes.insert(
            frame,
            vec![PaletteEntry {
                color: [255, 0, 0, 255],
                name: Some(name.into()),
            }],
        );
    };
    sprite.append_frame(120).unwrap();
    set_palette(&mut sprite, 0, "first");
    set_palette(&mut sprite, 1, "second");
    sprite
        .set_cel(
            0,
            layer,
            Cel::image(Image::blank(1, 1, Depth::Indexed, 1).unwrap()),
        )
        .unwrap();
    let mut doc = Document::new(Project::new(sprite));
    doc.edit_frame(FrameCommand::Duplicate { source: 0, at: 1 })
        .unwrap();
    assert_eq!(doc.frame(), 1);
    assert!(matches!(
        doc.sprite().cel(1, layer).unwrap().data,
        CelData::Pixels(_)
    ));
    assert_eq!(doc.sprite().palette(1)[0].name.as_deref(), Some("first"));
    assert_eq!(doc.sprite().palette(2)[0].name.as_deref(), Some("second"));
    assert_eq!(doc.sprite().frame(2).unwrap().duration(), 120);
    doc.edit_frame(FrameCommand::Insert {
        at: 2,
        duration: 67,
    })
    .unwrap();
    assert!(doc.sprite().cel(2, layer).is_none());
    assert_eq!(doc.sprite().frame(2).unwrap().duration(), 67);
    assert_eq!(doc.sprite().palette(3)[0].name.as_deref(), Some("second"));
    doc.edit_frame(FrameCommand::Reverse(1..=3)).unwrap();
    assert_eq!(doc.sprite().palette(1)[0].name.as_deref(), Some("second"));
    assert_eq!(doc.sprite().palette(2)[0].name.as_deref(), Some("first"));
    assert!(
        doc.edit_frame(FrameCommand::Duration {
            frames: 2..=4,
            duration: 90
        })
        .is_err()
    );
    assert_eq!(
        doc.edit_frame(FrameCommand::Duration {
            frames: 1..=3,
            duration: 90
        })
        .unwrap()
        .unwrap()
        .region,
        Region::Metadata
    );
    assert_eq!(
        doc.sprite().frames()[1..]
            .iter()
            .map(|frame| frame.duration())
            .collect::<Vec<_>>(),
        [90; 3]
    );
}

#[test]
fn duplicate_respects_prefer_linked_cels() {
    let mut sprite = Sprite::from_image(Image::blank(1, 1, Depth::Rgba, 255).unwrap()).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite
        .edit_layer(layer, |layer| {
            layer.set_flag(LayerFlag::PreferLinkedCels, true)
        })
        .unwrap();
    let mut doc = Document::new(Project::new(sprite));
    doc.edit_frame(FrameCommand::Duplicate { source: 0, at: 1 })
        .unwrap();
    assert!(matches!(
        doc.sprite().cel(1, layer).unwrap().data,
        CelData::Link(0)
    ));
    doc.edit_frame(FrameCommand::UnlinkCel(CelAddress { frame: 1, layer }))
        .unwrap();
    assert!(matches!(
        doc.sprite().cel(1, layer).unwrap().data,
        CelData::Pixels(_)
    ));
}

#[test]
fn copying_moving_and_clearing_do_not_retarget_other_links() {
    let mut sprite = Sprite::from_image(Image::blank(1, 1, Depth::Rgba, 255).unwrap()).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    let second_layer = sprite.add_image_layer().unwrap();
    sprite.append_frame(100).unwrap();
    sprite.append_frame(100).unwrap();
    let mut doc = Document::new(Project::new(sprite));
    let at = |frame| CelAddress { frame, layer };
    let target = CelAddress {
        frame: 2,
        layer: second_layer,
    };
    doc.edit_frame(FrameCommand::LinkCel {
        from: at(0),
        to: at(1),
    })
    .unwrap();
    doc.edit_frame(FrameCommand::LinkCel {
        from: at(1),
        to: at(2),
    })
    .unwrap();
    assert!(
        doc.edit_frame(FrameCommand::LinkCel {
            from: at(2),
            to: at(0)
        })
        .is_err()
    );
    doc.edit_frame(FrameCommand::CopyCel {
        from: at(2),
        to: target,
        background_fill: None,
    })
    .unwrap();
    assert!(matches!(
        doc.sprite().cel(2, second_layer).unwrap().data,
        CelData::Pixels(_)
    ));
    doc.edit_frame(FrameCommand::MoveCel {
        from: at(0),
        to: target,
        background_fill: None,
    })
    .unwrap();
    assert!(doc.sprite().cel(0, layer).is_none());
    assert_eq!(doc.sprite().image(2, layer).unwrap().to_bytes(), [255; 4]);
    doc.edit_frame(FrameCommand::ClearCel {
        at: at(1),
        background_fill: None,
    })
    .unwrap();
    assert!(doc.sprite().cel(1, layer).is_none());
    assert!(matches!(
        doc.sprite().cel(2, layer).unwrap().data,
        CelData::Pixels(_)
    ));
    doc.undo().unwrap();
    assert!(doc.sprite().cel(1, layer).is_some());
}

#[test]
fn cel_properties_loop_and_tags_round_trip_through_ase() {
    let mut sprite = Sprite::from_image(Image::blank(2, 1, Depth::Rgba, 255).unwrap()).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite.append_frame(100).unwrap();
    let mut doc = Document::new(Project::new(sprite));
    let data = UserData {
        text: Some("ink".into()),
        color: None,
    };
    let at = CelAddress { frame: 0, layer };
    doc.edit_frame(FrameCommand::CelProperties {
        at,
        position: (1, -1),
        z: 2,
        opacity: 90,
        user_data: data.clone(),
    })
    .unwrap();
    let tag = Tag::new("Idle", 0, 1, TagDirection::PingPong, 4, [5, 6, 7]).unwrap();
    doc.edit_frame(FrameCommand::AddTag(tag)).unwrap();
    let tag = Tag::new("Run", 0, 0, TagDirection::Reverse, 2, [9, 8, 7]).unwrap();
    doc.edit_frame(FrameCommand::EditTag { index: 0, tag })
        .unwrap();
    doc.edit_frame(FrameCommand::Loop(Some((0, 1)))).unwrap();
    assert!(
        doc.edit_frame(FrameCommand::Loop(Some((0, 1))))
            .unwrap()
            .is_none()
    );
    assert!(doc.edit_frame(FrameCommand::Loop(Some((1, 0)))).is_err());

    let revision = doc.session().revision();
    doc.go_to_frame(FrameDestination::Last);
    assert_eq!(doc.frame(), 1);
    doc.go_to_frame(FrameDestination::NextInTag);
    assert_eq!(doc.frame(), 0);
    doc.go_to_frame(FrameDestination::Previous);
    assert_eq!(doc.frame(), 1);
    assert_eq!(doc.session().revision(), revision);

    let encoded = doc.session().to_bytes("ase").unwrap();
    let reloaded = Project::from_bytes("ase", encoded.primary).unwrap();
    let restored_layer = reloaded.sprite.layer_id_at(0).unwrap();
    assert_eq!(
        reloaded.sprite.cel(0, restored_layer).unwrap().user_data,
        data
    );
    assert_eq!(reloaded.sprite.tags(), doc.sprite().tags());

    doc.edit_frame(FrameCommand::Insert {
        at: 1,
        duration: 35,
    })
    .unwrap();
    assert_eq!(doc.sprite().tags()[1].to(), 2);
    doc.edit_frame(FrameCommand::Remove(0..=0)).unwrap();
    doc.edit_frame(FrameCommand::Loop(None)).unwrap();
    assert_eq!(doc.sprite().tags()[0].name(), "Run");
    assert_eq!(
        (doc.sprite().tags()[0].from(), doc.sprite().tags()[0].to()),
        (0, 0)
    );
    doc.edit_frame(FrameCommand::DeleteTag(0)).unwrap();
    assert!(doc.sprite().tags().is_empty());
}

#[test]
fn background_copy_clear_and_empty_frame_keep_canvas_sized_pixels() {
    let mut sprite = Sprite::blank(2, 1, Depth::Rgba).unwrap();
    let background = sprite.layer_id_at(0).unwrap();
    let ink = sprite.add_image_layer().unwrap();
    sprite
        .convert_to_background(background, &[8, 10, 12, 255])
        .unwrap();
    sprite.paint(0, ink, &[(1, 0)], [200, 60, 20, 255]).unwrap();
    let mut doc = Document::new(Project::new(sprite));
    doc.edit_frame(FrameCommand::Insert {
        at: 1,
        duration: 100,
    })
    .unwrap();
    let next = CelAddress {
        frame: 1,
        layer: background,
    };
    assert_eq!(
        doc.sprite().image(1, background).unwrap().to_bytes(),
        [0, 0, 0, 255, 0, 0, 0, 255]
    );
    let from = CelAddress {
        frame: 0,
        layer: ink,
    };
    let fill = [49, 50, 51, 255];
    doc.edit_frame(FrameCommand::CopyCel {
        from,
        to: next,
        background_fill: Some(fill.to_vec()),
    })
    .unwrap();
    assert_eq!(
        doc.sprite().image(1, background).unwrap().to_bytes(),
        [49, 50, 51, 255, 200, 60, 20, 255]
    );
    let revision = doc.session().revision();
    assert!(
        doc.edit_frame(FrameCommand::ClearCel {
            at: next,
            background_fill: Some(vec![1, 2])
        })
        .is_err()
    );
    assert_eq!(doc.session().revision(), revision);
    doc.edit_frame(FrameCommand::ClearCel {
        at: next,
        background_fill: Some(fill.to_vec()),
    })
    .unwrap();
    assert_eq!(
        doc.sprite().image(1, background).unwrap().to_bytes(),
        [fill, fill].concat()
    );
}

#[test]
fn reversed_frames_match_libresprite_reference_pixels_at_each_depth() {
    macro_rules! fixture {
        ($name:literal) => {
            include_bytes!(concat!(
                "../../pixelee-codecs/tests/fixtures/reference/libresprite-1.3-win64/",
                $name
            ))
            .as_slice()
        };
    }
    for (depth, ase, earlier, later) in [
        (
            "rgba",
            fixture!("sample_rgba.ase"),
            fixture!("cpp_frame_rgba1.png"),
            fixture!("cpp_frame_rgba2.png"),
        ),
        (
            "gray",
            fixture!("sample_gray.ase"),
            fixture!("cpp_frame_gray1.png"),
            fixture!("cpp_frame_gray2.png"),
        ),
        (
            "indexed",
            fixture!("sample_indexed.ase"),
            fixture!("cpp_frame_indexed1.png"),
            fixture!("cpp_frame_indexed2.png"),
        ),
    ] {
        let mut doc = Document::new(Project::from_bytes("ase", ase.to_vec()).unwrap());
        let read_pixels = |png: Vec<u8>| {
            Project::from_bytes("png", png)
                .unwrap()
                .sprite
                .render(0, None, false)
                .unwrap()
                .to_bytes()
        };
        let verify = |doc: &Document, frame, expected: &[u8]| {
            let output = pixelee_codecs::encode_frame_bytes(doc.sprite(), frame, "png").unwrap();
            assert_eq!(
                read_pixels(output),
                read_pixels(expected.to_vec()),
                "{depth} frame {frame}"
            );
        };
        verify(&doc, 0, earlier);
        verify(&doc, 1, later);
        doc.edit_frame(FrameCommand::Reverse(0..=1)).unwrap();
        verify(&doc, 0, later);
        verify(&doc, 1, earlier);
    }
}

#[test]
fn clearing_a_link_root_keeps_other_cels_linked_and_unlinking_is_local() {
    let mut sprite = Sprite::from_image(Image::blank(1, 1, Depth::Rgba, 255).unwrap()).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    for _ in 0..3 {
        sprite.append_frame(100).unwrap();
    }
    let mut doc = Document::new(Project::new(sprite));
    let at = |frame| CelAddress { frame, layer };
    for (from, to) in [(0, 1), (0, 2), (2, 3)] {
        doc.edit_frame(FrameCommand::LinkCel {
            from: at(from),
            to: at(to),
        })
        .unwrap();
    }
    doc.edit_frame(FrameCommand::ClearCel {
        at: at(0),
        background_fill: None,
    })
    .unwrap();
    assert!(matches!(
        doc.sprite().cel(1, layer).unwrap().data,
        CelData::Pixels(_)
    ));
    assert!(matches!(
        doc.sprite().cel(2, layer).unwrap().data,
        CelData::Link(1)
    ));
    doc.edit_frame(FrameCommand::UnlinkCel(at(2))).unwrap();
    assert!(matches!(
        doc.sprite().cel(2, layer).unwrap().data,
        CelData::Pixels(_)
    ));
    assert!(matches!(
        doc.sprite().cel(3, layer).unwrap().data,
        CelData::Link(1)
    ));
}

#[test]
fn duplicating_a_continuous_frame_before_itself_keeps_both_cels_linked() {
    let mut sprite = Sprite::from_image(Image::blank(1, 1, Depth::Rgba, 255).unwrap()).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite
        .edit_layer(layer, |layer| {
            layer.set_flag(LayerFlag::PreferLinkedCels, true)
        })
        .unwrap();
    let mut doc = Document::new(Project::new(sprite));
    doc.edit_frame(FrameCommand::Duplicate { source: 0, at: 0 })
        .unwrap();
    assert!(matches!(
        doc.sprite().cel(0, layer).unwrap().data,
        CelData::Pixels(_)
    ));
    assert!(matches!(
        doc.sprite().cel(1, layer).unwrap().data,
        CelData::Link(0)
    ));
}

#[test]
fn moving_a_frame_preserves_palette_links_and_one_undo_step() {
    let mut sprite = Sprite::blank(2, 1, Depth::Indexed).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite.append_frame(210).unwrap();
    sprite.append_frame(320).unwrap();
    let base = Cel::image(Image::blank(1, 1, Depth::Indexed, 1).unwrap());
    let mut link = base.clone();
    link.x = 1;
    link.data = CelData::Link(0);
    sprite.set_cel(0, layer, base).unwrap();
    sprite.set_cel(2, layer, link).unwrap();
    for (frame, name) in ["red", "green", "blue"].into_iter().enumerate() {
        sprite.palettes.insert(
            frame as u16,
            vec![PaletteEntry {
                color: [255, 40, 20, 255],
                name: Some(name.into()),
            }],
        );
    }
    sprite
        .add_tag(Tag::new("Loop", 0, 2, TagDirection::Forward, 0, [50; 3]).unwrap())
        .unwrap();
    let mut doc = Document::new(Project::new(sprite.clone()));
    let edit = doc
        .edit_frame(FrameCommand::Move { from: 0, to: 2 })
        .unwrap()
        .unwrap();

    assert_eq!(edit.region, Region::Document);
    assert_eq!(doc.frame(), 2);
    assert_eq!(doc.sprite().frame(0).unwrap().duration(), 210);
    assert_eq!(doc.sprite().frame(1).unwrap().duration(), 320);
    assert_eq!(doc.sprite().palette(1)[0].name.as_deref(), Some("blue"));
    assert_eq!(doc.sprite().palette(2)[0].name.as_deref(), Some("red"));
    assert_eq!(doc.sprite().cel(1, layer).unwrap().x, 1);
    assert!(matches!(
        doc.sprite().cel(2, layer).unwrap().data,
        CelData::Link(1)
    ));
    let tag = &doc.sprite().tags()[0];
    assert_eq!((tag.from(), tag.to()), (0, 1));
    assert!(
        doc.edit_frame(FrameCommand::Move { from: 2, to: 2 })
            .unwrap()
            .is_none()
    );
    assert!(
        doc.edit_frame(FrameCommand::Move { from: 2, to: 3 })
            .is_err()
    );

    doc.undo().unwrap();
    assert_eq!(doc.sprite(), &sprite);
    assert!(doc.undo().is_none());
}
