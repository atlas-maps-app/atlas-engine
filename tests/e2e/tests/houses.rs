//! Buildings from a file of OpenStreetMap to the engine's own file, and from there to meshes, as a
//! device makes them when it loads a tile.
#![forbid(unsafe_code)]

use atlas_assembler::buildings::{Building, Buildings, Id, Kind, Solid, Written, check, write};
use atlas_buildings::{Link, Mesh, Vertex, steps};
use atlas_gate::buildings::{Codes, File, Room};
use atlas_geo::cube::{Tile, to_unit};
use atlas_geo::{Place, Plane, ecef_to_geodetic, geodetic_to_ecef};
use atlas_measure::AllocScope;
use e2e::Rng;
use e2e::buildings::{LIMIT, Metres, NOTICE, Shell, each, places_off_the_poles, read, round, winged};
use e2e::osm::{Map, Tags};
use std::collections::BTreeMap;
use std::ops::Range;

/// So many bytes come before the six numbers that say the most of everything.
const HEAD: usize = 8 + 1 + 2 + NOTICE.len() + Codes::BYTES;

/// A place on a roof, and how it looks there if it is curved.
type Point = ([i16; 3], Option<[i8; 2]>);

/// What a solid is, wherever the ways round it begin.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Facts {
    /// Every wall of each way: from where to where it goes, and how far its top is above `top`.
    walls: Vec<Vec<[[i16; 3]; 2]>>,
    height: [i16; 2],
    /// The ways round each face of the roof.
    faces: Vec<Vec<Vec<Point>>>,
}

fn facts(solid: &atlas_buildings::Solid) -> Facts {
    let (roof, n) = (&solid.roof, solid.corners.len());
    let point = |i: usize| match solid.corners.get(i) {
        Some([x, y]) => ([*x, *y, roof.rises.get(i).copied().unwrap_or(0)], None),
        None => (roof.nodes[i - n], roof.normals.get(i - n).copied()),
    };
    let walls = |way: Range<usize>| {
        let way: Vec<[i16; 3]> = way.map(|i| point(i).0).collect();
        let mut walls: Vec<[[i16; 3]; 2]> = (0..way.len()).map(|i| [way[i], way[(i + 1) % way.len()]]).collect();
        walls.sort_unstable();
        walls
    };
    let ways: Vec<Vec<Point>> = each(roof.ends).map(|way| roof.ways[way].iter().map(|i| point((*i).into())).collect()).collect();
    let faces = each(roof.faces).map(|face| ways[face].to_vec()).collect();
    Facts { walls: each(solid.ends).map(walls).collect(), height: [solid.bottom, solid.top], faces }
}

/// Every building of each tile, in no order, but its solids in theirs. And of each solid whether
/// nobody says how high it is.
type All = BTreeMap<Tile, Vec<Vec<(Facts, bool)>>>;

fn all_of(built: &Buildings) -> All {
    let of = |building: &Building| building.solids.iter().map(|solid| (facts(&solid.view()), solid.guessed)).collect();
    let mut all: All = built.tiles.iter().map(|(tile, here)| (*tile, here.iter().map(of).collect())).collect();
    all.values_mut().for_each(|here| here.sort_unstable());
    all
}

fn all_in(file: &[u8]) -> All {
    let file = File::new(file, LIMIT).unwrap();
    let mut room = Room::of(&file.size);
    let mut all = All::new();
    for (tile, mut solids) in file.tiles() {
        let mut here: Vec<Vec<(Facts, bool)>> = Vec::new();
        while let Some(next) = solids.next(&mut room).unwrap_or_else(|why| panic!("{tile:?}: {why}")) {
            let one = (facts(&next.solid), next.guessed);
            match here.last_mut().filter(|_| next.joined) {
                Some(building) => building.push(one),
                None => here.push(vec![one]),
            }
        }
        here.sort_unstable();
        assert!(all.insert(tile, here).is_none());
    }
    all
}

const SHAPES: [&str; 16] = [
    "flat",
    "skillion",
    "gabled",
    "gambrel",
    "saltbox",
    "double_saltbox",
    "round",
    "hipped",
    "half-hipped",
    "side_hipped",
    "side_half-hipped",
    "mansard",
    "quadruple_saltbox",
    "pyramidal",
    "dome",
    "onion",
];

/// Some of everything around a place: a row of houses that share walls, one with wings, one with a
/// yard, one with parts, a tower, and a hall that is too large for its tile. `i`: which shapes
/// their roofs have.
fn town(rng: &mut Rng, map: &mut Map, around: Place, i: usize) {
    let metres = Metres::around(around);
    let turn = rng.range(0.0, 6.3);
    let (sin, cos) = turn.sin_cos();
    let place = |[x, y]: [f64; 2]| metres.place([cos * x - sin * y, sin * x + cos * y]);
    let height = |rng: &mut Rng| format!("{:.1}", if rng.unit() < 0.5 { 9.0 } else { rng.range(4.0, 60.0) });
    let mut shape = (i..).map(|i| SHAPES[i % SHAPES.len()]);

    let mut x = -200.0;
    let mut wall = [[x, 0.0], [x, 10.0]].map(|p| map.node(place(p)));
    for _ in 0..4 + i % 6 {
        x += rng.range(5.0, 12.0);
        let next = [[x, rng.range(-1.0, 1.0)], [x, rng.range(8.0, 12.0)]].map(|p| map.node(place(p)));
        let high = height(rng);
        let tags = [("building", "house"), ("roof:shape", shape.next().unwrap()), ("height", &high)];
        map.way(&[wall[0], next[0], next[1], wall[1], wall[0]], &tags[..1 + (i + x as usize) % 3]);
        wall = next;
    }

    let mut put = |rings: &[Vec<[f64; 2]>], at: [f64; 2], tags: Tags| {
        let ring = |ring: &Vec<[f64; 2]>| ring.iter().map(|p| place([p[0] + at[0], p[1] + at[1]])).collect::<Vec<_>>();
        match rings {
            [only] => map.ring(&ring(only), tags),
            _ => {
                let ways: Vec<(i64, &str)> = rings.iter().map(|one| (map.ring(&ring(one), &[]), "")).collect();
                map.relation(&ways, &[&[("type", "multipolygon")], tags].concat())
            }
        }
    };
    let block = |x: f64, y: f64, w: f64, h: f64| vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    let wings = winged(rng, 1 + i as u32 % 4, |rng| rng.range(4.0, 12.0));
    put(&[wings], [-100.0, 80.0], &[("building", "yes"), ("roof:shape", shape.next().unwrap()), ("height", &height(rng))]);
    let yards = [block(0.0, 0.0, 40.0, 30.0), block(8.0, 8.0, 9.0, 12.0), block(22.0, 8.0, 9.0, 12.0)];
    let yards = &yards[..2 + i % 2];
    put(yards, [0.0, 80.0], &[("building", "yes"), ("roof:shape", shape.next().unwrap()), ("height", &height(rng))]);
    put(&[block(0.0, 0.0, 50.0, 40.0)], [100.0, 0.0], &[("building", "yes"), ("height", "20")]);
    let part = [("building:part", "yes"), ("min_height", "4"), ("height", "41.5"), ("roof:shape", shape.next().unwrap())];
    put(&[block(10.0, 10.0, 15.0, 15.0)], [100.0, 0.0], &part);
    put(&[block(30.0, 0.0, 20.0, 40.0)], [100.0, 0.0], &[("building:part", "yes"), ("height", "12")]);
    let tower = round(rng, 5 + i as u32 % 25, 6.0, 7.0);
    put(&[tower], [0.0, -80.0], &[("building", "yes"), ("roof:shape", shape.next().unwrap()), ("height", &height(rng))]);
    if i % 8 == 0 {
        let long = 1800.0 * [1.0, 2.0, 4.0, 8.0][i / 8 % 4];
        put(&[block(-0.5 * long, -150.0, long, 30.0)], [0.0, 0.0], &[("building", "yes"), ("height", "900"), ("min_height", "800")]);
    }
}

#[test]
fn e2e_every_building_comes_out_of_a_file_as_it_went_in() {
    let mut rng = Rng(81);
    let mut map = Map::default();
    let places = places_off_the_poles();
    places.iter().enumerate().for_each(|(i, place)| town(&mut rng, &mut map, *place, i));
    let built = read(&map);
    let written = write(&built.tiles, NOTICE).unwrap();
    let (here, there) = (all_of(&built), all_in(&written.file));
    for ((tile, here), (other, there)) in here.iter().zip(&there) {
        assert_eq!(tile, other);
        for (here, there) in here.iter().zip(there) {
            assert_eq!(here, there, "{tile:?}");
        }
    }
    assert!(here == there);
    check(&written, &built.tiles).unwrap();
    // The same file every time.
    assert!(written == write(&built.tiles, NOTICE).unwrap());
    // It says where the map comes from, and nobody can leave that out.
    let file = File::new(&written.file, LIMIT).unwrap();
    assert_eq!((file.notice, file.steps(14)), (NOTICE, 32.0));
    let longest = "\u{a9}".repeat(500);
    assert_eq!(File::new(&write(&built.tiles, &longest).unwrap().file, LIMIT).unwrap().notice, longest);
    for notice in ["", "  ", "two\nlines", "\u{202e}ti si esohw", &(longest + "!")] {
        assert!(write(&built.tiles, notice).is_err(), "{notice:?}");
    }
    // And everybody is where he is said to be.
    let mut room = Room::of(&file.size);
    for (tile, mut solids) in file.tiles() {
        let mut here: Vec<Vec<Facts>> = Vec::new();
        while let Some(next) = solids.next(&mut room).unwrap() {
            if !next.joined {
                here.push(Vec::new());
            }
            here.last_mut().unwrap().push(facts(&next.solid));
        }
        let own = |id: &Id| built.tiles[&tile].iter().find(|building| building.id == *id).unwrap();
        let there = written.ids[&tile].iter().map(|id| own(id).solids.iter().map(|solid| facts(&solid.view())).collect::<Vec<_>>());
        assert!(there.eq(here), "{tile:?}");
    }

    // There was something of everything.
    let roofs = &built.counts.roofs;
    assert!(Kind::ALL.iter().all(|kind| *kind == Kind::Flat || roofs[*kind as usize] > 40), "{roofs:?}");
    let solids = || built.tiles.values().flatten().flat_map(|building| &building.solids);
    let levels: Vec<usize> = (10..=14).map(|level| built.tiles.keys().filter(|tile| tile.level == level).count()).collect();
    let (joined, holes) =
        (built.tiles.values().flatten().filter(|b| b.solids.len() > 1).count(), solids().filter(|s| s.ends.len() > 1).count());
    assert!(levels[4] > 150 && levels[..4].iter().all(|n| *n > 2) && joined > 150 && holes > 150, "{levels:?} {joined} {holes}");
    // (Some are as high as others that do not say it, but because they do.)
    let guessed = solids().filter(|solid| solid.guessed).count();
    assert!(guessed > 150 && solids().count() > 2 * guessed, "{guessed} guessed");
}

/// The sum at the end of a file.
fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), |s, _| if s & 1 == 1 { s >> 1 ^ 0xedb8_8320 } else { s >> 1 }))
}

/// A check that misses something is worse than none.
#[test]
fn e2e_a_file_with_anything_else_in_it_is_noticed() {
    let (mut rng, mut map) = (Rng(82), Map::default());
    places_off_the_poles()[..8].iter().enumerate().for_each(|(i, place)| town(&mut rng, &mut map, *place, i));
    let built = read(&map).tiles;
    let written = write(&built, NOTICE).unwrap();
    assert_eq!(check(&written, &built), Ok(()));
    let Written { file, ids } = &written;
    assert!(check(&Written { file: file[..file.len() - 1].to_vec(), ids: ids.clone() }, &built).is_err());
    let mut changed = 0;
    let mut change = |what: &str, with: &dyn Fn(&mut Solid) -> bool| {
        for tile in built.keys() {
            for (building, solid) in built[tile].iter().enumerate().flat_map(|(i, b)| (0..b.solids.len()).map(move |k| (i, k))) {
                let mut other = built.clone();
                if with(&mut other.get_mut(tile).unwrap()[building].solids[solid]) {
                    changed += 1;
                    assert!(check(&written, &other).is_err(), "{what}: solid {solid} of building {building} in {tile:?}");
                }
            }
        }
    };
    change("a corner beside its place", &|solid| {
        solid.corners[1][0] += 1;
        true
    });
    change("another height", &|solid| {
        solid.top += 1;
        true
    });
    change("another beginning", &|solid| {
        solid.bottom += 1;
        true
    });
    change("a guess that is none, or none that is one", &|solid| {
        solid.guessed ^= true;
        true
    });
    change("another height of a wall", &|solid| solid.roof.rises.last_mut().map(|rise| *rise += 1).is_some());
    change("another place of a node", &|solid| solid.roof.nodes.last_mut().map(|node| node[2] += 1).is_some());
    change("another way to look", &|solid| solid.roof.normals.last_mut().map(|looks| looks[0] ^= 1).is_some());
    change("another face", &|solid| {
        solid.roof.ways.reverse();
        !solid.roof.ways.is_empty()
    });
    change("one hole less", &|solid| {
        solid.ends.pop();
        solid.corners.truncate(solid.ends.last().copied().unwrap_or(0).into());
        !solid.ends.is_empty()
    });
    assert!(changed > 200, "{changed} changes");
    // And what is not there at all, or belongs together. (In the tile with the most of them. It was the
    // first tile, which has only one.)
    let (tile, _) = built.iter().map(|(tile, here)| (*tile, here.len())).max_by_key(|(_, n)| *n).unwrap();
    for i in 0..built[&tile].len() {
        let mut other = built.clone();
        let gone = other.get_mut(&tile).unwrap().remove(i);
        let without = write(&other, NOTICE).unwrap();
        assert!(check(&written, &other).is_err(), "without {gone:?}");
        assert!(check(&without, &built).is_err(), "without {gone:?}");
        // Also if the list says that it is there. Or if it is there, and neither the list nor anybody
        // else says so.
        let silent = Written { file: written.file.clone(), ids: without.ids.clone() };
        assert!(check(&silent, &other).is_err(), "with {gone:?}");
        assert!(check(&Written { ids: ids.clone(), ..without }, &built).is_err(), "without {gone:?}");
    }
    for tile in built.keys() {
        let mut other = built.clone();
        other.remove(tile);
        assert!(check(&written, &other).is_err() && check(&write(&other, NOTICE).unwrap(), &built).is_err(), "without {tile:?}");
    }
    // Somebody is said to be where another one is, or twice, or not at all. (Once nobody asked, and
    // the list was not there.)
    let changes: [fn(&mut Vec<Id>); 4] = [|ids| ids.swap(0, 1), |ids| ids[1] = ids[0], |ids| _ = ids.pop(), Vec::clear];
    for (i, change) in changes.iter().enumerate() {
        let mut other = written.clone();
        change(other.ids.get_mut(&tile).unwrap());
        assert!(check(&other, &built).is_err(), "{i}");
    }
    // A head that says more than there is would make every reader reserve it.
    for at in 0..6 {
        let mut other = written.clone();
        let end = other.file.len() - 4;
        let place = HEAD + 2 * at;
        let size = u16::from_le_bytes([other.file[place], other.file[place + 1]]) + 1;
        other.file[place..place + 2].copy_from_slice(&size.to_le_bytes());
        let sum = crc32(&other.file[..end]);
        other.file[end..].copy_from_slice(&sum.to_le_bytes());
        assert!(File::new(&other.file, LIMIT).is_ok() && check(&other, &built).is_err(), "number {at}");
    }
    let mut apart = built.clone();
    for here in apart.values_mut() {
        let alone = |building: &Building| {
            building.solids.iter().map(|solid| Building { solids: vec![solid.clone()], ..*building }).collect::<Vec<_>>()
        };
        *here = here.iter().flat_map(alone).collect();
    }
    assert!(check(&written, &apart).is_err() && check(&write(&apart, NOTICE).unwrap(), &built).is_err());
    // (There several have one id, and that is noticed before anything else.) One building of several solids
    // is written, and as many buildings are meant that look like them: nothing else is wrong.
    let mut all = built.iter().flat_map(|(tile, here)| here.iter().map(|building| (*tile, building)));
    let (tile, whole) = all.find(|(_, building)| building.solids.len() > 1).unwrap();
    let file = write(&BTreeMap::from([(tile, vec![whole.clone()])]), NOTICE).unwrap().file;
    let alone = |(i, solid): (usize, &Solid)| Building { id: Id::Way(i as i64), solids: vec![solid.clone()] };
    let meant: Vec<Building> = whole.solids.iter().enumerate().map(alone).collect();
    let ids = BTreeMap::from([(tile, meant.iter().map(|building| building.id).collect())]);
    assert!(check(&Written { file, ids }, &BTreeMap::from([(tile, meant)])).is_err(), "{whole:?}");
}

/// `n` houses along streets no farther than `reach` metres from a place, with four corners or six, as
/// most of the world has them. In a terrace each shares a wall with the next.
fn village(rng: &mut Rng, map: &mut Map, (around, reach): (Place, f64), n: usize, terraces: bool) {
    let metres = Metres::around(around);
    let mut left = n;
    while left > 0 {
        let houses = left.min(rng.range(3.0, 14.0) as usize);
        left -= houses;
        // (A street is no longer than 80 m to both sides of its middle.)
        let (sin, cos) = rng.range(0.0, 6.3).sin_cos();
        let from = [0; 2].map(|_| (reach - 80.0) / 2f64.sqrt() * rng.range(-1.0, 1.0));
        let along = 5.0 * houses as f64;
        let place = |[x, y]: [f64; 2]| metres.place([from[0] + cos * (x - along) - sin * y, from[1] + sin * (x - along) + cos * y]);
        if terraces {
            let [wide, deep] = [rng.range(5.0, 8.0), rng.range(8.0, 12.0)];
            let walls: Vec<[i64; 2]> = (0..=houses).map(|i| [0.0, deep].map(|y| map.node(place([wide * i as f64, y])))).collect();
            for two in walls.windows(2) {
                let [[a, d], [b, c]] = [two[0], two[1]];
                map.way(&[a, b, c, d, a], &[("building", "terrace")]);
            }
            continue;
        }
        for i in 0..houses {
            let side = if i % 2 == 0 { 1.0 } else { -1.0 };
            let at = [10.0 * i as f64, side * rng.range(12.0, 16.0)];
            let [w, h] = [rng.range(7.0, 14.0), rng.range(6.0, 11.0)];
            let ring = match rng.unit() < 0.25 {
                true => {
                    let [p, q] = [w * rng.range(0.3, 0.7), h * rng.range(0.3, 0.7)];
                    vec![[0.0, 0.0], [w, 0.0], [w, q], [p, q], [p, h], [0.0, h]]
                }
                false => vec![[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]],
            };
            let ring: Vec<Place> = ring.iter().map(|[x, y]| place([x + at[0], y + at[1]])).collect();
            map.ring(&ring, &[("building", "yes")]);
        }
    }
}

#[test]
fn e2e_a_house_takes_eight_bytes() {
    // Whether a tile has ten or a thousand. In a terrace it takes less.
    // The middles of tiles all over the Earth, and how far it is from there to the sides.
    let middle = |place: Place| {
        let tile = Tile::seen(to_unit(geodetic_to_ecef(place.geodetic(0.0))), 14).0;
        let [own, a, b] = [tile, Tile { x: tile.x ^ 1, ..tile }, Tile { y: tile.y ^ 1, ..tile }].map(|tile| Plane::of(tile).origin);
        let middle = ecef_to_geodetic(own);
        let middle = Place::from_degrees(middle.lat.to_degrees(), middle.lon.to_degrees()).unwrap();
        (middle, 0.5 * (a - own).length().min((b - own).length()))
    };
    let middles: Vec<(Place, f64)> = places_off_the_poles().into_iter().map(middle).collect();
    for (n, tiles, terraces, most) in [(10, 180, false, 8.5), (1000, 6, false, 8.5), (300, 20, true, 4.5)] {
        let (mut rng, mut map) = (Rng(83), Map::default());
        // (Where there are a thousand there is room for them.)
        let large = middles.iter().filter(|(_, reach)| n < 100 || *reach > 300.0);
        large.take(tiles).for_each(|middle| village(&mut rng, &mut map, *middle, n, terraces));
        let built = read(&map);
        let file = write(&built.tiles, NOTICE).unwrap().file;
        let houses = built.tiles.values().map(Vec::len).sum::<usize>();
        assert_eq!((built.counts.said, houses, built.tiles.len()), ((n * tiles) as u32, n * tiles, tiles));
        // Without what says where the tiles are.
        let each = (file.len() - HEAD - 6 * 2 - 4 - 14 * tiles - 4) as f64 / houses as f64;
        println!("{houses} houses in {tiles} tiles: {each:.2} bytes each, {:.2} with all heads", file.len() as f64 / houses as f64);
        assert!(each < most, "{each} bytes a house, {n} in a tile");
    }
}

#[test]
fn e2e_a_tile_begins_with_what_is_seen_from_afar() {
    let (mut rng, mut map) = (Rng(84), Map::default());
    let metres = Metres::around(Place::from_degrees(47.0, 8.0).unwrap());
    let n = 40;
    for i in 0..n * n {
        // On a grid, and mapped in no order.
        let k = (i * 617) % (n * n);
        let at = [k % n, k / n].map(|at| 12.0 * at as f64);
        let size = [3.0, 3.5, 5.0, 11.0][(rng.unit().powi(2) * 4.0) as usize];
        // (Some are a little higher than they are wide, and count by that. Once all towers were so
        // high that a quarter of it would have been enough to be among the first.)
        let height = ["3", "3", "3", "3", "3", "3", "3", "10", "20", "70"][(rng.unit() * 10.0) as usize];
        let ring = [[0.0, 0.0], [size, 0.0], [size, size], [0.0, size]].map(|p| metres.place([p[0] + at[0], p[1] + at[1]]));
        map.ring(&ring, &[("building", "yes"), ("height", height)]);
    }
    let built = read(&map);
    let file = write(&built.tiles, NOTICE).unwrap().file;
    let file = File::new(&file, LIMIT).unwrap();
    let mut room = Room::of(&file.size);
    let mut classes = 0;
    for (tile, mut solids) in file.tiles() {
        // How large each is, and where its middle is.
        let mut all: Vec<(f64, [f64; 2])> = Vec::new();
        while let Some(next) = solids.next(&mut room).unwrap() {
            let shell = Shell::of(&Solid::from(&next), 0);
            let high = f64::from(next.solid.top);
            let side = (shell.volume() as f64 / 6.0 / high).sqrt();
            let middle = [0, 1].map(|axis| next.solid.corners.iter().map(|p| f64::from(p[axis])).sum::<f64>() / 4.0);
            all.push((side.max(high).log2().floor(), middle));
        }
        assert!(all.windows(2).all(|two| two[0].0 >= two[1].0), "{tile:?}: the larger ones come first");
        // Of those that are as large the next one is near. Whoever goes through n places in a
        // square one after the other as they come goes half of its side each time.
        for class in all.chunk_by(|a, b| a.0 == b.0).filter(|class| class.len() > 50) {
            let far = |two: &[(f64, [f64; 2])]| (two[1].1[0] - two[0].1[0]).hypot(two[1].1[1] - two[0].1[1]);
            let way: f64 = class.windows(2).map(far).sum();
            let reach = |axis: usize| {
                let at = |least: f64, sign: f64| class.iter().map(|(_, p)| sign * p[axis]).fold(least, f64::min);
                -at(f64::INFINITY, -1.0) - at(f64::INFINITY, 1.0)
            };
            let short = (class.len() as f64 * reach(0) * reach(1)).sqrt();
            assert!(way < 1.5 * short, "{tile:?}: {} houses, {way} steps instead of {short}", class.len());
            classes += 1;
        }
    }
    assert!(classes >= 4, "{classes}");
}

/// How large a building is goes by all that belongs to it: its roof, its tower and all its parts.
#[test]
fn e2e_what_is_large_in_any_way_comes_first() {
    // (In the middle of a tile.)
    let metres = Metres::around(Place::from_degrees(0.0105, 0.0105).unwrap());
    let mut map = Map::default();
    let mut put = |key: &str, [x, y, size]: [f64; 3], tags: Tags| {
        let ring = [[0.0, 0.0], [size, 0.0], [size, size], [0.0, size]].map(|p| metres.place([p[0] + x, p[1] + y]));
        map.ring(&ring, &[&[(key, "yes")], tags].concat())
    };
    // Smaller than 16 m, though its side is longer than those of the others.
    put("building", [0.0, 0.0, 15.0], &[("height", "2")]);
    // Smaller than 32 m: a block, and four parts of 12 by 12 m, which are all of a hall.
    put("building", [200.0, 0.0, 12.0], &[("height", "20")]);
    put("building", [50.0, 0.0, 24.0], &[("height", "3")]);
    for [x, y] in [[50.0, 0.0], [62.0, 0.0], [50.0, 12.0], [62.0, 12.0]] {
        put("building:part", [x, y, 12.0], &[("height", "3")]);
    }
    // Smaller than 64 m: a tent of 60 m, which has no walls at all. (It came after the block until a
    // reviewer looked.)
    put("building", [100.0, 0.0, 12.0], &[("height", "60"), ("roof:shape", "pyramidal"), ("roof:height", "60")]);
    // Larger than that: a tower of 70 m in something low.
    put("building", [150.0, 0.0, 10.0], &[("height", "4")]);
    put("building:part", [152.0, 2.0, 4.0], &[("height", "70")]);
    let built = read(&map);
    assert_eq!((built.tiles.len(), built.counts.covered), (1, 1));
    let file = write(&built.tiles, NOTICE).unwrap().file;
    let file = File::new(&file, LIMIT).unwrap();
    let mut room = Room::of(&file.size);
    // How high each building is, in the order of the file.
    let mut heights: Vec<f64> = Vec::new();
    let (_, mut solids) = file.tiles().next().unwrap();
    while let Some(next) = solids.next(&mut room).unwrap() {
        let shell = Shell::of(&Solid::from(&next), 0);
        let high = shell.triangles.iter().flatten().map(|p| p[2]).max().unwrap() as f64 / 32.0;
        match heights.last_mut() {
            Some(last) if next.joined => *last = last.max(high),
            _ => heights.push(high),
        }
    }
    // (The block and the hall are in one class. Which of them is first says where they are.)
    heights[2..4].sort_by(f64::total_cmp);
    assert_eq!(heights, [70.0, 60.0, 3.0, 20.0, 2.0]);
}

#[test]
fn e2e_a_device_makes_meshes_of_a_file_without_allocating() {
    let (mut rng, mut map) = (Rng(85), Map::default());
    let places = places_off_the_poles();
    places[..60].iter().enumerate().for_each(|(i, place)| town(&mut rng, &mut map, *place, i));
    let built = read(&map);
    let file = write(&built.tiles, NOTICE).unwrap().file;
    let file = File::new(&file, LIMIT).unwrap();
    let mut room = Room::of(&file.size);
    let (mut vertices, mut indices) = (vec![Vertex::default(); 1 << 16], vec![0; 1 << 19]);
    let mut links = vec![Link::default(); file.size.links()];
    let mut volumes: Vec<(Tile, i128)> = Vec::with_capacity(built.tiles.len());
    let scope = AllocScope::begin();
    for (tile, mut solids) in file.tiles() {
        let mut mesh = Mesh::new(&mut vertices, &mut indices);
        while let Some(next) = solids.next(&mut room).unwrap() {
            mesh.add(&next.solid, 0, true, &mut links).unwrap();
        }
        // Six times what is in all of them.
        let corner = |i: u16| mesh.vertices()[usize::from(i)].at.map(i128::from);
        let part = |three: &[u16]| {
            let [a, b, c] = [corner(three[0]), corner(three[1]), corner(three[2])];
            a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2]) + a[2] * (b[0] * c[1] - b[1] * c[0])
        };
        let all = mesh.indices().chunks_exact(3).chain(mesh.curved().chunks_exact(3)).map(part).sum();
        volumes.push((tile, all));
    }
    assert_eq!(scope.allocs(), 0);
    // As much as there is on the map. (Where a face is not quite flat it depends on the corner with
    // which its way begins how it is cut. That is a centimetre of its height.)
    for ((tile, volume), (other, here)) in volumes.into_iter().zip(&built.tiles) {
        let each = here.iter().flat_map(|building| &building.solids).map(|solid| Shell::of(solid, 0).volume());
        let expected: i128 = each.sum();
        let metre = 6.0 * steps(tile.level).powi(3);
        let [volume, expected] = [volume, expected].map(|n| n as f64 / metre);
        assert!(tile == *other && (volume - expected).abs() < 1e-3 * expected, "{tile:?}: {volume} m3 instead of {expected}");
    }
}
