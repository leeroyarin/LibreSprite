// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{Error, Project};
use pixelee_core::{
    Depth, ExternalFile, ExternalFiles, ExternalKind, Layer, LayerId, PropertyMap, PropertyValue,
    Sprite, Tag, TagDirection,
};

const UUID_A: [u8; 16] = [0x11; 16];

fn save(sprite: &Sprite) -> Vec<u8> {
    Project::new(sprite.clone())
        .to_bytes("ase")
        .unwrap()
        .primary
}

fn open(bytes: &[u8]) -> Project {
    Project::from_bytes("ase", bytes.to_vec()).unwrap()
}

fn header_flags(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[14..18].try_into().unwrap())
}

/// The offset and kind of every chunk in the first frame.
fn chunks(bytes: &[u8]) -> Vec<(usize, u16)> {
    let count = u32::from_le_bytes(bytes[140..144].try_into().unwrap());
    let mut at = 144;
    let mut found = Vec::new();
    for _ in 0..count {
        let size = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        found.push((at, u16::from_le_bytes([bytes[at + 4], bytes[at + 5]])));
        at += size;
    }
    found
}

fn uuids(sprite: &Sprite) -> Vec<Option<[u8; 16]>> {
    sprite.layers().iter().map(Layer::uuid).collect()
}

/// A sprite with layers A, with a UUID, and B, without one.
fn uuid_sprite() -> (Sprite, LayerId, LayerId) {
    let mut sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    let a = sprite.layer_id_at(0).unwrap();
    sprite
        .edit_layer(a, |layer| layer.set_uuid(Some(UUID_A)))
        .unwrap();
    let b = sprite.add_layer(Layer::image("B"), 0).unwrap();
    sprite.set_layer_uuids(true);
    (sprite, a, b)
}

fn is_v4(uuid: [u8; 16]) -> bool {
    uuid[6] >> 4 == 4 && uuid[8] >> 6 == 2
}

#[test]
fn layer_uuids_round_trip_and_survive_copy() {
    let (sprite, a, b) = uuid_sprite();
    let bytes = save(&sprite);
    assert_eq!(header_flags(&bytes) & 4, 4);
    let reopened = open(&bytes).sprite;
    assert!(reopened.layer_uuids());
    let stored = uuids(&reopened);
    assert_eq!(stored[0], Some(UUID_A));
    let derived = stored[1].unwrap();
    assert!(is_v4(derived));
    assert_ne!(derived, UUID_A);

    // Saving again, as Save a Copy does, writes the same UUIDs, and a
    // reopened and edited file keeps them.
    assert_eq!(save(&sprite), bytes);
    assert_eq!(save(&sprite.clone()), bytes);
    let mut edited = reopened.clone();
    let first = edited.layer_id_at(0).unwrap();
    edited
        .edit_layer(first, |layer| layer.set_name("Renamed"))
        .unwrap();
    assert_eq!(uuids(&open(&save(&edited)).sprite), stored);

    // A duplicated layer gets a UUID of its own; the original keeps its.
    let mut copied = sprite.clone();
    let copy = copied.duplicate_layer(a).unwrap();
    assert_eq!(copied.layer(copy).unwrap().uuid(), None);
    let reopened = open(&save(&copied)).sprite;
    let all = uuids(&reopened);
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(Option::is_some));
    let mut unique = all.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 3);
    assert!(all.contains(&Some(UUID_A)));
    assert!(all.contains(&Some(derived)));
    let _ = b;

    // Without the flag no UUID is written, even when a layer has one.
    let mut plain = sprite.clone();
    plain.set_layer_uuids(false);
    let plain_bytes = save(&plain);
    assert_eq!(header_flags(&plain_bytes) & 4, 0);
    assert_eq!(plain_bytes.len() + 32, bytes.len());
    let reopened = open(&plain_bytes).sprite;
    assert!(!reopened.layer_uuids());
    assert_eq!(uuids(&reopened), [None, None]);

    // A derived UUID avoids one another layer already has.
    let (mut clash, a, _) = uuid_sprite();
    clash
        .edit_layer(a, |layer| layer.set_uuid(Some(derived)))
        .unwrap();
    let all = uuids(&open(&save(&clash)).sprite);
    assert_eq!(all[0], Some(derived));
    assert!(all[1].is_some_and(|uuid| uuid != derived && is_v4(uuid)));
    let _ = b;
}

fn property(value: i32) -> PropertyMap {
    PropertyMap::from([("value".to_owned(), PropertyValue::I32(value))])
}

fn entries() -> Vec<ExternalFile> {
    [
        (1, ExternalKind::Palette, "palette.gpl"),
        (2, ExternalKind::Tileset, "tiles.aseprite"),
        (5, ExternalKind::Properties, "my.extension"),
        (7, ExternalKind::TileManagement, "tile.manager"),
    ]
    .into_iter()
    .map(|(id, kind, name)| ExternalFile {
        id,
        kind,
        name: name.to_owned(),
    })
    .collect()
}

fn files_sprite() -> Sprite {
    let mut sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    for entry in entries() {
        sprite.external_files_mut().insert(entry).unwrap();
    }
    let layer = sprite.layer_id_at(0).unwrap();
    sprite
        .edit_layer(layer, |layer| {
            let mut data = layer.user_data().clone();
            data.set_property_map(5, property(1)).unwrap();
            data.set_property_map(0, property(4)).unwrap();
            layer.set_user_data(data);
        })
        .unwrap();
    sprite
}

#[test]
fn external_files_chunk_round_trips() {
    // Every entry type round-trips in order, and a map of a named
    // extension opens without a warning.
    let sprite = files_sprite();
    let bytes = save(&sprite);
    let project = open(&bytes);
    assert_eq!(
        project.sprite.external_files().entries(),
        entries().as_slice()
    );
    assert_eq!(project.sprite, sprite);
    assert!(project.warnings().is_empty(), "{:?}", project.warnings());
    assert!(chunks(&bytes).iter().any(|&(_, kind)| kind == 0x2008));
    assert!(
        chunks(&save(&Sprite::blank(2, 2, Depth::Rgba).unwrap()))
            .iter()
            .all(|&(_, kind)| kind != 0x2008)
    );

    // A map whose key names no extension, or names a palette, is kept and
    // saved again, with one warning each.
    let mut unresolved = sprite.clone();
    let mut tag = Tag::new("Walk", 0, 0, TagDirection::Forward, 0, [0; 3]).unwrap();
    let mut data = tag.user_data().clone();
    data.set_property_map(9, property(2)).unwrap();
    tag.set_user_data(data);
    unresolved.add_tag(tag).unwrap();
    unresolved
        .user_data
        .set_property_map(1, property(3))
        .unwrap();
    let project = open(&save(&unresolved));
    assert_eq!(project.sprite, unresolved);
    assert_eq!(project.warnings().len(), 2, "{:?}", project.warnings());
    assert!(
        project
            .warnings()
            .iter()
            .any(|w| w.contains("tag \"Walk\"") && w.contains(" 9"))
    );
    assert!(
        project
            .warnings()
            .iter()
            .any(|w| w.contains("the sprite") && w.contains(" 1"))
    );
    let mut edited = project.sprite.clone();
    edited.transparent = 1;
    let mut resaved = Project::from_bytes("ase", save(&unresolved)).unwrap();
    resaved.sprite = edited.clone();
    assert_eq!(
        open(&resaved.to_bytes("ase").unwrap().primary).sprite,
        edited
    );

    // An entry of an unknown type keeps the file's bytes on an unchanged
    // save and refuses an edited one, without losing the other chunks.
    let mut broken = bytes.clone();
    let (at, _) = *chunks(&bytes)
        .iter()
        .find(|&&(_, kind)| kind == 0x2008)
        .unwrap();
    broken[at + 6 + 12 + 4] = 9;
    let mut project = open(&broken);
    assert!(project.sprite.external_files().is_empty());
    assert_eq!(project.sprite.layers().len(), 1);
    assert_eq!(project.to_bytes("ase").unwrap().primary, broken);
    project.sprite.transparent = 1;
    let error = project.to_bytes("ase").unwrap_err();
    assert!(
        matches!(&error, Error::Unsupported(message) if message.contains("0x2008")),
        "{error}"
    );

    // Set reserved bytes are refused the same way, in the chunk header or
    // in an entry, and so is a repeated ID.
    for offset in [6 + 4, 6 + 12 + 5] {
        let mut reserved = bytes.clone();
        reserved[at + offset] = 1;
        assert!(
            open(&reserved).sprite.external_files().is_empty(),
            "{offset}"
        );
    }
    let mut repeated = bytes.clone();
    let second = at + 6 + 12 + 12 + 2 + "palette.gpl".len();
    repeated[second..second + 4].copy_from_slice(&1_u32.to_le_bytes());
    assert!(open(&repeated).sprite.external_files().is_empty());
    let size = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let mut trailing = bytes.clone();
    trailing.insert(at + size, 0);
    for offset in [0, 128, at] {
        let value = u32::from_le_bytes(trailing[offset..offset + 4].try_into().unwrap());
        trailing[offset..offset + 4].copy_from_slice(&(value + 1).to_le_bytes());
    }
    let project = open(&trailing);
    assert!(project.sprite.external_files().is_empty());
    assert_eq!(project.sprite.layers().len(), 1);

    // The chunk may come before the sprite's user data, which still
    // belongs to the sprite.
    let mut sprite = files_sprite();
    sprite.user_data.text = Some("sprite note".to_owned());
    let bytes = save(&sprite);
    let found = chunks(&bytes);
    let data = found.iter().position(|&(_, kind)| kind == 0x2020).unwrap();
    assert_eq!(found[data + 1].1, 0x2008);
    let (start, middle, end) = (found[data].0, found[data + 1].0, found[data + 2].0);
    let mut swapped = bytes[..start].to_vec();
    swapped.extend_from_slice(&bytes[middle..end]);
    swapped.extend_from_slice(&bytes[start..middle]);
    swapped.extend_from_slice(&bytes[end..]);
    assert_eq!(open(&swapped).sprite, sprite);
}

#[test]
fn external_files_assign_extension_ids() {
    let mut files = ExternalFiles::default();
    assert_eq!(files.ensure_extension("smart_object").unwrap(), 1);
    assert_eq!(files.ensure_extension("smart_object").unwrap(), 1);
    files
        .insert(ExternalFile {
            id: 8,
            kind: ExternalKind::Palette,
            name: "smart_object_frame_transforms".to_owned(),
        })
        .unwrap();
    // A palette entry with the same name is not the extension.
    assert_eq!(files.extension_id("smart_object_frame_transforms"), None);
    assert_eq!(
        files
            .ensure_extension("smart_object_frame_transforms")
            .unwrap(),
        9
    );
    assert!(
        files
            .insert(ExternalFile {
                id: 9,
                kind: ExternalKind::Tileset,
                name: "x".to_owned(),
            })
            .is_err()
    );
    assert_eq!(files.entries().len(), 3);
    for code in 0..4 {
        assert_eq!(ExternalKind::from_code(code).unwrap().code(), code);
    }
    assert_eq!(ExternalKind::from_code(4), None);
}
