//! The straight skeleton of outlines, before anything of it is rounded, against rules that know
//! nothing of a wave (`e2e::slopes`).
#![forbid(unsafe_code)]

use atlas_assembler::buildings::{Outline, Skeleton, skeleton};
use e2e::Rng;
use e2e::buildings::{odd, round, winged};
use e2e::slopes::{Slabs, Squares};

type Ring = Vec<[i32; 2]>;

fn real(p: [i32; 2]) -> [f64; 2] {
    p.map(f64::from)
}

/// Twice the area that something goes round, above 0 if it does so against the clock.
fn area(ring: &[[f64; 2]]) -> f64 {
    let next = ring.iter().cycle().skip(1);
    let from = |p: &[f64; 2]| [p[0] - ring[0][0], p[1] - ring[0][1]];
    ring.iter().zip(next).map(|(a, b)| (from(a), from(b))).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum()
}

/// The way round an outside is the first one, and the others are those round holes.
fn outline(rings: Vec<Ring>) -> Outline {
    let turned = |(i, mut ring): (usize, Ring)| {
        if (area(&ring.iter().map(|p| real(*p)).collect::<Vec<_>>()) > 0.0) != (i == 0) {
            ring.reverse();
        }
        ring
    };
    Outline { walks: rings.into_iter().enumerate().map(turned).collect() }
}

/// What has to be so in every skeleton: each face begins with its wall, all of its nodes are as far
/// from the line of that wall as they say, and it goes against the clock. `still`: how far the
/// others have come when each wall begins to move, or nothing if all of them do so at once. (What
/// has come to it before is on its line.)
fn check(outline: &Outline, Skeleton { nodes, faces }: &Skeleton, still: &[f64]) -> Result<(), String> {
    let walls: Vec<[[f64; 2]; 2]> =
        outline.walks.iter().flat_map(|walk| (0..walk.len()).map(|i| [walk[i], walk[(i + 1) % walk.len()]].map(real))).collect();
    if walls.len() != faces.len() {
        return Err(format!("{} faces above {} walls", faces.len(), walls.len()));
    }
    for (i, ([a, b], face)) in walls.iter().zip(faces).enumerate() {
        if [nodes[face[0]].at, nodes[face[1]].at] != [*a, *b] {
            return Err(format!("{face:?} does not begin with {a:?} and {b:?}"));
        }
        let [x, y] = [b[0] - a[0], b[1] - a[1]];
        for node in face.iter().map(|node| nodes[*node]) {
            let far = (x * (node.at[1] - a[1]) - y * (node.at[0] - a[0])) / x.hypot(y);
            if (far - (node.far - still.get(i).unwrap_or(&0.0)).max(0.0)).abs() > 0.002 {
                return Err(format!("{node:?} is {far} steps from the wall {a:?} {b:?}"));
            }
        }
        let area = area(&face.iter().map(|node| nodes[*node].at).collect::<Vec<_>>());
        // (A wall that has never moved has a face of no width.)
        if area <= if still.is_empty() { 0.0 } else { -1e-6 } {
            return Err(format!("{face:?} is turned round"));
        }
    }
    Ok(())
}

/// Places in an outline, how far the skeleton says that each is from its wall, and how far it is by
/// another rule. (Every place is in just one of the faces.) `still`: as [`check`] has it.
fn compared(outline: &Outline, bones: &Skeleton, still: &[f64], far: impl Fn([f64; 2]) -> f64, rng: &mut Rng, places: u32) -> (u32, f64) {
    let walks: Vec<Vec<[f64; 2]>> = outline.walks.iter().map(|walk| walk.iter().map(|p| real(*p)).collect()).collect();
    let walls: Vec<[[f64; 2]; 2]> = walks.iter().flat_map(|walk| (0..walk.len()).map(|i| [walk[i], walk[(i + 1) % walk.len()]])).collect();
    let faces: Vec<Vec<[f64; 2]>> = bones.faces.iter().map(|face| face.iter().map(|node| bones.nodes[*node].at).collect()).collect();
    let reach = |axis: usize| {
        let far = || walks[0].iter().map(|p| p[axis]);
        [far().fold(f64::INFINITY, f64::min), far().fold(f64::NEG_INFINITY, f64::max)]
    };
    let ([west, east], [south, north]) = (reach(0), reach(1));
    let (mut seen, mut worst) = (0, 0.0f64);
    for _ in 0..places {
        let p = [rng.range(west, east), rng.range(south, north)];
        if !odd(&walks, p) {
            continue;
        }
        let there: Vec<usize> = (0..faces.len()).filter(|i| odd(&faces[*i..*i + 1], p)).collect();
        assert_eq!(there.len(), 1, "{p:?} is in the faces {there:?} of {outline:?}");
        let [a, b] = walls[there[0]];
        let [x, y] = [b[0] - a[0], b[1] - a[1]];
        let found = (x * (p[1] - a[1]) - y * (p[0] - a[0])) / x.hypot(y) + still.get(there[0]).unwrap_or(&0.0);
        (seen, worst) = (seen + 1, worst.max((found - far(p)).abs()));
    }
    (seen, worst)
}

#[test]
fn a_skeleton_of_right_angles_is_a_distance_in_squares() {
    let mut rng = Rng(41);
    let (mut seen, mut worst) = (0, 0.0f64);
    for i in 0..3000 {
        // All sizes are multiples of the same one, so much of it happens at the same time, and in
        // the same place.
        let grid = [4, 6, 10, 32][i % 4];
        let blocks = 1 + (i % 7) as u32;
        let ring = winged(&mut rng, blocks, |rng| f64::from(grid * rng.range(1.0, 7.0) as i32));
        let mut rings = vec![ring.iter().map(|p| p.map(|at| at as i32)).collect::<Ring>()];
        if i % 3 == 0 {
            // A yard at the line where all blocks meet.
            let (at, long) = (rng.range(1.0, 2.0 * f64::from(blocks)) as i32, rng.range(1.0, 4.0) as i32);
            let [from, to] = [at, at + long].map(|x| x * grid / 2);
            if to < rings[0].iter().map(|p| p[0]).max().unwrap() {
                rings.push(vec![[from, -grid / 2], [to, -grid / 2], [to, grid / 2], [from, grid / 2]]);
            }
        }
        // In whole numbers it stays a right angle if it is turned like the triangle of 3, 4 and 5.
        let [a, b] = [[1, 0], [3, 4], [5, -12], [-8, 15]][i % 5 % 4];
        rings.iter_mut().flatten().for_each(|p| *p = [a * p[0] - b * p[1], b * p[0] + a * p[1]]);
        let outline = outline(rings);
        let bones = skeleton(&outline, &[]).unwrap_or_else(|| panic!("{outline:?}"));
        check(&outline, &bones, &[]).unwrap_or_else(|why| panic!("{why}: {outline:?}"));
        let squares = Squares::of(&outline.walks.iter().map(|walk| walk.iter().map(|p| real(*p)).collect()).collect::<Vec<_>>());
        let (n, off) = compared(&outline, &bones, &[], |p| squares.far(p), &mut rng, 40);
        assert!(off < 1e-9, "{off} steps: {outline:?}");
        (seen, worst) = (seen + n, worst.max(off));
    }
    println!("{seen} places, {worst:.1e} steps off at most");
    assert!(seen > 60_000);
}

#[test]
fn a_skeleton_is_the_lowest_of_slabs() {
    let mut rng = Rng(42);
    let (mut seen, mut worst, mut open) = (0, 0.0f64, 0);
    for i in 0..3000 {
        let size = [60.0, 300.0, 900.0][i % 3];
        let of = |ring: Vec<[f64; 2]>| ring.iter().map(|p| p.map(|at| at.round() as i32)).collect::<Ring>();
        // Few corners or many, at any distance from the middle. Some have a yard.
        let corners = [3, 5, 8, 13, 30][i % 5];
        let mut rings = vec![of(round(&mut rng, corners, [0.4, 0.9][i / 5 % 2] * size, size))];
        if i % 4 == 0 && corners > 3 {
            rings.push(of(round(&mut rng, 3 + i as u32 % 6, 0.05 * size, 0.18 * size)));
        }
        let outline = outline(rings);
        let bones = skeleton(&outline, &[]).unwrap_or_else(|| panic!("{outline:?}"));
        check(&outline, &bones, &[]).unwrap_or_else(|why| panic!("{why}: {outline:?}"));
        let rings: Vec<Vec<[f64; 2]>> = outline.walks.iter().map(|walk| walk.iter().map(|p| real(*p)).collect()).collect();
        // Where it is not decided which of two comes first, both are right.
        let Some(slabs) = Slabs::of(&rings, 0.01) else {
            open += 1;
            continue;
        };
        let (n, off) = compared(&outline, &bones, &[], |p| slabs.far(p), &mut rng, 40);
        assert!(off < 1e-9, "{off} steps: {outline:?}");
        (seen, worst) = (seen + n, worst.max(off));
    }
    println!("{seen} places, {worst:.1e} steps off at most, {open} outlines not decided");
    assert!(seen > 50_000 && open < 30, "{seen}, {open}");
}

#[test]
fn walls_that_stand_still_are_as_if_they_began_higher_up() {
    let mut rng = Rng(43);
    let (mut seen, mut worst, mut walls, mut ever) = (0, 0.0f64, 0, 0);
    for i in 0..4000 {
        let of = |ring: Vec<[f64; 2]>| ring.iter().map(|p| p.map(|at| at.round() as i32)).collect::<Ring>();
        let is_squared = i % 2 == 0;
        let outline = outline(vec![of(match is_squared {
            true => {
                let grid = [4, 10, 32][i / 2 % 3];
                winged(&mut rng, 1 + (i / 6 % 6) as u32, |rng| f64::from(grid * rng.range(1.0, 7.0) as i32))
            }
            // (Of these only those are taken that look outwards everywhere.)
            false => round(&mut rng, 3 + (i / 2 % 7) as u32, 150.0, 200.0),
        })]);
        let ring: Vec<[f64; 2]> = outline.walks[0].iter().map(|p| real(*p)).collect();
        let n = ring.len();
        let less = |a: [f64; 2], b: [f64; 2]| [a[0] - b[0], a[1] - b[1]];
        let way = |k: usize| less(ring[(k + 1) % n], ring[k % n]);
        let looks_out = |k: usize| area(&[[0.0; 2], way(k + n - 1), less(way(k), way(k + n - 1).map(|at| -at))]) > 0.0;
        if !is_squared && !(0..n).all(looks_out) {
            continue;
        }
        // Walls between two corners that look outwards: for a while, for ever, or longer than there
        // is anything that could come along them.
        let mut still = vec![0.0; n];
        let one = rng.range(0.0, n as f64) as usize;
        for k in (0..n).filter(|k| looks_out(*k) && looks_out((*k + 1) % n)) {
            // (If it is not all right angles only one of them does. Beside another one that stands
            // still it could be gone before it begins to move, and then nothing follows its line.)
            if if is_squared { rng.unit() < 0.4 } else { k == one } {
                let long = way(k)[0].hypot(way(k)[1]);
                still[k] =
                    [rng.range(0.0, 0.5) * long, 0.25 * long, rng.range(0.5, 2.0) * long, f64::INFINITY][rng.range(0.0, 4.0) as usize];
            }
        }
        // (Something has to come to an end.)
        if still.iter().filter(|still| still.is_finite()).count() < 2 {
            continue;
        }
        let Some(bones) = skeleton(&outline, &still) else { panic!("{still:?} {outline:?}") };
        check(&outline, &bones, &still).unwrap_or_else(|why| panic!("{why}: {still:?} {outline:?}"));
        let (n, off) = if is_squared {
            let mut squares = Squares::of(&[ring]);
            squares.raised.copy_from_slice(&still);
            compared(&outline, &bones, &still, |p| squares.far(p), &mut rng, 40)
        } else {
            // As far as from the nearest line, wherever its wall ends.
            let far = |p: [f64; 2]| {
                let far = (0..n).map(|k| {
                    let ([x, y], [dx, dy]) = (way(k), less(p, ring[k]));
                    still[k] + (x * dy - y * dx) / x.hypot(y)
                });
                far.fold(f64::INFINITY, f64::min)
            };
            compared(&outline, &bones, &still, far, &mut rng, 40)
        };
        assert!(off < 1e-9, "{off} steps: {still:?} {outline:?}");
        (seen, worst) = (seen + n, worst.max(off));
        walls += still.iter().filter(|still| **still > 0.0).count();
        ever += still.iter().filter(|still| still.is_infinite()).count();
    }
    println!("{seen} places, {worst:.1e} steps off at most, {walls} walls that stood still, {ever} of them for ever");
    assert!(seen > 100_000 && walls > 5_000 && ever > 1_000);

    // A corner that looks inwards comes to a wall that stands still as well, from across. (With right
    // angles something else always ends at the same moment, and in the others above there is none. So
    // nobody noticed when such a corner went on through the wall.) A wall that begins to move when the
    // others have come so far is as one that is so much farther out, between walls that are longer.
    let (mut seen, mut worst, mut met) = (0, 0.0f64, 0);
    for _ in 0..1500 {
        // Such a wall in the south, and across from it notches, and points of which nothing is left soon.
        let (wide, high) = (rng.range(300.0, 500.0), rng.range(60.0, 120.0));
        let (mut north, mut notches) = (Vec::new(), Vec::new());
        for i in 0..3 {
            let x = wide * (1.0 - (f64::from(i) + rng.range(0.4, 0.6)) / 3.0);
            let [half, y] = if rng.unit() < 0.5 {
                [rng.range(4.0, 15.0), high + rng.range(4.0, 15.0)]
            } else {
                notches.push(x);
                [rng.range(8.0, 25.0), high - rng.range(20.0, 50.0)]
            };
            north.extend([[x + half, high + rng.range(-3.0, 3.0)], [x, y], [x - half, high + rng.range(-3.0, 3.0)]]);
        }
        let sides = [[0.0, 0.0], [wide, 0.0], [wide + rng.range(-20.0, 20.0), high]];
        let ring = [&sides[..], &north, &[[rng.range(-20.0, 20.0), high]]].concat();
        let (sin, cos) = rng.range(0.0, 6.0).sin_cos();
        let turned = |[x, y]: [f64; 2]| [cos * x - sin * y, sin * x + cos * y];
        let outline = outline(vec![ring.iter().map(|p| turned(*p).map(|at| at.round() as i32)).collect()]);
        let mut larger: Vec<[f64; 2]> = outline.walks[0].iter().map(|p| real(*p)).collect();
        let (n, far) = (larger.len(), rng.range(5.0, 150.0));
        let less = |a: [f64; 2], b: [f64; 2]| [a[0] - b[0], a[1] - b[1]];
        let [before, a, b, after] = [n - 1, 0, 1, 2].map(|i| larger[i]);
        let [x, y] = less(b, a);
        let out = |from: [f64; 2], to: [f64; 2]| {
            let way = less(to, from);
            let part = far * x.hypot(y) / (y * way[0] - x * way[1]);
            [to[0] + part * way[0], to[1] + part * way[1]]
        };
        (larger[0], larger[1]) = (out(before, a), out(after, b));
        let Some(slabs) = Slabs::of(&[larger], 0.01) else { continue };
        let mut still = vec![0.0; n];
        still[0] = far;
        let Some(bones) = skeleton(&outline, &still) else { panic!("{still:?} {outline:?}") };
        check(&outline, &bones, &still).unwrap_or_else(|why| panic!("{why}: {still:?} {outline:?}"));
        let (places, off) = compared(&outline, &bones, &still, |p| slabs.far(p), &mut rng, 60);
        assert!(off < 1e-9, "{off} steps: {still:?} {outline:?}");
        (seen, worst) = (seen + places, worst.max(off));
        met += notches.iter().filter(|x| slabs.far(turned([**x, 2.0])) < far - 2.0).count();
    }
    println!("{seen} places, {worst:.1e} steps off at most, {met} notches went down to the wall before it moved");
    assert!(seen > 30_000 && met > 1_000);
}

#[test]
fn what_is_symmetrical_has_one_top() {
    // Everything meets in the middle at once.
    let around = |quarter: &[[i32; 2]]| {
        let turned = |quarter: Vec<[i32; 2]>| quarter.into_iter().map(|[x, y]| [-y, x]).collect::<Vec<_>>();
        let second = turned(quarter.to_vec());
        let third = turned(second.clone());
        [quarter.to_vec(), second, third.clone(), turned(third)].concat()
    };
    // (Those with 0 have walls that are not all as far from there.)
    for (quarter, far) in [
        (&[[9, 0]][..], 9.0 / 2f64.sqrt()),
        (&[[7, -7]], 7.0),
        (&[[12, -5], [12, 5]], 0.0),
        (&[[16, -5], [16, 5], [11, 11]], 0.0),
        (&[[63, -16], [63, 16], [56, 33], [52, 39], [39, 52], [33, 56]], 0.0),
    ] {
        let corners = around(quarter);
        let ring = outline(vec![corners.clone()]);
        let bones = skeleton(&ring, &[]).unwrap();
        check(&ring, &bones, &[]).unwrap();
        let tops: Vec<_> = bones.nodes[corners.len()..].iter().filter(|node| node.at[0].hypot(node.at[1]) < 1e-3).collect();
        assert_eq!(tops.len(), 1, "{:?}", bones.nodes);
        if far > 0.0 {
            // Every wall is as far from there, so there is nothing else.
            assert!((tops[0].far - far).abs() < 1e-9 && bones.nodes.len() == corners.len() + 1, "{:?}", bones.nodes);
        }
    }
    // Four wings that are all as wide, as a cross: the ridges meet in the middle as well.
    let cross = outline(vec![around(&[[4, -4], [30, -4], [30, 4]])]);
    let bones = skeleton(&cross, &[]).unwrap();
    check(&cross, &bones, &[]).unwrap();
    assert_eq!(bones.nodes.len(), 12 + 5, "{:?}", bones.nodes);
    // What comes back the way it went has nothing inside there.
    assert!(skeleton(&Outline { walks: vec![vec![[0, 0], [9, 0], [30, 0], [9, 0], [9, 9], [0, 9]]] }, &[]).is_none());
}
