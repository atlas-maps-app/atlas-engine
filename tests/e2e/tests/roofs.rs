//! Roofs from what the tags of OpenStreetMap say to the triangles that a GPU gets, compared with
//! formulas that know nothing of triangles (`e2e::roofs`).
#![forbid(unsafe_code)]

use atlas_assembler::buildings::{Buildings, Id, Kind, Solid};
use atlas_buildings::{CORNERS, WORK, steps};
use atlas_geo::Place;
use e2e::Rng;
use e2e::buildings::{Metres, Shell, all, from_edges, in_tile, only, places, places_off_the_poles, read, round};
use e2e::osm::{Map, Tags};
use e2e::roofs::{Form, Model, centroid, filled, reach, rectangle};
use std::collections::HashMap;

/// A rectangle turned by an angle. It may have bites out of its sides that do not meet, and some of
/// its corners may be cut off a little.
fn bitten(rng: &mut Rng, [long, short]: [f64; 2], angle: f64, whole: bool) -> Vec<[f64; 2]> {
    let corners = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]].map(|[x, y]| [x * long, y * short]);
    let along = |a: [f64; 2], b: [f64; 2], far: f64| {
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        [0, 1].map(|k| a[k] + (b[k] - a[k]) * far / length)
    };
    let mut ring = Vec::new();
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        if rng.unit() < 0.7 {
            ring.push(a);
        } else {
            let [before, after] = [rng.range(0.02, 0.15), rng.range(0.02, 0.15)].map(|part| part * short);
            ring.extend([along(a, corners[(i + 3) % 4], before), along(a, b, after)]);
        }
        if !whole && rng.unit() < 0.6 {
            let length = (b[0] - a[0]).hypot(b[1] - a[1]);
            let to = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
            let half = 0.5 * length - 0.42 * short;
            let (from, end) = (0.5 * length - rng.range(0.2, 1.0) * half, 0.5 * length + rng.range(0.2, 1.0) * half);
            let deep = rng.range(0.1, 0.4) * short;
            for (along, inwards) in [(from, 0.0), (from, deep), (end, deep), (end, 0.0)] {
                ring.push([a[0] + along * to[0] - inwards * to[1], a[1] + along * to[1] + inwards * to[0]]);
            }
        }
    }
    let (sin, cos) = angle.sin_cos();
    ring.into_iter().map(|[x, y]| [cos * x - sin * y, sin * x + cos * y]).collect()
}

const SHAPES: [(&str, Form); 6] = [
    ("skillion", Form::Skillion),
    ("gabled", Form::Gabled),
    ("round", Form::Round),
    ("pyramidal", Form::Pyramidal),
    ("dome", Form::Dome),
    ("onion", Form::Onion),
];

/// Those that are bent on the way from wall to wall.
const BENT: [(&str, Form); 3] = [("gambrel", Form::Gambrel), ("saltbox", Form::Saltbox), ("double_saltbox", Form::DoubleSaltbox)];

/// A map of buildings with roofs of some shapes all over the Earth, and what each of them is.
fn mapped(rng: &mut Rng, n: usize, shapes: &[(&str, Form)], places: &[Place]) -> (Map, Vec<(Place, Model)>) {
    let (mut map, mut mapped) = (Map::default(), Vec::new());
    for i in 0..n {
        let (shape, form) = shapes[i % shapes.len()];
        let around = places[i % places.len()];
        let metres = Metres::around(around);
        let (long, angle) = (rng.range(10.0, 45.0), rng.range(-1.5, 1.5));
        let mut tags = vec![("building", "yes".to_string()), ("roof:shape", shape.to_string())];
        let (rings, to) = if !matches!(form, Form::Pyramidal | Form::Dome | Form::Onion) {
            // Some have a yard instead of bites. (One ridge goes over a yard only if that is small.
            // Whatever somebody says about it, a block round a large one has a roof on each of its
            // wings, and `slopes.rs` asks for that. It was asked for one ridge here, until a
            // reviewer saw what it looks like.)
            let (short, yard) = (rng.range(0.4, 0.85) * long, i % 5 == 0);
            let is_small = matches!(form, Form::Gabled | Form::Gambrel);
            let mut rings = vec![bitten(rng, [long, short], angle, yard)];
            if yard {
                rings.push(round(rng, 5, 0.1 * short, if is_small { 0.2 } else { 0.4 } * short));
            }
            let [along, across] = rectangle(&rings[0]);
            // Nobody says which way it goes, or somebody says it by a number that is not far off.
            let is_same = !matches!(form, Form::Skillion | Form::Saltbox);
            let to = match i / 6 % 4 {
                // (Then it is anybody's guess which of its sides is the lower one.)
                0 if !is_same => [f64::NAN; 2],
                0 => {
                    // (A gabled one that is not nearly a rectangle has a ridge in each of its
                    // wings.)
                    if matches!(form, Form::Gabled | Form::Gambrel) && filled(&rings) < 0.9 {
                        tags.push(("roof:orientation", "along".into()));
                    }
                    across
                }
                1 if is_same => {
                    tags.push(("roof:orientation", "across".into()));
                    along
                }
                n => {
                    let to = [along, across, along.map(|x| -x), across.map(|x| -x)][i / 24 % 4];
                    let off = if n == 2 { rng.range(-9.0, 9.0) } else { 0.0 };
                    let degrees = (to[0].atan2(to[1]).to_degrees() + off).round();
                    tags.push(("roof:direction", if i % 2 == 0 { degrees } else { degrees.rem_euclid(360.0) }.to_string()));
                    to
                }
            };
            (rings, to)
        } else {
            // Few corners, or so many that it is a tower.
            let few = i % 4 < 2;
            let ring = round(rng, if few { 4 + i as u32 % 5 } else { 24 }, 0.4 * long, if few { 0.5 } else { 0.4 } * long);
            (vec![ring], [f64::NAN; 2])
        };
        let bottom = if i % 7 == 0 { 3.0 } else { 0.0 };
        let eaves = bottom + (rng.range(0.0, 8.0) * 10.0).round() / 10.0;
        let top = eaves + (rng.range(0.1, 0.4) * long * 10.0).round() / 10.0;
        tags.extend([("min_height", format!("{bottom}")), ("height", format!("{top}")), ("roof:height", format!("{}", top - eaves))]);
        let tags: Vec<(&str, &str)> = tags.iter().map(|(key, value)| (*key, &value[..])).collect();
        let ways: Vec<(i64, &str)> =
            rings.iter().map(|ring| (map.ring(&ring.iter().map(|p| metres.place(*p)).collect::<Vec<_>>(), &[]), "")).collect();
        map.relation(&ways, &[&tags[..], &[("type", "multipolygon")]].concat());
        let middle = centroid(&rings[0]);
        mapped.push((around, Model { rings, bottom, eaves, top, form, to, middle }));
    }
    (map, mapped)
}

#[test]
fn e2e_roofs_are_what_their_shape_says() {
    let mut rng = Rng(31);
    let (map, mapped) = mapped(&mut rng, 1200, &SHAPES, &places());
    let built = read(&map);
    let counts = built.counts;
    assert_eq!((counts.built, counts.plain, counts.strange, counts.nonsense), (1200, 0, 0, 0));
    let mut roofs = [0; Kind::ALL.len()];
    roofs[1..7].fill(200);
    assert_eq!(counts.roofs, roofs);
    let points = judged(&built, mapped, &mut rng);
    println!("{points:?}");
    assert!(points[0] > 40_000 && points[1] > 20_000, "{points:?}");
}

#[test]
fn e2e_roofs_that_are_bent_between_two_walls_are_what_their_shape_says() {
    let mut rng = Rng(35);
    let (map, mapped) = mapped(&mut rng, 900, &BENT, &places_off_the_poles());
    let built = read(&map);
    let mut roofs = [0; Kind::ALL.len()];
    [Kind::Gambrel, Kind::Saltbox, Kind::DoubleSaltbox].iter().for_each(|kind| roofs[*kind as usize] = 300);
    assert_eq!((built.counts.roofs, built.counts.plain, built.counts.nonsense), (roofs, 0, 0));
    let points = judged(&built, mapped, &mut rng);
    println!("{points:?}");
    assert!(points[0] > 60_000 && points[1] > 12_000, "{points:?}");
}

/// Compares buildings with what they should be, in 100 places around each and 20 on each roof.
/// Returns how many of them were outside, and how many inside.
fn judged(built: &Buildings, mapped: Vec<(Place, Model)>, rng: &mut Rng) -> [u32; 2] {
    let mut points = [0; 2];
    for ((tile, building), (around, mut model)) in all(built).into_iter().zip(mapped) {
        let (solid, steps, at) = (&building.solids[0], steps(tile.level), in_tile(tile, around));
        let shell = Shell::of(solid, 0);
        shell.check().unwrap_or_else(|why| panic!("{why}: {model:?}"));
        if model.to[0].is_nan() && matches!(model.form, Form::Skillion | Form::Saltbox) {
            // Which of two sides is the lower one is nobody's business.
            let [_, across] = rectangle(&model.rings[0]);
            let low = |p: [f64; 2]| shell.height(at([p[0], p[1], 0.0])).unwrap_or(f64::INFINITY);
            let ends = model.rings[0].clone().into_iter().map(|p| [0.98 * p[0], 0.98 * p[1]]);
            let least = ends.min_by(|a, b| low(*a).total_cmp(&low(*b))).unwrap();
            model.to = if least[0] * across[0] + least[1] * across[1] > 0.0 { across } else { across.map(|x| -x) };
        }
        let far = model.rings[0].iter().flatten().fold(0.0, |most: f64, x| most.max(1.2 * x.abs()));
        for _ in 0..100 {
            let p = [rng.range(-far, far), rng.range(-far, far), rng.range(model.bottom - 1.0, model.top + 1.0)];
            // Arcs are in straight pieces, up to 1/8 m from them.
            if let Some(is_in) = model.surely(p, 0.2) {
                assert_eq!(shell.holds(at(p)) > 0, is_in, "{p:?} in {model:?}: {solid:?}");
                points[usize::from(is_in)] += 1;
            }
        }
        if !matches!(model.form, Form::Round | Form::Dome | Form::Onion) {
            // These are flat, so their height is known much better: a corner is up to a step from
            // where it should be, and the ends of a ridge another one and a half.
            for _ in 0..20 {
                let p = [rng.range(-far, far), rng.range(-far, far)];
                if from_edges(&model.rings, p) < 0.1 || !model.holds([p[0], p[1], model.eaves]) {
                    continue;
                }
                let bent = if BENT.iter().any(|(_, form)| *form == model.form) { 2.0 } else { 1.0 };
                let steep = bent * (model.top - model.eaves) / from_edges(&model.rings[..1], model.middle).max(1.0);
                let (high, there) = (model.height(p), shell.height(at([p[0], p[1], 0.0])).unwrap() / steps);
                assert!((high - there).abs() < (1.0 + 3.0 * steep) / steps, "{there} m and not {high} at {p:?} of {model:?}");
            }
        }
    }
    points
}

#[test]
fn e2e_light_falls_on_a_curved_roof_as_on_what_it_stands_for() {
    let (map, mapped) = mapped(&mut Rng(32), 600, &SHAPES, &places());
    let built = read(&map);
    // (Of those that are not round, and of the others.)
    let (mut seen, mut worst) = ([0; 2], [0.0f64; 2]);
    for ((tile, building), (around, mut model)) in all(&built).into_iter().zip(mapped) {
        if !matches!(model.form, Form::Round | Form::Dome) {
            continue;
        }
        if model.form == Form::Round {
            // The arc goes on over the bites and beyond the ends: only how wide it is counts.
            let [x, y] = model.to;
            let far = |sign: f64| sign * model.rings[0].iter().map(|p| sign * (p[0] * x + p[1] * y)).fold(f64::NEG_INFINITY, f64::max);
            let corner = |across: f64, along: f64| [across * x - along * y, across * y + along * x];
            model.rings = vec![vec![corner(far(-1.0), -99.0), corner(far(1.0), -99.0), corner(far(1.0), 99.0), corner(far(-1.0), 99.0)]];
        }
        let (steps, at) = (steps(tile.level), in_tile(tile, around));
        let shell = Shell::of(&building.solids[0], 0);
        assert_eq!(shell.curved.len(), shell.triangles.len() - shell.normals.len());
        // The tile has the same up as the place, but its north may be another one.
        let ([ox, oy, _], [nx, ny, _]) = (at([0.0; 3]), at([0.0, 1.0, 0.0]));
        let (sin, cos) = (nx - ox).atan2(ny - oy).sin_cos();
        let home = |[x, y]: [f64; 2]| [x * cos - y * sin, x * sin + y * cos];
        let place = |p: [f64; 2]| home([p[0] - ox, p[1] - oy]).map(|x| x / steps);
        let (ring, [mx, my]) = (&model.rings[0], model.middle);
        // By how much the outline turns at its corner that is seen from the middle where `p` is.
        let turns = |[x, y]: [f64; 2]| {
            let along = |q: &[f64; 2]| ((q[0] - mx) * (x - mx) + (q[1] - my) * (y - my)) / (q[0] - mx).hypot(q[1] - my);
            let i = (0..ring.len()).max_by(|i, j| along(&ring[*i]).total_cmp(&along(&ring[*j]))).unwrap();
            let [a, b, c] = [i + ring.len() - 1, i, i + 1].map(|i| ring[i % ring.len()]);
            let turn = (c[1] - b[1]).atan2(c[0] - b[0]) - (b[1] - a[1]).atan2(b[0] - a[0]);
            turn.sin().atan2(turn.cos()).to_degrees()
        };
        // Where it is round, all that meets in a place looks the same way there.
        let mut ways: HashMap<[i64; 3], Vec<[f64; 3]>> = HashMap::new();
        for (p, looks) in shell.triangles[shell.normals.len()..].iter().flatten().zip(shell.curved.iter().flatten()) {
            let here = ways.entry(*p).or_default();
            if !here.contains(looks) {
                here.push(*looks);
            }
        }
        let bends = (0..ring.len()).filter(|i| turns(ring[*i]) > 40.0).count();
        if bends == 0 || model.form == Form::Round {
            assert!(ways.values().all(|here| here.len() == 1), "{model:?}");
        } else {
            // Two at each place on an edge of the dome, but for its top.
            let several = ways.values().filter(|here| here.len() == 2).count();
            assert_eq!((several % bends, several > 0), (0, true), "{bends} edges of {model:?}");
        }
        for (three, looks) in shell.triangles[shell.normals.len()..].iter().zip(&shell.curved) {
            let middle = place([0, 1].map(|k| three.iter().map(|p| p[k] as f64).sum::<f64>() / 3.0));
            for (p, looks) in three.iter().zip(looks) {
                let mut p = place([p[0] as f64, p[1] as f64]);
                // Where the outline turns by less than 40 degrees, a dome is as round as if it was
                // a circle there: it looks between the two walls. Otherwise it has an edge.
                let is_round = model.form == Form::Dome && turns(p) < 40.0;
                let most = 3.0 + if is_round { 0.5 * turns(p) } else { 0.0 };
                if model.form == Form::Dome {
                    // As far out, but in the middle of its own face, it looks the same way.
                    let part = model.out(p) / model.out(middle);
                    p = [mx + part * (middle[0] - mx), my + part * (middle[1] - my)];
                }
                let high = |dx: f64, dy: f64| model.height([p[0] + dx, p[1] + dy]);
                let slope = [high(1e-4, 0.0) - high(-1e-4, 0.0), high(0.0, 1e-4) - high(0.0, -1e-4)].map(|dz| dz / 2e-4);
                // (Where it begins it is so steep that this says nothing.)
                let part = (high(0.0, 0.0) - model.eaves) / (model.top - model.eaves);
                if part < 0.3 {
                    assert!(part > 0.12 || looks[2] < 0.6, "{looks:?} at {part} of the height of {model:?}");
                    continue;
                }
                let length = (1.0 + slope[0] * slope[0] + slope[1] * slope[1]).sqrt();
                let [x, y] = home([looks[0], looks[1]]);
                let off = ((looks[2] - x * slope[0] - y * slope[1]) / length).min(1.0).acos().to_degrees();
                seen[usize::from(is_round)] += 1;
                worst[usize::from(is_round)] = off.max(worst[usize::from(is_round)]);
                assert!(off < most, "{off:.1} degrees and not {most:.1} at {p:?}, {part}: {model:?}");
            }
        }
    }
    println!("{seen:?} seen, {worst:.1?} degrees off at most");
    assert!(seen[0] > 8_000 && seen[1] > 15_000 && worst[0] < 2.5, "{seen:?} {worst:?}");
}

#[test]
fn e2e_roofs_lie_as_their_tags_say() {
    // 20 m from east to west and 10 m from north to south.
    let house = [[-10.0, -5.0], [10.0, -5.0], [10.0, 5.0], [-10.0, 5.0]];
    let (shape, direction, orientation) = ("roof:shape", "roof:direction", "roof:orientation");
    let high = [("height", "10"), ("roof:height", "4")];
    // How high it is in the middle, and 1 m from the walls in the east, north, west and south.
    let (along, across) = ([10.0, 10.0, 6.8, 10.0, 6.8], [10.0, 6.4, 10.0, 6.4, 10.0]);
    for (tags, expected) in [
        (&[(shape, "gabled")][..], along),
        (&[(shape, "gabled"), (orientation, "along")], along),
        (&[(shape, "gabled"), (orientation, "across")], across),
        (&[(shape, "gabled"), (direction, "N")], along),
        (&[(shape, "gabled"), (direction, "S")], along),
        (&[(shape, "gabled"), (direction, "E")], across),
        (&[(shape, "gabled"), (direction, "w")], across),
        (&[(shape, "gabled"), (direction, "NNE")], along),
        (&[(shape, "gabled"), (direction, "ESE")], across),
        (&[(shape, "gabled"), (direction, "80")], across),
        (&[(shape, "gabled"), (direction, "-90°")], across),
        // The direction says more than the orientation.
        (&[(shape, "gabled"), (direction, "0"), (orientation, "across")], along),
        (&[(shape, "pitched")], along),
        // The water runs there.
        (&[(shape, "skillion"), (direction, "S")], [8.0, 8.0, 9.6, 8.0, 6.4]),
        (&[(shape, "skillion"), (direction, "N")], [8.0, 8.0, 6.4, 8.0, 9.6]),
        (&[(shape, "skillion"), (direction, "90")], [8.0, 6.2, 8.0, 9.8, 8.0]),
        (&[(shape, "lean_to"), (direction, "W")], [8.0, 9.8, 8.0, 6.2, 8.0]),
        // Whoever says something like it means the wall.
        (&[(shape, "skillion"), (direction, "188")], [8.0, 8.0, 9.6, 8.0, 6.4]),
        // But not if it is something else: from corner to corner it is 21.2 m that way, or 16.9.
        (&[(shape, "skillion"), (direction, "45")], [8.0, 6.8, 7.4667, 9.2, 8.5333]),
        (&[(shape, "skillion"), (direction, "SSW")], [8.0, 8.8157, 8.8751, 7.1843, 7.1249]),
        // A number is not as rough as letters: 15 degrees from the wall is not the wall.
        (&[(shape, "skillion"), (direction, "195")], [8.0, 8.6281, 9.0417, 7.3719, 6.9583]),
        (&[(shape, "round")], [10.0, 10.0, 8.4, 10.0, 8.4]),
        (&[(shape, "round"), (orientation, "across")], [10.0, 7.7436, 10.0, 7.7436, 10.0]),
        (&[(shape, "pyramidal")], [10.0, 6.4, 6.8, 6.4, 6.8]),
        (&[(shape, "dome")], [10.0, 7.7436, 8.4, 7.7436, 8.4]),
        (&[(shape, "flat")], [10.0; 5]),
        (&[], [10.0; 5]),
    ] {
        let (building, height, counts) = only(&house, &[&high[..], tags].concat());
        let found = [[0.0, 0.0], [9.0, 0.0], [0.0, 4.0], [-9.0, 0.0], [0.0, -4.0]].map(&height);
        let curved = !building.solids[0].roof.normals.is_empty();
        for (found, expected) in found.iter().zip(expected) {
            let off = found - expected;
            assert!(off.abs() < 0.06 || curved && (-0.3..0.06).contains(&off), "{tags:?}: {found} m high instead of {expected}");
        }
        assert_eq!((counts.nonsense, counts.strange, counts.plain), (0, 0, 0));
    }
    // Every name of a shape, with the one that it means.
    for (names, kind) in [
        (&["skillion", "lean_to", "monopitch", "shed", "sloped"][..], Kind::Skillion),
        (&["gabled", "gable", "pitched", "gabled_height_moved"], Kind::Gabled),
        (&["round"], Kind::Round),
        (&["pyramidal", "pyramid", "cone"], Kind::Pyramidal),
        (&["dome"], Kind::Dome),
        (&["onion"], Kind::Onion),
        (&["hipped", "hipped-and-gabled", "equal_hipped"], Kind::Hipped),
        (&["half-hipped"], Kind::HalfHipped),
        (&["side_hipped"], Kind::SideHipped),
        (&["side_half-hipped"], Kind::SideHalfHipped),
        (&["mansard"], Kind::Mansard),
        (&["gambrel"], Kind::Gambrel),
        (&["saltbox"], Kind::Saltbox),
        (&["double_saltbox"], Kind::DoubleSaltbox),
        (&["quadruple_saltbox"], Kind::QuadrupleSaltbox),
    ] {
        let mut roofs = [0; Kind::ALL.len()];
        roofs[kind as usize] = 1;
        for name in names {
            let (_, _, counts) = only(&house, &[&high[..], &[(shape, name)]].concat());
            assert_eq!((counts.roofs, counts.strange, counts.plain), (roofs, 0, 0), "{name}");
        }
    }
    // What nobody can mean is as if it had not been said. (At 90 degrees a roof would have no end.)
    let angle = "roof:angle";
    for (tag, nonsense) in
        [((direction, "up"), 1), ((direction, "400"), 1), ((angle, "95"), 1), ((angle, "steep"), 1), ((angle, "90"), 1), ((angle, "80"), 0)]
    {
        let (_, height, counts) = only(&house, &[&high[..], &[(shape, "gabled"), tag]].concat());
        assert!((height([0.0, 4.0]) - 6.8).abs() < 0.06 && counts.nonsense == nonsense, "{tag:?}");
    }
    let (_, height, counts) = only(&house, &[&high[..], &[(shape, "many"), (direction, "S")]].concat());
    assert_eq!(([[0.0, 0.0], [9.0, 4.0]].map(height), counts.strange, counts.roofs), ([10.0; 2], 1, [0; Kind::ALL.len()]));
}

#[test]
fn e2e_the_top_of_a_roof_is_in_the_middle_if_that_sees_all_of_it() {
    // A square with a corner missing. The middle of its area sees all of its walls: it is
    // (400 * 10 - 16 * 18) / 384 m from two of them. The middle of all places that do is at 8 m.
    let notched = [[0.0, 0.0], [20.0, 0.0], [20.0, 16.0], [16.0, 16.0], [16.0, 20.0], [0.0, 20.0]];
    // Two wings. The middle of their area is outside, and all that sees every wall is the square in
    // which they meet.
    let winged = [[0.0, 0.0], [20.0, 0.0], [20.0, 6.0], [6.0, 6.0], [6.0, 20.0], [0.0, 20.0]];
    for (outline, at) in [(&notched, 3712.0 / 384.0), (&winged, 3.0)] {
        for shape in ["pyramidal", "dome", "onion"] {
            let (_, height, counts) = only(outline, &[("height", "20"), ("roof:height", "10"), ("roof:shape", shape)]);
            assert_eq!(counts.plain, 0);
            assert!((height([at, at]) - 20.0).abs() < 0.2, "{shape} at {at}: {}", height([at, at]));
            if shape == "pyramidal" {
                // Halfway from there to a corner it is half as high.
                for [x, y] in outline {
                    let found = height([0.5 * (at + x), 0.5 * (at + y)]);
                    assert!((found - 15.0).abs() < 0.1, "{found} on the way from {at} to {x} {y}");
                }
            }
        }
    }
}

#[test]
fn e2e_roofs_begin_and_end_where_their_tags_say() {
    let house = [[-10.0, -5.0], [10.0, -5.0], [10.0, 5.0], [-10.0, 5.0]];
    let (height, levels, roof_height, roof_levels, angle) = ("height", "building:levels", "roof:height", "roof:levels", "roof:angle");
    // Half as wide as the house, by the tangent of 30 degrees.
    let usual = 5.0 * 30f64.to_radians().tan();
    let check = |shape: &str, kind: &str, tags: Tags, expected: [f64; 3]| {
        let (building, _, counts) = only(&house, &[&[("roof:shape", shape), ("building", kind)], tags].concat());
        let solid = &building.solids[0];
        let far = solid.roof.rises.iter().chain(solid.roof.nodes.iter().map(|node| &node[2])).max().unwrap();
        let found = [solid.bottom, solid.top, solid.top + far].map(|z| f64::from(z) / 32.0);
        assert!(found.iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.04), "{kind} {shape} {tags:?}: {found:?}, not {expected:?}");
        assert_eq!(counts.plain, 0);
    };
    for (shape, tags, [bottom, eaves, top]) in [
        // The height has the roof in it, the levels have not.
        ("gabled", &[(height, "12"), (roof_height, "3")][..], [0.0, 9.0, 12.0]),
        ("gabled", &[(height, "12 m"), (roof_height, "10'")], [0.0, 12.0 - 3.048, 12.0]),
        ("gabled", &[(levels, "2"), (roof_height, "3")], [0.0, 7.0, 10.0]),
        ("gabled", &[(levels, "2"), (roof_levels, "1")], [0.0, 7.0, 10.5]),
        // 60 m, and a third of the levels are in the roof (streets.gl's issue 111).
        ("gabled", &[(height, "60"), (levels, "4"), (roof_levels, "2")], [0.0, 40.0, 60.0]),
        ("gabled", &[(levels, "0"), (roof_levels, "2")], [0.0, 0.0, 7.0]),
        // Nobody says how high it is: as high as such roofs often are.
        ("gabled", &[(height, "12")], [0.0, 12.0 - usual, 12.0]),
        ("gabled", &[(levels, "2")], [0.0, 7.0, 7.0 + usual]),
        ("gabled", &[(levels, "2"), (roof_levels, "0")], [0.0, 7.0, 7.0 + usual]),
        ("pyramidal", &[(height, "12")], [0.0, 12.0 - usual, 12.0]),
        ("round", &[(height, "12")], [0.0, 12.0 - usual, 12.0]),
        ("skillion", &[(height, "12")], [0.0, 10.0, 12.0]),
        ("dome", &[(height, "12")], [0.0, 7.0, 12.0]),
        ("onion", &[(height, "12")], [0.0, 2.0, 12.0]),
        // Across the house it is twice as far to the ridge.
        ("gabled", &[(height, "20"), ("roof:orientation", "across")], [0.0, 20.0 - 2.0 * usual, 20.0]),
        ("round", &[(height, "20"), ("roof:orientation", "across")], [0.0, 20.0 - 2.0 * usual, 20.0]),
        // A shed does not look like a tent for that (issue 87).
        ("gabled", &[(height, "2.5"), (levels, "1")], [0.0, 1.5, 2.5]),
        // But a dome can be all there is.
        ("dome", &[(height, "4")], [0.0, 0.0, 4.0]),
        // By its angle.
        ("gabled", &[(height, "12"), (angle, "45")], [0.0, 7.0, 12.0]),
        ("gabled", &[(height, "12"), (angle, "45°"), (roof_levels, "1")], [0.0, 7.0, 12.0]),
        ("gabled", &[(height, "12"), (angle, "45"), (roof_height, "2")], [0.0, 10.0, 12.0]),
        ("skillion", &[(levels, "2"), (angle, "20")], [0.0, 7.0, 7.0 + 10.0 * 20f64.to_radians().tan()]),
        // There is no more roof than there is house.
        ("gabled", &[(height, "12"), (roof_height, "20")], [0.0, 0.0, 12.0]),
        ("gabled", &[(height, "12"), ("min_height", "9"), (roof_height, "20")], [9.0, 9.0, 12.0]),
        ("pyramidal", &[(height, "40"), ("min_height", "30"), (roof_height, "8")], [30.0, 32.0, 40.0]),
    ] {
        check(shape, "yes", tags, [bottom, eaves, top]);
        // What has no walls begins where its roof does.
        check(shape, "roof", tags, [if bottom > 0.0 { bottom } else { eaves }, eaves, top]);
    }
    // Nobody says how high anything is. Then it is as high as others of its kind: 1.6 levels, or one for
    // what stands on posts. (Everything had one level here, until a reviewer found out how far off that
    // is.) And no more than 0.4 of all of it is roof.
    check("gabled", "yes", &[], [0.0, 5.6, 5.6 + usual]);
    check("gabled", "roof", &[], [3.5, 3.5, 3.5 / 0.6]);
}

#[test]
fn e2e_a_part_has_the_roof_of_its_building_unless_it_says_more() {
    let metres = Metres::around(Place::from_degrees(-12.0, 130.0).unwrap());
    let (height, levels, shape, roof_height) = ("height", "building:levels", "roof:shape", "roof:height");
    let gabled = [(height, "10"), (shape, "gabled"), (roof_height, "3")];
    // What a building says, what its part says, from where to where the roof of the part goes, and
    // the shapes of what is left of the building and of the part.
    let said: [(Tags, Tags, [f64; 2], [Kind; 2]); 9] = [
        (&gabled, &[], [7.0, 10.0], [Kind::Gabled; 2]),
        (&gabled, &[("min_height", "2")], [7.0, 10.0], [Kind::Gabled; 2]),
        // It is as high as its building, but it has a roof of its own.
        (&gabled, &[(shape, "skillion"), (roof_height, "2")], [8.0, 10.0], [Kind::Gabled, Kind::Skillion]),
        (&gabled, &[(shape, "dome")], [5.0, 10.0], [Kind::Gabled, Kind::Dome]),
        (&gabled, &[(shape, "flat")], [10.0, 10.0], [Kind::Gabled, Kind::Flat]),
        // Whoever says how high it is would have said that there is a roof on it.
        (&gabled, &[(height, "15")], [15.0, 15.0], [Kind::Gabled, Kind::Flat]),
        (&gabled, &[(levels, "2")], [7.0, 7.0], [Kind::Gabled, Kind::Flat]),
        (&[(levels, "3"), (shape, "pyramidal"), ("roof:levels", "1")], &[], [10.5, 14.0], [Kind::Pyramidal; 2]),
        // (An onion as high as it is wide has 10 m. But this is a guess, and so it is 0.4 of the whole at
        // most. There was no such limit where only levels are known, until a reviewer saw 60 m of roof
        // on one level.)
        (&[(levels, "3")], &[(shape, "onion")], [10.5, 17.5], [Kind::Flat, Kind::Onion]),
    ];
    for (building, part, roof, kinds) in said {
        let mut map = Map::default();
        let place = |ring: [[f64; 2]; 4]| ring.map(|p| metres.place(p));
        map.ring(&place([[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [0.0, 30.0]]), &[&[("building", "yes")], building].concat());
        // The part is at a corner of the building: 12 m by 10 m.
        map.ring(&place([[0.0, 0.0], [12.0, 0.0], [12.0, 10.0], [0.0, 10.0]]), &[&[("building:part", "yes")], part].concat());
        let built = read(&map);
        let (_, building) = all(&built)[0];
        building.solids.iter().for_each(|solid| Shell::of(solid, 0).check().unwrap());
        // The part comes last.
        let solid = building.solids.last().unwrap();
        let far = solid.roof.rises.iter().chain(solid.roof.nodes.iter().map(|node| &node[2])).max().unwrap_or(&0);
        let found = [solid.top, solid.top + far].map(|z| f64::from(z) / 32.0);
        assert!(found.iter().zip(roof).all(|(a, b)| (a - b).abs() < 0.04), "{part:?}: {found:?}, not {roof:?}");
        let mut roofs = [0; Kind::ALL.len()];
        kinds.iter().filter(|kind| **kind != Kind::Flat).for_each(|kind| roofs[*kind as usize] += 1);
        assert_eq!((building.solids.len(), built.counts.roofs), (2, roofs), "{part:?}");
    }
}

#[test]
fn e2e_a_building_in_pieces_has_one_height() {
    // Two pieces, one of them twice as wide as the other. Nobody says how high the roof is.
    let metres = Metres::around(Place::from_degrees(47.0, 8.0).unwrap());
    let mut map = Map::default();
    let piece = |[x, w, h]: [f64; 3]| [[x, 0.0], [x + w, 0.0], [x + w, h], [x, h]].map(|p| metres.place(p));
    let ways = [[0.0, 12.0, 5.0], [20.0, 24.0, 10.0], [50.0, 7.0, 6.0]].map(|size| (map.ring(&piece(size), &[]), "outer"));
    map.relation(&ways, &[("type", "multipolygon"), ("building", "yes"), ("height", "12"), ("roof:shape", "gabled")]);
    let built = read(&map);
    let (_, building) = all(&built)[0];
    assert_eq!((building.solids.len(), built.counts.parted, built.counts.roofs[Kind::Gabled as usize]), (3, 1, 3));
    // A roof is half as high as it is wide, by the tangent of 30 degrees. The highest one ends at the
    // height of the building, and that says where the walls of all pieces end. Each piece has a roof
    // of its own on them. (This test asked for the roof of the widest one on all three, and so for
    // 49 degrees on what is 5 m wide. A reviewer asked who builds a shed with the roof of the hall
    // beside it.)
    let slope = 30f64.to_radians().tan();
    let ends = |solid: &Solid| [solid.top, solid.top + solid.roof.rises.iter().max().unwrap()].map(|z| f64::from(z) / 32.0);
    let wide = |solid: &Solid| {
        let [x, y] = [0, 1].map(|k| {
            let at = || solid.corners.iter().map(|corner| f64::from(corner[k]) / 32.0);
            at().fold(f64::MIN, f64::max) - at().fold(f64::MAX, f64::min)
        });
        x.min(y)
    };
    let mut found = [0.0; 3];
    for (solid, found) in building.solids.iter().zip(&mut found) {
        *found = wide(solid);
        let expected = [12.0 - 5.0 * slope, 12.0 - 5.0 * slope + 0.5 * *found * slope];
        let there = ends(solid);
        assert!(there.iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.04), "{there:?} and not {expected:?} on {found} m");
    }
    found.sort_by(f64::total_cmp);
    assert!(found.iter().zip([5.0, 6.0, 10.0]).all(|(a, b)| (a - b).abs() < 0.1), "{found:?}");

    // A part covers a hall but for a strip 6 m wide. The strip has the walls of the hall. (20 m, but
    // 0.4 of that are roof.) It does not have its roof, of 8 m.
    let mut map = Map::default();
    let hall = |high: f64| [[0.0, 0.0], [40.0, 0.0], [40.0, high], [0.0, high]].map(|p| metres.place(p));
    map.ring(&hall(30.0), &[("building", "yes"), ("height", "20"), ("roof:shape", "gabled")]);
    map.ring(&hall(24.0), &[("building:part", "yes"), ("height", "25")]);
    let built = read(&map);
    let (_, building) = all(&built)[0];
    let there = ends(&building.solids[0]);
    assert!(there.iter().zip([12.0, 12.0 + 3.0 * slope]).all(|(a, b)| (a - b).abs() < 0.04), "{there:?}");
}

#[test]
fn e2e_what_has_too_many_corners_for_a_roof_has_a_flat_one() {
    // A comb with 1200 teeth. A ridge along its back meets each of them, and an arc all but the
    // two next to the back, on both sides of every tooth. With 1700 the ridge alone makes more
    // than the 10,000 corners that anything may have.
    for (n, shape, plain) in
        [(1200, "skillion", 0), (1200, "gabled", 0), (1200, "round", 1), (1200, "dome", 1), (1700, "skillion", 0), (1700, "gabled", 1)]
    {
        let teeth = (0..n).flat_map(|i| [[0.0, 0.0], [0.0, 95.0], [0.5, 95.0], [0.5, 0.0]].map(|[x, y]| [x + f64::from(i), y]));
        let comb: Vec<[f64; 2]> = teeth.chain([[f64::from(n) - 0.5, 100.0], [0.0, 100.0]]).skip(1).collect();
        let (building, _, counts) = only(&comb, &[("height", "30"), ("roof:shape", shape), ("roof:height", "10")]);
        assert_eq!((building.solids.len(), counts.plain), (1, plain), "{shape} on {n} teeth");
        assert!(building.solids[0].corners.len() <= CORNERS);
    }
}

/// The gate refuses what takes too long to cut into triangles. No roof comes to more than half of that: with a ridge along
/// the back of a comb its outline has as many corners as there may be, and one face two of three of them.
#[test]
fn e2e_the_largest_roof_is_not_too_much_to_cut() {
    let n = 1666;
    let teeth = (0..n).flat_map(|i| [[0.0, 0.0], [0.0, 95.0], [0.5, 95.0], [0.5, 0.0]].map(|[x, y]| [x + f64::from(i), y]));
    let comb: Vec<[f64; 2]> = teeth.chain([[f64::from(n) - 0.5, 100.0], [0.0, 100.0]]).skip(1).collect();
    let (building, _, counts) = only(&comb, &[("height", "30"), ("roof:shape", "gabled"), ("roof:height", "10")]);
    let solid = building.solids[0].view();
    assert!(building.solids.len() == 1 && counts.plain == 0 && solid.corners.len() > CORNERS - 10, "{}", solid.corners.len());
    assert!((WORK / 3..WORK / 2).contains(&solid.work()), "{}", solid.work());
}

/// An onion is wider than its walls: by 0.176 of the way from its middle. If that is more than the numbers
/// of a tile hold there is none.
#[test]
fn e2e_an_onion_that_reaches_out_of_all_numbers_is_flat() {
    for (far, is_onion) in [(500.0, true), (800.0, true), (900.0, false), (1000.0, false)] {
        let ring: Vec<[f64; 2]> =
            (0..24).map(|i| f64::from(15 * i).to_radians().sin_cos()).map(|(sin, cos)| [far * cos, far * sin]).collect();
        // In the middle of a tile.
        let metres = Metres::around(Place::from_degrees(0.0105, 0.0105).unwrap());
        let mut map = Map::default();
        let tags = [("building", "yes"), ("height", "200"), ("roof:shape", "onion"), ("roof:height", "150")];
        map.ring(&ring.iter().map(|p| metres.place(*p)).collect::<Vec<_>>(), &tags);
        let built = read(&map);
        let (tile, building) = all(&built)[0];
        let shell = Shell::of(&building.solids[0], 0);
        shell.check_within(4.0).unwrap();
        let widest = shell.triangles.iter().flatten().map(|p| (p[0] as f64).hypot(p[1] as f64) / steps(tile.level)).fold(0.0, f64::max);
        // (The middle of the building is a little beside that of the tile.)
        let expected = if is_onion { 1.176 * far } else { far };
        assert!((widest - expected).abs() < 20.0, "{far} m: {widest} and not {expected}");
        assert_eq!((tile.level, built.counts.plain), (14, u32::from(!is_onion)), "{far} m");
    }
}

#[test]
fn e2e_any_outline_gets_a_roof_that_is_closed() {
    let mut rng = Rng(33);
    let (mut map, places, mut tops) = (Map::default(), places(), Vec::new());
    for i in 0..3000 {
        let (shape, _) = SHAPES[i % 6];
        let metres = Metres::around(places[i % places.len()]);
        // Squares side by side: what lies in an odd number of them is what hangs together. So
        // there are walls right under the ridge and corners on both sides of it, and yards that
        // touch it.
        let (n, size, filled) = (3 + i as i32 % 5, rng.range(1.0, 5.0), rng.range(0.4, 1.0));
        let (sin, cos) = if i % 4 == 0 { rng.range(0.0, 1.5) } else { 0.0 }.sin_cos();
        let mut ways = Vec::new();
        for (x, y) in (0..n).flat_map(|x| (0..n).map(move |y| (x, y))) {
            if rng.unit() < filled {
                let corners =
                    [[0, 0], [1, 0], [1, 1], [0, 1]].map(|[dx, dy]| [x + dx, y + dy].map(|at| size * (f64::from(at) - 0.5 * f64::from(n))));
                ways.push((map.ring(&corners.map(|[x, y]| metres.place([cos * x - sin * y, sin * x + cos * y])), &[]), "outer"));
            }
        }
        let rise = (rng.range(0.2, 9.0) * 10.0).round() / 10.0;
        tops.push(rise + 5.0);
        let (height, rise) = ((rise + 5.0).to_string(), rise.to_string());
        map.relation(
            &ways,
            &[("type", "multipolygon"), ("building", "yes"), ("roof:shape", shape), ("height", &height), ("roof:height", &rise)],
        );
    }
    let built = read(&map);
    let (mut made, mut splinters) = ([0; 2], 0);
    for (_, building) in all(&built) {
        let Id::Relation(id) = building.id else { panic!("{:?}", building.id) };
        let form = SHAPES[(id as usize - 1) % 6].1;
        for solid in &building.solids {
            let shell = Shell::of(solid, 0);
            shell.check().unwrap_or_else(|why| panic!("{why}: {solid:?}"));
            // Every place inside is below the roof, and below one part of it only.
            let ring = |i: usize| {
                let from = if i == 0 { 0 } else { usize::from(solid.ends[i - 1]) };
                solid.corners[from..usize::from(solid.ends[i])].iter().map(|p| p.map(i64::from)).collect::<Vec<_>>()
            };
            let turn = |a: [i64; 2], b: [i64; 2], p: [i64; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (p[0] - a[0]) * (b[1] - a[1]);
            let rings: Vec<Vec<[i64; 2]>> = (0..solid.ends.len()).map(ring).collect();
            let edges = || rings.iter().flat_map(|ring| (0..ring.len()).map(|i| (ring[i], ring[(i + 1) % ring.len()])));
            let area: i64 = edges().map(|(a, b)| turn([0; 2], a, b)).sum();
            let up: i64 = shell.areas().map(|n| n[2].max(0)).sum();
            assert!(up == area || form == Form::Onion && up > area, "{up} and not {area}: {solid:?}");
            let is_flat = solid.roof.rises.is_empty() && solid.roof.nodes.is_empty();
            made[usize::from(is_flat)] += 1;
            if !is_flat {
                continue;
            }
            // A ridge goes over everything. A top needs a place from where all of the outline is
            // seen: here none is found that is 20 cm from the line that each wall is on.
            assert!(matches!(form, Form::Pyramidal | Form::Dome | Form::Onion), "{solid:?}");
            assert_eq!(solid.top, (32.0 * tops[id as usize - 1]).round() as i16, "it is as high as it would be with a roof");
            let far = |a: [i64; 2], b: [i64; 2], p| turn(a, b, p) as f64 / ((b[0] - a[0]) as f64).hypot((b[1] - a[1]) as f64);
            let [west, east, south, north] =
                [(0, 1), (0, -1), (1, 1), (1, -1)].map(|(k, sign)| sign * rings[0].iter().map(|p| sign * p[k]).min().unwrap());
            let mut places = (0..900).map(|i| [west + (east - west) * (i % 30) / 30, south + (north - south) * (i / 30) / 30]);
            splinters += u32::from(rings.len() == 1 && places.any(|p| edges().all(|(a, b)| far(a, b, p) > 6.4)));
        }
    }
    println!("{:?} {made:?}, {splinters} for no good reason", built.counts);
    // (Onions of the height of a hand, and domes on what is as wide as a door.)
    assert!(made[0] > 5000 && made[1] > 500 && splinters <= 10, "{made:?}, {splinters}");
    assert_eq!(built.counts.plain, made[1]);
}

/// Whether every other rectangle around a ring is larger than the smallest one by more than a
/// hundredth. (Around a triangle there are three that are as small, or nearly so: then nobody can
/// say which one a roof lies on.)
fn is_clear(ring: &[[f64; 2]]) -> bool {
    let best = rectangle(ring);
    let turned = |degrees: u32| {
        let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
        let sides = best.map(|[x, y]| reach(ring, [cos * x - sin * y, sin * x + cos * y])).map(|[from, to]| to - from);
        sides[0] * sides[1]
    };
    (1..90).all(|degrees| turned(degrees) > 1.01 * turned(0))
}

#[test]
fn e2e_walls_that_come_together_leave_a_roof_as_it_is() {
    // Somebody went out along a wall and came back beside it, a hand's breadth away or less. Where
    // both walls meet the folds of a roof, their corners are rounded to the same places, or even
    // past each other.
    let mut rng = Rng(36);
    let shapes: Vec<(&str, Form)> = SHAPES[..3].iter().chain(&BENT).copied().collect();
    let (mut map, mut models, places) = (Map::default(), Vec::new(), places_off_the_poles());
    while models.len() < 3000 {
        let i = models.len();
        let (shape, form) = shapes[i % shapes.len()];
        let around = places[i % places.len()];
        let [long, short] = [rng.range(12.0, 30.0), rng.range(8.0, 12.0)];
        // Needles that go out from the southern wall, all in one direction, so that none crosses
        // another. And a slit that goes in from the northern one.
        let (mut ring, needles, slant) = (vec![[0.0, 0.0]], 1 + i / 6 % 3, rng.range(-0.3, 0.3));
        for k in 0..needles {
            let x = long * (k as f64 + rng.range(0.3, 0.7)) / needles as f64;
            let (wide, far) = (rng.range(0.1, 0.3), rng.range(4.0, 25.0));
            ring.extend([[x, 0.0], [x + slant * far, -far], [x + wide, 0.0]]);
        }
        ring.extend([[long, 0.0], [long, short]]);
        if i % 2 == 0 {
            let (x, wide, deep) = (rng.range(0.4, 0.6) * long, rng.range(0.1, 0.3), rng.range(0.3, 0.9) * short);
            ring.extend([[x + wide, short], [x + rng.range(-0.1, 0.1) * deep, short - deep], [x, short]]);
        }
        ring.push([0.0, short]);
        let (angle, [mx, my]) = (rng.range(0.0, 6.3), [0.5 * long, 0.5 * short]);
        let (sin, cos) = f64::sin_cos(angle);
        let ring: Vec<[f64; 2]> =
            ring.into_iter().map(|[x, y]| [cos * (x - mx) - sin * (y - my), sin * (x - mx) + cos * (y - my)]).collect();
        if !is_clear(&ring) {
            continue;
        }
        // The water runs along one of the sides of the smallest rectangle around it.
        let to = rectangle(&ring)[i / 18 % 2];
        let degrees = to[0].atan2(to[1]).to_degrees().round().to_string();
        let tags = [("building", "yes"), ("roof:shape", shape), ("roof:direction", &degrees), ("height", "9"), ("roof:height", "4")];
        let metres = Metres::around(around);
        map.ring(&ring.iter().map(|p| metres.place(*p)).collect::<Vec<_>>(), &tags);
        models.push((around, Model { middle: [0.0; 2], rings: vec![ring], bottom: 0.0, eaves: 5.0, top: 9.0, form, to }));
    }
    let built = read(&map);
    // It goes up by so much on its steepest face if it is as high as it is wide.
    let steepest = |form| match form {
        Form::Skillion => 1.0,
        Form::Gabled => 2.0,
        Form::Saltbox => 0.8 / 0.3,
        _ => 4.0,
    };
    let (mut asked, mut flat, mut worst) = ([0; 2], 0, 0.0f64);
    for ((tile, building), (around, model)) in all(&built).into_iter().zip(&models) {
        let ([solid], steps, at) = (&building.solids[..], steps(tile.level), in_tile(tile, *around)) else { panic!("{building:?}") };
        let shell = Shell::of(solid, 0);
        shell.check_within(f64::INFINITY).unwrap_or_else(|why| panic!("{why}: {solid:?}"));
        if solid.roof.rises.is_empty() {
            // The walls of a needle lie on each other there.
            flat += 1;
            continue;
        }
        let [from, end] = reach(&model.rings[0], model.to);
        let slope = steepest(model.form) * (model.top - model.eaves) / (end - from);
        for _ in 0..30 {
            let [x, y, z] = [rng.range(-15.0, 15.0), rng.range(-6.0, 6.0), rng.range(model.eaves, model.top)];
            let p = [x, y];
            if from_edges(&model.rings, p) < 0.15 {
                continue;
            }
            if let Some(is_in) = model.surely([x, y, z], 0.2) {
                assert_eq!(shell.holds(at([x, y, z])) > 0, is_in, "{p:?}, {z} m up, in {model:?}: {solid:?}");
                asked[0] += 1;
            }
            if model.form != Form::Round && model.holds([x, y, model.eaves]) {
                let off = shell.height(at([p[0], p[1], 0.0])).unwrap() - steps * model.height(p);
                worst = worst.max(off.abs() / (1.0 + 3.0 * slope));
                asked[1] += 1;
            }
        }
    }
    println!("{asked:?} places, up to {worst} of what rounding may do, {flat} flat, {:?}", built.counts.roofs);
    assert!(asked[0] > 60_000 && asked[1] > 25_000 && worst < 0.6);
    assert!(built.counts.plain == flat && flat < 300, "{flat}");
}
