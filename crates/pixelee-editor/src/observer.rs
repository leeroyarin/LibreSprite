// SPDX-License-Identifier: GPL-2.0-only

//! The editor's observer stream for the session recorder: executed
//! commands, committed edits with their undo labels, and changes of site,
//! tool and view, as the recorder of the user's aseprite2 fork observed
//! them. The host feeds an [`Observer`] what happens and takes the events
//! it produced; the recorder adds the time and writes them.

use crate::Document;
use crate::Session;
use crate::state_json::push_json_string;
use std::fmt::Write as _;
use std::path::Path;

/// One observed event.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A command ran, or was cancelled before it ran.
    Command {
        id: String,
        name: String,
        params: Vec<(String, String)>,
        canceled: bool,
    },
    /// An undo step was recorded in the active document.
    Edit { label: String },
    /// The active document, layer, frame, size or tool changed.
    Site(Site),
    /// The active tool changed.
    Tool { tool: String },
    /// An editor's zoom or scroll changed.
    View(View),
}

/// Where the user is working.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    /// The document's file, if it has one.
    pub file: Option<String>,
    /// The sprite's width and height, when a document is open.
    pub size: Option<(u32, u32)>,
    /// The active layer's name.
    pub layer: Option<String>,
    /// The active frame, counted from 1.
    pub frame: u32,
    /// The active tool's ID.
    pub tool: Option<String>,
}

impl Site {
    /// The site of `document`, saved at `file`, with `tool` active. With no
    /// document only the tool and frame 1 remain.
    pub fn of(document: Option<&Document>, file: Option<&Path>, tool: Option<&str>) -> Self {
        let sprite = document.map(Document::sprite);
        Self {
            file: document
                .and(file)
                .map(|file| file.to_string_lossy().into_owned()),
            size: sprite.map(|sprite| (u32::from(sprite.width), u32::from(sprite.height))),
            layer: document.and_then(|document| {
                let layer = document.layer()?;
                Some(document.sprite().layer(layer)?.name().to_owned())
            }),
            frame: u32::from(document.map_or(0, Document::frame)) + 1,
            tool: tool.map(str::to_owned),
        }
    }
}

/// An editor's zoom and scroll.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub zoom: f64,
    pub scroll: (i32, i32),
    /// The Six Surface face the editor shows, if any.
    pub face: Option<String>,
}

/// Turns what the host reports into events, dropping repeats.
#[derive(Debug, Default)]
pub struct Observer {
    events: Vec<Event>,
    /// The document whose edits are reported, and how many of its undo
    /// steps were already seen.
    document: Option<(u64, u64)>,
    site: Option<Site>,
    tool: Option<String>,
    /// The last zoom and scroll seen in each editor.
    views: Vec<(u64, View)>,
}

impl Observer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reports a command, with its parameters in order.
    pub fn command(&mut self, id: &str, name: &str, params: &[(&str, &str)], canceled: bool) {
        self.events.push(Event::Command {
            id: id.to_owned(),
            name: name.to_owned(),
            params: params
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
            canceled,
        });
    }

    /// Follows the active document, `key` naming it, and reports the undo
    /// steps it recorded since the last call. When the active document
    /// changes, the new one's earlier steps are not reported; with none,
    /// nothing is followed.
    pub fn follow(&mut self, active: Option<(u64, &Session)>) {
        let Some((key, session)) = active else {
            self.document = None;
            return;
        };
        let committed = session.committed();
        match self.document {
            Some((followed, seen)) if followed == key => {
                self.events
                    .extend(session.labels_since(seen).map(|label| Event::Edit {
                        label: label.to_owned(),
                    }));
            }
            _ => {}
        }
        self.document = Some((key, committed));
    }

    /// Reports `site` unless it is the site reported last.
    pub fn site(&mut self, site: Site) {
        if self.site.as_ref() != Some(&site) {
            self.site = Some(site.clone());
            self.events.push(Event::Site(site));
        }
    }

    /// Reports `tool` unless it is the tool reported last.
    pub fn tool(&mut self, tool: &str) {
        if self.tool.as_deref() != Some(tool) {
            self.tool = Some(tool.to_owned());
            self.events.push(Event::Tool {
                tool: tool.to_owned(),
            });
        }
    }

    /// Reports a change of `editor`'s view. The first view seen in an
    /// editor is only remembered, so opening one reports nothing.
    pub fn view(&mut self, editor: u64, view: View) {
        match self.views.iter_mut().find(|(id, _)| *id == editor) {
            Some((_, last)) if *last == view => {}
            Some((_, last)) => {
                *last = view.clone();
                self.events.push(Event::View(view));
            }
            None => self.views.push((editor, view)),
        }
    }

    /// Forgets a closed editor, so an editor opened later starts again
    /// from a baseline.
    pub fn forget_editor(&mut self, editor: u64) {
        self.views.retain(|(id, _)| *id != editor);
    }

    /// Forgets a closed document: its edits are no longer followed, and
    /// the next site is reported even if it matches the last one.
    pub fn forget_document(&mut self, key: u64) {
        if self.document.is_some_and(|(followed, _)| followed == key) {
            self.document = None;
            self.site = None;
        }
    }

    /// Takes the events observed so far, oldest first.
    pub fn take(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }
}

impl Event {
    /// The event's JSON object in the recorder's schema, without the `t`
    /// and `time` fields the recorder adds. Empty `params` and a
    /// `canceled` of false are left out, as are missing site fields.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"type\":");
        match self {
            Self::Command {
                id,
                name,
                params,
                canceled,
            } => {
                push_json_string(&mut out, "command");
                field(&mut out, "id", id);
                field(&mut out, "name", name);
                if !params.is_empty() {
                    out.push_str(",\"params\":{");
                    for (index, (key, value)) in params.iter().enumerate() {
                        if index > 0 {
                            out.push(',');
                        }
                        push_json_string(&mut out, key);
                        out.push(':');
                        push_json_string(&mut out, value);
                    }
                    out.push('}');
                }
                if *canceled {
                    out.push_str(",\"canceled\":true");
                }
            }
            Self::Edit { label } => {
                push_json_string(&mut out, "edit");
                field(&mut out, "label", label);
            }
            Self::Site(site) => {
                push_json_string(&mut out, "site");
                out.push_str(",\"context\":{");
                let mut first = true;
                let mut key = |out: &mut String, name: &str| {
                    if !first {
                        out.push(',');
                    }
                    first = false;
                    push_json_string(out, name);
                    out.push(':');
                };
                if let Some(file) = &site.file {
                    key(&mut out, "file");
                    push_json_string(&mut out, file);
                }
                if let Some((width, height)) = site.size {
                    key(&mut out, "size");
                    let _ = write!(out, "[{width},{height}]");
                }
                if let Some(layer) = &site.layer {
                    key(&mut out, "layer");
                    push_json_string(&mut out, layer);
                }
                key(&mut out, "frame");
                let _ = write!(out, "{}", site.frame);
                if let Some(tool) = &site.tool {
                    key(&mut out, "tool");
                    push_json_string(&mut out, tool);
                }
                out.push('}');
            }
            Self::Tool { tool } => {
                push_json_string(&mut out, "tool");
                field(&mut out, "tool", tool);
            }
            Self::View(view) => {
                push_json_string(&mut out, "view");
                out.push_str(",\"zoom\":");
                if view.zoom.is_finite() {
                    let _ = write!(out, "{}", view.zoom);
                } else {
                    out.push_str("null");
                }
                let _ = write!(out, ",\"scroll\":[{},{}]", view.scroll.0, view.scroll.1);
                if let Some(face) = &view.face {
                    field(&mut out, "face", face);
                }
            }
        }
        out.push('}');
        out
    }
}

fn field(out: &mut String, name: &str, value: &str) {
    out.push(',');
    push_json_string(out, name);
    out.push(':');
    push_json_string(out, value);
}

#[cfg(test)]
mod tests;
