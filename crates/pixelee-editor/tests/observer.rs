// SPDX-License-Identifier: GPL-2.0-only

//! Undo labels and the observer stream (R02).

use pixelee_codecs::Project;
use pixelee_core::{Depth, Image, Rgba, Sprite};
use pixelee_editor::commands::layer::LayerCommand;
use pixelee_editor::observer::{Event, Observer, Site, View};
use pixelee_editor::tools::Brush;
use pixelee_editor::{DEFAULT_LABEL, Document, ScriptEdit};
use std::path::Path;

const RED: Rgba = [255, 0, 0, 255];

fn document() -> Document {
    let image = Image::blank(8, 6, Depth::Rgba, 0).unwrap();
    Document::new(Project::new(Sprite::from_image(image).unwrap()))
}

fn stroke(document: &mut Document, points: &[(u16, u16)]) {
    let mut pencil = Brush::pencil();
    document.press(&mut pencil, points[0], RED).unwrap();
    for &point in &points[1..] {
        document.drag(&mut pencil, point, RED).unwrap();
    }
    document.release(&mut pencil, RED).unwrap();
}

fn edits(events: &[Event]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Edit { label } => Some(label.as_str()),
            _ => None,
        })
        .collect()
}

fn undo_label(document: &Document) -> Option<&str> {
    document.session().undo_label()
}

#[test]
fn edit_history_steps_have_labels() {
    let mut document = document();
    assert_eq!(undo_label(&document), None);

    // A paint stroke is named after its tool.
    stroke(&mut document, &[(1, 1), (4, 1)]);
    assert_eq!(undo_label(&document), Some("Pencil"));

    // Layer commands take LibreSprite's names.
    document
        .edit_layer(LayerCommand::New {
            name: None,
            group: false,
            after: None,
        })
        .unwrap();
    assert_eq!(undo_label(&document), Some("New Layer"));
    document
        .edit_layer(LayerCommand::New {
            name: Some("Folder".into()),
            group: true,
            after: None,
        })
        .unwrap();
    assert_eq!(undo_label(&document), Some("New Group"));
    document.add_frame().unwrap();
    assert_eq!(undo_label(&document), Some("New Frame"));

    // A scripted transaction keeps the labels its steps were given.
    let mut first = document.sprite().clone();
    first.append_frame(100).unwrap();
    let mut second = first.clone();
    second.append_frame(100).unwrap();
    document
        .record_script_action(
            "steps.js",
            ScriptEdit {
                earlier: vec![(Some("First Frame".into()), first)],
                label: Some("Second Frame".into()),
                sprite: second,
            },
        )
        .unwrap();
    assert_eq!(undo_label(&document), Some("Second Frame"));

    // Undo and redo report the label of the step they would take.
    document.undo().unwrap();
    assert_eq!(undo_label(&document), Some("First Frame"));
    assert_eq!(document.session().redo_label(), Some("Second Frame"));
    document.redo().unwrap();
    assert_eq!(undo_label(&document), Some("Second Frame"));
    assert_eq!(document.session().redo_label(), None);

    // A caller's label wins over a command's own; an unnamed edit gets the
    // default label.
    document
        .session_mut()
        .with_label("Duplicate Layer Set", |session| session.add_layer())
        .unwrap();
    assert_eq!(undo_label(&document), Some("Duplicate Layer Set"));
    let mut changed = document.sprite().clone();
    changed.append_frame(100).unwrap();
    document.replace_sprite(changed).unwrap();
    assert_eq!(undo_label(&document), Some(DEFAULT_LABEL));
}

#[test]
fn observer_reports_commands_and_cancellation() {
    let mut observer = Observer::new();
    observer.command(
        "Flip",
        "Flip Horizontal",
        &[("orientation", "horizontal")],
        false,
    );
    observer.command("CanvasSize", "Canvas Size", &[], true);
    let events = observer.take();
    assert_eq!(
        events,
        [
            Event::Command {
                id: "Flip".into(),
                name: "Flip Horizontal".into(),
                params: vec![("orientation".into(), "horizontal".into())],
                canceled: false,
            },
            Event::Command {
                id: "CanvasSize".into(),
                name: "Canvas Size".into(),
                params: Vec::new(),
                canceled: true,
            },
        ]
    );
    assert_eq!(
        events[0].to_json(),
        r#"{"type":"command","id":"Flip","name":"Flip Horizontal","params":{"orientation":"horizontal"}}"#
    );
    assert_eq!(
        events[1].to_json(),
        r#"{"type":"command","id":"CanvasSize","name":"Canvas Size","canceled":true}"#
    );
    assert!(observer.take().is_empty(), "taken once");
}

#[test]
fn observer_reports_one_edit_per_gesture() {
    let mut document = document();
    let mut observer = Observer::new();
    observer.follow(Some((1, document.session())));

    stroke(&mut document, &[(0, 0), (1, 0), (2, 1), (3, 2), (5, 4)]);
    observer.follow(Some((1, document.session())));
    let events = observer.take();
    assert_eq!(edits(&events), ["Pencil"]);
    assert_eq!(events[0].to_json(), r#"{"type":"edit","label":"Pencil"}"#);

    // Reported once, and undo and redo are not edits.
    observer.follow(Some((1, document.session())));
    document.undo().unwrap();
    document.redo().unwrap();
    observer.follow(Some((1, document.session())));
    assert!(observer.take().is_empty());

    // Several edits between two calls come in order.
    document.add_layer().unwrap();
    document.add_frame().unwrap();
    observer.follow(Some((1, document.session())));
    assert_eq!(edits(&observer.take()), ["New Layer", "New Frame"]);
}

#[test]
fn observer_deduplicates_site_events() {
    let mut document = document();
    let mut observer = Observer::new();
    let file = Path::new("sprites/hero.ase");
    let site = |document: &Document, tool: &str| Site::of(Some(document), Some(file), Some(tool));

    observer.site(site(&document, "pencil"));
    observer.site(site(&document, "pencil"));
    let events = observer.take();
    assert_eq!(events.len(), 1, "a repeated site reports nothing");
    let Event::Site(first) = &events[0] else {
        panic!("expected a site event");
    };
    assert_eq!(
        first,
        &Site {
            file: Some("sprites/hero.ase".into()),
            size: Some((8, 6)),
            layer: Some(
                document
                    .sprite()
                    .layer(document.layer().unwrap())
                    .unwrap()
                    .name()
                    .to_owned()
            ),
            frame: 1,
            tool: Some("pencil".into()),
        }
    );

    // A new frame, layer or tool each report a site.
    document.add_frame().unwrap();
    document.set_frame(1);
    observer.site(site(&document, "pencil"));
    document.add_layer().unwrap();
    observer.site(site(&document, "pencil"));
    observer.site(site(&document, "eraser"));
    observer.site(site(&document, "eraser"));
    let events = observer.take();
    assert_eq!(events.len(), 3);
    let Event::Site(last) = &events[2] else {
        panic!("expected a site event");
    };
    assert_eq!((last.frame, last.tool.as_deref()), (2, Some("eraser")));
    assert_eq!(
        events[2].to_json(),
        format!(
            r#"{{"type":"site","context":{{"file":"sprites/hero.ase","size":[8,6],"layer":{:?},"frame":2,"tool":"eraser"}}}}"#,
            last.layer.as_deref().unwrap()
        )
    );

    // Without a document only the frame and tool remain.
    observer.site(Site::of(None, Some(file), Some("pencil")));
    let events = observer.take();
    assert_eq!(
        events[0].to_json(),
        r#"{"type":"site","context":{"frame":1,"tool":"pencil"}}"#
    );
}

#[test]
fn observer_follows_active_document() {
    let mut first = document();
    let mut second = document();
    // More steps than the first document will have seen.
    second.add_layer().unwrap();
    second.add_layer().unwrap();
    second.add_frame().unwrap();
    let mut observer = Observer::new();

    observer.follow(Some((1, first.session())));
    stroke(&mut first, &[(1, 1)]);
    observer.follow(Some((1, first.session())));
    assert_eq!(edits(&observer.take()), ["Pencil"]);

    // Switching reports none of the other document's earlier edits.
    observer.follow(Some((2, second.session())));
    assert!(observer.take().is_empty());
    // Edits to a document that is not active are not reported.
    first.add_frame().unwrap();
    observer.follow(Some((2, second.session())));
    assert!(observer.take().is_empty());
    second.add_frame().unwrap();
    observer.follow(Some((2, second.session())));
    assert_eq!(edits(&observer.take()), ["New Frame"]);

    // Coming back starts from the first document's current history.
    observer.follow(Some((1, first.session())));
    assert!(observer.take().is_empty());
    first.add_layer().unwrap();
    observer.follow(Some((1, first.session())));
    assert_eq!(edits(&observer.take()), ["New Layer"]);

    // With no active document nothing is followed.
    observer.follow(None);
    first.add_layer().unwrap();
    observer.follow(Some((1, first.session())));
    assert!(observer.take().is_empty());
}

#[test]
fn observer_survives_closed_document_and_editor() {
    let mut observer = Observer::new();
    let file = Path::new("a.ase");
    {
        let mut closing = document();
        observer.follow(Some((1, closing.session())));
        observer.site(Site::of(Some(&closing), Some(file), Some("pencil")));
        stroke(&mut closing, &[(2, 2)]);
        observer.follow(Some((1, closing.session())));
        observer.forget_document(1);
    }
    assert_eq!(edits(&observer.take()), ["Pencil"]);

    // A document opened later under the same key starts from its own
    // history, and its site is reported even if it matches the last one.
    let mut reopened = document();
    reopened.session_mut().add_frame().unwrap();
    observer.follow(Some((1, reopened.session())));
    // The same site as before the close.
    observer.site(Site::of(Some(&reopened), Some(file), Some("pencil")));
    let events = observer.take();
    assert!(edits(&events).is_empty());
    assert!(matches!(events.as_slice(), [Event::Site(_)]));
    // Forgetting a document that is not followed keeps the active one.
    observer.forget_document(9);
    reopened.add_frame().unwrap();
    observer.follow(Some((1, reopened.session())));
    assert_eq!(edits(&observer.take()), ["New Frame"]);

    // A closed editor's view is forgotten: a new editor with its ID starts
    // from a baseline.
    let view = |zoom| View {
        zoom,
        scroll: (0, 0),
        face: None,
    };
    observer.view(7, view(1.0));
    observer.view(7, view(2.0));
    observer.forget_editor(7);
    observer.view(7, view(4.0));
    assert_eq!(observer.take(), [Event::View(view(2.0))]);
}

/// Each layer, frame, cel and tag command takes LibreSprite's label.
#[test]
fn layer_and_frame_commands_take_libresprite_labels() {
    use pixelee_core::{BlendMode, Tag, TagDirection, UserData};
    use pixelee_editor::commands::frame::{CelAddress, FrameCommand, TimelineImport};

    let mut document = document();
    let base = document.layer().unwrap();
    let label = |document: &mut Document, command: Result<(), String>| {
        command.unwrap();
        document.session().undo_label().unwrap().to_owned()
    };
    let layer = |document: &mut Document, command| {
        document
            .edit_layer(command)
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    let frame = |document: &mut Document, command| {
        document
            .edit_frame(command)
            .map(|_| ())
            .map_err(|e| e.to_string())
    };

    let run = |document: &mut Document, command: LayerCommand| {
        let result = layer(document, command);
        label(document, result)
    };
    assert_eq!(
        run(&mut document, LayerCommand::Duplicate(base)),
        "Layer Duplication"
    );
    let top = document.layer().unwrap();
    assert_eq!(
        run(
            &mut document,
            LayerCommand::Properties {
                layer: top,
                name: "Ink".into(),
                opacity: 128,
                blend: BlendMode::Multiply,
            }
        ),
        "Set Layer Properties"
    );
    assert_eq!(
        run(
            &mut document,
            LayerCommand::SetLocked {
                layer: top,
                locked: true
            }
        ),
        "Layer Lock"
    );
    assert_eq!(
        run(
            &mut document,
            LayerCommand::SetLocked {
                layer: top,
                locked: false
            }
        ),
        "Layer Lock"
    );
    assert_eq!(
        run(
            &mut document,
            LayerCommand::Move {
                layer: top,
                parent: None,
                before: Some(base),
            }
        ),
        "Move Layer"
    );
    assert_eq!(
        run(&mut document, LayerCommand::Remove(top)),
        "Remove Layer"
    );
    document.add_layer().unwrap();
    let added = document.layer().unwrap();
    assert_eq!(
        run(&mut document, LayerCommand::MergeDown(added)),
        "Merge Down Layer"
    );
    document.add_layer().unwrap();
    assert_eq!(run(&mut document, LayerCommand::Flatten), "Flatten Layers");

    let run = |document: &mut Document, command: FrameCommand| {
        let result = frame(document, command);
        label(document, result)
    };
    assert_eq!(
        run(
            &mut document,
            FrameCommand::Insert {
                at: 1,
                duration: 100
            }
        ),
        "New Frame"
    );
    assert_eq!(
        run(&mut document, FrameCommand::Duplicate { source: 0, at: 1 }),
        "New Frame"
    );
    assert_eq!(
        run(&mut document, FrameCommand::Move { from: 0, to: 2 }),
        "Move Frame"
    );
    assert_eq!(
        run(
            &mut document,
            FrameCommand::Duration {
                frames: 0..=1,
                duration: 40
            }
        ),
        "Frame Duration"
    );
    // The durations now differ, so reversing changes the order.
    assert_eq!(
        run(&mut document, FrameCommand::Reverse(0..=2)),
        "Reverse Frames"
    );
    assert_eq!(
        run(&mut document, FrameCommand::Remove(2..=2)),
        "Remove Frame"
    );
    let cel_layer = document.layer().unwrap();
    let at = |frame| CelAddress {
        frame,
        layer: cel_layer,
    };
    stroke(&mut document, &[(0, 0)]);
    assert_eq!(
        run(
            &mut document,
            FrameCommand::CopyCel {
                from: at(0),
                to: at(1),
                background_fill: None
            }
        ),
        "Copy Cel"
    );
    assert_eq!(
        run(
            &mut document,
            FrameCommand::ClearCel {
                at: at(1),
                background_fill: None
            }
        ),
        "Clear Cel"
    );
    assert_eq!(
        run(
            &mut document,
            FrameCommand::LinkCel {
                from: at(0),
                to: at(1)
            }
        ),
        "Link Cels"
    );
    assert_eq!(
        run(&mut document, FrameCommand::UnlinkCel(at(1))),
        "Unlink Cel"
    );
    let tag = Tag::new("Idle", 0, 1, TagDirection::Forward, 0, [1, 2, 3]).unwrap();
    assert_eq!(
        run(&mut document, FrameCommand::AddTag(tag)),
        "New Frames Tag"
    );
    let tag = Tag::new("Run", 0, 0, TagDirection::Reverse, 0, [1, 2, 3]).unwrap();
    assert_eq!(
        run(&mut document, FrameCommand::EditTag { index: 0, tag }),
        "Change Frame Tag Properties"
    );
    assert_eq!(
        run(&mut document, FrameCommand::DeleteTag(0)),
        "Remove Frame Tag"
    );
    assert_eq!(
        run(&mut document, FrameCommand::Loop(Some((0, 1)))),
        "Set Loop Range"
    );
    assert_eq!(run(&mut document, FrameCommand::Loop(None)), "Remove Loop");
    assert_eq!(
        run(
            &mut document,
            FrameCommand::MoveCel {
                from: at(0),
                to: at(1),
                background_fill: None
            }
        ),
        "Cel Movement"
    );
    assert_eq!(
        run(
            &mut document,
            FrameCommand::CelProperties {
                at: at(1),
                position: (1, 1),
                z: 0,
                opacity: 200,
                user_data: UserData::with_text("note"),
            }
        ),
        "Set Cel Properties"
    );
    let extra = Sprite::from_image(Image::blank(8, 6, Depth::Rgba, 0).unwrap()).unwrap();
    assert_eq!(
        run(
            &mut document,
            FrameCommand::Import {
                target: TimelineImport::Frames(at(0)),
                files: vec![("extra.ase".into(), Project::new(extra))],
            }
        ),
        "Import Frames"
    );

    let mut layer_label = |command| {
        let result = layer(&mut document, command);
        label(&mut document, result)
    };
    let fill = vec![0, 0, 0, 255];
    assert_eq!(
        layer_label(LayerCommand::ToBackground {
            layer: cel_layer,
            fill
        }),
        "Background from Layer"
    );
    assert_eq!(
        layer_label(LayerCommand::FromBackground(cel_layer)),
        "Layer from Background"
    );
    assert_eq!(
        layer_label(LayerCommand::ToTilemap {
            layer: cel_layer,
            grid: None
        }),
        "Convert to Tilemap"
    );
}
