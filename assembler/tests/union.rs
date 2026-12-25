//! Areas made into one, against the areas themselves. What is inside is counted here in a way
//! of its own: edges north of a place, in whole numbers.
#![forbid(unsafe_code)]

use atlas_assembler::{holes, mosaic, square_km, up_to_the_end};
use atlas_geo::{Areas, Geodetic, Place, cube, geodetic_to_ecef};
use atlas_measure::{CountingAlloc, HeldScope};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// Refused is only what crosses too often.
fn union(all: &[Areas]) -> Areas {
    atlas_assembler::union(all).unwrap()
}

/// The same.
fn filled(one: &Areas, smallest: f64) -> Areas {
    atlas_assembler::filled(one, smallest).unwrap()
}

/// Half a step up and half a step to the side: no outline may move by more.
const MOVED: f64 = std::f64::consts::FRAC_1_SQRT_2 + 1e-9;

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

/// Edges meet at their ends at most, none is there twice, and no ring goes round nothing. All edges.
fn check_edges(one: &Areas) -> Vec<[Steps; 2]> {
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
    all
}

/// The same, and the area is on the left of every edge, and nothing is on its right. (Beside
/// short ones there may be another one within a few steps.)
fn check_outline(one: &Areas) {
    for [a, b] in &check_edges(one) {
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
            if to_edge(&areas, place) <= MOVED {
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

/// The same at any latitude and in all sizes: edges are compared with each other in strips of a
/// tenth of a degree, and these worlds are as high as a third of one up to seven hundred.
#[test]
fn areas_of_any_size_anywhere_become_one() {
    let mut random = Random(13);
    let (mut judged, mut inside) = (0, 0);
    for world in 0..3000 {
        let grid = [50_000, 250_000, 600_000, 1_400_000, 20_000_000, 140_000_000][world % 6] + random.below(9_999);
        let [south, west] = [900_000_000, 1_800_000_000].map(|end| random.below(2 * end - 5 * grid) - end);
        let place = |north: i64, east: i64| Place::new((south + north * grid) as i32, (west + east * grid) as i32).unwrap();
        let areas = small_world(&mut random, 1 + world % 5, place);
        let one = union(std::slice::from_ref(&areas));
        check_outline(&one);
        for _ in 0..30 {
            let place = [south + random.below(5 * grid), west + random.below(5 * grid)];
            if to_edge(&areas, place) > MOVED {
                let n = count(&areas, place);
                assert_eq!(count(&one, place), n.min(1), "world {world}: {place:?} is in {n} of {areas:?}");
                judged += 1;
                inside += usize::from(n > 0);
            }
        }
    }
    assert!(judged > 80_000 && inside > 30_000, "{judged} {inside}");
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

/// Two outlines that lie almost on each other cross often and at flat angles. When the places
/// were rounded one after the other that carried them away by up to 313 steps, and it took
/// minutes.
#[test]
fn no_outline_moves_by_more_than_half_a_step_each_way() {
    let place = |[lat, lon]: Steps| Place::new(lat as i32, lon as i32).unwrap();
    let mut random = Random(9);
    let mut worlds: Vec<Vec<Vec<Steps>>> = vec![
        vec![vec![[95, 22], [869, 198], [880, 548]], vec![[94, 22], [869, 198], [879, 549]]],
        vec![vec![[9901, 3386], [1161, 1832], [891, 490]], vec![[9900, 3386], [1162, 1832], [891, 489]]],
        vec![
            vec![[8_354_500, 4_654_700], [3_277_200, 5_722_700], [7_705_000, 3_991_300]],
            vec![[8_354_499, 4_654_700], [3_277_199, 5_722_700], [7_705_000, 3_991_300]],
        ],
    ];
    for i in 0..5000 {
        // A triangle of 1 m to 10 km, or a lake of forty corners, two to four times, each time as
        // if it was written down with a digit less.
        let (size, noise) = (10i64.pow(2 + i % 5), 1 + random.below(3));
        let first: Vec<Steps> = if i % 10 < 9 {
            (0..3).map(|_| [random.below(size), random.below(size)]).collect()
        } else {
            let corner = |k: i32| (f64::from(k) / 40.0 * std::f64::consts::TAU).sin_cos();
            (0..40)
                .map(corner)
                .map(|(s, c)| [s, c].map(|part| (part * size as f64 * (0.8 + random.below(100) as f64 / 500.0)) as i64))
                .collect()
        };
        let again = 1 + random.below(3);
        let mut world = vec![first.clone()];
        world
            .extend((0..again).map(|_| first.iter().map(|p| p.map(|at| at + random.below(2 * noise + 1) - noise)).collect::<Vec<Steps>>()));
        worlds.push(world);
    }
    let (mut judged, mut corners, mut farthest) = (0, 0, 0.0f64);
    for world in worlds {
        let rings = world.iter().map(|ring| {
            let mut ring: Vec<Place> = ring.iter().copied().map(place).collect();
            ring.dedup();
            while ring.len() > 1 && ring[0] == ring[ring.len() - 1] {
                ring.pop();
            }
            vec![ring]
        });
        let rings: Vec<Vec<Vec<Place>>> = rings.filter(|area| area[0].len() > 2).collect();
        if rings.is_empty() {
            continue;
        }
        let areas = areas_of(&rings);
        let one = union(std::slice::from_ref(&areas));
        check_edges(&one);
        corners += one.places().len();
        for corner in one.places() {
            let moved = to_edge(&areas, steps(*corner));
            assert!(moved <= MOVED, "{corner:?} is {moved:.1} steps from every outline of {world:?}");
            farthest = farthest.max(moved);
        }
        // And what is farther than that from all of them is as it was.
        for _ in 0..20 {
            let near = steps(areas.places()[random.below(areas.places().len() as i64) as usize]);
            let place = near.map(|at| at + random.below(9) - 4);
            if to_edge(&areas, place) > MOVED {
                assert_eq!(count(&one, place), count(&areas, place).min(1), "{place:?} in {world:?}");
                judged += 1;
            }
        }
    }
    assert!(judged > 50_000 && corners > 20_000 && farthest > 0.6, "{judged} {corners} {farthest}");
}

/// A line from pole to pole and back and so on, `n` times. If they are `crossed`, each crosses
/// all others.
fn zigzag(n: i32, crossed: bool) -> Areas {
    let places = (0..n).map(|i| {
        let lon = (340 * i64::from(Place::DEGREE) * i64::from(i) / i64::from(n) - 1_700_000_000) as i32 + i * i % 1000;
        let north = i % 2 == 1;
        Place::new(if north { 89 } else { -89 } * Place::DEGREE, if north && crossed { -lon } else { lon }).unwrap()
    });
    Areas::new(places.collect(), vec![n as u32], vec![1]).unwrap()
}

/// Memory goes by what goes in and comes out. A file of 3 KB with fifty lines from pole to pole had
/// taken 2.4 GB: what lies in several strips of latitude was kept in all of them.
#[test]
fn long_edges_take_no_more_memory_than_short_ones() {
    for (areas, name) in [(zigzag(200, true), "crossed"), (zigzag(3000, false), "side by side")] {
        let scope = HeldScope::begin();
        let one = union(std::slice::from_ref(&areas));
        let corners = areas.places().len() + one.places().len();
        let most = scope.peak() as usize;
        // Every corner is there as a place and as an edge, which is kept with where it goes.
        assert!(most < 120 * corners + 150_000, "{name}: {most} bytes for {corners} corners");
        assert!(one.places().len() >= areas.places().len(), "{name}: {} corners", one.places().len());
    }
}

/// On the globe an edge has as many points as its curve asks for. From pole to pole there had been
/// 57,000 of each, and 80 narrow triangles took 470 MB.
#[test]
fn nearly_straight_edges_take_little_memory_in_tiles() {
    let place = |lat: i32, tenths: i32| Place::new(lat * Place::DEGREE, tenths * (Place::DEGREE / 10)).unwrap();
    let triangle = |k: i32| vec![vec![place(-89, k * 40 - 1600), place(89, k * 40 - 1595), place(-89, k * 40 - 1590)]];
    let areas = areas_of(&(0..80).map(triangle).collect::<Vec<_>>());
    let scope = HeldScope::begin();
    let tiles = mosaic(&areas, 7).unwrap();
    let most = scope.peak() as usize;
    assert!(most < 60_000_000, "{most} bytes");
    assert!(tiles.size().corners > 80 * 2 * 100, "{:?}", tiles.size());
}

/// Every place where two cross becomes a corner. Nothing else would end lines that cross each
/// other everywhere.
#[test]
fn outlines_that_cross_everywhere_are_refused() {
    let why = atlas_assembler::union(&[zigzag(1600, true)]).unwrap_err();
    assert_eq!(why, "outlines that cross each other more than 1000000 times");
    assert!(atlas_assembler::union(&[zigzag(300, true)]).is_ok());
}

/// Outlines that lie on each other cross nowhere, but each is cut where the others have corners:
/// so many copies of a triangle beside an area that has so many corners on its long side.
#[test]
fn outlines_that_lie_on_each_other_too_often_are_refused() {
    let step = |north: i32, east: i32| Place::new(north, east).unwrap();
    let copies = |copies: i32, corners: i32| {
        let mut all = vec![vec![vec![step(0, 0), step(0, corners + 1), step(500, 500)]]; copies as usize];
        all.push(vec![(1..=corners).map(|east| step(0, east)).chain([step(-500, 500)]).collect()]);
        areas_of(&all)
    };
    let why = atlas_assembler::union(&[copies(2100, 2000)]).unwrap_err();
    assert_eq!(why, "outlines that meet each other more than 4000000 times");
    // What they have in common is no outline.
    let one = union(&[copies(300, 2000)]);
    assert_eq!(one.rings().map(<[_]>::len).collect::<Vec<_>>(), [6], "{:?}", one.places());
}

/// Nor does it matter how many areas lie on each other. (With every edge all of them had been kept
/// that lie beyond it: 10,000 squares in each other took 404 MB, and ten times as many would have
/// taken a hundred times as much.)
#[test]
fn areas_in_each_other_take_no_more_memory_than_others() {
    let square = |k: i32| [[-k, -k], [-k, k], [k, k], [k, -k]].map(|[north, east]| Place::new(1000 * north, 1000 * east).unwrap());
    let areas = areas_of(&(1..=4000).map(|k| vec![square(k).to_vec()]).collect::<Vec<_>>());
    let scope = HeldScope::begin();
    let one = union(std::slice::from_ref(&areas));
    let most = scope.peak() as usize;
    assert_eq!(one.places().len(), 4);
    assert!(most < 120 * areas.places().len() + 150_000, "{most} bytes for {} corners", areas.places().len());
}

/// Long edges side by side are compared, each with all others, and so is an edge with all places
/// where others cross close to it. (20,000 long areas took 20 s, and ten times as many would have taken
/// half an hour.)
#[test]
fn outlines_that_come_near_each_other_too_often_are_refused() {
    let place = |north: i32, east: i32| Place::new(north, east).unwrap();
    // Each begins where no other one is near, and so it ends. Beside them there is a coast full of
    // detail: without it their ends would be compared as often.
    let side_by_side = |n: i32| {
        let long =
            |k: i32| [(0, 0), (0, 2), (10_000_000, 10_000_002), (10_000_000, 10_000_000)].map(|(y, x)| place(y - 900 * k, x + 4 * k));
        let coast = (0..100_000).map(|k| place(k % 2 * 10, 800_000_000 + 20 * k)).chain([place(-9, 802_000_000), place(-9, 800_000_000)]);
        areas_of(&(0..n).map(|k| vec![long(k).to_vec()]).chain([vec![coast.collect()]]).collect::<Vec<_>>())
    };
    // Each crosses all others within some hundred metres, less than a million times in all.
    let through_one_place = |n: i32| {
        let long = |k: i32| {
            let (east, beside) = (2_000_000 * k - 600_000_000, k * k % 9973);
            [(-1, 0), (-1, 3), (1, 3), (1, 0)].map(|(up, wide)| place(450_000_000 * up, beside + wide - up * east)).to_vec()
        };
        areas_of(&(0..n).map(|k| vec![long(k)]).collect::<Vec<_>>())
    };
    for (many, few) in [(side_by_side(10_500), side_by_side(1000)), (through_one_place(600), through_one_place(100))] {
        let why = atlas_assembler::union(&[many]).err();
        assert_eq!(why.as_deref(), Some("outlines that come near each other more than 200000000 times"));
        assert!(atlas_assembler::union(&[few]).is_ok());
    }
}

/// Where gaps are filled, what is given back may be too much although what was given was not: that is
/// an error like any other. (It was a panic.)
#[test]
fn gaps_that_come_near_each_other_too_often_are_refused() {
    let place = |north: i32, east: i32| Place::new(north, east).unwrap();
    // An area with so many narrow cracks side by side.
    let cracked = |n: i32| {
        let around = vec![
            place(-10_000_000, -10_000_000),
            place(-10_000_000, 30_000_000),
            place(20_000_000, 30_000_000),
            place(20_000_000, -10_000_000),
        ];
        let crack = |k: i32| vec![place(0, 20 * k), place(1_000_000, 20 * k + 1_000_000), place(1_000_000, 20 * k + 1_000_010)];
        union(&[areas_of(&[std::iter::once(around).chain((0..n).map(crack)).collect()])])
    };
    let why = atlas_assembler::filled(&cracked(6000), 1.0).err();
    assert_eq!(why.as_deref(), Some("outlines that come near each other more than 200000000 times"));
    // Fewer of them are filled.
    let few = cracked(600);
    assert_eq!((few.rings().count(), filled(&few, 1e9).rings().count()), (601, 1));
}

/// Some lines make a large file. On the globe they are curves, each of up to 57,000 points, and in
/// tiles there is a part of them in every one that they pass. (400 of the first ones took 900 MB. And
/// 100,000 of the others would have taken 10 GB.) How many that will be is told before.
#[test]
fn outlines_that_are_too_long_for_tiles_are_refused() {
    let from_pole_to_pole = |n: i32| {
        let place = |north: i32, k: i32| Place::new(north * Place::DEGREE, 20 * k).unwrap();
        let strip = |k: i32| vec![vec![place(-89, 2 * k), place(-89, 2 * k + 1), place(89, 2 * k + 1), place(89, 2 * k)]];
        areas_of(&(0..n).map(strip).collect::<Vec<_>>())
    };
    let curved = (union(&[zigzag(400, true)]), zigzag(30, true), "outlines with more than 10000000 points on their curves");
    let straight = (from_pole_to_pole(10_000), from_pole_to_pole(100), "outlines that pass more than 2000000 borders of tiles");
    for (many, few, expected) in [curved, straight] {
        let scope = HeldScope::begin();
        assert_eq!(mosaic(&many, 7).err().as_deref(), Some(expected));
        let most = scope.peak() as usize;
        assert!(most < 500 * many.places().len() + 1_000_000, "{most} bytes for {} corners: {expected}", many.places().len());
        assert!(mosaic(&union(&[few]), 7).is_ok(), "{expected}");
    }
}

/// A coast full of detail takes about as long wherever it is. (Edges had been compared in strips and
/// kept in bands of a tenth of a degree. A coast that is all in one of them took fifty times as long as
/// one that goes through many, and would have taken two hundred with four times the corners. Areas
/// as wide as the map and a metre high took a thousand times as long.)
#[test]
fn detail_in_a_small_place_takes_no_longer() {
    let place = |north: i32, east: i32| Place::new(north, east).unwrap();
    // An island of 80,000 corners, as high as so many steps, on both sides of which the coast goes to
    // and fro by 500 m.
    let island = |high: i32| {
        let half = 40_000;
        let (up, jagged) = (high / half, |k: i32| (i64::from(k) * 7919 % 50_000) as i32);
        let west = (0..half).map(|k| place(k * up, 100_000 + jagged(k)));
        let east = (0..half).map(|k| place((half - k) * up, 400_000 + jagged(k)));
        west.chain(east).collect::<Vec<_>>()
    };
    let turned = |ring: Vec<Place>| ring.into_iter().map(|p| place(p.lon(), p.lat())).collect::<Vec<_>>();
    let flat = (0..8000).map(|k| vec![vec![place(100 * k, -1_700_000_000), place(100 * k, 1_700_000_000), place(100 * k + 50, 0)]]);
    // The least of three. A machine that has much else to do may let this one wait for half a minute, and
    // that is not how long it takes.
    let time = |areas: Areas| {
        let areas = [areas];
        let once = || {
            let begin = std::time::Instant::now();
            let one = union(&areas);
            (begin.elapsed().as_secs_f64(), one.places().len())
        };
        (0..3).map(|_| once()).reduce(|a, b| (a.0.min(b.0), a.1)).unwrap()
    };
    let (many, corners) = time(areas_of(&[vec![island(100_000_000)]]));
    assert_eq!(corners, 80_000);
    for (areas, name) in [(areas_of(&[vec![turned(island(100_000_000))]]), "in a strip"), (areas_of(&flat.collect::<Vec<_>>()), "flat")] {
        let (one, corners) = time(areas);
        assert!(corners >= 24_000 && one < 10.0 * many + 1.0, "{name}: {one:.2} s, and {many:.2} s for one through many strips");
    }
}

/// Ice with a gap of 0.79 square kilometres, in which is an island of ice, on it a lake.
#[test]
fn what_lies_in_a_gap_goes_with_it() {
    let ring = |south: f64, west: f64, size: f64| {
        [[0.0, 0.0], [0.0, size], [size, size], [size, 0.0]].map(|[y, x]| Place::from_degrees(south + y, west + x).unwrap()).to_vec()
    };
    let ice = vec![ring(0.0, 0.0, 2.0), ring(1.0, 1.0, 0.008)];
    let island = vec![ring(1.0015, 1.0015, 0.005), ring(1.002, 1.002, 0.001)];
    let one = union(&[areas_of(&[ice, island])]);
    let sizes = |one: &Areas| holes(one).map(|(rings, size)| (rings.concat().len(), (size * 100.0).round() / 100.0)).collect::<Vec<_>>();
    assert_eq!((one.rings().len(), sizes(&one)), (4, vec![(4, 0.79), (4, 0.01)]));
    let at = |one: &Areas, degrees: f64| count(one, [(degrees * 1e7) as i64; 2]);
    // The gap, the island, its lake.
    let places = [1.0005, 1.0016, 1.0025];
    assert_eq!(places.map(|degrees| at(&one, degrees)), [0, 1, 0]);
    let whole = filled(&one, 1.0);
    assert_eq!((whole.rings().len(), places.map(|degrees| at(&whole, degrees))), (1, [1; 3]));
    // Only the lake.
    let island = filled(&one, 0.1);
    assert_eq!((island.rings().len(), places.map(|degrees| at(&island, degrees))), (3, [0, 1, 1]));
    // One of half a square step whose longest edge has 80 degrees is a hole, though by rounding
    // its size may be on the wrong side of nothing. (Three Fibonacci numbers in a row: the square
    // of the second is one less or more than the product of the others.)
    for shift in 0..40 {
        let at = |lat: i32, lon: i32| Place::new(lat - shift * 7_654_321, lon - shift * 5_432_123).unwrap();
        let narrow = vec![at(0, 0), at(433_494_437, 701_408_733), at(267_914_296, 433_494_437)];
        let one = union(&[areas_of(&[vec![ring(-60.0, -60.0, 140.0), narrow]])]);
        assert_eq!((one.rings().len(), holes(&one).count(), filled(&one, 1.0).rings().len()), (2, 1, 1), "{shift}");
    }
}

/// How large a ring is, by Simpson's rule on a thousand parts of every edge. (An edge used to count as if
/// the Earth went straight from one end to the other: a hole of 11,000 square kilometres had half
/// a one and was closed.)
#[test]
fn a_ring_with_long_edges_has_its_size() {
    let by_parts = |ring: &[Steps]| {
        let radians = |steps: f64| (steps / 1e7).to_radians();
        let edges = (0..ring.len()).map(|i| (ring[i].map(|n| n as f64), ring[(i + 1) % ring.len()].map(|n| n as f64)));
        let below = edges.map(|(a, b)| {
            let sine = |part: f64| radians(a[0] + (b[0] - a[0]) * part).sin();
            let mean: f64 = (0..1000).map(|k| f64::from(k) / 1000.0).map(|k| sine(k) + 4.0 * sine(k + 0.0005) + sine(k + 0.001)).sum();
            radians(a[1] - b[1]) * mean / 6000.0
        });
        below.sum::<f64>() * 6371.007 * 6371.007
    };
    let size = |ring: &[Steps]| square_km(&ring.iter().map(|[lat, lon]| Place::new(*lat as i32, *lon as i32).unwrap()).collect::<Vec<_>>());
    let mut random = Random(10);
    let mut largest = 0.0f64;
    for i in 0..3000 {
        // Triangles of 5 km to 9000.
        let across = [500_000, 20_000_000, 800_000_000][i % 3];
        let middle = [random.below(1_800_000_000 - across) - 900_000_000, random.below(3_600_000_000 - across) - 1_800_000_000];
        let ring: Vec<Steps> = (0..3).map(|_| middle.map(|at| at + random.below(across))).collect();
        let (is, should) = (size(&ring), by_parts(&ring));
        assert!((is - should).abs() < 1e-6 + 1e-9 * should.abs(), "{is} and not {should} square kilometres: {ring:?}");
        largest = largest.max(should.abs());
    }
    assert!(largest > 1e7, "{largest}");
    let hole = size(&[[500_000_000, 0], [600_000_000, 100_000_000], [546_898_077, 50_000_000]]);
    assert!((hole.abs() - 11_020.0).abs() < 10.0, "{hole}");
}

/// The globe in cells of 30 degrees, each of ice or not: so many around it, and so many from the
/// south pole to the north pole.
const AROUND: usize = 12;
const UP: usize = 6;
type Cell = [usize; 2];
type Ice = [[bool; AROUND]; UP];

/// Any ice, now and then with none around a pole. But where cells of either kind meet in a corner
/// only, or two holes at a pole, all is ice: whether those are one is not said.
fn any_ice(random: &mut Random) -> Ice {
    let mut ice: Ice = std::array::from_fn(|_| std::array::from_fn(|_| random.below(100) < 55));
    for pole in [0, UP - 1] {
        if random.below(6) == 0 {
            ice[pole] = [false; AROUND];
        }
    }
    loop {
        let before = ice;
        for (up, around) in (0..UP).flat_map(|up| (0..AROUND).map(move |around| (up, around))) {
            let east = (around + 1) % AROUND;
            if up > 0 && ice[up - 1][around] == ice[up][east] && ice[up - 1][east] == ice[up][around] && ice[up][around] != ice[up][east] {
                [ice[up - 1][around], ice[up - 1][east], ice[up][around], ice[up][east]] = [true; 4];
            }
            if up % (UP - 1) == 0 && (0..AROUND).filter(|i| ice[up][*i] != ice[up][(i + 1) % AROUND]).count() > 2 {
                ice[up] = [true; AROUND];
            }
        }
        if ice == before {
            return ice;
        }
    }
}

/// The holes in it, found from cell to cell: all that is on the other side of an outline of the
/// ice, islands and what is in them too, if that is not more than half of the map.
fn holes_of(ice: &Ice) -> Vec<Vec<Cell>> {
    // Where cells meet that are not of one kind: the two, and where that border begins and ends.
    let corner = |up: usize, around: usize| if up % UP == 0 { [up, 0] } else { [up, around % AROUND] };
    let mut borders: Vec<([Cell; 2], [Cell; 2])> = Vec::new();
    for (up, around) in (0..UP).flat_map(|up| (0..AROUND).map(move |around| (up, around))) {
        let east = (around + 1) % AROUND;
        if ice[up][around] != ice[up][east] {
            borders.push(([[up, around], [up, east]], [corner(up, east), corner(up + 1, east)]));
        }
        if up > 0 && ice[up - 1][around] != ice[up][around] {
            borders.push(([[up - 1, around], [up, around]], [corner(up, around), corner(up, around + 1)]));
        }
    }
    let mut holes = Vec::new();
    while let Some(first) = borders.pop() {
        // What hangs together is one outline, since no two meet.
        let mut outline = vec![first];
        let mut i = 0;
        while i < outline.len() {
            let next;
            (next, borders) = borders.into_iter().partition(|(_, ends)| ends.iter().any(|end| outline[i].1.contains(end)));
            outline.extend::<Vec<_>>(next);
            i += 1;
        }
        let [a, b] = first.0;
        let mut cells = vec![if ice[a[0]][a[1]] { b } else { a }];
        i = 0;
        while i < cells.len() {
            let [up, around] = cells[i];
            let beside =
                [[up, (around + 1) % AROUND], [up, (around + AROUND - 1) % AROUND], [up + 1, around], [up.wrapping_sub(1), around]];
            for next in beside.into_iter().filter(|[up, _]| *up < UP) {
                let over = outline.iter().any(|(two, _)| *two == [cells[i], next] || *two == [next, cells[i]]);
                if !over && !cells.contains(&next) {
                    cells.push(next);
                }
            }
            i += 1;
        }
        if 2 * cells.len() <= UP * AROUND {
            holes.push(cells);
        }
    }
    holes
}

/// How high and wide a cell is.
const CELL: i64 = 30 * Place::DEGREE as i64;

/// A map of the ice. The first cells begin so far west.
fn map_of(ice: &Ice, west: i64) -> Areas {
    let mut all = Vec::new();
    for (up, around) in (0..UP).flat_map(|up| (0..AROUND).map(move |around| (up, around))).filter(|(up, around)| ice[*up][*around]) {
        let [south, from] = [(up as i64 - 3) * CELL, west + around as i64 * CELL];
        let mut cell = |from: i64, to: i64| {
            let corners = [[south, from], [south, to], [south + CELL, to], [south + CELL, from]];
            all.push(vec![corners.map(|[lat, lon]| Place::new(lat as i32, lon as i32).unwrap()).to_vec()]);
        };
        let end = 6 * CELL;
        cell(from, (from + CELL).min(end));
        if from + CELL > end {
            cell(-end, from + CELL - 2 * end);
        }
    }
    areas_of(&all)
}

/// How many square kilometres each has, the smallest first.
fn sizes(holes: &[Vec<Cell>]) -> Vec<f64> {
    let sine = |up: usize| (up as f64 * 30.0 - 90.0).to_radians().sin();
    let cell = |[up, _]: &Cell| std::f64::consts::TAU / AROUND as f64 * (sine(up + 1) - sine(*up)) * 6371.007 * 6371.007;
    let mut sizes: Vec<f64> = holes.iter().map(|cells| cells.iter().map(cell).sum()).collect();
    sizes.sort_by(f64::total_cmp);
    sizes
}

/// A map ends at 180 degrees and at the poles, the globe does not: whatever the longitude at which
/// a map of it is cut open, it has the same holes, of the same size, and the same are closed. (Holes
/// across the 180th meridian were none, nor was the one around the south pole, where the ice of
/// Natural Earth ends 7.5 m before it.)
#[test]
fn a_hole_is_a_hole_wherever_the_map_ends() {
    let mut random = Random(21);
    let (mut judged, mut across, mut poles, mut closed, mut in_tiles) = (0, 0, 0, 0, 0);
    for world in 0..3000 {
        let ice = any_ice(&mut random);
        // Every other map ends between two cells, all others in the middle of some.
        let west = -6 * CELL + if world % 2 == 0 { 0 } else { 1 + random.below(CELL - 1) };
        let one = union(&[map_of(&ice, west)]);
        let check = |one: &Areas, ice: &Ice| {
            let expected = holes_of(ice);
            let mut found: Vec<f64> = holes(one).map(|(_, size)| size).collect();
            found.sort_by(f64::total_cmp);
            let same = found.len() == expected.len() && found.iter().zip(sizes(&expected)).all(|(a, b)| (a / b - 1.0).abs() < 1e-9);
            assert!(same, "world {world}: {found:?} and not {:?} in {ice:?} from {west}", sizes(&expected));
            for (up, around) in (0..UP).flat_map(|up| (0..AROUND).map(move |around| (up, around))) {
                let lon = west + around as i64 * CELL + CELL / 3;
                let place = [(up as i64 - 3) * CELL + CELL / 3, if lon > 6 * CELL { lon - 12 * CELL } else { lon }];
                assert_eq!(count(one, place) == 1, ice[up][around], "world {world}: {place:?} in {ice:?} from {west}");
            }
            expected
        };
        let expected = check(&one, &ice);
        judged += expected.len();
        across += holes(&one).filter(|(rings, _)| rings.len() > 1).count();
        poles += expected.iter().filter(|cells| (0..AROUND).all(|around| cells.contains(&[0, around]))).count();
        // Without some of them, or without all.
        let limit = sizes(&expected).get(world % 3).map_or(f64::INFINITY, |size| size * 1.000_001);
        let mut whole = ice;
        for hole in expected.iter().filter(|hole| sizes(std::slice::from_ref(hole))[0] < limit) {
            hole.iter().for_each(|[up, around]| whole[*up][*around] = true);
            closed += 1;
        }
        let filled = filled(&one, limit);
        check(&filled, &whole);
        // And so it is on the globe.
        if world % 30 < 2 && !filled.is_empty() {
            let tiles = mosaic(&filled, 2).unwrap();
            for (up, around) in (0..UP).flat_map(|up| (0..AROUND).map(move |around| (up, around))) {
                let place = [(up as f64 - 3.0) * 30.0 + 11.0, (west as f64 / 1e7) + around as f64 * 30.0 + 11.0];
                let (piece, at) = tiles.find(cube::to_unit(geodetic_to_ecef(Geodetic::from_degrees(place[0], place[1], 0.0))), 1);
                assert_eq!(tiles.winding(piece, at) != 0, whole[up][around], "world {world}: {place:?} in {whole:?}");
                in_tiles += 1;
            }
        }
    }
    let enough = judged > 8000 && across > 1200 && poles > 300 && closed > 5000 && in_tiles > 10_000;
    assert!(enough, "{judged} holes, {across} across the end, {poles} around the south pole, {closed} closed, {in_tiles} places in tiles");
}

/// All cells that hang together with one, from side to side, or if `corners` also from corner to
/// corner, as all do at a pole.
fn hang_together(is_one: impl Fn(Cell) -> bool, first: Cell, corners: bool) -> Vec<Cell> {
    let mut cells = vec![first];
    let mut i = 0;
    while i < cells.len() {
        let [up, around] = cells[i];
        i += 1;
        for next in (0..UP).flat_map(|up| (0..AROUND).map(move |around| [up, around])) {
            let [higher, further] = [up.abs_diff(next[0]), around.abs_diff(next[1]).min(AROUND - around.abs_diff(next[1]))];
            let at_a_pole = higher == 0 && up % (UP - 1) == 0;
            let is_beside = higher + further == 1 || (corners && (at_a_pole || higher.max(further) == 1));
            if is_beside && is_one(next) && !cells.contains(&next) {
                cells.push(next);
            }
        }
    }
    cells
}

/// Two holes that touch in a corner are two, and the ice around them is one, though it does no more
/// than touch there itself: also on the 180th meridian, where a map ends on two sides, and at the
/// poles, where all corners are one place. (On the meridian such holes were one, or none. A gap that
/// touched another one there was not closed if both together were too large for that.)
#[test]
fn holes_that_touch_in_a_corner_are_two_wherever_the_map_ends() {
    let mut random = Random(23);
    let (mut judged, mut touch, mut at_poles, mut closed) = (0, 0, 0, 0);
    // By what hangs together: around each ice that does so everything else is a hole, as much of it as
    // hangs together from side to side, if that is not more than half of the map.
    let holes_around = |ice: &Ice| {
        let all = || (0..UP).flat_map(|up| (0..AROUND).map(move |around| [up, around]));
        let (mut seen, mut holes) = (Vec::<Cell>::new(), Vec::new());
        for first in all().filter(|[up, around]| ice[*up][*around]) {
            if seen.contains(&first) {
                continue;
            }
            let one = hang_together(|[up, around]| ice[up][around], first, true);
            let mut beyond = one.clone();
            for cell in all() {
                if !beyond.contains(&cell) {
                    let hole = hang_together(|next| !one.contains(&next), cell, false);
                    beyond.extend(&hole);
                    if 2 * hole.len() <= UP * AROUND {
                        holes.push(hole);
                    }
                }
            }
            seen.extend(one);
        }
        holes
    };
    for world in 0..3000 {
        let ice: Ice = std::array::from_fn(|_| std::array::from_fn(|_| random.below(100) < 50 + world % 30));
        // Two in three maps end between two cells.
        let west = -6 * CELL + if world % 3 < 2 { 0 } else { 1 + random.below(CELL - 1) };
        let one = union(&[map_of(&ice, west)]);
        let check = |one: &Areas, ice: &Ice| {
            let expected = holes_around(ice);
            let mut found: Vec<f64> = holes(one).map(|(_, size)| size).collect();
            found.sort_by(f64::total_cmp);
            let same = found.len() == expected.len() && found.iter().zip(sizes(&expected)).all(|(a, b)| (a / b - 1.0).abs() < 1e-9);
            assert!(same, "world {world}: {found:?} and not {:?} in {ice:?} from {west}", sizes(&expected));
            expected
        };
        let expected = check(&one, &ice);
        judged += expected.len();
        let not = |up: usize, around: usize| !ice[up][around % AROUND];
        // On the border of the map if that is between two cells.
        touch += usize::from(
            world % 3 < 2
                && (1..UP).any(|up| {
                    let [a, b, c, d] = [not(up - 1, AROUND - 1), not(up - 1, 0), not(up, AROUND - 1), not(up, 0)];
                    a == d && b == c && a != b
                }),
        );
        at_poles += [0, UP - 1].into_iter().filter(|up| (0..AROUND).filter(|i| not(*up, *i) && !not(*up, *i + 1)).count() > 1).count();
        // Without some of them, each by itself.
        let limit = sizes(&expected).get(world as usize % 3).map_or(f64::INFINITY, |size| size * 1.000_001);
        let mut whole = ice;
        for hole in expected.iter().filter(|hole| sizes(std::slice::from_ref(hole))[0] < limit) {
            hole.iter().for_each(|[up, around]| whole[*up][*around] = true);
            closed += 1;
        }
        check(&filled(&one, limit), &whole);
    }
    let enough = judged > 20_000 && touch > 600 && at_poles > 3000 && closed > 6000;
    assert!(enough, "{judged} holes, {touch} worlds where cells touch on the border of the map, {at_poles} poles, {closed} closed");
}

/// The same globe has the same holes, whichever of 36 meridians its map ends at. It has triangles, four
/// to a square of ten degrees, and a few blocks as high as several of those: so there are corners
/// that touch the end of the map where an edge beyond it has none, and others that touch it from
/// one side or from both.
#[test]
fn a_corner_that_touches_the_end_of_the_map_closes_a_hole() {
    const SQUARE: i64 = 10 * Place::DEGREE as i64;
    let mut random = Random(24);
    let (mut judged, mut touch) = (0, 0);
    for world in 0..150 {
        let (part, blocks) = (15 + 5 * (world % 6), 4 + world % 9);
        let mut ice: Vec<Vec<Steps>> = Vec::new();
        for (up, around, side) in (-6..6).flat_map(|up| (0..36).flat_map(move |around| (0..4).map(move |side| (up, around, side)))) {
            if random.below(100) < part {
                let corners = [[0, 0], [0, 2], [2, 2], [2, 0], [0, 0]];
                let at = |[north, east]: Steps| [up * SQUARE + north * SQUARE / 2, around * SQUARE + east * SQUARE / 2];
                ice.push(vec![at(corners[side]), at(corners[side + 1]), at([1, 1])]);
            }
        }
        for _ in 0..blocks {
            let [south, west] = [random.below(8) - 6, random.below(36)];
            let [north, east] = [south + 2 + random.below(3), west + 1 + random.below(3)];
            // In columns, each with corners at its ends only.
            for around in west..east {
                ice.push(
                    [[south, around], [south, around + 1], [north, around + 1], [north, around]]
                        .map(|at| at.map(|at| at * SQUARE))
                        .to_vec(),
                );
            }
        }
        let map = |end: i64| {
            let place = |[lat, lon]: Steps| Place::new(lat as i32, lon as i32).unwrap();
            let areas = ice.iter().map(|ring| {
                let west = ring.iter().map(|[_, lon]| *lon).min().unwrap();
                let turned = (west - end * SQUARE).rem_euclid(36 * SQUARE) - 18 * SQUARE - west;
                vec![ring.iter().map(|[lat, lon]| place([*lat, lon + turned])).collect()]
            });
            union(&[areas_of(&areas.collect::<Vec<_>>())])
        };
        let sizes = |one: &Areas| {
            let mut sizes: Vec<f64> = holes(one).map(|(_, size)| size).collect();
            sizes.sort_by(f64::total_cmp);
            sizes
        };
        let first = sizes(&map(0));
        for end in [1 + random.below(17), 18 + random.below(18)] {
            let one = map(end);
            let there = sizes(&one);
            let same = there.len() == first.len() && there.iter().zip(&first).all(|(a, b)| (a / b - 1.0).abs() < 1e-9);
            assert!(same, "world {world}: {} holes if the map ends at {end}, and {} if it ends at 0", there.len(), first.len());
            judged += there.len();
            // Ways that go from one end of the map to one.
            touch += holes(&one).filter(|(rings, _)| rings.len() > 1).count();
        }
    }
    assert!(judged > 10_000 && touch > 300, "{judged} holes, {touch} across the end of a map");
}

/// Holes in the corners of the map, where two of its ends meet: as large as they are ten degrees
/// further east, and closed like those.
#[test]
fn a_hole_in_a_corner_of_the_map_is_a_hole() {
    let place = |[lat, lon]: [f64; 2]| Place::from_degrees(lat, lon).unwrap();
    // From the south pole and 180 degrees west: beside both, along either, and from the corner only.
    let holes_there: [&[[f64; 2]]; 5] = [
        &[[0.0, 0.0], [0.0, 3.0], [4.0, 0.0]],
        &[[0.0, 0.0], [5.0, 4.0], [4.0, 0.0]],
        &[[0.0, 0.0], [0.0, 3.0], [5.0, 4.0]],
        &[[0.0, 0.0], [3.0, 5.0], [5.0, 3.0]],
        &[[0.0, 0.0], [0.0, 9.0], [2.0, 9.0], [2.0, 3.0], [3.0, 3.0], [3.0, 0.0]],
    ];
    for (i, hole) in holes_there.into_iter().enumerate() {
        for (north, east) in [(false, false), (false, true), (true, false), (true, true)] {
            let sizes = [0.0, 10.0].map(|away| {
                let at = |[up, along]: &[f64; 2]| {
                    let lon = if east { 180.0 - along - away } else { along + away - 180.0 };
                    place([if north { 90.0 - up } else { up - 90.0 }, lon])
                };
                let map = [[-90.0, -180.0], [-90.0, 180.0], [90.0, 180.0], [90.0, -180.0]].map(place).to_vec();
                let one = union(&[areas_of(&[vec![map, hole.iter().map(at).collect()]])]);
                let sizes: Vec<f64> = holes(&one).map(|(_, size)| size).collect();
                assert_eq!(sizes.len(), 1, "{i}, {north} {east}, {away} degrees away: {sizes:?}");
                let whole = filled(&one, sizes[0] * 1.000_001);
                assert_eq!((holes(&whole).count(), whole.rings().len()), (0, 1), "{i}, {north} {east}, {away} degrees away");
                sizes[0]
            });
            assert!(sizes[0] > 1000.0 && (sizes[0] / sizes[1] - 1.0).abs() < 1e-9, "{i}, {north} {east}: {sizes:?}");
        }
    }
}

/// Ice whose eastern half ends a little before the map does.
#[test]
fn what_nearly_reaches_the_end_of_the_map_reaches_it() {
    let steps = |lat: i32, lon: i32| Place::new(lat, lon).unwrap();
    let (end, degree) = (180 * Place::DEGREE, Place::DEGREE);
    let west =
        vec![steps(-80 * degree, 170 * degree), steps(-80 * degree, end), steps(-70 * degree, end), steps(-70 * degree, 170 * degree)];
    let east = vec![
        steps(-80 * degree, 106 - end),
        steps(-80 * degree, -170 * degree),
        steps(-70 * degree, -170 * degree),
        steps(-70 * degree, 2954 - end),
        steps(-75 * degree, 1327 - end),
    ];
    // Nothing is left of one that has two corners then, nor of an area that has no other ring.
    let narrow = vec![steps(0, end - 100), steps(100, end), steps(100, end - 200), steps(100, end - 100)];
    let lake = vec![steps(-76 * degree, 171 * degree), steps(-75 * degree, 172 * degree), steps(-76 * degree, 172 * degree)];
    let near = vec![steps(10, end - 3000), steps(20, end - 3000), steps(20, end - 5000), steps(10, end - 5000)];
    let areas = areas_of(&[vec![west.clone(), narrow.clone(), lake.clone()], vec![narrow], vec![east], vec![near.clone()]]);
    let whole = up_to_the_end(&areas, 3000);
    let on = |lat: i32| steps(lat * degree, -end);
    let moved = vec![on(-80), steps(-80 * degree, -170 * degree), steps(-70 * degree, -170 * degree), on(-70), on(-75)];
    assert_eq!(whole, areas_of(&[vec![west, lake], vec![moved], vec![near]]));
    assert_eq!(up_to_the_end(&areas, 0), areas);
    // On the globe there is no coast between the halves, and there was one.
    let along = |areas: &Areas| {
        let tiles = mosaic(&union(std::slice::from_ref(areas)), 7).unwrap();
        let middle = |lat: f64| tiles.find(cube::to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat, 180.0, 0.0))), 6).0;
        [-78.5, -76.5, -73.0].map(|lat| tiles.chains(middle(lat)).len())
    };
    assert_eq!((along(&whole), along(&areas).iter().all(|chains| *chains > 0)), ([0; 3], true));
}
