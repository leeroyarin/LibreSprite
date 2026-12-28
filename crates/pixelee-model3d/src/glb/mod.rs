// SPDX-License-Identifier: GPL-2.0-only

//! Model Studio GLB loading: a self-contained glTF 2.0 binary is validated against fixed budgets,
//! then posed for any clip time.

mod accessor;
pub mod animation;
mod bvh;
mod container;
pub mod issue;
mod json;
pub mod math;
pub mod motion;
pub mod render;
pub mod sampling;
mod shade;
pub mod texture;

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::Arc;

use serde_json::Value;

use accessor::{Buffers, MAX_ELEMENTS};
pub use animation::{Channel, Clip, Interpolation, Path};
pub use container::MAX_FILE_BYTES;
pub use issue::Result;
use issue::{ModelIssue, require, warning};
use math::{IDENTITY, Mat, Quat, Vec3};
pub use motion::{MotionKey, Track};
pub use render::{Layers, Light, Outline, Pose, Settings};
pub use sampling::{Sample, Timing};
pub use texture::Image;

pub const MAX_NODES: usize = 8192;
pub const MAX_VERTICES: usize = 1_500_000;
pub const MAX_TRIANGLES: usize = 500_000;
pub const MAX_JOINTS: usize = 16_384;
/// Posed coordinates at or beyond this size are rejected.
pub const MAX_COORDINATE: f32 = 1e15;
pub const WRAP_REPEAT: u32 = 10497;

/// A base color texture with its sampler and `KHR_texture_transform`.
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    pub image: Arc<Image>,
    pub wrap_s: u32,
    pub wrap_t: u32,
    pub tex_coord: usize,
    pub offset: [f32; 2],
    pub scale: [f32; 2],
    pub rotation: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub base_color: [f32; 4],
    pub texture: Option<Texture>,
    pub double_sided: bool,
    pub unlit: bool,
    /// MASK and BLEND both cut out pixels below `cutoff`.
    pub masked: bool,
    pub cutoff: f32,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            base_color: [1.0; 4],
            texture: None,
            double_sided: false,
            unlit: false,
            masked: false,
            cutoff: 0.5,
        }
    }
}

/// A triangle list with per-vertex attributes; optional attributes are empty when absent.
#[derive(Clone, Debug, PartialEq)]
pub struct Primitive {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<[f32; 2]>,
    pub joints: Vec<[u16; 4]>,
    /// The first four influences, normalized to sum to one.
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub material: Material,
}

/// A mesh placed by a scene node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    pub node: usize,
    pub skin: Option<usize>,
    pub primitives: Range<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Skin {
    pub joints: Vec<usize>,
    pub inverse_bind: Vec<Mat>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

/// One instance primitive in world space.
#[derive(Clone, Debug, PartialEq)]
pub struct PosedPrimitive {
    pub instance: usize,
    pub primitive: usize,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// The winding is reversed by a mirroring transform.
    pub flipped: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Node {
    parent: Option<usize>,
    matrix: Option<Mat>,
    translation: Vec3,
    rotation: Quat,
    scale: Vec3,
}

/// A loaded GLB model.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    bytes: Arc<[u8]>,
    nodes: Vec<Node>,
    order: Vec<usize>,
    primitives: Vec<Primitive>,
    instances: Vec<Instance>,
    skins: Vec<Skin>,
    clips: Vec<Clip>,
    warnings: Vec<&'static str>,
    bounds: Bounds,
}

fn never() -> bool {
    false
}

fn warn(warnings: &mut Vec<&'static str>, id: &'static str) {
    if !warnings.contains(&id) {
        warnings.push(id);
    }
}

fn invalid() -> ModelIssue {
    ModelIssue::new(issue::VALIDATION)
}

/// Nodes with their parents first, roots in file order, then children breadth first.
/// Each node's parent, each node's children, and all nodes parents first.
type Hierarchy = (Vec<Option<usize>>, Vec<Vec<usize>>, Vec<usize>);

fn node_order(nodes: &[Value]) -> Result<Hierarchy> {
    let mut parents = vec![None; nodes.len()];
    let mut children = vec![Vec::new(); nodes.len()];
    for (index, node) in nodes.iter().enumerate() {
        for child in json::array(node, "children")? {
            let child = child
                .as_u64()
                .map(|c| c as usize)
                .filter(|&c| c < nodes.len())
                .ok_or_else(invalid)?;
            require(parents[child].is_none(), issue::NODE_HIERARCHY)?;
            parents[child] = Some(index);
            children[index].push(child);
        }
    }
    let roots: Vec<usize> = (0..nodes.len()).filter(|&i| parents[i].is_none()).collect();
    let order = breadth_first(&roots, &children);
    require(order.len() == nodes.len(), issue::NODE_HIERARCHY)?;
    Ok((parents, children, order))
}

fn breadth_first(roots: &[usize], children: &[Vec<usize>]) -> Vec<usize> {
    let mut order = Vec::new();
    let mut queue: VecDeque<usize> = roots.iter().copied().collect();
    while let Some(node) = queue.pop_front() {
        order.push(node);
        queue.extend(&children[node]);
    }
    order
}

fn read_node(value: &Value, parent: Option<usize>) -> Result<Node> {
    Ok(Node {
        parent,
        matrix: json::numbers::<16>(value, "matrix", issue::VALIDATION)?,
        translation: json::numbers::<3>(value, "translation", issue::VALIDATION)?
            .unwrap_or([0.0; 3]),
        rotation: json::numbers::<4>(value, "rotation", issue::VALIDATION)?
            .map_or([0.0, 0.0, 0.0, 1.0], math::normalized),
        scale: json::numbers::<3>(value, "scale", issue::VALIDATION)?.unwrap_or([1.0; 3]),
    })
}

struct TextureBudget {
    bytes: usize,
    remaining: usize,
    cache: HashMap<usize, Arc<Image>>,
}

struct Loader<'a> {
    doc: &'a Value,
    buffers: Buffers<'a>,
    warnings: Vec<&'static str>,
    budget: TextureBudget,
}

impl Loader<'_> {
    fn base_color_image(&self, material: usize) -> Result<Option<usize>> {
        let materials = json::array(self.doc, "materials")?;
        let textures = json::array(self.doc, "textures")?;
        let images = json::array(self.doc, "images")?;
        let material = materials.get(material).ok_or_else(invalid)?;
        let info = material
            .get("pbrMetallicRoughness")
            .and_then(|pbr| pbr.get("baseColorTexture"));
        let Some(info) = info else {
            return Ok(None);
        };
        let texture = json::reference(info, "index", textures.len())?.ok_or_else(invalid)?;
        let image = json::reference(&textures[texture], "source", images.len())?;
        Ok(image)
    }

    fn image(&mut self, index: usize) -> Result<Arc<Image>> {
        if let Some(image) = self.budget.cache.get(&index) {
            return Ok(image.clone());
        }
        let images = json::array(self.doc, "images")?;
        let view =
            json::index(&images[index], "bufferView")?.ok_or(ModelIssue::new(issue::TEXTURE))?;
        let bytes = self.buffers.view_bytes(view)?;
        let share = self
            .budget
            .bytes
            .checked_div(self.budget.remaining)
            .filter(|&share| share >= 4)
            .ok_or(ModelIssue::new(issue::TEXTURE_BUDGET))?;
        let mut image = texture::decode(bytes)?;
        if image.byte_size() > share {
            image = texture::fit(image, share);
            warn(&mut self.warnings, warning::TEXTURES_REDUCED);
        }
        self.budget.bytes -= image.byte_size();
        self.budget.remaining -= 1;
        let image = Arc::new(image);
        self.budget.cache.insert(index, image.clone());
        Ok(image)
    }

    fn texture(&mut self, info: &Value) -> Result<Texture> {
        let textures = json::array(self.doc, "textures")?;
        let samplers = json::array(self.doc, "samplers")?;
        let images = json::array(self.doc, "images")?;
        let index = json::reference(info, "index", textures.len())?.ok_or_else(invalid)?;
        let texture = &textures[index];
        let image = json::reference(texture, "source", images.len())?
            .ok_or(ModelIssue::new(issue::TEXTURE))?;
        let (mut wrap_s, mut wrap_t) = (WRAP_REPEAT, WRAP_REPEAT);
        if let Some(sampler) = json::reference(texture, "sampler", samplers.len())? {
            let sampler = &samplers[sampler];
            wrap_s = json::index(sampler, "wrapS")?.map_or(WRAP_REPEAT, |w| w as u32);
            wrap_t = json::index(sampler, "wrapT")?.map_or(WRAP_REPEAT, |w| w as u32);
        }
        let mut tex_coord = json::index(info, "texCoord")?.unwrap_or(0);
        let (mut offset, mut scale, mut rotation) = ([0.0; 2], [1.0; 2], 0.0);
        if let Some(transform) = info
            .get("extensions")
            .and_then(|e| e.get("KHR_texture_transform"))
        {
            let material_issue = || ModelIssue::new(issue::MATERIAL);
            let pair = |key| json::numbers::<2>(transform, key, issue::MATERIAL);
            offset = pair("offset")?.unwrap_or(offset);
            scale = pair("scale")?.unwrap_or(scale);
            rotation = json::number(transform, "rotation")
                .map_err(|_| material_issue())?
                .map_or(Ok(0.0), |r| {
                    let r = r as f32;
                    if r.is_finite() {
                        Ok(r)
                    } else {
                        Err(material_issue())
                    }
                })?;
            if let Some(coord) = json::index(transform, "texCoord").map_err(|_| material_issue())? {
                tex_coord = coord;
            }
        }
        Ok(Texture {
            image: self.image(image)?,
            wrap_s,
            wrap_t,
            tex_coord,
            offset,
            scale,
            rotation,
        })
    }

    fn material(&mut self, index: Option<usize>) -> Result<Material> {
        let Some(index) = index else {
            return Ok(Material::default());
        };
        let materials = json::array(self.doc, "materials")?;
        let value = materials.get(index).ok_or_else(invalid)?;
        let mode =
            json::string(value, "alphaMode").map_err(|_| ModelIssue::new(issue::MATERIAL))?;
        let masked = match mode {
            None | Some("OPAQUE") => false,
            Some("MASK") | Some("BLEND") => true,
            Some(_) => return Err(ModelIssue::new(issue::MATERIAL)),
        };
        let mut cutoff = 0.5;
        if mode == Some("MASK") {
            let given =
                json::number(value, "alphaCutoff").map_err(|_| ModelIssue::new(issue::MATERIAL))?;
            cutoff = given.unwrap_or(0.5) as f32;
            require(cutoff.is_finite() && cutoff >= 0.0, issue::MATERIAL)?;
        }
        if mode == Some("BLEND") {
            warn(&mut self.warnings, warning::BLEND);
        }
        let mut base_color = [1.0; 4];
        let mut texture = None;
        if let Some(pbr) = value.get("pbrMetallicRoughness") {
            if let Some(factor) = json::numbers::<4>(pbr, "baseColorFactor", issue::BASE_COLOR)? {
                base_color = factor.map(|x| x.clamp(0.0, 1.0));
            }
            if let Some(info) = pbr.get("baseColorTexture") {
                texture = Some(self.texture(info)?);
            }
        }
        Ok(Material {
            base_color,
            texture,
            double_sided: json::boolean(value, "doubleSided")?,
            unlit: json::has_extension(value, "KHR_materials_unlit"),
            masked,
            cutoff,
        })
    }

    fn attribute<const N: usize>(&self, accessor: usize) -> Result<Vec<[f32; N]>> {
        let raw = self.buffers.unpack(accessor, N, MAX_VERTICES)?;
        Ok(raw
            .chunks_exact(N)
            .map(|v| std::array::from_fn(|i| v[i]))
            .collect())
    }

    fn primitive(&mut self, value: &Value) -> Result<Primitive> {
        let mode = json::index(value, "mode")?.unwrap_or(4);
        require(
            mode == 4 && !json::has_extension(value, "KHR_draco_mesh_compression"),
            issue::GEOMETRY,
        )?;
        if !json::array(value, "targets")?.is_empty() {
            warn(&mut self.warnings, warning::MORPH_TARGETS);
        }
        let attributes = value
            .get("attributes")
            .and_then(Value::as_object)
            .ok_or_else(invalid)?;
        let attribute = |name: &str| json::index(value.get("attributes").unwrap(), name);
        let position = attribute("POSITION")?.ok_or(ModelIssue::new(issue::VERTEX_LIMIT))?;
        let positions: Vec<Vec3> = self.attribute::<3>(position)?;
        let count = positions.len();
        for accessor in attributes.values() {
            let accessor = accessor.as_u64().ok_or_else(invalid)? as usize;
            require(
                self.buffers.count(accessor)? == count,
                issue::ATTRIBUTE_LENGTHS,
            )?;
        }
        if attributes.contains_key("JOINTS_1") {
            warn(&mut self.warnings, warning::FOUR_WEIGHTS);
        }
        let material = self.material(json::index(value, "material")?)?;
        let normals = match attribute("NORMAL")? {
            Some(a) => self.attribute::<3>(a)?,
            None => Vec::new(),
        };
        let mut uvs = Vec::new();
        if let Some(texture) = &material.texture {
            let uv = attribute(&format!("TEXCOORD_{}", texture.tex_coord))?
                .ok_or(ModelIssue::new(issue::MISSING_UV))?;
            uvs = self.attribute::<2>(uv)?;
        }
        let (mut joints, mut weights) = (Vec::new(), Vec::new());
        match (attribute("JOINTS_0")?, attribute("WEIGHTS_0")?) {
            (None, None) => {}
            (Some(j), Some(w)) => {
                for v in self.attribute::<4>(j)? {
                    require(
                        v.iter()
                            .all(|&x| x.fract() == 0.0 && (0.0..65536.0).contains(&x)),
                        issue::SKIN_WEIGHTS,
                    )?;
                    joints.push(v.map(|x| x as u16));
                }
                for v in self.attribute::<4>(w)? {
                    require(
                        v.iter().all(|x| (0.0..=1.0).contains(x)),
                        issue::SKIN_WEIGHTS,
                    )?;
                    let sum: f32 = v.iter().sum();
                    weights.push(if sum > 0.0 { v.map(|x| x / sum) } else { v });
                }
            }
            _ => return Err(ModelIssue::new(issue::MISSING_SKIN_DATA)),
        }
        let indices = match json::index(value, "indices")? {
            Some(accessor) => {
                let raw = self.buffers.unpack(accessor, 1, MAX_ELEMENTS)?;
                require(
                    raw.len().is_multiple_of(3)
                        && raw.iter().all(|x| x.fract() == 0.0 && *x >= 0.0),
                    issue::TRIANGLE_LIST,
                )?;
                require(
                    raw.iter().all(|&x| (x as usize) < count),
                    issue::INDEX_RANGE,
                )?;
                raw.iter().map(|&x| x as u32).collect()
            }
            None => {
                require(count.is_multiple_of(3), issue::TRIANGLE_LIST)?;
                (0..count as u32).collect()
            }
        };
        Ok(Primitive {
            positions,
            normals,
            uvs,
            joints,
            weights,
            indices,
            material,
        })
    }
}

impl Model {
    /// Loads a GLB file.
    pub fn load(bytes: &[u8]) -> Result<Self> {
        Self::load_cancellable(bytes, &never)
    }

    /// Replaces this model with `bytes`; a rejected file leaves the current model in place.
    pub fn reload(&mut self, bytes: &[u8]) -> Result<()> {
        *self = Self::load(bytes)?;
        Ok(())
    }

    /// Loads a GLB file, failing with `canceled` once `canceled` returns true.
    pub fn load_cancellable(bytes: &[u8], canceled: &dyn Fn() -> bool) -> Result<Self> {
        Self::load_with_budget(bytes, texture::BUDGET_BYTES, canceled)
    }

    /// Loads a GLB file whose decoded textures share `texture_budget` bytes.
    pub fn load_with_budget(
        bytes: &[u8],
        texture_budget: usize,
        canceled: &dyn Fn() -> bool,
    ) -> Result<Self> {
        let (doc, bin) = container::split(bytes)?;
        let node_values = json::array(&doc, "nodes")?;
        require(
            (1..=MAX_NODES).contains(&node_values.len()),
            issue::NODE_COUNT,
        )?;
        let buffers = Buffers::validate(&doc, bin)?;
        let (parents, children, order) = node_order(node_values)?;
        let mut nodes = Vec::with_capacity(node_values.len());
        for (value, parent) in node_values.iter().zip(&parents) {
            nodes.push(read_node(value, *parent)?);
        }

        let scenes = json::array(&doc, "scenes")?;
        let scene = match json::reference(&doc, "scene", scenes.len())? {
            Some(s) => Some(&scenes[s]),
            None => scenes.first(),
        };
        let roots: Vec<usize> = match scene {
            Some(scene) => {
                let mut roots = Vec::new();
                for node in json::array(scene, "nodes")? {
                    let node = node
                        .as_u64()
                        .map(|n| n as usize)
                        .filter(|&n| n < nodes.len())
                        .ok_or_else(invalid)?;
                    require(
                        parents[node].is_none() && !roots.contains(&node),
                        issue::SCENE_HIERARCHY,
                    )?;
                    roots.push(node);
                }
                roots
            }
            None => (0..nodes.len()).filter(|&i| parents[i].is_none()).collect(),
        };
        let active = breadth_first(&roots, &children);

        let mut skins = Vec::new();
        let mut joint_total = 0;
        for skin in json::array(&doc, "skins")? {
            let mut joints = Vec::new();
            for joint in json::array(skin, "joints")? {
                let joint = joint
                    .as_u64()
                    .map(|j| j as usize)
                    .filter(|&j| j < nodes.len())
                    .ok_or_else(invalid)?;
                joints.push(joint);
            }
            joint_total += joints.len();
            require(joint_total <= MAX_JOINTS, issue::JOINT_LIMIT)?;
            let inverse_bind = match json::index(skin, "inverseBindMatrices")? {
                Some(accessor) => {
                    require(
                        buffers.count(accessor)? == joints.len()
                            && buffers.components(accessor)? == 16,
                        issue::INVERSE_BIND,
                    )?;
                    buffers
                        .unpack(accessor, 16, MAX_JOINTS)?
                        .chunks_exact(16)
                        .map(|m| std::array::from_fn(|i| m[i]))
                        .collect()
                }
                None => vec![IDENTITY; joints.len()],
            };
            skins.push(Skin {
                joints,
                inverse_bind,
            });
        }

        let meshes = json::array(&doc, "meshes")?;
        let mut placed = Vec::new();
        for &node in &active {
            if let Some(mesh) = json::reference(&node_values[node], "mesh", meshes.len())? {
                let skin = json::reference(&node_values[node], "skin", skins.len())?;
                placed.push((node, mesh, skin));
            }
        }

        let mut used: Vec<usize> = Vec::new();
        for &(_, mesh, _) in &placed {
            if !used.contains(&mesh) {
                used.push(mesh);
            }
        }
        let mut vertices = 0usize;
        let mut mesh_triangles = HashMap::new();
        let mut images = HashSet::new();
        let probe = Loader {
            doc: &doc,
            buffers,
            warnings: Vec::new(),
            budget: TextureBudget {
                bytes: texture_budget,
                remaining: 0,
                cache: HashMap::new(),
            },
        };
        for &mesh in &used {
            let mut triangles = 0usize;
            for primitive in json::array(&meshes[mesh], "primitives")? {
                let attributes = primitive.get("attributes").ok_or_else(invalid)?;
                let position = json::index(attributes, "POSITION")?
                    .ok_or(ModelIssue::new(issue::VERTEX_LIMIT))?;
                let count = probe.buffers.count(position)?;
                vertices += count;
                require(vertices <= MAX_VERTICES, issue::VERTEX_LIMIT)?;
                triangles += match json::index(primitive, "indices")? {
                    Some(indices) => probe.buffers.count(indices)?,
                    None => count,
                } / 3;
                if let Some(material) = json::index(primitive, "material")?
                    && let Some(image) = probe.base_color_image(material)?
                {
                    images.insert(image);
                }
            }
            mesh_triangles.insert(mesh, triangles);
        }
        let triangles: usize = placed.iter().map(|(_, mesh, _)| mesh_triangles[mesh]).sum();
        require(triangles <= MAX_TRIANGLES, issue::TRIANGLE_LIMIT)?;
        require(triangles > 0, issue::NO_MESHES)?;

        let mut loader = Loader {
            budget: TextureBudget {
                remaining: images.len(),
                ..probe.budget
            },
            ..probe
        };
        let mut primitives = Vec::new();
        let mut ranges = HashMap::new();
        for &mesh in &used {
            require(!canceled(), issue::CANCELED)?;
            let start = primitives.len();
            for primitive in json::array(&meshes[mesh], "primitives")? {
                primitives.push(loader.primitive(primitive)?);
            }
            ranges.insert(mesh, start..primitives.len());
        }
        let instances = placed
            .into_iter()
            .map(|(node, mesh, skin)| Instance {
                node,
                skin,
                primitives: ranges[&mesh].clone(),
            })
            .collect();

        let matrix_nodes: Vec<bool> = nodes.iter().map(|n| n.matrix.is_some()).collect();
        let clips = animation::read_clips(
            &doc,
            &loader.buffers,
            &matrix_nodes,
            &mut loader.warnings,
            canceled,
        )?;

        let mut model = Model {
            bytes: bytes.into(),
            nodes,
            order,
            primitives,
            instances,
            skins,
            clips,
            warnings: loader.warnings,
            bounds: Bounds {
                min: [0.0; 3],
                max: [0.0; 3],
            },
        };
        let rest = model.pose_cancellable(None, 0.0, canceled)?;
        let mut bounds = Bounds {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        };
        for p in rest.iter().flat_map(|posed| &posed.positions) {
            bounds.min = [0, 1, 2].map(|axis| bounds.min[axis].min(p[axis]));
            bounds.max = [0, 1, 2].map(|axis| bounds.max[axis].max(p[axis]));
        }
        model.bounds = bounds;
        Ok(model)
    }

    /// The file this model was loaded from.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    /// Message ids for parts of the file that were simplified or left out.
    pub fn warnings(&self) -> &[&'static str] {
        &self.warnings
    }

    pub fn primitives(&self) -> &[Primitive] {
        &self.primitives
    }

    pub fn instances(&self) -> &[Instance] {
        &self.instances
    }

    pub fn skins(&self) -> &[Skin] {
        &self.skins
    }

    /// Rest pose bounds in world space.
    pub fn bounds(&self) -> Bounds {
        self.bounds
    }

    /// Each node's world matrix for a clip at `seconds`, or the rest pose without a clip.
    pub fn world_matrices(&self, clip: Option<usize>, seconds: f32) -> Vec<Mat> {
        let mut trs: Vec<(Vec3, Quat, Vec3)> = self
            .nodes
            .iter()
            .map(|n| (n.translation, n.rotation, n.scale))
            .collect();
        for channel in clip
            .and_then(|c| self.clips.get(c))
            .map_or(&[][..], |c| &c.channels)
        {
            let value = channel.sample(seconds);
            let local = &mut trs[channel.node];
            match channel.path {
                Path::Translation => local.0 = [value[0], value[1], value[2]],
                Path::Rotation => local.1 = value,
                Path::Scale => local.2 = [value[0], value[1], value[2]],
            }
        }
        let mut world = vec![IDENTITY; self.nodes.len()];
        for &index in &self.order {
            let node = &self.nodes[index];
            let (t, r, s) = trs[index];
            let local = node.matrix.unwrap_or_else(|| math::compose(t, r, s));
            world[index] = match node.parent {
                Some(parent) => math::multiply(&world[parent], &local),
                None => local,
            };
        }
        world
    }

    /// Every instance primitive in world space for a clip at `seconds`.
    pub fn pose(&self, clip: Option<usize>, seconds: f32) -> Result<Vec<PosedPrimitive>> {
        self.pose_cancellable(clip, seconds, &never)
    }

    pub fn pose_cancellable(
        &self,
        clip: Option<usize>,
        seconds: f32,
        canceled: &dyn Fn() -> bool,
    ) -> Result<Vec<PosedPrimitive>> {
        let world = self.world_matrices(clip, seconds);
        let mut posed = Vec::new();
        for (index, instance) in self.instances.iter().enumerate() {
            require(!canceled(), issue::CANCELED)?;
            let node_matrix = world[instance.node];
            let joint_matrices: Vec<Mat> = instance
                .skin
                .map(|skin| {
                    let skin = &self.skins[skin];
                    skin.joints
                        .iter()
                        .zip(&skin.inverse_bind)
                        .map(|(&joint, bind)| math::multiply(&world[joint], bind))
                        .collect()
                })
                .unwrap_or_default();
            let joint_normals: Vec<Mat> = joint_matrices.iter().map(math::normal_matrix).collect();
            let node_normals = math::normal_matrix(&node_matrix);
            for primitive_index in instance.primitives.clone() {
                let primitive = &self.primitives[primitive_index];
                let skinned = instance.skin.is_some() && !primitive.joints.is_empty();
                let mut positions = Vec::with_capacity(primitive.positions.len());
                let mut normals = Vec::with_capacity(primitive.normals.len());
                for (v, &position) in primitive.positions.iter().enumerate() {
                    let normal = primitive.normals.get(v).copied();
                    let (mut p, mut n) = (
                        math::transform(&node_matrix, position),
                        normal.map(|n| math::transform(&node_normals, n)),
                    );
                    if skinned && primitive.weights[v].iter().sum::<f32>() > 0.0 {
                        p = [0.0; 3];
                        n = normal.map(|_| [0.0; 3]);
                        for k in 0..4 {
                            let weight = primitive.weights[v][k];
                            if weight == 0.0 {
                                continue;
                            }
                            let joint = usize::from(primitive.joints[v][k]);
                            let matrix = joint_matrices
                                .get(joint)
                                .ok_or(ModelIssue::new(issue::MISSING_JOINT))?;
                            p = math::add(
                                p,
                                math::scale(math::transform(matrix, position), weight),
                            );
                            if let (Some(sum), Some(normal)) = (n.as_mut(), normal) {
                                let turned = math::transform(&joint_normals[joint], normal);
                                *sum = math::add(*sum, math::scale(turned, weight));
                            }
                        }
                    }
                    require(
                        p.iter().all(|x| x.is_finite() && x.abs() < MAX_COORDINATE),
                        issue::COORDINATES,
                    )?;
                    positions.push(p);
                    if let Some(n) = n {
                        normals.push(math::unit(n));
                    }
                }
                posed.push(PosedPrimitive {
                    instance: index,
                    primitive: primitive_index,
                    positions,
                    normals,
                    flipped: !skinned && math::mirrors(&node_matrix),
                });
            }
        }
        Ok(posed)
    }
}
