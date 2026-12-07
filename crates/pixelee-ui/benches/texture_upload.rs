// SPDX-License-Identifier: GPL-2.0-only

#![forbid(unsafe_code)]

use egui::{ColorImage, ImageData, TextureOptions, epaint::ImageDelta};
use pixelee_core::{Depth, Image};
use sdl3::video::GLProfile;
use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

fn format_ns(ns: f64) -> String {
    if ns < 1_000.0 {
        format!("{ns:>7.1}ns")
    } else if ns < 1_000_000.0 {
        format!("{:>7.2}us", ns / 1_000.0)
    } else {
        format!("{:>7.3}ms", ns / 1_000_000.0)
    }
}

fn report(name: &'static str, mut samples_ns: Vec<u128>, bytes_per_iter: usize) {
    samples_ns.sort_unstable();
    let count = samples_ns.len();
    let min = samples_ns[0] as f64;
    let max = samples_ns[count - 1] as f64;
    let median = samples_ns[count / 2] as f64;
    let p95 = samples_ns[(count * 95 / 100).min(count - 1)] as f64;
    let mean = samples_ns.iter().sum::<u128>() as f64 / count as f64;
    let mib_per_s = if median > 0.0 {
        (bytes_per_iter as f64 / (1024.0 * 1024.0)) / (median / 1_000_000_000.0)
    } else {
        0.0
    };
    println!(
        "{:<42} iters={:<5} min={} median={} mean={} p95={} max={} | median_throughput={mib_per_s:.2} MiB/s",
        name,
        count,
        format_ns(min),
        format_ns(median),
        format_ns(mean),
        format_ns(p95),
        format_ns(max),
    );
}

fn make_rgba_image(width: u16, height: u16, seed: u8) -> Image {
    let len = usize::from(width) * usize::from(height) * 4;
    let mut bytes = vec![0u8; len];
    for (idx, px) in bytes.chunks_exact_mut(4).enumerate() {
        px[0] = ((idx + usize::from(seed) * 13) & 0xff) as u8;
        px[1] = (((idx >> 4) + usize::from(seed) * 29) & 0xff) as u8;
        px[2] = (((idx >> 8) + usize::from(seed) * 47) & 0xff) as u8;
        px[3] = 255;
    }
    Image::from_bytes(width, height, Depth::Rgba, bytes).unwrap()
}

struct GlBenchContext {
    _sdl: sdl3::Sdl,
    _video: sdl3::VideoSubsystem,
    _window: sdl3::video::Window,
    _gl_ctx: sdl3::video::GLContext,
    gl: Arc<glow::Context>,
}

fn create_gl_bench_context() -> Result<GlBenchContext, String> {
    let sdl = sdl3::init().map_err(|error| error.to_string())?;
    let video = sdl.video().map_err(|error| error.to_string())?;
    video
        .gl_load_library_default()
        .map_err(|error| error.to_string())?;

    let build = |core: bool| -> Result<(sdl3::video::Window, sdl3::video::GLContext), String> {
        let attr = video.gl_attr();
        attr.reset();
        attr.set_double_buffer(true);
        attr.set_depth_size(0);
        attr.set_stencil_size(0);
        if core {
            attr.set_context_profile(GLProfile::Core);
            attr.set_context_version(3, 2);
            #[cfg(target_os = "macos")]
            attr.set_context_flags().forward_compatible().set();
        }
        let window = video
            .window("pixelee-bench", 64, 64)
            .opengl()
            .hidden()
            .build()
            .map_err(|error| error.to_string())?;
        let ctx = window
            .gl_create_context()
            .map_err(|error| error.to_string())?;
        window
            .gl_make_current(&ctx)
            .map_err(|error| error.to_string())?;
        Ok((window, ctx))
    };

    let (window, gl_ctx) = match build(true) {
        Ok(pair) => pair,
        Err(_) => build(false)?,
    };
    let gl = pixelee_platform::create_glow_context(&video)?;
    Ok(GlBenchContext {
        _sdl: sdl,
        _video: video,
        _window: window,
        _gl_ctx: gl_ctx,
        gl,
    })
}

fn run_benchmarks(smoke: bool) {
    let dim: u16 = if smoke { 256 } else { 2048 };
    let iters = if smoke { 3 } else { 25 };
    let patch_dim: usize = 64;
    let full_bytes = usize::from(dim) * usize::from(dim) * 4;
    let patch_bytes = patch_dim * patch_dim * 4;

    println!(
        "pixelee-studio texture upload benchmarks (dim={dim}x{dim}, smoke={smoke}, profile={})",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );

    let image_a = make_rgba_image(dim, dim, 1).to_bytes();
    let image_b = make_rgba_image(dim, dim, 2).to_bytes();

    let ctx = egui::Context::default();
    let size = [usize::from(dim), usize::from(dim)];
    let mut handle = ctx.load_texture(
        "bench_sprite",
        ColorImage::from_rgba_unmultiplied(size, &image_a),
        TextureOptions::NEAREST,
    );
    let tex_id = handle.id();
    ctx.tex_manager().write().take_delta().clear();

    let mut egui_samples = Vec::with_capacity(iters);
    for i in 0..iters {
        let src = if i % 2 == 0 { &image_b } else { &image_a };
        let start = Instant::now();
        let pixels = ColorImage::from_rgba_unmultiplied(size, src);
        handle.set(pixels, TextureOptions::NEAREST);
        let delta = ctx.tex_manager().write().take_delta();
        egui_samples.push(start.elapsed().as_nanos());
        black_box(delta).clear();
    }
    report(
        "egui_color_image_stage_and_delta_full",
        egui_samples,
        full_bytes,
    );

    let patch_img = make_rgba_image(patch_dim as u16, patch_dim as u16, 9).to_bytes();
    let mut egui_partial_samples = Vec::with_capacity(iters);
    for _ in 0..iters {
        let start = Instant::now();
        let pixels = ColorImage::from_rgba_unmultiplied([patch_dim, patch_dim], &patch_img);
        let tex_manager = ctx.tex_manager();
        let mut manager = tex_manager.write();
        manager.set(
            tex_id,
            ImageDelta::partial([64, 64], pixels, TextureOptions::NEAREST),
        );
        let delta = manager.take_delta();
        drop(manager);
        egui_partial_samples.push(start.elapsed().as_nanos());
        black_box(delta).clear();
    }
    report(
        "egui_stage_and_delta_partial_64x64",
        egui_partial_samples,
        patch_bytes,
    );

    let bench_gl = match create_gl_bench_context() {
        Ok(ctx) => ctx,
        Err(reason) => {
            println!("opengl_texture_upload: SKIPPED ({reason})");
            return;
        }
    };
    let (vendor, renderer_name, version) = pixelee_platform::gl_info(&bench_gl.gl);
    println!("opengl_adapter: vendor={vendor:?}, renderer={renderer_name:?}, version={version:?}");
    let mut painter = match egui_glow::Painter::new(Arc::clone(&bench_gl.gl), "", None, true) {
        Ok(painter) => painter,
        Err(error) => {
            println!("opengl_texture_upload: SKIPPED (egui_glow painter error: {error})");
            return;
        }
    };

    let init_delta = ImageDelta::full(
        ImageData::Color(ColorImage::from_rgba_unmultiplied(size, &image_a).into()),
        TextureOptions::NEAREST,
    );
    painter.set_texture(tex_id, &init_delta);
    pixelee_platform::gl_finish(&bench_gl.gl);

    let full_delta_a = ImageDelta::full(
        ImageData::Color(ColorImage::from_rgba_unmultiplied(size, &image_a).into()),
        TextureOptions::NEAREST,
    );
    let full_delta_b = ImageDelta::full(
        ImageData::Color(ColorImage::from_rgba_unmultiplied(size, &image_b).into()),
        TextureOptions::NEAREST,
    );
    let mut gl_full_samples = Vec::with_capacity(iters);
    for i in 0..iters {
        let delta = if i % 2 == 0 {
            &full_delta_b
        } else {
            &full_delta_a
        };
        let start = Instant::now();
        painter.set_texture(tex_id, delta);
        pixelee_platform::gl_finish(&bench_gl.gl);
        gl_full_samples.push(start.elapsed().as_nanos());
    }
    report(
        "gl_update_texture_full_and_sync",
        gl_full_samples,
        full_bytes,
    );

    let partial_delta = ImageDelta::partial(
        [64, 64],
        ImageData::Color(
            ColorImage::from_rgba_unmultiplied([patch_dim, patch_dim], &patch_img).into(),
        ),
        TextureOptions::NEAREST,
    );
    let mut gl_partial_samples = Vec::with_capacity(iters);
    for _ in 0..iters {
        let start = Instant::now();
        painter.set_texture(tex_id, &partial_delta);
        pixelee_platform::gl_finish(&bench_gl.gl);
        gl_partial_samples.push(start.elapsed().as_nanos());
    }
    report(
        "gl_update_texture_partial_64x64_and_sync",
        gl_partial_samples,
        patch_bytes,
    );

    painter.destroy();
}

fn main() {
    let smoke = std::env::args().any(|arg| arg == "--smoke");
    run_benchmarks(smoke);
}
