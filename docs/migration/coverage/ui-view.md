# U07 view, grid, preview, and tab coverage

[Task card](../tasks/U07.md) · [Portable view model](../../../crates/pixelee-ui/src/view.rs) · [Command table](../../../crates/pixelee-ui/src/command.rs) · [Desktop host](../../../crates/pixelee-ui/src/desktop.rs)

| Feature / branch | Passing test |
| --- | --- |
| LibreSprite fractional zoom ladder (`1/64` to `64/1`) and boundary clamping | `view::tests::zoom_ladder_steps_match_libresprite_fractions` |
| Zoom around pointer keeping sprite pixel fixed | `view::tests::zoom_around_keeps_pointer_sprite_pixel_stationary` |
| Scroll offset, `ScrollCenter`, `Fit`, and zero/empty viewport guards | `view::tests::scroll_center_and_fit_handle_normal_and_degenerate_viewports` |
| Custom grid bounds, `SelectionAsGrid`, negative-coord Euclidean snap, zero-dim guard, visible line coords | `view::tests::custom_grid_selection_snap_and_line_generation` |
| Tiled mode visible tile ranges per axis and axis-count cap | `view::tests::tiled_ranges_only_expand_enabled_axes_and_cap_bounds` |
| Full-screen preview background cycling (checkerboard and palette indices) | `view::tests::fullscreen_preview_background_cycles_checkerboard_and_palette` |
| View commands, shortcuts, grid/tiled sync, duplicate view shared document + independent views, tab cycling/close, preview window, fullscreen preview, and Home view | `desktop::tests::view_commands_duplicate_tabs_grids_tiled_and_previews` |
| Portable command table uniqueness and native `egui::Key` mapping | `command::tests::actions_bind_each_identity_and_default_shortcut_once`, `desktop::tests::portable_commands_map_to_native_shortcuts_and_document_edits` |
