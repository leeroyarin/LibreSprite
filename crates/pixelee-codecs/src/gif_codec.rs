// SPDX-License-Identifier: GPL-2.0-only

use crate::options::GifOptions;
use crate::{Error, Result};
use pixelee_core::ink::RgbMap;
use pixelee_core::quantize::PaletteOptimizer;
use pixelee_core::{
    BlendMode, Cel, CelData, Depth, Image, LayerFlag, MAX_IMAGE_BYTES, PaletteEntry, Rgba, Sprite,
};
use std::collections::HashMap;

const GIF87A: &[u8; 6] = b"GIF87a";
const GIF89A: &[u8; 6] = b"GIF89a";
const INTERLACE_PASSES: [(usize, usize); 4] = [(0, 8), (4, 8), (2, 4), (1, 2)];
const MAX_LZW_CODES: usize = 4096;
const MAX_GIF_ANIMATION_BYTES: usize = 256 * 1024 * 1024;

#[derive(Clone, Copy, Default)]
struct GraphicControl {
    disposal: u8,
    transparent: Option<u8>,
    delay_cs: u16,
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn read_u8(&mut self) -> Result<u8> {
        let byte = *self
            .bytes
            .get(self.pos)
            .ok_or(Error::Invalid("unexpected EOF in GIF stream"))?;
        self.pos += 1;
        Ok(byte)
    }

    fn read_u16(&mut self) -> Result<u16> {
        let lo = self.read_u8()?;
        let hi = self.read_u8()?;
        Ok(u16::from_le_bytes([lo, hi]))
    }

    fn read_exact(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or(Error::Invalid("GIF offset overflow"))?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or(Error::Invalid("unexpected EOF in GIF stream"))?;
        self.pos = end;
        Ok(slice)
    }

    fn skip_sub_blocks(&mut self) -> Result<()> {
        loop {
            let len = usize::from(self.read_u8()?);
            if len == 0 {
                return Ok(());
            }
            self.read_exact(len)?;
        }
    }

    fn read_sub_blocks(&mut self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let len = usize::from(self.read_u8()?);
            if len == 0 {
                return Ok(out);
            }
            out.extend_from_slice(self.read_exact(len)?);
        }
    }
}

fn read_color_table(reader: &mut Reader<'_>, count: usize) -> Result<Vec<[u8; 3]>> {
    let raw = reader.read_exact(count * 3)?;
    Ok(raw
        .chunks_exact(3)
        .map(|rgb| [rgb[0], rgb[1], rgb[2]])
        .collect())
}

fn decode_lzw(min_code_size: u8, data: &[u8], expected_pixels: usize) -> Result<Vec<u8>> {
    if !(2..=11).contains(&min_code_size) {
        return Err(Error::Invalid("invalid GIF LZW minimum code size"));
    }
    let clear_code = 1u16 << min_code_size;
    let eoi_code = clear_code + 1;
    let mut code_size = u32::from(min_code_size) + 1;
    let mut next_code = eoi_code + 1;
    let mut mask = (1u32 << code_size) - 1;

    let mut prefixes = [0u16; MAX_LZW_CODES];
    let mut suffixes = [0u8; MAX_LZW_CODES];
    for i in 0..clear_code {
        suffixes[usize::from(i)] = i as u8;
    }

    let mut pixels = Vec::with_capacity(expected_pixels);
    let mut stack = Vec::with_capacity(MAX_LZW_CODES);
    let mut bit_buf: u32 = 0;
    let mut bit_count: u32 = 0;
    let mut byte_pos = 0usize;
    let mut prev_code: Option<u16> = None;
    let mut first_char: u8 = 0;

    'outer: loop {
        while bit_count < code_size {
            if byte_pos >= data.len() {
                break 'outer;
            }
            bit_buf |= u32::from(data[byte_pos]) << bit_count;
            bit_count += 8;
            byte_pos += 1;
        }
        let code = (bit_buf & mask) as u16;
        bit_buf >>= code_size;
        bit_count -= code_size;

        if code == clear_code {
            code_size = u32::from(min_code_size) + 1;
            next_code = eoi_code + 1;
            mask = (1u32 << code_size) - 1;
            prev_code = None;
            continue;
        }
        if code == eoi_code {
            break;
        }

        let in_code = code;
        stack.clear();
        let mut cur = if code < next_code {
            code
        } else if code == next_code {
            let Some(prev) = prev_code else {
                return Err(Error::Codec("corrupt GIF LZW stream".to_string()));
            };
            stack.push(first_char);
            prev
        } else {
            return Err(Error::Codec("invalid GIF LZW code".to_string()));
        };

        while cur >= clear_code {
            if stack.len() >= MAX_LZW_CODES {
                return Err(Error::Codec("GIF LZW dictionary cycle".to_string()));
            }
            stack.push(suffixes[usize::from(cur)]);
            cur = prefixes[usize::from(cur)];
        }
        first_char = cur as u8;
        stack.push(first_char);

        while let Some(byte) = stack.pop() {
            if pixels.len() < expected_pixels {
                pixels.push(byte);
            }
        }

        if let Some(prev) = prev_code
            && usize::from(next_code) < MAX_LZW_CODES
        {
            prefixes[usize::from(next_code)] = prev;
            suffixes[usize::from(next_code)] = first_char;
            next_code += 1;
            if u32::from(next_code) > mask && code_size < 12 {
                code_size += 1;
                mask = (1u32 << code_size) - 1;
            }
        }
        prev_code = Some(in_code);

        if pixels.len() >= expected_pixels {
            break;
        }
    }

    if pixels.len() < expected_pixels {
        return Err(Error::Invalid("truncated GIF image data"));
    }
    Ok(pixels)
}

fn deinterlace_indices(indices: Vec<u8>, width: usize, height: usize) -> Vec<u8> {
    let mut out = vec![0u8; width * height];
    let mut src_row = 0usize;
    for (start, step) in INTERLACE_PASSES {
        let mut y = start;
        while y < height {
            let src_start = src_row * width;
            let dst_start = y * width;
            out[dst_start..dst_start + width]
                .copy_from_slice(&indices[src_start..src_start + width]);
            src_row += 1;
            y += step;
        }
    }
    out
}

pub fn decode(bytes: &[u8]) -> Result<Sprite> {
    if bytes.len() < 13 {
        return Err(Error::Invalid("GIF stream is too short"));
    }
    let mut reader = Reader::new(bytes);
    let header = reader.read_exact(6)?;
    if header != GIF87A && header != GIF89A {
        return Err(Error::Invalid("invalid GIF header"));
    }
    let width = reader.read_u16()?;
    let height = reader.read_u16()?;
    if width == 0 || height == 0 {
        return Err(Error::Invalid("GIF dimensions must be positive"));
    }
    if width > pixelee_core::MAX_IMAGE_DIMENSION || height > pixelee_core::MAX_IMAGE_DIMENSION {
        return Err(Error::Sprite(pixelee_core::Error::ImageTooLarge));
    }
    let lsd_packed = reader.read_u8()?;
    let _bg_index = reader.read_u8()?;
    let _aspect = reader.read_u8()?;

    let pixel_count = usize::from(width) * usize::from(height);
    let frame_rgba_bytes = pixel_count.saturating_mul(4);
    if frame_rgba_bytes > MAX_IMAGE_BYTES {
        return Err(Error::Sprite(pixelee_core::Error::ImageTooLarge));
    }

    let global_ct = if lsd_packed & 0x80 != 0 {
        let count = 1usize << ((lsd_packed & 0x07) + 1);
        Some(read_color_table(&mut reader, count)?)
    } else {
        None
    };

    let mut gce = GraphicControl::default();
    let mut rgba_canvas = vec![0u8; pixel_count * 4];
    let mut prev_rgba_canvas = vec![0u8; pixel_count * 4];

    // Track Indexed mode as long as accumulated distinct colors <= 256.
    let mut is_indexed = true;
    let mut is_background = false;
    let mut palette: Vec<Rgba> = Vec::new();
    let mut color_to_idx: HashMap<[u8; 3], u8> = HashMap::new();
    let mut transparent_idx: Option<u8> = None;
    let mut idx_canvas = vec![0u8; pixel_count];
    let mut prev_idx_canvas = vec![0u8; pixel_count];

    let mut indexed_frames: Vec<(u16, Vec<u8>)> = Vec::new();
    let mut rgba_frames: Vec<(u16, Vec<u8>)> = Vec::new();

    let promote_to_rgba = |indexed_frames: &mut Vec<(u16, Vec<u8>)>,
                           rgba_frames: &mut Vec<(u16, Vec<u8>)>,
                           palette: &[Rgba],
                           transparent_idx: Option<u8>,
                           is_background: bool| {
        for (duration, idxs) in indexed_frames.drain(..) {
            let mut rgba = Vec::with_capacity(pixel_count * 4);
            for &idx in &idxs {
                if !is_background && transparent_idx == Some(idx) {
                    rgba.extend_from_slice(&[0, 0, 0, 0]);
                } else {
                    let color = palette
                        .get(usize::from(idx))
                        .copied()
                        .unwrap_or([0, 0, 0, 255]);
                    rgba.extend_from_slice(&[color[0], color[1], color[2], 255]);
                }
            }
            rgba_frames.push((duration, rgba));
        }
    };

    loop {
        if reader.pos >= reader.bytes.len() {
            break;
        }
        let marker = reader.read_u8()?;
        match marker {
            0x3B => break,
            0x21 => {
                let label = reader.read_u8()?;
                if label == 0xF9 {
                    let block = reader.read_sub_blocks()?;
                    if block.len() < 4 {
                        return Err(Error::Invalid("truncated GIF graphic control extension"));
                    }
                    let packed = block[0];
                    gce = GraphicControl {
                        disposal: (packed >> 2) & 0x07,
                        transparent: (packed & 0x01 != 0).then_some(block[3]),
                        delay_cs: u16::from_le_bytes([block[1], block[2]]),
                    };
                } else {
                    reader.skip_sub_blocks()?;
                }
            }
            0x2C => {
                let left = reader.read_u16()?;
                let top = reader.read_u16()?;
                let img_w = reader.read_u16()?;
                let img_h = reader.read_u16()?;
                let packed = reader.read_u8()?;
                if img_w == 0 || img_h == 0 {
                    return Err(Error::Invalid("GIF frame dimensions must be positive"));
                }
                if img_w > pixelee_core::MAX_IMAGE_DIMENSION
                    || img_h > pixelee_core::MAX_IMAGE_DIMENSION
                    || usize::from(img_w)
                        .saturating_mul(usize::from(img_h))
                        .saturating_mul(4)
                        > MAX_IMAGE_BYTES
                {
                    return Err(Error::Sprite(pixelee_core::Error::ImageTooLarge));
                }
                let frame_idx = indexed_frames.len() + rgba_frames.len();
                if frame_idx >= usize::from(u16::MAX)
                    || frame_idx.saturating_add(1).saturating_mul(frame_rgba_bytes)
                        > MAX_GIF_ANIMATION_BYTES
                {
                    return Err(Error::Invalid("GIF exceeds animation limits"));
                }
                let local_ct = if packed & 0x80 != 0 {
                    let count = 1usize << ((packed & 0x07) + 1);
                    Some(read_color_table(&mut reader, count)?)
                } else {
                    None
                };
                let color_table = local_ct
                    .as_deref()
                    .or(global_ct.as_deref())
                    .ok_or(Error::Invalid("GIF frame missing color table"))?;

                let min_code_size = reader.read_u8()?;
                let lzw_bytes = reader.read_sub_blocks()?;
                let expected = usize::from(img_w) * usize::from(img_h);
                let raw_indices = decode_lzw(min_code_size, &lzw_bytes, expected)?;
                let frame_indices = if packed & 0x40 != 0 {
                    deinterlace_indices(raw_indices, usize::from(img_w), usize::from(img_h))
                } else {
                    raw_indices
                };

                let covers_screen = left == 0 && top == 0 && img_w >= width && img_h >= height;

                // Determine if frame pixels actually use the GCE transparent index.
                let mut frame_uses_transparency = !covers_screen && frame_idx == 0;
                if let Some(t) = gce.transparent
                    && frame_indices.contains(&t)
                {
                    frame_uses_transparency = true;
                }

                if frame_idx == 0 {
                    is_background = !frame_uses_transparency;
                    if !is_background {
                        palette.push([0, 0, 0, 0]);
                        transparent_idx = Some(0);
                        idx_canvas.fill(0);
                    }
                } else if is_indexed && frame_uses_transparency && is_background {
                    // Background frame followed by transparent frame needs a transparent slot.
                    if palette.len() < 256 {
                        let slot = palette.len() as u8;
                        palette.push([0, 0, 0, 0]);
                        transparent_idx = Some(slot);
                        is_background = false;
                    } else {
                        is_indexed = false;
                        promote_to_rgba(
                            &mut indexed_frames,
                            &mut rgba_frames,
                            &palette,
                            transparent_idx,
                            is_background,
                        );
                    }
                }

                if gce.disposal == 3 {
                    prev_rgba_canvas.copy_from_slice(&rgba_canvas);
                    if is_indexed {
                        prev_idx_canvas.copy_from_slice(&idx_canvas);
                    }
                }

                // Map local/global color table indices to accumulated indexed palette if possible.
                let mut idx_map = vec![None::<u8>; color_table.len()];
                if is_indexed {
                    let mut used = vec![false; color_table.len()];
                    for &src_idx in &frame_indices {
                        if let Some(slot) = used.get_mut(usize::from(src_idx)) {
                            *slot = true;
                        }
                    }
                    for (src_idx, &rgb) in color_table.iter().enumerate() {
                        if gce.transparent == Some(src_idx as u8) {
                            continue;
                        }
                        if !used[src_idx] {
                            continue;
                        }
                        if let Some(&mapped) = color_to_idx.get(&rgb) {
                            idx_map[src_idx] = Some(mapped);
                        } else if palette.len() < 256 {
                            let new_idx = palette.len() as u8;
                            palette.push([rgb[0], rgb[1], rgb[2], 255]);
                            color_to_idx.insert(rgb, new_idx);
                            idx_map[src_idx] = Some(new_idx);
                        } else {
                            is_indexed = false;
                            promote_to_rgba(
                                &mut indexed_frames,
                                &mut rgba_frames,
                                &palette,
                                transparent_idx,
                                is_background,
                            );
                            break;
                        }
                    }
                }

                let max_x = usize::from(width);
                let max_y = usize::from(height);
                for sy in 0..usize::from(img_h) {
                    let dy = usize::from(top) + sy;
                    if dy >= max_y {
                        break;
                    }
                    for sx in 0..usize::from(img_w) {
                        let dx = usize::from(left) + sx;
                        if dx >= max_x {
                            break;
                        }
                        let src_idx = frame_indices[sy * usize::from(img_w) + sx];
                        if gce.transparent == Some(src_idx) {
                            continue;
                        }
                        let rgb = color_table
                            .get(usize::from(src_idx))
                            .copied()
                            .ok_or(Error::Invalid("GIF pixel index out of color table bounds"))?;
                        let dst_off = (dy * max_x + dx) * 4;
                        rgba_canvas[dst_off..dst_off + 4]
                            .copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                        if is_indexed {
                            idx_canvas[dy * max_x + dx] = idx_map[usize::from(src_idx)]
                                .ok_or(Error::Invalid("GIF color map missing pixel"))?;
                        }
                    }
                }

                let duration = if gce.delay_cs == 0 {
                    100
                } else {
                    gce.delay_cs.saturating_mul(10)
                };

                if is_indexed {
                    indexed_frames.push((duration, idx_canvas.clone()));
                } else {
                    rgba_frames.push((duration, rgba_canvas.clone()));
                }

                match gce.disposal {
                    2 => {
                        if is_indexed && is_background {
                            if palette.len() < 256 {
                                let slot = palette.len() as u8;
                                palette.push([0, 0, 0, 0]);
                                transparent_idx = Some(slot);
                                is_background = false;
                            } else {
                                is_indexed = false;
                                promote_to_rgba(
                                    &mut indexed_frames,
                                    &mut rgba_frames,
                                    &palette,
                                    transparent_idx,
                                    is_background,
                                );
                            }
                        }
                        let clear_idx = transparent_idx.unwrap_or(0);
                        for sy in 0..usize::from(img_h) {
                            let dy = usize::from(top) + sy;
                            if dy >= max_y {
                                break;
                            }
                            for sx in 0..usize::from(img_w) {
                                let dx = usize::from(left) + sx;
                                if dx >= max_x {
                                    break;
                                }
                                let dst_off = (dy * max_x + dx) * 4;
                                rgba_canvas[dst_off..dst_off + 4].fill(0);
                                if is_indexed {
                                    idx_canvas[dy * max_x + dx] = clear_idx;
                                }
                            }
                        }
                    }
                    3 => {
                        if frame_idx == 0 {
                            if is_indexed && is_background {
                                if palette.len() < 256 {
                                    let slot = palette.len() as u8;
                                    palette.push([0, 0, 0, 0]);
                                    transparent_idx = Some(slot);
                                    is_background = false;
                                } else {
                                    is_indexed = false;
                                    promote_to_rgba(
                                        &mut indexed_frames,
                                        &mut rgba_frames,
                                        &palette,
                                        transparent_idx,
                                        is_background,
                                    );
                                }
                            }
                            rgba_canvas.fill(0);
                            if is_indexed {
                                idx_canvas.fill(transparent_idx.unwrap_or(0));
                            }
                        } else {
                            rgba_canvas.copy_from_slice(&prev_rgba_canvas);
                            if is_indexed {
                                idx_canvas.copy_from_slice(&prev_idx_canvas);
                            }
                        }
                    }
                    _ => {}
                }

                gce = GraphicControl::default();
            }
            _ => {
                return Err(Error::Invalid("unknown GIF block separator"));
            }
        }
    }

    if is_indexed {
        if indexed_frames.is_empty() {
            return Err(Error::Invalid("GIF contains no image frames"));
        }
        let mut sprite = Sprite::empty(width, height, Depth::Indexed)?;
        sprite.transparent = transparent_idx.unwrap_or(0);
        let layer_id = sprite.add_image_layer()?;
        if is_background {
            sprite.edit_layer(layer_id, |layer| {
                layer.set_flag(LayerFlag::Background, true);
                layer.set_name("Background");
            })?;
        }
        if palette.is_empty() {
            palette.push([0, 0, 0, 255]);
        }
        sprite.palettes.insert(
            0,
            palette
                .into_iter()
                .map(|color| PaletteEntry { color, name: None })
                .collect(),
        );
        for (duration, bytes) in indexed_frames {
            let frame = sprite.append_frame(duration)?;
            let image = Image::from_bytes(width, height, Depth::Indexed, bytes)?;
            sprite.set_cel(frame, layer_id, Cel::image(image))?;
        }
        Ok(sprite)
    } else {
        if rgba_frames.is_empty() {
            return Err(Error::Invalid("GIF contains no image frames"));
        }
        let mut sprite = Sprite::empty(width, height, Depth::Rgba)?;
        let layer_id = sprite.add_image_layer()?;
        for (duration, bytes) in rgba_frames {
            let frame = sprite.append_frame(duration)?;
            let image = Image::from_bytes(width, height, Depth::Rgba, bytes)?;
            sprite.set_cel(frame, layer_id, Cel::image(image))?;
        }
        Ok(sprite)
    }
}

fn can_preserve_indexed(sprite: &Sprite) -> bool {
    if sprite.depth != Depth::Indexed || sprite.palettes.len() > 1 {
        return false;
    }
    let visible = sprite.visible_layers(None, false);
    sprite
        .layers()
        .iter()
        .zip(visible)
        .all(|(layer, is_visible)| {
            layer.is_group()
                || !is_visible
                || (!layer.is_tilemap()
                    && (layer.background()
                        || (layer.blend() == BlendMode::Normal
                            && sprite.effective_layer_opacity(layer) == 255)))
        })
}

fn composite_indexed_frame(sprite: &Sprite, frame_index: u16) -> Result<Vec<Option<u8>>> {
    let w = usize::from(sprite.width);
    let h = usize::from(sprite.height);
    let mut out = vec![None; w * h];
    let frame = sprite
        .frame(frame_index)
        .ok_or(Error::Invalid("missing frame"))?;

    let visible = sprite.visible_layers(None, false);
    let mut draw_order: Vec<_> = sprite
        .layers()
        .iter()
        .zip(visible)
        .enumerate()
        .filter_map(|(index, (layer, is_visible))| {
            if layer.is_group() || !is_visible {
                return None;
            }
            Some((index, layer, frame.cel(layer.id())?))
        })
        .collect();
    draw_order.sort_by_key(|(index, _, cel)| (*index as i64 + i64::from(cel.z), cel.z));

    for (_, layer, cel) in draw_order {
        if cel.opacity < 255 {
            return Err(Error::Invalid("cel opacity requires RGBA compositing"));
        }
        let img_opt = match &cel.data {
            CelData::Pixels(img) => Some(img),
            CelData::Tilemap(_) => None,
            CelData::Link(to) => sprite.cel(*to, layer.id()).and_then(|c| match &c.data {
                CelData::Pixels(img) => Some(img),
                CelData::Tilemap(_) | CelData::Link(_) => None,
            }),
        };
        let Some(image) = img_opt else {
            continue;
        };
        let bg = layer.background();
        let bytes = image.to_bytes();
        let iw = usize::from(image.width());
        let ih = usize::from(image.height());
        for sy in 0..ih {
            let dy = i32::from(cel.y) + sy as i32;
            if dy < 0 || dy >= h as i32 {
                continue;
            }
            for sx in 0..iw {
                let dx = i32::from(cel.x) + sx as i32;
                if dx < 0 || dx >= w as i32 {
                    continue;
                }
                let idx = bytes[sy * iw + sx];
                if bg || idx != sprite.transparent {
                    out[dy as usize * w + dx as usize] = Some(idx);
                }
            }
        }
    }
    Ok(out)
}

struct EncodedGifFrames {
    palette: Vec<Rgba>,
    transparent_idx: Option<u8>,
    frames: Vec<Vec<Option<u8>>>,
}

fn build_frames_and_palette(sprite: &Sprite) -> Result<EncodedGifFrames> {
    let frame_count = sprite.frames().len();
    let w = usize::from(sprite.width);
    let h = usize::from(sprite.height);

    if can_preserve_indexed(sprite) {
        let mut frames = Vec::with_capacity(frame_count);
        let mut ok = true;
        for f in 0..frame_count {
            if let Ok(pixels) = composite_indexed_frame(sprite, f as u16) {
                frames.push(pixels);
            } else {
                ok = false;
                break;
            }
        }
        if ok {
            let any_none = frames.iter().any(|f| f.iter().any(Option::is_none));
            let base_palette = sprite.palette(0);
            if base_palette.len() <= 256 {
                let trans_conflicts =
                    any_none && frames.iter().any(|f| f.contains(&Some(sprite.transparent)));
                if !trans_conflicts {
                    let mut palette: Vec<Rgba> = base_palette.iter().map(|e| e.color).collect();
                    let trans_idx = if any_none {
                        let t = sprite.transparent;
                        if palette.len() <= usize::from(t) {
                            palette.resize(usize::from(t) + 1, [0, 0, 0, 0]);
                        }
                        Some(t)
                    } else {
                        None
                    };
                    if palette.is_empty() {
                        palette.push([0, 0, 0, 255]);
                    }
                    return Ok(EncodedGifFrames {
                        palette,
                        transparent_idx: trans_idx,
                        frames,
                    });
                }
            }
        }
    }

    // Render all frames to RGBA and quantize through E10 PaletteOptimizer + RgbMap.
    let mut rendered = Vec::with_capacity(frame_count);
    let mut has_transparent = false;
    for f in 0..frame_count {
        let img = sprite.render(f as u16, None, false)?;
        let bytes = img.to_bytes();
        if bytes.chunks_exact(4).any(|px| px[3] < 128) {
            has_transparent = true;
        }
        rendered.push(img);
    }

    let mask = has_transparent.then_some(0u8);
    let mut optimizer = PaletteOptimizer::new();
    for img in &rendered {
        for px in img.to_bytes().chunks_exact(4) {
            if px[3] >= 128 {
                optimizer.feed_color([px[0], px[1], px[2], 255]);
            }
        }
    }
    let mut palette = optimizer.calculate(256, mask);
    if palette.is_empty() {
        palette.push([0, 0, 0, 255]);
    }
    let entries: Vec<PaletteEntry> = palette
        .iter()
        .copied()
        .map(|color| PaletteEntry { color, name: None })
        .collect();
    let mut rgbmap = RgbMap::new(&entries, mask);

    let mut frames = Vec::with_capacity(frame_count);
    for img in &rendered {
        let mut frame_pixels = Vec::with_capacity(w * h);
        for px in img.to_bytes().chunks_exact(4) {
            if has_transparent && px[3] < 128 {
                frame_pixels.push(None);
            } else {
                let idx = rgbmap.map_color([px[0], px[1], px[2], 255]);
                frame_pixels.push(Some(idx));
            }
        }
        frames.push(frame_pixels);
    }
    Ok(EncodedGifFrames {
        palette,
        transparent_idx: mask,
        frames,
    })
}

struct BitWriter<'a> {
    out: &'a mut Vec<u8>,
    sub_block: Vec<u8>,
    bit_buf: u32,
    bit_count: u32,
}

impl<'a> BitWriter<'a> {
    fn new(out: &'a mut Vec<u8>) -> Self {
        Self {
            out,
            sub_block: Vec::with_capacity(255),
            bit_buf: 0,
            bit_count: 0,
        }
    }

    fn push_byte(&mut self, byte: u8) {
        self.sub_block.push(byte);
        if self.sub_block.len() == 255 {
            self.flush_sub_block();
        }
    }

    fn flush_sub_block(&mut self) {
        if !self.sub_block.is_empty() {
            self.out.push(self.sub_block.len() as u8);
            self.out.extend_from_slice(&self.sub_block);
            self.sub_block.clear();
        }
    }

    fn write_bits(&mut self, code: u16, bits: u32) {
        self.bit_buf |= u32::from(code) << self.bit_count;
        self.bit_count += bits;
        while self.bit_count >= 8 {
            self.push_byte((self.bit_buf & 0xFF) as u8);
            self.bit_buf >>= 8;
            self.bit_count -= 8;
        }
    }

    fn finish(mut self) {
        if self.bit_count > 0 {
            self.push_byte((self.bit_buf & 0xFF) as u8);
        }
        self.flush_sub_block();
        self.out.push(0x00);
    }
}

fn encode_lzw(out: &mut Vec<u8>, min_code_size: u8, pixels: &[u8]) {
    const HASH_SIZE: usize = 8192;
    const EMPTY_KEY: u32 = u32::MAX;

    out.push(min_code_size);
    let clear_code = 1u16 << min_code_size;
    let eoi_code = clear_code + 1;

    let mut keys = vec![EMPTY_KEY; HASH_SIZE];
    let mut vals = vec![0u16; HASH_SIZE];
    let mut code_size = u32::from(min_code_size) + 1;
    let mut next_code = eoi_code + 1;

    let mut writer = BitWriter::new(out);
    writer.write_bits(clear_code, code_size);

    if let Some((&first, rest)) = pixels.split_first() {
        let mut prefix = u16::from(first);
        for &byte in rest {
            let key = (u32::from(prefix) << 8) | u32::from(byte);
            let mut slot = ((key.wrapping_mul(2654435761)) >> 19) as usize & (HASH_SIZE - 1);
            let mut found = None;
            loop {
                let existing = keys[slot];
                if existing == EMPTY_KEY {
                    break;
                }
                if existing == key {
                    found = Some(vals[slot]);
                    break;
                }
                slot = (slot + 1) & (HASH_SIZE - 1);
            }

            if let Some(code) = found {
                prefix = code;
            } else {
                writer.write_bits(prefix, code_size);
                if usize::from(next_code) < MAX_LZW_CODES {
                    keys[slot] = key;
                    vals[slot] = next_code;
                    if usize::from(next_code) == (1usize << code_size) && code_size < 12 {
                        code_size += 1;
                    }
                    next_code += 1;
                } else {
                    writer.write_bits(clear_code, code_size);
                    keys.fill(EMPTY_KEY);
                    code_size = u32::from(min_code_size) + 1;
                    next_code = eoi_code + 1;
                }
                prefix = u16::from(byte);
            }
        }
        writer.write_bits(prefix, code_size);
    }

    writer.write_bits(eoi_code, code_size);
    writer.finish();
}

pub fn encode_with_options(sprite: &Sprite, options: &GifOptions) -> Result<Vec<u8>> {
    if sprite.width == 0 || sprite.height == 0 {
        return Err(Error::Invalid("GIF dimensions must be positive"));
    }
    if sprite.frames().is_empty() {
        return Err(Error::Invalid("sprite has no frames to encode"));
    }

    let EncodedGifFrames {
        palette,
        transparent_idx,
        frames,
    } = build_frames_and_palette(sprite)?;
    let color_count = palette.len().clamp(2, 256);
    let mut table_bits = 1u8;
    while (1usize << table_bits) < color_count {
        table_bits += 1;
    }
    let table_size = 1usize << table_bits;
    let min_code_size = table_bits.max(2);

    let w = usize::from(sprite.width);
    let h = usize::from(sprite.height);
    let mut out = Vec::with_capacity(64 + table_size * 3 + w * h);

    // Header + Logical Screen Descriptor
    out.extend_from_slice(GIF89A);
    out.extend_from_slice(&sprite.width.to_le_bytes());
    out.extend_from_slice(&sprite.height.to_le_bytes());
    let packed = 0x80 | 0x70 | (table_bits - 1);
    out.push(packed);
    out.push(transparent_idx.unwrap_or(0));
    out.push(0); // pixel aspect ratio

    // Global Color Table
    for i in 0..table_size {
        let color = palette.get(i).copied().unwrap_or([0, 0, 0, 255]);
        out.extend_from_slice(&color[..3]);
    }

    // Netscape 2.0 loop extension when animated & loop_animation enabled.
    if options.loop_animation && frames.len() > 1 {
        out.extend_from_slice(&[0x21, 0xFF, 0x0B]);
        out.extend_from_slice(b"NETSCAPE2.0");
        out.extend_from_slice(&[0x03, 0x01, 0x00, 0x00, 0x00]);
    }

    let mut canvas: Vec<Option<u8>> = vec![None; w * h];
    let fill_transparent = transparent_idx.unwrap_or(0);

    for (frame_idx, target) in frames.iter().enumerate() {
        // Determine dirty bounds relative to current canvas.
        let (mut left, mut top, mut right, mut bottom) = if frame_idx == 0 {
            (0usize, 0usize, w, h)
        } else {
            let mut min_x = w;
            let mut min_y = h;
            let mut max_x = 0usize;
            let mut max_y = 0usize;
            for y in 0..h {
                for x in 0..w {
                    let p = y * w + x;
                    if target[p] != canvas[p] {
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_x = max_x.max(x + 1);
                        max_y = max_y.max(y + 1);
                    }
                }
            }
            if min_x >= max_x || min_y >= max_y {
                (0, 0, 1, 1)
            } else {
                (min_x, min_y, max_x, max_y)
            }
        };

        // Look ahead to next frame: if any opaque pixel in target becomes transparent in next,
        // use RestoreToBackground (disposal = 2) covering all those cleared pixels.
        let disposal = if let Some(next_target) = frames.get(frame_idx + 1) {
            let mut needs_clear = false;
            let mut all_inside_bounds = true;
            for y in 0..h {
                for x in 0..w {
                    let p = y * w + x;
                    if target[p].is_some() && next_target[p].is_none() {
                        needs_clear = true;
                        if x < left || x >= right || y < top || y >= bottom {
                            all_inside_bounds = false;
                        }
                    }
                }
            }
            if needs_clear {
                if !all_inside_bounds {
                    left = 0;
                    top = 0;
                    right = w;
                    bottom = h;
                }
                2u8
            } else {
                1u8
            }
        } else {
            1u8
        };

        let bw = right - left;
        let bh = bottom - top;
        let duration_ms = sprite.frames()[frame_idx].duration();
        let delay_cs = duration_ms / 10;

        // Graphic Control Extension
        out.extend_from_slice(&[0x21, 0xF9, 0x04]);
        let gce_packed = (disposal << 2) | u8::from(transparent_idx.is_some());
        out.push(gce_packed);
        out.extend_from_slice(&delay_cs.to_le_bytes());
        out.push(fill_transparent);
        out.push(0x00);

        // Image Descriptor
        out.push(0x2C);
        out.extend_from_slice(&(left as u16).to_le_bytes());
        out.extend_from_slice(&(top as u16).to_le_bytes());
        out.extend_from_slice(&(bw as u16).to_le_bytes());
        out.extend_from_slice(&(bh as u16).to_le_bytes());
        out.push(if options.interlaced { 0x40 } else { 0x00 });

        // Frame pixels in sub-rect
        let mut rect_pixels = Vec::with_capacity(bw * bh);
        let emit_row = |y: usize, rect_pixels: &mut Vec<u8>| {
            for x in left..right {
                let p = y * w + x;
                let byte = match target[p] {
                    Some(idx)
                        if canvas[p] == Some(idx) && transparent_idx.is_some() && frame_idx > 0 =>
                    {
                        fill_transparent
                    }
                    Some(idx) => idx,
                    None => fill_transparent,
                };
                rect_pixels.push(byte);
            }
        };

        if options.interlaced {
            for (start, step) in INTERLACE_PASSES {
                let mut sy = start;
                while sy < bh {
                    emit_row(top + sy, &mut rect_pixels);
                    sy += step;
                }
            }
        } else {
            for sy in 0..bh {
                emit_row(top + sy, &mut rect_pixels);
            }
        }

        encode_lzw(&mut out, min_code_size, &rect_pixels);

        // Advance canvas according to chosen disposal method.
        if disposal == 2 {
            canvas.copy_from_slice(target);
            for y in top..bottom {
                for x in left..right {
                    canvas[y * w + x] = None;
                }
            }
        } else {
            canvas.copy_from_slice(target);
        }
    }

    out.push(0x3B);
    Ok(out)
}
