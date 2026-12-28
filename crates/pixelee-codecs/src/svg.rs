// SPDX-License-Identifier: GPL-2.0-only

//! Write-only SVG export. Each horizontal run of one colour becomes a
//! `<rect>`, so the picture stays sharp at any zoom.

use crate::Result;
use pixelee_core::Sprite;
use std::fmt::Write as _;

/// Encodes one frame of `sprite` as an SVG document.
pub fn encode_frame(sprite: &Sprite, frame: u16) -> Result<Vec<u8>> {
    let image = sprite.render(frame, None, false)?;
    let (width, height) = (image.width(), image.height());
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?>\n");
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" version=\"1.1\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\" shape-rendering=\"crispEdges\">"
    );
    for y in 0..height {
        let mut x = 0;
        while x < width {
            let color = pixel(&image, x, y);
            let start = x;
            x += 1;
            while x < width && pixel(&image, x, y) == color {
                x += 1;
            }
            let [r, g, b, a] = color;
            if a == 0 {
                continue;
            }
            let _ = write!(
                out,
                "<rect x=\"{start}\" y=\"{y}\" width=\"{}\" height=\"1\" fill=\"#{r:02x}{g:02x}{b:02x}\"",
                x - start
            );
            if a < 255 {
                let _ = write!(out, " fill-opacity=\"{}\"", opacity(a));
            }
            out.push_str("/>\n");
        }
    }
    out.push_str("</svg>\n");
    Ok(out.into_bytes())
}

fn pixel(image: &pixelee_core::Image, x: u16, y: u16) -> [u8; 4] {
    image
        .pixel(x, y)
        .and_then(|pixel| pixel.try_into().ok())
        .unwrap_or_default()
}

/// Alpha as a fraction with at most three decimals and no trailing zeros.
fn opacity(alpha: u8) -> String {
    let text = format!("{:.3}", f64::from(alpha) / 255.0);
    text.trim_end_matches('0').to_owned()
}
