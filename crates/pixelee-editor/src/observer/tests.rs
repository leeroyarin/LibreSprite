use super::*;
use pixelee_codecs::Project;
use pixelee_core::{Depth, Image, Sprite};

fn session() -> Session {
    let image = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
    Session::new(Project::new(Sprite::from_image(image).unwrap()))
}

#[test]
fn tools_report_only_changes() {
    let mut observer = Observer::new();
    observer.tool("pencil");
    observer.tool("pencil");
    observer.tool("eraser");
    observer.tool("pencil");
    let tools: Vec<String> = observer
        .take()
        .into_iter()
        .map(|event| event.to_json())
        .collect();
    assert_eq!(
        tools,
        [
            r#"{"type":"tool","tool":"pencil"}"#,
            r#"{"type":"tool","tool":"eraser"}"#,
            r#"{"type":"tool","tool":"pencil"}"#,
        ]
    );
}

#[test]
fn views_report_changes_after_a_baseline_per_editor() {
    let mut observer = Observer::new();
    let view = |zoom: f64, scroll: (i32, i32), face: Option<&str>| View {
        zoom,
        scroll,
        face: face.map(str::to_owned),
    };
    observer.view(1, view(1.0, (0, 0), None));
    observer.view(2, view(3.0, (0, 0), None));
    observer.view(1, view(1.0, (0, 0), None));
    observer.view(1, view(2.5, (0, 0), None));
    observer.view(1, view(2.5, (-4, 8), Some("TOP")));
    observer.view(2, view(3.0, (0, 0), None));
    observer.view(1, view(2.5, (-4, 8), Some("TOP")));
    let views: Vec<String> = observer.take().iter().map(Event::to_json).collect();
    assert_eq!(
        views,
        [
            r#"{"type":"view","zoom":2.5,"scroll":[0,0]}"#,
            r#"{"type":"view","zoom":2.5,"scroll":[-4,8],"face":"TOP"}"#,
        ]
    );
    observer.view(1, view(f64::INFINITY, (0, 0), None));
    assert_eq!(
        observer.take()[0].to_json(),
        r#"{"type":"view","zoom":null,"scroll":[0,0]}"#
    );
}

#[test]
fn json_strings_are_escaped() {
    let event = Event::Edit {
        label: "Say \"hi\"\n\\".into(),
    };
    assert_eq!(
        event.to_json(),
        r#"{"type":"edit","label":"Say \"hi\"\n\\"}"#
    );
}

#[test]
fn only_the_latest_labels_are_kept() {
    let mut session = session();
    for frame in 0..70 {
        session
            .with_label(&format!("Step {frame}"), |session| session.add_frame())
            .unwrap();
    }
    assert_eq!(session.committed(), 70);
    let since = |count| session.labels_since(count).collect::<Vec<_>>();
    assert_eq!(since(68), ["Step 68", "Step 69"]);
    assert_eq!(since(70), Vec::<&str>::new());
    // Steps before the kept 64 are gone.
    let all = since(0);
    assert_eq!((all.len(), all[0]), (64, "Step 6"));

    // Following from a baseline reports at most what is kept.
    let mut observer = Observer::new();
    observer.follow(Some((1, &session)));
    for _ in 0..66 {
        session.add_frame().unwrap();
    }
    observer.follow(Some((1, &session)));
    assert_eq!(observer.take().len(), 64);
}

#[test]
fn labels_scope_to_their_edits() {
    let mut session = session();
    session.begin_gesture();
    session
        .with_label("Outer", |session| {
            // The first label names an unnamed gesture; later ones do not
            // rename it.
            session.with_label("Inner", |session| session.add_layer().map(|_| ()))
        })
        .unwrap();
    session.add_frame().unwrap();
    session.end_gesture();
    assert_eq!(session.undo_label(), Some("Outer"));
    assert_eq!(session.committed(), 1, "one step for the gesture");

    // A gesture begun inside a labelled scope takes its label.
    session
        .with_label("Scoped", |session| {
            session.begin_gesture();
            session.add_layer().map(|_| ())
        })
        .unwrap();
    session.end_gesture();
    assert_eq!(session.undo_label(), Some("Scoped"));

    // An explicitly named gesture keeps its name.
    session.begin_gesture();
    session.label_gesture("Pencil");
    session
        .with_label("Ignored", |session| session.add_layer().map(|_| ()))
        .unwrap();
    session.end_gesture();
    assert_eq!(session.undo_label(), Some("Pencil"));
    // Naming outside a gesture does nothing.
    session.label_gesture("Nothing");
    session.add_layer().unwrap();
    assert_eq!(session.undo_label(), Some("New Layer"));
    // A no-op edit records nothing.
    let committed = session.committed();
    assert!(session.set_frame_duration(0, 100).unwrap().is_none());
    assert_eq!(session.committed(), committed);
}

#[test]
fn session_commands_have_default_labels() {
    let mut session = session();
    let layer = session.add_layer().unwrap().0;
    assert_eq!(session.undo_label(), Some("New Layer"));
    session.set_layer_visible(layer, false).unwrap();
    assert_eq!(session.undo_label(), Some("Layer Visibility"));
    session.show_all_layers().unwrap();
    assert_eq!(session.undo_label(), Some("Show All Layers"));
    session.scale(2.0).unwrap();
    assert_eq!(session.undo_label(), Some("Sprite Size"));
    session.set_frame_duration(0, 40).unwrap();
    assert_eq!(session.undo_label(), Some("Frame Duration"));
    let image = Image::blank(1, 1, Depth::Rgba, 0).unwrap();
    session.paste(0, image, 0, 0).unwrap();
    assert_eq!(session.undo_label(), Some("Paste"));
}

#[test]
fn command_params_keep_their_order() {
    let mut observer = Observer::new();
    observer.command(
        "SpriteSize",
        "Sprite Size",
        &[("width", "32"), ("height", "16")],
        false,
    );
    assert_eq!(
        observer.take()[0].to_json(),
        r#"{"type":"command","id":"SpriteSize","name":"Sprite Size","params":{"width":"32","height":"16"}}"#
    );
}
