// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{Depth, Sprite};
use pixelee_studio::Session;
use std::io::Cursor;

fn main() -> pixelee_codecs::Result<()> {
    let sprite = Sprite::blank(8, 8, Depth::Rgba)?;
    let project = Project::new(sprite);
    let mut source = Cursor::new(Vec::new());
    project.write_ase(&project.sprite, &mut source)?;

    let mut session = Session::from_bytes("ase", source.into_inner())?;
    let color = [45, 120, 210, 255];
    session.begin_gesture();
    let (layer, _) = session.add_layer()?;
    assert!(session.paint(0, layer, &[(3, 4)], color)?.is_some());
    session.end_gesture();
    assert!(session.dirty());
    assert!(session.undo().is_some());
    assert!(!session.dirty());
    assert!(session.redo().is_some());

    let mut output = Cursor::new(Vec::new());
    session.write_ase(&mut output)?;
    session.mark_saved();
    assert!(!session.dirty());
    let reopened = Session::from_bytes("ase", output.into_inner())?;
    assert_eq!(
        reopened.sprite().render(0, None, false)?.pixel(3, 4),
        Some(color.as_slice())
    );
    Ok(())
}
