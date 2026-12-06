# U07 view, grid, preview, and tab coverage

[Task card](../tasks/U07.md) · [Portable view model](../../../crates/pixelee-ui/src/view.rs) · [Command table](../../../crates/pixelee-ui/src/command.rs) · [Desktop host](../../../crates/pixelee-ui/src/desktop.rs)

| Feature / branch | Passing test |
| --- | --- |
| LibreSprite fractional zoom ladder (`1/64` to `64/1`) and boundary clamping | `view::tests::zoom_ladder_steps_match_libresprite_fractions` |
| Zoom around pointer keeping sprite pixel fixed | `view::tests::zoom_around_keeps_pointer_sprite_pixel_stationary` |
| Scroll offset, `ScrollCenter`, `Fit`, and zero/empty viewport guards | `view::tests::scroll_center_and_fit_handle_normal_and_degenerate_viewports` |
| Custom grid bounds, `SelectionAsGrid`, closest-vertex (`ClosestGridVertex`) Euclidean snap, zero-dim guard, visible line coords | `view::tests::custom_grid_selection_snap_and_line_generation` |
| Tiled mode visible tile ranges per axis and axis-count cap | `view::tests::tiled_ranges_only_expand_enabled_axes_and_cap_bounds` |
| Full-screen preview background cycling (checkerboard and palette indices) | `view::tests::fullscreen_preview_background_cycles_checkerboard_and_palette` |
| View commands, shortcuts, grid/tiled sync, duplicate view shared document + independent views, tab cycling/close, preview window, fullscreen preview, and Home view | `desktop::tests::view_commands_duplicate_tabs_grids_tiled_and_previews` |
| `Space`+drag canvas panning without playback conflict vs `Space` tap playback toggle | `desktop::tests::space_drag_pan_does_not_toggle_playback_while_space_tap_does` |
| Middle-mouse canvas drag panning | `desktop::tests::middle_mouse_drag_pans_canvas` |
| Unsaved tab close prompt tracking stable view ID across concurrent tab closes | `desktop::tests::close_unsaved_tab_tracks_stable_view_id_across_other_closes` |
| Duplicate view incremental dirty-region cache updates and partial GPU texture uploads | `desktop::tests::duplicate_view_receives_partial_region_updates_without_full_reupload` |
| Offscreen scroll clearing stale editor viewport bounds for paste placement | `desktop::tests::offscreen_scroll_clears_stale_editor_view` |
| Home view shortcut isolation and modifier-specific shortcut dispatch (`Ctrl+Shift+Tab`, `Alt+Shift+G`) | `desktop::tests::home_view_blocks_hidden_doc_shortcuts_and_modifier_specificity_works` |
| Portable command table uniqueness and native `egui::Key` mapping | `command::tests::actions_bind_each_identity_and_default_shortcut_once`, `desktop::tests::portable_commands_map_to_native_shortcuts_and_document_edits` |
