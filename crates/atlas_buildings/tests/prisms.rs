//! Outlines with a flat roof, as meshes: judged in whole numbers, where volumes and areas are
//! exact, and by asking on both sides of every triangle what is there.
#![forbid(unsafe_code)]

use atlas_buildings::triangles::{cut, room, side};
use atlas_buildings::{Link, Mesh, Solid, Vertex, Why, steps};
use atlas_measure::{AllocScope, CountingAlloc};
use std::cell::Cell;
use std::collections::HashMap;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

type Corner = [i16; 2];

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// From 0 to `n` - 1.
    fn below(&mut self, n: i32) -> i32 {
        (self.next() % n as u64) as i32
    }
}

/// An outline: its ways round, one after the other.
#[derive(Clone, Debug, Default)]
struct Outline {
    corners: Vec<Corner>,
    ends: Vec<u16>,
}

impl Outline {
    fn of(walks: &[&[Corner]]) -> Self {
        let mut all = Self::default();
        for walk in walks {
            all.corners.extend(*walk);
            all.ends.push(all.corners.len() as u16);
        }
        all
    }

    fn walks(&self) -> impl Iterator<Item = &[Corner]> {
        (0..self.ends.len()).map(|i| &self.corners[if i == 0 { 0 } else { usize::from(self.ends[i - 1]) }..usize::from(self.ends[i])])
    }

    fn edges(&self) -> impl Iterator<Item = [Corner; 2]> {
        self.walks().flat_map(|walk| (0..walk.len()).map(|i| [walk[i], walk[(i + 1) % walk.len()]]))
    }

    /// Twice its area: holes go the other way round.
    fn area(&self) -> i64 {
        self.edges().map(|[a, b]| i64::from(a[0]) * i64::from(b[1]) - i64::from(b[0]) * i64::from(a[1])).sum()
    }

    /// Whether a place is inside, by the number of edges to the east of it.
    fn holds(&self, [x, y]: [f64; 2]) -> bool {
        let beyond = |[a, b]: &[Corner; 2]| {
            let ([ax, ay], [bx, by]) = (a.map(f64::from), b.map(f64::from));
            (ay > y) != (by > y) && x < ax + (y - ay) / (by - ay) * (bx - ax)
        };
        self.edges().filter(beyond).count() % 2 == 1
    }

    fn mesh(&self, bottom: i16, top: i16, floor: bool) -> Result<(Vec<Vertex>, Vec<u16>), Why> {
        let (n, holes) = (self.corners.len(), self.ends.len() - 1);
        let mut vertices = vec![Vertex::default(); (2 + usize::from(floor)) * n];
        let mut indices = vec![0; 3 * (2 * n + (1 + usize::from(floor)) * (n + 2 * holes - 2))];
        let mut links = vec![Link::default(); room(n, self.ends.len())];
        let mut mesh = Mesh::new(&mut vertices, &mut indices);
        mesh.add(&Solid::prism(&self.corners, &self.ends, bottom, top), 0, floor, &mut links)?;
        // Not one more than there is room for.
        assert_eq!((mesh.vertices().len(), mesh.indices().len()), (vertices.len(), indices.len()));
        Ok((vertices, indices))
    }

    /// Everything that a mesh of it has to be.
    fn judge(&self) {
        let (bottom, top) = (-7, 300);
        let (vertices, indices) = self.mesh(bottom, top, true).unwrap_or_else(|why| panic!("{why:?}: {self:?}"));
        let triangles: Vec<[Vertex; 3]> = indices.chunks_exact(3).map(|three| [0, 1, 2].map(|i| vertices[usize::from(three[i])])).collect();
        // Closed: whoever goes along an edge in one triangle comes back along it in another.
        let mut ways: HashMap<[[i16; 3]; 2], i32> = HashMap::new();
        for three in &triangles {
            for i in 0..3 {
                let (a, b) = (three[i].at, three[(i + 1) % 3].at);
                assert_ne!(a, b);
                *ways.entry([a, b]).or_default() += 1;
                *ways.entry([b, a]).or_default() -= 1;
            }
        }
        assert!(ways.values().all(|n| *n == 0), "open: {self:?}");
        // What is in it, six times: a pyramid from one point to every triangle. Of the roof and the
        // floor twice the area.
        let (mut volume, mut roof, mut ground) = (0i128, 0, 0);
        for three in &triangles {
            let [a, b, c] = three.map(|v| v.at.map(i128::from));
            volume += a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2]) + a[2] * (b[0] * c[1] - b[1] * c[0]);
            let [ab, ac] = [b, c].map(|p| [0, 1, 2].map(|i| p[i] - a[i]));
            let across = [ab[1] * ac[2] - ab[2] * ac[1], ab[2] * ac[0] - ab[0] * ac[2], ab[0] * ac[1] - ab[1] * ac[0]];
            let length = across.iter().map(|x| (x * x) as f64).sum::<f64>().sqrt();
            assert!(length > 0.0, "a triangle that is none: {self:?}");
            if a[2] == b[2] && b[2] == c[2] {
                // Those of the roof go against the clock, those of the floor with it: since every
                // edge between them goes both ways, no two of them cover the same place.
                *if a[2] == i128::from(top) { &mut roof } else { &mut ground } += across[2];
                assert!((across[2] > 0) == (a[2] == i128::from(top)), "a triangle turned over: {self:?}");
            }
            // The normal of the first corner says where it looks, to a degree.
            let looks = unpack(three[0].normal);
            let turned = (0..3).map(|i| across[i] as f64 / length * looks[i]).sum::<f64>().clamp(-1.0, 1.0).acos().to_degrees();
            assert!(turned < 1.0, "{turned} degrees: {self:?}");
            // Outside it is outside, and inside inside.
            let middle = [0, 1, 2].map(|i| (a[i] + b[i] + c[i]) as f64 / 3.0);
            for (step, inside) in [(1e-6, false), (-1e-6, true)] {
                let p: [f64; 3] = std::array::from_fn(|i| middle[i] + step * across[i] as f64 / length);
                let within = f64::from(bottom) < p[2] && p[2] < f64::from(top) && self.holds([p[0], p[1]]);
                assert_eq!(within, inside, "at {p:?}: {self:?}");
            }
        }
        let area = i128::from(self.area());
        assert_eq!((roof, ground), (area, -area), "{self:?}");
        assert_eq!(volume, 3 * area * i128::from(top - bottom), "{self:?}");
        // Without the floor the rest is as it was.
        let (some, fewer) = self.mesh(bottom, top, false).unwrap();
        assert_eq!((&vertices[..some.len()], &indices[..fewer.len()]), (&some[..], &fewer[..]));
    }
}

/// The direction that two numbers mean.
fn unpack([x, y]: [i8; 2]) -> [f64; 3] {
    let (x, y) = (f64::from(x) / 127.0, f64::from(y) / 127.0);
    let z = 1.0 - x.abs() - y.abs();
    let fold = |a: f64, b: f64| if z >= 0.0 { a } else { (1.0 - b.abs()).copysign(a) };
    let (x, y) = (fold(x, y), fold(y, x));
    let length = (x * x + y * y + z * z).sqrt();
    [x / length, y / length, z / length]
}

/// Squares of a chessboard that hang together at their sides, as an outline. `place` says where a
/// corner of the board is. `all`: also corners where it goes straight on.
fn board(random: &mut Random, size: i32, filled: i32, all: bool, place: &dyn Fn(i32, i32) -> Corner) -> Outline {
    let mut full: Vec<bool> = (0..size * size).map(|_| random.below(100) < filled).collect();
    let at = |x: i32, y: i32| (0..size).contains(&x) && (0..size).contains(&y);
    // Only what hangs together with one of them stays.
    let first = random.below(size * size);
    full[first as usize] = true;
    let (mut keep, mut next) = (vec![false; full.len()], vec![[first % size, first / size]]);
    while let Some([x, y]) = next.pop() {
        let i = (y * size + x) as usize;
        if full[i] && !keep[i] {
            keep[i] = true;
            next.extend([[x + 1, y], [x - 1, y], [x, y + 1], [x, y - 1]].into_iter().filter(|[x, y]| at(*x, *y)));
        }
    }
    let holds = |x: i32, y: i32| at(x, y) && keep[(y * size + x) as usize];
    // All sides that have a square on their left and none on their right, by where they begin.
    let mut sides: HashMap<[i32; 2], Vec<[i32; 2]>> = HashMap::new();
    let mut order = Vec::new();
    for y in 0..size {
        for x in 0..size {
            for ([dx, dy], from, to) in [
                ([0, -1], [x, y], [x + 1, y]),
                ([1, 0], [x + 1, y], [x + 1, y + 1]),
                ([0, 1], [x + 1, y + 1], [x, y + 1]),
                ([-1, 0], [x, y + 1], [x, y]),
            ] {
                if holds(x, y) && !holds(x + dx, y + dy) {
                    sides.entry(from).or_default().push(to);
                    order.push(from);
                }
            }
        }
    }
    let mut walks: Vec<Vec<[i32; 2]>> = Vec::new();
    for first in order {
        let Some(mut to) = sides.get_mut(&first).and_then(Vec::pop) else { continue };
        let (mut walk, mut from) = (vec![first], first);
        while to != first || sides[&to].iter().any(|next| turn(from, to, *next) > 0) {
            walk.push(to);
            // Where two squares meet in a corner it goes on round the same one.
            let next = sides.get_mut(&to).unwrap();
            let left = next.iter().position(|next| turn(from, to, *next) > 0).unwrap_or(0);
            (from, to) = (to, next.swap_remove(left));
        }
        walks.push(walk);
    }
    // The one round the outside is the one that goes against the clock.
    walks.sort_by_key(|walk| around(walk) < 0);
    assert!(around(&walks[0]) > 0 && walks[1..].iter().all(|walk| around(walk) < 0));
    let mut outline = Outline::default();
    for walk in walks {
        let n = walk.len();
        let bent = |i: &usize| all || turn(walk[(i + n - 1) % n], walk[*i], walk[(i + 1) % n]) != 0;
        outline.corners.extend((0..n).filter(bent).map(|i| place(walk[i][0], walk[i][1])));
        outline.ends.push(outline.corners.len() as u16);
    }
    outline
}

/// Twice the area that a way goes round, above 0 if it does so against the clock.
fn around(walk: &[[i32; 2]]) -> i32 {
    (0..walk.len()).map(|i| turn([0, 0], walk[i], walk[(i + 1) % walk.len()])).sum()
}

fn turn(a: [i32; 2], b: [i32; 2], c: [i32; 2]) -> i32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
}

#[test]
fn a_metre_has_32_steps_on_level_14_and_twice_as_many_on_each_next_one() {
    assert_eq!(steps(14), 32.0);
    (0..=31).for_each(|level| assert_eq!(steps(level), 2f64.powi(i32::from(level) - 9), "level {level}"));
}

#[test]
fn outlines_become_closed_meshes_of_their_size() {
    let square: &[Corner] = &[[0, 0], [100, 0], [100, 100], [0, 100]];
    let yard: &[Corner] = &[[30, 30], [30, 60], [60, 60], [60, 30]];
    for (what, outline) in [
        ("a triangle of one step", Outline::of(&[&[[0, 0], [1, 0], [0, 1]]])),
        ("a square", Outline::of(&[square])),
        (
            "one with corners where it goes straight on",
            Outline::of(&[&[[0, 0], [50, 0], [100, 0], [100, 1], [100, 100], [3, 100], [2, 100], [0, 100]]]),
        ),
        ("a yard", Outline::of(&[square, yard])),
        ("two yards", Outline::of(&[square, &[[10, 10], [10, 20], [20, 20], [20, 10]], yard])),
        (
            "a yard that touches the outside in a corner",
            Outline::of(&[&[[0, 0], [100, 0], [100, 100], [0, 100], [0, 50], [50, 60], [50, 40], [0, 50]]]),
        ),
        (
            "two that touch each other",
            Outline::of(&[square, &[[10, 10], [10, 50], [50, 50], [50, 80], [80, 80], [80, 50], [50, 50], [50, 10]]]),
        ),
        (
            "two that touch each other where they begin in the west",
            Outline::of(&[square, &[[10, 50], [30, 80], [30, 60], [10, 50], [30, 40], [30, 20]]]),
        ),
        (
            "the same, from the corner that looks to the east on",
            Outline::of(&[square, &[[10, 50], [30, 40], [30, 20], [10, 50], [30, 80], [30, 60]]]),
        ),
        (
            "a cross",
            Outline::of(&[&[
                [40, 0],
                [60, 0],
                [60, 40],
                [100, 40],
                [100, 60],
                [60, 60],
                [60, 100],
                [40, 100],
                [40, 60],
                [0, 60],
                [0, 40],
                [40, 40],
            ]]),
        ),
        (
            "as large as can be",
            Outline::of(&[
                &[[-32768, -32768], [32767, -32768], [32767, 32767], [-32768, 32767]],
                &[[-32767, -32767], [-32767, 32766], [32766, 32766], [32766, -32767]],
            ]),
        ),
        ("a needle", Outline::of(&[&[[-32768, -32768], [32767, 32766], [32767, 32767]]])),
    ] {
        println!("{what}");
        outline.judge();
    }
}

#[test]
fn any_outline_becomes_a_closed_mesh() {
    let mut random = Random(1);
    let (mut holes, mut touching, mut most) = (0, 0, 0);
    for round in 0..6000 {
        let (size, filled) = (2 + random.below(8), 40 + random.below(55));
        // Corners in rows and columns, one step or many apart, askew, or anywhere near their
        // places.
        let (scale, shift) = ([1, 7, 60, 4800][round % 4], random.below(1000) as u64);
        let place = |x: i32, y: i32| -> Corner {
            let mut near = Random(shift + ((x as u64) << 32) + ((y as u64) << 40));
            let [x, y] = match round % 3 {
                0 => [scale * x, scale * y],
                1 => [(scale + 2) / 3 * (3 * x - y), (scale + 2) / 3 * (x + 2 * y)],
                _ => [scale * x + near.below(scale / 3 + 1), scale * y + near.below(scale / 3 + 1)],
            };
            [x, y].map(|at| (at - 15_000).try_into().unwrap())
        };
        let all = random.below(2) == 0;
        let outline = board(&mut random, size, filled, all, &place);
        outline.judge();
        holes += outline.ends.len() - 1;
        most = most.max(outline.corners.len());
        let mut places = outline.corners.clone();
        places.sort_unstable();
        places.dedup();
        touching += outline.corners.len() - places.len();
    }
    // What makes it hard is there often enough.
    println!("{holes} holes, {touching} corners passed again, {most} corners at most");
    assert!(holes > 2000 && touching > 2000 && most > 60, "{holes} {touching} {most}");
}

/// Whether two straight ways have a place in common, but for the end that they may share.
fn meet([a, b]: [[i32; 2]; 2], [c, d]: [[i32; 2]; 2]) -> bool {
    let on =
        |a: [i32; 2], b: [i32; 2], p: [i32; 2]| turn(a, b, p) == 0 && (0..2).all(|i| (a[i].min(b[i])..=a[i].max(b[i])).contains(&p[i]));
    let shared = [a, b].iter().filter(|p| [c, d].contains(p)).count();
    let touched = [on(a, b, c), on(a, b, d), on(c, d, a), on(c, d, b)].into_iter().filter(|on| *on).count();
    let crossed = (turn(a, b, c) > 0) != (turn(a, b, d) > 0) && (turn(c, d, a) > 0) != (turn(c, d, b) > 0);
    if touched > 0 { touched > 2 * shared } else { crossed }
}

/// A way round that crosses and touches nothing, grown from a triangle by one corner after the
/// other, on a grid of `size` by `size`. `None` if no triangle finds room.
fn grown(random: &mut Random, size: i32, corners: usize, others: &[[[i32; 2]; 2]]) -> Option<Vec<[i32; 2]>> {
    let mut any = || [random.below(size), random.below(size)];
    let free = |edge: [[i32; 2]; 2], walk: &[[i32; 2]], but: usize| {
        let own = (0..walk.len()).filter(|i| *i != but).map(|i| [walk[i], walk[(i + 1) % walk.len()]]);
        own.chain(others.iter().copied()).all(|other| !meet(edge, other))
    };
    let mut walk = (0..100).find_map(|_| {
        let [a, b, c] = [any(), any(), any()];
        let walk = if turn(a, b, c) > 0 { vec![a, b, c] } else { vec![a, c, b] };
        let new = walk.iter().all(|p| others.iter().all(|other| !other.contains(p)));
        (turn(a, b, c) != 0 && new && (0..3).all(|i| free([walk[i], walk[(i + 1) % 3]], &[], 0))).then_some(walk)
    })?;
    for _ in 0..40 * corners {
        if walk.len() == corners {
            break;
        }
        let (i, p) = ((any()[0] as usize * 7 + any()[1] as usize) % walk.len(), any());
        let (a, b) = (walk[i], walk[(i + 1) % walk.len()]);
        let new = !walk.contains(&p) && others.iter().all(|other| !other.contains(&p));
        if new && !meet([a, p], [p, b]) && free([a, p], &walk, i) && free([p, b], &walk, i) {
            walk.insert(i + 1, p);
        }
    }
    // A corner far behind all others turns it round.
    if around(&walk) < 0 {
        walk.reverse();
    }
    Some(walk)
}

#[test]
fn crooked_outlines_of_a_few_steps_become_closed_meshes() {
    let mut random = Random(2);
    let (mut holes, mut straight) = (0, 0);
    for round in 0..8000 {
        let (size, corners) = (3 + random.below(10), 3 + random.below(25) as usize);
        let walk = grown(&mut random, size, corners, &[]).unwrap();
        let mut walks = vec![walk];
        for _ in 0..10 * (round % 4) {
            let edges: Vec<_> = walks.iter().flat_map(|walk| (0..walk.len()).map(|i| [walk[i], walk[(i + 1) % walk.len()]])).collect();
            let corners = 3 + random.below(6) as usize;
            let Some(mut walk) = grown(&mut random, size, corners, &edges) else { continue };
            // It has to be inside of the first one and outside of the others, and nothing in it.
            let inside = |p: [i32; 2], walk: &[[i32; 2]]| {
                (0..walk.len())
                    .filter(|i| {
                        let (a, b) = (walk[*i], walk[(i + 1) % walk.len()]);
                        (a[1] > p[1]) != (b[1] > p[1]) && (turn(a, b, p) > 0) == (b[1] > a[1])
                    })
                    .count()
                    % 2
                    == 1
            };
            if inside(walk[0], &walks[0]) && walks[1..].iter().all(|other| !inside(walk[0], other) && !inside(other[0], &walk)) {
                walk.reverse();
                walks.push(walk);
                holes += 1;
            }
        }
        let walks: Vec<Vec<Corner>> = walks.iter().map(|walk| walk.iter().map(|p| p.map(|at| at as i16 - 5)).collect()).collect();
        let outline = Outline::of(&walks.iter().map(Vec::as_slice).collect::<Vec<_>>());
        outline.judge();
        for walk in &walks {
            let at = |i: usize| walk[i % walk.len()].map(i32::from);
            straight += (0..walk.len()).filter(|i| turn(at(*i), at(i + 1), at(i + 2)) == 0).count();
        }
    }
    println!("{holes} holes, {straight} corners where it goes straight on");
    assert!(holes > 1000 && straight > 1000, "{holes} {straight}");
}

/// Adds an outline to a mesh that has something already. What does not come in leaves nothing
/// behind.
fn try_it(outline: &Outline, bottom: i16, top: i16, ground: i16) -> Result<(), Why> {
    let square: &[Corner] = &[[0, 0], [9, 0], [9, 9], [0, 9]];
    let (mut vertices, mut indices) = (vec![Vertex::default(); 1000], vec![0; 3000]);
    let mut links = vec![Link::default(); 400];
    let mut mesh = Mesh::new(&mut vertices, &mut indices);
    mesh.add(&Solid::prism(square, &[4], 0, 5), 3, true, &mut links).unwrap();
    let before = (mesh.vertices().to_vec(), mesh.indices().to_vec());
    let added = mesh.add(&Solid::prism(&outline.corners, &outline.ends, bottom, top), ground, true, &mut links);
    let (vertices, indices) = (mesh.vertices(), mesh.indices());
    assert_eq!((&vertices[..before.0.len()], &indices[..before.1.len()]), (&before.0[..], &before.1[..]));
    if added.is_err() {
        assert_eq!((vertices.len(), indices.len()), (before.0.len(), before.1.len()));
    }
    // What came in has its own corners only.
    let own = before.0.len()..vertices.len();
    assert!(indices[before.1.len()..].iter().all(|i| own.contains(&usize::from(*i))));
    added
}

#[test]
fn what_is_no_outline_is_refused_and_leaves_nothing() {
    let square: &[Corner] = &[[0, 0], [10, 0], [10, 10], [0, 10]];
    let hole: &[Corner] = &[[2, 2], [2, 8], [8, 8], [8, 2]];
    assert_eq!(try_it(&Outline::of(&[square, hole]), 0, 1, 0), Ok(()));
    let broken = [
        ("nothing", Outline::default()),
        ("two corners", Outline::of(&[&square[..2]])),
        ("the other way round", Outline::of(&[&[[0, 0], [0, 10], [10, 10], [10, 0]]])),
        ("no area", Outline::of(&[&[[0, 0], [5, 5], [10, 10]]])),
        ("crossing itself", Outline::of(&[&[[0, 0], [10, 10], [10, 0], [0, 10]]])),
        ("a hole outside", Outline::of(&[square, &[[22, 2], [22, 8], [28, 8], [28, 2]]])),
        ("ends beyond the corners", Outline { corners: square.to_vec(), ends: vec![5] }),
        ("corners beyond the end", Outline { corners: square.to_vec(), ends: vec![3] }),
        ("ends that go back", Outline { corners: [square, hole].concat(), ends: vec![8, 4] }),
        ("a hole of two corners", Outline { corners: [square, &hole[..2]].concat(), ends: vec![4, 6] }),
    ];
    for (what, outline) in broken {
        assert_eq!(try_it(&outline, 0, 1, 0), Err(Why::Broken), "{what}");
    }
    let good = Outline::of(&[square]);
    for (bottom, top, ground) in [(3, 3, 0), (4, 3, 0), (0, 30_000, 3000), (-30_000, 0, -3000)] {
        assert_eq!(try_it(&good, bottom, top, ground), Err(Why::Broken));
    }
    // Whatever it is, there is an end, and nobody writes where he should not.
    let mut random = Random(3);
    let mut some = 0;
    for _ in 0..30_000 {
        let size = 2 + random.below(12);
        let corners: Vec<Corner> = (0..random.below(20)).map(|_| [0; 2].map(|_| random.below(size) as i16)).collect();
        let mut ends: Vec<u16> = (0..random.below(4)).map(|_| random.below(22) as u16).collect();
        ends.push(corners.len() as u16);
        if random.below(4) > 0 {
            ends.sort_unstable();
        }
        some += usize::from(try_it(&Outline { corners, ends }, 0, 1, 0).is_ok());
    }
    assert!((100..10_000).contains(&some), "{some}");
}

#[test]
fn buildings_share_the_memory_that_they_are_given() {
    let mut random = Random(4);
    let place = |x: i32, y: i32| [60 * x, 60 * y].map(|at| at as i16);
    let outlines: Vec<Outline> = (0..50).map(|_| board(&mut random, 6, 60, false, &place)).collect();
    let (n, walks) = outlines.iter().fold((0, 0), |(n, walks), one| (n + one.corners.len(), walks + one.ends.len()));
    // Two corners for each of the outline, and with a floor three; as many triangles as this.
    for floor in [false, true] {
        let (corners, sides) = if floor { (3 * n, 2 * n + 2 * (n + 2 * walks - 4 * 50)) } else { (2 * n, 2 * n + n + 2 * walks - 4 * 50) };
        let (mut vertices, mut indices) = (vec![Vertex::default(); corners], vec![0; 3 * sides]);
        let mut links = vec![Link::default(); 400];
        let mut mesh = Mesh::new(&mut vertices, &mut indices);
        let scope = AllocScope::begin();
        for (i, one) in outlines.iter().enumerate() {
            mesh.add(&Solid::prism(&one.corners, &one.ends, 0, i as i16 + 1), 0, floor, &mut links).unwrap();
        }
        assert_eq!(scope.allocs(), 0, "all of it goes where it was told to");
        assert_eq!((mesh.vertices().len(), mesh.indices().len()), (corners, 3 * sides));
    }
}

#[test]
fn a_mesh_has_as_many_corners_as_can_be_counted() {
    let square: &[Corner] = &[[0, 0], [9, 0], [9, 9], [0, 9]];
    let (mut vertices, mut indices) = (vec![Vertex::default(); 70_000], vec![0; 300_000]);
    let mut links = vec![Link::default(); 6];
    let mut mesh = Mesh::new(&mut vertices, &mut indices);
    let mut added = 0;
    while mesh.add(&Solid::prism(square, &[4], 0, 5), 0, false, &mut links).is_ok() {
        added += 1;
    }
    // Eight each. The number 65,535 is not a corner's: to some GPUs it says that a strip ends.
    assert_eq!((added, mesh.vertices().len()), (8191, 8 * 8191));
    // Nor is there room for the three that would fit in.
    assert_eq!(mesh.add(&Solid::prism(square, &[4], 0, 5), 0, true, &mut links), Err(Why::Full));
    assert_eq!(mesh.indices().iter().max(), Some(&(8 * 8191 - 1)));
    // What stays is what there was, up to the last one.
    let last = &mesh.vertices()[8 * 8190..];
    assert_eq!(last.iter().map(|v| [v.at[0], v.at[1]]).collect::<Vec<_>>(), [square, square].concat());
}

/// Rectangles in rows, each seen from the outside or from others only past those before it.
fn holes(count: i32, wide: i32, high: i32, columns: i32) -> Outline {
    let rows = (count + columns - 1) / columns;
    let [x, y] = [2 * wide * columns, 2 * high * rows];
    let mut walks = vec![vec![[0, 0], [x + wide, 0], [x + wide, y + high], [0, y + high]]];
    for i in 0..count {
        let [x, y] = [(i % columns * 2 + 1) * wide, (i / columns * 2 + 1) * high];
        walks.push(vec![[x, y], [x, y + high], [x + wide, y + high], [x + wide, y]]);
    }
    let walks: Vec<Vec<Corner>> = walks.iter().map(|walk| walk.iter().map(|p| p.map(|at| at.try_into().unwrap())).collect()).collect();
    Outline::of(&walks.iter().map(Vec::as_slice).collect::<Vec<_>>())
}

/// Outlines that are hard to cut, of about `n` corners.
fn hard(n: i32) -> [(&'static str, Outline); 8] {
    let corner = |x: i32, y: i32| -> Corner { [x, y].map(|at| at.try_into().unwrap()) };
    let round = |i: i32| {
        let (sin, cos) = (f64::from(i) / f64::from(n) * std::f64::consts::TAU).sin_cos();
        corner((cos * 30_000.0).round() as i32, (sin * 30_000.0).round() as i32)
    };
    // From the end of its longest tooth back to the bar.
    let comb = (0..n / 4).flat_map(|i| [(4 * i, 0), (4 * i, 9000 + i), (4 * i + 2, 9000 + i), (4 * i + 2, 0)].map(|(x, y)| corner(-x, y)));
    // A corridor that goes in, on one side, and out again, on the other.
    let turn = |i: i32, r: i32| match i % 4 {
        0 => corner(r, -r),
        1 => corner(r, r),
        2 => corner(-r, r),
        _ => corner(-r, 6 - r),
    };
    let way = |shift: i32| (0..n / 2).map(move |i| turn(i, 30_000 - i / 4 * 6 - shift));
    let spiral: Vec<Corner> = way(0).chain(way(3).rev()).collect();
    let turned: Vec<Corner> = spiral.iter().rev().map(|[x, y]| [-x, *y]).collect();
    // Triangles behind a wall with teeth: the nearest corners are all hidden from them.
    let mut zigzag = holes(1, 100, 6 * n, 1);
    zigzag.corners.truncate(4);
    zigzag.ends.truncate(1);
    zigzag.corners.extend((0..n / 2).map(|i| corner(110 + i % 2 * 9, 6 * n + 6 * i)));
    zigzag.corners.extend([corner(121, 9 * n - 6), corner(121, 6 * n)]);
    zigzag.ends.push(zigzag.corners.len() as u16);
    for i in 0..n / 6 {
        zigzag.corners.extend([corner(130, 6 * n + 12 * i), corner(130, 6 * n + 12 * i + 3), corner(131, 6 * n + 12 * i)]);
        zigzag.ends.push(zigzag.corners.len() as u16);
    }
    [
        ("a circle", Outline::of(&[&(0..n).map(round).collect::<Vec<_>>()])),
        ("a comb", Outline::of(&[&comb.chain([corner(-n, -1), corner(0, -1)]).collect::<Vec<_>>()])),
        ("a spiral", Outline::of(&[&spiral])),
        ("a spiral the other way", Outline::of(&[&turned])),
        ("holes one behind the other", holes(n / 4, 10, 10, n / 4)),
        ("holes above each other", holes(n / 4, 10, 10, 1)),
        ("holes in rows", holes(n / 4, 100, 100, (n / 4).isqrt())),
        ("holes behind teeth", zigzag),
    ]
}

#[test]
fn no_outline_takes_longer_than_the_square_of_its_corners() {
    for n in [240, 960] {
        for (what, outline) in hard(n) {
            // How often it is asked where a corner is says how long it takes. (Those that are in
            // nobody's way are passed without that, but as seldom.)
            let asked = Cell::new(0u64);
            let at = |i: u16| {
                asked.set(asked.get() + 1);
                outline.corners[usize::from(i)].map(i32::from)
            };
            let links = room(outline.corners.len(), outline.ends.len() - 1);
            let mut area = 0;
            let mut out = |three: [u16; 3]| {
                let [a, b, c] = three.map(|i| outline.corners[usize::from(i)].map(i32::from));
                area += side(a, b, c);
                Ok(())
            };
            let nodes = 0..outline.corners.len() as u16;
            cut(nodes, 0, &outline.ends, &mut vec![Link::default(); links], at, &mut out).unwrap_or_else(|why| panic!("{what}: {why:?}"));
            assert_eq!(area, outline.area(), "{what}");
            let times = asked.get() as f64 / (links * links) as f64;
            println!("{what}: {} corners, {} ways, asked {times:.2} times the square", outline.corners.len(), outline.ends.len());
            assert!(times < 1.0, "{what}: {times} times the square");
        }
    }
}
