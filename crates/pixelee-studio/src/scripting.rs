// SPDX-License-Identifier: GPL-2.0-only

use crate::{Result, VERSION};
use pixelee_codecs::Project;
use pixelee_core::Sprite;
use pixelee_editor::commands::smart_object::{SmartTransform, TransformFields, TransformScope};
use pixelee_editor::smart_object::{NativeFiles, SourceCache, Sources};
use pixelee_editor::tools::Brush;
use pixelee_editor::{Document, Edit};
use pixelee_scripting::{EditHost, RangeEdit, RangeRequest};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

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
    let name = path.display().to_string();
    run_source(&source, &name, filename, document, headless, storage, None)
}

/// Runs script `source`, named `name` in errors, on `document` as one undo
/// step. `console` receives each console line instead of standard output.
pub fn run_source(
    source: &[u8],
    name: &str,
    filename: Option<&Path>,
    document: Option<&mut Document>,
    headless: bool,
    storage: BTreeMap<String, String>,
    console: Option<pixelee_scripting::Console>,
) -> Result<Option<Edit>> {
    let edits = StudioEdits {
        cache: SourceCache::new(),
        folder: filename.and_then(Path::parent).map(Path::to_path_buf),
    };
    let range = document.as_deref().and_then(Document::range).cloned();
    let filename = filename.map_or_else(Default::default, Path::to_string_lossy);
    let input = pixelee_scripting::Input {
        source,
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
    let hooks = pixelee_scripting::Hooks {
        range,
        edits: Some(Box::new(edits)),
        console,
    };
    let sprite = pixelee_scripting::run_with_hooks(input, &[], hooks)
        .map_err(|error| format!("{name}: {error}"))?;
    match (document, sprite) {
        (Some(document), Some(sprite)) => Ok(document.replace_sprite(sprite)?),
        _ => Ok(None),
    }
}

/// Runs a script's range edits with the editor's range commands, on a
/// scratch document holding the script's sprite.
struct StudioEdits {
    cache: SourceCache,
    /// The folder of the document's file, where Smart Object sources resolve.
    folder: Option<PathBuf>,
}

impl EditHost for StudioEdits {
    fn edit_range(
        &mut self,
        request: RangeRequest<'_>,
    ) -> std::result::Result<Option<Sprite>, String> {
        let RangeRequest {
            sprite,
            range,
            layer,
            frame,
            edit,
        } = request;
        let mut document = Document::new(Project::new(sprite.clone()));
        if let Some(layer) = layer {
            document.set_layer(layer);
        }
        document.set_frame(frame);
        let sources = Sources {
            cache: &mut self.cache,
            files: &NativeFiles,
            host_folder: self.folder.as_deref(),
        };
        // A zero turn or a unit scale changes nothing, as a handle drag
        // that ends where it began.
        if matches!(edit, &RangeEdit::Rotate(d) if d == 0.0)
            || matches!(edit, &RangeEdit::Scale(r) if r == 1.0)
        {
            return Ok(None);
        }
        let smart = |change| (TransformScope::Range(range), change);
        let session = document.session_mut();
        let result = match edit {
            &RangeEdit::Move { dx, dy } => session
                .move_range(range, layer, frame, dx, dy, None)
                .map(drop),
            &RangeEdit::Cut { background } => session.cut_range(range, background).map(drop),
            &RangeEdit::Clear { background } => session.clear_range(range, background).map(drop),
            &RangeEdit::Fill(color) => session.fill_range(range, color).map(drop),
            &RangeEdit::Stroke(color) => session.stroke_range(range, color).map(drop),
            &RangeEdit::Shift { dx, dy } => session.shift_range(range, dx, dy).map(drop),
            &RangeEdit::Flip { flip, background } => session
                .flip_range_with_sources(range, flip, background, sources)
                .map(drop),
            &RangeEdit::Rotate(degrees) => session
                .rotate_range_with_sources(range, degrees, sources)
                .map(drop),
            &RangeEdit::Scale(ratio) => {
                let (scope, change) = smart(SmartTransform::Scale(ratio));
                session
                    .transform_smart_objects(scope, change, sources)
                    .map(drop)
            }
            RangeEdit::Transform(fields) => {
                let (scope, change) = smart(SmartTransform::Fields(TransformFields {
                    reset: fields.reset,
                    angle: fields.angle,
                    scale_x: fields.scale_x,
                    scale_y: fields.scale_y,
                    flip_h: fields.flip_h,
                    flip_v: fields.flip_v,
                }));
                session
                    .transform_smart_objects(scope, change, sources)
                    .map(drop)
            }
            RangeEdit::Paint { points, color } => {
                document.set_range(Some(range.clone()));
                paint(&mut document, points, *color)
            }
        };
        result.map_err(|error| error.to_string())?;
        Ok((document.session().revision() > 0).then(|| document.sprite().clone()))
    }
}

/// A pencil stroke through `points`, replayed by the document on its range.
fn paint(
    document: &mut Document,
    points: &[(u16, u16)],
    color: pixelee_core::Rgba,
) -> pixelee_codecs::Result<()> {
    let mut pencil = Brush::pencil();
    let (first, rest) = points.split_first().expect("a stroke has a point");
    document.press(&mut pencil, *first, color)?;
    for &point in rest {
        document.drag(&mut pencil, point, color)?;
    }
    document.release(&mut pencil, color)?;
    Ok(())
}

#[cfg(test)]
mod range_e2e;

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

    fn decode_png_data_url(url: &str) -> Vec<u8> {
        let b64 = url
            .strip_prefix("data:image/png;base64,")
            .expect("png data URL prefix");
        let mut out = Vec::new();
        let mut quad = [0_u8; 4];
        let mut count = 0usize;
        let mut pad = 0usize;
        for byte in b64.bytes() {
            if byte == b'=' {
                pad += 1;
                quad[count] = 0;
            } else {
                quad[count] = match byte {
                    b'A'..=b'Z' => byte - b'A',
                    b'a'..=b'z' => byte - b'a' + 26,
                    b'0'..=b'9' => byte - b'0' + 52,
                    b'+' => 62,
                    b'/' => 63,
                    other => panic!("unexpected base64 byte {other}"),
                };
            }
            count += 1;
            if count == 4 {
                out.push((quad[0] << 2) | (quad[1] >> 4));
                if pad < 2 {
                    out.push((quad[1] << 4) | (quad[2] >> 2));
                }
                if pad < 1 {
                    out.push((quad[2] << 6) | quad[3]);
                }
                count = 0;
                pad = 0;
            }
        }
        out
    }

    #[test]
    fn image_get_png_data_decodes_pixel_exact_through_png_codec() {
        use pixelee_core::PaletteEntry;

        // 1. Multi-block DEFLATE (>65535 raw scanline bytes: 130x130 RGBA = 67,730 bytes).
        let mut large = Image::blank(130, 130, Depth::Rgba, 0).unwrap();
        for y in 0..130_u16 {
            for x in 0..130_u16 {
                large.set_pixel(x, y, &[(x & 0xff) as u8, (y & 0xff) as u8, 42, 255]);
            }
        }
        let sprite = Sprite::from_image(large.clone()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let script_path = dir.path().join("png_roundtrip.js");
        fs::write(
            &script_path,
            "storage.set(app.activeImage.getPNGData(), 'png');",
        )
        .unwrap();
        let source = fs::read(&script_path).unwrap();
        let mut doc = Document::new(Project::new(sprite));
        let edited = pixelee_scripting::run(pixelee_scripting::Input {
            source: &source,
            sprite: Some(doc.sprite()),
            filename: "png_roundtrip.js",
            layer: doc.layer(),
            frame: 0,
            version: VERSION,
            headless: true,
            storage: BTreeMap::new(),
        })
        .unwrap()
        .unwrap();
        assert_eq!(edited.image(0, edited.layers()[0].id()).unwrap(), &large);

        // Extract the data URL via a script that stores it in a layer name (cross-boundary check)
        // or verify via storage + sprite together:
        let out_layer_script = br#"
            const url = app.activeImage.getPNGData();
            sprite.layer(0).name = url;
        "#;
        let out_sprite = pixelee_scripting::run(pixelee_scripting::Input {
            source: out_layer_script,
            sprite: Some(doc.sprite()),
            filename: "png_large.js",
            layer: doc.layer(),
            frame: 0,
            version: VERSION,
            headless: true,
            storage: BTreeMap::new(),
        })
        .unwrap()
        .unwrap();
        let png_bytes = decode_png_data_url(out_sprite.layers()[0].name());
        let decoded = Project::from_bytes("png", png_bytes).unwrap();
        let decoded_img = decoded
            .sprite
            .image(0, decoded.sprite.layers()[0].id())
            .unwrap();
        assert_eq!(decoded_img, &large);

        // 2. Grayscale + Indexed transparent/background through PNG codec.
        let mut idx = Sprite::empty(2, 1, Depth::Indexed).unwrap();
        idx.append_frame(100).unwrap();
        let layer = idx.add_layer(pixelee_core::Layer::image("Idx"), 0).unwrap();
        idx.set_palette(
            0,
            vec![
                PaletteEntry {
                    color: [10, 20, 30, 255],
                    name: None,
                },
                PaletteEntry {
                    color: [200, 100, 50, 255],
                    name: None,
                },
            ],
        );
        let mut idx_img = Image::blank(2, 1, Depth::Indexed, 0).unwrap();
        idx_img.set_pixel(1, 0, &[1]);
        idx.set_cel(0, layer, pixelee_core::Cel::image(idx_img))
            .unwrap();
        let idx_out = pixelee_scripting::run(pixelee_scripting::Input {
            source: br#"sprite.layer(0).name = app.activeImage.getPNGData();"#,
            sprite: Some(&idx),
            filename: "png_idx.js",
            layer: Some(layer),
            frame: 0,
            version: VERSION,
            headless: true,
            storage: BTreeMap::new(),
        })
        .unwrap()
        .unwrap();
        let decoded_idx =
            Project::from_bytes("png", decode_png_data_url(idx_out.layers()[0].name())).unwrap();
        let rendered_idx = decoded_idx.sprite.render(0, None, false).unwrap();
        assert_eq!(rendered_idx.pixel(0, 0), Some([0, 0, 0, 0].as_slice()));
        assert_eq!(
            rendered_idx.pixel(1, 0),
            Some([200, 100, 50, 255].as_slice())
        );

        // 3. Grayscale image through PNG codec.
        let mut gray_img = Image::blank(2, 1, Depth::Grayscale, 0).unwrap();
        gray_img.set_pixel(0, 0, &[120, 255]);
        gray_img.set_pixel(1, 0, &[200, 128]);
        let gray = Sprite::from_image(gray_img).unwrap();
        let gray_out = pixelee_scripting::run(pixelee_scripting::Input {
            source: br#"sprite.layer(0).name = app.activeImage.getPNGData();"#,
            sprite: Some(&gray),
            filename: "png_gray.js",
            layer: Some(gray.layers()[0].id()),
            frame: 0,
            version: VERSION,
            headless: true,
            storage: BTreeMap::new(),
        })
        .unwrap()
        .unwrap();
        let decoded_gray =
            Project::from_bytes("png", decode_png_data_url(gray_out.layers()[0].name())).unwrap();
        let rendered_gray = decoded_gray.sprite.render(0, None, false).unwrap();
        assert_eq!(
            rendered_gray.pixel(0, 0),
            Some([120, 120, 120, 255].as_slice())
        );
        assert_eq!(
            rendered_gray.pixel(1, 0),
            Some([200, 200, 200, 128].as_slice())
        );
        let _ = &mut doc;
    }
}
