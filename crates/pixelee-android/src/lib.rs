// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{Project, Result};
use pixelee_core::{Depth, Rect, Sprite};
use pixelee_editor::{Document, Edit, Point, Region, tools::Brush};

#[cfg(target_os = "android")]
mod bridge;

pub struct Surface {
    document: Document,
    pencil: Brush,
    pending: Option<Rect>,
}

impl Surface {
    pub fn blank() -> Result<Self> {
        Ok(Self::new(Project::new(Sprite::blank(32, 32, Depth::Rgba)?)))
    }

    pub fn open(extension: &str, bytes: Vec<u8>) -> Result<Self> {
        Ok(Self::new(Project::from_bytes(extension, bytes)?))
    }

    fn new(project: Project) -> Self {
        let bounds = Rect {
            x: 0,
            y: 0,
            w: project.sprite.width,
            h: project.sprite.height,
        };
        Self {
            document: Document::new(project),
            pencil: Brush::pencil(),
            pending: Some(bounds),
        }
    }

    pub fn size(&self) -> [i32; 2] {
        let sprite = self.document.sprite();
        [i32::from(sprite.width), i32::from(sprite.height)]
    }

    pub fn dirty(&self) -> bool {
        self.document.session().dirty()
    }

    pub fn mark_saved(&mut self) {
        self.document.session_mut().mark_saved();
    }

    pub fn encode_ase(&mut self) -> Result<Vec<u8>> {
        self.document.finish();
        Ok(self.document.session().to_bytes("ase")?.primary)
    }

    pub fn history(&mut self, redo: bool) {
        let edit = if redo {
            self.document.redo()
        } else {
            self.document.undo()
        };
        if let Some(edit) = edit {
            self.record(edit);
        }
    }

    pub fn touch(&mut self, phase: Touch, at: Point, rgb: u32) -> Result<()> {
        let [_, r, g, b] = rgb.to_be_bytes();
        let color = [r, g, b, 255];
        let feedback = match phase {
            Touch::Press => self.document.press(&mut self.pencil, at, color)?,
            Touch::Move => self.document.drag(&mut self.pencil, at, color)?,
            Touch::Release => self.document.release(&mut self.pencil, color)?,
            Touch::Cancel => {
                if let Some(edit) = self.document.cancel() {
                    self.record(edit);
                }
                return Ok(());
            }
        };
        for edit in feedback.edits {
            self.record(edit);
        }
        Ok(())
    }

    /// A rectangle header followed by packed Android ARGB pixels.
    pub fn take_patch(&mut self) -> Result<Option<Vec<i32>>> {
        let Some(area) = self.pending.take() else {
            return Ok(None);
        };
        let bytes = self
            .document
            .sprite()
            .render_region_with_reference(self.document.frame(), None, false, area, true)?
            .to_bytes();
        let mut patch = Vec::with_capacity(4 + bytes.len() / 4);
        patch.extend([area.x, area.y, i32::from(area.w), i32::from(area.h)]);
        patch.extend(
            bytes
                .chunks_exact(4)
                .map(|p| i32::from_be_bytes([p[3], p[0], p[1], p[2]])),
        );
        Ok(Some(patch))
    }

    fn record(&mut self, edit: Edit) {
        let [width, height] = self.size();
        let region = match edit.region {
            Region::Metadata => return,
            Region::Frame { frame, .. } if frame != self.document.frame() => return,
            Region::Frame { area, .. } | Region::AllFrames { area } => area,
            Region::Document => Rect {
                x: 0,
                y: 0,
                w: width as u16,
                h: height as u16,
            },
        };
        let mut x = region.x.max(0);
        let mut y = region.y.max(0);
        let mut right = region.x.saturating_add(i32::from(region.w)).min(width);
        let mut bottom = region.y.saturating_add(i32::from(region.h)).min(height);
        if right <= x || bottom <= y {
            return;
        }
        if let Some(previous) = self.pending {
            x = x.min(previous.x);
            y = y.min(previous.y);
            right = right.max(previous.x + i32::from(previous.w));
            bottom = bottom.max(previous.y + i32::from(previous.h));
        }
        self.pending = Some(Rect {
            x,
            y,
            w: (right - x) as u16,
            h: (bottom - y) as u16,
        });
    }
}

#[derive(Clone, Copy)]
pub enum Touch {
    Press,
    Move,
    Release,
    Cancel,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_updates_only_the_dirty_rectangle_and_saves_an_editable_sprite() {
        let mut surface = Surface::blank().unwrap();
        surface.take_patch().unwrap();
        surface.touch(Touch::Press, (4, 6), 0x2d78d2).unwrap();
        surface.touch(Touch::Move, (7, 6), 0x2d78d2).unwrap();
        surface.touch(Touch::Release, (7, 6), 0x2d78d2).unwrap();
        let patch = surface.take_patch().unwrap().unwrap();
        assert_eq!(&patch[..4], &[4, 6, 4, 1]);
        assert_eq!(patch[4], i32::from_be_bytes([255, 45, 120, 210]));
        assert!(surface.dirty());
        let encoded = surface.encode_ase().unwrap();
        surface.mark_saved();
        assert!(!surface.dirty());
        surface.history(false);
        assert_eq!(surface.take_patch().unwrap().unwrap()[4], 0);
        surface.history(true);
        assert_eq!(surface.take_patch().unwrap().unwrap()[4], patch[4]);
        let mut reopened = Surface::open("ase", encoded).unwrap();
        assert_eq!(
            reopened.take_patch().unwrap().unwrap()[4 + 6 * 32 + 6],
            patch[4]
        );
    }
}
