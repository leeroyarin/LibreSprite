# Line, shape, fill and spray tools coverage

This matrix maps the [E03](../tasks/E03.md) acceptance to Rust tests. Core tests are in `crates/pixelee-core/tests/shapes.rs` and `crates/pixelee-core/tests/floodfill.rs`. Editor tests are in `crates/pixelee-editor/tests/fill.rs`, `crates/pixelee-editor/tests/shapes.rs` and the `session` unit tests.

## How the expected values were made

No LibreSprite binary is available for this task. Expected pixels were worked by hand from the C++ source:

- Ellipse outlines come from `algo_ellipse` in `src/doc/algo.cpp`.
- Curves come from `algo_spline` in `src/doc/algo.cpp`.
- Rectangles, curves and filled outlines follow the intertwiners in `src/app/tools/intertwiners.h`.
- Flood fill follows `src/doc/algorithm/floodfill.cpp`.
- Spray follows `SprayPointShape` in `src/app/tools/point_shapes.h`.
- Tool settings and shortcuts come from `data/gui.xml` and `data/pref.xml`.

## Shape algorithms

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Ellipse outline | 4 and 5 pixel circles, and swapped corners. | `ellipse_outlines_use_the_even_diameter_adjustment` | Covered |
| Ellipse outline | One and two pixel thin ellipses become lines. | `thin_ellipses_become_lines` | Covered |
| Ellipse outline | Several sizes are closed and symmetric. | `every_ellipse_outline_is_closed_and_symmetric` | Covered |
| Rectangle | Outline, fill, swapped corners and a single point. | `rectangles_draw_outlines_or_fill` | Covered |
| Curve | Allegro's point count (at least 4, at most 64) and forward differencing. | `splines_step_like_allegro` | Covered |
| Curve | One to four control points, and three points using the middle one twice. | `curves_handle_one_to_four_control_points` | Covered |

## Flood fill and paint bucket

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Contiguous | Fills the 4-connected area; diagonal gaps do not connect. | `contiguous_fills_stay_inside_four_connected_areas`, `a_contiguous_fill_stops_at_other_colors` | Covered |
| Not contiguous | Fills every matching pixel. | `non_contiguous_fills_every_match`, `a_non_contiguous_fill_replaces_every_match` | Covered |
| Tolerance | Each channel is compared with the pressed pixel, not with neighbours. Transparent RGBA and grayscale pixels match each other. Indexed pixels compare indices. | `rgba_pixels_compare_each_channel_and_treat_transparency_as_equal`, `grayscale_and_indexed_pixels_compare_their_values`, `tolerance_compares_with_the_pressed_pixel`, `indexed_fills_compare_palette_indices` | Covered |
| Outside | A start outside the canvas fills nothing. | `starts_outside_the_area_fill_nothing` | Covered |
| Reference | The active layer counts pixels outside its cel as transparent. All layers compares the composited frame. | `pixels_outside_the_cel_count_as_transparent`, `all_layers_compares_the_composited_frame` | Covered |
| Tool | Defaults (tolerance 0, contiguous, active layer), ID, key, one undo step, and the selection limits the painted pixels. | `the_defaults_match_libresprite`, `a_contiguous_fill_stops_at_other_colors`, `the_selection_limits_the_fill` | Covered |

## Spray and contour

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Spray | Stamps fall within the spray width, the count follows width and speed, and fractions carry between samples. A seed makes sprays repeat. | `spray_stamps_random_points_within_its_width`, `spray_repeats_with_the_same_seed_and_carries_fractions` | Covered |
| Spray | Stamps use the tool's brush. | `spray_uses_its_brush` | Covered |
| Contour | Draws the outline while dragging, and on release closes and fills it with the polygon rule. One undo step. | `contour_outlines_while_drawing_and_fills_on_release`, `contour_fills_triangles_with_the_polygon_rule` | Covered |
| Contour | Dots draw only samples, and pixel-perfect falls back to regular lines. | `contour_dots_and_short_strokes_do_not_fill` | Covered |

## Previews

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Restore | Gesture pixels go back to their state at the gesture start, in native values, and the gesture stays one undo step. | `restore_puts_back_gesture_pixels_and_keeps_one_undo_step`, `restore_writes_native_indexed_values` | Covered |

## Shape tools

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Tools | IDs, keys, registration, and which tools fill. | `shape_tools_match_libresprite_ids_and_keys` | Covered |
| Redraw | Each move puts the previous shape back and draws again from the press point. Pixels painted before the gesture stay. One undo step. | `lines_redraw_from_the_gesture_start_while_dragging`, `redrawing_keeps_pixels_painted_before_the_gesture` | Covered |
| Line | Square aspect snaps by angle at 18, 36, 54 and 72 degrees, in every direction. | `square_aspect_snaps_lines_by_angle` | Covered |
| Rectangle | Square aspect uses the shorter side; from-center mirrors around the press point. | `rectangles_follow_the_square_and_center_modifiers` | Covered |
| Filled shapes | Outline while dragging and fill on release, or fill while dragging with the filled preview. | `filled_rectangles_outline_while_dragging_and_fill_on_release`, `ellipses_outline_or_fill_between_the_corners` | Covered |
| Brush | Shapes stamp the tool's brush. | `shapes_use_the_tool_brush` | Covered |
| Curve | The first drag sets the ends, the second click both control points, and the third click the second control point. Pointer moves between clicks redraw. One undo step. | `curves_take_three_clicks_in_one_gesture`, `a_finished_gesture_starts_a_new_curve` | Covered |
| Polygon | Each drag adds a corner, moves between clicks move the last corner, the outline stays closed, and a click without moving fills. A single click paints one point. | `polygons_add_corners_by_dragging_and_finish_with_a_click`, `a_single_polygon_click_paints_one_point` | Covered |

The curve gesture follows `FourPointsController` and the polygon gesture follows `PointByPointController` in `src/app/tools/controllers.h`. `DrawingState` in `src/app/ui/editor/drawing_state.cpp` sends pointer moves between clicks to the tool, which `Document::hover` does here. The curve pixels are compared with `pixelee_core::brush::curve`, whose expected values were worked from `algo_spline`.

## Known differences

- **Spray randomness.** LibreSprite uses the C library's `rand()`. The port uses its own generator with the same Windows `RAND_MAX` scaling, so the distribution matches but the exact points do not.
- **Shift shortcuts.** LibreSprite uses Shift+B for spray, Shift+L for curve, Shift+U for the ellipses and Shift+D for polygon. A tool key is one character, so these tools share B, L, U and D with the tool listed before them, which keeps the key.
- **Moving the origin.** LibreSprite moves a shape's start point while Space is held. The port has no such modifier yet.
- **Grid snapping and pressure.** Shapes do not snap to the grid, and pen pressure is ignored.
- **All layers on indexed sprites.** LibreSprite renders the frame in indexed form and compares indices. The port compares the RGBA composite.
- **Selection in flood fill.** LibreSprite stops the fill at the selection edge. The port fills the whole area and the document paints only selected pixels, so two selected parts joined only through unselected pixels are both filled. Tools need the selection in `ToolContext` for this ([E05](../tasks/E05.md)).
- **Contour with pixel-perfect.** LibreSprite's pixel-perfect contour appends the whole path again on release. The port draws regular lines instead.
- **Inks.** All tools paint with the simple ink until [E02](../tasks/E02.md).
