// SPDX-License-Identifier: GPL-2.0-only

use boa_engine::{
    Context, JsResult, JsString, JsValue, NativeFunction, js_string,
    object::{ObjectInitializer, builtins::JsArray},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum StorageValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<StorageValue>),
    Object(BTreeMap<String, StorageValue>),
}

impl StorageValue {
    pub(crate) fn from_js(value: &JsValue, context: &mut Context) -> JsResult<Self> {
        if value.is_null() || value.is_undefined() {
            return Ok(Self::Null);
        }
        if let Some(b) = value.as_boolean() {
            return Ok(Self::Bool(b));
        }
        if let Some(n) = value.as_number() {
            return Ok(Self::Number(n));
        }
        if let Some(s) = value.as_string() {
            return Ok(Self::String(s.to_std_string_escaped()));
        }
        if let Some(obj) = value.as_object() {
            if obj.is_array() {
                let len = obj.get(js_string!("length"), context)?.to_u32(context)?;
                let mut items = Vec::with_capacity(len as usize);
                for index in 0..len {
                    let item = obj.get(index, context)?;
                    items.push(Self::from_js(&item, context)?);
                }
                return Ok(Self::Array(items));
            }
            let keys = obj.own_property_keys(context)?;
            let mut map = BTreeMap::new();
            for key in keys {
                if matches!(key, boa_engine::property::PropertyKey::Symbol(_)) {
                    continue;
                }
                if obj.has_own_property(key.clone(), context)? {
                    let key_str = key.to_string();
                    let prop = obj.get(JsString::from(key_str.as_str()), context)?;
                    map.insert(key_str, Self::from_js(&prop, context)?);
                }
            }
            return Ok(Self::Object(map));
        }
        Ok(Self::String(
            value.to_string(context)?.to_std_string_escaped(),
        ))
    }

    pub(crate) fn to_js(&self, context: &mut Context) -> JsResult<JsValue> {
        Ok(match self {
            Self::Null => JsValue::null(),
            Self::Bool(b) => (*b).into(),
            Self::Number(n) => (*n).into(),
            Self::String(s) => JsString::from(s.as_str()).into(),
            Self::Array(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(item.to_js(context)?);
                }
                JsArray::from_iter(values, context).into()
            }
            Self::Object(map) => {
                let obj = ObjectInitializer::new(context).build();
                for (key, value) in map {
                    let js_val = value.to_js(context)?;
                    obj.set(JsString::from(key.as_str()), js_val, false, context)?;
                }
                obj.into()
            }
        })
    }

    pub(crate) fn as_text(&self) -> String {
        match self {
            Self::Null => "null".to_owned(),
            Self::Bool(b) => b.to_string(),
            Self::Number(n) => {
                if n.is_finite()
                    && n.fract() == 0.0
                    && *n >= -9007199254740991.0
                    && *n <= 9007199254740991.0
                {
                    format!("{}", *n as i64)
                } else {
                    n.to_string()
                }
            }
            Self::String(s) => s.clone(),
            Self::Array(_) => "[array]".to_owned(),
            Self::Object(_) => "[object Object]".to_owned(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct StorageStore {
    default_domain: String,
    domains: BTreeMap<String, BTreeMap<String, StorageValue>>,
    /// Keys of the default domain set with `--set`, until the script
    /// changes them. `load` leaves them alone.
    seeded: BTreeSet<String>,
}

impl StorageStore {
    pub(crate) fn new(filename: &str, seeded: BTreeMap<String, String>) -> Self {
        let default_domain = default_domain(filename);
        let seeded_keys = seeded.keys().cloned().collect();
        let mut domains = BTreeMap::new();
        if !seeded.is_empty() {
            let map = seeded
                .into_iter()
                .map(|(k, v)| (k, StorageValue::String(v)))
                .collect();
            domains.insert(default_domain.clone(), map);
        }
        Self {
            default_domain,
            domains,
            seeded: seeded_keys,
        }
    }

    pub(crate) fn domain(&self, domain: &str) -> String {
        self.normalize_domain(domain).to_owned()
    }

    fn unseed(&mut self, key: &str, domain: &str) {
        if self.normalize_domain(domain) == self.default_domain {
            self.seeded.remove(key);
        }
    }

    pub(crate) fn is_seeded(&self, key: &str, domain: &str) -> bool {
        self.normalize_domain(domain) == self.default_domain && self.seeded.contains(key)
    }

    fn normalize_domain<'a>(&'a self, domain: &'a str) -> &'a str {
        if domain.is_empty() {
            &self.default_domain
        } else {
            domain
        }
    }

    pub(crate) fn get(&self, key: &str, domain: &str) -> Option<&StorageValue> {
        let domain = self.normalize_domain(domain);
        self.domains.get(domain)?.get(key)
    }

    pub(crate) fn set(&mut self, value: StorageValue, key: String, domain: &str) {
        self.unseed(&key, domain);
        let domain = self.normalize_domain(domain).to_owned();
        self.domains.entry(domain).or_default().insert(key, value);
    }

    pub(crate) fn unload(&mut self, key: &str, domain: &str) {
        self.unseed(key, domain);
        let domain = self.normalize_domain(domain).to_owned();
        if let Some(entries) = self.domains.get_mut(&domain) {
            entries.remove(key);
            if entries.is_empty() {
                self.domains.remove(&domain);
            }
        }
    }

    pub(crate) fn decode_base64(&mut self, key: &str, domain: &str) -> bool {
        let Some(encoded) = self.get(key, domain).map(StorageValue::as_text) else {
            return false;
        };
        if matches!(self.get(key, domain), Some(StorageValue::Null)) {
            return false;
        }
        let Some(bytes) = decode_base64_bytes(&encoded) else {
            return false;
        };
        if bytes.is_empty() {
            return false;
        }
        let decoded = String::from_utf8_lossy(&bytes).into_owned();
        self.set(StorageValue::String(decoded), key.to_owned(), domain);
        true
    }
}

pub(crate) fn default_domain(filename: &str) -> String {
    filename.rsplit(['/', '\\']).next().unwrap_or("").to_owned()
}

pub(crate) fn build_storage_object(context: &mut Context) -> boa_engine::JsObject {
    ObjectInitializer::new(context)
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let key = crate::as_string(args, 0, context)?;
                let domain = optional_domain(args, 1, context)?;
                let value = {
                    let state = crate::host(context)?.borrow();
                    state.storage.get(&key, &domain).cloned()
                };
                match value {
                    Some(val) => val.to_js(context),
                    None => Ok(JsValue::null()),
                }
            }),
            js_string!("get"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                if args.len() < 2 || args[1].is_undefined() {
                    return Err(
                        crate::script_error("storage.set requires (value, key, [domain])").into(),
                    );
                }
                let value = StorageValue::from_js(&args[0], context)?;
                let key = crate::as_string(args, 1, context)?;
                let domain = optional_domain(args, 2, context)?;
                crate::host(context)?
                    .borrow_mut()
                    .storage
                    .set(value, key, &domain);
                Ok(JsValue::undefined())
            }),
            js_string!("set"),
            3,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let key = crate::as_string(args, 0, context)?;
                let domain = optional_domain(args, 1, context)?;
                crate::host(context)?
                    .borrow_mut()
                    .storage
                    .unload(&key, &domain);
                Ok(JsValue::undefined())
            }),
            js_string!("unload"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, args, context| {
                let key = crate::as_string(args, 0, context)?;
                let domain = optional_domain(args, 1, context)?;
                let ok = crate::host(context)?
                    .borrow_mut()
                    .storage
                    .decode_base64(&key, &domain);
                Ok(ok.into())
            }),
            js_string!("decodeBase64"),
            2,
        )
        .function(NativeFunction::from_fn_ptr(save), js_string!("save"), 2)
        .function(NativeFunction::from_fn_ptr(load), js_string!("load"), 2)
        .build()
}

/// The file `storage.save` and `storage.load` use for `key`, or `None`
/// when there is no storage folder or a name would leave it.
fn storage_file(
    key: &str,
    domain: &str,
    context: &mut Context,
) -> JsResult<Option<std::path::PathBuf>> {
    let state = crate::host(context)?.borrow();
    let domain = state.storage.domain(domain);
    let unsafe_name = |name: &str| {
        name.is_empty() || name.contains(['/', '\\', '\0']) || name == ".." || name == "."
    };
    if unsafe_name(key) || unsafe_name(&domain) {
        return Ok(None);
    }
    Ok(state
        .platform
        .storage_dir()
        .map(|dir| dir.join(format!("{domain}.{key}"))))
}

/// `storage.save(key, domain?)`: writes the value as text to the user's
/// storage folder and returns the file, or "" when it could not.
fn save(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let key = crate::as_string(args, 0, context)?;
    let domain = optional_domain(args, 1, context)?;
    let text = {
        let state = crate::host(context)?.borrow();
        match state.storage.get(&key, &domain) {
            Some(StorageValue::Null) | None => return Ok(js_string!("").into()),
            Some(value) => value.as_text(),
        }
    };
    let Some(path) = storage_file(&key, &domain, context)? else {
        return Ok(js_string!("").into());
    };
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, text));
    Ok(match written {
        Ok(()) => JsString::from(path.display().to_string()).into(),
        Err(_) => js_string!("").into(),
    })
}

/// `storage.load(key, domain?)`: reads the value back as text. A key set
/// with `--set` keeps its value.
fn load(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let key = crate::as_string(args, 0, context)?;
    let domain = optional_domain(args, 1, context)?;
    if crate::host(context)?
        .borrow()
        .storage
        .is_seeded(&key, &domain)
    {
        return Ok(true.into());
    }
    let Some(path) = storage_file(&key, &domain, context)? else {
        return Ok(false.into());
    };
    let Ok(bytes) = std::fs::read(path) else {
        return Ok(false.into());
    };
    let text = String::from_utf8_lossy(&bytes).into_owned();
    crate::host(context)?
        .borrow_mut()
        .storage
        .set(StorageValue::String(text), key, &domain);
    Ok(true.into())
}

fn optional_domain(args: &[JsValue], pos: usize, context: &mut Context) -> JsResult<String> {
    match args.get(pos) {
        Some(val) if !val.is_undefined() && !val.is_null() => {
            Ok(val.to_string(context)?.to_std_string_escaped())
        }
        _ => Ok(String::new()),
    }
}

pub(crate) fn decode_base64_bytes(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut quad = [0_u8; 4];
    let mut count = 0usize;
    let mut pad = 0usize;
    let mut seen_pad = false;
    for byte in input.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if byte == b'=' {
            pad += 1;
            if pad > 2 {
                return None;
            }
            quad[count] = 0;
            count += 1;
        } else {
            if seen_pad || pad > 0 {
                return None;
            }
            let val = match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' | b'-' => 62,
                b'/' | b'_' => 63,
                _ => return None,
            };
            quad[count] = val;
            count += 1;
        }
        if count == 4 {
            if pad > 0 {
                seen_pad = true;
            }
            out.push((quad[0] << 2) | (quad[1] >> 4));
            if pad < 2 {
                out.push((quad[1] << 4) | (quad[2] >> 2));
            }
            if pad < 1 {
                out.push((quad[2] << 6) | quad[3]);
            }
            count = 0;
            pad = 0;
        }
    }
    if count != 0 {
        if seen_pad || pad > 0 {
            return None;
        }
        // Accept unpadded trailing 2 or 3 base64 digits cleanly like standard decoders.
        if count == 2 {
            out.push((quad[0] << 2) | (quad[1] >> 4));
        } else if count == 3 {
            out.push((quad[0] << 2) | (quad[1] >> 4));
            out.push((quad[1] << 4) | (quad[2] >> 2));
        } else {
            return None;
        }
    }
    Some(out)
}

pub(crate) fn encode_base64_bytes(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}
