// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::smart_object::{NEW_CEL_REFUSED, PIXELS_REFUSED};
use pixelee_core::{Cel, Depth, Image, Layer, LayerId, SmartObject, Sprite};
use pixelee_scripting::{Input, run};
use std::collections::BTreeMap;

const GREEN: [u8; 4] = [0, 120, 0, 255];

/// A 4x4 sprite with two frames, a plain layer and a Smart Object named
/// "Obj" with a green cel in frame 0.
fn scene() -> (Sprite, LayerId, LayerId) {
    let mut sprite = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.append_frame(100).unwrap();
    let plain = sprite.add_layer(Layer::image("Plain"), 0).unwrap();
    let smart = sprite
        .add_layer(Layer::smart_object("Obj", SmartObject::new("obj.ase")), 0)
        .unwrap();
    let mut image = Image::blank(4, 4, Depth::Rgba, 0).unwrap();
    image.fill_pixel(&GREEN);
    sprite.set_cel(0, smart, Cel::image(image)).unwrap();
    (sprite, plain, smart)
}

/// Runs `body` with `obj` bound to the Smart Object layer and `expectRefused(message, call)`
/// checking that `call` throws `message`.
fn script(sprite: &Sprite, body: &str) -> Sprite {
    let source = format!(
        r#"
        let obj = null;
        for (let i = 0; i < sprite.layerCount; i++) {{
            if (sprite.layer(i).name === "Obj") obj = sprite.layer(i);
        }}
        if (obj === null) throw new Error("no Obj layer");
        function expectRefused(message, call) {{
            let error = null;
            try {{ call(); }} catch (e) {{ error = e; }}
            if (error === null) throw new Error("not refused: " + message);
            if (error.message !== message) throw new Error("wrong error: " + error.message);
        }}
        {body}
        "#
    );
    run(Input {
        source: source.as_bytes(),
        sprite: Some(sprite),
        filename: "lockout.js",
        layer: None,
        frame: 0,
        version: "0.1.0-test",
        headless: true,
        storage: BTreeMap::new(),
    })
    .unwrap()
    .unwrap()
}

#[test]
fn smart_object_script_image_mutations_report_correct_error() {
    let (sprite, _, smart) = scene();
    let body = format!(
        r#"
        const refused = {PIXELS_REFUSED:?};
        const image = obj.cel(0).image;
        const green = pixelColor.rgba(0, 120, 0, 255);
        // Reads stay allowed.
        if (image.getPixel(1, 1) !== green) throw new Error("getPixel mismatch");
        const raw = image.getImageData();
        if (raw.length !== image.stride * image.height) throw new Error("getImageData mismatch");
        if (!image.getPNGData().startsWith("data:image/png")) throw new Error("getPNGData mismatch");
        expectRefused(refused, () => image.putPixel(0, 0, pixelColor.rgba(255, 0, 0, 255)));
        expectRefused(refused, () => image.clear(pixelColor.rgba(255, 0, 0, 255)));
        raw[0] = 255;
        expectRefused(refused, () => image.putImageData(raw));
        if (image.getPixel(0, 0) !== green) throw new Error("pixels changed");
        "#
    );
    let edited = script(&sprite, &body);
    assert_eq!(edited.image(0, smart), sprite.image(0, smart));
}

#[test]
fn smart_object_script_cel_mutations_report_correct_error() {
    let (sprite, plain, smart) = scene();
    let body = format!(
        r#"
        const refused = {NEW_CEL_REFUSED:?};
        expectRefused(refused, () => obj.createCel(1));
        expectRefused(refused, () => obj.createCel(0));
        if (obj.cel(1) !== null) throw new Error("cel created");
        // Moving a cel and reading it stay allowed.
        const cel = obj.cel(0);
        cel.setPosition(1, 2);
        cel.x = cel.x + 1;
        cel.y = cel.y - 1;
        if (cel.x !== 2 || cel.y !== 1 || cel.frame !== 0) throw new Error("cel move failed");
        // The image and the frame are read-only.
        const image = cel.image;
        cel.image = obj.cel(0).image;
        cel.frame = 1;
        if (cel.frame !== 0 || cel.image.getPixel(0, 0) !== image.getPixel(0, 0)) {{
            throw new Error("read-only cel fields changed");
        }}
        // A plain layer still gets new cels.
        for (let i = 0; i < sprite.layerCount; i++) {{
            if (sprite.layer(i).name === "Plain") sprite.layer(i).createCel(1);
        }}
        "#
    );
    let edited = script(&sprite, &body);
    assert!(edited.cel(1, smart).is_none());
    assert!(edited.cel(1, plain).is_some());
    let cel = edited.cel(0, smart).unwrap();
    assert_eq!((cel.x, cel.y), (2, 1));
    assert_eq!(edited.image(0, smart), sprite.image(0, smart));
    assert!(edited.layer(smart).unwrap().is_smart_object());
}
