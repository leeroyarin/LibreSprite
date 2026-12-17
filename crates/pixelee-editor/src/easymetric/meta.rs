// SPDX-License-Identifier: GPL-2.0-only

//! The text stored on object groups and on the sprite for the root object.

use std::fmt;

/// An object's stored settings: `key=<key>;o=<x>,<y>,<z>;rank=<rank>;order=<order>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectMeta {
    /// Fixed at creation; names the object's slices.
    pub key: String,
    /// Legacy offset. New objects write 0,0,0, but a read value is kept.
    pub offset: [i32; 3],
    /// A manual rank when 0 or more, automatic otherwise.
    pub rank: i32,
    /// Creation order. The root is 0.
    pub order: i32,
}

impl Default for ObjectMeta {
    fn default() -> Self {
        Self {
            key: String::new(),
            offset: [0; 3],
            rank: -1,
            order: 0,
        }
    }
}

/// C `atoi`: leading white space, an optional sign and digits. Anything else reads as 0.
pub(crate) fn atoi(text: &str) -> i32 {
    let text = text.trim_start();
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let mut value: i64 = 0;
    for byte in digits.bytes().take_while(u8::is_ascii_digit) {
        value = (value * 10 + i64::from(byte - b'0')).min(i64::from(i32::MAX) + 1);
    }
    let value = if negative { -value } else { value };
    value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// C `%d` in `sscanf`: like [`atoi`], but it needs at least one digit. Returns the value and the
/// rest of the text.
fn scan_int(text: &str) -> Option<(i32, &str)> {
    let trimmed = text.trim_start();
    let sign = usize::from(matches!(trimmed.as_bytes().first(), Some(b'-' | b'+')));
    let digits = trimmed[sign..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    if digits == 0 {
        return None;
    }
    let end = sign + digits;
    Some((atoi(&trimmed[..end]), &trimmed[end..]))
}

impl ObjectMeta {
    /// Reads the stored text. Items are split on `;` and at their first `=`; unknown items and
    /// items without `=` are skipped, and a repeated item takes its last value. `rank` and
    /// `order` read like C `atoi`, so text that is not a number reads as 0.
    pub fn parse(text: &str) -> Self {
        let mut meta = Self::default();
        for item in text.split(';') {
            let Some((name, value)) = item.split_once('=') else {
                continue;
            };
            match name {
                "key" => meta.key = value.to_owned(),
                "o" => {
                    meta.offset = [0; 3];
                    let mut rest = value;
                    for (index, slot) in meta.offset.iter_mut().enumerate() {
                        if index > 0 {
                            let Some(next) = rest.strip_prefix(',') else {
                                break;
                            };
                            rest = next;
                        }
                        let Some((number, next)) = scan_int(rest) else {
                            break;
                        };
                        *slot = number;
                        rest = next;
                    }
                }
                "rank" => meta.rank = atoi(value),
                "order" => meta.order = atoi(value),
                _ => {}
            }
        }
        meta
    }

    /// Whether this names an object: only a non-empty key does.
    pub fn is_valid(&self) -> bool {
        !self.key.is_empty()
    }
}

impl fmt::Display for ObjectMeta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [x, y, z] = self.offset;
        write!(
            f,
            "key={};o={x},{y},{z};rank={};order={}",
            self.key, self.rank, self.order
        )
    }
}

/// The root object's settings, stored on the sprite as `rank=<rank>;hidden=<0|1>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootProps {
    pub rank: i32,
    pub hidden: bool,
}

impl Default for RootProps {
    fn default() -> Self {
        Self {
            rank: -1,
            hidden: false,
        }
    }
}

impl RootProps {
    /// Reads `rank=<n>;hidden=<n>`. Text that does not start with `rank=` and a number gives
    /// the defaults; a missing hidden part means shown.
    pub fn parse(text: &str) -> Self {
        let mut props = Self::default();
        let Some((rank, rest)) = text.strip_prefix("rank=").and_then(scan_int) else {
            return props;
        };
        props.rank = rank;
        if let Some((hidden, _)) = rest.strip_prefix(";hidden=").and_then(scan_int) {
            props.hidden = hidden != 0;
        }
        props
    }
}

impl fmt::Display for RootProps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "rank={};hidden={}", self.rank, u8::from(self.hidden))
    }
}
