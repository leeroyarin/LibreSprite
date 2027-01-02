# Six Surface and Model Studio acceptance matrix

This matrix maps [group 1 of your aseprite2 features](../import-own.md#group-1-easymetric-model-studio) to the S and M tasks. Identifiers name planned Rust tests. Run every listed case in a parameterized row before marking it Covered.

Write tests from the inventory's behavioral descriptions and independent inputs under the [import rules](../../../MIGRATION.md#import-rules). Reserve pixel goldens for small deterministic scenes. For runtime interactions use the [UI strategy](../testing.md#test-levels), and inject a clock for time-sensitive effects where the harness supports it.

Rows marked Decision needed refer to the numbered [open questions](../import-own.md#open-questions-and-ambiguous-behaviour). Record the decision on the owning card before freezing expected values. The inventory excludes agent-hub error posting, the bridge.lua dialogs and the paint-on-preview design. Any change to that scope belongs in Q11.

## Six Surface Studio

### [S01](../tasks/S01.md) · face table, axes, layout maths, name matching

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Face table | Check TOP, DOWN, FRONT, BACK, RIGHT and LEFT against the documented names, colors, grid slots and camera presets. | `face_table_preserves_six_orientations` | S01 | Covered (`pixelee-model3d/tests/surface.rs`) |
| Axes and names | Use asymmetric corner pixels to verify each u/v-to-model mapping. Match each prefix, mixed case and the Bottom alias. Reject unknown names. | `face_axes_and_aliases_resolve` | S01 | Covered (`pixelee-model3d/tests/surface.rs`); the first matching slice wins, and only one prefix is stripped |
| Face rects | Use the frame-zero key when present. Otherwise derive six equal rectangles from width ÷ 3 and height ÷ 2. | `face_rect_uses_zero_key_or_grid` | S01 | Covered (`pixelee-model3d/tests/surface.rs`); a canvas under 3×2 gives 1×1 faces |
| Sheet grid and limits | Verify column and row maxima with unequal shapes and no gaps. W/H come from Front and D from Right. Check face 1–1024 and model 1–256 boundaries. | `face_layout_uses_exact_sheet_bounds` | S01 | Covered (`pixelee-model3d/tests/surface.rs`); a linked resize clamps only the new sides to 256 |

### [S02](../tasks/S02.md) · sampling, Base clip, symmetric fallback, depth decode

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Base and Texture | Composite partial-alpha Texture over Base. Cover absent or transparent Texture, Texture outside Base, and Base alpha at 16 and 17. Base defines solidity. | `surface_sampling_follows_base_silhouette` | S02 | Covered (`pixelee-model3d/tests/surface_sampling.rs`); the sampler is headless and the preview and carving use it in later tasks (S03, S04); an opaque Texture keeps the Base alpha (decision in S02) |
| Mirrored fallback | Exercise each empty opposite face and asymmetric colors. Top/Down flips v and Front/Back and Right/Left flip u. Cover both faces populated. | `empty_face_mirrors_only_its_opposite` | S02 | Covered (`pixelee-model3d/tests/surface_sampling.rs`) |
| Depth samples | Distinguish absent depth, transparent holes, grayscale black, 128 and 255. | `surface_depth_distinguishes_flat_and_holes` | S02 | Covered (`pixelee-model3d/tests/surface_sampling.rs`); decode, D and the signed offset; carving with them is S03 |

### [S03](../tasks/S03.md) · carving, links, depth sculpt, padding, cache

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Volume shapes | Compare no active pair against a solid cube and one pair against a three-voxel slab at each pivot axis. | `active_pairs_choose_cube_or_slab` | S03 | Covered (`pixelee-model3d/tests/carving.rs`); pivots outside 0..100 clamp into the box |
| Column union | Cover linked, unlinked, empty second face, and first painted Base with an asymmetric hole. Linked holes stay hollow and Base-first suppresses union. | `linked_and_base_first_faces_preserve_holes` | S03 | Covered (`pixelee-model3d/tests/carving.rs`); all three columns; a linked column whose upper face is empty is inactive (decision in S03) |
| Sculpt | Check 128 on the face, brighter extending outward, darker inward, black to center and transparent through the volume. Verify offset rounding and outward padding. | `depth_sculpt_clips_or_pads_volume` | S03 | Covered (`pixelee-model3d/tests/carving.rs`); growth past the 128 cap is cut |
| Opposite black texels | Resolve center pinch versus minimum thickness before asserting the center voxel. | `opposite_black_depth_follows_decision` | S03 | Covered (`pixelee-model3d/tests/carving.rs`); Q5 decided in S03: the C++ pinch, empty on an even side and the centre voxel on an odd one, for review |
| Grid and cache | Check grid 8–128 and nonuniform dimensions, including a downsampled 256-wide model. Content change invalidates, camera movement reuses, and a ninth distinct volume evicts. | `voxel_bounds_and_volume_cache` | S03 | Covered (`pixelee-model3d/tests/carving.rs`); the cache is a value the renderer owns (S04) |

### [S04](../tasks/S04.md) · raymarcher, camera, lighting, styles, normal and depth maps

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Camera and output | Use asymmetric geometry to verify yaw 0 Front and right-vector sign. Check Center/Base pivots and output side 2 × maxDim + 16 with min dim 24. | `raymarch_projection_preserves_axis_signs` | S04 | Covered (`pixelee-model3d/tests/render.rs`); yaw 0 shows Back and yaw 180 Front, and a positive pitch looks up at Down, as the C++ code (decision in S04, for review) |
| Styles and lighting | Check documented lighting response and styles 0–5, including the default, wireframe edge/non-edge and colored-face output. | `raymarch_all_styles_match_small_fixtures` | S04 | Covered (`pixelee-model3d/tests/render.rs`); values worked out from the C++ formulas, no C++ output to compare; cutouts on and off are here, the tint and count are S05 |
| Maps | Check Diffuse, Normal and Depth alone and together. Verify gradients and relief with and without a depth layer. | `raymarch_maps_use_depth_gradient_and_relief` | S04 | Covered (`pixelee-model3d/tests/render.rs`); the three maps are always produced, and which are shown is the preview's (S15); a depth hole reads black |

### [S05](../tasks/S05.md) · cutouts, outline, shades, grid lines, multi-object depth

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Cutouts and tint | Compare alpha 16 and 17, counts with Cutouts on and off, and Show cut voxels magenta. | `raymarch_cutouts_count_and_tint` | S05 | Covered (`pixelee-model3d/tests/scene.rs`); counted for every style but Colored Faces, the tint is Diffuse only, and an object behind shows through a hidden cut |
| Shades | Compare smooth and 2–8 bands. Diffuse uses at most N perceptual levels and changes its hash. Normal/Depth stay equal. Compare preview and bake. | `raymarch_shades_only_quantize_diffuse` | S05 | Covered (`pixelee-model3d/tests/scene.rs`); the maps are compared rather than hashed (the preview hash is S12), and preview against bake is left to S07, which renders through the same function |
| Outlines and grids | Check one-pixel four-neighbor outlines and top-edge tint per map. Exercise grid color, width and clipping, with unchanged Normal/Depth. | `raymarch_outline_and_grids_preserve_maps` | S05 | Covered (`pixelee-model3d/tests/scene.rs`); the outline also skips the map's outer ring, as the C++ |
| Object overlap | Exercise real depth separation and ties within 0.5 px, then rank, Auto volume and creation order. Distinguish winner by color. | `raymarch_visibility_uses_depth_then_priority` | S05 | Covered (`pixelee-model3d/tests/scene.rs`); rank, Auto volume and creation order are ported as `object_priorities`, and the painted volumes that feed it are S08 |

### [S06](../tasks/S06.md) · setup, Easy variants, single-layer and legacy migration

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Setup lookup | Exercise exact name, Base/base, single image layer and no image layers. A lone layer is renamed with preserved pixels and zero extra layers. | `surface_setup_layer_lookup_preserves_single_layer` | S06 | Covered (`pixelee-editor/tests/easymetric_setup.rs`); the rename is part of the undo step, and a lone legacy per-face layer is migrated rather than renamed |
| Legacy layouts | Migrate each per-face Base and Texture, legacy group and _Group suffix, plus BOTTOM and Bottom aliases. Preserve contents, remove old layers and undo. | `surface_setup_migrates_each_legacy_layout` | S06 | Covered (`pixelee-editor/tests/easymetric_setup.rs`, with `surface_setup_migration_edge_cases`); Depth sits under Base, and legacy BOTTOM, Bottom and Texture groups are removed too |
| Slices and starter content | Check existing slices and every missing UV slice's key and color. Cover normal starter, Easy one/two/three-pixel thresholds at 15/16 and 31/32, and Easy Start FG. | `surface_setup_creates_slices_and_starter_patterns` | S06 | Covered (`pixelee-editor/tests/easymetric_setup.rs`, with `easy_start_keeps_pixels_outside_the_faces_and_flattens_depth` and `easy_start_keeps_other_frames_centred_on_the_model`) |
| Layer variants | Create Smart Object Texture, convert to groups, and direct setup with groups. Check layer shape, contents and one undo. | `surface_setup_variants_preserve_contents` | S06 | Covered (`pixelee-editor/tests/easymetric_setup.rs`); the Smart Object source is saved at a path the caller gives |

### [S07](../tasks/S07.md) · Iso bake and OBJ, MTL and PNG export

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Iso bake | Create and replace Iso_Depth, Iso_Normal and Iso_Diffuse in one named transaction. Verify shadow/background settings stay preview-only where specified. | `surface_bake_is_atomic_and_excludes_preview_background` | S07 | Covered (`pixelee-editor/tests/easymetric_bake.rs`); the maps are transparent where no ray hits, so no background reaches the layers, and the Render button writes the preview's maps as given. Shadows are not part of the C++ bake |
| OBJ bundle | Parse OBJ, MTL and PNG. Verify Y up, exposed quads, clamped atlas UVs, world positions, one or multiple objects, normalized names, material channels and PNG reference. | `surface_export_writes_coherent_obj_bundle` | S07 | Covered (`pixelee-editor/tests/easymetric_bake.rs`, with the exact OBJ text in `pixelee-model3d/src/bake/obj.rs` unit tests); the test parses the OBJ itself instead of with a library |
| Output failure | Force failed publication after staging multiple outputs. Verify no inconsistent bundle survives and any earlier valid bundle stays recoverable under the format rule. | `surface_export_failure_preserves_existing_bundle` | S07 | Covered (`pixelee-editor/tests/easymetric_bake.rs`, with the journal steps in `pixelee-codecs/src/bundle.rs` unit tests); a failure before the commit point rolls back at once, and an interrupted save is rolled back by the next export |

### [S08](../tasks/S08.md) · objects, groups, metadata, bands, priority

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Object model | Check root and group names, child order, metadata key, zero offsets, rank, creation order, namespaced slices and canvas bands. Verify save/reopen and undo. | `surface_object_model_round_trips` | S08 | Covered (`pixelee-editor/tests/easymetric_objects.rs`); save and reopen through ASE, and New Object removes slices left by a group removed elsewhere |
| Priority and visibility | Check Auto and manual ranks 0–9, ties by volume and creation order, hidden objects and near-35% fade with Show others. | `surface_object_priority_and_ghost_visibility` | S08 | Covered (`pixelee-editor/tests/easymetric_objects.rs`); hiding a group is part of the undoable Edit step, and the overlay is checked as a rule (alpha 90) because the studio panels are S13 onwards |
| Delete and focus | Reject root deletion. Cover first and later objects, confirmation naming, all-frame deletion, timeline/script deletion and undo of focused creation. | `surface_delete_updates_focus_and_all_frames` | S08 | Covered (`pixelee-editor/tests/easymetric_objects.rs`); focus is checked through `focus_after` with the list last shown, and `reconcile_surface_canvas` (S09) closes a band gap left by timeline or script removal |
| Placement | Exercise above, below, left, right, front, back and center for painted and empty references. Verify name/key/root targeting and block confined to its selected zero-based frame. | `surface_new_object_respects_bounds_and_frame` | S08 | Covered (`pixelee-editor/tests/easymetric_objects.rs`) |

### [S09](../tasks/S09.md) · Keep/Stretch, linked dimensions, block layout, unify

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Linked dimensions | Propagate each view to the correct W/H/D pair. Check clamping 1–256 and opposite consistency. | `surface_link_dims_propagates_correct_axes` | S09 | Covered (`pixelee-editor/tests/easymetric_resize.rs`); set-up documents propagate too (S09 decision 1), legacy per-face layers keep the grow-only canvas and top-left cel resize, and the headless `face` parsing goes with E12 |
| Keep and Stretch | Exercise odd/even growth and shrink. Keep preserves the same model-side odd pixel. Stretch uses mirror-exact nearest neighbor across frames and can turn a slab into a cube. | `surface_resize_keeps_or_stretches_all_frames` | S09 | Covered (`pixelee-editor/tests/easymetric_resize.rs`); Base, Texture and Depth on every frame and object band, and frames without a cel stay empty |
| Canvas resize and unify | With objects restore the manual canvas resize. Without objects rescale face widths and heights. Legacy opening re-anchors to a union, preserves footprint within 5%, displays the tip and undoes in one step. | `surface_layout_unify_and_resize_are_undoable` | S09 | Covered (`pixelee-editor/tests/easymetric_resize.rs`); the rescale keeps the model a box (S09 decision 3), the footprint is checked pixel-exact instead of within 5% until the 3D preview exists, and the tip is checked as text |
| Block layout | Cover even/odd centering, fixed and undersized cells that grow to fit, alpha/color, frame selection, flat depth 128, no ghosts and undo. | `surface_block_layout_centers_and_preserves_state` | S09 | Covered (`pixelee-editor/tests/easymetric_resize.rs`); no ghosts is checked as the painted box equal to the planned block, and the resize and fill are one undo step (S09 decision 2) |

### [S10](../tasks/S10.md) · depth tools, depth ink, generate from Base

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Toolbar and ink | Depth group is visible only in studio. Check the no-op depth ink, brush size 5 and pencil size 1. | `surface_depth_tool_group_and_defaults` | S10 | Covered (`pixelee-editor/tests/easymetric_depth.rs`); the studio-only list, exit rule, sizes and no-op ink are checked headlessly, and showing the group in the toolbar goes with the studio (S13 onwards) |
| Brush | Raise/lower by 128 per half-dimension. Each overlapped pixel changes at most once per stroke. One undo reverts. Lowering past black removes both depth and Base. | `surface_depth_brush_changes_each_pixel_once` | S10 | Covered (`pixelee-editor/tests/easymetric_depth.rs`); strokes are given as the press point and pointer moves |
| Pencil and fill | FG/BG luma and alpha at 16 and 17. Four-connected flood of equal depth counts transparent as 128. Every tool clips at face and Base boundaries. | `surface_depth_pencil_and_fill_respect_face_and_base` | S10 | Covered (`pixelee-editor/tests/easymetric_depth.rs`) |
| Generation | Create missing Depth on first stroke, restack below Base, and keep visible. Generated Depth is 128 plus the other-view thickness gradient without changing the active layer. | `surface_depth_generates_and_restacks` | S10 | Covered (`pixelee-editor/tests/easymetric_depth.rs`), with the gradient in `surface_depth_generation_follows_the_other_views`; the first stroke also generates when Depth is blank, and the generator follows the face axes (decisions in S10) |

### [S11](../tasks/S11.md) · ghost hints and auto-align

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Ghost | Use perpendicular missing content and face colors, exclude opposite pairs and linked lower faces, and cover grid-cell behavior, default-on and header toggle. | `surface_ghost_hints_use_perpendicular_faces` | S11 | Covered (`pixelee-editor/tests/easymetric_align.rs`); hints, band rects and colours, grid cells and the toggle texts are checked headlessly, and drawing the bands and the Preview header toggle go with the studio panels (S13 onwards) |
| Align and undo | Cover Front W/H and Top D references, equal length and offset at or below limit, mismatch, over-limit, reference edit, linked mirror, eraser, and disabled. Verify readouts, edge replication and separate named undo. | `surface_align_shifts_only_eligible_views` | S11 | Covered (`pixelee-editor/tests/easymetric_align.rs`); align runs after a stroke committed through the session, and choosing which strokes qualify (paint or eraser in a panel) goes with the studio panels |
| Align limits | Check default enabled and limit 4, both counter bounds 0–16, shift and mismatch readouts. | `surface_align_reports_shift_and_mismatch` | S11 | Covered (`pixelee-editor/tests/easymetric_align.rs`); the limit is clamped to 0–16 (S11 decision 7), and storing the preferences goes with the studio |

### [S12](../tasks/S12.md) · headless actions, state JSON and script bindings

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Headless targeting | Check name, key, Object 1, root, empty and unknown targets. Exercise pre-unify dispatch for newObject, modelSize, unifyObjects, linkDims, blockLayout and deleteObject. | `headless_surface_actions_resolve_object_and_unify` | S12 | Covered (`pixelee-editor/tests/easymetric_headless.rs`); an unknown name changes nothing, an unknown action throws, and no action returns nothing (S12 decision 3) |
| Objects and placement actions | Exercise modelSize default Keep and explicit Stretch, newObject defaults and aliased dimensions, all seven placements, default frame 0, ignored ox/oy/oz, setObject rank/visibility/name, root deletion error and UI-only focusObject. | `headless_surface_object_actions_use_legacy_options` | S12 | Covered (`pixelee-editor/tests/easymetric_headless.rs`); each action is compared with the direct edit call, and the focus is a studio request that S13 acts on (S12 decision 14) |
| Setup, depth and flips | Check five setup variants, generateDepthFromBase frame 0, depthDab plus/minus and default face/radius, flipFace h/v plus active/one-based frames, and linkDims defaults. | `headless_surface_setup_depth_and_flip_dispatch` | S12 | Covered (`pixelee-editor/tests/easymetric_headless.rs`); setupSmartObjects and convertToGroups need the studio host's sources (S12 decision 12), and the flip itself is `surface_face_flips_mirror_sheets_in_one_step` |
| Export and state | Cover one-based exportObj frame default 1, both bake aliases with default angles, state/unify JSON and UI-only previewFloat pop/dock/toggle and default toggle. | `headless_surface_export_bake_and_state` | S12 | Covered (`pixelee-editor/tests/easymetric_headless.rs`); the OBJ files come back for the script to write, and the script binding is checked in `pixelee-scripting/tests/surface_api.rs` and the studio's `easymetric_studio_scripts_run_headless_actions_as_one_step` |
| Preview stats | Check JSON numeric values and keys, raw output, FNV-1a diffuse hash, timings, object counts, shades 0 and 2–8 and rejection otherwise. | `headless_preview_stats_reports_metrics` | S12 | Covered (`pixelee-editor/tests/easymetric_headless.rs`); the timings use a clock the host passes (S12 decision 13) |
| Preview frame | Resolve frame 0 versus optional frame argument. Use contrasting frames to verify the chosen behavior. | `headless_preview_stats_chooses_documented_frame` | S12 | Covered (`pixelee-editor/tests/easymetric_headless.rs`); Q9: an optional `frame` counted from 1, default 1 (S12 decision 5) |
| Goldens | Cover the cross, block and sculpt images at yaw 45, 0 and 180 with separate UV checks. Freeze installed-reference hashes or regenerate Rust ones according to the decision. | `surface_headless_goldens_capture_canonical_models` | S12 | Covered (`pixelee-editor/tests/easymetric_headless.rs`); Q8: hashes regenerated, UVs equal to aseprite2's, and the sculpt hashes equal aseprite2's too; the cross starts from a 24 × 30 sprite because setup sizes faces from a blank canvas |

### [S13](../tasks/S13.md) · studio shell and multi-editor layout

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Entry commands | Alt+F7 and menu actions, initial source with and without an embedded GLB, Model Studio UI/document requirement, close tip and repeated toggles. | `easymetric_studio_switches_by_document` | S13 | Covered (`pixelee-ui/tests/easymetric_studio.rs`); the commands, entry and exit are checked on the studio model, and showing them in the desktop menus is follow-up work (S13 decision 1) |
| Layout and splitters | Check 4 × 2 placement, splitter IDs, busy-editor guard, min scaled extent, fixed surface widths across resize and Preview/Fields split. | `surface_shell_maintains_four_column_layout` | S13 | Covered (`pixelee-ui/tests/easymetric_studio.rs`) |
| Draw-only routing | First click activates and paints the intended face. Verify face mask without history, preserving selections, suppression of slice/symmetry/transform handles, Move restricted to sub-selection, and locked/hidden auto-select exclusions. | `surface_panel_routing_preserves_face_bounds` | S13 | Covered (`pixelee-ui/tests/easymetric_studio.rs`); handles are not drawn because panels have no slice, symmetry or transform handles in the model, and the desktop panels must keep it that way |
| Alternate edit routes | Compare stroke, rectangle and keyboard behavior with Base and Texture active after the non-brush policy is resolved. | `surface_non_brush_edit_uses_documented_sheet` | S13 | Covered (`pixelee-ui/tests/easymetric_studio.rs`); Q13: rectangle and keyboard edits go to the sheet the panel follows, inside the face mask, like strokes (S13 decision 10) |
| Wheel and fit | Check high-resolution accumulation, mouse anchor, Shift/horizontal scroll, Alt color change, auto-fit only before manual zoom, zoom retained during Move, and adjacent faces covered. | `surface_panel_wheel_and_resize_preserve_zoom` | S13 | Covered (`pixelee-ui/tests/easymetric_studio.rs`) |
| Exit and tips | Check hidden Base reminder once per hide, clamp and entry tips, exit twice and while popped out. Verify timer close, symmetry and mask restoration, wheel/slice/edge preferences, crash marker and linked-cel sync. | `surface_exit_restores_previous_document_view` | S13 | Covered (`pixelee-ui/tests/easymetric_studio.rs`); exit lists the linked columns and S14 syncs them |

### [S14](../tasks/S14.md) · panel headers, column link, grid, symmetry, flip, anim link

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Headers and icons | Check Grid, animation Link, SX, SY, FH and FV placement and narrow-width priority. Use themed and clean-room fallback icons. | `surface_panel_headers_hide_low_priority_first` | S14 | Ignored (awaiting S14) |
| Column mirror | Link and unlink each column. Hide linked lower panels and mirror Top→Down vertically, Front→Back and Right→Left horizontally. Painting the upper face and switching objects updates the right pair. | `surface_column_link_keeps_mirrored_cels_in_sync` | S14 | Ignored (awaiting S14) |
| Grid popup | Check both axes, off/on defaults, 1–64 divisions, 0–256 px gaps, fractional cells, too-small refusal, live preview, Confirm, Cancel and window close. Compare editor and preview colors. | `surface_grid_previews_then_commits_valid_layout` | S14 | Ignored (awaiting S14) |
| Symmetry and flips | Seed SX/SY from document preferences, mirror about face centers and restore on exit. Flip Base/Texture/Depth in h/v, grow small cels first and use one named undo step. | `surface_face_flips_grow_small_cels_and_are_atomic` | S14 | Ignored (awaiting S14) |
| Animation link and playback | Check linked default, unlinked pinning, relink synchronization, one driver, and stop before focus, create, delete and Apply Model Size. | `surface_animation_link_respects_per_panel_frames` | S14 | Ignored (awaiting S14) |

### [S15](../tasks/S15.md) · fields pane, preview widget, pop-out, preferences

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Fields controls | Drive the documented defaults/ranges for object, rank, show others, camera, Center/Base pivot, styles/maps, shades/cutouts/outline, model size, Auto-align, Depth/Layers, preview and footer. Check removed controls stay absent. | `surface_fields_expose_documented_controls` | S15 | Ignored (awaiting S15) |
| Camera presets and tags | Verify ten angle pairs, tags listed next, user-data and name fallback, jumping to tag start and Save Tag name/data on the current frame in one edit. | `surface_camera_presets_and_tags_round_trip` | S15 | Ignored (awaiting S15) |
| Size and starter dialogs | Keep, Stretch, Cancel, unchanged size, Enter and temporary typed values. Check all-object count, Easy Start, block/cell defaults and growth, New Object optional flat-depth placement controls and multi-frame tip. | `surface_fields_size_and_starter_dialogs` | S15 | Ignored (awaiting S15) |
| Preview pop-out and input | Wheel ×1.25 with 0.25–8 clamp, zoom badge, pan, orbit, double-click reset, pop-out reflow to three columns, Dock and window close restore exact widths. Verify Ghost toggle location. | `surface_preview_pop_out_restores_widths` | S15 | Ignored (awaiting S15) |
| Render scheduling | Use a controlled clock. Check both terms of the documented stroke and slider intervals, idle polling, stable hashes and changed content. | `surface_preview_only_rerenders_when_due` | S15 | Ignored (awaiting S15) |
| Live Sync | Resolve the refresh policy when enabled, then verify repeated and changed renders under that policy and no automatic bake while off. | `surface_live_sync_follows_refresh_policy` | S15 | Decision needed (Q10) |
| Preferences | Check shared shades, cutouts and alignment defaults. Resolve persistence across reopen for Ghost, grid, SX/SY, animation link and column link. | `surface_preferences_have_documented_lifetime` | S15 | Decision needed (Q6) |
| Uncommitted panel UX | If included, cover collapse persistence, typed sliders, plain wheel scroll, Ctrl+wheel adjustments, Esc revert and double-click reset. | `surface_fields_optional_panel_ux` | S15 | Decision needed (Q2) |
| Localization | Resolve string catalog policy. Verify headings, tips, errors and command labels in both studios. | `easymetric_ui_uses_agreed_localization_policy` | S15 | Decision needed (Q12) |

### [S16](../tasks/S16.md) · UI test port

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Native panel test port | Drive panel tree, UV tiling, headers, splitters, first click, focus churn, zoom/Move and playback through state JSON and actual UI events. Verify close and exit cleanup. | `surface_native_panel_flows_remain_consistent` | S16 | Ignored (awaiting S16) |
| Native editor test port | Cover block even/odd centering, object create/delete/fallback/undo, depth tools, ghost, preferences, preview, hidden Base, and repeated toggles. Verify state matches editor operations. | `surface_native_editor_flows_match_state` | S16 | Ignored (awaiting S16) |
| Panel drag history | After deciding the normal drag undo count, check both a normal drag and paint stroke, including after focus and zoom changes. | `surface_normal_panel_drag_has_agreed_undo_count` | S16 | Decision needed (Q7) |
| Legacy regressions | Recreate four-requirements assertions and Linux exit, the PR-29 Move gap, make Auto-align deterministic, and use small fixed fixtures for performance checks. | `surface_native_regressions_exit_and_move_cleanly` | S16 | Ignored (awaiting S16) |

## Model Studio

### [M01](../tasks/M01.md) · GLB loading and validation, textures, skins, animation sampling

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| GLB container | Check v2 magic, 32 MiB limit, truncated chunks, self-contained single buffer, external buffer/image rejection, Draco, non-triangle primitives, both supported required extensions and unknown required extensions. | `model_glb_accepts_only_supported_containers` | M01 | Covered |
| Geometry budgets | Check 0, 1, maximum and above-maximum nodes plus triangle, vertex and joint caps. Rejection preserves the previous model. | `model_glb_bounds_geometry_and_allocation` | M01 | Covered. The exact 1.5 million vertex case is checked only above the cap, to keep the test small. |
| Texture and sparse loading | Decode small PNG and JPEG, including texture transforms and unlit materials. Reject other types, above 4096 px or 128 MiB decoded. Verify sparse overrides use their own stride. | `model_textures_and_sparse_accessors_decode_safely` | M01 | Covered. Over-budget textures are scaled down with a warning, as in aseprite2; the budget is checked through a smaller load budget. |
| Skins and warnings | Check skinned and rest poses, first four influences, ignored morph targets/channels and 50% BLEND cutoff warning. A clean fixture imports without warnings. | `model_glb_reports_nonfatal_capability_limits` | M01 | Covered |
| Animation keys | Check valid times through 600 s, decreasing, equal, negative, nonfinite and oversized times. Verify Step, Linear and Cubic Spline against hand-calculated samples. | `model_animation_interpolates_and_rejects_bad_keys` | M01 | Covered |
| Sampling | Check auto ceil and explicit counts, end sample with loop on/off, total duration and speed rounding, count cap 256 and byte cap 128 MiB. | `model_export_sampling_preserves_timing_and_caps` | M01 | Covered |

### [M02](../tasks/M02.md) · rasteriser, sRGB, lights, shadows, ground catcher

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Raster pipeline | Exercise dense and tiny geometry, orthographic scaling, depth, backface cull and double-sided material, alpha mask, unlit path and sRGB-to-linear conversion. | `model_raster_matches_pixel_and_color_oracles` | M02 | Covered |
| Lights | Compare ambient extremes, disabled lights, four-light max, directional and point, attenuation near/outside range, linear colors and intensity bounds. | `model_lighting_uses_type_color_and_range` | M02 | Covered |
| Shadow visibility | Cover self-shadow and strength changes, smooth convex terminator, small and reflected meshes, BVH occlusion and masked textures casting through opaque texels only. | `model_shadow_casters_respect_mask_and_transform` | M02 | Covered |
| Ground catcher | Check downward threshold at front.y 1e-3, level and up cameras, minimum-Y ground, disable and zero strength, and changes in light. | `model_ground_catcher_requires_downward_camera` | M02 | Covered. The 1e-3 threshold is checked through `ground_catcher_visible`, because so shallow a camera puts no pixel on the shadow. |

### [M03](../tasks/M03.md) · shades, outline, fit, turntable, motion keys

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Shades and outlines | Exercise 2–8 perceptual steps, texture fidelity, unlit bypass and animated silhouettes at radii 1–8. Compare model, outline and combined images. Ground shadows receive no outline. | `model_shades_and_outline_follow_animation` | M03 | Covered |
| Fit and clipping | Check rest bounds center and diagonal × 1.12, sequence across at least 32 samples and fitIfClipped with on-screen and off-screen projected vertices. | `model_fit_handles_rest_sequence_and_clipping` | M03 | Covered |
| Transform and turntable | Verify bounding normalization, centered/base pivots, orientation/heading, scale range and full 360° Y turntable over its duration. | `model_transform_preserves_orientation_and_base_pivot` | M03 | Covered. The heading is only validated here: it does not move the model, and the screen (M05) uses it for the view buttons. |
| Motion tracks | Check position/rotation/scale, increasing times, range checks, per-track limit 256, exact/interpolated values, replace same-time key and block duplicate move. | `model_motion_keys_preserve_order_and_track_limits` | M03 | Covered |

### [M04](../tasks/M04.md) · project persistence, scene JSON, configs, undo re-sync

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Embedded asset | Check version 1, UUID/name/size and base64 36 KiB chunks at boundaries. Save/reopen and duplicate. An invalid asset or scene resets with its error. | `model_asset_round_trips_and_invalid_state_resets` | M04 | Covered. A studio that already shows a model reads the asset again only when its id changes, as in aseprite2. |
| Scene settings and undo | Check scene JSON limit 60,000 chars, current and legacy fields, lighting, timing, frame count, scale, shade, outline, undo labels and editor re-sync on history. | `model_scene_round_trips_and_resyncs_after_history` | M04 | Covered |
| Configs | Exercise save/load/copy/paste, JSON 64 KiB limit, version, partial sections and flat form. Apply scale/light/output and preserve clip, start/end and motion keys. | `model_configs_preserve_animation_state` | M04 | Covered. The file dialogs and clipboard come with the screen (M05); the config text, file reading, names and paste rules are tested here. |

### [M05](../tasks/M05.md) · UI

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Import and source | Exercise source selector, Exit, GLB picker, asset label, Import Report, cancelled job preserving old state and successful import as one named undo. | `model_ui_import_supports_cancel_and_undo` | M05 | Ignored (awaiting M05) |
| Model tab and sidebar | Verify rotation and scale, Base Pivot, direction presets relative to heading, Set Current View as Front, framing/fit/zoom and sidebar width default 300 and clamp 240–640. | `model_ui_views_and_sidebar_restore_preferences` | M05 | Ignored (awaiting M05) |
| Lighting tab | Add a point light with target offset and a directional light, remove, toggle, RGB mapping, ambient/shadow controls and per-type fields/ranges. Apply with one edit. | `model_ui_light_controls_follow_light_type` | M05 | Ignored (awaiting M05) |
| Animation tab | Rest Pose and clips, resets on clip and turntable, timing ranges/defaults, speed/FPS/loop, play/pause/time count. Add, move and delete each motion track key and show duplicate-time error. | `model_ui_animation_controls_preserve_timelines` | M05 | Ignored (awaiting M05) |
| Output and preview | Check size presets/custom, auto frame count, fit sequence, outline settings and destinations, footer actions, orbit versus light-marker hit at 10 px, marker color, pan, zoom clamp and reset. | `model_ui_output_controls_and_preview_input` | M05 | Ignored (awaiting M05) |

### [M06](../tasks/M06.md) · bake to a new or active sprite

| Feature | Option or branch | Planned test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Bake destinations | Exercise pose vs sequence and New RGB Sprite vs Add to Active Sprite. Check output name, copied project, current frame vs append, invalid size/non-RGB/frame limit and unchanged state on error. | `model_bake_validates_and_places_destination_frames` | M06 | Covered |
| Bake history and tags | Verify named layers and separate outline, duration, Turntable/clip/Model Motion tags and unique suffixes. The result is one undo and reports the frame count. | `model_bake_produces_tagged_atomic_sequence` | M06 | Covered |
| Legacy outcome audit | Trace all 19 documented model test outcomes to M01–M06 cases, including density and skins, shadow variants, persistence/config, sample counts, outlines and undo. | `model_regression_suite_tracks_all_19_cases` | M06 | Covered. The test reads the crosswalk below and checks that each named test exists. |

## Model regression crosswalk

The [inventory lists 19 Model Studio regression outcomes](../import-own.md#14-existing-tests). Keep this crosswalk current as the owning tests are implemented. Each cell lists the planned Rust test identifiers for that outcome.

| Legacy outcome | Owners | Planned tests |
| --- | --- | --- |
| Density, lighting and skinning | M01 / M02 | `model_glb_reports_nonfatal_capability_limits`, `model_raster_matches_pixel_and_color_oracles`, `model_lighting_uses_type_color_and_range` |
| End sample and duration | M01 | `model_export_sampling_preserves_timing_and_caps` |
| Sparse accessor stride | M01 | `model_textures_and_sparse_accessors_decode_safely` |
| External and truncated assets | M01 | `model_glb_accepts_only_supported_containers` |
| Embedded asset save and undo | M04 | `model_asset_round_trips_and_invalid_state_resets`, `model_scene_round_trips_and_resyncs_after_history` |
| Self-shadow and strength | M02 | `model_shadow_casters_respect_mask_and_transform` |
| Ground shadow and light response | M02 | `model_ground_catcher_requires_downward_camera` |
| Shadow settings and legacy decode | M04 | `model_scene_round_trips_and_resyncs_after_history` |
| Masked textures shadow caster | M02 | `model_shadow_casters_respect_mask_and_transform` |
| Smooth convex terminator | M02 | `model_shadow_casters_respect_mask_and_transform` |
| Small and mirrored mesh shadows | M02 | `model_shadow_casters_respect_mask_and_transform` |
| Export count resampling and persistence | M01 / M04 | `model_export_sampling_preserves_timing_and_caps`, `model_scene_round_trips_and_resyncs_after_history` |
| Fit prevents sequence clipping | M03 | `model_fit_handles_rest_sequence_and_clipping` |
| Apply config scale and lighting across models | M04 | `model_configs_preserve_animation_state` |
| Textured shades and quantization | M03 | `model_shades_and_outline_follow_animation` |
| Outline excludes ground shadow | M03 | `model_shades_and_outline_follow_animation` |
| Outline and shade animation | M03 | `model_shades_and_outline_follow_animation` |
| Separate outline bake and one undo | M06 | `model_bake_produces_tagged_atomic_sequence` |
| Shading and outline persistence | M04 | `model_scene_round_trips_and_resyncs_after_history`, `model_configs_preserve_animation_state` |
