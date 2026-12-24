//! What follows each other from cell to cell and over the edges of faces: outlines, and lines.

use crate::whole::{Point, in_space};
use std::cmp::Ordering;

/// A part of an outline or of a line that is straight, and in one cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// The number of the cell among all tiles of its level (`Tile::number`), and the face on which it is.
    pub cell: u64,
    pub face: u8,
    /// Whether the way goes back along the segment of which this is a part. An outline never does.
    pub is_back: bool,
    /// Which segment that is: the first one, if several lie on each other.
    pub key: u32,
    pub from: Point,
    pub to: Point,
}

/// Makes the way back out of the steps of a way.
pub fn turn_back(steps: &mut [Step]) {
    steps.reverse();
    steps.iter_mut().for_each(|step| *step = Step { from: step.to, to: step.from, is_back: !step.is_back, ..*step });
}

/// Steps of which each begins where the one before it ends.
pub struct Way {
    steps: Vec<Step>,
    /// It goes round, and has no beginning.
    is_ring: bool,
}

impl Way {
    pub fn of(mut steps: Vec<Step>, is_ring: bool) -> Self {
        if is_ring {
            // It begins where it comes to another tile, of the coarsest level on which it does so at all: that
            // is another tile on every finer level, too.
            let before = |i: usize| steps[(i + steps.len() - 1) % steps.len()].cell;
            let first = (0..steps.len()).max_by_key(|i| steps[*i].cell ^ before(*i));
            steps.rotate_left(first.unwrap_or(0));
        }
        Self { steps, is_ring }
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub fn is_ring(&self) -> bool {
        self.is_ring
    }

    /// Its parts in the tiles that are so many levels above the cells, one after the other.
    pub fn parts(&self, above: u8) -> impl Iterator<Item = &[Step]> {
        self.steps.chunk_by(move |a, b| (a.cell ^ b.cell) >> (2 * above) == 0)
    }

    /// The first segment of which something is in one of these parts, and the places of the part in a row.
    ///
    /// The row goes the way of that segment, and if all of a ring is in the part it begins with it. So it is
    /// the same for everybody who has what is in the tile, wherever the way comes from.
    pub fn row(&self, part: &[Step]) -> (u32, Vec<Point>) {
        let mut steps = part.to_vec();
        let least = part.iter().min_by_key(|step| step.key).expect("a part of a way");
        if least.is_back {
            turn_back(&mut steps);
        }
        if self.is_ring && part.len() == self.steps.len() {
            // (Borders of cells may cut the segment. It is met first where it begins.)
            let goes_on = |i: usize| steps[(i + steps.len() - 1) % steps.len()].key == least.key;
            let there = (0..steps.len()).filter(|i| steps[*i].key == least.key);
            let first = there.min_by_key(|i| (goes_on(*i), steps[*i].from));
            steps.rotate_left(first.unwrap_or(0));
        }
        (least.key, steps[..1].iter().map(|step| step.from).chain(steps.iter().map(|step| step.to)).collect())
    }
}

type Space = [i64; 3];

fn dot(a: Space, b: Space) -> i128 {
    a.iter().zip(&b).map(|(a, b)| i128::from(*a) * i128::from(*b)).sum()
}

/// Above 0 if whoever looks at the globe from outside, where `out` points to, goes against the clock from
/// `a` to `b` on the shorter way, below 0 if with it.
fn turn(out: Space, [ax, ay, az]: Space, [bx, by, bz]: Space) -> i128 {
    dot(out, [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx])
}

/// Which of two directions comes first, against the clock from a third one. That one itself comes last.
fn against_the_clock(out: Space, from: Space, a: Space, b: Space) -> Ordering {
    // Less than half round, half, more, and all of it.
    let quarter = |to: Space| match turn(out, from, to).signum() {
        1 => 0,
        -1 => 2,
        // On one line, as it is seen from outside: does it go back?
        _ if dot(from, to) * dot(out, out) < dot(from, out) * dot(to, out) => 1,
        _ => 3,
    };
    quarter(a).cmp(&quarter(b)).then_with(|| 0.cmp(&turn(out, a, b)))
}

/// Joins outlines, end to beginning. Where several begin, each goes on with the one that has the same
/// part of what is outside on its right: the first one against the clock from where it comes from. One
/// that comes to where nobody knows how it goes on ends there, and is no ring.
pub fn joined(steps: &[Step]) -> Vec<Way> {
    let next = next_ones(steps);
    let mut is_next = vec![false; steps.len()];
    next.iter().flatten().for_each(|i| is_next[*i as usize] = true);
    // Those that go on from nowhere, and then what goes round.
    let mut is_used = vec![false; steps.len()];
    let (mut ways, mut way) = (Vec::new(), Vec::new());
    for first in (0..steps.len()).filter(|i| !is_next[*i]).chain(0..steps.len()) {
        way.clear();
        let mut at = Some(first);
        while let Some(i) = at.filter(|i| !is_used[*i]) {
            is_used[i] = true;
            way.push(i);
            at = next[i].map(|i| i as usize);
        }
        if !way.is_empty() {
            ways.push(Way::of(way.iter().map(|i| steps[*i]).collect(), at == Some(first)));
        }
    }
    ways
}

/// For each step the one with which it goes on, if there is one.
fn next_ones(steps: &[Step]) -> Vec<Option<u32>> {
    let place = |step: &Step, at: Point| in_space(step.face, at).map(i64::from);
    // Where they begin and where they end, in the order of these places.
    let at = |end: fn(&Step) -> Point| {
        let mut all: Vec<([i32; 3], u32)> = steps.iter().zip(0..).map(|(step, i)| (in_space(step.face, end(step)), i)).collect();
        all.sort_unstable();
        all
    };
    let (begins, ends) = (at(|step| step.from), at(|step| step.to));
    let mut begins = begins.chunk_by(|a, b| a.0 == b.0).peekable();
    let mut next: Vec<Option<u32>> = vec![None; steps.len()];
    for ends in ends.chunk_by(|a, b| a.0 == b.0) {
        while begins.next_if(|begins| begins[0].0 < ends[0].0).is_some() {}
        let Some(begins) = begins.next_if(|begins| begins[0].0 == ends[0].0) else { continue };
        let at = ends[0].0.map(i64::from);
        let seen = |[x, y, z]: Space| [x - at[0], y - at[1], z - at[2]];
        for (_, end) in ends {
            let before = &steps[*end as usize];
            let from = seen(place(before, before.from));
            let to = |begin: &([i32; 3], u32)| {
                let after = &steps[begin.1 as usize];
                seen(place(after, after.to))
            };
            next[*end as usize] = begins.iter().min_by(|a, b| against_the_clock(at, from, to(a), to(b))).map(|begin| begin.1);
        }
    }
    next
}
