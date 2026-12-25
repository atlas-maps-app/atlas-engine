//! What a building is made of, and the triangles that it becomes.

use crate::triangles::{self, Link};

/// A building, or a part of one.
#[derive(Clone, Copy, Debug)]
pub struct Solid<'a> {
    /// Steps to the east and to the north. The way round the outside first, against the clock, then
    /// one round each hole, with the clock: the building is always on the left, and all of it hangs
    /// together. No two ways touch. One may touch itself with a corner.
    pub corners: &'a [[i16; 2]],
    /// Where each way ends in the corners.
    pub ends: &'a [u16],
    /// Where it begins and where its walls end, in steps above the ground that it stands on.
    pub bottom: i16,
    pub top: i16,
    pub roof: Roof<'a>,
}

/// What is on the walls. A flat roof has nothing of all this.
#[derive(Clone, Copy, Debug, Default)]
pub struct Roof<'a> {
    /// How much higher than `top` the walls are at each corner. If there is nothing, they all end
    /// there.
    pub rises: &'a [i16],
    /// Where faces meet that is above no wall: steps to the east, to the north, and above `top`.
    pub nodes: &'a [[i16; 3]],
    /// Which way a curved roof looks at each node ([`normal`]). Nothing if its faces are flat.
    pub normals: &'a [[i8; 2]],
    /// The ways round the faces, each seen from outside as that round a building is from above.
    /// They go from corner to corner, and the numbers of the nodes go on after those of the
    /// corners. (Those of a curved roof go through nodes only.)
    pub ways: &'a [u16],
    /// Where each way ends in the ways.
    pub ends: &'a [u16],
    /// Which way is the first one after those of each face: most have one, and one more for each
    /// hole. If there are no faces, the whole outline is one.
    pub faces: &'a [u16],
}

/// A corner of triangles, as the GPU gets it, in 8 bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Vertex {
    /// Steps to the east, to the north, and up.
    pub at: [i16; 3],
    /// Which way the triangles look that have this corner first ([`normal`]). That of the others
    /// does not count: so the corners of a wall need not be there once for each wall that they
    /// belong to. Only on curved roofs each corner has its say.
    pub normal: [i8; 2],
}

/// Why there is no mesh of a building.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// There is not enough room for it, or there would be more than 65,535 corners. (One more could
    /// be counted, but its number means the end of a strip to some GPUs.)
    Full,
    /// It is not what [`Solid`] says.
    Broken,
}

/// Up and down.
const UP: [i8; 2] = [0, 0];
const DOWN: [i8; 2] = [127, 127];
/// No direction is this: that corner has not been the first of a triangle yet.
const NONE: [i8; 2] = [-128, -128];

/// A direction as two numbers: the sphere is folded to an octahedron, and its lower half out around
/// the upper one (Z. H. Cigolle and others, "A survey of efficient representations for independent
/// unit vectors", 2014). `x`, `y`, `z` need not have a length of 1, but not one of 0.
pub fn normal([x, y, z]: [i64; 3]) -> [i8; 2] {
    let sum = (x.abs() + y.abs() + z.abs()).max(1);
    let fold = |a: i64, b: i64| if z >= 0 { a } else { (sum - b.abs()) * if a < 0 { -1 } else { 1 } };
    // To the nearest of 127 steps each way.
    let round = |a: i64| ((2 * 127 * a.abs() + sum) / (2 * sum) * a.signum()) as i8;
    [round(fold(x, y)), round(fold(y, x))]
}

/// Closed meshes, one after the other, in memory that somebody else has.
///
/// Every triangle goes against the clock, seen from outside.
pub struct Mesh<'a> {
    vertices: &'a mut [Vertex],
    indices: &'a mut [u16],
    /// How many vertices are in use, how many indices from the beginning, and how many from the
    /// end.
    used: [usize; 3],
}

impl<'a> Mesh<'a> {
    pub fn new(vertices: &'a mut [Vertex], indices: &'a mut [u16]) -> Self {
        Self { vertices, indices, used: [0; 3] }
    }

    pub fn vertices(&self) -> &[Vertex] {
        &self.vertices[..self.used[0]]
    }

    /// Three for each flat triangle. The first one says which way it looks.
    pub fn indices(&self) -> &[u16] {
        &self.indices[..self.used[1]]
    }

    /// Three for each triangle of a curved roof. It looks at each corner where that one says. They
    /// are at the end of the memory: if it has just the size that is needed, right after the
    /// others.
    pub fn curved(&self) -> &[u16] {
        &self.indices[self.indices.len() - self.used[2]..]
    }

    /// Adds a building that stands on the ground `ground` steps up. `floor`: also what it stands
    /// on, or what is seen of it from below. `room`: [`Solid::room`] says how much is needed. If it
    /// cannot be added, nothing is.
    pub fn add(&mut self, solid: &Solid, ground: i16, floor: bool, room: &mut [Link]) -> Result<(), Why> {
        let before = self.used;
        let added = self.solid(solid, ground, floor, room);
        if added.is_err() {
            self.used = before;
        }
        added
    }

    fn vertex(&mut self, at: [i16; 3], normal: [i8; 2]) -> Result<u16, Why> {
        let i = self.used[0];
        if i >= usize::from(u16::MAX) {
            return Err(Why::Full);
        }
        *self.vertices.get_mut(i).ok_or(Why::Full)? = Vertex { at, normal };
        self.used[0] += 1;
        Ok(i as u16)
    }

    fn triangle(&mut self, corners: [u16; 3], curved: bool) -> Result<(), Why> {
        let [_, begin, end] = self.used;
        let free = self.indices.len() - begin - end;
        if free < 3 {
            return Err(Why::Full);
        }
        let at = if curved { begin + free - 3 } else { begin };
        self.indices[at..at + 3].copy_from_slice(&corners);
        self.used[if curved { 2 } else { 1 }] += 3;
        Ok(())
    }

    /// A triangle of a flat face. It begins with a corner that says which way it looks: one that
    /// does so already, or that says nothing yet, or else a copy of one.
    fn facet(&mut self, corners: [u16; 3], normal: [i8; 2], copy: &mut [u16; 2]) -> Result<(), Why> {
        let mut corners = corners.map(|i| if i == copy[0] { copy[1] } else { i });
        let says = |what| corners.iter().position(|i| self.vertices[usize::from(*i)].normal == what);
        let first = match says(normal).or_else(|| says(NONE)) {
            Some(first) => first,
            None => {
                *copy = [corners[0], self.vertex(self.vertices[usize::from(corners[0])].at, normal)?];
                corners[0] = copy[1];
                0
            }
        };
        corners.rotate_left(first);
        self.vertices[usize::from(corners[0])].normal = normal;
        self.triangle(corners, false)
    }

    fn solid(&mut self, solid: &Solid, ground: i16, floor: bool, room: &mut [Link]) -> Result<(), Why> {
        let &Solid { corners, ends, bottom, top, roof } = solid;
        if ends.last().is_none_or(|end| usize::from(*end) != corners.len()) {
            return Err(Why::Broken);
        }
        // (What cuts faces would see it as well, but later.)
        if room.len() < solid.room() {
            return Err(Why::Full);
        }
        let up = |from: i16, steps: i16| from.checked_add(steps).ok_or(Why::Broken);
        let (low, high) = (up(ground, bottom)?, up(ground, top)?);
        let is_flat = roof.rises.is_empty() && roof.faces.is_empty();
        if low > high || low == high && is_flat {
            return Err(Why::Broken);
        }

        // The lower corners first, each with the way that the wall looks which begins there.
        let (first, count) = (self.used[0] as u16, corners.len() as u16);
        let mut begin = 0;
        for end in ends.iter().map(|end| usize::from(*end)) {
            let walk = corners.get(begin..end).ok_or(Why::Broken)?;
            for (i, a) in walk.iter().enumerate() {
                let b = walk[(i + 1) % walk.len()];
                let [x, y] = [0, 1].map(|i| i64::from(b[i]) - i64::from(a[i]));
                self.vertex([a[0], a[1], low], normal([y, -x, 0]))?;
            }
            begin = end;
        }
        // Then the upper ones and the nodes of the roof, which the faces around them can share.
        for i in 0..corners.len() + roof.nodes.len() {
            let [x, y, rise] = u16::try_from(i).ok().and_then(|i| solid.above(i)).ok_or(Why::Broken)?;
            let z = up(high, rise)?;
            if z < low {
                return Err(Why::Broken);
            }
            let node = i.checked_sub(corners.len()).and_then(|i| roof.normals.get(i));
            self.vertex([x, y, z], *node.unwrap_or(if is_flat { &UP } else { &NONE }))?;
        }

        let mut begin = 0;
        for end in ends {
            for a in begin..*end {
                let b = if a + 1 == *end { begin } else { a + 1 };
                let [a, b] = [first + a, first + b];
                let [is_a, is_b] = [a, b].map(|i| self.vertices[usize::from(i + count)].at[2] > low);
                // Where the roof comes down to the floor, half of a wall or all of it is missing.
                if is_b {
                    self.triangle([a, b, b + count], false)?;
                }
                if is_a {
                    self.triangle([a, b + count, a + count], false)?;
                }
            }
            begin = *end;
        }

        let first = first + count;
        if roof.faces.is_empty() {
            self.face(solid, first, 0..count, 0, ends, room)?;
        }
        let mut ways = 0;
        for face in roof.faces.iter().map(|face| usize::from(*face)) {
            let begin = if ways == 0 { 0 } else { roof.ends[ways - 1] };
            let ends = roof.ends.get(ways..face).filter(|ends| !ends.is_empty()).ok_or(Why::Broken)?;
            let nodes = roof.ways.get(usize::from(begin)..usize::from(ends[ends.len() - 1])).ok_or(Why::Broken)?;
            self.face(solid, first, nodes.iter().copied(), begin, ends, room)?;
            ways = face;
        }

        if floor {
            let first = self.used[0] as u16;
            for [x, y] in corners {
                self.vertex([*x, *y, low], DOWN)?;
            }
            let at = |i: u16| corners[usize::from(i)].map(i32::from);
            // The outline as it is seen from above, turned over.
            triangles::cut(0..count, 0, ends, room, at, |[a, b, c]| self.triangle([a, c, b].map(|i| first + i), false))?;
        }
        Ok(())
    }

    /// Adds a face of a roof. `nodes`: what is round it, counted from the vertex `first` on.
    fn face(
        &mut self,
        solid: &Solid,
        first: u16,
        nodes: impl Iterator<Item = u16> + Clone,
        begin: u16,
        ends: &[u16],
        room: &mut [Link],
    ) -> Result<(), Why> {
        // Twice its area as it is seen along the three axes: that is the way it looks. (M. E.
        // Newell's sum, for faces that are not quite flat either.)
        let mut looks = [0; 3];
        let (mut around, mut start) = (nodes.clone(), begin);
        for end in ends {
            let mut walk = around.by_ref().take(usize::from(end.saturating_sub(start)));
            let place = |i: u16| solid.above(i).map(|at| at.map(i64::from)).ok_or(Why::Broken);
            let from = place(walk.next().ok_or(Why::Broken)?)?;
            let mut a = from;
            for b in walk.map(place).chain([Ok(from)]) {
                let b = b?;
                let part = |i: usize, j: usize, k: usize| looks[i] + a[j] * b[k] - a[k] * b[j];
                looks = [part(0, 1, 2), part(1, 2, 0), part(2, 0, 1)];
                a = b;
            }
            start = *end;
        }
        // It is cut as it is seen from above, or from a side if it does not look up.
        let [x, y, z] = looks;
        let axes = match z > 0 {
            true => [0, 1],
            false if x.abs() > y.abs() => {
                if x > 0 {
                    [1, 2]
                } else {
                    [2, 1]
                }
            }
            false => {
                if y > 0 {
                    [2, 0]
                } else {
                    [0, 2]
                }
            }
        };
        let at = |i: u16| solid.above(i).map_or([0; 2], |at| axes.map(|axis| i32::from(at[axis])));
        let (looks, mut copy, curved) = (normal(looks), [u16::MAX; 2], !solid.roof.normals.is_empty());
        triangles::cut(nodes, begin, ends, room, at, |corners| {
            let corners = corners.map(|i| first + i);
            if curved { self.triangle(corners, true) } else { self.facet(corners, looks, &mut copy) }
        })
    }
}

impl Solid<'_> {
    /// One with a flat roof.
    pub fn prism<'a>(corners: &'a [[i16; 2]], ends: &'a [u16], bottom: i16, top: i16) -> Solid<'a> {
        Solid { corners, ends, bottom, top, roof: Roof::default() }
    }

    /// How much work it is to cut it into triangles: the squares of the corners of all that is cut at
    /// once, together. That is its outline, and each face of its roof.
    pub fn work(&self) -> u64 {
        let square = |corners: usize| (corners as u64).saturating_pow(2);
        let (mut work, mut begin) = (square(self.corners.len()), 0);
        for face in self.roof.faces {
            let end = usize::from(*face).checked_sub(1).and_then(|way| self.roof.ends.get(way)).map_or(0, |end| usize::from(*end));
            work = work.saturating_add(square(end.saturating_sub(begin)));
            begin = end;
        }
        work
    }

    /// How much room is needed to make its mesh.
    pub fn room(&self) -> usize {
        let Roof { ways, ends, .. } = self.roof;
        triangles::room(self.corners.len(), self.ends.len()).max(triangles::room(ways.len(), ends.len()))
    }

    /// So many vertices and indices are enough for it, with a floor. (Few need as many.)
    pub fn most(&self) -> [usize; 2] {
        let Roof { nodes, ways, ends, .. } = self.roof;
        let corners = self.corners.len();
        // As many triangles as corners, and two more for each hole. Each may need a corner of its
        // own.
        let flat = triangles::room(corners, self.ends.len());
        let roof = flat.max(triangles::room(ways.len(), ends.len()));
        [3 * corners + nodes.len() + roof, 3 * (2 * corners + flat + roof)]
    }

    /// Where a corner of its roof is, `top` steps lower.
    fn above(&self, i: u16) -> Option<[i16; 3]> {
        let i = usize::from(i);
        match self.corners.get(i) {
            Some([x, y]) if self.roof.rises.is_empty() => Some([*x, *y, 0]),
            Some([x, y]) => Some([*x, *y, *self.roof.rises.get(i)?]),
            None => self.roof.nodes.get(i - self.corners.len()).copied(),
        }
    }
}
