//! Roofs with a face above every wall, from what the tags of OpenStreetMap say to the triangles
//! that a GPU gets, compared with rules that know nothing of faces (`e2e::slopes`).
#![forbid(unsafe_code)]

use atlas_assembler::buildings::{Id, Kind, Roof, Solid};
use atlas_buildings::steps;
use atlas_geo::Place;
use atlas_geo::cube::Tile;
use e2e::Rng;
use e2e::buildings::{Metres, Shell, all, from_edges, in_tile, odd, only, places, places_off_the_poles, read, round, winged};
use e2e::osm::Map;
use e2e::roofs::{filled, reach, rectangle};
use e2e::slopes::{End, Slabs, Squares, bent, deepest};
use std::collections::HashSet;

type Rings = Vec<Vec<[f64; 2]>>;

/// A shape of a roof.
#[derive(Clone, Copy, Debug)]
struct Shape {
    name: &'static str,
    kind: Kind,
    /// How much of the end of a ridge is a wall: at the end that looks to the front, and at all
    /// others.
    gables: [f64; 2],
    /// Where it bends on the way up, and how high it is there.
    bend: [f64; 2],
    /// How high it is where it is farthest from the walls, as a part of what the angle makes it.
    high: f64,
}

const STRAIGHT: [f64; 2] = [0.5, 0.5];

const fn shape(name: &'static str, kind: Kind, gables: [f64; 2], bend: [f64; 2], high: f64) -> Shape {
    Shape { name, kind, gables, bend, high }
}

const SHAPES: [Shape; 8] = [
    shape("hipped", Kind::Hipped, [0.0, 0.0], STRAIGHT, 1.0),
    shape("mansard", Kind::Mansard, [0.0, 0.0], [0.3, 0.6], 1.0),
    shape("quadruple_saltbox", Kind::QuadrupleSaltbox, [0.0, 0.0], [0.5, 1.0], 0.5),
    shape("half-hipped", Kind::HalfHipped, [0.5, 0.5], STRAIGHT, 1.0),
    shape("side_hipped", Kind::SideHipped, [0.0, 1.0], STRAIGHT, 1.0),
    shape("side_half-hipped", Kind::SideHalfHipped, [0.5, 1.0], STRAIGHT, 1.0),
    shape("gabled", Kind::Gabled, [1.0, 1.0], STRAIGHT, 1.0),
    shape("gambrel", Kind::Gambrel, [1.0, 1.0], [0.3, 0.6], 1.0),
];

/// A house on the map, in metres around a place.
#[derive(Clone, Debug)]
struct House {
    around: Place,
    rings: Rings,
    shape: Shape,
    /// Where the roof begins.
    eaves: f64,
    /// By how many metres it goes up on one.
    slope: f64,
    /// Where the front looks, if somebody says it.
    front: Option<[f64; 2]>,
}

impl House {
    /// How high it is in a place that is so far from the walls, if none is farther than `deepest`.
    fn high(&self, far: f64, deepest: f64) -> f64 {
        self.eaves + self.slope * self.shape.high * deepest * bent(far / deepest, self.shape.bend)
    }
}

/// Puts houses on a map, all over the Earth. The angle of their roofs says how steep they are.
fn mapped(rng: &mut Rng, houses: impl IntoIterator<Item = (Shape, Rings)>) -> (Map, Vec<House>) {
    let (mut map, places) = (Map::default(), places_off_the_poles());
    let put = |(i, (shape, rings)): (usize, (Shape, Rings))| {
        let around = places[i % places.len()];
        let metres = Metres::around(around);
        let (levels, angle) = (1 + i % 3, (rng.range(20.0, 50.0)).round());
        let mut tags = vec![("roof:angle", angle.to_string()), ("building:levels", levels.to_string())];
        // (Whoever says it of a gabled one means a single ridge.)
        let front = (shape.gables[0] < shape.gables[1] && i % 3 > 0).then(|| rng.range(0.0, 360.0).round());
        if let Some(degrees) = front {
            tags.push(("roof:direction", degrees.to_string()));
        }
        let tags: Vec<(&str, &str)> = tags.iter().map(|(key, value)| (*key, &value[..])).collect();
        let ways: Vec<(i64, &str)> =
            rings.iter().map(|ring| (map.ring(&ring.iter().map(|p| metres.place(*p)).collect::<Vec<_>>(), &[]), "")).collect();
        map.relation(&ways, &[&tags[..], &[("type", "multipolygon"), ("building", "yes"), ("roof:shape", shape.name)]].concat());
        let front = front.map(|degrees| [degrees.to_radians().sin(), degrees.to_radians().cos()]);
        House { around, rings, shape, eaves: 3.5 * levels as f64, slope: angle.to_radians().tan(), front }
    };
    let houses = houses.into_iter().enumerate().map(put).collect();
    (map, houses)
}

/// The rings of a house turned by an angle, with the middle of the first one where it turns.
fn turned(rings: Rings, angle: f64) -> Rings {
    let n = rings[0].len() as f64;
    let [mx, my] = [0, 1].map(|axis| rings[0].iter().map(|p| p[axis]).sum::<f64>() / n);
    let (sin, cos) = angle.sin_cos();
    let turn = |[x, y]: [f64; 2]| [cos * (x - mx) - sin * (y - my), sin * (x - mx) + cos * (y - my)];
    rings.into_iter().map(|ring| ring.into_iter().map(turn).collect()).collect()
}

/// How far a roof is from what it should be in some places of its house.
#[derive(Default)]
struct Off {
    /// In steps, as a part of what rounding may do. A corner of a face is up to a step from where
    /// it was meant to be, and up to 4 where lines were drawn together, and the steeper the roof
    /// is, the more that says about its height.
    high: Vec<f64>,
    /// By how many degrees it looks elsewhere, where it is flat all around.
    looks: Vec<f64>,
    /// In so many of these places there is a strip that does look elsewhere, but 12 cm beside them
    /// it is as it should be. (It was asked that there is none, until one of 44,000 places was on
    /// one. If two walls on one line are a step beside it after rounding, the face of another wall
    /// comes between those above them like a tongue, 2 steps wide.)
    strips: usize,
}

impl Off {
    fn add(&mut self, mut other: Self) {
        self.high.append(&mut other.high);
        self.looks.append(&mut other.looks);
        self.strips += other.strips;
    }

    fn worst(&self) -> f64 {
        self.high.iter().copied().fold(0.0, f64::max)
    }

    /// The largest of the smallest: of half of them, of 99 %, of 99.9 %, and of all.
    fn parts(of: &mut [f64]) -> [f64; 4] {
        of.sort_by(f64::total_cmp);
        [0.5, 0.99, 0.999, 1.0].map(|part| of[((of.len() - 1) as f64 * part) as usize])
    }
}

/// The shortest line of a roof, seen from above, in steps. (What is shorter between two corners of
/// the outline is part of a wall.)
fn shortest(solid: &Solid) -> f64 {
    let (n, roof) = (solid.corners.len(), &solid.roof);
    let at = |i: u16| match usize::from(i) {
        i if i < n => solid.corners[i].map(f64::from),
        i => [roof.nodes[i - n][0], roof.nodes[i - n][1]].map(f64::from),
    };
    let (mut from, mut least) = (0, f64::INFINITY);
    for end in roof.ends.iter().map(|end| usize::from(*end)) {
        let way = &roof.ways[from..end];
        for (i, a) in way.iter().enumerate() {
            let b = way[(i + 1) % way.len()];
            if usize::from(*a.max(&b)) >= n {
                let ([ax, ay], [bx, by]) = (at(*a), at(b));
                least = least.min((bx - ax).hypot(by - ay));
            }
        }
        from = end;
    }
    least
}

/// Places in a house, but not close to its walls.
fn within(house: &House, rng: &mut Rng, tries: u32) -> Vec<[f64; 2]> {
    let far = house.rings[0].iter().flatten().fold(0.0, |most: f64, x| most.max(x.abs()));
    let all = (0..tries).map(|_| [rng.range(-far, far), rng.range(-far, far)]);
    all.filter(|p| odd(&house.rings, *p) && from_edges(&house.rings, *p) > 0.1).collect()
}

/// Asks a shell how high it is and where it looks, in some places of a house that is `high` there,
/// in metres.
fn compared(house: &House, tile: Tile, shell: &Shell, places: &[[f64; 2]], high: impl Fn([f64; 2]) -> f64) -> Off {
    let at = in_tile(tile, house.around);
    let steepest = house.slope * house.shape.high * house.shape.bend[1] / house.shape.bend[0];
    let mut off = Off::default();
    for p in places.iter().copied() {
        let (found, looks) = shell.slope(at([p[0], p[1], 0.0])).unwrap();
        off.high.push((found - at([0.0, 0.0, high(p)])[2]).abs() / (1.0 + 4.0 * steepest));
        // How fast it goes up to both sides, along both axes.
        let to = |x: f64, y: f64| (high([p[0] + x, p[1] + y]) - high(p)) / (x + y);
        let [[west, east], [south, north]] = [[to(-0.3, 0.0), to(0.3, 0.0)], [to(0.0, -0.3), to(0.0, 0.3)]];
        if (east - west).abs().max((north - south).abs()) < 1e-6 {
            // The same direction in the tile: its north may be another one.
            let ([ox, oy, _], [x, y, _]) = (at([p[0], p[1], 0.0]), at([p[0] - east, p[1] - north, 0.0]));
            let up = steps(tile.level);
            let [x, y, z] = [(x - ox) / up, (y - oy) / up, 1.0];
            let from = |looks: [f64; 3]| {
                let cos = (x * looks[0] + y * looks[1] + z * looks[2]) / (x * x + y * y + z * z).sqrt();
                cos.min(1.0).acos().to_degrees()
            };
            let mut degrees = from(looks);
            if degrees > 3.0 {
                let turn = |i: u32| (std::f64::consts::FRAC_PI_4 * f64::from(i)).sin_cos();
                let beside = (0..8).map(turn).map(|(sin, cos)| at([p[0] + 0.12 * cos, p[1] + 0.12 * sin, 0.0]));
                // (Some may be on the other side of a wall.)
                degrees = beside.filter_map(|p| shell.slope(p)).map(|(_, looks)| from(looks)).fold(degrees, f64::min);
                off.strips += 1;
            }
            off.looks.push(degrees);
        }
    }
    off
}

#[test]
fn e2e_sloped_roofs_on_right_angles_are_distances_in_squares() {
    let mut rng = Rng(51);
    let house = |mut i: usize| {
        let shape = SHAPES[i % SHAPES.len()];
        loop {
            // (Where a wall steps back it does so by 0.9 m at least. In steps of 3 cm the direction
            // of a shorter one is off by degrees, and high above it the roof is so by much more.)
            let ring = winged(&mut rng, 1 + (i / 8 % 6) as u32, |rng| rng.range(4.0, 12.0).round());
            let [wide, deep] = [0; 2].map(|_| rng.range(0.9, 1.1));
            let ring: Vec<[f64; 2]> = ring.into_iter().map(|[x, y]| [wide * x, deep * y]).collect();
            let east = ring.iter().map(|p| p[0]).fold(0.0, f64::max);
            let mut rings = vec![ring];
            // Some have a yard where all blocks meet.
            if i % 5 == 0 {
                let ([from, to], [low, high]) = ([rng.range(0.2, 0.4), rng.range(0.5, 0.8)].map(|part| part * east), [-1.5, 1.5]);
                rings.push(vec![[from, low], [to, low], [to, high], [from, high]]);
            }
            // A gabled one that is nearly a rectangle has one ridge over all of it, and so has one
            // without an end for any other: that is asked in `roofs.rs`. (Until a reviewer asked,
            // this left out those with a yard and no end as well, and nobody saw that they had a
            // single ridge over the yard.)
            let is_asked = |ends: Vec<End>| shape.gables[0] < 1.0 || filled(&rings) < 0.8 && (rings.len() > 1 || !ends.is_empty());
            if Squares::of(&rings).ends().is_some_and(is_asked) {
                return (shape, turned(rings, rng.range(0.0, 6.3)));
            }
            i += 8;
        }
    };
    let houses: Vec<(Shape, Rings)> = (0..2400).map(house).collect();
    let (map, houses) = mapped(&mut Rng(52), houses);
    let built = read(&map);
    let mut roofs = [0; Kind::ALL.len()];
    SHAPES.iter().for_each(|shape| roofs[shape.kind as usize] = 300);
    assert_eq!((built.counts.roofs, built.counts.plain, built.counts.nonsense), (roofs, 0, 0));
    let (mut every, mut ends, mut rng) = (Off::default(), 0, Rng(53));
    for ((tile, building), house) in all(&built).into_iter().zip(&houses) {
        let shell = Shell::of(&building.solids[0], 0);
        // (A strip that is only some steps wide may look anywhere. So where light falls is not
        // asked triangle by triangle, but place by place.)
        shell.check_within(f64::INFINITY).unwrap_or_else(|why| panic!("{why}: {house:?}"));
        // What is nearly in one place is in one. (That is less than 3 steps, and rounding takes
        // both ends of a line nearer to each other by 0.71 at most.)
        let shortest = shortest(&building.solids[0]);
        assert!(shortest > 3.0 - 2f64.sqrt(), "a line of {shortest} steps: {house:?}");
        let mut squares = Squares::of(&house.rings);
        let there = squares.ends().unwrap();
        ends += there.len();
        // Right behind the middle of a wall it is seen best what the end of its ridge is.
        let behind = there.iter().map(|end| [0, 1].map(|axis| end.middle[axis] - 0.4 * end.out[axis]));
        let places: Vec<[f64; 2]> = within(house, &mut rng, 60).into_iter().chain(behind).collect();
        // The end that looks to the front, or any if nobody says where that is.
        let looks = |i: &usize| house.front.map_or(0.0, |[x, y]| there[*i].out[0] * x + there[*i].out[1] * y);
        let most = (0..there.len()).map(|i| looks(&i)).fold(f64::NEG_INFINITY, f64::max);
        let fronts: Vec<usize> = (0..there.len()).filter(|i| looks(i) > most - 0.01).collect();
        let with = |front: &usize| {
            for (i, end) in there.iter().enumerate() {
                squares.raised[end.wall] = 0.5 * end.long * house.shape.gables[usize::from(i != *front)];
            }
            let deepest = deepest(&house.rings, |p| squares.far(p));
            compared(house, tile, &shell, &places, |p| house.high(squares.far(p), deepest))
        };
        let fronts = if fronts.is_empty() { vec![0] } else { fronts };
        let off = fronts.iter().map(with).min_by(|a, b| a.worst().total_cmp(&b.worst())).unwrap();
        assert!(off.worst() < 2.0, "{}: {house:?}", off.worst());
        every.add(off);
    }
    let (high, looks) = (Off::parts(&mut every.high), Off::parts(&mut every.looks));
    println!("{} places, {ends} ends, {high:.2?} of what may be, {} slopes, {looks:.2?} degrees", every.high.len(), every.looks.len());
    assert!(high[2] < 0.75 && looks[2] < 2.0 && looks[3] < 3.0);
    assert!(every.high.len() > 50_000 && every.looks.len() > 40_000 && every.strips < 4 && ends > 7_000);
}

#[test]
fn e2e_a_block_round_a_yard_has_a_roof_on_its_wings_and_none_over_the_yard() {
    let around = Place::from_degrees(41.4, 2.2).unwrap();
    let metres = Metres::around(around);
    let square = |half: f64| vec![[-half, -half], [half, -half], [half, half], [-half, half]];
    let (tan30, mut rng) = (30f64.to_radians().tan(), Rng(60));
    // What somebody may say about how a ridge lies means the ridges of the wings here.
    let said = [&[][..], &[("roof:orientation", "along")], &[("roof:orientation", "across")], &[("roof:direction", "N")]];
    // As long as a block is and as wide as its wings are, in metres.
    for (i, (long, wing)) in [(40.0, 12.0), (60.0, 12.0), (80.0, 14.0), (100.0, 15.0), (120.0, 16.0)].into_iter().enumerate() {
        for (name, high) in [("gabled", tan30), ("gambrel", 1.0), ("hipped", tan30)] {
            let rings = turned(vec![square(0.5 * long), square(0.5 * long - wing)], 0.3 + i as f64);
            let mut map = Map::default();
            let ways: Vec<(i64, &str)> =
                rings.iter().map(|ring| (map.ring(&ring.iter().map(|p| metres.place(*p)).collect::<Vec<_>>(), &[]), "")).collect();
            let tags = [("type", "multipolygon"), ("building", "yes"), ("building:levels", "5"), ("roof:shape", name)];
            said.iter().for_each(|more| {
                map.relation(&ways, &[&tags[..], more].concat());
            });
            let built = read(&map);
            assert_eq!((built.counts.built, built.counts.plain, built.counts.roofs[0]), (said.len() as u32, 0, 0));
            for (tile, building) in all(&built) {
                let (shell, at) = (Shell::of(&building.solids[0], 0), in_tile(tile, around));
                shell.check_within(f64::INFINITY).unwrap();
                // In the middle of a wing it is as high as half of that is wide, whatever is meant
                // by one that is bent, and it is never higher.
                let top = shell.triangles.iter().flatten().map(|p| p[2]).max().unwrap() as f64 / 32.0;
                assert!((top - 17.5 - 0.5 * wing * high).abs() < 0.05, "{name} on {long} m: {top}");
                let squares = Squares::of(&rings);
                for _ in 0..200 {
                    let p = [rng.range(-0.7, 0.7) * long, rng.range(-0.7, 0.7) * long];
                    if !odd(&rings, p) || from_edges(&rings, p) < 0.1 {
                        continue;
                    }
                    let part = squares.far(p) / (0.5 * wing);
                    let expected = 17.5 + 0.5 * wing * high * if name == "gambrel" { bent(part, [0.3, 0.6]) } else { part };
                    let found = shell.height(at([p[0], p[1], 0.0])).unwrap() / 32.0;
                    assert!((found - expected).abs() < 0.1, "{name} on {long} m, at {p:?}: {found} and not {expected}");
                }
            }
        }
    }
    // A yard as large as a chimney does not take the ridge from a house, and none goes round one
    // whose walls go to and fro more often than anybody waits for: that is flat, and no higher than
    // one with a ridge.
    let ring = |n: u32, [from, to]: [f64; 2]| -> Vec<[f64; 2]> {
        let corner = |k: u32| {
            let ((sin, cos), far) = ((std::f64::consts::TAU * f64::from(k) / f64::from(n)).sin_cos(), if k % 2 == 0 { to } else { from });
            [far * cos, far * sin]
        };
        (0..n).map(corner).collect()
    };
    let house = vec![vec![[-8.0, -5.0], [8.0, -5.0], [8.0, 5.0], [-8.0, 5.0]], ring(4, [0.7; 2])];
    let mut map = Map::default();
    for rings in [house, vec![ring(700, [59.5, 60.0]), ring(600, [48.0, 48.5])]] {
        let ways: Vec<(i64, &str)> =
            rings.iter().map(|ring| (map.ring(&ring.iter().map(|p| metres.place(*p)).collect::<Vec<_>>(), &[]), "")).collect();
        map.relation(&ways, &[("type", "multipolygon"), ("building", "yes"), ("building:levels", "5"), ("roof:shape", "gabled")]);
    }
    let built = read(&map);
    assert_eq!((built.counts.roofs[Kind::Gabled as usize], built.counts.plain), (1, 1));
    let [house, round] = [0, 1].map(|i| &all(&built)[i].1.solids[0]);
    assert_eq!(house.roof.faces.len(), 2, "one to each side");
    let high = (f64::from(round.top) / 32.0 - 17.5) / (6.0 * tan30);
    assert!((0.5..1.0).contains(&high), "{high} times as high as half of what is between the walls says");
}

#[test]
fn e2e_sloped_roofs_on_any_outline_are_the_lowest_of_slabs() {
    let mut rng = Rng(54);
    let mut open = 0;
    let mut house = |i: usize| {
        loop {
            let corners = [3, 4, 5, 7, 10, 15][i / 3 % 6];
            let size = rng.range(6.0, 20.0);
            let mut rings = vec![round(&mut rng, corners, [0.5, 0.8][i / 18 % 2] * size, size)];
            if i % 4 == 0 && corners > 4 {
                rings.push(round(&mut rng, 3 + i as u32 % 5, 0.1 * size, 0.25 * size));
            }
            // (Where it is not decided which of two comes first, rounding may decide it.)
            if Slabs::of(&rings, 0.15).is_some() {
                return (SHAPES[i % 3], rings);
            }
            open += 1;
        }
    };
    let houses: Vec<(Shape, Rings)> = (0..1800).map(&mut house).collect();
    let (map, houses) = mapped(&mut Rng(55), houses);
    let built = read(&map);
    let mut roofs = [0; Kind::ALL.len()];
    SHAPES[..3].iter().for_each(|shape| roofs[shape.kind as usize] = 600);
    assert_eq!((built.counts.roofs, built.counts.plain, built.counts.nonsense), (roofs, 0, 0));
    let mut every = Off::default();
    for ((tile, building), house) in all(&built).into_iter().zip(&houses) {
        let shell = Shell::of(&building.solids[0], 0);
        shell.check_within(f64::INFINITY).unwrap_or_else(|why| panic!("{why}: {house:?}"));
        let slabs = Slabs::of(&house.rings, 0.15).unwrap();
        let deepest = deepest(&house.rings, |p| slabs.far(p));
        let off = compared(house, tile, &shell, &within(house, &mut rng, 60), |p| house.high(slabs.far(p), deepest));
        assert!(off.worst() < 1.5, "{}: {house:?}", off.worst());
        every.add(off);
    }
    let (high, looks) = (Off::parts(&mut every.high), Off::parts(&mut every.looks));
    println!("{} places, {high:.2?} of what may be, {} slopes, {looks:.2?} degrees, {open} open", every.high.len(), every.looks.len());
    assert!(high[2] < 0.5 && looks[2] < 2.0 && looks[3] < 3.0);
    assert!(every.high.len() > 45_000 && every.looks.len() > 35_000 && every.strips < 4 && open < 100);
}

/// An outline that is hard on a roof, in metres. There are twelve kinds of them.
fn nasty(rng: &mut Rng, i: usize) -> Rings {
    let size = rng.range(5.0, 25.0);
    let block = |x: f64, y: f64, w: f64, h: f64| vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    match i % 12 {
        // Walls with corners that are only nearly on them.
        0 => {
            let ring = winged(rng, 1 + (i / 12 % 4) as u32, |rng| rng.range(3.0, 12.0));
            let mut with = Vec::new();
            for (k, a) in ring.iter().enumerate() {
                let b = ring[(k + 1) % ring.len()];
                with.push(*a);
                for part in 1..4 {
                    with.push([0, 1].map(|axis| a[axis] + 0.25 * f64::from(part) * (b[axis] - a[axis]) + rng.range(-0.06, 0.06)));
                }
            }
            vec![with]
        }
        // Corners that are cut off a little.
        1 => {
            let ring = winged(rng, 1 + (i / 12 % 4) as u32, |rng| rng.range(3.0, 12.0));
            let cut = rng.range(0.04, 1.0);
            let near = |a: [f64; 2], b: [f64; 2]| {
                let long = (b[0] - a[0]).hypot(b[1] - a[1]);
                [0, 1].map(|axis| a[axis] + (b[axis] - a[axis]) * (cut / long).min(0.4))
            };
            let n = ring.len();
            vec![(0..n).flat_map(|k| [near(ring[k], ring[(k + n - 1) % n]), near(ring[k], ring[(k + 1) % n])]).collect()]
        }
        // A comb: everything happens in all of its teeth at the same time.
        2 => {
            let (n, wide, deep) = (2 + i / 12 % 9, rng.range(0.3, 4.0), rng.range(1.0, 9.0));
            let gap = if i % 24 < 12 { wide } else { rng.range(0.2, 3.0) };
            let tooth = |k: usize| {
                let x = k as f64 * (wide + gap);
                [[x, 0.0], [x, -deep], [x + wide, -deep], [x + wide, 0.0]]
            };
            let east = n as f64 * (wide + gap) - gap;
            vec![(0..n).flat_map(tooth).chain([[east, wide], [0.0, wide]]).collect()]
        }
        // Slits, some of them narrower than what rounding leaves.
        3 => {
            let (slit, deep) = (rng.range(0.02, 0.3), rng.range(0.2, 0.9) * size);
            let mut ring = vec![[0.0, 0.0], [size, 0.0], [size, size]];
            for k in 0..1 + i / 12 % 3 {
                let x = size * (0.8 - 0.25 * k as f64);
                ring.extend([[x + slit, size], [x + rng.range(0.0, slit), size - deep], [x, size]]);
            }
            ring.push([0.0, size]);
            vec![ring]
        }
        // A way that winds inwards, always as wide.
        4 => {
            let (wide, turns) = (rng.range(0.5, 3.0), 3 + i / 12 % 8);
            let (mut left, mut right, mut at, mut way) = (vec![[0.0, wide]], vec![[0.0, 0.0]], [0.0, 0.0], [1.0, 0.0]);
            for k in 0..turns {
                let long = (turns - k + 2) as f64 * 1.5 * wide;
                at = [at[0] + way[0] * long, at[1] + way[1] * long];
                let is_last = k + 1 == turns;
                let back = if is_last { 0.0 } else { wide };
                right.push(at);
                left.push([0, 1].map(|axis| at[axis] - way[axis] * back + [-way[1], way[0]][axis] * wide));
                way = [-way[1], way[0]];
            }
            left.reverse();
            vec![right.into_iter().chain(left).collect()]
        }
        // Splinters.
        5 => vec![vec![[0.0, 0.0], [size, rng.range(-0.3, 0.3)], [size * rng.range(0.1, 1.2), rng.range(0.3, 2.0)]]],
        // Towers that are hardly there.
        6 => vec![round(rng, 6 + i as u32 / 12 % 30, 0.2, [0.3, 0.6, 1.5][i / 12 % 3])],
        // Rings that cross themselves.
        7 => vec![(0..5 + i / 12 % 9).map(|_| [rng.range(-1.0, 1.0) * size, rng.range(-1.0, 1.0) * size]).collect()],
        // As round as can be, with a yard that is as well: everything is a ridge.
        8 => {
            let circle = |far: f64, n: u32| {
                (0..n)
                    .map(|k| (std::f64::consts::TAU * f64::from(k) / f64::from(n)).sin_cos())
                    .map(|(sin, cos)| [far * cos, far * sin])
                    .collect()
            };
            vec![circle(size, 40), circle(rng.range(0.2, 0.9) * size, 24)]
        }
        // Blocks side by side on a grid, with yards that touch the outside.
        9 => {
            let n = 3 + i / 12 % 4;
            let all = (0..n * n).map(|k| [k % n, k / n].map(|at| at as f64 * 3.0));
            all.filter(|_| rng.unit() < 0.7).map(|[x, y]| block(x, y, 3.0, 3.0)).collect()
        }
        // Two blocks that are as deep, but for some millimetres.
        10 => {
            let off = rng.range(-0.05, 0.05);
            vec![vec![
                [0.0, 0.0],
                [size, off],
                [size, 5.0],
                [2.0 * size, 5.0],
                [2.0 * size, 10.0 + off],
                [size, 10.0],
                [size, 15.0],
                [0.0, 15.0],
            ]]
        }
        // Anything.
        _ => vec![round(rng, 3 + i as u32 / 12 % 40, 0.1 * size, size)],
    }
}

#[test]
fn e2e_any_outline_gets_a_sloped_roof_that_is_closed() {
    let mut rng = Rng(56);
    // (And all of them once more with nothing on them, to see where their corners are.)
    let (mut map, mut plain, places) = (Map::default(), Map::default(), places());
    let names = SHAPES.map(|shape| shape.name).into_iter().chain(["saltbox", "double_saltbox", "pyramidal"]);
    let names: Vec<&str> = names.collect();
    const ALL: usize = 12 * 11 * 30;
    // Every shape on every kind of outline.
    let name = |i: usize| names[(5 * (i % 12) + i / 12) % names.len()];
    for i in 0..ALL {
        let metres = Metres::around(places[i % places.len()]);
        let rings = turned(nasty(&mut rng, i), rng.range(0.0, 6.3));
        let tags = [("type", "multipolygon"), ("building", "yes"), ("height", "9"), ("roof:height", "4"), ("roof:shape", name(i))];
        for (map, tags) in [(&mut map, &tags[..]), (&mut plain, &tags[..4])] {
            let ways: Vec<(i64, &str)> =
                rings.iter().map(|ring| (map.ring(&ring.iter().map(|p| metres.place(*p)).collect::<Vec<_>>(), &[]), "")).collect();
            map.relation(&ways, tags);
        }
    }
    let (built, plain) = (read(&map), read(&plain));
    let corners = |solid: &Solid| solid.corners.clone();
    let mapped: HashSet<(Id, [i16; 2])> = all(&plain)
        .into_iter()
        .flat_map(|(_, building)| building.solids.iter().flat_map(corners).map(|corner| (building.id, corner)))
        .collect();
    let mut flat = 0;
    for (_, building) in all(&built) {
        let Id::Relation(id) = building.id else { panic!("{building:?}") };
        let has_gables = !["hipped", "mansard", "quadruple_saltbox", "pyramidal"].contains(&name(id as usize - 1));
        for solid in &building.solids {
            let shell = Shell::of(solid, 0);
            shell.check_within(f64::INFINITY).unwrap_or_else(|why| panic!("{why}: {solid:?}"));
            // Without gables the roof begins at all corners of the outline. (Where it comes down to
            // the middle of a wall it can end some centimetres above that.)
            let mut feet = solid.corners.iter().zip(&solid.roof.rises).filter(|(corner, _)| mapped.contains(&(building.id, **corner)));
            assert!(has_gables || feet.all(|(_, rise)| *rise == 0), "{solid:?}");
            // Every place of the outline is below one place of the roof.
            let [up, down] = [1, -1].map(|side| shell.areas().map(|n| (side * n[2]).max(0)).sum::<i64>());
            assert_eq!(up, down, "{solid:?}");
            // It goes up from its walls to where it is said to end.
            let highest = shell.triangles.iter().flatten().map(|p| p[2]).max().unwrap();
            assert!((highest - 288).abs() <= 1, "{highest}: {solid:?}");
            // Only a splinter that is too narrow for the folds of its roof has none. (That may need
            // 27 steps. Around a triangle there are three rectangles that are as small, and one of
            // them may be wider than another one by a sixth.)
            if solid.roof == Roof::default() {
                let ring: Vec<[f64; 2]> = solid.corners.iter().map(|p| p.map(|at| f64::from(at) / 32.0)).collect();
                let [from, to] = reach(&ring, rectangle(&ring)[1]);
                assert!(to - from < 1.0, "{} m: {solid:?}", to - from);
                flat += 1;
            }
        }
    }
    println!("{} pieces, {flat} of them flat", built.counts.roofs.iter().sum::<u32>() + flat);
    assert_eq!((built.counts.plain, built.counts.strange, built.counts.nonsense), (flat, 0, 0));
    assert!(flat < 120 && built.counts.roofs[..].iter().filter(|n| **n > 300).count() == names.len());
}

#[test]
fn e2e_corners_that_hardly_turn_leave_a_roof_as_it_is() {
    let mut rng = Rng(57);
    let mut house = |i: usize| {
        let clean = winged(&mut rng, 1 + (i % 5) as u32, |rng| rng.range(4.0, 12.0).round());
        // Up to three more on each wall, and up to 2 cm beside it.
        let mut with = Vec::new();
        for (k, a) in clean.iter().enumerate() {
            let b = clean[(k + 1) % clean.len()];
            with.push(*a);
            let more = rng.range(0.0, 4.0) as u32;
            with.extend((1..=more).map(|part| {
                let part = f64::from(part) / f64::from(more + 1);
                [0, 1].map(|axis| a[axis] + part * (b[axis] - a[axis]) + rng.range(-0.02, 0.02))
            }));
        }
        let angle = rng.range(0.0, 6.3);
        (turned(vec![clean, with], angle), SHAPES[0])
    };
    let both: Vec<(Rings, Shape)> = (0..600).map(&mut house).collect();
    let (map, houses) = mapped(&mut Rng(58), both.iter().map(|(rings, shape)| (*shape, vec![rings[1].clone()])));
    let built = read(&map);
    let (mut every, mut corners, mut faces, mut walls) = (Off::default(), 0, 0, 0);
    for (((tile, building), house), (rings, _)) in all(&built).into_iter().zip(&houses).zip(&both) {
        let (solid, clean) = (&building.solids[0], &rings[..1]);
        let shell = Shell::of(solid, 0);
        shell.check_within(f64::INFINITY).unwrap_or_else(|why| panic!("{why}: {house:?}"));
        let squares = Squares::of(clean);
        let deepest = deepest(clean, |p| squares.far(p));
        let off = compared(house, tile, &shell, &within(house, &mut rng, 60), |p| house.high(squares.far(p), deepest));
        assert!(off.worst() < 1.5, "{}: {house:?}", off.worst());
        every.add(off);
        // All of them are still there, but there is one face above a wall, whatever is in it.
        (corners, faces, walls) = (corners + solid.corners.len(), faces + solid.roof.faces.len(), walls + clean[0].len());
    }
    let (high, looks) = (Off::parts(&mut every.high), Off::parts(&mut every.looks));
    println!("{} places, {high:.2?} of what may be, {looks:.2?} degrees, {corners} corners, {faces} faces", every.high.len());
    assert!(high[2] < 0.75 && looks[3] < 3.0 && every.strips < 4 && every.high.len() > 12_000);
    assert!(corners > 2 * walls && faces == walls, "{corners} corners, {faces} faces, {walls} walls");
}

#[test]
fn e2e_ridges_end_as_their_tags_say() {
    // Two wings: 16 m to the east and 6 m wide, 14 m to the north and 8 m wide. All slopes are 1.
    let house = [[0.0, 0.0], [16.0, 0.0], [16.0, 6.0], [8.0, 6.0], [8.0, 14.0], [0.0, 14.0]];
    // How high it is on the ridges: 1 m from the end in the east and from that in the north, and at
    // both walls themselves.
    let (shape, direction) = ("roof:shape", "roof:direction");
    for (tags, kind, expected) in [
        (&[(shape, "hipped")][..], Kind::Hipped, [1.0, 1.0, 0.0, 0.0]),
        // (It says nothing if all ends are the same.)
        (&[(shape, "hipped"), (direction, "E")], Kind::Hipped, [1.0, 1.0, 0.0, 0.0]),
        (&[(shape, "gabled")], Kind::Gabled, [3.0, 4.0, 3.0, 4.0]),
        (&[(shape, "half-hipped")], Kind::HalfHipped, [2.5, 3.0, 1.5, 2.0]),
        (&[(shape, "side_hipped"), (direction, "E")], Kind::SideHipped, [1.0, 4.0, 0.0, 4.0]),
        (&[(shape, "side_hipped"), (direction, "20")], Kind::SideHipped, [3.0, 1.0, 3.0, 0.0]),
        (&[(shape, "side_half-hipped"), (direction, "E")], Kind::SideHalfHipped, [2.5, 4.0, 1.5, 4.0]),
        (&[(shape, "side_half-hipped"), (direction, "N")], Kind::SideHalfHipped, [3.0, 3.0, 3.0, 2.0]),
        // Twice as steep up to 1.2 m from the walls, and from 2.4 m to 4 m in the other 2.8 m.
        (&[(shape, "mansard")], Kind::Mansard, [2.0, 2.0, 0.0, 0.0]),
        (&[(shape, "gambrel")], Kind::Gambrel, [2.4 + 1.8 / 2.8 * 1.6, 4.0, 2.4 + 1.8 / 2.8 * 1.6, 4.0]),
        // Twice as steep, and flat from 2 m on.
        (&[(shape, "quadruple_saltbox")], Kind::QuadrupleSaltbox, [2.0, 2.0, 0.0, 0.0]),
    ] {
        let (_, height, counts) = only(&house, &[&[("height", "10"), ("roof:height", "4")], tags].concat());
        let mut roofs = [0; Kind::ALL.len()];
        roofs[kind as usize] = 1;
        assert_eq!((counts.roofs, counts.plain), (roofs, 0), "{tags:?}");
        let found = [[15.0, 3.0], [4.0, 13.0], [15.99, 3.0], [4.0, 13.99]].map(|p| height(p) - 6.0);
        let off = found.iter().zip(expected).map(|(a, b): (&f64, f64)| (a - b).abs()).fold(0.0, f64::max);
        assert!(off < 0.1, "{tags:?}: {found:.2?} and not {expected:.2?}");
        // Where the wings meet nothing of this counts.
        let bent = bent(1.0, [0.3, 0.6]);
        assert!((height([4.0, 6.5]) - 6.0 - 4.0 * bent).abs() < 0.1, "{tags:?}");
    }

    // With a bay of a metre beside its end in the west, which is 11 m wide: both walls at that
    // corner could be the end of a ridge, and the wider one is. The other wing is 8 m wide.
    let house = [[0.0, 0.0], [12.0, 0.0], [12.0, -12.0], [20.0, -12.0], [20.0, 10.0], [4.0, 10.0], [4.0, 11.0], [0.0, 11.0]];
    let (_, height, _) = only(&house, &[("height", "10"), ("roof:height", "5"), ("roof:shape", "gabled")]);
    let found = [[0.5, 5.0], [2.0, 10.5], [16.0, -11.5], [19.5, 5.0]].map(|p| height(p) - 5.0);
    assert!(found.iter().zip([5.0, 0.5, 4.0, 0.5]).all(|(a, b): (&f64, f64)| (a - b).abs() < 0.1), "{found:?}");

    // A front of 6 m in the west, from which both walls go away at some angle. The ridge comes to
    // it as high as it is far from them there. If they turn away by less than 45 degrees, it is the
    // front of something round, and has no gable.
    for angle in [40.0f64, 50.0, 70.0] {
        let (sin, cos) = angle.to_radians().sin_cos();
        let [x, y] = [16.0 * sin, 3.0 + 16.0 * cos];
        let house = [[0.0, 3.0], [0.0, -3.0], [x, -y], [34.0, -y], [34.0, y], [x, y]];
        for (shape, part) in [("side_hipped", 1.0), ("half-hipped", 0.5)] {
            let tags = [("building:levels", "2"), ("roof:shape", shape), ("roof:angle", "45"), ("roof:direction", "E")];
            let (_, height, _) = only(&house, &tags);
            let (found, expected) = (height([0.04, 0.0]) - 7.0, if angle < 45.0 { 0.0 } else { part * 3.0 * sin });
            assert!((found - expected).abs() < 0.1, "{shape}, {angle} degrees: {found} m and not {expected}");
        }
    }

    // The wall of a gable may have a corner in its middle, and stays one.
    let house = [[0.0, 0.0], [16.0, 0.0], [16.0, 2.0], [16.01, 3.0], [16.0, 6.0], [8.0, 6.0], [8.0, 14.0], [5.0, 14.0], [0.0, 14.0]];
    let (building, height, _) = only(&house, &[("height", "10"), ("roof:height", "4"), ("roof:shape", "gabled")]);
    assert!((height([15.9, 3.0]) - 9.0).abs() < 0.1 && (height([4.0, 13.9]) - 10.0).abs() < 0.1);
    assert_eq!(building.solids[0].roof.faces.len(), 4, "two on each wing: {building:?}");
    // (Of these corners none comes as far as the roof: two are on their walls, and one is 1 cm beside
    // it. That is 0.32 steps, so it is rounded onto the wall and left out. So nobody noticed when such a
    // corner was as low as the walls beside the gable.) Now three that are 4.5 cm beside theirs, which is
    // 1.44 steps, and 1 or 2 when they are rounded. They stay: two on one gable, and one on the other.
    let house = [[0.0, 0.0], [16.0, 0.0], [16.045, 1.5], [16.045, 4.0], [16.0, 6.0], [8.0, 6.0], [8.0, 14.0], [5.0, 14.045], [0.0, 14.0]];
    let (building, height, _) = only(&house, &[("height", "10"), ("roof:height", "4"), ("roof:shape", "gabled")]);
    let solid = &building.solids[0];
    assert_eq!((solid.corners.len(), solid.roof.faces.len()), (6 + 3 + 2, 4), "with two ridges that end at walls: {building:?}");
    let found = [[15.95, 1.5], [15.95, 3.0], [15.95, 4.0], [4.0, 13.95], [5.0, 13.95]].map(height);
    assert!(found.iter().zip([7.5, 9.0, 8.0, 10.0, 9.0]).all(|(a, b): (&f64, f64)| (a - b).abs() < 0.1), "{found:?}");
}

#[test]
fn e2e_sloped_roofs_are_as_high_as_their_shape_or_angle_says() {
    let house = [[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [0.0, 10.0]];
    // 12 m wide at one end and 6 m at the other one, 20 m from there.
    let narrower = [[0.0, 0.0], [20.0, 3.0], [20.0, 9.0], [0.0, 12.0]];
    let long = 1.0225f64.sqrt();
    // The ridge of a gabled one is highest at the wide end: 6 m from both corners there, and a bit
    // less from the walls. That of a hipped one begins where it is as far from the third wall too.
    let (gabled, hipped) = (6.0 / long, 6.0 / (long + 0.15));
    let usual = 30f64.to_radians().tan();
    for (shape, outline, angle, rise) in [
        ("hipped", &house, None, 5.0 * usual),
        ("half-hipped", &house, None, 5.0 * usual),
        ("side_hipped", &house, None, 5.0 * usual),
        ("side_half-hipped", &house, None, 5.0 * usual),
        // As steep as 45 degrees, if it was straight.
        ("mansard", &house, None, 5.0),
        ("gambrel", &house, None, 5.0),
        // It goes up only half of the way, and these over 7 m and over 2.5 m.
        ("quadruple_saltbox", &house, None, 2.5 * usual),
        ("saltbox", &house, None, 7.0 * usual),
        ("double_saltbox", &house, None, 2.5 * usual),
        ("hipped", &house, Some("45"), 5.0),
        ("mansard", &house, Some("40"), 5.0 * 40f64.to_radians().tan()),
        ("gambrel", &house, Some("40"), 5.0 * 40f64.to_radians().tan()),
        ("quadruple_saltbox", &house, Some("45"), 2.5),
        ("saltbox", &house, Some("45"), 7.0),
        ("double_saltbox", &house, Some("45"), 2.5),
        ("hipped", &narrower, Some("45"), hipped),
        ("gabled", &narrower, Some("45"), gabled),
        ("gabled", &narrower, None, gabled * usual),
        ("gambrel", &narrower, None, gabled),
        ("side_hipped", &narrower, Some("45"), gabled),
    ] {
        // (Its front is the narrow end. On two levels, as it was here first, 5 m of roof are more than a
        // guess may be: no more than 0.4 of the whole. That limit came with a review, and has tests of
        // its own.)
        let tags = [("building:levels", "3"), ("roof:shape", shape)];
        let angle = angle.map(|angle| ("roof:angle", angle));
        let front = shape.starts_with("side").then_some(("roof:direction", "E"));
        let tags: Vec<(&str, &str)> = tags.into_iter().chain(angle).chain(front).collect();
        let (building, _, counts) = only(outline, &tags);
        let solid = &building.solids[0];
        let top = solid.roof.rises.iter().chain(solid.roof.nodes.iter().map(|node| &node[2])).max().unwrap();
        let found = [solid.top, *top].map(|z| f64::from(z) / 32.0);
        assert!((found[0] - 10.5).abs() < 0.02 && (found[1] - rise).abs() < 0.05, "{tags:?}: {found:?} and not {rise}");
        assert_eq!((counts.plain, counts.nonsense), (0, 0));
    }
}

#[test]
fn e2e_what_no_skeleton_is_found_for_gets_the_next_best_roof() {
    // A star with so many points.
    let star = |n: u32, deep: f64| -> Vec<[f64; 2]> {
        let corner = |k: u32| {
            let (sin, cos) = (std::f64::consts::TAU * f64::from(k) / f64::from(2 * n)).sin_cos();
            let far = if k % 2 == 0 { 20.0 } else { 20.0 - deep };
            [far * cos, far * sin]
        };
        (0..2 * n).map(corner).collect()
    };
    // More corners than anybody waits for.
    let many = star(550, 0.5);
    // Six sides, so that every wall has two beside it that might be the sides of a house.
    let cell = star(3, 0.0);
    let teeth = (0..300).flat_map(|i| [[0.0, 0.0], [0.0, 5.0], [0.2, 5.0], [0.2, 0.0]].map(|[x, y]| [x + 0.4 * f64::from(i), y]));
    let comb: Vec<[f64; 2]> = teeth.chain([[119.8, 9.0], [0.0, 9.0]]).skip(1).collect();
    let around_a_yard = [[0.0, 0.0], [20.0, 0.0], [20.0, 15.0], [15.0, 15.0], [15.0, 5.0], [5.0, 5.0], [5.0, 15.0], [0.0, 15.0]];
    let tower = star(4, 0.0);
    for (shape, outline, kind) in [
        ("hipped", &many[..], Kind::Pyramidal),
        ("mansard", &many, Kind::Pyramidal),
        ("side_hipped", &many, Kind::Pyramidal),
        ("gabled", &many, Kind::Gabled),
        ("hipped", &comb, Kind::Flat),
        ("quadruple_saltbox", &comb, Kind::Flat),
        // No place sees all of it, so there is no pyramid on it.
        ("pyramidal", &around_a_yard, Kind::Hipped),
        ("dome", &around_a_yard, Kind::Flat),
        // A tower has no ridge that could end. So one goes from wall to wall.
        ("gabled", &tower, Kind::Gabled),
        ("gambrel", &tower, Kind::Gambrel),
        ("gabled", &cell, Kind::Gabled),
        ("gambrel", &cell, Kind::Gambrel),
        // Such a roof has a hip on every side.
        ("half-hipped", &tower, Kind::HalfHipped),
        ("half-hipped", &cell, Kind::HalfHipped),
    ] {
        let (building, height, counts) = only(outline, &[("height", "9"), ("roof:height", "3"), ("roof:shape", shape)]);
        let mut roofs = [0; Kind::ALL.len()];
        roofs[kind as usize] = u32::from(kind != Kind::Flat);
        assert_eq!((counts.roofs, counts.plain), (roofs, u32::from(kind == Kind::Flat)), "{shape} on {} corners", outline.len());
        let solid = &building.solids[0];
        let top = solid.roof.rises.iter().chain(solid.roof.nodes.iter().map(|node| &node[2])).max().unwrap_or(&0);
        assert_eq!(solid.top + top, 288, "{shape}");
        if outline.len() <= 8 && kind == Kind::Gabled && shape == "gabled" {
            assert_eq!(solid.roof.faces.len(), 2);
            assert!((height([0.0, 0.0]) - 9.0).abs() < 0.1);
        }
        if shape == "half-hipped" {
            assert!(solid.roof.faces.len() == outline.len() && solid.roof.rises.iter().all(|rise| *rise == 0), "{solid:?}");
        }
    }
}
