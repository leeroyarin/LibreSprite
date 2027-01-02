# Upstream Aseprite features acceptance matrix

This matrix maps the [upstream feature list](../import-upstream.md) to the P task cards. Identifiers name planned Rust tests. A row changes to `Covered` when its tests pass at the integrated revision. When a test is parameterized, run every listed case before marking the row Covered.

These are clean-room rows under the [import rules](../../../MIGRATION.md#import-rules). Expected values come from the public documentation, the ASE file specification, or a recorded observation of the running application, never from Aseprite source. A row marked `Observe first` names behaviour the docs leave open (the list numbers it in [Behaviour to observe](../import-upstream.md#behaviour-to-observe-in-the-running-application)). The implementing task records what it observed in its task record, then fixes the expectation.

ASE fixtures are generated with our own writer from the specification (P01). Do not use files saved by Aseprite or copied from its distribution.

## Document model and file format

### [P01](../tasks/P01.md) · Specification fixture corpus

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Corpus | The generator writes one fixture per chunk type and flag in the specification: header flags 1, 2 and 4; layer types 0, 1 and 2; cel types 0, 1, 2 and 3; chunks 0x2004 to 0x2023. Each fixture states what it exercises. | `spec_corpus_covers_every_chunk_and_flag` | P01 | Covered |
| Round trip | Every fixture opens, saves and reopens with an equal document. A chunk the model does not hold yet is reported as unsupported, not dropped silently. | `spec_corpus_round_trips` | P01 | Covered |
| Malformed input | Truncated chunks, sizes beyond the file, unknown chunk types and out-of-range indexes return errors without panicking. | `spec_corpus_rejects_malformed_chunks` | P01 | Covered |

### [P02](../tasks/P02.md) · Unknown chunks, cel extra, uncompressed save

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Unknown chunks | An unknown chunk survives load and save unchanged and in the same frame. | `unknown_chunks_are_preserved` | P02 | Covered (`crates/pixelee-codecs/tests/ase_extras.rs`, `ase_spec::spec_corpus_rejects_malformed_chunks`) |
| Deprecated chunk | The old slice chunk 0x2021 is ignored on read and not written. | `deprecated_slice_chunk_is_ignored` | P02 | Covered (`crates/pixelee-codecs/tests/ase_extras.rs`, `ase_spec::spec_corpus_round_trips`) |
| Cel extra | Precise cel bounds (0x2006) round-trip with the cel they follow. | `cel_extra_round_trips` | P02 | Covered (`crates/pixelee-codecs/tests/ase_extras.rs`, `ase_spec::spec_corpus_round_trips`) |
| Uncompressed save | With the raw cel preference, cels are written as type 0; by default they are compressed. The reader accepts both, and both reopen to the same pixels. | `ase_writes_raw_or_compressed_cels` | P02 | Covered (`crates/pixelee-codecs/tests/ase_extras.rs`) |
| Tag user data | A file with user data after the tags chunk assigns each user-data chunk to its tag in order, and leaves the last layer's and cel's user data unchanged. This guards against the LibreSprite association bug. | `tag_user_data_attaches_to_tags_not_layers` | P02 | Covered (`crates/pixelee-codecs/tests/ase_extras.rs`) |

### [P03](../tasks/P03.md) · User data and typed properties

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Owners | Sprite, layer, cel, tag, slice, tileset and tile each hold text, color and properties, and each round-trips. | `user_data_round_trips_on_every_object` | P03 | Covered |
| Flags | Flags 1 (text), 2 (color) and 4 (properties) alone and in every combination round-trip; absent parts stay absent. | `user_data_flag_combinations` | P03 | Covered |
| Property types | Each of the 19 property types in the specification round-trips, including its smallest and largest values. | `user_properties_every_type_round_trips` | P03 | Covered |
| Vectors and maps | Typed vectors, mixed vectors, nested maps and maps nested to the documented depth limit round-trip; one level deeper is rejected. | `user_properties_vectors_and_nested_maps` | P03 | Covered |
| Extension maps | Property maps keyed by an extension id (key not 0) are kept separate from the user's own map and round-trip. | `user_properties_extension_keyed_maps` | P03 | Covered |
| Association order | User data for the sprite, for each tag after the tags chunk, and for each tileset and tile is associated in the order the specification describes. | `user_data_association_order` | P03 | Covered |
| Tag color | A tag's color comes from its user data when present, and from the legacy RGB otherwise. | `tag_color_prefers_user_data` | P03 | Covered |
| Export | User properties appear in the sprite sheet JSON for layers, tags, cels and slices. | `sheet_json_includes_user_properties` | P03 | Partial (layers, tags and cels covered; slices await P17; upstream JSON field-naming check awaits observation 12) |

### [P04](../tasks/P04.md) · Tag direction, repeat and playback order

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Directions | Forward, reverse, ping-pong and ping-pong reverse (values 0 to 3) round-trip and produce their documented frame orders. | `tag_directions_produce_frame_order` | P04 | Covered (`crates/pixelee-core/tests/playback.rs`, `crates/pixelee-codecs/tests/ase_extras.rs::tag_directions_and_repeat_round_trip`) |
| Repeat | Repeat 0 loops in the editor and plays once in export; repeat 1 plays once; repeat N plays N times. | `tag_repeat_counts` | P04 | Covered (`crates/pixelee-core/tests/playback.rs`, `crates/pixelee-ui/src/timeline.rs::tests::playback_stops_after_finite_tag_repeat`) |
| Ping-pong repeat | How a repeat counts with ping-pong, and whether end frames show twice. | `tag_ping_pong_repeat_counting` | P04 | Covered (`crates/pixelee-core/tests/playback.rs`; observed item 1: each one-way leg counts as 1 repeat, repeat 0 exports 2 legs, turnaround endpoints never duplicate) |
| Nested tags | Overlapping and nested tags give the documented order; play subtags follows the inner tag. | `tag_nested_and_subtag_playback` | P04 | Covered (`crates/pixelee-core/tests/playback.rs`; observed item 1: subtags follow inner direction/repeat, reverse parent leg reverses inner subtag, `--play-subtags` off exports ascending range once) |
| Single frame | A one-frame tag with every direction yields that frame. | `tag_single_frame_every_direction` | P04 | Covered (`crates/pixelee-core/tests/playback.rs`) |

### [P05](../tasks/P05.md) and [P06](../tasks/P06.md) · Pixel aspect ratio and grid

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Pixel ratio | 1:1, 2:1 and 1:2 round-trip in the header; a zero in either byte reads as 1:1. | `pixel_ratio_round_trips` | P05 | Covered (`crates/pixelee-codecs/tests/ase_extras.rs`) |
| Grid | Grid origin and size round-trip; size 0 means no grid; a new sprite defaults to 16×16. | `grid_round_trips_and_defaults` | P05 | Covered (`crates/pixelee-codecs/tests/ase_extras.rs`) |
| Sprite properties | Changing the pixel ratio and grid is one undoable edit. | `sprite_properties_edit_is_undoable` | P05 | Covered (`crates/pixelee-editor/tests/sprite.rs`, `crates/pixelee-ui/src/dialogs/mod.rs`) |
| Display | A 2:1 sprite is drawn twice as wide on screen. | `view_draws_non_square_pixels` | P06 | Covered (`pixelee-ui/src/view.rs`) |
| Export | Export with "Apply pixel ratio" scales the output; without it the output keeps sprite pixels. | `export_applies_pixel_ratio_when_asked` | P06 | Covered (`pixelee-studio/tests/pixel_ratio.rs`, `pixelee-ui/src/dialogs/output.rs`) |
| Ratio list and snapping | The full list of ratios and whether tools snap in screen or sprite pixels. | `pixel_ratio_options_and_snapping` | P06 | Covered (`pixelee-ui/src/view.rs`, `pixelee-ui/src/dialogs/output.rs`) |

### [P07](../tasks/P07.md) · Addition, Subtract and Divide

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Formulas | Each mode gives its standard result on opaque pixels, including clamping at 0 and 255 and division by zero in Divide. | `blend_addition_subtract_divide_values` | P07 | Covered |
| Opacity | Each mode with layer and cel opacity, and over a transparent bottom. | `blend_new_modes_with_opacity` | P07 | Covered |
| File | Blend values 16, 17 and 18 round-trip. | `blend_new_modes_round_trip` | P07 | Covered |

### [P08](../tasks/P08.md) and [P09](../tasks/P09.md) · Layer groups

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Nesting | Groups nest several levels deep and round-trip with child levels and the collapsed flag (32). | `layer_groups_nest_and_round_trip` | P08 | Covered (`pixelee-codecs/tests/ase_extras.rs`) |
| Visibility and lock | A hidden or locked parent hides or locks its children when drawing and editing, while each child keeps its own flags. | `layer_group_parent_flags_apply_to_children` | P08 | Covered (`pixelee-core/tests/sprite_model.rs`, `pixelee-editor/tests/layer_commands.rs`) |
| Group opacity and blend | With header flag 2, group opacity and blend apply; without it they are ignored. | `layer_group_opacity_and_blend` | P08 | Covered (`pixelee-core/tests/blend_modes.rs`, `pixelee-codecs/tests/ase_spec.rs`) |
| Composition | Pass-through vs isolated composition of a group. | `layer_group_composition_mode` | P08 | Covered (`pixelee-core/tests/blend_modes.rs`) |
| Create | New group with and without a timeline range; with a range, the selected layers move into it. | `new_group_wraps_selected_range` | P09 | Covered on Windows by new_group_wraps_selected_range |
| Expand and collapse | Expanding and collapsing a group changes only the collapsed flag. | `group_expand_collapse` | P09 | Covered on Windows by group_expand_collapse and timeline_group_fold_routes_to_a_layer_edit |
| Toggle children | Toggling visibility of all children of a group. | `group_toggle_children_visibility` | P09 | Covered on Windows by group_toggle_children_visibility |
| Move | Dragging layers into and out of groups changes their parent and order, as one undo step. | `drag_layers_into_and_out_of_groups` | P09 | Covered on Windows by drag_layers_into_and_out_of_groups |

### [P10](../tasks/P10.md), [P11](../tasks/P11.md) and [P12](../tasks/P12.md) · Cel z-index, reference layers, UUIDs and external files

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Z-index order | Cels draw in order of layer index plus z, then z. Cover 0, +N, -N and the ends of the 16-bit range, and ties. | `cel_z_index_draw_order` | P10 | Covered (`pixelee-core/tests/sprite_model.rs`) |
| Z-index file | Z-index round-trips. | `cel_z_index_round_trips` | P10 | Covered (`pixelee-codecs/tests/ase_extras.rs`) |
| Z-index and groups | Whether z-index can move a cel across a group boundary. | `cel_z_index_with_groups` | P10 | Covered (`pixelee-core/tests/sprite_model.rs`) |
| Reference layer | The reference flag (64) round-trips; Paste Special creates a reference layer. | `reference_layer_flag_and_paste_special` | P11 | Covered (`pixelee-codecs/tests/ase_extras.rs`, `pixelee-editor/tests/clipboard.rs`) |
| Reference behaviour | Inclusion in export, flatten, eyedropper, onion skin and sprite sheets; locking; default opacity. | `reference_layer_exclusions` | P11 | Covered (`pixelee-core/tests/sprite_model.rs`, `pixelee-editor/tests/clipboard.rs`, `pixelee-studio/tests/atlas.rs`) |
| Layer UUIDs | With header flag 4, every layer has a UUID that round-trips and survives copying the layer within the sprite; without the flag none is written. | codecs `ase_external_files::layer_uuids_round_trip_and_survive_copy` | P12 | Covered (a copied sprite and Save a Copy keep each UUID; Duplicate Layer gives the copy its own; a layer without one gets a stable derived version 4 UUID when saved) |
| External files | Entries of types 0 to 3 round-trip; a reference to a missing external file reports a clear error or warning without losing the rest. | codecs `ase_external_files::external_files_chunk_round_trips`, `external_files_assign_extension_ids` | P12 | Covered (a property map whose key names no extension is kept and reported in `Project::warnings`; a malformed chunk keeps the file's bytes and refuses an edited save) |

### [P13](../tasks/P13.md) and [P14](../tasks/P14.md) · Color profiles

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Profile chunk | None, sRGB and embedded ICC round-trip, including the fixed-gamma flag and value. | `color_profile_chunk_round_trips` | P13 | Covered |
| Images | An ICC profile embedded in PNG and JPEG is read and written back. | `png_jpeg_embedded_icc_round_trips` | P13 | Covered |
| Assign | Assigning a profile keeps pixel values. | `assign_profile_keeps_pixel_values` | P14 | Covered (`sprite_dialog_assigns_and_converts_profiles_in_separate_undo_steps`, `sprite_dialog_keeps_embedded_profiles_until_another_profile_is_selected`) |
| Convert | Converting keeps the appearance: a known color in one profile maps to its expected value in the other within a tolerance. | `convert_profile_keeps_appearance` | P14 | Covered. sRGB, linear and fixed-gamma sRGB conversion of palettes, RGBA and grayscale cels and tiles (`profile_conversion_follows_the_curves_and_refuses_what_it_cannot_convert`, `sprite_dialog_converts_grayscale_to_custom_gamma`), and ICC conversion to and from Display P3 within 2 levels for every rendering intent (`icc_conversion_uses_the_profiles_and_the_rendering_intent`). |
| Edge cases | Rendering intent, missing or unknown profiles, and the screen profile. | `color_profile_edge_cases` | P14 | Partial. Rendering intent choice, missing and unreadable profiles, non-RGB ICC profiles, grayscale ICC sprites, Smart Objects, external tilesets and unknown new-sprite settings are covered. The screen profile is open (observe first, 11). |

### [P15](../tasks/P15.md), [P16](../tasks/P16.md) and [P17](../tasks/P17.md) · Slices

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Model | A slice has a name, color, user data and per-frame keys with bounds, an optional 9-slice center and an optional pivot. All round-trip with flags 1 and 2 in each combination. | `slice_round_trips_keys_center_and_pivot` | P15 | Covered |
| Keys | The key in effect for a frame is the latest key at or before it; a key with width 0 hides the slice from that frame on. | `slice_key_lookup_and_hiding` | P15 | Covered |
| Tool | Creating by drag, selecting by touching with a marquee, moving and resizing several, deleting, and editing properties each make one undo step. | `slice_tool_edits_are_undoable` | P16 | Partial. Desktop command routing, selection-based creation, property undo, deletion, key preservation, and ASE save/reopen passed on Windows. The canvas tool adds drag creation, marquee selection and group move. Windows tests verify the J binding, no changes to pixels, selection without an undo entry, and a single undo step that restores all moved slices. Windows tests also cover grouped resize with center and pivot scaling and undoable group deletion. An injected pointer double-click opens the topmost slice's properties. Aseprite 2.0 dev+497e5989e validates name, bounds, center, pivot, color and user text after a byte-identical Pixelee ASE round trip. Independent native gesture verification remains open. |
| Clipboard | Copy, paste and duplicate create independent slices with unique names. | `slice_copy_paste_duplicate` | P16 | Partial. Duplicate preserves keys and user data, assigns a unique name and undoes in one step. Windows tests now cover independent typed slice copies, cross-document paste, unique names, failure with too few destination frames and grouped undo. Native interactive verification remains open. |
| Export | `meta.slices` in the sheet JSON lists name, color and keys with frame, bounds, center and pivot. `--split-slices`, `--slice` and `--list-slices` behave as documented. | `slice_export_json_and_cli`, `slice_options_cut_saves` | P17 | Covered. Slices use their bounds on frame 0 for every frame; per-frame keys are not followed. |

### [P18](../tasks/P18.md) to [P21](../tasks/P21.md) · Tilemaps and tilesets

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Tileset chunk | Tilesets round-trip with their flags, base index, tile size and tiles; tile 0 is the empty tile. | `tileset_round_trips` | P18 | Covered |
| Tilemap cels | Cel type 3 round-trips tile ids with X, Y and diagonal flip bits, using the masks in the file. | `tilemap_cel_round_trips_with_flips` | P18 | Covered |
| Base index | Base index 1 and 0 change only how tiles are numbered for the user. | `tileset_base_index_numbering` | P18 | Covered |
| Convert | Converting an image layer to a tilemap uses the current grid and reuses identical tiles. | `convert_layer_to_tilemap_uses_grid` | P19 | Covered (`pixelee-core/tests/tileset_edit.rs`, `pixelee-editor/tests/tilemap.rs`) |
| Draw Tiles | Drawing tiles writes tile ids, with the foreground and background tile, and each flip. | `draw_tiles_mode_writes_ids` | P19 | Covered (`pixelee-core/tests/tileset_edit.rs`, `pixelee-editor/tests/tilemap.rs`) |
| Manual mode | Draw Pixels in manual mode edits the tile shared by every use, without creating tiles. | `draw_pixels_manual_edits_shared_tile` | P19 | Covered (`pixelee-core/tests/tileset_edit.rs`, `pixelee-editor/tests/tilemap.rs`) |
| Auto and Stack | Auto creates or reuses tiles and removes unused ones; Stack adds new tiles. Timing of removal, flipped matching and ordering are observed first. | `draw_pixels_auto_and_stack_modes` | P20 | Covered (`pixelee-core/tests/tileset_edit.rs`, `pixelee-editor/tests/tilemap.rs`) |
| Tileset panel | Choosing, copying and pasting tiles between tilemap layers; Export Tileset writes the tiles as an image. | `tileset_panel_copy_paste_and_export` | P21 | Covered. Windows tests check brush picks, drawing modes, plain, Shift-range and Ctrl/Command-toggle selection with the empty-tile rules, batch copy and paste across documents with depth conversion and user data as one undo and redo step (`tileset_panel_multi_tile_copy_paste_undoes_as_one_step`, `clipboard_appends_tiles_in_order_as_one_undo_step`), and PNG tile order and pixels against the two-slot and four-slot references, row wrapping at the image limit and indexed export (`export_wraps_rows_at_the_image_limit_and_converts_indexed_tiles`). Mouse gestures in the running app are not yet checked by hand. |

## Drawing tools, inks and brushes

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Gradient | Linear and radial gradients from foreground to background, in RGB and HSL, with no dithering and with each ordered matrix. Cover a zero-length drag. | `gradient_tool_shapes_spaces_and_dithering` | P22 | Covered (`pixelee-editor/tests/gradient.rs`) |
| Conversion dithering | Converting to indexed with none, ordered (each matrix), old and Floyd-Steinberg dithering, and the dithering factor at 0 and 100%. Results are deterministic. | `color_mode_conversion_dithering_options` | P23 | Covered |
| Conversion CLI | `--color-mode`, `--dithering-algorithm` and `--dithering-matrix`, including invalid values. | `cli_color_mode_and_dithering_flags` | P23 | Covered |
| Outline | Outline color, inside and outside placement and matrix shape, on one cel, several cels and in tiled mode. | `outline_filter_options` | P24 | Covered; item 9 assumed, not observed ([upstream-filters.md](upstream-filters.md)) |
| Hue/Saturation | HSV and HSL, addition mode, and each channel target; zero adjustment changes nothing. | `hue_saturation_filter_options` | P24 | Covered |
| Brightness/Contrast | Each slider at minimum, zero and maximum, with clamping. | `brightness_contrast_filter_options` | P24 | Covered |
| Dynamics | Pressure and velocity for size, angle and gradient, with thresholds and minimum and maximum; a mouse uses velocity only. | `dynamics_map_pressure_and_velocity` | P25 | Partial. Every row, sensor, threshold, minimum and the mouse and script cases are tested (`pixelee-editor/tests/dynamics.rs`, the desktop pen and sensor tests, `scripted_pressure_drives_the_dynamics_of_the_presets`). Velocity normalisation, threshold maths and the gradient row are decisions (observe first, 8), and no pen was used. |
| Stabilizer | On and off; with it on, a jittery path is smoothed. | `stabilizer_smooths_strokes` | P25 | Partial. On, off, the trailing distance, jitter inside the distance and Shift straight lines are tested; the distance unit and default are decisions (observe first, 8). |
| 8-connected fill | 4- and 8-connected fill crossed with contiguous on and off and stop at grid. | `fill_connectivity_options` | P27 | Covered (`pixelee-editor/tests/fill_options.rs`, `pixelee-core/tests/floodfill_connectivity.rs`, `toolbox::tests::context_fill_options_reach_the_bucket`) |
| Fill and stroke selection | Fill and stroke with and without a selection, and stroke with brush sizes 1 and 3. | `fill_and_stroke_selection` | P27 | Covered (`pixelee-editor/tests/selection_layers.rs`, `edit_special::tests::edit_menu_fills_and_strokes_the_selection`); without a selection both do nothing, assumed, not observed |
| Rounded rectangles | Corner radius 0, small and larger than half the side; filled and outline. | `rounded_rectangle_radius` | P27 | Covered (`pixelee-editor/tests/shape_options.rs`) |
| Rotated shapes | Rectangles and ellipses rotated by an angle, filled and outline. | `rotated_rectangle_and_ellipse` | P27 | Covered (`pixelee-editor/tests/shape_options.rs`, `toolbox::tests::context_shape_options_reach_the_rectangle`); the angle is a context bar field, not an Alt drag |
| Brush flip and rotate | A custom brush flipped on X, Y and the diagonal and rotated, then used to stamp. | `custom_brush_flip_and_rotate` | P27 | Covered (`pixelee-editor/tests/shape_options.rs`); context bar buttons, not Space shortcuts |
| Shading ramp ends | Clamp or wrap at the ends of the ramp, and colors outside it, in each color mode. | `shading_ink_ramp_ends` | E02 | Observe first (2) |
| Symmetry | A mid-pixel axis and reset to the view center. | `symmetry_mid_pixel_axis_and_view_reset` | E04 | Observe first (7) |

## Selection and transformation

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Intersect | Replace, add, subtract and intersect with each selection tool and with color range. | `selection_modes::selection_modes_with_every_tool`, `selection_modes::intersect_starts_from_the_shown_selection_only`, `selection_modes::intersect_keys_select_inside_the_selection_and_take_their_turn`, `selection_modes::color_range_honours_every_selection_mode` | P26 | Covered |
| Range transform | With a range of layers, frames or cels, flip, rotate, scale and clear apply to every cel in one undo step; with no range only the active cel changes; the preference turns it off. | `range_transform::transform_applies_to_timeline_range`, `range_transform::without_a_range_or_with_range_transforms_off_only_the_active_cel_changes`, `range_transform::clear_hides_the_selection_and_reports_locked_layers` | P26 | Covered (the preference is the Document's `set_range_transforms` flag; its Preferences control belongs to U08) |
| Skew | Skew from the handles with the default and a custom pivot. | `skew_with_pivot` | P27 | Covered (`pixelee-editor/tests/skew.rs`); editor handle only, like scale and rotate, until the desktop draws pixel handles |
| New layer via copy or cut | With and without a selection, and on a background layer. | `new_layer_via_copy_and_cut` | P27 | Covered (`pixelee-editor/tests/selection_layers.rs`, `edit_special::tests::edit_menu_makes_layers_via_copy_and_cut`) |
| Paste Special | Paste as a new sprite, a new layer and a new reference layer. | `paste_special_targets` | P27 | Covered (`pixelee-editor/tests/selection_layers.rs`, `edit_special::tests::paste_special_commands`) |

## Timeline and playback

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Non-adjacent selection | Ctrl-click toggles layers and frames, Shift-click extends, and each range command acts on exactly the selected items. | core `range_pick::timeline_non_adjacent_selection`, with `timeline_pick_kind_change_starts_a_new_range`, `timeline_shift_extends_from_the_anchor` and `timeline_span_takes_missing_coordinates_from_the_pick`; the clicks in ui `timeline::tests::cel_grid_picks_ranges_with_modifiers_and_drags` and a non-adjacent Cut in ui `desktop::timeline_range::cel_range_timeline_focus_routes_cut_to_range_or_canvas` | P31 | Covered |
| Thumbnails | Off and three sizes, plus an optional marker overlay. | `timeline_thumbnails`, `preferences_round_trip_without_losing_unrelated_profile_data` | P32 | Covered. Cached thumbnails preserve aspect and alpha. Size and marker setting round-trip through the desktop profile. |
| First frame number | 0, 1 and another value change only the displayed numbers. | `timeline_first_frame_number`, `preferences_round_trip_without_losing_unrelated_profile_data` | P32 | Covered. Display numbering is independent of the frame ID and persists across restarts. |
| Tag dragging | Resize both tag edges and move frames across overlapping tags. | `timeline_routes_tag_edge_drags_to_the_selected_row`, `timeline_move_frames_across_overlapping_tags` | P32 | Covered. Right and left handles, stale drags, frame move, tag metadata, and undo. |
| Playback options | Play once, play all, rewind on stop and play subtags, with direction and repeat. | `playback_options`, `playback_stops_after_finite_tag_repeat` | P32 | Covered for desktop playback. Play all ignores tags; the preview uses the current tag. |
| Tag groups | Non-overlapping tags share a band. Focus limits playback to the selected band. The frame + menu exposes its tags. | `timeline_tag_groups` | P32 | Covered for band grouping and playback selection. Frame menu uses the frame intersection. Direct upstream UI comparison pending. |
| Dropped files | One image or an ordered batch dropped on a cel, frame header, or layer label. | `timeline_file_drop`, `timeline_grid_dispatches_the_drop_position` | P32 | Covered with Windows SDL/OLE smoke for all three targets and undo for each target. Native Linux and macOS smoke pending. |

## Export, sprite sheets and CLI

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Export As | Resize factor; layers (visible, one, groups); frames (all, selected, a tag); direction; pixel ratio; play subtags; export area (selection or slice); ignore empty; relative and absolute paths; remembered settings. | `export_as_dialog_options` | P28 | Partial. Windows tests cover crop, layer isolation, pixel ratio, source preservation, Repeat Last Export, selected GIF frames in reverse order with empty-frame filtering, nested tag order and duration in WebP, ping-pong playback and absolute or document-relative destination resolution. Aseprite 2.0 dev+497e5989e batch reference and Pixelee GIF tests agree on both ping-pong directions: 120/200/400/200 ms and 400/200/120/200 ms. Native interactive verification and numbered static-image sequences remain open. |
| Export for Twitter | What the option changes. | `export_for_twitter` | P28 | Observe first (12). Public documentation identifies a last-frame timing correction, and a maintainer says the duration is quartered. Native output comparison is still needed, including still-image handling. [Exporting](https://aseprite.org/docs/exporting/) [Maintainer note](https://community.aseprite.org/t/export-for-twitter/16217) |
| Sheet extras | Trim by grid, trim sprite vs cells, extrude, merge duplicates, split layers and tags, power-of-two size, tag-name format and `{duration}`, each alone and with trim plus extrude. | `sprite_sheet_extra_options_trim_cels_or_the_whole_sprite`, `sprite_sheet_extra_options_trim_by_grid`, `sprite_sheet_extra_options_extrude_edges`, `sprite_sheet_extra_options_merge_duplicates`, `sprite_sheet_extra_options_power_of_two_and_names` | P29 | Covered for the library in `crates/pixelee-studio/tests/atlas_extras.rs`. Split layers and tags in the export dialog and the CLI flags for the new options are outside P29 (pixelee-ui, P30). |
| Sheet JSON | Frames, tags with direction and repeat, layers and slices follow the documented schema; field order and naming are observed first. | `sprite_sheet_json_schema_lists_tags_with_repeat_and_names`, `sprite_sheet_json_schema_lists_slices_once`, `sprite_sheet_json_schema_keeps_the_documented_fields` | P29 | Covered. Field names follow the public documentation and observed output; the tag `repeat` is a string and an unset slice colour is blue, decisions 5 and 6 in P29. Field order in the JSON hash is not compared. |
| Sheet import | Padding, columns and rows, and each sheet type. | `sprite_sheet_import_options_pad_and_limit_tiles` | P29 | Partial. `import_grid_with` takes padding and column and row limits for each sheet type; the Import Sprite Sheet dialog does not show them yet (pixelee-ui). |
| CLI flags | Each flag listed as missing in the upstream list works alone and with the options it combines with, and rejects invalid values. | `cli_upstream_flags_shape_the_sheet`, `cli_upstream_flags_list_layers_groups_and_slices`, `cli_upstream_flags_pick_layers_and_frames`, `cli_upstream_flags_split_tags_and_grid`, `cli_upstream_flags_preview_writes_nothing`, `cli_upstream_flags_export_tilesets` | P30 | Covered, except `--split-slices` and `--slice`, which P17 adds with slice export. |
| CLI order | Options apply to the sprite opened before or after them as documented; `--layer` can repeat; every filename placeholder expands. | `cli_argument_order_and_placeholders` | P30 | Covered. Filters apply to the next sprite, `--save-as` to the one before it, and a `--save-as` path with placeholders names files after the opened sprite. |
| SVG | Saving SVG writes one rectangle per opaque pixel run and leaves transparent pixels out. | `svg_save_pixels_and_transparency` | P30 | Covered. Write-only; partly transparent runs use `fill-opacity`. |

## Workspace, keys, extensions and scripting

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Wheel and drag bindings | Wheel and drag-value actions, context-aware keys, X1 and X2 buttons and search by shortcut; conflicting bindings are reported. | `input_bindings_options` | P33 | Partial. Tests cover search labels, tool cycling, side buttons, wheel dispatch, selection context, three drag values, and temporary eyedropper routing. Remaining tool and modifier settings and physical-device verification are open. |
| Key file schema | The key file format. | `key_file_schema` | P33 | Partial. Windows tests cover keyboard and pointer export round trips, disabled defaults, 65 mapped command IDs, exact command parameters, Normal layer navigation, normal and quick tools, and action modifiers. Portable Aseprite 2.0 dev+497e5989e loaded the exact Pixelee export. Live checks covered command remaps, a removed default, and the imported Timeline toggle. Native settings showed the drag, quick eyedropper and F6 action. Physical-input acceptance remains open. [Published v1 example](https://community.aseprite.org/t/quick-zoom-shortcut-stops-working-while-on-selection-tools/28098) |
| Extensions | Install, disable and uninstall each contribution type (theme, palette, keys, language, dithering matrix, script); preferences survive a reinstall. | `extension_lifecycle` | P34 | Ignored (awaiting P34) |
| Package schema | The package manifest fields. | `extension_package_schema` | P34 | Observe first (13) |
| Scripting direction | Whether scripting follows the Aseprite Lua API or extends the JavaScript API is decided first; then each object gets method, error and transaction rows. | `script_slices_read_their_fields`, `script_slices_write_their_fields`, `script_slices_refuse_bad_values`, `script_slices_are_added_and_removed` | P35 | Covered for the first slice, Slice objects. Decided in P35: extend the JavaScript API, no Lua. Later slices add Frame, Tileset, Tile, Properties, Uuid, Editor, Window, Events and the rest. |
| Transactions | A script transaction is one undo step, and an error inside it rolls everything back. | `script_transaction_is_one_undo_step` | P35 | Covered, with slice edits; nested and asynchronous transactions are covered by the existing `pixelee-scripting` api and steps tests. |
| Layouts | Default and mirrored layouts, a saved user layout, and the timeline on each edge. | `workspace_layouts` | P36 | Ignored (awaiting P36) |
| Run Command | Running a command by name, a math expression and an inline script. | `run_command_window` | P36 | Ignored (awaiting P36) |
| Recovery | Reopen the last closed file; keep edited sprites between sessions for the set number of days; recover after a crash mid-stroke. | `data_recovery_options` | P37 | Covered (`pixelee-editor/tests/recovery.rs`, `pixelee-ui/src/desktop.rs`) |
| Recovery timing | Retention and the timing for keeping closed sprites in memory. | `data_recovery_retention_timing` | P37 | Covered (`pixelee-editor/tests/recovery.rs`, `pixelee-ui/src/profile.rs`) |
