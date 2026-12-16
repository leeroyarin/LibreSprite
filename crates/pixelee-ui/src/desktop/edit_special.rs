// SPDX-License-Identifier: GPL-2.0-only

//! Fill and Stroke, New Layer via Copy and Cut, and Paste Special in the desktop editor.

use super::*;
use pixelee_core::{Brush, BrushType};
use pixelee_editor::commands::clipboard::{
    Clipboard, ClipboardContent, ClipboardImage, PasteTarget,
};

impl Editor {
    /// Fill (F) or Stroke (S) the selection with the foreground color. Stroke uses the active
    /// tool's brush, or the first tool brush when the active tool has none.
    pub(super) fn paint_selection(&mut self, stroke: bool) {
        self.finish_gesture();
        let color = self.colors.foreground();
        let result = if stroke {
            let brush = self.stroke_brush();
            self.doc_mut().editor.stroke_selection(color, &brush)
        } else {
            self.doc_mut().editor.fill_selection(color)
        };
        self.record_result(result);
    }

    fn stroke_brush(&mut self) -> Brush {
        let active = self.tool;
        let order = std::iter::once(active).chain((0..self.tools.len()).filter(|&i| i != active));
        for index in order {
            if let Some(brush) = self.tools[index].settings().brush {
                return brush.clone();
            }
        }
        Brush::new(BrushType::Circle, 1, 0)
    }

    /// New Layer via Copy (Ctrl+J) or via Cut (Ctrl+Shift+J). Cut pixels of a background layer
    /// take the background color.
    pub(super) fn new_layer_via(&mut self, cut: bool) {
        self.finish_gesture();
        let background = self.colors.background();
        let editor = &mut self.doc_mut().editor;
        editor.set_background_color(background);
        let result = if cut {
            editor.new_layer_via_cut()
        } else {
            editor.new_layer_via_copy()
        };
        self.record_result(result);
    }

    /// Pastes the clipboard image onto a new layer or reference layer, or with `None` opens it
    /// as a new sprite.
    pub(super) fn paste_special(&mut self, target: Option<PasteTarget>) {
        self.finish_gesture();
        let Some(image) = self.clipboard_image() else {
            return;
        };
        let content = match ClipboardImage::from_rgba(image) {
            Ok(content) => ClipboardContent::Image(content),
            Err(error) => {
                self.status = error.to_string();
                return;
            }
        };
        let Some(target) = target else {
            match content.to_sprite() {
                Ok(Some(sprite)) => self.push_document(Document::new(Project::new(sprite), None)),
                Ok(None) => {}
                Err(error) => self.status = error.to_string(),
            }
            return;
        };
        let mut clipboard = MemoryClipboard::default();
        clipboard.set(content);
        let result = self.doc_mut().editor.paste_from(&mut clipboard, target);
        self.record_result(result);
    }

    fn record_result(&mut self, result: pixelee_codecs::Result<Option<pixelee_editor::Edit>>) {
        match result {
            Ok(Some(edit)) => self.record_active_doc_edit(edit),
            Ok(None) => {}
            Err(error) => self.status = error.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_core::{Depth, Rect as SpriteRect};

    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];

    /// An editor with one saved 8×8 sprite whose only layer is blue, as a background layer
    /// when `background`.
    fn editor(background: bool) -> (Editor, tempfile::TempDir) {
        let mut image = Image::blank(8, 8, Depth::Rgba, 0).unwrap();
        image.fill_pixel(&BLUE);
        let mut sprite = Sprite::from_image(image).unwrap();
        if background {
            let layer = sprite.layers()[0].id();
            sprite.convert_to_background(layer, &BLUE).unwrap();
        }
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("edit.ase");
        Project::new(sprite).save(&file).unwrap();
        let editor = Editor::with_profile(vec![file], None, None, None, String::new());
        (editor, temp)
    }

    fn pixel(editor: &Editor, layer: LayerId, x: i32, y: i32) -> [u8; 4] {
        let sprite = editor.doc().editor.sprite();
        let (Some(cel), Some(image)) = (sprite.cel(0, layer), sprite.image(0, layer)) else {
            return [0; 4];
        };
        let (u, v) = (x - i32::from(cel.x), y - i32::from(cel.y));
        u16::try_from(u)
            .ok()
            .zip(u16::try_from(v).ok())
            .and_then(|(u, v)| image.pixel(u, v))
            .map_or([0; 4], |pixel| pixel.try_into().unwrap())
    }

    fn select(editor: &mut Editor, x: i32, y: i32, w: u16, h: u16) {
        editor
            .doc_mut()
            .editor
            .set_selection(Some(SpriteRect { x, y, w, h }));
    }

    #[test]
    fn edit_menu_fills_and_strokes_the_selection() {
        let (mut editor, _temp) = editor(false);
        let layer = editor.doc().editor.layer().unwrap();
        assert!(!editor.command_available(Command::FillSelection));
        assert!(!editor.command_available(Command::StrokeSelection));
        select(&mut editor, 2, 2, 4, 4);
        assert!(editor.command_available(Command::FillSelection));
        assert!(editor.command_available(Command::StrokeSelection));

        editor.colors.set_foreground(RED);
        editor.dispatch(Command::FillSelection, None);
        assert_eq!(pixel(&editor, layer, 3, 3), RED);
        assert_eq!(pixel(&editor, layer, 1, 1), BLUE);
        editor.dispatch(Command::Undo, None);
        assert_eq!(pixel(&editor, layer, 3, 3), BLUE);

        // Stroke uses the active tool's brush: a 3 pixel square on the last brush tool reaches
        // one pixel outside, while the first brush tool keeps a 1 pixel brush.
        let with_brush: Vec<usize> = (0..editor.tools.len())
            .filter(|&i| editor.tools[i].settings().brush.is_some())
            .collect();
        let (first, last) = (with_brush[0], *with_brush.last().unwrap());
        assert_ne!(first, last);
        *editor.tools[first].settings().brush.unwrap() = Brush::new(BrushType::Circle, 1, 0);
        *editor.tools[last].settings().brush.unwrap() = Brush::new(BrushType::Square, 3, 0);
        editor.tool = last;
        editor.colors.set_foreground(GREEN);
        editor.dispatch(Command::StrokeSelection, None);
        assert_eq!(pixel(&editor, layer, 1, 1), GREEN);
        assert_eq!(pixel(&editor, layer, 0, 0), BLUE);
        editor.dispatch(Command::Undo, None);

        // A tool without a brush borrows the first tool brush, here 1 pixel: only the edge.
        let bucket = editor
            .tools
            .iter_mut()
            .position(|tool| tool.settings().brush.is_none())
            .unwrap();
        editor.tool = bucket;
        editor.dispatch(Command::StrokeSelection, None);
        assert_eq!(pixel(&editor, layer, 1, 1), BLUE);
        assert_eq!(pixel(&editor, layer, 2, 2), GREEN);
        assert_eq!(pixel(&editor, layer, 3, 3), BLUE);
    }

    #[test]
    fn edit_menu_makes_layers_via_copy_and_cut() {
        let (mut editor, _temp) = editor(true);
        let source = editor.doc().editor.layer().unwrap();
        assert!(editor.command_available(Command::NewLayerViaCopy));
        assert!(editor.command_available(Command::NewLayerViaCut));
        select(&mut editor, 1, 1, 2, 2);

        editor.dispatch(Command::NewLayerViaCopy, None);
        let copy = editor.doc().editor.layer().unwrap();
        assert_ne!(copy, source);
        assert_eq!(editor.doc().editor.sprite().layers().len(), 2);
        assert_eq!(pixel(&editor, copy, 1, 1), BLUE);
        assert_eq!(pixel(&editor, source, 1, 1), BLUE);

        // Cutting a background layer leaves the background color behind.
        editor.colors.set_background(GREEN);
        editor.doc_mut().editor.set_layer(source);
        editor.dispatch(Command::NewLayerViaCut, None);
        let cut = editor.doc().editor.layer().unwrap();
        assert_ne!(cut, copy);
        assert_eq!(editor.doc().editor.sprite().layers().len(), 3);
        assert_eq!(pixel(&editor, cut, 2, 2), BLUE);
        assert_eq!(pixel(&editor, source, 2, 2), GREEN);
        assert_eq!(pixel(&editor, source, 0, 0), BLUE);
    }

    #[test]
    fn paste_special_commands() {
        let (mut editor, _temp) = editor(false);
        let documents = editor.documents.len();

        // An empty clipboard does nothing.
        editor.dispatch(Command::PasteAsNewSprite, None);
        editor.dispatch(Command::PasteAsNewLayer, None);
        assert_eq!(editor.documents.len(), documents);
        assert_eq!(editor.doc().editor.sprite().layers().len(), 1);

        let mut image = Image::blank(3, 2, Depth::Rgba, 0).unwrap();
        image.fill_pixel(&RED);
        editor.clipboard = Some(image);

        editor.dispatch(Command::PasteAsNewLayer, None);
        let sprite = editor.doc().editor.sprite();
        assert_eq!(sprite.layers().len(), 2);
        let pasted = editor.doc().editor.layer().unwrap();
        assert!(!sprite.layer(pasted).unwrap().is_reference());
        assert!(sprite.cel(0, pasted).is_some());

        editor.dispatch(Command::PasteAsNewReferenceLayer, None);
        let reference = editor.doc().editor.layer().unwrap();
        assert!(
            editor
                .doc()
                .editor
                .sprite()
                .layer(reference)
                .unwrap()
                .is_reference()
        );

        editor.dispatch(Command::PasteAsNewSprite, None);
        assert_eq!(editor.documents.len(), documents + 1);
        let sprite = editor.doc().editor.sprite();
        assert_eq!((sprite.width, sprite.height), (3, 2));
        assert_eq!(sprite.layers().len(), 1);
    }
}
