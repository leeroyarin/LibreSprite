// SPDX-License-Identifier: GPL-2.0-only

use std::collections::BTreeMap;

use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use pixelee_core::{Image, Rect, Result, Sprite};
use pixelee_editor::{Edit, Region};

use crate::timeline::OnionSkin;

/// Caches the active frame and visible onion frames by frame number.
#[derive(Default)]
pub(super) struct Canvas {
    current: FrameCache,
    onion: BTreeMap<u16, FrameCache>,
    visible_onion: Vec<(u16, u8)>,
    revision: Option<u64>,
}

impl Canvas {
    pub(super) fn record(&mut self, edit: Edit) {
        if self.revision.and_then(|revision| revision.checked_add(1)) == Some(edit.revision) {
            self.current.invalidate(edit.region);
            for cache in self.onion.values_mut() {
                cache.invalidate(edit.region);
            }
        } else {
            self.invalidate_all();
        }
        self.revision = Some(edit.revision);
    }

    pub(super) fn refresh(
        &mut self,
        ctx: &Context,
        sprite: &Sprite,
        frame: u16,
        revision: u64,
        onion: OnionSkin,
    ) -> Result<()> {
        if self.revision != Some(revision) {
            self.invalidate_all();
        }
        self.revision = Some(revision);
        let current = self.current.refresh(ctx, sprite, frame, "sprite", true);
        self.visible_onion.clear();
        self.visible_onion
            .extend(onion.frames(frame, (sprite.frames().len() - 1) as u16));
        if onion.enabled {
            self.onion.retain(|frame, _| {
                self.visible_onion
                    .iter()
                    .any(|(visible, _)| frame == visible)
            });
            for &(frame, _) in &self.visible_onion {
                // A missing ghost should not obscure the current frame.
                let _ = self
                    .onion
                    .entry(frame)
                    .or_default()
                    .refresh(ctx, sprite, frame, "onion", false);
            }
        }
        current
    }

    pub(super) fn texture(&self) -> Option<TextureId> {
        self.current.texture()
    }

    pub(super) fn onion_textures(&self) -> impl Iterator<Item = (TextureId, u8)> + '_ {
        self.visible_onion.iter().filter_map(|(frame, opacity)| {
            let cache = self.onion.get(frame)?;
            if cache.damage == Damage::Clean {
                Some((cache.texture()?, *opacity))
            } else {
                None
            }
        })
    }

    pub(super) fn rendered(&self, frame: u16, revision: u64) -> Option<&Image> {
        if self.revision != Some(revision)
            || self.current.frame != Some(frame)
            || self.current.damage != Damage::Clean
        {
            return None;
        }
        Some(&self.current.rendered.as_ref()?.image)
    }

    pub(super) fn needs_repaint(&self, revision: u64) -> bool {
        self.revision != Some(revision)
            || self.current.damage != Damage::Clean
            || self
                .visible_onion
                .iter()
                .any(|(frame, _)| self.onion[frame].damage != Damage::Clean)
    }

    fn invalidate_all(&mut self) {
        self.current.damage = Damage::Full;
        for cache in self.onion.values_mut() {
            cache.damage = Damage::Full;
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
enum Damage {
    #[default]
    Clean,
    Area(Rect),
    Full,
}

#[derive(Default)]
struct FrameCache {
    frame: Option<u16>,
    damage: Damage,
    rendered: Option<FrameTexture>,
}

struct FrameTexture {
    image: Image,
    texture: TextureHandle,
}

impl FrameCache {
    fn invalidate(&mut self, region: Region) {
        let area = match region {
            Region::Frame { frame, area } if self.frame == Some(frame) => area,
            Region::AllFrames { area } => area,
            Region::Document => {
                self.damage = Damage::Full;
                return;
            }
            Region::Frame { .. } | Region::Metadata => return,
        };
        self.damage = match self.damage {
            Damage::Clean => Damage::Area(area),
            Damage::Full => Damage::Full,
            Damage::Area(previous) => Damage::Area(enclosing_rect(previous, area)),
        };
    }

    fn refresh(
        &mut self,
        ctx: &Context,
        sprite: &Sprite,
        frame: u16,
        label: &str,
        include_reference: bool,
    ) -> Result<()> {
        if self.frame != Some(frame) {
            self.frame = Some(frame);
            self.damage = Damage::Full;
        }
        let damage = std::mem::take(&mut self.damage);
        if damage == Damage::Clean {
            return Ok(());
        }

        let result = self.render(ctx, sprite, frame, label, damage, include_reference);
        if result.is_err() {
            self.rendered = None;
        }
        result
    }

    fn render(
        &mut self,
        ctx: &Context,
        sprite: &Sprite,
        frame: u16,
        label: &str,
        damage: Damage,
        include_reference: bool,
    ) -> Result<()> {
        if let Damage::Area(area) = damage
            && let Some(rendered) = &mut self.rendered
        {
            let patch =
                sprite.render_region_with_reference(frame, None, false, area, include_reference)?;
            rendered.image.blit(&patch, area.x, area.y)?;
            rendered.texture.set_partial(
                [area.x as usize, area.y as usize],
                color_image(&patch),
                TextureOptions::NEAREST,
            );
        } else {
            let image = sprite.render_with_reference(frame, None, false, include_reference)?;
            let pixels = color_image(&image);
            match &mut self.rendered {
                Some(rendered) => {
                    rendered.texture.set(pixels, TextureOptions::NEAREST);
                    rendered.image = image;
                }
                None => {
                    let texture = ctx.load_texture(label, pixels, TextureOptions::NEAREST);
                    self.rendered = Some(FrameTexture { image, texture });
                }
            }
        }
        Ok(())
    }

    fn texture(&self) -> Option<TextureId> {
        Some(self.rendered.as_ref()?.texture.id())
    }
}

fn color_image(image: &Image) -> ColorImage {
    ColorImage::from_rgba_unmultiplied(
        [image.width().into(), image.height().into()],
        &image.to_bytes(),
    )
}

fn enclosing_rect(first: Rect, second: Rect) -> Rect {
    let x = first.x.min(second.x);
    let y = first.y.min(second.y);
    let right = (first.x + i32::from(first.w)).max(second.x + i32::from(second.w));
    let bottom = (first.y + i32::from(first.h)).max(second.y + i32::from(second.h));
    Rect {
        x,
        y,
        w: (right - x) as u16,
        h: (bottom - y) as u16,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::ImageDelta;
    use pixelee_codecs::Project;
    use pixelee_core::{Cel, CelData, Depth};
    use pixelee_editor::{Document, tools::Picker};

    const RED: [u8; 4] = [255, 0, 0, 255];

    fn context() -> Context {
        let ctx = Context::default();
        ctx.tex_manager().write().take_delta().clear();
        ctx
    }

    fn texture_updates(ctx: &Context) -> Vec<(TextureId, ImageDelta)> {
        let mut delta = ctx.tex_manager().write().take_delta();
        let updates = std::mem::take(&mut delta.set);
        delta.clear();
        updates
            .into_iter()
            .flat_map(|(id, patches)| patches.into_iter().map(move |patch| (id, patch)))
            .collect()
    }

    fn document(linked: bool) -> Document {
        let image = Image::blank(80, 68, Depth::Rgba, 0).unwrap();
        let mut sprite = Sprite::from_image(image).unwrap();
        sprite.append_frame(100).unwrap();
        if linked {
            let mut cel = Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap());
            cel.x = 2;
            cel.y = 3;
            cel.data = CelData::Link(0);
            sprite.set_cel(1, sprite.layers()[0].id(), cel).unwrap();
        }
        let mut document = Document::new(Project::new(sprite));
        document.set_frame(1);
        document
    }

    fn refresh(canvas: &mut Canvas, ctx: &Context, document: &Document, onion: bool) {
        canvas
            .refresh(
                ctx,
                document.sprite(),
                document.frame(),
                document.session().revision(),
                OnionSkin::with_enabled(onion),
            )
            .unwrap();
    }

    #[test]
    fn a_stroke_uploads_its_region_and_reuses_the_onion_frame() {
        let ctx = context();
        let mut canvas = Canvas::default();
        let mut document = document(false);
        refresh(&mut canvas, &ctx, &document, true);
        let (current, onion) = (
            canvas.texture(),
            canvas.onion_textures().next().map(|(texture, _)| texture),
        );
        assert!(current.is_some() && onion.is_some());
        let initial = texture_updates(&ctx);
        assert_eq!(initial.len(), 2);
        assert!(initial.iter().all(|(_, patch)| patch.pos.is_none()));

        let layer = document.sprite().layers()[0].id();
        let session = document.session_mut();
        session.begin_gesture();
        for point in [(31, 35), (34, 37)] {
            let edit = session.paint(1, layer, &[point], RED).unwrap().unwrap();
            canvas.record(edit);
        }
        session.end_gesture();
        assert!(canvas.needs_repaint(document.session().revision()));
        assert!(canvas.rendered(1, document.session().revision()).is_none());
        refresh(&mut canvas, &ctx, &document, true);

        let updates = texture_updates(&ctx);
        let [(id, patch)] = updates.as_slice() else {
            panic!("expected one texture patch");
        };
        assert_eq!(Some(*id), current);
        assert_eq!(patch.pos, Some([31, 35]));
        assert_eq!(patch.image.resolution(), [4, 3]);
        assert_eq!(
            (
                canvas.texture(),
                canvas.onion_textures().next().map(|(texture, _)| texture)
            ),
            (current, onion)
        );
        assert_eq!(
            canvas.rendered(1, document.session().revision()).unwrap(),
            &document.sprite().render(1, None, false).unwrap()
        );

        let mut picker = Picker;
        let sampled = document
            .drag_with_render(
                &mut picker,
                (34, 37),
                [0; 4],
                canvas.rendered(1, document.session().revision()),
            )
            .unwrap();
        assert_eq!(sampled.picked, Some(RED));

        refresh(&mut canvas, &ctx, &document, false);
        assert_eq!(
            (
                canvas.texture(),
                canvas.onion_textures().next().map(|(texture, _)| texture)
            ),
            (current, None)
        );
        refresh(&mut canvas, &ctx, &document, true);
        assert_eq!(
            (
                canvas.texture(),
                canvas.onion_textures().next().map(|(texture, _)| texture)
            ),
            (current, onion)
        );
        assert!(texture_updates(&ctx).is_empty());
    }

    #[test]
    fn linked_frames_update_both_caches_through_undo_and_redo() {
        let ctx = context();
        let mut canvas = Canvas::default();
        let mut document = document(true);
        refresh(&mut canvas, &ctx, &document, true);
        assert_eq!(texture_updates(&ctx).len(), 2);

        let layer = document.sprite().layers()[0].id();
        let edit = document
            .session_mut()
            .paint(0, layer, &[(32, 34)], RED)
            .unwrap()
            .unwrap();
        for operation in [
            CanvasOperation::Paint,
            CanvasOperation::Undo,
            CanvasOperation::Redo,
        ] {
            let edit = match operation {
                CanvasOperation::Paint => edit,
                CanvasOperation::Undo => document.undo().unwrap(),
                CanvasOperation::Redo => document.redo().unwrap(),
            };
            canvas.record(edit);
            refresh(&mut canvas, &ctx, &document, true);
            let delta = texture_updates(&ctx);
            assert_eq!(delta.len(), 2);
            for (_, patch) in delta {
                assert_eq!(patch.pos, Some([32, 34]));
                assert_eq!(patch.image.resolution(), [3, 4]);
            }
            assert_eq!(
                canvas.rendered(1, document.session().revision()).unwrap(),
                &document.sprite().render(1, None, false).unwrap()
            );
            assert_eq!(
                canvas.onion[&0].rendered.as_ref().unwrap().image,
                document.sprite().render(0, None, false).unwrap()
            );
        }
    }

    enum CanvasOperation {
        Paint,
        Undo,
        Redo,
    }

    #[test]
    fn timeline_metadata_reuses_textures_and_unknown_revisions_reload_them() {
        let ctx = context();
        let mut canvas = Canvas::default();
        let mut document = document(true);
        refresh(&mut canvas, &ctx, &document, true);
        assert_eq!(texture_updates(&ctx).len(), 2);

        let edit = document.set_frame_duration(230).unwrap().unwrap();
        canvas.record(edit);
        refresh(&mut canvas, &ctx, &document, true);
        assert!(texture_updates(&ctx).is_empty());
        canvas.record(document.undo().unwrap());
        refresh(&mut canvas, &ctx, &document, true);
        assert!(texture_updates(&ctx).is_empty());

        document
            .set_layer_visible(document.sprite().layers()[0].id(), false)
            .unwrap()
            .unwrap();
        assert!(canvas.rendered(1, document.session().revision()).is_none());
        refresh(&mut canvas, &ctx, &document, true);
        let updates = texture_updates(&ctx);
        assert_eq!(updates.len(), 2);
        assert!(updates.iter().all(|(_, patch)| patch.pos.is_none()));
    }
}
