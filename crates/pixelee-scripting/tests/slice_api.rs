// SPDX-License-Identifier: GPL-2.0-only

//! Slice objects and transactions, P35's first object-model slice.

use pixelee_core::{Depth, Slice, SliceBounds, SliceCenter, SliceKey, SlicePivot, Sprite};
use pixelee_scripting::{Env, Hooks, Input, NoPlatform, run};
use std::collections::BTreeMap;

fn input<'a>(source: &'a str, sprite: &'a Sprite) -> Input<'a> {
    Input {
        source: source.as_bytes(),
        sprite: Some(sprite),
        filename: "slices.ase",
        layer: None,
        frame: 0,
        version: "9.9.9-test",
        headless: true,
        storage: BTreeMap::new(),
    }
}

/// Runs `source` on `sprite` and returns the sprite it left.
fn edited(source: &str, sprite: &Sprite) -> Sprite {
    run(input(source, sprite))
        .unwrap()
        .unwrap_or_else(|| sprite.clone())
}

fn failure(source: &str, sprite: &Sprite) -> String {
    match run(input(source, sprite)) {
        Ok(_) => panic!("expected an error"),
        Err(error) => error.to_string(),
    }
}

/// A sprite with `door` (bounds, center, pivot, colour and text) and `sign` (one key on frame
/// 2 only).
fn sprite() -> Sprite {
    let mut sprite = Sprite::blank(16, 16, Depth::Rgba).unwrap();
    for _ in 0..2 {
        sprite.append_frame(100).unwrap();
    }
    let key = SliceKey::new(0, SliceBounds::new(1, 2, 8, 6))
        .with_center(SliceCenter::new(2, 1, 4, 3))
        .with_pivot(SlicePivot::new(4, 5));
    let mut door = Slice::with_keys("door", vec![key]);
    door.set_key(SliceKey::new(2, SliceBounds::new(3, 3, 2, 2)));
    door.set_color(Some([10, 20, 30, 255]));
    door.user_data_mut().text = Some("wooden".to_owned());
    sprite.add_slice(door);
    let sign = Slice::with_keys("sign", vec![SliceKey::new(2, SliceBounds::new(0, 0, 4, 1))]);
    sprite.add_slice(sign);
    sprite
}

#[test]
fn script_slices_read_their_fields() {
    let start = sprite();
    let result = edited(
        r#"
        const same = (a, e, what) => {
            if (JSON.stringify(a) !== JSON.stringify(e))
                throw new Error(what + ": " + JSON.stringify(a));
        };
        const s = app.activeSprite;
        same(s.sliceCount, 2, "count");
        const door = s.slice(0);
        same(door.name, "door", "name");
        same(door.bounds, {x: 1, y: 2, width: 8, height: 6}, "bounds");
        same(door.center, {x: 2, y: 1, width: 4, height: 3}, "center");
        same(door.pivot, {x: 4, y: 5}, "pivot");
        same(door.color, pixelColor.rgba(10, 20, 30, 255), "color");
        same(door.data, "wooden", "data");
        const sign = s.slice(1);
        same(sign.bounds, null, "no frame-0 key");
        same(sign.center, null, "no center");
        same(sign.pivot, null, "no pivot");
        same(sign.color, pixelColor.rgba(0, 0, 255, 255), "default colour");
        same(sign.data, "", "no text");
        same(s.slice(2), null, "past the end");
        same(s.slice(-1), null, "negative");
        "#,
        &start,
    );
    assert!(result == start, "reading changes nothing");
}

#[test]
fn script_slices_write_their_fields() {
    let start = sprite();
    let result = edited(
        r#"
        const door = app.activeSprite.slice(0);
        door.name = "gate";
        door.bounds = {x: -2, y: 0, width: 5, height: 9};
        door.center = {x: 1, y: 1, width: 0, height: 2};
        door.pivot = {x: -3, y: 7};
        door.color = pixelColor.rgba(1, 2, 3, 128);
        door.data = "iron";
        const sign = app.activeSprite.slice(1);
        sign.pivot = {x: 1, y: 0};
        "#,
        &start,
    );
    let gate = &result.slices()[0];
    assert_eq!(gate.name(), "gate");
    let key = gate.key_at(0).unwrap();
    assert_eq!(key.bounds(), SliceBounds::new(-2, 0, 5, 9));
    assert_eq!(key.center(), Some(SliceCenter::new(1, 1, 0, 2)));
    assert_eq!(key.pivot(), Some(SlicePivot::new(-3, 7)));
    assert_eq!(gate.color(), Some([1, 2, 3, 128]));
    assert_eq!(gate.user_data().text.as_deref(), Some("iron"));
    // Other frames' keys stay; a slice without a frame-0 key gets one.
    assert_eq!(
        gate.key_at(2).unwrap().bounds(),
        SliceBounds::new(3, 3, 2, 2)
    );
    let sign = &result.slices()[1];
    let first = sign.keys().iter().find(|key| key.frame() == 0).unwrap();
    assert_eq!(first.pivot(), Some(SlicePivot::new(1, 0)));
    assert!(first.bounds().is_empty());
    assert_eq!(
        sign.keys()
            .iter()
            .find(|key| key.frame() == 2)
            .unwrap()
            .bounds(),
        SliceBounds::new(0, 0, 4, 1)
    );

    // Null clears the center, the pivot and, with 0 and "", the colour and the text.
    let cleared = edited(
        r#"
        const door = app.activeSprite.slice(0);
        door.center = null;
        door.pivot = undefined;
        door.color = 0;
        door.data = "";
        if (door.color !== pixelColor.rgba(0, 0, 255, 255)) throw new Error("default colour");
        "#,
        &start,
    );
    let door = &cleared.slices()[0];
    let key = door.key_at(0).unwrap();
    assert_eq!((key.center(), key.pivot()), (None, None));
    assert_eq!(key.bounds(), SliceBounds::new(1, 2, 8, 6));
    assert_eq!(door.color(), None);
    assert_eq!(door.user_data().text, None);
}

#[test]
fn script_slices_refuse_bad_values() {
    let start = sprite();
    for (source, message) in [
        (
            "app.activeSprite.slice(0).bounds = {x: 0, y: 0, width: 0, height: 4};",
            "slice bounds need a width and height of at least 1",
        ),
        (
            "app.activeSprite.slice(0).bounds = {x: 0, y: 0, width: 3, height: -1};",
            "slice bounds need a width and height of at least 1",
        ),
        (
            "app.activeSprite.slice(0).bounds = null;",
            "slice bounds cannot be null",
        ),
        (
            "app.activeSprite.slice(0).bounds = 5;",
            "expected an object with x, y, width and height",
        ),
        (
            "app.activeSprite.slice(0).bounds = {x: 0, y: 0, width: 3};",
            "the height field is missing",
        ),
        (
            "app.activeSprite.slice(0).center = {x: 0, y: 0, width: -1, height: 1};",
            "a slice center cannot have a negative size",
        ),
        (
            "app.activeSprite.slice(0).pivot = 3;",
            "expected an object with x and y",
        ),
        (
            "app.activeSprite.slice(0).pivot = {y: 1};",
            "the x field is missing",
        ),
        (
            "app.activeSprite.addSlice('a', 0, 0, 3, 0);",
            "slice bounds need a width and height of at least 1",
        ),
        ("app.activeSprite.removeSlice(-1);", "invalid slice index"),
    ] {
        let error = failure(source, &start);
        assert!(error.contains(message), "{source}: {error}");
    }
    let error = failure("app.activeSprite.removeSlice(5);", &start);
    assert!(!error.is_empty());
}

#[test]
fn script_slices_are_added_and_removed() {
    let start = sprite();
    let result = edited(
        r#"
        const s = app.activeSprite;
        const added = s.addSlice("hud", 2, 3, 4, 5);
        if (s.sliceCount !== 3 || added.name !== "hud") throw new Error("added");
        if (s.slice(2).bounds.width !== 4) throw new Error("listed");
        const sign = s.slice(1);
        s.removeSlice(0);
        // Objects name slices by index, so later ones move up.
        if (sign.name !== "hud" || s.slice(0).name !== "sign") throw new Error("shifted");
        let error = "";
        try { added.name; } catch (e) { error = e.message; }
        if (!error.includes("the slice no longer exists")) throw new Error("stale: " + error);
        error = "";
        try { added.name = "x"; } catch (e) { error = e.message; }
        if (!error.includes("the slice no longer exists")) throw new Error("stale set: " + error);
        "#,
        &start,
    );
    let names: Vec<&str> = result.slices().iter().map(Slice::name).collect();
    assert_eq!(names, ["sign", "hud"]);
    let hud = result.slices()[1].keys();
    assert_eq!(hud.len(), 1);
    assert_eq!(hud[0].frame(), 0);
    assert_eq!(hud[0].bounds(), SliceBounds::new(2, 3, 4, 5));
    assert_eq!(result.slices()[1].color(), None);
}

fn env_run(source: &str, start: &Sprite) -> (Env, Result<Option<Sprite>, String>) {
    let input = Input {
        source: b"",
        headless: false,
        ..input("", start)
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

#[test]
fn script_transaction_is_one_undo_step() {
    let start = sprite();
    // Every edit in a transaction lands in the run's one step.
    let (mut env, result) = env_run(
        r#"
        app.transaction(() => {
            const s = app.activeSprite;
            s.addSlice("hud", 0, 0, 2, 2);
            s.slice(0).name = "gate";
            s.layer(0).name = "base";
        });
        "#,
        &start,
    );
    let result = result.unwrap().unwrap();
    assert_eq!(result.slices().len(), 3);
    assert_eq!(result.slices()[0].name(), "gate");
    assert_eq!(result.layers()[0].name(), "base");
    let steps = env.take_steps();
    assert!(steps.earlier.is_empty(), "one step");
    // An error inside rolls back every slice edit, and the script goes on.
    let (_, result) = env_run(
        r#"
        try {
            app.transaction(() => {
                const s = app.activeSprite;
                s.addSlice("hud", 0, 0, 2, 2);
                s.slice(0).bounds = {x: 9, y: 9, width: 1, height: 1};
                s.removeSlice(1);
                throw new Error("abort");
            });
        } catch (e) {}
        app.activeSprite.slice(1).name = "after";
        "#,
        &start,
    );
    let result = result.unwrap().unwrap();
    let names: Vec<&str> = result.slices().iter().map(Slice::name).collect();
    assert_eq!(names, ["door", "after"]);
    assert_eq!(
        result.slices()[0].key_at(0).unwrap().bounds(),
        SliceBounds::new(1, 2, 8, 6)
    );
}
