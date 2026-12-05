// SPDX-License-Identifier: GPL-2.0-only

//! Byte layouts follow LibreSprite's `save_pic_file` and `load_msk_file`.

use pixelee_codecs::msk::{decode_msk, encode_msk};
use pixelee_core::{Mask, Rect};

#[test]
fn masks_save_as_one_bit_pic_files() {
    // Rows ".#.", "##." and "..#" at (2, 1); the bitmap is 3 by 3.
    let mask = Mask::from_spans(&[(3, 1, 3), (2, 2, 3), (4, 3, 4)]);
    let bytes = encode_msk(&mask).unwrap();
    // 64 header bytes, then a block of 4 + 2 + 3 rows of one byte.
    assert_eq!(bytes.len(), 73);
    assert_eq!(&bytes[0..4], &73u32.to_le_bytes());
    assert_eq!(&bytes[4..6], &[0x00, 0x95]);
    assert_eq!(&bytes[6..14], &[3, 0, 3, 0, 2, 0, 1, 0]);
    assert_eq!(
        &bytes[14..19],
        &[0, 0, 0, 0, 1],
        "user ID and bits per pixel"
    );
    assert!(bytes[19..64].iter().all(|&byte| byte == 0));
    assert_eq!(&bytes[64..70], &[9, 0, 0, 0, 2, 0]);
    assert_eq!(&bytes[70..], &[0b0100_0000, 0b1100_0000, 0b0010_0000]);
    assert_eq!(decode_msk(&bytes).unwrap(), mask);
}

#[test]
fn wide_masks_round_trip() {
    let mask = Mask::from_rect(Rect {
        x: 5,
        y: 7,
        w: 19,
        h: 4,
    })
    .subtract(&Mask::from_rect(Rect {
        x: 9,
        y: 8,
        w: 9,
        h: 2,
    }));
    assert_eq!(decode_msk(&encode_msk(&mask).unwrap()).unwrap(), mask);
}

#[test]
fn old_animator_masks_cover_320_by_200() {
    let mut bytes = vec![0u8; 8000];
    bytes[0] = 0b1000_0001;
    bytes[40] = 0b0100_0000; // Row 1 starts at byte 40.
    bytes[7999] = 1;
    let mask = decode_msk(&bytes).unwrap();
    assert_eq!(
        mask.spans(),
        [(0, 0, 0), (7, 0, 7), (1, 1, 1), (319, 199, 319)]
    );
}

#[test]
fn other_files_are_rejected() {
    assert!(encode_msk(&Mask::default()).is_err(), "nothing selected");
    assert!(decode_msk(&[]).is_err());
    assert!(decode_msk(&[1, 2, 3, 4, 5, 6, 7]).is_err());
    // An eight-bit PIC file holds an image, not a mask.
    let mut eight = encode_msk(&Mask::from_rect(Rect {
        x: 0,
        y: 0,
        w: 1,
        h: 1,
    }))
    .unwrap();
    eight[18] = 8;
    assert!(decode_msk(&eight).is_err());
    // A block that runs past the end is damaged.
    let mut damaged = encode_msk(&Mask::from_rect(Rect {
        x: 0,
        y: 0,
        w: 2,
        h: 2,
    }))
    .unwrap();
    damaged[64] = 200;
    assert!(decode_msk(&damaged).is_err());
}
