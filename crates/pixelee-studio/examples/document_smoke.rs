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
    let before = session.history.sprite.clone();
    let layer = session.history.sprite.add_image_layer()?;
    let color = [45, 120, 210, 255];
    assert!(session.history.sprite.paint(0, layer, &[(3, 4)], color)?);
    session.history.record(before);
    assert!(session.dirty());
    assert!(session.history.undo());
    assert!(!session.dirty());
    assert!(session.history.redo());

    let mut output = Cursor::new(Vec::new());
    session.write_ase(&mut output)?;
    session.mark_saved();
    assert!(!session.dirty());
    let reopened = Session::from_bytes("ase", output.into_inner())?;
    assert_eq!(
        reopened.history.sprite.render(0, None, false)?.pixel(3, 4),
        Some(color.as_slice())
    );
    Ok(())
}
