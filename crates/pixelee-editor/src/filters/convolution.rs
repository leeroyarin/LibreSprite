// SPDX-License-Identifier: GPL-2.0-only

//! Convolution matrices, ported from `src/filters/convolution_matrix.cpp`,
//! `src/filters/convolution_matrix_filter.cpp` and the stock reader in
//! `src/app/commands/filters/convolution_matrix_stock.cpp`.

use pixelee_codecs::{Error, Result};
use pixelee_core::ink::Pixel;
use pixelee_core::{Depth, TiledMode};

use super::{Channels, Context, neighbors};

/// LibreSprite's stock matrices, `data/convmatr.def`.
const STOCK: &str = include_str!("convmatr.def");

/// A convolution matrix. Values, the divisor and the bias are in the units
/// of `ConvolutionMatrix::Precision`: a factor of 1 is 256.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConvolutionMatrix {
    name: String,
    width: u8,
    height: u8,
    center: (u8, u8),
    values: Vec<i32>,
    div: i32,
    bias: i32,
    default_channels: Channels,
}

impl ConvolutionMatrix {
    /// LibreSprite's `ConvolutionMatrix::Precision`.
    pub const PRECISION: i32 = 256;
    /// The largest size the stock reader accepts.
    pub const MAX_SIZE: u8 = 32;

    /// `values` holds the rows from the top. The size must be 1 to 32 and
    /// the center inside the matrix. A divisor of 0 leaves pixels alone.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        name: impl Into<String>,
        (width, height): (u8, u8),
        center: (u8, u8),
        values: Vec<i32>,
        div: i32,
        bias: i32,
        default_channels: Channels,
    ) -> Result<Self> {
        if !(1..=Self::MAX_SIZE).contains(&width) || !(1..=Self::MAX_SIZE).contains(&height) {
            return Err(Error::Invalid("matrix sizes are 1 to 32"));
        }
        if center.0 >= width || center.1 >= height {
            return Err(Error::Invalid("the matrix center is outside the matrix"));
        }
        if values.len() != usize::from(width) * usize::from(height) {
            return Err(Error::Invalid("the matrix values do not match its size"));
        }
        Ok(Self {
            name: name.into(),
            width,
            height,
            center,
            values,
            div,
            bias,
            default_channels,
        })
    }

    /// The stock matrices LibreSprite ships, in file order.
    pub fn stock() -> Vec<Self> {
        Self::parse_stock(STOCK)
    }

    /// Reads matrices in the `convmatr.def` format, like
    /// `ConvolutionMatrixStock::reloadStock`: the first malformed entry
    /// ends the file.
    pub fn parse_stock(text: &str) -> Vec<Self> {
        let mut tokens = tokens(text).into_iter();
        let mut matrices = Vec::new();
        while let Some(matrix) = read_matrix(&mut tokens) {
            matrices.push(matrix);
        }
        matrices
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn width(&self) -> u8 {
        self.width
    }

    pub fn height(&self) -> u8 {
        self.height
    }

    pub fn center(&self) -> (u8, u8) {
        self.center
    }

    pub fn values(&self) -> &[i32] {
        &self.values
    }

    pub fn value(&self, x: u8, y: u8) -> Option<i32> {
        (x < self.width && y < self.height)
            .then(|| self.values[usize::from(y) * usize::from(self.width) + usize::from(x)])
    }

    pub fn div(&self) -> i32 {
        self.div
    }

    pub fn bias(&self) -> i32 {
        self.bias
    }

    /// The channels LibreSprite selects with the matrix.
    pub fn default_channels(&self) -> Channels {
        self.default_channels
    }

    /// One pixel of `ConvolutionMatrixFilter`. Transparent neighbors drop
    /// their factor from the divisor. The C++ `int` sums wrap.
    pub(super) fn pixel(
        &self,
        context: &mut Context<'_, '_>,
        tiled: TiledMode,
        at: (i32, i32),
        source: Pixel,
    ) -> Pixel {
        let depth = context.depth();
        let reader = context.source;
        let mut div = self.div;
        let mut sums = [0i32; 4];
        let mut index = 0i32;
        let mut factors = self.values.iter();
        let add = |sums: &mut [i32; 4], color: [u8; 4], count: usize, factor: i32| {
            for (sum, value) in sums.iter_mut().zip(color).take(count) {
                *sum = sum.wrapping_add(i32::from(value).wrapping_mul(factor));
            }
        };
        neighbors(
            reader,
            at,
            (i32::from(self.width), i32::from(self.height)),
            (i32::from(self.center.0), i32::from(self.center.1)),
            tiled,
            |color| {
                let factor = *factors.next().expect("one factor for each neighbor");
                if factor == 0 {
                    return;
                }
                match depth {
                    Depth::Rgba if color[3] == 0 => div = div.wrapping_sub(factor),
                    Depth::Rgba => add(&mut sums, color, 4, factor),
                    Depth::Grayscale if color[1] == 0 => div = div.wrapping_sub(factor),
                    Depth::Grayscale => add(&mut sums, color, 2, factor),
                    Depth::Indexed => {
                        index = index.wrapping_add(i32::from(color[0]).wrapping_mul(factor));
                        let entry = reader.entry(color[0]);
                        if entry[3] == 0 {
                            div = div.wrapping_sub(factor);
                        } else {
                            add(&mut sums, entry, 4, factor);
                        }
                    }
                }
            },
        );
        if div == 0 {
            return source;
        }
        let result = |sum: i32| sum.wrapping_div(div).wrapping_add(self.bias).clamp(0, 255) as u8;
        let mix = |context: &Context<'_, '_>, color: Pixel, channels: &[Channels]| {
            let mut mixed = color;
            for (index, channel) in channels.iter().enumerate() {
                if context.has(*channel) {
                    mixed[index] = result(sums[index]);
                }
            }
            mixed
        };
        let rgba = [
            Channels::RED,
            Channels::GREEN,
            Channels::BLUE,
            Channels::ALPHA,
        ];
        match depth {
            Depth::Rgba => mix(context, source, &rgba),
            Depth::Grayscale => mix(context, source, &[Channels::GRAY, Channels::ALPHA]),
            Depth::Indexed if context.has(Channels::INDEX) => [result(index), 0, 0, 0],
            Depth::Indexed => {
                let color = mix(context, context.entry(source[0]), &rgba);
                [context.map_color(color), 0, 0, 0]
            }
        }
    }
}

/// Splits text like `tok_read` in `src/app/util/filetoks.cpp`: tokens end
/// at spaces, `#` starts a comment, and quotes hold one token.
fn tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for line in text.lines() {
        let mut chars = line.trim_end_matches('\r').chars().peekable();
        while let Some(&ch) = chars.peek() {
            match ch {
                ' ' => {
                    chars.next();
                }
                '#' => break,
                '"' => {
                    chars.next();
                    let mut token = String::new();
                    while let Some(ch) = chars.next() {
                        match ch {
                            '"' => break,
                            '\\' => match chars.next() {
                                Some('n') => token.push('\n'),
                                Some(other) => token.push(other),
                                None => {}
                            },
                            _ => token.push(ch),
                        }
                    }
                    if !token.is_empty() {
                        tokens.push(token);
                    }
                }
                _ => {
                    let mut token = String::new();
                    while let Some(&ch) = chars.peek() {
                        if ch == ' ' {
                            break;
                        }
                        token.push(ch);
                        chars.next();
                    }
                    tokens.push(token);
                }
            }
        }
    }
    tokens
}

fn read_matrix(tokens: &mut impl Iterator<Item = String>) -> Option<ConvolutionMatrix> {
    let name = tokens.next()?;
    let width = strtol(&tokens.next()?);
    let height = strtol(&tokens.next()?);
    if !(1..=32).contains(&width) || !(1..=32).contains(&height) {
        return None;
    }
    let center_x = strtol(&tokens.next()?);
    let center_y = strtol(&tokens.next()?);
    if !(0..width).contains(&center_x) || !(0..height).contains(&center_y) {
        return None;
    }
    if !tokens.next()?.starts_with('{') {
        return None;
    }
    let precision = f64::from(ConvolutionMatrix::PRECISION);
    let mut values = Vec::new();
    let mut sum = 0i32;
    for _ in 0..width * height {
        let value = (strtod(&tokens.next()?) * precision) as i32;
        sum = sum.wrapping_add(value);
        values.push(value);
    }
    if !tokens.next()?.starts_with('}') {
        return None;
    }
    let (mut div, mut bias) = match sum {
        1.. => (sum, 0),
        0 => (ConvolutionMatrix::PRECISION, 128),
        _ => (sum.wrapping_abs(), 255),
    };
    let token = tokens.next()?;
    if token != "auto" {
        div = (strtod(&token) * precision) as i32;
    }
    let token = tokens.next()?;
    if token != "auto" {
        bias = strtod(&token) as i32;
    }
    let mut channels = Channels::NONE;
    for letter in tokens.next()?.chars() {
        channels |= match letter {
            'r' => Channels::RED,
            'g' => Channels::GREEN,
            'b' => Channels::BLUE,
            'a' => Channels::ALPHA,
            _ => Channels::NONE,
        };
    }
    if channels.bits() & (Channels::RED | Channels::GREEN | Channels::BLUE).bits() != 0 {
        channels |= Channels::GRAY;
    }
    ConvolutionMatrix::new(
        name,
        (width as u8, height as u8),
        (center_x as u8, center_y as u8),
        values,
        div,
        bias,
        channels,
    )
    .ok()
}

/// The leading decimal integer of `text`, like `strtol(text, NULL, 10)`.
fn strtol(text: &str) -> i64 {
    let text = text.trim_start();
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let value = digits
        .bytes()
        .take_while(u8::is_ascii_digit)
        .fold(0i64, |value, digit| {
            value
                .saturating_mul(10)
                .saturating_add(i64::from(digit - b'0'))
        });
    if negative { -value } else { value }
}

/// The leading decimal number of `text`, like `strtod(text, NULL)`.
fn strtod(text: &str) -> f64 {
    let text = text.trim_start();
    let bytes = text.as_bytes();
    let mut end = 0;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        end += 1;
    }
    let digits = |from: usize| {
        from + bytes[from..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count()
    };
    end = digits(end);
    if bytes.get(end) == Some(&b'.') {
        end = digits(end + 1);
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exponent = end + 1;
        if matches!(bytes.get(exponent), Some(b'+' | b'-')) {
            exponent += 1;
        }
        let after = digits(exponent);
        if after > exponent {
            end = after;
        }
    }
    let number = text[..end].trim_start_matches('+');
    number.parse().unwrap_or(0.0)
}
