# Frame, cel, and tag command coverage

[E08 task](../tasks/E08.md) and [shared editor tests](../../../crates/pixelee-editor/tests/frame_commands.rs).

| Behavior | Tests |
| --- | --- |
| Reverse frames, remove a linked source, retain positions and pixels, reject deleting every frame, and undo | frame_reversal_and_removal_reanchor_linked_pixels |
| Duplicate a frame, insert an empty frame, retain per-frame palettes and durations, and change duration ranges | duplicate_and_insert_keep_durations_and_indexed_palettes |
| Duplicate a continuous layer as a link and unlink a cel | duplicate_respects_prefer_linked_cels |
| Copy and move cels across layers, link within a layer, reject forward links, and clear cels with dependent links | copying_moving_and_clearing_do_not_retarget_other_links |
| Copy and clear opaque background cels and insert an empty frame with a full-canvas background | background_copy_clear_and_empty_frame_keep_canvas_sized_pixels |
| Set cel properties, create/edit/delete tags and loop ranges, navigate without creating undo entries, and reopen an ASE with the metadata intact | cel_properties_loop_and_tags_round_trip_through_ase |
| Export original and reversed frame pixels and compare against the stored LibreSprite 1.3 PNGs in all three depths | reversed_frames_match_libresprite_reference_pixels_at_each_depth |
| Reanchor siblings when clearing a linked source, and unlink only the selected cel | clearing_a_link_root_keeps_other_cels_linked_and_unlinking_is_local |
| Duplicate continuous cels before their source while preserving their links | duplicating_a_continuous_frame_before_itself_keeps_both_cels_linked |

Reversing frames preserves the tag ranges as timeline sections. Inserting and removing frames adjust tag endpoints. Empty background frames default to opaque black in RGBA and grayscale and the transparent index rendered as a background in indexed mode. Native timeline selection and dialogs belong to U03. Multi-cel range actions belong to C01 and its follow-ups.
