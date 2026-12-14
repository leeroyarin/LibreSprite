// SPDX-License-Identifier: GPL-2.0-only

//! Two-level undo for scripted actions (A12): a script run or dialog
//! handler call is one action made of the steps the script marked. Undo and
//! Redo move one step; Undo Action and Redo Action move the whole action.

use pixelee_codecs::Project;
use pixelee_core::{Depth, Sprite};
use pixelee_editor::{ActionStatus, Document, ScriptEdit};

fn named(sprite: &Sprite, name: &str) -> Sprite {
    let mut sprite = sprite.clone();
    let layer = sprite.layers()[0].id();
    sprite
        .edit_layer(layer, |layer| layer.set_name(name))
        .unwrap();
    sprite
}

fn name(document: &Document) -> &str {
    document.sprite().layers()[0].name()
}

fn document() -> Document {
    let mut document = Document::new(Project::new(Sprite::blank(2, 2, Depth::Rgba).unwrap()));
    let start = named(document.sprite(), "start");
    document.replace_sprite(start).unwrap();
    document
}

/// A manual (unscripted) change.
fn manual(document: &mut Document, to: &str) {
    let sprite = named(document.sprite(), to);
    document.replace_sprite(sprite).unwrap().unwrap();
}

/// A result whose steps rename the layer to each of `steps` in turn.
fn steps(document: &Document, steps: &[(Option<&str>, &str)]) -> ScriptEdit {
    let mut sprite = document.sprite().clone();
    let mut earlier = Vec::new();
    for (label, to) in &steps[..steps.len() - 1] {
        sprite = named(&sprite, to);
        earlier.push((label.map(str::to_owned), sprite.clone()));
    }
    let (label, to) = steps[steps.len() - 1];
    ScriptEdit {
        earlier,
        label: label.map(str::to_owned),
        sprite: named(&sprite, to),
    }
}

fn outline(document: &mut Document) -> u64 {
    let edit = steps(
        document,
        &[
            (Some("Create Layer"), "layer"),
            (Some("Draw Outline"), "outline"),
            (Some("Apply Color"), "color"),
        ],
    );
    let (action, change) = document
        .record_script_action("Generate Outline", edit)
        .unwrap();
    assert!(change.is_some());
    action
}

fn status(document: &Document, action: u64) -> ActionStatus {
    document.session().action_status(action).unwrap()
}

#[test]
fn undo_moves_one_step_and_undo_action_the_rest() {
    let mut document = document();
    let action = outline(&mut document);
    let full = status(&document, action);
    assert_eq!(full.name, "Generate Outline");
    assert_eq!((full.applied, full.undone), (3, 0));
    assert_eq!(full.undo_step.as_deref(), Some("Apply Color"));
    assert_eq!(full.redo_step, None);
    assert!(!full.undo_blocked);

    document.undo().unwrap();
    assert_eq!(name(&document), "outline");
    let partial = status(&document, action);
    assert_eq!((partial.applied, partial.undone), (2, 1));
    assert_eq!(partial.undo_step.as_deref(), Some("Draw Outline"));
    assert_eq!(partial.redo_step.as_deref(), Some("Apply Color"));

    // The whole action: only its remaining applied steps.
    document.undo_action().unwrap();
    assert_eq!(name(&document), "start");
    assert_eq!(status(&document, action).applied, 0);
    assert_eq!(status(&document, action).undone, 3);
    assert!(document.session().latest_action().is_none());

    document.redo().unwrap();
    assert_eq!(name(&document), "layer");
    document.redo_action().unwrap();
    assert_eq!(name(&document), "color");
    assert!(document.redo().is_none());
    assert_eq!(status(&document, action).applied, 3);
}

#[test]
fn whole_action_undo_and_redo_stop_at_other_changes() {
    let mut document = document();
    manual(&mut document, "manual");
    let first = outline(&mut document);
    let second = outline(&mut document);
    assert_ne!(first, second);
    assert_eq!(document.session().latest_action().unwrap().id, second);

    document.undo_action().unwrap();
    assert_eq!(name(&document), "color");
    document.undo_action().unwrap();
    assert_eq!(name(&document), "manual");
    // A manual change is not a scripted action.
    assert!(document.undo_action().is_none());
    assert_eq!(name(&document), "manual");

    document.redo_action().unwrap();
    assert_eq!(name(&document), "color");
    assert_eq!(document.session().next_redo_action().unwrap().id, second);
}

#[test]
fn newer_changes_block_whole_action_undo() {
    let mut document = document();
    let action = outline(&mut document);
    manual(&mut document, "after");
    let blocked = status(&document, action);
    assert!(blocked.undo_blocked);
    assert_eq!(blocked.applied, 3);
    assert_eq!(blocked.undo_step, None);
    assert!(document.session().latest_action().is_none());
    assert!(document.undo_action().is_none());
    assert_eq!(name(&document), "after");

    // Undoing the newer change unblocks it.
    document.undo().unwrap();
    assert!(!status(&document, action).undo_blocked);

    document.undo_action().unwrap();
    document.redo().unwrap();
    document.redo().unwrap();
    document.undo().unwrap();
    document.undo().unwrap();
    manual(&mut document, "branch");
    // A new change drops the redo history, the action's undone steps with it.
    assert!(document.session().action_status(action).is_none());
}

#[test]
fn redo_waits_for_other_undone_changes_first() {
    let mut document = document();
    manual(&mut document, "before");
    let action = outline(&mut document);
    document.undo_action().unwrap();
    document.undo().unwrap();
    assert_eq!(name(&document), "start");
    let waiting = status(&document, action);
    assert!(waiting.redo_blocked);
    assert_eq!(waiting.redo_step, None);
    assert!(document.redo_action().is_none());
    document.redo().unwrap();
    assert!(!status(&document, action).redo_blocked);
    document.redo_action().unwrap();
    assert_eq!(name(&document), "color");
}

#[test]
fn unlabeled_steps_take_the_action_name_and_empty_steps_are_left_out() {
    let mut document = document();
    let edit = steps(
        &document,
        &[
            (None, "first"),
            (Some("Again"), "first"),
            (Some("Last"), "last"),
        ],
    );
    let (action, _) = document.record_script_action("Run tidy.js", edit).unwrap();
    let status = status(&document, action);
    assert_eq!(status.applied, 2);
    document.undo().unwrap();
    assert_eq!(
        document
            .session()
            .action_status(action)
            .unwrap()
            .undo_step
            .as_deref(),
        Some("Run tidy.js")
    );
    // A result that changes nothing records no action.
    let same = ScriptEdit::from(document.sprite().clone());
    let (other, change) = document.record_script_action("Nothing", same).unwrap();
    assert!(change.is_none());
    assert!(document.session().action_status(other).is_none());
}

#[test]
fn a_control_drag_is_one_step_of_one_action() {
    let mut document = document();
    document.begin_control();
    let mut ids = Vec::new();
    for to in ["one", "two", "three"] {
        let edit = ScriptEdit::from(named(document.sprite(), to));
        let (action, change) = document.record_script_action("Change size", edit).unwrap();
        assert!(change.is_some());
        ids.push(action);
    }
    document.end_control();
    assert!(ids.iter().all(|&id| id == ids[0]));
    let status = status(&document, ids[0]);
    assert_eq!((status.applied, status.name.as_str()), (1, "Change size"));
    document.undo_action().unwrap();
    assert_eq!(name(&document), "start");
}

#[test]
fn a_gesture_open_when_an_action_arrives_is_recorded_first() {
    let mut document = document();
    document.begin_control();
    let sprite = named(document.sprite(), "dragged");
    document.replace_sprite_in_control(sprite).unwrap();
    document.end_control();
    let action = outline(&mut document);
    assert_eq!(status(&document, action).applied, 3);
    document.undo_action().unwrap();
    assert_eq!(name(&document), "dragged");
}
