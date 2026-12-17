// SPDX-License-Identifier: GPL-2.0-only

//! Six Surface setup: shared sheets, face slices and migration from per-face layers.

use pixelee_codecs::{Error, Result};
use pixelee_core::{Cel, CelData, Depth, Image, Layer, LayerId, Rect, Sprite};
use pixelee_model3d::{Face, FaceSizes, Layout};

use super::lookup::{
    BASE, DEPTH, ROOT_KEY, SharedLayers, TEXTURE, find_layer, legacy_face, object_groups,
    shared_layers,
};
use super::sheets::{atlas_size, rebuild_sheets, set_canvas, write_slices};
use super::starter::{paint_easy_seed, paint_starter};

/// What a migration paints into a Base sheet that received no pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Seed {
    /// Leave it blank.
    None,
    /// The default starter pattern on every face.
    #[default]
    Starter,
    /// One centred square of the face colour on every face, 1, 2 or 3 pixels wide.
    Easy,
}

/// Which way setup went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupKind {
    /// The sheets existed (or a lone layer became Base); only the slices and canvas were fixed.
    Shared,
    /// Per-face layers, or none, were moved into new shared sheets.
    Migrated,
}

impl SetupKind {
    pub fn label(self) -> &'static str {
        match self {
            SetupKind::Shared => "Setup Shared Easymetric Layers",
            SetupKind::Migrated => "Setup Shared Easymetric Layers (UV Sheets)",
        }
    }
}

/// The way [`setup`] will go for this sprite.
pub fn setup_kind(sprite: &Sprite) -> SetupKind {
    let shared = shared_layers(sprite);
    if shared.base.is_some() || shared.texture.is_some() {
        SetupKind::Shared
    } else {
        SetupKind::Migrated
    }
}

/// Sets up the shared sheets on an RGB sprite.
pub(crate) fn setup(sprite: &mut Sprite, seed: Seed) -> Result<SetupKind> {
    if sprite.depth != Depth::Rgba {
        return Err(Error::Invalid("Six Surface setup needs an RGB sprite"));
    }
    if sprite.frames().is_empty() {
        return Err(Error::Invalid("Six Surface setup needs a frame"));
    }
    let shared = shared_layers(sprite);
    if shared.base.is_some() || shared.texture.is_some() {
        setup_shared(sprite, shared)?;
        Ok(SetupKind::Shared)
    } else {
        migrate(sprite, seed)?;
        Ok(SetupKind::Migrated)
    }
}

fn setup_shared(sprite: &mut Sprite, shared: SharedLayers) -> Result<()> {
    // A Base found by fallback, so never next to a Texture.
    if let Some(base) = shared.base
        && sprite.layer(base).is_some_and(|layer| layer.name() != BASE)
    {
        sprite.edit_layer(base, |layer| layer.set_name(BASE))?;
    }
    let sizes = FaceSizes::from_sprite(sprite);
    if (u32::from(sprite.width), u32::from(sprite.height)) != atlas_size(sprite) {
        rebuild_sheets(sprite, &sizes)?;
    }
    write_slices(sprite, ROOT_KEY, &sizes.layout(), 0)
}

/// A frame-zero pixel image of `layer`, as drawn; the cel offset is not applied.
fn frame_zero_image(sprite: &Sprite, layer: Option<LayerId>) -> Option<Image> {
    match &sprite.cel(0, layer?)?.data {
        CelData::Pixels(image) => Some(image.clone()),
        _ => None,
    }
}

/// Copies `image` to the top-left of `rect`, cropped to the rect.
fn place(sheet: &mut Image, image: &Image, rect: Rect) -> Result<()> {
    let w = image.width().min(rect.w);
    let h = image.height().min(rect.h);
    let cropped = image.crop(Rect { x: 0, y: 0, w, h }, 0)?;
    Ok(sheet.blit(&cropped, rect.x, rect.y)?)
}

fn migrate(sprite: &mut Sprite, seed: Seed) -> Result<()> {
    let legacy = Face::ALL.map(|face| legacy_face(sprite, face));
    let bases = legacy
        .clone()
        .map(|found| frame_zero_image(sprite, found.base));
    let textures = legacy
        .clone()
        .map(|found| frame_zero_image(sprite, found.texture));

    // Face sizes come from the old images, then from the face slices, then from the canvas.
    let slice_sizes = FaceSizes::from_slices(sprite.slices(), 0, 0);
    let mut sizes = FaceSizes::uniform(1, 1);
    for face in Face::ALL {
        let index = face.index();
        let has_slice = sprite.slices().iter().any(|slice| {
            Face::from_name(slice.name()) == Some(face)
                && slice.key_at(0).is_some_and(|key| !key.bounds().is_empty())
        });
        let (w, h) = match bases[index].as_ref().or(textures[index].as_ref()) {
            Some(image) => (u32::from(image.width()), u32::from(image.height())),
            None if has_slice => {
                let size = slice_sizes.get(face);
                (size.w, size.h)
            }
            None => (u32::from(sprite.width), u32::from(sprite.height)),
        };
        sizes.set(face, w, h);
    }
    let layout = sizes.layout();

    let mut removed: Vec<LayerId> = Vec::new();
    for (index, found) in legacy.iter().enumerate() {
        removed.extend(found.base);
        removed.extend(found.texture);
        removed.extend(found.groups.iter().copied());
        let face = Face::ALL[index].slice_name();
        for name in [format!("Surface_{face}"), format!("Surface_{face}_Group")] {
            removed.extend(
                sprite
                    .layers()
                    .iter()
                    .filter(|layer| layer.name() == name)
                    .map(Layer::id),
            );
        }
    }

    set_canvas(sprite, &layout);
    let (mut base, has_pixels) = sheet(sprite, &layout, &bases)?;
    if !has_pixels {
        for face in Face::ALL {
            match seed {
                Seed::None => {}
                Seed::Starter => paint_starter(&mut base, face, layout.face_rect(face)),
                Seed::Easy => paint_easy_seed(&mut base, face, layout.face_rect(face)),
            }
        }
    }
    let (texture, _) = sheet(sprite, &layout, &textures)?;
    let depth = Image::blank(sprite.width, sprite.height, Depth::Rgba, 0)?;

    // Bottom to top: Depth, Base, Texture.
    install(sprite, DEPTH, depth)?;
    install(sprite, BASE, base)?;
    install(sprite, TEXTURE, texture)?;
    write_slices(sprite, ROOT_KEY, &layout, 0)?;

    for id in removed {
        // A group removed earlier takes its children with it.
        if sprite.layer(id).is_some() {
            sprite.remove_layer(id)?;
        }
    }
    if !object_groups(sprite).is_empty() {
        // Put the objects' bands back below the new root sheet.
        rebuild_sheets(sprite, &sizes)?;
    }
    Ok(())
}

/// Builds a sheet from per-face images. Also returns whether any face had an image.
fn sheet(sprite: &Sprite, layout: &Layout, images: &[Option<Image>; 6]) -> Result<(Image, bool)> {
    let mut sheet = Image::blank(sprite.width, sprite.height, Depth::Rgba, 0)?;
    let mut any = false;
    for face in Face::ALL {
        if let Some(image) = &images[face.index()] {
            place(&mut sheet, image, layout.face_rect(face))?;
            any = true;
        }
    }
    Ok((sheet, any))
}

/// Puts `image` in the frame-zero cel of the layer `name`, or of a new one at the top.
fn install(sprite: &mut Sprite, name: &str, image: Image) -> Result<()> {
    let id = match find_layer(sprite, name) {
        Some(id) => id,
        None => sprite.insert_layer_after(Layer::image(name), None)?,
    };
    let cel = match sprite.cel(0, id) {
        Some(cel) => Cel {
            x: 0,
            y: 0,
            data: CelData::Pixels(image),
            ..cel.clone()
        },
        None => Cel::image(image),
    };
    sprite.set_cel(0, id, cel)?;
    Ok(())
}
