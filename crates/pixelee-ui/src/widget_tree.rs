// SPDX-License-Identifier: GPL-2.0-only

//! The AccessKit tree egui built for the last frame, read by the session recorder for widget
//! paths and by the UI test server for its widget tree.

use std::collections::HashMap;

use egui::Pos2;
use egui::accesskit::{Node, NodeId, Role, Toggled, TreeUpdate};

use crate::frame_hook::Widget;

#[derive(Debug, Default)]
pub(crate) struct WidgetTree {
    pub(crate) nodes: HashMap<NodeId, Node>,
    pub(crate) parents: HashMap<NodeId, NodeId>,
    pub(crate) focus: Option<NodeId>,
    root: Option<NodeId>,
}

impl WidgetTree {
    pub(crate) fn new(update: TreeUpdate) -> Self {
        let mut parents = HashMap::new();
        for (id, node) in &update.nodes {
            for child in node.children() {
                parents.insert(*child, *id);
            }
        }
        let root = update.tree.as_ref().map(|tree| tree.root).or_else(|| {
            update
                .nodes
                .iter()
                .map(|(id, _)| *id)
                .find(|id| !parents.contains_key(id))
        });
        Self {
            focus: Some(update.focus),
            nodes: update.nodes.into_iter().collect(),
            parents,
            root,
        }
    }

    fn depth(&self, mut id: NodeId) -> usize {
        let mut depth = 0;
        while let Some(parent) = self.parents.get(&id) {
            id = *parent;
            depth += 1;
        }
        depth
    }

    /// The deepest node whose bounds hold `pos`, the smallest when two are as deep.
    pub(crate) fn at(&self, pos: Pos2) -> Option<NodeId> {
        self.nodes
            .iter()
            .filter_map(|(id, node)| {
                let bounds = node.bounds()?;
                let (x, y) = (f64::from(pos.x), f64::from(pos.y));
                (bounds.x0 <= x && x < bounds.x1 && bounds.y0 <= y && y < bounds.y1).then(|| {
                    let area = (bounds.x1 - bounds.x0) * (bounds.y1 - bounds.y0);
                    (self.depth(*id), -area, *id)
                })
            })
            .max_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|(_, _, id)| id)
    }

    /// The tree from its root, as the test server reports it.
    pub(crate) fn widgets(&self) -> Vec<Widget> {
        self.root
            .and_then(|root| self.widget(root, 0))
            .into_iter()
            .collect()
    }

    fn widget(&self, id: NodeId, depth: usize) -> Option<Widget> {
        // A malformed tree with a cycle stops here.
        if depth > self.nodes.len() {
            return None;
        }
        let node = self.nodes.get(&id)?;
        let rect = node.bounds().map_or([0.0; 4], |bounds| {
            [
                bounds.x0 as f32,
                bounds.y0 as f32,
                (bounds.x1 - bounds.x0) as f32,
                (bounds.y1 - bounds.y0) as f32,
            ]
        });
        Some(Widget {
            id: id.0,
            role: format!("{:?}", node.role()),
            text: node.label().unwrap_or_default().to_owned(),
            value: node.value().map(str::to_owned),
            rect,
            visible: !node.is_hidden(),
            enabled: !node.is_disabled(),
            selected: node.is_selected().unwrap_or(false)
                || matches!(node.toggled(), Some(Toggled::True)),
            focus: self.focus == Some(id),
            children: node
                .children()
                .iter()
                .filter_map(|child| self.widget(*child, depth + 1))
                .collect(),
        })
    }
}

pub(crate) fn is_entry(node: &Node) -> bool {
    matches!(
        node.role(),
        Role::TextInput
            | Role::MultilineTextInput
            | Role::SearchInput
            | Role::PasswordInput
            | Role::EmailInput
            | Role::NumberInput
            | Role::PhoneNumberInput
            | Role::UrlInput
    )
}
