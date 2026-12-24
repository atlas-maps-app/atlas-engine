//! Outlines as they are mapped, made into outlines out of which a mesh can be made.
//!
//! Most are as they should be. Those that cross or touch themselves or each other are cut where
//! they do ([`union`]): what lies inside an odd number of them is the building. That may be several
//! pieces. Each is outlined so that its inside is always on the left and hangs together.

use crate::union;
use atlas_buildings::CORNERS;
use atlas_geo::{Areas, Place};

/// Steps to the east and to the north.
pub type Corner = [i32; 2];

/// What is not wider than this many steps comes of rounding: nobody built it, and nobody sees it.
const THIN: f64 = 2.0;
/// So far from each other are walls that were cut along the same line, at most.
const NEAR: i32 = 2;

/// A piece of a building: the way round it, against the clock, then those round its holes, with
/// the clock. No two of these ways touch. One may touch itself with a corner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outline {
    pub walks: Vec<Vec<Corner>>,
}

/// What has become of the outlines of a building.
#[derive(Debug, PartialEq, Eq)]
pub struct Clean {
    pub pieces: Vec<Outline>,
    /// Whether they crossed or touched, and had to be cut.
    pub cut: bool,
    /// Pieces that were too thin.
    pub thin: u32,
}

/// Twice the area of the triangle `a`, `b`, `c`: above 0 if it goes against the clock.
pub fn side(a: Corner, b: Corner, c: Corner) -> i64 {
    let of = |p: Corner| [i64::from(p[0]) - i64::from(a[0]), i64::from(p[1]) - i64::from(a[1])];
    let ([bx, by], [cx, cy]) = (of(b), of(c));
    bx * cy - cx * by
}

/// The edges of a ring.
pub fn edges(ring: &[Corner]) -> impl Iterator<Item = [Corner; 2]> + '_ {
    (0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()]])
}

/// Twice the area that a ring goes round, above 0 if it does so against the clock.
pub fn area(ring: &[Corner]) -> i64 {
    edges(ring).map(|[a, b]| side(ring[0], a, b)).sum()
}

impl Outline {
    /// Twice its area.
    pub fn area(&self) -> i64 {
        self.walks.iter().map(|walk| area(walk)).sum()
    }

    /// How long all its walls are.
    pub fn walls(&self) -> f64 {
        let long = |[a, b]: [Corner; 2]| (f64::from(b[0]) - f64::from(a[0])).hypot(f64::from(b[1]) - f64::from(a[1]));
        self.walks.iter().flat_map(|walk| edges(walk)).map(long).sum()
    }

    /// How wide it is if it is a strip: as much as twice its area over the way round it.
    pub fn wide(&self) -> f64 {
        self.area() as f64 / self.walls()
    }
}

/// Makes pieces out of rings. (An error comes from outlines that cross more often than any does
/// that somebody mapped, and from a piece with more corners than anybody makes triangles of.)
pub fn clean(rings: Vec<Vec<Corner>>) -> Result<Clean, String> {
    let round = |ring: &Vec<Corner>| ring.len() > 3 || matches!(ring[..], [a, b, c] if side(a, b, c) != 0);
    let rings: Vec<Vec<Corner>> = rings.into_iter().map(without_repeated).filter(round).collect();
    let cut = !apart(&rings);
    let walks = if cut { traced(around(&[odd(&rings)?])?)? } else { turned(rings) };
    let (pieces, thin) = finished(walks)?;
    Ok(Clean { pieces, cut, thin })
}

/// Pieces out of the ways round them, and how many of them were too thin.
fn finished(walks: Vec<Vec<Corner>>) -> Result<(Vec<Outline>, u32), String> {
    let mut pieces = grouped(walks);
    let all = pieces.len();
    pieces.iter_mut().for_each(without_straight);
    pieces.retain(|piece| piece.wide() > THIN);
    let thin = all - pieces.len();
    // (Wherever two outlines cross both get a corner more.)
    if pieces.iter().any(|piece| piece.walks.iter().map(Vec::len).sum::<usize>() > CORNERS) {
        return Err("an outline with more corners than any building has".into());
    }
    Ok((pieces, thin as u32))
}

/// All ways round several pieces.
fn rings(pieces: &[Outline]) -> impl Iterator<Item = &Vec<Corner>> {
    pieces.iter().flat_map(|piece| &piece.walks)
}

/// Twice the area of several pieces.
pub fn size(pieces: &[Outline]) -> i64 {
    pieces.iter().map(Outline::area).sum()
}

/// No corner follows itself.
fn without_repeated(mut ring: Vec<Corner>) -> Vec<Corner> {
    ring.dedup();
    while ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
    ring
}

/// Whether two edges have a place in common.
fn meet([a, b]: [Corner; 2], [c, d]: [Corner; 2]) -> bool {
    let within = |[a, b]: [Corner; 2], p: Corner| (0..2).all(|i| (a[i].min(b[i])..=a[i].max(b[i])).contains(&p[i]));
    let (from, to) = (side(a, b, c).signum(), side(a, b, d).signum());
    let (begin, end) = (side(c, d, a).signum(), side(c, d, b).signum());
    from * to < 0 && begin * end < 0
        || from == 0 && within([a, b], c)
        || to == 0 && within([a, b], d)
        || begin == 0 && within([c, d], a)
        || end == 0 && within([c, d], b)
}

/// Whether no edge touches another one, but for those that follow each other.
pub fn apart(rings: &[Vec<Corner>]) -> bool {
    let mut all: Vec<(usize, usize, [Corner; 2])> = Vec::new();
    for (ring, corners) in rings.iter().enumerate() {
        all.extend(edges(corners).enumerate().map(|(i, edge)| (ring, i, edge)));
    }
    // From west to east. Each is compared with those that begin before it ends.
    let west = |[a, b]: &[Corner; 2]| a[0].min(b[0]);
    all.sort_unstable_by_key(|(.., edge)| west(edge));
    all.iter().enumerate().all(|(k, &(ring, i, one))| {
        let east = one[0][0].max(one[1][0]);
        all[k + 1..].iter().take_while(|(.., other)| west(other) <= east).all(|&(other_ring, j, other)| {
            // (Whoever turns back at a corner and goes along the same edge again comes to the end
            // of it, or to that of the edge before it.)
            let n = rings[ring].len();
            let follows = ring == other_ring && ((i + 1) % n == j || (j + 1) % n == i);
            follows || !meet(one, other)
        })
    })
}

/// Whether a place is inside of a ring. It is given in half steps, and lies on none of its edges.
pub fn holds(ring: &[Corner], [x, y]: [i64; 2]) -> bool {
    let beyond = |[a, b]: &[Corner; 2]| {
        let ([ax, ay], [bx, by]) = (a.map(|at| 2 * i64::from(at)), b.map(|at| 2 * i64::from(at)));
        (ay > y) != (by > y) && (((bx - ax) * (y - ay) - (x - ax) * (by - ay)) > 0) == (by > ay)
    };
    edges(ring).filter(beyond).count() % 2 == 1
}

/// The middle of the first edge, in half steps.
fn middle(ring: &[Corner]) -> [i64; 2] {
    [0, 1].map(|i| i64::from(ring[0][i]) + i64::from(ring[1][i]))
}

/// Rings that do not touch, turned so that what is inside an odd number of them is on their left.
fn turned(mut rings: Vec<Vec<Corner>>) -> Vec<Vec<Corner>> {
    let around = |ring: &Vec<Corner>| rings.iter().filter(|other| *other != ring && holds(other, middle(ring))).count();
    let turn: Vec<bool> = rings.iter().map(|ring| (around(ring) % 2 == 0) != (area(ring) > 0)).collect();
    rings.iter_mut().zip(turn).filter(|(_, turn)| *turn).for_each(|(ring, _)| ring.reverse());
    rings
}

/// Rings as something to make one area of: what is inside an odd number of them.
fn odd<'a>(rings: impl IntoIterator<Item = &'a Vec<Corner>>) -> Result<Areas, String> {
    let (mut places, mut ends) = (Vec::new(), Vec::new());
    for ring in rings {
        // On the map everything is in whole steps as well, and there are more of them than here.
        let ring = ring.iter().map(|[x, y]| Place::new(*y, *x)).collect::<Option<Vec<Place>>>();
        places.extend(ring.ok_or("a corner that is far away")?);
        ends.push(places.len() as u32);
    }
    let all = if ends.is_empty() { vec![] } else { vec![ends.len() as u32] };
    Ok(Areas::new(places, ends, all).ok_or("rings of less than three corners")?)
}

/// The edges round what lies in any of several areas. It is on their left.
fn around(all: &[Areas]) -> Result<Vec<[Corner; 2]>, String> {
    let one = union(all)?;
    let ring = |ring: &[Place]| edges(&ring.iter().map(|p| [p.lon(), p.lat()]).collect::<Vec<_>>()).collect::<Vec<_>>();
    Ok(one.rings().flat_map(ring).collect())
}

/// The ways along edges that cross nowhere. Where several meet, each goes on with the one that has
/// the same part of the inside on its left. (An error if edges lie on each other: then two ways go
/// on with the same one, and another one is not gone along at all.)
pub fn traced(mut all: Vec<[Corner; 2]>) -> Result<Vec<Vec<Corner>>, String> {
    all.sort_unstable();
    let next = |[from, at]: [Corner; 2]| {
        let first = all.partition_point(|edge| edge[0] < at);
        let leaving = || (first..all.len()).take_while(|i| all[*i][0] == at);
        // The first one on the way round this place, with the clock, from where it came. (Whoever
        // goes back the same way has gone all the way round.)
        leaving().min_by(|i, j| {
            let half = |to: Corner| if to == from { 2 } else { side(at, from, to).signum() };
            let (a, b) = (all[*i][1], all[*j][1]);
            half(a).cmp(&half(b)).then(0.cmp(&side(at, b, a)))
        })
    };
    let mut used = vec![false; all.len()];
    let mut walks = Vec::new();
    for first in 0..all.len() {
        let (mut walk, mut i) = (Vec::new(), first);
        while !std::mem::replace(&mut used[i], true) {
            walk.push(all[i][0]);
            i = next(all[i]).ok_or("an outline that ends")?;
        }
        if i != first {
            return Err("ways that run into each other".into());
        }
        if !walk.is_empty() {
            walks.push(walk);
        }
    }
    Ok(walks)
}

/// How far the walls of two go along each other, in steps: where they are no farther from each other
/// than rounding puts them.
pub fn beside(one: &[Outline], other: &[Outline]) -> f64 {
    fn all(pieces: &[Outline]) -> impl Iterator<Item = [Corner; 2]> + '_ {
        rings(pieces).flat_map(|ring| edges(ring))
    }
    all(one).map(|one| all(other).map(|other| along(one, other)).sum::<f64>()).sum()
}

/// How much of the second edge goes along the first one.
fn along([a, b]: [Corner; 2], [c, d]: [Corner; 2]) -> f64 {
    let is_far = |k: usize| a[k].max(b[k]) + NEAR < c[k].min(d[k]) || c[k].max(d[k]) + NEAR < a[k].min(b[k]);
    if is_far(0) || is_far(1) {
        return 0.0;
    }
    let way = |from: Corner, to: Corner| [0, 1].map(|k| f64::from(to[k] - from[k]));
    let [x, y] = way(a, b);
    let long = x.hypot(y);
    // How far along the first edge a place is, and how far beside it.
    let at = |p: Corner| {
        let [px, py] = way(a, p);
        [(px * x + py * y) / long, (py * x - px * y) / long]
    };
    let ([from, off_from], [to, off_to]) = (at(c), at(d));
    if from == to {
        return 0.0;
    }
    let [begin, end] = [0.0, long].map(|end| ((end - from) / (to - from)).clamp(0.0, 1.0));
    let is_near = |t: f64| (off_from + t * (off_to - off_from)).abs() <= f64::from(NEAR);
    let [x, y] = way(c, d);
    if is_near(begin) && is_near(end) { (end - begin).abs() * x.hypot(y) } else { 0.0 }
}

/// Whether two are so far from each other that they have nothing in common, whatever they look like.
/// (Most of those that are asked are, and to look closer takes long.)
fn are_apart(one: &[Outline], other: &[Outline]) -> bool {
    let reach = |pieces: &[Outline], k: usize| {
        let at = || rings(pieces).flatten().map(|corner| corner[k]);
        [at().min().unwrap_or(0), at().max().unwrap_or(0)]
    };
    let is_beyond = |k: usize| {
        let ([from, to], [begin, end]) = (reach(one, k), reach(other, k));
        to <= begin || end <= from
    };
    is_beyond(0) || is_beyond(1)
}

/// Twice the area that two have in common, each made of pieces.
pub fn common(one: &[Outline], other: &[Outline]) -> Result<i64, String> {
    if are_apart(one, other) {
        return Ok(0);
    }
    let both = around(&[odd(rings(one))?, odd(rings(other))?])?;
    let all: i64 = both.into_iter().map(|[a, b]| side([0; 2], a, b)).sum();
    Ok(size(one) + size(other) - all)
}

/// What is left of pieces where others are not.
pub fn without(pieces: &[Outline], others: &[&[Outline]]) -> Result<Vec<Outline>, String> {
    let others: Vec<_> = others.iter().filter(|other| !are_apart(pieces, other)).collect();
    let corners = rings(pieces).chain(others.iter().flat_map(|other| rings(other))).flatten();
    let far = 1 + corners.flatten().map(|at| at.abs()).max().unwrap_or(0);
    // Everything in a large square but the pieces, and the others with it. The rest of the square
    // is what is left, so it has the same edges, the other way round.
    let square = vec![[-far, -far], [far, -far], [far, far], [-far, far]];
    let mut all = vec![odd(std::iter::once(&square).chain(rings(pieces)))?];
    for other in others {
        all.push(odd(rings(other))?);
    }
    let left = around(&all)?.into_iter().filter(|[a, _]| !square.contains(a)).map(|[a, b]| [b, a]);
    Ok(finished(traced(left.collect())?)?.0)
}

/// Every way round an outside with those round the holes in it.
pub fn grouped(walks: Vec<Vec<Corner>>) -> Vec<Outline> {
    let (outer, holes): (Vec<_>, Vec<_>) = walks.into_iter().partition(|walk| area(walk) > 0);
    let mut pieces: Vec<Outline> = outer.into_iter().map(|walk| Outline { walks: vec![walk] }).collect();
    for hole in holes {
        // The smallest one around it.
        let around = pieces.iter_mut().filter(|piece| holds(&piece.walks[0], middle(&hole)));
        if let Some(piece) = around.min_by_key(|piece| area(&piece.walks[0])) {
            piece.walks.push(hole);
        }
    }
    pieces
}

/// Leaves out corners at which a walk goes straight on.
fn without_straight(piece: &mut Outline) {
    for walk in &mut piece.walks {
        let n = walk.len();
        let bent = |i: &usize| side(walk[(i + n - 1) % n], walk[*i], walk[(i + 1) % n]) != 0;
        *walk = (0..n).filter(bent).map(|i| walk[i]).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(from: i32, size: i32) -> Vec<Corner> {
        vec![[from, from], [from + size, from], [from + size, from + size], [from, from + size]]
    }

    fn cleaned(rings: Vec<Vec<Corner>>) -> Clean {
        clean(rings).unwrap()
    }

    #[test]
    fn a_good_outline_stays_as_it_is() {
        let one = |walks: Vec<Vec<Corner>>| Clean { pieces: vec![Outline { walks }], cut: false, thin: 0 };
        assert_eq!(cleaned(vec![square(0, 9)]), one(vec![square(0, 9)]));
        let turned = || square(0, 9).into_iter().rev().collect::<Vec<_>>();
        assert_eq!(cleaned(vec![turned()]), one(vec![square(0, 9)]), "whichever way round it goes");
        // What does nothing goes: corners that are there twice, and those where it goes straight
        // on.
        let much = vec![[0, 0], [0, 0], [4, 0], [5, 0], [9, 0], [9, 9], [9, 9], [9, 9], [0, 9], [0, 1], [0, 0]];
        let few = cleaned(vec![much]);
        assert_eq!(few.pieces[0].walks[0], square(0, 9));
        assert!(!few.cut);
        // Holes go the other way round.
        let mut hole = square(3, 3);
        hole.reverse();
        assert_eq!(cleaned(vec![square(0, 9), square(3, 3)]), one(vec![square(0, 9), hole.clone()]));
        assert_eq!(cleaned(vec![square(3, 3), turned()]), one(vec![square(0, 9), hole]), "in any order");
        assert_eq!(cleaned(vec![]).pieces, []);
        // There is nothing inside of a line.
        for line in [vec![[1, 1]], vec![[1, 1], [5, 5]], vec![[1, 1], [5, 5], [3, 3]], vec![[1, 1], [5, 5], [6, 6], [2, 2]]] {
            assert_eq!(cleaned(vec![line.clone()]).pieces, []);
            assert_eq!(cleaned(vec![square(0, 9), line]).pieces, [Outline { walks: vec![square(0, 9)] }]);
        }
    }

    #[test]
    fn what_stands_in_a_yard_is_a_piece_of_its_own() {
        // Five squares in each other, and another two in the outermost yard.
        let nested = [40, 32, 24, 16, 8].map(|size| square(50 - size, 2 * size));
        for apart in [vec![], vec![square(19, 5), square(75, 6)]] {
            let mut rings = [&nested[..], &apart].concat();
            rings.rotate_left(3);
            let Clean { pieces, cut, thin } = cleaned(rings);
            assert_eq!((pieces.len(), cut, thin), (3 + apart.len(), false, 0));
            let mut areas: Vec<(i64, usize)> = pieces.iter().map(|piece| (piece.area() / 2, piece.walks.len())).collect();
            areas.sort_unstable_by_key(|(area, _)| -area);
            assert_eq!(areas[..3], [(80 * 80 - 64 * 64, 2), (48 * 48 - 32 * 32, 2), (16 * 16, 1)]);
            assert!(areas[3..].iter().all(|(_, walks)| *walks == 1));
        }
        // It is the same if they touch: the inner one fills the corner of the yard.
        let Clean { pieces, cut, .. } = cleaned(vec![square(0, 90), square(10, 60), square(10, 30)]);
        assert!(cut);
        assert_eq!(pieces.len(), 1, "it hangs together with what is around the yard");
        assert_eq!(pieces[0].area() / 2, 90 * 90 - 60 * 60 + 30 * 30);
    }

    #[test]
    fn walls_that_go_along_each_other() {
        let one = |ring: Vec<Corner>| cleaned(vec![ring]).pieces;
        let box_at = |x: i32, y: i32, w: i32, h: i32| one(vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]]);
        let house = box_at(0, 0, 100, 200);
        // On its east side, in the middle of it, over a corner of it, and round it.
        for (other, long) in [
            (box_at(100, 50, 70, 40), 40.0),
            (box_at(102, 50, 70, 40), 40.0),
            (box_at(103, 50, 70, 40), 0.0),
            (box_at(98, 50, 70, 40), 40.0),
            (box_at(100, 150, 70, 90), 50.0),
            (box_at(100, -50, 70, 300), 200.0),
            (box_at(200, 0, 70, 90), 0.0),
            (box_at(40, 200, 10, 90), 10.0),
            (one(vec![[100, 0], [200, 0], [200, 300], [0, 300], [0, 200], [100, 200]]), 300.0),
        ] {
            for far in [beside(&house, &other), beside(&other, &house)] {
                assert!((far - long).abs() < 1e-9, "{far} along {other:?}");
            }
        }
        // A wall that goes away from it, and one that is askew by one step, which comes of rounding.
        assert_eq!(beside(&house, &one(vec![[100, 20], [130, 0], [150, 180]])), 0.0);
        let askew = beside(&house, &one(vec![[101, 20], [150, 0], [150, 180], [100, 180]]));
        assert!((askew - 160.0).abs() < 0.01, "{askew}");
        // A round tower stands in a house, and what is left of that goes along all of it.
        let around = (0..40).map(|i| (f64::from(i) * 0.157).sin_cos());
        let tower = one(around.map(|(y, x)| [50.0 + 30.0 * x, 60.0 + 30.0 * y].map(|at| at.round() as i32)).collect());
        let left = without(&house, &[&tower]).unwrap();
        let around: f64 = edges(&tower[0].walks[0]).map(|[a, b]| f64::from(b[0] - a[0]).hypot(f64::from(b[1] - a[1]))).sum();
        let far = beside(&left, &tower);
        assert!((far / around - 1.0).abs() < 0.3 && around > 180.0, "{far} of {around}");
    }

    #[test]
    fn outlines_that_touch_are_one_way_round_or_two() {
        // The yard touches the wall in a corner.
        let yard = vec![[0, 5], [4, 3], [4, 7]];
        let Clean { pieces, cut, .. } = cleaned(vec![square(0, 10), yard]);
        assert!(cut);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].walks.len(), 1, "one way round both");
        assert_eq!(pieces[0].walks[0].iter().filter(|p| **p == [0, 5]).count(), 2);
        assert_eq!(pieces[0].walks[0].len(), 8);
        // Two that touch in a corner are two, and each has it once.
        let Clean { pieces, cut, .. } = cleaned(vec![square(0, 10), square(10, 10)]);
        assert!(
            cut && pieces.len() == 2 && pieces.iter().all(|piece| piece.walks == [piece.walks[0].clone()] && piece.walks[0].len() == 4)
        );
        // One that touches its own wall from outside is one, and the wall goes straight on.
        let bites = vec![[0, 0], [90, 0], [90, 90], [30, 90], [40, 20], [50, 80], [80, 80], [80, 20], [0, 20]];
        let Clean { pieces, cut, .. } = cleaned(vec![bites.clone()]);
        assert!(cut);
        assert_eq!(pieces, [Outline { walks: vec![bites] }]);
        // Two that touch along a wall are one.
        let Clean { pieces, .. } = cleaned(vec![square(0, 10), vec![[10, 0], [20, 0], [20, 10], [10, 10]]]);
        assert_eq!(pieces, [Outline { walks: vec![vec![[0, 0], [20, 0], [20, 10], [0, 10]]] }]);
    }

    #[test]
    fn what_comes_of_rounding_is_no_building() {
        let strip = |wide: i32| vec![[0, 0], [1000, 0], [1000, wide], [0, wide]];
        for (wide, pieces) in [(1, 0), (2, 0), (3, 1), (10, 1)] {
            let clean = cleaned(vec![strip(wide)]);
            assert_eq!((clean.pieces.len(), clean.thin as usize), (pieces, 1 - pieces), "{wide} steps");
        }
        // Not wide either, but short: a column.
        assert_eq!(cleaned(vec![square(0, 5)]).pieces.len(), 1);
        // A corner that lies a step beyond the wall across leaves a splinter there.
        let clean = cleaned(vec![vec![[0, 0], [1000, 0], [1000, 500], [400, -1]]]);
        assert!(clean.cut && clean.pieces.len() == 1 && clean.thin == 1, "{clean:?}");
    }

    #[test]
    fn what_two_have_in_common_and_what_is_left_of_one() {
        // Boxes over each other, on a grid of 12 by 12 squares whose sides are 5 steps long. What
        // is in an odd number of them can be counted.
        let mut seed = 30u64;
        let mut next = |n: i32| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            ((seed >> 40) as i32).rem_euclid(n)
        };
        let mut left = 0;
        for _ in 0..3000 {
            let mut some = |n: i32| -> Vec<[i32; 4]> {
                (0..n).map(|_| [next(11), next(11)].map(|at| [at, at + 1 + next(12 - at)]).concat().try_into().unwrap()).collect()
            };
            let all = [some(3), some(2), some(1)];
            let pieces = all.clone().map(|boxes| {
                let ring = |[w, e, s, n]: [i32; 4]| [[w, s], [e, s], [e, n], [w, n]].map(|p| p.map(|at| 5 * at - 30)).to_vec();
                cleaned(boxes.into_iter().map(ring).collect()).pieces
            });
            let squares = || (0..12).flat_map(|x| (0..12).map(move |y| [x, y]));
            let is_in = |[x, y]: [i32; 2], boxes: &[[i32; 4]]| {
                boxes.iter().filter(|[w, e, s, n]| (*w..*e).contains(&x) && (*s..*n).contains(&y)).count() % 2 == 1
            };
            let count = |is_one: &dyn Fn([i32; 2]) -> bool| 50 * squares().filter(|at| is_one(*at)).count() as i64;
            let [one, two, three] = &all;
            assert_eq!(common(&pieces[0], &pieces[1]).unwrap(), count(&|at| is_in(at, one) && is_in(at, two)), "{all:?}");
            let rest = without(&pieces[0], &[&pieces[1], &pieces[2]]).unwrap();
            assert_eq!(size(&rest), count(&|at| is_in(at, one) && !is_in(at, two) && !is_in(at, three)), "{all:?}");
            // It is what is left, and not something else that is as large.
            for at in squares() {
                let middle = at.map(|at| i64::from(2 * (5 * at - 30) + 5));
                let here = rest.iter().flat_map(|piece| &piece.walks).filter(|walk| holds(walk, middle)).count() % 2 == 1;
                assert_eq!(here, is_in(at, one) && !is_in(at, two) && !is_in(at, three), "{at:?} of {all:?}");
            }
            left += usize::from(!rest.is_empty());
        }
        assert!(left > 2000);
    }

    #[test]
    fn no_piece_has_more_corners_than_may_be_cut_at_once() {
        // Triangles across one side of a square. Each cuts a notch of four corners into it.
        let square = |n: i32| vec![[0, 0], [8 * n, 0], [8 * n, 90], [0, 90]];
        let triangle = |i: i32| vec![[8 * i + 4, -5], [8 * i + 6, 5], [8 * i + 2, 5]];
        for (n, is_one) in [(2499, true), (2500, false), (3300, false)] {
            let triangles: Vec<Vec<Corner>> = (0..n).map(triangle).collect();
            // (There are no more corners before than one piece may have.)
            assert!(4 + 3 * n as usize <= CORNERS);
            let clean = clean([vec![square(n)], triangles.clone()].concat());
            assert_eq!(clean.as_ref().ok().map(|clean| size(&clean.pieces)), is_one.then_some(2 * (8 * 90 - 15) * i64::from(n)), "{n}");
            // The same if they are parts, and the square what they leave.
            let part = |walk: Vec<Corner>| Outline { walks: vec![walk] };
            let parts: Vec<Outline> = triangles.into_iter().map(part).collect();
            let rest = without(&[part(square(n))], &[&parts]);
            assert_eq!(rest.ok().map(|rest| size(&rest)), is_one.then_some(2 * (8 * 90 - 15) * i64::from(n)), "{n}");
        }
    }

    #[test]
    fn outlines_that_cross_everywhere_are_refused() {
        // Two combs of 2000 teeth, one across the other: four million crossings.
        let comb = |across: bool| -> Vec<Corner> {
            let teeth = (0..2000).flat_map(|i| [[8 * i, 0], [8 * i + 4, 16_000]]).chain([[17_000, -8], [-8, -8]]);
            teeth.map(|[x, y]| if across { [y, x] } else { [x, y] }).collect()
        };
        assert!(clean(vec![comb(false), comb(true)]).is_err());
    }
}
