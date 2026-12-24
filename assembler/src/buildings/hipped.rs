//! Roofs with a face above every wall: hipped ones, and what becomes of them with gables at the
//! ends of their ridges, or with a bend on the way up.
//!
//! The faces meet where the straight skeleton of the outline has its lines ([`skeleton`]), and how
//! high the roof is in a place follows from how far that is from the wall below. What to make of it
//! follows streets.gl's `HippedRoofBuilder.ts`, `GabledRoofBuilder.ts`, `GambrelRoofBuilder.ts`,
//! `MansardRoofBuilder.ts` and `QuadrupleSaltboxRoofBuilder.ts`
//! (<https://github.com/StrandedKitty/streets-gl>, MIT License, Copyright (c) 2020-2023
//! StrandedKitty: `docs/port/streets-gl-LICENSE.txt`), with these differences:
//!
//! * Corners at which a wall hardly turns get no faces of their own.
//! * Lines that are shorter than rounding can bear are drawn together to a place.
//! * A gable stands where a ridge ends between two walls that run along it, and not wherever the
//!   faces beside it have more than three corners. The faces beside it are made for it, not bent.

use super::Roof;
use super::outline::{Corner, Outline, apart};
use super::skeleton::{Node, Skeleton, Vec2, dot, less, skeleton};
use std::collections::HashMap;

/// How a roof goes up from its walls.
#[derive(Clone, Copy, Debug)]
pub struct Slopes {
    /// How much of the end of a ridge is a wall and not a face of the roof, from 0 for nothing to 1
    /// for all of it: at one of the ends, and at all others.
    pub gables: [f64; 2],
    /// To where that one end looks. (Or else it is any.)
    pub front: Option<Vec2>,
    /// Where the roof bends, as a part of the way to where it is highest, and how high it is there.
    pub bend: Option<[f64; 2]>,
}

/// How freely it is rounded, one after the other until something comes of it: corners that are no
/// farther than this from a straight wall are left out, and what is nearer to each other than that
/// is one place. In steps.
pub const ROUNDED: [[f64; 2]; 2] = [[2.0, 3.0], [0.0, 1.5]];

/// Nobody waits for the roof of what has more corners than this. (The time grows with their cube. A
/// star with a thousand takes two seconds.)
const MOST: usize = 1000;
/// The walls beside the end of a ridge are at least 45 degrees from the direction of the wall
/// there.
const ASLANT: f64 = std::f64::consts::FRAC_1_SQRT_2;
/// The face at the end of a ridge goes up so much of the way that it would go if nothing was there
/// but the two walls beside it.
const WHOLE: f64 = 0.9;
/// If one goes on from the top of it along the ridge by the first part of the length of the wall,
/// one comes down by no more than the second part of that. (From the top of a tower it goes down as
/// steeply as it went up.)
const RIDGE: [f64; 2] = [0.1, 0.3];
/// What is nearer to a line than this lies on it. Rounding moves both by up to 0.71 steps. So
/// nothing comes to the other side of a line.
const ASIDE: f64 = 1.5;

/// A roof before it is rounded: places, and the ways round the outline and round each face.
struct Net {
    nodes: Vec<Node>,
    /// Corners of the outline. They stay where they are.
    fixed: Vec<bool>,
    walks: Vec<Vec<usize>>,
    faces: Vec<Vec<usize>>,
    /// The two corners of each wall, and which walk it belongs to.
    walls: Vec<([usize; 2], usize)>,
}

/// A wall at which a ridge ends.
#[derive(Clone, Copy)]
struct End {
    wall: usize,
    /// How far from the walls beside it the ridge comes to this one.
    far: f64,
}

/// How far the top of such a roof is from the walls: as high as it is if it goes up by a step on
/// every step.
pub fn deepest(outline: &Outline, slopes: Slopes) -> Option<f64> {
    Some(Net::with_gables(&straightened(outline, ROUNDED[0][0]).0, slopes)?.deepest())
}

/// The roof on an outline, `rise` steps high, and the outline with the corners that it needs.
/// `None` if there is no skeleton, if all ends of ridges have to be walls and there is neither one
/// nor a yard, or if the outline is so narrow that nothing is left that goes up.
pub fn sloped(outline: &Outline, slopes: Slopes, rise: f64, [slack, near]: [f64; 2]) -> Option<(Outline, Roof)> {
    let (outline, left_out) = straightened(outline, slack);
    let mut net = Net::with_gables(&outline, slopes)?;
    let deepest = net.deepest();
    if let Some([at, _]) = slopes.bend {
        net.cut(at * deepest);
    }
    left_out.into_iter().for_each(|(corner, wall)| net.put_back(corner, wall));
    net.draw_together(near);
    let deepest = net.deepest();
    let high = |far: f64| {
        let part = far / deepest;
        rise * match slopes.bend {
            Some([at, up]) if part < at => part / at * up,
            Some([at, up]) => up + (part - at) / (1.0 - at) * (1.0 - up),
            None => part,
        }
    };
    (deepest > 0.0).then(|| net.rounded(high))
}

fn real(p: Corner) -> Vec2 {
    p.map(f64::from)
}

/// How far a place is from the straight way between two others.
fn beside(p: Vec2, [a, b]: [Vec2; 2]) -> f64 {
    let (way, from) = (less(b, a), less(p, a));
    let part = (dot(from, way) / dot(way, way)).clamp(0.0, 1.0);
    (from[0] - part * way[0]).hypot(from[1] - part * way[1])
}

/// The place at a part of the way from one node to another one.
fn between([a, b]: [Node; 2], part: f64) -> Node {
    let at = |a: f64, b: f64| a + part * (b - a);
    Node { at: [at(a.at[0], b.at[0]), at(a.at[1], b.at[1])], far: at(a.far, b.far) }
}

/// The lines of a way round something, each from one node to the next.
fn lines(way: &[usize]) -> impl Iterator<Item = [usize; 2]> + '_ {
    (0..way.len()).map(|i| [way[i], way[(i + 1) % way.len()]])
}

/// Puts new nodes into a way round something, between two that follow each other there.
fn insert(way: &mut Vec<usize>, [a, b]: [usize; 2], new: &[usize]) {
    let n = way.len();
    if let Some(i) = (0..n).find(|i| way[*i] == a && way[(i + 1) % n] == b) {
        way.splice(i + 1..i + 1, new.iter().copied());
    }
}

/// An outline without the corners at which it hardly turns, and these: each with the number of the
/// wall that it is on.
fn straightened(outline: &Outline, slack: f64) -> (Outline, Vec<(Corner, usize)>) {
    let (mut walks, mut left_out) = (Vec::new(), Vec::new());
    let mut wall = 0;
    for walk in &outline.walks {
        let n = walk.len();
        let mut kept: Vec<usize> = (0..n).collect();
        // Of all that may go, that one goes first which makes the least difference.
        while kept.len() > 3 {
            let m = kept.len();
            let off = |k: usize| {
                let (from, to) = (kept[(k + m - 1) % m], kept[(k + 1) % m]);
                let between = (1..(to + n - from) % n).map(|i| real(walk[(from + i) % n]));
                between.map(|p| beside(p, [from, to].map(|i| real(walk[i])))).fold(0.0, f64::max)
            };
            let least = (0..m).map(|k| (off(k), k)).min_by(|a, b| a.0.total_cmp(&b.0));
            match least {
                Some((off, k)) if off <= slack => kept.remove(k),
                _ => break,
            };
        }
        for (k, from) in kept.iter().enumerate() {
            let to = kept[(k + 1) % kept.len()];
            left_out.extend((1..(to + n - from) % n).map(|i| (walk[(from + i) % n], wall + k)));
        }
        wall += kept.len();
        walks.push(kept.into_iter().map(|i| walk[i]).collect());
    }
    if left_out.is_empty() || !apart(&walks) { (outline.clone(), vec![]) } else { (Outline { walks }, left_out) }
}

impl Net {
    /// The faces over an outline. `still`: how far the others go up before each wall has a face, or
    /// nothing if all of them have one from the bottom.
    fn of(outline: &Outline, still: &[f64]) -> Option<Self> {
        if outline.walks.iter().map(Vec::len).sum::<usize>() > MOST {
            return None;
        }
        let Skeleton { nodes, mut faces } = skeleton(outline, still)?;
        let (mut walls, mut walks) = (Vec::with_capacity(faces.len()), Vec::new());
        for (walk, corners) in outline.walks.iter().enumerate() {
            let mut way = Vec::with_capacity(corners.len());
            for _ in corners {
                let wall = walls.len();
                let [from, to] = [faces[wall][0], faces[wall][1]];
                walls.push(([from, to], walk));
                way.push(from);
                let Some(still) = still.get(wall).filter(|still| **still > 0.0) else { continue };
                // The wall goes up to what has come along it until then, from its end to its
                // beginning. Whatever is above that, between two of these places, is a face.
                let face = std::mem::take(&mut faces[wall]);
                let is_on = |node: &usize| nodes[*node].far <= *still;
                way.extend(face[2..].iter().rev().filter(|node| is_on(node)));
                let mut above = vec![to];
                for node in face[2..].iter().chain([&from]) {
                    above.push(*node);
                    if is_on(node) {
                        let part = std::mem::replace(&mut above, vec![*node]);
                        faces.extend(Some(part).filter(|part| part.len() > 2));
                    }
                }
            }
            walks.push(way);
        }
        faces.retain(|face| face.len() > 2);
        let mut fixed = vec![false; nodes.len()];
        walls.iter().for_each(|([from, _], _)| fixed[*from] = true);
        Some(Self { nodes, fixed, walks, faces, walls })
    }

    /// The faces over an outline with gables at the ends of its ridges.
    fn with_gables(outline: &Outline, slopes: Slopes) -> Option<Self> {
        let net = Self::of(outline, &[])?;
        if slopes.gables == [0.0; 2] {
            return Some(net);
        }
        let ends = net.ends();
        // (Round a yard no ridge has to end. It goes round it as well.)
        if ends.is_empty() && slopes.gables == [1.0; 2] && outline.walks.len() == 1 {
            return None;
        }
        // The one that looks there most. (Of several that do so as much it is the first.)
        let looks = |end: &End| slopes.front.map_or(0.0, |front| dot(net.directions(end.wall)[1], front));
        let front = ends.iter().map(looks).enumerate().min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i);
        let mut still = vec![0.0; net.walls.len()];
        for (i, end) in ends.iter().enumerate() {
            let much = slopes.gables[usize::from(Some(i) != front)];
            still[end.wall] = if much < 1.0 { much * end.far } else { f64::INFINITY };
        }
        Self::of(outline, &still)
    }

    /// (Not every node is on a face. Of those that were drawn together only one is.)
    fn deepest(&self) -> f64 {
        self.faces.iter().flatten().map(|node| self.nodes[*node].far).fold(0.0, f64::max)
    }

    fn put(&mut self, node: Node) -> usize {
        self.nodes.push(node);
        self.fixed.push(false);
        self.nodes.len() - 1
    }

    /// The direction of a wall, and that to its left.
    fn directions(&self, wall: usize) -> [Vec2; 2] {
        let [a, b] = self.walls[wall].0.map(|i| self.nodes[i].at);
        let [x, y] = less(b, a);
        let [x, y] = [x, y].map(|at| at / x.hypot(y));
        [[x, y], [-y, x]]
    }

    /// The walls before and after one on the way round.
    fn neighbours(&self, wall: usize) -> [usize; 2] {
        let walk = self.walls[wall].1;
        let first = self.walls.partition_point(|(_, other)| *other < walk);
        let n = self.walls[first..].partition_point(|(_, other)| *other == walk);
        [n - 1, 1].map(|step| first + (wall - first + step) % n)
    }

    /// How far a place is from the wall below, if every wall has its face from the bottom. `None`
    /// if it is not inside.
    fn far(&self, p: Vec2) -> Option<f64> {
        let is_there = |face: &Vec<usize>| {
            let lines = || lines(face).map(|line| line.map(|node| self.nodes[node].at));
            let is_right =
                |[a, b]: &[Vec2; 2]| (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            lines().filter(is_right).count() % 2 == 1 || lines().any(|line| beside(p, line) < 1e-6)
        };
        let wall = self.faces.iter().position(is_there)?;
        let corner = self.nodes[self.walls[wall].0[0]].at;
        Some(dot(less(p, corner), self.directions(wall)[1]))
    }

    /// The walls at which ridges end, if every wall has its face from the bottom.
    fn ends(&self) -> Vec<End> {
        let end = |wall: usize| {
            let ([a, b], [along, inward]) = (self.walls[wall].0, self.directions(wall));
            // The walls beside it come to it, and go away from it.
            let [before, after] = self.neighbours(wall).map(|wall| self.directions(wall)[0]);
            let sines = [-dot(before, inward), dot(after, inward)];
            if sines.iter().any(|sin| *sin < ASLANT) {
                return None;
            }
            // How fast its face gets narrower if it goes up from it, and if it stays on it.
            let up: f64 = [before, after].iter().zip(sines).map(|(way, sin)| sin / (1.0 + dot(*way, along))).sum();
            let still: f64 = sines.iter().map(|sin| 1.0 / sin).sum();
            let long = self.apart(a, b);
            let [x, y] = less(after, before);
            let farther_in = |at: Vec2| self.far([at[0] + x / x.hypot(y) * RIDGE[0] * long, at[1] + y / x.hypot(y) * RIDGE[0] * long]);
            let is_level = |top: &Node| farther_in(top.at).is_some_and(|far| far >= top.far - RIDGE[0] * RIDGE[1] * long);
            // (Its top may be a line.)
            let top = self.faces[wall].iter().map(|node| self.nodes[*node].far).fold(0.0, f64::max);
            let mut tops = self.faces[wall].iter().map(|node| self.nodes[*node]).filter(|node| node.far > top - 0.01 * long);
            (top >= WHOLE * long / up && tops.any(|node| is_level(&node))).then_some(End { wall, far: long / still })
        };
        let ends: Vec<End> = (0..self.faces.len()).filter_map(end).collect();
        // Of two that have a corner in common it is the wider one.
        let is_widest = |end: &&End| !ends.iter().any(|other| other.far > end.far && self.neighbours(end.wall).contains(&other.wall));
        ends.iter().filter(is_widest).copied().collect()
    }

    /// Cuts every face where it is so far from its wall.
    fn cut(&mut self, far: f64) {
        // Nodes that are nearly as far away are on the line. Below it is -1, and above it 1.
        let side = |node: &Node| if (node.far - far).abs() < ASIDE { 0 } else { (node.far - far).signum() as i32 };
        let mut sides: Vec<i32> = self.nodes.iter().map(side).collect();
        let mut new: HashMap<[usize; 2], usize> = HashMap::new();
        for way in self.walks.iter_mut().chain(&mut self.faces) {
            let mut with = Vec::with_capacity(way.len() + 2);
            for [a, b] in lines(way) {
                with.push(a);
                if sides[a] * sides[b] < 0 {
                    let two = [a.min(b), a.max(b)];
                    with.push(*new.entry(two).or_insert_with(|| {
                        let [low, high] = two.map(|node| self.nodes[node]);
                        let node = between([low, high], (far - low.far) / (high.far - low.far));
                        self.nodes.push(Node { far, ..node });
                        self.fixed.push(false);
                        sides.push(0);
                        self.nodes.len() - 1
                    }));
                }
            }
            *way = with;
        }
        for mut face in std::mem::take(&mut self.faces) {
            // From a node on the line after which it goes up. Every part above the line is a face,
            // and the rest is one with straight ways between them.
            let up = lines(&face).position(|[a, b]| sides[a] == 0 && sides[b] > 0);
            let Some(first) = up else {
                self.faces.push(face);
                continue;
            };
            face.rotate_left(first);
            face.push(face[0]);
            let (mut low, mut high): (Vec<usize>, Vec<usize>) = (vec![], vec![]);
            for node in face {
                if sides[node] >= 0 {
                    high.push(node);
                }
                if sides[node] <= 0 {
                    low.push(node);
                    // (Two that follow each other on the line have nothing above them.)
                    let part = std::mem::replace(&mut high, if sides[node] == 0 { vec![node] } else { vec![] });
                    self.faces.extend(Some(part).filter(|part| part.len() > 2));
                }
            }
            low.pop();
            self.faces.push(low);
        }
        self.faces.retain(|face| face.len() > 2);
    }

    /// Puts a corner back into the wall that it was left out of.
    fn put_back(&mut self, corner: Corner, wall: usize) {
        let ([a, b], walk) = self.walls[wall];
        let (from, [along, _]) = (self.nodes[a].at, self.directions(wall));
        let x = |at: Vec2| dot(less(at, from), along);
        let way = &self.walks[walk];
        // From the beginning of the wall to its end, whatever has been put into it.
        let Some(first) = way.iter().position(|node| *node == a) else { return };
        let mut i = first;
        while way[(i + 1) % way.len()] != b && x(self.nodes[way[(i + 1) % way.len()]].at) < x(real(corner)) {
            i = (i + 1) % way.len();
        }
        let two = [way[i], way[(i + 1) % way.len()]];
        let [low, high] = two.map(|node| x(self.nodes[node].at));
        let part = if high > low { ((x(real(corner)) - low) / (high - low)).clamp(0.0, 1.0) } else { 0.0 };
        let far = between(two.map(|node| self.nodes[node]), part).far;
        let node = self.put(Node { at: real(corner), far });
        self.fixed[node] = true;
        insert(&mut self.walks[walk], two, &[node]);
        self.faces.iter_mut().for_each(|face| insert(face, two, &[node]));
    }

    /// Makes one place of two that a line shorter than `near` joins, the nearest first, and puts on
    /// a line what is nearer to it than [`ASIDE`]. If that is one of its ends, both are one place.
    /// What is on the outline stays on it, and its corners stay where they are.
    fn draw_together(&mut self, near: f64) {
        // (Every time there is a node less, or a line that ends where it only passed.)
        for _ in 0..4 * self.nodes.len() {
            let mut rank: Vec<u8> = self.fixed.iter().map(|fixed| 2 * u8::from(*fixed)).collect();
            self.walks.iter().flatten().for_each(|node| rank[*node] = rank[*node].max(1));
            let short = self.walks.iter().chain(&self.faces).flat_map(|way| lines(way)).map(|two| (two, near));
            let close = self.faces.iter().flat_map(|face| {
                let others = move |i: usize| face[i + 1..].iter().map(move |other| [face[i], *other]);
                (0..face.len()).flat_map(others).map(|two| (two, ASIDE))
            });
            let both = short.chain(close).filter(|([a, b], _)| a != b && rank[*a].min(rank[*b]) < 2);
            let both = both.map(|([a, b], near)| (self.apart(a, b), near, [a, b])).filter(|(long, near, _)| long < near);
            if let Some((_, _, [a, b])) = both.min_by(|a, b| a.0.total_cmp(&b.0)) {
                let (stays, goes) = if rank[b] > rank[a] { (b, a) } else { (a, b) };
                self.join(stays, goes, rank[stays] == rank[goes]);
                self.fall_apart(stays);
                continue;
            }
            let Some((node, line)) = self.beside_a_line(|node| rank[node] > 0) else { return };
            for way in self.walks.iter_mut().chain(&mut self.faces) {
                insert(way, line, &[node]);
                insert(way, [line[1], line[0]], &[node]);
            }
            self.fall_apart(node);
        }
    }

    fn apart(&self, a: usize, b: usize) -> f64 {
        let [x, y] = less(self.nodes[a].at, self.nodes[b].at);
        x.hypot(y)
    }

    /// A node and a line of the same face that it nearly lies on, between its ends. (What is on the
    /// outline already is not put on another wall.)
    fn beside_a_line(&self, is_outside: impl Fn(usize) -> bool) -> Option<(usize, [usize; 2])> {
        let is_wall = |line: [usize; 2]| self.walks.iter().flat_map(|walk| lines(walk)).any(|wall| wall == line);
        for face in &self.faces {
            for [a, b] in lines(face) {
                let line = [a, b].map(|node| self.nodes[node].at);
                let is_near = |node: &&usize| {
                    let is_at_end = [a, b].iter().any(|end| *end == **node || self.apart(*end, **node) < ASIDE);
                    !is_at_end && beside(self.nodes[**node].at, line) < ASIDE
                };
                if let Some(node) = face.iter().filter(is_near).find(|node| !is_outside(**node) || !is_wall([a, b])) {
                    return Some((*node, [a, b]));
                }
            }
        }
        None
    }

    /// Makes one of two nodes: between them, or where the first one is.
    fn join(&mut self, stays: usize, goes: usize, between_them: bool) {
        let [one, other] = [stays, goes].map(|node| self.nodes[node]);
        self.nodes[stays] = match between_them {
            true => between([one, other], 0.5),
            // The foot of a roof stays on its wall. The end of a ridge goes up to its top.
            false if one.far == 0.0 => one,
            false => Node { far: one.far.max(other.far), ..one },
        };
        for way in self.walks.iter_mut().chain(&mut self.faces) {
            way.iter_mut().filter(|node| **node == goes).for_each(|node| *node = stays);
            way.dedup();
            while way.len() > 1 && way.first() == way.last() {
                way.pop();
            }
        }
    }

    /// A face that comes to a node twice is two. And what has only two corners is none: the faces
    /// on both sides of it meet.
    fn fall_apart(&mut self, node: usize) {
        let mut parts = Vec::new();
        for face in &mut self.faces {
            let twice: Vec<usize> = (0..face.len()).filter(|i| face[*i] == node).collect();
            if let [first, .., last] = twice[..] {
                parts.push(face.drain(first..last).collect::<Vec<_>>());
            }
        }
        self.faces.extend(parts);
        self.faces.retain(|face| face.len() > 2);
    }

    /// In whole steps. `high`: how high the roof is where it is so far from the walls.
    fn rounded(&self, high: impl Fn(f64) -> f64) -> (Outline, Roof) {
        let round = |node: usize| {
            let Node { at, far } = self.nodes[node];
            (at.map(|at| at.round() as i32), high(far).round() as i16)
        };
        let corners: Vec<usize> = self.walks.iter().flatten().copied().collect();
        let mut numbers: HashMap<usize, u16> = HashMap::new();
        for (i, node) in corners.iter().enumerate() {
            numbers.entry(*node).or_insert(i as u16);
        }
        let mut roof = Roof { rises: corners.iter().map(|node| round(*node).1).collect(), ..Roof::default() };
        for face in &self.faces {
            for node in face {
                let number = *numbers.entry(*node).or_insert_with(|| {
                    let ([x, y], z) = round(*node);
                    roof.nodes.push([x as i16, y as i16, z]);
                    (corners.len() + roof.nodes.len() - 1) as u16
                });
                roof.ways.push(number);
            }
            roof.ends.push(roof.ways.len() as u16);
            roof.faces.push(roof.ends.len() as u16);
        }
        let walk = |walk: &Vec<usize>| walk.iter().map(|node| round(*node).0).collect();
        (Outline { walks: self.walks.iter().map(walk).collect() }, roof)
    }
}
