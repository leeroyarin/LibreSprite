// SPDX-License-Identifier: GPL-2.0-only

//! Which object is in front where two surfaces meet.

use std::cmp::Ordering;

/// What decides an object's priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PriorityInput {
    /// A manual rank, 0 or more, or `None` for Auto.
    pub rank: Option<u32>,
    /// The painted volume on frame 0 (or the whole box when nothing is painted).
    pub volume: i64,
    /// Creation order: a larger number was created later.
    pub order: i64,
}

/// Each object's priority, 0 to n − 1; a higher one wins a tie. A manual rank beats Auto and a
/// higher rank wins. Among Auto objects the smaller volume is in front, then the later created.
pub fn object_priorities(objects: &[PriorityInput]) -> Vec<i32> {
    let mut idx: Vec<usize> = (0..objects.len()).collect();
    idx.sort_by(|&a, &b| {
        let (a, b) = (&objects[a], &objects[b]);
        match (a.rank, b.rank) {
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(ra), Some(rb)) if ra != rb => ra.cmp(&rb),
            _ => b.volume.cmp(&a.volume).then(a.order.cmp(&b.order)),
        }
    });
    let mut out = vec![0; objects.len()];
    for (p, &i) in idx.iter().enumerate() {
        out[i] = p as i32;
    }
    out
}
