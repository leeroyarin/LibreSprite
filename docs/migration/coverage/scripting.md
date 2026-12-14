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
