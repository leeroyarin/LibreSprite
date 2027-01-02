// SPDX-License-Identifier: GPL-2.0-only

//! The studio's `tools` host: a script's tool calls replay as pointer
//! gestures through the editor's tools, on a scratch document holding the
//! script's sprite, with the brush, ink and colors the user has set. After
//! LibreSprite's `script_tool_driver.cpp` and `tools_script.cpp`.

use pixelee_codecs::Project;
use pixelee_core::{Brush, BrushType, FreehandAlgorithm, Ink, InkPaint, InkType, Rgba};
use pixelee_editor::commands::text::{TextOptions, render_text};
use pixelee_editor::tools::{PaintBucket, Sensor, ToolPresets};
use pixelee_editor::{Command, Document, InkSource, Point, Position, Tool, ToolContext, ToolInk};
use pixelee_scripting::{
    BrushOptions, Gesture, Pointer, Text, ToolCall, ToolHost, ToolOutcome, ToolRequest,
};

/// LibreSprite tools that never change the document, which Pixelee lacks.
const VIEW_TOOLS: &[&str] = &["zoom", "hand", "slice"];

/// Runs `tools` calls with the editor's tools set up as the frontend had
/// them when the activation began.
pub(crate) struct StudioTools {
    presets: ToolPresets,
}

impl StudioTools {
    pub(crate) fn new(presets: ToolPresets) -> Self {
        Self { presets }
    }
}

impl ToolHost for StudioTools {
    fn active_tool(&self) -> String {
        self.presets.active.to_owned()
    }

    fn run_tool(&mut self, request: ToolRequest<'_>) -> Result<Option<ToolOutcome>, String> {
        let mut document = Document::new(Project::new(request.sprite.clone()));
        document.set_layer(request.layer);
        document.set_frame(request.frame);
        document.set_background_color(self.presets.background);
        let label = match request.call {
            ToolCall::Gesture(gesture) => {
                match self.gesture(&mut document, request.method, gesture)? {
                    Some(label) => label,
                    None => return Ok(None),
                }
            }
            ToolCall::Text(text) => {
                if !self.text(&mut document, text)? {
                    return Ok(None);
                }
                "Paste Text"
            }
        };
        document.finish();
        Ok((document.session().revision() > 0).then(|| ToolOutcome {
            sprite: document.sprite().clone(),
            label: label.to_owned(),
        }))
    }
}

impl StudioTools {
    /// Replays `gesture` on `document` and returns the tool's name, or
    /// `None` for a tool that cannot change the document.
    fn gesture(
        &self,
        document: &mut Document,
        method: &str,
        gesture: &Gesture,
    ) -> Result<Option<&'static str>, String> {
        let Some(mut tool) = tool(gesture) else {
            if VIEW_TOOLS.contains(&gesture.tool.as_str()) {
                return Ok(None);
            }
            return Err(format!(
                "{method}: the '{}' tool is not available in Pixelee",
                gesture.tool
            ));
        };
        self.presets.apply(tool.as_mut());
        configure(tool.as_mut(), method, gesture)?;
        let color = gesture.color.unwrap_or(self.presets.foreground);
        let mut pressed = false;
        let error = |error: pixelee_codecs::Error| format!("{method}: {error}");
        for event in &gesture.events {
            let at = point(event.x, event.y);
            // Scripted points carry a pressure but no velocity.
            document.set_sensor(Sensor {
                pressure: Some(event.pressure),
                velocity: None,
            });
            match event.pointer {
                Pointer::Down => {
                    document.press(tool.as_mut(), at, color).map_err(error)?;
                    pressed = true;
                }
                Pointer::Move if pressed => {
                    document.drag(tool.as_mut(), at, color).map_err(error)?;
                }
                Pointer::Move => {
                    document.hover(tool.as_mut(), at, color).map_err(error)?;
                }
                Pointer::Up => {
                    document.release(tool.as_mut(), color).map_err(error)?;
                    pressed = false;
                    // A finished gesture ignores the events left, as
                    // LibreSprite's driver does.
                    if !tool.holds_gesture() {
                        break;
                    }
                }
            }
        }
        Ok(Some(tool.label()))
    }

    /// Pastes `text` by copy, clipped to the sprite and the selection.
    /// Returns `false` when it lands wholly outside the sprite.
    fn text(&self, document: &mut Document, text: &Text) -> Result<bool, String> {
        let font = std::fs::read(&text.font).map_err(|_| "Error loading font face".to_owned())?;
        let image = render_text(
            &font,
            &TextOptions {
                text: text.text.clone(),
                size: text.size,
                antialias: text.antialias.unwrap_or(TextOptions::default().antialias),
                color: text.color.unwrap_or(self.presets.foreground),
            },
        )
        .map_err(|error| error.to_string())?;
        let (width, height) = (document.sprite().width, document.sprite().height);
        let mut pixels = Vec::new();
        for y in 0..i32::from(image.height()) {
            for x in 0..i32::from(image.width()) {
                let (u, v) = (text.x + x, text.y + y);
                let (Ok(u), Ok(v)) = (u16::try_from(u), u16::try_from(v)) else {
                    continue;
                };
                if u >= width || v >= height {
                    continue;
                }
                let pixel = image
                    .pixel(x as u16, y as u16)
                    .and_then(|pixel| Rgba::try_from(pixel).ok())
                    .expect("rendered text is RGBA");
                pixels.push(((u, v), pixel));
            }
        }
        let Some(&(at, _)) = pixels.first() else {
            return Ok(false);
        };
        let mut stamp = Stamp(pixels);
        let color = text.color.unwrap_or(self.presets.foreground);
        document
            .press(&mut stamp, at, color)
            .and_then(|_| document.release(&mut stamp, color))
            .map_err(|error| format!("tools.text: {error}"))?;
        Ok(true)
    }
}

/// A script coordinate on the canvas grid. Points left of or above the
/// canvas stop at its edge, as a pointer does.
fn point(x: i32, y: i32) -> Point {
    let clamp = |value: i32| value.clamp(0, i32::from(u16::MAX)) as u16;
    (clamp(x), clamp(y))
}

/// The editor tool for a gesture. A filled rectangle or ellipse is its own
/// tool in Pixelee, as in LibreSprite's tool box.
fn tool(gesture: &Gesture) -> Option<Box<dyn Tool>> {
    let id = match (gesture.tool.as_str(), gesture.filled) {
        ("rectangle", Some(true)) => "filled_rectangle",
        ("ellipse", Some(true)) => "filled_ellipse",
        (id, _) => id,
    };
    if id == "paint_bucket" {
        let mut bucket = PaintBucket::default();
        if let Some(contiguous) = gesture.contiguous {
            bucket.set_contiguous(contiguous);
        }
        return Some(Box::new(bucket));
    }
    pixelee_editor::tools::all()
        .into_iter()
        .find(|tool| tool.id() == id)
}

/// The script's brush, ink, opacity and tolerance, over the presets. The
/// script tool loop draws without pixel-perfect strokes, as LibreSprite's
/// does.
fn configure(tool: &mut dyn Tool, method: &str, gesture: &Gesture) -> Result<(), String> {
    let id = tool.id();
    let settings = tool.settings();
    if let Some(brush) = settings.brush {
        apply_brush(brush, &gesture.brush);
    }
    if let Some(freehand) = settings.freehand
        && *freehand == FreehandAlgorithm::PixelPerfect
    {
        *freehand = FreehandAlgorithm::Regular;
    }
    let unsupported = |ink: &str| {
        format!("{method}: the '{ink}' ink cannot be used with the '{id}' tool in Pixelee")
    };
    match settings.ink {
        Some(ToolInk::Paint(options)) => {
            if let Some(ink) = &gesture.ink {
                options.ink = paint_ink(ink).ok_or_else(|| unsupported(ink))?;
            }
            if let Some(opacity) = gesture.opacity {
                options.opacity = opacity;
            }
        }
        Some(ToolInk::Effect(opacity)) => {
            if let Some(ink) = gesture.ink.as_deref().filter(|&ink| ink != fixed_ink(id)) {
                return Err(unsupported(ink));
            }
            if let Some(value) = gesture.opacity {
                *opacity = value;
            }
        }
        None => {
            if let Some(ink) = gesture.ink.as_deref().filter(|&ink| ink != fixed_ink(id)) {
                return Err(unsupported(ink));
            }
        }
    }
    if let (Some(target), Some(tolerance)) = (settings.tolerance, gesture.tolerance) {
        *target = tolerance;
    }
    Ok(())
}

/// The paint ink a LibreSprite ink ID stands for.
fn paint_ink(id: &str) -> Option<InkType> {
    Some(match id {
        "paint" => InkType::AlphaCompositing,
        "paint_copy" => InkType::CopyColor,
        "paint_lock_alpha" => InkType::LockAlpha,
        "shading" => InkType::Shading,
        _ => return None,
    })
}

/// The ink of a tool whose ink is fixed, as LibreSprite's tool box sets it.
fn fixed_ink(tool: &str) -> &'static str {
    match tool {
        "eraser" => "eraser",
        "blur" => "blur",
        "jumble" => "jumble",
        "eyedropper" => "pick_fg",
        "move" => "move",
        "rectangular_marquee"
        | "elliptical_marquee"
        | "lasso"
        | "polygonal_lasso"
        | "magic_wand" => "selection",
        _ => "",
    }
}

/// Changes `brush` as the script asks. The size and angle apply to shape
/// brushes only, as in LibreSprite.
fn apply_brush(brush: &mut Brush, options: &BrushOptions) {
    let pattern = options.pattern.unwrap_or(brush.pattern());
    if let Some(image) = &options.image {
        *brush = Brush::from_image(image.clone(), 0);
    } else {
        let kind = options.kind.unwrap_or(brush.kind());
        if kind != BrushType::Image
            && (options.kind.is_some() || options.size.is_some() || options.angle.is_some())
        {
            *brush = Brush::new(
                kind,
                options.size.unwrap_or(brush.size()),
                options.angle.unwrap_or(brush.angle()),
            );
        }
    }
    if brush.pattern() != pattern {
        brush.set_pattern(pattern);
    }
}

/// Writes fixed pixels by copy in one press, for `tools.text`.
struct Stamp(Vec<(Point, Rgba)>);

impl Tool for Stamp {
    fn id(&self) -> &'static str {
        "text"
    }
    fn label(&self) -> &'static str {
        "Paste Text"
    }
    fn key(&self) -> char {
        'T'
    }
    fn edits(&self) -> bool {
        true
    }
    fn press(&mut self, context: &ToolContext, _at: Position) -> Vec<Command> {
        vec![Command::PaintPixels {
            pixels: std::mem::take(&mut self.0),
            ink: InkPaint {
                ink: Ink::Copy,
                primary: context.color,
                secondary: context.background,
                opacity: 255,
                tiled: context.tiled,
            },
            source: InkSource::Start,
        }]
    }
    fn drag(&mut self, _context: &ToolContext, _at: Position) -> Vec<Command> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests;
