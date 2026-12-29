//! The flood fill behind the paint bucket: finds the area around a point that
//! is closed off by lines, and the outline of that area.
//!
//! It works on a grid laid over part of the page, small around the point at
//! first and larger while the paint still runs out of it.

use std::collections::{HashMap, VecDeque};

use egui::{Pos2, Rect, Vec2, pos2, vec2};

/// Half the width of the gaps between lines that paint does not run through.
const GAP: f32 = 5.0;
/// In a grid of walls: a line that lies below the paint, which therefore must
/// not go under it.
const BELOW: u8 = u8::MAX;
/// Grids to try: how far they reach from the point, and the size of a cell.
const LEVELS: [(f32, f32); 4] = [(80.0, 0.5), (240.0, 1.0), (600.0, 2.0), (1500.0, 2.5)];

/// A line that stops the paint.
pub struct Barrier {
    pub line: Vec<Pos2>,
    pub width: f32,
    /// It belongs to what is being painted on, rather than lying on top.
    pub below: bool,
}

pub struct Area {
    /// False when the paint runs out: there is nothing around the point.
    pub enclosed: bool,
    grid: Grid,
    painted: Vec<bool>,
}

struct Grid {
    min: Pos2,
    cell: f32,
    n: usize,
    /// 0 is free; otherwise how many cells the paint may go under the line.
    walls: Vec<u8>,
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    let t = if len2 > 1e-9 { ((p - a).dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
    (p - (a + ab * t)).length()
}

impl Grid {
    fn new(min: Pos2, cell: f32, n: usize, barriers: &[Barrier], limit: Option<&[Pos2]>) -> Self {
        let mut grid = Self { min, cell, n, walls: vec![0; n * n] };
        if let Some(limit) = limit {
            let inside = grid.mask(limit);
            for (wall, inside) in grid.walls.iter_mut().zip(inside) {
                if !inside {
                    *wall = BELOW;
                }
            }
        }
        for barrier in barriers {
            for w in barrier.line.windows(2) {
                grid.wall(w[0], w[1], barrier.width, barrier.below);
            }
        }
        grid
    }

    fn rect(&self) -> Rect {
        Rect::from_min_size(self.min, Vec2::splat(self.n as f32 * self.cell))
    }

    fn middle(&self, x: usize, y: usize) -> Pos2 {
        self.min + vec2(x as f32 + 0.5, y as f32 + 0.5) * self.cell
    }

    fn index(&self, p: Pos2) -> Option<usize> {
        let at = (p - self.min) / self.cell;
        let n = self.n as f32;
        (at.x >= 0.0 && at.y >= 0.0 && at.x < n && at.y < n)
            .then(|| at.y as usize * self.n + at.x as usize)
    }

    fn wall(&mut self, a: Pos2, b: Pos2, width: f32, below: bool) {
        // Never so thin that paint could slip through between two cells.
        let radius = (width / 2.0).max(0.75 * self.cell);
        let window = self.rect();
        if !window.expand(radius).intersects(Rect::from_two_pos(a, b)) {
            return;
        }
        let depth = if below { BELOW } else { (radius / self.cell + 0.5).clamp(1.0, 250.0) as u8 };
        // In short pieces, so that a long slanted line does not visit every
        // cell of the box around it.
        let parts = ((b - a).length() / (16.0 * self.cell)).ceil().max(1.0) as usize;
        for k in 0..parts {
            let p = a.lerp(b, k as f32 / parts as f32);
            let q = a.lerp(b, (k + 1) as f32 / parts as f32);
            let area = Rect::from_two_pos(p, q).expand(radius);
            if !window.intersects(area) {
                continue;
            }
            let from = (area.min - self.min) / self.cell;
            let to = (area.max - self.min) / self.cell;
            let last = self.n - 1;
            for y in from.y.max(0.0) as usize..=(to.y.max(0.0) as usize).min(last) {
                for x in from.x.max(0.0) as usize..=(to.x.max(0.0) as usize).min(last) {
                    if dist_to_segment(self.middle(x, y), p, q) <= radius {
                        let wall = &mut self.walls[y * self.n + x];
                        *wall = (*wall).max(depth);
                    }
                }
            }
        }
    }

    /// The cells inside an outline.
    fn mask(&self, outline: &[Pos2]) -> Vec<bool> {
        let n = self.n;
        let mut out = vec![false; n * n];
        let mut crossings: Vec<Vec<(f32, i32)>> = vec![Vec::new(); n];
        for (i, a) in outline.iter().enumerate() {
            let b = outline[(i + 1) % outline.len()];
            if a.y == b.y {
                continue;
            }
            let (top, bottom) = (a.y.min(b.y), a.y.max(b.y));
            let first = ((top - self.min.y) / self.cell - 0.5).ceil().max(0.0) as usize;
            for y in first..n {
                let at = self.min.y + (y as f32 + 0.5) * self.cell;
                if at >= bottom {
                    break;
                }
                let x = a.x + (at - a.y) / (b.y - a.y) * (b.x - a.x);
                crossings[y].push((x, if b.y > a.y { 1 } else { -1 }));
            }
        }
        for (y, row) in crossings.iter_mut().enumerate() {
            row.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            for pair in 0..row.len().saturating_sub(1) {
                winding += row[pair].1;
                if winding != 0 {
                    let cell = |x: f32| ((x - self.min.x) / self.cell - 0.5).ceil().clamp(0.0, n as f32) as usize;
                    let (from, to) = (cell(row[pair].0), cell(row[pair + 1].0));
                    out[y * n + from..y * n + to.max(from)].fill(true);
                }
            }
        }
        out
    }

    /// The cells above, below and beside one.
    fn near(&self, i: usize) -> impl Iterator<Item = usize> + use<> {
        let n = self.n;
        let (x, y) = (i % n, i / n);
        [
            (x > 0).then(|| i - 1),
            (x + 1 < n).then(|| i + 1),
            (y > 0).then(|| i - n),
            (y + 1 < n).then(|| i + n),
        ]
        .into_iter()
        .flatten()
    }

    /// Paint from a cell. `gap` is how many cells paint keeps away from lines
    /// at first, so that it does not run through small openings. `None` when
    /// it runs out of the grid, unless `to_the_end`.
    fn flood(&self, start: usize, gap: u16, to_the_end: bool) -> Option<(Vec<bool>, bool)> {
        let n = self.n;
        let mut blocked: Vec<bool> = self.walls.iter().map(|w| *w != 0).collect();
        let mut start = start;
        if gap > 0 {
            let mut away: Vec<u16> = blocked.iter().map(|b| if *b { 0 } else { u16::MAX }).collect();
            let mut queue: VecDeque<usize> = (0..n * n).filter(|i| blocked[*i]).collect();
            while let Some(i) = queue.pop_front() {
                if away[i] >= gap {
                    continue;
                }
                for k in self.near(i) {
                    if away[k] == u16::MAX {
                        away[k] = away[i] + 1;
                        blocked[k] = true;
                        queue.push_back(k);
                    }
                }
            }
            if blocked[start] {
                // Begin at the nearest place with room instead.
                let mut seen: HashMap<usize, u16> = HashMap::from([(start, 0)]);
                let mut queue = VecDeque::from([start]);
                let mut found = None;
                while let Some(i) = queue.pop_front() {
                    if !blocked[i] {
                        found = Some(i);
                        break;
                    }
                    let steps = seen[&i];
                    if steps >= gap * 2 {
                        continue;
                    }
                    for k in self.near(i) {
                        if self.walls[k] == 0 && !seen.contains_key(&k) {
                            seen.insert(k, steps + 1);
                            queue.push_back(k);
                        }
                    }
                }
                start = found?;
            }
        }

        let mut painted = vec![false; n * n];
        painted[start] = true;
        let mut open = vec![start];
        let mut reached = vec![start];
        let mut enclosed = true;
        while let Some(i) = open.pop() {
            let (x, y) = (i % n, i / n);
            if x == 0 || y == 0 || x == n - 1 || y == n - 1 {
                if !to_the_end {
                    return None;
                }
                enclosed = false;
            }
            for k in self.near(i) {
                if !blocked[k] && !painted[k] {
                    painted[k] = true;
                    open.push(k);
                    reached.push(k);
                }
            }
        }
        // Back up to the lines, and then under them to their middle.
        let mut edge = reached.clone();
        for _ in 0..gap {
            edge = self.spread(&edge, &mut painted, |wall| wall == 0);
            reached.extend(&edge);
        }
        if enclosed {
            let mut edge = reached;
            for step in 1..BELOW {
                edge = self.spread(&edge, &mut painted, |wall| wall >= step && wall != BELOW);
                if edge.is_empty() {
                    break;
                }
            }
        }
        Some((painted, enclosed))
    }

    fn spread(&self, edge: &[usize], painted: &mut [bool], allowed: impl Fn(u8) -> bool) -> Vec<usize> {
        let mut next = Vec::new();
        for i in edge {
            for k in self.near(*i) {
                if !painted[k] && allowed(self.walls[k]) {
                    painted[k] = true;
                    next.push(k);
                }
            }
        }
        next
    }
}

/// The area around a point, or `None` when the point is on a line. `limit` is
/// the outline of what is being painted on, if that is not the page.
pub fn area_at(p: Pos2, barriers: &[Barrier], limit: Option<&[Pos2]>) -> Option<Area> {
    let mut bounds = Rect::from_pos(p);
    for at in barriers.iter().flat_map(|b| &b.line) {
        bounds.extend_with(*at);
    }
    let bounds = bounds.expand(4.0);
    for gap in [0.0, GAP] {
        for (level, (half, cell)) in LEVELS.into_iter().enumerate() {
            let n = (half * 2.0 / cell) as usize;
            let grid = Grid::new(p - Vec2::splat(half), cell, n, barriers, limit);
            let start = grid.index(p)?;
            if grid.walls[start] != 0 {
                return None;
            }
            let last = level + 1 == LEVELS.len() || grid.rect().contains_rect(bounds);
            let steps = (gap / cell).ceil() as u16;
            if let Some((painted, enclosed)) = grid.flood(start, steps, last && gap > 0.0) {
                return Some(Area { enclosed, grid, painted });
            }
            if last {
                break;
            }
        }
    }
    None
}

impl Area {
    pub fn contains(&self, p: Pos2) -> bool {
        self.grid.index(p).is_some_and(|i| self.painted[i])
    }

    /// Whether this is the inside of an outline, give or take a share of it.
    pub fn is_inside_of(&self, outline: &[Pos2], tolerance: f32) -> bool {
        let mask = self.grid.mask(outline);
        let (mut same, mut different) = (0usize, 0usize);
        for ((painted, inside), wall) in self.painted.iter().zip(mask).zip(&self.grid.walls) {
            if *wall == 0 {
                same += usize::from(*painted && inside);
                different += usize::from(*painted != inside);
            }
        }
        // All of the outline has to be on the grid to be compared.
        let window = self.grid.rect();
        outline.iter().all(|p| window.contains(*p)) && different as f32 <= same as f32 * tolerance
    }

    /// The same area on a finer grid, if it is still closed there.
    pub fn refined(self, p: Pos2, barriers: &[Barrier], limit: Option<&[Pos2]>) -> Area {
        if self.grid.cell <= 1.0 {
            return self;
        }
        let mut bounds = Rect::NOTHING;
        for i in (0..self.painted.len()).filter(|i| self.painted[*i]) {
            bounds.extend_with(self.grid.middle(i % self.grid.n, i / self.grid.n));
        }
        let size = bounds.width().max(bounds.height()) + self.grid.cell * 8.0;
        let cell = (size / 1000.0).max(0.75);
        if cell >= self.grid.cell {
            return self;
        }
        let min = bounds.center() - Vec2::splat(size / 2.0);
        let grid = Grid::new(min, cell, (size / cell).ceil() as usize, barriers, limit);
        let Some(start) = grid.index(p).filter(|i| grid.walls[*i] == 0) else { return self };
        for gap in [0.0, GAP] {
            if let Some((painted, enclosed)) = grid.flood(start, (gap / cell).ceil() as u16, false) {
                return Area { enclosed, grid, painted };
            }
        }
        self
    }

    /// The outline of the area as one line. Holes are cut in from the outside,
    /// along a line that goes there and back.
    pub fn outline(&self) -> Vec<Pos2> {
        let mut loops = self.loops();
        loops.retain(|l| enclosed_cells(l) > 12.0);
        loops.sort_by(|a, b| enclosed_cells(b).total_cmp(&enclosed_cells(a)));
        let mut loops = loops.into_iter().map(|l| simplified(&l));
        let Some(mut outline) = loops.next() else { return Vec::new() };
        for hole in loops {
            let mut best = (f32::INFINITY, 0, 0);
            for (i, a) in outline.iter().enumerate() {
                for (j, b) in hole.iter().enumerate() {
                    let d = a.distance_sq(*b);
                    if d < best.0 {
                        best = (d, i, j);
                    }
                }
            }
            let (_, i, j) = best;
            let mut cut = Vec::with_capacity(hole.len() + 2);
            cut.extend_from_slice(&hole[j..]);
            cut.extend_from_slice(&hole[..=j]);
            cut.push(outline[i]);
            outline.splice(i + 1..i + 1, cut);
        }
        outline.iter().map(|p| self.grid.min + p.to_vec2() * self.grid.cell).collect()
    }

    /// The edges of the painted cells, joined into loops, in cells. Holes turn
    /// the other way round.
    fn loops(&self) -> Vec<Vec<Pos2>> {
        type Corner = (i32, i32);
        let n = self.grid.n as i32;
        let painted = |x: i32, y: i32| {
            x >= 0 && y >= 0 && x < n && y < n && self.painted[(y * n + x) as usize]
        };
        let mut edges: HashMap<Corner, Vec<Corner>> = HashMap::new();
        let mut starts: Vec<Corner> = Vec::new();
        for i in (0..self.painted.len() as i32).filter(|i| self.painted[*i as usize]) {
            let (x, y) = (i % n, i / n);
            for (from, to, beside) in [
                ((x, y), (x + 1, y), (x, y - 1)),
                ((x + 1, y), (x + 1, y + 1), (x + 1, y)),
                ((x + 1, y + 1), (x, y + 1), (x, y + 1)),
                ((x, y + 1), (x, y), (x - 1, y)),
            ] {
                if !painted(beside.0, beside.1) {
                    edges.entry(from).or_default().push(to);
                    starts.push(from);
                }
            }
        }
        let mut loops = Vec::new();
        for first in starts {
            if !edges.contains_key(&first) {
                continue;
            }
            let mut line = Vec::new();
            let mut at = first;
            let mut heading: Option<Corner> = None;
            while let Some(ways) = edges.get_mut(&at) {
                // Where two cells touch at a corner, stay with the same cell.
                let turn = heading.and_then(|(dx, dy)| {
                    ways.iter().position(|to| (to.0 - at.0, to.1 - at.1) == (-dy, dx))
                });
                let to = ways.swap_remove(turn.unwrap_or(0));
                if ways.is_empty() {
                    edges.remove(&at);
                }
                // The middles of the edges make smoother corners.
                line.push(pos2((at.0 + to.0) as f32 / 2.0, (at.1 + to.1) as f32 / 2.0));
                heading = Some((to.0 - at.0, to.1 - at.1));
                at = to;
                if at == first {
                    break;
                }
            }
            loops.push(line);
        }
        loops
    }
}

fn enclosed_cells(line: &[Pos2]) -> f32 {
    let twice: f32 = (0..line.len())
        .map(|i| {
            let (a, b) = (line[i], line[(i + 1) % line.len()]);
            a.x * b.y - b.x * a.y
        })
        .sum();
    twice.abs() / 2.0
}

/// A closed line with the points left out that hardly matter.
fn simplified(line: &[Pos2]) -> Vec<Pos2> {
    let far = (0..line.len())
        .max_by(|a, b| line[*a].distance_sq(line[0]).total_cmp(&line[*b].distance_sq(line[0])))
        .unwrap_or(0);
    let mut second = line[far..].to_vec();
    second.push(line[0]);
    let mut out = thinned(&line[..=far]);
    let second = thinned(&second);
    out.extend_from_slice(&second[1..second.len() - 1]);
    out
}

fn thinned(line: &[Pos2]) -> Vec<Pos2> {
    let mut keep = vec![false; line.len()];
    keep[0] = true;
    keep[line.len() - 1] = true;
    let mut spans = vec![(0, line.len() - 1)];
    while let Some((a, b)) = spans.pop() {
        let mut worst = (0.6, None);
        for i in a + 1..b {
            let d = dist_to_segment(line[i], line[a], line[b]);
            if d > worst.0 {
                worst = (d, Some(i));
            }
        }
        if let Some(i) = worst.1 {
            keep[i] = true;
            spans.push((a, i));
            spans.push((i, b));
        }
    }
    line.iter().zip(keep).filter(|(_, keep)| *keep).map(|(p, _)| *p).collect()
}
