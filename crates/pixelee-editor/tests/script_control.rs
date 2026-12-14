// SPDX-License-Identifier: GPL-2.0-only

//! Script results applied during a control gesture (A11): the results of a
//! script dialog's slider drag are one undo step.

use pixelee_codecs::Project;
use pixelee_core::{Depth, Sprite};
use pixelee_editor::Document;

fn named(sprite: &Sprite, name: &str) -> Sprite {
    let mut sprite = sprite.clone();
    let layer = sprite.layers()[0].id();
    sprite
        .edit_layer(layer, |layer| layer.set_name(name))
        .unwrap();
    sprite
}

fn layer_name(document: &Document) -> &str {
    document.sprite().layers()[0].name()
}

#[test]
fn results_during_a_control_gesture_are_one_undo_step() {
    let start = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    let original = layer_name(&Document::new(Project::new(start.clone()))).to_owned();
    let mut document = Document::new(Project::new(start.clone()));
    document.begin_control();
    for name in ["one", "two", "three"] {
        let result = named(document.sprite(), name);
        assert!(
            document
                .replace_sprite_in_control(result)
                .unwrap()
                .is_some()
        );
    }
    document.end_control();
    assert_eq!(layer_name(&document), "three");
    document.undo().unwrap();
    assert_eq!(layer_name(&document), original);
    assert!(document.undo().is_none());
}

#[test]
fn results_outside_a_control_gesture_are_steps_of_their_own() {
    let start = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    let mut document = Document::new(Project::new(start));
    for name in ["one", "two"] {
        let result = named(document.sprite(), name);
        document.replace_sprite_in_control(result).unwrap();
    }
    document.undo().unwrap();
    assert_eq!(layer_name(&document), "one");
    // An unchanged result records nothing.
    let same = document.sprite().clone();
    assert!(document.replace_sprite_in_control(same).unwrap().is_none());
}
