# A07 scripting data API coverage

[Task card](../tasks/A07.md) · [Scripting runtime](../../../crates/pixelee-scripting/src/lib.rs) · [Sprite/data bindings](../../../crates/pixelee-scripting/src/sprite.rs) · [Commands](../../../crates/pixelee-scripting/src/command.rs) · [Storage](../../../crates/pixelee-scripting/src/storage.rs)

| Feature / branch | Passing test |
| --- | --- |
| Frozen `ColorMode` constants, constructors (`App`, `Sprite`, `PixelColor`, `Selection`, `Command`), non-constructible guards (`Document`, `Layer`, `Cel`, `Frame`, `Image`, `Palette`), global aliases (`sprite`, `pixelColor`, `command`), `activeDocument.close()` | `api::globals_constructors_and_colormode_freeze` |
| `PixelColor` / `app.pixelColor` (`rgba` default alpha 255, `graya` default alpha 255, channel extractors) | `api::pixel_color_rgba_and_graya_defaults_and_channels` |
| `Sprite` (`width`/`height` setters, `resize`, `crop`, `colorMode`, `filename`, `layer`, explicit file-host error on `save`/`saveAs`/`loadPalette`), `Layer` getters/setters (`name`, `isVisible`, `isEditable`, `opacity`, flags, `celCount`, `cel`, `createCel`), `Cel` getters/setters (`x`, `y`, `zIndex`, `opacity`, `setPosition`), `Image` (`getPixel`, `putPixel`, `clear`, `getImageData`, `putImageData`, `getPNGData`), `Palette` (`length` resize, `get`, variadic `set`) | `api::sprite_layer_cel_image_and_palette_mutations` |
| `Frame` & `Tag` APIs (`addFrame`, `frame(i).duration`, `removeFrame`, `addTag`, `tag(i)`, `removeTag`) and `Command` (`setParameter`, `clearParameters`, `info`, `NewFile`, `NewLayer`, `DuplicateLayer`, `RemoveLayer`, `NewFrame`, `RemoveFrame`, `Goto*Frame`, `ChangePixelFormat`, `MaskAll`, `DeselectMask`) | `api::frame_tag_and_command_apis` |
| `Selection` (`select`, `selectAll`, `deselect`, `reselect`, `invert`, `contains`, `bounds`), `storage` (`get` null-on-missing, `set(value, key, domain?)`, domain normalization & CLI seeding, `unload`, `decodeBase64`), and events (`onEvent` auto-registration, `"init"`, multi-arg event dispatch) | `api::selection_storage_and_event_handler_apis` |
| Explicit `setEventHandler` priority over `onEvent` and rollback on uncaught `"init"` error | `api::explicit_set_event_handler_wins_over_on_event_and_errors_roll_back` |
| `app.critical`, nested `app.transaction` rollback preserving outer edits, and async transaction rejection | `api::nested_transactions_critical_and_rollback` |
| Bundled LibreSprite reference scripts (`Random.js`, `white_to_alpha.js`, `outline.js` on multi-frame RGBA and Indexed) | `api::reference_scripts_random_white_to_alpha_and_outline` |
| Studio editor session bridge: one undo step per successful script, rollback on exception, CLI `--set`/`--script` parity | `pixelee_studio::scripting::tests::scripts_commit_once_and_failed_scripts_leave_the_session_intact`, `batch::scripts_receive_storage_and_edit_native_sprite_pixels` |
| `Command::NewFile` initial cel, `"color-mode"`, `"background"` (`transparent`/`white`/`black`), and invalid parameter guards | `api::new_file_creates_initial_cel_and_supports_color_mode_and_background_options` |
| Group layers, linked-cel read/write through source, indexed PNG encoding, boundary errors, and URL-safe/invalid/malformed-padding/array `storage` cases | `api::group_layers_linked_cels_and_edge_cases` |
| Script size limit, promise rejection/pending errors (including async `onEvent`), no-sprite transaction guard, and structural (`NewLayer`/`NewFrame`) transaction rollback | `api::error_paths_limits_promises_and_transaction_rollback_of_structure` |
| `image.getPNGData()` CRC32/Adler-32/multi-block DEFLATE (>65KB) and RGBA/Indexed PNG round-trip decode via `pixelee-codecs` | `pixelee_studio::scripting::tests::image_get_png_data_decodes_pixel_exact_through_png_codec` |
