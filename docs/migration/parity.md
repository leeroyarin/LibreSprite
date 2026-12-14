# LibreSprite C++ parity inventory

Source baseline `1e88802b4` on `work`, reviewed on Windows. This records the legacy entry points and the Rust behavior visible in source. **Present** means there is a direct Rust operation or parser entry. **Partial** means the counterpart covers only a subset or a different entry point. **Missing** means the corresponding Rust operation was not found. **Dormant** means the legacy implementation is registered but its tool is hidden. Actual LibreSprite-to-Rust comparisons belong in [A06](tasks/A06.md) and the feature tasks.

| Area | Legacy source count | Registration authority |
| --- | ---: | --- |
| Commands | 141 | [Command IDs](../../src/app/commands/commands_list.h) and [factory creation](../../src/app/commands/commands.cpp) |
| Tools and inks | 23 active tools, 18 toolbox inks, five selectable paint inks | [Tool groups](../../data/gui.xml), [toolbox](../../src/app/tools/tool_box.cpp), [paint modes](../../src/app/tools/ink_type.cpp) |
| File and palette formats | 14 built-in handlers, two bundled script codecs, three standalone palette types | [File handlers](../../src/app/file), [script codecs](../../data/scripts/formats), [palette dispatch](../../src/app/file/palette_file.cpp) |
| Filters | 5 | [Filter commands](../../src/app/commands/filters) and [compiled implementations](../../src/filters/CMakeLists.txt) |
| Script API | 47 public symbols | [Script extensions](../../src/app/script/api), [bootstrap](../../src/app/script/app_scripting.cpp) |
| CLI | 33 options and 4 aliases | [AppOptions registrations](../../src/app/app_options.cpp), [option parser](../../src/base/program_options.cpp) |

## Commands

The command set comes from the `FOR_EACH_COMMAND` entries. Each has a matching `CommandFactory::create<Name>Command` definition. [Rust desktop](../../crates/pixelee-ui/src/desktop.rs) and [batch](../../crates/pixelee-studio/src/batch.rs) are the current Rust entry points. Layer and frame navigation by selecting a visible item differs from the legacy directional and tag-aware commands. `Home` means the legacy Home screen. `Share` hands a saved document to Android or the browser.

| Legacy IDs | Rust source status | Task |
| --- | --- | --- |
| `About` | Missing | [U06](tasks/U06.md) |
| `AddColor`, `SwitchColors` | Present | [U05](tasks/U05.md), adds the foreground color and swaps tool colors |
| `PaletteSize`, `SetPalette` | Partial | [E11](tasks/E11.md), [U05](tasks/U05.md), draft resizing and palette import are wired; standalone size dialog and presets remain open |
| `AdvancedMode`, `AlternateTimeline`, `AlternateTouchbar`, `AlternateToolbar`, `ShowExtras`, `ShowLayerEdges`, `ToggleFullscreen`, `ToggleTouchbar` | Missing | [U16](tasks/U16.md) |
| `AutocropSprite` | Partial | [E09](tasks/E09.md) |
| `BackgroundFromLayer`, `DuplicateLayer`, `FlattenLayers`, `LayerFromBackground`, `MergeDownLayer`, `RemoveLayer`, `NewLayerSet` | Missing | [E07](tasks/E07.md) |
| `Cancel`, `Exit` | Partial | [U15](tasks/U15.md) |
| `CanvasSize`, `CropSprite`, `DuplicateSprite`, `NewSpriteFromSelection`, `SpriteProperties`, `SpriteSize` | Missing | [E09](tasks/E09.md) |
| `CelProperties`, `ClearCel`, `FrameTagProperties`, `LinkCels`, `MoveCel`, `NewFrameTag`, `RemoveFrame`, `RemoveFrameTag`, `ReverseFrames`, `SetLoopSection`, `UnlinkCel` | Missing | [E08](tasks/E08.md) |
| `ChangeBrush`, `DiscardBrush`, `NewBrush` | Missing | [E15](tasks/E15.md) |
| `ChangeColor` | Partial | [E11](tasks/E11.md) |
| `ChangePixelFormat`, `ColorQuantization` | Missing | [E10](tasks/E10.md) |
| `Clear` | Missing | [U15](tasks/U15.md), [E05](tasks/E05.md), [E08](tasks/E08.md) |
| `CloseAllFiles`, `CloseFile`, `OpenInFolder`, `OpenWithApp`, `RepeatLastExport`, `SaveFileCopyAs` | Missing | [U09](tasks/U09.md) |
| `ColorCurve`, `ConvolutionMatrix`, `Despeckle`, `InvertColor`, `ReplaceColor` | Missing | [E12](tasks/E12.md) |
| `Copy`, `CopyMerged`, `Paste` | Partial | [E13](tasks/E13.md) |
| `CopyCel` | Missing | [E08](tasks/E08.md), [E13](tasks/E13.md) |
| `Cut` | Missing | [E13](tasks/E13.md) |
| `DeselectMask` | Present | [E05](tasks/E05.md) |
| `DeveloperConsole`, `Launch`, `Refresh`, `UndoHistory` | Missing | [U15](tasks/U15.md) |
| `DuplicateView`, `FullscreenPreview`, `GotoNextTab`, `GotoPreviousTab`, `GridSettings`, `Home`, `ScrollCenter`, `ShowGrid`, `ShowPixelGrid`, `SnapToGrid`, `TogglePreview` | Missing | [U07](tasks/U07.md) |
| `ExportSpriteSheet` | Partial | [A04](tasks/A04.md), [U06](tasks/U06.md) |
| `Eyedropper` | Partial | [F02](tasks/F02.md), [F09](tasks/F09.md), [U02](tasks/U02.md) |
| `Flip`, `Rotate` | Missing | [E06](tasks/E06.md), [E09](tasks/E09.md) |
| `FrameProperties`, `GotoFrame`, `NewFrame` | Partial | [E08](tasks/E08.md), [U03](tasks/U03.md) |
| `GotoFirstFrame`, `GotoLastFrame`, `GotoNextFrame`, `GotoNextFrameWithSameTag`, `GotoPreviousFrame`, `GotoPreviousFrameWithSameTag` | Missing | [E08](tasks/E08.md), [U03](tasks/U03.md) |
| `GotoNextLayer`, `GotoPreviousLayer` | Partial | [U04](tasks/U04.md), wrapping selection works; reference canvas flash and status feedback remain open |
| `LayerProperties` | Partial | [U04](tasks/U04.md), name, opacity and blend mode use Apply/Cancel; legacy user data and live preview remain open |
| `ImportSpriteSheet` | Missing | [A04](tasks/A04.md), [U06](tasks/U06.md) |
| `InstallScript`, `OpenScriptsFolder`, `RescanScripts` | Missing | [A08](tasks/A08.md) |
| `InvertMask`, `LoadMask`, `MaskAll`, `MaskByColor`, `MaskContent`, `ModifySelection`, `ReselectMask`, `SaveMask` | Missing | [E05](tasks/E05.md) |
| `KeyboardShortcuts` | Partial | [U08](tasks/U08.md) |
| `LayerVisibility` | Present | [U04](tasks/U04.md) |
| `NewLayer` | Partial | [E07](tasks/E07.md), [U04](tasks/U04.md), image and group creation are wired; legacy shortcut and named creation dialog remain open |
| `LoadPalette`, `SavePalette` | Partial | [A03](tasks/A03.md), [U05](tasks/U05.md), file workflows are wired; default-palette and preset variants remain open |
| `MoveMask` | Missing | [E06](tasks/E06.md) |
| `NewFile` | Partial | [U06](tasks/U06.md) |
| `OpenFile` | Present | [F05](tasks/F05.md), [U09](tasks/U09.md) |
| `Options` | Missing | [U08](tasks/U08.md) |
| `PaletteEditor` | Partial | [E11](tasks/E11.md), [U05](tasks/U05.md), draft editing with Apply/Cancel is wired; relative and per-channel edits across multiple picks remain open |
| `PasteText` | Missing | [E14](tasks/E14.md) |
| `PixelPerfectMode` | Missing | [E01](tasks/E01.md), [U02](tasks/U02.md) |
| `PlayAnimation` | Partial | [U03](tasks/U03.md) |
| `Redo`, `Undo` | Present | [F01](tasks/F01.md), [U01](tasks/U01.md) |
| `ResetSymmetry`, `SymmetryMode`, `TiledMode` | Missing | [E04](tasks/E04.md), [U02](tasks/U02.md) |
| `RunScript` | Partial | [F12](tasks/F12.md), [A07](tasks/A07.md), [A08](tasks/A08.md) |
| `SaveFile`, `SaveFileAs` | Partial | [F05](tasks/F05.md), [U09](tasks/U09.md) |
| `Scroll`, `Zoom` | Partial | [U07](tasks/U07.md) |
| `SelectTile`, `SelectionAsGrid` | Missing | [E05](tasks/E05.md), [U07](tasks/U07.md) |
| `SetColorSelector` | Partial | [U05](tasks/U05.md), spectrum, RGB wheel, RGB, HSV, gray and alpha controls are wired; RYB and harmony wheels remain open |
| `SetPaletteEntrySize` | Missing | [U05](tasks/U05.md) |
| `SetInkType`, `SetSameInk` | Missing | [E02](tasks/E02.md), [U02](tasks/U02.md) |
| `Share` | Missing | [U15](tasks/U15.md), [U10](tasks/U10.md), [U11](tasks/U11.md) |
| `ShowBrushPreview`, `ShowSelectionEdges` | Partial | [U16](tasks/U16.md) |
| `ShowOnionSkin` | Partial | [F09](tasks/F09.md), [U03](tasks/U03.md) |
| `Timeline` | Missing | [U03](tasks/U03.md) |

## Tools

Read `./tools/group/tool` in [gui.xml](../../data/gui.xml) to count active tools and exclude XML comments. The [Rust desktop canvas](../../crates/pixelee-ui/src/desktop.rs) provides rectangular selection, basic pencil and eraser gestures, an eyedropper, scrollable canvas, and zoom controls.

| Legacy IDs | Rust source status | Task |
| --- | --- | --- |
| `pencil` | Partial. Brush draws pixels with a fixed one-pixel workflow. | [F02](tasks/F02.md), [E01](tasks/E01.md) |
| `eraser` | Partial. Basic erasing, without the legacy replacement modes. | [F02](tasks/F02.md), [E02](tasks/E02.md) |
| `eyedropper` | Partial. Samples the composite, with legacy source and destination controls pending. | [F02](tasks/F02.md), [F09](tasks/F09.md) |
| `rectangular_marquee` | Partial. Rectangular selection with a limited mask workflow. | [F02](tasks/F02.md), [E05](tasks/E05.md) |
| `elliptical_marquee`, `lasso`, `polygonal_lasso`, `magic_wand` | Missing. No equivalent tools in the Rust toolbar. | [E05](tasks/E05.md) |
| `zoom`, `hand` | Partial. The view has zoom controls and scrolling; the dedicated tool workflows are pending. | [U07](tasks/U07.md) |
| `move` | Missing. Dedicated cel and selection movement pending. | [E06](tasks/E06.md) |
| `line` | Partial. Pencil interpolation draws short segments; the standalone line gesture is pending. | [E03](tasks/E03.md) |
| `spray`, `paint_bucket`, `curve`, `rectangle`, `filled_rectangle`, `ellipse`, `filled_ellipse`, `contour`, `polygon` | Missing. No equivalent tools in the Rust toolbar. | [E03](tasks/E03.md) |
| `blur`, `jumble` | Missing. Legacy drawing effects are pending. | [E02](tasks/E02.md) |

## Toolbox inks

Read the `m_inks[WellKnownInks::...]` keys and their string values in [tool_box.cpp](../../src/app/tools/tool_box.cpp). Inks are internal tool behaviors. The paint options below are a separate set of user-facing settings.

| Legacy IDs | Rust source status | Task |
| --- | --- | --- |
| `selection`, `paint`, `eraser` | Partial. Basic selection, paint and erase paths exist. | [F02](tasks/F02.md), [E02](tasks/E02.md), [E05](tasks/E05.md) |
| `paint_fg`, `paint_bg`, `paint_copy`, `paint_lock_alpha`, `shading`, `replace_fg_with_bg`, `replace_bg_with_fg`, `blur`, `jumble` | Missing. Dedicated ink variants are pending. | [E02](tasks/E02.md) |
| `pick_fg` | Partial. Rust picks the composite into one active paint color. | [F02](tasks/F02.md), [F09](tasks/F09.md) |
| `pick_bg` | Missing. No dedicated background-color pick gesture. | [F02](tasks/F02.md), [F09](tasks/F09.md) |
| `zoom`, `scroll` | Partial. The view has zoom controls and scrolling. | [U07](tasks/U07.md) |
| `move` | Missing. Dedicated cel and selection movement pending. | [E06](tasks/E06.md) |
| `slice` | Dormant. The legacy toolbar and shortcut are commented out; compatibility for stored slice data is tracked separately. | [A01](tasks/A01.md) |

## Selectable paint inks

The IDs are the cases returned by `ink_type_to_string_id` in [ink_type.cpp](../../src/app/tools/ink_type.cpp).

| Legacy IDs | Rust source status | Task |
| --- | --- | --- |
| `simple` | Partial. Basic painting exists; legacy mode semantics and selection remain to verify. | [E02](tasks/E02.md) |
| `alpha_compositing`, `copy_color`, `lock_alpha`, `shading` | Missing as selectable paint modes. | [E02](tasks/E02.md) |

## Built-in file handlers

Count `FileFormat::Regular` registrations and read each handler’s extensions and flags. The legacy [load path](../../src/app/file/file.cpp) tries fallback decoders for files without a recognized extension. Rust format dispatch is in [Project](../../crates/pixelee-codecs/src/lib.rs) and [raster codecs](../../crates/pixelee-codecs/src/raster.rs).

| Legacy registry key | Extensions | Rust source status | Task |
| --- | --- | --- | --- |
| `ase` | `.ase`, `.aseprite` | Partial. Editable projects with all three depths. Some edited chunks cannot be saved. | [A01](tasks/A01.md), [F05](tasks/F05.md) |
| `bmp`, `ico`, `jpg`, `qoi`, `tga` | `.bmp`, `.ico`, `.jpeg`, `.jpg`, `.qoi`, `.tga` | Present. Still-image read/write paths exist. Variant parity is pending, including multi-size ICO and JPEG quality controls. | [A02](tasks/A02.md), [F05](tasks/F05.md) |
| `png` | `.png` | Present. Read/write, including indexed and grayscale paths. A06 tracks fixture comparisons. | [A02](tasks/A02.md), [F05](tasks/F05.md), [A06](tasks/A06.md) |
| `pcx` | `.pcx` | Present. Dedicated reader and writer. Legacy variants need fixture coverage. | [A02](tasks/A02.md), [F05](tasks/F05.md) |
| `gif` | `.gif` | Partial. Animated read/write with a fixed repeat setting and limited export controls. | [A02](tasks/A02.md), [F05](tasks/F05.md) |
| `fli` | `.flc`, `.fli` | Partial. Read/write with indexed export. | [A02](tasks/A02.md), [F05](tasks/F05.md) |
| `webp` | `.webp` | Partial. Animated decode and still-image encode. | [A02](tasks/A02.md), [F05](tasks/F05.md) |
| `anim` | `.anim` + PNG sheet | Partial. Pixly pathname-based open and RGBA ungrouped export. Restart recovery remains open. | [F05](tasks/F05.md), [F11](tasks/F11.md) |
| `she` | No advertised extension | Missing. Legacy host image decoder used in fallback for unrecognized or empty extensions. | [A10](tasks/A10.md) |
| `extension` | `.aseprite-extension` | Partial. Optional archive extraction exists; legacy package install/registration is pending. | [A08](tasks/A08.md), [F07](tasks/F07.md) |

## Palette formats

The legacy [palette loader and saver](../../src/app/file/palette_file.cpp) advertise COL, GPL, and JASC PAL. ACT and HEX in A03 are planned additions outside this legacy baseline.

| Legacy IDs | Rust source status | Task |
| --- | --- | --- |
| `col`, `gpl`, `pal` | Missing. Standalone load/save workflows are pending. | [A03](tasks/A03.md) |
| Image registry fallback | Partial. Sprite decoders and palette data exist; palette import and swatch-image export need workflow coverage. | [A03](tasks/A03.md), [F05](tasks/F05.md) |

## Script file formats

The two [bundled script codecs](../../data/scripts/formats) declare extensions and load/save capabilities with `file.registerFormat`. The [legacy dynamic format adapter](../../src/app/file/script_file_format.cpp) permits further registrations.

| Legacy codec | Extensions | Rust source status | Task |
| --- | --- | --- | --- |
| PPM/PGM | `.ppm`, `.pgm` | Missing. Bundled read/write script needs the host codec protocol. | [A08](tasks/A08.md) |
| C Array | `.c`, `.h`, `.cpp`, `.hpp` | Missing. Bundled read/write script needs the host codec protocol. | [A08](tasks/A08.md) |
| ScriptFileFormat | Registered by a script | Missing. Dynamic format registration uses declared extensions and capabilities. | [A08](tasks/A08.md), [F05](tasks/F05.md) |

## Filters

These are the registered filter commands backed by the five implementations in [filters-lib](../../src/filters/CMakeLists.txt).

| Legacy IDs | Rust source status | Task |
| --- | --- | --- |
| `ColorCurve`, `ConvolutionMatrix`, `Despeckle`, `InvertColor`, `ReplaceColor` | Missing. Editor operations, target masks and previews are pending. `Despeckle` uses `MedianFilter` in C++. | [E12](tasks/E12.md), [U06](tasks/U06.md) |

## Script API

Count public `addClass` names, `globalThis` assignments, the four timer functions, and the bootstrap globals `LS` and `setEventHandler`. Deduplicate native and WASM registrations. The legacy `app.command`, `app.pixelColor` and `app.tools` properties alias registered objects. Internal bridge callbacks and property aliases are outside the public-symbol count. [Rust Boa host](../../crates/pixelee-scripting/src/lib.rs)

| Legacy IDs | Rust source status | Task |
| --- | --- | --- |
| `App`, `Cel`, `Command`, `Document`, `Image`, `Layer`, `Palette`, `PixelColor`, `Sprite` | Partial. Rust provides some equivalent instances through the current-document API. The legacy constructors and full members are pending. | [A07](tasks/A07.md), [F12](tasks/F12.md) |
| `app`, `ColorMode`, `command`, `storage` | Partial. Rust has an app facade, mode constants, one command and storage with a narrower API. A09 added `app.launch`, `app.yield`, `storage.save`, `storage.load` and `storage.fetch`. | [A07](tasks/A07.md), [A09](tasks/A09.md) |
| `pixelColor`, `sprite` | Partial. Equivalent objects are exposed through `app.pixelColor` and `app.activeSprite`. Global aliases are pending. | [A07](tasks/A07.md) |
| `Selection`, `setEventHandler` | Missing. Selection object and script event registration are pending. | [A07](tasks/A07.md) |
| `Button`, `CheckBox`, `Color`, `Dialog`, `Dropdown`, `Entry`, `ImageView`, `IntEntry`, `Label`, `LinkLabel`, `ListBox`, `PaletteListBox`, `Slider`, `TextBox` | Missing. Dialog and widget API objects are pending. | [A08](tasks/A08.md) |
| `File`, `file`, `Tools`, `tools` | Missing. Script format registration and scripted tools are pending. | [A08](tasks/A08.md) |
| `console` | Present. `log`, `verbose` and `assert` as in LibreSprite. | [A09](tasks/A09.md) |
| `fs`, `fetch`, `Headers`, `HTTPServer`, `Process`, `child_process`, `LS`, `setTimeout`, `setInterval`, `clearTimeout`, `clearInterval` | Present on the desktop and in batch, behind LibreSprite's per-script permissions. Desktop `fetch` runs the system `curl` program. `Process` exists only where the host runs processes. The browser and Android builds do not include scripting; a host without a capability gives LibreSprite's "not supported on this platform" errors. | [A09](tasks/A09.md) |

## CLI options

Names and aliases come from `m_po.add`, `.mnemonic` and `.alias` in [app_options.cpp](../../src/app/app_options.cpp). The legacy parser also accepts grouped short flags such as `-bv` and ignores macOS `-psn…` arguments. Rust [batch parsing](../../crates/pixelee-studio/src/batch.rs) has its own `-h` and `--` aliases or delimiters, plus `--thumbnail` and the main program’s `--extract-extension`. Those Rust additions are outside the legacy count.

| Legacy IDs | Rust source status | Task |
| --- | --- | --- |
| `--palette` | Missing. Legacy default palette option has no Rust flag. | [A03](tasks/A03.md), [A05](tasks/A05.md) |
| `--shell` | Missing. Legacy interactive script console has no Rust flag. A09 left it out: the host APIs are ready for it, and the entry point belongs to A05. | [A05](tasks/A05.md), [A09](tasks/A09.md) |
| `--debug` | Partial. Rust handles this like `--verbose`; the extra verbosity and desktop log behavior are pending. | [A05](tasks/A05.md) |
| `--script`, `--set` | Partial. Requires scripting for evaluation and has a narrower scripting and storage contract. | [A05](tasks/A05.md), [A07](tasks/A07.md), [F12](tasks/F12.md) |
| `--batch`, `--save-as`, `--scale`, `--shrink-to`, `--crop`, `--list-layers`, `--list-tags`, `--verbose`, `--help`, `--version` | Present in the parser. Verify ordering, output and exit behavior against LibreSprite. | [A05](tasks/A05.md), [A06](tasks/A06.md) |
| `--data`, `--format`, `--sheet`, `--sheet-width`, `--sheet-height`, `--sheet-type`, `--sheet-pack`, `--split-layers`, `--layer`, `--all-layers`, `--frame-tag`, `--frame-range`, `--ignore-empty`, `--border-padding`, `--shape-padding`, `--inner-padding`, `--trim`, `--filename-format` | Present in the parser. Verify sheet layout, metadata, filtering, padding and names against LibreSprite. | [A04](tasks/A04.md), [A05](tasks/A05.md), [A06](tasks/A06.md) |

### Legacy aliases

| Legacy IDs | Rust source status | Task |
| --- | --- | --- |
| `-b`, `-v`, `-?`, `--import-layer` | Present. Legacy aliases for `--batch`, `--verbose`, `--help` and `--layer` respectively. | [A05](tasks/A05.md) |

## Follow-up

The [migration board](../../MIGRATION.md#7-task-board) includes [script host APIs](tasks/A09.md), [content-based import](tasks/A10.md), [application and host commands](tasks/U15.md), and [layout and overlay commands](tasks/U16.md). A06 records reference fixtures as comparisons run. U14 uses the completed feature tickets and fixture results to make the cutover decision.
