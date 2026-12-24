//! Buildings as somebody sees them (`e2e::eye`): held against closed forms, and then the meshes that
//! a device makes against that.
#![forbid(unsafe_code)]

use atlas_assembler::buildings::write;
use atlas_buildings::{Link, Mesh, Roof, Solid, Vertex, steps};
use atlas_camera::Camera;
use atlas_frame::View;
use atlas_gate::buildings::{File, Room};
use atlas_geo::cube::{Tile, to_unit};
use atlas_geo::{Place, Plane, geodetic_to_ecef, ray_ellipsoid};
use atlas_math::DVec3;
use e2e::Rng;
use e2e::buildings::{LIMIT, Metres, NOTICE, all, direction, in_tile, places_off_the_poles, read, round, winged};
use e2e::eye::{Seen, Town, What};
use e2e::osm::Map;
use e2e::reference::pixel_ray;

const UP: DVec3 = DVec3::new(0.0, 0.0, 1.0);

fn tile(rng: &mut Rng) -> Tile {
    let [x, y] = [0; 2].map(|_| (rng.unit() * 16_384.0) as u32);
    Tile { level: 14, face: (rng.unit() * 6.0) as u8, x, y }
}

/// Up to so far away, along each axis.
fn around(rng: &mut Rng, far: f64) -> DVec3 {
    DVec3::new(rng.range(-far, far), rng.range(-far, far), rng.range(-far, far))
}

/// A direction in a tile, in those of the whole Earth.
fn turned(plane: &Plane, p: DVec3) -> DVec3 {
    plane.east * p.x + plane.north * p.y + plane.up * p.z
}

fn degrees(a: DVec3, b: DVec3) -> f64 {
    a.cross(b).length().atan2(a.dot(b)).to_degrees()
}

/// What lies behind some planes: a place on each, the way out of it there, and what it is.
type Piece = Vec<(DVec3, DVec3, What)>;

/// Where a ray comes into a piece: it is in there from where it is behind the last plane that it
/// comes to until it leaves by the first.
fn met(piece: &Piece, from: DVec3, way: DVec3) -> Option<(f64, DVec3, What)> {
    let (mut first, mut last) = (None, f64::INFINITY);
    for (at, out, what) in piece {
        let (speed, far) = (way.dot(*out), (*at - from).dot(*out));
        if speed < 0.0 {
            if first.is_none_or(|(first, _, _)| far / speed > first) {
                first = Some((far / speed, *out, *what));
            }
        } else if speed > 0.0 {
            last = last.min(far / speed);
        } else if far < 0.0 {
            return None;
        }
    }
    first.filter(|(first, _, _)| *first < last && *first > 0.0)
}

/// What has these corners from one height to another, or up to planes through three points each.
fn piece(corners: &[[i32; 2]], bottom: i32, top: i32, planes: &[[[i32; 3]; 3]]) -> Piece {
    let point = |p: [i32; 3]| DVec3::new(p[0].into(), p[1].into(), p[2].into()) * (1.0 / 32.0);
    let mut piece: Piece = vec![(point([0, 0, bottom]), -UP, What::Floor), (point([0, 0, top]), UP, What::Roof)];
    for (i, [x, y]) in corners.iter().enumerate() {
        let [to_x, to_y] = corners[(i + 1) % corners.len()];
        piece.push((point([*x, *y, 0]), point([to_y - y, x - to_x, 0]).normalize(), What::Wall));
    }
    for three in planes {
        let [a, b, c] = three.map(point);
        piece.push((a, (b - a).cross(c - a).normalize(), What::Roof));
    }
    piece
}

#[test]
fn e2e_an_eye_sees_a_house_where_its_planes_are() {
    let block = |x: i32, y: i32, w: i32, h: i32| [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    fn narrow(corners: &[[i32; 2]]) -> Vec<[i16; 2]> {
        corners.iter().map(|p| p.map(|at| at as i16)).collect()
    }
    // A house of 12 by 8 m, with walls of 6 m.
    let house = block(-100, 200, 384, 256);
    let own = narrow(&house);
    let (west, east, middle) = (-100, 284, 328);
    // With the ends of a ridge as corners.
    let with_ends = [own[0], own[1], [east as i16, middle as i16], own[2], own[3], [west as i16, middle as i16]];
    let at = |i: usize, z: i32| [house[i][0], house[i][1], z];
    let (ridge, hip) = ([[west, middle, 292], [east, middle, 292]], [[west + 128, middle, 292], [east - 128, middle, 292]]);
    let top = [[92, middle, 292]; 2];
    let sides = |[a, b]: [[i32; 3]; 2]| [[at(0, 192), at(1, 192), b], [at(2, 192), at(3, 192), a]];
    let hips = |[a, b]: [[i32; 3]; 2]| [&sides([a, b])[..], &[[at(1, 192), at(2, 192), b], [at(3, 192), at(0, 192), a]]].concat();
    let below = |planes: &[[[i32; 3]; 3]]| vec![piece(&house, 0, 10_000, planes)];

    let nodes = |points: &[[i32; 3]]| points.iter().map(|p| [p[0] as i16, p[1] as i16, (p[2] - 192) as i16]).collect::<Vec<_>>();
    let (hip_nodes, top_node) = (nodes(&hip), nodes(&top[..1]));
    let yard = [narrow(&block(0, 0, 900, 700)), narrow(&[[200, 300], [200, 500], [400, 500], [400, 300]])].concat();
    let wings = narrow(&[[0, 0], [600, 0], [600, 200], [250, 200], [250, 700], [0, 700]]);
    let row = [block(-100, 200, 200, 256), block(150, 200, 200, 256), block(-100, 500, 500, 100)];
    let in_row = row.map(|corners| narrow(&corners));
    let roof = Roof::default();
    let flat = |corners, ends, bottom, top| Solid { corners, ends, bottom, top, roof };
    let sloped = |corners, ends, roof| Solid { corners, ends, bottom: 0, top: 192, roof };
    // Each solid as it is in a file, and what it is made of.
    type Solids<'a> = Vec<(Solid<'a>, Vec<Piece>)>;
    let houses: Vec<(&str, Solids)> = vec![
        ("flat", vec![(flat(&own, &[4], 0, 192), vec![piece(&house, 0, 192, &[])])]),
        ("on stilts", vec![(flat(&own, &[4], 96, 192), vec![piece(&house, 96, 192, &[])])]),
        (
            "three of them",
            vec![
                (flat(&in_row[0], &[4], 0, 192), vec![piece(&row[0], 0, 192, &[])]),
                (flat(&in_row[1], &[4], 0, 400), vec![piece(&row[1], 0, 400, &[])]),
                (flat(&in_row[2], &[4], 100, 300), vec![piece(&row[2], 100, 300, &[])]),
            ],
        ),
        (
            "with a yard",
            vec![(
                flat(&yard, &[4, 8], 0, 500),
                [block(0, 0, 200, 700), block(400, 0, 500, 700), block(0, 0, 900, 300), block(0, 500, 900, 200)]
                    .map(|part| piece(&part, 0, 500, &[]))
                    .to_vec(),
            )],
        ),
        (
            "with wings",
            vec![(
                flat(&wings, &[6], 0, 300),
                vec![piece(&block(0, 0, 600, 200), 0, 300, &[]), piece(&block(0, 0, 250, 700), 0, 300, &[])],
            )],
        ),
        ("skillion", vec![(sloped(&own, &[4], Roof { rises: &[0, 0, 100, 100], ..roof }), below(&[[at(0, 192), at(1, 192), at(2, 292)]]))]),
        (
            "gabled",
            vec![(
                sloped(
                    &with_ends,
                    &[6],
                    Roof { rises: &[0, 0, 100, 0, 0, 100], ways: &[0, 1, 2, 5, 2, 3, 4, 5], ends: &[4, 8], faces: &[1, 2], ..roof },
                ),
                below(&sides(ridge)),
            )],
        ),
        (
            "hipped",
            vec![(
                sloped(
                    &own,
                    &[4],
                    Roof {
                        nodes: &hip_nodes,
                        ways: &[0, 1, 5, 4, 1, 2, 5, 2, 3, 4, 5, 3, 0, 4],
                        ends: &[4, 7, 11, 14],
                        faces: &[1, 2, 3, 4],
                        ..roof
                    },
                ),
                below(&hips(hip)),
            )],
        ),
        (
            "pyramidal",
            vec![(
                sloped(
                    &own,
                    &[4],
                    Roof {
                        nodes: &top_node,
                        ways: &[0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4],
                        ends: &[3, 6, 9, 12],
                        faces: &[1, 2, 3, 4],
                        ..roof
                    },
                ),
                below(&hips(top)),
            )],
        ),
    ];
    let mut rng = Rng(91);
    for (name, solids) in &houses {
        let (mut hits, mut misses, mut whats) = (vec![0; solids.len()], 0, [0; 3]);
        for _ in 0..20 {
            let tile = tile(&mut rng);
            let (plane, ground) = (Plane::of(tile), rng.range(-3.0, 3.0));
            let mut town = Town::default();
            solids.iter().for_each(|(solid, _)| town.add(tile, ground, solid));
            for _ in 0..500 {
                // From anywhere outside of it, past it or through it.
                let far = [30.0, 60.0, 400.0][(rng.unit() * 3.0) as usize];
                let from = around(&mut rng, 1.0).normalize() * far + DVec3::new(6.0, 10.0, 4.0);
                let way = around(&mut rng, 10.0) + DVec3::new(9.0, 11.0, 5.0) - from;
                // Now and then straight down, or up.
                let way = if rng.unit() < 0.05 { UP * -from.z.signum() } else { way.normalize() };
                let pieces = solids.iter().enumerate().flat_map(|(i, (_, pieces))| pieces.iter().map(move |piece| (i, piece)));
                let first = pieces.filter_map(|(i, piece)| Some((met(piece, from, way)?, i))).min_by(|a, b| a.0.0.total_cmp(&b.0.0));
                let seen = town.seen(plane.to_world(from + UP * ground), turned(&plane, way));
                match (first, seen) {
                    (None, None) => misses += 1,
                    (Some(((far, out, what), i)), Some(seen)) => {
                        assert!((seen.far - far).abs() < 1e-6, "{name}: {} m instead of {far}", seen.far);
                        assert!((seen.looks - turned(&plane, out)).length() < 1e-6, "{name}: {seen:?} does not look to {out:?}");
                        assert_eq!((seen.what, seen.solid), (what, i), "{name}: {seen:?}");
                        whats[what as usize] += 1;
                        hits[i] += 1;
                    }
                    other => panic!("{name}: from {from:?} to {way:?}: {other:?}"),
                }
            }
        }
        println!("{name}: {hits:?} hits, {whats:?} of walls, roofs and floors, {misses} misses");
        let is_enough = hits.iter().all(|hits| *hits > 500) && misses > 1000 && whats.iter().all(|n| *n > 100);
        assert!(is_enough, "{name}: {hits:?} hits, {whats:?} of walls, roofs and floors, {misses} misses");
    }
}

/// Whoever looks just at a ridge sees the face on his own side of it, or past it. (By a rounding the
/// ray is on the other side already when it comes there. Until a reviewer looked at each ray for
/// which this eye and a mesh did not agree, it saw the face behind the ridge, through its back.)
#[test]
fn e2e_an_eye_sees_nothing_from_behind() {
    // A house of 12 by 8 m, with walls of 6 m and a ridge 3 m higher.
    let corners = [[-192, -128], [192, -128], [192, 0], [192, 128], [-192, 128], [-192, 0]];
    let mut rng = Rng(96);
    // Its faces are planes that meet at the ridge. Those of a real one do not, since its corners are
    // whole steps: so there is one with a corner in the north that is a step too high. The plane of that
    // side is a quarter of a step above the ridge at one end, and as much below it at the other one. (In
    // the first one a ray has to pass between two planes that are no farther apart than numbers are
    // exact. That may happen or not, and with this seed it did not.)
    for (bent, least) in [(0, [6000, 1000]), (1, [3000, 500])] {
        let rises = [0, 0, 96, bent, 0, 96];
        let roof = Roof { rises: &rises, ways: &[0, 1, 2, 5, 2, 3, 4, 5], ends: &[4, 8], faces: &[1, 2], ..Roof::default() };
        let solid = Solid { corners: &corners, ends: &[6], bottom: 0, top: 192, roof };
        let (mut roofs, mut past) = (0, 0);
        for _ in 0..100 {
            let tile = tile(&mut rng);
            let plane = Plane::of(tile);
            let mut town = Town::default();
            town.add(tile, 0.0, &solid);
            for _ in 0..100 {
                // From anywhere above the ridge, to a place on it.
                let to = DVec3::new(rng.range(-5.9, 5.9), 0.0, 9.0);
                let from = to + DVec3::new(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.unit()).normalize() * 50.0;
                let way = turned(&plane, (to - from).normalize());
                match town.seen(plane.to_world(from), way) {
                    Some(seen) => {
                        assert!(seen.looks.dot(way) < 0.0, "from {from:?} to {to:?}: {seen:?} looks away");
                        assert!(bent == 1 || seen.far > 49.99, "from {from:?} to {to:?}: {seen:?} is before the ridge");
                        // The plane of the bent side is no more than three quarters of a step off.
                        let p = from + (to - from) * (seen.far / 50.0);
                        let off = (p.z - (9.0 - 0.75 * p.y.abs())).abs();
                        assert!(off < 1e-6 + 0.75 / 32.0 * f64::from(bent), "from {from:?} to {to:?}: {seen:?} is not on the roof");
                        roofs += usize::from(seen.what == What::Roof && (seen.far - 50.0).abs() < 1e-6);
                    }
                    None => past += 1,
                }
            }
        }
        println!("{roofs} at the ridge, {past} past it");
        assert!(roofs > least[0] && past > least[1], "{roofs} at the ridge, {past} past it");
    }
}

#[test]
fn e2e_the_earth_hides_the_foot_of_a_tower() {
    // Along a meridian. There a circle of this radius is as good as the ellipsoid.
    let (lat, radius) = (45f64, 6_367_382.0);
    let place = |lat: f64| Place::from_degrees(lat, 12.0).unwrap();
    let tower = geodetic_to_ecef(place(lat).geodetic(0.0));
    let tile = Tile::seen(to_unit(tower), 14).0;
    let (plane, steps) = (Plane::of(tile), steps(14));
    let foot = plane.from_world(tower);
    let [x, y] = [foot.x, foot.y].map(|at| (at * steps).round() as i16);
    let corners = [[x - 320, y - 320], [x + 320, y - 320], [x + 320, y + 320], [x - 320, y + 320]];
    let mut town = Town::default();
    town.add(tile, plane.ground(foot.x, foot.y).unwrap(), &Solid::prism(&corners, &[4], 0, 9600));
    for (away, high) in [(20_000.0, 2.0), (40_000.0, 2.0), (60_000.0, 2.0), (60_000.0, 100.0), (80_000.0, 50.0)] {
        let eye = geodetic_to_ecef(place(lat - f64::to_degrees(away / radius)).geodetic(high));
        // Whether the tower is seen so many metres up, or the Earth is before it.
        let is_seen = |z: f64| {
            let way = (tower + plane.up * z - eye).normalize();
            let ground = ray_ellipsoid(eye, way).map_or(f64::INFINITY, |(near, _)| if near > 0.0 { near } else { f64::INFINITY });
            town.seen(eye, way).is_some_and(|seen| seen.far < ground)
        };
        let (mut hidden, mut seen) = (-1.0, 299.9);
        assert!(is_seen(seen) && !is_seen(hidden));
        while seen - hidden > 0.01 {
            let half = 0.5 * (hidden + seen);
            *(if is_seen(half) { &mut seen } else { &mut hidden }) = half;
        }
        // The way that just touches the Earth does so at the horizon. From there on the Earth falls
        // away below it.
        let horizon = (2.0 * radius * high).sqrt();
        let expected = (away - 10.0 - horizon).max(0.0).powi(2) / (2.0 * radius);
        println!("{away} m away, {high} m high: {seen:.2} m are hidden, {expected:.2} expected");
        assert!((seen - expected).abs() < 0.01 * expected + 0.1, "{away} m away, {high} m high: {seen} m are hidden, not {expected}");
    }
}

/// A round tower with half a ball on it is seen as if it were one: where it is, and where it looks.
#[test]
fn e2e_a_dome_looks_like_a_ball() {
    let (mut rng, mut worst, mut rays) = (Rng(93), [0f64; 2], 0);
    let places = places_off_the_poles();
    for i in 0..40 {
        let (around_here, corners, radius) = (places[5 * i], 24 + 4 * (i % 7), 5.0 + i as f64);
        let (mut map, metres) = (Map::default(), Metres::around(around_here));
        let corner = |k: usize| {
            let (sin, cos) = (std::f64::consts::TAU * k as f64 / corners as f64).sin_cos();
            metres.place([radius * cos, radius * sin])
        };
        let [height, high] = [radius + 4.0, radius].map(|m| m.to_string());
        let tags = [("building", "yes"), ("roof:shape", "dome"), ("height", &height), ("roof:height", &high)];
        map.ring(&(0..corners).map(corner).collect::<Vec<_>>(), &tags);
        let built = read(&map);
        let (tile, building) = all(&built)[0];
        let (plane, steps) = (Plane::of(tile), steps(tile.level));
        let mut town = Town::default();
        town.add(tile, 0.0, &building.solids[0].view());
        let [x, y, _] = in_tile(tile, around_here)([0.0; 3]);
        let middle = DVec3::new(x / steps, y / steps, 4.0);
        for _ in 0..300 {
            // From outside, to a place on the upper half.
            let mut to = around(&mut rng, 1.0).normalize();
            to.z = to.z.abs();
            let from = to * (3.0 * radius) + around(&mut rng, radius);
            let way = (to * radius - from).normalize();
            let Some(seen) = town.seen(plane.to_world(middle + from), turned(&plane, way)) else { panic!("nothing at {to:?}") };
            let place = from + way * seen.far;
            if seen.what == What::Roof {
                rays += 1;
                // It is cut into straight pieces that are up to 4 steps inside of the arc, or go on
                // for 10 degrees. The outline has its own. (And a step is lost by rounding.)
                let inside = radius - place.length();
                let piece = |part: f64| radius * (1.0 - (std::f64::consts::PI / part).cos());
                let most = piece(36.0).max(4.0 / 32.0) + piece(corners as f64) + 1.0 / 32.0;
                assert!(inside > -1.0 / 32.0 && inside < most, "{inside} m inside of a ball of {radius} m, {corners} corners");
                worst[0] = worst[0].max(inside / most);
                worst[1] = worst[1].max(degrees(seen.looks, turned(&plane, place)));
            }
        }
    }
    println!("{rays} rays, up to {:.2} of the limit inside, and {:.2} degrees off", worst[0], worst[1]);
    assert!(rays > 10_000 && worst[1] < 3.0, "{rays} rays: {worst:?}");
}

/// The triangles of a mesh, and where each looks at its corners.
struct Triangles(Vec<([DVec3; 3], [DVec3; 3])>);

impl Triangles {
    /// As a device makes them, and as a vertex shader places them.
    fn of(tile: Tile, ground: i16, solid: &Solid) -> Self {
        let [vertices, indices] = solid.most();
        let (mut vertices, mut indices) = (vec![Vertex::default(); vertices], vec![0; indices]);
        let mut links = vec![Link::default(); solid.room()];
        let mut mesh = Mesh::new(&mut vertices, &mut indices);
        mesh.add(solid, ground, true, &mut links).unwrap();
        let (plane, steps) = (Plane::of(tile), steps(tile.level));
        let at = |i: u16| {
            let [x, y, z] = mesh.vertices()[usize::from(i)].at.map(f64::from);
            plane.to_world(DVec3::new(x, y, z) * (1.0 / steps))
        };
        let looks = |i: u16| {
            let [x, y, z] = direction(mesh.vertices()[usize::from(i)].normal);
            turned(&plane, DVec3::new(x, y, z))
        };
        let flat = mesh.indices().chunks_exact(3).map(|i| ([at(i[0]), at(i[1]), at(i[2])], [looks(i[0]); 3]));
        let curved = mesh.curved().chunks_exact(3).map(|i| ([at(i[0]), at(i[1]), at(i[2])], [looks(i[0]), looks(i[1]), looks(i[2])]));
        Self(flat.chain(curved).collect())
    }

    /// How far away the first of them is that turns its outside to where the ray comes from, and
    /// which way it looks there.
    fn seen(&self, from: DVec3, way: DVec3) -> Option<(f64, DVec3)> {
        self.all_seen(from, way).min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// The same of all of them that the ray meets, in no order.
    fn all_seen(&self, from: DVec3, way: DVec3) -> impl Iterator<Item = (f64, DVec3)> {
        let meet = move |(corners, looks): &([DVec3; 3], [DVec3; 3])| {
            let [a, b, c] = corners.map(|p| p - from);
            let out = (b - a).cross(c - a);
            let parts = [b.cross(c), c.cross(a), a.cross(b)].map(|n| -n.dot(way));
            let is_met = parts.iter().all(|part| *part >= 0.0) && out.dot(way) < 0.0;
            let looks = looks[0] * parts[0] + looks[1] * parts[1] + looks[2] * parts[2];
            is_met.then(|| (a.dot(out) / way.dot(out), looks.normalize())).filter(|(far, _)| *far > 0.0)
        };
        self.0.iter().filter_map(meet)
    }
}

#[test]
fn e2e_a_mesh_is_where_an_eye_sees_the_house() {
    let shapes = [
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
        "mansard",
        "quadruple_saltbox",
        "pyramidal",
        "dome",
        "onion",
    ];
    let (mut rays, mut hits, mut at_edges) = (0, 0, 0);
    // So many rays come out of a house and go into it again, and for so many the two disagree on that.
    let (mut again, mut at_edges_behind) = (0, 0);
    // How far off they are, in steps and in degrees: where all is flat, on roofs with slopes, and on
    // curved ones.
    let (mut places_off, mut looks_off): ([Vec<f64>; 3], [Vec<f64>; 3]) = Default::default();
    // (Once there was one seed, and a lucky one: with 15 of 16 others some rays hit a fold where each
    // of the two sees another face, and that was taken for a fault.)
    for seed in [1, 2, 3] {
        let (mut rng, mut map, places) = (Rng(seed), Map::default(), places_off_the_poles());
        for i in 0..1200 {
            let metres = Metres::around(places[i % places.len()]);
            let (sin, cos) = rng.range(0.0, 6.3).sin_cos();
            let mut rings = match i % 4 {
                0 => vec![round(&mut rng, 5 + i as u32 % 9, 6.0, 14.0)],
                1 => vec![round(&mut rng, 12, 11.0, 14.0), round(&mut rng, 5, 2.0, 5.0)],
                _ => vec![winged(&mut rng, 1 + i as u32 / 8 % 4, |rng| rng.range(4.0, 12.0))],
            };
            rings.iter_mut().flatten().for_each(|p| *p = [cos * p[0] - sin * p[1], sin * p[0] + cos * p[1]]);
            let ring = |ring: &Vec<[f64; 2]>| ring.iter().map(|p| metres.place(*p)).collect::<Vec<_>>();
            let ways: Vec<(i64, &str)> = rings.iter().map(|one| (map.ring(&ring(one), &[]), "")).collect();
            let bottom = ["0", "0", "3"][i / 3 % 3];
            let tags = [("type", "multipolygon"), ("building", "yes"), ("roof:shape", shapes[i % shapes.len()]), ("height", "14")];
            map.relation(&ways, &[&tags[..], &[("roof:height", "5"), ("min_height", bottom)]].concat());
        }
        let built = read(&map);
        assert_eq!(built.counts.built, 1200);
        let file = write(&built.tiles, NOTICE).unwrap().file;
        let file = File::new(&file, LIMIT).unwrap();
        let mut room = Room::of(&file.size);
        for (tile, mut solids) in file.tiles() {
            let (plane, steps) = (Plane::of(tile), steps(tile.level));
            while let Some(next) = solids.next(&mut room).unwrap() {
                let solid = &next.solid;
                let [x, y] = solid.corners[0].map(|at| f64::from(at) / steps);
                let ground = (plane.ground(x, y).unwrap() * steps).round() as i16;
                let mesh = Triangles::of(tile, ground, solid);
                let mut town = Town::default();
                town.add(tile, f64::from(ground) / steps, solid);
                let kind = if !solid.roof.normals.is_empty() {
                    2
                } else {
                    usize::from(!solid.roof.rises.is_empty() || !solid.roof.faces.is_empty())
                };
                // So many degrees may one of the two look another way than the other. (A mesh says it in
                // two bytes. On a curved roof it goes on evenly in each triangle there, and over all of
                // a face here.)
                let most = [0.7, 2.0, 4.0][kind];
                for _ in 0..60 {
                    let middle = DVec3::new(x, y, 7.0);
                    let from = around(&mut rng, 1.0).normalize() * 60.0;
                    let way = turned(&plane, (around(&mut rng, 14.0) - from).normalize());
                    let from = plane.to_world(from + middle);
                    // How far across its surface what one of the two sees is off what the other sees,
                    // and by how much they look another way.
                    let off = |from: DVec3| match (town.seen(from, way), mesh.seen(from, way)) {
                        (None, None) => [0.0; 2],
                        (Some(seen), Some((far, looks))) => {
                            [(seen.far - far).abs() * seen.looks.dot(way).abs() * steps, degrees(seen.looks, looks)]
                        }
                        _ => [f64::INFINITY; 2],
                    };
                    rays += 1;
                    hits += usize::from(mesh.seen(from, way).is_some());
                    let (here, is_same) = (off(from), |off: [f64; 2]| off[0] <= 1.5 && off[1] <= most);
                    // Where a ray comes out and goes in again, both know of that, too. (So a picture can be judged in which a
                    // driver shows what is farther away: `e2e::street`.)
                    let is_same_behind = |from: DVec3| {
                        let mut own = town.all_seen(from, way);
                        let mut other: Vec<f64> = mesh.all_seen(from, way).map(|(far, _)| far).collect();
                        own.sort_by(|a, b| a.far.total_cmp(&b.far));
                        other.sort_by(f64::total_cmp);
                        let off = |(seen, far): (&Seen, &f64)| (seen.far - far).abs() * seen.looks.dot(way).abs() * steps;
                        own.len() == other.len() && own.iter().zip(&other).map(off).all(|off| off <= 1.5)
                    };
                    again += usize::from(mesh.all_seen(from, way).count() > 1);
                    if !is_same_behind(from) {
                        at_edges_behind += 1;
                        let mut beside = (0..8).map(|_| from + around(&mut rng, 1.0).normalize() * (3.0 / steps));
                        assert!(beside.any(is_same_behind), "{solid:?} in {tile:?} from {from:?} to {way:?}");
                    }
                    if is_same(here) {
                        places_off[kind].push(here[0]);
                        looks_off[kind].push(here[1]);
                        continue;
                    }
                    // At an edge one of the two may see what is behind it, and at a fold the face on its
                    // other side. A little beside it both see the same.
                    at_edges += 1;
                    let mut beside = (0..8).map(|_| off(from + around(&mut rng, 1.0).normalize() * (3.0 / steps)));
                    assert!(beside.any(is_same), "{here:?}: {solid:?} in {tile:?} from {from:?} to {way:?}");
                }
            }
        }
    }
    println!("{rays} rays, {hits} hits, {at_edges} at edges; {again} go in again, {at_edges_behind} at edges");
    for (kind, name) in ["flat", "with slopes", "curved"].iter().enumerate() {
        for (off, unit) in [(&mut places_off[kind], "steps"), (&mut looks_off[kind], "degrees")] {
            off.sort_by(f64::total_cmp);
            let part = |part: f64| off[(part * (off.len() - 1) as f64) as usize];
            println!(
                "{name}: {} of them, {:.4} / {:.4} / {:.4} / {:.4} {unit} off",
                off.len(),
                part(0.5),
                part(0.99),
                part(0.999),
                part(1.0)
            );
        }
    }
    assert!(rays == 216_000 && hits > 60_000 && at_edges < rays / 4000, "{rays} rays, {hits} hits, {at_edges} at edges");
    assert!(again > 2_000 && at_edges_behind < rays / 1000, "{again} go in again, {at_edges_behind} at edges");
    // (The last of each is the largest.) Those that look farther another way than they may are few,
    // and each of them is at a fold.
    let places = [0, 1, 2].map(|kind| places_off[kind][places_off[kind].len() - 1]);
    assert!(places[0] < 1e-6 && places[1] < 1.0 && places[2] < 1.0, "{places:?} steps off");
    let mean = [0, 1, 2].map(|kind| looks_off[kind].iter().sum::<f64>() / looks_off[kind].len() as f64);
    assert!(mean[0] < 0.4 && mean[1] < 0.5 && mean[2] < 1.0, "{mean:?} degrees off on average");
}

/// A block of 40 by 40 by 60 m is as large in a picture as it is, and so is its shadow.
#[test]
fn e2e_a_picture_shows_how_large_a_house_is() {
    let mut map = Map::default();
    let middle = Place::from_degrees(50.0, 8.0).unwrap();
    let metres = Metres::around(middle);
    let ring = [[-20.0, -20.0], [20.0, -20.0], [20.0, 20.0], [-20.0, 20.0]].map(|p| metres.place(p));
    map.ring(&ring, &[("building", "yes"), ("height", "60")]);
    let built = read(&map);
    let (tile, building) = all(&built)[0];
    let solid = &building.solids[0];
    let (plane, steps) = (Plane::of(tile), steps(tile.level));
    let [x, y] = solid.corners[0].map(|at| f64::from(at) / steps);
    let mut town = Town::default();
    town.add(tile, plane.ground(x, y).unwrap(), &solid.view());
    let at = |[x, y]: [f64; 2], height: f64| geodetic_to_ecef(metres.place([x, y]).geodetic(height));
    let up = (at([0.0; 2], 100.0) - at([0.0; 2], 0.0)).normalize();
    let north = (at([0.0, 100.0], 0.0) - at([0.0; 2], 0.0)).normalize();
    let west = up.cross(north);
    let picture = |from: DVec3, to: DVec3, high: DVec3, fov: f64, sun_dir: DVec3| {
        let camera = Camera::look_at(from, to, high, fov);
        let view = View { camera, width: 200, height: 200, density: 1.0, sun_dir, sun_illuminance: 1.0, exposure: 1.0 };
        let rgb = town.picture(&view);
        assert_eq!(rgb.len(), 3 * 200 * 200);
        (view, move |x: usize, y: usize| [0, 1, 2].map(|i| i32::from(rgb[3 * (200 * y + x) + i])))
    };

    // From 1 km to the south, 30 m up, with the sun behind the viewer. So many pixels has a metre
    // there.
    let sun = (up - north).normalize();
    let (view, pixel) = picture(at([0.0, -1020.0], 30.0), at([0.0; 2], 30.0), up, 0.1, sun);
    let metre = 100.0 / 0.05f64.tan() / 1000.0;
    let is_house = |x: usize, y: usize| town.seen(view.camera.pos, pixel_ray(&view, x as u32, y as u32)).is_some();
    let [columns, rows] = [(0..200).filter(|x| is_house(*x, 100)).count(), (0..200).filter(|y| is_house(100, *y)).count()];
    assert!((columns as f64 - 40.0 * metre).abs() <= 1.0 && (rows as f64 - 60.0 * metre).abs() <= 1.0, "{columns} by {rows} pixels");
    // The sky is blue, above, and the ground is not. The wall in the middle is as light as the sun
    // makes it.
    let [sky, wall, ground] = [pixel(5, 5), pixel(100, 100), pixel(5, 195)];
    assert!(sky[2] > sky[0] + 30 && ground[2] < ground[0] && wall[0] > ground[0] + 30, "{sky:?} {wall:?} {ground:?}");

    // From 1 km above, with the sun in the west, at half of a right angle.
    let (_, pixel) = picture(at([0.0; 2], 1060.0), at([0.0; 2], 0.0), north, 0.2, (up + west).normalize());
    let is_dark = |x: usize, y: usize| pixel(x, y).iter().sum::<i32>() < pixel(5, 5).iter().sum::<i32>() * 7 / 10;
    let dark: Vec<[usize; 2]> = (0..200 * 200).map(|i| [i % 200, i / 200]).filter(|[x, y]| is_dark(*x, *y)).collect();
    // It is as long as the house is high, and begins at its wall.
    let metre = 100.0 / 0.1f64.tan() / 1060.0;
    let side = 40.0 * metre;
    let expected = side * 60.0 * metre;
    assert!((dark.len() as f64 - expected).abs() < 0.06 * expected, "{} dark pixels instead of {expected}", dark.len());
    let is_beside = |[x, y]: &[usize; 2]| *x as f64 >= 100.0 + 0.5 * side - 1.0 && (*y as f64 - 100.0).abs() <= 0.5 * side + 1.0;
    assert!(dark.iter().all(is_beside), "{:?}", dark.iter().find(|p| !is_beside(p)));
}
