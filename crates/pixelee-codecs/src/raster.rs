// SPDX-License-Identifier: GPL-2.0-only

use crate::options::{ExportOptions, GifOptions, IcoEntry, IcoOptions, JpegOptions, WebpOptions};
use crate::{Error, FormatId, Result, flic, gif_codec, pcx, png_codec};
use image::codecs::{
    bmp::BmpEncoder,
    ico::{IcoDecoder, IcoEncoder, IcoFrame},
    jpeg::JpegEncoder,
    tga::TgaEncoder,
};
use image::{
    ColorType, DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageFormat,
    ImageReader, RgbaImage,
};
use pixelee_core::{Cel, ColorProfile, Depth, Image, MAX_IMAGE_BYTES, MAX_IMAGE_DIMENSION, Sprite};
use std::io::{Cursor, Seek, Write};
use std::time::Duration;

const MAX_ANIMATION_BYTES: usize = 256 * 1024 * 1024;
const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

pub fn decode(id: FormatId, bytes: &[u8]) -> Result<Sprite> {
    match id {
        FormatId::Png => png_codec::decode(bytes),
        FormatId::Gif => gif_codec::decode(bytes),
        FormatId::Webp => decode_webp(bytes),
        FormatId::Pcx => pcx::decode(bytes),
        FormatId::Flic => flic::decode(bytes),
        FormatId::Jpeg => decode_jpeg(bytes),
        FormatId::Ico => decode_ico(bytes),
        _ => {
            let format = still_format(id)?;
            let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
            reader.limits(limits());
            let decoder = reader.into_decoder().map_err(raster_error)?;
            let (width, height) = decoder.dimensions();
            dimensions(width, height)?;
            let image = DynamicImage::from_decoder(decoder)
                .map_err(raster_error)?
                .into_rgba8();
            Ok(Sprite::from_image(from_rgba(image)?)?)
        }
    }
}

pub fn decode_ico_entries(bytes: &[u8]) -> Result<Vec<IcoEntry>> {
    if bytes.len() < 6 {
        return Err(Error::Invalid("ICO header is too short"));
    }
    let reserved = u16::from_le_bytes([bytes[0], bytes[1]]);
    let image_type = u16::from_le_bytes([bytes[2], bytes[3]]);
    let count = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
    if reserved != 0 || image_type != 1 || count == 0 {
        return Err(Error::Invalid("invalid ICO header"));
    }
    let dir_size = count
        .checked_mul(16)
        .ok_or(Error::Invalid("ICO directory overflow"))?;
    let dir_end = 6usize
        .checked_add(dir_size)
        .ok_or(Error::Invalid("ICO directory overflow"))?;
    if bytes.len() < dir_end {
        return Err(Error::Invalid("truncated ICO directory"));
    }

    let mut entries = Vec::with_capacity(count.min(256));
    let mut total_decoded_bytes = 0usize;
    for index in 0..count {
        let entry = &bytes[6 + index * 16..6 + (index + 1) * 16];
        let dir_w = if entry[0] == 0 {
            256
        } else {
            u16::from(entry[0])
        };
        let dir_h = if entry[1] == 0 {
            256
        } else {
            u16::from(entry[1])
        };
        let dir_bytes = usize::from(dir_w)
            .saturating_mul(usize::from(dir_h))
            .saturating_mul(4);
        total_decoded_bytes = total_decoded_bytes.saturating_add(dir_bytes);
        if total_decoded_bytes > MAX_ANIMATION_BYTES {
            return Err(Error::Invalid("ICO entries exceed memory limit"));
        }
        let dir_bpp = u16::from_le_bytes([entry[6], entry[7]]);
        let data_size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let data_offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let data_end = data_offset
            .checked_add(data_size)
            .ok_or(Error::Invalid("ICO entry offset overflow"))?;
        let payload = bytes
            .get(data_offset..data_end)
            .ok_or(Error::Invalid("truncated ICO entry payload"))?;

        let sprite = decode_single_ico_payload(entry, payload)?;
        let actual_bytes = usize::from(sprite.width)
            .saturating_mul(usize::from(sprite.height))
            .saturating_mul(4);
        total_decoded_bytes = total_decoded_bytes
            .saturating_sub(dir_bytes)
            .saturating_add(actual_bytes);
        if total_decoded_bytes > MAX_ANIMATION_BYTES {
            return Err(Error::Invalid("ICO entries exceed memory limit"));
        }
        let bpp = if dir_bpp != 0 {
            dir_bpp
        } else if !payload.starts_with(PNG_MAGIC) && payload.len() >= 16 {
            u16::from_le_bytes([payload[14], payload[15]])
        } else {
            32
        };
        entries.push(IcoEntry {
            width: if sprite.width > 0 {
                sprite.width
            } else {
                dir_w
            },
            height: if sprite.height > 0 {
                sprite.height
            } else {
                dir_h
            },
            bits_per_pixel: bpp,
            sprite,
        });
    }
    Ok(entries)
}

fn decode_ico(bytes: &[u8]) -> Result<Sprite> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Ico);
    reader.limits(limits());
    if let Ok(decoder) = reader.into_decoder() {
        let (width, height) = decoder.dimensions();
        if dimensions(width, height).is_ok()
            && let Ok(image) = DynamicImage::from_decoder(decoder)
        {
            return Ok(Sprite::from_image(from_rgba(image.into_rgba8())?)?);
        }
    }
    decode_ico_entries(bytes)?
        .into_iter()
        .max_by_key(|entry| {
            (
                entry.bits_per_pixel,
                u32::from(entry.width) * u32::from(entry.height),
            )
        })
        .map(|entry| entry.sprite)
        .ok_or(Error::Invalid("ICO contains no images"))
}

fn decode_single_ico_payload(entry: &[u8], payload: &[u8]) -> Result<Sprite> {
    let mut single = Vec::with_capacity(22 + payload.len());
    single.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    single.extend_from_slice(&entry[..12]);
    single.extend_from_slice(&22u32.to_le_bytes());
    single.extend_from_slice(payload);

    if let Ok(mut decoder) = IcoDecoder::new(Cursor::new(&single))
        && decoder.set_limits(limits()).is_ok()
    {
        let (width, height) = decoder.dimensions();
        if dimensions(width, height).is_ok()
            && let Ok(image) = DynamicImage::from_decoder(decoder)
        {
            return Ok(Sprite::from_image(from_rgba(image.into_rgba8())?)?);
        }
    }

    if payload.starts_with(PNG_MAGIC)
        && let Ok(sprite) = png_codec::decode(payload)
    {
        return Ok(sprite);
    }

    if !payload.starts_with(PNG_MAGIC)
        && let Some(rgba) = decode_ico_24bpp_dib(entry, payload)?
    {
        return Ok(Sprite::from_image(rgba)?);
    }

    Err(Error::Codec("failed to decode ICO entry".to_string()))
}

fn decode_ico_24bpp_dib(entry: &[u8], payload: &[u8]) -> Result<Option<Image>> {
    if payload.len() < 40 {
        return Ok(None);
    }
    let header_size = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
    let dib_w = i32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
    let dib_h = i32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]);
    let planes = u16::from_le_bytes([payload[12], payload[13]]);
    let bpp = u16::from_le_bytes([payload[14], payload[15]]);
    let compression = u32::from_le_bytes([payload[16], payload[17], payload[18], payload[19]]);

    if header_size != 40 || planes != 1 || bpp != 24 || compression != 0 || dib_w <= 0 || dib_h <= 0
    {
        return Ok(None);
    }
    let expected_w = if entry[0] == 0 {
        256
    } else {
        i32::from(entry[0])
    };
    let expected_h = if entry[1] == 0 {
        256
    } else {
        i32::from(entry[1])
    };
    if dib_w != expected_w || dib_h != expected_h * 2 {
        return Ok(None);
    }

    let (w, h) = dimensions(expected_w as u32, expected_h as u32)?;
    let w_usize = usize::from(w);
    let h_usize = usize::from(h);
    let xor_stride = (w_usize * 3).div_ceil(4) * 4;
    let and_stride = w_usize.div_ceil(32) * 4;
    let xor_offset = 40usize;
    let and_offset = xor_offset + xor_stride * h_usize;
    let total = and_offset + and_stride * h_usize;
    if payload.len() < total {
        return Err(Error::Invalid("truncated 24bpp ICO DIB payload"));
    }

    let mut rgba = vec![0u8; w_usize * h_usize * 4];
    for y in 0..h_usize {
        let src_row = h_usize - 1 - y;
        let xor_row = &payload[xor_offset + src_row * xor_stride..][..w_usize * 3];
        let and_row = &payload[and_offset + src_row * and_stride..][..and_stride];
        for x in 0..w_usize {
            let bgr = &xor_row[x * 3..x * 3 + 3];
            let mask_bit = (and_row[x / 8] >> (7 - (x % 8))) & 1;
            let alpha = if mask_bit != 0 { 0 } else { 255 };
            let dst = (y * w_usize + x) * 4;
            rgba[dst..dst + 4].copy_from_slice(&[bgr[2], bgr[1], bgr[0], alpha]);
        }
    }
    Ok(Some(Image::from_bytes(w, h, Depth::Rgba, rgba)?))
}

fn decode_jpeg(bytes: &[u8]) -> Result<Sprite> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Jpeg);
    reader.limits(limits());
    let mut decoder = reader.into_decoder().map_err(raster_error)?;
    let (width, height) = decoder.dimensions();
    let (w, h) = dimensions(width, height)?;
    let profile = decoder
        .icc_profile()
        .map_err(raster_error)?
        .map(ColorProfile::icc)
        .transpose()?;
    let image = if decoder.color_type() == ColorType::L8 {
        let luma = DynamicImage::from_decoder(decoder)
            .map_err(raster_error)?
            .into_luma8();
        let mut gray = Vec::with_capacity(usize::from(w) * usize::from(h) * 2);
        for value in luma.into_raw() {
            gray.push(value);
            gray.push(255);
        }
        Image::from_bytes(w, h, Depth::Grayscale, gray)?
    } else {
        let rgba = DynamicImage::from_decoder(decoder)
            .map_err(raster_error)?
            .into_rgba8();
        from_rgba(rgba)?
    };
    let mut sprite = Sprite::from_image(image)?;
    sprite.set_color_profile(profile);
    Ok(sprite)
}

pub fn encode_sprite_with_options(
    id: FormatId,
    sprite: &Sprite,
    options: &ExportOptions,
    writer: &mut (impl Write + Seek),
) -> Result<()> {
    match id {
        FormatId::Gif => {
            let opts = match options {
                ExportOptions::None => GifOptions::default(),
                ExportOptions::Gif(opts) => opts.clone(),
                _ => return Err(Error::Invalid("export options do not match GIF format")),
            };
            let bytes = gif_codec::encode_with_options(sprite, &opts)?;
            writer.write_all(&bytes)?;
            Ok(())
        }
        FormatId::Webp => {
            let opts = match options {
                ExportOptions::None => WebpOptions::default(),
                ExportOptions::Webp(opts) => opts.clone(),
                _ => return Err(Error::Invalid("export options do not match WebP format")),
            };
            encode_webp_sprite(sprite, &opts, writer)
        }
        FormatId::Flic => {
            if !matches!(options, ExportOptions::None) {
                return Err(Error::Invalid("FLI/FLC does not accept export options"));
            }
            flic::encode(sprite, writer)
        }
        _ => encode_frame_with_options(id, sprite, 0, options, writer),
    }
}

pub fn encode_frame(
    id: FormatId,
    sprite: &Sprite,
    frame: u16,
    writer: &mut (impl Write + Seek),
) -> Result<()> {
    encode_frame_with_options(id, sprite, frame, &ExportOptions::None, writer)
}

pub fn encode_frame_with_options(
    id: FormatId,
    sprite: &Sprite,
    frame: u16,
    options: &ExportOptions,
    writer: &mut (impl Write + Seek),
) -> Result<()> {
    if usize::from(frame) >= sprite.frames().len() {
        return Err(Error::Invalid("missing frame"));
    }
    match id {
        FormatId::Gif => {
            let opts = match options {
                ExportOptions::None => GifOptions::default(),
                ExportOptions::Gif(opts) => opts.clone(),
                _ => return Err(Error::Invalid("export options do not match GIF format")),
            };
            let bytes = gif_codec::encode_with_options(sprite, &opts)?;
            writer.write_all(&bytes)?;
            return Ok(());
        }
        FormatId::Webp => {
            let opts = match options {
                ExportOptions::None => WebpOptions::default(),
                ExportOptions::Webp(opts) => opts.clone(),
                _ => return Err(Error::Invalid("export options do not match WebP format")),
            };
            return encode_webp_frame(sprite, frame, &opts, writer);
        }
        FormatId::Jpeg => {
            let opts = match options {
                ExportOptions::None => JpegOptions::default(),
                ExportOptions::Jpeg(opts) => opts.clone(),
                _ => return Err(Error::Invalid("export options do not match JPEG format")),
            };
            return encode_jpeg(sprite, frame, &opts, writer);
        }
        FormatId::Ico => {
            let opts = match options {
                ExportOptions::None => IcoOptions::default(),
                ExportOptions::Ico(opts) => opts.clone(),
                _ => return Err(Error::Invalid("export options do not match ICO format")),
            };
            return encode_ico(sprite, frame, &opts, writer);
        }
        FormatId::Flic => {
            if !matches!(options, ExportOptions::None) {
                return Err(Error::Invalid("FLI/FLC does not accept export options"));
            }
            return flic::encode(sprite, writer);
        }
        FormatId::Pcx => {
            if !matches!(options, ExportOptions::None) {
                return Err(Error::Invalid("PCX does not accept export options"));
            }
            return pcx::encode(sprite, frame, writer);
        }
        FormatId::Png => {
            if !matches!(options, ExportOptions::None) {
                return Err(Error::Invalid("PNG does not accept export options"));
            }
            return encode_png(sprite, frame, writer);
        }
        FormatId::Bmp | FormatId::Tga | FormatId::Qoi => {
            if !matches!(options, ExportOptions::None) {
                return Err(Error::Invalid("format does not accept export options"));
            }
        }
        _ => return Err(Error::Unsupported(format!("unsupported format {id:?}"))),
    }

    let rendered = sprite.render(frame, None, false)?;
    let w = u32::from(rendered.width());
    let h = u32::from(rendered.height());
    let rendered_bytes = rendered.to_bytes();

    match id {
        FormatId::Bmp => {
            let opaque = rendered_bytes.chunks_exact(4).all(|px| px[3] == 255);
            if opaque {
                let rgb: Vec<u8> = rendered_bytes
                    .chunks_exact(4)
                    .flat_map(|px| [px[0], px[1], px[2]])
                    .collect();
                BmpEncoder::new(writer)
                    .write_image(&rgb, w, h, ExtendedColorType::Rgb8)
                    .map_err(raster_error)
            } else {
                BmpEncoder::new(writer)
                    .write_image(&rendered_bytes, w, h, ExtendedColorType::Rgba8)
                    .map_err(raster_error)
            }
        }
        FormatId::Tga => TgaEncoder::new(writer)
            .disable_rle()
            .write_image(&rendered_bytes, w, h, ExtendedColorType::Rgba8)
            .map_err(raster_error),
        FormatId::Qoi => {
            let image = RgbaImage::from_raw(w, h, rendered_bytes)
                .ok_or(Error::Invalid("invalid rendered image"))?;
            DynamicImage::ImageRgba8(image)
                .write_to(writer, ImageFormat::Qoi)
                .map_err(raster_error)
        }
        _ => unreachable!(),
    }
}

fn encode_png(sprite: &Sprite, frame: u16, writer: &mut impl Write) -> Result<()> {
    let palette = sprite.palette(frame);
    let background = sprite
        .layers()
        .iter()
        .zip(sprite.visible_layers(None, false))
        .any(|(layer, visible)| layer.background() && visible);
    let image = match sprite.depth {
        Depth::Indexed if palette.len() <= 256 => sprite.render_indexed(frame, None, false)?,
        Depth::Grayscale => {
            let image = sprite.render(frame, None, false)?;
            let bytes = image
                .to_bytes()
                .chunks_exact(4)
                .flat_map(|pixel| [pixel[0], pixel[3]])
                .collect();
            Image::from_bytes(image.width(), image.height(), Depth::Grayscale, bytes)?
        }
        _ => sprite.render(frame, None, false)?,
    };
    png_codec::encode_with_icc(
        &image,
        palette,
        (!background).then_some(sprite.transparent),
        sprite.color_profile().and_then(ColorProfile::icc_bytes),
        writer,
    )
}

fn encode_jpeg(
    sprite: &Sprite,
    frame: u16,
    options: &JpegOptions,
    writer: &mut impl Write,
) -> Result<()> {
    options.validate()?;
    let rendered = sprite.render(frame, None, false)?;
    let rendered_bytes = rendered.to_bytes();
    if rendered_bytes.chunks_exact(4).any(|pixel| pixel[3] != 255) {
        return Err(Error::Unsupported(
            "JPEG does not support alpha transparency".into(),
        ));
    }
    let w = u32::from(rendered.width());
    let h = u32::from(rendered.height());
    let mut encoder = JpegEncoder::new_with_quality(writer, options.quality);
    if let Some(icc) = sprite.color_profile().and_then(ColorProfile::icc_bytes) {
        encoder
            .set_icc_profile(icc.to_vec())
            .map_err(|error| Error::Codec(error.to_string()))?;
    }
    if sprite.depth == Depth::Grayscale {
        let luma: Vec<u8> = rendered_bytes.chunks_exact(4).map(|px| px[0]).collect();
        encoder
            .write_image(&luma, w, h, ExtendedColorType::L8)
            .map_err(raster_error)
    } else {
        let rgb: Vec<u8> = rendered_bytes
            .chunks_exact(4)
            .flat_map(|px| [px[0], px[1], px[2]])
            .collect();
        encoder
            .write_image(&rgb, w, h, ExtendedColorType::Rgb8)
            .map_err(raster_error)
    }
}

fn encode_ico(
    sprite: &Sprite,
    frame: u16,
    options: &IcoOptions,
    writer: &mut impl Write,
) -> Result<()> {
    options.validate()?;
    let sizes = if options.sizes.is_empty() {
        let default = vec![(sprite.width, sprite.height)];
        IcoOptions::with_sizes(default.clone())?;
        default
    } else {
        options.sizes.clone()
    };

    let rendered = sprite.render(frame, None, false)?;
    let mut frames = Vec::with_capacity(sizes.len());
    for (w, h) in sizes {
        let resized = if w == rendered.width() && h == rendered.height() {
            rendered.to_bytes()
        } else {
            rendered.resize(w, h)?.to_bytes()
        };
        let ico_frame = IcoFrame::as_png(
            &resized,
            u32::from(w),
            u32::from(h),
            ExtendedColorType::Rgba8,
        )
        .map_err(raster_error)?;
        frames.push(ico_frame);
    }
    IcoEncoder::new(writer)
        .encode_images(&frames)
        .map_err(raster_error)
}

fn webp_encode_options(options: &WebpOptions) -> oxideav_webp::EncodeOptions {
    let mut encode_opts = oxideav_webp::EncodeOptions::default()
        .with_method(options.method)
        .with_loop_count(options.loop_count);
    if !options.lossless {
        encode_opts = encode_opts.with_quality(f32::from(options.quality));
    }
    encode_opts
}

fn encode_webp_frame(
    sprite: &Sprite,
    frame: u16,
    options: &WebpOptions,
    writer: &mut impl Write,
) -> Result<()> {
    options.validate()?;
    let rendered = sprite.render(frame, None, false)?;
    let encode_opts = webp_encode_options(options);
    let bytes = oxideav_webp::encode_rgba8(
        rendered.width().into(),
        rendered.height().into(),
        &rendered.to_bytes(),
        &encode_opts,
    )
    .map_err(raster_error)?;
    writer.write_all(&bytes)?;
    Ok(())
}

fn encode_webp_sprite(
    sprite: &Sprite,
    options: &WebpOptions,
    writer: &mut impl Write,
) -> Result<()> {
    options.validate()?;
    if sprite.frames().is_empty() {
        return Err(Error::Invalid("WebP requires at least one frame"));
    }
    if sprite.frames().len() == 1 {
        return encode_webp_frame(sprite, 0, options, writer);
    }
    if !options.lossless {
        return Err(Error::Unsupported(
            "animated WebP export supports lossless mode only".into(),
        ));
    }
    let total_bytes = sprite
        .frames()
        .len()
        .saturating_mul(usize::from(sprite.width))
        .saturating_mul(usize::from(sprite.height))
        .saturating_mul(4);
    if total_bytes > MAX_ANIMATION_BYTES {
        return Err(Error::Invalid("WebP animation exceeds memory limit"));
    }

    let mut frames = Vec::with_capacity(sprite.frames().len());
    for (index, frame) in sprite.frames().iter().enumerate() {
        let rendered = sprite.render(index as u16, None, false)?;
        let webp_img = oxideav_webp::WebpImage::from_rgba8(
            rendered.width().into(),
            rendered.height().into(),
            rendered.to_bytes(),
        )
        .map_err(raster_error)?;
        let delay = Duration::from_millis(u64::from(frame.duration()));
        frames.push(oxideav_webp::Frame::new(webp_img, Some(delay)));
    }
    let encode_opts = oxideav_webp::EncodeOptions::default()
        .with_method(options.method)
        .with_loop_count(options.loop_count);
    let bytes = oxideav_webp::encode_animation(&frames, &encode_opts).map_err(raster_error)?;
    writer.write_all(&bytes)?;
    Ok(())
}

fn still_format(id: FormatId) -> Result<ImageFormat> {
    match id {
        FormatId::Bmp => Ok(ImageFormat::Bmp),
        FormatId::Ico => Ok(ImageFormat::Ico),
        FormatId::Jpeg => Ok(ImageFormat::Jpeg),
        FormatId::Qoi => Ok(ImageFormat::Qoi),
        FormatId::Tga => Ok(ImageFormat::Tga),
        _ => Err(Error::Unsupported(format!("unsupported format {id:?}"))),
    }
}

fn limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION.into());
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION.into());
    limits.max_alloc = Some(MAX_IMAGE_BYTES as u64);
    limits
}

fn dimensions(width: u32, height: u32) -> Result<(u16, u16)> {
    if width == 0
        || height == 0
        || width > u32::from(MAX_IMAGE_DIMENSION)
        || height > u32::from(MAX_IMAGE_DIMENSION)
        || u64::from(width) * u64::from(height) * 4 > MAX_IMAGE_BYTES as u64
    {
        return Err(Error::Invalid(
            "image dimensions exceed the supported range",
        ));
    }
    Ok((width as u16, height as u16))
}

fn from_rgba(image: RgbaImage) -> Result<Image> {
    let (width, height) = dimensions(image.width(), image.height())?;
    Ok(Image::from_bytes(
        width,
        height,
        Depth::Rgba,
        image.into_raw(),
    )?)
}

fn decode_webp(bytes: &[u8]) -> Result<Sprite> {
    let info = oxideav_webp::info(bytes).map_err(raster_error)?;
    let (width, height) = dimensions(info.width, info.height)?;
    if info.frames > u32::from(u16::MAX)
        || u64::from(info.frames) * u64::from(width) * u64::from(height) * 4
            > MAX_ANIMATION_BYTES as u64
    {
        return Err(Error::Invalid("WebP exceeds the animation limits"));
    }
    let options = oxideav_webp::DecodeOptions::default()
        .with_max_width(Some(MAX_IMAGE_DIMENSION.into()))
        .with_max_height(Some(MAX_IMAGE_DIMENSION.into()))
        .with_max_pixels(Some((MAX_IMAGE_BYTES / 4) as u64))
        .with_max_bytes(Some(crate::MAX_FILE_BYTES as u64));
    let frames = oxideav_webp::decode_all_with(bytes, &options).map_err(raster_error)?;
    let mut sprite = Sprite::empty(width, height, Depth::Rgba)?;
    sprite.add_image_layer()?;
    for frame in frames {
        let duration = frame.delay.map_or(100, |delay| delay.as_millis());
        let duration = u16::try_from(duration)
            .map_err(|_| Error::Invalid("WebP frame duration exceeds ASE timing range"))?;
        let image = Image::from_bytes(width, height, Depth::Rgba, frame.image.to_rgba8())?;
        push_frame(&mut sprite, image, duration)?;
    }
    if sprite.frames().is_empty() {
        return Err(Error::Invalid("WebP contains no frames"));
    }
    Ok(sprite)
}

fn push_frame(sprite: &mut Sprite, image: Image, duration: u16) -> Result<()> {
    let frame = sprite.append_frame(duration)?;
    let layer = sprite
        .layer_id_at(0)
        .expect("animation decoder added an image layer");
    sprite.set_cel(frame, layer, Cel::image(image))?;
    Ok(())
}

fn raster_error(error: impl std::fmt::Display) -> Error {
    Error::Codec(error.to_string())
}
