# Import inventory: upstream Aseprite features (clean-room)

This lists features that current Aseprite has, according to its public documentation, and that LibreSprite lacks or has only partially. It was compiled on 2026-12-05 without opening any Aseprite source code. The sources are the public docs, the release notes, the scripting API reference, and the public ASE file specification. LibreSprite's status was checked in its own GPL C++ source. Follow the [import rules](../../MIGRATION.md#import-rules) when working on these tasks: implement from this behaviour description and from observing the running application, never from Aseprite source.

Abbreviations in the Docs column:

- RN11, RN12 and RN13 are the release notes at https://aseprite.org/release-notes/11/, https://aseprite.org/release-notes/12/ and https://www.aseprite.org/release-notes/.
- SPEC is https://github.com/aseprite/aseprite/blob/main/docs/ase-file-specs.md, a format description rather than code.
- D/x is https://www.aseprite.org/docs/x/ and API/x is https://www.aseprite.org/api/x.

## 1. Document model and file format

| Feature | Docs | LibreSprite status | Options and branches to test | File format | Crates | Task |
| --- | --- | --- | --- | --- | --- | --- |
| Layer groups: nested folders of layers | D/layer-group, RN12, RN13 | Partial. `LayerFolder` exists (`src/doc/layer.h:157`) and renders, but the ASE loader flattens groups (`src/app/file/ase_format.cpp:356-377`) and the timeline is flat. | Create with and without a range selected (wraps the range). Expand and collapse. Toggle visibility of all children. Nesting several levels. Hidden or locked parent vs each child's own flag. Move layers into and out of groups. Group opacity and blend mode. Reparenting through the script API. | Layer chunk child level and flag 32 (collapsed). Header flag 2 (group opacity and blend valid). | core, codecs, editor, ui | P08, P09 |
| Reference layers | RN12, API/layer | Missing. No flag in `src/doc/layer.h:30-38`. | Create through Paste Special. Editability, inclusion in export, flatten, eyedropper and onion skin, and opacity need observing. | Layer flag 64 | core, codecs, editor, ui | P11 |
| Tilemap layers and tilesets | D/tilemap, RN13, API/tileset, API/tile | Partial. ASE tilesets and tilemaps, shared editing modes, desktop foreground/background tile selection, multi-tile selection and batch copy/paste, and tileset PNG export are implemented. | Create; convert a layer to a tilemap using the grid. Draw Pixels vs Draw Tiles. Draw Pixels modes Manual, Auto (default: creates or reuses tiles and drops unused ones) and Stack. Tile 0 is empty. Base index 1 or 0. X, Y and diagonal flips and auto-matching of flipped tiles. Foreground and background tile. Export Tileset. Copy and paste tiles. External tilesets. | Layer type 2 with tileset index. Cel type 3 with ID and flip masks. Tileset chunk 0x2023. External files 0x2008. User data per tileset and tile. | core, codecs, editor, ui | P18–P21 |
| Slices: named rectangles with 9-slice and pivot, keyed per frame | D/slices, RN12, RN13, API/slice | Partial. ASE slice keys round-trip with bounds, nine-patch centers and pivots. The desktop canvas tool creates slices, selects by touch and moves or resizes groups. Slice Properties creates, edits, duplicates and deletes slices. The Slice tool routes clipboard and delete commands to metadata. | Create by drag. Select by touching with a marquee. Move or resize several. Delete. Properties: name, color, user data, bounds, 9-slice center and pivot. Keys per frame; width 0 hides the slice from that frame on. Copy, paste and duplicate. JSON `meta.slices`. `--split-slices`, `--slice` and `--list-slices`. | Slice chunk 0x2022 (flag 1 nine-patch, flag 2 pivot). Ignore the deprecated 0x2021. | core, codecs, editor, ui | P15–P17 |
| User data on every object, with typed properties | SPEC (0x2020), API/properties, RN13 | Partial. Layers and cels have text and color only (`src/doc/user_data.h`). Possible bug: the tags case never retargets the user-data owner (`ase_format.cpp:301-311`), so per-tag user data in a 1.3 file may overwrite the last layer or cel. Confirm with a fixture. | Flags 1, 2 and 4 alone and combined. All 19 property types, typed and mixed vectors, and nested maps up to 128 levels. Extension-keyed maps. Association order for sprite, tags and tilesets. Tag color from user data rather than the legacy RGB. Properties in JSON export. | User Data 0x2020 | core, codecs, ui, scripting | P02, P03 |
| Cel z-index: per-cel draw-order offset | SPEC (0x2005), API/cel, RN13 | Missing | 0, +N and −N across −32768..32767. Tie-breaking: sort by layer index plus z, then by z. Interaction with groups needs observing. | Cel chunk z-index | core, codecs, editor | P10 |
| Cel extra (precise bounds) | SPEC (0x2006) | Missing | Read and round-trip; meaning of the precise bounds. | 0x2006 | codecs, core | P02 |
| Color profiles: none, sRGB or ICC per sprite; assign vs convert | D/color-profile, RN12, API/colorspace | Partial. P13 keeps None, sRGB, fixed gamma and ICC in ASE, PNG and JPEG. P14 assigns any profile, converts between sRGB curves and RGB ICC profiles with a rendering intent, and sets the profile of new sprites; the screen profile is open. | None, sRGB and embedded ICC. Fixed-gamma flag (1.0 is linear). Assign keeps pixel values; Convert keeps the appearance. ICC in PNG and JPEG. Color management preference. | 0x2007 | core, codecs, ui | P13, P14 |
| Pixel aspect ratio | RN12, D/exporting, API/sprite | Missing in C++. The Rust codec already reads it (`crates/pixelee-codecs/src/ase.rs:112-121`). | 1:1, 2:1 and 1:2; observe the full list. A zero byte means 1:1. Editor display. Export with and without "Apply pixel ratio". Sprite Properties field. | Header pixel width and height | core, codecs, ui | P05, P06 |
| Grid stored in the file | SPEC, RN12, API/sprite | Partial. The grid is a preference and is not saved. Rust reads it (`ase.rs:113`). | Origin and size round-trip. 0 means no grid. Default 16×16. | Header grid fields | core, codecs | P05 |
| Tag ping-pong reverse, repeat count and tag user data | D/tags, SPEC (0x2018), API/tag, RN13 | Partial. Forward, Reverse and Ping-pong only; no repeat. Rust core has a `repeat` field. | Directions 0–3. Repeat 0 (loops in the UI, once on export), 1 and N. Overlapping and nested tags. Play subtags. | Tags chunk direction 3, repeat, user data per tag | core, codecs, editor, ui | P04 |
| Blend modes Addition, Subtract and Divide | RN12, SPEC | Missing. `src/doc/blend_mode.h` stops at 15. | Each mode with layer and cel opacity, over a background, and in non-RGB modes (observe). | Blend modes 16–18 | core | P07 |
| Layer UUIDs | SPEC, API/layer, RN13 | Missing | Flag on and off. UUID stable across save and copy. | Header flag 4, 16 bytes per layer | core, codecs | P12 |
| External files chunk | SPEC (0x2008) | Missing | Entry types 0–3. Unresolved references. | 0x2008 | codecs | P12 |
| Uncompressed .aseprite save | D/preferences, RN13 | Missing. The writer always compresses. | Raw vs compressed output; the reader accepts both. | Cel type 0 | codecs, ui | P02 |

## 2. Drawing tools, inks and brushes

| Feature | Docs | LibreSprite status | Options and branches to test | Crates | Task |
| --- | --- | --- | --- | --- | --- |
| Gradient tool: linear and radial, dithered, HSL | RN12, RN13 | Missing | Linear vs radial. Ordered-dither matrices, including those from extensions. RGB vs HSL interpolation. Foreground to background. | editor, ui | P22 |
| Dithering in color-mode conversion | RN12, D/cli, RN13 | Partial. None and ordered only (`src/doc/dithering_method.h`). | None, ordered with each matrix, old, Floyd-Steinberg. Dithering factor. Matching criteria. Preview. | core, ui | P23 |
| Outline effect | RN12 | Missing | Outline color, background, inside or outside placement and matrix shape (observe). Tiled mode. Several cels. | editor, ui | P24 |
| Hue/Saturation and Brightness/Contrast | RN12 | Missing | HSV vs HSL. Addition mode. Per-channel targets. Preview. | editor, ui | P24 |
| Fill and stroke the selection | RN12 | Missing | With and without a selection. Brush size for stroke. | editor | P27 |
| Text tool with stroke and fill | RN13 | Partial. Paste Text only. | Font, size, antialias, stroke and fill. Interactive editing. | editor, ui | E14 |
| Rounded rectangles; rotating rectangles and ellipses | RN13, RN12 | Missing | Corner radius. Rotation. Filled vs outline. | editor | P27 |
| Symmetry: mid-pixel axis and reset to view center | D/symmetry, RN11, RN12, RN13 | Partial and wider than Aseprite (`src/app/tools/symmetry.h`). Missing the mid-pixel axis and reset to view center. | Each axis alone and combined. Axis on a pixel edge vs center. Dragging the handles. Reset to sprite vs view center. | editor, ui | E04 |
| Tiled mode selection moves | D/tiled-mode, RN13 | Partial. Selection moves do not wrap. | Each axis. Strokes across an edge. Moving a selection. | editor | E04 |
| Pressure and velocity dynamics; stabilizer | D/dynamics, RN12, RN13 | Implemented in P25 from the public docs: Size, Angle and Gradient rows with Pressure or Velocity, thresholds, minimums, the stabilizer and "Same in all tools"; the observe-first points (8) are recorded decisions. | Pressure vs velocity per row. Size, angle and gradient rows. Thresholds. Min and max. Stabilizer on and off. Mouse vs pen. | editor, ui | P25 |
| Custom brush flip, rotate and grid snapping | D/brushes, RN13 | Partial. Slots and pattern alignment exist. | Each pattern alignment. Saved brush parameters. Lock and unlock a slot. Flip X, Y, D and rotate. | editor, ui | P27 |
| Paint bucket 8-connected mode | RN12 | Missing | 4- vs 8-connected, crossed with contiguous on and off and stop-at-grid. | editor | P27 |

The ink set, shading ink, pixel-perfect strokes and onion skin are present in LibreSprite and are covered by E02, E01 and U03. The docs leave the shading ink's behaviour at the ramp ends to observation.

## 3. Selection and transformation

| Feature | Docs | LibreSprite status | Options and branches to test | Crates | Task |
| --- | --- | --- | --- | --- | --- |
| Intersect selection mode | D/selecting, RN12 | Missing | Replace, add, subtract and intersect with every selection tool, color range and layer selection. | editor | P26 |
| RotSprite "force for right angles" preference | D/rotate, D/preferences | Partial. RotSprite exists. | Fast vs RotSprite. Pivot positions. Angle snapping. Rotate 90 and 180. | core, editor | E06 |
| Transform several cels over a timeline range | D/transformations, RN12 | Missing | Range over layers, frames or cels vs none. Preview of the active cel, then apply to all. Preference on and off. Flip, rotate, scale and clear across the range. | editor | P26 |
| Skew | RN13 | Missing | Skew from the handles, with a pivot. | editor | P27 |
| New layer via copy or cut; Paste Special as sprite, layer or reference layer | D/layers, RN12 | Missing | With and without a selection. On a background layer. | editor, ui | P27 |

## 4. Timeline and animation

| Feature | Docs | LibreSprite status | Options and branches to test | Crates | Task |
| --- | --- | --- | --- | --- | --- |
| Non-adjacent layer and frame selection | RN12 | Missing. The range is a single span (`src/app/document_range.h`). | Ctrl-click toggles, Shift-click extends, and every command that takes a range. | editor, ui | P31 |
| Timeline thumbnails | RN12, RN13 | Missing | Size and overlay settings. | ui | P32 |
| Number of the first frame | RN11, D/timeline | Missing | 0, 1 and other values. Filename `{frame}` is separate. | ui | P32 |
| Tag editing in the timeline: resize by dragging, focus, tag groups | D/timeline, RN12, RN13 | Partial. Tags are edited through a dialog only. | Resize at either edge. Overlapping tags. Focus. Tag groups (observe). | ui | P32 |
| Playback: play once, play all, rewind on stop, play subtags | RN11, RN13, D/preview-window | Partial. Play once and rewind exist; play subtags and repeat are missing. | Direction × repeat × play once. Play the current tag in the preview. | editor, ui | P04, P32 |
| Dropping files onto the timeline | RN13 | Missing | Image vs sequence; which layer and frame receive them. | ui | P32 |

Linked cels, continuous layers, cel opacity and frame duration are present and are covered by E08.

## 5. Color and palette UI

| Feature | Docs | LibreSprite status | Options and branches to test | Crates | Task |
| --- | --- | --- | --- | --- | --- |
| Normal-map color wheel; hue slider in Tint/Shade/Tone | RN12 | Partial. RGB and RYB wheels only. | Each wheel model. Hue slider on and off. | ui | U05 |
| Alpha shown as 0–255 or 0–100% | D/preferences, RN13 | Missing | Both ranges in every opacity field. | ui | U08 |

## 6. Export, sprite sheets and CLI

| Feature | Docs | LibreSprite status | Options and branches to test | Crates | Task |
| --- | --- | --- | --- | --- | --- |
| Export As dialog | D/exporting, RN12, RN13 | Partial. Still PNG, JPEG and WebP export the current frame. GIF and lossless WebP add frame selection, direction, subtag playback and empty-frame filtering. Export As accepts relative and absolute paths and keeps settings per open document. | Resize factor. Layers: visible, one, or groups. Frames: all, selected or a tag. Forward, backward or ping-pong. Apply pixel ratio. Play subtags. Export area. Ignore empty frames. Relative vs absolute paths. Remembered settings. | codecs, ui | P28 |
| Sprite sheet extras | D/sprite-sheet, D/cli, RN12, RN13 | Partial. Sheet types, layout, padding, layer and tag choice, JSON hash or array, trim and ignore empty exist. Missing: trim by grid, trim sprite vs cells, extrude, merge duplicates, split layers and tags in the UI, slices and user data in JSON, power of two, tag-name format, `{duration}`. | Every flag alone and combined, such as trim with extrude. Packed with padding. The JSON schema for frames, tags, layers and slices. | codecs, ui | P29 |
| Import sprite sheet padding, columns and rows | D/sprite-sheet, RN12, RN13 | Partial | Padding. Columns and rows. Each sheet type. | ui | P29 |
| CLI parity | D/cli, RN13 | Partial. Missing: `--preview`, `--dithering-algorithm`, `--dithering-matrix`, `--color-mode`, `--sheet-columns`, `--sheet-rows`, `--split-tags`, `--split-slices`, `--split-grid`, `--ignore-layer`, `--tag`, `--import-layer`, `--merge-duplicates`, `--trim-sprite`, `--trim-by-grid`, `--extrude`, `--slice`, `--tagname-format`, `--script-param`, `--list-layer-hierarchy`, `--list-slices`, `--oneframe`, `--export-tileset`, `--play-subtags`, `--power-of-two-size`, `--noinapp`. | Argument order: options apply to the sprite opened before or after them. Repeated `--layer`. Every filename placeholder. | codecs, ui | P30 |
| SVG save | RN12 | Missing | Pixel-to-rectangle output and transparency. | codecs | P30 |

## 7. Workspace, customization, themes and extensions

| Feature | Docs | LibreSprite status | Options and branches to test | Crates | Task |
| --- | --- | --- | --- | --- | --- |
| Mouse-wheel and drag-value bindings, context-aware keys, X1 and X2 buttons, search by shortcut | D/keyboard-shortcuts, RN12, RN13 | Partial. Commands, tools, quick tools, modifiers and key-file import and export exist. | Shared keys cycle tools. Quick vs normal tool. Each modifier. Wheel and drag-value actions. Conflicts. | ui | P33 |
| Docking workspace and saved layouts | D/workspace-layout, RN13 | Missing | Default and mirrored layouts. User layouts. Movable elements. Timeline on each edge. | ui | P36 |
| Themes: light and dark, theme fonts | D/preferences, RN12, RN13 | Partial. Two skins. | Change theme without restarting. Screen vs UI scaling. | ui | U08 |
| Extension packages | D/extensions, RN12, RN13 | Partial. Themes only, with no `package.json` support. | Each contribution type: themes, palettes, keys, languages, dithering matrices, scripts. Disable vs uninstall. Preferences survive a reinstall. | ui, scripting | P34 |
| Run Command window; several windows | RN13, D/preferences | Missing | Math expressions and inline scripts. One vs several windows. | ui | P36 |

The preview window is present and is covered by U07.

## 8. Scripting

| Feature | Docs | LibreSprite status | Options and branches to test | Crates | Task |
| --- | --- | --- | --- | --- | --- |
| Aseprite Lua API concepts | API | Partial, in JavaScript. Missing Tag, Slice, Tileset, Tile, Frame, Properties, Uuid, Range, Editor, Window, GraphicsContext, Events, Plugin and WebSocket objects, `json`, transactions, `app.useTool` options, preferences, clipboard, `app.os` and enums. | One transaction is one undo step and an error rolls it back. Event names. Behaviour without a UI. Permission prompts for file and OS access. | scripting | P35 |

## 9. Undo and recovery

| Feature | Docs | LibreSprite status | Options and branches to test | Crates | Task |
| --- | --- | --- | --- | --- | --- |
| Save-state marker in the undo history | D/preferences | Partial. Non-linear undo, the size limit and go-to-modified exist. | Linear vs non-linear. Size limit including 0. | editor | F01 |
| Reopen closed file; keep edited sprites between sessions; keep closed sprites in memory | D/preferences, RN11, RN12, RN13 | Partial. Session backups exist. | Crash mid-stroke. Recovery. Retention settings. | editor, ui | P37 |

## Tasks

| ID | Task | Est. |
| --- | --- | --- |
| P01 | ASE fixture corpus for every chunk and flag above, generated from the spec with our own writer, plus a round-trip harness. | 2d |
| P02 | Keep unknown chunks through load and save; cel extra; uncompressed save; a test for the tag user-data association bug. | 1–2d |
| P03 | User data on every object, typed property maps, and association order. | 3d |
| P04 | Ping-pong reverse, tag repeat, and a playback-order iterator that treats the UI and export differently. | 2d |
| P05 | Pixel ratio and grid in the sprite, written to the header, with Sprite Properties fields. | 1–2d |
| P06 | Render non-square pixels; "Apply pixel ratio" on export. | 2d |
| P07 | Addition, Subtract and Divide blend modes. | 1d |
| P08 | Layer-group model: nesting, collapsed flag, group opacity and blend, composition. | 3d |
| P09 | Groups in the timeline: create, wrap a range, expand and collapse, inherited visibility and lock, drag in and out. | 3d |
| P10 | Cel z-index in core, codec and render. | 1–2d |
| P11 | Reference layers, including Paste Special as reference. | 1–2d |
| P12 | Layer UUIDs and the external-files chunk. | 1d |
| P13 | Color profile model and codec, with ICC in PNG and JPEG. | 2d |
| P14 | Assign vs convert color profile with a permissively licensed CMS; color preferences. | 2–3d |
| P15 | Slices in core and codec: keys, 9-slice and pivot. | 2d |
| P16 | Slice tool and slice properties UI. | 3d |
| P17 | Slice export: `--split-slices`, `--slice`, `--list-slices` and JSON `meta.slices`. | 2d |
| P18 | Tilesets in core and codec: tileset chunk, tilemap cels with flips, base index, empty tile. | 3d |
| P19 | Tilemap editing: Draw Tiles and manual Draw Pixels; convert a layer to a tilemap. | 3d |
| P20 | Tilemap Draw Pixels in Auto and Stack modes, with flipped-tile matching. | 3d |
| P21 | Tileset panel, foreground and background tile, tile copy and paste, Export Tileset. | 3d |
| P22 | Gradient tool. | 3d |
| P23 | Floyd-Steinberg and matrix choice for color-mode conversion, with the dithering and color-mode CLI flags. | 2d |
| P24 | Outline, Hue/Saturation and Brightness/Contrast filters. | 2–3d |
| P25 | Dynamics popup and stabilizer. | 3d |
| P26 | Intersect selection mode; transforming several cels across a timeline range. | 3d |
| P27 | Skew, custom brush flip and rotate, 8-connected fill, fill and stroke selection, rounded rectangles, new layer via copy or cut, Paste Special. | 3d |
| P28 | Export As dialog parity. | 3d |
| P29 | Sprite sheet extras and import padding, columns and rows. | 3d |
| P30 | Remaining CLI flags and SVG save. | 2d |
| P31 | Non-adjacent timeline selection. | 3d |
| P32 | Timeline thumbnails, first-frame number, tag resizing and focus, play subtags, dropping files. | 3d |
| P33 | Wheel and drag-value bindings, context-aware keys, X1 and X2 buttons. | 2–3d |
| P34 | Extension packages and a preferences page to add, disable and uninstall them. | 3d |
| P35 | Scripting: decide between the Aseprite Lua API and the existing JavaScript API, then the first object-model slice. | 3d per slice |
| P36 | Docking workspace, saved layouts and the Run Command window. | 3d each |
| P37 | Data recovery extras. | 2d |

Dependencies are on the [task board](../../MIGRATION.md#7-task-board).

## Behaviour to observe in the running application

The docs leave these open. Observe the application and record what you saw in the task record; do not copy Aseprite's bundled themes, palettes, keys or other assets.

1. Tag repeat with ping-pong: whether a there-and-back counts as one repeat, whether end frames show twice, and how repeats combine with nested subtags and `--split-tags`.
2. Shading ink: clamp or wrap at the ramp ends, and colors outside the ramp, in each color mode.
3. Reference layers: exclusion from export, flatten, eyedropper, onion skin and sprite sheets; locking; default opacity.
4. Group composition: pass-through vs isolated, and how group opacity, blend and cel z-index interact.
5. Tilemap Auto and Stack modes: when unused tiles are deleted, how flipped tiles are matched, how Stack orders new tiles, and color-mode conversion.
6. Pixel aspect ratio: the full list of ratios, and whether tools snap in screen or sprite pixels.
7. Symmetry: storage and drawing of mid-pixel axes, diagonal symmetry vs LibreSprite's 45/135 modes, and reset to view center.
8. Dynamics and stabilizer: velocity normalization, threshold maths, the gradient row, and stabilizer distance.
9. Outline: placement and matrix options.
10. Tag groups and the "+" popup on frames.
11. Color profiles: rendering intent, missing or unknown profiles, screen profile, and the fixed-gamma flag.
12. Export: what "Export for Twitter" changes, packing for packed and power-of-two sheets, and JSON field order and naming.
13. The `.aseprite-keys` and `package.json` schemas.
14. Data recovery retention and the timing for keeping closed sprites in memory.
