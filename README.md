# Pixelee Studio

Pixelee Studio is a Rust pixel-art and animation editor in development. It uses the GPL-licensed LibreSprite fork as a compatibility reference for sprite files and batch workflows.

## Build and run

The repository pins its Rust toolchain with `rust-toolchain.toml`. Install [rustup](https://rustup.rs/) to manage that toolchain.

```sh
cargo run --locked -- --version
cargo run --locked -- --batch artwork.ase --save-as artwork.png
cargo run --locked -- --batch artwork.ase --sheet sheet.png --data sheet.json
cargo run --locked -- --thumbnail artwork.ase preview.png 192
```

The headless application reads and writes ASE and ASEPRITE, PNG, GIF, BMP, ICO, JPEG, QOI, TGA, WebP, PCX, FLI/FLC, and Pixly ANIM with a PNG sidecar. FLI/FLC export requires an indexed sprite. Pixly export requires an RGBA sprite with ungrouped layers. Run `--help` for batch export options.

```sh
cargo run --locked --features desktop -- artwork.ase
cargo run --locked --features scripting -- --batch artwork.ase --script edit.js --save-as edited.ase
cargo run --locked --features extensions -- --extract-extension theme.aseprite-extension theme
cargo test --locked --workspace --all-features
```

The desktop development build supports drawing, erasing, picking colors, rectangle selection, layers, animation playback, and undo/redo. The first launch imports supported LibreSprite profile files into the Pixelee Studio profile. The optional Boa host supports pixel edits, layer and cel access, and batch storage values. Script dialogs, custom codec registration, filesystem and network APIs, and the full LibreSprite command API still need to be ported.

The Rust and CMake builds coexist during the migration. The desktop and `extensions-7z` builds are development targets because their dependency graphs include Apache-2.0-only crates that need a licensing resolution before GPL-2.0-only distribution. The `extensions` build handles ZIP, TAR, and RAR archives. Android and browser builds still use the legacy pipeline. For the CMake reference build, use [INSTALL.md](INSTALL.md).

## Migration handoff

See the [Rust migration handoff](HANDOFF.md) for the plan, implementation status, verification, and remaining work.

## Code discovery

Graphify's Codex skill is included in `.codex/skills/graphify`. Install the CLI with `uv tool install graphifyy`, then run `graphify extract . --code-only` and `graphify cluster-only . --no-label --no-viz` to build the local code map. Run `graphify hook install` once to update the map after each commit, branch switch, merge and rebase. `.graphifyignore` leaves vendored `third_party/` code out of the map. Use `graphify query "<question>"` for code discovery and `graphify update .` after code changes. Generated files in `graphify-out/` are ignored by Git; this code-only setup needs no API key.

## History
LibreSprite originated as a fork of [Aseprite](https://www.aseprite.org), developed by [David Capello](https://github.com/dacap). Aseprite used to be distributed under the GNU General Public License version 2, but was moved to a proprietary license on [August 26th, 2016](https://github.com/aseprite/aseprite/commit/5ecc356a41c8e29977f8608d8826489d24f5fa6c).

This fork was made on the [last commit](https://github.com/aseprite/aseprite/commit/03be4aa23db465219962f4c62410f628e7392545) covered by the GPL version 2 license, and is now developed independently of Aseprite.

## LibreSprite upstream
As LibreSprite has a newly budding community, we need help building the infrastructure of our development, support, and news networks. If you would like to help, please make yourself known at our [Discord](https://discord.gg/95gbyU5) or [Matrix](https://matrix.to/#/%23libresprite:matrix.org), and checkout our guide on [contributing](CONTRIBUTING.md).

## Compiling
Don't worry, it isn't as hard as you might think! Just follow the instructions [here](INSTALL.md).

## Theming
Don't like the default look of LibreSprite? Don't panic, you can download from the LibreSprite [resources](https://libresprite.github.io/#!/resources) repo. 

## License
This program is distributed under the [GNU General Public License Version 2](LICENSE.txt).

## Credits
An ***enormous*** thank you to the original developers of [Aseprite](https://www.aseprite.org), without them and their original licensing this project wouldn’t exist. Additional shout-outs are given in the [list of contributors](CONTRIBUTORS.md). If you have submitted work to LibreSprite and would like to have your name on the list, please create a pull request or get in touch and we’ll make it happen.
