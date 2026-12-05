# Symmetry and tiled-mode coverage

This matrix maps the [E04](../tasks/E04.md) acceptance to Rust tests. Editor tests are in `crates/pixelee-editor/tests/symmetry.rs`; the tiled ink reads are tested in `crates/pixelee-core/tests/ink.rs`.

## How the expected values were made

No LibreSprite binary is available for this task. Expected pixels were worked by hand from the C++ source:

- Symmetry copies follow `src/app/tools/symmetry.cpp` and `symmetry.h`, and the mode choice follows `ToolLoopImpl` in `src/app/ui/editor/tool_loop_impl.cpp`. The mode flags come from `data/pref.xml`.
- Copies are made for each brush point, as in `Intertwine::doPointshapePoint` in `src/app/tools/intertwine.cpp`.
- Tiled wrapping follows `PointShape::doInkHline` in `src/app/tools/point_shape.cpp` and `wrap_value` in `src/app/util/wrap_value.h`.
- Blur and jumble reads follow `get_neighboring_pixels` in `src/filters/neighboring_pixels.h` and `JumbleInkProcessing` in `src/app/tools/ink_processing.h`.

## Design

`tools::Symmetry` holds the mirror axes (horizontal, vertical, both diagonals), an optional rotation (half or quarter turn), and the axis position. As in LibreSprite, any set of mirror axes combines, each axis doubling the copies, and a rotation replaces the axes. Odd brush sizes shift a copy by one pixel, so the axis is the pixel edge at `x` or `y` for every brush size.

`TiledMode` in `pixelee-core` has an x and a y flag. Painting runs wrap on tiled axes and are clipped on the others, and blur and jumble read their neighbours across tiled edges.

`Document::set_symmetry` and `Document::set_tiled_mode` set both for the following presses. The brush tools apply them in the shared `stamp` helper, so the pencil, eraser, blur, jumble, spray, contour, line, curve, rectangle, ellipse and polygon tools all use them. The paint bucket fills from each copy of the pressed point.

Tools now take signed positions (`Position`), so a stroke can leave the canvas. `Document::press`, `drag` and `hover` keep their `Point` signature, so frontends are unchanged. In tiled mode the document unwraps each pointer position to the nearest copy of it from the last one, so a stroke crosses the edge instead of jumping back across the canvas.

## Symmetry

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Axes | Horizontal and vertical with odd and even brushes; both together; both diagonals. | `symmetry_points_follow_libresprite` | Covered |
| Rotation | Half and quarter turns; a rotation replaces the axes. | `symmetry_points_follow_libresprite` | Covered |
| Pencil | Every copy is painted; even brushes mirror around the same edge. | `the_pencil_paints_every_copy` | Covered |
| Every painting tool | Pencil, line, rectangles, ellipses, contour and spray strokes mirror across both axes; the eraser clears every copy. | `every_painting_tool_mirrors_its_stroke` | Covered |
| Shape previews | Moving the pointer back restores the mirrored preview too. | `shape_previews_restore_their_copies` | Covered |
| Paint bucket | Each copy of the pressed point fills from the gesture-start pixels. | `the_paint_bucket_fills_from_each_copy` | Covered |

## Tiled mode

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Brush wrapping | Clipped without tiling; wrapped on x; wrapped on both axes at a corner; a brush wider than the canvas covers the row once. | `tiled_mode_wraps_the_brush_at_the_edges` | Covered |
| Strokes across the edge | Freehand strokes and lines continue past the edge; without tiling the same pointer moves cross the canvas. | `tiled_strokes_cross_the_edge` | Covered |
| Ink reads | Blur reads the opposite corner on both axes, and clamps on an axis that is not tiled. | `tiled_blur_reads_across_the_edges` | Covered |

## Known differences

- **Selection tools.** LibreSprite also mirrors selection gestures, because the selection ink goes through the same point shapes. The port's selection tools ([E05](../tasks/E05.md)) build their masks directly and are not mirrored.
- **Spray copies.** LibreSprite sprays each copy with its own random numbers. The port mirrors the sprayed brush points, so the copies are exact mirrors.
- **Pointer positions.** Frontends give pointer positions inside the canvas. In tiled mode the document takes the shortest way from the last position, so a move of more than half the canvas between two events goes the other way.
- **Paint bucket copies.** The copies of the pressed point use a one-pixel brush offset, as with LibreSprite's default paint bucket brush size.
- **Controls.** The symmetry toggle, axis handles and the tiled canvas view are frontend work ([U02](../tasks/U02.md)).
