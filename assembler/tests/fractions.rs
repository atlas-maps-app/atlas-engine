//! Outlines in tiles against the same ones cut in another way: ring by ring and level by level, in
//! fractions of a step, and rounded once, at the very end. So were all files made before a tile could be
//! made alone. The assembler rounds twice, first to whole units on the faces, and begins with the tiles
//! of the last level. That may move a corner to the step beside it, or leave another one out. Here it
//! is counted how often it does, and held that it does no more than that.
#![forbid(unsafe_code)]

use atlas_assembler::mosaic_of;
use atlas_geo::cube::{self, Tile};
use atlas_geo::mosaic::{Corner, Mosaic, STEPS};
use atlas_geo::{Geodetic, Place, WGS84_A, geodetic_to_ecef};
use atlas_math::DVec3;
use std::collections::HashMap;

/// Natural Earth's land for maps at 1:110 million, public domain.
const LAND: &[u8] = include_bytes!("data/ne_110m_land.zip");
const SIDE: f64 = STEPS as f64;

/// On a face, from its middle.
type Point = [f64; 2];

/// Ways over the map, each from an end of the map to an end of the map, joined where maps end but the land
/// does not. Whoever goes along that end goes along no coast.
fn coasts<'a>(rings: impl Iterator<Item = &'a [Place]>) -> Vec<Vec<Place>> {
    let is_end = |a: i32, b: i32, end: i32| a == b && a.abs() == end * Place::DEGREE;
    let is_coast = |a: Place, b: Place| !is_end(a.lon(), b.lon(), 180) && !is_end(a.lat(), b.lat(), 90);
    let (mut coasts, mut open): (Vec<Vec<Place>>, Vec<Vec<Place>>) = (Vec::new(), Vec::new());
    for ring in rings {
        let after = |i: usize| ring[(i + 1) % ring.len()];
        let Some(first) = (0..ring.len()).find(|i| !is_coast(ring[*i], after(*i))) else {
            coasts.push(ring.iter().chain(&ring[..1]).copied().collect());
            continue;
        };
        for i in (0..ring.len()).map(|i| (first + i) % ring.len()).filter(|i| is_coast(ring[*i], after(*i))) {
            match open.last_mut().filter(|way| way[way.len() - 1] == ring[i]) {
                Some(way) => way.push(after(i)),
                None => open.push(vec![ring[i], after(i)]),
            }
        }
    }
    // Where one ends at one end of the map another one begins at the other end. (In this land one of them is
    // 14 metres farther north there.)
    let is_there = |a: Place, b: Place| (a.lat() - b.lat()).abs() < Place::DEGREE / 1000;
    while let Some(mut way) = open.pop() {
        while !is_there(way[0], way[way.len() - 1]) {
            let next = open.iter().position(|next| is_there(next[0], way[way.len() - 1])).expect("land that goes on");
            way.extend(open.swap_remove(next));
        }
        coasts.push(way);
    }
    coasts
}

/// A way on the globe: 5 mm at most from the straight one on the map, as `docs/parts/assembler.md` says.
fn over_the_globe(way: &[Place]) -> Vec<DVec3> {
    let mut points = Vec::new();
    for two in way.windows(2) {
        let [a, b] = [two[0], two[1]].map(|p| [p.lat(), p.lon()].map(|steps| f64::from(steps) / f64::from(Place::DEGREE)));
        let [north, east] = [b[0] - a[0], b[1] - a[1]].map(f64::to_radians);
        if east.abs() > 6.0 {
            // From one end of the map to the other: it is the same place, or almost.
            if a[0] != b[0] {
                points.push(cube::to_unit(geodetic_to_ecef(Geodetic::from_degrees(a[0], a[1], 0.0))));
            }
            continue;
        }
        let [far, near] =
            [a[0].abs().max(b[0].abs()), if a[0] * b[0] > 0.0 { a[0].abs().min(b[0].abs()) } else { 0.0 }].map(f64::to_radians);
        let long = north.hypot(east * near.cos());
        let off = east.abs() * far.sin() * (long + north * north / long) / 8.0;
        let parts = (off / (0.005 / WGS84_A)).sqrt().max((b[0] - a[0]).abs().max((b[1] - a[1]).abs()) / 10.0).ceil().max(1.0);
        let at = |t: f64| cube::to_unit(geodetic_to_ecef(Geodetic::from_degrees(a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1]), 0.0)));
        points.extend((0..parts as u32).map(|part| at(f64::from(part) / parts)));
    }
    points
}

/// A ring in parts, each on one face, from -1 to 1. (None of these goes through a corner of the cube.)
fn on_faces(ring: &[DVec3]) -> Vec<(u8, Vec<Point>)> {
    let on = |face: u8, p: DVec3| {
        let q = cube::to_face(face, p);
        [q.x / q.z, q.y / q.z]
    };
    let first = (0..ring.len()).find(|i| cube::face_of(ring[*i]) != cube::face_of(ring[(i + ring.len() - 1) % ring.len()])).unwrap_or(0);
    let mut parts: Vec<(u8, Vec<Point>)> = Vec::new();
    for i in 0..=ring.len() {
        let p = ring[(first + i) % ring.len()];
        let face = cube::face_of(p);
        match parts.last_mut() {
            Some((same, part)) if *same == face => part.push(on(face, p)),
            Some((other, part)) => {
                // They meet where the axes that go out of both are as long as each other.
                let q = ring[(first + i - 1) % ring.len()];
                let out = |p: DVec3| cube::to_face(*other, p).z - cube::to_face(face, p).z;
                let edge = q + (p - q) * (out(q) / (out(q) - out(p)));
                part.push(on(*other, edge));
                if i == ring.len() {
                    parts[0].1.insert(0, on(face, edge));
                } else {
                    parts.push((face, vec![on(face, edge), on(face, p)]));
                }
            }
            None => parts.push((face, vec![on(face, p)])),
        }
    }
    parts
}

/// Cuts a part at the borders of the tiles of a level. In steps from the middle of the face.
fn in_tiles(face: u8, part: &[Point], level: u8) -> Vec<(Tile, Vec<Point>)> {
    let half = SIDE * 0.5 * f64::from(level).exp2();
    let tile = |a: Point, b: Point| {
        let at = |axis: usize| (((a[axis] + b[axis]) * 0.5 + half) / SIDE).floor().clamp(0.0, 2.0 * half / SIDE - 1.0) as u32;
        Tile { level, face, x: at(0), y: at(1) }
    };
    let mut chains: Vec<(Tile, Vec<Point>)> = Vec::new();
    for two in part.windows(2) {
        let [a, b] = [two[0], two[1]].map(|p| p.map(|at| at * half));
        let mut cuts = vec![(1.0, b)];
        for axis in 0..2 {
            let (low, high) = (a[axis].min(b[axis]), a[axis].max(b[axis]));
            let mut border = (((low + half) / SIDE).floor() + 1.0) * SIDE - half;
            while border < high {
                let t = (border - a[axis]) / (b[axis] - a[axis]);
                let mut cut = [0, 1].map(|axis| a[axis] + t * (b[axis] - a[axis]));
                cut[axis] = border;
                cuts.push((t, cut));
                border += SIDE;
            }
        }
        cuts.sort_by(|p, q| p.0.total_cmp(&q.0));
        let mut from = a;
        for (_, to) in cuts.into_iter().filter(|(_, to)| *to != a) {
            let tile = tile(from, to);
            match chains.last_mut() {
                Some((same, chain)) if *same == tile => chain.push(to),
                _ => chains.push((tile, vec![from, to])),
            }
            from = to;
        }
    }
    if part[0] == part[part.len() - 1] && chains.len() > 1 && chains[0].0 == chains[chains.len() - 1].0 {
        let (_, last) = chains.pop().unwrap();
        chains[0].1.splice(..1, last);
    }
    chains
}

fn twice_area(chain: &[Point]) -> f64 {
    let [x, y] = chain[0];
    chain.windows(2).map(|two| (two[0][0] - x) * (two[1][1] - y) - (two[1][0] - x) * (two[0][1] - y)).sum()
}

/// The corners without which some part of a chain would be farther than `most` beside what is left.
fn needed(chain: &[Point], most: f64, needed: &mut Vec<Point>) {
    let (a, b) = (chain[0], chain[chain.len() - 1]);
    let way = [b[0] - a[0], b[1] - a[1]];
    let long = way[0] * way[0] + way[1] * way[1];
    let far = |p: &Point| {
        let p = [p[0] - a[0], p[1] - a[1]];
        let t = if long > 0.0 { ((p[0] * way[0] + p[1] * way[1]) / long).clamp(0.0, 1.0) } else { 0.0 };
        (p[0] - t * way[0]).hypot(p[1] - t * way[1])
    };
    let worst = (1..chain.len() - 1).rev().max_by(|i, j| far(&chain[*i]).total_cmp(&far(&chain[*j])));
    match worst.filter(|i| far(&chain[*i]) > most) {
        Some(i) => {
            self::needed(&chain[..=i], most, needed);
            self::needed(&chain[i..], most, needed);
        }
        None => needed.push(b),
    }
}

/// What is drawn of a chain: with fewer corners, up to 4 steps beside it, on whole steps. An island that is
/// large enough to be drawn keeps half of its size.
fn drawn(tile: Tile, chain: &[Point]) -> Option<Vec<Corner>> {
    let half = SIDE * 0.5 * f64::from(tile.level).exp2();
    let is_ring = chain[0] == chain[chain.len() - 1];
    let mut most = 4.0;
    loop {
        let mut corners = vec![chain[0]];
        if is_ring {
            let far = |i: &usize| (chain[*i][0] - chain[0][0]).hypot(chain[*i][1] - chain[0][1]);
            let farthest = (0..chain.len() - 1).max_by(|i, j| far(i).total_cmp(&far(j))).unwrap();
            needed(&chain[..=farthest], most, &mut corners);
            needed(&chain[farthest..], most, &mut corners);
        } else {
            needed(chain, most, &mut corners);
        }
        let step = |at: f64, tile: u32| (at.round() + half - f64::from(tile) * SIDE).clamp(0.0, SIDE) as u16;
        let mut corners: Vec<Corner> = corners.iter().map(|[x, y]| [step(*x, tile.x), step(*y, tile.y)]).collect();
        corners.dedup();
        let is_something = corners.len() > if corners[0] == corners[corners.len() - 1] { 3 } else { 1 };
        let rounded: Vec<Point> = corners.iter().map(|corner| corner.map(f64::from)).collect();
        if !is_ring || most < 0.1 || (is_something && twice_area(&rounded).abs() > 0.5 * twice_area(chain).abs()) {
            return is_something.then_some(corners);
        }
        most *= 0.5;
    }
}

/// All that is drawn on a level.
fn cut(rings: &[Vec<DVec3>], level: u8) -> HashMap<Tile, Vec<Vec<Corner>>> {
    let half = SIDE * 0.5 * f64::from(level).exp2();
    let mut tiles: HashMap<Tile, Vec<Vec<Corner>>> = HashMap::new();
    for ring in rings {
        let parts = on_faces(ring);
        // What is around less than 19.2 square steps is left out.
        if parts.len() == 1 && twice_area(&parts[0].1).abs() * 0.5 * half * half < 19.2 {
            continue;
        }
        for (face, part) in &parts {
            for (tile, chain) in in_tiles(*face, part, level) {
                tiles.entry(tile).or_default().extend(drawn(tile, &chain));
            }
        }
    }
    tiles
}

/// Steps from a corner to the nearest place on some chains.
fn far(corner: Corner, chains: &[Vec<Corner>]) -> f64 {
    let [x, y] = corner.map(f64::from);
    let far = |two: &[Corner]| {
        let [[ax, ay], [bx, by]] = [two[0], two[1]].map(|corner| corner.map(f64::from));
        let (way, p) = ([bx - ax, by - ay], [x - ax, y - ay]);
        let t = ((p[0] * way[0] + p[1] * way[1]) / (way[0] * way[0] + way[1] * way[1])).clamp(0.0, 1.0);
        (p[0] - t * way[0]).hypot(p[1] - t * way[1])
    };
    chains.iter().flat_map(|chain| chain.windows(2)).map(far).fold(f64::INFINITY, f64::min)
}

/// How many tiles with outlines there are, how many of them have the same ones to the last corner, and the
/// others another number of them.
fn count(mosaic: &Mosaic, rings: &[Vec<DVec3>]) -> [usize; 3] {
    let mut count = [0; 3];
    for level in 0..mosaic.levels() {
        let mut cut = cut(rings, level);
        for (i, piece) in mosaic.pieces().iter().enumerate().filter(|(_, piece)| piece.tile.level == level) {
            let mut is: Vec<Vec<Corner>> = mosaic.chains(i).map(<[_]>::to_vec).collect();
            let mut should = cut.remove(&piece.tile).unwrap_or_default();
            if is.is_empty() && should.is_empty() {
                continue;
            }
            is.sort_unstable();
            should.sort_unstable();
            count[0] += 1;
            count[1] += usize::from(is == should);
            count[2] += usize::from(is.len() != should.len());
            if is.len() == should.len() {
                // Each is 4 steps from the outline at most, and half a step each way.
                let most = 2.0 * (4.0 + 0.5f64.sqrt());
                for (these, those) in [(&is, &should), (&should, &is)] {
                    assert!(these.iter().flatten().all(|corner| far(*corner, those) < most), "{:?}: {is:?}, not {should:?}", piece.tile);
                }
            }
        }
        assert!(cut.values().all(Vec::is_empty), "outlines in tiles that are not there");
    }
    count
}

#[test]
fn the_land_is_as_it_was_but_for_a_few_corners() {
    let file = atlas_gate::unzip(LAND, "ne_110m_land.shp", 1 << 20).unwrap();
    let land = atlas_gate::shapefile_areas(&file).unwrap();
    let ids: Vec<u64> = (0..land.len() as u64).collect();
    let mosaic = mosaic_of(None, &land, &ids, 7).unwrap();
    // In a shapefile land is on the right of its coasts. Here it is on their left, and each begins where it is
    // farthest south.
    let turned = |ring: &[Place]| -> Vec<Place> {
        let mut ring: Vec<Place> = ring.iter().rev().copied().collect();
        let first = (0..ring.len()).min_by_key(|i| ring[*i]).expect("a ring");
        ring.rotate_left(first);
        ring
    };
    let turned: Vec<Vec<Place>> = land.rings().map(turned).collect();
    let rings: Vec<Vec<DVec3>> = coasts(turned.iter().map(Vec::as_slice)).iter().map(|coast| over_the_globe(coast)).collect();
    let [all, same, other] = count(&mosaic, &rings);
    // (120 tiles have another corner somewhere.)
    assert!(all == 4242 && same >= 4100 && other == 0, "{same} of {all} tiles are the same, and {other} have other outlines");
}
