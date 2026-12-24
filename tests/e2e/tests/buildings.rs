//! Buildings from a file of OpenStreetMap to the triangles that a GPU gets: where they stand on the
//! ellipsoid, how large they are, and what becomes of those that are mapped badly.
#![forbid(unsafe_code)]

use atlas_assembler::buildings::{Building, Counts, Id, Solid, buildings};
use atlas_buildings::steps;
use atlas_geo::cube::{Tile, to_face, to_unit};
use atlas_geo::{Place, Plane, ecef_to_geodetic, geodetic_to_ecef};
use atlas_math::DVec3;
use atlas_measure::HeldScope;
use e2e::Rng;
use e2e::buildings::{LIMIT, Metres, Shell, all, from_above, from_edges, odd, odd_area, places, read, round};
use e2e::osm::{Map, Tags};
use std::f64::consts::TAU;

/// The ground under a solid, as whoever draws it finds it: in steps above the plane of its tile.
fn ground(tile: Tile, solid: &Solid) -> i16 {
    let steps = steps(tile.level);
    let [x, y] = solid.corners[0].map(|at| f64::from(at) / steps);
    (Plane::of(tile).ground(x, y).unwrap() * steps).round() as i16
}

#[test]
fn e2e_buildings_stand_where_they_are_mapped_and_are_as_high_as_they_say() {
    let mut rng = Rng(20);
    let (mut map, mut mapped) = (Map::default(), Vec::new());
    for (i, place) in places().into_iter().enumerate() {
        let metres = Metres::around(place);
        let corners = 3 + i as u32 % 20;
        let mut rings: Vec<Vec<Place>> = vec![round(&mut rng, corners, 9.0, 60.0).into_iter().map(|p| metres.place(p)).collect()];
        if i % 3 == 0 {
            // With a yard. (Between two corners the outline may come nearer to the middle than they
            // do.)
            let near = if corners < 5 { 0.5 } else { 5.0 };
            rings.push(round(&mut rng, 4, 0.5 * near, near).into_iter().map(|p| metres.place(p)).collect());
        }
        // One round goes as well as the other.
        rings.iter_mut().skip(i % 2).step_by(2).for_each(|ring| ring.reverse());
        mapped.push((rings, 0.1 * rng.range(30.0, 8000.0).round()));
    }
    // One that has a pole in it, as the station there has.
    let station = [0, 60, 120, 180, -120, -60].map(|lon| Place::from_degrees(-89.9998, f64::from(lon)).unwrap());
    mapped.push((vec![station.to_vec()], 12.0));
    for (rings, height) in &mapped {
        let ways: Vec<(i64, &str)> = rings.iter().enumerate().map(|(i, ring)| (map.ring(ring, &[]), ["outer", "inner"][i])).collect();
        map.relation(&ways, &[("type", "multipolygon"), ("building", "yes"), ("height", &format!("{height:.1}"))]);
    }

    let built = read(&map);
    let n = mapped.len() as u32;
    assert_eq!(built.counts, Counts { said: n, built: n, ..Counts::default() });
    for ((tile, building), (rings, height)) in all(&built).into_iter().zip(&mapped) {
        assert_eq!((tile.level, building.solids.len()), (14, 1));
        let (solid, steps, plane) = (&building.solids[0], steps(tile.level), Plane::of(tile));
        let ground = ground(tile, solid);
        let shell = Shell::of(solid, ground);
        shell.check().unwrap_or_else(|why| panic!("{why}: {solid:?}"));

        // Every corner of the map has an edge of the building above it, and there are no others: to
        // half a step to each side, and a step of the map.
        let world = |p: [i64; 3]| ecef_to_geodetic(plane.to_world(DVec3::new(p[0] as f64, p[1] as f64, p[2] as f64) * (1.0 / steps)));
        let mut corners: Vec<[i64; 3]> = shell.triangles.concat();
        corners.sort_unstable();
        corners.dedup();
        let places: Vec<&Place> = rings.iter().flatten().collect();
        assert_eq!(corners.len(), 2 * places.len());
        for corner in corners {
            let g = world(corner);
            // Its walls stand as upright as in the middle of the tile. (Up is another way 500 m
            // from there: a tower of 800 m leans by 6 cm.)
            let leans = height * (corner[0] as f64).hypot(corner[1] as f64) / steps / 6.35e6;
            let far = |place: &&Place| (geodetic_to_ecef(place.geodetic(g.height)) - geodetic_to_ecef(g)).length();
            let near = places.iter().map(far).fold(f64::INFINITY, f64::min);
            assert!(near < 0.5 * 2f64.sqrt() / steps + leans + 1e-3, "{near} m from the map");
            // It ends at its height or begins on the ground. The ground falls off from the middle
            // of the tile, by a centimetre at most from one corner of a building to another.
            let up = g.height.min((g.height - height).abs()).abs().min(g.height.abs());
            assert!(up < 1.0 / steps + 0.01, "{} m high instead of {height}", g.height);
        }
        // There is as much of it as there should be.
        let flat = from_above(rings);
        let area = odd_area(&flat);
        let around: f64 = flat
            .iter()
            .flat_map(|ring| {
                (0..ring.len()).map(|i| {
                    let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                    (b[0] - a[0]).hypot(b[1] - a[1])
                })
            })
            .sum();
        let volume = shell.volume() as f64 / 6.0 / steps.powi(3);
        let off = around * 0.6 / steps * height + area / steps;
        assert!((volume - area * height).abs() < off, "{volume} m3 instead of {area} m2 by {height} m");

        // It is in the tile that its middle is in.
        let middle = places.iter().fold(DVec3::ZERO, |sum, p| sum + to_unit(geodetic_to_ecef(p.geodetic(0.0))));
        let q = to_face(tile.face, middle);
        let ([left, below], [right, above]) = (tile.on_face(0.0, 0.0), tile.on_face(1.0, 1.0));
        assert!(q.z > 0.0 && (left..=right).contains(&(q.x / q.z)) && (below..=above).contains(&(q.y / q.z)));
    }
}

/// The ways round each solid, wherever they begin, and in whatever order the holes and solids come.
fn walks(solids: &[Solid]) -> Vec<Vec<Vec<[i16; 2]>>> {
    let walks = |solid: &Solid| {
        let begins = std::iter::once(0).chain(solid.ends.iter().map(|end| usize::from(*end)));
        let mut walks: Vec<Vec<[i16; 2]>> =
            begins.zip(&solid.ends).map(|(begin, end)| solid.corners[begin..usize::from(*end)].to_vec()).collect();
        for walk in &mut walks {
            let first = (0..walk.len()).min_by_key(|i| [walk[*i], walk[(i + 1) % walk.len()]]).unwrap();
            walk.rotate_left(first);
        }
        walks[1..].sort();
        walks
    };
    let mut all: Vec<_> = solids.iter().map(walks).collect();
    all.sort();
    all
}

#[test]
fn e2e_an_outline_may_be_made_of_many_ways() {
    let mut rng = Rng(21);
    let (mut map, mut whole) = (Map::default(), Map::default());
    for i in 0..300 {
        let metres = Metres::around(Place::from_degrees(0.5 * f64::from(i) - 80.0, 1.1 * f64::from(i) - 160.0).unwrap());
        // One, two or three buildings side by side, some with yards.
        let mut members = Vec::new();
        let mut rings: Vec<(i64, &str)> = Vec::new();
        for k in 0..1 + i % 3 {
            for (role, from, to) in [("outer", 12.0, 30.0), ("inner", 1.0, 3.0)].into_iter().take(1 + (i + k) as usize % 2) {
                let corners = 5 + (rng.unit() * 12.0) as u32;
                let ring: Vec<Place> =
                    round(&mut rng, corners, from, to).into_iter().map(|p| metres.place([p[0] + 70.0 * f64::from(k), p[1]])).collect();
                rings.push((whole.ring(&ring, &[]), role));
                // Cut at any corners, and any piece goes either way.
                let nodes = map.row(&ring);
                let n = nodes.len();
                let mut cuts: Vec<usize> = (0..n).filter(|_| rng.unit() < 0.4).collect();
                if cuts.is_empty() {
                    cuts.push(0);
                }
                for (c, cut) in cuts.iter().enumerate() {
                    let next = cuts.get(c + 1).copied().unwrap_or(cuts[0] + n);
                    let mut way: Vec<i64> = (*cut..=next).map(|i| nodes[i % n]).collect();
                    if rng.unit() < 0.5 {
                        way.reverse();
                    }
                    members.push((map.way(&way, &[]), if rng.unit() < 0.2 { "" } else { role }));
                }
            }
        }
        for i in (1..members.len()).rev() {
            members.swap(i, (rng.unit() * (i + 1) as f64) as usize);
        }
        let tags = [("type", "multipolygon"), ("building", "yes"), ("building:levels", "3")];
        map.relation(&members, &tags);
        whole.relation(&rings, &tags);
    }
    let (one, other) = (read(&map), read(&whole));
    assert_eq!(one.counts, other.counts);
    assert_eq!((one.counts.built, one.counts.parted), (300, 200));
    for ((tile, a), (same, b)) in all(&one).into_iter().zip(all(&other)) {
        assert_eq!((tile, a.id), (same, b.id));
        assert_eq!(walks(&a.solids), walks(&b.solids));
        assert_eq!(
            a.solids.len(),
            match a.id {
                Id::Relation(id) => (id as usize - 1) % 3 + 1,
                Id::Way(_) => 0,
            }
        );
        a.solids.iter().for_each(|solid| Shell::of(solid, 0).check().unwrap());
    }
}

/// Nobody draws the pieces of an outline in one direction, and some relations name a piece twice.
#[test]
fn e2e_a_relation_says_the_same_whichever_way_round_its_ways_go() {
    let metres = Metres::around(Place::from_degrees(-37.8, 145.0).unwrap());
    let area = [("type", "multipolygon"), ("building", "yes")];
    let high = |height: &'static str| vec![("building", "yes"), ("height", height)];
    // Two of three pieces say how high it is. The first of them in the list counts. (Which one it was went
    // by the direction of all three, until a program tried what no map has.)
    for turned in 0..8 {
        for (first, second) in [("10", "20"), ("20", "10")] {
            let mut map = Map::default();
            let nodes = map.row(&around(&metres, [0.0, 0.0, 40.0, 20.0]));
            let pieces = [vec![nodes[0], nodes[1]], vec![nodes[1], nodes[2]], vec![nodes[2], nodes[3], nodes[0]]];
            let mut put = |i: usize, tags: &[(&str, &str)]| {
                let mut nodes = pieces[i].clone();
                if turned >> i & 1 == 1 {
                    nodes.reverse();
                }
                (map.way(&nodes, tags), "outer")
            };
            let ways = [put(0, &high(first)), put(1, &high(second)), put(2, &[])];
            map.relation(&ways, &area);
            let built = read(&map);
            let heights: Vec<i16> = all(&built)[0].1.solids.iter().map(|solid| solid.top / 32).collect();
            assert_eq!(heights, [first.parse::<i16>().unwrap()], "{turned}");
        }
    }
    // Named twice, a way was round nothing: then the yard was the house, and what is in pieces was not
    // there at all.
    for pieces in [1, 2] {
        for twice in 0..2 * pieces {
            let mut map = Map::default();
            let mut ways = Vec::new();
            for (at, role) in [([0.0, 0.0, 40.0, 40.0], "outer"), ([10.0, 10.0, 20.0, 20.0], "inner")] {
                let mut nodes = map.row(&around(&metres, at));
                nodes.push(nodes[0]);
                let cut = if pieces == 1 { vec![&nodes[..]] } else { vec![&nodes[..3], &nodes[2..]] };
                ways.extend(cut.into_iter().map(|nodes| (map.way(nodes, &[]), role)).collect::<Vec<_>>());
            }
            ways.push(ways[twice]);
            map.relation(&ways, &[&area[..], &[("height", "10")]].concat());
            let built = read(&map);
            assert_eq!(built.counts, Counts { said: 1, built: 1, repeated: 1, ..Counts::default() });
            let shell = Shell::of(&all(&built)[0].1.solids[0], 0);
            shell.check().unwrap();
            let volume = shell.volume() as f64 / 6.0 / 32f64.powi(3);
            assert!((volume / 12_000.0 - 1.0).abs() < 0.01, "{volume} m3 with way {twice} of {pieces} for each twice");
        }
    }
}

#[test]
fn e2e_whatever_is_mapped_becomes_closed_meshes_of_its_size() {
    let mut rng = Rng(22);
    let (mut map, mut mapped) = (Map::default(), Vec::new());
    let metres = Metres::around(Place::from_degrees(52.5, 13.4).unwrap());
    let mut middle = [0.0; 2];
    for i in 0..4000 {
        // Rings that go anywhere: corners on a few points of a grid, so that many meet, lie on each
        // other or on others' edges, from some centimetres apart to some metres. Or anywhere.
        let apart = [0.06, 0.7, 5.0, 5.0][i % 4];
        let (size, free) = (3.0 + (rng.unit() * 6.0).floor(), i % 4 == 3);
        let mut any = |n: f64| if free { n * rng.unit() } else { (n * rng.unit()).floor() } * apart;
        middle = [middle[0] + 60.0, middle[1]];
        if i % 100 == 0 {
            middle = [0.0, middle[1] + 60.0];
        }
        let rings: Vec<Vec<Place>> = (0..1 + i / 4 % 4)
            .map(|k| (0..3 + (i / 16 + 5 * k) % 11).map(|_| metres.place([middle[0] + any(size), middle[1] + any(size)])).collect())
            .collect();
        let ways: Vec<(i64, &str)> =
            rings.iter().enumerate().map(|(k, ring)| (map.ring(ring, &[]), ["outer", "inner", ""][k % 3])).collect();
        map.relation(&ways, &[("type", "multipolygon"), ("building", "yes"), ("height", "10")]);
        mapped.push(rings);
    }
    let built = read(&map);
    let counts = built.counts;
    println!("{counts:?}");
    assert_eq!((counts.said, counts.built + counts.empty), (4000, 4000));
    assert!(counts.cut > 2500 && counts.parted > 1500 && counts.empty > 100);
    let of: std::collections::HashMap<Id, (Tile, &Building)> =
        all(&built).into_iter().map(|(tile, building)| (building.id, (tile, building))).collect();
    for (i, rings) in mapped.iter().enumerate() {
        let flat = from_above(rings);
        let area = odd_area(&flat);
        let around: f64 = flat
            .iter()
            .flat_map(|ring| {
                (0..ring.len()).map(|i| {
                    let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                    (b[0] - a[0]).hypot(b[1] - a[1])
                })
            })
            .sum();
        // An edge may move by half a step to each side, and what is two steps wide may go.
        let off = around * 2.0 / 32.0;
        let Some((tile, building)) = of.get(&Id::Relation(i as i64 + 1)) else {
            assert!(area < off, "{area} m2 are missing: {flat:?}");
            continue;
        };
        let shells: Vec<Shell> = building.solids.iter().map(|solid| Shell::of(solid, 0)).collect();
        shells.iter().for_each(|shell| shell.check().unwrap_or_else(|why| panic!("{why}: {flat:?}")));
        let (steps, plane) = (steps(tile.level), Plane::of(*tile));
        let volume = shells.iter().map(Shell::volume).sum::<i128>() as f64 / 6.0 / steps.powi(3);
        assert!((volume - 10.0 * area).abs() < 10.0 * off, "{volume} m3 instead of {area} m2 by 10 m: {flat:?}");
        // It is where an odd number of rings go round, and nothing is there twice.
        let first = rings[0][0].geodetic(0.0);
        let (east, north, _) = atlas_geo::enu_basis(first.lat, first.lon);
        for _ in 0..20 {
            let p = [rng.range(-20.0, 20.0), rng.range(-20.0, 20.0)];
            if from_edges(&flat, p) > 0.1 {
                let at = plane.from_world(geodetic_to_ecef(first) + east * p[0] + north * p[1]) * steps;
                let inside: i32 = shells.iter().map(|shell| shell.holds([at.x, at.y, 160.03])).sum();
                assert_eq!(inside, i32::from(odd(&flat, p)), "at {p:?}: {flat:?}");
            }
        }
    }
}

#[test]
fn e2e_buildings_begin_and_end_where_their_tags_say() {
    let metres = Metres::around(Place::from_degrees(64.1, -21.9).unwrap());
    let mut map = Map::default();
    let said: [(Tags, f64, f64); 7] = [
        (&[("building", "yes")], 0.0, 5.6),
        (&[("building", "yes"), ("height", "12.5"), ("min_height", "4 m")], 4.0, 12.5),
        (&[("building", "yes"), ("building:levels", "4"), ("building:min_level", "1")], 3.5, 14.0),
        (&[("building", "yes"), ("building:levels", "4"), ("roof:levels", "1")], 0.0, 17.5),
        (&[("building", "roof"), ("height", "6")], 5.7, 6.0),
        (&[("building", "yes"), ("height", "40'")], 0.0, 12.192),
        // As thin as it says, it is still there.
        (&[("building", "yes"), ("height", "0.001")], 0.0, 1.0 / 32.0),
    ];
    for (i, (tags, ..)) in said.iter().enumerate() {
        let corner = |p: [f64; 2]| metres.place([p[0] + 20.0 * i as f64, p[1]]);
        map.ring(&[[0.0, 0.0], [9.0, 0.0], [9.0, 9.0], [0.0, 9.0]].map(corner), tags);
    }
    for ((_, building), (tags, bottom, top)) in all(&read(&map)).into_iter().zip(said) {
        for ground in [0, -300, 9000] {
            let shell = Shell::of(&building.solids[0], ground);
            shell.check().unwrap();
            let heights = shell.triangles.iter().flatten().map(|corner| (corner[2] - i64::from(ground)) as f64 / 32.0);
            let [low, high] = heights.fold([f64::MAX, f64::MIN], |[low, high], z| [low.min(z), high.max(z)]);
            assert!((low - bottom).abs() <= 0.5 / 32.0 && (high - top).abs() <= 0.5 / 32.0, "{tags:?}: from {low} to {high}");
        }
        // Whoever knows better may say how high the first one is, but not the others.
        assert_eq!(building.solids[0].guessed, tags.len() == 1, "{tags:?}");
    }
}

#[test]
fn e2e_nothing_is_left_out_without_being_counted() {
    let metres = Metres::around(Place::from_degrees(-33.9, 18.4).unwrap());
    let square =
        |x: f64, y: f64, size: f64| [[0.0, 0.0], [size, 0.0], [size, size], [0.0, size]].map(|p| metres.place([p[0] + x, p[1] + y]));
    let mut map = Map::default();
    let yes = ("building", "yes");
    let good = map.ring(&square(0.0, 0.0, 10.0), &[yes]);
    // None of these says that it is a building.
    map.ring(&square(20.0, 0.0, 10.0), &[("building", "no")]);
    map.ring(&square(20.0, 0.0, 10.0), &[("landuse", "grass")]);
    // This one says that it is not there yet. (Once that was no building at all, and in no count.)
    map.ring(&square(20.0, 0.0, 10.0), &[("building", "construction"), ("height", "50")]);
    // These lie in the ground.
    map.ring(&square(40.0, 0.0, 10.0), &[yes, ("location", "underground")]);
    map.ring(&square(60.0, 0.0, 10.0), &[yes, ("building:levels", "0")]);
    map.ring(&square(60.0, 0.0, 10.0), &[("building:part", "yes"), ("layer", "-1"), ("height", "9")]);
    // This one is as high as a sheet of paper.
    map.ring(&square(60.0, 30.0, 10.0), &[yes, ("height", "9"), ("min_height", "9")]);
    // The way does not come back, there is no way at all, and a node is missing.
    let nodes = map.row(&square(80.0, 0.0, 10.0));
    map.way(&nodes, &[yes]);
    map.way(&nodes[..1], &[yes]);
    map.way(&[], &[yes]);
    map.way(&[nodes[0], nodes[1], 1_000_000, nodes[0]], &[yes]);
    // The same of relations: a way that leads nowhere, one that is missing, and none.
    let open = map.way(&nodes, &[]);
    let part = map.way(&[nodes[3], nodes[0]], &[]);
    let area = ("type", "multipolygon");
    map.relation(&[(open, "outer")], &[area, yes]);
    map.relation(&[(open, "outer"), (part, "outer"), (1_000_000, "inner")], &[area, yes]);
    map.relation(&[], &[area, yes]);
    let whole = map.relation(&[(open, "outer"), (part, "outer")], &[area, yes]);
    map.relation(&[(open, "outer"), (part, "outer")], &[("type", "site"), yes]);
    // Nothing is inside: a line, there and back, one point, and what is a centimetre wide.
    let line = map.row(&[metres.place([100.0, 0.0]), metres.place([110.0, 5.0])]);
    map.way(&[line[0], line[1], line[0]], &[yes]);
    map.way(&[line[0], line[0], line[0]], &[yes]);
    map.ring(&[[120.0, 0.0], [130.0, 0.0], [130.0, 0.01], [120.0, 0.01]].map(|p| metres.place(p)), &[yes]);
    // Larger than any building.
    map.ring(&square(0.0, 100.0, 40_000.0), &[yes]);
    // A way that a relation with holes says again.
    let twice = map.ring(&square(140.0, 0.0, 20.0), &[yes, ("height", "9")]);
    let hole = map.ring(&square(145.0, 5.0, 10.0), &[]);
    let holed = map.relation(&[(twice, "outer"), (hole, "inner")], &[area, yes, ("height", "9")]);
    // In its yard there is another one. That is not said twice.
    let inner = map.ring(&square(180.0, 0.0, 10.0), &[yes, ("height", "low")]);
    let outer = map.ring(&square(170.0, -10.0, 30.0), &[]);
    let blocks = map.relation(&[(outer, "outer"), (inner, "inner")], &[area, yes, ("building:levels", "4")]);
    // One of two outlines is 5 cm wide. That comes of rounding, as far as anybody can tell.
    let ways = [[210.0, 30.0, 10.0, 10.0], [230.0, 30.0, 10.0, 0.05]].map(|at| (map.ring(&around(&metres, at), &[]), "outer"));
    let wide = map.relation(&ways, &[area, yes, ("height", "9")]);
    // A place says that it is a building, but not how large it is. The other one is not there yet.
    map.point(metres.place([240.0, 0.0]), &[yes, ("height", "9")]);
    map.point(metres.place([250.0, 0.0]), &[("building", "construction")]);
    map.point(metres.place([260.0, 0.0]), &[("building:part", "yes")]);
    // An hourglass is two pieces.
    let glass = map.ring(&[[200.0, 0.0], [210.0, 10.0], [210.0, 0.0], [200.0, 10.0]].map(|p| metres.place(p)), &[yes]);

    let built = read(&map);
    let counts = Counts { said: 24, parts: 1, built: 7, twice: 1, open: 7, empty: 3, huge: 1, ..Counts::default() };
    let counts = Counts { gone: 1, under: 3, sheet: 1, thin: 1, points: 2, ..counts };
    assert_eq!(built.counts, Counts { cut: 1, parted: 1, guessed: 4, nonsense: 1, ..counts });
    let mut ids: Vec<Id> = all(&built).iter().map(|(_, building)| building.id).collect();
    ids.sort_unstable();
    let ways = [good, inner, glass].map(Id::Way);
    let relations = [whole, holed, blocks, wide].map(Id::Relation);
    assert_eq!(ids, [&ways[..], &relations].concat());
}

/// What a relation says of a building the way round it often says as well, or more than that.
#[test]
fn e2e_a_relation_and_its_ways_say_one_thing_together() {
    let metres = Metres::around(Place::from_degrees(51.5, -0.1).unwrap());
    let ring = |map: &mut Map, at: Box, tags: Tags| map.ring(&around(&metres, at), tags);
    let area = ("type", "multipolygon");
    let house = [0.0, 0.0, 40.0, 20.0];
    let yard = |[x, y, ..]: Box| [x + 10.0, y + 5.0, 10.0, 10.0];
    // Of each building, how many ways go round each piece, and how high that is.
    let found = |map: &Map| {
        let built = read(map);
        let one = |building: &Building| building.solids.iter().map(|solid| (solid.ends.len(), ends(solid)[1])).collect::<Vec<_>>();
        let mut all: Vec<(Id, Vec<(usize, f64)>)> = all(&built).iter().map(|(_, building)| (building.id, one(building))).collect();
        all.sort_by_key(|(id, _)| *id);
        (all, built.counts)
    };

    // What the way says, what the relation says, and where the building begins, its walls end and
    // it ends. The way has the role of an outline, or none, which is the same.
    let cases: [(Tags, Tags, [f64; 3]); 13] = [
        (&[("height", "20")], &[], [0.0, 20.0, 20.0]),
        (&[("height", "20")], &[("height", "9")], [0.0, 9.0, 9.0]),
        // How high it is is one thing, whether in metres or in levels, and so is where it begins.
        (&[("height", "20")], &[("building:levels", "2")], [0.0, 7.0, 7.0]),
        (&[("height", "20"), ("min_height", "8")], &[("building:levels", "4")], [8.0, 14.0, 14.0]),
        (&[("height", "20"), ("min_height", "8")], &[("building:min_level", "2")], [7.0, 20.0, 20.0]),
        // The roof is another one.
        (&[("roof:shape", "gabled"), ("roof:height", "2")], &[("height", "20")], [0.0, 18.0, 20.0]),
        (&[("height", "20"), ("roof:shape", "gabled"), ("roof:height", "2")], &[("roof:shape", "flat")], [0.0, 20.0, 20.0]),
        (&[("height", "20"), ("roof:height", "2")], &[("roof:shape", "skillion")], [0.0, 16.0, 20.0]),
        (&[], &[("height", "20")], [0.0, 20.0, 20.0]),
        (&[], &[], [0.0, 5.6, 5.6]),
        // What the way is counts too, if the relation does not say it.
        (&[("building", "apartments"), ("building:part", "apartments")], &[], [0.0, 14.0, 14.0]),
        // So does that it has no walls, but for what begins higher up.
        (&[("building", "roof"), ("building:part", "roof"), ("height", "5")], &[], [4.7, 5.0, 5.0]),
        (&[("building", "roof"), ("building:part", "roof"), ("height", "5")], &[("min_height", "3")], [3.0, 5.0, 5.0]),
    ];
    for (i, (way, relation, expected)) in cases.into_iter().enumerate() {
        for (key, role) in [("building", "outer"), ("building", ""), ("building:part", "outer"), ("building:part", "")] {
            let mut map = Map::default();
            let own: Vec<(&str, &str)> = way.iter().filter(|tag| !tag.0.starts_with("building") || tag.0 == key).copied().collect();
            let yes = if own.iter().any(|tag| tag.0 == key) { &[][..] } else { &[(key, "yes")] };
            let ways = [(ring(&mut map, house, &[yes, &own].concat()), role), (ring(&mut map, yard(house), &[]), "inner")];
            map.relation(&ways, &[&[area, (key, "yes")], relation].concat());
            let built = read(&map);
            let is_part = u32::from(key != "building");
            let there = Counts { said: 2, built: 1, twice: 1, parts: is_part, alone: is_part, ..Counts::default() };
            let Counts { guessed, roofs, .. } = built.counts;
            assert_eq!(built.counts, Counts { guessed, roofs, ..there }, "{i}");
            let solid = &all(&built)[0].1.solids[0];
            let [walls, top] = ends(solid);
            let found = [f64::from(solid.bottom) / 32.0, walls, top];
            assert!(solid.ends.len() == 2 && found.iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.04), "{i}: {found:?}");
        }
    }
    // A way that does not say that it is a building says nothing about one: a wall is not a house.
    let mut map = Map::default();
    let ways = [(ring(&mut map, house, &[("barrier", "wall"), ("height", "2")]), "outer"), (ring(&mut map, yard(house), &[]), "inner")];
    map.relation(&ways, &[area, ("building", "yes")]);
    assert_eq!(found(&map).0[0].1, [(2, 5.59375)]);

    // A building and a part of it have the same outline, but only the part has a hole. They are two
    // things: the part says how high it is, and has no roof because the building has one.
    let mut map = Map::default();
    let way = ring(&mut map, house, &[("building", "yes"), ("height", "20"), ("roof:shape", "pyramidal"), ("roof:height", "4")]);
    let ways = [(way, "outer"), (ring(&mut map, yard(house), &[]), "inner")];
    map.relation(&ways, &[area, ("building:part", "yes"), ("height", "9")]);
    let built = read(&map);
    assert_eq!(all(&built)[0].1.solids.iter().map(ends).collect::<Vec<_>>(), [[16.0, 20.0], [9.0; 2]]);
    assert_eq!(built.counts.twice, 0);

    // A piece of the relation is missing: it is not in the file, it does not close, or a place of it is
    // not there. Then the way is all there is, and what it says is built.
    for missing in 0..3 {
        let mut map = Map::default();
        let way = ring(&mut map, house, &[("building", "yes"), ("height", "20")]);
        let inner = match missing {
            0 => 1_000_000,
            1 => {
                let nodes = map.row(&around(&metres, yard(house)));
                map.way(&nodes, &[])
            }
            _ => map.way(&[1, 2, 1_000_000, 1], &[]),
        };
        map.relation(&[(way, "outer"), (inner, "inner")], &[area, ("building", "yes")]);
        let expected = Counts { said: 2, built: 1, open: 1, ..Counts::default() };
        assert_eq!(found(&map), (vec![(Id::Way(way), vec![(1, 20.0)])], expected), "{missing}");
    }
    // What is not there any more takes nothing from what is, and gives nothing.
    for (way, relation, id, height) in [("yes", "demolished", Id::Way(1), 20.0), ("construction", "yes", Id::Relation(1), 5.59375)] {
        let mut map = Map::default();
        let way = ring(&mut map, house, &[("building", way), ("height", "20")]);
        map.relation(&[(way, "outer")], &[area, ("building", relation)]);
        let (all, counts) = found(&map);
        assert_eq!((all, counts.gone, counts.twice), (vec![(id, vec![(1, height)])], 1, 0));
    }

    // Several outlines that say the same are one building in pieces.
    let [a, b, c]: [Box; 3] = [0.0, 60.0, 120.0].map(|x| [x, 0.0, 40.0, 20.0]);
    let high = |height: &'static str| [("building", "yes"), ("height", height)];
    let mut map = Map::default();
    let mut ways = [a, b].map(|at| (ring(&mut map, at, &high("20")), "outer")).to_vec();
    ways.extend([(ring(&mut map, c, &[]), "outer"), (ring(&mut map, yard(b), &[]), "inner")]);
    let id = map.relation(&ways, &[area, ("building", "yes")]);
    let (all, counts) = found(&map);
    assert_eq!(all, [(Id::Relation(id), vec![(1, 20.0), (2, 20.0), (1, 20.0)])]);
    assert_eq!(counts, Counts { said: 3, built: 1, twice: 2, parted: 1, ..Counts::default() });

    // If they do not, each stands for itself, and has its own yards. In the one of the second is a
    // house, with a yard as well. What says nothing is what the relation is about.
    let large = [60.0, 0.0, 80.0, 80.0];
    let [around_it, inside]: [Box; 2] = [[70.0, 10.0, 60.0, 60.0], [80.0, 20.0, 40.0, 40.0]];
    for with_more in [false, true] {
        let mut map = Map::default();
        let mut ways = vec![(ring(&mut map, a, &high("20")), "outer"), (ring(&mut map, large, &high("40")), "outer")];
        ways.extend([(ring(&mut map, inside, &high("10")), "outer"), (ring(&mut map, around_it, &[]), "inner")]);
        ways.extend([yard(a), yard(inside)].map(|at| (ring(&mut map, at, &[]), "inner")));
        if with_more {
            // One that says nothing, and one that is made of two ways: the first of them says how high it is.
            let far = [0.0, 100.0, 40.0, 20.0];
            ways.push((ring(&mut map, far, &[]), "outer"));
            let nodes = map.row(&around(&metres, [60.0, 100.0, 40.0, 20.0]));
            ways.push((map.way(&nodes[..3], &high("30")), "outer"));
            ways.push((map.way(&[nodes[2], nodes[3], nodes[0]], &[]), "outer"));
        }
        ways.reverse();
        let id = map.relation(&ways, &[area, ("building", "yes")]);
        let (all, counts) = found(&map);
        let mut expected = vec![(Id::Way(1), vec![(2, 20.0)]), (Id::Way(2), vec![(2, 40.0)]), (Id::Way(3), vec![(2, 10.0)])];
        if with_more {
            expected.push((Id::Relation(id), vec![(1, 30.0); 2]));
        }
        assert_eq!(all, expected);
        let more = u32::from(with_more);
        assert_eq!(counts, Counts { said: 4 + more, built: 3 + more, twice: 1, parted: more, ..Counts::default() });
    }
}

#[test]
fn e2e_what_is_too_large_for_its_tile_goes_to_a_larger_one() {
    let mut map = Map::default();
    // From the middle of the largest tiles of all to the corner of the smallest.
    let places = [(0.0, 0.0), (35.0, 44.8), (-40.0, 170.0)];
    let long = [600.0, 1000.0, 1900.0, 3500.0, 7000.0, 20_000.0];
    for (lat, lon) in places {
        for size in long {
            let metres = Metres::around(Place::from_degrees(lat, lon).unwrap());
            let hall = [[-0.5, -0.1], [0.5, -0.1], [0.5, 0.1], [-0.5, 0.1]].map(|p| metres.place(p.map(|at| size * at)));
            map.ring(&hall, &[("building", "warehouse"), ("height", "30")]);
        }
    }
    let built = read(&map);
    assert_eq!(built.counts, Counts { said: 18, built: 18, ..Counts::default() });
    for (i, (tile, building)) in all(&built).into_iter().enumerate() {
        let (size, steps) = (long[i % long.len()], steps(tile.level));
        // A corner is 32,767 steps from the middle of its tile at most, and that in turn half a
        // tile from the middle of the building.
        assert!(tile.level == 14 || 0.51 * size + 0.71 * 400.0 * 2f64.powi(14 - i32::from(tile.level)) > 32_767.0 / steps / 2.0);
        assert!(tile.level <= 14 && tile.level >= 10);
        let volume = Shell::of(&building.solids[0], 0).volume() as f64 / 6.0 / steps.powi(3);
        let real = size * 0.2 * size * 30.0;
        assert!((volume / real - 1.0).abs() < 2e-3, "{volume} m3 instead of {real}");
    }
}

/// A level of 10 m, and the building begins at the hundred and second: just where 16 bits end.
#[test]
fn e2e_what_begins_where_the_numbers_end_is_no_building() {
    for (level, counts) in [("102", Counts { built: 1, ..Counts::default() }), ("102.397", Counts { huge: 1, ..Counts::default() })] {
        let mut town = Town::new();
        let tags = [("building:levels", "0.001"), ("building:min_level", level)];
        town.put("building", [0.0, 0.0, 20.0, 20.0], "0.01", &tags);
        assert_eq!(town.built().1, Counts { said: 1, ..counts });
    }
}

#[test]
fn e2e_memory_goes_by_the_buildings_and_not_by_the_file() {
    let metres = Metres::around(Place::from_degrees(60.0, 25.0).unwrap());
    let map = |others: i32| {
        let mut map = Map::default();
        for i in 0..others + 100 {
            let corner = |p: [f64; 2]| metres.place([p[0] + 20.0 * f64::from(i % 1000), p[1] + 20.0 * f64::from(i / 1000)]);
            let tags = if i % (others / 100 + 1) == 0 { [("building", "yes")] } else { [("landuse", "grass")] };
            map.ring(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]].map(corner), &tags);
        }
        map.file()
    };
    let held = |file: &[u8]| {
        let scope = HeldScope::begin();
        let built = buildings(file, LIMIT).unwrap();
        assert_eq!(built.counts.built, 100);
        scope.peak()
    };
    let (few, many) = (held(&map(20_000)), held(&map(120_000)));
    // Blocks are of the same size in both.
    assert!(many < few + few / 10, "{few} bytes, then {many}");
}

/// Something with an outline, in metres around a place, from one height to another. (Nothing is
/// said about the heights of what has none.)
#[derive(Clone, Debug)]
struct Shape {
    ring: Vec<[f64; 2]>,
    span: Option<[f64; 2]>,
}

impl Shape {
    fn put(&self, map: &mut Map, place: impl Fn([f64; 2]) -> Place, tag: &str) -> i64 {
        let ring: Vec<Place> = self.ring.iter().map(|p| place(*p)).collect();
        let [bottom, top] = self.span.unwrap_or_default().map(|height| height.to_string());
        let tags = [(tag, "yes"), ("min_height", &bottom[..]), ("height", &top)];
        map.ring(&ring, &tags[..if self.span.is_some() { 3 } else { 1 }])
    }

    fn holds(&self, p: [f64; 2]) -> bool {
        odd(std::slice::from_ref(&self.ring), p)
    }

    /// From where to where it is: as high as any house if nobody says it.
    fn span(&self) -> [f64; 2] {
        self.span.unwrap_or([0.0, 5.6])
    }
}

#[test]
fn e2e_parts_say_what_is_there_instead_of_their_building() {
    let mut rng = Rng(23);
    let metres = Metres::around(Place::from_degrees(48.2, 16.4).unwrap());
    let (mut map, mut mapped) = (Map::default(), Vec::new());
    for i in 0..500 {
        let middle = [200.0 * f64::from(i % 25), 200.0 * f64::from(i / 25)];
        let place = |p: [f64; 2]| metres.place([middle[0] + p[0], middle[1] + p[1]]);
        let pick = |rng: &mut Rng, of: &[f64]| of[(rng.unit() * of.len() as f64) as usize];
        let ring = round(&mut rng, 5 + i as u32 % 7, 20.0, 45.0);
        let bottom = pick(&mut rng, &[0.0, 0.0, 5.0]);
        let span = [bottom, pick(&mut rng, &[10.0, 15.0, 20.0])];
        let outline = Shape { ring: ring.clone(), span: (i % 4 != 0).then_some(span) };
        // Either it is cut like a cake, and some of the pieces may be missing. Or parts lie
        // anywhere in it and reach out of it.
        let mut parts = Vec::new();
        let missing = pick(&mut rng, &[0.0, 0.1, 0.5]);
        for (k, a) in ring.iter().enumerate() {
            let bottom = pick(&mut rng, &[0.0, 0.0, 0.0, 5.0, 10.0, 15.0]);
            let span = Some([bottom, bottom + pick(&mut rng, &[5.0, 10.0, 15.0])]);
            if i % 2 == 0 {
                if rng.unit() >= missing {
                    parts.push(Shape { ring: vec![[0.0; 2], *a, ring[(k + 1) % ring.len()]], span });
                }
            } else if k < 4 {
                let at = [rng.range(-30.0, 30.0), rng.range(-30.0, 30.0)];
                let ring = round(&mut rng, 3 + k as u32, 5.0, 18.0);
                parts.push(Shape { ring: ring.into_iter().map(|p| [p[0] + at[0], p[1] + at[1]]).collect(), span });
            }
        }
        // What belongs together lies in one place, and for some of them a relation says it as well.
        let id = outline.put(&mut map, place, "building");
        let ids: Vec<i64> = parts.iter().map(|part| part.put(&mut map, place, "building:part")).collect();
        if i % 3 == 0 {
            let members: Vec<(i64, &str)> = ids.iter().map(|id| (*id, "part")).chain([(id, "outline")]).collect();
            map.relation(&members, &[("type", "building")]);
        }
        mapped.push((id, place([0.0; 2]), outline, ids.into_iter().zip(parts).collect::<Vec<_>>(), i % 3 == 0));
    }

    let built = read(&map);
    let all: std::collections::HashMap<Id, (Tile, &Building)> =
        all(&built).into_iter().map(|(tile, building)| (building.id, (tile, building))).collect();
    let (mut covered, mut alone, mut lowered, mut passages, mut unclear, mut points) = (0, 0, 0, 0, 0, [0; 2]);
    for (id, middle, outline, parts, said) in &mapped {
        // How much of something is so, by looking at many places in it.
        let share = |of: &Shape, is_so: &dyn Fn([f64; 2]) -> bool| {
            let places = (-100..100).flat_map(|x| (-100..100).map(move |y| [f64::from(x) * 0.45 + 0.2, f64::from(y) * 0.45 + 0.2]));
            let (all, so) = places.filter(|p| of.holds(*p)).fold((0, 0), |(all, so), p| (all + 1, so + u32::from(is_so(p))));
            f64::from(so) / f64::from(all)
        };
        // A part belongs to a building if a relation says so, or if at least half of it is in
        // there.
        let inside: Vec<f64> = parts.iter().map(|(_, part)| if *said { 1.0 } else { share(part, &|p| outline.holds(p)) }).collect();
        let own: Vec<&Shape> = parts.iter().zip(&inside).filter(|(_, share)| **share >= 0.5).map(|((_, part), _)| part).collect();
        // Where one of the two is all that the other is as well, what the part says holds.
        let within = |a: [f64; 2], b: [f64; 2]| a[0] >= b[0] && a[1] <= b[1];
        let is_instead =
            |part: &Shape| outline.span.is_none() || within(part.span(), outline.span()) || within(outline.span(), part.span());
        let instead = |p: [f64; 2]| own.iter().any(|part| is_instead(part) && part.holds(p));
        let left = share(outline, &|p| !instead(p));
        if (0.09..0.11).contains(&left) || inside.iter().any(|share| (0.47..0.53).contains(share)) {
            unclear += 1;
            continue;
        }
        let gone = left < 0.1;
        covered += u32::from(gone);

        // How high the rest is. If the building is as high as its highest part, or does not say how
        // high it is, it says nothing about that. (This test wanted the rest to be as high as the
        // building until a reviewer asked who built a wall 72 m high between a church and its nave.)
        let highest = own.iter().map(|part| part.span()[1]).fold(0.0, f64::max);
        let [from, to] = outline.span();
        // That part has to stand on the ground, or with half of it above others that do. (Until another
        // reviewer looked, this test wanted a house to sink to 5.6 m because it has a passage: the
        // part above that is as high as the house, and it was taken for its tower.)
        let is_on_ground = |part: &&&Shape| part.span()[0] <= from;
        let above = |part: &Shape| share(part, &|p| own.iter().filter(is_on_ground).any(|other| other.holds(p)));
        let hanging: Vec<f64> = own.iter().filter(|part| part.span()[1] == to && !is_on_ground(part)).map(|part| above(part)).collect();
        let is_tower = own.iter().filter(is_on_ground).any(|part| part.span()[1] == to) || hanging.iter().any(|share| *share >= 0.5);
        if highest == to && outline.span.is_some() && hanging.iter().any(|share| (0.47..0.53).contains(share)) {
            unclear += 1;
            continue;
        }
        passages += u32::from(highest == to && outline.span.is_some() && !is_tower && left < 1.0);
        let says_nothing = left < 1.0 && (outline.span.is_none() || highest == to && is_tower);
        let mut rest = [from, to];
        if says_nothing && left > 0.5 {
            // Most of it is left. Then it is as high as any house, but not higher than it was.
            rest[1] = to.min(if from == 0.0 { 5.6 } else { from + 5.6 });
        } else if says_nothing {
            // It is as high as the lowest part that stands on the ground and is beside it for a metre
            // or more. How far that is, is found by going round the part and looking to the outside.
            let beside = |part: &Shape| {
                let places = (0..part.ring.len()).flat_map(|i| {
                    let ([ax, ay], [bx, by]) = (part.ring[i], part.ring[(i + 1) % part.ring.len()]);
                    let n = ((bx - ax).hypot(by - ay) / 0.05) as u32;
                    let (x, y) = ((bx - ax) / f64::from(n), (by - ay) / f64::from(n));
                    (0..n).map(move |k| (f64::from(k) + 0.5, 2.0)).map(move |(k, out)| [ax + k * x + out * y, ay + k * y - out * x])
                });
                0.05 * places.filter(|p| !part.holds(*p) && outline.holds(*p) && !instead(*p)).count() as f64
            };
            let standing: Vec<(f64, f64)> = own
                .iter()
                .filter(|part| part.span()[0] <= from && part.span()[1] > from)
                .map(|part| (beside(part), part.span()[1]))
                .collect();
            if standing.iter().any(|(far, _)| (0.6..1.4).contains(far)) {
                unclear += 1;
                continue;
            }
            let lowest = |least: f64| standing.iter().filter(|(far, _)| *far >= least).map(|(_, top)| *top).fold(f64::INFINITY, f64::min);
            let end = if lowest(1.0) < f64::INFINITY { lowest(1.0) } else { lowest(0.0) };
            rest[1] = if end < f64::INFINITY { end } else { to };
        }
        if (0.48..0.52).contains(&left) && says_nothing || (0.995..1.0).contains(&left) {
            unclear += 1;
            continue;
        }
        lowered += u32::from(!gone && rest[1] != to);

        for (id, _) in parts.iter().zip(&inside).filter(|(_, share)| **share < 0.5).map(|(part, _)| part) {
            assert_eq!(all[&Id::Way(*id)].1.solids.len(), 1);
            alone += 1;
        }
        let (tile, building) = all[&Id::Way(*id)];
        // (Each part is one solid. What is left of the building is another one, or several.)
        assert_eq!(building.solids.len() == own.len(), gone, "{outline:?} {parts:?}");
        let (steps, plane) = (steps(tile.level), Plane::of(tile));
        let shells: Vec<Shell> = building.solids.iter().map(|solid| Shell::of(solid, 0)).collect();
        shells.iter().for_each(|shell| shell.check().unwrap());
        let g = middle.geodetic(0.0);
        let (east, north, _) = atlas_geo::enu_basis(g.lat, g.lon);
        let rings: Vec<Vec<[f64; 2]>> = parts.iter().map(|(_, part)| part.ring.clone()).chain([outline.ring.clone()]).collect();
        for _ in 0..40 {
            let p = [rng.range(-50.0, 50.0), rng.range(-50.0, 50.0)];
            if from_edges(&rings, p) < 0.1 {
                continue;
            }
            let at = plane.from_world(geodetic_to_ecef(g) + east * p[0] + north * p[1]) * steps;
            for z in [2.5, 7.5, 12.5, 17.5, 22.5, 27.5] {
                let is_in = |shape: &Shape| shape.holds(p) && (shape.span()[0]..shape.span()[1]).contains(&z);
                let is_rest = !gone && outline.holds(p) && !instead(p) && (rest[0]..rest[1]).contains(&z);
                // Not only whether something is there, but how much: the building is not there a
                // second time inside of a part that stands for it.
                let expected = own.iter().filter(|part| is_in(part)).count() + usize::from(is_rest);
                let there = shells.iter().filter(|shell| shell.holds([at.x, at.y, z * steps]) > 0).count();
                assert_eq!(there, expected, "at {p:?}, {z} m: {outline:?} {parts:?}");
                points[usize::from(there > 0)] += 1;
            }
        }
    }
    let counts = built.counts;
    println!("{counts:?}, {covered} covered, {lowered} lowered, {passages} passages, {unclear} unclear, {points:?}");
    assert!(covered > 50 && alone > 50 && lowered > 50 && unclear < 60 && points[0] > 10_000 && points[1] > 10_000);
    assert!(passages > 10);
    assert!(counts.covered.abs_diff(covered) <= unclear && counts.alone.abs_diff(alone) <= 4 * unclear);
    assert_eq!(counts.said, counts.built + counts.covered);
}

/// From where, how wide and how long, in metres.
type Box = [f64; 4];

/// The way round a box.
fn around(metres: &Metres, [x, y, w, h]: Box) -> [Place; 4] {
    [[x, y], [x + w, y], [x + w, y + h], [x, y + h]].map(|p| metres.place(p))
}

/// Where the walls of a solid end and where its roof does, in metres above the ground.
fn ends(solid: &Solid) -> [f64; 2] {
    let nodes = solid.roof.nodes.iter().map(|node| node[2]);
    let rise = solid.roof.rises.iter().copied().chain(nodes).max().unwrap_or(0);
    [solid.top, solid.top + rise].map(|z| f64::from(z) / 32.0)
}

/// A building should say how high the highest of its parts is. Whoever does so says nothing about what
/// they leave of him.
#[test]
fn e2e_what_parts_leave_is_not_as_high_as_the_tower() {
    let metres = Metres::around(Place::from_degrees(48.86, 2.35).unwrap());
    let high = |metres: &'static str| [("height", metres)];
    let (church, block, house): (Box, Box, Box) = ([0.0, 0.0, 60.0, 20.0], [0.0, 0.0, 60.0, 60.0], [0.0, 0.0, 20.0, 20.0]);
    let (tower, nave): (Box, Box) = ([0.0, 1.5, 10.0, 17.0], [10.0, 1.5, 48.5, 17.0]);
    let (west, middle, east): (Box, Box, Box) = ([0.0, 0.0, 30.0, 20.0], [20.0, 0.0, 30.0, 20.0], [30.0, 0.0, 20.0, 20.0]);
    let inside: Box = [20.0, 20.0, 20.0, 20.0];
    let gable = 10.0 * 30f64.to_radians().tan();
    // What the building says, what its parts say, where the walls of the rest end and where its roof
    // does, and whether that is not what the building says.
    type Case<'a> = (&'a str, Box, Tags<'a>, &'a [(Box, Tags<'a>)], [f64; 2], u32);
    let (passage, over): (Box, Tags) = ([0.0, 0.0, 6.0, 20.0], &[("min_height", "4"), ("height", "20")]);
    let cases: [Case; 29] = [
        ("strips along a nave", church, &high("72"), &[(tower, &high("72")), (nave, &high("18"))], [18.0; 2], 1),
        (
            "strips along a nave with a roof",
            church,
            &[("height", "72"), ("roof:shape", "hipped")],
            &[(tower, &high("72")), (nave, &[("height", "18"), ("roof:shape", "gabled"), ("roof:height", "6")])],
            [12.0; 2],
            1,
        ),
        ("half a metre is the same", church, &high("72.4"), &[(tower, &high("72")), (nave, &high("18"))], [18.0; 2], 1),
        ("more is not", church, &high("72.6"), &[(tower, &high("72")), (nave, &high("18"))], [72.6; 2], 0),
        ("only the tower is mapped", block, &high("100"), &[(inside, &high("100"))], [5.6; 2], 1),
        ("that of an office", block, &[("building", "office"), ("height", "100")], &[(inside, &high("100"))], [10.5; 2], 1),
        (
            "that of a church, which has a roof",
            church,
            &[("building", "church"), ("height", "72"), ("roof:shape", "gabled")],
            &[([0.0, 0.0, 10.0, 20.0], &high("72"))],
            [10.5, 10.5 + gable],
            1,
        ),
        ("a hut with a chimney", house, &high("4"), &[([0.0, 0.0, 2.0, 2.0], &high("4"))], [4.0; 2], 0),
        ("a building without its tower", block, &high("24.5"), &[(inside, &high("170"))], [24.5; 2], 0),
        ("a building with something low", block, &high("14"), &[(inside, &high("7"))], [14.0; 2], 0),
        (
            "a passage",
            church,
            &[("height", "12"), ("roof:shape", "gabled"), ("roof:height", "4")],
            &[([0.0, 0.0, 50.0, 20.0], &[("min_height", "4")])],
            [8.0, 12.0],
            0,
        ),
        // The part above it is as high as the house, so it is not a tower. (All of these houses had 5.6 m
        // beside their passages until a reviewer tried.)
        ("a passage that says how high it is", church, &high("20"), &[(passage, over)], [20.0; 2], 0),
        (
            "a passage in levels",
            church,
            &[("building:levels", "5")],
            &[(passage, &[("building:min_level", "1"), ("building:levels", "5")])],
            [17.5; 2],
            0,
        ),
        (
            "a passage that says only where it begins",
            church,
            &[("building:levels", "5")],
            &[(passage, &[("building:min_level", "1")])],
            [17.5; 2],
            0,
        ),
        (
            "a passage below two parts",
            church,
            &high("20"),
            &[(passage, &[("min_height", "4"), ("height", "12")]), (passage, &[("min_height", "12"), ("height", "20")])],
            [20.0; 2],
            0,
        ),
        (
            "a passage, and a corner of it above something low",
            church,
            &high("20"),
            &[(passage, over), ([0.0, 0.0, 6.0, 9.0], &high("4"))],
            [20.0; 2],
            0,
        ),
        ("what is above something low", church, &high("20"), &[(passage, over), ([0.0, 0.0, 6.0, 11.0], &high("4"))], [5.6; 2], 1),
        // A part that does not say how high it is says nothing about its building either.
        ("a part of another colour", church, &high("50"), &[(passage, &[("building:colour", "red")])], [50.0; 2], 0),
        ("a part with a roof", block, &high("50"), &[(inside, &[("roof:shape", "dome")])], [50.0; 2], 0),
        (
            "a part with a roof on others",
            church,
            &[("building", "apartments"), ("building:levels", "12")],
            &[(passage, &[("roof:shape", "pyramidal")])],
            [42.0; 2],
            0,
        ),
        ("one that is higher than its tower", block, &high("20"), &[(inside, &high("20")), (passage, &high("30"))], [20.0; 2], 0),
        (
            "one that says nothing",
            church,
            &[],
            &[([0.0, 1.5, 30.0, 17.0], &high("10")), ([30.0, 1.5, 28.5, 17.0], &high("7"))],
            [7.0; 2],
            1,
        ),
        ("one that says nothing, with a garage", church, &[], &[([0.0, 0.0, 10.0, 20.0], &high("3"))], [5.6; 2], 0),
        ("beside the lower part", church, &high("20"), &[(west, &high("20")), (east, &high("8"))], [8.0; 2], 1),
        // (What hangs over a passage has no walls that go down to the ground, however low it is.)
        ("beside a bridge", church, &high("20"), &[(west, &high("20")), (east, &[("min_height", "4"), ("height", "8")])], [20.0; 2], 1),
        ("beside the higher part", church, &high("20"), &[(house, &high("8")), (middle, &high("20"))], [20.0; 2], 1),
        (
            "beside the lowest part for half a metre only",
            church,
            &high("20"),
            &[([0.0, 0.0, 30.0, 19.5], &high("20")), ([30.0, 0.0, 20.0, 19.5], &high("8")), ([0.0, 19.5, 50.0, 0.5], &high("3"))],
            [8.0; 2],
            1,
        ),
        (
            "a spire on a tower",
            house,
            &high("100"),
            &[([0.0, 0.0, 17.0, 20.0], &high("80")), ([5.0, 5.0, 5.0, 5.0], &[("min_height", "80"), ("height", "100")])],
            [80.0; 2],
            1,
        ),
        ("a tower that stands on it", church, &high("20"), &[(west, &[("min_height", "20"), ("height", "30")])], [20.0; 2], 0),
    ];
    for (what, outline, tags, parts, expected, lowered) in cases {
        let mut map = Map::default();
        let yes = if tags.iter().any(|tag| tag.0 == "building") { &[][..] } else { &[("building", "yes")] };
        map.ring(&around(&metres, outline), &[yes, tags].concat());
        for (at, tags) in parts {
            map.ring(&around(&metres, *at), &[&[("building:part", "yes")], *tags].concat());
        }
        let built = read(&map);
        let (_, building) = all(&built)[0];
        let (rest, own) = building.solids.split_at(building.solids.len() - parts.len());
        assert!(!rest.is_empty(), "{what}");
        // What is as high as something else is a guess, and what a part takes from its building is as
        // good as what that one says.
        let guessed = lowered > 0 || !tags.iter().any(|tag| ["height", "building:levels"].contains(&tag.0));
        assert!(rest.iter().all(|solid| solid.guessed == guessed) && own.iter().all(|solid| !solid.guessed), "{what}: {building:?}");
        assert_eq!(built.counts.guessed, u32::from(guessed), "{what}");
        for solid in rest {
            Shell::of(solid, 0).check().unwrap();
            let there = ends(solid);
            assert!(there.iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.04), "{what}: {there:?} and not {expected:?}");
        }
        assert_eq!((built.counts.lowered, built.counts.built), (lowered, 1 + parts.len() as u32), "{what}");
    }

    // Way 49209445 in Monaco is 19 by 11 m and says nothing. Two parts of it say that they begin at level 1.
    // They end where the house does. (One of them was a level higher than all of the rest.)
    let mut map = Map::default();
    map.ring(&around(&metres, [0.0, 0.0, 19.0, 11.0]), &[("building", "yes")]);
    for x in [3.0, 12.0] {
        map.ring(&around(&metres, [x, 0.0, 3.0, 11.0]), &[("building:part", "yes"), ("building:min_level", "1")]);
    }
    let built = read(&map);
    let heights: Vec<[f64; 2]> =
        all(&built)[0].1.solids.iter().map(|solid| [solid.bottom, solid.top].map(|z| f64::from(z) / 32.0)).collect();
    let (rest, over) = heights.split_at(heights.len() - 2);
    assert_eq!((rest, over), (&[[0.0, 5.59375]; 3][..], &[[3.5, 5.59375]; 2][..]));

    // An outline of two pieces: nothing is beside the smaller one, and it is as low as the lowest part.
    let mut map = Map::default();
    let ways = [[0.0, 0.0, 40.0, 20.0], [70.0, 0.0, 10.0, 10.0]].map(|at| (map.ring(&around(&metres, at), &[]), "outer"));
    map.relation(&ways, &[("type", "multipolygon"), ("building", "yes"), ("height", "9")]);
    for (at, height) in [([0.0, 0.0, 20.0, 20.0], "9"), ([20.0, 0.0, 20.0, 20.0], "7")] {
        map.ring(&around(&metres, at), &[("building:part", "yes"), ("height", height)]);
    }
    let built = read(&map);
    let (_, building) = all(&built)[0];
    assert_eq!((building.solids.len(), ends(&building.solids[0]), built.counts.lowered), (3, [7.0; 2], 1));

    // Two parts that are combs leave more corners of a building than anything may have. It is not said
    // that they cover it.
    let mut map = Map::default();
    map.ring(&around(&metres, [-450.0, -100.0, 900.0, 200.0]), &[("building", "yes"), ("height", "30")]);
    for y in [-90.0, 10.0] {
        let teeth = (0..1500).flat_map(|i| [[0.0, 0.0], [0.0, 75.0], [0.3, 75.0], [0.3, 0.0]].map(|[x, y]| [x + 0.6 * f64::from(i), y]));
        let comb = teeth.chain([[900.0, 0.0], [900.0, 80.0], [0.0, 80.0]]).skip(1).map(|[x, up]| metres.place([0.98 * x - 440.0, y + up]));
        map.ring(&comb.collect::<Vec<_>>(), &[("building:part", "yes"), ("height", "20")]);
    }
    let counts = read(&map).counts;
    assert_eq!(counts, Counts { said: 3, parts: 2, built: 2, huge: 1, ..Counts::default() });
}

/// The wiki allows one outline for a building. A relation may have more all the same.
#[test]
fn e2e_a_part_takes_from_the_outline_that_it_is_in() {
    let metres = Metres::around(Place::from_degrees(35.7, 139.7).unwrap());
    let whole = |outlines: &[(Box, Tags)], parts: &[(Box, Tags)]| {
        let mut map = Map::default();
        let mut members = Vec::new();
        for (key, role, all) in [("building", "outline", outlines), ("building:part", "part", parts)] {
            for (at, tags) in all {
                members.push((map.ring(&around(&metres, *at), &[&[(key, "yes")], *tags].concat()), role));
            }
        }
        map.relation(&members, &[("type", "building")]);
        let built = read(&map);
        assert_eq!(all(&built).len(), 1);
        (all(&built)[0].1.solids.iter().map(ends).collect::<Vec<_>>(), built.counts)
    };
    let (low, high): (Tags, Tags) = (&[("height", "20")], &[("height", "80"), ("roof:shape", "gabled"), ("roof:height", "5")]);
    let ([a, b], silent): ([Box; 2], Tags) = ([[0.0, 0.0, 40.0, 20.0], [100.0, 0.0, 40.0, 20.0]], &[]);
    // One in each of them, and one that is in none: that one takes from the first.
    let parts: [(Box, Tags); 3] =
        [([0.0, 0.0, 10.0, 20.0], silent), ([100.0, 0.0, 10.0, 20.0], silent), ([200.0, 0.0, 10.0, 20.0], silent)];
    let (found, _) = whole(&[(a, low), (b, high)], &parts);
    assert_eq!(found[found.len() - 3..], [[20.0; 2], [75.0, 80.0], [20.0; 2]]);
    let (found, _) = whole(&[(b, high), (a, low)], &parts);
    assert_eq!(found[found.len() - 3..], [[20.0; 2], [75.0, 80.0], [75.0, 80.0]]);

    // The part of one house is a little too long. That takes 10 cm from the next house, but it says
    // nothing about it: there nothing has been mapped but the house.
    let next: Box = [40.0, 0.0, 40.0, 20.0];
    let (found, counts) = whole(&[(a, low), (next, low)], &[([10.0, 0.0, 30.1, 20.0], low)]);
    assert_eq!((found, counts.rest, counts.lowered), (vec![[20.0; 2]; 3], 2, 1));
}

/// What is built of boxes that are buildings, and of others that are parts of them.
struct Town {
    metres: Metres,
    map: Map,
}

impl Town {
    fn new() -> Self {
        // In the middle of a tile of level 14.
        Self { metres: Metres::around(Place::from_degrees(0.0105, 0.0105).unwrap()), map: Map::default() }
    }

    fn put(&mut self, key: &str, at: Box, height: &str, tags: Tags) -> i64 {
        self.map.ring(&around(&self.metres, at), &[&[(key, "yes"), ("height", height)], tags].concat())
    }

    /// Each building with the heights of its solids, and the level of its tile.
    fn built(&self) -> (Vec<(Id, u8, Vec<i16>)>, Counts) {
        let built = read(&self.map);
        let heights = |building: &Building, tile: Tile| {
            let mut all: Vec<i16> = building.solids.iter().map(|solid| (f64::from(solid.top) / steps(tile.level)).round() as i16).collect();
            all.sort_unstable();
            all
        };
        let mut all: Vec<_> = all(&built).into_iter().map(|(tile, building)| (building.id, tile.level, heights(building, tile))).collect();
        all.sort();
        (all, built.counts)
    }
}

/// Somebody has put what stands elsewhere into the relation of a building.
#[test]
fn e2e_what_is_far_away_is_no_part() {
    let (building, part, of_type) = ("building", "building:part", [("type", "building")]);
    // One part is 60 km from the others. Nothing was built of any of them until a reviewer tried.
    let mut town = Town::new();
    let house = town.put(building, [0.0, 0.0, 20.0, 20.0], "10", &[]);
    let near = town.put(part, [0.0, 0.0, 10.0, 20.0], "15", &[]);
    let far = town.put(part, [60_000.0, 0.0, 10.0, 20.0], "9", &[]);
    town.map.relation(&[(far, "part"), (house, "outline"), (near, "part")], &of_type);
    let (all, counts) = town.built();
    assert_eq!(all, [(Id::Way(house), 14, vec![10, 15]), (Id::Way(far), 14, vec![9])]);
    assert_eq!(counts, Counts { said: 3, parts: 2, built: 3, rest: 1, alone: 1, apart: 1, ..Counts::default() });

    // Five houses of an estate 3 km from each other. All were in one tile 12 km wide, in steps of half
    // a metre.
    let mut town = Town::new();
    let houses: Vec<i64> = (0..5).map(|i| town.put(building, [3000.0 * f64::from(i), 0.0, 20.0, 20.0], "10", &[])).collect();
    town.map.relation(&houses.iter().map(|id| (*id, "outline")).collect::<Vec<_>>(), &of_type);
    let (all, counts) = town.built();
    assert_eq!(all, houses.iter().map(|id| (Id::Way(*id), 14, vec![10])).collect::<Vec<_>>());
    assert_eq!((counts.built, counts.apart), (5, 4));

    // A house has its parts up to 470 m around it. What is larger has them up to twice as far as it
    // reaches itself: 424 m from its middle here.
    for (size, farthest, is_part) in [(20.0, 460.0, true), (20.0, 480.0, false), (600.0, 800.0, true), (600.0, 900.0, false)] {
        for has_outline in [true, false] {
            let mut town = Town::new();
            let key = if has_outline { building } else { part };
            let house = town.put(key, [-0.5 * size, -0.5 * size, size, size], "10", &[]);
            // (Its farthest corners are there.)
            let other = town.put(part, [farthest - 20.0, -5.0, 20.0, 10.0], "15", &[]);
            let relation = town.map.relation(&[(house, if has_outline { "outline" } else { "part" }), (other, "part")], &of_type);
            let (all, counts) = town.built();
            let ids = if has_outline { Id::Way(house) } else { Id::Relation(relation) };
            assert_eq!((all.len(), counts.apart), if is_part { (1, 0) } else { (2, 1) }, "{size} {farthest}");
            assert!(all.iter().any(|(id, _, solids)| *id == ids && solids.len() == 1 + usize::from(is_part)), "{all:?}");
        }
    }
}

/// The parts of what is in the ground are in the ground too.
#[test]
fn e2e_parts_of_a_cellar_do_not_stand_on_it() {
    let (building, part) = ("building", "building:part");
    let (garage, under): (Box, Tags) = ([0.0, 0.0, 90.0, 90.0], &[("location", "underground")]);
    // A part says that it is in the ground itself, and reaches out of its building.
    let mut town = Town::new();
    let house = town.put(building, [20.0, 20.0, 40.0, 40.0], "30", &[]);
    town.put(part, [0.0, 0.0, 80.0, 80.0], "4", &[("layer", "-1")]);
    let (all, counts) = town.built();
    assert_eq!(all, [(Id::Way(house), 14, vec![30])]);
    assert_eq!(counts, Counts { said: 2, parts: 1, built: 1, under: 1, ..Counts::default() });

    // The building says it, and not its parts. One of them lies in a house that stands on it as well:
    // it is a part of that. One is mostly beside it.
    let mut town = Town::new();
    town.put(building, garage, "4", under);
    let house = town.put(building, [0.0, 0.0, 20.0, 20.0], "10", &[]);
    town.put(part, [5.0, 5.0, 5.0, 5.0], "12", &[]);
    town.put(part, [40.0, 40.0, 20.0, 20.0], "5", &[]);
    town.put(part, [70.0, 40.0, 30.0, 20.0], "6", &[]);
    let beside = town.put(part, [80.0, 70.0, 30.0, 20.0], "7", &[]);
    let (all, counts) = town.built();
    assert_eq!(all, [(Id::Way(house), 14, vec![10, 12]), (Id::Way(beside), 14, vec![7])]);
    assert_eq!(counts, Counts { said: 6, parts: 4, built: 3, under: 3, rest: 1, alone: 1, ..Counts::default() });

    // A relation says whose part it is. If the building has a piece above the ground, nobody knows
    // which of the two is meant, and it stands there.
    for is_above in [false, true] {
        let mut town = Town::new();
        let mut members = vec![(town.put(building, garage, "4", under), "outline")];
        if is_above {
            members.push((town.put(building, [200.0, 0.0, 20.0, 20.0], "10", &[]), "outline"));
        }
        members.push((town.put(part, [100.0, 0.0, 20.0, 20.0], "5", &[]), "part"));
        town.map.relation(&members, &[("type", "building")]);
        let (all, counts) = town.built();
        let there: Vec<Vec<i16>> = all.into_iter().map(|(_, _, heights)| heights).collect();
        assert_eq!((there, counts.under), if is_above { (vec![vec![5, 10]], 1) } else { (vec![], 2) });
    }
}

/// Whoever maps a part of a house does not hit its wall to the centimetre.
#[test]
fn e2e_a_part_that_is_a_little_outside_of_its_house_belongs_to_it() {
    let (building, part) = ("building", "building:part");
    // Where the part is, in a house of 20 by 20 m that stands in a block of 60 by 60 m. And
    // whether it belongs to the house.
    let house: Box = [20.0, 20.0, 20.0, 20.0];
    for (at, is_of_house) in [
        ([25.0, 25.0, 10.0, 10.0], true),
        ([30.05, 25.0, 10.0, 10.0], true),
        ([30.4, 25.0, 10.0, 10.0], true),
        ([19.9, 19.9, 20.2, 20.2], true),
        ([33.0, 25.0, 10.0, 10.0], false),
        ([19.7, 19.7, 20.6, 20.6], false),
    ] {
        let mut town = Town::new();
        let block = town.put(building, [0.0, 0.0, 60.0, 60.0], "5", &[]);
        let id = town.put(building, house, "10", &[]);
        town.put(part, at, "15", &[]);
        let (all, _) = town.built();
        let of = |id: i64| all.iter().find(|(other, ..)| *other == Id::Way(id)).map_or(vec![], |(.., heights)| heights.clone());
        // (If it covers all of the house there is nothing but the part.)
        let (whose, whole) = (of(id).contains(&15), of(block).contains(&15));
        assert_eq!((whose, whole), (is_of_house, !is_of_house), "{at:?}: {all:?}");
    }
    // A part with a yard: 1 m of walls round 18 by 18 m, and 70 cm of that are outside of the house. That
    // is a strip of 9 cm along all its walls, on both sides, and of 17 cm if one forgets those of the yard.
    // (Of the house there are two pieces left: in the yard, and beside the walls on the other side.)
    let mut town = Town::new();
    let block = town.put(building, [0.0, 0.0, 60.0, 60.0], "5", &[]);
    let id = town.put(building, house, "10", &[]);
    let ways = [([20.7, 20.0, 20.0, 20.0], "outer"), ([21.7, 21.0, 18.0, 18.0], "inner")];
    let ways = ways.map(|(at, role)| (town.map.ring(&around(&town.metres, at), &[]), role));
    town.map.relation(&ways, &[("type", "multipolygon"), (part, "yes"), ("height", "15")]);
    let (all, _) = town.built();
    assert_eq!(all, [(Id::Way(block), 14, vec![5]), (Id::Way(id), 14, vec![10, 10, 15])]);

    // What is 10 km long is in a tile with steps of a quarter of a metre or longer ones. There are
    // fewer of them in it than of the small ones in a house of 100 m, but it is not smaller.
    let mut town = Town::new();
    let hall = town.put(building, [-5000.0, 0.0, 10_000.0, 60.0], "5", &[]);
    let house = town.put(building, [0.0, -20.0, 100.0, 100.0], "10", &[]);
    town.put(part, [20.0, 20.0, 10.0, 10.0], "15", &[]);
    let (all, _) = town.built();
    assert!(all.contains(&(Id::Way(house), 14, vec![10, 15])), "{all:?}");
    // Something so large has parts as well.
    town.put(part, [-4000.0, 20.0, 10.0, 10.0], "8", &[]);
    let (all, _) = town.built();
    assert!(all.iter().any(|(id, _, heights)| *id == Id::Way(hall) && heights.contains(&8)), "{all:?}");
}

#[test]
fn e2e_a_part_belongs_to_one_building() {
    let metres = Metres::around(Place::from_degrees(-34.6, -58.4).unwrap());
    let square = |[x, y]: [f64; 2], [w, h]: [f64; 2]| [[x, y], [x + w, y], [x + w, y + h], [x, y + h]].map(|p| metres.place(p)).to_vec();
    let mut map = Map::default();
    let (yes, part, area) = (("building", "yes"), ("building:part", "yes"), ("type", "multipolygon"));
    let high = |height: &'static str| ("height", height);

    // Two houses side by side. Whoever maps a part of one does not always meet the wall between.
    let west = map.ring(&square([0.0, 0.0], [20.0, 20.0]), &[yes, high("10")]);
    let east = map.ring(&square([20.0, 0.0], [20.0, 20.0]), &[yes, high("11")]);
    let of_east = map.ring(&square([19.0, 5.0], [10.0, 10.0]), &[part, high("12")]);
    // A house in the yard of another one, and a part of each.
    let round = map.ring(&square([0.0, 100.0], [60.0, 60.0]), &[]);
    let yard = map.ring(&square([10.0, 110.0], [40.0, 40.0]), &[]);
    let outer = Id::Relation(map.relation(&[(round, "outer"), (yard, "inner")], &[area, yes, high("20")]));
    let inner = map.ring(&square([20.0, 120.0], [20.0, 20.0]), &[yes, high("8")]);
    let of_inner = map.ring(&square([25.0, 125.0], [10.0, 10.0]), &[part, high("9")]);
    let of_outer = map.ring(&square([0.0, 100.0], [10.0, 10.0]), &[part, high("25")]);
    // Under this one is a garage as large as the block. It is no building that has parts.
    map.ring(&square([-10.0, 190.0], [90.0, 90.0]), &[yes, ("location", "underground")]);
    let above = map.ring(&square([0.0, 200.0], [20.0, 20.0]), &[yes, high("10")]);
    let of_above = map.ring(&square([5.0, 205.0], [5.0, 5.0]), &[part, high("15")]);
    // A building that says it is a part as well, with a part in it that says so too. It is mapped
    // last, and it is a building all the same.
    let tower = map.ring(&square([10.0, 310.0], [10.0, 10.0]), &[yes, part, high("170")]);
    let of_tower = map.ring(&square([12.0, 312.0], [2.0, 2.0]), &[part, high("175")]);
    let podium = map.ring(&square([0.0, 300.0], [50.0, 50.0]), &[yes, part, high("20")]);
    // Far from all others: two parts, and two that a relation holds together.
    let alone = [0.0, 30.0].map(|x| map.ring(&square([x, 400.0], [10.0, 10.0]), &[part, high("10")]));
    let together = [0.0, 30.0].map(|x| map.ring(&square([x, 500.0], [10.0, 10.0]), &[part, high("10")]));
    let whole = Id::Relation(map.relation(&together.map(|id| (id, "part")), &[("type", "building")]));
    // A relation says it even where the map does not. Its members can be relations.
    let far = map.ring(&square([0.0, 600.0], [10.0, 10.0]), &[yes, high("10")]);
    let ring = map.ring(&square([100.0, 600.0], [10.0, 10.0]), &[]);
    let of_far = map.relation(&[(ring, "outer")], &[area, part, high("12")]);
    map.whole(&[(Id::Way(far), "outline"), (Id::Relation(of_far), "part")], &[("type", "building")]);

    // A house in what is one building all around it: the part is in both, and belongs to the house.
    let block = map.ring(&square([0.0, 700.0], [60.0, 60.0]), &[yes, high("5")]);
    let house = map.ring(&square([20.0, 720.0], [20.0, 20.0]), &[yes, high("10")]);
    let of_house = map.ring(&square([25.0, 725.0], [10.0, 10.0]), &[part, high("13")]);
    // The way round a building is that round its part as well, but this one has a hole. There the
    // building itself is left.
    let round = map.ring(&square([0.0, 800.0], [20.0, 20.0]), &[yes, high("10")]);
    let hole = map.ring(&square([5.0, 805.0], [10.0, 10.0]), &[]);
    let holed = map.relation(&[(round, "outer"), (hole, "inner")], &[area, part, high("14")]);
    // What a relation calls a part is one, even if it says that it is a building.
    let hall = map.ring(&square([0.0, 900.0], [20.0, 20.0]), &[yes, high("10")]);
    let shed = map.ring(&square([0.0, 900.0], [5.0, 5.0]), &[yes, high("3")]);
    map.relation(&[(hall, "outline"), (shed, "part")], &[("type", "building")]);
    // If nobody says what they are there for, whatever is only a part is one.
    let manor = map.ring(&square([0.0, 1000.0], [10.0, 10.0]), &[yes, high("10")]);
    let wing = map.ring(&square([100.0, 1000.0], [10.0, 10.0]), &[part, high("12")]);
    map.relation(&[(wing, ""), (manor, "")], &[("type", "building")]);
    // Somebody has drawn a line round the whole country, and called it a building with a part.
    for tag in [yes, part] {
        map.ring(&[[-1e6, -1e6], [1e6, -1e6], [1e6, 1e6], [-1e6, 1e6]].map(|p| metres.place(p)), &[tag, high("10")]);
    }

    let built = read(&map);
    let heights = |building: &Building| {
        let mut all: Vec<i16> = building.solids.iter().map(|solid| solid.top / 32).collect();
        all.sort_unstable();
        all
    };
    let mut found: Vec<(Id, Vec<i16>)> = all(&built).iter().map(|(_, building)| (building.id, heights(building))).collect();
    found.sort();
    let mut expected = vec![
        (Id::Way(west), vec![10]),
        (Id::Way(east), vec![11, 12]),
        (outer, vec![20, 25]),
        (Id::Way(inner), vec![8, 9]),
        (Id::Way(above), vec![10, 15]),
        (Id::Way(podium), vec![20, 170, 175]),
        (Id::Way(alone[0]), vec![10]),
        (Id::Way(alone[1]), vec![10]),
        (whole, vec![10, 10]),
        (Id::Way(far), vec![10, 12]),
        (Id::Way(block), vec![5]),
        (Id::Way(house), vec![10, 13]),
        (Id::Way(round), vec![10, 14]),
        (Id::Way(hall), vec![3, 10]),
        (Id::Way(manor), vec![10, 12]),
    ];
    expected.sort();
    assert_eq!(found, expected, "{:?}", [of_east, of_inner, of_outer, of_above, tower, of_tower, of_house, holed]);
    let Counts { alone, under, covered, huge, rest, .. } = built.counts;
    // Ten buildings have parts, and something is left of each.
    assert_eq!((alone, under, covered, huge, rest), (4, 1, 0, 2, 10));
}

#[test]
fn e2e_parts_take_from_their_building_what_they_do_not_say() {
    let metres = Metres::around(Place::from_degrees(1.3, 103.8).unwrap());
    let (height, levels, min_level) = ("height", "building:levels", "building:min_level");
    let (roof_levels, roof_height) = ("roof:levels", "roof:height");
    // What a building says, what its part says, and from where to where that is.
    let said: [(Tags, Tags, f64, f64); 25] = [
        // Whoever says nothing is as high as the building. If that says nothing either, it is as high
        // as others are.
        (&[(height, "20")], &[], 0.0, 20.0),
        (&[(levels, "4"), (min_level, "1")], &[], 3.5, 14.0),
        (&[(levels, "4"), (roof_levels, "2")], &[], 0.0, 21.0),
        (&[], &[], 0.0, 5.6),
        // A level that is left out below is as high as those of the building.
        (&[(height, "20"), (levels, "5")], &[(min_level, "2")], 8.0, 20.0),
        (&[(height, "20"), (levels, "5")], &[(levels, "3")], 0.0, 12.0),
        (&[(height, "20"), (levels, "5")], &[(levels, "7"), (min_level, "2")], 8.0, 28.0),
        (&[(height, "20"), (levels, "5")], &[(height, "9"), (min_level, "1")], 4.0, 9.0),
        // (60 m with 4 levels and 2 in the roof are 10 m each.)
        (&[(height, "60"), (levels, "4"), (roof_levels, "2")], &[(levels, "3")], 0.0, 30.0),
        // What it says itself counts.
        (&[(height, "20"), (levels, "5")], &[(height, "30"), (levels, "3"), (min_level, "1")], 10.0, 30.0),
        (&[(height, "20"), (min_level, "1")], &[(height, "8")], 0.0, 8.0),
        (&[(height, "20"), (min_level, "1")], &[("min_height", "2")], 2.0, 20.0),
        // Whoever is as high as it says has no roof of others on it.
        (&[(levels, "5"), (roof_levels, "2")], &[(levels, "3")], 0.0, 10.5),
        (&[(levels, "5"), (roof_levels, "2")], &[(roof_height, "1")], 0.0, 18.5),
        // A roof on posts is one all the same.
        (&[("building", "roof"), (height, "5")], &[], 4.7, 5.0),
        // What is above a passage ends with its building, even if that is a guess. (It ended a level
        // higher, until a reviewer looked. These were counted from there: up to 70, 73.5, 102 and 14 m.)
        (&[], &[(min_level, "1")], 3.5, 5.6),
        (&[], &[("min_height", "4.5")], 4.5, 5.6),
        (&[], &[("min_height", "4.7")], 4.7, 8.2),
        (&[(levels, "10")], &[(min_level, "9")], 31.5, 35.0),
        (&[(levels, "10")], &[(min_level, "10")], 35.0, 38.5),
        (&[(levels, "10")], &[(min_level, "11")], 38.5, 42.0),
        (&[(height, "50")], &[("min_height", "49")], 49.0, 50.0),
        (&[(height, "50")], &[("min_height", "52")], 52.0, 55.5),
        (&[(height, "5")], &[("building:part", "roof"), ("min_height", "9")], 8.7, 9.0),
        // (The roof is there, above the walls.)
        (&[(levels, "5"), (roof_levels, "2")], &[(min_level, "5")], 17.5, 24.5),
    ];
    let mut map = Map::default();
    let mut parts = Vec::new();
    for (i, (building, part, ..)) in said.iter().enumerate() {
        // The part is next to the wall, and the two have corners in common.
        let corner = |p: [f64; 2]| metres.place([p[0] + 50.0 * i as f64, p[1]]);
        let [a, b, c, d] = [[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [0.0, 30.0]].map(corner);
        let yes = if building.iter().any(|tag| tag.0 == "building") { &[][..] } else { &[("building", "yes")] };
        map.ring(&[a, b, c, d], &[yes, building].concat());
        let yes = if part.iter().any(|tag| tag.0 == "building:part") { &[][..] } else { &[("building:part", "yes")] };
        parts.push(map.ring(&[a, corner([10.0, 0.0]), corner([10.0, 30.0]), d], &[yes, *part].concat()));
    }
    let built = read(&map);
    assert_eq!((built.counts.said, built.counts.built, built.counts.alone), (50, 50, 0));
    for ((_, building), (whole, part, bottom, top)) in all(&built).into_iter().zip(said) {
        // The part comes after what it leaves of its building.
        let shell = Shell::of(building.solids.last().unwrap(), 100);
        shell.check().unwrap();
        let heights = shell.triangles.iter().flatten().map(|corner| (corner[2] - 100) as f64 / 32.0);
        let [low, high] = heights.fold([f64::MAX, f64::MIN], |[low, high], z| [low.min(z), high.max(z)]);
        assert!((low - bottom).abs() <= 0.5 / 32.0 && (high - top).abs() <= 0.5 / 32.0, "{part:?} in {whole:?}: from {low} to {high}");
        assert!((shell.volume() as f64 / 6.0 / 32f64.powi(3) / (300.0 * (high - low)) - 1.0).abs() < 0.01);
    }
}

#[test]
fn e2e_a_building_is_in_one_piece_whatever_it_is_made_of() {
    // Rows of parts, 500 m long, so that some of them would be in other tiles by themselves.
    let mut map = Map::default();
    let mut rng = Rng(24);
    let mut mapped = Vec::new();
    for place in places() {
        let metres = Metres::around(place);
        let turn = rng.range(0.0, TAU).sin_cos();
        let mut cut =
            |x: f64| [[x, -15.0], [x + rng.range(-9.0, 9.0), 15.0]].map(|[x, y]| [x * turn.1 - y * turn.0, x * turn.0 + y * turn.1]);
        let cuts: Vec<[Place; 2]> = (0..=10).map(|i| cut(50.0 * f64::from(i) - 250.0).map(|p| metres.place(p))).collect();
        let nodes = cuts.iter().map(|cut| cut.map(|place| map.node(place))).collect::<Vec<_>>();
        let around: Vec<i64> = nodes.iter().map(|cut| cut[0]).chain(nodes.iter().rev().map(|cut| cut[1])).chain([nodes[0][0]]).collect();
        let id = map.way(&around, &[("building", "yes"), ("height", "50")]);
        for (i, two) in nodes.windows(2).enumerate() {
            let [[a, d], [b, c]] = [two[0], two[1]];
            map.way(&[a, b, c, d, a], &[("building:part", "yes"), ("building:levels", &(i + 1).to_string())]);
        }
        mapped.push((id, cuts));
    }
    let built = read(&map);
    let n = mapped.len() as u32;
    assert_eq!(built.counts, Counts { said: 11 * n, parts: 10 * n, built: 10 * n, covered: n, ..Counts::default() });
    let mut elsewhere = 0;
    for ((tile, building), (id, cuts)) in all(&built).into_iter().zip(&mapped) {
        assert_eq!((building.id, building.solids.len()), (Id::Way(*id), 10));
        // It is in the tile that the middle of the whole is in.
        let middle = cuts.iter().flatten().fold(DVec3::ZERO, |sum, p| sum + to_unit(geodetic_to_ecef(p.geodetic(0.0))));
        assert_eq!(tile, Tile::seen(middle, 14).0);
        let plane = Plane::of(tile);
        for (i, solid) in building.solids.iter().enumerate() {
            // All of them are higher than the one before, from the same ground, and begin where
            // that one ends: at the same numbers, so that nothing is seen between them.
            assert_eq!((solid.bottom, solid.top), (0, 112 * (i as i16 + 1)));
            let step = |place: &Place| {
                let p = plane.from_world(geodetic_to_ecef(place.geodetic(0.0))) * 32.0;
                [p.x, p.y].map(|at| at.round() as i16)
            };
            let mut corners: Vec<[i16; 2]> = cuts[i..i + 2].iter().flatten().map(step).collect();
            corners.sort_unstable();
            let mut there = solid.corners.clone();
            there.sort_unstable();
            assert_eq!(there, corners);
            let middle = cuts[i..i + 2].iter().flatten().fold(DVec3::ZERO, |sum, p| sum + to_unit(geodetic_to_ecef(p.geodetic(0.0))));
            elsewhere += u32::from(Tile::seen(middle, 14).0 != tile);
        }
    }
    assert!(elsewhere > 2 * n, "{elsewhere} parts would be in other tiles");
}
