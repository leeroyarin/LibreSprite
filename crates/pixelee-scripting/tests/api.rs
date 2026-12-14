// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{Cel, CelData, Depth, Image, Layer, PaletteEntry, Sprite};
use pixelee_scripting::{EventArg, Input, run, run_with_events};
use std::collections::BTreeMap;

fn base_rgba_sprite(w: u16, h: u16) -> Sprite {
    let image = Image::blank(w, h, Depth::Rgba, 0).unwrap();
    Sprite::from_image(image).unwrap()
}

fn input_for<'a>(
    source: &'a [u8],
    sprite: Option<&'a Sprite>,
    filename: &'a str,
    storage: BTreeMap<String, String>,
) -> Input<'a> {
    Input {
        source,
        sprite,
        filename,
        layer: None,
        frame: 0,
        version: "0.1.0-test",
        headless: true,
        storage,
    }
}

#[test]
fn globals_constructors_and_colormode_freeze() {
    let sprite = base_rgba_sprite(4, 3);
    let result = run(input_for(
        br#"
        if (!Object.isFrozen(ColorMode)) throw new Error("ColorMode not frozen");
        if (ColorMode.RGB !== 0 || ColorMode.GRAYSCALE !== 1 || ColorMode.INDEXED !== 2 || ColorMode.BITMAP !== 3) {
            throw new Error("unexpected ColorMode constants");
        }
        ColorMode.RGB = 99;
        if (ColorMode.RGB !== 0) throw new Error("ColorMode mutated");

        if (app.version !== "0.1.0-test" || !app.isHeadless || !app.platform) {
            throw new Error("unexpected app metadata");
        }
        if (app.redraw() !== undefined || app.open("") !== null) {
            throw new Error("unexpected redraw/open");
        }

        const app2 = new App();
        const spr2 = new Sprite();
        const pc2 = new PixelColor();
        const sel2 = new Selection();
        const cmd2 = new Command();
        if (app2.activeSprite.width !== 4 || spr2.height !== 3) {
            throw new Error("constructed proxies mismatch");
        }
        if (pc2.rgbaR(pc2.rgba(12, 34, 56)) !== 12 || sel2.bounds !== null || cmd2.info("NewLayer").name !== "NewLayer") {
            throw new Error("constructed helpers failed");
        }
        if (sprite.width !== 4 || app.pixelColor.rgba(1, 2, 3, 4) !== pixelColor.rgba(1, 2, 3, 4)) {
            throw new Error("global aliases mismatch");
        }
        if (app.activeDocument.sprite.width !== 4) {
            throw new Error("activeDocument.sprite mismatch");
        }

        for (const bad of [
            () => new Document(),
            () => new Layer(),
            () => new Cel(),
            () => new Frame(),
            () => new Image(),
            () => new Palette(),
        ]) {
            let threw = false;
            try { bad(); } catch (_) { threw = true; }
            if (!threw) throw new Error("non-constructible constructor succeeded");
        }

        if (!app.activeDocument.close()) throw new Error("close returned false");
        if (app.activeDocument !== null || app.activeSprite !== null) {
            throw new Error("close did not clear active document/sprite");
        }
        let spriteThrew = false;
        try { void sprite.width; } catch (_) { spriteThrew = true; }
        if (!spriteThrew) throw new Error("sprite proxy did not throw after close");
        "#,
        Some(&sprite),
        "test.js",
        BTreeMap::new(),
    ))
    .unwrap();
    assert!(result.is_none());
}

#[test]
fn pixel_color_rgba_and_graya_defaults_and_channels() {
    let sprite = base_rgba_sprite(1, 1);
    run(input_for(
        br#"
        const c1 = pixelColor.rgba(10, 20, 30);
        if (pixelColor.rgbaR(c1) !== 10 || pixelColor.rgbaG(c1) !== 20 || pixelColor.rgbaB(c1) !== 30 || pixelColor.rgbaA(c1) !== 255) {
            throw new Error("rgba default alpha failed");
        }
        const c2 = app.pixelColor.rgba(1, 2, 3, 64);
        if (app.pixelColor.rgbaA(c2) !== 64) throw new Error("rgba explicit alpha failed");

        const g1 = pixelColor.graya(128);
        if (pixelColor.grayaV(g1) !== 128 || pixelColor.grayaA(g1) !== 255) {
            throw new Error("graya default alpha failed");
        }
        const g2 = pixelColor.graya(42, 77);
        if (pixelColor.grayaV(g2) !== 42 || pixelColor.grayaA(g2) !== 77) {
            throw new Error("graya explicit alpha failed");
        }
        "#,
        Some(&sprite),
        "color.js",
        BTreeMap::new(),
    ))
    .unwrap();
}

#[test]
fn sprite_layer_cel_image_and_palette_mutations() {
    let mut sprite = base_rgba_sprite(4, 4);
    sprite.set_palette(
        0,
        vec![
            PaletteEntry {
                color: [0, 0, 0, 255],
                name: None,
            },
            PaletteEntry {
                color: [255, 0, 0, 255],
                name: None,
            },
        ],
    );
    let edited = run(input_for(
        br#"
        sprite.width = 6;
        sprite.height = 5;
        if (sprite.width !== 6 || sprite.height !== 5) throw new Error("width/height setter failed");
        sprite.resize(4, 4);
        if (sprite.width !== 4 || sprite.height !== 4) throw new Error("resize failed");
        if (sprite.filename !== "dir/edit.js" || sprite.colorMode !== ColorMode.RGB) throw new Error("metadata failed");

        if (sprite.layer(-1) !== null || sprite.layer(99) !== null) throw new Error("bad layer bounds");
        const layer = sprite.layer(0);
        layer.name = "Base";
        layer.isVisible = false;
        layer.isEditable = false;
        layer.opacity = 180;
        if (layer.name !== "Base" || layer.isVisible !== false || layer.isEditable !== false || layer.opacity !== 180) {
            throw new Error("layer setters failed");
        }
        if (!layer.isImage || layer.isBackground || !layer.isTransparent || !layer.isMovable || layer.isContinuous || layer.blendMode !== "normal" || layer.celCount !== 1) {
            throw new Error("layer properties mismatch");
        }

        const cel = layer.cel(0);
        cel.x = -2;
        cel.y = 3;
        cel.zIndex = 5;
        cel.opacity = 200;
        if (cel.x !== -2 || cel.y !== 3 || cel.zIndex !== 5 || cel.opacity !== 200 || cel.frame !== 0) {
            throw new Error("cel setters failed");
        }
        cel.setPosition(1, -1);
        if (cel.x !== 1 || cel.y !== -1) throw new Error("setPosition failed");

        const img = cel.image;
        img.clear(pixelColor.rgba(5, 6, 7, 255));
        img.putPixel(2, 1, pixelColor.rgba(99, 88, 77, 255));
        if (img.getPixel(2, 1) !== pixelColor.rgba(99, 88, 77, 255)) throw new Error("clear/putPixel mismatch");
        const raw = img.getImageData();
        if (raw.length !== img.stride * img.height) throw new Error("getImageData length mismatch");
        raw[0] = 250;
        img.putImageData(raw);
        if (pixelColor.rgbaR(img.getPixel(0, 0)) !== 250) throw new Error("putImageData failed");
        const pngUrl = img.getPNGData();
        if (!pngUrl.startsWith("data:image/png;base64,iVBORw0KGgo")) {
            throw new Error("unexpected PNG data URL: " + pngUrl.slice(0, 40));
        }

        const pal = sprite.palette;
        if (pal.length !== 2 || pal.get(1) !== pixelColor.rgba(255, 0, 0, 255)) throw new Error("palette read failed");
        pal.length = 4;
        pal.set(2, 10, 20, 30);
        pal.set(3, 40, 50, 60, 128);
        if (pal.length !== 4 || pal.get(2) !== pixelColor.rgba(10, 20, 30, 255) || pal.get(3) !== pixelColor.rgba(40, 50, 60, 128)) {
            throw new Error("palette write failed");
        }
        pal.set(99, 1, 2, 3); // no-op out of bounds
        let palThrew = false;
        try { pal.get(99); } catch (_) { palThrew = true; }
        if (!palThrew) throw new Error("palette out of bounds get did not throw");

        for (const ioOp of [() => sprite.save(), () => sprite.saveAs("x.ase", true), () => sprite.loadPalette("p.gpl")]) {
            let ioThrew = false;
            try { ioOp(); } catch (_) { ioThrew = true; }
            if (!ioThrew) throw new Error("file host method silently succeeded");
        }

        sprite.crop(1, 0, 2, 2);
        if (sprite.width !== 2 || sprite.height !== 2 || cel.x !== 0 || cel.y !== -1) {
            throw new Error("crop mismatch");
        }
        "#,
        Some(&sprite),
        "dir/edit.js",
        BTreeMap::new(),
    ))
    .unwrap()
    .unwrap();

    assert_eq!(edited.width, 2);
    assert_eq!(edited.height, 2);
    assert_eq!(edited.layers()[0].name(), "Base");
    assert_eq!(edited.palette(0).len(), 4);
    assert_eq!(edited.palette(0)[3].color, [40, 50, 60, 128]);
    let cel = edited.cel(0, edited.layers()[0].id()).unwrap();
    assert_eq!((cel.x, cel.y, cel.z, cel.opacity), (0, -1, 5, 200));
}

#[test]
fn frame_tag_and_command_apis() {
    let edited = run(input_for(
        br#"
        if (command.NewFile({ width: 4, height: 3, colorMode: "rgb" }) !== 1) throw new Error("NewFile failed");
        if (sprite.width !== 4 || sprite.height !== 3) throw new Error("NewFile dimensions mismatch");

        const f1 = sprite.addFrame(150);
        if (f1.frameNumber !== 1 || f1.duration !== 150 || sprite.totalFrames !== 2) throw new Error("addFrame failed");
        f1.duration = 250;
        if (sprite.frame(1).duration !== 250) throw new Error("duration setter failed");

        const tag = sprite.addTag("Walk", 0, 1, "pingpong_reverse", 3, pixelColor.rgba(10, 20, 30));
        if (sprite.tagCount !== 1 || tag.name !== "Walk" || tag.fromFrame !== 0 || tag.toFrame !== 1 || tag.aniDir !== "pingpong_reverse" || tag.repeat !== 3) {
            throw new Error("addTag failed");
        }

        if (command.info("UnknownCmd") !== null) throw new Error("unknown command info should be null");
        const nlInfo = command.info("NewLayer");
        if (!nlInfo || nlInfo.name !== "NewLayer" || nlInfo.params.length < 2) throw new Error("NewLayer info mismatch");

        // Chained persistent params stay on instance across parameterless calls, while object arg clears after call.
        const c = new Command();
        c.setParameter("name", "Overlay").NewLayer();
        if (sprite.layerCount !== 2 || sprite.layer(1).name !== "Overlay") throw new Error("persistent NewLayer failed");
        c.clearParameters();
        c.NewLayer({ name: "Temp" });
        if (sprite.layerCount !== 3 || sprite.layer(2).name !== "Temp") throw new Error("transient NewLayer failed");
        c.NewLayer();
        if (sprite.layer(3).name !== "Layer 2") throw new Error("auto-named NewLayer mismatch: " + sprite.layer(3).name);

        if (command.DuplicateLayer() !== 1 || sprite.layerCount !== 5) throw new Error("DuplicateLayer failed");
        if (command.RemoveLayer() !== 1 || sprite.layerCount !== 4) throw new Error("RemoveLayer failed");

        if (command.NewFrame({ content: "empty" }) !== 1 || sprite.totalFrames !== 3 || app.activeFrameNumber !== 1) {
            throw new Error("NewFrame failed");
        }
        if (app.activeImage !== null) throw new Error("empty frame should have null activeImage");
        command.GotoLastFrame();
        if (app.activeFrameNumber !== 2) throw new Error("GotoLastFrame failed");
        command.GotoPreviousFrame();
        if (app.activeFrameNumber !== 1) throw new Error("GotoPreviousFrame failed");
        command.GotoNextFrame();
        if (app.activeFrameNumber !== 2) throw new Error("GotoNextFrame failed");
        command.GotoFirstFrame();
        if (app.activeFrameNumber !== 0) throw new Error("GotoFirstFrame failed");
        command.GotoFrame({ frame: 1 });
        if (app.activeFrameNumber !== 1) throw new Error("GotoFrame failed");
        if (command.RemoveFrame() !== 1 || sprite.totalFrames !== 2) throw new Error("RemoveFrame failed");
        command.GotoFirstFrame();
        if (app.activeImage !== null) throw new Error("new empty layer should have null activeImage");
        sprite.layer(app.activeLayerNumber).createCel(0);
        app.activeImage.putPixel(0, 0, pixelColor.rgba(255, 0, 0, 255));
        if (command.ChangePixelFormat({ format: "grayscale" }) !== 1 || sprite.colorMode !== ColorMode.GRAYSCALE) {
            throw new Error("ChangePixelFormat grayscale failed");
        }
        if (command.ChangePixelFormat({ format: "indexed" }) !== 1 || sprite.colorMode !== ColorMode.INDEXED) {
            throw new Error("ChangePixelFormat indexed failed");
        }
        if (command.ChangePixelFormat({ format: "indexed", dithering: "ordered" }) !== 0) {
            throw new Error("indexed->indexed ordered should be disabled");
        }
        if (command.GotoFrame({ frame: 99 }) !== 0 || command.RemoveFrame() !== 1 || command.RemoveFrame() !== 0) {
            throw new Error("frame command boundary check failed");
        }
        sprite.removeTag(0);
        if (sprite.tagCount !== 0) throw new Error("removeTag failed");
        "#,
        None,
        "commands.js",
        BTreeMap::new(),
    ))
    .unwrap()
    .unwrap();

    assert_eq!(edited.depth, Depth::Indexed);
    assert_eq!(edited.frames().len(), 1);
    assert_eq!(edited.layers().len(), 4);
    assert_eq!(edited.tags().len(), 0);
}

#[test]
fn selection_storage_and_event_handler_apis() {
    let sprite = base_rgba_sprite(5, 4);
    let mut seed = BTreeMap::new();
    seed.insert("cliKey".into(), "42".into());
    seed.insert("b64".into(), "SGVsbG8h".into());

    let edited = run_with_events(
        input_for(
            br#"
            const sel = sprite.selection;
            sel.select(1, 2, 3, 2);
            if (!sel.bounds || sel.bounds.x !== 1 || sel.bounds.y !== 2 || sel.bounds.width !== 3 || sel.bounds.height !== 2) {
                throw new Error("selection.select bounds mismatch");
            }
            if (!sel.contains(1, 2) || sel.contains(0, 0)) throw new Error("selection.contains failed");
            sel.deselect();
            if (sel.bounds !== null) throw new Error("deselect did not hide selection");
            sel.reselect();
            if (!sel.bounds || sel.bounds.width !== 3) throw new Error("reselect failed");
            sel.selectAll();
            if (sel.bounds.width !== 5 || sel.bounds.height !== 4) throw new Error("selectAll failed");
            sel.select(0, 0, 2, 4);
            sel.invert();
            if (!sel.bounds || sel.bounds.x !== 2 || sel.bounds.width !== 3) throw new Error("invert failed");

            if (storage.get("missing") !== null) throw new Error("absent storage must be null");
            if (storage.get("cliKey") !== "42" || storage.get("cliKey", "tool.js") !== "42") {
                throw new Error("CLI storage seeding/domain normalization failed");
            }
            storage.set({ n: 7, ok: true }, "cfg");
            if (storage.get("cfg").n !== 7 || storage.get("cfg").ok !== true) throw new Error("storage object failed");
            storage.set("secret", "k", "other.js");
            if (storage.get("k", "other.js") !== "secret" || storage.get("k") !== null) throw new Error("domain isolation failed");
            storage.unload("k", "other.js");
            if (storage.get("k", "other.js") !== null) throw new Error("unload failed");
            if (!storage.decodeBase64("b64") || storage.get("b64") !== "Hello!") throw new Error("decodeBase64 failed");
            if (storage.decodeBase64("missing")) throw new Error("decodeBase64 on missing key returned true");

            function onEvent(name, a, b) {
                if (name === "init") {
                    app.activeImage.putPixel(0, 0, pixelColor.rgba(10, 20, 30, 255));
                } else if (name === "ping") {
                    app.activeImage.putPixel(a, b, pixelColor.rgba(99, 100, 101, 255));
                }
            }
            // ifEmpty=true does not overwrite when onEvent is already present after eval,
            // while explicit setEventHandler before epilogue would win.
            "#,
            Some(&sprite),
            "C:\\scripts\\tool.js",
            seed,
        ),
        &[&[EventArg::Str("ping"), EventArg::Num(2.0), EventArg::Num(3.0)]],
    )
    .unwrap()
    .unwrap();

    let img = edited.image(0, edited.layers()[0].id()).unwrap();
    assert_eq!(img.pixel(0, 0), Some([10, 20, 30, 255].as_slice()));
    assert_eq!(img.pixel(2, 3), Some([99, 100, 101, 255].as_slice()));
    assert_eq!(
        edited.selection().active().and_then(|m| m.bounds()),
        Some(pixelee_core::Rect {
            x: 2,
            y: 0,
            w: 3,
            h: 4
        })
    );
}

#[test]
fn explicit_set_event_handler_wins_over_on_event_and_errors_roll_back() {
    let sprite = base_rgba_sprite(2, 2);
    let edited = run(input_for(
        br#"
        function onEvent(name) {
            app.activeImage.putPixel(0, 0, pixelColor.rgba(255, 0, 0, 255));
        }
        setEventHandler((name) => {
            if (name === "init") {
                app.activeImage.putPixel(1, 1, pixelColor.rgba(0, 255, 0, 255));
            }
        });
        "#,
        Some(&sprite),
        "events.js",
        BTreeMap::new(),
    ))
    .unwrap()
    .unwrap();

    let img = edited.image(0, edited.layers()[0].id()).unwrap();
    assert_eq!(img.pixel(0, 0), Some([0, 0, 0, 0].as_slice()));
    assert_eq!(img.pixel(1, 1), Some([0, 255, 0, 255].as_slice()));

    let err = run(input_for(
        br#"
        function onEvent(name) {
            app.activeImage.putPixel(0, 0, pixelColor.rgba(255, 0, 0, 255));
            throw new Error("init failed");
        }
        "#,
        Some(&sprite),
        "events_fail.js",
        BTreeMap::new(),
    ))
    .unwrap_err();
    assert!(err.to_string().contains("init failed"));
}

#[test]
fn nested_transactions_critical_and_rollback() {
    let sprite = base_rgba_sprite(3, 1);
    let edited = run(input_for(
        br#"
        app.critical(() => {
            app.transaction(() => {
                app.activeImage.putPixel(0, 0, pixelColor.rgba(10, 0, 0, 255));
                try {
                    app.transaction(() => {
                        app.activeImage.putPixel(1, 0, pixelColor.rgba(20, 0, 0, 255));
                        throw new Error("inner abort");
                    });
                } catch (_) {}
                app.activeImage.putPixel(2, 0, pixelColor.rgba(30, 0, 0, 255));
            });
        });
        "#,
        Some(&sprite),
        "tx.js",
        BTreeMap::new(),
    ))
    .unwrap()
    .unwrap();

    let img = edited.image(0, edited.layers()[0].id()).unwrap();
    assert_eq!(img.pixel(0, 0), Some([10, 0, 0, 255].as_slice()));
    assert_eq!(img.pixel(1, 0), Some([0, 0, 0, 0].as_slice()));
    assert_eq!(img.pixel(2, 0), Some([30, 0, 0, 255].as_slice()));

    // An async transaction stays open until its promise settles: it
    // commits on success and rolls back on rejection.
    let edited = run(input_for(
        br#"
        (async () => {
            await app.transaction(async () => {
                app.activeImage.putPixel(0, 0, pixelColor.rgba(40, 0, 0, 255));
                await app.yield();
                app.activeImage.putPixel(1, 0, pixelColor.rgba(50, 0, 0, 255));
            });
            await app.transaction(async () => {
                app.activeImage.putPixel(2, 0, pixelColor.rgba(60, 0, 0, 255));
                await app.yield();
                throw new Error("late abort");
            }).catch(() => {});
        })();
        "#,
        Some(&sprite),
        "async_tx.js",
        BTreeMap::new(),
    ))
    .unwrap()
    .unwrap();
    let img = edited.image(0, edited.layers()[0].id()).unwrap();
    assert_eq!(img.pixel(0, 0), Some([40, 0, 0, 255].as_slice()));
    assert_eq!(img.pixel(1, 0), Some([50, 0, 0, 255].as_slice()));
    assert_eq!(img.pixel(2, 0), Some([0, 0, 0, 0].as_slice()));

    // A rejected async transaction the script returns fails the run.
    let err = run(input_for(
        br#"app.transaction(async () => { await app.yield(); throw new Error("async abort"); });"#,
        Some(&sprite),
        "async_tx.js",
        BTreeMap::new(),
    ))
    .unwrap_err();
    assert!(err.to_string().contains("async abort"));
}

#[test]
fn reference_scripts_random_white_to_alpha_and_outline() {
    let random_src = include_bytes!("../../../data/scripts/Random.js");
    let wta_src = include_bytes!("../../../data/scripts/white_to_alpha.js");
    let outline_src = include_bytes!("../../../data/scripts/examples/outline.js");

    let mut sprite = base_rgba_sprite(4, 4);
    let random_out = run(input_for(
        random_src,
        Some(&sprite),
        "Random.js",
        BTreeMap::new(),
    ))
    .unwrap()
    .unwrap();
    let r_img = random_out.image(0, random_out.layers()[0].id()).unwrap();
    for y in 0..4 {
        for x in 0..4 {
            let p = r_img.pixel(x, y).unwrap();
            assert_eq!(p[0], p[1]);
            assert_eq!(p[1], p[2]);
            assert_eq!(p[3], 255);
        }
    }

    let mut wta_img = Image::blank(2, 1, Depth::Rgba, 0).unwrap();
    wta_img.set_pixel(0, 0, &[255, 255, 255, 255]);
    wta_img.set_pixel(1, 0, &[0, 0, 0, 255]);
    sprite
        .set_cel(0, sprite.layers()[0].id(), Cel::image(wta_img))
        .unwrap();
    let wta_out = run(input_for(
        wta_src,
        Some(&sprite),
        "white_to_alpha.js",
        BTreeMap::new(),
    ))
    .unwrap()
    .unwrap();
    let w_img = wta_out.image(0, wta_out.layers()[0].id()).unwrap();
    assert_eq!(w_img.pixel(0, 0), Some([255, 255, 255, 0].as_slice()));
    assert_eq!(w_img.pixel(1, 0), Some([0, 0, 0, 255].as_slice()));

    // outline.js on 2-frame RGBA sprite
    let mut o_rgba = base_rgba_sprite(3, 3);
    o_rgba.append_frame(100).unwrap();
    let mut f0 = Image::blank(3, 3, Depth::Rgba, 0).unwrap();
    f0.set_pixel(1, 1, &[255, 0, 0, 255]);
    o_rgba
        .set_cel(0, o_rgba.layers()[0].id(), Cel::image(f0))
        .unwrap();
    let mut f1 = Image::blank(3, 3, Depth::Rgba, 0).unwrap();
    f1.set_pixel(0, 0, &[255, 0, 0, 255]);
    o_rgba
        .set_cel(1, o_rgba.layers()[0].id(), Cel::image(f1))
        .unwrap();
    let outlined_rgba = run(input_for(
        outline_src,
        Some(&o_rgba),
        "outline.js",
        BTreeMap::new(),
    ))
    .unwrap()
    .unwrap();
    assert_eq!(outlined_rgba.layers().len(), 2);
    assert_eq!(outlined_rgba.layers()[1].name(), "Layer 1 outline");
    let out_layer = outlined_rgba.layers()[1].id();
    let out_f0 = outlined_rgba.image(0, out_layer).unwrap();
    assert_eq!(out_f0.pixel(1, 0), Some([0, 0, 0, 255].as_slice()));
    assert_eq!(out_f0.pixel(1, 1), Some([0, 0, 0, 0].as_slice()));
    assert_eq!(out_f0.pixel(0, 0), Some([0, 0, 0, 0].as_slice()));
    let out_f1 = outlined_rgba.image(1, out_layer).unwrap();
    assert_eq!(out_f1.pixel(1, 0), Some([0, 0, 0, 255].as_slice()));
    assert_eq!(out_f1.pixel(0, 1), Some([0, 0, 0, 255].as_slice()));

    // outline.js on Indexed sprite
    let mut o_idx = Sprite::empty(3, 3, Depth::Indexed).unwrap();
    let src_layer = o_idx.add_layer(Layer::image("Sprite"), 0).unwrap();
    o_idx.append_frame(100).unwrap();
    o_idx.set_palette(
        0,
        vec![
            PaletteEntry {
                color: [0, 0, 0, 0],
                name: None,
            },
            PaletteEntry {
                color: [200, 50, 50, 255],
                name: None,
            },
            PaletteEntry {
                color: [0, 0, 0, 255],
                name: None,
            },
        ],
    );
    let mut idx_img = Image::blank(3, 3, Depth::Indexed, 0).unwrap();
    idx_img.set_pixel(1, 1, &[1]);
    o_idx.set_cel(0, src_layer, Cel::image(idx_img)).unwrap();
    let outlined_idx = run(input_for(
        outline_src,
        Some(&o_idx),
        "outline.js",
        BTreeMap::new(),
    ))
    .unwrap()
    .unwrap();
    assert_eq!(outlined_idx.layers()[1].name(), "Sprite outline");
    let idx_out = outlined_idx
        .image(0, outlined_idx.layers()[1].id())
        .unwrap();
    assert_eq!(idx_out.pixel(0, 1), Some([2].as_slice()));
    assert_eq!(idx_out.pixel(1, 1), Some([0].as_slice()));
}

#[test]
fn new_file_creates_initial_cel_and_supports_color_mode_and_background_options() {
    let edited = run(input_for(
        br#"
        if (command.NewFile({ width: 3, height: 2, "color-mode": "rgb" }) !== 1) {
            throw new Error("NewFile rgb failed");
        }
        if (app.activeImage === null || sprite.layer(0).cel(0) === null) {
            throw new Error("NewFile did not create initial cel");
        }
        app.activeImage.putPixel(1, 1, pixelColor.rgba(7, 8, 9, 255));
        if (sprite.layer(0).cel(0).image.getPixel(1, 1) !== pixelColor.rgba(7, 8, 9, 255)) {
            throw new Error("initial cel read-after-write failed");
        }

        if (command.NewFile({ width: 0, height: 2 }) !== 0 ||
            command.NewFile({ width: -5, height: 2 }) !== 0 ||
            command.NewFile({ width: "bad", height: 2 }) !== 0 ||
            command.NewFile({ width: 70000, height: 2 }) !== 0 ||
            command.NewFile({ width: 2, height: -1 }) !== 0 ||
            command.NewFile({ width: 2, height: 2, "color-mode": "cmyk" }) !== 0 ||
            command.NewFile({ width: 2, height: 2, background: "checker" }) !== 0) {
            throw new Error("invalid NewFile should return 0");
        }
        if (sprite.width !== 3 || sprite.height !== 2) {
            throw new Error("failed NewFile mutated active sprite");
        }
        if (command.NewLayer({ name: undefined }) !== 1 || sprite.layer(1).name !== "Layer 2") {
            throw new Error("undefined NewLayer name should fall back to generated name");
        }
        if (command.ChangePixelFormat({ format: "GRAY" }) !== 1 || sprite.colorMode !== ColorMode.GRAYSCALE) {
            throw new Error("case-insensitive ChangePixelFormat failed");
        }
        if (command.ChangePixelFormat({ format: "RGB" }) !== 1 || sprite.colorMode !== ColorMode.RGB) {
            throw new Error("case-insensitive ChangePixelFormat RGB failed");
        }

        if (command.NewFile({ width: 2, height: 2, "color-mode": "grayscale", background: "white" }) !== 1) {
            throw new Error("NewFile grayscale white failed");
        }
        const grayLayer = sprite.layer(0);
        if (sprite.colorMode !== ColorMode.GRAYSCALE || !grayLayer.isBackground || grayLayer.isTransparent || grayLayer.isMovable) {
            throw new Error("grayscale background flags mismatch");
        }
        if (app.activeImage.getPixel(0, 0) !== pixelColor.graya(255, 255)) {
            throw new Error("grayscale white fill mismatch");
        }

        if (command.NewFile({ width: 2, height: 2, "color-mode": "indexed", background: "black" }) !== 1) {
            throw new Error("NewFile indexed black failed");
        }
        if (sprite.colorMode !== ColorMode.INDEXED || !sprite.layer(0).isBackground || app.activeImage.getPixel(1, 1) !== 1) {
            throw new Error("indexed black background mismatch");
        }
        "#,
        None,
        "newfile.js",
        BTreeMap::new(),
    ))
    .unwrap()
    .unwrap();

    assert_eq!(edited.depth, Depth::Indexed);
    assert!(edited.layers()[0].background());
}

#[test]
fn group_layers_linked_cels_and_edge_cases() {
    let mut sprite = Sprite::empty(3, 2, Depth::Indexed).unwrap();
    let group_id = sprite.add_layer(Layer::group("Group"), 0).unwrap();
    let child_id = sprite.add_layer(Layer::image("Child"), 1).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.set_palette(
        0,
        vec![
            PaletteEntry {
                color: [0, 0, 0, 0],
                name: None,
            },
            PaletteEntry {
                color: [12, 34, 56, 255],
                name: None,
            },
        ],
    );
    let mut img = Image::blank(3, 2, Depth::Indexed, 0).unwrap();
    img.set_pixel(0, 0, &[1]);
    sprite.set_cel(0, child_id, Cel::image(img)).unwrap();
    let mut link = Cel::image(Image::blank(1, 1, Depth::Indexed, 0).unwrap());
    link.data = CelData::Link(0);
    sprite.set_cel(1, child_id, link).unwrap();

    let mut input = input_for(
        br#"
        const grp = sprite.layer(0);
        if (grp.isImage || grp.celCount !== 0 || grp.cel(0) !== null) {
            throw new Error("group layer properties mismatch");
        }
        let groupCreateThrew = false;
        try { grp.createCel(0); } catch (_) { groupCreateThrew = true; }
        if (!groupCreateThrew) throw new Error("createCel on group succeeded");

        const child = sprite.layer(1);
        if (child.celCount !== 2) throw new Error("expected 2 cels on child");
        const linked = child.cel(1);
        if (!linked || !linked.image || linked.image.getPixel(0, 0) !== 1) {
            throw new Error("linked cel image read failed");
        }
        linked.image.putPixel(2, 1, 1);
        if (child.cel(0).image.getPixel(2, 1) !== 1) {
            throw new Error("linked cel edit did not update source");
        }
        const pngUrl = linked.image.getPNGData();
        if (!pngUrl.startsWith("data:image/png;base64,iVBORw0KGgo")) {
            throw new Error("indexed PNG data URL invalid");
        }
        storage.set(pngUrl.slice("data:image/png;base64,".length), "png");
        if (!storage.decodeBase64("png")) throw new Error("base64 decode failed");

        // Boundary / error guards
        let dupCelThrew = false;
        try { child.createCel(0); } catch (_) { dupCelThrew = true; }
        if (!dupCelThrew) throw new Error("duplicate createCel succeeded");

        let badPalThrew = false;
        try { sprite.palette.length = -1; } catch (_) { badPalThrew = true; }
        if (!badPalThrew) throw new Error("negative palette length succeeded");

        let badDirThrew = false;
        try { sprite.addTag("Bad", 0, 0, "sideways"); } catch (_) { badDirThrew = true; }
        if (!badDirThrew) throw new Error("invalid tag direction succeeded");

        sprite.selection.select(0, 0, 0, 2);
        if (sprite.selection.bounds !== null) throw new Error("zero-width select should clear selection");

        storage.set("SGVsbG8td29ybGQ", "urlsafe");
        if (!storage.decodeBase64("urlsafe") || storage.get("urlsafe") !== "Hello-world") {
            throw new Error("unpadded/urlsafe base64 failed");
        }
        storage.set("%%%", "badb64");
        if (storage.decodeBase64("badb64")) throw new Error("invalid base64 should return false");
        for (const badPad of ["====", "AA===", "AA=", "AA==AA=="]) {
            storage.set(badPad, "badpad");
            if (storage.decodeBase64("badpad") || storage.get("badpad") !== badPad) {
                throw new Error("malformed padding should fail without mutating storage: " + badPad);
            }
        }
        storage.set(null, "nullval");
        if (storage.decodeBase64("nullval")) throw new Error("null base64 should return false");
        storage.set([1, "two", { nested: true }], "arr");
        if (storage.get("arr")[2].nested !== true) throw new Error("array/object storage failed");
        "#,
        Some(&sprite),
        "edges.js",
        BTreeMap::new(),
    );
    input.layer = Some(group_id);

    let edited = run(input).unwrap().unwrap();
    let src_img = edited.image(0, child_id).unwrap();
    assert_eq!(src_img.pixel(2, 1), Some([1].as_slice()));
}

#[test]
fn error_paths_limits_promises_and_structural_transaction_rollback() {
    let oversized = vec![b' '; 1024 * 1024 + 1];
    assert!(
        run(input_for(&oversized, None, "big.js", BTreeMap::new()))
            .unwrap_err()
            .to_string()
            .contains("size limit")
    );

    assert!(
        run(input_for(
            b"Promise.reject(new Error('rejected'));",
            None,
            "rej.js",
            BTreeMap::new(),
        ))
        .unwrap_err()
        .to_string()
        .contains("rejected")
    );

    assert!(
        run(input_for(
            b"new Promise(() => {});",
            None,
            "pending.js",
            BTreeMap::new(),
        ))
        .unwrap_err()
        .to_string()
        .contains("pending promise")
    );

    assert!(
        run(input_for(
            b"app.transaction(() => {});",
            None,
            "nosprite.js",
            BTreeMap::new(),
        ))
        .unwrap_err()
        .to_string()
        .contains("no active sprite")
    );

    let sprite = base_rgba_sprite(2, 2);
    assert!(
        run(input_for(
            br#"
            async function onEvent(name) {
                app.activeImage.putPixel(0, 0, 1);
                throw new Error("async event failed");
            }
            "#,
            Some(&sprite),
            "async_event.js",
            BTreeMap::new(),
        ))
        .unwrap_err()
        .to_string()
        .contains("async event failed")
    );
    let edited = run(input_for(
        br#"
        try {
            app.transaction(() => {
                command.NewLayer({ name: "RolledBack" });
                command.NewFrame();
                if (sprite.layerCount !== 2 || sprite.totalFrames !== 2 || app.activeLayerNumber !== 1 || app.activeFrameNumber !== 1) {
                    throw new Error("inner state unexpected");
                }
                throw new Error("abort structural");
            });
        } catch (e) {
            if (!String(e).includes("abort structural")) throw e;
        }
        if (sprite.layerCount !== 1 || sprite.totalFrames !== 1 || app.activeLayerNumber !== 0 || app.activeFrameNumber !== 0) {
            throw new Error("structural transaction rollback failed");
        }
        "#,
        Some(&sprite),
        "tx_struct.js",
        BTreeMap::new(),
    ))
    .unwrap()
    .unwrap();
    assert_eq!(edited.layers().len(), 1);
    assert_eq!(edited.frames().len(), 1);
}
