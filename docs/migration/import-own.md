# Import inventory: your own aseprite2 features

This is the behaviour specification for porting the features you wrote in `C:\Users\leero\Source\Repos\aseprite2` to Rust. It was compiled on 2026-12-05 from your commits since merge-base `9cf3c128f` and your docs under `docs/aseprite2/`. Upstream Aseprite code was not used. Follow the [import rules](../../MIGRATION.md#import-rules) when working on these tasks.

The inventory uses its own labels. The task board uses these IDs:

| Inventory label | Board ID |
| --- | --- |
| E1–E16 (Six Surface Studio) | S01–S16 |
| M1–M6 (Model Studio) | M01–M06 |
| SO-1 to SO-13 (Smart Objects) | O01–O13 |
| MC1–MC12 (multi-cel), with MC7 = O11 and MC11 merged into O12 | C01–C12, without C07 and C11 |
| V1–V4 (versions) | V01–V04 |
| R1–R3 (recorder) | R01–R03 |
| T1–T4 in group 4 (UI test server) | H01–H04 |

Inside group 3, the labels F10–F15 are feature numbers and T1–T4 are test tiers. They are not board IDs.

# Feature inventory: user-authored aseprite2 features to port to Pixelee (Rust)

I changed no files in either repository. Sources are `git log/show/diff 9cf3c128f..HEAD` in `C:\Users\leero\Source\Repos\aseprite2`, the user's docs in `docs/aseprite2/` (HANDOFF, OBJECTS, VERSIONING, RECORDER, UITEST, PROTOCOL, PLAN, PAINT_ON_PREVIEW, TASKS-objects-shared-size), the C++ `*_tests.cpp` files, and the Lua and Python suites under `tests/`.

I ran `graphify query` first. On this 100K-node graph it mostly returned third_party and upstream noise, so the findings come from git diffs and targeted reads.

I spread the four groups across four read-only research passes. Then I merged the results and resolved overlaps: the Smart Object drag state is shared between groups 2 and 3, and the state JSON between groups 1 and 4.

Upstream behaviour is described only where a test needs it as a baseline, and it is marked "(upstream)".

## 0. Overview

| Group | User production code (C++) | User tests | Suggested tasks | Effort |
|---|---|---|---|---|
| 1 Easymetric (Six Surface + Model Studio) | ~17.4K (cmd_easymetric 11.8K, model 2.0K, model_project 0.76K, model_studio 1.85K, state.h, toolbar/tools ~150, editor glue ~300), plus ~725 lines not yet committed (`panel_widgets.*`) | gtest 1.4K, Lua ~4.6K, Python ~1.9K | E1–E16 and M1–M6 | ~34 + ~15 days |
| 2 Smart Objects + RotSprite + tag states | ~6.5K (core layer 1.9K, RotSprite ~440, commands ~2.1K, drag/standby/render ~960, Lua API ~800) | gtest ~960, Lua/Python ~21K | SO-1 to SO-13 | ~25 days |
| 3 Multi-cel timeline editing + live preview | ~2.9K, of which ~1.2K overlaps group 2 (the SO drag state and the multi-SO Layer Properties) | gtest ~1.56K, Python/Lua ~8.7K | MC1–MC12, merged with group 2 below | ~15 days excluding the overlap |
| 4 Versions, recorder, UI test server | ~3.8K C++, plus ~710 Python tools (`uitest.py`, `summarize_session.py`) | ~290 Python; versions have none | V1–V4, R1–R3, T1–T4 | ~18 days |

Cross-cutting prerequisites from the migration that most tasks need:
- **Typed user-data property maps on sprite, layer, group and tag**, with an ASE round trip. Value types: string, bool, ints, f64, maps, and vectors of string and double. `pixelee-codecs/src/ase.rs` currently flags properties as unhandled, and `pixelee-core::UserData` holds only text and colour.
- **Stable layer IDs.**
- **The session edit API**: named multi-edit transactions with one undo step each.
- **Slices** with per-frame keys and a user-data colour.
- **A timeline range model** (cels, layers or frames).
- **A renderer preview overlay keyed by (layer, frame).**
- **Command dispatch** with ids, params and observer hooks.
- **Undo labels** (Rust `History` has none today).
- **Revision counters**: `Session::dirty` uses deep equality today.
- Tiled storage (F03) is **not** needed by any group.

Licence and provenance notes:
- New C++ test files carry an Igara/Aseprite EULA header, except `cels_tests.cpp`, which says MIT. Rewrite the tests from the behaviour described here; do not copy them.
- HANDOFF says the Smart Object C++ was "ported from Rust Photoshop replica (github.com/leeroyarin/Photoshop)". That repository may be reusable if the user owns it.
- Redraw the theme icons; don't copy them from the Aseprite sheet.
- The `notify`, `blake3` and `xxhash-rust` crates are **not** on the allowed licence list (CC0/Artistic, CC0/Apache and BSL respectively). Use polling and std instead.

---

# Group 1: Easymetric Model Studio

There are two sub-products:
- **Six Surface Studio**: six painted orthographic views are carved into voxels and raymarched into a 3D preview.
- **Model Studio**: a GLB mesh is rendered to pixel-art frames.

Out of scope: agent-hub error posting, bridge.lua dialogs (the 4-surface projection and Edit > "Easymetric & 2.5D Maps"), and PAINT_ON_PREVIEW.md, which is a design that was never built.

## 1.1 Feature list

**Commands**
- `EasymetricStudio`:
  - Shortcut Alt+F7; View and Sprite menus, "Easymetric 6-Surface Mode (Real-Time)".
  - With no `action`, it toggles the studio. On open it picks Model Studio if the sprite has an embedded GLB, otherwise Six Surfaces.
  - The close tip reads "Easymetric Studio: Switched to standard view".
- `EasymetricModelStudio`: View menu. Needs a UI and an active document.

**Faces**

| Face | Name | Column, row | Colour | Camera yaw/pitch |
|---|---|---|---|---|
| TOP | Top | 0,0 | 168,85,247 | 45/60 |
| DOWN | Bottom | 0,1 | 244,63,94 | 45/−60 |
| FRONT | Front | 1,0 | 0,229,255 | 0/0 |
| BACK | Back | 1,1 | 59,130,246 | 180/0 |
| RIGHT | Right | 2,0 | 245,158,11 | −90/0 |
| LEFT | Left | 2,1 | 16,185,129 | 90/0 |

- Axes:
  - Top: X=u, Z=v.
  - Down: X=u, Z=1−v.
  - Front: X=u, Y=v.
  - Back: X=1−u, Y=v.
  - Right: Z=1−u, Y=v.
  - Left: Z=u, Y=v.
- Name matching ignores case and strips a `surface_` or `face_` prefix; "bottom" means DOWN.

**Sheets and sizes**
- Three shared layers: `Surface_Base`, `Surface_Texture` and `Surface_DEPTH`. Each holds all six faces in an exact 3×2 grid:
  - column width = the widest face in it; row height = the tallest face in it;
  - sheet size = sum of columns × sum of rows.
- Face rect: the key of slice TOP..LEFT at frame 0. Without slices, each face is w/3 × h/2.
- Model size: W = Front.w, H = Front.h, D = Right.w. Linked sizes: Top/Down = (X,Z), Front/Back = (X,Y), Right/Left = (Z,Y).
- Clamps:
  - face 1..1024 in data, 1..256 when propagating;
  - model fields 1..256;
  - voxel grid between 8 and 128 per axis.

**Setup and migration**
- Layer lookup: by exact name first. Base falls back to "Base"/"base", then to the only image layer. A single-layer sprite is renamed to Surface_Base, and nothing else is added.
- Legacy layouts are migrated and then removed:
  - `Surface_<FACE>_Base` and `Surface_<FACE>_Texture` layers;
  - groups `Surface_<FACE>` and `Surface_<FACE>_Group`;
  - the BOTTOM and Bottom spellings.
- Setup creates slices TOP..LEFT (key = UV rect, user-data colour = face colour) and creates any missing slice (TC 4.6).
- Starter content:
  - Default setup paints a starter pattern.
  - "Easy" setup paints one centre pixel, 2 px wide if minDim ≥ 16, 3 px if ≥ 32.
  - The **Easy Start** button lays out a 1×1×1 block in the FG colour.
- Variants:
  - `setupSmartObjects` makes the Texture layer a smart object.
  - `convertToGroups` unpacks it again.
  - `setupGroups` does the same without smart objects.

**Sampling**
- Texture is drawn over Base by alpha and clipped to the Base silhouette (Base alpha > 16).
- Symmetric fallback: an empty face shows its opposite, mirrored. Top↔Down flips v; Front↔Back and Right↔Left flip u.
- Solidity comes from Base alpha.
- Depth: a transparent texel is a through-hole; a face with no depth is flat.

**Carving**
- No active opposite pair gives a solid cube. One active pair gives a 3-voxel slab at the pivot.
- A voxel is solid when it lies in the first face's silhouette. The second face is ORed in only when all of these hold:
  - the column is unlinked;
  - the second face has pixels;
  - the first face is not a Base with pixels (the "Base-first" rule).
- Depth sculpt, when a Surface_DEPTH layer exists:
  - grey 128 keeps the surface on the box face; lighter values extend outward; darker values carve inward;
  - black reaches the centre (D = dim/2); transparent is a hole;
  - offset = round((g−128)/128·D);
  - outward growth pads the volume.
- Volume cache: up to 8 entries keyed by a content hash.

**Renderer (raymarcher)**
- Output is square, 2·maxDim+16 px, with maxDim ≥ 24.
- Camera right vector = (−cos yaw, 0, sin yaw). This fixed an earlier mirroring bug.
- Pivot X/Y/Z as a percentage of the box; default 50/50/50.
- Lighting: shade = 0.84 + 0.16·max(0, n·l).
- **Shades** N = 2..8: luminance is split into N perceptual bands, mapped as 0.55 + band^2.2·0.45. Applies to Diffuse only.
- Styles:
  - 0 Textured Lit (default)
  - 1 Textured Unlit
  - 2 Colored Faces (face colour × (0.75 + 0.25·ndotl))
  - 3 Normal Shaded
  - 4 Depth Shaded
  - 5 Wireframe + Tex (edge voxels 14,165,233; other voxels tex × shade × 0.75)
- Maps Diffuse, Normal and Depth can be shown side by side:
  - Normal gradient scale is 1.45 with a depth layer, else 0.65.
  - Depth = 35 + (normZ + relief)·215, with relief 0.35 or 0.14.
- Cutouts: texels with alpha ≤ 16 are dropped and counted in `cutoutPx`. "Show cut voxels" tints them magenta instead.
- Stroke Outline: 1 px, 4-neighbour.
  - Colours: Diffuse (15,23,42), Normal (128,128,255), Depth (28,28,28).
  - Top edges are tinted 32% toward (253,230,138).
- Grid lines (240,240,240), Diffuse only.
- Multiple objects: a depth buffer decides visibility. Within 0.5 px of depth, priority breaks the tie.
- Preview background: a colour plus alpha 0..255 over a checkerboard. Preview only, never baked.

**Bake and export**
- **Render** creates or replaces the layers `Iso_Depth`, `Iso_Normal` and `Iso_Diffuse` in one transaction: "Render Easymetric 3D + Normal + Depth Layers".
- **Live Sync** re-bakes on every preview render.
- **Export .OBJ** writes `.obj`, `.mtl` and `.png` (the flattened frame):
  - Material `EasymetricMat`: Ka/Kd 1, Ks 0, d 1, illum 1, map_Kd = the png.
  - The object is `o EasymetricSculptedModel`, or with several objects one `o <Name_with_underscores>` each, placed at world positions.
  - Y up; quads from exposed voxel faces; UVs remapped into each face's atlas rect and clamped to 0..1.

**Depth tools** (toolbar group `easymetric_depth_tools`, visible only while the studio is open)

| Tool | Default size | Behaviour |
|---|---|---|
| `depth_brush` | 5 | Left raises one step, right lowers. step = 128/D, where D is the half-dimension along the face normal |
| `depth_pencil` | 1 | Writes the luma of FG (left) or BG (right). Alpha ≤ 16 cuts a hole |
| `depth_fill` | — | 4-connected flood over equal depth (transparent counts as 128), bounded by the face rect and the Base silhouette |

- The ink is `depth`, a no-op ink; the tool writes the depth itself.
- Brush: lowering past black clears both depth and Base, making a through-hole. Each pixel changes at most once per stroke, and a stroke is one undo step.
- Every depth edit is clipped to Base.
- The first stroke generates a depth map if none exists. The depth layer is restacked below Base and kept visible.
- **Generate Depth from Base** fills 128 inside Base, adds a gradient from the other views' thickness, and leaves the active layer unchanged.

**Headless actions** `EasymetricStudio{action=…}`
- `object=` applies to every action. It accepts a name, a key, "Object 1", "root" or "". An unknown name is an error.
- These run the legacy unify migration first: newObject, modelSize, unifyObjects, linkDims, blockLayout, deleteObject.

| Action | Parameters (defaults) | Result |
|---|---|---|
| `modelSize` | width/height/depth 1..256; mode stretch\|keep (keep) | One transaction |
| `newObject` | name; block (false); bw/bh/bd or width/height/depth (8); place above\|below\|right\|left\|front\|back\|center (center, relative to the painted bounds of `object` or Object 1); r,g,b (34,32,52); frame, 0-based (0) | ox/oy/oz are ignored |
| `unifyObjects` | out | `{changed, modelSize:[W,H,D]}` |
| `setObject` | rank −1..9, visible, name | Updates metadata |
| `deleteObject` | object | "Object 1 cannot be deleted" for the root |
| `focusObject` | object | UI only |
| `previewStats` | yaw 45, pitch 30, shades 0 or 2..8 (anything else errors "Shades must be 0 (smooth) or 2-8"), out, raw | `{hash (FNV-1a 64 of diffuse), outW, outH, cutoutPx, shades, extractMs, renderMs, volumeMs, objects:[{key,px}]}`. Always frame 0 |
| `exportObj` | out, frame (1-based, 1) | Writes the OBJ set |
| `linkDims` | face (top), width 32, height 32 | Propagates the face size |
| `blockLayout` | width 22, height 21, depth 22; cellW/H/D; r,g,b,a; frame | Depth flat 128 |
| `setupSurfaces`, `setupSurfacesEasy`, `setupSmartObjects`, `convertToGroups`, `setupGroups` | — | See Setup |
| `generateDepthFromBase` | — | Frame 0 |
| `depthDab` | face (front), u, v, mode plus\|minus, radius (0) | One dab |
| `flipFace` | face (top), axis h\|v (h), frame (1-based, active) | Flips the face rect |
| `state` | out | State JSON; see group 4 |
| `previewFloat` | mode pop\|dock\|toggle (toggle) | UI only |
| `bake3D` / `render3D` | yaw 45, pitch 30 | Bakes the Iso layers |

**Studio layout**
- Multi-pane document view, 4 columns × 2 rows: Top/Bottom | Front/Back | Right/Left | Preview over Fields.
- Splitters:
  - vertical 1..3; horizontal 10..13, one per column, where 13 is the Preview/Fields split;
  - minimum size 80 × guiscale;
  - the surface columns keep their pixel widths and Preview absorbs window resizes;
  - no splitter drag while a panel editor is busy.
- Panel header buttons, in priority order (lower priority hides first when space is short): Grid, Link (anim link), SX, SY, FH, FV.
- Theme parts, each with a code-drawn pixmap fallback: `easymetric_grid`, `_link`, `_sym_x`, `_sym_y`, `_flip_h`, `_flip_v`, `_ghost`, and `tool_depth_brush`, `tool_depth_pencil`, `tool_depth_fill`.
- **Column link** (button on the upper faces; default unlinked):
  - A linked column shows only the upper face.
  - The lower face becomes a mirrored, synced copy: Down = Top flipped vertically; Back and Left = Front and Right flipped horizontally.
- Preview header: "Pop out"/"Dock" and a Ghost toggle.
- **Panels are draw-only:**
  - no slice hit-testing and no symmetry or transform handles;
  - Move does nothing without a sub-selection;
  - the active face rect becomes the mask, with no undo step;
  - a sub-selection is kept, and Move moves only its pixels;
  - panels follow the user's chosen sheet layer;
  - Move auto-select skips locked and hidden layers;
  - the first click in an inactive panel both activates it and draws.
- **Wheel over a panel:**
  - plain wheel always zooms, anchored at the mouse, and high-resolution deltas accumulate;
  - Shift or a horizontal wheel scrolls; Alt changes colour;
  - auto-fit runs only when the viewport size changes and the user has not zoomed;
  - the area outside the face is covered, so neighbouring faces don't bleed in.
- **Preview widget:** wheel ×1.25 per step (0.25–8); right or middle drag pans; left drag orbits; double-click resets; a % badge shows the zoom.
- **Pop out:**
  - Moves Preview+Fields into the floating window "Easymetric Preview & Fields" and reflows to 3 columns.
  - Dock restores the previous widths. Closing the window also docks.
- **Render throttle:**
  - during a stroke, at most every max(120 ms, 3× the last render time);
  - during a slider drag, at most every max(33 ms, 1.5× the last render time);
  - a 33 ms poll re-renders only when the content hash changed.
- **Status tips:**
  - Hidden Base: "Surface_Base is hidden - panels show the depth map only. Click its eye in the timeline to show it again." Shown for 4 s, once per hide.
  - "Views clamped to Base sheet silhouette" for 1 s.
  - On open: "Easymetric 6-Surface Studio: 4-Column Workspace Grid Active", or the migration tip.
- **Exit cleanup** (idempotent):
  - stop the timer and close the floating window;
  - restore the document's symmetry and mask;
  - restore the wheel-zoom and symmetryMode prefs;
  - restore `show.slices` and `show.layer_edges` (off while the studio is open);
  - clear the crash marker;
  - sync all linked cels.

**Objects**
- **Root, Object 1:** the top-level sheets plus slices TOP..LEFT, and the sprite property `easymetric_root` = "rank=N;hidden=0|1".
- **Other objects:**
  - a top-level group `Object: <name>` with children Surface_DEPTH, Surface_Base and Surface_Texture;
  - the group property `easymetric` = "key=..;o=x,y,z;rank=N;order=N";
  - slices `<key>:TOP`…`<key>:LEFT` in the object's own canvas band, stacked below earlier bands.
- All objects share one W×H×D, with offsets always 0,0,0. **Show others** draws the other objects faded to about 35%.
- **Priority:** a manual rank 0..9 beats Auto, and a higher rank wins. Among Auto objects, the smaller painted volume on frame 0 is in front; ties go to the later-created object.
- **Delete:**
  - asks for confirmation, naming the object that will get focus;
  - removes all frames;
  - focus falls back to the previous object, or to Object 1. The same fallback applies when the group is deleted in the timeline, by script, or its creation is undone.
- **Resize:**
  - **Keep** centres the drawing, crops symmetrically, and keeps opposite views mirror-consistent.
  - **Stretch** scales nearest-neighbour across all frames, mirror-exact.
- **Canvas resize:** with objects, a manual resize is restored rather than rescaled; without objects, the face sizes are rescaled.
- **Legacy unify:** a union box re-anchors each object. It runs automatically on open with the tip "Objects now share one {W} x {H} x {D} model space (undo to revert)", and one undo reverts it.

**Ghost hints** (default on, in memory only)
- A row or column with no content in a perpendicular view is drawn as a faint band in the colour of the face that requires it.
- Opposite faces are not compared, and linked lower faces are skipped.
- With a grid on, hints are computed per grid cell.

**Auto-align** (pref default on; limit 0..16, default 4)
- After a paint or eraser stroke, the changed view is compared with its reference: Front for W/H, Top for D.

| Case | Result |
|---|---|
| Same length, offset ≤ limit | Shifts Base, Texture and Depth (Depth by edge replication) in its own transaction "Align <Face> View". Message, e.g. "Right view aligned +2 px depth" |
| Length mismatch | Readout only, e.g. "Right: depth 24 px, Top says 22 px" |
| Offset over the limit | Readout only |
| Stroke in the reference view | Nothing moves |
| Linked partner | The partner is rewritten mirrored |

**Grid pop-up** "Grid - <Face>" (per panel, in memory only)
- Controls: Grid on; Axis Horizontal|Vertical; Grids 1..64; Gap px 0..256; Confirm/Cancel.
- Defaults: off, 4 grids and 2 px on each axis.
- cell = (size − (n−1)·gap)/n.
  - If cell ≤ 0, Confirm is refused with "Does not fit: N grids with Mpx gaps need at least Kpx on a Wpx face".
  - Otherwise the status reads e.g. "Cell: 4.5px, 3 lines on this axis".
- Edits preview live; closing without Confirm reverts.
- Lines: editor (255,255,255,180), preview (240,240,240).

**Per-panel symmetry and flip**
- SX/SY are seeded from the document's symmetry and applied around the face centre. The document's symmetry is restored on exit.
- FH/FV flip the face rect on Base, Texture and Depth in one transaction, "Flip Easymetric Face Horizontally/Vertically". A cel smaller than the face is first grown to the sprite size.

**Anim link** (per panel, default linked)
- Linked panels follow the active frame; an unlinked panel pins its own frame; re-linking syncs it.
- Playback stops before a focus switch, New object, Delete object and Apply Model Size.

**Fields pane (Six Surfaces)**

| Section | Controls (range, default) |
|---|---|
| Object | combo; New object...; Delete object (disabled on Object 1); "In front:" Auto/Rank 0..9; Show others |
| Camera | Y-Axis Rot −180..180 (45); Cam Angle −75..75 (30); Tag/Angle combo; Save Tag |
| Pivot | X/Y/Z % 0..100 (50); buttons Center (50,50,50) and Base (50,100,50) |
| Render | Style combo; Maps Diffuse (on) / Normal / Depth; Shades checkbox (pref `shades_enabled`, false) + count 2..8 (pref `shades`, 3) + Apply; Stroke Outline (on); Cutouts (on); Show cut voxels (pref `show_cutouts`, false) |
| Model Size | W/H/D 1..256 + Apply; Easy Start; Start from block... |
| Auto-align | checkbox (pref `auto_align`, true); Max px 0..16 (pref `auto_align_limit`, 4) |
| Depth & Layers | Generate Depth from Base; Use Face Depth Layer (on); Live Sync; Setup 2-Layer Smart Objects; Convert to Groups |
| Preview | Zoom −/+/100% (0.25×–8×); BG colour; BG Alpha 0..255 |
| Pinned footer | Source combo (Six Surfaces / Imported Model); Render; Export .OBJ...; Exit Studio |

- **Camera presets** (yaw/pitch): Fast Rotation 45/30, Iso 2:1 45/30, Front 0/0, Back 180/0, Right −90/0, Left 90/0, Top 45/60, Bottom 45/−60, Dimetric 30/26, Trimetric 60/35.
- **Tags in the camera combo:**
  - Sprite tags are listed after the presets. A tag's angle comes from user data `easymetric:yaw=N,pitch=M` or from the name pattern `Yaw<N>_Cam<M>`.
  - Selecting a tag jumps to its first frame.
  - Save Tag creates `Yaw{y}_Cam{p}` on the current frame, with that user data, in one transaction.
- **Apply Model Size:**
  - An unchanged size is a no-op.
  - Otherwise an alert offers Stretch drawings / Keep pixels / Cancel and names "all N objects"; Enter applies.
  - Typing does not clamp mid-entry, and Enter does not start playback.
- **Start from block dialog:** block and cell per axis. Defaults: block = 1/3 of the cell; cell = the model size. Cells grow to fit the block.
- **New object dialog:** Name; "Start with a block (flat depth)" (block dimensions hidden until checked); W/H/D; Place. Shows a multi-frame tip, because the block is placed on the current frame only.
- **Removed controls that must stay removed** (tests assert this): Sym X/Y/Center Sym, Lock Borders, Link Dims, the Ghost hints checkbox, the Pop out Column button, the per-face Size row, and the At X/Y/Z + Move row.
- **Not yet committed in aseprite2** (`panel_widgets.*`):
  - collapsible sections, persisted in pref `easymetric.collapsed_sections` with keys "six.<key>";
  - sliders that accept typed values;
  - plain wheel scrolls the pane, Ctrl+wheel steps a slider;
  - Esc reverts; double-click resets to default.

**Model Studio (GLB)**

Settings (defaults and ranges):
- **Model:** orientation 0; heading 0; modelScale 1 (0.01..100); basePivot false.
- **Camera:** yaw 45; pitch 30 (|pitch| ≤ 75); target; framing 1.
- **Output:** width and height 64 (each 8..512).
- **Lighting:** ambient 0.35 (0..2); shadowStrength 1 (0..1); groundShadow true; shadesEnabled false; shades 3 (2..8).
- **Outline:** outlineEnabled false; width 1 (1..8); colour #000000FF; outlineSeparateLayer false.
- **Timing:** clip −1 (rest pose); start 0; end 1000 ms; speed 1 (0.25..4); fps 12 (1..60).
- **Export:** exportFrames 0 (auto, otherwise 1..256); loop true; turntable false; fitSequenceOnBake true.
- **Lights** (at most 4): enabled; directional or point; linear colour 1,1,1; intensity 0.8 (0..8); point lights have position 1,1,1 and range 3 (0..1000]; directional lights have azimuth 35 and elevation 50.
- **Motion keys:** position, rotation and scale tracks; ≤ 256 keys per track; strictly increasing times; scale components 0.01..100.

**GLB validation**
- File ≤ 32 MiB, GLB v2 magic, one self-contained binary buffer.
- Rejected: external buffers or images, Draco, non-triangle primitives.
- Allowed required extensions: KHR_texture_transform and KHR_materials_unlit only.
- Model limits: 1..8192 nodes; ≤ 500,000 triangles; ≤ 1.5M vertices; ≤ 16384 joints.
- Textures: PNG or JPEG only, ≤ 4096 px per side, ≤ 128 MiB decoded in total.
- Sparse accessors are supported.
- Warnings, not errors: morph targets ignored; first 4 skin weights only; blend materials use a 50% alpha cutoff; unsupported channels ignored.
- Animation: keyframe times ≥ 0, increasing, ≤ 600 s; interpolation step, linear or cubic spline; skinning supported.

**Sampling**
- duration = round((end−start)/speed).
- n = exportFrames, or ceil(total·fps/1000) when exportFrames is 0.
- Sample times are i·total/n. With explicit frames and loop off, the last sample lands exactly on the end.
- Caps: n ≤ 256 and n·w·h·4 ≤ 128 MiB.
- The model is normalised by its bounds centre and extent; basePivot puts the pivot at the bottom. Turntable adds a 360° Y rotation over the duration.

**Projection and fit**
- Orthographic; scale = min(w,h)/framing.
- Fit Model: target = bounds centre, framing = diagonal × 1.12, measured on the rest pose.
- Fit Sequence: the same over all samples, with at least 32 dense samples.
- `fitIfClipped` refits only if a vertex projects off the frame.

**Rendering**
- Triangle rasteriser with backface culling (except double-sided materials) and an alpha-mask cutoff; sRGB↔linear conversion.
- Illumination = ambient + Σ colour·intensity·attenuation·ndotl·shadow. Point light attenuation = (1−d/range)².
- Shadows: one BVH any-hit ray per light, scaled by shadowStrength. Masked texels cast shadows only through opaque texels.
- Ground catcher at the model's minimum Y, drawn only when the camera looks down (front.y > 1e-3).
- Shades: light luminance is quantised into N perceptual steps, keeping the light's tint. Unlit materials are skipped.
- Outline: a ring of radius r on non-hit pixels next to the model silhouette (the ground shadow is not outlined). Output is three images: model, outline and combined.

**Model Studio UI**
- Top: Source combo; Exit Studio; Import 3D Model... (.glb only, a cancellable job); asset label; Import Report.
- Config section: Save, Load, Copy, Paste.
- **Model tab:**
  - Rotation XYZ −360..360, Scale, Base Pivot, Apply Model Setup.
  - Front/Right/Back/Left set yaw = heading + k·90 and pitch 0.
  - "Set Current View as Front" stores the heading; the Yaw shown is relative to it.
  - Framing + Apply, Fit Model, Fit Sequence, zoom −/+/Reset.
- **Lighting tab:**
  - Lights combo; Add Point (at target + (0.25,0.25,0.5)); Add Directional; Remove.
  - Ambient & Shadows; Shades checkbox + count + Apply.
  - Per light: Enabled, Intensity, R/G/B 0..255 (sRGB), position/range or azimuth −360..360 / elevation −90..90, Apply Light.
- **Animation tab:**
  - Clip combo (Rest Pose + clips). Changing the clip resets start/end and turns turntable off.
  - From/To ms, Speed, FPS, Loop Preview, Apply Timing.
  - Toggle Turntable sets clip −1, 0..1000 ms and speed 1.
  - Play/Pause and a Time slider. Label: "{t} / {total} ms · {n} output frames".
  - Motion keys: Track, key combo, Key Value XYZ.
    - Set Key at Playhead replaces a key at the same time.
    - Move Key Here errors "A key already exists at the playhead." when one is already there.
    - Delete Key.
- **Output:**
  - size presets 16/32/64/128/256 or Custom; Frames (0 = Auto); Fit Full Animation (No Clipping);
  - Outline checkbox, colour, Width, Apply;
  - outline mode: Combine with Model Render, or Put Outline on New Layer;
  - destination: New RGB Sprite, or Add to Active Sprite.
- Footer: Render Pose, Bake Sequence.
- Sidebar grip 240..640 px, pref `easymetric.model_sidebar_width` (300).
- **Preview interaction:**
  - Left drag orbits, or drags the selected point light's marker (hit radius 10 px; markers drawn in 255,219,112).
  - Right or middle drag pans; wheel zooms by 1.25^(−delta), 0.125..16; double-click resets.

**Undo and baking**
- Every settings edit is one transaction, "Edit Easymetric Model Setup".
- Import is one transaction, "Import GLB Model", covering asset and scene.
- On undo or redo the studio re-syncs from the sprite version. An invalid saved model resets the studio and shows the error.
- Bake:
  - Add to Active Sprite requires an RGB sprite of the output size: "The active sprite must be RGB and match the output size.". Total frames must stay ≤ 65535.
  - A new sprite is RGB w×h, named `<glb>.aseprite`, with the project copied in.
  - Start frame: 0 for a new sprite, the end for an appended sequence, or the current frame for an appended pose.
  - Layers: "Model Render", plus "Model Outline" when the outline is on its own layer.
  - A sequence sets frame durations and adds a tag "Turntable", the clip name, or "Model Motion". A taken name gets a " 2", " 3"… suffix.
  - All of this is one transaction. Status: "Rendered {} frame(s)."

## 1.2 Behaviour and branches (test matrix)

- **Setup:**
  - A single-layer sprite is renamed and keeps its pixels, with no extra layers.
  - No slices: fall back to w/3 × h/2 and create the slices (TC 4.6).
  - Every legacy spelling (BOTTOM, Bottom, _Group) migrates, and the old layers are removed.
  - Unequal face sizes give an exact column-max × row-max grid with no gaps.
  - Canvas resize behaves differently with objects (restored) and without (faces rescaled).
- **Carving:**
  - No pair gives a cube; one pair gives a 3-voxel slab.
  - Linked vs unlinked column with an asymmetric hole: the linked hole stays hollow, with no phantom mirror voxels; an unlinked column takes the union.
  - Base-first suppresses the opposite face.
  - Empty Texture gives a Base-only silhouette; Texture outside Base is clipped.
  - The symmetric fallback is mirrored.
  - Depth values: 128 flat; 255 grows outward and pads; 0 reaches the centre; transparent is a hole; no depth is flat.
  - Double black on both opposite faces pinches at the centre (open question).
  - Grid cap 128 (a 256-wide model is downsampled), minimum 8.
  - Rotating the camera must not rebuild volumes (cache hit).
- **Renderer:**
  - yaw 0 Front is not mirrored.
  - Cutout counts with Cutouts on and off, and the magenta tint.
  - Shades 0 vs 2..8: the hash differs and there are ≤ N levels, while the Normal and Depth maps are unchanged.
  - Multi-object ties within 0.5 px resolve by rank, then volume, then creation order.
  - Background alpha never reaches the bake.
- **Objects:**
  - Deleting the root errors.
  - Delete fallbacks: the first non-root object falls back to Object 1, a later one to the previous object; undoing a focused object's creation falls back too.
  - The newObject block lands on its 0-based frame.
  - Each place option relative to an empty reference.
  - Keep with odd vs even sizes: the odd pixel stays on the same model side in every view (Back at view columns 21–42, Front at 20–41).
  - Stretch turns a slab into a cube.
  - Migration keeps each footprint within 5%, and one undo reverts it.
- **Depth tools:**
  - One drag changes each pixel by exactly one step, and one undo reverts it.
  - Lowering past black removes Base.
  - A transparent FG pencil makes a hole.
  - Fill does not leak past the face edge or Base.
  - The first stroke creates a depth layer below Base, visible.
- **Auto-align:** every row of the table, plus toggle off. Its undo step is separate from the stroke's.
- **Grid:** a non-fitting configuration is refused; closing without Confirm reverts; fractional cells such as "4.5px".
- **Panels:**
  - The first click draws in that panel only.
  - The column link mirrors the lower face, and painting the upper face updates it.
  - Flipping a small cel grows it first.
  - The hidden-Base tip appears once per hide.
  - Zoom is kept while moving a selection.
- **Playback:** one driver panel; object switch and new object stop playback; an unlinked panel keeps its frame.
- **Exit:** exit twice (idempotent); exit while popped out; symmetry and mask are restored.
- **Model Studio:**
  - Every GLB rejection path: external URI, truncated, Draco, oversize, non-triangle, unsupported required extension.
  - Sparse accessors use their own stride.
  - Sample count edges, including the 256 and 128 MiB caps.
  - Shadows: no terminator acne; small and flipped meshes still cast; ground only when looking down; strength 0 removes them.
  - The outline follows the silhouette and the animation, not the ground shadow.
  - Baking to a wrong-size or non-RGB active sprite errors.
  - Tag names are made unique.
  - Each edit is one undo step.
  - Persistence survives save/reopen, duplicate and undo.
- **Known quirks:**
  - A normal-panel drag is two undo steps (upstream).
  - The four-requirements suite crashes at exit on Linux after passing.
  - `auto_align_test` is flaky.
  - PR #29 left a Move gap.

## 1.3 Data and persistence

| What | Where | Form |
|---|---|---|
| Face rects | Slices TOP..LEFT, or `<key>:FACE` for objects | Key bounds at frame 0; user-data colour = face colour |
| Sheets | Layers Surface_Base, Surface_Texture, Surface_DEPTH (inside `Object: <name>` groups for objects) | RGBA cels, any frames |
| Root metadata | Sprite user-data property `easymetric_root` | "rank=N;hidden=0\|1" |
| Object metadata | Group property `easymetric` | "key=..;o=x,y,z;rank=N;order=N" |
| Camera tags | Tag user data + name | "easymetric:yaw=N,pitch=M", `Yaw{y}_Cam{p}` |
| Bakes | Layers Iso_Diffuse, Iso_Normal, Iso_Depth | Replaced on each bake |
| GLB asset | Sprite properties group `aseprite2.easymetric.model`, key `asset` | Map {version 1, id (UUID), name, size, glb: vector of base64 strings in 36 KiB chunks} |
| Model scene | Same group, key `scene` | JSON string ≤ 60000 chars, version 1; legacy fields optional |
| Configs | `<userdir>/easymetric/configs/*.json` or clipboard | Pretty JSON ≤ 64 KiB: `{version, model{orientation, heading, modelScale, basePivot}, camera{yaw, pitch, target, framing}, lighting{ambient, shadowStrength, groundShadow, shadesEnabled, shades, lights[]}, output{width, height, fps, exportFrames, fitSequenceOnBake, outlineEnabled, outlineWidth, outlineColor, outlineSeparateLayer}}`. Partial sections and a flat form are accepted. Applying keeps the clip, start/end and keys |

- Preferences, section `easymetric`, shared across sprites: `shades_enabled` (false), `shades` (3), `show_cutouts` (false), `auto_align` (true), `auto_align_limit` (4), `model_sidebar_width` (300), and `collapsed_sections` (uncommitted).
- In memory only: ghost on/off, per-panel grid, SX/SY, anim link, column link, preview zoom, floating state.
- Files written: the OBJ set (`.obj`, `.mtl`, `.png`) and the error log `%TEMP%\aseprite-easymetric-errors.log`.
- No new ASE chunk. Everything uses slices and user-data property maps, including nested maps and string vectors. This needs a full ASE round trip of properties.

## 1.4 Existing tests

- **`src/app/easymetric/model_tests.cpp`** (gtest, 19 tests):
  - PixelsRespondToDensityLightingAndSkinning
  - SamplesExcludeTheEndAndRetainDuration
  - SparseOverridesUseTheirOwnStride
  - RejectsExternalAndTruncatedAssets
  - EmbeddedModelSurvivesAsepriteSaveAndUndo
  - SelfShadowingRespondsToLightingAndShadowStrength
  - GroundShadowCastsBelowModelAndRespondsToStrengthAndLight
  - ShadowSettingsValidateAndDecodeLegacyProjects
  - MaskedTexturesCastShadowsOnlyThroughOpaqueTexels
  - SmoothConvexMeshHasNoShadowTerminatorAcne
  - SmallScaleAndFlippedMeshesCastShadows
  - ExportFramesResamplesFullAnimationAndPersistsSettings
  - FitIfClippedPreventsSpatialAnimationClipping
  - ConfigFileEncodesAndAppliesScaleAndLightingAcrossModels
  - ShadesQuantizeLightingAndPreserveTexturedMaterials
  - OutlineFollowsModelSilhouetteNotGroundShadow
  - OutlineAndShadingFollowAnimationFrames
  - SeparateOutlineLayerBakeAndSingleStepUndo
  - ShadingAndOutlinePersistAcrossSaveReopenAndConfig
- **Headless Lua:**
  - `tests/easymetric_test.lua`: 68 cases, TC 1.1–7.6 (including 2.1.x–2.5.x, 3.1–3.5, 4.1–4.2): setup, layout, sampling, carving, render, bake.
  - `easymetric_four_requirements_test.lua`: 23 cases, TC 1.1–4.7, including TC 4.6 for slices.
  - `easymetric_adversarial_stress.lua`: 54 checks: toggle storms, focus safety, cel sync, OBJ.
  - `easymetric_objects_test.lua`: 16 cases: Stretch/Keep, block frame, migration ≤ 5%.
  - `easymetric_depth_sculpt_test.lua`: DS1–DS4.
  - `easymetric_studio_tools_test.lua`: flip F1–F8, ghost G1–G4.
  - `easymetric_texture_layer_panel_bugs.lua`: 14 cases, bugs 1–3; manual steps are in `TEXTURE_LAYER_PANEL_BUGS_MANUAL_TESTS.md`.
  - `easymetric_symmetric_fallback_test.lua`: 2 cases.
  - `easymetric_shades_test.lua`: smooth vs 2/3 shades, hash differs, ≤ N levels.
  - `easymetric_golden.lua` + `easymetric_golden.txt` + `check_golden.py --update`: cross, block and sculpt bake hashes at yaw 45/0/180 plus face UVs.
  - `test_asymmetric_carving.lua`: a pure-Lua replica of the carving: linked holes stay hollow, no phantom voxels, unlinked columns union.
  - Runner `run_easymetric_tests.ps1`; CI `.github/workflows/easymetric-linux.yml`.
- **UI (Python, through the test server; see group 4):**

| Suite | Checks | Covers |
|---|---|---|
| `auto_align_test.py` | 25 (flaky) | Shift, readouts, undo, linked, toggle |
| `block_layout_test.py` | 12 | Even/odd centring, flat depth, no ghosts, undo |
| `delete_object_test.py` | 8 | Confirm, fallbacks, undo, script |
| `depth_tools_test.py` | T0–T11 | Group visibility, steps, one undo, pencil FG/BG, fill bounds |
| `fields_test.py` | 26 | Removed/kept controls, typing, Stretch/Keep/Cancel, Easy Start |
| `first_click_test.py` | 6 | First stroke draws in that panel only |
| `ghost_test.py` | G1–G9 | Default on, header toggle, removed rows |
| `objects_test.py` | 21 | Focus, bands, faded others, links per object, dialog |
| `preview_test.py` | 2 | previewRect, red model |
| `viewport_test.py` | 6 | Zoom kept while moving, Ctrl+= / Ctrl+- |
| `studio_selftest.py` | T1–T9 | Tree, UV tiling, header buttons, drag/undo, grid pop-up, splitter |
| `playback_test.py` | 6 | One driver, stops on switch or new object |
| `six_surface_shades_test.py` | 8 | Defaults, Enter applies, retained on reopen, bake |
| `panel_ux_test.py` (untracked) | 22 | Sections, slider wheel/typing/Esc/reset, collapse persists, pop-out |

  `perf_probe.py` is a timing probe (`--size N`).
- Porting advice: port the headless cases as Rust integration tests over a `Session`, drive the UI tests through the state JSON, and **regenerate the goldens** rather than reusing the old hashes.

## 1.5 Dependencies

- **C++ now:** vendored cgltf.h (MIT), libpng and libjpeg, json11, and the base64/UUID helpers from the Aseprite base library.
- **Rust candidates:**

| Need | Crate | Licence |
|---|---|---|
| GLB parsing | `gltf` (features KHR_texture_transform and KHR_materials_unlit; add custom pre-checks for the limits; verify sparse support) | MIT OR Apache-2.0 |
| PNG | `png` | MIT OR Apache-2.0 |
| JPEG | `zune-jpeg` (MIT OR Apache-2.0 OR Zlib) or `jpeg-decoder` (MIT OR Apache-2.0) | allowed |
| JSON | `serde` / `serde_json` | MIT OR Apache-2.0 |
| Base64 chunks | `base64` | MIT OR Apache-2.0 |
| Asset id | `uuid` | MIT OR Apache-2.0 |
| Vector maths | `glam` | MIT OR Apache-2.0 |
| BVH | `bvh` (MIT), or a small in-house any-hit BVH (preferred) | MIT |
| Parallel render (optional) | `rayon` | MIT OR Apache-2.0 |
| OBJ checks in tests | `tobj` | MIT |
| FNV-1a | write inline | — |

- Carving, the raymarcher, the rasteriser, flood fill and nearest-neighbour scaling are small; write them in-house.

## 1.6 Where it lands

| Part | Crate | Needs |
|---|---|---|
| Face table, layout maths, sampling, carving, raymarcher, maps, shades, outline, OBJ writer | new **`pixelee-model3d`** (pure; RGBA buffers + rects in; deterministic) | — |
| GLB loader and validation, rasteriser, lights, BVH, sampling, fit, scene and config JSON | `pixelee-model3d::glb` (or a separate `pixelee-glb`) | Keep it independent of Six Surfaces |
| Layer/slice setup and migration, objects, Keep/Stretch, unify, depth edits, face flip, align shifts, Iso bake, Model bake | **pixelee-editor** commands | Session API: named transactions grouping many edits; multi-frame cels; growing a cel to the sprite size; a version counter for re-sync on undo |
| Depth tools and `depth` ink, stroke dedup | pixelee-editor tool loop | A per-stroke touched-pixel set; a right-button mode; a toolbar group that can be shown or hidden at runtime |
| Headless actions, state JSON (Easymetric sections) | pixelee-scripting (Boa) and editor | State provider plugs into group 4's generic JSON |
| Studio shell, panels, headers, splitters, pop-out, Fields, Model Studio UI | **pixelee-ui** (egui multi-viewport for pop-out) | Several editors on one document, each with its own clip, frame, zoom and symmetry; a mask set without undo; prefs; clipboard text; a cancellable job runner |
| GLB/OBJ file IO | pixelee-codecs, or a model3d `io` feature | — |

- Migration prerequisites:
  - stable layer IDs and group layers (find a layer by name inside a group; create and restack layers);
  - slices with keys and a colour;
  - user-data properties (including maps and string vectors) on sprite, layer, group and tag, with an ASE round trip;
  - creating a new RGB sprite with frame durations and tags.

## 1.7 Size and tasks

**Approximate split of `cmd_easymetric.cpp`:**

| Sub-area | Lines |
|---|---|
| Data, layout, setup and migration | ~1800 |
| Carving and depth | ~1100 |
| Renderer and maps | ~1500 |
| Bake and OBJ | ~600 |
| Objects, resize and unify | ~1400 |
| Ghost and auto-align | ~700 |
| Depth tools | ~600 |
| Studio shell | ~1500 |
| Headers (grid, sym, flip, anim link) | ~900 |
| Fields | ~1000 |
| Headless actions and state JSON | ~800 |

**Tasks:**

| ID | Task | Days | Depends on |
|---|---|---|---|
| E1 | Face table, axes, exact layout maths, name matching | 1 | — |
| E2 | Sampling: composite, Base clip, symmetric fallback, depth decode | 1.5 | E1 |
| E3 | Carving: pairs, Base-first, links, depth sculpt, padding, cache | 2.5 | E2 |
| E4 | Raymarcher: camera, pivot, lighting, styles 0–5, Normal/Depth maps | 3 | E3 |
| E5 | Cutouts, magenta, outline, shades, grid lines, multi-object depth and priority | 2 | E4 |
| E6 | Setup, Easy variants, single-layer and legacy migration (editor) | 2.5 | E1, user-data props, slices, session API |
| E7 | Iso bake and OBJ/MTL/PNG export, with `tobj` tests | 1.5 | E5, E6 |
| E8 | Objects: groups, metadata, bands, priority, delete fallback | 2.5 | E6 |
| E9 | Keep/Stretch, linkDims, blockLayout, unify migration | 2.5 | E8 |
| E10 | Depth tools, depth ink, generate from Base, restack | 2.5 | E6, editor tool loop |
| E11 | Ghost hints and auto-align (mirrored partner) | 2 | E6, E8 |
| E12 | Headless actions, state JSON, Boa bindings, port headless Lua suites and goldens | 3 | E7, E9, E10, E11, T1 |
| E13 | Studio shell: 4×2 multi-editor layout, splitters, clip/cover, wheel rules, exit cleanup | 3 | pixelee-ui, multi-editor support |
| E14 | Panel headers: column link and cel sync, grid pop-up, SX/SY, FH/FV, anim link and playback | 3 | E13 |
| E15 | Fields pane, preview widget, pop-out, prefs, sections, throttling | 3 | E13, E5 |
| E16 | UI test port (state-JSON driven) | 2 | E14, E15, T3 |
| M1 | GLB load and validation, textures, sparse, skins, animation sampling | 3 | — |
| M2 | Rasteriser, sRGB, lights, BVH shadows, ground catcher | 3 | M1 |
| M3 | Shades, outline, fit/fitIfClipped, turntable, motion keys, sample counts | 2 | M2 |
| M4 | Project persistence (asset chunks, scene JSON), configs, undo re-sync | 2 | M1, user-data props |
| M5 | Model Studio UI: tabs, light markers, playback, keys | 3 | M3, M4, E13 |
| M6 | Bake to new or active sprite, tags, outline layer; port the 19 gtests | 2 | M3, M4 |

---

# Group 2: Smart Objects (with RotSprite changes and tag states)

Commits: c3f1f62bb (initial), 43453167e (RotSprite speed and precision; undo for UI rotate, flip and properties), 76f03d222 (tag states), 999e780e6 (source reload and cleared-cel persistence), and the smart-object parts of 4e88f53cf.

## 2.1 Feature list

**Layer type**
- A **Smart Object layer** is a non-destructive image layer. Its pixels are a cached render of an **external linked `.aseprite` file**, placed through a 2D transform.
  - Layer flag `SmartObject = 0x80`; object type 17; `isImage` is true.
  - **There is no embedded-source mode.**
  - Source documents load off-screen into a global cache shared by every layer and every host document.
- **Transform** fields and defaults:
  - `position` (x,y), double: (0,0), or centred on place;
  - `scale` (x,y), double: (1,1); negative values fold into a flip;
  - `angle` in degrees: 0;
  - `flipH`, `flipV`: false;
  - `pivot`, normalised 0..1 in source space: (0.5,0.5).
  - Every value is snapped by `snap_affine` (eps 1e-9) to 0 or to the nearest integer.
- **Per-frame overrides:** an optional (x, y, sx, sy, angle, flipH, flipV) per host frame. There is no per-frame pivot.
- **Timeline mapping** (host frame to source frame):
  - `Loop` (default): modulo, with a negative-safe wrap;
  - `Hold`: clamp to 0..M−1;
  - `Fixed`: always source frame 0.
- **Tag states** (`animation_states`):
  - Legacy cue `N=Tag`, N being the 1-based host frame.
  - Range cue `A-BL=Tag` (loop within the range) or `A-BH=Tag` (play once, then hold).
  - Cues are separated by `;`. Example: `1=Idle;25=Attack;41=Idle`.
- **Link status**, computed live: Linked, Outdated, Missing, Broken.

**Commands**
- **Place Linked (Smart Object)…** (File > Import, `PlaceSmartObject`). Parameters:
  - `filename`: with `ui=true` and no filename, an Open dialog for `.ase`/`.aseprite` opens in the host's folder;
  - `name`: default is the file title;
  - `x`, `y`: default centred, `host_w/2 − src_w/2` and `host_h/2 − src_h/2` (integer division);
  - `ui`: default true.
- **RefreshSmartObject** (scripts and commands only):
  - `force` (false) reloads even if the file isn't newer;
  - `all` (false) covers every smart object in every open document;
  - `filename` matches the stored path string exactly.
  - Without `all`: the active layer if it is a smart object, otherwise the whole active document; with no active document, all documents.
  - Enabled only if some document contains a smart object.
- **ConvertLayer** (Layer > Convert To and the layer context menu). New strings: "Convert to Smart Object", "Convert to Separate Smart Objects", "Convert to Group".
  - `to="smartobject"` or `"smart_object"` (`filename=` optional).
  - `to="separatesmartobjects"` or `"separate_smart_objects"` (`folder=` optional); needs a multi-layer range.
  - `to="group"`: unpacks a smart object, or groups 2 or more selected layers into a new layer named "Group".
- **Rotate and Flip** (cel/mask target or canvas): edit transform metadata instead of pixels on smart objects. Arbitrary angles are allowed when only smart objects are targeted.
- **Layer Properties** smart-object section, shown only for a smart object:
  - `Transform frame` (1-based);
  - `Angle`; `Scale` X × Y, where |s| < 0.01 is ignored;
  - `Flip H` and `Flip V`; `Reset Transform`;
  - `Animation states` entry with `Apply states` and `New animation state...`, plus a help label.
- **New animation state dialog:** first host frame (default 1), last host frame (default the frame count), source-tag combo, `Loop within range` (default checked: checked writes L, unchecked H), `Save state`.
- **Canvas handles** (Move tool only):
  - the cel bounds act as the Move handle;
  - a Rotate handle, 9·guiscale square, centred 2·size above the top centre;
  - a Scale handle at the bottom-right corner;
  - live preview while dragging (see group 3, F5).
- **Lockout:** every pixel write on the layer is refused. Status tip: `Layer "{}" is a smart object and direct pixel editing is disabled`.
- **No preferences.** Fixed constants: poll interval 1000 ms; drag throttle 5 ms; RotSprite refine timer 50 ms; drag scale-ratio clamp 0.05–16; absolute scale clamp 0.01–64.

**Lua API (Layer)**
- Read-only:
  - `isSmartObject`;
  - `linkStatus` (nil on a normal layer);
  - `isDiskFileNewer`;
  - `linkedFrameCount` (0 on a normal layer);
  - `transform` (table with x, y, scaleX, scaleY, angle, flipH, flipV, pivotX, pivotY).
- Read/write:
  - `scale` and `pivot` accept `{x=,y=}`, `{a,b}` or numbers, and return both x/y and [1]/[2];
  - `angle`, `flipH`, `flipV`;
  - `smartObjectFilepath` (alias `sourcePath`);
  - `smartObjectLastModified`;
  - `smartObjectTimelineMapping` (lowercase; nil is an error);
  - `timelineMapping` (Capitalised; nil or invalid becomes Loop);
  - `smartObjectAnimationStates`.
- Methods:
  - `setTransform` in two forms: `(sx, sy, angle, flipH, flipV, [pivot])` when argument 5 or 6 is a boolean, otherwise `(x, y, sx, sy, angle, flipH, flipV, [px, py] | [pivotTable])`. A nil argument keeps the current value.
  - `resetTransform()`, `translate(dx,dy)`.
  - `renderCel(hostFrame, [linkedFrame])` returns a bool; `renderAllCels()`.
  - `syncTimeline([mode])` returns the cel count.
  - `mapTimelineFrame(f)`, 1-based in and out.
  - `refreshSmartObject([force])` returns `true`, or `false` plus a message.

## 2.2 Behaviour and branches

**Place**
- The canonical path is tried first, then the raw string. If neither exists: `PlaceSmartObject: File not found: …`, and nothing changes.
- Self-placement is refused: `…Cannot place document into itself`.
- A 0-byte or corrupt file gives `…Failed to load file: …`, and no layer is added.
- The cache is reused when disk mtime ≤ the cached timestamp; otherwise the file is reloaded. Stale-cache regression test: `challenger_m4_stale_cache_defect.lua`.
- The layer goes above the active layer in the same parent, with cels for every host frame. One undo step. The host is registered with the watcher, and the new layer becomes active.

**Rendering one cel (host frame f)**
1. Map f to a source frame, through the timeline mapping or the tag state.
2. Composite the whole source canvas for that frame: new blend, no background, transparent margins kept. If no renderer hook is installed, a simple opacity and blend fallback is used.
3. Colour mode: if the formats differ **or the host is indexed**, convert to the host format. No dither; the host's colour map; the source palette and background flag.
4. Apply the transform, by branch:
   - **Identity** (scale within ±1e-9 of 1, zero angle, no flips): exact copy at floor(pos).
   - **Effective flip** = flip XOR (scale < 0). It is applied to the source first, and |scale| is used afterwards.
   - **Flips only:** at floor(pos).
   - **Scale only:** nearest-neighbour to `max(1, round(W·|sx|)) × max(1, round(H·|sy|))`, anchored top-left; the pivot is ignored.
   - **Right angles:**
     - Zero means |angle| mod 360 < 1e-9, or within 0.001° of a multiple of 90 that rounds to 0. Other angles within 0.001° of a multiple of 90 count as 90/180/270, and −90 maps to 270.
     - Nearest-neighbour scale, then an exact rotation; 90/270 swap width and height.
     - Position = floor(pos + corner-bounds offset around the pivot).
   - **Arbitrary angle:**
     - Corners = (corner − pivot·size)·|scale|, rotated, + pivot·size, snapped. The destination is the integer hull.
     - Pixels come from RotSprite, or from a nearest-neighbour parallelogram in `fastMode` (during a drag).
     - **If RotSprite runs out of memory, the parallelogram is used.**
5. Write into the frame's cel. If the cel data is shared and either tag states or per-frame overrides exist, or the cel is linked, detach it first (copy-on-write).

- `calcTransformedCelPosition` and `calcTransformedCelBounds` must equal the rendered result on every branch.
- An empty source returns false. Zero scale gives at least a 1×1 image without crashing.

**Timeline sync**
- **Without tag states or overrides:**
  - Canonical cels are k = 0..C−1, where C = 1 for Fixed, otherwise min(source frames, host frames). Each is unlinked and rendered.
  - Every other frame is a linked cel pointing to the canonical cel of its mapped frame (clamped to C−1).
  - Duplicate and out-of-range cels are pruned, so there is at most one cel per frame.
- **With tag states or overrides:** no linking; each frame is rendered on its own.
- **Cleared-cel non-resurrection:**
  - `had_cels` persists once any cel has existed. After that, sync runs only when the layer has no cels and `had_cels` is false.
  - Transform changes, mapping changes, `renderAllCels`, reload, `setUserData`, and save then reopen never recreate a deleted cel.
  - `ClearCel` on a smart object is allowed and leaves holes.

**Frames**
- `NewFrame` doesn't copy smart-object cels, in any content mode. The frame shift resyncs instead, so the new frame shows its mapped source frame. Neighbouring raster layers still copy normally.
- `copyFrame` skips smart objects. `copyCel` to or from a smart object does nothing, except that it extends the frame count when the destination lies beyond the end.
- `moveFrameLayer` moves smart-object cels like image cels.
- `RemoveFrame` skips smart-object cels. The layer's own shift removes the deleted range, shifts later cels left, then resyncs canonical frames 0..min(M,N)−1 unless the mapping is Fixed.
- **Undo safety:** during undo or redo, removed cels are detached but not freed, because the history owns them. This fixed heap corruption on NewFrame→undo→redo.
- Removing a cel removes that exact object, even when duplicates exist for the same frame.

**Transform editing and undo**
- Layer Properties, canvas drag, and Rotate/Flip with a range or on a multi-frame sprite write **per-frame overrides** into `smart_object_frame_transforms`.
  - Each is one transaction setting the layer's user data.
  - Undo restores the old user data and re-renders only the frames that changed. Layer-wide or tag-state changes re-render everything.
- On a single-frame sprite with no range, Rotate/Flip change the layer-wide angle or flip, plus the frame-0 override if one exists.
- **Rotate:** new angle = snap(wrap(angle + Δ)); ±360 and 0 wrap to 0.
- **Flip:** toggles the flag and negates a non-zero angle (180 becomes −180).
- **Canvas rotate or flip:**
  - applies to every smart object, recursing into groups, **including locked ones**;
  - mirrors or rotates the transformed bounds within the canvas, then solves for the new position;
  - covers the layer-wide transform and every override.
- Normal cels still require ±90 or 180. Any other angle with normal cels or a whole-sprite target gives `Invalid angle %d specified to rotate the image`, and the command aborts.
- A visible marquee still needs the UI for Rotate and Flip. With no visible mask, they now work headless.
- Targets must be visible and editable through the whole hierarchy and belong to the same sprite. Frames without a cel are skipped.
- **Layer Properties:**
  - applies only the dirty fields, to every editable smart object in the range (groups expanded) and every selected frame;
  - **Reset** sets scale 1, angle 0 and flips off for each targeted frame, and keeps the position;
  - Enter or Esc commits;
  - the dialog follows the live range and tolerates targeted layers being deleted while it is open;
  - undo labels: "Set Smart Object Animation States", "Reset Smart Object Transform".
- **Canvas drag:**
  - **Move** adds the pointer delta.
  - **Rotate** adds the difference of atan2 angles around the pivot, where pivot = pos + srcSize·pivot.
  - **Scale** is uniform: the distance ratio from the pivot, clamped 0.05–16; each |s| is clamped 0.01–64 and keeps its sign.
  - The preview uses fast mode, then a RotSprite refine after 50 ms. Move doesn't render; it only computes the position.
  - **Esc** leaves no undo entry and no override. A zero-delta drag commits nothing.
  - The commit is "Transform Smart Object Frame".
  - With a range, Rotate and Scale apply to every selected smart-object frame, and Move is handed to the multi-cel move (group 3).
  - The wheel cannot change frame, layer or tool during a drag.
- **Missing source:**
  - a pure translation still shifts the cel position (copy-on-write if shared);
  - Rotate and Scale are skipped, so the stored transform and the pixels stay consistent.
- **Lua setters** for transform, mapping and path change the layer directly, with **no transaction**. Only `smartObjectAnimationStates` is undoable.
- `cmd::SetSmartObjectTransform` was added in 43453167e but is **dead code at HEAD**; user data is set instead.

**Lockout**
- No pixel edits on the layer. This blocks:
  - drawing tools (status tip), and `app.useTool` with a paint ink: `cannot draw on a smart object layer`;
  - Fill, Stroke and every filter;
  - Clear, Cut and Paste (paste needs a plain image layer), with or without a selection;
  - moving pixels.
- **Lua errors:**
  - Pixel writes: `cannot modify pixels on a smart object layer`. Covers drawPixel, clear, drawImage, drawSprite, putImage, resize, flip, setting bytes, `pixels()` writes and image-iterator writes (the iterator becomes read-only).
  - `cel.image =`: `cannot modify cel image on a smart object layer`.
  - `cel.frame =`: `cannot move cel on a smart object layer`. Cel position is allowed.
  - `sprite:newCel`: `cannot create new cel on a smart object layer`.
  - `sprite:deleteCel`: `cannot delete cel on a smart object layer`.
  - `sprite:flatten()`: `cannot flatten a sprite containing smart object layers without explicit rasterization`.
- **Allowed:** reads, clone, shrinkBounds, eyedropper, marquee, the Move tool and handles, and ClearCel.
- **FlattenLayers is disabled** when a smart object is involved:
  - visibleOnly: any visible smart object;
  - range: any smart object selected, or inside a selected group;
  - otherwise: any smart object anywhere.
  - The flatten step itself returns silently if one is present.
  - Tested: visibleOnly with a *hidden* smart object flattens the others and keeps it.
- **Merge Down** is disabled, and silently does nothing, if either layer is a smart object, a reference layer or a tilemap.
- **Background From Layer** and ConvertLayer to Background, Layer or Tilemap are disabled on a smart object or reference layer.
- **There is no rasterize command.** The only exit is Convert To > Group.

**Convert to Smart Object**
- The new source document copies the host's spec, palettes, tilesets, frame count, durations and sprite user data. **Tags are not copied.**
- Selected layers are cloned with their cels and links, flags, user data, blend mode and opacity. A second Background flag is dropped.
- The file is saved **before** the transaction, so undo doesn't delete it. A save failure gives `Failed to save smart object: …`, and nothing changes.
- The layer goes above the top selected layer at (0,0); the originals are removed. One undo step.
- Name: the layer's name for one layer, otherwise the file title.
- Default file:
  - `<sanitized name>.aseprite`, or `SmartObject.aseprite` for several layers, in the host's folder, through a Save dialog;
  - headless: `<temp>/<name|smart_object>_<epoch ticks>.aseprite`.
  - `.aseprite` is appended if there is no extension, missing folders are created, and an existing file is overwritten.
- Enabled for a multi-layer range, or a single layer that is neither a smart object nor a reference layer. The visible/editable requirement was removed.

**Separate Smart Objects**
- One file per selected layer, in the `folder` parameter, a dialog folder, the host's folder, or temp.
- Names are sanitised: each of `/ \ : * ? " < > |` becomes `_`, and an empty name becomes `layer`.
- Collisions get `_2`, `_3`, …; existing files are **never** overwritten.
- Layers that are already smart objects are skipped.
- Each new layer goes above its original, which is removed. One undo step.

**Convert to Group (unpack)**
- Reloads the source if it isn't loaded. On failure: `Cannot convert to group: linked file could not be loaded: <path>`, and nothing changes.
- The group gets the layer's name, its flags minus SmartObject, and its user data — **including the smart_object maps**.
- The source tree is recreated: groups, and image layers with name, flags (minus SmartObject and Background), user data, blend mode, opacity and cels, keeping cel links.
- Cels are offset by round(position). **Scale, rotation and flips are discarded.** Source frames beyond the host's end are dropped.
- One undo step.

**Watcher, reload and cache**
- A 1000 ms timer runs only while a tracked document has a smart object. Documents are tracked when added, placed or converted. A check also runs when the active site changes.
- A check is skipped when:
  - any view or pane of that document is mid move-cel, move-smart-object, move-pixels or drawing;
  - the write lock can't be taken immediately;
  - the path equals the host's own path.
- A layer reloads when its status is Outdated and the reload succeeds; then the screen is redrawn.
- **Timestamps are whole seconds:** local time converted back with mktime, compared strictly (disk > stored). A change within the same second is missed without `force`.
- Path resolution order: the stored absolute path; `relative_path` joined to the host's folder; the same file name in the host's folder; the stored string as-is.
- Link status:
  - empty path: Broken;
  - not a file: Missing;
  - 0 bytes: Broken;
  - mtime unreadable: Missing;
  - stored time 0 or disk newer: Outdated;
  - otherwise: Linked.
  - **A corrupt file that isn't empty reports Linked or Outdated**; only loading reveals the problem.
- `reloadSource(force)`:
  - Fails, keeping the existing cels, when the file is missing, 0 bytes, has no mtime, isn't newer (unless forced), there's no loader, or the load throws, returns nothing or has no sprite.
  - On success:
    1. swap the cache entry atomically and alias it under the resolved path;
    2. update the source size and `last_modified`, and write the properties back;
    3. run a full sync if cels were never populated, otherwise only prune out-of-range cels, so cleared frames stay cleared;
    4. re-render every cel.
  - Not undoable. A frame-count or canvas-size change in the source re-maps the cels.
- Return messages (from `test_m4_commands_stress`): "Linked file missing on disk", "No changes detected on disk", "Layer is not a smart object".
- **Cache:** one global path→(document, timestamp) map, cleared at exit.
  - `linkedDoc()` always prefers the cache entry (fix 999e780e6).
  - Loading is lazy: a freshly opened host loads nothing until a render, transform or reload needs it.

**Tag states**
- **Validation:**
  - the grammar above, and every tag must exist in the loaded source;
  - ranges need last ≥ first and the suffix L or H;
  - a **first cue that is a legacy cue must be frame 1**;
  - each cue must start after the previous one's end (or start), so no overlaps or duplicates;
  - no empty tag names, no trailing `;`, no non-digit frames;
  - `""` means "no states";
  - when read back from disk the string is only syntax-checked, not checked against tags.
- **Active cue** for host frame h (0-based): the last cue with first−1 ≤ h that is either a legacy cue or a range with h < last. After a range ends, the previous legacy cue resumes, still counting from its own start. With no active cue, the plain mapping is used.
- A cue whose tag is missing (renamed or deleted) gives source frame 0.
- **Within an active cue:**
  - tag frames are clamped to the source; n is the length;
  - period = 2(n−1) for ping-pong, otherwise n;
  - step = h − (first−1);
  - `H`: step ≤ period−1;
  - legacy cue: Fixed gives step 0; Hold gives ≤ period−1; Loop with tag repeat > 0 gives ≤ period·repeat−1;
  - **an `L` range loops forever and ignores the tag's repeat count**;
  - phase = step mod period, reflected for ping-pong; reverse directions count from the end.
- Timing follows host frame indices, not durations.
- Saved and reopened as a string, preserved by clone, undoable.
- The dialog splits the existing string into cues keyed by start frame, replaces a cue with the same start, and rejoins. An apply failure shows the error in the dialog.

**Render preview**
- The renderer keeps a preview list keyed by (layer, frame), so several layers can preview at once.
- A smart-object preview never leaks to other frames sharing the same cel data, nor into the onion skin. Normal layers keep the old shared-data behaviour.

## 2.3 Data and persistence (.aseprite)

- **Layer chunk:** an ordinary image layer (type 0) with flag **0x80**. The flag is persistent and structural (it marks the document modified).
- **Decoder change:**
  - type 0 + flag 0x80 creates a smart-object layer with an empty path;
  - when its user-data chunk arrives, the `smart_object` properties are parsed into its fields.
  - **No encoder change:** the stock writer stores the flag and the named property maps.
- **Cels hold the baked rendered pixels** (linked where synced), so the file opens correctly even when the source is missing.
- **Properties map `"smart_object"`** (a named extension map; needs the external-files extension entry for the map name):

| Key | Type | Notes |
|---|---|---|
| `filepath` | string | |
| `relative_path` | string | Written only by the Lua setter on a saved host |
| `pos_x`, `pos_y` | double | |
| `scale_x`, `scale_y` | double | |
| `angle` | double | Degrees |
| `flip_h`, `flip_v` | bool | |
| `pivot_x`, `pivot_y` | double | |
| `timeline_mapping` | string | "Loop"/"Hold"/"Fixed"; int32 0/1/2 also accepted on read |
| `animation_states` | string | |
| `src_w`, `src_h` | int32 | |
| `last_modified` | int64 | Unix seconds; int32 accepted on read |
| `had_cels` | bool | Written only when true; kept when user data is replaced |

  Readers accept any numeric variant for doubles and ints, and any integer for bools.
- **Map `"smart_object_frame_transforms"`:**
  - key: the 0-based host frame as a decimal string;
  - value: a vector of 7 doubles `[x, y, sx, sy, angle, flipH 0/1, flipV 0/1]`;
  - malformed keys, wrong lengths, non-double elements and non-finite values are ignored.
- **Sidecars:** none. Sources are ordinary user files.
- **Stock Aseprite** (my inference, not documented): 0x80 survives; the layer opens as a normal editable layer with the baked pixels, and the property maps survive. Pixels painted there are overwritten at the fork's next re-render.
- **Rust codec gap:** properties are unhandled in `ase.rs`. Layer flags are a raw u16, so 0x80 already survives.

## 2.4 RotSprite changes (port onto LibreSprite's own GPL RotSprite)

1. **Sub-pixel corners:**
   - a new entry point takes the 4 destination corners as doubles; the hull is floor(min)..ceil(max);
   - corners are scaled into the upsampled space with rounding, and the 4th corner is derived from the other three, so the shape is always a parallelogram;
   - the old integer entry point forwards to it.
2. **Adaptive upsampling depth:**
   - normally 3 Scale2x passes (8×);
   - if max(rotated w, rotated h, source w, source h)·8 > 4096, use 2 passes (4×); if ·4 also exceeds 4096, use 1 pass (2×);
   - sizes ≤ 0 return early.
3. **Fast Scale2x:**
   - a scanline pass with explicit edges and a 1-pixel-wide case, giving the same EPX rules;
   - ping-pongs between two reusable buffers instead of copying every pass;
   - per-thread scratch buffers, so it is thread-safe.
4. **Downsample by block centre:** each output pixel takes the centre pixel of its scale×scale block, then composites:
   - RGB and grey: skip alpha 0 and the mask colour; write directly if the destination holds the mask colour, otherwise blend normally;
   - indexed: write if the index isn't the mask index;
   - bitmap keeps the old path.
5. **Generic image scale and parallelogram span fill:** direct row access for byte-aligned formats, with the same compositing rules, plus guards against zero size and the dst=1 divide-by-zero.

- Reported speedups: 256² at 37° went from 84.26 to 32.89 ms; 2× scale at 45° from 212.41 to 22.07 ms. **The tests contain no time limit.**
- Quality checks:
  - 45° on a 12×12 box gives 120–170 px with symmetry difference ≤ 32 and no colours outside the source palette;
  - right angles are exact.
- Smart objects use RotSprite only for arbitrary angles. Right angles use an exact rotate, and the drag preview uses the parallelogram.

## 2.5 Existing tests

**C++ `src/doc/layer_smart_object_tests.cpp` (10 tests)**

| Test | Checks |
|---|---|
| RenderTransformedImageFastModeVsQuality | Empty source returns false; fast and RotSprite give the same position and size, both opaque |
| CalcTransformedCelPositionMatchesAllBranches | Position and bounds equal the render on every branch: identity, flips, scale, negative scale, right angles with and without scale, arbitrary angles, empty source |
| SetUserDataFrameDiffing | Adding, changing or removing an override re-renders only that frame (image ids); malformed keys ignored; tag-state change re-renders all |
| BatchFrameTransformWritePreservesUnselectedLinkedFrames | Overrides on frames 1–2 detach them; frames 0 and 3 keep shared data (refs 4 → 2); restoring user data undoes it |
| SetUserDataDoesNotResurrectCutCels | Cut frame 0 stays gone after per-frame, global, tag-state and Fixed→Loop changes; cutting everything stays empty |
| NearZeroAngleAndZeroScaleNoPositionJumpOrCrash | Angles 0, ±0.0005 and 359.9995 at scale 2 give (20,20) and 32×32; zero scale at 45° gives ≥ 1×1 |
| SetTimelineMappingAndTransformsDoNotResurrectClearedCels | Clearing survives a mapping switch, setTransform, resetTransform and renderAll |
| MissingSourcePureTranslationUpdatesCelPositionAndDetachesLinks | Per-frame and global translation without a source; no double shift of linked cels |
| UsesTheOwnedSourceAfterCacheReplacement | The layer uses the cached document after another load replaces it |
| ReloadSourceDoesNotResurrectClearedCels | Partial and full clears survive a forced reload; other frames update |

**C++ `render_tests.cpp`:** SmartObjectPreviewDoesNotLeakToLinkedFrames, MultiplePreviewImagesRenderSimultaneously, MultipleSmartObjectPreviewsDoNotLeakToOnionskin, ComposedGroupSmartObjectPreviewAndOnionskinIsolation.

**Lua simulation (not native coverage).** `smart_object_harness.lua` with `tier1_feature_tests` (TC 1.1–12.5, 60 cases), `tier2_boundary_tests` (TC 2.1.1–2.12.5, 60), `tier3_pairwise_tests` (TC 3.1–3.14) and `tier4_realworld_tests` (TC 4.1–4.6) exercise a **Lua simulation**: the flag plus `layer.data="SmartObject:<path>"`, with different error texts. They are useful only as scenario lists. Runner: `run_tests.ps1` with `test_smart_object_runner.lua`, 140/140 per HANDOFF.

**M1: place, lockout, flatten and merge**
- `test_m1_core`
- `auditor_m1_forensic` (Checks 1–6; property keys pos_x=17, pos_y=23, src_w=20)
- `challenger_m1_empirical` (19 checks: colour modes; grey 200 → RGB (200,200,200); indexed → RGB; RGB into grey or indexed hosts; place undo/redo; shared source; source checksums unchanged)
- `challenger_m1_it2_edge_cases` (EC1.1–5.1)
- `challenger_m1_it3_flatten_merge` (19)
- `challenger_m1_lockout_stress` (TOOL-01..06, CLIP-01..05, FILT-01..08, LUA-01..07, CMD-01..03)
- `reviewer_m1_adversarial` (ADV 1A–6)
- `reviewer_m1_it3_adversarial` (LUA-07, REG-01..04, CMD-03, ADV-GRP, ADV-MOV)
- `reviewer_smart_m1_it3_stress` (1.1–4.2)
- `reviewer_remediation_adversarial` (self-link, including slash and relative variants)
- `challenger_empirical_test.lua` and `challenger_m1_it2_stress.lua` in `tests/`

**Convert**
- `test_convert_smart_object` (6 sections with undo/redo)
- `test_adversarial_import_conv` (Suites 1–6: offset carry, 1/5 host frames vs 3 source frames, 20–30 undo cycles, invalid `to`, blocked cases)
- `challenger2_import_conv_stress` (opacity and blend kept bit-identically on undo; background)
- `reviewer_convert_adversarial` (ADV-1..10: sanitised names, collisions, offset (15,−5))

**M2: transform**
- `test_m2_lua_api`
- `test_m2_empirical_stress` (snapping; reset bit-identical after 100 random transforms)
- `challenger_m2_it3_scaled_right_angles_stress` (15,360 cases; size max(1, floor(w·|s|+0.5)), swapped at 90/270, zero tolerance, no transparent border)
- `tier5_transform_lockout_adversarial` (angles around 90/180/270/360 ± 0.0005 and 0.002; every paint tool through `app.useTool` errors)
- `test_rotation_speed_quality_ui` (quality thresholds; mask Rotate and Flip; canvas rotate 128×64 → 64×128 moving (16,8) to (40,16); canvas flip x=96; benchmark printed only)

**M3: timeline, frames, undo**
- `test_m3_timeline`, `test_m3_edge_challenger`
- `test_m3_adversarial` (Loop 0→3, −1→2, 3001→1; Hold clamp; Fixed 1)
- `test_adversarial_m3`, `test_m3_cel_linking_stress`
- `test_m3_empirical_challenger2` ("PingPong" reads back as Loop)
- `test_m3_stress_challenger` (1000 frames), `test_m3_stress_harness`, `test_m3_fuzz_modes` (500 operations)
- `challenger_m3_it4_timeline_invariants`
- `test_m3_new_frame_sync_regression` (NewFrame in every content mode)
- `test_m3_undo_stress_challenger1/2`
- Defect repros: `test_m3_undo_defect`, `test_m3_redo_crash_repro`, `test_m3_reviewer_adversarial`, `test_m3_head_delete_undo_defect` (the last asserts nothing)

**M4: watch and commands**
- `test_m4_file_watch` (7 steps)
- `test_m4_commands_lua`
- `test_m4_commands_stress` (~27; empty.aseprite gives Broken)
- `challenger_m4_file_watch_stress` (9 sections; §9 only prints)
- `challenger_m4_stale_cache_defect`
- `tier5_concurrency_watch_adversarial` (refresh on document switch; 3 hosts sharing a source; cycles; 20 smart objects)

**Tag states: `test_tag_states.lua` (~20 cases)**
- 6-frame source with tags Idle 2–3, Attack 4–6, Reverse, Once (repeat 1) and Ping (ping-pong).
- `1=Idle;5=Attack;10=Idle` gives {2,3,2,3,4,5,6,4,5,2,3,2}.
- `2-5L=Idle;7-11H=Attack` gives {1,2,3,2,3,6,4,5,6,6,6,6}.
- Six rejected strings; save/reopen; undo/redo; `""` restores.

**UI**
- `smart_tag_states_test.py` (6): Apply; an error label containing "existing source tag"; the dialog produces `1-1H=Idle;2=Attack`; sm_frame=2 with angle 90 rotates only frame 2; handles on the active frame only.
- `smart_object_live_preview_test.py` (7).
- The smart-object parts of the group 3 UI suites, including a missing source (Move works; Rotate and Scale are refused).

**Fixtures** (`tests/smart_object/fixtures/`, made by `generate_fixtures.lua`)
- single_frame 16×16 (RGBY quadrants), 32×32 (diamond), 64×64 (checker)
- multi_frame_3f (16×16 R/G/B), multi_frame_10f (20×20 progress bar)
- grayscale_32x32, indexed_16x16
- nonsquare_16x32, nonsquare_48x12
- extreme_1x1, extreme_256x256
- empty (0 bytes), corrupt (62 bytes of text)
- Seven more files are neither generated nor referenced: benchmark_128x128, challenger_*roundtrip and 3layers, gradient_16x16, group_roundtrip_test, test_pattern_16x16.

## 2.6 Dependencies

- **C++:** no third-party libraries. File watching is **polling**.
- **Rust:**
  - Poll `std::fs::metadata` for mtime with nanoseconds plus length; this also fixes the one-second granularity.
  - Avoid `notify` (CC0, and possibly Artistic-2.0 in newer versions; not on the allowed list).
  - Optional `crc32fast` (MIT/Apache) for content change detection.
  - `pathdiff` (MIT/Apache; verify) for relative paths.
  - Plain f64 geometry; no crate needed.

## 2.7 Where it lands

| Part | Crate | Needs |
|---|---|---|
| SmartObject layer kind, transform, overrides, mapping, tag states, `had_cels` | pixelee-core | Typed layer kinds and flags (F04), stable layer IDs, a typed property-map variant |
| Mapping, tag-state parser and evaluator, snap, angle analysis, bounds, transform render (nearest scale, exact rotate, parallelogram, RotSprite) | pixelee-core (render/algorithm) | RGB, grey and indexed formats; conversion with the host palette |
| Source cache, loader and compositor, path resolution, link status, reload | pixelee-editor (core holds only a `SourceProvider` trait; core stays I/O-free) | — |
| Place, refresh, convert, rotate/flip, Layer Properties edits, lockout, flatten/merge/background refusal, frame insert/remove sync | pixelee-editor | F01 session API: one undo per edit, re-rendering only changed frames; undo must own removed cels; F02 editor library |
| Watcher timer, handles, drag with fast then refine preview, Layer Properties panel, tag-state dialog | pixelee-ui / pixelee-studio | Renderer preview overlay keyed by (layer, frame) |
| Flag 0x80 and property maps with extension entries | pixelee-codecs | Full property round trip |
| JS API | pixelee-scripting (Boa) | Route through the session API |

## 2.8 Size and tasks

**Lines by area:**

| Area | Lines |
|---|---|
| Core layer (`layer_smart_object`) | 1,875 |
| Small core changes | ~40 |
| RotSprite | +440 / −220 |
| Watcher | 333 |
| Place and refresh | 315 |
| Convert | ~600 |
| Layer Properties and XML | 690 |
| Rotate and flip | 410 |
| Flatten, merge, frames, background | ~85 |
| Drag state | 714 |
| Standby (smart-object parts) | ~150 |
| Render preview | ~100 |
| Lua API and lockout | ~800 |

Tests: C++ ~960; Lua and Python ~21K.

**Tasks:**

| ID | Task | Depends on |
|---|---|---|
| SO-1 | Property map + ASE round trip, flag 0x80 | F04 |
| SO-2 | Core layer kind and transform maths + C++ test port | F04, stable IDs |
| SO-3 | RotSprite port with the changes in 2.4 | — (can run in parallel) |
| SO-4 | Mapping and cel sync, frame insert/remove, `had_cels`, undo-safe ownership | SO-2, F01 |
| SO-5 | Tag-state parser and evaluator, with the `test_tag_states` vectors | SO-4 |
| SO-6 | Source provider: cache, colour conversion, paths, status, reload, refresh | SO-2, editor |
| SO-7 | Place and Convert (to smart object, separate, group) | SO-6, F01/F02 |
| SO-8 | Lockout and blocked commands with exact messages | SO-2, F02 |
| SO-9 | Rotate/Flip and Layer Properties transform edits | SO-4, F02 |
| SO-10 | Watcher | SO-6, UI shell |
| SO-11 | Handles and drag state; same as MC7 below | SO-9 |
| SO-12 | Layer Properties panel and tag-state dialog (includes MC11) | SO-5, SO-9 |
| SO-13 | JS API | SO-6, SO-9 |

---

# Group 3: Multi-cel timeline editing and live preview

All production code is from 4e88f53cf, plus HANDOFF edits in 999e780e6. Upstream baseline behaviour is marked "(upstream)".

## 3.1 Feature list

**When a range applies.** Multi-cel behaviour runs only when the **Timeline is visible and its range is enabled**. Ranges of type cels, layers (all frames of those layers) or frames (all layers of those frames) are converted to a cel set first.

- **F1. Multi-cel Move tool drag:**
  - moves every movable range cel by the same offset;
  - normal, tilemap and reference cels move live (upstream mechanism);
  - smart-object cels show a live preview overlay and commit as frame transforms;
  - group layers in the range expand to all their descendants;
  - one undo step, "Cel Movement";
  - grid snap on release when both `selection.snapToGrid` and the document `grid.snap` are on (upstream);
  - a visible mask moves with the cels (upstream).
- **F2. Routing when the active layer is protected:**
  - With a range, a drag still moves the other range cels when the active layer is background, hidden, locked or non-movable.
  - The error tip appears only if nothing can move. Tips, in priority order: "The background layer cannot be moved", "Layer X is hidden", "Layer X is locked", "Nothing to move".
  - Without a range, the old active-layer checks run first.
  - The scale handle is offered only when the active layer itself is visible, editable and movable.
- **F3. Drag cancel:**
  - Esc, Undo, Redo or Cancel during a drag restores everything and records no undo entry.
  - Any other command is swallowed during the drag (upstream).
  - Leaving the state or closing the editor also cancels.
- **F4. Wheel guard:** during a Move or smart-object handle drag, wheel actions that change frame, change layer or cycle tools are ignored. Zoom and scroll still work.
- **F5. Smart-object live preview during a handle drag:**
  - throttled to 5 ms;
  - Move translates the cached image instantly;
  - Rotate and Scale render a fast preview, then a high-quality re-render after 50 ms idle;
  - handles follow the preview; the Preview window updates too;
  - one undo step, "Transform Smart Object Frame" (hard-coded, not localised);
  - status bar: pos/start/size/delta for Move, angle to one decimal for Rotate, scale % for Scale.
- **F6. Multi-smart-object handle drag:**
  - With a range, Rotate and Scale apply the same delta angle or ratio to every movable smart object in the range (groups expanded), on every selected frame with a cel.
  - Each frame's own base transform gets the delta.
  - Only the active frame of each layer is previewed.
  - **The smart-object Move handle is disabled whenever a range is enabled**; dragging the body goes to F1.
- **F7. Handle rendering:**
  - hidden when the layer is hidden, locked, non-movable or the document is read-only;
  - clipped to the viewport; correct offset in tiled mode;
  - size 9·guiscale.
- **F8. Multi-cel paint stroke (replay):**
  - With a range, any paint-ink stroke is drawn live on the **primary cel** only.
  - On mouse-up, the recorded steps are replayed on every other unique pixel-editable range cel, in the same undo step.
  - Selection and slice inks are never replayed.
  - Tested tools: pencil (left and right), bucket, blur, line with symmetry and tiled mode, Shift+line, pixel-perfect.
- **F9. Primary-cel fallback** (prefer the current frame, else the first editable cel), used when the active layer is missing, a group, hidden, locked, a reference layer or a smart object:
  - painting with a paint ink is allowed even when the active layer is a group;
  - the same fallback starts a selection transform (MovingPixels) from a mixed range.
- **F10. Fill and Stroke over a range:**
  - every unique editable cel, groups expanded, one undo step;
  - enabled if any range layer is an editable image layer, even when the active layer is a smart object, group or locked;
  - needs a visible selection; otherwise a no-op.
- **F11. MoveMask "content" over a range:**
  - `wrap=true` (Edit > Shift) shifts every unique editable non-tilemap cel in one step;
  - `wrap=false` (arrow keys in the selection context) goes through the selection transform, editing all range cels after group expansion;
  - **a zero delta returns immediately with no undo step, for every MoveMask target.**
- **F12. Flip and Rotate over a range:**
  - normal cels come from the range after group expansion; smart objects come from the range frames (group 2);
  - a non-orthogonal angle with normal cels or the whole sprite is rejected with zero undo steps and the console message "Invalid angle N specified to rotate the image";
  - a smart-object-only target may rotate by any angle;
  - a failing rotate job no longer commits a partial transaction.
- **F13. Timeline Cut** (Ctrl+X while the Timeline has focus):
  - clears every cel of the range's image layers, groups expanded, in one undo step, "Cut";
  - **it does not copy to the clipboard**;
  - previously a TODO that returned false;
  - with canvas focus, Ctrl+X is the canvas cut (upstream).
- **F14. Multi-smart-object Layer Properties** (detail in group 2): dirty-field isolation, tracks the live range, prunes deleted layers, one undo step.
- **F15. Reload deferral:** the smart-object auto-reload is skipped while any editor of the document is mid Move, handle drag, MovingPixels or Drawing, or while the write lock can't be taken immediately.
- **No new preferences or UI strings.** Existing strings are reused: `statusbar_tips_*`, `tx_cel_movement`, `commands_Fill`/`Stroke`/`Cut`/`MoveMask`. Existing prefs used: `selection.snapToGrid`, `grid.snap`, `selection.autoOpaque`, tool `floodfill.referTo`, document `tiled.mode`, symmetry, `experimental.newBlend`, and the Auto Select Layer toggle (a zero-delta click with Auto Select clears the range — upstream).

## 3.2 Behaviour and branches

**Cel enumeration**

| Set | Includes | Excludes | Linked cels |
|---|---|---|---|
| Movable (Move tool) | Image layers visible and editable through the hierarchy and movable; tilemap and reference included | Groups (expanded instead), background, smart objects (handled separately), hidden or locked hierarchy (hidden was added by the user) | Deduplicated by cel data, so moved once |
| Pixel-editable (paint, fill, stroke, shift, flip, rotate, MovingPixels) | Layer and every ancestor visible and editable, not reference, not smart object; background included | Reference, smart object, locked, hidden | Deduplicated |
| Smart-object move and handle targets | Smart objects visible, editable, movable, not background, same sprite; every selected frame with a cel | — | **Not** deduplicated: each frame gets its own transform |

**Two group-expansion rules**
- `expand_range_groups` (Fill, Stroke, Flip, Rotate, MoveMask, Cut, paint replay, Layer Properties) expands a group **only if none of its descendants is already selected**. A GUI selection of {group, childA} must not leak into childB. Test: `ExpandRangeGroupsHandlesPropagatedVsExplicitGroup`.
- Move-drag collection (an upstream loop the user kept) and the smart-object handle drag expand **every** selected group unconditionally.

**Undo**
- Every multi-cel operation is exactly one step: Move, handle commit, Fill, Stroke, MoveMask wrap, Cut, Flip, Rotate, paint with replay, Layer Properties batch.
- Undo or Redo restores all cels at once.
- Move then smart-object Rotate is two steps; Undo×2 and Redo×2 are tested.

**Zero delta**
- A Move or handle click without moving creates no undo entry; for a smart object it still repaints the preview regions.
- MoveMask (0,0) is a no-op.

**Esc, Undo or Cancel mid-drag**
- Cels return to their start positions; previews are removed and repainted per frame; mask visibility is restored; the mouse is released; no undo entry remains.
- Esc during the 50 ms refine timer cancels cleanly, and Ctrl+Z there cancels a Scale.
- Esc during a stroke on an empty cel creates no cels, and the recorded steps are discarded.

**Empty cels**
- No multi-cel operation creates cels in empty range slots: Move, Fill, Stroke, Rotate, Flip, MoveMask and paint replay all skip them. Undo keeps them empty.
- Exception: the primary cel of a paint stroke may be created.
- Contrast: single-cel Fill (no range) does create a cel.

**Hidden and locked layers**
- Skipped everywhere. A locked or hidden group protects its children. Locked or hidden smart objects are not moved.
- Cut skips them and shows "There are locked layers".
- Fill, Stroke, Rotate and Flip show "All selected layers are locked" only when no cels **and** no smart objects are targetable.
- Negative test: a range of only locked layers mutates nothing.

**Linked cels**
- Normal linked cels: moved, painted, filled and shifted once. Rotate applies once (+90, not +270).
- Paint replay also skips any cel sharing data with the primary cel, checked before and after the commit.
- Smart-object cels linked across frames: only the selected frames change, with no shift in unselected frames or in the onion skin.
- **Cut does not deduplicate** normal linked cels (each frame's cel is cleared on its own), but background cel data is cleared once.

**Reference layers**
- Moved by the Move tool (sub-pixel, upstream). Excluded from pixel edits and Cut.
- As the active layer: Move and paint fall back to range cels when a range exists; otherwise the old tip.

**Tilemap layers**
- Included in Move.
- Paint replay: a tilemap cel keeps the site's tilemap mode; other cels are forced to pixels mode.
- MoveMask `wrap=true`: tilemaps are excluded, and the command is disabled if only tilemaps are selected. Mixed normal+tilemap with zero delta must not corrupt the tilemap.

**Groups**
- Expanded per the rules above. A group as the active layer works for Move, Fill, Stroke, GUI Rotate/Flip on the mask, and paint via the fallback.
- A nested two-level group with mixed children is tested.

**Background layer**
- Not moved. Gets paint replay and Fill.
- Cut clears it to the background colour (upstream clear-cel behaviour), once per shared data.
- Auto-opaque for selection transforms uses the transform's target layer, not the active layer.

**Frames vs layers**
- Tested: several layers at one frame, one layer across frames, and frame subsets.
- Unselected frames (for example f1 and f4) are untouched, both positions and smart-object transforms.

**Primary cel**
- The active layer's cel if usable; else the first range cel on the current frame; else the first range cel; else the first smart-object cel.
- The active cel is only operated on if it is in the range.
- Smart-object handles always include the anchor (the active smart object at the current frame), even if it isn't in the range.

**Smart object with all frames selected**
- A Move covering every frame changes the layer-wide position and shifts every override.
- Otherwise only the selected frames' transforms are written: start + integer offset, snapped.

**Mixed smart-object and normal cels**
- Move, Cut and Rotate 90 apply to both in one step.
- Fill and Stroke skip smart objects.
- Smart-object layer edges are hidden while smart-object targets are dragged.

**Selection mask**
- Fill, Stroke and MoveMask need a visible mask.
- With a visible mask, Flip and Rotate go through MovingPixels and **skip smart objects**; smart objects are handled only without a visible mask.
- The mask follows a Move. Masked pencil strokes stay inside the mask in every replayed cel.

**Paint replay details**
- Flood fill: each cel uses its own image as the boundary. With "refer to all layers", the boundary is the whole sprite rendered at that cel's frame.
- Line and shape tools whose steps are traced with the "last" policy replay only the final step.
- Only the primary cel updates live; the others change on release.
- After a stroke the Timeline is only invalidated, so the range is kept.

**Other cases**
- Timeline hidden: the range is ignored; single-cel behaviour; neighbouring frames preserved.
- Lock failure when starting a drag: the "recovery task using sprite" tip.
- Tiled mode BOTH and zoom 0.5, 200% and 1600% are tested for handles and Move.

## 3.3 Data and persistence

- Nothing new. Normal cels persist through their positions and pixels.
- Smart-object results persist through group 2's property maps. Save → reopen round trips are tested for multi-SO Move, Rotate and Layer Properties.
- Preview images are transient render state.

## 3.4 Existing tests

**C++ `src/app/multicel_commands_tests.cpp` (8 tests)**
- `ExpandRangeGroupsHandlesPropagatedVsExplicitGroup`: an explicit group expands fully; group + childA does not leak childB.
- `RotateAndFlipMultiFrameAndWholeSpriteSmartObject`: mask-target Rotate 90 on frames {1,2}; Flip H composes angle and flip; whole-sprite Rotate and Flip V update global and per-frame transforms in step with normal cel bounds.
- `FillAndStrokeMultiCelRangeAndGroupExpansion`: mixed range with a smart object active.
  - Fill hits N1 (linked) and N2, and the empty N2 f1 stays empty.
  - The locked group, the hidden layer and the smart object are untouched.
  - One undo, one redo.
  - An explicit-group Stroke hits only the child.
- `WholeSpriteRotateAndFlipScaledSmartObjectParity`: a five-step chain with undo and redo parity at every step.
- `RotateMaskAfterCutDoesNotResurrectSmartObjectCel`: Cut f0, then Rotate, Flip and whole-sprite Rotate; f0 stays empty; undoing the Cut restores it.
- `MoveMaskZeroDeltaNoOpAndTilemapGuard`: tilemap-only `wrap=true` is disabled; zero delta gives 0 undo steps and no tilemap corruption.
- `RotateNonOrthogonalAngleMixedAndWholeSpriteNoSpuriousUndo`: 45° on mixed or whole sprite gives 0 undo steps; smart-object-only 45° succeeds.
- `RotateAndFlipEmptySmartObjectCelsNoResurrection`: Rotate or Flip on a fully cleared smart object creates no cels.

**Other C++ tests**
- `multicel_move_tests.cpp`, `SingleTxNormalAndSmartObjectUndoRedo`: normal linked cels and smart-object frames 1–2 move in one step; undo and redo are atomic; f0 and f3 untouched.
- `src/view/cels_tests.cpp`:
  - `MoveCelSkipsHiddenAndLockedHierarchy`
  - `MoveCelDeduplicatesNormalLinkedCels`
  - `RangeKindsConvertToCels`
  - `EditPixelsSkipsSmartObjectReferenceLockedHiddenAndDeduplicatesLinks`
  - `MoveCelIncludesSmartObjectAndReferenceSkipsHiddenLocked`
- `render_tests.cpp`: the 4 preview-isolation tests listed in group 2.

**`tests/ui/multicel_edit_e2e_test.py`** (19 cases; real mouse and keys plus screenshot pixel counts mid-drag)

| Tier | Cases |
|---|---|
| T1 | `move_normal_layers`, `move_normal_frames` (f2–f3 only), `move_so_frames`, `move_mixed_normal_and_so`, `so_rotate_handle`, `so_scale_handle` (two smart objects, mid-drag preview on both, f1 untouched), `layer_properties`, `timeline_cut_ctrl_x` (Timeline takes Ctrl+X ahead of the canvas marquee; undo restores), `pencil_stroke_drag` (identical strokes on f2/f3 of two layers, f1 untouched), `movemask_wrap_single_tx` |
| T2 | `mixed_locked_hidden_editable`, `linked_cels_no_double_move_no_leak` (MoveMask on linked cels gives +5, not +15), `empty_cels_in_range`, `single_frame_no_range_preserves_neighbors`, `mixed_normal_and_so_commands` |
| T3 | `mixed_move_then_so_rotate_undo2_redo2`, `layer_props_tag_states_rotate_cmd_save_reload` |
| T4 | `walk_cycle_repositioning_and_transform`, `batch_frame_polish_pipeline` |

**`tests/ui/smart_live_preview_e2e_test.py`** (15 cases)
- T1: move, rotate and scale previews mid-drag; handles follow; the Preview window updates with no stale pixels; one-step undo and redo.
- T2: zero delta; Esc mid-Move and mid-Rotate; zoom 200% and 1600%; locked, hidden or group layers refuse handle drags with no preview leak; pre-flipped and pre-rotated smart objects; no onion-skin leak.
- T3: 1600% zoom with the Preview window and onion skin; tag states + Esc + re-drag + save/reload.
- T4: a game sprite rig.

**Other UI suites**
- `smart_object_live_preview_test.py` (7): live move, rotate and scale; Esc; one-step undo.
- `smart_multicel_m2_test.py` (6):
  - onion-skin isolation; zero delta and Esc;
  - mixed normal + linked + smart object with a locked-group active layer;
  - multi-cel Rotate and Scale with the delta kept per frame, for layers and frames ranges, a hidden Timeline, and no range;
  - tiled BOTH and zoom 0.5; save/reload.
- `smart_multicel_m3_test.py` (3):
  - multi-SO Layer Properties (dirty fields, tag states, reset, undo);
  - MoveMask wrap, Ctrl+X precedence and a mixed pencil drag;
  - an explicit-group active pencil and GUI {grp, C1} safety.
- `smart_multicel_tier5_test.py` (9):
  - missing-source guard;
  - Esc inside the refine timer, and the wheel guard;
  - negative, zero and extreme scales with pivots;
  - a mixed tilemap partial move;
  - Layer Properties live range and layer removal;
  - GUI mask Rotate/Flip with a group active;
  - the tool-loop matrix;
  - MoveMask on trimmed or offset cels;
  - Cut focus and a linked background;
  - a mixed locked, hidden or reference active layer for Rotate, Flip and MoveMask `wrap=false`.

**Lua**
- `test_multicel_e2e.lua` (13): T1_so_rotate_mask_vs_canvas, T1_so_flip_mask_vs_canvas, T1_multicel_fill_single_tx, T1_multicel_stroke_single_tx, T1_multicel_rotate_normal_and_so_single_tx, T2_locked_hidden_layers_skipped, T2_linked_cels_no_double_op, T2_empty_cels_in_range, T2_mixed_normal_and_so_commands, T3_layer_group_hierarchy_ops, T3_two_sos_animation_states_per_frame_save_reopen, T4_sprite_sheet_batch_pipeline.
- `test_multicel_tier5.lua` (7): nested groups; batch flip on the mask; three cleared-cel non-resurrection cases; rotate 45° leaves no undo; MoveMask zero delta and tilemap guard; near-zero angle continuity.
- `test_m3_timeline.lua` and `challenger_m3_it4_timeline_invariants.lua` belong to group 2.

**Runner:** `tests/run_smart_multicel_e2e.py`, options `--suite all|lua|live_preview|multicel_ui`, `--tier 1-4`, `--filter`, `--timeout`, `--json-report`, `--verbose`. Last result 47/47, Linux only; Windows is still unverified.

## 3.5 Dependencies

- None new. Use egui `request_repaint_after` for the throttle and refine timers, and a small in-house rect-union type for dirty regions.
- `smallvec` (MIT/Apache) is optional.

## 3.6 Where it lands

| Part | Crate | Needs |
|---|---|---|
| Range model (cels/layers/frames → cels), both group rules, movable and pixel-editable enumeration, linked dedup | pixelee-core | Stable layer IDs (layers are u16 indices today), linked-cel identity, hierarchy visible/editable/movable/reference queries |
| Preview overlay list keyed by (layer, frame), linked-frame rule, onion-skin exclusion | pixelee-core render | Overlay hook, onion skin |
| Range edits: move cels, fill, stroke, shift-wrap, flip, rotate with the orthogonal guard, clear range | pixelee-editor (Session) | One undo per op. `begin_gesture`/`end_gesture` already exist; still needed: cel position edit, mask, clear-cel, and a user-data edit |
| Move-drag state machine | pixelee-editor tool states | Gesture with rollback; Esc/Undo/Redo cancel hooks |
| Paint replay | pixelee-editor tool loop | Recordable stroke steps, per-cel canvas expansion, tilemap pixel/tile mode |
| Smart-object handle drag | editor + ui timers | Group 2 |
| Timeline range UI, Ctrl+X focus routing, handle drawing, wheel guard, status text, multi-edit Layer Properties dialog | pixelee-ui | Timeline widget with ranges; focus and input chain |
| Persistence | pixelee-codecs | Property maps only |

## 3.7 Size and tasks

**Production lines by area:**

| Area | Lines |
|---|---|
| Range helpers | ~55 |
| Move state | ~400 |
| Standby routing | ~155 |
| Smart-object drag state (shared with group 2) | ~715 |
| Render preview | ~200 |
| Paint replay | ~355 |
| Commands | ~460 |
| Mixed-layer fallbacks | ~45 |
| Wheel guard | ~18 |
| Reload deferral | ~28 |
| Multi-SO Layer Properties (shared with group 2) | ~470 |

Total ≈ 2.9K. Tests ≈ 11K.

**Tasks** (smart-object overlap merged with group 2):

| ID | Task | Days | Depends on |
|---|---|---|---|
| MC1 | Core range model + enumeration + dedup + unit tests | 1 | Stable layer IDs |
| MC2 | Session range edits: move cels in one undo, Cut (clear range), Fill/Stroke over range | 2 | MC1, mask, clear-cel |
| MC3 | MoveMask shift-wrap + zero-delta no-op; Flip/Rotate normal cels + orthogonal guard | 1.5 | MC1, MC2 |
| MC4 | Move-tool drag state: live, commit, cancel, zero delta, snap, mask follow, routing and tips, wheel guard | 2–3 | MC2, editor tool-state framework |
| MC5 | Render preview overlay list + onion-skin isolation (also serves SO-11) | 1 | Core renderer |
| MC6 | Smart-object targets in multi-cel Move (per-frame transforms, all-frames rule) | 1–2 | MC4, MC5, SO-4 |
| MC7 (= SO-11) | Smart-object handle live-preview drag: throttle, fast then refine, multi-SO Rotate/Scale, handles follow, clipping | 2–3 | MC5, SO-9, SO-3 |
| MC8 | Paint stroke replay across range cels + primary fallback | 2–3 | MC1, recordable tool loop |
| MC9 | MovingPixels multi-cel with a mixed locked, hidden or reference active layer | 1 | MC1, selection transform |
| MC10 | UI: timeline range interaction, Ctrl+X focus routing, handle drawing, status text | 1–2 | MC2, MC4, MC7 |
| MC11 | Merged into SO-12 (multi-SO Layer Properties) | — | — |
| MC12 | Scripted end-to-end parity suite (range API in pixelee-scripting) | 2 | MC2–MC8 |

---

# Group 4: Versions, session recorder and UI test server

Commits: 8b64215c6 (version store and history UI), f3b7eacc7 (test server and state JSON), 2e5286ad2 and 748a1cdb5 (harness hardening), a772ef30f and 1a82d15e5 (recorder; identical content), 0e479a376 (recorder use-after-free fix), and 76f03d222 and 4e88f53cf (small harness additions).

Key findings:
- **There is no recorder replay.** `tests/ui/playback_test.py` tests Easymetric playback and belongs to group 1.
- **The UI test server uses files, not a socket.**
- **VERSIONING.md and the code disagree in six places.** The code is the real behaviour.
- **Restore destroys and reopens the document and loses undo history.** This conflicts with RULES §2 and needs a decision.

## 4.1 Feature list

**Version store**
- **`SaveVersion`** (File > Save Version..., Ctrl+Alt+S / Cmd+Alt+S):
  - params `note` (""), `author` ("user"), `ui` ("true"/"1" means true; default true);
  - with a UI, a dialog with one Entry (max 256 chars, starts empty) whose text **replaces** `note`;
  - status "Version #NNNN saved" for 2 s.
- **`VersionHistory`** (File > Version History...) opens the "Version History & Visual Diff" window:
  - a list labelled `vNNNN MM-DDTHH:MM - note`;
  - a frame stepper `< n / N >`;
  - a diff with three panels: "vNNNN [Fk]", "Now [Fk]", "Diff (Npx)";
  - a details label; buttons Restore / Open Copy / Delete / Close.
- **`RestoreVersion id`**, **`OpenVersion id`** (as a new tab), **`DeleteVersion id`**: an id ≤ 0 is ignored.
- All five commands are enabled when the active document is readable.
- **Visual diff:** the live current document (including unsaved changes) vs a snapshot, for one frame. Reports changed, added, removed, modified and total pixels, plus a diff image.
- Strings: SaveVersion, VersionHistory, RestoreVersion, OpenVersion ("Open Version as Copy"), DeleteVersion, `file_save_version` "Save &Version...", `file_version_history` "Version &History...".
- **Not present:** auto-versioning on save, retention limits, branches, version-vs-version diff, preference keys.
- The bridge and MCP `version.*` tools are out of scope; they share only the manifest format.

**Session recorder**
- Preferences `[session_recorder]`: `enabled` (true), `screenshots` (true), `max_size_mb` (1000; effective minimum 50).
- **`ToggleSessionRecorder`** (Help > Record Session, checked state = enabled):
  - flips the pref and writes `recorder_on` or `recorder_off`;
  - tips (2.5 s): "Session recording ON (local only, Help > Open Session Recordings Folder)" / "Session recording OFF".
- **`MarkProblem`** (Help > Mark a Problem..., Ctrl+Alt+M):
  - dialog "What did you expect, and what happened instead?" with an Entry (max 512 chars) and Save/Cancel;
  - Save writes a `note` event and forces a screenshot;
  - tips: "Problem marked in the session recording", "Could not write the note (recording is off)", "Session recording is off (Help > Record Session)";
  - does nothing without a UI.
- **`OpenRecordingsFolder`** creates `<user folder>/usage` and opens it in the OS file manager.
- Environment: a non-empty `ASEPRITE_UITEST_DIR` blocks recording; `ASEPRITE_RECORD=1` re-enables it under the test harness.
- **Reader** `tools/usage/summarize_session.py`:
  - positional session dir;
  - `--root` (default `$ASEPRITE_USER_FOLDER/usage`, else `%APPDATA%/Aseprite2/usage`);
  - `--list`; `--notes` (each note with the 25 events before it); `--no-drag`;
  - skips JSON lines that fail to parse.

**UI test server**
- Env `ASEPRITE_UITEST_DIR=<dir>` enables it, GUI mode only, never under `-b`.
- Env `ASEPRITE_UITEST_REAL_INPUT=1` keeps real OS input; by default it is ignored.
- Client-side env: `ASEPRITE_EXE`, and `ASEPRITE_USER_FOLDER` (set to an isolated folder).
- Files in the dir: `ready.json`, `cmd.json`, `res.json`, `server.log`, `hang-N.txt`.
- **No port.** The only port in the fork is the bridge's 127.0.0.1:8765, which is out of scope.
- Ops: ping, state, active_cel_screen, ui, find, cursor, mouse_move, mouse_down, mouse_up, click, click_widget, double_click, drag, wheel, key, type, sleep, screenshot, lua, quit, kill.
- Common fields:
  - `id` (echoed);
  - `settle` ms (60); `stepMs` (16);
  - `mods`: substring match on shift/ctrl/alt; no cmd/meta;
  - `button`: left (default), right, middle;
  - a target: x,y, or a selector `text`/`id`/`cls`/`nth`.
- `EasymetricStudio{action="state", out=}` writes the state JSON to `out`, or to stdout when `out` is empty. It works headless.
- **Python client** `tools/ui-test/uitest.py`, class `UiTest`: state, ui, find, cursor, lua, click, double_click, click_widget, move, drag, wheel, key, type, sleep, screenshot, wait_for, widgets_with_text, dismiss_dialogs, quit, plus `rect_center()`.
- **Runner** `tests/run_all.py [--no-ui]`.
- **UI-layer hooks** added by the user:
  - `Manager::setIgnoreNativeInput`: drops OS mouse, key and touch-magnify events;
  - `set_mouse_position_override`: in test mode the reported cursor position is the injected one, so pop-ups don't re-sync to the real cursor;
  - `Editor::~Editor` clears the static active editor (part of the recorder fix).
- **Startup order:** the test server starts before the recorder; the recorder stops first at shutdown; the server is never stopped.

## 4.2 Behaviour and branches

**Versions**
1. **Untitled document:**
   - SaveVersion with a UI runs Save As first. Cancel, or no UI, returns silently with no entry.
   - VersionHistory alerts "Please save this document before viewing version history." (UI only).
   - Restore, Open and Delete fail silently.
2. **Dirty document:** the snapshot captures the in-memory state. The document's filename and dirty flag are unchanged.
3. **Save sequence:**
   - The dir is `normalize(docPath)+".versions"`, created with all parents.
   - A missing or invalid manifest starts fresh: format 1, document = basename, nextId 1.
   - id = nextId, then increment. Local timestamp to the second.
   - Write the full `.aseprite` snapshot, then a PNG thumbnail: frame 0 flattened, fit to 128 px on the longest side, never upscaled.
   - A thumbnail failure is ignored, but the entry still names the file.
   - Then save the manifest.
   - If the snapshot fails: return false, no manifest write, the id is **not consumed**, a partial file may remain, and the UI alerts "Failed to save project version."
4. **Restore(id):**
   - The UI confirm reads "Restore version #NNNN? Current unsaved changes will be backed up automatically before restoring."
   - Steps:
     1. Look up the entry; a missing entry or file fails.
     2. **Auto-backup:** a version with author `auto` and note `Auto-backup before restoring vNNNN`. If it fails, restore continues with backupId 0, and the status still says "backup v0000 created".
     3. Load the snapshot detached. A load failure returns false, but the backup already exists.
     4. Close and destroy the current document (lock timeout 500 ms; on failure, discard the snapshot and return false).
     5. Give the snapshot the original filename, attach it as a new document, and mark it always dirty.
   - Results:
     - **Undo history is lost; a restore can't be undone.** The tab is recreated.
     - A `.png` original keeps the `.png` name, so saving flattens again.
     - Success status: "Restored vNNNN (backup vNNNN created)", and the window closes. Failure alert: "Failed to restore version."
5. **Open copy:**
   - Opens as a new document named `<dir>/<title> (vNNNN).<ext>`, a path that doesn't exist.
   - Not enforced read-only.
   - Fails if the entry or file is missing: "Failed to open version as copy."
6. **Delete:**
   - The window confirms "Are you sure you want to delete version #NNNN?"; the command doesn't.
   - Removes the `.aseprite` and `.png` (a missing file is ignored) and the entry.
   - nextId is not decremented.
7. **Corrupt or missing manifest:**
   - The documented rebuild-by-scan is **not implemented**.
   - The list is empty, and restore, open and delete fail.
   - The next save restarts at id 1. Old files become orphans, and ids are duplicated (names differ by timestamp).
8. **Manifest cache:** one process-wide entry keyed by path, size and mtime, used only when it holds at least one version. An external edit in the same second with the same size can serve stale data.
9. **Concurrency and disk:**
   - No locking; the last writer wins.
   - Two saves in one second get distinct ids.
   - The manifest is written to `.tmp` and renamed, but the rename result isn't checked.
   - Disk full: the snapshot error is caught; thumbnail and manifest errors are mostly unchecked.
   - No retention limit. Every version is a full copy. The diff renders whole frames on the UI thread.
10. **Doc vs code mismatches:**
    - `created` has no UTC offset (the doc shows +05:45).
    - The list is ascending with the newest selected (the doc says newest first).
    - The copy title is `(v0001)` (the doc says `(v1)`).
    - Author "auto" is never used for auto-versioning, which doesn't exist.
    - PROTOCOL `version.save` returns `{id,file}`, but the bridge returns `{ok:true}`.
    - The bridge diff frame is 1-based; the C++ frame is 0-based.
11. **Diff rules** (both frames flattened to RGB over transparent; the frame index is clamped per sprite):
    - Both alpha 0: transparent.
    - Identical: grey (r+2g+b)/4 with alpha ×90/256.
    - Version alpha 0: **added**, drawn (16,245,150).
    - Current alpha 0: **removed**, drawn (255,60,90).
    - Otherwise: **modified**, drawn (255,190,20).
    - Different sizes: (max w, max h); outside a sprite counts as transparent. totalPixels = maxW·maxH.
    - The window shows the percentage changed and `+added/-removed/~modified`.
    - The stepper wraps over max(frames) and is disabled when that is 1.
    - Cache: one loaded snapshot plus 32 diffs keyed by (id, frame), oldest evicted first.
    - The note is truncated to 33 chars + "...".

**Recorder**
1. **GUI only.** Under `ASEPRITE_UITEST_DIR` it is blocked unless `ASEPRITE_RECORD=1`. While blocked, the toggle still persists the pref, and MarkProblem shows the dialog, then "Could not write".
2. **Lazy session folder** on the first event:
   - name: local `YYYYMMDD-HHMMSS`, with `-2`, `-3`… on collision;
   - pruning runs first: sum every subdirectory of `usage`, sort names ascending, and delete the oldest until the total is ≤ max(50, max_size_mb) MB. **Any directory there can be deleted, including non-sessions.**
   - a creation failure stops the recorder for the rest of the run (no retry).
3. **Lines:** every line gets `t` (ms since start) and `time` (local HH:MM:SS) and is flushed. A crash leaves at most one truncated line.
4. **Off state:**
   - no events or screenshots; the pending shot is cleared and the timer stops;
   - `recorder_off` is written only if a session file is open; `recorder_on` opens a session if needed;
   - nothing is written while off (tested).
5. **Input:** an observe-only filter; exceptions are swallowed.
   - Not recorded: mouse moves without a button, key releases.
   - Drag samples at most every 60 ms.
   - Modifier-only keys and repeats don't trigger screenshots.
   - **Typed text is recorded as key events.** Entry text is excluded from widget paths.
   - `char` only for code points ≥ 32; non-ASCII becomes "?".
6. Only the **active document's** edits are recorded; the observer re-attaches when the site changes.
7. Site events are deduplicated. View events are polled at 100 ms, only for the active editor and the last editor under the mouse; the first sighting records only a baseline.
8. **Timer:** 100 ms, runs only while something is pending, stops after 1500 ms idle. This is required because the UI manager doesn't collect deferred-deleted widgets while a timer runs.
9. **Screenshots:**
   - requested after mouse-up, key, wheel, command end or note;
   - due 150 ms later, at most one per 500 ms; a note forces one;
   - captured on the UI thread (32-bit surfaces only);
   - PNG written by a worker thread: 8-bit RGB, no filter, zlib level 1, `NNNNNN.png`;
   - the queue holds at most 8; extra shots are **dropped but still logged**;
   - shutdown drains the queue.
10. **Use-after-free fix:**
    - The recorder observes every editor it touches and clears `m_lastEditor` and that editor's view state when it is destroyed.
    - `checkViews` uses the last editor only if it is active or under the mouse, and still observed.
    - The old undo history is detached only if its document is still in the context.
    - Test: close a document or editor while recording.
11. `session_end` is written only on a normal close (the harness hard-kills). Write errors, including disk full, are ignored.

**Test server**
1. **Start:** creates the dir, writes `ready.json` = `{"ready":true,"pid":N}`, and starts a 15 ms UI timer.
2. **Polling** (only while idle):
   - An empty, unparseable or non-object `cmd.json` is kept and retried. After 200 bad reads (~3 s) it is deleted, logged as `bad cmd.json: <err>`, and answered with `{"id":-1,"ok":false,"error":"bad json: <err>"}`.
   - A valid command: delete `cmd.json` and run it.
   - One command at a time.
3. **Execution:**
   - Ops are timed steps on the timer, so injected events go through the real OS event queue (hit-testing, capture, shortcuts and cursors all run).
   - A final settle step always runs before the reply.
   - An exception becomes `ok:false`.
   - Every reply carries `uiMaxGapMs` and `cursor`.
4. **Errors:** `unknown op '<op>'`, `widget not found (matches: N)`, `unknown key '<k>'`, `screenshot needs 'path'`.
5. If Lua opens a modal dialog, the nested loop finishes the command early, with no `luaOk`. The client treats that as an error ("did the script open a dialog?").
6. `quit` is a normal close and may prompt about unsaved documents. `kill` calls `_Exit(0)`, so there is no reply.
7. **Hang watchdog** (Windows only): if the timer stalls for 6 s, it walks the UI thread's stack with DbgHelp (up to 64 frames) into `hang-N.txt`, once per stall.
8. **Security:** no network and no authentication; only directory permissions protect it. `lua` is arbitrary code execution, and `screenshot` writes to any path.
9. **Threading:** everything runs on the UI thread. `writeFile` retries can block the UI for about 1 s.
10. **Limits:**
    - single display;
    - `type` handles only letters, digits, space, `-`, `=`, `.`, `;`; other characters are skipped silently;
    - no pagedown key;
    - `double_click` is two clicks, not an OS double-click;
    - the first injected click after launch is swallowed by window activation (the client spends it on the status bar);
    - the client's `--screen-scale` argument is defined nowhere.

## 4.3 Data and persistence

**Versions**
- Layout: `<doc>.versions/` next to the document, containing `manifest.json`, `vNNNN_YYYYMMDD-HHMMSS.aseprite` (always a full ASE snapshot; no deltas, no hashes), `vNNNN_….png` (thumbnail), and a transient `manifest.json.tmp`.
- `manifest.json` (compact, ascending):
  - `format` 1;
  - `document`: basename;
  - `nextId`: raised to max(id)+1 on load;
  - `versions[]`, each with `id`, `file` and `thumbnail` (relative to the dir), `created` ("YYYY-MM-DDTHH:MM:SS", local, no offset), `note`, `author` (user|agent|auto|any), `width`, `height`, `frames`, `layers` (recursive count), and `bytes`.
- Diff result fields: changedPixels, addedPixels, removedPixels, modifiedPixels, totalPixels, width, height, currentFrames, versionFrames, comparedFrame (0-based).

**Recorder**
- Location: `<user folder>/usage/<YYYYMMDD-HHMMSS[-n]>/events.jsonl` plus `shots/NNNNNN.png`. The user folder is `%APPDATA%\Aseprite2` on Windows, `~/.config/aseprite2` on Linux, or `ASEPRITE_USER_FOLDER`.
- Events (every line has `type`, `t`, `time`):

| type | Fields |
|---|---|
| `session_start` | app, version, screen [w,h,scale] |
| `session_end` | — |
| `mouse_down`, `mouse_up`, `double_click` | button (left/right/middle/x1/x2/none), pos [x,y], mods[] (ctrl/shift/alt/cmd, omitted if empty), widget, editor {sprite [x,y], zoom, active, face?} |
| `drag` | pos, widget, editor |
| `wheel` | delta [x,y], precise, pos, mods, widget, editor |
| `magnify` | amount |
| `key` | key ("Ctrl+Z"), char?, repeat? (> 0 only), focus? |
| `command` | id, name, params{}?, canceled? |
| `edit` | label (undo label) |
| `tool` | tool |
| `site` | context {file, size [w,h], layer, frame (1-based), tool} |
| `view` | zoom, scroll [x,y], face? |
| `shot` | file ("shots/NNNNNN.png"), reason (key/mouse_up/wheel/command/note), size [w,h] |
| `note` | text, context |
| `recorder_on`, `recorder_off` | — |

- Widget path: up to 4 levels, outermost first, joined by " > ". Each level is the class name plus `#id`, or `:text` cut to 24 chars + "...".

**Test server wire protocol**
- Transport: files, polled every 15 ms.
  - Atomic writes: write `.tmp`, remove the target, rename; 100 retries 10 ms apart, then a direct write.
  - The client writes `cmd.tmp`, renames it to `cmd.json`, deletes the old `res.json`, then polls for `res.json` with a matching id.
- Request `{"op", "id", ...params}`. Response `{...results, id, ok, error?, uiMaxGapMs, cursor}`.
- `server.log` lines: `<tick> begin id=N op=X` and `<tick> finish id=N ok|ERR msg`.

| op | Params | Result / timing |
|---|---|---|
| `ping` | — | `pong: true` |
| `state` | — | `state`: the state JSON |
| `active_cel_screen` | — | `bounds` [x,y,w,h] of the active cel on screen, `scale` |
| `ui` | `all` (false), `maxDepth` (40) | `windows[]` tree, `cursor`, `screen`. Each node: cls, type, id?, text?, rect, screen, visible, enabled, selected?, focus?, capture?, mouse?, children? |
| `find` | text (exact), id (exact), cls (substring), nth; at least one | `matches[]` {cls, text, id, selected, enabled, rect}; visible widgets only |
| `cursor` | — | outside, none, arrow, arrowPlus, crosshair, forbidden, hand, scroll, move, sizeNS, sizeWE, sizeN/NE/E/SE/S/SW/W/NW, custom, ? |
| `mouse_move` | target | Two moves `stepMs` apart |
| `mouse_down`, `mouse_up` | target, button, mods | Two moves, then the press or release |
| `click`, `click_widget` | target, button, mods | Moves; press after 2×stepMs; release after 2×stepMs; `widget` {cls, text, rect} when a selector was used |
| `double_click` | same | Click, then a second press/release |
| `drag` | x1, y1, x2, y2, via [[x,y]…], steps (8 per segment), button, mods, stepMs | Press after 3×stepMs, interpolated moves, release after 3×stepMs |
| `wheel` | target, dx, dy, mods | After 2×stepMs |
| `key` | key, mods | Names: a–z, 0–9, space, `-`, `=`, `;`, f1–f12, enter/return, esc/escape, tab, backspace, delete/del, home, end, pageup, arrows, minus, equals. A single uppercase letter adds Shift |
| `type` | text | Each character down/up `stepMs` apart |
| `sleep` | ms | — |
| `screenshot` | path (required) | Taken after 80 ms; format from the extension; `{path, width, height, scale, saveResult}` |
| `lua` | code | output, luaErrors?, luaOk |
| `quit` | — | Normal close |
| `kill` | — | Hard exit, no reply |

**State JSON (version 1)**
- Generic part (this group):
  - `version`, `uiAvailable`;
  - `sprite` {width, height, frames, frame (0-based), filename} or null;
  - `layers[]` {name, kind (group/image/other), visible, editable, active, hasCel?, cel [x,y,w,h]?}, `activeLayer`;
  - `tool`, `toolbar` {tools[] {id, rect}, studioGroupVisible}.
- Easymetric part (group 1, as an extension provider):
  - `faces` keyed TOP..LEFT: {uv, base/texture/depth {opaque, sum, hash}, ghost {cols, rows}};
  - `hasSurfaces`, `hasDepthLayer`, `objects[]`, `modelSize`, `studio`.
  - **`studio.faces` is an array** in the code; UITEST.md describes it as keyed.
- `hash`: 16 lowercase hex digits of 64-bit FNV-1a over every pixel value in the rect, transparent included. Pixels outside the cel count as 0, and cel offsets are applied.
- All rects are in UI (logical) coordinates; screen pixels = value × scale.

## 4.4 Existing tests

- **`tests/ui/recorder_test.py`** (15 checks; `ASEPRITE_RECORD=1`, fresh user folder):
  - a session folder with `events.jsonl`, and `session_start` first;
  - `mouse_down` carries editor sprite coordinates; `drag` samples exist;
  - the stroke's `edit` appears;
  - key "B"; a wheel event; a `view` zoom change;
  - command `Flip` run from Lua;
  - a note "ghost was wrong" with context, entered through Ctrl+Alt+M and the dialog;
  - `shot` events point to real PNGs (signature checked), one with reason note;
  - `t` never decreases;
  - after toggling off, `recorder_off` is last and nothing follows.
- **`tests/ui/studio_selftest.py`** (T1–T9):
  - tree contains MainWindow;
  - after `setupSurfaces`: width 72, six faces, hasSurfaces, TOP uv [0,0,24,30];
  - studio open, six viewports > 50 px, header buttons found by name;
  - a real drag in the Top panel changes only the Top hash; Ctrl+Z restores it;
  - the Grid pop-up has "Confirm", and Cancel closes it;
  - the border cursor is `size*`, and dragging it widens column 0;
  - a screenshot > 10 KB is written;
  - the studio closes.
- **`tests/run_all.py`:** runs the headless Lua suites through `-b --script` and parses "TOTAL: N Passed, M Failed", then `check_golden.py`, then every `tests/ui/*_test.py` and `*selftest.py`.
- **Versions:** no automated tests exist.

## 4.5 Dependencies

- **C++:** json11, zlib (`compress2` and `crc32` for the recorder's own PNG writer), std::filesystem, threads, mutex and condition variable, and DbgHelp (Windows watchdog).
- **Rust:**

| Need | Crate | Licence | Allowed? |
|---|---|---|---|
| JSON | `serde` / `serde_json` (already in studio) | MIT/Apache | yes |
| PNG, zlib | `png`, `flate2` with the rust backend (already in codecs) | MIT/Apache | yes |
| Atomic writes | `tempfile` (already used) | MIT/Apache | yes |
| User directory | `dirs` or `directories` | MIT/Apache | yes |
| Local timestamps | `jiff` (Unlicense/MIT) or `chrono` (MIT/Apache) | | yes |
| Manifest locking (optional) | `fs4` | MIT/Apache | yes |
| Directory walk for pruning | `walkdir` | MIT/Unlicense | yes |
| UI tree and testing | `accesskit`, `egui_kittest` | MIT/Apache | yes |
| Content hashing | `sha2` | MIT/Apache | yes |
| Content hashing | `blake3` (CC0/Apache), `xxhash-rust` (BSL) | | **no** |
| File watching | `notify` | CC0 | **no**; poll instead |

- FNV-1a is written inline.
- Input injection: eframe `raw_input_hook`. Screenshots: `ViewportCommand::Screenshot`.
- There is no portable crate for walking another thread's stack; drop the watchdog or only log the stall.

## 4.6 Where it lands

- **New crate `pixelee-versions`** (depends on core and codecs):
  - manifest model and serde; atomic write; save, list, delete, load snapshot; thumbnail;
  - implement the documented rebuild-by-scan;
  - ideally over a byte-storage trait, so browser and Android hosts can use it (RULES §5).
- **Pixel diff:** a pure function in pixelee-core (or in versions).
- **pixelee-editor:**
  - the five version commands;
  - restore preferably as an undoable `Session::replace_sprite` after the auto-backup, **pending the user's decision**;
  - Open Copy as a new Session;
  - an observer stream: command executed, edit committed with label, site, tool and view changes.
- **pixelee-ui:** the Save Version and History windows with the three-panel diff; the Mark a Problem dialog; the Help menu items.
- **New crate `pixelee-recorder`** (filesystem and threads, no UI): schema, session dir and pruning, JSONL writer, PNG worker with a queue of 8, timing rules. pixelee-studio feeds it input events, screenshots and widget paths.
- **Test server:** a `uitest` feature of pixelee-studio (or `pixelee-testserver`):
  - keep the file protocol and op names so `uitest.py` and the tests carry over;
  - widget tree via AccessKit (role, name, bounds instead of C++ class names);
  - `lua` becomes `js` on Boa;
  - doc-state JSON generator in pixelee-editor, also reachable headless from the CLI.
- **Needs from the migration:**
  - ASE write and reload (exists: `Session::write_ase`, `Project`); PNG encoder (exists); frame flattening;
  - **undo labels** (missing); command dispatch with ids, params and hooks;
  - **revision counters** (`Session::dirty` uses deep equality, against RULES §4);
  - editor zoom and scroll, an active editor, and a document/tab list;
  - stable layer IDs, useful in the state JSON.

## 4.7 Size and tasks

**Lines:**

| Area | Lines |
|---|---|
| `version_store` | 667 |
| `cmd_version.cpp` (~530 of it UI) | 787 |
| `session_recorder` | 896 |
| `cmd_session_recorder` | 132 |
| `ui_test_server` (~120 of it the watchdog) | 898 |
| State JSON code in `cmd_easymetric` | ≈300 |
| `cmd_easymetric_state.h` | 29 |
| UI hooks | ≈50 |
| `uitest.py` | 264 |
| `summarize_session.py` | 161 |
| Tests | 288 |
| Docs | 186 |

Totals: ≈3.8K C++ and ≈710 Python.

**Tasks:**

| ID | Task | Depends on |
|---|---|---|
| V1 | pixelee-versions: manifest, save/list/delete, atomic write, scan-rebuild, thumbnail; corrupt/missing manifest, id rules, missing files | ASE write, PNG |
| V2 | Pixel diff and stats with fixtures: added, removed, modified, size mismatch, frame clamp | — |
| V3 | Editor commands and restore semantics: auto-backup, replace, open copy, untitled and dirty cases | V1, command dispatch, the restore decision |
| V4 | egui Save Version dialog and History window with diff panels and cache | V2, V3, pixelee-ui |
| R1 | Recorder core: schema, session dir, pruning, JSONL, PNG worker, throttling (testable with synthetic events) | — |
| R2 | Editor observer stream and undo labels | Command dispatch |
| R3 | Studio wiring: input capture, widget path, screenshots, Help items, Mark a Problem, prefs, env gating | R1, R2, pixelee-ui |
| T1 | Generic doc-state JSON + headless CLI output | Editor library |
| T2 | File-protocol server: polling, bad-JSON retry, steps, settle, uiMaxGapMs, log, ready file; ops ping/state/sleep/quit/kill/js | T1 |
| T3 | Input injection, AccessKit widget tree and find, screenshot op, ignore-native-input, cursor override | T2, egui |
| T4 | Port uitest.py, recorder_test, studio_selftest and run_all; add version tests | T3, R3, V4 |

---

# Open questions and ambiguous behaviour

**Cross-cutting**
1. **Provenance and reuse.** Can the user's Rust "Photoshop replica" (github.com/leeroyarin/Photoshop), which HANDOFF names as the origin of the Smart Object code, be reused under GPL-2.0-only? The new C++ test files carry the Aseprite EULA header, so they must be rewritten, not translated.
2. **Uncommitted aseprite2 work.** `panel_widgets.*`, the collapsible sections, `panel_ux_test.py` and some Model Studio changes are uncommitted. Are they in scope?
3. **Undo labels and atomicity.** Several original paths are not undoable: Lua smart-object setters, `refreshSmartObject`, the reload itself, and version restore, which destroys the history. RULES §2 favours making each one a single undoable edit. Confirm.
4. **Timing-sensitive tests** (5 ms throttle, 50 ms refine, Esc within 10 ms, one-second mtime waits) were verified only on Linux. Treat them as behaviour targets, not exact timings.

**Easymetric**
5. Black depth on both opposite faces pinches the volume at the centre. Intended, or should a minimum thickness be kept?
6. Should ghost on/off, per-panel grid, SX/SY, anim link and column link be persisted? They are in memory only today.
7. Should Pixelee match the two-undo-step normal panel drag (upstream), or use one step?
8. Must golden hashes match aseprite2 exactly? Recommendation: regenerate them.
9. `previewStats` always uses frame 0, while other actions take a frame. Should it take one too?
10. Live Sync re-bakes on every render. Should it be throttled?
11. Is PAINT_ON_PREVIEW (designed, never built) in scope? Are the bridge.lua 4-surface and 2.5D map dialogs out of scope?
12. Many studio strings are hard-coded rather than in en.ini. What is the localisation plan?
13. What should non-brush edits (rect, keyboard) target: Base or Texture?

**Smart Objects**
14. Convert to Smart Object does not copy tags, so tag states are unusable on converted objects. Intended?
15. Unpack to group keeps the smart-object property maps on the group and discards scale, rotation and flip. Should Rust strip the maps and rasterise the transform?
16. ClearCel holes persist (`had_cels`), but `challenger_m3_it4` asserts `#cels == #frames`. Which rule wins?
17. With scale ≠ 1, an angle within 0.001° of 0 is anchored top-left, but 0.002° switches to pivot anchoring and can jump. Acceptable?
18. Mtime is compared in whole seconds of local time (DST-sensitive). Should Rust use nanosecond mtime plus a content hash?
19. An `L` range cue ignores the tag's repeat count. Is that deliberate?
20. Two mapping properties exist with different case and nil handling, and "PingPong" silently becomes Loop. Unify them in the JS API?
21. Keep the two-form `setTransform`, chosen by argument type?
22. Canvas rotate and flip also change locked smart objects. Intended?
23. `RefreshSmartObject filename=` compares the raw path string, not the canonical path. Intended?
24. The tag-state help text says cues start at frame 1, but only a legacy first cue must.
25. `cmd::SetSmartObjectTransform` is dead code at HEAD. Assumed not to be ported.

**Multi-cel**
26. Move and the smart-object handles expand groups unconditionally, while commands and paint use the conditional rule. Unify?
27. Timeline Cut clears cels but never copies them to the clipboard. Is that the intended "Cut"?
28. Does a single clicked cel count as an enabled range? It changes routing: the SO Move handle is disabled and the active-layer tips are suppressed.
29. Should Pixelee preview every range cel live during a paint stroke, rather than only on release?
30. A multi-cel Move gives a smart object an integer offset, while the single SO Move handle uses a fractional delta. A scale-handle Move over smart objects ignores the scale.
31. Cut doesn't deduplicate normal linked cels but does deduplicate the background. Fill over a range never creates cels, but single-cel Fill does. With a visible mask, Flip and Rotate skip smart objects. Tilemaps are silently excluded from shift-wrap. Confirm each.

**Versions and recorder**
32. Restore semantics: match aseprite2 (close the document, lose undo, always dirty), or an undoable `replace_sprite`?
33. Implement the documented but missing features: rebuild-from-scan, timezone in `created`, newest-first list?
34. Is a `.versions` folder next to the document acceptable for browser and Android hosts?
35. Should Open Copy be read-only? Should the `ui=true` dialog be pre-filled with `note`? Should a restored `.png` document keep its `.png` filename?
36. Recorder privacy: typed text is recorded. Should pruning delete only folders that look like sessions? Should a dropped screenshot still log its `shot` event?
37. Recorder replay doesn't exist. Is it expected in the Rust port?
38. Test server: keep the file protocol or move to a socket? Add authentication, given `js`/`lua` is code execution? Keep the Windows hang watchdog?
39. Which `studio.faces` shape wins: the keyed object in UITEST.md or the array in the code? And `uitest.py` passes `--screen-scale`, which no source defines.
