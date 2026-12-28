// SPDX-License-Identifier: GPL-2.0-only

//! `command.EasymetricStudio`: the headless Easymetric Studio actions, run by
//! the [`crate::EditHost`] so they share the editor's edit path.

use std::collections::BTreeMap;
use std::path::PathBuf;

use boa_engine::{Context, JsResult, JsString, JsValue};
use pixelee_core::{LayerId, Sprite};

use crate::{Permission, script_error};

/// Why an action failed without a host that runs them.
pub const NO_SURFACE_HOST: &str = "Easymetric Studio actions need the Pixelee Studio host";

/// An `EasymetricStudio` call, as a script makes it.
pub struct SurfaceRequest<'a> {
    pub sprite: &'a Sprite,
    /// The command's parameters as text; `out` and `raw` are resolved paths.
    pub params: &'a BTreeMap<String, String>,
    /// The active frame, 0-based.
    pub frame: u16,
    pub layer: Option<LayerId>,
    pub filename: &'a str,
    pub ui_available: bool,
}

/// What an action did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurfaceOutcome {
    /// The edited sprite; `None` when nothing changed.
    pub sprite: Option<Sprite>,
    /// The JSON of `state`, `previewStats` and `unifyObjects`.
    pub json: Option<String>,
    /// Print the JSON to the console.
    pub print: bool,
    /// Files to write, in order.
    pub files: Vec<(PathBuf, Vec<u8>)>,
}

/// The parameters that name files the action writes.
const PATHS: [&str; 2] = ["out", "raw"];

/// Runs `EasymetricStudio` with `params`. Returns the JSON text for the
/// actions that make one, 1 for any other action, and 0 without an action.
pub(crate) fn run(
    mut params: BTreeMap<String, String>,
    context: &mut Context,
) -> JsResult<JsValue> {
    for key in PATHS {
        let Some(raw) = params.get(key).filter(|path| !path.is_empty()) else {
            continue;
        };
        if !crate::host_api::allowed(context, Permission::FsWrite)? {
            return Err(script_error(&Permission::FsWrite.deny_message()).into());
        }
        let path = crate::host_api::resolve(context, raw)?;
        params.insert(key.to_owned(), path.to_string_lossy().into_owned());
    }
    let outcome = {
        let mut state = crate::host(context)?.borrow_mut();
        let crate::Host {
            sprite,
            edits,
            layer,
            frame,
            filename,
            headless,
            ..
        } = &mut *state;
        let current = sprite.as_ref().ok_or_else(crate::no_sprite)?;
        let host = edits
            .as_mut()
            .ok_or_else(|| script_error(NO_SURFACE_HOST))?;
        let outcome = host
            .surface_action(SurfaceRequest {
                sprite: current,
                params: &params,
                frame: *frame,
                layer: *layer,
                filename: filename.as_str(),
                ui_available: !*headless,
            })
            .map_err(|error| script_error(&error))?;
        let Some(mut outcome) = outcome else {
            return Ok(0.into());
        };
        if let Some(edited) = outcome.sprite.take() {
            *sprite = Some(edited);
        }
        outcome
    };
    for (path, bytes) in &outcome.files {
        write(path, bytes)?;
    }
    Ok(match outcome.json {
        Some(json) => {
            if outcome.print {
                crate::print(context, &json);
            }
            JsString::from(json.as_str()).into()
        }
        None => 1.into(),
    })
}

fn write(path: &std::path::Path, bytes: &[u8]) -> JsResult<()> {
    let failed = |error: std::io::Error| {
        script_error(&format!("Unable to write {}: {error}", path.display()))
    };
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    std::fs::write(path, bytes).map_err(failed)?;
    Ok(())
}
