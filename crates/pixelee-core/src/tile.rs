// SPDX-License-Identifier: GPL-2.0-only

use std::sync::Arc;

pub(super) const SIDE: usize = 32;
const MAX_CHANNELS: usize = 4;
const LEVELS: u32 = 10;
const BIAS: i32 = 1 << (LEVELS - 1);

static FILL_ROWS: [[u8; SIDE * MAX_CHANNELS]; 256] = {
    let mut rows = [[0; SIDE * MAX_CHANNELS]; 256];
    let mut value = 0;
    while value < rows.len() {
        rows[value] = [value as u8; SIDE * MAX_CHANNELS];
        value += 1;
    }
    rows
};

type Link = Option<Arc<Node>>;

#[derive(Clone, Debug)]
enum Node {
    Branch([Link; 4]),
    Tile(Box<[u8]>),
}

#[derive(Clone, Debug, Default)]
pub(super) struct Tiles {
    root: Link,
    fill: u8,
}

impl Tiles {
    pub(super) fn new(fill: u8) -> Self {
        Self { root: None, fill }
    }

    pub(super) fn fill(&self) -> u8 {
        self.fill
    }

    pub(super) fn row(&self, x: i32, y: i32, channels: usize, width: usize) -> &[u8] {
        self.rows(x, y, channels, width, 1).next().unwrap()
    }

    pub(super) fn row_mut(&mut self, x: i32, y: i32, channels: usize, width: usize) -> &mut [u8] {
        self.rows_mut(x, y, channels, width, 1).next().unwrap()
    }

    pub(super) fn rows(
        &self,
        x: i32,
        y: i32,
        channels: usize,
        width: usize,
        height: usize,
    ) -> impl Iterator<Item = &[u8]> {
        let (key_x, key_y) = address(x, y);
        let x = position(x) * channels;
        let offset = position(y) * SIDE * channels + x;
        let span = width * channels;
        let tile = self.tile(key_x, key_y);
        let fill = &FILL_ROWS[usize::from(self.fill)][..span];
        (0..height).map(move |row| match tile {
            Some(tile) => {
                let start = offset + row * SIDE * channels;
                &tile[start..start + span]
            }
            None => fill,
        })
    }

    pub(super) fn rows_mut(
        &mut self,
        x: i32,
        y: i32,
        channels: usize,
        width: usize,
        height: usize,
    ) -> impl Iterator<Item = &mut [u8]> {
        let (key_x, key_y) = address(x, y);
        let x = position(x) * channels;
        self.tile_mut(key_x, key_y, channels)
            .chunks_exact_mut(SIDE * channels)
            .skip(position(y))
            .take(height)
            .map(move |row| &mut row[x..x + width * channels])
    }

    fn tile(&self, x: u32, y: u32) -> Option<&[u8]> {
        let mut node = self.root.as_deref()?;
        for level in (0..LEVELS).rev() {
            let Node::Branch(branch) = node else {
                unreachable!("tile can only appear at the end of a path");
            };
            node = branch[quadrant(x, y, level)].as_deref()?;
        }
        let Node::Tile(tile) = node else {
            unreachable!("a complete path holds a tile");
        };
        Some(tile)
    }

    fn tile_mut(&mut self, x: u32, y: u32, channels: usize) -> &mut [u8] {
        let mut link = &mut self.root;
        for level in (0..LEVELS).rev() {
            let node = link.get_or_insert_with(|| Arc::new(Node::Branch([None, None, None, None])));
            let Node::Branch(branch) = Arc::make_mut(node) else {
                unreachable!("tile can only appear at the end of a path");
            };
            link = &mut branch[quadrant(x, y, level)];
        }
        let node = link.get_or_insert_with(|| {
            Arc::new(Node::Tile(
                vec![self.fill; SIDE * SIDE * channels].into_boxed_slice(),
            ))
        });
        let Node::Tile(tile) = Arc::make_mut(node) else {
            unreachable!("a complete path holds a tile");
        };
        tile
    }

    pub(super) fn equal_tiles(&self, other: &Self) -> bool {
        debug_assert_eq!(self.fill, other.fill);
        equal_nodes(&self.root, &other.root, self.fill)
    }
}

pub(super) fn position(coordinate: i32) -> usize {
    coordinate.rem_euclid(SIDE as i32) as usize
}

fn address(x: i32, y: i32) -> (u32, u32) {
    let side = SIDE as i32;
    let key_x = (x.div_euclid(side) + BIAS) as u32;
    let key_y = (y.div_euclid(side) + BIAS) as u32;
    debug_assert!(key_x < 1 << LEVELS && key_y < 1 << LEVELS);
    (key_x, key_y)
}

fn quadrant(x: u32, y: u32, level: u32) -> usize {
    (((x >> level) & 1) | (((y >> level) & 1) << 1)) as usize
}

fn equal_nodes(left: &Link, right: &Link, fill: u8) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) if Arc::ptr_eq(left, right) => true,
        (Some(left), Some(right)) => match (left.as_ref(), right.as_ref()) {
            (Node::Tile(left), Node::Tile(right)) => left == right,
            (Node::Branch(left), Node::Branch(right)) => left
                .iter()
                .zip(right)
                .all(|(left, right)| equal_nodes(left, right, fill)),
            _ => unreachable!("nodes at the same level have the same shape"),
        },
        (Some(node), None) | (None, Some(node)) => match node.as_ref() {
            Node::Tile(bytes) => bytes.iter().all(|&byte| byte == fill),
            Node::Branch(branch) => branch.iter().all(|child| equal_nodes(child, &None, fill)),
        },
    }
}
