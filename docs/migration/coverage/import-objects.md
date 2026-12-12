# Smart Object and multi-cel acceptance matrix

This matrix maps the [Smart Object and multi-cel inventory](../import-own.md#group-2-smart-objects-with-rotsprite-changes-and-tag-states) to the O and C task cards. Identifiers name planned Rust tests. A row changes to `Covered` when its tests pass at the integrated revision. When a test is parameterized, run every listed case before marking the row Covered. For user-visible open decisions, record the answer in the owning task before fixing the test expectation.

## Smart Objects

### [O01](../tasks/O01.md) · Typed persistence

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Typed persistence | Persist flag 0x80 on an ordinary image layer and reopen as a Smart Object with its baked pixels when the linked source is absent. An ordinary layer without the flag keeps its type. | `smart_object_flag_round_trips_with_baked_pixels` | O01 | Ignored (awaiting O01) |
| Typed persistence | Use an external-files map entry and preserve path, relative path, transform, mapping, states, source dimensions, last-modified timestamp, and had_cels. Verify absolute file references with no added sidecar. | `smart_object_named_map_round_trips_all_properties` | O01 | Ignored (awaiting O01) |
| Typed persistence | Read Loop, Hold and Fixed as their strings and legacy integers 0, 1 and 2. Preserve a stored 32-bit or 64-bit timestamp. | `smart_object_timeline_mapping_reads_legacy_integers` | O01 | Ignored (awaiting O01) |
| Typed persistence | Open the flagged layer before its user data arrives. Missing or malformed fields use defaults without discarding valid neighbours. | `smart_object_property_defaults_preserve_valid_fields` | O01 | Ignored (awaiting O01) |
| Typed persistence | Round-trip indexed frame keys and seven-value double vectors with both flip flags. Ignore a malformed key, wrong vector length, wrong element type, and non-finite values independently. | `smart_object_override_map_round_trips_by_frame` | O01 | Ignored (awaiting O01) |
| Typed persistence | Write had_cels when true and keep it when user data is replaced. A saved empty object stays empty on reopening. | `smart_object_had_cels_survives_property_replacement` | O01 | Ignored (awaiting O01) |
| Typed persistence | Round-trip the stored absolute path and the relative path written for a saved host. An unsaved host has no derived relative path. | `smart_object_source_path_is_saved_only_when_available` | O01 | Ignored (awaiting O01) |

### [O02](../tasks/O02.md) · Layer kind and transform

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Layer kind and transform | Verify an image-like Smart Object layer with external linked source, no embedded source, default position, identity transform, centred pivot and Loop mapping. Start with no per-frame override. | `smart_object::smart_object_kind_has_expected_defaults` | O02 | Covered |
| Layer kind and transform | Exercise values inside and outside the 1e-9 threshold, including negative values and zero. | `smart_object::smart_object_affine_values_snap_near_integers` | O02 | Covered |
| Layer kind and transform | Identity at a fractional position copies coloured pixels and transparent margins exactly at the floored offset. | `smart_object::smart_object_identity_uses_exact_pixels` | O02 | Covered |
| Layer kind and transform | Exercise H and V separately and together. For each axis combine an explicit flip with positive and negative scale. | `smart_object::smart_object_flips_use_signed_scale_xor` | O02 | Covered |
| Layer kind and transform | Anisotropic scale rounds size per axis with a one-pixel minimum and ignores pivot. Cover negative and zero scale and fractional placement. | `smart_object::smart_object_scale_only_uses_nearest_top_left` | O02 | Covered |
| Layer kind and transform | Parameterize 90, 180, 270, -90 and scaled variants. Check non-square dimensions, pivot offset, exact colour order and absence of an extra transparent border. | `smart_object::smart_object_right_angles_match_exact_rotation` | O02 | Covered |
| Layer kind and transform | Check near 0, 90, 180, 270, and 360 on each side of the right-angle tolerance, including 0.0005 and 0.002 degrees. Confirm the visible anchoring decision before freezing boundary expectations. | `smart_object::smart_object_near_zero_angles_keep_top_left_placement` | O02 | Covered (open question 17: match aseprite2) |
| Layer kind and transform | Confirm integer hull, custom pivot and reported position and size for fast and quality renderers. Check negative scale and a flipped, previously rotated object. | `smart_object::smart_object_arbitrary_angles_match_bounds` | O02 | Covered |
| Layer kind and transform | Inject unavailable RotSprite scratch memory and require the fast parallelogram result. Verify zero scale produces at least one pixel and an empty source reports no render. | `smart_object::smart_object_quality_fallback_keeps_valid_pixels` | O02 | Covered (the injected RotSprite failure is the `smart_object::tests::quality_fallback_keeps_valid_pixels` unit test; an empty `Image` cannot be built, so an empty source is checked through the bounds) |
| Layer kind and transform | Compare position and extent to actual images for identity, flips, scaling, right angles, arbitrary angles and empty input across small, non-square and extreme images. | `smart_object::smart_object_reported_bounds_match_every_render_branch` | O02 | Covered |
| Layer kind and transform | A frame override changes only its seven fields and inherits the layer pivot. Missing overrides use the layer transform. | `smart_object::smart_object_frame_override_falls_back_to_layer_transform` | O02 | Covered |
| Layer kind and transform | Apply a seeded transform sequence and reset to identity. Confirm the initial pixels and bounds return. | `smart_object::smart_object_transform_reset_restores_pixels` | O02 | Covered |

O02 adds the Smart Object layer kind and transform maths to `pixelee-core`. Arbitrary angles use the existing whole-pixel RotSprite until O03 adds sub-pixel corners. Expected images in the tests are built pixel by pixel, independently of the rotate module.

### [O03](../tasks/O03.md) · RotSprite

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| RotSprite | Integer and fractional entry points agree for integer corners. Subpixel corners use floor-to-ceil bounds and the rounded fourth corner preserves a parallelogram. | `rotsprite::rotsprite_integer_entry_matches_fractional_entry`, `rotsprite::rotsprite_subpixel_corners_use_floor_to_ceil_bounds`, `rotsprite::rotsprite_subpixel_edges_cover_pixel_centres`, `rotsprite::rotsprite_rounded_fourth_corner_preserves_a_parallelogram`, `rotsprite::rotsprite_refuses_non_finite_corners` | O03 | Covered |
| RotSprite | Cover 8x, 4x and 2x branches using source and destination sizes just below, at and above the thresholds. Empty or nonpositive size returns. | `rotate::tests::rotsprite_adaptive_scale_respects_4096_threshold` (unit), `rotsprite::rotsprite_span_fill_handles_degenerate_destinations` | O03 | Covered |
| RotSprite | Compare the optimized pass with the known EPX pixel rules in corners, edges, interior, a one-pixel-wide image and a one-pixel-high image. | `rotate::tests::rotsprite_scanline_matches_epx_at_image_edges` (unit) | O03 | Covered |
| RotSprite | Run successive sizes and parallel renders on independent inputs. Verify reused scratch buffers produce deterministic results. | `rotsprite::rotsprite_scratch_reuse_is_thread_local` | O03 | Covered |
| RotSprite | Check exact selected source positions and RGBA or grayscale alpha-zero, mask-colour, direct-copy and blended branches. Exercise indexed mask, indexed copy and the bitmap path. | `rotate::tests::rotsprite_downsample_uses_block_centre_for_all_depths` (unit), `rotsprite::rotsprite_indexed_and_bitmap_paths_composite_like_their_rules`, `rotsprite::rotsprite_bitmaps_keep_the_nearest_downsample` | O03 | Covered |
| RotSprite | Cover zero-size input or output, a one-pixel destination and byte-aligned scanlines. Compare to the expected compositing rules. | `rotsprite::rotsprite_span_fill_handles_degenerate_destinations` | O03 | Covered (Rust reads every format through the same row access, so there is no separate byte-aligned path; each byte layout is checked against its compositing rules) |
| RotSprite | Rotate a 12 by 12 box through 45 degrees. Assert 120–170 occupied pixels, symmetry difference no greater than 32 and no out-of-palette colours. Benchmark without a timing assertion. | `rotsprite::rotsprite_diagonal_preserves_palette_and_symmetry` | O03 | Covered |

O03 ports aseprite2's RotSprite changes onto LibreSprite's RotSprite in `pixelee-core/src/rotate.rs`. The planned new `rotsprite.rs` module would need a line in `lib.rs`, which P13 holds. Unit tests in `rotate.rs` cover the private scale factor, Scale2x pass and downsample. Expected results come from geometry (pixel centres inside the shape), from a pixel-by-pixel EPX reference, or from the compositing rules, not from the code under test. Smart Objects pass their fractional corners to `rotsprite_image_subpixel` since O04; the fast and fallback paths still round them.

### [O04](../tasks/O04.md) · Timeline mapping and ownership

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Timeline mapping and ownership | Check default Loop, negative-safe wrap, past-end frames, Hold clamps and Fixed maps to source zero. Vary source and host lengths. | `smart_object_timeline::smart_object_plain_mapping_covers_loop_hold_fixed` | O04 | Covered |
| Timeline mapping and ownership | Sync on shorter, equal and longer hosts. Verify the canonical count for Loop/Hold and Fixed, then count links and deduplicate or prune out-of-range entries. | `smart_object_timeline::smart_object_sync_links_only_canonical_frames`, `smart_object_timeline::smart_object_sync_converts_pixels_using_the_host_palette` | O04 | Covered |
| Timeline mapping and ownership | Per-frame overrides and tag states independently cause unlinked rendering. Removing them returns eligible frames to canonical sharing. | `smart_object_timeline::smart_object_sync_detaches_frames_with_overrides` | O04 | Covered (a full sync unlinks every frame; an edit renders only the frames it changes) |
| Timeline mapping and ownership | Add, change and remove one override, checking the affected baked image and unchanged sibling identities. Layer-wide transforms and tag-state changes rerender all required frames. | `smart_object_timeline::smart_object_user_data_updates_only_changed_frames` | O04 | Covered |
| Timeline mapping and ownership | Apply changes to selected linked frames and preserve the shared source and poses of unselected frames. Undo and redo restore the proper link relationships. | `smart_object_timeline::smart_object_batch_overrides_preserve_unselected_links` | O04 | Covered (core has no history; undo and redo restore and reapply the overrides, as aseprite2 restores the user data) |
| Timeline mapping and ownership | For a partial and full clear, exercise sync, renderAll, transform/reset, mapping/tag-state edits, property replacement, reload and save/reopen. A previously unpopulated object can still initialize. | `smart_object_timeline::smart_object_clear_cel_never_resurrects_populated_slots`, editor `smart_object_timeline::smart_object_clear_cel_hole_survives_frame_edits_and_undo` | O04 | Covered (save and reopen is simulated by restoring the cels and `had_cels`; the file round trip belongs to O01) |
| Timeline mapping and ownership | Insert an empty, current-copy and first-copy frame. Smart cels use their mapping instead of being copied. Raster neighbours preserve their regular copy behavior. | `smart_object_timeline::smart_object_frame_insert_maps_in_all_content_modes`, `smart_object_timeline::smart_object_frame_insert_leaves_uncached_sources_for_explicit_sync` | O04 | Covered |
| Timeline mapping and ownership | Copy frame and copy cel to/from a Smart Object, including extending a destination beyond the end. Moving a frame-layer cel preserves its data. | `smart_object_timeline::smart_object_frame_copy_and_move_obey_layer_kind` | O04 | Covered |
| Timeline mapping and ownership | Remove first, middle and last frames, with Fixed and non-Fixed mapping, then undo and redo. Shift later cels and preserve exact object identity when deleting among duplicates. | editor `smart_object_timeline::smart_object_remove_frame_resyncs_and_preserves_undo_ownership` | O04 | Covered (a frame holds at most one cel per layer, so duplicate cels cannot occur; the history owns removed cels by value) |
| Timeline mapping and ownership | Run a deterministic sequence across many frames and mapping changes, including New Frame, Undo, Redo, and first-frame removal. Verify one cel per frame and correct canonical links at every step. | editor `smart_object_timeline::smart_object_frame_history_survives_seeded_edits` | O04 | Covered |

O04 adds Smart Object timeline sync to `pixelee-core/src/smart_object.rs` and the frame hooks to `model/timeline_edit.rs`. `sync_smart_object_timeline` renders every existing frame from an explicitly loaded source; `update_smart_object_timeline` applies a property edit and renders only the frames whose inputs changed. Without overrides or tag states, the first frame for each source frame holds pixels and later frames link to it. With either, a sync renders each frame on its own, while an edit keeps unchanged frames and their links. A link whose anchor is rendered again keeps the old pixels. Inserted, duplicated and removed frames remap the baked pixels by their new index. A frame whose source frame was never baked waits for the next explicit sync, which the O06 source provider will trigger. Per the user's answer to open question 16, a cleared cel stays empty through every later sync, edit, reload and frame change, and clearing sets `had_cels`. Expected pixels come from the mapping rules and the source colours, not from the code under test.

### [O05](../tasks/O05.md) · Tag-state parser and evaluation

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Tag-state parser and evaluation | Accept a legacy cue at frame one, one-based L and H ranges, mixed cues and the empty string that clears states. Cover single-frame ranges. | `smart_object_tag_states::smart_object_tag_states_accept_legacy_loop_hold_and_empty` | O05 | Covered |
| Tag-state parser and evaluation | Exercise an initial legacy cue after frame one, overlaps, duplicate starts, reversed ranges, wrong or missing suffix, non-digit frames, an empty tag name and a trailing separator. | `smart_object_tag_states::smart_object_tag_states_reject_each_malformed_cue` | O05 | Covered (a stored string that fails the check plays as if it had no states) |
| Tag-state parser and evaluation | Reject an unknown tag while editing. Reopening does syntax-only validation, and evaluating a renamed or deleted source tag falls back to source frame zero. | `smart_object_tag_states::smart_object_tag_states_validate_source_names_at_edit_time` | O05 | Covered |
| Tag-state parser and evaluation | Test active legacy, entering and leaving a bounded range, gaps with no cue, and resuming a legacy cue with its original playback phase. | `smart_object_tag_states::smart_object_tag_state_selection_resumes_legacy_cue` | O05 | Covered |
| Tag-state parser and evaluation | Render forward, reverse, ping-pong and reverse ping-pong tags, including a one-frame tag and endpoints outside source bounds. | `smart_object_tag_states::smart_object_tag_state_frames_clamp_and_play_each_direction` | O05 | Covered (the core model keeps tags inside the frame range, so endpoints outside the source cannot be built; the evaluator still clamps them as the spec says) |
| Tag-state parser and evaluation | Check Fixed, Hold, looping legacy cues with finite repeat and unbounded L ranges irrespective of tag repeat. H caps at the last phase. | `smart_object_tag_states::smart_object_tag_state_mapping_respects_clamps_and_repeat` | O05 | Covered (per the user's answer to open question 19, an L range loops for its whole length whatever the repeat count) |
| Tag-state parser and evaluation | Verify the documented 12-frame legacy and mixed sequences with varying frame durations, proving index-based timing. | `smart_object_tag_states::smart_object_tag_state_sequences_follow_frame_indices` | O05 | Covered |
| Tag-state parser and evaluation | Clone and save/reopen the exact string. Undo and redo restore both the state string and affected rendered frames. | editor `smart_object_tag_states::smart_object_tag_states_survive_clone_save_and_undo` | O05 | Covered (clone, undo and redo; the file round trip of the string belongs to O01) |

O05 adds `pixelee-core/src/smart_object/tag_states.rs`. `parse` checks the syntax only, so a reopened file keeps any string; `SmartObject::set_animation_states_for` also checks that every cue names a source tag. The active cue is the last one that has started and whose range still covers the host frame. Legacy cues follow the layer mapping and the tag's repeat count, L ranges loop for their whole length, and H ranges stop at the last phase. A tag missing from the source plays source frame zero, and a stored string that fails the check plays as if it had no states. Timeline sync renders each frame from its tag state, and an edit reuses a cel only when its source frame is unchanged. Expected frames come from the documented 12-frame sequences and the tag rules, not from the code under test. All 24 mutants of the parser, evaluator and sync hooks were caught.

### [O06](../tasks/O06.md) · Source loading, status and refresh

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Source loading, status and refresh | Try stored absolute, saved relative, matching basename beside host, and raw fallback in order with distinct fixtures. | editor `smart_object_source::smart_object_source_resolution_uses_document_fallback_order` | O06 | Covered |
| Source loading, status and refresh | Empty path and zero bytes are Broken. Absent, non-file and unreadable timestamp are Missing. Timestamp zero and newer are Outdated. Equal or older is Linked. Nonempty corruption surfaces when loading. | editor `smart_object_source::smart_object_source_status_covers_disk_states` | O06 | Covered (per the user's answer to open question 18, nanoseconds and the file length decide Outdated; a same-second change is caught) |
| Source loading, status and refresh | Opening a host does not load the source until needed. Two layers and three hosts share a source entry. A newer load replaces the active cached document while owned references remain safe. | editor `smart_object_source::smart_object_source_cache_is_lazy_shared_and_replaceable` | O06 | Covered |
| Source loading, status and refresh | Composite the entire source canvas with the new blend mode and transparent margins. Compare opacity/blend fallback when a renderer hook is absent. | editor `smart_object_source::smart_object_source_composition_preserves_margins` | O06 | Covered (Rust always has the core renderer, so there is no hook-less fallback to compare) |
| Source loading, status and refresh | Parameterize RGBA, grayscale and indexed source/host combinations. Check the source palette and background flag, host colormap and conversion without dithering. | editor `smart_object_source::smart_object_source_conversion_matches_host_colour_mode` | O06 | Covered |
| Source loading, status and refresh | Cover missing, zero-byte, unreadable timestamp, unchanged, unavailable loader, thrown loader, null result, corrupt source and no sprite. Ensure each leaves current cels intact. | editor `smart_object_source::smart_object_source_reload_refusals_preserve_cels` | O06 | Covered (Rust loaders return results, so a thrown loader and a null result are read errors and decode errors; a decoded file without layers is refused as having no sprite) |
| Source loading, status and refresh | Replace the cache atomically, alias the resolved path and update source dimensions and timestamp. Sync a never-populated object, preserve deleted slots, remap when source frame count changes and rerender existing cels. | editor `smart_object_source::smart_object_source_reload_success_updates_only_existing_cels` | O06 | Covered (per the user's decision, a reload is one undo step) |
| Source loading, status and refresh | Check command availability with no smart layers, then active object, ordinary active layer, no active document, all documents, filename matching and force. Freeze filename matching only after its decision is recorded. | editor `smart_object_source::smart_object_source_refresh_selects_correct_scope` | O06 | Covered (per the user's answer to open question 23, filenames match the resolved file) |
| Source loading, status and refresh | Verify the missing file, unchanged disk and non-object messages. Cover forced changed and equal timestamps with an injected clock. Record reload undo policy before asserting history. | editor `smart_object_source::smart_object_source_refresh_reports_actionable_failures` | O06 | Covered |
| Source loading, status and refresh | Allow per-frame and global translation using baked imagery, detaching shared data when needed. Rotate and scale preserve both the old transform and pixels. | editor `smart_object_source::smart_object_missing_source_translation_uses_baked_pixels` | O06 | Covered |
| Source loading, status and refresh | Place, render, convert host colour mode and refresh a linked file, then compare the source bytes to the opening snapshot. | editor `smart_object_source::smart_object_source_reads_keep_file_bytes_unchanged` | O06 | Covered (Place is O07; the test links the layer directly, then renders, converts the host and refreshes) |

O06 adds the Smart Object source provider in `pixelee-editor/src/smart_object/`. A `SourceFiles` trait gives file information and bytes, so the core stays free of file access; `NativeFiles` reads the local file system and the tests inject a fake disk with chosen times, lengths and failures. `resolve_source_path` tries the stored absolute path, the relative path in the host's folder, the same file name in the host's folder, then the stored text. `link_status` reports Linked, Outdated, Missing or Broken from the disk alone. `SourceCache` loads lazily, is shared by every layer and host, and swaps whole entries so held sources stay valid. `Session::refresh_smart_objects` reloads changed or forced sources as one undo step, and `Session::edit_smart_object` renders property edits from the cached source or, without one, only moves the baked cels. `refresh_targets` chooses the layers a refresh covers. Expected pixels come from the source colours and the conversion rules; expected statuses come from the listed disk states.

### [O07](../tasks/O07.md) · Place and convert

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Place and convert | Filter ASE/ASEPRITE in the host folder when UI is enabled and filename is absent. Verify explicit name and coordinates, default title, integer centring, and headless arguments. | `smart_object_place_dialog_and_parameters_choose_expected_defaults` | O07 | Ignored (awaiting O07) |
| Place and convert | Exercise missing canonical/raw path, identical and equivalent self-paths, empty and corrupt files, and a cancelled dialog. Assert the expected message where defined and no new layer. | `smart_object_place_rejects_missing_self_and_corrupt_sources` | O07 | Ignored (awaiting O07) |
| Place and convert | Check same parent, output depth and fully mapped host frames. Select the new layer, register the watcher, and undo and redo as one edit. | `smart_object_place_inserts_above_active_in_same_group` | O07 | Ignored (awaiting O07) |
| Place and convert | Exercise smartobject and smart_object, separatesmartobjects and separate_smart_objects, group and invalid target. Test multi-layer range, single normal, hidden or locked single and rejection of ineligible single layers. | `smart_object_convert_dispatches_supported_aliases` | O07 | Ignored (awaiting O07) |
| Place and convert | Verify spec, colour mode, palettes, tilesets, frame durations, sprite/layer user data, cel links, blend and opacity. Confirm duplicate Background cleanup and record tag-copy policy before freeze. | `smart_object_convert_copies_source_document_and_layer_data` | O07 | Ignored (awaiting O07) |
| Place and convert | A failed save leaves the host untouched. A successful save removes original layers in one transaction, inserts above the top target at zero, names it correctly and leaves the file after undo. | `smart_object_convert_saves_before_mutating_document` | O07 | Ignored (awaiting O07) |
| Place and convert | Test UI default names and folder, deterministic headless temp naming, filename override, missing extension and folders, and permitted overwrite of an existing single-source file. | `smart_object_convert_resolves_output_path_and_extension` | O07 | Ignored (awaiting O07) |
| Place and convert | Resolve explicit, dialog, host and temp directories. Sanitize every reserved filename character, handle empty names and collisions, skip existing Smart Objects and restore all originals in one undo. | `smart_object_separate_avoids_overwrites_and_skips_smart_layers` | O07 | Ignored (awaiting O07) |
| Place and convert | Recreate the tree, names, user data, flags and layer style. Preserve links, use rounded placement offsets and drop source frames beyond the host. Record transform and property-map handling before freeze. | `smart_object_unpack_restores_hierarchy_and_baked_cels` | O07 | Ignored (awaiting O07) |
| Place and convert | Try loaded and unloaded sources, then an unavailable linked source. Validate the supplied error and unchanged host. Verify group selection of at least two layers and one-step undo. | `smart_object_unpack_load_failure_rolls_back` | O07 | Ignored (awaiting O07) |
| Place and convert | Compare flags, user data, opacity, blend, offsets, cels and source files over repeated undo/redo with a background layer and different source/host frame lengths. | `smart_object_convert_undo_redo_preserves_original_layer_metadata` | O07 | Ignored (awaiting O07) |

### [O08](../tasks/O08.md) · Protected-layer operations

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Protected-layer operations | Exercise live tools, scripted tool use, Fill, Stroke and each filter family with the documented status or script error and no modified pixels. | `smart_object_paint_and_filters_refuse_direct_pixel_writes` | O08 | Ignored (awaiting O08) |
| Protected-layer operations | Test Clear, Cut, Paste and moving pixels with and without a selection. Paste targets only a plain image layer and protected operations leave the selection and history intact. | `smart_object_clipboard_and_moving_pixels_preserve_protected_layer` | O08 | Ignored (awaiting O08) |
| Protected-layer operations | Parameterize drawPixel, clear, drawImage, drawSprite, putImage, resize, flip, byte replacement and both iterator write forms. Verify underlying bytes are unchanged. | `smart_object_script_image_mutations_report_correct_error` | O08 | Ignored (awaiting O08) |
| Protected-layer operations | Check image assignment, frame changes, newCel, deleteCel and sprite flatten. Verify the allowed cel position change, reads, clone and shrinkBounds separately. | `smart_object_script_cel_mutations_report_correct_error` | O08 | Ignored (awaiting O08) |
| Protected-layer operations | Eyedropper, marquee, Move, handles and ClearCel remain available with their normal scope. | `smart_object_allowed_editor_tools_keep_expected_behavior` | O08 | Ignored (awaiting O08) |
| Protected-layer operations | Cover whole sprite, visible-only, selected range and group descendants. Visible-only with a hidden Smart Object flattens other visible layers and keeps the hidden one. | `smart_object_flatten_refuses_each_ineligible_scope` | O08 | Ignored (awaiting O08) |
| Protected-layer operations | Check either operand being Smart Object, reference or tilemap for merge, and Smart Object or reference for background and conversion commands. Verify no implicit rasterize escape hatch. | `smart_object_merge_down_and_background_conversions_refuse_invalid_kinds` | O08 | Ignored (awaiting O08) |

### [O09](../tasks/O09.md) · Transform edits

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Transform edits | Use per-frame overrides for a range or multi-frame document and layer-wide metadata plus frame-zero override on a single frame. Skip missing cels and non-editable hierarchy. | `smart_object_rotate_flip_writes_frame_or_layer_metadata` | O09 | Ignored (awaiting O09) |
| Transform edits | Exercise signed 360-degree wrap, zero and signed angle inversion, horizontal and vertical flips, and two repeated flips. | `smart_object_rotate_wraps_and_flip_inverts_angle` | O09 | Ignored (awaiting O09) |
| Transform edits | Check nested groups and layer-wide plus overridden transforms in each frame. Record locked-layer policy before asserting. Verify coordinates after resize or mirror of the full canvas. | `smart_object_canvas_transform_updates_all_transformed_bounds` | O09 | Ignored (awaiting O09) |
| Transform edits | A nonorthogonal angle on normal cels or the whole sprite produces the specified error and no history entry. Verify exact orthogonal and smart-only arbitrary rotations. | `smart_object_mixed_nonorthogonal_transform_aborts_atomically` | O09 | Ignored (awaiting O09) |
| Transform edits | A visible marquee uses the UI selection transform rules and the no-mask path works headless. Reject out-of-sprite targets. | `smart_object_mask_and_headless_transform_paths_match_scope` | O09 | Ignored (awaiting O09) |
| Transform edits | Verify one history step with the expected transformed pixels. Undo restores only affected frame imagery for per-frame edits and all frames for layer-wide edits. | `smart_object_transform_changes_are_one_undoable_edit` | O09 | Ignored (awaiting O09) |

### [O10](../tasks/O10.md) · Watcher

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Watcher | Register documents on open, place and convert. Verify site-switch check and polling while a tracked document has objects, with an injected timer. | `smart_object_watcher_runs_only_for_tracked_documents` | O10 | Ignored (awaiting O10) |
| Watcher | Exercise move-cel, move-object, moving-pixels, drawing, write-lock contention, and host self-reference separately across multiple panes. Retry after each condition clears. | `smart_object_watcher_defers_during_active_gestures_or_lock` | O10 | Ignored (awaiting O10) |
| Watcher | After a successful reload, verify one redraw and updated visible pixels on relevant hosts. Equal timestamps and failed reloads avoid redraw. Resolve timestamp precision before fixing boundary expectations. | `smart_object_watcher_reloads_outdated_sources_and_requests_redraw` | O10 | Ignored (awaiting O10) |

### [O11](../tasks/O11.md) · Handles and drag

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Handles and drag | Show handles for a visible, editable, movable active Smart Object. Hide on ordinary, hidden, locked, non-movable, read-only and inactive-frame paths. | `smart_object_handles_require_move_and_eligible_layer` | O11 | Ignored (awaiting O11) |
| Handles and drag | Check Move bounds, Rotate above top centre, Scale at bottom right, 9 times GUI scale, viewport clipping, and tiled BOTH at 0.5, 2 and 16 times zoom. | `smart_object_handle_geometry_clips_with_zoom_and_tiling` | O11 | Ignored (awaiting O11) |
| Handles and drag | Reuse cached pixels on Move, update handles, status and Preview window, and keep a missing-source Move functional. Refuse missing-source Rotate and Scale. | `smart_object_handle_move_repositions_cached_preview` | O11 | Ignored (awaiting O11) |
| Handles and drag | Verify angle from atan2, uniform scale ratio 0.05–16, absolute scale 0.01–64, sign preservation and timing-independent geometry. | `smart_object_handle_rotate_and_scale_preserve_pivot_and_limits` | O11 | Ignored (awaiting O11) |
| Handles and drag | With a fake timer, coalesce updates for 5 ms and refine at 50 ms idle. Cancel within refinement using Esc and Ctrl+Z. No stale image, override or undo entry remains. | `smart_object_handle_fast_preview_refines_and_cancels` | O11 | Ignored (awaiting O11) |
| Handles and drag | Check Move, Rotate and Scale commit/undo/redo, zero-delta click, and status formats for position, delta, angle and percentage. | `smart_object_handle_drag_records_one_step_and_zero_delta_none` | O11 | Ignored (awaiting O11) |
| Handles and drag | Verify Rotate and Scale for frame and layer ranges, group expansion and anchor inclusion. Only each layer's active frame previews. No range and hidden Timeline use single-object behavior. | `smart_object_handle_range_uses_each_objects_base_transform` | O11 | Ignored (awaiting O11) |
| Handles and drag | During each handle drag, frame, layer and tool wheel bindings are ignored. Zoom and scrolling still work. | `smart_object_handle_drag_keeps_zoom_and_scroll_available` | O11 | Ignored (awaiting O11) |

### [O12](../tasks/O12.md) · Properties and tag-state dialogs

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Properties and tag-state dialogs | Verify transform controls and one-based frame, selection of frame two affecting only frame two, and absolute scale below 0.01 ignored. | `smart_object_properties_show_only_for_smart_objects_and_active_frame` | O12 | Ignored (awaiting O12) |
| Properties and tag-state dialogs | For selected frames and editable layers including groups, apply one field without overwriting other scale, flip, angle or position values. Skip missing/locked/deleted targets. | `smart_object_properties_applies_only_dirty_fields_per_target` | O12 | Ignored (awaiting O12) |
| Properties and tag-state dialogs | Reset per-object scale, angle and flips with one undo step. Enter and Esc commit according to the inventory. | `smart_object_properties_reset_keeps_each_position` | O12 | Ignored (awaiting O12) |
| Properties and tag-state dialogs | Change range and delete layers while the dialog is open. Verify only eligible surviving targets receive updates. | `smart_object_properties_follows_live_range_and_layer_removal` | O12 | Ignored (awaiting O12) |
| Properties and tag-state dialogs | Check frame defaults, source-tag dropdown, default L vs unchecked H, replacing the same start, ordering and the demonstrated mixed existing string. | `smart_object_tag_dialog_defaults_replaces_and_joins_cues` | O12 | Ignored (awaiting O12) |
| Properties and tag-state dialogs | Reject missing tags and malformed input with an inline error. Apply succeeds in one step with the documented history label. Reset Transform has its own label. | `smart_object_tag_dialog_surfaces_validation_and_is_undoable` | O12 | Ignored (awaiting O12) |

### [O13](../tasks/O13.md) · Script API

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Script API | Check normal-layer nil link status, zero linked frames and the Smart Object status, disk freshness, isSmartObject and full transform snapshot. | `smart_object_script_read_properties_report_normal_and_smart_layers` | O13 | Ignored (awaiting O13) |
| Script API | Test keyed and indexed vector forms and scalar arguments with both return accessors. Verify angle, flips, path alias and timestamp read/write. | `smart_object_script_scale_pivot_and_alias_forms_are_supported` | O13 | Ignored (awaiting O13) |
| Script API | Exercise lowercase and capitalized mapping accessors, nil and invalid strings, valid modes and animation states. Record the normalization decision before fixing expected behavior. | `smart_object_script_mapping_accessors_follow_recorded_policy` | O13 | Ignored (awaiting O13) |
| Script API | Exercise both positional signatures and supported pivot forms independently, booleans and omitted/nil arguments. Verify reset and translate with undo policy as recorded. | `smart_object_script_transform_forms_keep_unspecified_values` | O13 | Ignored (awaiting O13) |
| Script API | Check renderCel success and failure, optional linked frame, renderAllCels, syncTimeline mode and count, and one-based mapTimelineFrame. | `smart_object_script_render_and_sync_return_documented_values` | O13 | Ignored (awaiting O13) |
| Script API | Verify successful, unchanged, missing and non-Smart Object refresh with force on and off. Check scripted changes through the shared editor transaction once undo policy is recorded. | `smart_object_script_refresh_returns_boolean_and_detail` | O13 | Ignored (awaiting O13) |

## Multi-cel editing

### [C01](../tasks/C01.md) · Range and enumeration

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Range and enumeration | Cover explicit cells, all frames of selected layers and all layers of selected frames. Clip empty, deleted and out-of-bounds members. Preserve stable selections on reordering. | `cel_range_expands_cel_layer_and_frame_selections` | C01 | Covered |
| Range and enumeration | With the Timeline hidden or the range disabled, use single-cel rules. Test the visible enabled case and record the single-click range decision. | `cel_range_visibility_and_enabled_state_control_routing` | C01 | Covered |
| Range and enumeration | Expand an explicit group with no selected descendants. When one child is already present, verify sibling layers stay excluded even in a nested hierarchy. | `cel_range_command_groups_expand_only_without_selected_children` | C01 | Covered |
| Range and enumeration | Verify each explicit group expands fully for Move and handles. Record the group-rule decision, and use a nested two-level fixture. | `cel_range_move_and_handle_groups_expand_all_selected_descendants` | C01 | Covered |
| Range and enumeration | Include eligible normal, tilemap and reference cels. Skip background, hidden or locked hierarchy, groups themselves, non-movable layers and empty slots. Keep Smart Objects for their separate path. | `cel_range_movable_targets_respect_layer_kind_and_ancestors` | C01 | Covered |
| Range and enumeration | Include editable image and tilemap cels and eligible background. Skip protected hierarchy, reference, Smart Object and empty cels. | `cel_range_pixel_targets_skip_reference_and_smart_objects` | C01 | Covered |
| Range and enumeration | Include every eligible same-sprite Smart Object cel, with normal group and eligibility checks. Shared source data still yields distinct frame targets. | `cel_range_smart_object_targets_keep_each_selected_frame` | C01 | Partial (layer kind awaiting O02) |
| Range and enumeration | Three selected frames linked to the same normal data yield one edit target. Vary order and frame subsets and leave unselected independent cels untouched. | `cel_range_normal_links_are_enumerated_once` | C01 | Covered |
| Range and enumeration | Prefer the usable active cel only if selected, then first eligible on the current frame, then first eligible range cel, then the first eligible Smart Object for Move. | `cel_range_primary_prioritizes_active_and_current_frame` | C01 | Partial (Smart Object fallback awaiting C06) |

C01 tests live in [cel_range.rs](../../../crates/pixelee-core/tests/cel_range.rs). The user answered open questions 26 and 28 on 2026-12-09: Move and Smart Object handles keep the unconditional group expansion while commands and paint use the conditional rule, and a one-cel range counts as enabled. The Smart Object row checks per-frame enumeration through `CelRange::cels_where` with a marked image layer standing in for the Smart Object kind that O02 adds; C06 adds the Smart Object fallback to `CelRange::primary`. Tilemap layers do not exist yet (P18); both targets treat them as image layers.

### [C02](../tasks/C02.md) · Session range edits

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Session range edits | Apply one offset across layer ranges and frame ranges, including tilemaps and subpixel reference moves. Move shared data once and keep independent unselected frames intact. Undo and redo atomically. | `cel_range_move_translates_all_eligible_cels_in_one_step` | C02 | Partial (tilemaps awaiting P18, sub-pixel reference positions awaiting P02) |
| Session range edits | Cover all combinations of selection and document snap flags. Where a mask is visible, it moves with the targets. | `cel_range_move_follows_mask_and_applies_grid_preferences` | C02 | Covered |
| Session range edits | With an editable range, Fill and Stroke touch only masked pixels. Exercise active group, locked layer, hidden layer and Smart Object fallback. Without a visible mask or editable target, leave history alone. | `cel_range_fill_and_stroke_use_the_visible_selection` | C02 | Partial (Smart Object fallback awaiting O02 and C06) |
| Session range edits | Fill and Stroke each shared data object once. Keep empty range slots empty and test single-cel Fill's create-on-empty behavior separately. | `cel_range_fill_stroke_deduplicate_links_and_skip_empty_slots` | C02 | Partial (single-cel Fill awaiting P27) |
| Session range edits | Clear each selected normal cel individually, preserve unrelated slots and clear shared background once to the background colour. Record the clear policy before fixing edge-case assertions. | `cel_range_cut_clears_each_normal_link_and_one_shared_background` | C02 | Covered |
| Session range edits | Clear editable image cels of explicit groups, skip locked or hidden descendants and reference layers, report locked layers where appropriate, and undo the cut as one step. | `cel_range_cut_skips_locked_and_protected_layers` | C02 | Covered |
| Session range edits | Cover empty range, only locked or hidden targets, no eligible cel, zero offset and injected failure. Preserve other layers, undo history and frame content. | `cel_range_edit_negative_paths_do_not_leave_partial_history` | C02 | Covered |

C02 tests live in [cel_range_edits.rs](../../../crates/pixelee-editor/tests/cel_range_edits.rs) and drive `Session::move_range`, `cut_range`, `fill_range` and `stroke_range` in [commands/range.rs](../../../crates/pixelee-editor/src/commands/range.rs). The [C02 record](../tasks/C02.md#decisions) holds the clear policy, the Fill and Stroke primitive and the snap rule. The commands take the range, not the active layer, so an active group, locked layer or Smart Object does not block them; C04 adds the active-layer routing and tips for the Move drag. Reference layers move by whole pixels because the model has no precise cel bounds yet (P02), and tilemap layers do not exist yet (P18). Session history has no step labels, so "Cut" and "Cel Movement" are not recorded.

### [C03](../tasks/C03.md) · Shift, flip and rotate

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Shift, flip and rotate | Wrap normal editable content with positive and negative offsets on trimmed/offset cels. Verify uniqueness of linked operations, the visible mask and one history entry. | `cel_range_shift_wrap_moves_unique_trimmed_and_offset_cels` | C03 | Covered |
| Shift, flip and rotate | Test tilemap-only disablement, mixed normal and tilemap input, and zero delta across all MoveMask targets. Confirm exclusions before locking expected scope. | `cel_range_shift_wrap_excludes_tilemaps_without_corrupting_them` | C03 | Partial (tilemap layers awaiting P18) |
| Shift, flip and rotate | Arrow-key non-wrap motion applies to eligible range targets. Skip protected and empty slots and follow selection coordinates. | `cel_range_shift_without_wrap_routes_through_selection_transform` | C09 | Covered |
| Shift, flip and rotate | Check horizontal/vertical flips, ±90 and 180 on normal cels, arbitrary Smart Object rotation, composition with prior scale/flip and one application to linked normal data. | `cel_range_flip_rotate_preserve_normal_and_smart_object_rules` | C03 | Partial (Smart Object rotation awaiting O02) |
| Shift, flip and rotate | With normal or whole-sprite targets reject a 45-degree angle and report it exactly. Smart-only targets can rotate 45 degrees. An injected failure rolls back the transaction. | `cel_range_nonorthogonal_mixed_rotate_rejects_without_undo` | C03 | Partial (Smart-Object-only 45 degrees awaiting O02) |
| Shift, flip and rotate | With an active visible mask exercise GUI and headless gates and a group active layer. Without a mask invoke normal and Smart Object paths as applicable. | `cel_range_mask_flip_rotate_uses_selection_and_skips_smart_objects` | C03 | Partial (Smart Object skip awaiting O02; C09 covers the GUI Moving Pixels path) |
| Shift, flip and rotate | Execute the same multi-step sequence on normal and transformed Smart Objects. Verify bounds, cleared-cel holes and pixels at every undo and redo step. | `cel_range_full_canvas_flip_rotate_replays_each_undo_state` | C03 | Partial (transformed Smart Objects awaiting O02) |

C03 tests live in [cel_range_transforms.rs](../../../crates/pixelee-editor/tests/cel_range_transforms.rs) and drive `Session::shift_range`, `flip_range`, `rotate_range` and `turn_for` in [commands/range.rs](../../../crates/pixelee-editor/src/commands/range.rs). The [C03 record](../tasks/C03.md#decisions) holds the scope and the user's answer to open question 31. These commands port LibreSprite's own range Flip and Rotate: each unique cel, then the selection once. Where an expected value is hard to work by hand, each range cel is compared with the single-cel command. The GUI path that lifts a range's masked pixels into Moving Pixels for Rotate, Flip and arrow-key MoveMask moved to C09, which lists it. The whole sprite checks angles with `turn_for` before `SpriteCommand::Rotate`. Smart Objects (O02) and tilemap layers (P18) do not exist yet.

### [C04](../tasks/C04.md) · Move drag state

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Move drag state | Exercise background, hidden, locked and non-movable active layers. With a range move eligible peers. Without it preserve single-cel routing. | `cel_range_move_drag_uses_available_targets_with_protected_active_layer` | C04 | Covered |
| Move drag state | If no target moves, verify background, hidden, locked and nothing-to-move tips, plus a failed write lock. A valid peer suppresses the active-layer error. | `cel_range_move_drag_reports_tips_in_priority_order` | C04 | Covered (Pixelee has no document write lock, so that tip cannot occur) |
| Move drag state | Move selected normal, reference and tilemap cels live. Snap only at release, follow the mask and label the transaction Cel Movement. | `cel_range_move_drag_previews_and_commits_once` | C04 | Partial (tilemap layers awaiting P18) |
| Move drag state | Cancel via Esc, Undo, Redo, Cancel action, tool-state exit and editor close. Restore start positions, previews, mask visibility and mouse release. Other commands are swallowed mid-drag. | `cel_range_move_drag_cancel_restores_cels_mask_and_capture` | C04 | Partial (frontend command swallowing awaiting C10) |
| Move drag state | A click without movement records nothing and invalidates Smart Object preview regions. Verify Auto Select clears the range according to the established rule. | `cel_range_move_drag_zero_delta_preserves_history_and_clears_preview` | C04 | Partial (Smart Object preview regions awaiting C06, Auto Select awaiting C10) |
| Move drag state | Block frame, layer and tool cycling only during drag. Zoom and scroll still work with tiled BOTH and the documented zoom levels. | `cel_range_move_drag_wheel_rejects_site_changes_but_keeps_view_controls` | C04 | Partial (wheel tool cycling and zoom levels awaiting C10) |

C04 tests live in [cel_range_move_drag.rs](../../../crates/pixelee-editor/tests/cel_range_move_drag.rs) and drive the Move tool through `Document`, with the range set by `Document::set_range` and the grid by `set_move_snap`. The [C04 record](../tasks/C04.md#decisions) holds the routing, tip, snap, cancel and guard decisions. Each drag moves the range's Move targets from the press with `Session::move_range`, and the release applies the snap. Esc (`Document::cancel`), Undo, Redo and any other way out of the drag restore the document through `Session::cancel_gesture` and record nothing. The single-cel Move keeps LibreSprite's checks, messages and lack of snapping. Frame, layer and range changes are ignored during a drag, and `Document::moving_cels` lets the frontend refuse tool cycling and other commands; that wiring, Auto Select Layer and the zoom levels belong to C10. Session steps have no labels, so "Cel Movement" is not recorded. Smart Objects (C06) and tilemap layers (P18) do not exist yet.

### [C05](../tasks/C05.md) · Render preview and onion isolation

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Render preview and onion isolation | At one frame, composite previews for two visible layers using layer order, opacity and blend. Replacing a preview does not erase another layer's entry. | `overlay_multiple_layers_keep_draw_order` | C05 | Covered |
| Render preview and onion isolation | A frame-specific preview changes only its target. Earlier and later frames sharing the same cel pixels keep the committed colours and positions. | `overlay_smart_preview_keeps_linked_frames_committed` | C05 | Covered |
| Render preview and onion isolation | A normal linked cel uses the shared preview in eligible linked frames. Match shared cel identity rather than coincidentally equal pixels. | `overlay_normal_preview_preserves_linked_data_behavior` | C05 | Covered |
| Render preview and onion isolation | Render committed previous-frame pixels for onion skin even when the active or onion frame owns a Smart Object preview, with several previews active at once. | `overlay_smart_previews_stay_out_of_onion_skin` | C05 | Covered |
| Render preview and onion isolation | Composite a nested group's preview in the current frame. Verify hidden descendants and selected-layer renders follow the ordinary compositor, and onion remains committed. | `overlay_groups_follow_visibility_and_keep_onion_committed` | C05 | Covered |
| Render preview and onion isolation | Render a partial rectangle crossing the old and new bounds and the canvas edge. Compare with a crop of the full preview. Old pixels disappear when a cel is replaced by the preview. | `overlay_region_matches_full_preview_and_erases_old_position` | C05 | Covered |
| Render preview and onion isolation | Update and remove one or all previews and compare committed pixels, geometry and shared identity to their initial state. Absence produces the ordinary render. Invalid frame, group or foreign-layer entries are rejected. | `overlay_removal_restores_committed_render_without_mutation` | C05 | Covered |

### [C06](../tasks/C06.md) · Smart Object targets in range Move

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Smart Object targets in range Move | Apply the same displacement to distinct poses on selected frames while preserving unselected and linked frame data. Include mixed normal, tilemap and Smart Object targets. | `cel_range_move_smart_object_uses_per_frame_base_pose` | C06 | Ignored (awaiting C06) |
| Smart Object targets in range Move | A range spanning every frame moves the layer and every override. A proper subset changes only overrides. Keep frame positions related correctly after undo and redo. | `cel_range_move_smart_object_all_frames_shifts_layer_and_overrides` | C06 | Ignored (awaiting C06) |
| Smart Object targets in range Move | Use baked pixels during preview and commit, preserving the source link and unselected frames. Record integer vs fractional offset policy before asserting subpixel values. | `cel_range_move_smart_object_missing_source_can_translate` | C06 | Ignored (awaiting C06) |
| Smart Object targets in range Move | Use transient overlays only for drag, remove them on Esc, cancel or zero delta, and repaint affected frames without a history step. Hide the affected Smart Object edges while dragging. | `cel_range_move_smart_object_preview_cancel_and_zero_delta_restore` | C06 | Ignored (awaiting C06) |
| Smart Object targets in range Move | Exercise a locked-group active layer with movable normal and Smart Object peers, partial tilemap movement, empty or missing cels, and the unchanged neighbours. | `cel_range_move_smart_object_target_hierarchy_handles_mixed_groups` | C06 | Ignored (awaiting C06) |

### [C08](../tasks/C08.md) · Stroke replay

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Stroke replay | Verify primary-only live painting with multiple cels/layers/frames and one grouped undo. Use the preview policy recorded for open question 29. | `cel_range_stroke_replay::paints_one_live_cel_and_replays_on_release` | C08 | Covered |
| Stroke replay | Skip cels sharing data with the primary before and after commit, and replay once per remaining editable data object. | `cel_range_stroke_replay::replay_deduplicates_primary_and_other_links` | C08 | Covered (painting a linked frame gives it its own pixels, so only the check after the live stroke applies; see the C08 record) |
| Stroke replay | Test missing, group, hidden, locked, reference and Smart Object active layers. Prefer a current-frame range cel before a different frame, including an allowed empty primary. | `cel_range_stroke_replay::primary_falls_back_when_active_layer_is_unusable` | C08 | Partial (Smart Object active layer awaiting O02) |
| Stroke replay | Selection and slice inks are not replayed. Cancel during an empty-primary stroke, discard all recorded steps and keep otherwise empty range slots empty. | `cel_range_stroke_replay::ignores_nonpaint_inks_and_cancelled_steps` | C08 | Partial (slice tool awaiting P16) |
| Stroke replay | A visible mask clips each cel's paint, including eligible background behavior. Keep the range after invalidating the timeline. | `cel_range_stroke_replay::replay_preserves_masks_and_timeline_range` | C08 | Covered |
| Stroke replay | Parameterize left/right pencil, blur, bucket, lines with symmetry or tiled mode, Shift+line and pixel-perfect. Last-policy shapes replay only the final step. | `cel_range_stroke_replay::replays_pencil_bucket_blur_and_shape_options` | C08 | Covered (last policy in `last_policy_tools_replay_only_the_final_step`, per-step keys in `replay_keeps_each_steps_modifiers`) |
| Stroke replay | With ordinary reference, use each cel's image. With Refer to All Layers, composite the correct target frame. Distinguish hole and edge fill cases. | `cel_range_stroke_replay::flood_fill_reads_each_targets_boundary` | C08 | Covered |
| Stroke replay | Keep tilemap site mode and force other cels to pixels. Cover mixed tilemap, raster, reference and Smart Object targets. | `cel_range_stroke_replay::mixed_raster_and_reference_targets` | C08 | Partial (raster and reference covered; tilemap awaiting P18 and P19, Smart Object awaiting O02) |

C08 replays a paint gesture over the range: the tool paints the primary cel live, and on release its recorded pointer steps run through the same tool on every other pixel target, as one undo step. Each replayed cel is compared with the same gesture run on that cel alone. Pixelee has no selection or slice ink on paint tools, so selection tools, the picker and the Move tool are simply never recorded.

### [C09](../tasks/C09.md) · Moving Pixels fallback

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Moving Pixels fallback | With locked, hidden, reference, group or Smart Object active layer, use the first eligible current-frame range cel before another frame. | `cel_range_moving_pixels_selects_editable_peer_of_protected_layer` | C09 | Partial (Smart Object active layer awaiting O02) |
| Moving Pixels fallback | Check GUI mask Rotate, Flip and non-wrap MoveMask across a mixed range. Verify zero-delta, protected nodes, visible mask, Auto Opaque from the target layer and one undo. | `cel_range_moving_pixels_applies_transform_to_selected_targets` | C09 | Covered (Auto Opaque in `cel_range_moving_pixels_takes_auto_opacity_from_each_target_layer`) |
| Moving Pixels fallback | Without an enabled visible range keep single-cel behavior. Test no eligible range target, no mask and preservation of neighbouring frames. | `cel_range_moving_pixels_uses_single_cel_when_range_is_hidden` | C09 | Covered |

C09 tests live in [cel_range_moving_pixels.rs](../../../crates/pixelee-editor/tests/cel_range_moving_pixels.rs) and drive `Document` with a range set. The [C09 record](../tasks/C09.md#decisions) holds the target, opacity and command decisions. Lifting the selection with a range takes the primary pixel target and every other pixel target into one `MovingPixels`, which moves, turns and flips them together and drops them as one undo step. Where a result is hard to work by hand, each range cel is compared with the same commands on that cel alone. Without floating pixels, `Document` routes Flip, Rotate without a selection and wrap MoveMask to C03's range commands. A zero MoveMask offset now returns at once for every target. The frontend decides whether the Timeline is visible: `Document` uses the range that `CelRange::routed` gives it, and an empty range counts as none. Smart Objects (O02) do not exist yet.

### [C10](../tasks/C10.md) · Timeline integration and status

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Timeline integration and status | Ctrl+X with Timeline focus clears selected image cels ahead of the canvas marquee. Canvas focus uses normal Cut. Record clipboard behavior and verify undo. | `cel_range_timeline_focus_routes_cut_to_range_or_canvas` | C10 | Ignored (awaiting C10) |
| Timeline integration and status | Test cell, layer and frame ranges, a hidden Timeline, no range, and the single clicked cel decision. Retain enabled range after paint. | `cel_range_timeline_visibility_controls_multi_cel_actions` | C10 | Ignored (awaiting C10) |
| Timeline integration and status | Hide or disable the Smart Object Move handle per the recorded range policy, route body drag to range Move, and show the documented status or tip. | `cel_range_timeline_handles_and_tips_reflect_active_layer` | C10 | Ignored (awaiting C10) |
| Timeline integration and status | Check position/delta, angle and scale when a drag updates, including clipped handles at different zoom levels and access to zoom/scroll while site-changing wheel actions are blocked. | `cel_range_timeline_status_preserves_zoom_and_drag_feedback` | C10 | Ignored (awaiting C10) |
| Timeline integration and status | Change target frames/layers during a properties edit, delete one target and confirm only dirty fields apply to the remaining set. Cover reset, tag-state apply and undo. | `cel_range_layer_properties_and_tag_states_follow_live_timeline` | C10 | Ignored (awaiting C10) |

### [C12](../tasks/C12.md) · End-to-end parity

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| End-to-end parity | Create layer/frame/cel ranges through the script API and drive Move, Cut, Fill, Stroke, Shift, Flip, Rotate and replay. Verify undo labels and exact before/after states. | `cel_range_script_api_covers_ranges_commands_and_undo` | C12 | Ignored (awaiting C12) |
| End-to-end parity | Create normal, linked, hidden, locked, reference, tilemap and Smart Object targets across nested groups. Exercise each applied scope and compare rendered pixels over Undo twice and Redo twice. | `cel_range_e2e_mixed_scene_matches_rendered_pixels_and_history` | C12 | Ignored (awaiting C12) |
| End-to-end parity | Apply moves and transforms to a frame subset, verify independent and linked neighbours, and confirm cleared Smart Object frames stay empty after mapping, reload and save/reopen. | `cel_range_e2e_frames_keep_unselected_and_cleared_slots` | C12 | Ignored (awaiting C12) |
| End-to-end parity | Edit two tagged objects with independent per-frame bases, save/reopen and compare baked cels, property maps and an exported sheet against the recorded workflow. | `cel_range_e2e_tag_states_and_sheet_export_round_trip` | C12 | Ignored (awaiting C12) |
| End-to-end parity | Recreate the walk-cycle reposition/transform and batch-polish scenarios with generated artwork. Verify resulting frame pixels, selection state, save and one undo per command. | `cel_range_e2e_walk_cycle_and_batch_frame_polish` | C12 | Ignored (awaiting C12) |
| End-to-end parity | Drive real Move/Rotate/Scale, including zero delta and Esc inside refinement. Check on-screen live preview, handles, separate onion imagery, Preview window, and no stale pixels or unexpected undo entries. | `cel_range_e2e_live_preview_cancel_matches_committed_scene` | C12 | Ignored (awaiting C12) |
