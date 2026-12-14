// SPDX-License-Identifier: GPL-2.0-only

//! Undo steps a script marks with `app.beginStep(label)`. An activation's
//! edits form one scripted action; each `beginStep` ends the step before it
//! and starts a new one with that label, so the host can undo the action one
//! step at a time or whole. This is a Pixelee addition: LibreSprite has no
//! step API.

use crate::host;
use boa_engine::{Context, JsResult, JsValue};
use pixelee_core::Sprite;

/// The steps an activation marked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Steps {
    /// The document at the end of each step before the last, with that
    /// step's label; a step without a label takes the action's name.
    pub earlier: Vec<(Option<String>, Sprite)>,
    /// The last step's label, whose document is the one the activation left.
    pub label: Option<String>,
}

/// How far the steps had got, so a failed transaction can go back to it.
pub(crate) type Mark = (usize, Option<String>);

impl Steps {
    pub(crate) fn mark(&self) -> Mark {
        (self.earlier.len(), self.label.clone())
    }

    pub(crate) fn reset(&mut self, (len, label): Mark) {
        self.earlier.truncate(len);
        self.label = label;
    }
}

/// `app.beginStep(label)`: ends the current step with the document as it is
/// and starts one named `label`. Without a document it does nothing.
pub(crate) fn begin_step(
    _: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let label = match args.first() {
        None => None,
        Some(value) if value.is_undefined() || value.is_null() => None,
        Some(value) => Some(value.to_string(context)?.to_std_string_escaped()),
    };
    let mut state = host(context)?.borrow_mut();
    let state = &mut *state;
    if let Some(sprite) = &state.sprite {
        let previous = std::mem::replace(&mut state.steps.label, label);
        state.steps.earlier.push((previous, sprite.clone()));
    }
    Ok(JsValue::undefined())
}
