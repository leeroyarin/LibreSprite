// SPDX-License-Identifier: GPL-2.0-only

//! Smart Object handles on the desktop canvas: drags, previews, status text and drawing.

use super::*;
use crate::canvas_handles::{self, HandleDrag, REFINE_DELAY, Viewport};
use egui::{ColorImage, TextureHandle, TextureId, TextureOptions};
use pixelee_core::{PreviewPass, PreviewScope, RenderPreviews};
use pixelee_editor::smart_object::{NativeFiles, SourceCache, Sources};

/// The handle drag of the active view and what it needs.
#[derive(Default)]
pub(super) struct HandleState {
    pub(super) drag: Option<HandleDrag>,
    pub(super) sources: SourceCache,
    /// Where the canvas was last drawn, and how.
    pub(super) shown: Option<(Rect, Viewport)>,
    preview: Option<TextureHandle>,
    stale: bool,
}

impl HandleState {
    /// The frame drawn with the drag's previews, while there are any.
    pub(super) fn preview(&self) -> Option<TextureId> {
        self.drag
            .as_ref()
            .filter(|drag| !drag.previews().is_empty())
            .and(self.preview.as_ref())
            .map(TextureHandle::id)
    }
}

/// The status bar text of a drag, with LibreSprite's icon names spelled out.
pub(super) fn status_text(status: &str) -> String {
    [
        (":pos:", "Position"),
        (":start:", "Start"),
        (":size:", "Size"),
        (":delta:", "Delta"),
        (":angle:", "Angle"),
        (":scale:", "Scale"),
    ]
    .into_iter()
    .fold(status.to_owned(), |text, (icon, word)| {
        text.replace(icon, word)
    })
}

impl Editor {
    pub(super) fn handle_context(&self) -> canvas_handles::Context {
        canvas_handles::Context {
            move_tool: self.tools[self.tool].id() == "move",
            read_only: false,
            timeline_visible: self.timeline_visible,
        }
    }

    /// Whether a Move drag or a Smart Object handle drag is open; other commands, range
    /// changes and tool changes wait for it to end.
    pub(super) fn dragging(&self) -> bool {
        self.handles.drag.is_some() || (!self.views.is_empty() && self.doc().editor.moving_cels())
    }

    /// Esc, Undo or Redo during a handle drag: the drag ends and nothing is recorded.
    pub(super) fn cancel_handle_drag(&mut self) -> bool {
        if self.handles.drag.take().is_none() {
            return false;
        }
        self.handles.preview = None;
        self.status.clear();
        true
    }

    /// Starts, follows and ends handle drags under the pointer. Returns whether the pointer
    /// belongs to a handle drag, so the tool does not see it.
    pub(super) fn update_handle_drag(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        viewport_rect: Rect,
        viewport: &Viewport,
    ) -> bool {
        self.handles.shown = Some((viewport_rect, *viewport));
        let now = Instant::now();
        let context = self.handle_context();
        let (primary_down, primary_pressed, pointer) = ctx.input(|input| {
            (
                input.pointer.primary_down(),
                input.pointer.primary_pressed(),
                input.pointer.interact_pos(),
            )
        });
        let at = pointer.map(|pointer| {
            let size = {
                let sprite = self.doc().editor.sprite();
                (sprite.width, sprite.height)
            };
            let screen = [
                pointer.x - viewport_rect.min.x,
                pointer.y - viewport_rect.min.y,
            ];
            (screen, viewport.to_sprite(size, screen))
        });
        let doc_id = self.views[self.active_view].doc_id;
        let index = self.doc_index(doc_id);
        if let Some(mut drag) = self.handles.drag.take() {
            let editor = &self.documents[index].doc.editor;
            let mut result = Ok(false);
            if primary_down && let Some((_, at)) = at {
                result = drag.drag(editor, at, now);
            }
            let result = result.and_then(|moved| Ok(drag.poll(editor, now)? || moved));
            match result {
                Ok(changed) => self.handles.stale |= changed,
                Err(error) => self.status = error.to_string(),
            }
            if primary_down {
                self.status = status_text(&drag.status());
                self.handles.drag = Some(drag);
                self.refresh_handle_preview(ctx);
                ctx.request_repaint_after(REFINE_DELAY);
                return true;
            }
            let document = &mut self.documents[index].doc;
            let sources = Sources {
                cache: &mut self.handles.sources,
                files: &NativeFiles,
                host_folder: document.path.as_deref().and_then(Path::parent),
            };
            let committed = drag.commit(&mut document.editor, sources);
            self.handles.preview = None;
            self.status.clear();
            match committed {
                Ok(Some(edit)) => self.record_active_doc_edit(edit),
                Ok(None) => {}
                Err(error) => self.status = error.to_string(),
            }
            return true;
        }
        if !primary_pressed || self.canvas_button.is_some() || !response.hovered() {
            return false;
        }
        let Some((screen, at)) = at else {
            return false;
        };
        let document = &self.documents[index].doc;
        let Some(handle) = canvas_handles::handles(&document.editor, context, viewport, None)
            .and_then(|handles| handles.hit(screen))
        else {
            return false;
        };
        let sources = Sources {
            cache: &mut self.handles.sources,
            files: &NativeFiles,
            host_folder: document.path.as_deref().and_then(Path::parent),
        };
        match HandleDrag::begin(&document.editor, context, handle, at, now, sources) {
            Ok(drag) => {
                self.playback = None;
                self.status = status_text(&drag.status());
                self.handles.drag = Some(drag);
                self.handles.stale = true;
                true
            }
            Err(error) => {
                self.status = error.to_string();
                false
            }
        }
    }

    /// Renders the active frame with the drag's previews when they changed.
    fn refresh_handle_preview(&mut self, ctx: &egui::Context) {
        if !std::mem::take(&mut self.handles.stale) {
            return;
        }
        let Some(drag) = &self.handles.drag else {
            return;
        };
        let editor = &self.doc().editor;
        let sprite = editor.sprite();
        let mut previews = RenderPreviews::new(sprite);
        for preview in drag.previews() {
            let Some(layer) = sprite.layer(preview.layer) else {
                continue;
            };
            let image = (*preview.image).clone();
            let at = (preview.x, preview.y);
            if let Err(error) = previews.set(layer, preview.frame, image, at, PreviewScope::Frame) {
                self.status = error.to_string();
                return;
            }
        }
        let image = match previews.render(editor.frame(), None, false, PreviewPass::Canvas) {
            Ok(image) => image,
            Err(error) => {
                self.status = error.to_string();
                return;
            }
        };
        let pixels = ColorImage::from_rgba_unmultiplied(
            [image.width().into(), image.height().into()],
            &image.to_bytes(),
        );
        match &mut self.handles.preview {
            Some(texture) => texture.set(pixels, TextureOptions::NEAREST),
            None => {
                self.handles.preview =
                    Some(ctx.load_texture("smart_object_preview", pixels, TextureOptions::NEAREST))
            }
        }
    }

    /// Draws the active Smart Object's handles, following the drag's preview.
    pub(super) fn draw_handles(
        &self,
        painter: &egui::Painter,
        viewport_rect: Rect,
        viewport: &Viewport,
    ) {
        let Some(handles) = canvas_handles::handles(
            &self.doc().editor,
            self.handle_context(),
            viewport,
            self.handles.drag.as_ref(),
        ) else {
            return;
        };
        let rect = |area: canvas_handles::ScreenRect| {
            Rect::from_min_max(Pos2::from(area.min), Pos2::from(area.max))
                .translate(viewport_rect.min.to_vec2())
        };
        let stroke = Stroke::new(1.0, ACCENT);
        if let Some(body) = handles.body {
            painter.rect_stroke(rect(body), 0.0, stroke, StrokeKind::Inside);
        }
        if let Some(rotate) = handles.rotate {
            let area = rect(rotate);
            painter.circle(area.center(), area.width() * 0.5, CANVAS, stroke);
        }
        if let Some(scale) = handles.scale {
            painter.rect(rect(scale), 0.0, CANVAS, stroke, StrokeKind::Inside);
        }
    }
}
