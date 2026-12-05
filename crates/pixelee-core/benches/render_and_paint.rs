// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{
    BlendMode, Cel, Depth, Image, LayerFlags, PaletteEntry, PreviewPass, PreviewScope, Rect,
    RenderPreviews, Rgba, Sprite,
};
use std::hint::black_box;
use std::time::Instant;

struct Stats {
    name: &'static str,
    iterations: usize,
    batch: usize,
    samples_ns: Vec<f64>,
    bytes_per_iter: usize,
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

impl Stats {
    fn report(&mut self) {
        self.samples_ns.sort_by(f64::total_cmp);
        let count = self.samples_ns.len();
        let min = self.samples_ns[0];
        let max = self.samples_ns[count - 1];
        let median = self.samples_ns[count / 2];
        let p95 = self.samples_ns[(count * 95 / 100).min(count - 1)];
        let mean = self.samples_ns.iter().sum::<f64>() / count as f64;
        let throughput = if self.bytes_per_iter > 0 && median > 0.0 {
            let mib_per_s =
                (self.bytes_per_iter as f64 / (1024.0 * 1024.0)) / (median / 1_000_000_000.0);
            format!(" | median_throughput={mib_per_s:.2} MiB/s")
        } else {
            String::new()
        };
        println!(
            "{:<38} iters={:<4} (x{:<3}) min={} median={} mean={} p95={} max={}{}",
            self.name,
            self.iterations,
            self.batch,
            format_ns(min),
            format_ns(median),
            format_ns(mean),
            format_ns(p95),
            format_ns(max),
            throughput,
        );
    }
}

fn measure_batched<T>(
    name: &'static str,
    warmup: usize,
    iterations: usize,
    batch: usize,
    bytes_per_iter: usize,
    mut f: impl FnMut(usize) -> T,
) -> Stats {
    for i in 0..warmup {
        for b in 0..batch {
            black_box(f(i * batch + b));
        }
    }
    let mut samples_ns = Vec::with_capacity(iterations);
    for i in 0..iterations {
        let base = i * batch;
        let start = Instant::now();
        for b in 0..batch {
            black_box(f(base + b));
        }
        let elapsed = start.elapsed();
        samples_ns.push(elapsed.as_nanos() as f64 / batch as f64);
    }
    Stats {
        name,
        iterations,
        batch,
        samples_ns,
        bytes_per_iter,
    }
}

fn measure_with_setup<S, T>(
    name: &'static str,
    warmup: usize,
    iterations: usize,
    bytes_per_iter: usize,
    mut setup: impl FnMut(usize) -> S,
    mut f: impl FnMut(&mut S, usize) -> T,
) -> Stats {
    for i in 0..warmup {
        let mut state = setup(i);
        black_box(f(&mut state, i));
        drop(state);
    }
    let mut samples_ns = Vec::with_capacity(iterations);
    for i in 0..iterations {
        let mut state = setup(i);
        let start = Instant::now();
        let out = f(&mut state, i);
        let elapsed = start.elapsed();
        black_box(out);
        drop(state);
        samples_ns.push(elapsed.as_nanos() as f64);
    }
    Stats {
        name,
        iterations,
        batch: 1,
        samples_ns,
        bytes_per_iter,
    }
}

fn filled_image(width: u16, height: u16, depth: Depth, seed: u8) -> Image {
    let channels = depth.channels();
    let len = usize::from(width) * usize::from(height) * channels;
    let mut bytes = vec![0u8; len];
    for (idx, chunk) in bytes.chunks_exact_mut(channels).enumerate() {
        let x = idx % usize::from(width);
        let y = idx / usize::from(width);
        match depth {
            Depth::Rgba => {
                chunk[0] = ((x + usize::from(seed) * 17) & 0xff) as u8;
                chunk[1] = ((y + usize::from(seed) * 31) & 0xff) as u8;
                chunk[2] = (((x ^ y) + usize::from(seed) * 53) & 0xff) as u8;
                chunk[3] = if seed == 0 { 255 } else { 192 };
            }
            Depth::Grayscale => {
                chunk[0] = ((x + y + usize::from(seed)) & 0xff) as u8;
                chunk[1] = 220;
            }
            Depth::Indexed => {
                let idx_color = ((x / 4 + y / 4 + usize::from(seed)) % 255 + 1) as u8;
                chunk[0] = idx_color;
            }
        }
    }
    Image::from_bytes(width, height, depth, bytes).expect("valid filled image")
}

fn multilayer_rgba_sprite(size: u16, layers: usize) -> Sprite {
    let mut sprite = Sprite::from_image(filled_image(size, size, Depth::Rgba, 0)).unwrap();
    let background = sprite.layer_id_at(0).unwrap();
    sprite
        .edit_layer(background, |layer| {
            layer.set_flags(LayerFlags::from_bits_retain(11))
        })
        .unwrap();
    for layer_idx in 1..layers {
        let idx = sprite.add_image_layer().unwrap();
        let mode = match layer_idx % 3 {
            0 => BlendMode::Normal,
            1 => BlendMode::Multiply,
            _ => BlendMode::Screen,
        };
        sprite
            .edit_layer(idx, |layer| {
                layer.set_blend(mode);
                layer.set_opacity(180);
            })
            .unwrap();
        let mut cel = Cel::image(filled_image(size, size, Depth::Rgba, layer_idx as u8));
        cel.opacity = 220;
        sprite.set_cel(0, idx, cel).unwrap();
    }
    sprite
}

fn multilayer_indexed_sprite(size: u16, layers: usize) -> Sprite {
    let mut sprite = Sprite::from_image(filled_image(size, size, Depth::Indexed, 0)).unwrap();
    let background = sprite.layer_id_at(0).unwrap();
    sprite
        .edit_layer(background, |layer| {
            layer.set_flags(LayerFlags::from_bits_retain(11))
        })
        .unwrap();
    let palette: Vec<PaletteEntry> = (0..256)
        .map(|i| PaletteEntry {
            color: [
                (i as u8).wrapping_mul(3),
                (i as u8).wrapping_mul(5),
                (i as u8).wrapping_mul(7),
                255,
            ],
            name: None,
        })
        .collect();
    sprite.palettes.insert(0, palette);
    for layer_idx in 1..layers {
        let idx = sprite.add_image_layer().unwrap();
        let cel = Cel::image(filled_image(size, size, Depth::Indexed, layer_idx as u8));
        sprite.set_cel(0, idx, cel).unwrap();
    }
    sprite
}

fn run_benchmarks(smoke: bool) {
    let dim: u16 = if smoke { 256 } else { 2048 };
    let paint_iters = if smoke { 8 } else { 64 };
    let pixel_batch = if smoke { 32 } else { 512 };
    let stroke_batch = if smoke { 16 } else { 64 };
    let cow_iters = if smoke { 3 } else { 15 };
    let render_iters = if smoke { 2 } else { 10 };
    let growth_iters = if smoke { 3 } else { 20 };

    println!(
        "pixelee-core benchmarks (dim={dim}x{dim}, smoke={smoke}, profile={})",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );

    let mut paint_sprite =
        Sprite::from_image(Image::blank(dim, dim, Depth::Rgba, 0).unwrap()).unwrap();
    let layer = paint_sprite.layer_id_at(0).unwrap();
    let mut s1 = measure_batched(
        "paint_single_pixel_reuse",
        if smoke { 1 } else { 4 },
        paint_iters,
        pixel_batch,
        4,
        |i| {
            let x = ((i * 7) % usize::from(dim)) as u16;
            let y = ((i * 13) % usize::from(dim)) as u16;
            let color: Rgba = [((i * 3 + 1) & 0xff) as u8, 180, 90, 255];
            paint_sprite.paint(0, layer, &[(x, y)], color).unwrap()
        },
    );
    s1.report();

    let mut stroke_sprite =
        Sprite::from_image(Image::blank(dim, dim, Depth::Rgba, 0).unwrap()).unwrap();
    let mut s2 = measure_batched(
        "paint_stroke_32px_reuse",
        if smoke { 1 } else { 4 },
        paint_iters,
        stroke_batch,
        32 * 4,
        |i| {
            let base = ((i * 5) % usize::from(dim.saturating_sub(32))) as u16;
            let pts: Vec<(u16, u16)> = (0..32u16).map(|d| (base + d, base + d)).collect();
            let color: Rgba = [10, ((i * 11 + 1) & 0xff) as u8, 220, 255];
            stroke_sprite.paint(0, layer, &pts, color).unwrap()
        },
    );
    s2.report();

    let cow_base = Sprite::from_image(filled_image(dim, dim, Depth::Rgba, 0)).unwrap();
    let mut s_cow = measure_with_setup(
        "paint_cow_snapshot_first_pixel",
        1,
        cow_iters,
        0,
        |_| {
            let snapshot = cow_base.clone();
            let active = cow_base.clone();
            (active, snapshot)
        },
        |(active, _snapshot), i| {
            let x = ((i * 17) % usize::from(dim)) as u16;
            let y = ((i * 29) % usize::from(dim)) as u16;
            active
                .paint(0, layer, &[(x, y)], [12, 34, 56, 255])
                .unwrap()
        },
    );
    s_cow.report();

    let growth_dim = dim;
    let mut s3 = measure_with_setup(
        "paint_cel_growth_from_dense_cel",
        1,
        growth_iters,
        0,
        |_| {
            let mut sprite = cow_base.clone();
            sprite.width = growth_dim + 8;
            sprite.height = growth_dim + 8;
            let mut cel = sprite.cel(0, layer).unwrap().clone();
            cel.x = 4;
            cel.y = 4;
            sprite.set_cel(0, layer, cel).unwrap();
            sprite
        },
        |sprite, _| {
            for point in [(3, 3), (2, 2), (1, 1), (0, 0)] {
                assert!(sprite.paint(0, layer, &[point], [0, 255, 0, 255]).unwrap());
            }
        },
    );
    s3.report();

    let rgba_sprite = multilayer_rgba_sprite(dim, 4);
    let rgba_bytes = usize::from(dim) * usize::from(dim) * 4;
    let mut s4 = measure_batched(
        "composite_rgba_4layers",
        1,
        render_iters,
        1,
        rgba_bytes,
        |_| rgba_sprite.render(0, None, false).unwrap(),
    );
    s4.report();

    let region = Rect {
        x: i32::from(dim) / 2 - 24,
        y: i32::from(dim) / 2 - 16,
        w: 64,
        h: 64,
    };
    let mut s_region = measure_batched(
        "composite_rgba_4layers_region_64x64",
        1,
        if smoke { 3 } else { 64 },
        if smoke { 4 } else { 8 },
        64 * 64 * 4,
        |_| rgba_sprite.render_region(0, None, false, region).unwrap(),
    );
    s_region.report();

    let mut previews = RenderPreviews::new(&rgba_sprite);
    for index in 1..=2 {
        previews
            .set(
                &rgba_sprite.layers()[index],
                0,
                filled_image(64, 64, Depth::Rgba, index as u8),
                (region.x, region.y),
                PreviewScope::Frame,
            )
            .unwrap();
    }
    let mut s_preview = measure_batched(
        "composite_rgba_4layers_2_previews_64x64",
        1,
        if smoke { 3 } else { 64 },
        if smoke { 4 } else { 8 },
        64 * 64 * 4,
        |_| {
            previews
                .render_region(0, None, false, region, PreviewPass::Canvas)
                .unwrap()
        },
    );
    s_preview.report();

    let idx_sprite = multilayer_indexed_sprite(dim, 4);
    let idx_bytes = usize::from(dim) * usize::from(dim);
    let mut s5 = measure_batched(
        "composite_indexed_4layers",
        1,
        render_iters,
        1,
        idx_bytes,
        |_| idx_sprite.render_indexed(0, None, false).unwrap(),
    );
    s5.report();
}

fn main() {
    let smoke = std::env::args().any(|arg| arg == "--smoke");
    run_benchmarks(smoke);
}
