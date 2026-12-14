// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{Project, save_frame};
use pixelee_core::{Depth, Rgba, Sprite};
use pixelee_editor::Document;
use pixelee_editor::recovery::{
    ClosedSpriteCache, RecoveryConfig, SessionRecovery, discard_session, scan_recoverable_sessions,
};
use pixelee_editor::tools::Brush;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("pixelee_p37_{}_{}", std::process::id(), id));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];

fn sprite_with_pixel(x: u16, y: u16, color: Rgba) -> Sprite {
    let mut sprite = Sprite::blank(4, 4, Depth::Rgba).unwrap();
    let layer = sprite.layers()[0].id();
    sprite.paint_native(0, layer, &[((x, y), color)]).unwrap();
    sprite
}

#[test]
fn data_recovery_options() {
    let dir = TestDir::new();
    let config = RecoveryConfig::default();

    // 1. Reopen last closed file: LIFO memory reopen preserves undo stack; disk fallback
    // opens closed path after memory eviction, and missing files are skipped cleanly.
    let file_a = dir.path().join("sprite_a.ase");
    let file_b = dir.path().join("sprite_b.png");
    Project::new(sprite_with_pixel(0, 0, RED))
        .save_ase(&sprite_with_pixel(0, 0, RED), &file_a)
        .unwrap();
    save_frame(&sprite_with_pixel(1, 1, GREEN), 0, &file_b).unwrap();

    let mut cache = ClosedSpriteCache::default();
    let mut doc_a = Document::new(Project::open(&file_a).unwrap());
    let layer_a = doc_a.layer().unwrap();
    doc_a
        .session_mut()
        .paint(0, layer_a, &[(2, 2)], BLUE)
        .unwrap();
    cache.record_close(doc_a, Some(file_a.clone()), "sprite_a.ase", 100, &config);

    let doc_b = Document::new(Project::open(&file_b).unwrap());
    cache.record_close(doc_b, Some(file_b.clone()), "sprite_b.png", 105, &config);

    // Most recently closed (B) pops first from memory.
    let reopened_b = cache.reopen_last(110, &config).unwrap().unwrap();
    assert!(reopened_b.from_memory);
    assert_eq!(reopened_b.path.as_deref(), Some(file_b.as_path()));

    // Next pop returns A from memory with its unsaved edit & undo history intact.
    let mut reopened_a = cache.reopen_last(111, &config).unwrap().unwrap();
    assert!(reopened_a.from_memory);
    assert!(reopened_a.document.session().dirty());
    assert_eq!(
        reopened_a
            .document
            .sprite()
            .render(0, None, false)
            .unwrap()
            .pixel(2, 2),
        Some(BLUE.as_slice())
    );
    assert!(reopened_a.document.undo().is_some());
    assert_eq!(
        reopened_a
            .document
            .sprite()
            .render(0, None, false)
            .unwrap()
            .pixel(2, 2),
        Some([0, 0, 0, 0].as_slice())
    );
    assert!(cache.reopen_last(112, &config).unwrap().is_none());

    // After memory retention expires (or when disabled), closed paths still reopen from disk.
    cache.record_close(
        Document::new(Project::open(&file_a).unwrap()),
        Some(file_a.clone()),
        "sprite_a.ase",
        100,
        &config,
    );
    let reopened_disk = cache
        .reopen_last(100 + config.closed_memory_ttl_secs(), &config)
        .unwrap()
        .unwrap();
    assert!(!reopened_disk.from_memory);
    assert_eq!(reopened_disk.path.as_deref(), Some(file_a.as_path()));

    // Deleted file on disk is skipped cleanly without panicking.
    let deleted = dir.path().join("gone.ase");
    cache.record_close(
        Document::new(Project::new(sprite_with_pixel(0, 0, RED))),
        Some(deleted.clone()),
        "gone.ase",
        200,
        &RecoveryConfig {
            keep_closed_in_memory: false,
            ..config
        },
    );
    assert!(cache.reopen_last(201, &config).unwrap().is_none());

    // 2. Keep edited sprites between sessions for N days, discarding clean files on exit.
    let rec_root = dir.path().join("recovery");
    let custom_cfg = RecoveryConfig {
        keep_edited_days: 3,
        ..config
    };
    let session = SessionRecovery::begin(&rec_root, "sess_clean", 1_000).unwrap();
    let mut dirty_doc = Document::new(Project::new(sprite_with_pixel(0, 0, RED)));
    let dlayer = dirty_doc.layer().unwrap();
    dirty_doc
        .session_mut()
        .paint(0, dlayer, &[(3, 3)], GREEN)
        .unwrap();
    let clean_doc = Document::new(Project::new(sprite_with_pixel(1, 1, BLUE)));
    let kept = session
        .finish_clean(
            &[
                (1, &dirty_doc, None, "unsaved.ase"),
                (2, &clean_doc, Some(file_a.as_path()), "sprite_a.ase"),
            ],
            1_000,
            &custom_cfg,
        )
        .unwrap();
    assert!(kept);

    // Retained at 2 days (< 3 days), expired & purged at 3 days.
    let two_days = 1_000 + 2 * 86_400;
    let found = scan_recoverable_sessions(&rec_root, two_days, &custom_cfg).unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].clean_shutdown);
    assert_eq!(found[0].documents.len(), 1);
    assert_eq!(found[0].documents[0].doc_id, 1);
    assert!(found[0].documents[0].dirty);
    let restored = found[0].open_document(&found[0].documents[0]).unwrap();
    assert!(restored.session().dirty());
    assert_eq!(
        restored
            .sprite()
            .render(0, None, false)
            .unwrap()
            .pixel(3, 3),
        Some(GREEN.as_slice())
    );

    let three_days = 1_000 + 3 * 86_400;
    let expired = scan_recoverable_sessions(&rec_root, three_days, &custom_cfg).unwrap();
    assert!(expired.is_empty());

    // Disabling keep_edited_sprite_data deletes clean-exit snapshots immediately.
    let mut no_keep = SessionRecovery::begin(&rec_root, "sess_nokeep", 2_000).unwrap();
    no_keep
        .snapshot_document(1, &dirty_doc, None, "unsaved.ase", 2_000, &custom_cfg)
        .unwrap();
    let kept_none = no_keep
        .finish_clean(
            &[(1, &dirty_doc, None, "unsaved.ase")],
            2_010,
            &RecoveryConfig {
                keep_edited_sprite_data: false,
                ..custom_cfg
            },
        )
        .unwrap();
    assert!(!kept_none);
    assert!(
        scan_recoverable_sessions(&rec_root, 2_010, &custom_cfg)
            .unwrap()
            .is_empty()
    );

    // 3. Recover after a crash mid-stroke without calling release() or finish_clean().
    let mut crash_sess = SessionRecovery::begin(&rec_root, "sess_crash", 5_000).unwrap();
    let mut stroke_doc = Document::new(Project::new(Sprite::blank(4, 4, Depth::Rgba).unwrap()));
    let mut pencil = Brush::pencil();
    stroke_doc.press(&mut pencil, (0, 0), RED).unwrap();
    stroke_doc.drag(&mut pencil, (2, 0), RED).unwrap();
    assert!(stroke_doc.in_tool_gesture());

    assert!(
        crash_sess
            .snapshot_if_due(10, &stroke_doc, None, "crash.ase", 5_005, &config)
            .unwrap()
    );
    // Simulate process crash: drop crash_sess and stroke_doc with no finish_clean().
    drop(crash_sess);
    drop(stroke_doc);

    let crashed = scan_recoverable_sessions(&rec_root, 5_100, &config).unwrap();
    assert_eq!(crashed.len(), 1);
    assert!(!crashed[0].clean_shutdown);
    assert!(crashed[0].documents[0].in_stroke);
    let recovered = crashed[0].open_document(&crashed[0].documents[0]).unwrap();
    assert!(recovered.session().dirty());
    let rendered = recovered.sprite().render(0, None, false).unwrap();
    assert_eq!(rendered.pixel(0, 0), Some(RED.as_slice()));
    assert_eq!(rendered.pixel(1, 0), Some(RED.as_slice()));
    assert_eq!(rendered.pixel(2, 0), Some(RED.as_slice()));
    discard_session(&crashed[0].session_dir).unwrap();
    assert!(
        scan_recoverable_sessions(&rec_root, 5_100, &config)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn data_recovery_retention_timing() {
    let dir = TestDir::new();
    let defaults = RecoveryConfig::default();
    assert!(defaults.enabled);
    assert_eq!(defaults.period_seconds, 120);
    assert!(defaults.keep_edited_sprite_data);
    assert_eq!(defaults.keep_edited_days, 7);
    assert!(defaults.keep_closed_in_memory);
    assert_eq!(defaults.keep_closed_minutes, 15);
    assert_eq!(defaults.closed_memory_ttl_secs(), 900);
    assert_eq!(defaults.edited_retention_secs(), 7 * 86_400);

    // Closed sprite memory retention boundary: kept at 14m59s (899s), evicted at 15m00s (900s).
    let mut cache = ClosedSpriteCache::default();
    let doc = Document::new(Project::new(sprite_with_pixel(0, 0, RED)));
    cache.record_close(doc, None, "unsaved.ase", 1_000, &defaults);
    assert_eq!(cache.in_memory_len(), 1);

    cache.prune(1_899, &defaults);
    assert_eq!(cache.in_memory_len(), 1);

    cache.prune(1_900, &defaults);
    assert_eq!(cache.in_memory_len(), 0);
    assert!(cache.reopen_last(1_900, &defaults).unwrap().is_none());

    // Zero minutes or keep_closed_in_memory = false immediately disables memory retention.
    let disabled_mem = RecoveryConfig {
        keep_closed_in_memory: false,
        ..defaults
    };
    cache.record_close(
        Document::new(Project::new(sprite_with_pixel(0, 0, GREEN))),
        None,
        "temp.ase",
        2_000,
        &disabled_mem,
    );
    assert_eq!(cache.in_memory_len(), 0);

    // Snapshot interval throttling obeys period_seconds and skips clean documents.
    let mut session = SessionRecovery::begin(dir.path(), "sess_timing", 10_000).unwrap();
    let mut doc = Document::new(Project::new(Sprite::blank(4, 4, Depth::Rgba).unwrap()));
    let layer = doc.layer().unwrap();
    assert!(
        !session
            .snapshot_if_due(1, &doc, None, "clean.ase", 10_000, &defaults)
            .unwrap()
    );

    doc.session_mut().paint(0, layer, &[(0, 0)], RED).unwrap();
    assert!(
        session
            .snapshot_if_due(1, &doc, None, "dirty.ase", 10_000, &defaults)
            .unwrap()
    );

    // Before 120s elapses, even a new edit does not write a new snapshot.
    doc.session_mut().paint(0, layer, &[(1, 0)], BLUE).unwrap();
    assert!(
        !session
            .snapshot_if_due(1, &doc, None, "dirty.ase", 10_119, &defaults)
            .unwrap()
    );
    // At exactly 120s, snapshot fires; if revision has not changed since, no duplicate write occurs.
    assert!(
        session
            .snapshot_if_due(1, &doc, None, "dirty.ase", 10_120, &defaults)
            .unwrap()
    );
    assert!(
        !session
            .snapshot_if_due(1, &doc, None, "dirty.ase", 10_300, &defaults)
            .unwrap()
    );
    // Saving cleanly clears any previously written snapshot so a later crash won't restore stale data.
    doc.session_mut().mark_saved();
    assert!(
        !session
            .snapshot_if_due(1, &doc, None, "dirty.ase", 10_301, &defaults)
            .unwrap()
    );
    assert!(!session.session_dir().join("doc-1.ase").exists());
    assert!(!session.session_dir().join("doc-1.meta").exists());
    session.remove_document(1).unwrap();
}
