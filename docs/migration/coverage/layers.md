# Layer command coverage

[E07 task](../tasks/E07.md) and [shared editor tests](../../../crates/pixelee-editor/tests/layer_commands.rs).

| Behavior | Passing test |
| --- | --- |
| Create and name a group, duplicate its linked pixels, move a subtree with stable IDs, reject cycles and deletion of the last layer, and undo or redo removal | group_edits_preserve_ids_links_and_undo |
| Change name, opacity and blend mode, signal metadata and visual changes, and skip no-op history | properties_distinguish_rename_and_render_changes |
| Merge neighboring image layers in a group, reject merging a group, preserve linked-frame pixels, and undo the merge | merge_down_preserves_frames_with_no_upper_cel |
| Convert a group child to a root background, fill empty frames, reject a second background, and restore a normal layer | background_conversion_reparents_and_fills_missing_frames |
| Flatten visible cels in RGBA, grayscale and indexed documents, then undo | flatten_uses_visible_pixels_at_every_depth |
| Match the LibreSprite indexed splash reference after flattening | indexed_flatten_matches_the_libresprite_splash_reference |

The core command can duplicate a group and its children, as E07 asks. LibreSprite 1.3 enables its duplicate command for image layers. Native dialog, timeline interaction, and multi-layer selection are covered by the frontend and range tasks.
