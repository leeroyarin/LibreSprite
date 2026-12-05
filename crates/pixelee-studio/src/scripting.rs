// SPDX-License-Identifier: GPL-2.0-only

use crate::{Result, VERSION};
use pixelee_core::Sprite;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

pub fn run(
    path: &Path,
    filename: Option<&Path>,
    sprite: Option<&Sprite>,
    layer: Option<u16>,
    frame: u16,
    headless: bool,
    storage: BTreeMap<String, String>,
) -> Result<Option<Sprite>> {
    let mut source = Vec::new();
    File::open(path)?
        .take(1024 * 1024 + 1)
        .read_to_end(&mut source)?;
    let filename = filename.map_or_else(Default::default, Path::to_string_lossy);
    let input = pixelee_scripting::Input {
        source: &source,
        sprite,
        filename: &filename,
        layer,
        frame,
        version: VERSION,
        headless,
        storage,
    };
    pixelee_scripting::run(input).map_err(|error| format!("{}: {error}", path.display()).into())
}
