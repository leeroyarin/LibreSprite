// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::ase;
use pixelee_core::{Cel, Depth, Frame, Image, Sprite};
use std::hint::black_box;
use std::io::Cursor;
use std::time::Instant;

const SPLASH_ASE: &[u8] = include_bytes!("../../../data/splash.ase");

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
        "{:<38} iters={:<5} min={} median={} mean={} p95={} max={} | median_throughput={mib_per_s:.2} MiB/s",
        name,
        count,
        format_ns(min),
        format_ns(median),
        format_ns(mean),
        format_ns(p95),
        format_ns(max),
    );
}

fn build_large_sprite(dim: u16, layers: usize, frames: usize) -> Sprite {
    let mut sprite = Sprite::blank(dim, dim, Depth::Rgba).unwrap();
    for _ in 1..layers {
        sprite.add_image_layer().unwrap();
    }
    sprite.frames.clear();
    for frame_idx in 0..frames {
        let mut frame = Frame {
            duration: 100,
            ..Frame::default()
        };
        for layer_idx in 0..layers {
            let len = usize::from(dim) * usize::from(dim) * 4;
            let mut bytes = vec![0u8; len];
            for (px_idx, px) in bytes.chunks_exact_mut(4).enumerate() {
                let x = px_idx % usize::from(dim);
                let y = px_idx / usize::from(dim);
                let tile = ((x / 16) ^ (y / 16)) + frame_idx * 7 + layer_idx * 13;
                px[0] = ((x + tile * 19) & 0xff) as u8;
                px[1] = ((y + tile * 37) & 0xff) as u8;
                px[2] = (((x ^ y) + tile * 53) & 0xff) as u8;
                px[3] = if (x + y) % 17 == 0 { 0 } else { 255 };
            }
            let image = Image::from_bytes(dim, dim, Depth::Rgba, bytes).unwrap();
            frame.cels.insert(layer_idx as u16, Cel::image(image));
        }
        sprite.frames.push(frame);
    }
    sprite
}

fn run_benchmarks(smoke: bool) {
    let dim: u16 = if smoke { 256 } else { 1024 };
    let layers = if smoke { 2 } else { 4 };
    let frames = if smoke { 2 } else { 4 };
    let splash_iters = if smoke { 5 } else { 200 };
    let large_iters = if smoke { 2 } else { 8 };

    println!(
        "pixelee-codecs ASE benchmarks (large={dim}x{dim}x{layers}L/{frames}F, smoke={smoke}, profile={})",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );

    let splash_vec = SPLASH_ASE.to_vec();
    for _ in 0..2 {
        black_box(ase::decode(splash_vec.clone()).unwrap());
    }
    let mut splash_samples = Vec::with_capacity(splash_iters);
    for _ in 0..splash_iters {
        let input = splash_vec.clone();
        let start = Instant::now();
        let decoded = ase::decode(input).unwrap();
        splash_samples.push(start.elapsed().as_nanos());
        black_box(decoded);
    }
    report("ase_decode_splash", splash_samples, SPLASH_ASE.len());

    let large_sprite = build_large_sprite(dim, layers, frames);
    let mut encoded = Cursor::new(Vec::new());
    ase::encode(&large_sprite, &mut encoded).unwrap();
    let encoded_bytes = encoded.into_inner();
    let raw_pixel_bytes = usize::from(dim) * usize::from(dim) * 4 * layers * frames;
    println!(
        "large_ase_fixture: encoded_bytes={} ({:.2} MiB), raw_pixel_bytes={} ({:.2} MiB)",
        encoded_bytes.len(),
        encoded_bytes.len() as f64 / (1024.0 * 1024.0),
        raw_pixel_bytes,
        raw_pixel_bytes as f64 / (1024.0 * 1024.0),
    );

    black_box(ase::decode(encoded_bytes.clone()).unwrap());
    let mut decode_samples = Vec::with_capacity(large_iters);
    for _ in 0..large_iters {
        let input = encoded_bytes.clone();
        let start = Instant::now();
        let decoded = ase::decode(input).unwrap();
        decode_samples.push(start.elapsed().as_nanos());
        black_box(decoded);
    }
    report(
        "ase_decode_large_rgba_raw_throughput",
        decode_samples,
        raw_pixel_bytes,
    );

    let mut warmup_out = Cursor::new(Vec::with_capacity(encoded_bytes.len()));
    ase::encode(&large_sprite, &mut warmup_out).unwrap();
    black_box(warmup_out.into_inner());
    let mut encode_samples = Vec::with_capacity(large_iters);
    for _ in 0..large_iters {
        let mut out = Cursor::new(Vec::with_capacity(encoded_bytes.len()));
        let start = Instant::now();
        ase::encode(&large_sprite, &mut out).unwrap();
        encode_samples.push(start.elapsed().as_nanos());
        black_box(out.into_inner());
    }
    report(
        "ase_encode_large_rgba_raw_throughput",
        encode_samples,
        raw_pixel_bytes,
    );
}

fn main() {
    let smoke = std::env::args().any(|arg| arg == "--smoke");
    run_benchmarks(smoke);
}
