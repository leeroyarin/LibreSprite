# Pixelee Studio browser frontend

Install the target and the wasm-bindgen CLI version pinned by this crate, build the Rust editor, and generate the browser bindings from the repository root.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
cargo build --locked -p pixelee-web --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir crates/pixelee-web/web/pkg target/wasm32-unknown-unknown/release/pixelee_web.wasm
python -m http.server 8000 --directory crates/pixelee-web/web
```

Open http://127.0.0.1:8000. The browser file picker reads sprite bytes locally. Use the pencil and the undo and redo controls, then download an editable ASE file. Open that download with the same picker to resume editing. The browser host currently presents the first frame and the editor's default editable layer. Files and edits live on the device. The host does not upload them or automatically persist unsaved edits.
