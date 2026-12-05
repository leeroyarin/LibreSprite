# Brush engine coverage

This matrix maps the [E01](../tasks/E01.md) acceptance to Rust tests. Core tests are in `crates/pixelee-core/tests/brush.rs` and editor tests in `crates/pixelee-editor/tests/brush.rs`.

## How the expected values were made

No LibreSprite binary is available for this task, so the fixtures are not captured from a running LibreSprite. Each expected mask, line and stroke was worked by hand from the C++ source:

- Brush shapes come from `Brush::regenerate` in `src/doc/brush.cpp`.
- Lines come from Allegro's `algo_line` and `algo_line_float` in `src/doc/algo.cpp`.
- Circles come from `algo_ellipsefill` in `src/doc/algo.cpp`.
- Rotated squares use the polygon fill in `src/doc/algorithm/polygon.cpp`.
- Freehand strokes follow the intertwiners in `src/app/tools/intertwiners.h` and the algorithm choice in `src/app/ui/editor/tool_loop_impl.cpp`.

Pixel-perfect strokes are also compared with a literal port of LibreSprite's redraw loop on 500 generated strokes.

## Brush shapes, size and angle

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Size 1 | Every type and angle gives one pixel at the center. | `one_pixel_brushes_are_a_single_pixel_of_any_type_and_angle` | Covered |
| Circle | Sizes 2 to 6 match the even-diameter ellipse fill. Bounds are `-size/2`. | `circles_use_the_even_diameter_ellipse_fill` | Covered |
| Circle | Sizes 7, 16, 33 and 256 are symmetric and touch each edge midpoint. | `large_circles_are_symmetric_and_touch_every_edge` | Covered |
| Square | Angle 0, and sizes 2 or less at any angle, fill the mask. | `squares_fill_unless_rotated` | Covered |
| Square | A rotated square grows the mask to `(int)sqrt(2*size*size)+2` and fills the rotated polygon. At 180 degrees, C's truncation toward zero shrinks the square, as in LibreSprite. | `rotated_squares_grow_the_mask_and_fill_the_rotated_polygon` | Covered |
| Line | Angles 0, 45, 90 and 135 follow C rounding. At 135 degrees the line is vertical. An even size loses its end pixel. | `lines_follow_the_angle_with_c_rounding` | Covered |
| Limits | Sizes are clamped to 1 to 256. The largest rotated square is 364 pixels wide. | `sizes_are_clamped_and_settings_are_kept` | Covered |
| Stamping | A stamp covers the mask's runs centered on the point. | `spans_and_stamps_cover_exactly_the_mask` | Covered |
| Stamping | Stamps are clipped at the canvas edges. | `brushes_are_clipped_at_the_canvas_edges` | Covered |
| Stamping | Circle and rotated square brushes paint their masks through the editor. | `a_circle_brush_stamps_its_mask_along_the_line`, `a_rotated_square_stamps_a_diamond` | Covered |

## Lines and fills

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Line | All eight octants, the diagonals and the axes are connected and include both ends. The direction changes which pixel is chosen. | `lines_match_allegro_in_every_octant` | Covered |
| Ellipse fill | Rectangles one or two pixels thin. | `ellipse_fill_handles_thin_rectangles` | Covered |
| Polygon fill | Crossings are rounded as in GD and the bottom row is closed. An empty polygon draws nothing. | `polygons_round_crossings_and_close_the_bottom_row` | Covered |

## Freehand algorithms and stroke interpolation

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Regular | The press point is drawn, and each sample joins the previous one with a line in drawing direction. | `regular_strokes_join_samples_with_lines` | Covered |
| Dots | Only the samples are drawn. | `dots_draw_only_the_samples`, `dots_skip_the_gaps_between_samples` | Covered |
| Pixel perfect | Applies only to one-pixel brushes. Other sizes draw regular lines. | `pixel_perfect_needs_a_one_pixel_brush` | Covered |
| Pixel perfect | L-shaped corner pixels are dropped. Repeated samples add nothing. | `pixel_perfect_drops_l_corners_once_the_next_pixel_decides`, `pixel_perfect_strokes_drop_corner_pixels` | Covered |
| Pixel perfect | The finished stroke equals LibreSprite's redraw, and while drawing only its end pixel is missing. | `pixel_perfect_strokes_match_the_full_redraw` | Covered |
| Pixel perfect | The end pixel is drawn on release. | `the_end_pixel_is_drawn_on_release` | Covered |
| Tools | Pencil and eraser keep their IDs and keys. The defaults are a one-pixel circle and the regular algorithm. | `the_defaults_match_libresprite` | Covered |
| Tools | The eraser uses its brush, and the selection limits it. A stroke is one undo step. | `the_eraser_uses_the_brush_and_the_selection_limits_it`, `pixel_perfect_strokes_drop_corner_pixels` | Covered |

## Painting cost

Each pointer sample stamps the brush into a bitmap covering only that sample's segment, clipped to the canvas. Measured with a scratch harness outside the repository on 2026-12-06: Windows 10 x86_64, Rust 1.95.0, release profile, a 1024×1024 RGBA document, and one pencil stroke of `Document::press`, `drag` and `release` from (12, 12) to (1012, 512). Times are from the second of two runs.

| Brush | Samples | Mean per sample | Worst sample |
| --- | --- | --- | --- |
| Circle 1, regular, every 4 px | 251 | 0.002 ms | 0.013 ms |
| Circle 1, pixel perfect, every 4 px | 251 | 0.001 ms | 0.004 ms |
| Circle 16, regular, every 4 px | 251 | 0.015 ms | 0.036 ms |
| Circle 64, regular, every 8 px | 126 | 0.251 ms | 8.477 ms |
| Square 256 at 30°, regular, every 8 px | 126 | 3.977 ms | 34.122 ms |

## Known differences

- **Pixel-perfect in-progress display.** While a pixel-perfect stroke is drawn, LibreSprite shows the end pixel and removes it later if it becomes a corner. Here the end pixel appears with the next sample or on release, because tool commands can only paint. The finished stroke is the same. Showing the end pixel early needs a command that restores pixels from the gesture's start, in `tool.rs`, `document.rs` and `session.rs`.
- **Not in E01.** Pressure ([P25](../tasks/P25.md)), image brushes and brush patterns ([E15](../tasks/E15.md)), inks other than paint and erase, symmetry, tiled mode, grid snapping and spray are left to their own tasks. The brush type, size, angle and algorithm can be set through the API, but no context-bar controls exist yet ([U02](../tasks/U02.md)).
