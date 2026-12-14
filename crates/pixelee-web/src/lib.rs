// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{Depth, Rect, Rgba, Sprite};
use pixelee_editor::{Document, Edit, Feedback, Region, tools::Brush};
use std::collections::VecDeque;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct BrowserEditor {
    document: Document,
    pencil: Brush,
    dirty_regions: VecDeque<Rect>,
}

#[wasm_bindgen]
pub struct CanvasPatch {
    area: Rect,
    bytes: Vec<u8>,
}

#[wasm_bindgen]
impl CanvasPatch {
    pub fn x(&self) -> i32 {
        self.area.x
    }
    pub fn y(&self) -> i32 {
        self.area.y
    }
    pub fn width(&self) -> u16 {
        self.area.w
    }
    pub fn height(&self) -> u16 {
        self.area.h
    }
    pub fn rgba(&self) -> Vec<u8> {
        self.bytes.clone()
    }
}

#[wasm_bindgen]
impl BrowserEditor {
    pub fn blank() -> Result<BrowserEditor, String> {
        let sprite = Sprite::blank(32, 32, Depth::Rgba).map_err(|error| error.to_string())?;
        Ok(Self::from_project(Project::new(sprite)))
    }

    pub fn open(extension: &str, bytes: Vec<u8>) -> Result<BrowserEditor, String> {
        let project = Project::from_bytes(extension, bytes).map_err(|error| error.to_string())?;
        Ok(Self::from_project(project))
    }

    pub fn width(&self) -> u16 {
        self.document.sprite().width
    }
    pub fn height(&self) -> u16 {
        self.document.sprite().height
    }
    pub fn modified(&self) -> bool {
        self.document.session().dirty()
    }

    pub fn start_stroke(&mut self, x: u16, y: u16, rgb: u32) -> Result<(), String> {
        let feedback = self.document.press(&mut self.pencil, (x, y), color(rgb));
        self.record_feedback(feedback)
    }

    pub fn move_stroke(&mut self, x: u16, y: u16, rgb: u32) -> Result<(), String> {
        let feedback = self.document.drag(&mut self.pencil, (x, y), color(rgb));
        self.record_feedback(feedback)
    }

    pub fn end_stroke(&mut self, rgb: u32) -> Result<(), String> {
        let feedback = self.document.release(&mut self.pencil, color(rgb));
        self.record_feedback(feedback)
    }

    pub fn cancel_stroke(&mut self) {
        if let Some(edit) = self.document.cancel() {
            self.record(edit);
        }
    }

    pub fn undo(&mut self) {
        if let Some(edit) = self.document.undo() {
            self.record(edit);
        }
    }

    pub fn redo(&mut self) {
        if let Some(edit) = self.document.redo() {
            self.record(edit);
        }
    }

    pub fn encode_ase(&mut self) -> Result<Vec<u8>, String> {
        self.document.finish();
        self.document
            .session()
            .to_bytes("ase")
            .map(|file| file.primary)
            .map_err(|error| error.to_string())
    }

    pub fn take_patch(&mut self) -> Result<Option<CanvasPatch>, String> {
        let Some(area) = self.dirty_regions.pop_front() else {
            return Ok(None);
        };
        let image = self
            .document
            .sprite()
            .render_region_with_reference(self.document.frame(), None, false, area, true)
            .map_err(|error| error.to_string())?;
        Ok(Some(CanvasPatch {
            area,
            bytes: image.to_bytes(),
        }))
    }
}

impl BrowserEditor {
    fn from_project(project: Project) -> Self {
        let bounds = Rect {
            x: 0,
            y: 0,
            w: project.sprite.width,
            h: project.sprite.height,
        };
        Self {
            document: Document::new(project),
            pencil: Brush::pencil(),
            dirty_regions: VecDeque::from([bounds]),
        }
    }

    fn record_feedback(
        &mut self,
        feedback: pixelee_codecs::Result<Feedback>,
    ) -> Result<(), String> {
        for edit in feedback.map_err(|error| error.to_string())?.edits {
            self.record(edit);
        }
        Ok(())
    }

    fn record(&mut self, edit: Edit) {
        let width = self.width();
        let height = self.height();
        let area = match edit.region {
            Region::Metadata => return,
            Region::Frame { frame, .. } if frame != self.document.frame() => return,
            Region::Frame { area, .. } | Region::AllFrames { area } => area,
            Region::Document => {
                self.dirty_regions.clear();
                Rect {
                    x: 0,
                    y: 0,
                    w: width,
                    h: height,
                }
            }
        };
        let left = area.x.clamp(0, i32::from(width));
        let top = area.y.clamp(0, i32::from(height));
        let right = area
            .x
            .saturating_add(i32::from(area.w))
            .clamp(0, i32::from(width));
        let bottom = area
            .y
            .saturating_add(i32::from(area.h))
            .clamp(0, i32::from(height));
        if right > left && bottom > top {
            self.dirty_regions.push_back(Rect {
                x: left,
                y: top,
                w: (right - left) as u16,
                h: (bottom - top) as u16,
            });
        }
    }
}

fn color(rgb: u32) -> Rgba {
    let [_, red, green, blue] = rgb.to_be_bytes();
    [red, green, blue, 255]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_editor_draws_a_dirty_patch_and_round_trips_ase() {
        let mut editor = BrowserEditor::blank().unwrap();
        assert_eq!(editor.take_patch().unwrap().unwrap().width(), 32);
        editor.start_stroke(7, 12, 0x123456).unwrap();
        editor.move_stroke(9, 12, 0x123456).unwrap();
        editor.end_stroke(0x123456).unwrap();
        let patch = editor.take_patch().unwrap().unwrap();
        assert!(patch.width() < editor.width());
        let bytes = editor.encode_ase().unwrap();
        editor.undo();
        assert!(!editor.modified());
        editor.redo();
        assert!(editor.modified());
        let reopened = BrowserEditor::open("ase", bytes).unwrap();
        assert_eq!(
            reopened
                .document
                .sprite()
                .render(0, None, false)
                .unwrap()
                .pixel(8, 12),
            Some([0x12, 0x34, 0x56, 255].as_slice())
        );
    }
}
