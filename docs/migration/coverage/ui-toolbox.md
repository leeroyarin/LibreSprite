# U02 toolbox and context bar coverage

[Task card](../tasks/U02.md) · [Desktop toolbox](../../../crates/pixelee-ui/src/toolbox.rs) · [Shared tool settings](../../../crates/pixelee-editor/src/tool.rs)

| Feature | Verification |
| --- | --- |
| All 21 tools appear in the Paint, Shapes, Selection, Effects, and Utilities groups. The context bar builds for every active tool. | `every_builtin_tool_has_a_group_and_a_renderable_context` |
| Brush shape, size, and angle produce the five-pixel vertical line from the [LibreSprite brush reference](brush.md). Alpha compositing uses the selected opacity, symmetry mirrors the stroke, and one undo removes both marks. | `context_settings_configure_the_live_stroke_and_preserve_undo` |
| The freehand control uses the same pixel-perfect corner rules as the [E01 brush tests](brush.md). | `context_freehand_setting_changes_corner_pixels` |
| Paint Bucket and Magic Wand use the selected tolerance. Wand selection leaves the saved revision intact. | `context_tolerance_applies_to_bucket_and_wand` |

Control visibility follows [LibreSprite's context bar](../../../src/app/ui/context_bar.cpp). Geometric brushes expose size and rotate when Square or Line is selected. Paint tools expose the ink selector. Opacity appears for inks that use it and for tools with a fixed effect. The Paint Bucket and Magic Wand show tolerance, and the pencil, eraser, blur, and jumble show freehand mode. Symmetry uses the active document with numeric axis positioning and the engine's mirror and rotation options. [E04 symmetry coverage](symmetry.md) records the engine comparisons.

U12 covers live desktop pointer and keyboard acceptance. The automated checks exercise the context bar and committed pixels through egui and the shared Document API.
