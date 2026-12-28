// SPDX-License-Identifier: GPL-2.0-only

//! `command.EasymetricStudio` (S12): the headless Easymetric Studio actions,
//! run by a fake edit host.

use pixelee_core::{Depth, Layer, LayerId, Sprite};
use pixelee_scripting::{
    Access, EditHost, Hooks, Input, NO_SURFACE_HOST, Permission, Permissions, RangeRequest,
    SurfaceOutcome, SurfaceRequest, run_with_hooks,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// One call: the parameters, frame, layer, file name and whether a UI is up.
type Call = (BTreeMap<String, String>, u16, Option<LayerId>, String, bool);

/// What the fake host saw and answers.
#[derive(Default)]
struct Log {
    calls: Vec<Call>,
    answer: Option<Result<Option<SurfaceOutcome>, String>>,
}

#[derive(Clone, Default)]
struct Studio(Rc<RefCell<Log>>);

impl Studio {
    fn answer(&self, answer: Result<Option<SurfaceOutcome>, String>) {
        self.0.borrow_mut().answer = Some(answer);
    }

    fn calls(&self) -> Vec<Call> {
        self.0.borrow().calls.clone()
    }
}

impl EditHost for Studio {
    fn edit_range(&mut self, _: RangeRequest<'_>) -> Result<Option<Sprite>, String> {
        Ok(None)
    }

    fn surface_action(
        &mut self,
        request: SurfaceRequest<'_>,
    ) -> Result<Option<SurfaceOutcome>, String> {
        let mut log = self.0.borrow_mut();
        log.calls.push((
            request.params.clone(),
            request.frame,
            request.layer,
            request.filename.to_owned(),
            request.ui_available,
        ));
        log.answer
            .clone()
            .unwrap_or(Ok(Some(SurfaceOutcome::default())))
    }
}

fn sprite() -> (Sprite, LayerId) {
    let mut sprite = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    for _ in 0..3 {
        sprite.append_frame(100).unwrap();
    }
    let layer = sprite.add_layer(Layer::image("Base"), 0).unwrap();
    (sprite, layer)
}

struct Run<'a> {
    studio: Option<&'a Studio>,
    access: Access,
    script: Option<PathBuf>,
    headless: bool,
}

impl Default for Run<'_> {
    fn default() -> Self {
        Self {
            studio: None,
            access: Access::Unrestricted,
            script: None,
            headless: true,
        }
    }
}

/// Runs `body` with `same`, and returns the sprite or the error with the
/// console lines.
fn run(
    sprite: &Sprite,
    layer: LayerId,
    options: Run<'_>,
    body: &str,
) -> (Result<Sprite, String>, Vec<String>) {
    let source = format!(
        r#"
        function same(actual, expected, what) {{
            if (actual !== expected) throw new Error(what + ": got " + actual + ", want " + expected);
        }}
        {body}
        "#
    );
    let lines = Rc::new(RefCell::new(Vec::new()));
    let sink = lines.clone();
    let hooks = Hooks {
        edits: options
            .studio
            .map(|studio| Box::new(studio.clone()) as Box<dyn EditHost>),
        console: Some(Box::new(move |line: &str| {
            sink.borrow_mut().push(line.to_owned())
        })),
        access: options.access,
        script: options.script,
        ..Hooks::default()
    };
    let input = Input {
        source: source.as_bytes(),
        sprite: Some(sprite),
        filename: "C:/art/model.aseprite",
        layer: Some(layer),
        frame: 2,
        version: "0.1.0-test",
        headless: options.headless,
        storage: BTreeMap::new(),
    };
    let result = run_with_hooks(input, &[], hooks)
        .map(|sprite| sprite.expect("the script keeps its sprite"))
        .map_err(|error| error.to_string());
    let lines = lines.borrow().clone();
    (result, lines)
}

fn params(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

#[test]
fn easymetric_studio_command_passes_parameters_and_returns_results() {
    let (sprite, layer) = sprite();
    let studio = Studio::default();
    // The JSON comes back as the result and, when asked, goes to the console.
    studio.answer(Ok(Some(SurfaceOutcome {
        json: Some(r#"{"version":1}"#.to_owned()),
        print: true,
        ..SurfaceOutcome::default()
    })));
    let options = || Run {
        studio: Some(&studio),
        ..Run::default()
    };
    let (result, lines) = run(
        &sprite,
        layer,
        options(),
        r#"
        same(command.EasymetricStudio({action: "state", object: "Tree", width: 5.5, block: true}),
            '{"version":1}', "state");
        "#,
    );
    assert!(result.unwrap() == sprite, "nothing changed");
    assert_eq!(lines, vec![r#"{"version":1}"#.to_owned()]);
    let expected = params(&[
        ("action", "state"),
        ("object", "Tree"),
        ("width", "5.5"),
        ("block", "true"),
    ]);
    assert_eq!(
        studio.calls(),
        vec![(
            expected,
            2,
            Some(layer),
            "C:/art/model.aseprite".to_owned(),
            false
        )]
    );

    // An edit replaces the sprite and other actions return 1; the parameter bag works too.
    let mut edited = sprite.clone();
    edited.add_layer(Layer::image("Surface_Base"), 0).unwrap();
    studio.answer(Ok(Some(SurfaceOutcome {
        sprite: Some(edited.clone()),
        ..SurfaceOutcome::default()
    })));
    let (result, lines) = run(
        &sprite,
        layer,
        Run {
            headless: false,
            ..options()
        },
        r#"
        command.setParameter("action", "setupSurfaces");
        same(command.EasymetricStudio(), 1, "an action");
        "#,
    );
    assert!(result.unwrap() == edited, "the edit is kept");
    assert!(lines.is_empty());
    let (_, _, _, _, ui) = studio.calls().pop().unwrap();
    assert!(ui, "a run with a UI");

    // Without an action the host says so, and the result is 0.
    studio.answer(Ok(None));
    let (result, _) = run(
        &sprite,
        layer,
        options(),
        r#"same(command.EasymetricStudio({}), 0, "none");"#,
    );
    result.unwrap();
    // The JSON without `print` is only returned.
    studio.answer(Ok(Some(SurfaceOutcome {
        json: Some("{}".to_owned()),
        ..SurfaceOutcome::default()
    })));
    let (result, lines) = run(
        &sprite,
        layer,
        options(),
        r#"same(command.EasymetricStudio({action: "unifyObjects"}), "{}", "json");"#,
    );
    result.unwrap();
    assert!(lines.is_empty());
    // A host error is a script error, and the edit is not kept.
    studio.answer(Err("no object named Nope".to_owned()));
    let (result, _) = run(
        &sprite,
        layer,
        options(),
        r#"command.EasymetricStudio({action: "modelSize", object: "Nope"});"#,
    );
    assert!(result.unwrap_err().contains("no object named Nope"));
}

#[test]
fn easymetric_studio_command_writes_files_with_fs_write() {
    let (sprite, layer) = sprite();
    let folder = tempfile::tempdir().unwrap();
    let script = folder.path().join("scripts").join("bake.js");
    let out = folder.path().join("scripts").join("out").join("state.json");
    let raw = folder.path().join("diffuse.rgba");
    let studio = Studio::default();
    studio.answer(Ok(Some(SurfaceOutcome {
        json: Some("{}".to_owned()),
        files: vec![
            (out.clone(), b"{}".to_vec()),
            (raw.clone(), vec![1, 2, 3, 4]),
        ],
        ..SurfaceOutcome::default()
    })));
    let mut granted = Permissions::new();
    granted.insert(Permission::FsWrite);
    let body = format!(
        r#"command.EasymetricStudio({{action: "previewStats", out: "out/state.json", raw: "{}"}});"#,
        raw.display().to_string().replace('\\', "\\\\")
    );
    let (result, _) = run(
        &sprite,
        layer,
        Run {
            studio: Some(&studio),
            access: Access::Granted(granted),
            script: Some(script.clone()),
            ..Run::default()
        },
        &body,
    );
    result.unwrap();
    // Relative paths resolve against the script's folder; absolute ones stay.
    let (seen, ..) = studio.calls().pop().unwrap();
    assert_eq!(Path::new(&seen["out"]), out);
    assert_eq!(Path::new(&seen["raw"]), raw);
    assert_eq!(std::fs::read(&out).unwrap(), b"{}");
    assert_eq!(std::fs::read(&raw).unwrap(), [1, 2, 3, 4]);

    // Without fs.write the action does not run.
    let denied = Studio::default();
    for key in ["out", "raw"] {
        let (result, _) = run(
            &sprite,
            layer,
            Run {
                studio: Some(&denied),
                access: Access::default(),
                script: Some(script.clone()),
                ..Run::default()
            },
            &format!(r#"command.EasymetricStudio({{action: "state", {key}: "x.json"}});"#),
        );
        assert!(
            result
                .unwrap_err()
                .contains(&Permission::FsWrite.deny_message())
        );
    }
    assert!(denied.calls().is_empty());
    // An empty path needs no permission.
    let (result, _) = run(
        &sprite,
        layer,
        Run {
            studio: Some(&denied),
            access: Access::default(),
            ..Run::default()
        },
        r#"command.EasymetricStudio({action: "state", out: ""});"#,
    );
    result.unwrap();
    // A file that cannot be written fails the script.
    let blocked = Studio::default();
    let file = folder.path().join("file");
    std::fs::write(&file, b"").unwrap();
    blocked.answer(Ok(Some(SurfaceOutcome {
        files: vec![(file.join("inside.json"), Vec::new())],
        ..SurfaceOutcome::default()
    })));
    let (result, _) = run(
        &sprite,
        layer,
        Run {
            studio: Some(&blocked),
            ..Run::default()
        },
        r#"command.EasymetricStudio({action: "exportObj"});"#,
    );
    assert!(result.unwrap_err().contains("Unable to write"));
}

#[test]
fn easymetric_studio_command_needs_a_host() {
    let (sprite, layer) = sprite();
    let (result, _) = run(
        &sprite,
        layer,
        Run::default(),
        r#"command.EasymetricStudio({action: "state"});"#,
    );
    assert!(result.unwrap_err().contains(NO_SURFACE_HOST));
    let (result, _) = run(
        &sprite,
        layer,
        Run::default(),
        r#"
        const info = command.info("EasymetricStudio");
        same(info.friendlyName, "Easymetric Studio", "name");
        same(info.params.map(p => p.name).join(","), "action,object,out", "params");
        "#,
    );
    result.unwrap();
}
