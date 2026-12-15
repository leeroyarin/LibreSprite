use super::*;
use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

/// Held by the tests that scan, which replaces the app's hooks.
static SCANNING: Mutex<()> = Mutex::new(());

fn scanning() -> std::sync::MutexGuard<'static, ()> {
    SCANNING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A fresh folder for one test.
fn folder(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let folder = std::env::temp_dir().join(format!(
        "pixelee-scripts-{}-{name}-{}",
        std::process::id(),
        NEXT.fetch_add(1, AtomicOrdering::SeqCst)
    ));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

#[test]
fn listen_lines_are_read_as_libresprite_reads_them() {
    let folder = folder("listen");
    let cases: &[(&str, &[&str])] = &[
        ("///listen app_boot\n", &["app_boot"]),
        // Spaces after the slashes, any case, several events, CRLF.
        ("/// LISTEN KeyDown MouseUp\r\n", &["KeyDown", "MouseUp"]),
        (
            "///permission fs.read\n///listen a\n///listen b\n",
            &["a", "b"],
        ),
        // Only the lines at the top count.
        ("///listen a\n// LibreSprite\n///listen b\n", &["a"]),
        ("\n///listen a\n", &[]),
        ("///\n///listen a\n", &[]),
        // Two spaces leave an empty event, as LibreSprite's split does.
        ("///listen  a\n", &["", "a"]),
        ("// ///listen a\n", &[]),
    ];
    for (index, (text, events)) in cases.iter().enumerate() {
        let path = folder.join(format!("case{index}.js"));
        write(&path, text);
        let expected: Vec<String> = events.iter().map(|event| (*event).to_owned()).collect();
        assert_eq!(listened(&path), Some(expected), "{text:?}");
    }
    let upper = folder.join("UPPER.JS");
    write(&upper, "///listen x\n");
    assert_eq!(listened(&upper), Some(vec!["x".to_owned()]));
    let text = folder.join("notes.txt");
    write(&text, "///listen x\n");
    assert_eq!(listened(&text), None);
    assert_eq!(listened(&folder.join("missing.js")), None);
    std::fs::create_dir_all(folder.join("dir.js")).unwrap();
    assert_eq!(listened(&folder.join("dir.js")), None);
}

#[test]
fn names_compare_as_libresprite_compares_file_names() {
    let mut names = vec!["b.js", "a10.js", "A2.js", "a1.js", "a.js", "a2b.js"];
    names.sort_by(|a, b| compare_names(a, b));
    assert_eq!(
        names,
        ["a.js", "a1.js", "A2.js", "a2b.js", "a10.js", "b.js"]
    );
    assert_eq!(compare_names("Script", "script"), Ordering::Equal);
    assert_eq!(compare_names("x", "x1"), Ordering::Less);
    assert_eq!(compare_names("x1", "x"), Ordering::Greater);
    assert_eq!(compare_names("x/y", "x\\y"), Ordering::Equal);
}

#[test]
fn scans_list_folders_first_and_collect_listen_hooks() {
    let _scanning = scanning();
    let user = folder("user");
    let bundled = folder("bundled");
    write(&user.join("zeta.js"), "///listen app_boot\n");
    write(&user.join("readme.txt"), "not a script");
    write(
        &user.join("tools").join("b.js"),
        "///listen app_boot custom\n",
    );
    write(&user.join("tools").join("a.js"), "");
    write(&bundled.join("Alpha.js"), "///listen custom\n");
    std::fs::create_dir_all(bundled.join("empty")).unwrap();
    mark_loaded(&grants::canonical(&user.join("zeta.js")));

    let entries = scan(&[user.clone(), bundled.clone(), folder("missing").join("x")]);
    let names: Vec<(&str, bool)> = entries
        .iter()
        .map(|entry| (entry.name.as_str(), entry.children.is_some()))
        .collect();
    assert_eq!(
        names,
        [
            ("tools", true),
            ("zeta.js", false),
            ("empty", true),
            ("Alpha.js", false)
        ]
    );
    let tools: Vec<&str> = entries[0]
        .children
        .as_ref()
        .unwrap()
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(tools, ["a.js", "b.js"]);
    assert_eq!(entries[1].path, user.join("zeta.js"));

    let canonical = |path: PathBuf| grants::canonical(&path);
    assert_eq!(
        listeners("app_boot"),
        [
            canonical(user.join("tools").join("b.js")),
            canonical(user.join("zeta.js"))
        ]
    );
    assert_eq!(
        listeners("custom"),
        [
            canonical(user.join("tools").join("b.js")),
            canonical(bundled.join("Alpha.js"))
        ]
    );
    // A rescan forgets which scripts ran.
    assert!(!is_loaded(&user.join("zeta.js")));
    scan(&[]);
    assert!(listeners("app_boot").is_empty());
}

#[test]
fn installs_copy_the_script_into_the_folder() {
    let from = folder("from");
    let into = folder("into").join("scripts");
    let source = from.join("tool.js");
    write(&source, "///permission fs.read\n");
    let installed = install_into(&source, &into).unwrap();
    assert_eq!(installed, into.join("tool.js"));
    assert_eq!(
        std::fs::read_to_string(&installed).unwrap(),
        "///permission fs.read\n"
    );
    // Installing the installed copy leaves it as it is.
    assert_eq!(install_into(&installed, &into).unwrap(), installed);
    write(&source, "// changed\n");
    install_into(&source, &into).unwrap();
    assert_eq!(std::fs::read_to_string(&installed).unwrap(), "// changed\n");
    assert!(install_into(&from.join("missing.js"), &into).is_err());
}

#[test]
fn bundled_scripts_sit_beside_the_executable() {
    let exe = Path::new("/opt/pixelee/bin/pixelee-studio");
    let candidates = bundled_candidates(exe);
    assert_eq!(candidates[0], Path::new("/opt/pixelee/bin/data/scripts"));
    assert!(candidates[1].ends_with("share/pixelee-studio/data/scripts"));
    assert!(candidates[2].ends_with("Resources/data/scripts"));
}

/// A listening script runs on its first event, then only gets events until
/// a rescan; a script whose run fails gets no event.
#[test]
fn events_load_listening_scripts_once_per_scan() {
    let _scanning = scanning();
    let folder = folder("raise");
    let script = folder.join("boot.js");
    // Each run starts the count again.
    write(
        &script,
        r#"///listen tst_raise
let events = 0;
setEventHandler((name) => {
  if (name !== "tst_raise") return;
  events += 1;
  file.registerFormat({name: "Raised " + events, extensions: "tstraised"});
});"#,
    );
    write(
        &folder.join("broken.js"),
        r#"///listen tst_raise
setEventHandler(() => file.registerFormat({name: "Broken", extensions: "tstbroken"}));
throw new Error("broken at load");"#,
    );
    let raised =
        || super::super::formats::format_for(Path::new("a.tstraised")).map(|format| format.name);
    scan(std::slice::from_ref(&folder));
    assert!(!is_loaded(&script));
    raise_headless("tst_raise");
    assert_eq!(raised().as_deref(), Some("Raised 1"));
    assert!(is_loaded(&script));
    std::fs::create_dir_all(folder.join("sub")).unwrap();
    assert!(is_loaded(&folder.join("sub").join("..").join("boot.js")));
    assert!(
        super::super::formats::format_for(Path::new("a.tstbroken")).is_none(),
        "a failed run gets no event"
    );

    raise_headless("tst_raise");
    assert_eq!(raised().as_deref(), Some("Raised 2"), "not run again");

    scan(std::slice::from_ref(&folder));
    raise_headless("tst_raise");
    assert_eq!(raised().as_deref(), Some("Raised 1"), "run again");

    super::super::formats::unregister(&grants::canonical(&script));
    scan(&[]);
}
