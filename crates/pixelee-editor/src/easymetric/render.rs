// SPDX-License-Identifier: GPL-2.0-only

//! The document's Six Surface scene, baked into Iso layers or exported as an OBJ, MTL and PNG
//! bundle.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pixelee_codecs::{Error, Result, encode_frame_bytes, save_bundle};
use pixelee_core::{Cel, CelData, Depth, Image, Layer, LayerId, Rect, Sprite};
use pixelee_model3d::{
    ColumnLinks, LinkedSamples, ObjPart, PIVOT_CENTER, Pivot, RenderMaps, RenderStyle,
    SINGLE_OBJECT_NAME, SceneObject, SceneRender, SheetImage, SheetInputs, SurfaceSamples, View,
    carve, mtl_text, obj_object_name, obj_text, render_scene,
};

use super::lookup::{find_layer, object_groups, object_layers};
use super::objects::{ObjectInfo, composited_objects, resolve_objects};
use super::sheets::object_rects;

/// Undo label of [`crate::Session::bake_surface_render`] and
/// [`crate::Session::bake_surface_maps`].
pub const RENDER_LABEL: &str = "Render Easymetric 3D + Normal + Depth Layers";
/// The layer that receives the Depth map.
pub const ISO_DEPTH: &str = "Iso_Depth";
/// The layer that receives the Normal map.
pub const ISO_NORMAL: &str = "Iso_Normal";
/// The layer that receives the Diffuse map.
pub const ISO_DIFFUSE: &str = "Iso_Diffuse";

/// Which maps the Render button writes. None chosen writes all three.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IsoMaps {
    pub diffuse: bool,
    pub normal: bool,
    pub depth: bool,
}

impl IsoMaps {
    pub const ALL: Self = Self {
        diffuse: true,
        normal: true,
        depth: true,
    };

    /// The maps to write: all of them when none is chosen.
    fn resolved(self) -> Self {
        if self == Self::default() {
            Self::ALL
        } else {
            self
        }
    }
}

/// One object of the document's scene.
#[derive(Clone, Debug)]
pub struct SceneSource {
    /// Empty for the root.
    pub key: String,
    /// `Object 1` for the root, else the group's display name.
    pub name: String,
    pub samples: SurfaceSamples,
    /// The object's face rects on the canvas.
    pub rects: [Rect; 6],
    /// The centre of its box in the preview's world, y down.
    pub center: [f32; 3],
    pub priority: i32,
}

/// The objects the composite shows on `frame`, each sampled from its own sheets. The Depth
/// sheet counts only with `use_depth`, and only as an RGBA cel.
pub fn surface_scene(sprite: &Sprite, frame: u16, use_depth: bool) -> Vec<SceneSource> {
    let objects = resolve_objects(sprite);
    let root = &objects[0];
    composited_objects(sprite, frame)
        .into_iter()
        .map(|object| {
            let layers = object_layers(sprite, &object.key);
            let sheet = |layer: Option<LayerId>| {
                layer.and_then(|id| SheetImage::from_cel(sprite, id, frame))
            };
            let base = sheet(layers.base);
            let texture = sheet(layers.texture);
            let depth = layers
                .depth
                .filter(|_| use_depth)
                .and_then(|id| SheetImage::depth_from_cel(sprite, id, frame));
            let rects = object_rects(sprite, &object.key);
            let inputs = SheetInputs {
                base_layer: layers.base.is_some(),
                base: base.as_ref(),
                texture: texture.as_ref(),
                depth: depth.as_ref(),
            };
            SceneSource {
                samples: SurfaceSamples::sample(&inputs, &rects),
                rects,
                center: world_center(root, &object),
                priority: i32::try_from(object.priority).unwrap_or(i32::MAX),
                key: object.key,
                name: object.name,
            }
        })
        .collect()
}

/// Where `object` sits relative to the root's box centre, offsets included, y down.
fn world_center(root: &ObjectInfo, object: &ObjectInfo) -> [f32; 3] {
    let half = |size: [u32; 3], axis: usize| size[axis] as f32 * 0.5;
    let offset = |axis: usize| object.meta.offset[axis] as f32;
    [
        -half(root.size, 0) + offset(0) + half(object.size, 0),
        half(root.size, 1) - offset(1) - half(object.size, 1),
        -half(root.size, 2) + offset(2) + half(object.size, 2),
    ]
}

/// Renders `scene` with `view`, each object linked as `links` says and carved with the view's
/// pivot. No object takes grids.
pub fn render_surface_scene(
    scene: &[SceneSource],
    view: &View,
    links: impl Fn(&str) -> ColumnLinks,
) -> SceneRender {
    render_surface_scene_timed(scene, view, links, &|| 0.0).0
}

/// [`render_surface_scene`], also returning the milliseconds `clock` counted while carving.
pub(crate) fn render_surface_scene_timed(
    scene: &[SceneSource],
    view: &View,
    links: impl Fn(&str) -> ColumnLinks,
    clock: &dyn Fn() -> f64,
) -> (SceneRender, f64) {
    let linked: Vec<LinkedSamples> = scene
        .iter()
        .map(|source| LinkedSamples::new(&source.samples, links(&source.key)))
        .collect();
    let start = clock();
    let volumes: Vec<_> = linked
        .iter()
        .map(|samples| carve(samples, view.pivot))
        .collect();
    let volume_ms = clock() - start;
    let objects: Vec<SceneObject> = scene
        .iter()
        .zip(&linked)
        .zip(&volumes)
        .map(|((source, samples), volume)| SceneObject {
            samples,
            volume,
            center: source.center,
            priority: source.priority,
            grids: false,
        })
        .collect();
    (render_scene(&objects, view), volume_ms)
}

/// The fixed view of a baked render: Textured Lit, outline and cutouts on, cut texels hidden,
/// centre pivot, smooth light and no grids.
pub fn bake_view(yaw: i32, pitch: i32) -> View {
    View {
        yaw,
        pitch,
        pivot: PIVOT_CENTER,
        style: RenderStyle::TexturedLit,
        cutouts: true,
        show_cutouts: false,
        outline: true,
        shades: 0,
        ..View::default()
    }
}

fn require_rgba(sprite: &Sprite) -> Result<()> {
    if sprite.depth == Depth::Rgba {
        Ok(())
    } else {
        Err(Error::Invalid(
            "Rendering to Iso layers needs an RGBA sprite",
        ))
    }
}

/// The render [`crate::Session::bake_surface_render`] writes: frame 0 through [`bake_view`].
pub fn bake_render(sprite: &Sprite, yaw: i32, pitch: i32) -> Result<RenderMaps> {
    require_rgba(sprite)?;
    let scene = surface_scene(sprite, 0, true);
    Ok(render_surface_scene(&scene, &bake_view(yaw, pitch), |_| [false; 3]).maps)
}

/// Writes the chosen maps into the Iso layers on `frame`: Depth, then Normal, then Diffuse.
pub(crate) fn write_iso_layers(
    sprite: &mut Sprite,
    frame: u16,
    maps: &RenderMaps,
    chosen: IsoMaps,
) -> Result<()> {
    require_rgba(sprite)?;
    if usize::from(frame) >= sprite.frames().len() {
        return Err(Error::Invalid("The frame is outside the sprite"));
    }
    let chosen = chosen.resolved();
    let writes = [
        (chosen.depth, ISO_DEPTH, &maps.depth),
        (chosen.normal, ISO_NORMAL, &maps.normal),
        (chosen.diffuse, ISO_DIFFUSE, &maps.diffuse),
    ];
    for (_, name, image) in writes.into_iter().filter(|write| write.0) {
        write_iso(sprite, frame, name, image.clone())?;
    }
    Ok(())
}

/// Puts `image` in the layer `name` on `frame`. An existing cel keeps its position; a new
/// layer goes on top of the root stack.
fn write_iso(sprite: &mut Sprite, frame: u16, name: &str, image: Image) -> Result<()> {
    let id = match find_layer(sprite, name) {
        Some(id) => id,
        None => sprite.insert_layer_after(Layer::image(name), None)?,
    };
    let cel = match sprite.cel(frame, id) {
        Some(cel) => Cel {
            data: CelData::Pixels(image),
            ..cel.clone()
        },
        None => Cel::image(image),
    };
    sprite.set_cel(frame, id, cel)?;
    Ok(())
}

/// What an OBJ export uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceExport {
    /// The frame, 0-based.
    pub frame: u16,
    pub pivot: Pivot,
    pub use_depth: bool,
    /// Linked columns by object key; a missing key links nothing.
    pub links: BTreeMap<String, ColumnLinks>,
}

impl Default for SurfaceExport {
    fn default() -> Self {
        Self {
            frame: 0,
            pivot: PIVOT_CENTER,
            use_depth: true,
            links: BTreeMap::new(),
        }
    }
}

impl SurfaceExport {
    fn links(&self, key: &str) -> ColumnLinks {
        self.links.get(key).copied().unwrap_or([false; 3])
    }
}

/// The three files of an OBJ export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjBundle {
    pub obj_path: PathBuf,
    pub mtl_path: PathBuf,
    pub png_path: PathBuf,
    pub obj: String,
    pub mtl: String,
    pub png: Vec<u8>,
}

impl ObjBundle {
    /// The files in save order: OBJ, MTL, PNG.
    pub fn files(&self) -> [(&Path, &[u8]); 3] {
        [
            (self.obj_path.as_path(), self.obj.as_bytes()),
            (self.mtl_path.as_path(), self.mtl.as_bytes()),
            (self.png_path.as_path(), self.png.as_slice()),
        ]
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The OBJ export of `sprite` for `path`, whose extension is replaced: the model, its material
/// and the flattened frame as the texture. Without object groups the root is one object at the
/// origin; otherwise each composited object is placed at its world centre, y up.
pub fn surface_obj_bundle(
    sprite: &Sprite,
    path: &Path,
    options: &SurfaceExport,
) -> Result<ObjBundle> {
    if usize::from(options.frame) >= sprite.frames().len() {
        return Err(Error::Invalid("The frame is outside the sprite"));
    }
    let obj_path = path.with_extension("obj");
    let mtl_path = obj_path.with_extension("mtl");
    let png_path = obj_path.with_extension("png");
    let png = encode_frame_bytes(sprite, options.frame, "png")?;

    let grouped = !object_groups(sprite).is_empty();
    let scene = surface_scene(sprite, options.frame, options.use_depth);
    let linked: Vec<LinkedSamples> = scene
        .iter()
        .map(|source| LinkedSamples::new(&source.samples, options.links(&source.key)))
        .collect();
    let volumes: Vec<_> = linked
        .iter()
        .map(|samples| carve(samples, options.pivot))
        .collect();
    let names: Vec<String> = scene
        .iter()
        .map(|source| {
            if grouped {
                obj_object_name(&source.name)
            } else {
                SINGLE_OBJECT_NAME.to_owned()
            }
        })
        .collect();
    let parts: Vec<ObjPart> = scene
        .iter()
        .zip(&linked)
        .zip(&volumes)
        .zip(&names)
        .map(|(((source, samples), volume), name)| ObjPart {
            name,
            samples,
            volume,
            rects: source.rects,
            offset: if grouped {
                [source.center[0], -source.center[1], source.center[2]]
            } else {
                [0.0; 3]
            },
        })
        .collect();
    let atlas = (u32::from(sprite.width), u32::from(sprite.height));
    Ok(ObjBundle {
        obj: obj_text(&file_name(&mtl_path), atlas, &parts),
        mtl: mtl_text(&file_name(&png_path)),
        png,
        obj_path,
        mtl_path,
        png_path,
    })
}

/// Writes the OBJ export of `sprite` for `path` as one unit. A failure at any point leaves
/// the bundle that was there before, restored at the latest by the next export to the same path.
pub fn export_surface_obj(
    sprite: &Sprite,
    path: &Path,
    options: &SurfaceExport,
) -> Result<ObjBundle> {
    let bundle = surface_obj_bundle(sprite, path, options)?;
    save_bundle(&bundle.files())?;
    Ok(bundle)
}
