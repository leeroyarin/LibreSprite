// SPDX-License-Identifier: GPL-2.0-only
//! `History` behaviour: undo and redo restore exact sprite states, unchanged
//! edits record nothing, a new edit clears redo, and only the last 64 steps
//! are kept. Edits here are crops, which the model API keeps across F04.

use pixelee_core::{Depth, History, Image, Rect, Sprite};

const LIMIT: usize = 64;

struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

fn start() -> Sprite {
    let mut image = Image::blank(8, 8, Depth::Rgba, 0).unwrap();
    for i in 0..8 {
        image.set_pixel(i, i, &[i as u8 * 30, 0, 255, 255]);
    }
    Sprite::from_image(image).unwrap()
}

/// Changes the canvas size and shifts the cel, so each step renders differently.
fn edit(history: &mut History<usize>, step: usize, x: i32, width: u16) -> bool {
    let before = history.sprite.clone();
    history
        .sprite
        .crop(Rect {
            x,
            y: 0,
            w: width,
            h: 8,
        })
        .unwrap();
    history.record(before, step)
}

fn pixels(sprite: &Sprite) -> Vec<u8> {
    sprite.render(0, None, false).unwrap().to_bytes()
}

#[test]
fn a_new_history_has_nothing_to_undo_or_redo() {
    let mut history = History::<usize>::new(start());
    assert_eq!(history.undo(), None);
    assert_eq!(history.redo(), None);
    assert_eq!(history.sprite, start());
}

#[test]
fn an_unchanged_sprite_records_no_step() {
    let mut history = History::new(start());
    let before = history.sprite.clone();
    assert!(!history.record(before, 1));
    assert_eq!(history.undo(), None);
    // A crop to the same area is not a change either.
    assert!(!edit(&mut history, 2, 0, 8));
    assert_eq!(history.undo(), None);
}

#[test]
fn undo_and_redo_restore_both_states_and_return_the_region() {
    let mut history = History::new(start());
    assert!(edit(&mut history, 7, 2, 5));
    let after = history.sprite.clone();
    assert_ne!(pixels(&after), pixels(&start()));
    assert_eq!(history.undo(), Some(&7));
    assert_eq!(history.sprite, start());
    assert_eq!(pixels(&history.sprite), pixels(&start()));
    assert_eq!(history.undo(), None);
    assert_eq!(history.redo(), Some(&7));
    assert_eq!(history.sprite, after);
    assert_eq!(history.redo(), None);
}

#[test]
fn a_new_edit_clears_redo() {
    let mut history = History::new(start());
    edit(&mut history, 1, 1, 7);
    edit(&mut history, 2, 1, 6);
    assert_eq!(history.undo(), Some(&2));
    assert!(edit(&mut history, 3, 0, 4));
    assert_eq!(history.redo(), None);
    assert_eq!(history.undo(), Some(&3));
    assert_eq!(history.undo(), Some(&1));
    assert_eq!(history.sprite, start());
}

#[test]
fn only_the_most_recent_steps_are_kept() {
    let mut history = History::new(start());
    let mut states = vec![history.sprite.clone()];
    for step in 0..LIMIT + 6 {
        assert!(edit(&mut history, step, 0, 9 + step as u16));
        states.push(history.sprite.clone());
    }
    for step in (6..LIMIT + 6).rev() {
        assert_eq!(history.undo(), Some(&step));
        assert_eq!(history.sprite, states[step]);
    }
    assert_eq!(history.undo(), None, "the six oldest steps were dropped");
    for step in 6..LIMIT + 6 {
        assert_eq!(history.redo(), Some(&step));
    }
    assert_eq!(history.sprite, states[LIMIT + 6]);
}

#[test]
fn random_edit_undo_and_redo_sequences_match_a_state_model() {
    let mut random = Random(0x4157_0001);
    for _ in 0..40 {
        let mut history = History::new(start());
        // The model: past states, the current state, and states to redo.
        let mut past: Vec<(Sprite, usize)> = Vec::new();
        let mut future: Vec<(Sprite, usize)> = Vec::new();
        let mut current = history.sprite.clone();
        for step in 0..150 {
            match random.below(4) {
                0 => {
                    let expected = past.pop().map(|(sprite, region)| {
                        future.push((std::mem::replace(&mut current, sprite), region));
                        region
                    });
                    assert_eq!(history.undo().copied(), expected);
                }
                1 => {
                    let expected = future.pop().map(|(sprite, region)| {
                        past.push((std::mem::replace(&mut current, sprite), region));
                        region
                    });
                    assert_eq!(history.redo().copied(), expected);
                }
                _ => {
                    let x = random.below(3) as i32 - 1;
                    let width = 6 + random.below(4) as u16;
                    let before = current.clone();
                    let changed = edit(&mut history, step, x, width);
                    assert_eq!(changed, history.sprite != before);
                    if changed {
                        if past.len() == LIMIT {
                            past.remove(0);
                        }
                        past.push((before, step));
                        future.clear();
                        current = history.sprite.clone();
                    }
                }
            }
            assert_eq!(history.sprite, current, "step {step}");
        }
        while let Some((sprite, region)) = past.pop() {
            assert_eq!(history.undo(), Some(&region));
            assert_eq!(history.sprite, sprite);
        }
        assert_eq!(history.undo(), None);
    }
}
