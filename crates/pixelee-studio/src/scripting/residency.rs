// SPDX-License-Identifier: GPL-2.0-only

//! Holds a process with representative scripts run, so an outside tool can
//! sample its threads, idle CPU and memory. Run with
//! `cargo test --release -p pixelee-studio --features scripting --lib
//! residency -- --ignored --nocapture --test-threads=1`.

use super::*;
use pixelee_core::Depth;
use std::time::Duration;

/// Representative scripts: pixel edits, handlers, retained closures,
/// timers, promises, storage and document changes.
pub(super) const SCRIPTS: [(&str, &str); 8] = [
    (
        "paint.js",
        "if (app.activeImage === null) app.activeSprite.layer(app.activeLayerNumber).createCel(0);
         const img = app.activeImage;
         for (let y = 0; y < 64; y++) for (let x = 0; x < 64; x++)
             img.putPixel(x, y, pixelColor.rgba(x * 4, y * 4, 128, 255));",
    ),
    (
        "handler.js",
        "let seen = 0; setEventHandler((name) => { seen += 1; });",
    ),
    (
        "closures.js",
        "const table = []; for (let i = 0; i < 200000; i++) table.push(i * 2);
         var lookup = (i) => table[i % table.length];",
    ),
    (
        "timers.js",
        "let n = 0; const tick = () => { n += 1; if (n < 5) setTimeout(tick, 10);
             else app.activeSprite.layer(0).name = 'ticked'; }; setTimeout(tick, 10);",
    ),
    (
        "promises.js",
        "(async () => { for (let i = 0; i < 20; i++) await app.yield();
             app.activeSprite.layer(0).name = 'awaited'; })();",
    ),
    (
        "storage.js",
        "storage.set({ runs: 1, tags: ['a', 'b'] }, 'state'); const back = storage.get('state');",
    ),
    (
        "document.js",
        "const spr = app.activeSprite; spr.layer(0).name = 'renamed';",
    ),
    (
        "onevent.js",
        "var count = 0; function onEvent(name) { count += 1; }",
    ),
];

fn document() -> Document {
    Document::new(Project::new(Sprite::blank(64, 64, Depth::Rgba).unwrap()))
}

#[test]
#[ignore = "a measurement harness, run by hand"]
fn measure_residency() {
    let hold = std::env::var("PIXELEE_RESIDENCY_HOLD")
        .ok()
        .and_then(|secs| secs.parse().ok())
        .unwrap_or(20);
    let mut document = document();
    for (name, source) in SCRIPTS {
        let mut job = Job::new(
            source.as_bytes().to_vec(),
            name.into(),
            None,
            Some(&document),
            false,
            BTreeMap::new(),
        );
        // A script file keeps its environment once it has run.
        job.script = Some(PathBuf::from(name));
        job.apply(Some(&mut document)).unwrap();
    }
    println!(
        "RESIDENCY-READY pid {} scripts {}",
        std::process::id(),
        SCRIPTS.len()
    );
    std::thread::sleep(Duration::from_secs(hold));
}
