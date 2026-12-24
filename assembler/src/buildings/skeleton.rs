//! The straight skeleton of an outline: the lines at which the faces of a roof meet if one goes up
//! from every wall, all of them equally steep (O. Aichholzer, D. Alberts, F. Aurenhammer and
//! B. Gärtner, "A novel type of skeleton for polygons", 1995).
//!
//! All walls move inwards at the same speed, like a wave that stays parallel to them. The places
//! at which two pieces of it meet draw the lines, and what a piece passes is the face of its wall.
//! A wall that stands still has no face: the others come along it, and it is a gable. If it stands
//! still for a while, there is a gable below its face.
//!
//! This goes from one time to the next at which something happens: a piece has shrunk to nothing,
//! or a corner that looks inwards has come to a piece from across. Then everything that is in one
//! place meets there at once, however much it is.
//!
//! * Two pieces that lie on each other are a ridge, and gone.
//! * Of what is left each piece that comes to a place goes on with the first that leaves it, with
//!   the clock from where it came. That is decided in whole numbers.
//!
//! So what is symmetrical needs no luck: the only number that has to be chosen is how near to each
//! other two things are in one place ([`SAME`]).

use super::outline::{Corner, Outline, edges};
use std::collections::HashMap;

/// A direction, or a place, in steps to the east and to the north.
pub type Vec2 = [f64; 2];

/// What is so near to each other, in steps, is in one place. (In whole steps nothing comes so near
/// by chance and is not meant to be the same, or it does not matter, and `f64` is right to a small
/// part of it. A thousandth of this would do as well for every outline that has been tried.)
const SAME: f64 = 1e-3;

/// A place, and how far it is from the walls whose faces meet there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    pub at: Vec2,
    pub far: f64,
}

pub struct Skeleton {
    /// The corners of the outline come first, each place once.
    pub nodes: Vec<Node>,
    /// The way round the face of each wall, against the clock. It begins with the two corners of
    /// the wall. (What comes of it while it stands still is on its own line.)
    pub faces: Vec<Vec<usize>>,
}

pub fn dot(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

pub fn less(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}

struct Wall {
    /// Its direction in whole steps, and with a length of 1.
    way: [i64; 2],
    along: Vec2,
    /// The direction in which it moves, and how far it is that way from the middle of the tile.
    inward: Vec2,
    off: f64,
    /// Until when it stands still.
    still: f64,
}

impl Wall {
    /// How far it is from the middle of the tile at some time.
    fn off(&self, time: f64) -> f64 {
        self.off + (time - self.still).max(0.0)
    }

    /// How fast it is from then on.
    fn speed(&self, time: f64) -> f64 {
        if time < self.still { 0.0 } else { 1.0 }
    }
}

/// A place in which two pieces of the wave meet.
struct Vertex {
    /// Where and when it began.
    node: usize,
    at: Vec2,
    since: f64,
    speed: Vec2,
    /// The wall on whose piece it is the end, and that on whose it is the beginning.
    walls: [usize; 2],
}

impl Vertex {
    fn at(&self, time: f64) -> Vec2 {
        [0, 1].map(|i| self.at[i] + self.speed[i] * (time - self.since))
    }
}

/// What has come out of a wall, or a part of it, from one vertex to another one.
struct Piece {
    wall: usize,
    ends: [usize; 2],
}

struct Wave {
    walls: Vec<Wall>,
    nodes: Vec<Node>,
    vertices: Vec<Vertex>,
    pieces: Vec<Piece>,
    now: f64,
    /// Edges of faces: from one node to another one, and the wall whose face is on the left.
    ways: Vec<[usize; 3]>,
}

/// The skeleton. `still`: how far the others have come when each wall begins to move, or nothing
/// for those that do so at once. `None` if it comes to nothing: then rounding has led the wave
/// astray, or too much of it stands still.
pub fn skeleton(outline: &Outline, still: &[f64]) -> Option<Skeleton> {
    let mut wave = Wave::of(outline, still)?;
    // (Every time something is gone, or begins to move. There are fewer than two nodes to a wall.)
    for _ in 0..5 * wave.walls.len() {
        if wave.pieces.is_empty() {
            break;
        }
        let time = wave.next()?;
        wave.meet(time)?;
    }
    wave.faces()
}

/// Which way comes first if one turns with the clock from `back`: the half of the way round in
/// which it is, and within that its direction. (`back` itself is last.)
fn half(back: [i64; 2], way: [i64; 2]) -> i32 {
    match turn(back, way).signum() {
        -1 => 0,
        1 => 2,
        _ if back[0] * way[0] + back[1] * way[1] < 0 => 1,
        _ => 3,
    }
}

/// Above 0 if `b` is less than half a circle against the clock from `a`.
fn turn(a: [i64; 2], b: [i64; 2]) -> i64 {
    a[0] * b[1] - a[1] * b[0]
}

impl Wave {
    fn of(outline: &Outline, still: &[f64]) -> Option<Self> {
        let mut wave = Self { walls: vec![], nodes: vec![], vertices: vec![], pieces: vec![], now: 0.0, ways: vec![] };
        let mut numbers: HashMap<Corner, usize> = HashMap::new();
        for walk in &outline.walks {
            let (first, n) = (wave.walls.len(), walk.len());
            for [a, b] in edges(walk) {
                let way = [0, 1].map(|i| i64::from(b[i]) - i64::from(a[i]));
                let [x, y] = way.map(|at| at as f64);
                let along = [x, y].map(|at| at / x.hypot(y));
                let inward = [-along[1], along[0]];
                let still = still.get(wave.walls.len()).copied().unwrap_or(0.0);
                wave.walls.push(Wall { way, along, inward, off: dot(inward, a.map(f64::from)), still });
            }
            for (i, p) in walk.iter().enumerate() {
                let at = p.map(f64::from);
                let node = *numbers.entry(*p).or_insert_with(|| {
                    wave.nodes.push(Node { at, far: 0.0 });
                    wave.nodes.len() - 1
                });
                let walls = [first + (i + n - 1) % n, first + i];
                wave.vertices.push(Vertex { node, at, since: 0.0, speed: wave.speed(walls)?, walls });
                wave.pieces.push(Piece { wall: first + i, ends: [first + i, first + (i + 1) % n] });
            }
            for piece in &wave.pieces[first..] {
                let [a, b] = piece.ends.map(|end| wave.vertices[end].node);
                wave.ways.push([a, b, piece.wall]);
            }
        }
        Some(wave)
    }

    /// How fast the place moves in which two walls meet. `None` if they come from opposite sides,
    /// or if one of them moves along the other.
    fn speed(&self, walls: [usize; 2]) -> Option<Vec2> {
        let [a, b] = walls.map(|wall| &self.walls[wall]);
        let [p, q] = [a, b].map(|wall| wall.speed(self.now));
        let cos = dot(a.inward, b.inward);
        if cos > 0.0 && p == q {
            return Some([0, 1].map(|i| p * (a.inward[i] + b.inward[i]) / (1.0 + cos)));
        }
        let [long, other] = [a, b].map(|wall| (wall.way[0] as f64).hypot(wall.way[1] as f64));
        let sin = turn(a.way, b.way) as f64 / (long * other);
        (sin != 0.0).then(|| [(p * b.inward[1] - q * a.inward[1]) / sin, (q * a.inward[0] - p * b.inward[0]) / sin])
    }

    /// When something happens next.
    fn next(&self) -> Option<f64> {
        let begins = self.pieces.iter().map(|piece| self.walls[piece.wall].still).filter(|time| *time > self.now);
        let mut next = begins.fold(f64::INFINITY, f64::min);
        for piece in &self.pieces {
            let along = self.walls[piece.wall].along;
            let [a, b] = piece.ends.map(|end| &self.vertices[end]);
            let closing = dot(less(a.speed, b.speed), along);
            if closing > 0.0 {
                let long = dot(less(b.at(self.now), a.at(self.now)), along);
                next = next.min(self.now + long.max(0.0) / closing);
            }
        }
        for vertex in self.pieces.iter().map(|piece| piece.ends[0]) {
            let Vertex { speed, walls, .. } = self.vertices[vertex];
            if turn(self.walls[walls[0]].way, self.walls[walls[1]].way) >= 0 {
                continue;
            }
            let at = self.vertices[vertex].at(self.now);
            for piece in self.pieces.iter().filter(|piece| !piece.ends.contains(&vertex)) {
                let wall = &self.walls[piece.wall];
                let far = dot(at, wall.inward) - wall.off(self.now);
                let time = self.now + far / (wall.speed(self.now) - dot(speed, wall.inward));
                // (What is there already has just met it, and goes away from it. `far` is for safety: no
                // outline is known for which `time` does not say it.)
                if far <= SAME || time <= self.now || time >= next {
                    continue;
                }
                let x = dot(self.vertices[vertex].at(time), wall.along);
                let [from, to] = piece.ends.map(|end| dot(self.vertices[end].at(time), wall.along));
                if from - SAME <= x && x <= to + SAME {
                    next = time;
                }
            }
        }
        next.is_finite().then_some(next)
    }

    /// Takes the wave to a time, and lets everything meet that is in the same place then.
    fn meet(&mut self, time: f64) -> Option<()> {
        self.now = time;
        // Every vertex is where one piece begins.
        let n = self.pieces.len();
        let ids: Vec<usize> = self.pieces.iter().map(|piece| piece.ends[0]).collect();
        let numbers: HashMap<usize, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        let places: Vec<Vec2> = ids.iter().map(|id| self.vertices[*id].at(time)).collect();
        let ends: Vec<[usize; 2]> = self.pieces.iter().map(|piece| piece.ends.map(|end| numbers[&end])).collect();
        // Those that are in one place have the number of one of them.
        let mut place: Vec<usize> = (0..n).collect();
        let mut join = |a: usize, b: usize| {
            let (a, b) = (place[a], place[b]);
            place.iter_mut().filter(|at| **at == b).for_each(|at| *at = a);
        };
        // What lies on a piece, and how far along it.
        let mut on: Vec<Vec<(f64, usize)>> = vec![vec![]; n];
        for ((piece, [a, b]), on) in self.pieces.iter().zip(&ends).zip(&mut on) {
            let Wall { along, inward, .. } = self.walls[piece.wall];
            let long = dot(less(places[*b], places[*a]), along);
            if long <= SAME {
                join(*a, *b);
                continue;
            }
            for (v, p) in places.iter().enumerate().filter(|(v, _)| v != a && v != b) {
                let from = less(*p, places[*a]);
                if dot(from, inward).abs() > SAME {
                    continue;
                }
                match dot(from, along) {
                    x if x.abs() <= SAME => join(*a, v),
                    x if (x - long).abs() <= SAME => join(*b, v),
                    x if 0.0 < x && x < long => on.push((x, v)),
                    _ => {}
                }
            }
        }

        // The pieces from one place to the next.
        let mut parts: Vec<([usize; 2], usize)> = Vec::new();
        for ((piece, [a, b]), mut on) in self.pieces.iter().zip(&ends).zip(on) {
            on.sort_by(|a, b| a.0.total_cmp(&b.0));
            let all = std::iter::once(*a).chain(on.iter().map(|(_, v)| *v)).chain([*b]);
            let mut way: Vec<usize> = all.map(|v| place[v]).collect();
            way.dedup();
            parts.extend(way.windows(2).map(|two| ([two[0], two[1]], piece.wall)));
        }
        // Two that lie on each other are a ridge.
        let mut waiting: HashMap<[usize; 2], Vec<usize>> = HashMap::new();
        let (mut ridges, mut is_left) = (Vec::new(), vec![true; parts.len()]);
        for (i, ([a, b], _)) in parts.iter().enumerate() {
            if let Some(other) = waiting.get_mut(&[*b, *a]).and_then(Vec::pop) {
                ridges.push([other, i]);
                (is_left[other], is_left[i]) = (false, false);
            } else {
                waiting.entry([*a, *b]).or_default().push(i);
            }
        }
        let left = || parts.iter().enumerate().filter(|(i, _)| is_left[*i]);

        let mut nodes = vec![None; n];
        for c in ridges.iter().flat_map(|two| parts[two[0]].0) {
            nodes[c] = Some(usize::MAX);
        }
        let mut from_to = vec![[usize::MAX; 2]; parts.len()];
        // The next part of the same piece, and whether one is that.
        let (mut after, mut is_after) = (vec![None; parts.len()], vec![false; parts.len()]);
        for c in (0..n).filter(|c| place[*c] == *c) {
            let way = |part: usize| self.walls[parts[part].1].way;
            let mut going: Vec<usize> = left().filter(|(_, part)| part.0[0] == c).map(|(i, _)| i).collect();
            let mut pairs: Vec<[usize; 2]> = Vec::new();
            for (i, _) in left().filter(|(_, part)| part.0[1] == c) {
                let back = way(i).map(|at| -at);
                let first = (0..going.len()).min_by(|j, k| {
                    let (a, b) = (way(going[*j]), way(going[*k]));
                    half(back, a).cmp(&half(back, b)).then(turn(a, b).cmp(&0))
                });
                let j = going.swap_remove(first?);
                if parts[i].1 == parts[j].1 {
                    (after[i], is_after[j]) = (Some(j), true);
                } else {
                    pairs.push([i, j]);
                }
            }
            // If all go on as they came, and none has stood still, nothing has happened here.
            let here: Vec<usize> = (0..n).filter(|v| place[*v] == c).collect();
            let as_before = |two: &[usize; 2]| {
                let walls = two.map(|part| parts[part].1);
                here.iter().map(|v| ids[*v]).find(|id| self.vertices[*id].walls == walls)
            };
            let same: Vec<usize> = pairs.iter().filter_map(as_before).collect();
            let begins = pairs.iter().flatten().any(|part| self.walls[parts[*part].1].still == time);
            if nodes[c].is_none() && !begins && same.len() == pairs.len() && same.len() == here.len() {
                for ([i, j], vertex) in pairs.iter().zip(same) {
                    (from_to[*i][1], from_to[*j][0]) = (vertex, vertex);
                }
                continue;
            }
            let at = [0, 1].map(|i| here.iter().map(|v| places[*v][i]).sum::<f64>() / here.len() as f64);
            let node = self.nodes.len();
            self.nodes.push(Node { at, far: time });
            nodes[c] = Some(node);
            for v in here {
                let Vertex { node: from, walls: [a, b], .. } = self.vertices[ids[v]];
                self.ways.extend([[from, node, a], [node, from, b]]);
            }
            for [i, j] in pairs {
                let vertex = self.vertex(node, [i, j].map(|part| parts[part].1))?;
                (from_to[i][1], from_to[j][0]) = (self.vertices.len(), self.vertices.len());
                self.vertices.push(vertex);
            }
        }
        for [i, j] in ridges {
            let [a, b] = parts[i].0.map(|c| nodes[c]);
            self.ways.extend([[b?, a?, parts[i].1], [a?, b?, parts[j].1]]);
        }
        let first = left().map(|(i, _)| i).filter(|i| !is_after[*i]);
        self.pieces = first
            .map(|i| {
                let last = std::iter::successors(Some(i), |i| after[*i]).last().unwrap_or(i);
                Piece { wall: parts[i].1, ends: [from_to[i][0], from_to[last][1]] }
            })
            .collect();
        Some(())
    }

    /// The place in which two walls meet from now on. It begins at a node, or where the lines cross
    /// on which they are, if that is not somewhere else. (The second is for safety, so that errors do
    /// not add up on the way. No outline is known that comes out otherwise without it.)
    fn vertex(&self, node: usize, walls: [usize; 2]) -> Option<Vertex> {
        let [a, b] = walls.map(|wall| &self.walls[wall]);
        let at = self.nodes[node].at;
        let sin = a.along[0] * b.along[1] - a.along[1] * b.along[0];
        let [p, q] = [a, b].map(|wall| wall.off(self.now) - dot(at, wall.inward));
        let off = [(p * b.inward[1] - q * a.inward[1]) / sin, (q * a.inward[0] - p * b.inward[0]) / sin];
        let at = if off[0].hypot(off[1]) <= 10.0 * SAME { [at[0] + off[0], at[1] + off[1]] } else { at };
        Some(Vertex { node, at, since: self.now, speed: self.speed(walls)?, walls })
    }

    /// The faces, each as one way round it.
    fn faces(self) -> Option<Skeleton> {
        if !self.pieces.is_empty() {
            return None;
        }
        let mut next: HashMap<[usize; 2], usize> = HashMap::new();
        let mut sizes = vec![0; self.walls.len()];
        for [from, to, wall] in self.ways.iter().filter(|[from, to, _]| from != to) {
            if next.insert([*wall, *from], *to).is_some() {
                return None;
            }
            sizes[*wall] += 1;
        }
        let face = |(wall, size): (usize, usize)| {
            let first = self.ways[wall][0];
            let mut face = vec![first];
            for _ in 0..size {
                face.push(*next.get(&[wall, face[face.len() - 1]])?);
            }
            // All of its edges are one way round, back to where it began.
            (face.pop() == Some(first) && !face[1..].contains(&first)).then_some(face)
        };
        let faces = sizes.into_iter().enumerate().map(face).collect::<Option<_>>()?;
        Some(Skeleton { nodes: self.nodes, faces })
    }
}
