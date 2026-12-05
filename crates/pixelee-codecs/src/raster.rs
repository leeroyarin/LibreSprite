// SPDX-License-Identifier: GPL-2.0-only

use crate::{Error, FormatId, Result, flic, pcx, png_codec};
use image::codecs::{
    gif::{GifDecoder, GifEncoder, Repeat},
    jpeg::JpegEncoder,
};
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbaImage};
use pixelee_core::{Cel, Depth, Image, MAX_IMAGE_BYTES, MAX_IMAGE_DIMENSION, Sprite};
use std::io::{Cursor, Seek, Write};

const MAX_ANIMATION_BYTES: usize = 256 * 1024 * 1024;

pub fn decode(id: FormatId, bytes: &[u8]) -> Result<Sprite> {
    match id {
        FormatId::Png => png_codec::decode(bytes),
        FormatId::Gif => decode_gif(bytes),
        FormatId::Webp => decode_webp(bytes),
        FormatId::Pcx => pcx::decode(bytes),
        FormatId::Flic => flic::decode(bytes),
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

pub fn encode_frame(
    id: FormatId,
    sprite: &Sprite,
    frame: u16,
    writer: &mut (impl Write + Seek),
) -> Result<()> {
    if usize::from(frame) >= sprite.frames().len() {
        return Err(Error::Invalid("missing frame"));
    }
    if id == FormatId::Png {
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
        return png_codec::encode(
            &image,
            palette,
            (!background).then_some(sprite.transparent),
            writer,
        );
    }
    match id {
        FormatId::Gif => return encode_gif(sprite, writer),
        FormatId::Pcx => return pcx::encode(sprite, frame, writer),
        FormatId::Flic => return flic::encode(sprite, writer),
        _ => {}
    }
    let rendered = sprite.render(frame, None, false)?;
    if id == FormatId::Webp {
        let bytes = oxideav_webp::encode_rgba8(
            rendered.width().into(),
            rendered.height().into(),
            &rendered.to_bytes(),
            &oxideav_webp::EncodeOptions::default(),
        )
        .map_err(raster_error)?;
        writer.write_all(&bytes)?;
        return Ok(());
    }
    let rendered_bytes = rendered.to_bytes();
    if id == FormatId::Jpeg && rendered_bytes.chunks_exact(4).any(|pixel| pixel[3] != 255) {
        return Err(Error::Unsupported(
            "JPEG does not support alpha transparency".into(),
        ));
    }
    let image = RgbaImage::from_raw(
        rendered.width().into(),
        rendered.height().into(),
        rendered_bytes,
    )
    .ok_or(Error::Invalid("invalid rendered image"))?;
    let image = DynamicImage::ImageRgba8(image);
    let format = still_format(id)?;
    if format == ImageFormat::Jpeg {
        let rgb = DynamicImage::ImageRgb8(image.into_rgb8());
        return JpegEncoder::new_with_quality(writer, 90)
            .encode_image(&rgb)
            .map_err(raster_error);
    }
    image.write_to(writer, format).map_err(raster_error)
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

fn decode_gif(bytes: &[u8]) -> Result<Sprite> {
    let mut decoder = GifDecoder::new(Cursor::new(bytes)).map_err(raster_error)?;
    decoder.set_limits(limits()).map_err(raster_error)?;
    let (width, height) = decoder.dimensions();
    let (width, height) = dimensions(width, height)?;
    let mut sprite = Sprite::empty(width, height, Depth::Rgba)?;
    sprite.add_image_layer()?;
    for result in decoder.into_frames() {
        if sprite.frames().len() == usize::from(u16::MAX)
            || (sprite.frames().len() + 1) * usize::from(width) * usize::from(height) * 4
                > MAX_ANIMATION_BYTES
        {
            return Err(Error::Invalid("GIF exceeds the animation limits"));
        }
        let frame = result.map_err(raster_error)?;
        let (num, den) = frame.delay().numer_denom_ms();
        let duration = u16::try_from(num / den)
            .map_err(|_| Error::Invalid("GIF frame duration exceeds ASE timing range"))?;
        push_frame(&mut sprite, from_rgba(frame.into_buffer())?, duration)?;
    }
    if sprite.frames().is_empty() {
        return Err(Error::Invalid("GIF contains no frames"));
    }
    Ok(sprite)
}

fn encode_gif(sprite: &Sprite, writer: impl Write) -> Result<()> {
    if sprite.frames().is_empty() {
        return Err(Error::Invalid("GIF requires at least one frame"));
    }
    let mut encoder = GifEncoder::new(writer);
    encoder.set_repeat(Repeat::Infinite).map_err(raster_error)?;
    for (index, frame) in sprite.frames().iter().enumerate() {
        let image = sprite.render(index as u16, None, false)?;
        let buffer = RgbaImage::from_raw(
            image.width().into(),
            image.height().into(),
            image.to_bytes(),
        )
        .ok_or(Error::Invalid("invalid rendered GIF frame"))?;
        let delay = image::Delay::from_numer_denom_ms(frame.duration().into(), 1);
        let frame = image::Frame::from_parts(buffer, 0, 0, delay);
        encoder.encode_frame(frame).map_err(raster_error)?;
    }
    Ok(())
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
