// SPDX-License-Identifier: GPL-2.0-only

//! Undo steps a script marks with `app.beginStep(label)`. An activation's
//! edits form one scripted action; each `beginStep` ends the step before it
//! and starts a new one with that label, so the host can undo the action one
//! step at a time or whole. This is a Pixelee addition: LibreSprite has no
//! step API.

use crate::host;
use boa_engine::{Context, JsResult, JsValue};
use pixelee_core::Sprite;

/// The undo history keeps no more steps, so older ones merge into the next.
const MAX_STEPS: usize = 64;

/// The steps an activation marked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Steps {
    /// The document at the end of each step before the last, with that
    /// step's label; a step without a label takes the action's name. A step
    /// that changed nothing adds no undo step.
    pub earlier: Vec<(Option<String>, Sprite)>,
    /// The last step's label, whose document is the one the activation left.
    pub label: Option<String>,
    /// Whether the activation called `app.beginStep`, after which `tools`
    /// calls join its steps instead of making their own.
    pub(crate) marked: bool,
}

/// How far the steps had got, so a failed transaction can go back to it.
pub(crate) type Mark = (usize, Option<String>, bool);

impl Steps {
    pub(crate) fn mark(&self) -> Mark {
        (self.earlier.len(), self.label.clone(), self.marked)
    }

    pub(crate) fn reset(&mut self, (len, label, marked): Mark) {
        self.earlier.truncate(len);
        self.label = label;
        self.marked = marked;
    }

    /// Ends a step at `sprite`. Outside a transaction the oldest steps
    /// merge into the next past the history's limit; inside one they stay,
    /// so a rollback can go back to its mark.
    fn push(&mut self, label: Option<String>, sprite: Sprite, merge: bool) {
        self.earlier.push((label, sprite));
        if merge && self.earlier.len() > MAX_STEPS {
            self.earlier.remove(0);
        }
    }

    /// Makes a `tools` call outside a transaction a step of its own named
    /// `label`, as LibreSprite gives each call its own undo step, unless
    /// the script marks its own steps.
    pub(crate) fn tool_call(&mut self, label: &str, before: Sprite, after: &Sprite) {
        if self.marked {
            return;
        }
        if self
            .earlier
            .last()
            .is_none_or(|(_, sprite)| *sprite != before)
        {
            let previous = self.label.take();
            self.push(previous, before, true);
        }
        self.push(Some(label.to_owned()), after.clone(), true);
        self.label = None;
    }

    /// The steps to hand back at the end of an activation.
    pub(crate) fn finish(mut self) -> Self {
        self.marked = false;
        self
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
        let merge = state.transaction_depth == 0;
        state.steps.push(previous, sprite.clone(), merge);
        state.steps.marked = true;
    }
    Ok(JsValue::undefined())
}
