//! Buildings, judged without the code that makes them: what a mesh of them has to be, and how large
//! what is mapped is on the ellipsoid.

use crate::Rng;
use crate::osm::Map;
use atlas_assembler::buildings::{Building, Buildings, Counts, Solid, buildings};
use atlas_buildings::{Link, Mesh, Vertex, steps};
use atlas_geo::cube::Tile;
use atlas_geo::{Place, Plane, WGS84_A, WGS84_E2, enu_basis, geodetic_to_ecef};
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::ops::Range;

/// As much as a block of a file may take.
pub const LIMIT: usize = 64 << 20;
/// Where the maps of all tests come from.
pub const NOTICE: &str = "\u{a9} nobody: a test has made it up, 24 December 2026";

/// From where to where each of some lists goes that stand one behind the other.
pub fn each(ends: &[u16]) -> impl Iterator<Item = Range<usize>> + '_ {
    let begins = std::iter::once(0).chain(ends.iter().map(|end| usize::from(*end)));
    begins.zip(ends).map(|(begin, end)| begin..usize::from(*end))
}

/// The buildings on a map, as they come out of its file.
pub fn read(map: &Map) -> Buildings {
    buildings(&map.file(), LIMIT).unwrap()
}

/// All of them with their tiles, in the order in which they are mapped.
pub fn all(built: &Buildings) -> Vec<(Tile, &Building)> {
    let mut all: Vec<_> = built.tiles.iter().flat_map(|(tile, here)| here.iter().map(|building| (*tile, building))).collect();
    all.sort_by_key(|(_, building)| building.id);
    all
}

/// Places all over the Earth, some of them where it is special: at the poles, at the date line, and
/// where the faces of the cube meet.
pub fn places() -> Vec<Place> {
    let special = [
        (89.99, 100.0),
        (-89.99, 0.0),
        (-16.8, 180.0),
        (71.0, -180.0),
        (0.0, 45.0),
        (35.2, 45.0),
        (45.0, 90.0),
        (0.0, 0.0),
        (43.7311, 7.4197),
    ];
    let spread =
        (0..200).map(|i| ((2.0 * (f64::from(i) + 0.5) / 200.0 - 1.0).asin().to_degrees(), f64::from(i) * 137.507_764 % 360.0 - 180.0));
    special.into_iter().chain(spread).map(|(lat, lon)| Place::from_degrees(lat, lon).unwrap()).collect()
}

/// The same but for the poles: a kilometre from there [`Metres`] bends a wall of 50 m by 30 cm.
pub fn places_off_the_poles() -> Vec<Place> {
    places().into_iter().filter(|place| place.lat().abs() < 89 * Place::DEGREE).collect()
}

/// Where a place in metres around another one is in a tile, in steps.
pub fn in_tile(tile: Tile, around: Place) -> impl Fn([f64; 3]) -> [f64; 3] {
    let (plane, steps, g) = (Plane::of(tile), steps(tile.level), around.geodetic(0.0));
    let (east, north, _) = enu_basis(g.lat, g.lon);
    move |[x, y, z]| {
        let p = plane.from_world(geodetic_to_ecef(g) + east * x + north * y) * steps;
        [p.x, p.y, z * steps]
    }
}

/// The only building of a map, and where its shell is asked how high it is: in metres to the east
/// and to the north of the middle. (The first of two tags of the same name is the one that counts.)
pub fn only(outline: &[[f64; 2]], tags: &[(&str, &str)]) -> (Building, impl Fn([f64; 2]) -> f64 + use<>, Counts) {
    let around = Place::from_degrees(52.0, 21.0).unwrap();
    let mut map = Map::default();
    let metres = Metres::around(around);
    map.ring(&outline.iter().map(|p| metres.place(*p)).collect::<Vec<_>>(), &[tags, &[("building", "yes")]].concat());
    let built = read(&map);
    let (tile, building) = all(&built)[0];
    let (shell, at, steps) = (Shell::of(&building.solids[0], 0), in_tile(tile, around), steps(tile.level));
    shell.check().unwrap();
    (building.clone(), move |[x, y]| shell.height(at([x, y, 0.0])).unwrap() / steps, built.counts)
}

/// An outline round a middle that sees all of it, against the clock.
pub fn round(rng: &mut Rng, corners: u32, from: f64, to: f64) -> Vec<[f64; 2]> {
    let corner = |i| {
        let ((sin, cos), far) = ((TAU * (f64::from(i) + 0.4 * rng.unit()) / f64::from(corners)).sin_cos(), rng.range(from, to));
        [far * cos, far * sin]
    };
    (0..corners).map(corner).collect()
}

/// A house of right angles, against the clock: blocks side by side, each of which goes some way to
/// the south and some way to the north from where all of them meet. So it has wings on both sides.
/// `size`: how wide a block is, and how far it goes.
pub fn winged(rng: &mut Rng, blocks: u32, size: impl Fn(&mut Rng) -> f64) -> Vec<[f64; 2]> {
    let (mut south, mut north, mut x) = (Vec::new(), Vec::new(), 0.0);
    for _ in 0..blocks {
        let [wide, low, high] = [size(rng), size(rng), size(rng)];
        south.extend([[x, -low], [x + wide, -low]]);
        north.extend([[x, high], [x + wide, high]]);
        x += wide;
    }
    south.extend(north.into_iter().rev());
    south.dedup();
    // (Where two are as long, the wall goes straight on.)
    let n = south.len();
    let is_corner = |i: &usize| {
        let [a, b, c] = [south[(i + n - 1) % n], south[*i], south[(i + 1) % n]];
        !(0..2).any(|axis| a[axis] == b[axis] && b[axis] == c[axis])
    };
    (0..n).filter(is_corner).map(|i| south[i]).collect()
}

/// A mesh in whole steps, as the GPU gets it: triangles, and the way that each looks.
pub struct Shell {
    /// The flat ones, then those of curved roofs.
    pub triangles: Vec<[[i64; 3]; 3]>,
    /// Of the flat ones.
    pub normals: Vec<[f64; 3]>,
    /// Of the others, at each corner.
    pub curved: Vec<[[f64; 3]; 3]>,
    pub vertices: usize,
}

impl Shell {
    /// What a device makes of a solid that stands so many steps above the plane.
    pub fn of(solid: &Solid, ground: i16) -> Self {
        let [vertices, indices] = solid.view().most();
        let (mut vertices, mut indices) = (vec![Vertex::default(); vertices], vec![0; indices]);
        let mut links = vec![Link::default(); solid.view().room()];
        let mut mesh = Mesh::new(&mut vertices, &mut indices);
        mesh.add(&solid.view(), ground, true, &mut links).unwrap_or_else(|why| panic!("{why:?}: {solid:?}"));
        let vertex = |i: &u16| mesh.vertices()[usize::from(*i)];
        let (flat, curved) = (mesh.indices().chunks_exact(3), mesh.curved().chunks_exact(3));
        Self {
            triangles: flat.clone().chain(curved.clone()).map(|three| [0, 1, 2].map(|i| vertex(&three[i]).at.map(i64::from))).collect(),
            normals: flat.map(|three| direction(vertex(&three[0]).normal)).collect(),
            curved: curved.map(|three| [0, 1, 2].map(|i| direction(vertex(&three[i]).normal))).collect(),
            vertices: mesh.vertices().len(),
        }
    }

    /// Twice the area of each triangle, seen along the three axes: above 0 if it looks towards
    /// larger numbers.
    pub fn areas(&self) -> impl Iterator<Item = [i64; 3]> + '_ {
        self.triangles.iter().map(|[a, b, c]| {
            let [ab, ac] = [b, c].map(|p| [0, 1, 2].map(|i| p[i] - a[i]));
            [ab[1] * ac[2] - ab[2] * ac[1], ab[2] * ac[0] - ab[0] * ac[2], ab[0] * ac[1] - ab[1] * ac[0]]
        })
    }

    /// Six times what is in it, in cubes of a step. (A pyramid from one point to each triangle.)
    pub fn volume(&self) -> i128 {
        self.triangles.iter().zip(self.areas()).map(|([a, ..], n)| (0..3).map(|i| i128::from(a[i]) * i128::from(n[i])).sum::<i128>()).sum()
    }

    /// Whether it is closed, all of it looks outwards, and light falls on it as on what is there.
    pub fn check(&self) -> Result<(), String> {
        self.check_within(2.0)
    }

    /// The same if the corners of a roof may be so many steps off the planes that its faces are
    /// meant to be. (However many that are, whatever looks up has to say so.)
    pub fn check_within(&self, steps: f64) -> Result<(), String> {
        // Whoever goes along an edge in one triangle comes back along it in another.
        let mut ways: HashMap<[[i64; 3]; 2], i32> = HashMap::new();
        for three in &self.triangles {
            for i in 0..3 {
                let (a, b) = (three[i], three[(i + 1) % 3]);
                *ways.entry([a, b]).or_default() += 1;
                *ways.entry([b, a]).or_default() -= 1;
            }
        }
        if let Some((edge, _)) = ways.iter().find(|(_, n)| **n != 0) {
            return Err(format!("open at {edge:?}"));
        }
        if self.volume() <= 0 {
            return Err("nothing is in it, or it is turned inside out".into());
        }
        let dot = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| a[i] * b[i]).sum::<f64>();
        for (i, (three, n)) in self.triangles.iter().zip(self.areas()).enumerate() {
            let length = n.iter().map(|x| (*x as f64).powi(2)).sum::<f64>().sqrt();
            if length == 0.0 {
                return Err(format!("{three:?} is no triangle"));
            }
            let own = n.map(|x| x as f64 / length);
            // Every corner is up to half a step from where it was meant to be, each way. On a face
            // of a roof that turns a small triangle by much, and a splinter by anything. So it is
            // asked how far its corners are from the plane that the normal says.
            let [a, b, c] = three.map(|p| p.map(|at| at as f64));
            let sides = [[a, b], [b, c], [c, a]].map(|[a, b]| [0, 1, 2].map(|i| b[i] - a[i]));
            let longest = sides.map(|side| dot(side, side).sqrt()).into_iter().fold(0.0, f64::max);
            let off = |looks: [f64; 3]| {
                let far = sides.map(|side| (dot(side, looks).abs() - 0.02 * dot(side, side).sqrt()).max(0.0));
                far.into_iter().fold(0.0, f64::max)
            };
            let is_right = match self.normals.get(i) {
                // (Walls do not look up, nor do floors.)
                Some(looks) => dot(own, *looks) >= 0.999 || n[2] > 0 && looks[2] > 0.0 && off(*looks) < steps,
                // A curve turns from one of its pieces to the next, by a right angle if it is a
                // flat one that begins upright. (`tests/roofs.rs` asks how each corner of it has to
                // look.)
                None => length < 1.5 * longest || self.curved[i - self.normals.len()].iter().all(|looks| dot(own, *looks) > 0.0),
            };
            if !is_right {
                return Err(format!("{three:?} looks to {n:?}, and its normal to {:?}", self.normals.get(i)));
            }
        }
        Ok(())
    }

    /// How high it is in a place, if there is anything: where a triangle that looks up is highest.
    pub fn height(&self, p: [f64; 3]) -> Option<f64> {
        self.top(p).map(|(high, _)| high)
    }

    /// The same, and which way light says that a flat roof looks there.
    pub fn slope(&self, p: [f64; 3]) -> Option<(f64, [f64; 3])> {
        self.top(p).map(|(high, triangle)| (high, self.normals[triangle]))
    }

    fn top(&self, [x, y, _]: [f64; 3]) -> Option<(f64, usize)> {
        let up = self.triangles.iter().zip(self.areas()).enumerate().filter(|(_, (_, n))| n[2] > 0);
        let high = up.filter_map(|(i, ([a, b, c], n))| {
            let [ax, ay, az] = a.map(|at| at as f64);
            let turn = |p: &[i64; 3], q: &[i64; 3]| {
                let [px, py, qx, qy] = [p[0] as f64 - x, p[1] as f64 - y, q[0] as f64 - x, q[1] as f64 - y];
                px * qy - py * qx
            };
            let inside = turn(a, b) >= 0.0 && turn(b, c) >= 0.0 && turn(c, a) >= 0.0;
            let n = n.map(|n| n as f64);
            inside.then(|| (az - (n[0] * (x - ax) + n[1] * (y - ay)) / n[2], i))
        });
        high.max_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Whether a point is in it: how often the way up from there passes a triangle that looks up,
    /// less those that look down. For points that lie below no edge.
    pub fn holds(&self, [x, y, z]: [f64; 3]) -> i32 {
        let above = |(three, n): (&[[i64; 3]; 3], [i64; 3])| {
            let [a, b, c] = three.map(|p| [p[0] as f64 - x, p[1] as f64 - y, p[2] as f64 - z]);
            let turn = |a: [f64; 3], b: [f64; 3]| a[0] * b[1] - a[1] * b[0];
            let (bc, ca, ab) = (turn(b, c), turn(c, a), turn(a, b));
            let inside = (bc > 0.0) == (ca > 0.0) && (ca > 0.0) == (ab > 0.0);
            let up = (a[2] * bc + b[2] * ca + c[2] * ab) / (ab + bc + ca) > 0.0;
            if n[2] != 0 && inside && up { n[2].signum() as i32 } else { 0 }
        };
        self.triangles.iter().zip(self.areas()).map(above).sum()
    }
}

/// The direction that two numbers of a vertex mean.
pub fn direction([x, y]: [i8; 2]) -> [f64; 3] {
    let (x, y) = (f64::from(x) / 127.0, f64::from(y) / 127.0);
    let z = 1.0 - x.abs() - y.abs();
    let fold = |a: f64, b: f64| if z >= 0.0 { a } else { (1.0 - b.abs()).copysign(a) };
    let (x, y) = (fold(x, y), fold(y, x));
    let length = (x * x + y * y + z * z).sqrt();
    [x / length, y / length, z / length]
}

/// Metres to the east and to the north of a place that is no pole, by the radii of curvature that
/// textbooks give for the ellipsoid there.
pub struct Metres {
    from: Place,
    /// Of a step of latitude and of one of longitude.
    step: [f64; 2],
}

impl Metres {
    pub fn around(from: Place) -> Self {
        let radians = 1f64.to_radians() / f64::from(Place::DEGREE);
        let (sin, cos) = (f64::from(from.lat()) * radians).sin_cos();
        let w = 1.0 - WGS84_E2 * sin * sin;
        Self { from, step: [WGS84_A * (1.0 - WGS84_E2) / w.powf(1.5) * radians, WGS84_A / w.sqrt() * cos * radians] }
    }

    /// The place that is so many metres to the east and to the north. (To the nearest step of the
    /// map.)
    pub fn place(&self, [east, north]: [f64; 2]) -> Place {
        let lat = f64::from(self.from.lat()) + north / self.step[0];
        let mut lon = f64::from(self.from.lon()) + east / self.step[1];
        let round = 360.0 * f64::from(Place::DEGREE);
        // Over the date line it goes on at the other end.
        if lon.abs() > round / 2.0 {
            lon -= round.copysign(lon);
        }
        Place::new(lat.round() as i32, lon.round() as i32).expect("a place on the map")
    }
}

/// Rings as they are seen from above, in metres to the east and to the north of their first place.
pub fn from_above(rings: &[Vec<Place>]) -> Vec<Vec<[f64; 2]>> {
    let first = rings[0][0].geodetic(0.0);
    let (origin, (east, north, _)) = (geodetic_to_ecef(first), enu_basis(first.lat, first.lon));
    let flat = |place: &Place| {
        let p = geodetic_to_ecef(place.geodetic(0.0)) - origin;
        [p.dot(east), p.dot(north)]
    };
    rings.iter().map(|ring| ring.iter().map(flat).collect()).collect()
}

/// How large that is what lies inside an odd number of rings, however they cross: strip by strip
/// from one corner or crossing to the next. In a strip nothing crosses, so everything in it is as
/// wide on average as in its middle.
pub fn odd_area(rings: &[Vec<[f64; 2]>]) -> f64 {
    let edges: Vec<[[f64; 2]; 2]> = rings.iter().flat_map(|ring| (0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()]])).collect();
    let mut levels: Vec<f64> = rings.iter().flatten().map(|p| p[1]).collect();
    for (i, [a, b]) in edges.iter().enumerate() {
        for [c, d] in &edges[..i] {
            let (ab, cd) = ([b[0] - a[0], b[1] - a[1]], [d[0] - c[0], d[1] - c[1]]);
            let turn = ab[0] * cd[1] - ab[1] * cd[0];
            let along = ((c[0] - a[0]) * cd[1] - (c[1] - a[1]) * cd[0]) / turn;
            if turn != 0.0 && (0.0..=1.0).contains(&along) {
                levels.push(a[1] + along * ab[1]);
            }
        }
    }
    levels.sort_by(f64::total_cmp);
    let strip = |two: &[f64]| {
        let y = 0.5 * (two[0] + two[1]);
        let mut met: Vec<f64> = edges
            .iter()
            .filter(|[a, b]| (a[1] > y) != (b[1] > y))
            .map(|[a, b]| a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]))
            .collect();
        met.sort_by(f64::total_cmp);
        met.chunks_exact(2).map(|two| two[1] - two[0]).sum::<f64>() * (two[1] - two[0])
    };
    levels.windows(2).map(strip).sum()
}

/// Whether a place lies inside an odd number of rings.
pub fn odd(rings: &[Vec<[f64; 2]>], [x, y]: [f64; 2]) -> bool {
    let edges = rings.iter().flat_map(|ring| (0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()]]));
    edges.filter(|[a, b]| (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0])).count() % 2 == 1
}

/// How far a place is from the nearest edge of any ring.
pub fn from_edges(rings: &[Vec<[f64; 2]>], [x, y]: [f64; 2]) -> f64 {
    let edges = rings.iter().flat_map(|ring| (0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()]]));
    let far = |[a, b]: [[f64; 2]; 2]| {
        let ([dx, dy], [px, py]) = ([b[0] - a[0], b[1] - a[1]], [x - a[0], y - a[1]]);
        let along = ((px * dx + py * dy) / (dx * dx + dy * dy).max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
        (px - along * dx).hypot(py - along * dy)
    };
    edges.map(far).fold(f64::INFINITY, f64::min)
}
