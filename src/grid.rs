//! The cells of a grid: where they are, what they are called, and where
//! things in them go when the grid changes.

use std::collections::BTreeMap;

use egui::{Color32, Pos2, Rect, Vec2, pos2, vec2};

pub const MOST_CELLS: u16 = 50;

/// Column and row, from 0.
pub type Cell = (u16, u16);

/// What a grid has besides what every element has.
#[derive(Clone, PartialEq, Debug)]
pub struct Grid {
    pub cols: u16,
    pub rows: u16,
    /// Whether the cells show their names.
    pub names: bool,
    /// The cells with a colour of their own. Those of cells that are gone stay
    /// here, for when the grid gets them back.
    pub cells: BTreeMap<Cell, Color32>,
}

impl Default for Grid {
    fn default() -> Self {
        Self { cols: 6, rows: 6, names: false, cells: BTreeMap::new() }
    }
}

/// The name of a cell, such as C4: letters across and numbers down.
pub fn cell_name((col, row): Cell) -> String {
    let mut letters = Vec::new();
    let mut n = col as u32 + 1;
    while n > 0 {
        letters.insert(0, (b'A' + ((n - 1) % 26) as u8) as char);
        n = (n - 1) / 26;
    }
    format!("{}{}", letters.into_iter().collect::<String>(), row + 1)
}

impl Grid {
    pub fn cell_size(&self, area: Rect) -> Vec2 {
        vec2(area.width() / self.cols.max(1) as f32, area.height() / self.rows.max(1) as f32)
    }

    pub fn cell_rect(&self, area: Rect, (col, row): Cell) -> Rect {
        let size = self.cell_size(area);
        Rect::from_min_size(area.min + vec2(col as f32 * size.x, row as f32 * size.y), size)
    }

    pub fn cell_at(&self, area: Rect, p: Pos2) -> Option<Cell> {
        if !area.contains(p) {
            return None;
        }
        let size = self.cell_size(area).max(Vec2::splat(0.001));
        let at = (p - area.min) / size;
        Some(((at.x as u16).min(self.cols.max(1) - 1), (at.y as u16).min(self.rows.max(1) - 1)))
    }

    /// The cells on the way from `a` to `b`, in order.
    pub fn cells_between(&self, area: Rect, a: Pos2, b: Pos2) -> Vec<Cell> {
        let step = (self.cell_size(area).min_elem() / 4.0).max(0.5);
        let steps = ((b - a).length() / step).ceil().clamp(1.0, 4000.0) as u32;
        let mut out: Vec<Cell> =
            (0..=steps).filter_map(|i| self.cell_at(area, a.lerp(b, i as f32 / steps as f32))).collect();
        out.dedup();
        out
    }

    /// The colours of the cells that are there now.
    pub fn colors(&self) -> impl Iterator<Item = (Cell, Color32)> {
        let there = |((col, row), _): &(&Cell, &Color32)| *col < self.cols && *row < self.rows;
        self.cells.iter().filter(there).map(|(cell, color)| (*cell, *color))
    }
}

/// Scaling, and then moving.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Change {
    pub scale: Vec2,
    pub shift: Vec2,
}

impl Change {
    /// Scale around `from`, which ends up at `to`.
    pub fn around(from: Pos2, to: Pos2, scale: Vec2) -> Self {
        Self { scale, shift: to.to_vec2() - from.to_vec2() * scale }
    }

    pub fn at(self, p: Pos2) -> Pos2 {
        (p.to_vec2() * self.scale + self.shift).to_pos2()
    }
}

/// What happens to a thing at `r` when its grid changes. Things that fit in a
/// cell stay in it and keep their proportions; larger ones stretch along.
pub fn carry((old, from): (&Grid, Rect), (new, to): (&Grid, Rect), r: Rect) -> Change {
    let size = old.cell_size(from);
    let fits = r.width() <= size.x * 1.01 && r.height() <= size.y * 1.01;
    if let Some((col, row)) = old.cell_at(from, r.center()).filter(|_| fits) {
        let a = old.cell_rect(from, (col, row));
        let b = new.cell_rect(to, (col.min(new.cols.max(1) - 1), row.min(new.rows.max(1) - 1)));
        // By the shorter side, so that going back to how it was undoes it.
        let scale = b.size().min_elem() / a.size().min_elem().max(0.01);
        let scale = scale.min(b.width() / r.width().max(0.01)).min(b.height() / r.height().max(0.01));
        return Change::around(a.center(), b.center(), Vec2::splat(scale));
    }
    Change::around(from.min, to.min, to.size() / from.size().max(Vec2::splat(0.01)))
}

/// Where the lines between the cells are, across and down.
pub fn dividers(grid: &Grid, area: Rect) -> Vec<[Pos2; 2]> {
    let size = grid.cell_size(area);
    let down = (1..grid.cols).map(|i| area.left() + i as f32 * size.x);
    let across = (1..grid.rows).map(|i| area.top() + i as f32 * size.y);
    down.map(|x| [pos2(x, area.top()), pos2(x, area.bottom())])
        .chain(across.map(|y| [pos2(area.left(), y), pos2(area.right(), y)]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(cols: u16, rows: u16) -> Grid {
        Grid { cols, rows, ..Grid::default() }
    }

    fn area(w: f32, h: f32) -> Rect {
        Rect::from_min_size(pos2(10.0, 20.0), vec2(w, h))
    }

    #[test]
    fn names() {
        for (cell, name) in [((0, 0), "A1"), ((2, 3), "C4"), ((25, 0), "Z1"), ((26, 9), "AA10")] {
            assert_eq!(cell_name(cell), name);
        }
    }

    #[test]
    fn finds_cells() {
        let (g, a) = (grid(4, 2), area(400.0, 200.0));
        assert_eq!(g.cell_at(a, pos2(10.0, 20.0)), Some((0, 0)));
        assert_eq!(g.cell_at(a, pos2(250.0, 150.0)), Some((2, 1)));
        // The far edge belongs to the last cell.
        assert_eq!(g.cell_at(a, pos2(410.0, 220.0)), Some((3, 1)));
        assert_eq!(g.cell_at(a, pos2(411.0, 20.0)), None);
        assert_eq!(g.cell_rect(a, (2, 1)), Rect::from_min_size(pos2(210.0, 120.0), vec2(100.0, 100.0)));
    }

    #[test]
    fn fast_strokes_skip_no_cell() {
        let (g, a) = (grid(4, 2), area(400.0, 200.0));
        let row = g.cells_between(a, pos2(-50.0, 60.0), pos2(500.0, 60.0));
        assert_eq!(row, [(0, 0), (1, 0), (2, 0), (3, 0)]);
        assert_eq!(g.cells_between(a, pos2(20.0, 30.0), pos2(20.0, 30.0)), [(0, 0)]);
    }

    #[test]
    fn things_stay_in_their_cell() {
        let (old, new) = (grid(4, 2), grid(8, 2));
        let token = Rect::from_center_size(pos2(260.0, 170.0), vec2(80.0, 80.0));
        // Twice as wide: still round, still in the middle of C2.
        let wide = carry((&old, area(400.0, 200.0)), (&old, area(800.0, 200.0)), token);
        assert_eq!((wide.at(token.center()), wide.scale), (pos2(510.0, 170.0), vec2(1.0, 1.0)));
        // More cells: smaller, and back again.
        let more = carry((&old, area(400.0, 200.0)), (&new, area(400.0, 200.0)), token);
        assert_eq!((more.at(token.center()), more.scale), (pos2(135.0, 170.0), vec2(0.5, 0.5)));
        let small = Rect::from_center_size(more.at(token.center()), token.size() * more.scale);
        let back = carry((&new, area(400.0, 200.0)), (&old, area(400.0, 200.0)), small);
        assert_eq!((back.at(small.center()), back.scale), (token.center(), vec2(2.0, 2.0)));
        // From a cell that goes away to the last one there is.
        let last = carry((&old, area(400.0, 200.0)), (&grid(2, 1), area(400.0, 200.0)), token);
        assert_eq!(last.at(token.center()), pos2(310.0, 120.0));
        // Over several cells: along with the grid.
        let river = Rect::from_min_max(pos2(10.0, 20.0), pos2(410.0, 120.0));
        let long = carry((&old, area(400.0, 200.0)), (&old, area(800.0, 200.0)), river);
        assert_eq!((long.at(river.max), long.scale), (pos2(810.0, 120.0), vec2(2.0, 1.0)));
    }
}
