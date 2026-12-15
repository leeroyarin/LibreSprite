# A07 scripting data API coverage

[Task card](../tasks/A07.md) · [Scripting runtime](../../../crates/pixelee-scripting/src/lib.rs) · [Sprite/data bindings](../../../crates/pixelee-scripting/src/sprite.rs) · [Commands](../../../crates/pixelee-scripting/src/command.rs) · [Storage](../../../crates/pixelee-scripting/src/storage.rs)

| Feature / branch | Passing test |
| --- | --- |
| Frozen `ColorMode` constants, constructors (`App`, `Sprite`, `PixelColor`, `Selection`, `Command`), non-constructible guards (`Document`, `Layer`, `Cel`, `Frame`, `Image`, `Palette`), global aliases (`sprite`, `pixelColor`, `command`), `activeDocument.close()` | `api::globals_constructors_and_colormode_freeze` |
| `PixelColor` / `app.pixelColor` (`rgba` default alpha 255, `graya` default alpha 255, channel extractors) | `api::pixel_color_rgba_and_graya_defaults_and_channels` |
| `Sprite` (`width`/`height` setters, `resize`, `crop`, `colorMode`, `filename`, `layer`, explicit file-host error on `save`/`saveAs`/`loadPalette`), `Layer` getters/setters (`name`, `isVisible`, `isEditable`, `opacity`, flags, `celCount`, `cel`, `createCel`), `Cel` getters/setters (`x`, `y`, `zIndex`, `opacity`, `setPosition`), `Image` (`getPixel`, `putPixel`, `clear`, `getImageData`, `putImageData`, `getPNGData`), `Palette` (`length` resize, `get`, variadic `set`) | `api::sprite_layer_cel_image_and_palette_mutations` |
| `Frame` & `Tag` APIs (`addFrame`, `frame(i).duration`, `removeFrame`, `addTag`, `tag(i)`, `removeTag`) and `Command` (`setParameter`, `clearParameters`, `info`, `NewFile`, `NewLayer`, `DuplicateLayer`, `RemoveLayer`, `NewFrame`, `RemoveFrame`, `Goto*Frame`, `ChangePixelFormat`, `MaskAll`, `DeselectMask`) | `api::frame_tag_and_command_apis` |
| `Selection` (`select`, `selectAll`, `deselect`, `reselect`, `invert`, `contains`, `bounds`), `storage` (`get` null-on-missing, `set(value, key, domain?)`, domain normalization & CLI seeding, `unload`, `decodeBase64`), and events (`onEvent` auto-registration, `"init"`, multi-arg event dispatch) | `api::selection_storage_and_event_handler_apis` |
| Explicit `setEventHandler` priority over `onEvent` and rollback on uncaught `"init"` error | `api::explicit_set_event_handler_wins_over_on_event_and_errors_roll_back` |
| `app.critical`, nested `app.transaction` rollback preserving outer edits, and async transaction rejection | `api::nested_transactions_critical_and_rollback` |
| Bundled LibreSprite reference scripts (`Random.js`, `white_to_alpha.js`, `outline.js` on multi-frame RGBA and Indexed) | `api::reference_scripts_random_white_to_alpha_and_outline` |
| Studio editor session bridge: one undo step per successful script, rollback on exception, CLI `--set`/`--script` parity | `pixelee_studio::scripting::tests::scripts_commit_once_and_failed_scripts_leave_the_session_intact`, `batch::scripts_receive_storage_and_edit_native_sprite_pixels` |
| `Command::NewFile` initial cel, `"color-mode"`, `"background"` (`transparent`/`white`/`black`), and invalid parameter guards | `api::new_file_creates_initial_cel_and_supports_color_mode_and_background_options` |
| Group layers, linked-cel read/write through source, indexed PNG encoding, boundary errors, and URL-safe/invalid/malformed-padding/array `storage` cases | `api::group_layers_linked_cels_and_edge_cases` |
| Script size limit, promise rejection/pending errors (including async `onEvent`), no-sprite transaction guard, and structural (`NewLayer`/`NewFrame`) transaction rollback | `api::error_paths_limits_promises_and_transaction_rollback_of_structure` |
| `image.getPNGData()` CRC32/Adler-32/multi-block DEFLATE (>65KB) and RGBA/Indexed PNG round-trip decode via `pixelee-codecs` | `pixelee_studio::scripting::tests::image_get_png_data_decodes_pixel_exact_through_png_codec` |

## A09 scripting host API coverage

[Task card](../tasks/A09.md) · [Host APIs](../../../crates/pixelee-scripting/src/host_api.rs) · [Permissions](../../../crates/pixelee-scripting/src/permissions.rs) · [Platform trait](../../../crates/pixelee-scripting/src/platform.rs) · [Event loop](../../../crates/pixelee-scripting/src/runtime.rs) · [Desktop host](../../../crates/pixelee-studio/src/scripting/native.rs) · [Grant store](../../../crates/pixelee-studio/src/scripting/grants.rs) · [Prompt and running indicator](../../../crates/pixelee-ui/src/desktop/script_run.rs)

| Feature / branch | Passing test |
| --- | --- |
| `/// permission` header parsing (case, unknown names, end of the header), and the denial message for every gated call (`fs`, `fetch`, `storage.fetch`, `child_process`, `HTTPServer`, `app.launch`, `fs.shareFile`) | `host::permissions_are_read_from_the_header`, `host::denied_calls_fail_with_the_permission_message` |
| `fs.readFile` (text and binary), `writeFile`, `stat`, `listDir`, `copyFile`, `deleteFile` relative to the script folder, their errors, and `getCurrentPath`, `getExecutablePath`, `getCachePath` | `host::fs_reads_writes_and_lists_relative_to_the_script`, `host::fs_reports_errors_and_platform_paths` |
| `setTimeout`, `setInterval`, `clearTimeout`, `clearInterval` order, argument coercion and clearing, and `app.yield` | `host::timers_fire_in_order_and_clear` |
| `console.verbose`, `console.assert`, `LS.version` and `LS.package` | `host::console_extras_and_ls` |
| `fetch` request building (method, string and binary bodies, default `User-Agent` and `Content-Type`), the response object (`ok`, `status`, `statusText`, `headers`, `text`, `json`, `arrayBuffer`, single use), `Headers`, invalid URLs and failures | `host::fetch_sends_requests_and_builds_responses`, `host::fetch_failures_reject_and_headers_behave_like_libresprite` |
| `child_process.exec` and `spawn`, `Process.pid`, `exitCode` and `kill`, argument validation, and hosts without processes | `host::child_process_exec_spawn_and_unsupported` |
| `HTTPServer` options, handlers per method, the response mapping (string, bytes, null, number, object, JSON, thrown error), default headers, virtual files, `port`, `error`, bad and taken ports, static files only with `fs.read`, and runs that last until the server stops | `host::http_server_routes_requests_to_handlers`, `host::http_server_static_root_needs_fs_read_and_the_run_ends_with_the_server` |
| `storage.save`, `storage.load`, `storage.fetch` and its `_fetch` event | `host::storage_saves_loads_and_fetches` |
| Runs settle (promises, timers, operations, servers), cancel, clean-up at the end, and async `app.transaction` commit and rollback | `host::runs_settle_before_ending_and_clean_up`, `api::nested_transactions_critical_and_rollback` |
| Desktop `fetch` through `curl` (status, reason, headers, binary body, methods sent as GET, abort, refused connection), `curl` arguments and exit codes, response header parsing | `pixelee_studio::scripting::native::tests::fetch_runs_curl_against_a_server`, `pixelee_studio::scripting::native::tests::curl_arguments_and_headers_parse_like_libresprite` |
| Desktop `exec` (merged output, exit code, 1 MiB limit, abort, missing program) and `spawn` (pid, exit code, kill) | `pixelee_studio::scripting::native::tests::exec_collects_output_and_spawned_processes_can_be_killed` |
| Desktop HTTP server: static and virtual files, MIME types, path traversal, query and path decoding, chunked bodies, `HEAD`, default headers replaced by the response's, bad requests, one server per port, stop | `pixelee_studio::scripting::native::tests::servers_route_static_files_and_requests` |
| Desktop paths, `storage` folder and worker threads | `pixelee_studio::scripting::native::tests::paths_come_from_the_system` |
| Grant store (`script_permissions.json`, per script, unknown names and damaged files) and the batch auto-grant warning | `pixelee_studio::scripting::grants::tests::grants_persist_per_script_and_ignore_unknown_names`, `pixelee_studio::scripting::grants::tests::headless_runs_grant_what_they_ask_for_with_a_warning`, `batch::batch_scripts_are_granted_what_they_ask_for_and_settle` |
| Off-thread runs with the native host, refused calls without grants, and Cancel | `pixelee_studio::scripting::desktop::tests::runs_settle_off_thread_with_the_native_host`, `pixelee_studio::scripting::desktop::tests::a_cancel_stops_a_run_that_would_never_end` |
| Desktop permission prompt (missing permissions checked at first, OK grants the checked ones, Escape dismisses), running indicator, result applied as one undo step, errors and cancels in the status bar, and `modal_open` while either is shown | `pixelee_ui::desktop::script_run::tests::runs_ask_for_missing_permissions_then_apply_as_one_undo_step`, `pixelee_ui::desktop::script_run::tests::granted_scripts_start_at_once_and_errors_and_cancels_reach_the_status`, `pixelee_ui::desktop::script_run::tests::escape_dismisses_the_prompt_without_running`, `pixelee_ui::desktop::frame_host::tests::modal_open_covers_each_blocking_dialog` |

## A08 resident script environments coverage

[Task card](../tasks/A08.md) · [Resident environment](../../../crates/pixelee-scripting/src/lib.rs) · [Scripting thread](../../../crates/pixelee-studio/src/scripting/thread.rs) · [Desktop runner](../../../crates/pixelee-studio/src/scripting/desktop.rs)

| Feature / branch | Passing test |
| --- | --- |
| Globals, closures and the event handler survive between separate events of one script | `env::globals_and_closures_survive_between_events`, `pixelee_studio::scripting::thread::tests::a_script_keeps_its_globals_between_events_and_others_keep_theirs` |
| Scripts on the shared thread keep their own globals | `env::scripts_keep_their_own_globals`, `pixelee_studio::scripting::thread::tests::a_script_keeps_its_globals_between_events_and_others_keep_theirs` |
| Each event works on the document it is sent with, and on none when there is none; the run's own document is not kept | `env::each_event_sees_the_document_it_is_dispatched_against`, `pixelee_studio::scripting::thread::tests::each_event_works_on_the_document_it_is_sent_with` |
| Each event starts on the layer it is sent with, or on the top visible layer without one; headless targets start without the editor's layer | `env::each_event_sees_the_layer_it_is_dispatched_with`, `pixelee_studio::scripting::thread::tests::a_target_takes_the_current_layer_unless_headless` |
| Event arguments keep their string, number and boolean values | `pixelee_studio::scripting::thread::tests::event_arguments_keep_their_types_and_values` |
| An event settles its promises and timers before it answers, and a rejected or pending promise fails it | `env::an_event_settles_its_promises_and_timers_before_it_returns`, `env::an_event_reports_how_its_handler_promise_ended` |
| A failing event ends with its error and the script stays loaded; a failed run keeps what it set up, as in LibreSprite | `env::errors_end_the_event_but_keep_the_script`, `pixelee_studio::scripting::thread::tests::a_failed_run_keeps_what_it_set_up` |
| A failed event drops the timers it started and every activation releases its edit host | `env::a_failed_event_drops_its_pending_work`, `env::an_event_releases_its_edit_host_when_it_ends` |
| Events without a handler change nothing | `env::events_without_a_handler_change_nothing` |
| Later events keep the script's permissions | `env::later_events_keep_the_script_permissions` |
| Cancelling an event stops it and what it started; the script stays usable | `env::a_cancelled_event_stops_and_the_script_stays_usable`, `pixelee_studio::scripting::thread::tests::a_cancelled_event_leaves_the_script_loaded` |
| An unfinished transaction keeps the script busy; a rerun or a forget is then refused with LibreSprite's "Script has pending critical work, re-run it later" and the running instance keeps working; app exit drops it anyway | `env::an_unfinished_transaction_keeps_the_script_busy`, `pixelee_studio::scripting::thread::tests::pending_critical_work_blocks_a_rerun_and_a_forget` |
| One thread runs every script, off the caller's thread | `pixelee_studio::scripting::thread::tests::one_thread_runs_every_script` |
| A rerun replaces the script's environment | `pixelee_studio::scripting::thread::tests::a_rerun_replaces_the_environment` |
| Forgetting a script drops its environment; events for a script that is not loaded fail | `pixelee_studio::scripting::thread::tests::forgetting_a_script_drops_its_environment` |
| Runs without a script file (the UI test server's `js` op) are not kept | `pixelee_studio::scripting::thread::tests::runs_without_a_file_are_not_kept` |
| Requests never block the caller, queue behind a running activation and are answered in order | `pixelee_studio::scripting::thread::tests::requests_queue_behind_a_running_activation_in_order` |
| A stop cancels the running activation, overtakes queued requests and answers them with an error | `pixelee_studio::scripting::thread::tests::a_stop_cancels_the_running_activation_and_answers_the_queue`, `pixelee_studio::scripting::thread::tests::a_stop_cancels_a_running_event` |
| A result for a document closed while its script ran is dropped | `pixelee_ui::desktop::script_run::tests::a_result_for_a_closed_document_is_dropped` |
| Desktop runs and Cancel go through the scripting thread with the native host | `pixelee_studio::scripting::desktop::tests::runs_settle_off_thread_with_the_native_host`, `pixelee_studio::scripting::desktop::tests::a_cancel_stops_a_run_that_would_never_end` |
| Batch runs keep their grants, settle and save through the scripting thread | `batch::batch_scripts_are_granted_what_they_ask_for_and_settle` and the other batch script tests |

## A11 script dialogs coverage

[Task card](../tasks/A11.md) · [Dialog model](../../../crates/pixelee-scripting/src/dialog.rs) · [Desktop dialogs](../../../crates/pixelee-ui/src/desktop/script_run/dialog.rs) · [Scripting thread](../../../crates/pixelee-studio/src/scripting/thread.rs)

| Feature / branch | Passing test |
| --- | --- |
| `app.createDialog(id)` builds a dialog that opens when the activation ends, with `title`, rows from `addBreak` (no empty rows) and `addEntry`/`addIntEntry` labels named `<id>-label` | `dialog::a_dialog_opens_when_the_run_ends_with_its_rows` |
| Every widget starts as in LibreSprite: label, text box, button, link label, check box, entry (max size 40), int entry, dropdown, list box, slider (value kept in range), image view, palette list box, colour | `dialog::every_widget_starts_as_in_libresprite` |
| Property setters are silent and clamp like LibreSprite (int entry and slider value, slider range) | `dialog::widget_properties_read_and_set_silently` |
| Dropdown `addOption` (the first is selected and reported as `_change`), `removeOption`, `clear`, `selected`, `value`; list box `add`, `remove`, `selectedIndex`, `selected`; palette list `addPalette` | `dialog::dropdowns_list_boxes_and_palette_lists_follow_libresprite` |
| `get(id)` returns the same object as `add…`; ids can be given only to widgets without one and do not register for `get` | `dialog::get_returns_the_same_widget_and_ids_follow_libresprite` |
| `putImageData` takes RGBA data of `width * height * 4` bytes and refuses other sizes with LibreSprite's message | `dialog::image_views_take_rgba_data_of_the_right_size` |
| User input becomes `_change`, `_click` and `_resize, width, height` events, updates the values the script reads and `width`/`height`, and is stored under the widget id | `dialog::input_becomes_events_and_values_the_script_sees_and_stores` |
| Input that does not fit a widget, or for an unknown dialog, raises nothing | `dialog::input_that_does_not_fit_raises_nothing` |
| Closing by the user raises `<id>_close` and ends further input | `dialog::closing_by_the_user_raises_close_and_ends_input`, `pixelee_ui::desktop::script_run::dialog::tests::the_close_button_tells_the_script_and_closes_the_window` |
| An update sends only what the script set, never values the user entered or the script only read | `dialog::a_handler_update_sends_only_what_the_script_set` |
| Widgets added after a dialog opened are not shown; `canClose = false` removes the close button | `dialog::widgets_added_after_opening_are_not_shown` |
| `dialog.close()` closes it, a dialog closed before it opened never shows, and dialogs close with their environment | `dialog::the_script_closes_its_dialogs_and_they_close_with_its_environment` |
| Dialogs built before an error still open | `dialog::dialogs_built_before_an_error_still_open` |
| Batch runs build dialogs that are never shown | `dialog::headless_dialogs_are_built_but_never_shown` |
| Dialog input runs on the scripting thread against the document sent with it; input for a forgotten script runs nothing and forgetting closes its dialogs | `pixelee_studio::scripting::thread::tests::a_dialog_answers_input_on_the_thread_against_the_document_sent` |
| Only loaded scripts with a window show dialogs; a rerun closes the old dialogs | `pixelee_studio::scripting::thread::tests::only_loaded_scripts_with_a_window_show_dialogs` |
| The desktop opens, updates and closes windows as scripts say | `pixelee_ui::desktop::script_run::dialog::tests::dialogs_open_update_and_close_as_their_scripts_say` |
| A button click goes to the owning script and its result is one undo step; opening reports the window size | `pixelee_ui::desktop::script_run::dialog::tests::a_click_goes_to_its_script_and_the_result_is_one_undo_step` |
| Typing (limited to the entry's max size) and checking send changes in order, check box change before click | `pixelee_ui::desktop::script_run::dialog::tests::typing_and_checking_send_changes_in_order` |
| Waiting changes of one widget merge, a closed dialog's waiting input is dropped, and input goes one activation at a time | `pixelee_ui::desktop::script_run::dialog::tests::waiting_changes_of_one_widget_merge_and_input_goes_one_at_a_time` |
| A slider drag is one undo step | `pixelee_ui::desktop::script_run::dialog::tests::a_slider_drag_is_one_undo_step`, `script_control::results_during_a_control_gesture_are_one_undo_step`, `script_control::results_outside_a_control_gesture_are_steps_of_their_own` |
| Errors reach the status bar and results for a closed document are dropped | `pixelee_ui::desktop::script_run::dialog::tests::errors_reach_the_status_and_results_for_closed_documents_are_dropped` |
| Dialog input waits for a script run, and a run waits for dialog input | `pixelee_ui::desktop::script_run::dialog::tests::input_waits_for_a_script_run_and_a_run_waits_for_input` |

## A12 grouped script undo coverage

| Behaviour | Tests |
| --- | --- |
| Undo moves one step, whole-action undo the remaining applied steps, matching redo at both levels | `script_undo::undo_moves_one_step_and_undo_action_the_rest`, `dialog::tests::a_handler_result_is_one_action_of_the_steps_the_script_marked` |
| Whole-action undo and redo stop at manual changes and at the next action; actions get distinct IDs | `script_undo::whole_action_undo_and_redo_stop_at_other_changes` |
| Newer changes block whole-action undo; a new change drops undone steps (branching) | `script_undo::newer_changes_block_whole_action_undo`, `dialog::tests::newer_changes_disable_whole_action_undo_with_an_explanation` |
| Other undone changes block whole-action redo | `script_undo::redo_waits_for_other_undone_changes_first` |
| Unlabeled steps take the action name; empty steps and unchanged results record nothing | `script_undo::unlabeled_steps_take_the_action_name_and_empty_steps_are_left_out` |
| A slider drag is one step of one action; an open gesture is recorded before an action | `script_undo::a_control_drag_is_one_step_of_one_action`, `script_undo::a_gesture_open_when_an_action_arrives_is_recorded_first`, `dialog::tests::a_slider_drag_is_one_undo_step` |
| `app.beginStep` ends the step before it; text, missing, `undefined` and `null` labels; no document | `steps::begin_step_ends_the_step_before_it`, `steps::a_step_label_is_text_and_a_missing_one_is_none`, `steps::without_a_document_begin_step_does_nothing` |
| Each activation starts with no steps; events hand back their own steps | `steps::a_run_without_steps_marks_none_and_each_activation_starts_afresh` |
| Transactions: a throwing one drops its steps, a successful one keeps them | `steps::a_failed_transaction_drops_the_steps_begun_inside_it`, `steps::steps_inside_a_successful_transaction_stay` |
| Errors: a failed activation hands back no steps | `steps::a_failed_activation_hands_back_no_steps` |
| Runs, events and dialog input carry steps through the scripting thread | `thread::tests::runs_events_and_dialog_input_hand_back_the_steps_they_marked` |
| Dialog controls: order, enabled and disabled states, the dialog stays open | `dialog::tests::the_dialog_undo_controls_undo_by_step_and_whole_and_skip_disabled_ones` |
| Dialog controls follow the edited document; a closed document is reported | `dialog::tests::undo_controls_follow_the_document_the_action_changed` |
| Tooltips name the step and the reason a control is disabled | `dialog::tests::undo_tips_name_the_step_and_why_a_control_is_disabled` |
| Controls wait while the script works | `dialog::tests::undo_controls_wait_while_the_script_works` |
| Ctrl+Alt+Z and Ctrl+Alt+Shift+Z as key events | `dialog::tests::ctrl_alt_z_and_ctrl_alt_shift_z_undo_and_redo_the_whole_action` |
| Script runs are recorded as actions named after the file and become their dialogs' latest action | `script_run::tests::runs_ask_for_missing_permissions_then_apply_as_one_undo_step`, `dialog::tests::a_script_run_becomes_the_latest_action_of_its_dialogs` |
| Not covered: a check by eye in a running desktop build | — |

## A13 script tools coverage

| Behaviour | Tests |
| --- | --- |
| Options must be an object; no host or no document throws LibreSprite's messages | `tools::options_must_be_an_object_and_need_a_host_and_a_document` |
| Gesture options are checked in LibreSprite's order: frame, layer, tool, ink, brush type, size, angle, pattern and image, opacity, coordinates, tolerance | `tools::gesture_options_are_checked_in_libresprites_order` |
| `stroke` checks its freehand tool and its points, including pressure | `tools::stroke_checks_its_tool_and_points` |
| `text` checks its own options before the target; hidden and locked layers | `tools::text_checks_its_own_options_before_the_target` |
| Hidden and locked layers fail after the options | `tools::hidden_and_locked_layers_fail_after_the_options` |
| LibreSprite's pointer events for each method; the active tool for `stroke`; truncated numbers; the current layer and frame | `tools::gestures_send_libresprites_pointer_events` |
| Options reach the host; values of the wrong type are ignored; an image brush takes a cel image | `tools::gesture_options_reach_the_host` |
| `text` resolves its font against the script's folder | `tools::text_resolves_its_font_against_the_script_folder` |
| Each call is its own undo step named after the tool | `tools::each_call_is_an_undo_step_of_its_own`, `scripting::tools::tests::scripted_calls_draw_with_the_presets_and_undo_one_call_at_a_time` |
| Calls join transactions and `app.beginStep` steps; a rolled-back transaction rolls the join back | `tools::calls_join_transactions_and_marked_steps` |
| Unchanged and failed calls make no step; long loops keep the 64-step limit | `tools::unchanged_and_failed_calls_make_no_step`, `tools::many_calls_keep_the_history_limit` |
| `tools` can be replaced, as LibreSprite assigns it | `tools::the_tools_object_can_be_replaced_as_in_libresprite` |
| Events use the tool host of their activation, and throw without one | `tools::events_use_the_tool_host_of_their_activation` |
| Line, filled rectangle, and outline and filled ellipses match the same manual gesture pixel for pixel | `scripting::tools::tests::shapes_match_the_same_manual_gesture` |
| A curve matches a drag and two clicks | `scripting::tools::tests::a_curve_matches_a_drag_and_two_clicks` |
| Strokes use the captured brush and the script's brush and color | `scripting::tools::tests::strokes_use_the_presets_and_the_script_options` |
| Inks map to paint inks or must be the tool's own; `paint_copy` replaces opaque pixels | `scripting::tools::tests::inks_map_to_paint_inks_or_must_be_the_tools_own` |
| Strokes draw without pixel-perfect; opacity and tolerance reach the tool | `scripting::tools::tests::strokes_draw_without_pixel_perfect_as_libresprites_script_loop`, `scripting::tools::tests::opacity_and_tolerance_reach_the_tool` |
| `fill` tolerance and `contiguous`, matching a manual click | `scripting::tools::tests::fill_takes_its_tolerance_and_contiguous_options` |
| Off-canvas points stop at the edge; view and pick tools change nothing | `scripting::tools::tests::points_off_the_canvas_stop_at_its_edge_and_view_tools_change_nothing` |
| `text` copies the rendered pixels, clipped to the sprite and the selection; a missing font | `scripting::tools::tests::text_copies_into_the_cel_clipped_to_the_sprite_and_selection` |
| Presets capture and apply each tool's settings by ID | `tools::presets::tests::captured_settings_apply_to_fresh_tools_by_id`, `tools::presets::tests::apply_copies_the_ink_and_its_opacity`, `tools::presets::tests::default_presets_start_with_the_pencil_and_libresprite_colors` |
| Desktop runs get the user's tools and colors, and the studio passes them to runs, events and dialog input | `script_run::tests::runs_get_the_tools_and_colors_the_user_has_set`, `scripting::desktop::tests::runs_and_dialog_input_take_the_presets_they_are_given`, `thread::tests::events_and_dialog_input_draw_with_the_presets_of_their_target` |
| Not covered: a check by eye in a running desktop build | — |

## A14 script formats coverage

| Behaviour | Tests |
| --- | --- |
| `registerFormat` usage message and `null` (arrays included), extensions split with empty parts dropped, only `true` booleans count, `new File()` | `formats::register_format_checks_its_spec_and_permissions` |
| Loading formats need fs.read and saving formats fs.write | `formats::loading_and_saving_formats_need_the_file_permissions` |
| Replies and errors settle requests; unknown IDs and `resetWatchdog` print LibreSprite's lines | `formats::replies_settle_requests_and_unknown_ids_are_reported` |
| `onLoad` replies are checked in LibreSprite's order with its messages | `formats::load_replies_are_checked_in_libresprites_order` |
| Replies build one layer with a cel per frame; RGB, GRAYA and subarrays; background without alpha | `formats::load_replies_build_one_layer_with_a_cel_per_frame` |
| Indexed replies keep per-frame palettes and the transparent index | `formats::indexed_replies_keep_palettes_and_the_transparent_index` |
| Saves receive each visible frame in the sprite's format: RGBA, GRAY, INDEXED with palette | `formats::saves_receive_each_frame_rendered_in_the_sprite_format` |
| File bytes arrive as a `Uint8Array` | `formats::byte_event_arguments_arrive_as_uint8_arrays` |
| Dialog input reaches a running activation through its inbox; leftovers are handed back | `formats::inbox_input_reaches_the_running_activation` |
| Codec events carry the request ID, path and bytes | `scripting::formats::tests::codec_events_carry_the_request_the_file_and_its_bytes` |
| The watchdog: no reply times out, `resetWatchdog` keeps a slow codec alive, a wait without resets runs out inside the activation | `scripting::formats::tests::a_codec_that_never_replies_times_out_after_its_activation`, `scripting::formats::tests::reset_watchdog_keeps_a_slow_codec_alive`, `scripting::formats::tests::a_codec_that_waits_without_resetting_runs_out_while_its_loop_waits`, `scripting::formats::tests::sweep_fails_only_requests_whose_watchdog_ran_out` |
| Codec errors, handler errors, byte replies to a load and unreadable files fail the request; a load-only format refuses saves | `scripting::formats::tests::codec_errors_and_handler_errors_fail_the_request` |
| Saves write the reply atomically and check its type; capabilities follow the registration | `scripting::formats::tests::saves_write_the_reply_and_check_its_type` |
| Built-in formats come first; extensions match case-insensitively; registering again replaces | `scripting::formats::tests::built_in_formats_come_first_and_registering_again_replaces` |
| Replies settle a request once | `scripting::formats::tests::replies_settle_their_request_once` |
| Quitting fails every waiting request | `scripting::formats::tests::cancel_all_fails_every_waiting_request` |
| A finished or abandoned request stops its codec and leaves the table, so the next request is served | `scripting::formats::tests::a_finished_or_abandoned_request_stops_its_codec` |
| After a request, input on the codec script's dialogs is delivered as usual | `scripting::formats::tests::dialog_input_after_a_request_reaches_the_script_as_usual` |
| The scripting thread never waits for itself | `scripting::formats::tests::the_scripting_thread_never_waits_for_itself` |
| `c_array.js`'s export dialog opens during the save, outlasts the watchdog, and its Export input finishes the save | `scripting::formats::tests::dialog_input_reaches_a_codec_that_waits_for_it` |
| `ppm.js` saves the first frame as PPM and PGM and opens both through batch | `script_formats::ppm_js_saves_the_first_frame_and_opens_ppm_and_pgm` |
| `ppm.js` reads header comments and reports truncated and foreign files | `script_formats::ppm_js_reads_header_comments_and_reports_bad_files` |
| `c_array.js` round trips with default and stored options (RGB565, little-endian, per frame) | `script_formats::c_array_js_round_trips_with_stored_options` |
| Unregistered extensions fail as before | `script_formats::extensions_without_a_registered_format_still_fail_as_before` |
| Desktop pickers, the Open picker included, list the formats that open or save | `script_format::tests::the_pickers_list_the_formats_that_open_or_save` |
| A slow desktop request does not hold up the others | `script_format::tests::a_slow_codec_does_not_hold_up_the_others` |
| Desktop Open waits for the codec, then adds the document and records it as recent; errors open nothing; other files open as before | `script_format::tests::opening_waits_for_the_codec_then_adds_the_document`, `script_format::tests::a_codec_error_is_shown_and_opens_nothing`, `script_format::tests::other_files_open_as_before` |
| Desktop Export and Repeat Last Export send the sprite to the codec | `script_format::tests::exports_send_every_frame_to_the_codec_and_repeat` |
| Not covered: a check by eye in a running desktop build, and boot-time registration (A15) | — |

## A15 Scripts menu and boot coverage

| Behaviour | Tests |
| --- | --- |
| `///listen` lines are read as LibreSprite's `scanScript` reads them: only the leading `///` block, keys without case, a space after the slashes, empty events from double spaces, non-scripts and folders refused | `scripting::scripts::tests::listen_lines_are_read_as_libresprite_reads_them` |
| Names sort as LibreSprite's `compare_filenames`: numbers by value, no case, shorter first | `scripting::scripts::tests::names_compare_as_libresprite_compares_file_names` |
| Scans list folders first, the user folder before the bundled one, skip other files, collect each script's events, and replace the hooks | `scripting::scripts::tests::scans_list_folders_first_and_collect_listen_hooks` |
| Install copies a script into the folder, creating it, and installing a script from the folder keeps it | `scripting::scripts::tests::installs_copy_the_script_into_the_folder` |
| Bundled scripts are found in the install layouts beside the executable | `scripting::scripts::tests::bundled_scripts_sit_beside_the_executable` |
| An event loads a listening script once per scan; a script that fails to load gets no event; a rescan loads it again; lookups canonicalize the path | `scripting::scripts::tests::events_load_listening_scripts_once_per_scan` |
| Batch runs raise `app_boot` for listening user scripts before other options, grant their permissions with a warning once, and leave other scripts alone | `script_menu::batch_runs_raise_app_boot_for_listening_user_scripts_first` |
| The bundled `ppm.js` beside the program registers at startup, so `--save-as out.ppm` writes PPM bytes; batch runs do not create the user scripts folder | `script_menu::bundled_formats_beside_the_executable_register_at_startup` |
| Desktop startup builds the menu and queues `app_boot` | `script_menu::tests::startup_builds_the_menu_and_queues_app_boot` |
| Desktop boot events run each script first through the permission prompt, then reach it; a cancelled prompt or failed run drops that script's event; loaded scripts are not run again | `script_menu::tests::boot_events_load_each_script_then_reach_it` |
| Rescan forgets which scripts ran | `script_menu::tests::rescan_forgets_which_scripts_ran` |
| Event edits are one undo step on their document, and event errors are shown | `script_menu::tests::event_results_reach_their_document` |
| Events wait while another script runs or dialog input waits | `script_menu::tests::events_wait_for_other_scripts` |
| The studio menu keeps folders and their scripts; an extension installs into the profile `skins` folder once, and says when the build cannot extract it | `scripting::desktop::tests::the_menu_keeps_folders_and_their_scripts`, `scripting::desktop::tests::extensions_install_into_the_profile_skins_once` |
| Opening a `.js` file installs it, rescans, and opens the permission prompt only when the script asks for permissions; failures are shown | `script_menu::tests::installing_copies_rescans_and_asks_for_permissions` |
| Opening a `.aseprite-extension` installs it and reports where, or why not | `script_menu::tests::extensions_install_from_open` |
| Without scripting, `.js` files open as files and nothing boots | `script_menu::tests::without_a_runner_scripts_open_as_files_and_nothing_boots` |
| Packages carry `data/scripts`, and a packaged batch run saves through `ppm.js` | `packaging/pixelee/check-package.ps1` |
| Mutation testing: 47 of 49 hand mutants fail a test; the canvas refresh after an event edit and the repaint request while events wait are not observable headlessly | — |
| Not covered: a check by eye in a running desktop build, and extraction of a real `.aseprite-extension` in a desktop build | — |
