// SPDX-License-Identifier: GPL-2.0-only

use eframe::egui::{self, ColorImage, ImageData, TextureOptions, epaint::ImageDelta};
use eframe::{egui_wgpu, wgpu};
use pixelee_core::{Depth, Image};
use std::future::Future;
use std::hint::black_box;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::Instant;

struct ThreadWaker(Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut pinned: Pin<Box<F>> = Box::pin(future);
    loop {
        match pinned.as_mut().poll(&mut cx) {
            Poll::Ready(val) => return val,
            Poll::Pending => thread::park(),
        }
    }
}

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

fn request_wgpu_adapter(instance: &wgpu::Instance) -> Option<wgpu::Adapter> {
    let primary = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }));
    if let Ok(adapter) = primary {
        return Some(adapter);
    }
    block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: None,
        force_fallback_adapter: true,
        ..Default::default()
    }))
    .ok()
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

    let image_a = make_rgba_image(dim, dim, 1);
    let image_b = make_rgba_image(dim, dim, 2);

    let ctx = egui::Context::default();
    let size = [usize::from(dim), usize::from(dim)];
    let mut handle = ctx.load_texture(
        "bench_sprite",
        ColorImage::from_rgba_unmultiplied(size, image_a.bytes()),
        TextureOptions::NEAREST,
    );
    let tex_id = handle.id();
    let _ = ctx.tex_manager().write().take_delta();

    let mut egui_samples = Vec::with_capacity(iters);
    for i in 0..iters {
        let src = if i % 2 == 0 { &image_b } else { &image_a };
        let start = Instant::now();
        let pixels = ColorImage::from_rgba_unmultiplied(size, src.bytes());
        handle.set(pixels, TextureOptions::NEAREST);
        let delta = ctx.tex_manager().write().take_delta();
        egui_samples.push(start.elapsed().as_nanos());
        let _ = black_box(delta);
    }
    report(
        "egui_color_image_stage_and_delta_full",
        egui_samples,
        full_bytes,
    );

    let patch_img = make_rgba_image(patch_dim as u16, patch_dim as u16, 9);
    let mut egui_partial_samples = Vec::with_capacity(iters);
    for _ in 0..iters {
        let start = Instant::now();
        let pixels = ColorImage::from_rgba_unmultiplied([patch_dim, patch_dim], patch_img.bytes());
        let tex_manager = ctx.tex_manager();
        let mut manager = tex_manager.write();
        manager.set(
            tex_id,
            ImageDelta::partial([64, 64], pixels, TextureOptions::NEAREST),
        );
        let delta = manager.take_delta();
        drop(manager);
        egui_partial_samples.push(start.elapsed().as_nanos());
        let _ = black_box(delta);
    }
    report(
        "egui_stage_and_delta_partial_64x64",
        egui_partial_samples,
        patch_bytes,
    );

    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let Some(adapter) = request_wgpu_adapter(&instance) else {
        println!("wgpu_texture_upload: SKIPPED (no wgpu adapter available on this host)");
        return;
    };
    let info = adapter.get_info();
    println!(
        "wgpu_adapter: name={:?}, backend={:?}, device_type={:?}",
        info.name, info.backend, info.device_type
    );
    let Ok((device, queue)) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
    else {
        println!("wgpu_texture_upload: SKIPPED (request_device failed)");
        return;
    };

    let mut renderer = egui_wgpu::Renderer::new(
        &device,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        egui_wgpu::RendererOptions::default(),
    );

    let init_delta = ImageDelta::full(
        ImageData::Color(ColorImage::from_rgba_unmultiplied(size, image_a.bytes()).into()),
        TextureOptions::NEAREST,
    );
    renderer.update_texture(&device, &queue, tex_id, &init_delta);
    queue.submit([]);
    let _ = device.poll(wgpu::PollType::wait_indefinitely());

    let full_delta_a = ImageDelta::full(
        ImageData::Color(ColorImage::from_rgba_unmultiplied(size, image_a.bytes()).into()),
        TextureOptions::NEAREST,
    );
    let full_delta_b = ImageDelta::full(
        ImageData::Color(ColorImage::from_rgba_unmultiplied(size, image_b.bytes()).into()),
        TextureOptions::NEAREST,
    );
    let mut wgpu_full_samples = Vec::with_capacity(iters);
    for i in 0..iters {
        let delta = if i % 2 == 0 {
            &full_delta_b
        } else {
            &full_delta_a
        };
        let start = Instant::now();
        renderer.update_texture(&device, &queue, tex_id, delta);
        queue.submit([]);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        wgpu_full_samples.push(start.elapsed().as_nanos());
    }
    report(
        "wgpu_update_texture_full_and_sync",
        wgpu_full_samples,
        full_bytes,
    );

    let partial_delta = ImageDelta::partial(
        [64, 64],
        ImageData::Color(
            ColorImage::from_rgba_unmultiplied([patch_dim, patch_dim], patch_img.bytes()).into(),
        ),
        TextureOptions::NEAREST,
    );
    let mut wgpu_partial_samples = Vec::with_capacity(iters);
    for _ in 0..iters {
        let start = Instant::now();
        renderer.update_texture(&device, &queue, tex_id, &partial_delta);
        queue.submit([]);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        wgpu_partial_samples.push(start.elapsed().as_nanos());
    }
    report(
        "wgpu_update_texture_partial_64x64_and_sync",
        wgpu_partial_samples,
        patch_bytes,
    );
}

fn main() {
    let smoke = std::env::args().any(|arg| arg == "--smoke");
    run_benchmarks(smoke);
}
