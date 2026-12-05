// SPDX-License-Identifier: GPL-2.0-only

use crate::{Error, Project, Result, png_codec, read_file};
use pixelee_core::{BlendMode, Cel, CelData, Depth, Image, Layer, Rect, Sprite};
use serde::Deserialize;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const MAX_METADATA_BYTES: usize = 16 * 1024 * 1024;

/// Byte-based Pixly representation: `.anim` XML metadata and `.png` sprite-sheet bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PixlyBytes {
    pub metadata: Vec<u8>,
    pub sheet: Vec<u8>,
}

#[derive(Deserialize)]
struct Animation {
    #[serde(rename = "@version")]
    version: f64,
    #[serde(rename = "Info")]
    info: Info,
    #[serde(rename = "Frames")]
    frames: Frames,
}

#[derive(Deserialize)]
struct Info {
    #[serde(rename = "@layerCount")]
    layers: u16,
    #[serde(rename = "@frameWidth")]
    width: u16,
    #[serde(rename = "@frameHeight")]
    height: u16,
}

#[derive(Deserialize)]
struct Frames {
    #[serde(rename = "@length")]
    length: usize,
    #[serde(rename = "Frame")]
    cells: Vec<Cell>,
}

#[derive(Deserialize)]
struct Cell {
    #[serde(rename = "@duration")]
    duration: Option<u16>,
    #[serde(rename = "@visible", default)]
    visible: bool,
    #[serde(rename = "Region")]
    region: Region,
    #[serde(rename = "Index")]
    index: Index,
}

#[derive(Deserialize)]
struct Region {
    #[serde(rename = "@x")]
    x: u16,
    #[serde(rename = "@y")]
    y: u16,
}

#[derive(Deserialize)]
struct Index {
    #[serde(rename = "@linear")]
    linear: usize,
}

pub fn open(path: &Path) -> Result<Project> {
    let png_path = path.with_extension("png");
    recover(path, &png_path)?;
    let xml = read_file(path, MAX_METADATA_BYTES)?;
    let png = read_file(&png_path, crate::MAX_FILE_BYTES)?;
    decode(&xml, &png)
}

pub fn decode(metadata: &[u8], sheet: &[u8]) -> Result<Project> {
    if metadata.len() > MAX_METADATA_BYTES {
        return Err(Error::Invalid("Pixly metadata exceeds size limit"));
    }
    if sheet.len() > crate::MAX_FILE_BYTES {
        return Err(Error::Invalid("Pixly sheet exceeds size limit"));
    }
    let animation: Animation =
        quick_xml::de::from_reader(metadata).map_err(|error| Error::Codec(error.to_string()))?;
    let Info {
        layers,
        width,
        height,
    } = animation.info;
    let layer_count = usize::from(layers);
    let image_count = animation.frames.length;
    if !animation.version.is_finite()
        || animation.version < 1.5
        || image_count == 0
        || layer_count == 0
        || !image_count.is_multiple_of(layer_count)
        || image_count != animation.frames.cells.len()
    {
        return Err(Error::Invalid("invalid Pixly animation metadata"));
    }
    let frame_count = image_count / layer_count;
    let pixels_per_cel = u64::from(width) * u64::from(height) * 4;
    if frame_count > usize::from(u16::MAX)
        || pixels_per_cel * image_count as u64 > 256 * 1024 * 1024
    {
        return Err(Error::Invalid("Pixly exceeds the animation limits"));
    }
    let mut sprite = Sprite::empty(width, height, Depth::Rgba)?;
    for layer in 1..=layers {
        sprite.add_layer(Layer::image(format!("Layer {layer}")), 0)?;
    }
    for _ in 0..frame_count {
        sprite.append_frame(200)?;
    }
    let png = png_codec::decode(sheet)?;
    if png.depth != Depth::Rgba {
        return Err(Error::Invalid("Pixly requires an RGB or RGBA PNG sidecar"));
    }
    let sheet = png
        .image(0, png.layers()[0].id())
        .ok_or(Error::Invalid("missing Pixly PNG image"))?;
    let mut visible = vec![0; layer_count];
    let mut seen = HashSet::new();
    let mut cells = animation.frames.cells;
    cells.sort_by_key(|cell| cell.index.linear);
    for cell in cells {
        let index = cell.index.linear;
        if index >= image_count || !seen.insert(index) {
            return Err(Error::Invalid("invalid Pixly cell index"));
        }
        let frame = index / layer_count;
        let layer = index % layer_count;
        visible[layer] += usize::from(cell.visible);
        if let Some(duration) = cell.duration {
            sprite.set_frame_duration(frame as u16, duration)?;
        }
        let right = u32::from(cell.region.x) + u32::from(width);
        let top = sheet
            .height()
            .checked_sub(cell.region.y)
            .and_then(|edge| edge.checked_sub(height));
        let Some(y) = top.filter(|_| right <= u32::from(sheet.width())) else {
            return Err(Error::Invalid("Pixly cell is outside its PNG"));
        };
        let image = sheet.crop(
            Rect {
                x: cell.region.x.into(),
                y: y.into(),
                w: width,
                h: height,
            },
            0,
        )?;
        if let Some(bounds) = image.bounds_where(|pixel| pixel[3] != 0) {
            let image = image.crop(bounds, 0)?;
            let mut cel = Cel::image(image.clone());
            cel.x = bounds.x as i16;
            cel.y = bounds.y as i16;
            let layer = sprite.layers()[layer].id();
            if frame > 0 {
                let previous = sprite.cel(frame as u16 - 1, layer);
                if previous.is_some_and(|previous| previous.x == cel.x && previous.y == cel.y)
                    && sprite.image(frame as u16 - 1, layer) == Some(&image)
                {
                    cel.data = CelData::Link(frame as u16 - 1);
                }
            }
            sprite.set_cel(frame as u16, layer, cel)?;
        }
    }
    for (index, frames) in visible.into_iter().enumerate() {
        let layer = sprite.layers()[index].id();
        sprite.edit_layer(layer, |layer| layer.set_visible(frames > frame_count / 2))?;
    }
    Ok(Project::new(sprite))
}

pub fn encode(sprite: &Sprite) -> Result<PixlyBytes> {
    if sprite.depth != Depth::Rgba
        || sprite.layers().iter().any(|layer| layer.is_group())
        || sprite.layers().is_empty()
        || sprite.frames().is_empty()
    {
        return Err(Error::Invalid(
            "Pixly export requires an RGBA sprite with ungrouped layers",
        ));
    }
    for layer in sprite.layers() {
        if layer.blend() != BlendMode::Normal {
            return Err(Error::Unsupported(format!(
                "Pixly export does not support layer blend mode {:?}",
                layer.blend()
            )));
        }
        if layer.opacity() != 255 {
            return Err(Error::Unsupported(
                "Pixly export does not support layer opacity".into(),
            ));
        }
    }
    for frame in sprite.frames() {
        for layer in sprite.layers() {
            if let Some(cel) = frame.cel(layer.id()) {
                if cel.opacity != 255 {
                    return Err(Error::Unsupported(
                        "Pixly export does not support cel opacity".into(),
                    ));
                }
                if cel.z != 0 {
                    return Err(Error::Unsupported(
                        "Pixly export does not support cel z-index".into(),
                    ));
                }
            }
        }
    }
    let count = sprite.frames().len() * sprite.layers().len();
    let side = (count as f64).sqrt().ceil() as usize;
    let dimension = |value: u16| {
        u16::try_from(side * usize::from(value))
            .map_err(|_| Error::Invalid("Pixly sheet is too large"))
    };
    let (width, height) = (dimension(sprite.width)?, dimension(sprite.height)?);
    let mut sheet = Image::blank(width, height, Depth::Rgba, 0)?;
    let metadata = save_metadata(sprite, width, height, side, count, &mut sheet)?;
    let mut png = Vec::new();
    png_codec::encode(&sheet, &[], None, &mut png)?;
    Ok(PixlyBytes {
        metadata,
        sheet: png,
    })
}

pub fn save(sprite: &Sprite, path: &Path) -> Result<()> {
    let png_path = path.with_extension("png");
    let encoded = encode(sprite)?;
    save_pair(path, &png_path, &encoded.metadata, &encoded.sheet)
}

// A Pixly project is two files, and no file system replaces two files at once.
// A save therefore keeps a journal next to the `.anim` file:
//
// 1. Write both new files to `<target>.pixelee-new`.
// 2. Atomically write `<anim>.pixelee-journal`, which records which targets existed.
// 3. For the sheet and then the metadata, move the old target to
//    `<target>.pixelee-old` and the new file onto the target.
// 4. Delete the journal. This is the commit point.
// 5. Delete the backups.
//
// Opening or saving the project first rolls back any journal it finds: backups
// return to their targets and targets that did not exist before are removed.
// A save that stops at any point before step 4, by an error or by the process
// ending, therefore leaves the previous project, and one that reaches step 4
// leaves the new one.
const JOURNAL: &str = "pixelee-journal";
const STAGED: &str = "pixelee-new";
const BACKUP: &str = "pixelee-old";
const JOURNAL_HEADER: &str = "pixelee pixly save journal 1";

/// A point in the save sequence, reported before it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Journal,
    SheetBackup,
    Sheet,
    MetadataBackup,
    Metadata,
    Commit,
    Cleanup,
}

/// Which targets existed before the save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Existed {
    sheet: bool,
    metadata: bool,
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(suffix);
    PathBuf::from(name)
}

/// Replaces the `.anim` metadata and its PNG sheet as one unit. See the comment above.
pub(crate) fn save_pair(path: &Path, png_path: &Path, metadata: &[u8], sheet: &[u8]) -> Result<()> {
    save_pair_with(path, png_path, metadata, sheet, &mut |_| Ok(()))
}

fn save_pair_with(
    path: &Path,
    png_path: &Path,
    metadata: &[u8],
    sheet: &[u8],
    hook: &mut dyn FnMut(Step) -> io::Result<()>,
) -> Result<()> {
    if path.is_dir() || png_path.is_dir() {
        return Err(Error::Invalid("Pixly output path is a directory"));
    }
    recover(path, png_path)?;
    let existed = Existed {
        sheet: existing_file(png_path)?,
        metadata: existing_file(path)?,
    };
    // A rollback restores any backup it finds, so none may be left from an earlier save.
    remove_leftovers(path, png_path)?;
    let journal = sibling(path, JOURNAL);
    let staged_journal = sibling(&journal, STAGED);
    let text = format!(
        "{JOURNAL_HEADER}\nsheet existed: {}\nmetadata existed: {}\n",
        existed.sheet, existed.metadata
    );
    let staged = write_synced(&sibling(png_path, STAGED), sheet)
        .and_then(|()| write_synced(&sibling(path, STAGED), metadata))
        .and_then(|()| write_synced(&staged_journal, text.as_bytes()));
    if let Err(error) = staged {
        let _ = remove_staged(path, png_path);
        return Err(error.into());
    }
    let result = hook(Step::Journal)
        .and_then(|()| fs::rename(&staged_journal, &journal))
        .and_then(|()| commit(path, png_path, existed, hook));
    if let Err(error) = result {
        return match roll_back(path, png_path, existed) {
            Ok(()) => Err(error.into()),
            Err(restore) => Err(Error::Codec(format!(
                "Pixly save failed ({error}) and the previous files could not be restored yet ({restore}). Opening the project restores them."
            ))),
        };
    }
    // The save is committed. Backups that cannot be removed now go with the next open or save.
    if hook(Step::Cleanup).is_ok() {
        let _ = remove_leftovers(path, png_path);
    }
    Ok(())
}

fn commit(
    path: &Path,
    png_path: &Path,
    existed: Existed,
    hook: &mut dyn FnMut(Step) -> io::Result<()>,
) -> io::Result<()> {
    let files = [
        (png_path, existed.sheet, Step::SheetBackup, Step::Sheet),
        (path, existed.metadata, Step::MetadataBackup, Step::Metadata),
    ];
    for (target, existed, backup_step, replace_step) in files {
        if existed {
            hook(backup_step)?;
            fs::rename(target, sibling(target, BACKUP))?;
        }
        hook(replace_step)?;
        fs::rename(sibling(target, STAGED), target)?;
    }
    hook(Step::Commit)?;
    fs::remove_file(sibling(path, JOURNAL))
}

/// Rolls back a save that stopped before its commit point. Returns whether one was found.
/// Without a journal it only tries to remove leftover files, which are never needed then.
pub fn recover(path: &Path, png_path: &Path) -> Result<bool> {
    let journal = match fs::read_to_string(sibling(path, JOURNAL)) {
        Ok(journal) => journal,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // Opening may happen in a read-only folder, so this cleanup is best effort.
            let _ = remove_leftovers(path, png_path);
            return Ok(false);
        }
        Err(error) => return Err(error.into()),
    };
    let existed = parse_journal(&journal).ok_or_else(|| {
        Error::Codec(format!(
            "unreadable Pixly save journal at {}",
            sibling(path, JOURNAL).display()
        ))
    })?;
    roll_back(path, png_path, existed)?;
    Ok(true)
}

fn parse_journal(text: &str) -> Option<Existed> {
    let mut lines = text.lines();
    if lines.next()? != JOURNAL_HEADER {
        return None;
    }
    let mut value = |name: &str| lines.next()?.strip_prefix(name)?.parse().ok();
    Some(Existed {
        sheet: value("sheet existed: ")?,
        metadata: value("metadata existed: ")?,
    })
}

/// Restores the previous targets. Every step can repeat, so a rollback that is
/// itself interrupted finishes on the next open.
fn roll_back(path: &Path, png_path: &Path, existed: Existed) -> io::Result<()> {
    for (target, existed) in [(png_path, existed.sheet), (path, existed.metadata)] {
        let backup = sibling(target, BACKUP);
        if backup.exists() {
            fs::rename(&backup, target)?;
        } else if !existed {
            remove_if_present(target)?;
        }
    }
    remove_staged(path, png_path)?;
    remove_if_present(&sibling(path, JOURNAL))
}

/// Removes files of earlier saves when no journal exists. Backups then belong to a
/// committed save, and staged files to one that never reached its journal.
fn remove_leftovers(path: &Path, png_path: &Path) -> io::Result<()> {
    remove_if_present(&sibling(png_path, BACKUP))?;
    remove_if_present(&sibling(path, BACKUP))?;
    remove_staged(path, png_path)
}

fn remove_staged(path: &Path, png_path: &Path) -> io::Result<()> {
    remove_if_present(&sibling(png_path, STAGED))?;
    remove_if_present(&sibling(path, STAGED))?;
    remove_if_present(&sibling(&sibling(path, JOURNAL), STAGED))
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn existing_file(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.is_file() => Ok(true),
        Ok(_) => Err(Error::Invalid("Pixly destination must be a regular file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn save_metadata(
    sprite: &Sprite,
    width: u16,
    height: u16,
    side: usize,
    count: usize,
    sheet: &mut Image,
) -> Result<Vec<u8>> {
    let mut xml = Vec::new();
    let layer_count = sprite.layers().len();
    writeln!(&mut xml, "<PixlyAnimation version=\"1.5\">")?;
    writeln!(
        &mut xml,
        "  <Info sheetWidth=\"{width}\" sheetHeight=\"{height}\" totalCollumns=\"{side}\" totalRows=\"{side}\" frameWidth=\"{}\" frameHeight=\"{}\" layerCount=\"{layer_count}\"/>",
        sprite.width, sprite.height,
    )?;
    writeln!(&mut xml, "  <Frames length=\"{count}\">")?;
    let (w, h) = (usize::from(sprite.width), usize::from(sprite.height));
    for (frame_index, frame) in sprite.frames().iter().enumerate() {
        for (layer_index, layer) in sprite.layers().iter().enumerate() {
            let index = frame_index * layer_count + layer_index;
            let (column, row) = (index % side, index / side);
            let (x, y) = (column * w, row * h);
            writeln!(
                &mut xml,
                "    <Frame duration=\"{}\" visible=\"{}\">",
                frame.duration(),
                layer.visible()
            )?;
            writeln!(
                &mut xml,
                "      <Region x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\"/>"
            )?;
            writeln!(
                &mut xml,
                "      <Index linear=\"{index}\" collumn=\"{column}\" row=\"{row}\"/>"
            )?;
            writeln!(&mut xml, "    </Frame>")?;
            let layer = layer.id();
            if let Some(cel) = frame.cel(layer) {
                let image = sprite
                    .image(frame_index as u16, layer)
                    .ok_or(Error::Invalid("invalid Pixly linked cel"))?;
                let mut cell = Image::blank(sprite.width, sprite.height, Depth::Rgba, 0)?;
                cell.blit(image, cel.x.into(), cel.y.into())?;
                sheet.blit(&cell, x as i32, i32::from(height) - (y + h) as i32)?;
            }
        }
    }
    writeln!(&mut xml, "  </Frames>\n</PixlyAnimation>")?;
    Ok(xml)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::process::{Command, Stdio};

    const CHILD_DIR: &str = "PIXELEE_PIXLY_CHILD_DIR";
    const CHILD_STEP: &str = "PIXELEE_PIXLY_CHILD_STEP";
    const TERMINATED: i32 = 86;

    fn old_sprite() -> Sprite {
        let mut image = Image::blank(3, 2, Depth::Rgba, 0).unwrap();
        image.set_pixel(1, 1, &[255, 0, 0, 255]);
        Sprite::from_image(image).unwrap()
    }

    fn new_sprite() -> Sprite {
        let mut image = Image::blank(4, 3, Depth::Rgba, 0).unwrap();
        image.set_pixel(2, 0, &[0, 0, 255, 255]);
        let mut sprite = Sprite::from_image(image).unwrap();
        sprite.append_frame(80).unwrap();
        sprite
    }

    /// The steps a save reaches: backups exist only for targets that existed.
    fn steps(existing: bool) -> Vec<Step> {
        let mut steps = vec![Step::Journal];
        if existing {
            steps.push(Step::SheetBackup);
        }
        steps.push(Step::Sheet);
        if existing {
            steps.push(Step::MetadataBackup);
        }
        steps.extend([Step::Metadata, Step::Commit, Step::Cleanup]);
        steps
    }

    /// The `.anim` and `.png` bytes on disk, or `None` when neither exists.
    fn pair(path: &Path) -> Option<(Vec<u8>, Vec<u8>)> {
        let metadata = fs::read(path).ok();
        let sheet = fs::read(path.with_extension("png")).ok();
        match (metadata, sheet) {
            (Some(metadata), Some(sheet)) => Some((metadata, sheet)),
            (None, None) => None,
            (metadata, sheet) => panic!(
                "inconsistent pair: metadata {}, sheet {}",
                metadata.is_some(),
                sheet.is_some()
            ),
        }
    }

    fn encoded(sprite: &Sprite) -> (Vec<u8>, Vec<u8>) {
        let bytes = encode(sprite).unwrap();
        (bytes.metadata, bytes.sheet)
    }

    /// Journal, staged and backup files left in the folder.
    fn leftovers(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".pixelee-"))
            .collect()
    }

    /// Creates a folder holding the old project, or an empty one for a first save.
    fn setup(existing: bool) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sprite.anim");
        if existing {
            save(&old_sprite(), &path).unwrap();
        }
        (dir, path)
    }

    fn previous(existing: bool) -> Option<(Vec<u8>, Vec<u8>)> {
        existing.then(|| encoded(&old_sprite()))
    }

    #[test]
    fn a_save_replaces_both_files_and_leaves_nothing_else() {
        for existing in [false, true] {
            let (dir, path) = setup(existing);
            save(&new_sprite(), &path).unwrap();
            assert_eq!(pair(&path), Some(encoded(&new_sprite())));
            assert_eq!(leftovers(dir.path()), Vec::<String>::new());
            assert_eq!(open(&path).unwrap().sprite.width, 4);
        }
    }

    #[test]
    fn a_failure_at_any_step_keeps_the_previous_project() {
        for existing in [false, true] {
            for step in steps(existing) {
                let (dir, path) = setup(existing);
                let (metadata, sheet) = encoded(&new_sprite());
                let result = save_pair_with(
                    &path,
                    &path.with_extension("png"),
                    &metadata,
                    &sheet,
                    &mut |at| {
                        if at == step {
                            Err(io::Error::other("injected failure"))
                        } else {
                            Ok(())
                        }
                    },
                );
                let context = format!("existing {existing}, step {step:?}");
                if step == Step::Cleanup {
                    // The save is already committed, so it reports success.
                    result.expect(&context);
                    assert_eq!(pair(&path), Some(encoded(&new_sprite())), "{context}");
                    recover(&path, &path.with_extension("png")).unwrap();
                } else {
                    assert!(result.is_err(), "{context}");
                    assert_eq!(pair(&path), previous(existing), "{context}");
                }
                assert_eq!(leftovers(dir.path()), Vec::<String>::new(), "{context}");
            }
        }
    }

    /// Run only by `a_terminated_save_reopens_as_a_consistent_pair` in a child process.
    #[test]
    #[ignore = "runs as a child process of a_terminated_save_reopens_as_a_consistent_pair"]
    fn save_child_process() {
        let (Ok(dir), Ok(step)) = (env::var(CHILD_DIR), env::var(CHILD_STEP)) else {
            return;
        };
        let path = Path::new(&dir).join("sprite.anim");
        let (metadata, sheet) = encoded(&new_sprite());
        save_pair_with(
            &path,
            &path.with_extension("png"),
            &metadata,
            &sheet,
            &mut |at| {
                if format!("{at:?}") == step {
                    // Ends the process at once, without unwinding or cleanup.
                    std::process::exit(TERMINATED);
                }
                Ok(())
            },
        )
        .unwrap();
    }

    #[test]
    fn a_terminated_save_reopens_as_a_consistent_pair() {
        let program = env::current_exe().unwrap();
        for existing in [false, true] {
            for step in steps(existing) {
                let (dir, path) = setup(existing);
                let context = format!("existing {existing}, step {step:?}");
                let status = Command::new(&program)
                    .args([
                        "--exact",
                        "pixly::tests::save_child_process",
                        "--ignored",
                        "--test-threads=1",
                    ])
                    .env(CHILD_DIR, dir.path())
                    .env(CHILD_STEP, format!("{step:?}"))
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .unwrap();
                assert_eq!(status.code(), Some(TERMINATED), "{context}");
                let png = path.with_extension("png");
                if step == Step::Metadata {
                    // The case this design exists for: the new sheet is in place
                    // and the metadata is not.
                    assert_eq!(fs::read(&png).unwrap(), encoded(&new_sprite()).1);
                    assert!(!path.exists() || fs::read(&path).unwrap() != encoded(&new_sprite()).0);
                    assert!(sibling(&path, JOURNAL).exists(), "{context}");
                }
                let expected = if step == Step::Cleanup {
                    Some(encoded(&new_sprite()))
                } else {
                    previous(existing)
                };
                // Reopen as the application does after a restart.
                let opened = crate::Project::open(&path);
                assert_eq!(pair(&path), expected, "{context}");
                match &expected {
                    Some(_) => assert!(opened.is_ok(), "{context}"),
                    None => assert!(opened.is_err(), "{context}"),
                }
                assert_eq!(leftovers(dir.path()), Vec::<String>::new(), "{context}");
                // The project saves normally afterwards.
                save(&new_sprite(), &path).unwrap();
                assert_eq!(pair(&path), Some(encoded(&new_sprite())), "{context}");
                assert_eq!(leftovers(dir.path()), Vec::<String>::new(), "{context}");
            }
        }
    }

    #[test]
    fn pixly_open_also_rolls_back_an_interrupted_save() {
        let (dir, path) = setup(true);
        let png = path.with_extension("png");
        let (metadata, sheet) = encoded(&new_sprite());
        // Simulate a save stopped after the sheet was replaced.
        fs::rename(&png, sibling(&png, BACKUP)).unwrap();
        fs::write(&png, &sheet).unwrap();
        fs::write(sibling(&path, STAGED), &metadata).unwrap();
        fs::write(
            sibling(&path, JOURNAL),
            format!("{JOURNAL_HEADER}\nsheet existed: true\nmetadata existed: true\n"),
        )
        .unwrap();
        assert_eq!(open(&path).unwrap().sprite.width, 3);
        assert_eq!(pair(&path), previous(true));
        assert_eq!(leftovers(dir.path()), Vec::<String>::new());
    }

    #[test]
    fn an_unreadable_journal_is_reported_without_changing_files() {
        let (dir, path) = setup(true);
        fs::write(sibling(&path, JOURNAL), "not a journal").unwrap();
        assert!(matches!(crate::Project::open(&path), Err(Error::Codec(_))));
        assert!(save(&new_sprite(), &path).is_err());
        assert_eq!(pair(&path), previous(true));
        assert_eq!(
            leftovers(dir.path()),
            vec!["sprite.anim.pixelee-journal".to_string()]
        );
    }

    #[test]
    fn a_save_does_not_start_while_an_old_backup_remains() {
        // A rollback restores any backup it finds, so a stale one that cannot be
        // removed must stop the save before its journal exists.
        let (_dir, path) = setup(true);
        let png = path.with_extension("png");
        fs::create_dir(sibling(&png, BACKUP)).unwrap();
        let (metadata, sheet) = encoded(&new_sprite());
        let result = save_pair_with(&path, &png, &metadata, &sheet, &mut |at| {
            if at == Step::SheetBackup {
                Err(io::Error::other("injected failure"))
            } else {
                Ok(())
            }
        });
        assert!(result.is_err());
        assert!(!sibling(&path, JOURNAL).exists());
        assert_eq!(pair(&path), previous(true));
    }

    #[test]
    fn destinations_must_be_regular_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sprite.anim");
        fs::create_dir(path.with_extension("png")).unwrap();
        assert!(save(&new_sprite(), &path).is_err());
        assert!(!path.exists());
        assert_eq!(leftovers(dir.path()), Vec::<String>::new());
    }
}
