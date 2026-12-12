// SPDX-License-Identifier: GPL-2.0-only

use crate::fixmath::Fixed;
use crate::{Error, Result, Rgba};
use std::collections::BTreeMap;

/// Maximum nesting depth for sub-properties inside vectors and maps.
pub const MAX_PROPERTY_DEPTH: usize = 128;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PropertyPoint {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PropertySize {
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PropertyRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PropertyType {
    Bool,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    Fixed,
    F32,
    F64,
    String,
    Point,
    Size,
    Rect,
    Vector,
    Map,
    Uuid,
}

#[derive(Clone, Debug)]
pub enum PropertyValue {
    Bool(bool),
    I8(i8),
    U8(u8),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    Fixed(Fixed),
    F32(f32),
    F64(f64),
    String(String),
    Point(PropertyPoint),
    Size(PropertySize),
    Rect(PropertyRect),
    Vector(Vec<PropertyValue>),
    Map(PropertyMap),
    Uuid([u8; 16]),
}

impl PropertyValue {
    pub fn property_type(&self) -> PropertyType {
        match self {
            Self::Bool(_) => PropertyType::Bool,
            Self::I8(_) => PropertyType::I8,
            Self::U8(_) => PropertyType::U8,
            Self::I16(_) => PropertyType::I16,
            Self::U16(_) => PropertyType::U16,
            Self::I32(_) => PropertyType::I32,
            Self::U32(_) => PropertyType::U32,
            Self::I64(_) => PropertyType::I64,
            Self::U64(_) => PropertyType::U64,
            Self::Fixed(_) => PropertyType::Fixed,
            Self::F32(_) => PropertyType::F32,
            Self::F64(_) => PropertyType::F64,
            Self::String(_) => PropertyType::String,
            Self::Point(_) => PropertyType::Point,
            Self::Size(_) => PropertyType::Size,
            Self::Rect(_) => PropertyType::Rect,
            Self::Vector(_) => PropertyType::Vector,
            Self::Map(_) => PropertyType::Map,
            Self::Uuid(_) => PropertyType::Uuid,
        }
    }

    pub fn validate(&self) -> Result<()> {
        self.validate_depth(0)
    }

    pub fn validate_depth(&self, depth: usize) -> Result<()> {
        match self {
            Self::Vector(items) => {
                if depth >= MAX_PROPERTY_DEPTH {
                    return Err(Error::Invalid(
                        "user data properties exceed maximum nesting depth",
                    ));
                }
                for item in items {
                    item.validate_depth(depth + 1)?;
                }
                Ok(())
            }
            Self::Map(entries) => {
                if depth >= MAX_PROPERTY_DEPTH {
                    return Err(Error::Invalid(
                        "user data properties exceed maximum nesting depth",
                    ));
                }
                validate_map_depth(entries, depth + 1)
            }
            _ => Ok(()),
        }
    }
}

impl PartialEq for PropertyValue {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::I8(a), Self::I8(b)) => a == b,
            (Self::U8(a), Self::U8(b)) => a == b,
            (Self::I16(a), Self::I16(b)) => a == b,
            (Self::U16(a), Self::U16(b)) => a == b,
            (Self::I32(a), Self::I32(b)) => a == b,
            (Self::U32(a), Self::U32(b)) => a == b,
            (Self::I64(a), Self::I64(b)) => a == b,
            (Self::U64(a), Self::U64(b)) => a == b,
            (Self::Fixed(a), Self::Fixed(b)) => a == b,
            (Self::F32(a), Self::F32(b)) => a.to_bits() == b.to_bits(),
            (Self::F64(a), Self::F64(b)) => a.to_bits() == b.to_bits(),
            (Self::String(a), Self::String(b)) => a == b,
            (Self::Point(a), Self::Point(b)) => a == b,
            (Self::Size(a), Self::Size(b)) => a == b,
            (Self::Rect(a), Self::Rect(b)) => a == b,
            (Self::Vector(a), Self::Vector(b)) => a == b,
            (Self::Map(a), Self::Map(b)) => a == b,
            (Self::Uuid(a), Self::Uuid(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for PropertyValue {}

pub type PropertyMap = BTreeMap<String, PropertyValue>;
pub type PropertyMaps = BTreeMap<u32, PropertyMap>;

fn validate_map_depth(map: &PropertyMap, depth: usize) -> Result<()> {
    for value in map.values() {
        value.validate_depth(depth)?;
    }
    Ok(())
}

/// Text, color, and typed property maps attached to a sprite object.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserData {
    pub text: Option<String>,
    pub color: Option<Rgba>,
    properties: PropertyMaps,
}

impl UserData {
    pub fn new(text: Option<String>, color: Option<Rgba>) -> Self {
        Self {
            text,
            color,
            properties: BTreeMap::new(),
        }
    }

    pub fn with_text(text: impl Into<String>) -> Self {
        Self::new(Some(text.into()), None)
    }

    pub fn with_color(color: Rgba) -> Self {
        Self::new(None, Some(color))
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.color.is_none() && self.properties.is_empty()
    }

    pub fn properties(&self) -> &PropertyMaps {
        &self.properties
    }

    pub fn property_map(&self, key: u32) -> Option<&PropertyMap> {
        self.properties.get(&key)
    }

    pub fn user_properties(&self) -> Option<&PropertyMap> {
        self.properties.get(&0)
    }

    pub fn extension_properties(&self, extension_id: u32) -> Option<&PropertyMap> {
        if extension_id == 0 {
            None
        } else {
            self.properties.get(&extension_id)
        }
    }

    pub fn set_properties(&mut self, maps: PropertyMaps) -> Result<()> {
        for map in maps.values() {
            validate_map_depth(map, 0)?;
        }
        self.properties = maps;
        Ok(())
    }

    pub fn set_property_map(&mut self, key: u32, map: PropertyMap) -> Result<()> {
        validate_map_depth(&map, 0)?;
        self.properties.insert(key, map);
        Ok(())
    }

    pub fn set_user_property(
        &mut self,
        key: impl Into<String>,
        value: PropertyValue,
    ) -> Result<()> {
        value.validate()?;
        self.properties
            .entry(0)
            .or_default()
            .insert(key.into(), value);
        Ok(())
    }

    pub fn set_extension_property(
        &mut self,
        extension_id: u32,
        key: impl Into<String>,
        value: PropertyValue,
    ) -> Result<()> {
        if extension_id == 0 {
            return Err(Error::Invalid(
                "extension property map key must be non-zero",
            ));
        }
        value.validate()?;
        self.properties
            .entry(extension_id)
            .or_default()
            .insert(key.into(), value);
        Ok(())
    }

    pub fn remove_property_map(&mut self, key: u32) -> Option<PropertyMap> {
        self.properties.remove(&key)
    }

    pub fn remove_user_property(&mut self, key: &str) -> Option<PropertyValue> {
        let removed = self.properties.get_mut(&0)?.remove(key);
        if self.properties.get(&0).is_some_and(BTreeMap::is_empty) {
            self.properties.remove(&0);
        }
        removed
    }
}
