//! An outline in triangles, decided in whole numbers.
//!
//! What is looked for are ears: three corners that follow each other, with nothing in the triangle
//! between them. One is cut off, then the next, until three corners are left (G. H. Meisters,
//! "Polygons have ears", 1975). A hole is first joined to the way round it by a bridge: a cut from
//! one of its corners to a corner that this one sees, and back.
//!
//! Corners are whole steps, so every question about them has an exact answer, and there always is
//! an ear if the outline is as [`crate::Solid`] wants it. Any other one ends with an error, or with
//! triangles that are not what was meant.
//!
//! Whatever the outline is, it takes no longer than some times the square of its corners. That is
//! why no corner is asked twice whether it is in the way of the same ear, and why a hole looks for
//! its bridge in one direction only.

use crate::Why;

/// Corners that are too far apart for the products of their differences do not exist: these are
/// differences of numbers of 17 bits at most.
type Place = [i32; 2];

/// Twice the area of the triangle `a`, `b`, `c`: above 0 if it goes against the clock.
pub fn side(a: Place, b: Place, c: Place) -> i64 {
    let of = |p: Place| [i64::from(p[0]) - i64::from(a[0]), i64::from(p[1]) - i64::from(a[1])];
    let ([bx, by], [cx, cy]) = (of(b), of(c));
    bx * cy - cx * by
}

/// A corner on the way round an outline, with the one before it and the one after it. The room
/// that is needed to cut an outline is one of these for each corner and two for each hole.
#[derive(Clone, Copy, Debug, Default)]
pub struct Link {
    node: u16,
    before: u16,
    after: u16,
    /// Whether it is on a hole that is not joined yet.
    apart: bool,
    /// Whether the outline goes straight on here or turns away from its inside. Only such a corner
    /// can be in the way of an ear.
    bends: bool,
    /// So many of the others, counted from this one on, are not in its way. (In a spiral of 4,096
    /// corners all of them were asked again and again, for 4 s.)
    passed: u16,
}

/// How much room is needed for so many corners on so many ways round.
pub const fn room(corners: usize, walks: usize) -> usize {
    corners + 2 * walks
}

struct Outline<'a, F> {
    links: &'a mut [Link],
    at: F,
}

impl<F: Fn(u16) -> Place> Outline<'_, F> {
    fn place(&self, i: u16) -> Place {
        (self.at)(self.links[usize::from(i)].node)
    }

    fn before(&self, i: u16) -> u16 {
        self.links[usize::from(i)].before
    }

    fn after(&self, i: u16) -> u16 {
        self.links[usize::from(i)].after
    }

    fn join(&mut self, a: u16, b: u16) {
        self.links[usize::from(a)].after = b;
        self.links[usize::from(b)].before = a;
    }

    /// Whether the way from corner `i` to a place begins inside. (Where the outline touches itself
    /// there are two corners in one place, and only one of them sees what is on its side. No bridge
    /// goes along an edge, whatever is said here of that: the corner at its other end is nearer.)
    fn faces(&self, i: u16, to: Place) -> bool {
        let [before, at, after] = [self.before(i), i, self.after(i)].map(|i| self.place(i));
        if side(before, at, after) > 0 {
            side(at, after, to) > 0 && side(at, to, before) > 0
        } else {
            // All but what is between the two edges on the outside.
            side(at, after, to) > 0 || side(at, to, before) > 0
        }
    }

    /// Joins the hole that reaches farthest to the west to what is joined already: all that is to the
    /// west of it is. (D. Eberly, "Triangulation by Ear Clipping", 2002.)
    fn bridge(&mut self, used: u16) -> Option<()> {
        let all = 0..used;
        let joined = all.clone().filter(|i| !self.links[usize::from(*i)].apart);
        let apart = all.filter(|i| self.links[usize::from(*i)].apart);
        let hole = apart.clone().map(|i| self.place(i)).min()?;
        // The first edge straight to the west of it. (How far it is: twice the area of the triangle
        // that they make, through how far the edge goes down.)
        let mut first: Option<([i64; 2], [Place; 2])> = None;
        for edge in joined.clone().map(|i| [self.place(i), self.place(self.after(i))]) {
            let [p, q] = edge;
            let far = [side(p, q, hole), i64::from(p[1]) - i64::from(q[1])];
            // (Where one ends another one begins, so one of the two ends would do.)
            let is_there = far[0] > 0 && far[1] > 0 && (q[1]..=p[1]).contains(&hole[1]);
            if is_there && first.is_none_or(|(near, _)| far[0] * near[1] < near[0] * far[1]) {
                first = Some((far, edge));
            }
        }
        // The hole sees that end of it which is farther west, or else something in the triangle
        // between: whatever is turned least from the west, and the nearest of several in a row.
        let (_, [p, q]) = first?;
        let mut to = p.min(q);
        let up = if to[1] >= hole[1] { 1 } else { -1 };
        let mut from = None;
        for i in joined {
            let at = self.place(i);
            let turned = side(hole, to, at) * up;
            let is_between = at[0] < hole[0] && (at[1] >= hole[1] || up < 0) && (at[1] <= hole[1] || up > 0) && side(p, q, at) >= 0;
            if is_between && (turned > 0 || turned == 0 && (at[0] > to[0] || from.is_none())) && self.faces(i, hole) {
                (to, from) = (at, Some(i));
            }
        }
        // (A hole that touches itself may have that corner twice.)
        let mut same = apart.filter(|i| self.place(*i) == hole);
        let (from, to) = (from?, same.find(|i| self.faces(*i, to))?);
        let mut at = to;
        while self.links[usize::from(at)].apart {
            self.links[usize::from(at)].apart = false;
            at = self.after(at);
        }
        // There, round the hole, and back.
        let (back, on) = (used, used + 1);
        self.links[usize::from(back)] = self.links[usize::from(to)];
        self.links[usize::from(on)] = self.links[usize::from(from)];
        self.join(self.before(to), back);
        self.join(on, self.after(from));
        self.join(from, to);
        self.join(back, on);
        Some(())
    }

    fn look(&mut self, i: u16) {
        let [a, b, c] = [self.before(i), i, self.after(i)].map(|i| self.place(i));
        let link = &mut self.links[usize::from(i)];
        (link.bends, link.passed) = (side(a, b, c) <= 0, 0);
    }

    /// Whether the corner is an ear. Who is not in its way now never will be, until one of the two
    /// beside it is cut off: corners only stop to bend.
    fn is_ear(&mut self, i: u16) -> bool {
        let link = self.links[usize::from(i)];
        if link.bends {
            return false;
        }
        let [a, b, c] = [link.before, i, link.after].map(|i| self.place(i));
        let all = self.links.len();
        for passed in usize::from(link.passed)..all {
            let at = usize::from(i) + passed;
            let at = if at < all { at } else { at - all };
            if self.links[at].bends {
                let p = self.place(at as u16);
                let inside = side(a, b, p) >= 0 && side(b, c, p) >= 0 && side(c, a, p) >= 0;
                if inside && p != a && p != b && p != c {
                    self.links[usize::from(i)].passed = passed as u16;
                    return false;
                }
            }
        }
        true
    }
}

/// Cuts an outline into triangles that go against the clock, and says for each of them which three
/// of the nodes are its corners. The nodes stand walk by walk: `ends` says where each walk ends, if
/// the first begins at `from`.
pub fn cut(
    nodes: impl Iterator<Item = u16>,
    from: u16,
    ends: &[u16],
    links: &mut [Link],
    at: impl Fn(u16) -> Place,
    mut out: impl FnMut([u16; 3]) -> Result<(), Why>,
) -> Result<(), Why> {
    let corners = ends.last().and_then(|end| end.checked_sub(from)).ok_or(Why::Broken)?;
    let links = links.get_mut(..room(usize::from(corners), ends.len() - 1)).ok_or(Why::Full)?;
    if links.len() >= usize::from(u16::MAX) {
        return Err(Why::Full);
    }
    let mut nodes = nodes.fuse();
    let mut begin = 0;
    for (walk, end) in ends.iter().enumerate() {
        let end = end.checked_sub(from).filter(|end| *end <= corners).ok_or(Why::Broken)?;
        if usize::from(end) < usize::from(begin) + 3 {
            return Err(Why::Broken);
        }
        for i in begin..end {
            let before = if i == begin { end } else { i } - 1;
            let after = if i + 1 == end { begin } else { i + 1 };
            let node = nodes.next().ok_or(Why::Broken)?;
            links[usize::from(i)] = Link { node, before, after, apart: walk > 0, bends: false, passed: 0 };
        }
        begin = end;
    }
    let mut outline = Outline { links, at };
    for walk in 1..ends.len() as u16 {
        outline.bridge(corners + 2 * (walk - 1)).ok_or(Why::Broken)?;
    }
    let mut left = outline.links.len();
    for i in 0..left as u16 {
        outline.look(i);
    }
    let (mut i, mut tried) = (0, 0);
    while left > 3 {
        if tried == left {
            return Err(Why::Broken);
        }
        let (before, after) = (outline.before(i), outline.after(i));
        if outline.is_ear(i) {
            out([before, i, after].map(|i| outline.links[usize::from(i)].node))?;
            // (It does not bend, so it is in nobody's way from now on.)
            outline.join(before, after);
            outline.look(before);
            outline.look(after);
            (left, tried) = (left - 1, 0);
            // Not the next one, or they all would begin at one corner.
            i = outline.after(after);
        } else {
            (i, tried) = (after, tried + 1);
        }
    }
    let last = [outline.before(i), i, outline.after(i)];
    let [a, b, c] = last.map(|i| outline.place(i));
    if side(a, b, c) <= 0 {
        return Err(Why::Broken);
    }
    out(last.map(|i| outline.links[usize::from(i)].node))
}
