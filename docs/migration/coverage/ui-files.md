# Desktop file workflow coverage

| Workflow | Verification |
| --- | --- |
| Recent files persist in most-recent order, deduplicate paths, cap the list at 16, and skip missing files when loading. The File menu and Home tab use the same list. | `recent_files_survive_restart_in_most_recent_order` |
| Multi-select file opening and SDL file drops use the same path. A mixed batch reports unsupported inputs, opens the valid files, and reuses an existing dirty document for an equivalent path. | `mixed_drops_keep_valid_documents_and_reopen_the_same_dirty_tab`, `paths_returned_from_the_picker_use_the_registry_content_fallback` |
| Closing the last dirty view prompts by document. Saving from Close All targets the prompted document even when another document is active. Cancel keeps the other documents open. A failed save during quit keeps the prompt and dirty document. | `close_unsaved_tab_tracks_stable_view_id_across_other_closes`, `close_all_saves_the_prompted_document_and_cancel_keeps_the_rest`, `failed_save_during_quit_keeps_the_prompt_and_document` |
| Save a Copy writes the edited project without changing its current path or clearing its dirty flag. It refuses destinations already open as documents. | `save_copy_keeps_the_original_path_and_dirty_edit` |
| Opening an associated file or its containing folder requires a document path. File URLs preserve Windows drive letters and shares and escape delimiters and Unicode. | `file_urls_keep_paths_local_and_escape_url_delimiters`, `repeat_export_renders_current_pixels_to_the_same_document_destination` |
| Repeat Last Export takes the current frame pixels and writes to the last successful PNG export path for that document. First use opens the PNG export picker. A destination already open as a document is rejected. | `repeat_export_renders_current_pixels_to_the_same_document_destination` |
| Open, Save As and Export PNG source their picker filters from the format registry. | `picker_filters_come_from_the_codec_registry` |

LibreSprite repeats sprite-sheet exports from the document's prior sheet settings. The desktop frontend currently exposes PNG export, and U06 owns the interactive sprite-sheet export dialog and settings. Native picker input, desktop drag-and-drop gestures, and shell association and folder launches remain runtime checks for U12.
