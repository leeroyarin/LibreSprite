# Versions, recorder and UI test harness acceptance matrix

This matrix maps [group 4 of your aseprite2 features](../import-own.md#group-4-versions-session-recorder-and-ui-test-server) to the V, R and H task cards. Identifiers name planned Rust tests. A row changes to `Covered` when its tests pass at the integrated revision. When a test is parameterized, run every listed case before marking the row Covered.

Some rows depend on open decisions in the inventory's [open questions](../import-own.md#open-questions-and-ambiguous-behaviour), numbered there. Those rows say `Decision needed (Qn)`. The implementing task records the decision in its task record, then turns the row into `Ignored (awaiting <task>)` with the chosen behaviour.

Where aseprite2 names an environment variable `ASEPRITE_*`, the Rust port uses `PIXELEE_*` with the same meaning, for product identity. Its tests check the new names.

## Versions

### [V01](../tasks/V01.md) · Version store

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Store location | The store folder is the normalized document path plus `.versions`, created with all missing parents. | `version_store_creates_folder_next_to_document` | V01 | Covered |
| Manifest | A missing manifest starts fresh with format 1, the document basename and next id 1. | `version_manifest_missing_starts_fresh` | V01 | Covered |
| Manifest | An unparseable manifest, a manifest with the wrong format number, and one that is not a JSON object each start fresh without panicking. | `version_manifest_invalid_starts_fresh` | V01 | Covered |
| Manifest | On load, next id is raised to max(id) + 1 when the stored next id is lower. | `version_manifest_next_id_never_reuses_an_id` | V01 | Covered |
| Manifest | Every entry field round-trips: id, file, thumbnail, created, note, author, width, height, frames, layers (recursive count including groups' children), bytes. | `version_manifest_entry_round_trips_all_fields` | V01 | Covered |
| Manifest | Authors `user`, `agent`, `auto` and an unknown string are kept as written. | `version_manifest_keeps_any_author` | V01 | Covered |
| Manifest | `created` is written as local time to the second, `YYYY-MM-DDTHH:MM:SS` with no UTC offset (Q33 decided in V01). | `version_created_timestamp_format` | V01 | Covered |
| Save | Each save takes the next id, then increments it. Two saves within the same second get distinct ids and distinct file names. | `version_save_assigns_increasing_ids_within_one_second` | V01 | Covered |
| Save | The snapshot file is a complete native document named `vNNNN_YYYYMMDD-HHMMSS` with four-digit zero-padded ids, and reopening it gives the saved sprite. | `version_snapshot_reopens_to_saved_sprite` | V01 | Covered |
| Save | A dirty document is saved from memory. The document's own path and dirty flag do not change. | `version_save_captures_unsaved_edits_without_cleaning_document` | V01 | Covered |
| Thumbnail | The thumbnail is frame 0 flattened, scaled so the longest side is 128 px. A sprite smaller than 128 px is not upscaled. Cover wide, tall, square and 1×1 sprites. | `version_thumbnail_fits_128_without_upscaling` | V01 | Covered |
| Thumbnail | A thumbnail write failure still saves the version, and the entry still names the thumbnail file. | `version_thumbnail_failure_keeps_version` | V01 | Covered |
| Save failure | When the snapshot write fails, save returns an error, the manifest is unchanged and the id is not consumed: the next successful save uses it. | `version_snapshot_failure_does_not_consume_id` | V01 | Covered |
| Atomic write | The manifest is written to a temporary file and renamed. A failed rename returns an error rather than reporting success. | `version_manifest_write_is_atomic_and_checked` | V01 | Covered |
| List | Lists all versions in ascending id order, as the code does (Q33 decided in V01). A UI may reverse it. | `version_list_order` | V01 | Covered |
| Delete | Delete removes the snapshot, the thumbnail and the entry. A missing thumbnail or snapshot file is ignored. Next id is not decremented. | `version_delete_removes_files_and_keeps_next_id` | V01 | Covered |
| Delete | Deleting an unknown id, id 0 and a negative id fails and changes nothing. | `version_delete_rejects_unknown_and_non_positive_ids` | V01 | Covered |
| Rebuild | A corrupt or missing manifest with snapshots present rebuilds the list by scanning the files (Q33 decided in V01). Ids, next id and `created` come from the file names, the author is `recovered`, and listing does not write the manifest. | `version_manifest_rebuild_by_scan` | V01 | Covered |
| Cache | An external manifest change is seen on the next read, including a change of equal size within the same second. V01 keeps no cache, so every read parses the manifest. | `version_manifest_cache_sees_external_change` | V01 | Covered |
| Storage | The store works over the `VersionStorage` byte-storage trait, so a browser or Android host can supply it (Q34 decided in V01). An in-memory store passes the same save, list and delete cases. | `version_store_runs_on_in_memory_storage` | V01 | Covered |

### [V02](../tasks/V02.md) · Pixel diff

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Diff classes | Both pixels transparent gives transparent and counts nothing. | `version_diff_both_transparent_is_unchanged` | V02 | Covered |
| Diff classes | Identical pixels give gray (r + 2g + b) / 4 with alpha × 90 / 256, and count nothing. Check a fully opaque and a half-transparent pixel. | `version_diff_identical_is_dimmed_gray` | V02 | Covered |
| Diff classes | Transparent in the version and visible now is added, drawn (16, 245, 150). | `version_diff_added_pixel` | V02 | Covered |
| Diff classes | Visible in the version and transparent now is removed, drawn (255, 60, 90). | `version_diff_removed_pixel` | V02 | Covered |
| Diff classes | Visible in both with any channel different is modified, drawn (255, 190, 20). Cover a color change and an alpha-only change. | `version_diff_modified_pixel` | V02 | Covered |
| Counts | changed = added + removed + modified, and total = width × height of the compared area. | `version_diff_counts_are_consistent` | V02 | Covered |
| Sizes | Different sprite sizes compare over (max width, max height). Pixels outside a sprite count as transparent, so a grown canvas reports added pixels. | `version_diff_different_sizes_use_union_area` | V02 | Covered |
| Frames | The frame index is clamped per sprite: frame 5 of a 3-frame version compares its last frame. The result reports the frame asked for (0-based, as the C++ `comparedFrame`), each sprite's clamped frame, and both frame counts. | `version_diff_clamps_frame_per_sprite` | V02 | Covered |
| Flattening | Both frames are flattened with layer visibility, opacity and blend modes before comparing, so a hidden-layer change counts as no change. | `version_diff_compares_flattened_visible_result` | V02 | Covered |
| Color modes | Indexed and grayscale sprites compare by their rendered colors, including an indexed sprite compared with an RGB one. | `version_diff_compares_rendered_colors_across_modes` | V02 | Covered |

### [V03](../tasks/V03.md) · Version commands and restore

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Save Version | Parameters `note` (default empty) and `author` (default `user`) are stored. With the dialog, its text replaces `note`; the entry is limited to 256 characters. The dialog starts with `note` (Q35 decided in V03). | `save_version_command_stores_note_and_author` | V03 | Covered |
| Save Version | An untitled document runs Save As first. Cancelling Save As, or having no UI, saves no version and reports nothing. | `save_version_untitled_requires_save_as` | V03 | Covered |
| Save Version | Success reports "Version #NNNN saved". A snapshot failure reports "Failed to save project version." | `save_version_reports_result` | V03 | Covered |
| Enabled state | All five version commands are enabled only with an open document. | `version_commands_need_an_open_document` | V03 | Covered |
| Version History | An untitled document shows "Please save this document before viewing version history." | `version_history_untitled_shows_save_first` | V03 | Covered |
| Restore | A missing entry or a missing snapshot file fails and leaves the document unchanged. | `restore_version_missing_entry_or_file_fails` | V03 | Covered |
| Restore | Before restoring, an automatic backup version is saved with author `auto` and note "Auto-backup before restoring vNNNN". | `restore_version_saves_auto_backup_first` | V03 | Covered |
| Restore | If the backup fails, restore continues, since it is undoable, and reports "Restored vNNNN (no backup could be saved)" (Q32 decided in V03). | `restore_version_backup_failure` | V03 | Covered |
| Restore | A snapshot that fails to load returns an error, leaves the document unchanged, and keeps the backup version. | `restore_version_load_failure_keeps_document_and_backup` | V03 | Covered |
| Restore | Restore keeps the document's path, including a `.png` path, and leaves it dirty. It is one undoable edit, "Restore vNNNN", that keeps the history (Q32 decided in V03, per RULES §2). Undo returns to the content before the restore. | `restore_version_replaces_content` | V03 | Covered |
| Restore | Success reports "Restored vNNNN (backup vNNNN created)". | `restore_version_reports_backup_id` | V03 | Covered |
| Open copy | Opens the snapshot as a new document named `<title> (vNNNN).<ext>` in the original folder, at a path that does not exist yet (` 2`, ` 3`… is added when it does). The current document is unchanged. | `open_version_copy_creates_new_document` | V03 | Covered |
| Open copy | The copy is not read-only: it can be edited and saved at its path (Q35 decided in V03). | `open_version_copy_read_only` | V03 | Covered |
| Open copy | A missing entry or file reports "Failed to open version as copy." | `open_version_copy_missing_fails` | V03 | Covered |
| Ids | Restore, open and delete ignore an id of 0 or below. | `version_commands_ignore_non_positive_ids` | V03 | Covered |

### [V04](../tasks/V04.md) · Save Version dialog and History window

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| List | Each row reads `vNNNN MM-DDTHH:MM - note`, or `vNNNN MM-DDTHH:MM` with no note, and shows the whole note, as the code does; the details line cuts a note longer than 36 characters to 33 plus "...". The newest version is selected on opening. | `version_history_list_labels_and_selection` | V04 | Covered |
| Diff panels | The three panels are titled "vNNNN [Fk]", "Now [Fk]" and "Diff (Npx)", and the details label shows the changed percentage and `+added/-removed/~modified`. | `version_history_diff_panel_titles` | V04 | Covered |
| Frame stepper | Starts at the current frame and shows `n / N` over the largest of 1 and the two frame counts, wraps at both ends, is disabled when that count is 1, and clamps the frame when a version is selected. | `version_history_frame_stepper_wraps` | V04 | Covered |
| Diff cache | Holds one loaded snapshot and up to 32 diffs keyed by version, frame and document revision, evicting the oldest first. Reloading the list, as after a delete, clears it. | `version_history_diff_cache_evicts_oldest` | V04 | Covered |
| Live document | The "Now" panel uses the current unsaved state; an edit shows on the next draw, and each version is compared with its own snapshot. | `version_history_uses_unsaved_state` | V04 | Covered |
| Buttons | Restore asks "Restore version #NNNN? Current unsaved changes will be backed up automatically before restoring." and closes the window on success with the restore message; a failure reports "Failed to restore version." and keeps it open. Cancel changes nothing. The restore is one undo step. | `version_history_restore_confirms`, `version_history_confirmations` | V04 | Covered |
| Buttons | Delete asks "Are you sure you want to delete version #NNNN?" and removes the row on success; a failure is shown in the window. Cancel changes nothing. | `version_history_delete_confirms`, `version_history_confirmations` | V04 | Covered |
| Buttons | Open Copy opens a new tab and closes the window, as the code does; a failure reports "Failed to open version as copy.". Close and Escape close the window, and Escape first cancels an open question. | `version_history_open_copy_and_close` | V04 | Covered |
| Empty | A saved document with no versions shows an empty list, "No versions saved for this file yet." and the action buttons disabled. An untitled document reports "Please save this document before viewing version history.". | `version_history_empty_store`, `version_menu_items_and_shortcut` | V04 | Covered |
| Save dialog | The Save Version dialog's entry starts with the `note` parameter (empty from the menu) and accepts up to 256 characters; OK or Enter saves, Cancel or Escape saves nothing, and a failure reports "Failed to save project version.". | `save_version_dialog_entry_limits`, `save_version_dialog_saves_on_enter_and_cancels_on_escape` | V04 | Covered |
| Menus | File > Save Version... (Ctrl+Alt+S, Cmd+Alt+S on macOS) and File > Version History... exist, and the shortcut opens the dialog. | `version_menu_items_and_shortcut` | V04 | Covered |

## Session recorder

### [R01](../tasks/R01.md) · Recorder core

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Preferences | Defaults are enabled, screenshots on and a 1000 MB limit. A limit below 50 MB acts as 50. | `recorder_preferences_defaults_and_minimum` | R01 | Covered (`crates/pixelee-recorder/tests/recorder.rs`) |
| Session folder | No folder is created until the first event. The folder is named from local time `YYYYMMDD-HHMMSS`, with `-2`, `-3` and so on when the name exists. | `recorder_creates_session_folder_lazily_with_unique_name` | R01 | Covered (`crates/pixelee-recorder/tests/recorder.rs`) |
| Session folder | A folder creation failure stops recording for the rest of the run without retrying or panicking. | `recorder_folder_failure_disables_recording` | R01 | Covered (`crates/pixelee-recorder/tests/recorder.rs`) |
| Pruning | Before a new session, the oldest folders by name are deleted until the total is within the limit. Q36: only session-named folders are deleted; the original deletes any folder. | `recorder_prunes_oldest_sessions_to_limit` | R01 | Covered (`crates/pixelee-recorder/tests/recorder.rs`) |
| Event lines | Every line is one JSON object with `type`, `t` (milliseconds since start, never decreasing) and `time` (local HH:MM:SS), and is flushed when written. | `recorder_lines_have_type_time_and_monotonic_t` | R01 | Covered (`crates/pixelee-recorder/tests/recorder.rs`) |
| Event schema | Each event type in the inventory's table writes its listed fields, and omits optional fields when empty: `mods` when no modifier is held, `repeat` unless above 0, `char` unless printable. | `recorder_event_fields_match_schema` | R01 | Covered (`crates/pixelee-recorder/tests/recorder.rs`) |
| Text input | `char` is written only for code points of 32 and above; non-ASCII becomes "?". Q36: typed text is still recorded. | `recorder_char_field_rules` | R01 | Covered (`crates/pixelee-recorder/tests/recorder.rs`) |
| Off state | While off, no events or screenshots are written and a pending screenshot is cleared. `recorder_off` is written only if a session file is open; `recorder_on` opens a session if needed. | `recorder_off_writes_nothing` | R01 | Covered (`crates/pixelee-recorder/tests/recorder.rs`) |
| Screenshots | A screenshot is due 150 ms after a trigger, at most one per 500 ms, and a note forces one. Use an injected clock. | `recorder_screenshot_timing_rules` | R01 | Covered (`crates/pixelee-recorder/tests/recorder.rs`) |
| Screenshots | Screenshots are written as numbered PNGs (`shots/NNNNNN.png`) on a worker thread. The `shot` event names the file, reason and size, and the file has a valid PNG signature. | `recorder_screenshots_are_numbered_pngs` | R01 | Covered (`crates/pixelee-recorder/tests/recorder.rs`) |
| Screenshot queue | The queue holds 8. A ninth pending shot is dropped. Q36: a dropped shot writes no event and takes no number. | `recorder_screenshot_queue_limit` | R01 | Covered (`crates/pixelee-recorder/src/recorder.rs`) |
| Shutdown | A normal stop drains the queue and writes `session_end` last. | `recorder_shutdown_drains_and_ends_session` | R01 | Covered (`crates/pixelee-recorder/tests/recorder.rs`) |
| Robustness | A write error, including a full disk, is ignored without panicking; a crash leaves at most one truncated last line, and a reader skips it. | `recorder_write_errors_are_ignored` | R01 | Covered (`crates/pixelee-recorder/tests/recorder.rs`) |
| Gating | A non-empty `PIXELEE_UITEST_DIR` blocks recording unless `PIXELEE_RECORD=1`. While blocked, toggling still saves the preference. | `recorder_blocked_under_test_harness_unless_forced` | R01 | Covered (`crates/pixelee-recorder/tests/recorder.rs`) |
| Reader | The session summary tool lists sessions, prints notes with the 25 events before each, hides drag samples with `--no-drag`, and skips lines that fail to parse. | `recorder_summary_lists_notes_with_context` | R01 | Covered (`crates/pixelee-recorder/tests/recorder.rs`) |
| Replay | Replaying a recording is not part of the original. Q37 decided: the port does not add it. | `recorder_replay` | R01 | Not ported (Q37: no replay) |

### [R02](../tasks/R02.md) · Editor observer stream and undo labels

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Undo labels | Every committed edit has a label, and undo and redo report it. Cover a paint stroke, a layer command and a scripted transaction. | `edit_history_steps_have_labels` | R02 | Covered |
| Command events | Each executed command reports its id, name and parameters; a cancelled command is marked cancelled. | `observer_reports_commands_and_cancellation` | R02 | Covered |
| Edit events | Each committed edit reports its undo label once. A gesture with many pointer events reports one edit. | `observer_reports_one_edit_per_gesture` | R02 | Covered |
| Site events | Changing the document, layer, frame or tool reports a site event with file, size, layer, frame (1-based) and tool. Repeating the same site reports nothing. | `observer_deduplicates_site_events` | R02 | Covered |
| Active document | Only the active document's edits are reported, and the observer follows the active document when it changes. | `observer_follows_active_document` | R02 | Covered |
| Lifetime | Closing a document or editor while observed is safe, and later events do not refer to it. | `observer_survives_closed_document_and_editor` | R02 | Covered |
| Undo labels | Layer, frame, cel and tag commands take LibreSprite's transaction names; a group is "New Group". | `layer_and_frame_commands_take_libresprite_labels` | R02 | Covered |
| Undo labels | Session commands have default labels (New Layer, New Frame, Layer Visibility, Show All Layers, Sprite Size, Frame Duration, Paste); a caller's label wins; the first label names an unnamed gesture; a no-op records nothing. | `observer::tests::session_commands_have_default_labels`, `observer::tests::labels_scope_to_their_edits` | R02 | Covered |
| Edit events | Only the latest 64 labels are kept between two reads. | `observer::tests::only_the_latest_labels_are_kept` | R02 | Covered |
| Tool and view events | A tool is reported only when it changes. Each editor's first view is a baseline; later changes report zoom, scroll and face; a non-finite zoom is written as null. | `observer::tests::tools_report_only_changes`, `observer::tests::views_report_changes_after_a_baseline_per_editor` | R02 | Covered |
| Event JSON | Events serialise in the recorder's schema without `t` and `time`; parameters keep their order and strings are escaped. | `observer::tests::command_params_keep_their_order`, `observer::tests::json_strings_are_escaped` | R02 | Covered |

### [R03](../tasks/R03.md) · Studio wiring

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Input capture | Presses and releases are `mouse_down` and `mouse_up`, moves with a button held are `drag` (the recorder keeps one per 60 ms), wheel, pinch and key presses are recorded; moves without a button, key releases and double clicks (egui has none) are not. Modifier-only keys change only the modifiers and key repeats count 1, so neither asks for a screenshot. | `recorder_input_filter_rules`, `typed_char_takes_the_next_single_character` | R03 | Covered |
| Widget path | The widget path has up to four levels from the AccessKit tree of the previous frame, outermost first, joined by " > ", skipping unnamed containers. Each level is the role and its label cut to 24 characters plus "..."; egui gives no widget ids. Text-entry contents never appear. | `recorder_widget_path_format` | R03 | Covered |
| View events | Zoom and scroll changes of the active view are polled every 100 ms; the desktop has one canvas, so it is also the one under the pointer. The first sighting records only a baseline. | `recorder_view_events_poll_with_baseline` | R03 | Covered |
| Toggle | Help > Record Session flips the preference, saves it to settings.json, writes `recorder_on` or `recorder_off`, and shows the matching tip in the status line. Its checked state follows the preference. | `toggle_session_recorder_command`, `recorder_prefs_round_trip_through_settings` | R03 | Covered |
| Mark a Problem | Ctrl+Alt+M opens "What did you expect, and what happened instead?" with a 512-character entry. Save or Enter writes a `note` with the site as context and forces a screenshot. Cancel or Escape writes nothing. | `mark_problem_writes_note_and_screenshot` | R03 | Covered |
| Mark a Problem | With recording off it shows "Session recording is off (Help > Record Session)" and no dialog; when blocked it shows "Could not write the note (recording is off)"; without a recorder the three commands are unavailable and do nothing. | `mark_problem_off_and_blocked_messages` | R03 | Covered |
| Folder | Help > Open Session Recordings Folder creates the folder if needed and asks the host to open it. | `open_recordings_folder_creates_it` | R03 | Covered |
| Start and stop order | The recorder starts after the UI test server's frame hook is installed, and stops (writing `session_end`) before the hook is dropped. | `recorder_and_test_server_start_stop_order` | R03 | Covered |
| End to end | A recorded session of a stroke, a key, a wheel zoom, a dispatched command and a note contains the matching events in order, with each `shot` a PNG written by the worker from the captured picture, and nothing after `recorder_off` but `session_end`. This ports `recorder_test.py`; the picture is injected, as reading the window needs a GL context. | `recorder_end_to_end_session`, `screenshots_are_read_back_as_rgba_pictures` | R03 | Covered |

## UI test harness

### [H01](../tasks/H01.md) · Document-state JSON

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Schema | Version 1 with `version`, `uiAvailable`, `sprite` (width, height, frames, 0-based frame, filename) and `layers` (name, kind, visible, editable, active, cel bounds when present), `activeLayer` and `tool`. | `state_json_generic_schema` | H01 | Covered (`crates/pixelee-editor/tests/state_json.rs`) |
| No document | With no open document, `sprite` is null and `layers` is empty. | `state_json_without_document` | H01 | Covered (`crates/pixelee-editor/tests/state_json.rs`) |
| Layer kinds | Group, image and other layers report `group`, `image` and `other`; nested layers are listed in order. | `state_json_layer_kinds` | H01 | Covered (`crates/pixelee-editor/tests/state_json.rs`) |
| Hash | The pixel hash is 16 lowercase hex digits of 64-bit FNV-1a over every pixel value in the rectangle, transparent included, with pixels outside the cel counted as 0 and the cel offset applied. Check against a hand-computed value. | `state_json_pixel_hash_is_fnv1a` | H01 | Covered (`crates/pixelee-editor/tests/state_json.rs`) |
| Headless | The same JSON is available from the CLI without a window, written to a file or to standard output when no file is given. | `state_json_headless_cli_output` | H01 | Covered (`crates/pixelee-studio/tests/batch.rs`) |
| Extensions | A feature, such as Six Surface Studio, can add its own section without changing the generic part. | `state_json_accepts_extension_sections` | H01 | Covered (`crates/pixelee-editor/tests/state_json.rs`) |
| Studio faces | Whether `studio.faces` is an array or keyed by face is decided first. | `state_json_studio_faces_shape` | H01 | Decision needed (Q39) |

### [H02](../tasks/H02.md) · File-protocol test server

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Transport | Q38 is decided: a socket on 127.0.0.1 at a port the system picks, with a 128-bit token in `ready.json` that every request carries. A missing, wrong or short token is refused with "bad token" and the connection closed, so nothing after it runs. | `test_server_transport` | H02 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`) |
| Enablement | The server runs only with `PIXELEE_UITEST_DIR` set and a window, never in batch mode; an empty value counts as unset, and without a window the folder is not created. | `test_server_starts_only_in_gui_with_dir` | H02 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`) |
| Start | Starting creates the folder and its parents and atomically writes `ready.json` with ready true, the process id, the port and the token. | `test_server_writes_ready_file` | H02 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`) |
| Bad commands | An empty, unparseable or non-object line is answered at once with id -1, ok false and "bad json", logged as `bad cmd`, and the connection stays open. A line is complete when it is read, so the file protocol's retry does not apply. | `test_server_rejects_bad_json_lines` | H02 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`) |
| Execution | A valid command runs alone and is answered with its id (-1 when it has none), `ok`, `uiMaxGapMs` and `cursor`, after a settle step (default 60 ms, set with `settle`). A stalled UI frame shows in `uiMaxGapMs`; steady frames during a long command do not. | `test_server_answers_with_id_and_timing` | H02 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`) |
| Errors | An unknown or missing op and a `js` request without code give `ok` false with the listed messages, and the server goes on answering. Missing widgets, unknown keys and screenshots belong to H03. | `test_server_error_replies` | H02 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`) |
| Atomic replies | Each reply is one line written in one call; four clients sending large `state` requests at once each read only whole replies, with their own ids in order, and commands run one at a time. | `test_server_writes_replies_atomically` | H02 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`) |
| Log | `server.log` has a ready line and one begin and one finish line per command, with the id, op and result. | `test_server_log_lines` | H02 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`) |
| Basic ops | `ping`, `state` (with and without a document), `sleep`, `quit` (the window's close, which may prompt; replies first) and `kill` (no reply) behave as listed; an idle server polls less often than a busy one. | `test_server_basic_ops` | H02 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`) |
| Script op | `js` runs JavaScript (replacing `lua`) on the active document as one recorded undo step and returns console output, errors and an ok flag. A script that leaves a modal dialog open ends with ok false and "modal dialog open". Builds without scripting answer with an error. | `test_server_script_op_and_modal_dialog` | H02 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`) |

H02 note: the desktop editor runs the server through a frame hook in `pixelee-ui` (`FrameHook` and `UiHost`), tested in `crates/pixelee-ui/src/desktop/frame_host.rs`, including which dialogs count as modal. The Windows hang watchdog is not ported; `uiMaxGapMs` reports stalls.

### [H03](../tasks/H03.md) · Input injection, widget tree and screenshots

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Native input | By default the window drops the system's pointer, wheel, key, text, touch and pen input while the server runs; `PIXELEE_UITEST_REAL_INPUT=1` keeps it. The reported pointer position is the injected one. | `test_server_ignores_native_input_by_default`, `native_input_is_dropped_while_testing` | H03 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`, `crates/pixelee-ui/src/desktop/frame_host.rs`) |
| Widget tree | `ui` returns the AccessKit tree of the last frame with `cls` (role), `id`, `text`, `value`, `rect`, `screen`, `visible`, `enabled`, and `selected` and `focus` when true, limited by `maxDepth` (default 40), and `all` includes hidden widgets; with `shape` and `screen`. egui has no capture or hover state to report. | `test_server_ui_tree`, `widget_tree_reports_roles_state_and_focus` | H03 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`, `crates/pixelee-ui/src/desktop/frame_host.rs`) |
| Find | `find` by exact `text`, exact `wid` (the node id, since `id` is the request id) or `cls` substring, with `nth`, returns only visible matches in tree order. At least one selector is required. | `test_server_find_selectors` | H03 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`) |
| Pointer ops | `mouse_move`, `mouse_down`, `mouse_up`, `click`, `click_widget`, `double_click` and `wheel` accept a position or selector, a button (left, right, middle) and modifiers, with the listed step timings; a missing widget or unknown button sends no input. | `test_server_pointer_ops`, `injected_events_become_egui_input` | H03 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`, `crates/pixelee-ui/src/desktop/frame_host.rs`) |
| Drag | `drag` interpolates 8 steps per segment (at least 1) through every `via` point, pressing and releasing after three steps. | `test_server_drag_via_points` | H03 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`) |
| Keys | `key` accepts the listed names (with `;`, `.` and `pagedown`); a single uppercase letter adds Shift. `type` sends every character: named keys with their character, newline as Enter, tab as Tab, others as text; a control character is an error and sends nothing. | `test_server_key_and_type`, `injected_events_become_egui_input` | H03 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`, `crates/pixelee-ui/src/desktop/frame_host.rs`) |
| Cursor | `cursor` reports the egui cursor of the last frame from the listed set under `shape`, `custom` for one it does not name, or `outside`. | `test_server_cursor_names`, `cursor_shapes_by_the_test_server_names` | H03 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`, `crates/pixelee-ui/src/desktop/frame_host.rs`) |
| Screenshot | `screenshot` reads the next drawn frame back after 80 ms, writes it opaque to the given path in the format of its extension, and returns its size and scale; a failed save or no picture within 2 seconds fails. | `test_server_screenshot_op`, `screenshots_are_read_back_on_request` | H03 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`, `crates/pixelee-ui/src/desktop/frame_host.rs`) |
| Active cel | `active_cel_screen` returns the active cel's rectangle on the canvas in points and the scale, and nothing without a cel. | `test_server_active_cel_screen`, `active_cel_screen_maps_the_cel_onto_the_canvas` | H03 | Covered (`crates/pixelee-studio/src/uitest/tests.rs`, `crates/pixelee-ui/src/desktop/frame_host.rs`) |
| First click | Injected input bypasses the system, so the first injected click after launch reaches its button. | `test_server_first_click_reaches_target` | H03 | Covered (`crates/pixelee-ui/src/desktop/frame_host.rs`) |

### [H04](../tasks/H04.md) · Ported UI test scripts

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Client | The test client offers the operations of the original Python client, plus `wait_for`, `dismiss_dialogs` and `widgets_with_text`, and isolates the user folder for each run. | `uitest_client_api` | H04 | Ignored (awaiting H04) |
| Runner | One runner executes the headless script suites, the golden checks and every UI test, and exits non-zero on any failure. `--no-ui` skips the UI tests. | `run_all_reports_failures` | H04 | Ignored (awaiting H04) |
| Recorder suite | The 15 checks of `recorder_test.py` pass against the Rust build. | `recorder_suite_port` | H04 | Ignored (awaiting H04) |
| Version suite | New UI tests cover saving, listing, diffing, restoring, opening a copy and deleting a version, since the original has none. | `version_suite` | H04 | Ignored (awaiting H04) |
