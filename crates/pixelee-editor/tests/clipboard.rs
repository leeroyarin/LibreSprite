// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked by hand from LibreSprite's
//! `src/app/util/clipboard.cpp`, `src/app/util/new_image_from_mask.cpp`,
//! `src/app/cmd/clear_mask.cpp`, `src/app/cmd/trim_cel.cpp`,
//! `src/app/cmd/copy_cel.cpp`, `src/app/ui/editor/editor.cpp`
//! (`Editor::pasteImage`) and `src/doc/algorithm/rotate.cpp`.

use pixelee_codecs::Project;
use pixelee_core::{
    Cel, CelData, Depth, Image, LayerFlag, LayerId, Mask, PaletteEntry, Rect, Rgba, Sprite,
};
use pixelee_editor::Document;
use pixelee_editor::commands::clipboard::{
    Clipboard, ClipboardCels, ClipboardContent, ClipboardImage, MemoryClipboard, PasteTarget,
};
use pixelee_editor::commands::select::SelectCommand;
use pixelee_editor::tools::{Brush, FillReference, PaintBucket, Picker};

const CLEAR: Rgba = [0, 0, 0, 0];
const BLACK: Rgba = [0, 0, 0, 255];
const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];

/// A sprite whose layers, from the bottom, hold the given RGBA pixels in
/// frame 0.
fn make(width: u16, height: u16, layers: &[&[((u16, u16), Rgba)]]) -> (Sprite, Vec<LayerId>) {
    let mut sprite = Sprite::empty(width, height, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let ids = layers
        .iter()
        .map(|pixels| {
            let id = sprite.add_image_layer().unwrap();
            if !pixels.is_empty() {
                sprite.paint_native(0, id, pixels).unwrap();
            }
            id
        })
        .collect();
    (sprite, ids)
}

fn open(sprite: Sprite, layer: LayerId) -> Document {
    let mut document = Document::new(Project::new(sprite));
    document.set_layer(layer);
    document
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

/// A layer's value at a canvas point in frame `frame`, in the sprite format.
fn value(document: &Document, frame: u16, layer: LayerId, (x, y): (u16, u16)) -> Vec<u8> {
    let sprite = document.sprite();
    let clear = match sprite.depth {
        Depth::Indexed => vec![sprite.transparent],
        depth => vec![0; depth.channels()],
    };
    let (Some(cel), Some(image)) = (sprite.cel(frame, layer), sprite.image(frame, layer)) else {
        return clear;
    };
    let u = u16::try_from(i32::from(x) - i32::from(cel.x));
    let v = u16::try_from(i32::from(y) - i32::from(cel.y));
    match (u, v) {
        (Ok(u), Ok(v)) => image.pixel(u, v).map_or(clear, <[u8]>::to_vec),
        _ => clear,
    }
}

fn row(document: &Document, layer: LayerId, y: u16) -> Vec<u8> {
    (0..document.sprite().width)
        .flat_map(|x| value(document, 0, layer, (x, y)))
        .collect()
}

fn copied(clipboard: &mut MemoryClipboard) -> ClipboardImage {
    match clipboard.get() {
        Some(ClipboardContent::Image(image)) => image,
        other => panic!("expected an image, got {other:?}"),
    }
}

#[test]
fn copy_takes_the_cel_pixels_under_the_selection() {
    let (sprite, layers) = make(
        4,
        4,
        &[&[((1, 1), RED), ((2, 1), RED), ((1, 2), RED), ((2, 2), BLUE)]],
    );
    let mut document = open(sprite, layers[0]);
    let mut clipboard = MemoryClipboard::default();
    // Nothing is copied without a shown selection.
    assert!(!document.copy_to(&mut clipboard).unwrap());
    assert_eq!(clipboard.get(), None);
    // (1, 1), (2, 1), (2, 2) and (3, 2); (3, 2) is outside the cel.
    let mask = Mask::from_spans(&[(1, 1, 2), (2, 2, 3)]);
    document.select(SelectCommand::Set(mask.clone())).unwrap();
    assert!(document.copy_to(&mut clipboard).unwrap());
    let image = copied(&mut clipboard);
    assert_eq!(
        image.image.to_bytes(),
        [RED, RED, CLEAR, CLEAR, BLUE, CLEAR].concat()
    );
    assert_eq!(image.mask, Some(mask));
    assert!(!image.background);
    // A hidden layer cannot be copied.
    document.set_layer_visible(layers[0], false).unwrap();
    let mut other = MemoryClipboard::default();
    assert!(!document.copy_to(&mut other).unwrap());
    assert_eq!(other.get(), None);
}

#[test]
fn copy_merged_takes_the_frame_as_shown() {
    let (sprite, layers) = make(2, 1, &[&[((0, 0), RED)], &[((1, 0), BLUE)]]);
    let mut document = open(sprite, layers[0]);
    document.set_selection(Some(rect(0, 0, 2, 1)));
    let mut clipboard = MemoryClipboard::default();
    assert!(document.copy_to(&mut clipboard).unwrap());
    assert_eq!(
        copied(&mut clipboard).image.to_bytes(),
        [RED, CLEAR].concat()
    );
    assert!(document.copy_merged_to(&mut clipboard).unwrap());
    assert_eq!(
        copied(&mut clipboard).image.to_bytes(),
        [RED, BLUE].concat()
    );
}

#[test]
fn cut_clears_trims_and_deselects_in_one_step() {
    let line = [
        ((0, 0), RED),
        ((1, 0), RED),
        ((2, 0), GREEN),
        ((3, 0), GREEN),
    ];
    let (sprite, layers) = make(4, 1, &[&line]);
    let layer = layers[0];
    let mut document = open(sprite, layer);
    document.set_selection(Some(rect(2, 0, 2, 1)));
    let mut clipboard = MemoryClipboard::default();
    assert!(document.cut_to(&mut clipboard).unwrap().is_some());
    assert_eq!(
        copied(&mut clipboard).image.to_bytes(),
        [GREEN, GREEN].concat()
    );
    assert_eq!(row(&document, layer, 0), [RED, RED, CLEAR, CLEAR].concat());
    // The cel is trimmed to its content, and the selection is hidden.
    assert_eq!(document.sprite().image(0, layer).unwrap().width(), 2);
    assert_eq!(document.mask(), None);
    // One undo step brings back the pixels and the selection.
    document.undo().unwrap();
    assert_eq!(row(&document, layer, 0), [RED, RED, GREEN, GREEN].concat());
    assert_eq!(document.selection(), Some(rect(2, 0, 2, 1)));
    // Cutting all the content removes the cel.
    document.set_selection(Some(rect(0, 0, 4, 1)));
    document.cut_to(&mut clipboard).unwrap().unwrap();
    assert_eq!(document.sprite().cel(0, layer), None);
}

#[test]
fn cut_fills_background_layers_with_the_background_color() {
    let (mut sprite, layers) = make(2, 1, &[&[((0, 0), GREEN), ((1, 0), GREEN)]]);
    let layer = layers[0];
    sprite
        .edit_layer(layer, |info| info.set_flag(LayerFlag::Background, true))
        .unwrap();
    let mut document = open(sprite, layer);
    document.set_background_color([10, 20, 30, 128]);
    document.set_selection(Some(rect(1, 0, 1, 1)));
    let mut clipboard = MemoryClipboard::default();
    document.cut_to(&mut clipboard).unwrap().unwrap();
    let image = copied(&mut clipboard);
    assert!(image.background);
    // The background color is made opaque, and the cel is not trimmed.
    assert_eq!(
        row(&document, layer, 0),
        [GREEN, [10, 20, 30, 255]].concat()
    );
    assert_eq!(document.sprite().image(0, layer).unwrap().width(), 2);
    // A locked layer cannot be cut.
    let (mut sprite, layers) = make(1, 1, &[&[((0, 0), GREEN)]]);
    sprite
        .edit_layer(layers[0], |info| info.set_flag(LayerFlag::Editable, false))
        .unwrap();
    let mut document = open(sprite, layers[0]);
    document.set_selection(Some(rect(0, 0, 1, 1)));
    let mut other = MemoryClipboard::default();
    assert_eq!(document.cut_to(&mut other).unwrap(), None);
    assert_eq!(other.get(), None);
}

#[test]
fn paste_drops_the_image_where_it_was_copied() {
    let half_red = [255, 0, 0, 128];
    let (sprite, layers) = make(4, 4, &[&[((1, 1), half_red), ((2, 1), RED)]]);
    let mut source = open(sprite, layers[0]);
    source.set_selection(Some(rect(1, 1, 2, 1)));
    let mut clipboard = MemoryClipboard::default();
    source.copy_to(&mut clipboard).unwrap();

    let (sprite, layers) = make(4, 4, &[&[((1, 1), BLUE), ((3, 1), BLUE)]]);
    let layer = layers[0];
    let mut target = open(sprite, layer);
    target
        .paste_from(&mut clipboard, PasteTarget::InPlace)
        .unwrap()
        .unwrap();
    // Translucent pixels blend over the layer.
    assert_eq!(
        row(&target, layer, 1),
        [CLEAR, [128, 0, 127, 255], RED, BLUE].concat()
    );
    assert_eq!(target.selection(), Some(rect(1, 1, 2, 1)));
    // Pasting is one undo step.
    target.undo().unwrap();
    assert_eq!(row(&target, layer, 1), [CLEAR, BLUE, CLEAR, BLUE].concat());
    assert_eq!(target.mask(), None);
}

/// Where a 2 by 2 image copied at `copied` is pasted in a 4 by 4 sprite.
fn pasted_at(copied: (i32, i32), view: Option<Rect>) -> Option<Rect> {
    let (sprite, layers) = make(4, 4, &[&[]]);
    let mut document = open(sprite, layers[0]);
    document.set_view(view);
    let mut clipboard = MemoryClipboard::default();
    let image = Image::blank(2, 2, Depth::Rgba, 255).unwrap();
    let mut content = ClipboardImage::from_rgba(image).unwrap();
    content.mask = Some(Mask::from_rect(rect(copied.0, copied.1, 2, 2)));
    clipboard.set(ClipboardContent::Image(content));
    document
        .paste_from(&mut clipboard, PasteTarget::InPlace)
        .unwrap();
    document.selection()
}

#[test]
fn paste_places_the_image_like_libresprite() {
    // Where it was copied.
    assert_eq!(pasted_at((1, 0), None), Some(rect(1, 0, 2, 2)));
    // Moved into the canvas as far as it fits.
    let wide = Some(rect(-4, -4, 12, 12));
    assert_eq!(pasted_at((3, 3), wide), Some(rect(2, 2, 2, 2)));
    assert_eq!(pasted_at((-1, 1), wide), Some(rect(0, 1, 2, 2)));
    // In the middle of the view when the middle of the copy is not shown.
    let corner = Some(rect(0, 0, 2, 2));
    assert_eq!(pasted_at((2, 2), corner), Some(rect(0, 0, 2, 2)));
    // A host image without a mask goes to the middle of the view.
    let (sprite, layers) = make(4, 4, &[&[]]);
    let mut document = open(sprite, layers[0]);
    let mut clipboard = MemoryClipboard::default();
    let image = Image::blank(2, 2, Depth::Rgba, 255).unwrap();
    clipboard.set(ClipboardContent::Image(
        ClipboardImage::from_rgba(image).unwrap(),
    ));
    document
        .paste_from(&mut clipboard, PasteTarget::InPlace)
        .unwrap();
    assert_eq!(document.selection(), Some(rect(1, 1, 2, 2)));
}

#[test]
fn paste_as_a_new_layer_selects_that_layer() {
    let (sprite, layers) = make(2, 1, &[&[((0, 0), BLUE)]]);
    let mut document = open(sprite, layers[0]);
    let mut clipboard = MemoryClipboard::default();
    let image = Image::from_bytes(1, 1, Depth::Rgba, RED.to_vec()).unwrap();
    let mut content = ClipboardImage::from_rgba(image).unwrap();
    content.mask = Some(Mask::from_rect(rect(0, 0, 1, 1)));
    clipboard.set(ClipboardContent::Image(content));
    document
        .paste_from(&mut clipboard, PasteTarget::NewLayer)
        .unwrap()
        .unwrap();
    let pasted = document.layer().unwrap();
    assert_eq!(document.sprite().layers().len(), 2);
    assert_ne!(pasted, layers[0]);
    assert_eq!(row(&document, pasted, 0), [RED, CLEAR].concat());
    assert_eq!(row(&document, layers[0], 0), [BLUE, CLEAR].concat());
    assert_eq!(document.selection(), Some(rect(0, 0, 1, 1)));
    document.undo().unwrap();
    assert_eq!(document.sprite().layers().len(), 1);
}

fn indexed(width: u16, colors: &[Rgba]) -> (Sprite, LayerId) {
    let mut sprite = Sprite::blank(width, 1, Depth::Indexed).unwrap();
    sprite.palettes.insert(
        0,
        colors
            .iter()
            .map(|&color| PaletteEntry { color, name: None })
            .collect(),
    );
    let layer = sprite.layer_id_at(0).unwrap();
    (sprite, layer)
}

#[test]
fn paste_converts_the_image_to_the_sprite_format() {
    let (sprite, layers) = make(2, 1, &[&[((0, 0), RED)]]);
    let mut source = open(sprite, layers[0]);
    source.set_selection(Some(rect(0, 0, 2, 1)));
    let mut clipboard = MemoryClipboard::default();
    source.copy_to(&mut clipboard).unwrap();
    // Red maps to index 1. The transparent pixel becomes index 0, the
    // transparent index, so it is not dropped onto the layer.
    let (mut sprite, layer) = indexed(2, &[BLACK, RED, BLUE]);
    sprite
        .paint_native(0, layer, &[((1, 0), [2, 0, 0, 0])])
        .unwrap();
    let mut target = open(sprite, layer);
    target
        .paste_from(&mut clipboard, PasteTarget::InPlace)
        .unwrap()
        .unwrap();
    assert_eq!(row(&target, layer, 0), [1, 2]);
}

/// A host clipboard that holds only RGBA images.
#[derive(Default)]
struct Host(Option<Image>);

impl Clipboard for Host {
    fn set(&mut self, content: ClipboardContent) {
        if let ClipboardContent::Image(image) = content {
            self.0 = Some(image.to_rgba().unwrap());
        }
    }

    fn get(&mut self) -> Option<ClipboardContent> {
        let image = self.0.clone()?;
        Some(ClipboardContent::Image(
            ClipboardImage::from_rgba(image).unwrap(),
        ))
    }
}

#[test]
fn host_clipboards_exchange_rgba_images() {
    let (mut sprite, layer) = indexed(2, &[BLACK, RED, BLUE]);
    sprite
        .paint_native(0, layer, &[((0, 0), [1, 0, 0, 0])])
        .unwrap();
    let mut source = open(sprite, layer);
    source.set_selection(Some(rect(0, 0, 2, 1)));
    let mut host = Host::default();
    assert!(source.copy_to(&mut host).unwrap());
    // The transparent index becomes transparent black.
    assert_eq!(host.0.as_ref().unwrap().to_bytes(), [RED, CLEAR].concat());
    let (sprite, layers) = make(2, 1, &[&[((1, 0), BLUE)]]);
    let mut target = open(sprite, layers[0]);
    target.paste_from(&mut host, PasteTarget::InPlace).unwrap();
    assert_eq!(row(&target, layers[0], 0), [RED, BLUE].concat());
}

/// A sprite with two layers and two frames: the bottom layer has red in
/// frame 1 only, and the top layer has blue in frame 0, linked in frame 1.
fn timeline() -> (Sprite, Vec<LayerId>) {
    let (mut sprite, layers) = make(2, 1, &[&[], &[((1, 0), BLUE)]]);
    sprite.append_frame(100).unwrap();
    sprite.paint_native(1, layers[0], &[((0, 0), RED)]).unwrap();
    let mut link = sprite.cel(0, layers[1]).unwrap().clone();
    link.data = CelData::Link(0);
    sprite.set_cel(1, layers[1], link).unwrap();
    (sprite, layers)
}

/// A one-frame target whose bottom layer has green in frame 0.
fn destination(prefer_links: bool) -> (Document, Vec<LayerId>) {
    let (mut sprite, layers) = make(2, 1, &[&[((0, 0), GREEN)], &[]]);
    sprite
        .edit_layer(layers[1], |info| {
            info.set_flag(LayerFlag::PreferLinkedCels, prefer_links)
        })
        .unwrap();
    let document = open(sprite, layers[1]);
    (document, layers)
}

#[test]
fn copied_cels_paste_from_the_current_cel_down() {
    let (sprite, layers) = timeline();
    let source = open(sprite, layers[0]);
    let mut clipboard = MemoryClipboard::default();
    source.copy_cels_to(&mut clipboard, 0..=1, 0..=1).unwrap();

    let (mut target, ids) = destination(true);
    target
        .paste_from(&mut clipboard, PasteTarget::InPlace)
        .unwrap()
        .unwrap();
    let sprite = target.sprite();
    // A frame is added, with the duration of the last one.
    assert_eq!(sprite.frames().len(), 2);
    assert_eq!(sprite.frames()[1].duration(), 100);
    // The empty copied cel clears the green cel it lands on.
    assert_eq!(sprite.cel(0, ids[0]), None);
    assert_eq!(value(&target, 1, ids[0], (0, 0)), RED);
    // The linked copy stays linked on a layer that prefers links.
    assert_eq!(value(&target, 0, ids[1], (1, 0)), BLUE);
    assert_eq!(sprite.cel(1, ids[1]).unwrap().data, CelData::Link(0));
    // One undo step removes the paste and the frame.
    target.undo().unwrap();
    assert_eq!(target.sprite().frames().len(), 1);
    assert_eq!(value(&target, 0, ids[0], (0, 0)), GREEN);

    // Other layers get separate copies.
    let (mut target, ids) = destination(false);
    target
        .paste_from(&mut clipboard, PasteTarget::InPlace)
        .unwrap();
    let cel = target.sprite().cel(1, ids[1]).unwrap();
    assert!(matches!(cel.data, CelData::Pixels(_)));
    assert_eq!(value(&target, 1, ids[1], (1, 0)), BLUE);

    // Copied layers that would land below the bottom layer are left out.
    let (mut target, ids) = destination(false);
    target.set_layer(ids[0]);
    target
        .paste_from(&mut clipboard, PasteTarget::InPlace)
        .unwrap();
    assert_eq!(value(&target, 0, ids[0], (1, 0)), BLUE);
    assert_eq!(value(&target, 0, ids[0], (0, 0)), CLEAR);
    assert_eq!(target.sprite().cel(0, ids[1]), None);
}

#[test]
fn copy_cel_copies_the_current_cel() {
    let (sprite, layers) = timeline();
    let mut source = open(sprite, layers[0]);
    source.set_frame(1);
    let mut clipboard = MemoryClipboard::default();
    source.copy_cel_to(&mut clipboard).unwrap();
    let (mut target, ids) = destination(false);
    target.set_layer(ids[0]);
    target
        .paste_from(&mut clipboard, PasteTarget::InPlace)
        .unwrap()
        .unwrap();
    assert_eq!(target.sprite().frames().len(), 1);
    assert_eq!(value(&target, 0, ids[0], (0, 0)), RED);
    // The copy replaces the whole cel.
    let cel = Cel::image(Image::from_bytes(1, 1, Depth::Rgba, RED.to_vec()).unwrap());
    assert_eq!(target.sprite().cel(0, ids[0]), Some(&cel));
}

#[test]
fn reference_layer_flag_and_paste_special() {
    let (mut src, layers) = make(4, 2, &[&[((0, 0), RED), ((1, 0), GREEN)]]);
    src.set_selection(pixelee_core::Selection {
        mask: Mask::from_rect(Rect {
            x: 0,
            y: 0,
            w: 2,
            h: 1,
        }),
        visible: true,
    });
    let src_doc = open(src, layers[0]);
    let mut clipboard = MemoryClipboard::default();
    src_doc.copy_to(&mut clipboard).unwrap();

    let (mut dst_sprite, dst_layers) = make(4, 2, &[&[((3, 1), BLUE)]]);
    let base = dst_layers[0];
    let mut dst = open(dst_sprite.clone(), base);
    dst.paste_from(&mut clipboard, PasteTarget::ReferenceLayer)
        .unwrap()
        .unwrap();

    let ref_id = dst.layer().unwrap();
    assert_ne!(ref_id, base);
    let ref_info = dst.sprite().layer(ref_id).unwrap();
    assert!(ref_info.is_reference());
    assert_eq!(ref_info.flags().bits() & LayerFlag::Reference as u16, 64);
    assert_eq!(ref_info.opacity(), 255);
    assert!(ref_info.visible() && ref_info.editable());

    // Reference cel pixels are visible to eyedropper / canvas render, excluded from export render.
    let cels_x = dst.sprite().cel(0, ref_id).unwrap().x as u16;
    let cels_y = dst.sprite().cel(0, ref_id).unwrap().y as u16;
    let mut picker = Picker;
    assert_eq!(
        dst.press(&mut picker, (cels_x, cels_y), BLACK)
            .unwrap()
            .picked,
        Some(RED)
    );
    dst.release(&mut picker, BLACK).unwrap();
    assert_eq!(
        dst.sprite()
            .render(0, None, false)
            .unwrap()
            .pixel(cels_x, cels_y),
        Some(CLEAR.as_slice())
    );

    // Undo removes the pasted reference layer cleanly, Redo restores it.
    dst.undo().unwrap();
    assert_eq!(dst.sprite().layers().len(), 1);
    assert_eq!(dst.sprite(), &dst_sprite);
    dst.redo().unwrap();
    assert_eq!(dst.sprite().layers().len(), 2);
    assert!(dst.sprite().layers()[1].is_reference());
    let _ = &mut dst_sprite;
}

#[test]
fn reference_layer_exclusions() {
    let (mut sprite, layers) = make(4, 2, &[&[((0, 0), BLUE)]]);
    let base = layers[0];
    let ref_id = sprite.add_reference_layer().unwrap();
    sprite
        .init_reference_pixels(0, ref_id, &[((1, 0), RED), ((2, 0), GREEN)])
        .unwrap();

    let mut doc = open(sprite, ref_id);

    // Drawing, cut, and Paste InPlace are refused on reference layers.
    let mut pencil = Brush::pencil();
    assert!(doc.press(&mut pencil, (0, 0), GREEN).is_err());
    doc.session_mut().select(SelectCommand::All).unwrap();
    assert!(doc.session_mut().cut(0, ref_id, CLEAR).unwrap().is_none());
    let copied = ClipboardImage::copy(doc.sprite(), 0, Some(base), false)
        .unwrap()
        .unwrap();
    assert!(
        doc.session_mut()
            .paste_image(
                0,
                Some(ref_id),
                &copied,
                PasteTarget::InPlace,
                Rect {
                    x: 0,
                    y: 0,
                    w: 4,
                    h: 2,
                },
            )
            .is_err()
    );

    // Eyedropper picks from visible reference layer; PaintBucket(AllLayers) & copy_merged ignore it.
    let mut picker = Picker;
    let picked = doc.press(&mut picker, (1, 0), BLACK).unwrap().picked;
    assert_eq!(picked, Some(RED));
    doc.release(&mut picker, BLACK).unwrap();

    doc.set_layer(base);
    let mut bucket = PaintBucket::default();
    bucket.set_reference(FillReference::AllLayers);
    doc.press(&mut bucket, (1, 0), GREEN).unwrap();
    doc.release(&mut bucket, GREEN).unwrap();
    // Since reference pixel at (1,0) is excluded from AllLayers fill reference, fill at (1,0)
    // treats (1,0)..(3,1) as contiguous transparent region and fills (2,0) too!
    assert_eq!(
        doc.sprite().image(0, base).unwrap().pixel(2, 0),
        Some(GREEN.as_slice())
    );
    let merged = ClipboardImage::copy(doc.sprite(), 0, Some(base), true)
        .unwrap()
        .unwrap();
    assert_eq!(merged.image.pixel(1, 0), Some(GREEN.as_slice()));

    // Moving a reference cel is allowed so artists can reposition their guide.
    let before_x = doc.sprite().cel(0, ref_id).unwrap().x;
    assert!(
        doc.session_mut()
            .move_cel(0, ref_id, 1, 0)
            .unwrap()
            .is_some()
    );
    assert_eq!(doc.sprite().cel(0, ref_id).unwrap().x, before_x + 1);

    // Even when a caller supplies a reference-inclusive canvas render (like desktop FrameCache),
    // PaintBucket(AllLayers) must ignore reference pixels, while Eyedropper uses them.
    doc.undo().unwrap();
    doc.undo().unwrap();
    let canvas_with_ref = doc
        .sprite()
        .render_with_reference(0, None, false, true)
        .unwrap();
    assert_eq!(
        doc.drag_with_render(&mut picker, (1, 0), BLACK, Some(&canvas_with_ref))
            .unwrap()
            .picked,
        Some(RED)
    );
    doc.release(&mut picker, BLACK).unwrap();
    doc.set_layer(base);
    doc.drag_with_render(&mut bucket, (1, 0), GREEN, Some(&canvas_with_ref))
        .unwrap();
    doc.release(&mut bucket, GREEN).unwrap();
    assert_eq!(
        doc.sprite().image(0, base).unwrap().pixel(2, 0),
        Some(GREEN.as_slice())
    );

    // Timeline cel paste (paste_cels) must skip reference layers so their pixels cannot be overwritten.
    doc.set_selection(None);
    let base_idx = doc
        .sprite()
        .layers()
        .iter()
        .position(|l| l.id() == base)
        .unwrap();
    let copied_cels = ClipboardCels::copy(doc.sprite(), 0..=0, base_idx..=base_idx).unwrap();
    assert!(
        doc.session_mut()
            .paste_cels(0, ref_id, &copied_cels)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        doc.sprite().image(0, ref_id).unwrap().pixel(0, 0),
        Some(RED.as_slice())
    );
}
