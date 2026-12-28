// SPDX-License-Identifier: GPL-2.0-only

//! The Smart Object script API (O13): layer properties and methods, with
//! sources from a fake edit host.

use pixelee_core::smart_object::{FrameTransform, SourceStamp, TimelineMapping, Transform};
use pixelee_core::{
    Cel, CelData, Depth, Image, Layer, LayerId, Rgba, SmartObject, Sprite, Tag, TagDirection,
};
use pixelee_scripting::{
    EditHost, Hooks, Input, LoadedSource, RangeRequest, SourceLink, run_with_hooks,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

const SOURCE: &str = "C:/art/source.aseprite";
const OTHER: &str = "C:/art/other.aseprite";
const HOST_FILE: &str = "C:/art/host.aseprite";
const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const WHITE: Rgba = [255, 255, 255, 255];
const STAMP: SourceStamp = SourceStamp {
    seconds: 1_700_000_000,
    nanos: 5,
    length: 99,
};
const FRESH: SourceStamp = SourceStamp {
    seconds: 1_800_000_000,
    nanos: 0,
    length: 120,
};
const NO_SOURCES: &str = "Smart Object sources need the Pixelee Studio host";
const MOVES_ONLY: &str = "invalid sprite: rotating or scaling a Smart Object needs its linked file";

/// A 2×2 source with one frame per color, and the tags "Idle" (frames 0
/// and 1) and "Run" (the last frame).
fn source(colors: &[Rgba]) -> Sprite {
    let mut sprite = Sprite::empty(2, 2, Depth::Rgba).unwrap();
    let layer = sprite.add_layer(Layer::image("Art"), 0).unwrap();
    for (frame, color) in colors.iter().enumerate() {
        sprite.append_frame(100).unwrap();
        let mut image = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
        image.fill_pixel(color);
        sprite
            .set_cel(frame as u16, layer, Cel::image(image))
            .unwrap();
    }
    let last = colors.len() as u16 - 1;
    for (name, from, to) in [("Idle", 0, 1.min(last)), ("Run", last, last)] {
        let tag = Tag::new(name, from, to, TagDirection::Forward, 1, [0, 0, 0]).unwrap();
        sprite.add_tag(tag).unwrap();
    }
    sprite
}

/// A 4×4 host with four frames, a plain layer and the Smart Object "Obj"
/// linked to [`SOURCE`], rendered from `source` and stamped [`STAMP`].
fn host(source: &Sprite) -> (Sprite, LayerId, LayerId) {
    let mut sprite = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    for _ in 0..4 {
        sprite.append_frame(100).unwrap();
    }
    let plain = sprite.add_layer(Layer::image("Plain"), 0).unwrap();
    let smart = sprite
        .add_layer(Layer::smart_object("Obj", SmartObject::new(SOURCE)), 0)
        .unwrap();
    sprite.sync_smart_object_timeline(smart, source).unwrap();
    edit(&mut sprite, smart, |object| object.set_source_stamp(STAMP));
    (sprite, plain, smart)
}

fn edit(sprite: &mut Sprite, layer: LayerId, change: impl FnOnce(&mut SmartObject)) {
    sprite
        .edit_layer(layer, |layer| {
            change(layer.smart_object_data_mut().unwrap())
        })
        .unwrap();
}

fn object(sprite: &Sprite, layer: LayerId) -> &SmartObject {
    sprite.layer(layer).unwrap().smart_object_data().unwrap()
}

fn color(sprite: &Sprite, frame: u16, layer: LayerId) -> Rgba {
    let image = sprite.image(frame, layer).unwrap();
    image.pixel(0, 0).unwrap().try_into().unwrap()
}

fn cel_count(sprite: &Sprite, layer: LayerId) -> usize {
    sprite
        .frames()
        .iter()
        .filter(|frame| frame.cel(layer).is_some())
        .count()
}

#[derive(Default)]
struct Disk {
    sources: HashMap<String, LoadedSource>,
    /// What a read from disk gives, when it differs from the cache.
    fresh: HashMap<String, LoadedSource>,
    link: Option<SourceLink>,
    reload_error: Option<String>,
    reloads: Vec<String>,
    /// Typed paths and the canonical paths they name.
    files: HashMap<String, String>,
}

/// An edit host over files kept in memory.
#[derive(Clone, Default)]
struct Files(Rc<RefCell<Disk>>);

impl Files {
    fn with(source: &Sprite) -> Self {
        let files = Self::default();
        files.add(SOURCE, source.clone(), STAMP);
        files.0.borrow_mut().link = Some(SourceLink::Linked);
        files
    }

    fn add(&self, path: &str, sprite: Sprite, stamp: SourceStamp) {
        self.0
            .borrow_mut()
            .sources
            .insert(path.to_owned(), (Arc::new(sprite), stamp));
    }

    fn set_link(&self, link: Option<SourceLink>) {
        self.0.borrow_mut().link = link;
    }
}

impl EditHost for Files {
    fn edit_range(&mut self, _: RangeRequest<'_>) -> Result<Option<Sprite>, String> {
        Err("no range edits here".to_owned())
    }

    fn smart_source(&mut self, object: &SmartObject) -> Result<LoadedSource, String> {
        self.0
            .borrow()
            .sources
            .get(object.filepath())
            .cloned()
            .ok_or_else(|| "Linked file missing on disk".to_owned())
    }

    fn reload_smart_source(&mut self, object: &SmartObject) -> Result<LoadedSource, String> {
        let mut disk = self.0.borrow_mut();
        disk.reloads.push(object.filepath().to_owned());
        if let Some(error) = disk.reload_error.clone() {
            return Err(error);
        }
        let path = object.filepath().to_owned();
        if let Some(fresh) = disk.fresh.remove(&path) {
            disk.sources.insert(path.clone(), fresh);
        }
        disk.sources
            .get(&path)
            .cloned()
            .ok_or_else(|| "Linked file missing on disk".to_owned())
    }

    fn smart_link(&mut self, _: &SmartObject) -> Option<SourceLink> {
        self.0.borrow().link
    }

    fn resolve_link_path(&mut self, path: &str) -> String {
        self.0
            .borrow()
            .files
            .get(path)
            .cloned()
            .unwrap_or_else(|| path.to_owned())
    }
}

/// Runs `body` with `obj` and `plain` bound to the two layers, plus
/// `same(actual, expected, what)` and `refused(message, call)` checks.
fn run(
    sprite: &Sprite,
    files: Option<&Files>,
    filename: &str,
    body: &str,
) -> Result<Sprite, String> {
    let source = format!(
        r#"
        let obj = null, plain = null;
        for (let i = 0; i < sprite.layerCount; i++) {{
            const layer = sprite.layer(i);
            if (layer.name === "Obj") obj = layer;
            if (layer.name === "Plain") plain = layer;
        }}
        function same(actual, expected, what) {{
            const a = JSON.stringify(actual), e = JSON.stringify(expected);
            if (a !== e) throw new Error(what + ": got " + a + ", want " + e);
        }}
        function refused(message, call) {{
            let error = null;
            try {{ call(); }} catch (e) {{ error = e; }}
            if (error === null) throw new Error("not refused: " + message);
            if (error.message !== message) throw new Error("wrong error: " + error.message + " (want " + message + ")");
        }}
        {body}
        "#
    );
    let hooks = Hooks {
        edits: files.map(|files| Box::new(files.clone()) as Box<dyn EditHost>),
        ..Hooks::default()
    };
    let input = Input {
        source: source.as_bytes(),
        sprite: Some(sprite),
        filename,
        layer: None,
        frame: 0,
        version: "0.1.0-test",
        headless: true,
        storage: BTreeMap::new(),
    };
    run_with_hooks(input, &[], hooks)
        .map(|sprite| sprite.expect("the script keeps its sprite"))
        .map_err(|error| error.to_string())
}

#[test]
fn smart_object_script_read_properties_report_normal_and_smart_layers() {
    let art = source(&[RED, GREEN, BLUE]);
    let (sprite, plain, smart) = host(&art);
    let files = Files::with(&art);
    let after = run(
        &sprite,
        Some(&files),
        "",
        r#"
        same(plain.isSmartObject, false, "plain isSmartObject");
        same(plain.linkStatus, null, "plain linkStatus");
        same(plain.isDiskFileNewer, false, "plain isDiskFileNewer");
        same(plain.linkedFrameCount, 0, "plain linkedFrameCount");
        same(plain.transform, {x: 0, y: 0, scaleX: 1, scaleY: 1, angle: 0, flipH: false,
            flipV: false, pivotX: 0.5, pivotY: 0.5}, "plain transform");
        same([plain.scale.x, plain.scale.y, plain.scale[0], plain.scale[1]], [1, 1, 1, 1], "plain scale");
        same([plain.pivot.x, plain.pivot.y], [0.5, 0.5], "plain pivot");
        same([plain.angle, plain.flipH, plain.flipV], [0, false, false], "plain angle and flips");
        same(plain.smartObjectFilepath, null, "plain filepath");
        same(plain.sourcePath, null, "plain sourcePath");
        same(plain.smartObjectLastModified, 0, "plain lastModified");
        same([plain.smartObjectTimelineMapping, plain.timelineMapping], [null, null], "plain mappings");
        same(plain.smartObjectAnimationStates, null, "plain states");
        // Writes a normal layer ignores, and methods that do nothing.
        plain.scale = 2; plain.pivot = 0; plain.angle = 30; plain.flipH = true; plain.flipV = true;
        plain.timelineMapping = "Hold";
        same([plain.scale[0], plain.pivot[0], plain.angle, plain.flipH, plain.flipV], [1, 0.5, 0, false, false], "ignored writes");
        for (const call of [() => plain.setTransform(1, 2, 3, 4, 5, true, true),
                            () => plain.resetTransform(), () => plain.translate(1, 1),
                            () => plain.renderCel(1), () => plain.renderAllCels(),
                            () => plain.syncTimeline("Hold"), () => plain.mapTimelineFrame(1)]) {
            same(call(), undefined, "normal layer method");
        }
        same(plain.refreshSmartObject(), [false, "Layer is not a smart object"], "plain refresh");
        refused("Cannot set smartObjectFilepath on non-smart layer", () => { plain.sourcePath = "x.aseprite"; });
        refused("Cannot set smartObjectLastModified on non-smart layer", () => { plain.smartObjectLastModified = 5; });
        refused("Cannot set smartObjectTimelineMapping on non-smart layer", () => { plain.smartObjectTimelineMapping = "hold"; });
        refused("An editable Smart Object is required", () => { plain.smartObjectAnimationStates = "1=Idle"; });

        same(obj.isSmartObject, true, "isSmartObject");
        same(obj.linkStatus, "Linked", "linkStatus");
        same(obj.isDiskFileNewer, false, "isDiskFileNewer");
        same(obj.linkedFrameCount, 3, "linkedFrameCount");
        same(obj.smartObjectFilepath, "C:/art/source.aseprite", "filepath");
        same(obj.smartObjectLastModified, 1700000000, "lastModified");
        same([obj.smartObjectTimelineMapping, obj.timelineMapping], ["loop", "Loop"], "mappings");
        same(obj.smartObjectAnimationStates, "", "states");
        "#,
    )
    .unwrap();
    assert!(after == sprite, "reading changes nothing");
    let _ = plain;

    // The status follows the disk, and the transform snapshot every field.
    let mut posed = sprite.clone();
    edit(&mut posed, smart, |object| {
        object
            .set_transform(Transform {
                frame: FrameTransform {
                    position: (1.0, 2.0),
                    scale: (2.0, -1.0),
                    angle: 90.0,
                    flip_h: true,
                    flip_v: false,
                },
                pivot: (0.0, 1.0),
            })
            .unwrap();
    });
    for (link, name, newer) in [
        (SourceLink::Outdated, "Outdated", true),
        (SourceLink::Missing, "Missing", false),
        (SourceLink::Broken, "Broken", false),
    ] {
        files.set_link(Some(link));
        run(
            &posed,
            Some(&files),
            "",
            &format!(
                r#"
                same(obj.linkStatus, "{name}", "linkStatus");
                same(obj.isDiskFileNewer, {newer}, "isDiskFileNewer");
                same(obj.transform, {{x: 1, y: 2, scaleX: 2, scaleY: -1, angle: 90, flipH: true,
                    flipV: false, pivotX: 0, pivotY: 1}}, "transform");
                same([obj.scale.x, obj.scale.y, obj.scale[0], obj.scale[1]], [2, -1, 2, -1], "scale");
                same([obj.pivot.x, obj.pivot.y, obj.pivot[0], obj.pivot[1]], [0, 1, 0, 1], "pivot");
                same([obj.angle, obj.flipH, obj.flipV], [90, true, false], "angle and flips");
                "#
            ),
        )
        .unwrap();
    }

    // A source that cannot load has no frames; without a host the status is unknown.
    let missing = Files::default();
    missing.set_link(Some(SourceLink::Missing));
    run(
        &sprite,
        Some(&missing),
        "",
        r#"same(obj.linkedFrameCount, 0, "missing linkedFrameCount");"#,
    )
    .unwrap();
    run(
        &sprite,
        None,
        HOST_FILE,
        &format!(
            r#"
            refused("Cannot link smart object to its own host document", () => {{ obj.sourcePath = "{HOST_FILE}"; }});
            refused("{NO_SOURCES}", () => obj.linkStatus);
            refused("{NO_SOURCES}", () => obj.isDiskFileNewer);
            same(obj.linkedFrameCount, 0, "no host linkedFrameCount");
            same(obj.refreshSmartObject(true), [false, "{NO_SOURCES}"], "no host refresh");
            "#
        ),
    )
    .unwrap();
    // A host with no source services.
    #[derive(Clone)]
    struct RangesOnly;
    impl EditHost for RangesOnly {
        fn edit_range(&mut self, _: RangeRequest<'_>) -> Result<Option<Sprite>, String> {
            Ok(None)
        }
    }
    let hooks = Hooks {
        edits: Some(Box::new(RangesOnly)),
        ..Hooks::default()
    };
    let body = format!(
        r#"
        let obj = sprite.layer(0);
        if (obj.name !== "Obj") obj = sprite.layer(1);
        let error = "";
        try {{ obj.linkStatus; }} catch (e) {{ error = e.message; }}
        if (error !== "{NO_SOURCES}") throw new Error("status: " + error);
        if (obj.linkedFrameCount !== 0) throw new Error("frames");
        const refresh = obj.refreshSmartObject(true);
        if (refresh[0] !== false || refresh[1] !== "{NO_SOURCES}") throw new Error("refresh");
        obj.sourcePath = "{HOST_FILE}x";
        if (obj.sourcePath !== "{HOST_FILE}x") throw new Error("typed path");
        "#
    );
    let input = Input {
        source: body.as_bytes(),
        sprite: Some(&sprite),
        filename: HOST_FILE,
        layer: None,
        frame: 0,
        version: "0.1.0-test",
        headless: true,
        storage: BTreeMap::new(),
    };
    run_with_hooks(input, &[], hooks).unwrap();

    // A host that cannot tell the status.
    let silent = Files::with(&art);
    silent.set_link(None);
    run(
        &sprite,
        Some(&silent),
        "",
        &format!(
            r#"
            refused("{NO_SOURCES}", () => obj.linkStatus);
            same(obj.refreshSmartObject(), [false, "{NO_SOURCES}"], "silent refresh");
            "#
        ),
    )
    .unwrap();
}

#[test]
fn smart_object_script_scale_pivot_and_alias_forms_are_supported() {
    let art = source(&[RED, GREEN, BLUE]);
    let (sprite, _, smart) = host(&art);
    let files = Files::with(&art);
    let after = run(
        &sprite,
        Some(&files),
        "",
        r#"
        const read = (v) => [v.x, v.y, v[0], v[1], v.length];
        obj.scale = {x: 2, y: 3};
        same(read(obj.scale), [2, 3, 2, 3, 2], "keyed scale");
        obj.scale = {x: 4};
        same(read(obj.scale), [4, 3, 4, 3, 2], "keyed x only");
        obj.scale = [0.5, 0.25];
        same(read(obj.scale), [0.5, 0.25, 0.5, 0.25, 2], "indexed scale");
        obj.scale = [undefined, 2];
        same(read(obj.scale), [0.5, 2, 0.5, 2, 2], "indexed y only");
        obj.scale = [0.75];
        same(read(obj.scale), [0.75, 2, 0.75, 2, 2], "indexed x only");
        obj.scale = 3;
        same(read(obj.scale), [3, 3, 3, 3, 2], "scalar scale");
        obj.scale = "big";
        same(read(obj.scale), [3, 3, 3, 3, 2], "a string keeps the scale");
        obj.scale = [100, -0.001];
        same(read(obj.scale), [64, -0.01, 64, -0.01, 2], "clamped scale");
        obj.scale = {x: Infinity, y: -Infinity};
        same(read(obj.scale), [64, -64, 64, -64, 2], "infinite scale");
        obj.scale = 0;
        same(read(obj.scale), [0.01, 0.01, 0.01, 0.01, 2], "zero scale");
        obj.pivot = {x: 0, y: 1};
        same(read(obj.pivot), [0, 1, 0, 1, 2], "keyed pivot");
        obj.pivot = [1, 0];
        same(read(obj.pivot), [1, 0, 1, 0, 2], "indexed pivot");
        obj.pivot = 0.25;
        same(read(obj.pivot), [0.25, 0.25, 0.25, 0.25, 2], "scalar pivot");
        obj.angle = 45;
        obj.flipH = 1;
        obj.flipV = "";
        same([obj.angle, obj.flipH, obj.flipV], [45, true, false], "angle and flips");
        refused("invalid sprite: Smart Object transform values must be finite", () => { obj.angle = NaN; });
        refused("invalid sprite: Smart Object transform values must be finite", () => { obj.scale = {x: NaN}; });
        obj.flipV = true;
        obj.angle = 0;
        obj.scale = [2, 1];
        obj.smartObjectLastModified = 1234;
        same(obj.smartObjectLastModified, 1234, "lastModified");
        refused("smartObjectLastModified must be a whole number", () => { obj.smartObjectLastModified = 1.5; });
        refused("smartObjectLastModified must be a whole number", () => { obj.smartObjectLastModified = "soon"; });
        "#,
    )
    .unwrap();
    let object = object(&after, smart);
    let transform = object.transform();
    assert_eq!(transform.frame.scale, (2.0, 1.0));
    assert_eq!(transform.pivot, (0.25, 0.25));
    assert!(transform.frame.flip_h && transform.frame.flip_v);
    assert_eq!(
        object.source_stamp(),
        SourceStamp {
            seconds: 1234,
            ..SourceStamp::default()
        }
    );
    // The cels were rendered at the new scale: twice as wide.
    let image = after.image(0, smart).unwrap();
    assert_eq!((image.width(), image.height()), (4, 2));

    // The path and its alias: canonical when it names a file, and loaded.
    files.add(OTHER, source(&[WHITE]), FRESH);
    {
        let mut disk = files.0.borrow_mut();
        disk.files
            .insert("art/other.aseprite".to_owned(), OTHER.to_owned());
        disk.files
            .insert("host.aseprite".to_owned(), HOST_FILE.to_owned());
        disk.files
            .insert(HOST_FILE.to_owned(), HOST_FILE.to_owned());
    }
    let mut linked = sprite.clone();
    edit(&mut linked, smart, |object| {
        object.set_relative_path("source.aseprite")
    });
    let relinked = run(
        &linked,
        Some(&files),
        HOST_FILE,
        r#"
        refused("Filepath cannot be empty", () => { obj.smartObjectFilepath = ""; });
        refused("Cannot link smart object to its own host document", () => { obj.sourcePath = "host.aseprite"; });
        refused("Cannot link smart object to its own host document", () => { obj.sourcePath = "C:/art/host.aseprite"; });
        obj.sourcePath = "C:/art/source.aseprite";
        obj.sourcePath = "art/other.aseprite";
        same([obj.sourcePath, obj.smartObjectFilepath], ["C:/art/other.aseprite", "C:/art/other.aseprite"], "alias");
        same(obj.smartObjectLastModified, 1800000000, "the loaded file's time");
        "#,
    )
    .unwrap();
    assert_eq!(files.0.borrow().reloads, [OTHER], "only a new path loads");
    let object = self::object(&relinked, smart);
    assert_eq!(object.filepath(), OTHER);
    assert_eq!(object.relative_path(), "");
    assert_eq!(object.source_stamp(), FRESH);
    assert_eq!(color(&relinked, 2, smart), WHITE);

    // A new path that does not load is kept, with the old cels.
    let unloaded = run(
        &sprite,
        Some(&files),
        "",
        r#"obj.smartObjectFilepath = "D:/gone.aseprite";"#,
    )
    .unwrap();
    let object = self::object(&unloaded, smart);
    assert_eq!(object.filepath(), "D:/gone.aseprite");
    assert_eq!(object.source_stamp(), SourceStamp::default());
    assert_eq!(color(&unloaded, 1, smart), GREEN);
    // Without a host the path is kept as typed.
    let typed = run(
        &sprite,
        None,
        HOST_FILE,
        r#"obj.smartObjectFilepath = "art/other.aseprite";"#,
    )
    .unwrap();
    assert_eq!(self::object(&typed, smart).filepath(), "art/other.aseprite");

    // Without a loadable source only moves work.
    let missing = Files::default();
    let moved = run(
        &sprite,
        Some(&missing),
        "",
        &format!(
            r#"
            refused("{MOVES_ONLY}", () => {{ obj.angle = 90; }});
            refused("{MOVES_ONLY}", () => {{ obj.scale = 2; }});
            obj.translate(1, 2);
            same(obj.transform.x + "," + obj.transform.y, "1,2", "moved");
            "#
        ),
    )
    .unwrap();
    let cel = moved.cel(0, smart).unwrap();
    assert_eq!((cel.x, cel.y), (1, 2));
    assert_eq!(self::object(&moved, smart).transform().frame.angle, 0.0);
}

#[test]
fn smart_object_script_mapping_accessors_follow_recorded_policy() {
    let art = source(&[RED, GREEN, BLUE]);
    let (sprite, _, smart) = host(&art);
    let files = Files::with(&art);
    let after = run(
        &sprite,
        Some(&files),
        "",
        r#"
        const both = () => [obj.smartObjectTimelineMapping, obj.timelineMapping];
        obj.smartObjectTimelineMapping = "HOLD";
        same(both(), ["hold", "Hold"], "upper case");
        obj.smartObjectTimelineMapping = "Fixed";
        same(both(), ["fixed", "Fixed"], "fixed");
        obj.smartObjectTimelineMapping = "PingPong";
        same(both(), ["loop", "Loop"], "unknown becomes loop");
        obj.smartObjectTimelineMapping = "hold";
        obj.smartObjectTimelineMapping = 5;
        same(both(), ["loop", "Loop"], "a number is text");
        refused("smartObjectTimelineMapping must be a string", () => { obj.smartObjectTimelineMapping = null; });
        refused("smartObjectTimelineMapping must be a string", () => { obj.smartObjectTimelineMapping = {}; });
        obj.timelineMapping = "fixed";
        same(both(), ["fixed", "Fixed"], "capitalised accessor");
        obj.timelineMapping = null;
        obj.timelineMapping = undefined;
        obj.timelineMapping = {};
        same(both(), ["fixed", "Fixed"], "non-text is ignored");
        obj.timelineMapping = "bogus";
        same(both(), ["loop", "Loop"], "bogus becomes Loop");
        obj.timelineMapping = "Hold";
        "#,
    )
    .unwrap();
    // The change rendered the frames again: Hold keeps the last source frame.
    assert_eq!(object(&after, smart).mapping(), TimelineMapping::Hold);
    assert_eq!(color(&after, 3, smart), BLUE);

    // Tag states: checked against the source, then rendered.
    let staged = run(
        &sprite,
        Some(&files),
        "",
        r#"
        const states = "1=Run;3=Idle";
        obj.smartObjectAnimationStates = states;
        same(obj.smartObjectAnimationStates, states, "states");
        const invalid = "Use increasing host frames starting at 1 and existing source tags";
        refused(invalid, () => { obj.smartObjectAnimationStates = "1=Jump"; });
        refused(invalid, () => { obj.smartObjectAnimationStates = "0=Idle"; });
        refused(invalid, () => { obj.smartObjectAnimationStates = "nonsense"; });
        same(obj.smartObjectAnimationStates, states, "a refused value changes nothing");
        "#,
    )
    .unwrap();
    assert_eq!(object(&staged, smart).animation_states(), "1=Run;3=Idle");
    let colors: Vec<Rgba> = (0..4).map(|frame| color(&staged, frame, smart)).collect();
    assert_eq!(colors, [BLUE, BLUE, RED, GREEN]);
    let cleared = run(
        &staged,
        Some(&files),
        "",
        r#"obj.smartObjectAnimationStates = "";"#,
    )
    .unwrap();
    assert_eq!(object(&cleared, smart).animation_states(), "");
    assert_eq!(color(&cleared, 0, smart), RED);

    // A locked layer, or a source that cannot load, refuses states.
    let mut locked = sprite.clone();
    locked
        .edit_layer(smart, |layer| {
            layer.set_flag(pixelee_core::LayerFlag::Editable, false);
        })
        .unwrap();
    run(
        &locked,
        Some(&files),
        "",
        r#"refused("An editable Smart Object is required", () => { obj.smartObjectAnimationStates = "1=Idle"; });"#,
    )
    .unwrap();
    run(
        &sprite,
        Some(&Files::default()),
        "",
        r#"refused("Linked file missing on disk", () => { obj.smartObjectAnimationStates = "1=Idle"; });"#,
    )
    .unwrap();
    // Without a source a mapping change needs its file.
    run(
        &sprite,
        Some(&Files::default()),
        "",
        &format!(r#"refused("{MOVES_ONLY}", () => {{ obj.timelineMapping = "Hold"; }});"#),
    )
    .unwrap();
}

#[test]
fn smart_object_script_transform_forms_keep_unspecified_values() {
    let art = source(&[RED, GREEN, BLUE]);
    let (sprite, _, smart) = host(&art);
    let files = Files::with(&art);
    let after = run(
        &sprite,
        Some(&files),
        "",
        r#"
        const t = () => { const v = obj.transform; return [v.x, v.y, v.scaleX, v.scaleY, v.angle, v.flipH, v.flipV, v.pivotX, v.pivotY]; };
        // The scale form: the fourth or fifth argument is a boolean.
        obj.setTransform(2, 3, 90, true, false);
        same(t(), [0, 0, 2, 3, 90, true, false, 0.5, 0.5], "scale form");
        obj.setTransform(1, 1, 0, false, true, {x: 0, y: 1});
        same(t(), [0, 0, 1, 1, 0, false, true, 0, 1], "scale form with a pivot object");
        obj.setTransform(1, 1, 0, 0, false, 0.25, 0.75);
        same(t(), [0, 0, 1, 1, 0, false, false, 0.25, 0.75], "fifth argument boolean, pivot numbers");
        obj.setTransform(1, 1, 0, false, false, 1);
        same(t(), [0, 0, 1, 1, 0, false, false, 1, 0.75], "one pivot number");
        obj.setTransform(2, undefined, null, true);
        same(t(), [0, 0, 2, 1, 0, true, false, 1, 0.75], "nil arguments keep values");
        // The position form.
        obj.setTransform(5, 6);
        same(t(), [5, 6, 2, 1, 0, true, false, 1, 0.75], "position only");
        obj.setTransform(null, 9);
        same(t(), [5, 9, 2, 1, 0, true, false, 1, 0.75], "y only");
        obj.setTransform(1, 2, 3, 4, 45, false, true, [0, 0]);
        same(t(), [1, 2, 3, 4, 45, false, true, 0, 0], "position form with a pivot array");
        obj.setTransform(1, 2, 3, 4, 45, false, true, 0.5, 0.5);
        same(t(), [1, 2, 3, 4, 45, false, true, 0.5, 0.5], "position form with pivot numbers");
        obj.setTransform(1, 2, 200, 4, 30);
        same(t(), [1, 2, 64, 4, 30, false, true, 0.5, 0.5], "five numbers are the position form");
        // Reset keeps the position and pivot.
        obj.pivot = {x: 0, y: 0};
        obj.resetTransform();
        same(t(), [1, 2, 1, 1, 0, false, false, 0, 0], "reset");
        obj.translate(3, -1);
        same(t(), [4, 1, 1, 1, 0, false, false, 0, 0], "translate");
        obj.translate(2);
        obj.translate();
        same(t(), [6, 1, 1, 1, 0, false, false, 0, 0], "missing deltas are 0");
        "#,
    )
    .unwrap();
    // One run is one change: the cels moved with the transform.
    let cel = after.cel(0, smart).unwrap();
    assert_eq!((cel.x, cel.y), (6, 1));
    assert_eq!(object(&after, smart).transform().frame.position, (6.0, 1.0));
    // A failing script keeps nothing.
    assert!(
        run(
            &sprite,
            Some(&files),
            "",
            r#"obj.translate(5, 5); throw new Error("stop");"#
        )
        .is_err()
    );
}

#[test]
fn smart_object_script_render_and_sync_return_documented_values() {
    let art = source(&[RED, GREEN, BLUE]);
    let (sprite, _, smart) = host(&art);
    let files = Files::with(&art);
    // Loop over three source frames: frame 4 links to frame 1.
    assert_eq!(sprite.cel(3, smart).unwrap().data, CelData::Link(0));
    // The first frame is the default: the cel linked to it is detached.
    let first = run(&sprite, Some(&files), "", "obj.renderCel();").unwrap();
    assert!(matches!(
        first.cel(3, smart).unwrap().data,
        CelData::Pixels(_)
    ));
    let mut styled = sprite.clone();
    let mut first = styled.cel(0, smart).unwrap().clone();
    (first.z, first.opacity) = (2, 100);
    styled.set_cel(0, smart, first).unwrap();
    let after = run(
        &styled,
        Some(&files),
        "",
        r#"
        obj.translate(1, 0);
        same(obj.renderCel(), true, "first frame by default");
        same(obj.renderCel(1, 70000), false, "far past the last source frame");
        same(obj.renderCel(1, 3), true, "a chosen source frame");
        same(obj.renderCel(5), false, "past the last host frame");
        same(obj.renderCel(70000), false, "far past the last host frame");
        same(obj.renderCel(2, 4), false, "past the last source frame");
        refused("frame numbers start at 1", () => obj.renderCel(0));
        refused("frame numbers start at 1", () => obj.renderCel(1.5));
        refused("frame numbers start at 1", () => obj.renderCel(2, -1));
        same(obj.mapTimelineFrame(1), 1, "maps from 1");
        same(obj.mapTimelineFrame(4), 1, "loops");
        same(obj.mapTimelineFrame(6), 3, "loops past the host");
        refused("frame numbers start at 1", () => obj.mapTimelineFrame(0));
        refused("frame numbers start at 1", () => obj.mapTimelineFrame());
        "#,
    )
    .unwrap();
    // Frame 1 shows source frame 3 unlinked, where the transform puts it,
    // keeping its cel fields; frame 4 keeps its old pixels.
    assert_eq!(color(&after, 0, smart), BLUE);
    let cel = after.cel(0, smart).unwrap();
    assert_eq!((cel.x, cel.y, cel.z, cel.opacity), (1, 0, 2, 100));
    assert!(matches!(
        after.cel(0, smart).unwrap().data,
        CelData::Pixels(_)
    ));
    assert_eq!(color(&after, 3, smart), RED);
    assert!(matches!(
        after.cel(3, smart).unwrap().data,
        CelData::Pixels(_)
    ));

    // Rendering everything again restores the mapping; syncing sets it.
    let synced = run(
        &after,
        Some(&files),
        "",
        r#"
        same(obj.renderAllCels(), undefined, "renderAllCels");
        same(obj.syncTimeline(), 4, "sync count");
        same(obj.syncTimeline("hold"), 4, "sync with a mode");
        same(obj.timelineMapping, "Hold", "the mode is stored");
        same(obj.mapTimelineFrame(4), 3, "hold");
        same(obj.syncTimeline(7), 4, "a number is not a mode");
        same(obj.timelineMapping, "Hold", "the mode is kept");
        "#,
    )
    .unwrap();
    let colors: Vec<Rgba> = (0..4).map(|frame| color(&synced, frame, smart)).collect();
    assert_eq!(colors, [RED, GREEN, BLUE, BLUE]);
    let reset = run(&after, Some(&files), "", "obj.renderAllCels();").unwrap();
    assert_eq!(color(&reset, 0, smart), RED);

    // A cleared cel stays cleared.
    let mut holed = sprite.clone();
    assert!(holed.clear_timeline_cel((2, smart), None).unwrap());
    assert!(holed.cel(2, smart).is_none());
    let kept = run(
        &holed,
        Some(&files),
        "",
        r#"
        same(obj.renderCel(3), false, "a cleared cel");
        obj.renderAllCels();
        same(obj.syncTimeline(), 3, "three cels left");
        "#,
    )
    .unwrap();
    assert!(kept.cel(2, smart).is_none());
    assert_eq!(cel_count(&kept, smart), 3);
    // A layer whose every cel was cleared stays empty.
    let mut bare = sprite.clone();
    for frame in 0..4 {
        bare.clear_timeline_cel((frame, smart), None).unwrap();
    }
    assert_eq!(cel_count(&bare, smart), 0);
    let still = run(
        &bare,
        Some(&files),
        "",
        r#"same(obj.renderCel(1), false, "all cleared");"#,
    )
    .unwrap();
    assert_eq!(cel_count(&still, smart), 0);

    // A never-populated layer gets its cel.
    let mut fresh = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    fresh.append_frame(100).unwrap();
    let empty = fresh
        .add_layer(Layer::smart_object("Obj", SmartObject::new(SOURCE)), 0)
        .unwrap();
    let drawn = run(
        &fresh,
        Some(&files),
        "",
        r#"
        same(obj.renderCel(2), false, "past the only frame");
        same(obj.renderCel(1, 2), true, "first cel");
        "#,
    )
    .unwrap();
    assert_eq!(color(&drawn, 0, empty), GREEN);
    assert!(object(&drawn, empty).had_cels());
    assert_eq!(object(&drawn, empty).source_size(), (2, 2));

    // Without a source: no render, mapping fails, sync keeps the mode.
    let missing = Files::default();
    let unsynced = run(
        &sprite,
        Some(&missing),
        "",
        r#"
        same(obj.renderCel(1), false, "no source");
        same(obj.renderAllCels(), undefined, "nothing to render");
        refused("Linked file missing on disk", () => obj.mapTimelineFrame(1));
        same(obj.syncTimeline("Fixed"), 4, "the cels stay");
        same(obj.timelineMapping, "Fixed", "the mode is stored");
        same(obj.syncTimeline(), 4, "no source, no change");
        "#,
    )
    .unwrap();
    assert_eq!(color(&unsynced, 1, smart), GREEN);

    // An empty source renders nothing and maps nowhere.
    let blank = Files::default();
    blank.add(SOURCE, Sprite::empty(2, 2, Depth::Rgba).unwrap(), STAMP);
    run(
        &sprite,
        Some(&blank),
        "",
        r#"
        same(obj.renderCel(1), false, "empty source");
        same(obj.mapTimelineFrame(1), undefined, "maps nowhere");
        "#,
    )
    .unwrap();
}

#[test]
fn smart_object_script_refresh_returns_boolean_and_detail() {
    let art = source(&[RED, GREEN, BLUE]);
    let (sprite, _, smart) = host(&art);
    let files = Files::with(&art);
    let unchanged = run(
        &sprite,
        Some(&files),
        "",
        r#"
        same(obj.refreshSmartObject(), [false, "No changes detected on disk"], "unchanged");
        same(obj.refreshSmartObject(null), [false, "No changes detected on disk"], "null force");
        same(obj.refreshSmartObject(false), [false, "No changes detected on disk"], "no force");
        "#,
    )
    .unwrap();
    assert!(unchanged == sprite);
    assert!(files.0.borrow().reloads.is_empty());

    // Forced: read again, rendered, stamped.
    files.0.borrow_mut().fresh.insert(
        SOURCE.to_owned(),
        (Arc::new(source(&[WHITE, WHITE])), FRESH),
    );
    let forced = run(
        &sprite,
        Some(&files),
        "",
        r#"same(obj.refreshSmartObject(true), true, "forced");"#,
    )
    .unwrap();
    assert_eq!(object(&forced, smart).source_stamp(), FRESH);
    assert_eq!(color(&forced, 0, smart), WHITE);
    assert_eq!(color(&forced, 2, smart), WHITE);

    // Changed on disk: no force needed.
    files.set_link(Some(SourceLink::Outdated));
    files
        .0
        .borrow_mut()
        .fresh
        .insert(SOURCE.to_owned(), (Arc::new(source(&[BLUE])), STAMP));
    let changed = run(
        &forced,
        Some(&files),
        "",
        r#"same(obj.refreshSmartObject(), true, "outdated");"#,
    )
    .unwrap();
    assert_eq!(object(&changed, smart).source_stamp(), STAMP);
    assert_eq!(color(&changed, 1, smart), BLUE);

    // Failures leave the layer alone.
    for (link, error, reason) in [
        (SourceLink::Missing, None, "Linked file missing on disk"),
        (SourceLink::Broken, None, "Linked file is empty"),
        (
            SourceLink::Outdated,
            Some("not an aseprite file"),
            "not an aseprite file",
        ),
    ] {
        files.set_link(Some(link));
        files.0.borrow_mut().reload_error = error.map(str::to_owned);
        let after = run(
            &sprite,
            Some(&files),
            "",
            &format!(r#"same(obj.refreshSmartObject(true), [false, "{reason}"], "failure");"#),
        )
        .unwrap();
        assert!(after == sprite, "{reason}");
    }
}
