//! Outlines into triangles that a GPU can count with.
//!
//! An area with any outline is drawn without cutting it into triangles that fit together:
//! from one place a triangle goes to every edge of the outline. Those that turn left count
//! one more wherever they cover the picture, those that turn right one less. What remains
//! is 1 inside and 0 outside.
//!
//! From one place for a whole tile most triangles would be long, and the picture covered
//! many times over. So a tile is divided into squares, the outline is cut at their sides
//! and closed along them, and every square has its fan from its own middle. (From one of
//! its corners there would be one triangle less for every edge that ends there, and those
//! to the edges along two of its sides would be so thin that rounding decides about them.)
//!
//! What is closed along a side is closed on its other side too, the other way round, with
//! the same corners. On a sphere, where triangles are flat, the two still cancel each other
//! exactly: the picture is that of the outline, however it was divided.

use alloc::vec::Vec;
use atlas_geo::mosaic::{Corner, Cover, Mosaic, STEPS, along, border, place_and_turn, turn_at};
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

/// Marks the first corner of a strip. An edge goes from every corner to the next one, but
/// not to one with this mark.
pub const BEGINS: u32 = 0x8000;

type Edge = (Corner, Corner);

/// As it is in the GPU's memory: the steps to the right in the upper half, the steps up in
/// the lower one.
pub fn word([x, y]: Corner) -> u32 {
    u32::from(x) << 16 | u32::from(y)
}

/// From which step to which some corners are, across and up.
pub fn within(words: &[u32]) -> [[u16; 2]; 2] {
    // The steps across are in the upper half: the largest word has the most. (So there are
    // four numbers to keep, and the compiler does four words at a time: 6 ms less for all.)
    let ends = words.iter().fold([u32::MAX, 0, u32::MAX, 0], |[left, right, below, above], word| {
        let up = word & (BEGINS - 1);
        [left.min(*word), right.max(*word), below.min(up), above.max(up)]
    });
    [[ends[0] >> 16, ends[1] >> 16], [ends[2], ends[3]]].map(|ends| ends.map(|at| at as u16))
}

/// The square that an edge belongs to, as the shader finds it: where the middle of the edge
/// is. If it runs along a side, the square on its left. `shift`: a square has 2^shift
/// steps.
pub fn square_of((a, b): Edge, shift: u32) -> [i32; 2] {
    let ([ax, ay], [bx, by]) = (a.map(i32::from), b.map(i32::from));
    let last = (i32::from(STEPS) >> shift) - 1;
    // In quarters of a step, moved to the left by one of them.
    let place = |twice: i32, left: i32| ((2 * twice + left) >> (shift + 2)).clamp(0, last);
    [place(ax + bx, (ay - by).signum()), place(ay + by, (bx - ax).signum())]
}

/// Room to work in, kept from one piece to the next.
#[derive(Default)]
pub struct Fans {
    /// Edges by square, in the order in which the outline goes.
    edges: Vec<(u32, Edge)>,
    sorted: Vec<Edge>,
    /// Where those of each square begin there, and at the end their number. And where the next one goes.
    begins: Vec<u32>,
    next: Vec<u32>,
    cuts: Vec<(f64, Corner)>,
    turns: Vec<u64>,
    fan: Vec<Edge>,
    strips: Strips,
}

impl Fans {
    /// Appends the fans of piece `i`, which has an outline, as strips of corners. `shift`: a
    /// square has 2^shift steps. No edge of the outline gets longer than `longest` steps.
    /// `None` if there would be more than `most` words in all.
    pub fn outline(&mut self, mosaic: &Mosaic, i: usize, shift: u32, longest: f64, most: usize, words: &mut Vec<u32>) -> Option<()> {
        let Cover::Part { corner } = mosaic.pieces()[i].cover else { return Some(()) };
        let squares = u32::from(STEPS) >> shift;
        self.edges.clear();
        self.turns.clear();
        for chain in mosaic.chains(i) {
            for two in chain.windows(2) {
                self.cut((two[0], two[1]), shift, longest);
                if self.edges.len() > most {
                    return None;
                }
            }
            let (first, last) = (chain[0], chain[chain.len() - 1]);
            if first != last {
                self.turns.extend([(first, -1), (last, 1)].into_iter().filter_map(|(end, turn)| along(end).map(|at| turn_at(at, turn))));
            }
        }
        // Closed along the border of the tile.
        let mut sides = core::mem::take(&mut self.fan);
        sides.clear();
        self.turns.retain(|turn| place_and_turn(*turn).0 != 0);
        round(&mut self.turns, u32::from(corner) as i32, u32::from(STEPS), |from, to, _| sides.push((border(from), border(to))));
        for side in &sides {
            self.cut(*side, shift, f64::INFINITY);
        }
        self.fan = sides;

        // By square, row by row.
        let Self { edges, sorted, begins, next, .. } = self;
        begins.clear();
        begins.resize((squares * squares) as usize + 1, 0);
        for (square, _) in edges.iter() {
            begins[*square as usize + 1] += 1;
        }
        for square in 1..begins.len() {
            begins[square] += begins[square - 1];
        }
        sorted.clear();
        sorted.resize(edges.len(), ([0; 2], [0; 2]));
        next.clone_from(begins);
        for (square, edge) in edges.iter() {
            let at = &mut next[*square as usize];
            sorted[*at as usize] = *edge;
            *at += 1;
        }
        for y in 0..squares {
            // How often the area lies on the lower side of the square, going right. The whole
            // outline is closed by now: left of the tile it is not at all.
            let mut before = 0;
            for x in 0..squares {
                let square = (y * squares + x) as usize;
                let edges = self.begins[square] as usize..self.begins[square + 1] as usize;
                before = self.square([x << shift, y << shift].map(|at| at as u16), 1 << shift, edges, before, most, words)?;
            }
        }
        Some(())
    }

    /// Cuts an edge at the sides of the squares and into parts that are not too long.
    fn cut(&mut self, (from, to): Edge, shift: u32, longest: f64) {
        let mut put = |from: Corner, to: Corner| {
            let [x, y] = square_of((from, to), shift);
            self.edges.push((y as u32 * (u32::from(STEPS) >> shift) + x as u32, (from, to)));
        };
        let (a, b) = (from.map(f64::from), to.map(f64::from));
        let d = [b[0] - a[0], b[1] - a[1]];
        let long = d[0] * d[0] + d[1] * d[1] > longest * longest;
        // As most are.
        if !long && from[0] >> shift == to[0] >> shift && from[1] >> shift == to[1] >> shift {
            return put(from, to);
        }
        let at = |t: f64| [0, 1].map(|axis| (a[axis] + t * d[axis]).round() as u16);
        // In order. There is a handful, and most come so.
        let mut add = |t: f64, corner: Corner| self.cuts.insert(self.cuts.partition_point(|cut| cut.0 <= t), (t, corner));
        for axis in 0..2 {
            let (low, high) = (from[axis].min(to[axis]), from[axis].max(to[axis]));
            for line in (low >> shift) + 1..=high.saturating_sub(1) >> shift {
                let line = line << shift;
                let t = (f64::from(line) - a[axis]) / d[axis];
                let mut corner = at(t);
                corner[axis] = line;
                add(t, corner);
            }
        }
        let parts = if long { (d[0].hypot(d[1]) / longest).ceil() } else { 1.0 };
        for part in 1..parts as u32 {
            let t = f64::from(part) / parts;
            add(t, at(t));
        }
        let mut from = from;
        for to in self.cuts.drain(..).map(|cut| cut.1).chain([to]) {
            if from != to {
                put(from, to);
                from = to;
            }
        }
    }

    /// The fan of one square: its edges, and what closes them along its sides. `before`: how
    /// often the area lies on the line of its lower side, just before the square. Gives the
    /// same for the next one. `None`: more than `most` words.
    fn square(
        &mut self,
        low: Corner,
        size: u16,
        edges: core::ops::Range<usize>,
        before: i32,
        most: usize,
        words: &mut Vec<u32>,
    ) -> Option<i32> {
        let [x, y] = low;
        let whole = u32::from(size);
        // Round the square, against the clock, from its lower left corner.
        let along = |[cx, cy]: Corner| {
            let (right, up) = (u32::from(cx - x), u32::from(cy - y));
            if up == 0 {
                Some(right)
            } else if right == whole {
                Some(whole + up)
            } else if up == whole {
                Some(3 * whole - right)
            } else {
                (right == 0).then(|| 4 * whole - up)
            }
        };
        let place = |at: u32| {
            let on = (at % whole) as u16;
            match at / whole % 4 {
                0 => [x + on, y],
                1 => [x + size, y + on],
                2 => [x + size - on, y + size],
                _ => [x, y + size - on],
            }
        };
        self.fan.clear();
        self.turns.clear();
        let (mut inside, mut after) = (before, 0);
        for &(from, to) in &self.sorted[edges] {
            for (end, turn) in [(from, -1), (to, 1)] {
                match along(end) {
                    Some(0) => inside += turn,
                    Some(at) => {
                        self.turns.push(turn_at(at, turn));
                        after += if at <= whole { turn } else { 0 };
                    }
                    None => {}
                }
            }
            self.fan.push((from, to));
        }
        let (fan, mut room) = (&mut self.fan, true);
        round(&mut self.turns, inside, whole, |from, to, times| {
            let (from, to) = (place(from), place(to));
            // No outline goes as often round a place as to need more.
            room &= words.len() + fan.len() + times.unsigned_abs() as usize <= most;
            if !room {
            } else if times > 0 {
                fan.extend((0..times).map(|_| (from, to)));
            } else {
                // Less than nothing, where outlines cross. The other way round the edge
                // would have the next square on its left. One step inside it has not.
                let inner = [0, 1].map(|axis| ((from[axis] + to[axis]) / 2).clamp(low[axis] + 1, low[axis] + size - 1));
                fan.extend((times..0).flat_map(|_| [(to, inner), (inner, from)]));
            }
        });
        if !room {
            return None;
        }
        self.strips.join(&self.fan, words);
        (words.len() <= most).then_some(inside + after)
    }
}

/// Goes once round a square, against the clock from its lower left corner, and names every
/// stretch of a side that the area holds, and how often. `inside`: how often it holds the
/// border at first. `turns`: where on the way that changes, but not at the corner itself.
fn round(turns: &mut [u64], mut inside: i32, side: u32, mut held: impl FnMut(u32, u32, i32)) {
    turns.sort_unstable();
    let mut from = 0;
    let mut stretch = |from: &mut u32, to: u32, inside: i32| {
        // One for each side.
        while *from < to {
            let end = to.min((*from / side + 1) * side);
            if inside != 0 {
                held(*from, end, inside);
            }
            *from = end;
        }
    };
    for here in turns.chunk_by(|a, b| place_and_turn(*a).0 == place_and_turn(*b).0) {
        // Only where it does change: the square on the other side of this one must come to
        // the same stretches, and does not see what only touches the side here.
        let turn: i32 = here.iter().map(|turn| place_and_turn(*turn).1).sum();
        if turn != 0 {
            stretch(&mut from, place_and_turn(here[0]).0, inside);
            inside += turn;
        }
    }
    stretch(&mut from, 4 * side, inside);
}

/// Edges that follow each other already: where they begin and end, and which they are.
#[derive(Clone, Copy)]
struct Run {
    from: u32,
    to: u32,
    edges: (u32, u32),
}

/// Puts edges in rows, end to beginning.
#[derive(Default)]
struct Strips {
    runs: Vec<Run>,
    /// Where they begin, in the upper half, and which they are.
    starts: Vec<u64>,
    /// Where they end.
    ends: Vec<u64>,
    /// For the first of those that begin at the same place: how many of them are used.
    passed: Vec<u32>,
    used: Vec<bool>,
}

impl Strips {
    fn join(&mut self, edges: &[Edge], words: &mut Vec<u32>) {
        self.runs.clear();
        for (i, (from, to)) in edges.iter().enumerate() {
            let (i, from, to) = (i as u32, word(*from), word(*to));
            match self.runs.last_mut().filter(|run| run.to == from) {
                Some(run) => (run.to, run.edges.1) = (to, i + 1),
                None => self.runs.push(Run { from, to, edges: (i, i + 1) }),
            }
        }
        let put = |run: Run, words: &mut Vec<u32>| {
            words.extend(edges[run.edges.0 as usize..run.edges.1 as usize].iter().map(|edge| word(edge.1)));
        };
        if let [run] = self.runs[..] {
            words.push(run.from | BEGINS);
            return put(run, words);
        }
        self.starts.clear();
        self.starts.extend(self.runs.iter().enumerate().map(|(i, run)| u64::from(run.from) << 32 | i as u64));
        self.starts.sort_unstable();
        self.ends.clear();
        self.ends.extend(self.runs.iter().map(|run| u64::from(run.to)));
        self.ends.sort_unstable();
        self.passed.clear();
        self.passed.resize(self.runs.len(), 0);
        self.used.clear();
        self.used.resize(self.runs.len(), false);
        // First those that no other leads to, then what is left: closed ones.
        for closed in [false, true] {
            for i in 0..self.runs.len() {
                if self.used[i] || (!closed && self.ends.binary_search(&u64::from(self.runs[i].from)).is_ok()) {
                    continue;
                }
                words.push(self.runs[i].from | BEGINS);
                let mut next = i;
                loop {
                    self.used[next] = true;
                    let run = self.runs[next];
                    put(run, words);
                    let to = u64::from(run.to);
                    let first = self.starts.partition_point(|start| start >> 32 < to);
                    let there = |at: usize| self.starts.get(at).filter(|start| *start >> 32 == to).map(|start| *start as u32 as usize);
                    if there(first).is_none() {
                        break;
                    }
                    let mut at = first + self.passed[first] as usize;
                    while there(at).is_some_and(|run| self.used[run]) {
                        at += 1;
                    }
                    self.passed[first] = (at - first) as u32;
                    let Some(run) = there(at) else { break };
                    next = run;
                }
            }
        }
    }
}

/// The border of a tile that belongs to the area as a whole: one fan from its middle, with
/// the corners that its neighbours have there. `squares`: along a side.
pub fn full(squares: u32, words: &mut Vec<u32>) {
    let size = u32::from(STEPS) / squares;
    for i in 0..=4 * squares {
        words.push(word(border(i * size)) | if i == 0 { BEGINS } else { 0 });
    }
}
