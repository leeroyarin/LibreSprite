// SPDX-License-Identifier: GPL-2.0-only

//! The 4 × 2 studio grid: Top/Bottom, Front/Back and Right/Left columns, then Preview over
//! Fields. Columns keep pixel widths, so a window resize only changes the Preview column.

use pixelee_model3d::Face;

/// Width of a splitter gap, before the GUI scale.
pub const GAP: i32 = 6;
/// Smallest column width and row height, before the GUI scale.
pub const MIN_EXTENT: i32 = 80;
/// Panes: the six faces in face order, then Preview and Fields.
pub const PANE_COUNT: usize = 8;
pub const PREVIEW_PANE: usize = 6;
pub const FIELDS_PANE: usize = 7;

/// An integer rectangle in UI pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Bounds {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(self, (x, y): (i32, i32)) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// A draggable border.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Splitter {
    /// The border before column 1, 2 or 3.
    Column(usize),
    /// The border between the two rows of column 0 to 3; 3 is Preview/Fields.
    Row(usize),
}

impl Splitter {
    /// The aseprite2 splitter ID: 1 to 3 for columns, 10 to 13 for rows.
    pub fn id(self) -> i32 {
        match self {
            Self::Column(c) => c as i32,
            Self::Row(c) => 10 + c as i32,
        }
    }

    pub fn from_id(id: i32) -> Option<Self> {
        match id {
            1..=3 => Some(Self::Column(id as usize)),
            10..=13 => Some(Self::Row(id as usize - 10)),
            _ => None,
        }
    }

    /// Whether it moves left and right, with a west-east resize cursor.
    pub fn is_column(self) -> bool {
        matches!(self, Self::Column(_))
    }
}

/// The pane of a face.
pub fn face_pane(face: Face) -> usize {
    face.index()
}

/// The column of a pane: face pairs share one, Preview and Fields are column 3.
pub fn pane_column(pane: usize) -> usize {
    if pane < 6 { pane / 2 } else { 3 }
}

/// Like the reference `std::clamp`: the lower bound wins when the bounds cross.
fn clamp(value: i32, lo: i32, hi: i32) -> i32 {
    if value < lo {
        lo
    } else if hi < value {
        hi
    } else {
        value
    }
}

/// Where everything is for one content rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub content: Bounds,
    pub scale: i32,
    pub floating: bool,
    pub linked: [bool; 3],
    pub col_x: [i32; 4],
    pub col_w: [i32; 4],
    pub top_h: [i32; 4],
    pub bottom_y: [i32; 4],
    pub bottom_h: [i32; 4],
}

impl Geometry {
    fn gap(&self) -> i32 {
        GAP * self.scale
    }

    fn columns(&self) -> usize {
        if self.floating { 3 } else { 4 }
    }

    fn total_h(&self) -> i32 {
        (self.content.h - self.gap()).max(16)
    }

    /// The bounds of a pane, or `None` while it is hidden: the lower face of a linked
    /// column, and Preview and Fields while they float.
    pub fn pane(&self, pane: usize) -> Option<Bounds> {
        let c = pane_column(pane);
        let top = pane.is_multiple_of(2);
        if c == 3 && self.floating {
            return None;
        }
        if c < 3 && self.linked[c] {
            return top.then(|| {
                Bounds::new(
                    self.col_x[c],
                    self.content.y,
                    self.col_w[c],
                    self.total_h() + self.gap(),
                )
            });
        }
        Some(if top {
            Bounds::new(self.col_x[c], self.content.y, self.col_w[c], self.top_h[c])
        } else {
            Bounds::new(
                self.col_x[c],
                self.bottom_y[c],
                self.col_w[c],
                self.bottom_h[c],
            )
        })
    }

    /// The painted bars, which are also the hit areas.
    pub fn splitters(&self) -> Vec<(Splitter, Bounds)> {
        let gap = self.gap();
        let mut bars = Vec::new();
        for c in 1..self.columns() {
            bars.push((
                Splitter::Column(c),
                Bounds::new(self.col_x[c] - gap, self.content.y, gap, self.content.h),
            ));
        }
        for c in 0..self.columns() {
            if c < 3 && self.linked[c] {
                continue;
            }
            bars.push((
                Splitter::Row(c),
                Bounds::new(self.col_x[c], self.bottom_y[c] - gap, self.col_w[c], gap),
            ));
        }
        bars
    }

    /// The splitter whose gap holds `pos`. Pane edges next to a gap do not count.
    pub fn splitter_at(&self, pos: (i32, i32)) -> Option<Splitter> {
        if !self.content.contains(pos) {
            return None;
        }
        self.splitters()
            .into_iter()
            .find(|(_, bar)| bar.contains(pos))
            .map(|(splitter, _)| splitter)
    }
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    splitter: Splitter,
    start: (i32, i32),
    col_w: [i32; 4],
    row_h: i32,
}

/// Column widths, row heights, pop-out and splitter drags of the studio grid.
#[derive(Clone, Debug, Default)]
pub struct StudioLayout {
    /// Docked widths, which drags while floating leave alone.
    col_w: [i32; 3],
    row_h: [i32; 4],
    init: bool,
    float_w: [i32; 3],
    float_init: bool,
    floating: bool,
    linked: [bool; 3],
    drag: Option<Drag>,
    hover: Option<Splitter>,
}

impl StudioLayout {
    /// Lays out `content` at GUI `scale`. The first call splits it into quarters and halves.
    pub fn geometry(&mut self, content: Bounds, scale: i32) -> Geometry {
        let s = scale.max(1);
        let gap = GAP * s;
        let total_h = (content.h - gap).max(16);
        let min_row = (MIN_EXTENT * s).min(total_h / 2);
        let columns = if self.floating { 3 } else { 4 };
        let total_w = (content.w - (columns - 1) * gap).max(16);
        let min_col = (MIN_EXTENT * s).min(total_w / columns);
        if !self.init {
            self.col_w = [total_w / columns; 3];
            self.row_h = [total_h / 2; 4];
            self.init = true;
        }
        let mut g = Geometry {
            content,
            scale: s,
            floating: self.floating,
            linked: self.linked,
            col_x: [0; 4],
            col_w: [0; 4],
            top_h: [0; 4],
            bottom_y: [0; 4],
            bottom_h: [0; 4],
        };
        let avail = total_w - min_col;
        if self.floating {
            if !self.float_init {
                let sum: i32 = self.col_w.iter().sum();
                if sum > 0 {
                    let share =
                        |w: i32| (i64::from(w) * i64::from(total_w) / i64::from(sum)) as i32;
                    self.float_w[0] = share(self.col_w[0]);
                    self.float_w[1] = share(self.col_w[1]);
                } else {
                    self.float_w[0] = total_w / 3;
                    self.float_w[1] = total_w / 3;
                }
                self.float_w[2] = total_w - self.float_w[0] - self.float_w[1];
                self.float_init = true;
            }
            g.col_w[0] = clamp(self.float_w[0], min_col, avail - 2 * min_col);
            g.col_w[1] = clamp(self.float_w[1], min_col, avail - g.col_w[0] - min_col);
            g.col_w[2] = (total_w - g.col_w[0] - g.col_w[1]).max(min_col);
        } else {
            g.col_w[0] = clamp(self.col_w[0], min_col, avail - 2 * min_col);
            g.col_w[1] = clamp(self.col_w[1], min_col, avail - g.col_w[0] - min_col);
            g.col_w[2] = clamp(self.col_w[2], min_col, avail - g.col_w[0] - g.col_w[1]);
            g.col_w[3] = (total_w - g.col_w[0] - g.col_w[1] - g.col_w[2]).max(min_col);
        }
        g.col_x[0] = content.x;
        for c in 1..columns as usize {
            g.col_x[c] = g.col_x[c - 1] + g.col_w[c - 1] + gap;
        }
        for c in 0..columns as usize {
            g.top_h[c] = clamp(self.row_h[c], min_row, (total_h - min_row).max(min_row));
            g.bottom_h[c] = (total_h - g.top_h[c]).max(min_row);
            g.bottom_y[c] = content.y + g.top_h[c] + gap;
        }
        g
    }

    pub fn floating(&self) -> bool {
        self.floating
    }

    /// Floats Preview and Fields: the three surface columns share the freed width in
    /// proportion to their docked widths.
    pub fn pop_out(&mut self) {
        if self.floating {
            return;
        }
        self.floating = true;
        self.float_init = false;
        self.drag = None;
        self.hover = None;
    }

    /// Docks Preview and Fields again with the widths from before the pop-out.
    pub fn dock(&mut self) {
        if !self.floating {
            return;
        }
        self.floating = false;
        self.drag = None;
        self.hover = None;
    }

    pub fn linked(&self) -> [bool; 3] {
        self.linked
    }

    /// Links column 0 to 2: its upper face takes the whole column.
    pub fn set_linked(&mut self, column: usize, linked: bool) {
        if let Some(slot) = self.linked.get_mut(column) {
            *slot = linked;
        }
    }

    pub fn dragging(&self) -> Option<Splitter> {
        self.drag.map(|drag| drag.splitter)
    }

    pub fn hover(&self) -> Option<Splitter> {
        self.hover
    }

    /// Tracks the splitter under the mouse. Returns whether it changed.
    pub fn hover_at(&mut self, pos: (i32, i32), content: Bounds, scale: i32) -> bool {
        let hit = self.geometry(content, scale).splitter_at(pos);
        let changed = hit != self.hover;
        self.hover = hit;
        changed
    }

    /// Starts a drag on a left press in a gap, unless a panel is busy. Returns whether it did.
    pub fn press(
        &mut self,
        pos: (i32, i32),
        content: Bounds,
        scale: i32,
        left: bool,
        busy: bool,
    ) -> bool {
        let g = self.geometry(content, scale);
        let Some(splitter) = g.splitter_at(pos) else {
            return false;
        };
        if !left || busy {
            return false;
        }
        let row_col = match splitter {
            Splitter::Row(c) => c,
            Splitter::Column(_) => 0,
        };
        self.drag = Some(Drag {
            splitter,
            start: pos,
            col_w: g.col_w,
            row_h: g.top_h[row_col],
        });
        true
    }

    /// Moves the dragged splitter. A lost capture or a busy panel cancels the drag. Returns
    /// whether a drag handled the move.
    pub fn drag_to(
        &mut self,
        pos: (i32, i32),
        content: Bounds,
        scale: i32,
        captured: bool,
        busy: bool,
    ) -> bool {
        let Some(drag) = self.drag else {
            return false;
        };
        if !captured || busy {
            self.drag = None;
            self.hover = None;
            return true;
        }
        let s = scale.max(1);
        let gap = GAP * s;
        let columns: i32 = if self.floating { 3 } else { 4 };
        let total_w = (content.w - (columns - 1) * gap).max(16);
        let total_h = (content.h - gap).max(16);
        let min_col = (MIN_EXTENT * s).min(total_w / columns);
        let min_row = (MIN_EXTENT * s).min(total_h / 2);
        match drag.splitter {
            Splitter::Column(right) if (right as i32) < columns => {
                let left = right - 1;
                let delta = pos.0 - drag.start.0;
                let pair = drag.col_w[left] + drag.col_w[right];
                let hi = (pair - min_col).max(min_col);
                let new_left = clamp(drag.col_w[left] + delta, min_col, hi);
                if self.floating {
                    self.float_w[left] = new_left;
                    self.float_w[right] = pair - new_left;
                } else {
                    self.col_w[left] = new_left;
                    if right < 3 {
                        self.col_w[right] = pair - new_left;
                    }
                }
            }
            splitter => {
                let column = match splitter {
                    Splitter::Row(c) => c,
                    Splitter::Column(_) => 0,
                };
                let delta = pos.1 - drag.start.1;
                let hi = (total_h - min_row).max(min_row);
                self.row_h[column] = clamp(drag.row_h + delta, min_row, hi);
            }
        }
        true
    }

    /// Ends a drag. Returns whether one ended, after which the panels recentre.
    pub fn release(&mut self) -> bool {
        self.drag.take().is_some()
    }

    /// The mouse left the studio: any drag and hover end.
    pub fn leave(&mut self) {
        self.drag = None;
        self.hover = None;
    }
}
