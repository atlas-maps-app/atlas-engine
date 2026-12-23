//! Areas made into one, against the areas themselves. What is inside is counted here in a way
//! of its own: edges north of a place, in whole numbers.
#![forbid(unsafe_code)]

use atlas_assembler::{filled, mosaic, square_km, union};
use atlas_geo::{Areas, Geodetic, Place, cube, geodetic_to_ecef};

/// SplitMix64.
struct Random(u64);

impl Random {
    fn below(&mut self, n: i64) -> i64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % n as u64) as i64
    }
}

/// Steps to the north and to the east.
type Steps = [i64; 2];

fn steps(p: Place) -> Steps {
    [p.lat().into(), p.lon().into()]
}

fn edges(ring: &[Place]) -> impl Iterator<Item = [Steps; 2]> {
    (0..ring.len()).map(|i| [steps(ring[i]), steps(ring[(i + 1) % ring.len()])])
}

/// Twice the area of a triangle, above 0 if it goes round against the clock.
fn turn([ay, ax]: Steps, [by, bx]: Steps, [cy, cx]: Steps) -> i128 {
    i128::from(bx - ax) * i128::from(cy - ay) - i128::from(cx - ax) * i128::from(by - ay)
}

/// How many of the areas have the place inside. It is not on an edge.
fn count(areas: &Areas, place: Steps) -> usize {
    let north_of = |[a, b]: [Steps; 2]| {
        let (west, east) = if a[1] <= b[1] { (a, b) } else { (b, a) };
        west[1] <= place[1] && place[1] < east[1] && turn(west, east, place) < 0
    };
    (0..areas.len()).filter(|i| areas.rings_of(*i).flat_map(edges).filter(|edge| north_of(*edge)).count() % 2 == 1).count()
}

/// Steps from a place to the nearest edge.
fn to_edge(areas: &Areas, place: Steps) -> f64 {
    let distance = |[a, b]: [Steps; 2]| {
        let [dy, dx, qy, qx] = [b[0] - a[0], b[1] - a[1], place[0] - a[0], place[1] - a[1]].map(|n| n as f64);
        let t = ((qx * dx + qy * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (qx - t * dx).hypot(qy - t * dy)
    };
    areas.rings().flat_map(edges).map(distance).fold(f64::INFINITY, f64::min)
}

/// Edges meet at their ends at most, none is there twice, and no ring goes round nothing.
fn check_outline(one: &Areas) {
    assert!(one.len() <= 1);
    let all: Vec<[Steps; 2]> = one.rings().flat_map(edges).collect();
    for (i, [a, b]) in all.iter().enumerate() {
        for [c, d] in &all[i + 1..] {
            assert!([c, d] != [a, b] && [d, c] != [a, b], "twice between {a:?} and {b:?}");
            let sides = [turn(*c, *d, *a), turn(*c, *d, *b), turn(*a, *b, *c), turn(*a, *b, *d)].map(i128::signum);
            assert!(sides[0] * sides[1] >= 0 || sides[2] * sides[3] >= 0, "{a:?} {b:?} crosses {c:?} {d:?}");
            for (p, [from, to], side) in [(a, [c, d], sides[0]), (b, [c, d], sides[1]), (c, [a, b], sides[2]), (d, [a, b], sides[3])] {
                let beside = (0..2).any(|k| !(from[k].min(to[k])..=from[k].max(to[k])).contains(&p[k]));
                assert!(side != 0 || beside || p == from || p == to, "{p:?} is on the way from {from:?} to {to:?}");
            }
        }
    }
    for ring in one.rings() {
        let around: i128 = edges(ring).map(|[a, b]| turn(steps(ring[0]), a, b)).sum();
        assert_ne!(around, 0, "a ring around nothing");
    }
    // The area is on the left of every edge, and nothing is on its right. (Beside short ones there
    // may be another one within a few steps.)
    for [a, b] in &all {
        let [north, east] = [0, 1].map(|k| b[k] - a[k]);
        let far = (north as f64).hypot(east as f64);
        for (side, inside) in [(-1.0, 0), (1.0, 1)] {
            let away = |of: i64| (side * 8.0 * of as f64 / far).round() as i64;
            let beside = [(a[0] + b[0]) / 2 + away(east), (a[1] + b[1]) / 2 - away(north)];
            if far > 1000.0 && to_edge(one, beside) > 5.0 {
                assert_eq!(count(one, beside), inside, "beside {a:?} {b:?}");
            }
        }
    }
}

fn areas_of(all: &[Vec<Vec<Place>>]) -> Areas {
    let ends = |sizes: Vec<usize>| {
        sizes
            .iter()
            .scan(0, |end, size| {
                *end += *size as u32;
                Some(*end)
            })
            .collect::<Vec<u32>>()
    };
    let rings = all.concat();
    Areas::new(rings.concat(), ends(rings.iter().map(Vec::len).collect()), ends(all.iter().map(Vec::len).collect())).unwrap()
}

/// Up to five areas of one or two rings, whose corners are places of a grid of 6 x 6, so that
/// edges cross, touch, end on each other and lie on each other all the time. A ring may cross
/// itself or run back on its own way.
fn small_world(random: &mut Random, areas: usize, place: impl Fn(i64, i64) -> Place) -> Areas {
    let mut all = Vec::new();
    while all.len() < areas {
        let mut area = Vec::new();
        for _ in 0..1 + random.below(2) {
            let mut ring: Vec<Place> = (0..3 + random.below(5)).map(|_| place(random.below(6), random.below(6))).collect();
            ring.dedup();
            while ring.len() > 1 && ring[0] == ring[ring.len() - 1] {
                ring.pop();
            }
            if ring.len() > 2 {
                area.push(ring);
            }
        }
        if !area.is_empty() {
            all.push(area);
        }
    }
    areas_of(&all)
}

#[test]
fn what_lies_in_any_area_lies_in_the_one_that_is_made_of_them() {
    const GRID: i64 = 100_000;
    let mut random = Random(6);
    let (mut judged, mut inside, mut twice, mut rings) = (0, 0, 0, 0);
    for world in 0..4000 {
        let areas = small_world(&mut random, 1 + world % 5, |north, east| Place::new((north * GRID) as i32, (east * GRID) as i32).unwrap());
        let one = union(std::slice::from_ref(&areas));
        check_outline(&one);
        rings += one.rings().len();
        for _ in 0..60 {
            let place = [random.below(5 * GRID), random.below(5 * GRID)];
            // Where edges cross they are moved to a whole step.
            if to_edge(&areas, place) < 3.0 {
                continue;
            }
            let n = count(&areas, place);
            assert_eq!(count(&one, place), n.min(1), "world {world}: {place:?} is in {n} of {areas:?}");
            judged += 1;
            inside += usize::from(n > 0);
            twice += usize::from(n > 1);
        }
        // There is nothing left to do.
        assert_eq!(union(std::slice::from_ref(&one)), one, "world {world}");
        // As two worlds it is the same.
        let parts: Vec<Areas> = (0..areas.len()).map(|i| areas_of(&[areas.rings_of(i).map(<[_]>::to_vec).collect()])).collect();
        assert_eq!(union(&parts), one, "world {world}");
        // Without its holes: all that is around it is left, in its order.
        let around: Vec<&[Place]> = one.rings().filter(|ring| square_km(ring) > 0.0).collect();
        assert_eq!(filled(&one, f64::INFINITY).rings().collect::<Vec<_>>(), around, "world {world}");
        assert_eq!(filled(&one, 0.0), one, "world {world}");
    }
    assert!(judged > 200_000 && inside > 80_000 && twice > 30_000 && rings > 5000, "{judged} {inside} {twice} {rings}");
}

/// The same a step or a few apart, where every place at which edges cross has to be moved, and
/// then others cross that did not before. What comes out is an outline all the same.
#[test]
fn rounding_leaves_no_two_outlines_that_cross() {
    let mut random = Random(8);
    let mut rings = 0;
    for world in 0..20_000 {
        let grid = 1 + (world % 7) as i32;
        let one =
            union(&[small_world(&mut random, 1 + world % 5, |north, east| Place::new(north as i32 * grid, east as i32 * grid).unwrap())]);
        check_outline(&one);
        assert_eq!(union(std::slice::from_ref(&one)), one, "world {world}");
        rings += one.rings().len();
    }
    assert!(rings > 20_000, "{rings}");
}

/// The same, as large as continents: they can be cut into tiles, however often their rings
/// touch each other, and are the same there.
#[test]
fn what_is_one_can_always_be_cut_into_tiles() {
    let mut random = Random(7);
    let (mut judged, mut inside) = (0, 0);
    for world in 0..600 {
        // 75 degrees each way, with corners where tiles and faces meet: at the equator, at 45
        // and 90 degrees. Then at the end of the map, and at its corner.
        let [south, west] = [[-15, 30], [-15, 105], [-90, 105]][world % 3];
        let place = |north: i64, east: i64| Place::from_degrees((15 * north + south) as f64, (15 * east + west) as f64).unwrap();
        let areas = small_world(&mut random, 1 + world % 5, place);
        let one = union(std::slice::from_ref(&areas));
        let tiles = mosaic(&one, 5).unwrap_or_else(|why| panic!("world {world}: {why}: {areas:?}"));
        for _ in 0..40 {
            let place = [south, west].map(|from| from * i64::from(Place::DEGREE) + random.below(75 * i64::from(Place::DEGREE)));
            let degrees = place.map(|steps| steps as f64 / f64::from(Place::DEGREE));
            // On the last level a step is 195 m. Outlines move by four of them, and a half: that is
            // 0.01 degrees of latitude. Degrees of longitude are shorter towards the poles.
            let far = to_edge(&areas, place) / f64::from(Place::DEGREE) * (degrees[0].abs() + 0.02).to_radians().cos();
            if far < 0.02 {
                continue;
            }
            let (piece, at) = tiles.find(cube::to_unit(geodetic_to_ecef(Geodetic::from_degrees(degrees[0], degrees[1], 0.0))), 4);
            let n = count(&areas, place);
            assert_eq!(tiles.winding(piece, at) != 0, n > 0, "world {world}: {degrees:?} is in {n} of {areas:?}");
            judged += 1;
            inside += usize::from(n > 0);
        }
    }
    assert!(judged > 22_000 && inside > 10_000, "{judged} {inside}");
}

#[test]
fn what_areas_have_in_common_is_no_outline() {
    let p = |lat: f64, lon: f64| Place::from_degrees(lat, lon).unwrap();
    let square =
        |south: f64, west: f64, size: f64| vec![p(south, west), p(south, west + size), p(south + size, west + size), p(south + size, west)];
    let back = |mut ring: Vec<Place>| {
        ring.reverse();
        ring
    };
    let one = |all: &[Vec<Vec<Place>>]| {
        let one = union(&[areas_of(all)]);
        check_outline(&one);
        let mut sizes: Vec<usize> = one.rings().map(<[_]>::len).collect();
        sizes.sort_unstable();
        sizes
    };
    // The same area three times, one of them the other way round. One in another.
    assert_eq!(one(&[vec![square(0.0, 0.0, 2.0)], vec![back(square(0.0, 0.0, 2.0))], vec![square(0.0, 0.0, 2.0)]]), [4]);
    assert_eq!(one(&[vec![square(0.0, 0.0, 9.0)], vec![square(1.0, 1.0, 2.0)]]), [4]);
    // Side by side: the corners of both are left, and not what is between them.
    assert_eq!(one(&[vec![square(0.0, 0.0, 2.0)], vec![back(square(0.0, 2.0, 2.0))]]), [6]);
    // A hole that another area fills, all of it or half of it.
    let frame = vec![square(0.0, 0.0, 9.0), square(3.0, 3.0, 2.0)];
    assert_eq!(one(std::slice::from_ref(&frame)), [4, 4]);
    assert_eq!(one(&[frame.clone(), vec![square(3.0, 3.0, 2.0)]]), [4]);
    assert_eq!(one(&[frame.clone(), vec![vec![p(3.0, 3.0), p(3.0, 4.0), p(5.0, 4.0), p(5.0, 3.0)]]]), [4, 4]);
    // Two that overlap, and a ring that crosses itself.
    assert_eq!(one(&[vec![square(0.0, 0.0, 2.0)], vec![square(1.0, 1.0, 2.0)]]), [8]);
    assert_eq!(one(&[vec![vec![p(0.0, 0.0), p(2.0, 2.0), p(2.0, 0.0), p(0.0, 2.0)]]]), [6]);
    // Holes that touch each other in a corner, or what is around the area.
    assert_eq!(one(&[vec![square(0.0, 0.0, 9.0), square(3.0, 3.0, 2.0), square(5.0, 5.0, 2.0)]]), [4, 4, 4]);
    assert_eq!(one(&[vec![square(0.0, 0.0, 9.0), vec![p(0.0, 4.0), p(2.0, 5.0), p(2.0, 3.0)]]]), [3, 5]);
    // Where outlines cross there is a corner on the nearest step: here at 0.6 of the way.
    let steps = |lat: i32, lon: i32| Place::new(lat, lon).unwrap();
    let low = vec![steps(-900, -900), steps(-900, 900), steps(0, 900), steps(0, -900)];
    let high = vec![steps(-300, -1), steps(200, 2), steps(200, -500), steps(-300, -500)];
    let crossed = union(&[areas_of(&[vec![low], vec![high]])]);
    assert!(crossed.places().contains(&steps(0, 1)), "{:?}", crossed.places());
    // What encloses nothing, and nothing at all.
    assert!(one(&[vec![vec![p(0.0, 0.0), p(2.0, 2.0), p(1.0, 1.0)]]]).is_empty() && one(&[]).is_empty());
    // As large as the map: products of its lengths are too much for 64 bits. One has a corner on
    // a side of the other, which stays a corner.
    let map = |north: f64| vec![p(-90.0, -180.0), p(-90.0, 180.0), p(north, 180.0), p(north, -180.0)];
    assert_eq!(one(&[vec![map(90.0)], vec![vec![p(-90.0, 0.0), p(90.0, 180.0), p(90.0, -180.0)]]]), [5]);
    assert_eq!(one(&[vec![map(-10.0)], vec![back(vec![p(-10.0, 180.0), p(90.0, 180.0), p(90.0, -180.0), p(-10.0, -180.0)])]]), [6]);
}

#[test]
fn gaps_are_closed_and_holes_are_not() {
    let p = |lat: f64, lon: f64| Place::from_degrees(lat, lon).unwrap();
    let ring = |south: f64, west: f64, height: f64, width: f64| {
        vec![p(south, west), p(south, west + width), p(south + height, west + width), p(south + height, west)]
    };
    // All of the globe, a half and an eighth of it, a square of a hundredth of a degree at the
    // equator and at 60 degrees. What is on the right of a ring counts less than nothing.
    let all = 4.0 * std::f64::consts::PI * 6371.007f64.powi(2);
    for (places, size) in [
        (ring(-90.0, -180.0, 180.0, 360.0), all),
        (ring(0.0, -180.0, 90.0, 360.0), all / 2.0),
        (ring(-90.0, 90.0, 90.0, 90.0), all / 8.0),
        (ring(0.0, 179.99, 0.01, 0.01), 1.2365),
        (ring(59.995, -180.0, 0.01, 0.01), 1.2365 / 2.0),
    ] {
        assert!((square_km(&places) / size - 1.0).abs() < 1e-4, "{} and not {size}", square_km(&places));
        let back: Vec<Place> = places.into_iter().rev().collect();
        assert!((square_km(&back) / size + 1.0).abs() < 1e-4, "{} and not less than nothing", square_km(&back));
    }
    // An area with holes of 1.2, 0.6 and 0.3 square kilometres, and an island of 0.3.
    let holes = [ring(1.0, 1.0, 0.01, 0.01), ring(1.0, 2.0, 0.005, 0.01), ring(1.0, 3.0, 0.005, 0.005)];
    let area = [vec![ring(0.0, 0.0, 9.0, 9.0)], holes.to_vec()].concat();
    let one = union(&[areas_of(&[area, vec![ring(20.0, 20.0, 0.005, 0.005)]])]);
    for (smallest, left) in [(0.0, 5), (0.2, 5), (0.5, 4), (1.0, 3), (1.5, 2), (1e9, 2)] {
        assert_eq!(filled(&one, smallest).rings().len(), left, "without holes of less than {smallest}");
    }
    // Two areas that do not quite touch: 11 m are missing between them over 100 km. The gap is
    // closed if it does not reach the outside.
    let [left, right] = [ring(0.0, 0.0, 1.0, 1.0), ring(0.0, 1.0001, 1.0, 1.0)];
    let bridges = [ring(0.0, 0.9, 0.01, 0.2), ring(0.99, 0.9, 0.01, 0.2)];
    let apart = union(&[areas_of(&[vec![left.clone()], vec![right.clone()]])]);
    assert_eq!(filled(&apart, 5.0).rings().len(), 2);
    let joined = union(&[areas_of(&[vec![left], vec![right], vec![bridges[0].clone()], vec![bridges[1].clone()]])]);
    assert_eq!([0.0, 1.0, 5.0].map(|smallest| filled(&joined, smallest).rings().len()), [2, 2, 1]);
    assert_eq!(filled(&areas_of(&[]), 1.0), areas_of(&[]));
}
