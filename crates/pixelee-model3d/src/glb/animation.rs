// SPDX-License-Identifier: GPL-2.0-only

//! Animation clips: node channels with Step, Linear or Cubic Spline keys.

use serde_json::Value;

use super::accessor::{Buffers, MAX_ELEMENTS};
use super::issue::{self, ModelIssue, Result, require, warning};
use super::json;
use super::math::{Quat, normalized, slerp};

/// Longest key time, in seconds.
pub const MAX_SECONDS: f32 = 600.0;
/// Most key times and values all clips may hold together.
pub const MAX_SCALARS: usize = 8_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    Translation,
    Rotation,
    Scale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpolation {
    Step,
    Linear,
    CubicSpline,
}

/// Keys that animate one property of one node.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub node: usize,
    pub path: Path,
    pub interpolation: Interpolation,
    pub times: Vec<f32>,
    /// One value per key, or in-tangent, value and out-tangent per key for Cubic Spline.
    pub values: Vec<[f32; 4]>,
}

/// A named animation; `duration` is in milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub name: String,
    pub duration: i32,
    pub channels: Vec<Channel>,
}

impl Channel {
    fn key(&self, index: usize) -> [f32; 4] {
        match self.interpolation {
            Interpolation::CubicSpline => self.values[3 * index + 1],
            _ => self.values[index],
        }
    }

    /// The property value at `seconds`; values before the first key and after the last hold.
    pub fn sample(&self, seconds: f32) -> [f32; 4] {
        let next = self.times.partition_point(|&t| t <= seconds);
        let value = if next == 0 {
            self.key(0)
        } else if next == self.times.len() || self.interpolation == Interpolation::Step {
            self.key(next - 1)
        } else {
            let i = next - 1;
            let dt = self.times[next] - self.times[i];
            let u = (seconds - self.times[i]) / dt;
            match self.interpolation {
                Interpolation::CubicSpline => {
                    let (p0, m0) = (self.values[3 * i + 1], self.values[3 * i + 2]);
                    let (p1, m1) = (self.values[3 * next + 1], self.values[3 * next]);
                    let (u2, u3) = (u * u, u * u * u);
                    let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
                    let h10 = u3 - 2.0 * u2 + u;
                    let h01 = -2.0 * u3 + 3.0 * u2;
                    let h11 = u3 - u2;
                    [0, 1, 2, 3]
                        .map(|c| h00 * p0[c] + h10 * m0[c] * dt + h01 * p1[c] + h11 * m1[c] * dt)
                }
                _ if self.path == Path::Rotation => slerp(self.key(i), self.key(next), u),
                _ => {
                    let (a, b) = (self.key(i), self.key(next));
                    [0, 1, 2, 3].map(|c| a[c] + (b[c] - a[c]) * u)
                }
            }
        };
        if self.path == Path::Rotation {
            normalized(value as Quat)
        } else {
            value
        }
    }
}

/// Reads every animation. `matrix_nodes` marks nodes with a fixed matrix, which cannot animate.
pub fn read_clips(
    doc: &Value,
    buffers: &Buffers,
    matrix_nodes: &[bool],
    warnings: &mut Vec<&'static str>,
    canceled: &dyn Fn() -> bool,
) -> Result<Vec<Clip>> {
    let mut clips = Vec::new();
    let mut scalars = 0usize;
    for (index, animation) in json::array(doc, "animations")?.iter().enumerate() {
        require(!canceled(), issue::CANCELED)?;
        let samplers = json::array(animation, "samplers")?;
        let mut channels = Vec::new();
        for channel in json::array(animation, "channels")? {
            let target = channel
                .get("target")
                .ok_or(ModelIssue::new(issue::CHANNEL))?;
            let node = json::reference(target, "node", matrix_nodes.len())?;
            let path = match json::string(target, "path")? {
                Some("translation") => Some(Path::Translation),
                Some("rotation") => Some(Path::Rotation),
                Some("scale") => Some(Path::Scale),
                _ => None,
            };
            let (Some(node), Some(path)) = (node, path) else {
                if !warnings.contains(&warning::CHANNELS) {
                    warnings.push(warning::CHANNELS);
                }
                continue;
            };
            let sampler = json::index(channel, "sampler")?
                .and_then(|i| samplers.get(i))
                .ok_or(ModelIssue::new(issue::CHANNEL))?;
            let (Some(input), Some(output)) = (
                json::index(sampler, "input")?,
                json::index(sampler, "output")?,
            ) else {
                return Err(ModelIssue::new(issue::CHANNEL));
            };
            require(!matrix_nodes[node], issue::CHANNEL)?;
            let interpolation = match json::string(sampler, "interpolation")? {
                None | Some("LINEAR") => Interpolation::Linear,
                Some("STEP") => Interpolation::Step,
                Some("CUBICSPLINE") => Interpolation::CubicSpline,
                Some(_) => return Err(ModelIssue::new(issue::CHANNEL)),
            };
            let width = if path == Path::Rotation { 4 } else { 3 };
            let keys = buffers.count(input)?;
            let outputs = buffers.count(output)?;
            let per_key = if interpolation == Interpolation::CubicSpline {
                3
            } else {
                1
            };
            require(keys * per_key == outputs, issue::KEY_COUNTS)?;
            scalars += keys + outputs * width;
            require(scalars <= MAX_SCALARS, issue::ANIMATION_SIZE)?;
            let times = buffers.unpack(input, 1, MAX_ELEMENTS)?;
            let increasing = times.windows(2).all(|pair| pair[0] < pair[1]);
            let in_range = times.iter().all(|t| (0.0..=MAX_SECONDS).contains(t));
            require(increasing && in_range, issue::TIMESTAMPS)?;
            let raw = buffers.unpack(output, width, MAX_ELEMENTS)?;
            let values = raw
                .chunks_exact(width)
                .map(|v| {
                    let mut value = [0.0; 4];
                    value[..width].copy_from_slice(v);
                    value
                })
                .collect();
            channels.push(Channel {
                node,
                path,
                interpolation,
                times,
                values,
            });
        }
        let duration = channels
            .iter()
            .map(|c| (f64::from(*c.times.last().unwrap_or(&0.0)) * 1000.0).ceil() as i32)
            .max()
            .unwrap_or(0);
        if channels.is_empty() || duration <= 0 {
            continue;
        }
        let name = json::string(animation, "name")?
            .filter(|name| !name.is_empty())
            .map_or_else(|| format!("Clip {}", index + 1), str::to_owned);
        clips.push(Clip {
            name,
            duration,
            channels,
        });
    }
    Ok(clips)
}
