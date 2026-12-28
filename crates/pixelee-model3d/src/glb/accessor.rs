// SPDX-License-Identifier: GPL-2.0-only

//! Buffer views and accessors over the one embedded binary buffer, including sparse overrides.

use serde_json::Value;

use super::issue::{self, ModelIssue, Result, require};
use super::json;

/// Most elements one accessor may hold.
pub const MAX_ELEMENTS: usize = 1_500_000;

struct View {
    offset: usize,
    length: usize,
    stride: Option<usize>,
}

struct Sparse {
    count: usize,
    indices_view: usize,
    indices_offset: usize,
    indices_component: u32,
    values_view: usize,
    values_offset: usize,
}

struct Accessor {
    view: Option<usize>,
    offset: usize,
    component: u32,
    normalized: bool,
    components: usize,
    rows: usize,
    matrix: bool,
    count: usize,
    sparse: Option<Sparse>,
}

impl Accessor {
    fn component_size(&self) -> usize {
        component_size(self.component).unwrap_or(1)
    }

    fn column_stride(&self) -> usize {
        (self.rows * self.component_size()).next_multiple_of(4)
    }

    fn element_size(&self) -> usize {
        if self.matrix {
            self.components / self.rows * self.column_stride()
        } else {
            self.components * self.component_size()
        }
    }

    /// The byte position of component `j` inside one element.
    fn component_offset(&self, j: usize) -> usize {
        if self.matrix {
            j / self.rows * self.column_stride() + j % self.rows * self.component_size()
        } else {
            j * self.component_size()
        }
    }
}

fn component_size(component: u32) -> Option<usize> {
    match component {
        5120 | 5121 => Some(1),
        5122 | 5123 => Some(2),
        5125 | 5126 => Some(4),
        _ => None,
    }
}

/// Components and rows for an accessor type; rows are only used by matrices.
fn shape(kind: &str) -> Option<(usize, usize, bool)> {
    Some(match kind {
        "SCALAR" => (1, 1, false),
        "VEC2" => (2, 2, false),
        "VEC3" => (3, 3, false),
        "VEC4" => (4, 4, false),
        "MAT2" => (4, 2, true),
        "MAT3" => (9, 3, true),
        "MAT4" => (16, 4, true),
        _ => return None,
    })
}

/// The binary chunk with its validated views and accessors.
pub struct Buffers<'a> {
    bin: &'a [u8],
    views: Vec<View>,
    accessors: Vec<Accessor>,
}

impl<'a> Buffers<'a> {
    pub fn validate(doc: &Value, bin: &'a [u8]) -> Result<Self> {
        let buffers = json::array(doc, "buffers")?;
        require(buffers.len() <= 1, issue::BUFFER_COUNT)?;
        let mut buffer_length = 0;
        if let Some(buffer) = buffers.first() {
            let length = json::index(buffer, "byteLength")?.unwrap_or(usize::MAX);
            let self_contained =
                buffer.get("uri").is_none() && length <= bin.len() && bin.len() - length <= 3;
            require(self_contained, issue::EXTERNAL_BUFFER)?;
            buffer_length = length;
        }

        let mut views = Vec::new();
        for view in json::array(doc, "bufferViews")? {
            let buffer = json::index(view, "buffer")?;
            let offset = json::index(view, "byteOffset")?.unwrap_or(0);
            let length = json::index(view, "byteLength")?.unwrap_or(0);
            let stride = json::index(view, "byteStride")?;
            let ok = buffer == Some(0)
                && !buffers.is_empty()
                && length > 0
                && offset
                    .checked_add(length)
                    .is_some_and(|end| end <= buffer_length)
                && stride.is_none_or(|s| (4..=252).contains(&s) && s % 4 == 0)
                && !json::has_extension(view, "EXT_meshopt_compression")
                && !json::has_extension(view, "KHR_meshopt_compression");
            require(ok, issue::BUFFER_VIEW)?;
            views.push(View {
                offset,
                length,
                stride,
            });
        }

        for image in json::array(doc, "images")? {
            let view = json::reference(image, "bufferView", views.len())?;
            require(
                view.is_some() && image.get("uri").is_none(),
                issue::EXTERNAL_IMAGE,
            )?;
        }

        let mut buffers = Self {
            bin,
            views,
            accessors: Vec::new(),
        };
        for accessor in json::array(doc, "accessors")? {
            let accessor = buffers.read_accessor(accessor)?;
            buffers.accessors.push(accessor);
        }
        Ok(buffers)
    }

    fn read_accessor(&self, value: &Value) -> Result<Accessor> {
        let count = json::index(value, "count")?.unwrap_or(0);
        let component = json::index(value, "componentType")?.unwrap_or(0);
        let component = u32::try_from(component).unwrap_or(0);
        let kind = json::string(value, "type")?.and_then(shape);
        let (Some((components, rows, matrix)), Some(_)) = (kind, component_size(component)) else {
            return Err(ModelIssue::new(issue::ACCESSOR_SIZE));
        };
        require((1..=MAX_ELEMENTS).contains(&count), issue::ACCESSOR_SIZE)?;
        let accessor = Accessor {
            view: json::index(value, "bufferView")?,
            offset: json::index(value, "byteOffset")?.unwrap_or(0),
            component,
            normalized: json::boolean(value, "normalized")?,
            components,
            rows,
            matrix,
            count,
            sparse: None,
        };
        let element = accessor.element_size();
        let size = accessor.component_size();
        if let Some(view) = accessor.view {
            self.check_span(view, accessor.offset, count, element, size, false)?;
        }
        let Some(sparse) = value.get("sparse") else {
            return Ok(accessor);
        };
        let sparse_count = json::index(sparse, "count")?.unwrap_or(0);
        require((1..=count).contains(&sparse_count), issue::SPARSE)?;
        let (Some(indices), Some(values)) = (sparse.get("indices"), sparse.get("values")) else {
            return Err(ModelIssue::new(issue::SPARSE));
        };
        let indices_component = json::index(indices, "componentType")?.unwrap_or(0);
        let indices_component = match indices_component {
            5121 | 5123 | 5125 => indices_component as u32,
            _ => return Err(ModelIssue::new(issue::SPARSE_INDICES)),
        };
        let indices_size = component_size(indices_component).unwrap_or(1);
        let indices_view =
            json::index(indices, "bufferView")?.ok_or(ModelIssue::new(issue::SPARSE))?;
        let indices_offset = json::index(indices, "byteOffset")?.unwrap_or(0);
        self.check_span(
            indices_view,
            indices_offset,
            sparse_count,
            indices_size,
            indices_size,
            true,
        )?;
        let values_view =
            json::index(values, "bufferView")?.ok_or(ModelIssue::new(issue::SPARSE))?;
        let values_offset = json::index(values, "byteOffset")?.unwrap_or(0);
        self.check_span(
            values_view,
            values_offset,
            sparse_count,
            element,
            size,
            true,
        )?;
        Ok(Accessor {
            sparse: Some(Sparse {
                count: sparse_count,
                indices_view,
                indices_offset,
                indices_component,
                values_view,
                values_offset,
            }),
            ..accessor
        })
    }

    /// Checks that `count` elements fit in a view. Packed data ignores the view's stride.
    fn check_span(
        &self,
        view: usize,
        offset: usize,
        count: usize,
        element: usize,
        alignment: usize,
        packed: bool,
    ) -> Result<()> {
        let view = self
            .views
            .get(view)
            .ok_or(ModelIssue::new(issue::ACCESSOR))?;
        let stride = if packed {
            element
        } else {
            view.stride.unwrap_or(element)
        };
        require(
            (view.offset + offset).is_multiple_of(alignment)
                && stride >= element
                && stride.is_multiple_of(alignment),
            issue::ACCESSOR,
        )?;
        let end = stride
            .checked_mul(count - 1)
            .and_then(|n| n.checked_add(offset))
            .and_then(|n| n.checked_add(element));
        require(
            end.is_some_and(|end| end <= view.length),
            issue::ACCESSOR_SPAN,
        )
    }

    fn accessor(&self, index: usize) -> Result<&Accessor> {
        self.accessors
            .get(index)
            .ok_or(ModelIssue::new(issue::VALIDATION))
    }

    /// Elements in an accessor.
    pub fn count(&self, index: usize) -> Result<usize> {
        Ok(self.accessor(index)?.count)
    }

    /// Components per element of an accessor.
    pub fn components(&self, index: usize) -> Result<usize> {
        Ok(self.accessor(index)?.components)
    }

    /// The bytes of a view, for embedded images.
    pub fn view_bytes(&self, index: usize) -> Result<&'a [u8]> {
        let view = self
            .views
            .get(index)
            .ok_or(ModelIssue::new(issue::VALIDATION))?;
        Ok(&self.bin[view.offset..view.offset + view.length])
    }

    fn read(&self, at: usize, component: u32, normalized: bool) -> f64 {
        let b = &self.bin[at..];
        let raw = match component {
            5120 => f64::from(b[0] as i8),
            5121 => f64::from(b[0]),
            5122 => f64::from(i16::from_le_bytes([b[0], b[1]])),
            5123 => f64::from(u16::from_le_bytes([b[0], b[1]])),
            5125 => f64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            _ => f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        };
        if !normalized {
            return raw;
        }
        match component {
            5120 => (raw / 127.0).max(-1.0),
            5121 => raw / 255.0,
            5122 => (raw / 32767.0).max(-1.0),
            5123 => raw / 65535.0,
            _ => raw,
        }
    }

    /// Reads an accessor as `count × components` floats, with sparse overrides applied.
    pub fn unpack(&self, index: usize, components: usize, limit: usize) -> Result<Vec<f32>> {
        let a = self.accessor(index)?;
        require(
            a.components == components && a.count <= limit,
            issue::VALIDATION,
        )?;
        let mut out = vec![0.0f32; a.count * components];
        if let Some(view) = a.view {
            let view = &self.views[view];
            let stride = view.stride.unwrap_or(a.element_size());
            for (e, element) in out.chunks_exact_mut(components).enumerate() {
                let base = view.offset + a.offset + e * stride;
                for (j, slot) in element.iter_mut().enumerate() {
                    *slot =
                        self.read(base + a.component_offset(j), a.component, a.normalized) as f32;
                }
            }
        }
        if let Some(sparse) = &a.sparse {
            let indices = &self.views[sparse.indices_view];
            let values = &self.views[sparse.values_view];
            let index_size = component_size(sparse.indices_component).unwrap_or(1);
            let mut previous: Option<usize> = None;
            for k in 0..sparse.count {
                let at = indices.offset + sparse.indices_offset + k * index_size;
                let target = self.read(at, sparse.indices_component, false) as usize;
                require(
                    target < a.count && previous.is_none_or(|p| target > p),
                    issue::SPARSE_INDICES,
                )?;
                previous = Some(target);
                let base = values.offset + sparse.values_offset + k * a.element_size();
                for j in 0..components {
                    out[target * components + j] =
                        self.read(base + a.component_offset(j), a.component, a.normalized) as f32;
                }
            }
        }
        require(out.iter().all(|x| x.is_finite()), issue::NON_FINITE)?;
        Ok(out)
    }
}
