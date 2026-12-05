// SPDX-License-Identifier: GPL-2.0-only

use crate::{Result, VERSION};
use pixelee_editor::{Document, Edit};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

pub fn run(
    path: &Path,
    filename: Option<&Path>,
    document: Option<&mut Document>,
    headless: bool,
    storage: BTreeMap<String, String>,
) -> Result<Option<Edit>> {
    let mut source = Vec::new();
    File::open(path)?
        .take(1024 * 1024 + 1)
        .read_to_end(&mut source)?;
    let filename = filename.map_or_else(Default::default, Path::to_string_lossy);
    let input = pixelee_scripting::Input {
        source: &source,
        sprite: document.as_deref().map(Document::sprite),
        filename: &filename,
        layer: document
            .as_deref()
            .filter(|_| !headless)
            .and_then(Document::layer),
        frame: document.as_deref().map_or(0, Document::frame),
        version: VERSION,
        headless,
        storage,
    };
    let sprite =
        pixelee_scripting::run(input).map_err(|error| format!("{}: {error}", path.display()))?;
    match (document, sprite) {
        (Some(document), Some(sprite)) => Ok(document.replace_sprite(sprite)?),
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_codecs::Project;
    use pixelee_core::{Depth, Image, Sprite};
    use std::fs;

    #[test]
    fn scripts_commit_once_and_failed_scripts_leave_the_session_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("edit.js");
        let image = Image::blank(4, 4, Depth::Rgba, 0).unwrap();
        let original = Sprite::from_image(image).unwrap();
        let mut document = Document::new(Project::new(original.clone()));

        fs::write(
            &path,
            r#"
            const image = app.activeImage;
            const color = app.pixelColor.rgba(211, 10, 9, 255);
            image.putPixel(0, 0, color);
            image.putPixel(1, 0, image.getPixel(0, 0));
            "#,
        )
        .unwrap();
        let edit = run(&path, None, Some(&mut document), true, BTreeMap::new())
            .unwrap()
            .unwrap();
        assert_eq!(edit.revision, 1);
        let image = document
            .sprite()
            .image(0, document.layer().unwrap())
            .unwrap();
        assert_eq!(image.pixel(0, 0), Some([211, 10, 9, 255].as_slice()));
        assert_eq!(image.pixel(1, 0), image.pixel(0, 0));
        let committed = document.sprite().clone();

        fs::write(
            &path,
            "app.activeImage.putPixel(0, 0, 0); throw new Error('stop');",
        )
        .unwrap();
        assert!(run(&path, None, Some(&mut document), true, BTreeMap::new()).is_err());
        assert_eq!(document.session().revision(), 1);
        assert_eq!(document.sprite(), &committed);

        assert!(document.undo().is_some());
        assert_eq!(document.sprite(), &original);
        assert!(document.undo().is_none());
        assert!(document.redo().is_some());
        assert_eq!(document.sprite(), &committed);
    }
}
