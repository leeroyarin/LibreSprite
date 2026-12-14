// SPDX-License-Identifier: GPL-2.0-only

//! Undo steps scripts mark with `app.beginStep` (A12).

use pixelee_core::{Depth, Sprite};
use pixelee_scripting::{Activation, Env, EventArg, Hooks, Input, NoPlatform, Steps};
use std::collections::BTreeMap;

fn sprite() -> Sprite {
    Sprite::blank(4, 4, Depth::Rgba).unwrap()
}

fn env(source: &str, start: Option<&Sprite>) -> (Env, Result<Option<Sprite>, String>) {
    let input = Input {
        source: b"",
        sprite: start,
        filename: "doc.ase",
        layer: None,
        frame: 0,
        version: "9.9.9-test",
        headless: false,
        storage: BTreeMap::new(),
    };
    let hooks = Hooks {
        platform: Some(Box::new(NoPlatform)),
        ..Hooks::default()
    };
    let mut env = Env::new(&input, hooks).unwrap();
    let result = env
        .run(source.as_bytes(), &[])
        .map_err(|error| error.to_string());
    (env, result)
}

fn name(sprite: &Sprite) -> &str {
    sprite.layers()[0].name()
}

fn labels(steps: &Steps) -> Vec<(Option<&str>, &str)> {
    steps
        .earlier
        .iter()
        .map(|(label, sprite)| (label.as_deref(), name(sprite)))
        .collect()
}

const OUTLINE: &str = r#"
    const layer = app.activeSprite.layer(0);
    app.beginStep("Create Layer");
    layer.name = "layer";
    app.beginStep("Draw Outline");
    layer.name = "outline";
    app.beginStep("Apply Color");
    layer.name = "color";
"#;

#[test]
fn begin_step_ends_the_step_before_it() {
    let start = sprite();
    let original = name(&start).to_owned();
    let (mut env, result) = env(OUTLINE, Some(&start));
    let result = result.unwrap().unwrap();
    assert_eq!(name(&result), "color");
    let steps = env.take_steps();
    assert_eq!(
        labels(&steps),
        [
            (None, original.as_str()),
            (Some("Create Layer"), "layer"),
            (Some("Draw Outline"), "outline"),
        ]
    );
    assert_eq!(steps.label.as_deref(), Some("Apply Color"));
    // Taken once.
    assert_eq!(env.take_steps(), Steps::default());
}

#[test]
fn a_run_without_steps_marks_none_and_each_activation_starts_afresh() {
    let start = sprite();
    let (mut env, result) = env(
        r#"
        setEventHandler((name) => {
            if (name !== "go") return;
            app.beginStep("Go");
            app.activeSprite.layer(0).name = "went";
        });
        app.activeSprite.layer(0).name = "ran";
        "#,
        Some(&start),
    );
    result.unwrap().unwrap();
    assert_eq!(env.take_steps(), Steps::default());
    let activation = Activation {
        sprite: Some(&start),
        filename: "doc.ase",
        ..Activation::default()
    };
    let after = env
        .dispatch(&[EventArg::Str("go")], activation)
        .unwrap()
        .unwrap();
    assert_eq!(name(&after), "went");
    let steps = env.take_steps();
    assert_eq!(steps.earlier.len(), 1);
    assert_eq!(steps.label.as_deref(), Some("Go"));
    let activation = Activation {
        sprite: Some(&start),
        filename: "doc.ase",
        ..Activation::default()
    };
    env.dispatch(&[EventArg::Str("other")], activation).unwrap();
    assert_eq!(env.take_steps(), Steps::default());
}

#[test]
fn a_failed_transaction_drops_the_steps_begun_inside_it() {
    let start = sprite();
    let (mut env, result) = env(
        r#"
        const layer = app.activeSprite.layer(0);
        app.beginStep("Kept");
        layer.name = "kept";
        try {
            app.transaction(() => {
                app.beginStep("Dropped");
                layer.name = "dropped";
                throw new Error("no");
            });
        } catch (e) {}
        "#,
        Some(&start),
    );
    assert_eq!(name(&result.unwrap().unwrap()), "kept");
    let steps = env.take_steps();
    assert_eq!(steps.earlier.len(), 1);
    assert_eq!(steps.label.as_deref(), Some("Kept"));
}

#[test]
fn steps_inside_a_successful_transaction_stay() {
    let start = sprite();
    let (mut env, result) = env(
        r#"
        const layer = app.activeSprite.layer(0);
        app.transaction(() => {
            app.beginStep("One");
            layer.name = "one";
            app.beginStep("Two");
            layer.name = "two";
        });
        "#,
        Some(&start),
    );
    assert_eq!(name(&result.unwrap().unwrap()), "two");
    let steps = env.take_steps();
    assert_eq!(steps.earlier.len(), 2);
    assert_eq!(steps.label.as_deref(), Some("Two"));
}

#[test]
fn a_failed_activation_hands_back_no_steps() {
    let start = sprite();
    let (mut env, result) = env(
        r#"
        app.beginStep("Half");
        app.activeSprite.layer(0).name = "half";
        throw new Error("stop");
        "#,
        Some(&start),
    );
    assert!(result.unwrap_err().contains("stop"));
    assert_eq!(env.take_steps(), Steps::default());
}

#[test]
fn without_a_document_begin_step_does_nothing() {
    let (mut env, result) = env(r#"app.beginStep("Nothing"); app.beginStep();"#, None);
    assert!(result.unwrap().is_none());
    assert_eq!(env.take_steps(), Steps::default());
}

#[test]
fn a_step_label_is_text_and_a_missing_one_is_none() {
    let start = sprite();
    let (mut env, result) = env(
        r#"
        app.beginStep(42);
        app.activeSprite.layer(0).name = "a";
        app.beginStep();
        app.activeSprite.layer(0).name = "b";
        app.beginStep(undefined);
        app.activeSprite.layer(0).name = "c";
        app.beginStep(null);
        app.activeSprite.layer(0).name = "d";
        "#,
        Some(&start),
    );
    result.unwrap();
    let steps = env.take_steps();
    assert_eq!(steps.earlier[1].0.as_deref(), Some("42"));
    assert_eq!(steps.earlier[2].0, None);
    assert_eq!(steps.earlier[3].0, None);
    assert_eq!(steps.label, None);
}
