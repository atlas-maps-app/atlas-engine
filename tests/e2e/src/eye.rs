//! Buildings as somebody sees them, in `f64`: rays that meet walls and roofs on the ellipsoid.
//! Pictures of the engine can be judged by it, as those of the globe are by `reference.rs`.
//!
//! It knows outlines, heights and the planes of roofs, and nothing of the triangles that a device
//! makes of them (`atlas_buildings::Mesh`). Seen from above a ray passes over one wall or fold after
//! the other. Between two of them it is over one face, and is lower than its plane at once, or from
//! some place on, or not at all.

use crate::buildings::{direction, each};
use crate::reference::{pixel_ray, srgb_oetf};
use atlas_buildings::{Roof, Solid, steps};
use atlas_frame::View;
use atlas_geo::cube::Tile;
use atlas_geo::{Plane, ecef_to_geodetic, ray_ellipsoid, surface_normal};
use atlas_math::DVec3;

type Point = [f64; 3];

/// What is seen first in some direction.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    /// How far away it is, in metres.
    pub far: f64,
    /// Which way it looks there, in the directions of the whole Earth (ECEF). On a curved roof that
    /// goes from corner to corner.
    pub looks: DVec3,
    pub what: What,
    pub kind: Kind,
    /// Between the corners of a curved roof: how long the mean of the ways is that it looks there. (They go from length 1 to
    /// length 1 on a straight line.) Everywhere else 1.
    pub full: f64,
    /// Which solid it is, in the order in which they were added.
    pub solid: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Wall,
    Roof,
    Floor,
}

/// What sort of face it is. A mesh knows less well which way a slope looks than it knows that of a wall, and even less
/// which way a curved roof does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A wall, a floor or a flat roof.
    Plain,
    Slope,
    Curved,
}

/// A face of a roof.
struct Face {
    /// The way round it, and those round its holes.
    ways: Vec<Vec<Point>>,
    /// Which way it looks at the corners of the first one, if it is curved.
    looks: Vec<Point>,
    /// How high its plane is above the middle of the tile, and how much higher a metre to the east
    /// and a metre to the north. It is the one that is nearest to its corners.
    plane: Point,
}

/// A solid in the plane of its tile, in metres.
struct House {
    plane: Plane,
    /// A ball around it.
    middle: DVec3,
    reach: f64,
    /// From where to where each wall goes, at its top.
    walls: Vec<[Point; 2]>,
    bottom: f64,
    faces: Vec<Face>,
    /// Whether there is a face that does not look up.
    hangs_over: bool,
    /// Of its roof.
    kind: Kind,
}

/// Buildings on the Earth.
#[derive(Default)]
pub struct Town {
    houses: Vec<House>,
}

/// The plane that goes through some points, or as near to them as it can.
fn plane(points: &[Point]) -> Point {
    let n = points.len() as f64;
    let [x, y, z] = [0, 1, 2].map(|axis| points.iter().map(|p| p[axis]).sum::<f64>() / n);
    let sum = |a: usize, b: usize| points.iter().map(|p| (p[a] - [x, y, z][a]) * (p[b] - [x, y, z][b])).sum::<f64>();
    let ([xx, xy, yy], [xz, yz]) = ([sum(0, 0), sum(0, 1), sum(1, 1)], [sum(0, 2), sum(1, 2)]);
    let all = xx * yy - xy * xy;
    let (east, north) = ((xz * yy - yz * xy) / all, (yz * xx - xz * xy) / all);
    [z - east * x - north * y, east, north]
}

fn length(p: Point) -> f64 {
    p.iter().map(|x| x * x).sum::<f64>().sqrt()
}

fn less(a: Point, b: Point) -> Point {
    [0, 1, 2].map(|i| a[i] - b[i])
}

fn cross(a: Point, b: Point) -> Point {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: Point, b: Point) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

fn pairs(way: &[Point]) -> impl Iterator<Item = [Point; 2]> + '_ {
    (0..way.len()).map(|i| [way[i], way[(i + 1) % way.len()]])
}

/// Whether a place lies inside an odd number of the ways that have these sides, seen from above.
fn inside(sides: impl Iterator<Item = [Point; 2]>, [x, y]: [f64; 2]) -> bool {
    let is_east = |[a, b]: &[Point; 2]| (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
    sides.filter(is_east).count() % 2 == 1
}

impl Face {
    fn new(ways: Vec<Vec<Point>>, looks: Vec<Point>) -> Self {
        let plane = plane(&ways.concat());
        Self { ways, looks, plane }
    }

    fn holds(&self, p: Point) -> bool {
        inside(self.ways.iter().flat_map(|way| pairs(way)), [p[0], p[1]])
    }

    /// How far above its plane a point is.
    fn above(&self, [x, y, z]: Point) -> f64 {
        z - (self.plane[0] + self.plane[1] * x + self.plane[2] * y)
    }

    /// Which way it looks in a place. Between the corners of a curved one that goes on evenly, by
    /// their mean value coordinates (M. S. Floater, "Mean value coordinates", 2003), and is as long as their mean.
    fn looks(&self, p: Point) -> Point {
        if self.looks.is_empty() {
            return [-self.plane[1], -self.plane[2], 1.0];
        }
        let way = &self.ways[0];
        for (i, [a, b]) in pairs(way).enumerate() {
            // On a side only its two ends count.
            let ([x, y], [to_x, to_y]) = ([p[0] - a[0], p[1] - a[1]], [b[0] - a[0], b[1] - a[1]]);
            let part = ((x * to_x + y * to_y) / (to_x * to_x + to_y * to_y)).clamp(0.0, 1.0);
            if (x - part * to_x).hypot(y - part * to_y) < 1e-6 {
                let [a, b] = [self.looks[i], self.looks[(i + 1) % way.len()]];
                return [0, 1, 2].map(|axis| a[axis] + part * (b[axis] - a[axis]));
            }
        }
        let to: Vec<[f64; 2]> = way.iter().map(|q| [q[0] - p[0], q[1] - p[1]]).collect();
        let far: Vec<f64> = to.iter().map(|[x, y]| x.hypot(*y)).collect();
        // The tangent of half the angle under which each side is seen.
        let half: Vec<f64> = (0..way.len())
            .map(|i| {
                let k = (i + 1) % way.len();
                let turn = to[i][0] * to[k][1] - to[i][1] * to[k][0];
                let along = to[i][0] * to[k][0] + to[i][1] * to[k][1];
                turn / (far[i] * far[k] + along)
            })
            .collect();
        let (mut sum, mut parts) = ([0.0; 3], 0.0);
        for (i, looks) in self.looks.iter().enumerate() {
            let part = (half[i] + half[(i + way.len() - 1) % way.len()]) / far[i];
            sum = [0, 1, 2].map(|axis| sum[axis] + part * looks[axis]);
            parts += part;
        }
        sum.map(|sum| sum / parts)
    }
}

/// How far along a ray something is, which way it looks there, and what it is.
type Met = (f64, Point, What);

impl House {
    fn new(tile: Tile, ground: f64, solid: &Solid) -> Self {
        let (plane, steps) = (Plane::of(tile), steps(tile.level));
        let Roof { rises, nodes, normals, ways, ends, faces } = solid.roof;
        let n = solid.corners.len();
        let point = |i: usize| {
            let [x, y, z] = match solid.corners.get(i) {
                Some([x, y]) => [*x, *y, rises.get(i).copied().unwrap_or(0)],
                None => nodes[i - n],
            };
            [f64::from(x) / steps, f64::from(y) / steps, ground + (f64::from(solid.top) + f64::from(z)) / steps]
        };
        let outline: Vec<Vec<Point>> = each(solid.ends).map(|way| way.map(point).collect()).collect();
        let around: Vec<Vec<usize>> = each(ends).map(|way| ways[way].iter().map(|i| usize::from(*i)).collect()).collect();
        let face = |own: std::ops::Range<usize>| {
            let looks = around[own.start].iter().filter_map(|i| normals.get(i.checked_sub(n)?)).map(|looks| direction(*looks));
            Face::new(around[own.clone()].iter().map(|way| way.iter().map(|i| point(*i)).collect()).collect(), looks.collect())
        };
        let faces: Vec<Face> = if faces.is_empty() { vec![Face::new(outline.clone(), vec![])] } else { each(faces).map(face).collect() };
        let area = |face: &Face| pairs(&face.ways[0]).map(|[a, b]| a[0] * b[1] - a[1] * b[0]).sum::<f64>();
        let hangs_over = faces.iter().any(|face| area(face) <= 0.0);
        let kind = match (faces.iter().any(|face| !face.looks.is_empty()), faces.len() > 1 || !rises.is_empty()) {
            (true, _) => Kind::Curved,
            (false, is_sloped) => {
                if is_sloped {
                    Kind::Slope
                } else {
                    Kind::Plain
                }
            }
        };

        let bottom = ground + f64::from(solid.bottom) / steps;
        let all = || faces.iter().flat_map(|face| face.ways.iter().flatten()).chain(outline.iter().flatten());
        let least = |sign: f64| [0, 1, 2].map(|axis| all().map(|p| sign * p[axis]).fold(f64::INFINITY, f64::min));
        let ([x, y, _], high) = (least(1.0), least(-1.0).map(|at| -at));
        let low = [x, y, bottom];
        let middle = plane.to_world(DVec3::new(low[0] + high[0], low[1] + high[1], low[2] + high[2]) * 0.5);
        let walls = outline.iter().flat_map(|way| pairs(way)).collect();
        Self { plane, middle, reach: 0.5 * length(less(high, low)) + 0.01, walls, bottom, faces, hangs_over, kind }
    }

    /// What of it a ray meets, from `o` on in the direction `d`: each place where it comes in from outside, the nearest first,
    /// as long as `goes_on` says so.
    fn meet(&self, o: Point, d: Point, goes_on: &mut dyn FnMut(Met) -> bool) {
        // The places where it passes over something: how far along they are, and how high the wall
        // is there and how it looks, if it is one.
        let mut over: Vec<(f64, Option<(f64, Point)>)> = vec![(0.0, None)];
        let fast = d[0] * d[0] + d[1] * d[1];
        let mut pass = |[a, b]: [Point; 2], is_wall: bool| {
            let side = |p: Point| d[0] * (p[1] - o[1]) - d[1] * (p[0] - o[0]);
            let (from, to) = (side(a), side(b));
            if (from > 0.0) != (to > 0.0) {
                let p = [0, 1, 2].map(|i| a[i] + from / (from - to) * (b[i] - a[i]));
                let far = ((p[0] - o[0]) * d[0] + (p[1] - o[1]) * d[1]) / fast;
                if far > 0.0 {
                    over.push((far, is_wall.then_some((p[2], [b[1] - a[1], a[0] - b[0], 0.0]))));
                }
            }
        };
        self.walls.iter().for_each(|wall| pass(*wall, true));
        // (The only face of a flat roof has no folds.)
        let folds = self.faces.iter().filter(|_| self.faces.len() > 1).flat_map(|face| &face.ways);
        folds.for_each(|way| pairs(way).for_each(|fold| pass(fold, false)));
        over.sort_by(|a, b| a.0.total_cmp(&b.0));

        let at = |far: f64| [0, 1, 2].map(|i| o[i] + far * d[i]);
        let mut is_inside = inside(self.walls.iter().copied(), [o[0], o[1]]);
        // What it was over before the last of these places, or the wall there.
        let mut before: Option<(Point, What)> = None;
        // Whether it has come in and is not out again.
        let mut is_in = false;
        for (i, (from, wall)) in over.iter().enumerate() {
            let start = at(*from);
            if let Some((top, looks)) = wall {
                is_inside = !is_inside;
                if is_inside && (self.bottom..=*top).contains(&start[2]) {
                    if !goes_on((*from, *looks, What::Wall)) {
                        return;
                    }
                    is_in = true;
                }
                before = Some((*looks, What::Wall));
            }
            if !is_inside {
                is_in = false;
                continue;
            }
            // (Only one that goes straight down or up is never over anything else.)
            let to = over.get(i + 1).map_or(from + 1e5 / d[2].abs().max(1e-6), |next| next.0);
            let end = at(to);
            let face = self.faces.iter().find(|face| face.holds(at(0.5 * (from + to))));
            if start[2] < self.bottom {
                if end[2] >= self.bottom {
                    let part = (self.bottom - start[2]) / (end[2] - start[2]);
                    if !goes_on((from + part * (to - from), [0.0, 0.0, -1.0], What::Floor)) {
                        return;
                    }
                    is_in = face.is_some_and(|face| face.above(end) <= 0.0);
                }
                continue;
            }
            let Some(face) = face else { continue };
            let [above, below] = [face.above(start), face.above(end)];
            // Planes do not meet their neighbours exactly. What comes to the other side between two
            // of them has met the edge, and sees there what is turned to it: this face, or what was
            // before it. (Of a ridge the face behind it is not seen.) If neither is, it goes past.
            let met = if is_in {
                None
            } else if above <= 0.0 {
                let own = (face.looks(start), What::Roof);
                let met = [Some(own), before].into_iter().flatten().find(|(looks, _)| dot(*looks, d) < 0.0);
                met.map(|(looks, what)| (*from, looks, what))
            } else if below < 0.0 {
                let far = from + (to - from) * above / (above - below);
                Some((far, face.looks(at(far)), What::Roof))
            } else {
                None
            };
            if let Some(met) = met {
                if !goes_on(met) {
                    return;
                }
                is_in = true;
            }
            is_in = is_in && below <= 0.0 && end[2] >= self.bottom;
            before = Some((face.looks(end), What::Roof));
        }
    }

    /// The same for one that has a face which hangs over, as an onion has, in no order. These have no holes and
    /// no inward corners: a face is what lies between its middle and its sides.
    fn meet_any(&self, o: Point, d: Point) -> Vec<Met> {
        let mut all: Vec<Met> = Vec::new();
        let mut meets = |met: Met| {
            if met.0 > 0.0 {
                all.push(met);
            }
        };
        let far = (self.bottom - o[2]) / d[2];
        if d[2] > 0.0 && inside(self.walls.iter().copied(), [o[0] + far * d[0], o[1] + far * d[1]]) {
            meets((far, [0.0, 0.0, -1.0], What::Floor));
        }
        for [a, b] in &self.walls {
            let looks = [b[1] - a[1], a[0] - b[0], 0.0];
            let far = dot(less(*a, o), looks) / dot(d, looks);
            let p = [0, 1, 2].map(|i| o[i] + far * d[i]);
            let along = ((p[0] - a[0]) * (b[0] - a[0]) + (p[1] - a[1]) * (b[1] - a[1])) / dot(looks, looks);
            if dot(d, looks) < 0.0 && (0.0..=1.0).contains(&along) && (self.bottom..=a[2] + along * (b[2] - a[2])).contains(&p[2]) {
                meets((far, looks, What::Wall));
            }
        }
        for face in &self.faces {
            let way = &face.ways[0];
            let middle = [0, 1, 2].map(|axis| way.iter().map(|p| p[axis]).sum::<f64>() / way.len() as f64);
            for (i, [a, b]) in pairs(way).enumerate() {
                // What the ray has on its left with each side: as large as the part that the corner
                // across has in the place where it goes through.
                let [a, b, c] = [a, b, middle].map(|p| less(p, o));
                let parts = [cross(b, c), cross(c, a), cross(a, b)].map(|n| dot(n, d));
                if parts.iter().all(|part| *part <= 0.0) && parts.iter().any(|part| *part < 0.0) {
                    let own = cross(less(b, a), less(c, a));
                    let looks = match &face.looks[..] {
                        [] => own,
                        all => {
                            let middle = [0, 1, 2].map(|axis| all.iter().map(|looks| looks[axis]).sum::<f64>() / all.len() as f64);
                            let corners = [all[i], all[(i + 1) % all.len()], middle];
                            let all: f64 = parts.iter().sum();
                            [0, 1, 2].map(|axis| (0..3).map(|k| parts[k] / all * corners[k][axis]).sum())
                        }
                    };
                    meets((dot(a, own) / dot(d, own), looks, What::Roof));
                }
            }
        }
        all
    }
}

impl Town {
    /// Adds a solid that stands so many metres above the plane of its tile. ([`Plane::ground`] says
    /// where the ellipsoid is.)
    pub fn add(&mut self, tile: Tile, ground: f64, solid: &Solid) {
        self.houses.push(House::new(tile, ground, solid));
    }

    /// What of all buildings somebody sees first who looks `way` from a place.
    pub fn seen(&self, from: DVec3, way: DVec3) -> Option<Seen> {
        let way = way.normalize();
        let mut first: Option<Seen> = None;
        for solid in 0..self.houses.len() {
            let most = first.map_or(f64::INFINITY, |first| first.far);
            for seen in self.seen_of(solid, from, way, most, true) {
                if first.is_none_or(|first| seen.far < first.far) {
                    first = Some(seen);
                }
            }
        }
        first
    }

    /// All that a ray meets that goes this `way` from a place, whatever is in front of it: each wall and each piece of a roof
    /// that is turned to it. In no order.
    pub fn all_seen(&self, from: DVec3, way: DVec3) -> Vec<Seen> {
        let way = way.normalize();
        (0..self.houses.len()).flat_map(|solid| self.seen_of(solid, from, way, f64::INFINITY, false)).collect()
    }

    /// How far away the two ends of a wall are that a ray has met, as high up as it has met it. `None` if that is no wall.
    pub fn ends(&self, seen: &Seen, from: DVec3, way: DVec3) -> Option<[f64; 2]> {
        let house = &self.houses[seen.solid];
        let place = house.plane.from_world(from + way.normalize() * seen.far);
        // How far beside a wall the place is, seen from above.
        let beside = |[a, b]: &[Point; 2]| {
            let ([x, y], [to_x, to_y]) = ([place.x - a[0], place.y - a[1]], [b[0] - a[0], b[1] - a[1]]);
            let part = ((x * to_x + y * to_y) / (to_x * to_x + to_y * to_y)).clamp(0.0, 1.0);
            (x - part * to_x).hypot(y - part * to_y)
        };
        let wall = house.walls.iter().filter(|_| seen.what == What::Wall).min_by(|a, b| beside(a).total_cmp(&beside(b)))?;
        Some(wall.map(|[x, y, _]| (house.plane.to_world(DVec3::new(x, y, place.z)) - from).length()))
    }

    /// What of one solid a ray meets, if that is not all farther away than `most`. `first`: nobody asks for more than the first.
    fn seen_of(&self, solid: usize, from: DVec3, way: DVec3, most: f64, first: bool) -> Vec<Seen> {
        let house = &self.houses[solid];
        let to = house.middle - from;
        let along = to.dot(way);
        if along - house.reach > most || along < -house.reach || (to - way * along).length() > house.reach {
            return Vec::new();
        }
        let plane = &house.plane;
        let [o, d] = [plane.from_world(from), DVec3::new(way.dot(plane.east), way.dot(plane.north), way.dot(plane.up))];
        let [o, d] = [o, d].map(|p| [p.x, p.y, p.z]);
        let met = if house.hangs_over {
            house.meet_any(o, d)
        } else {
            let mut all = Vec::new();
            house.meet(o, d, &mut |met| {
                all.push(met);
                !first
            });
            all
        };
        let seen = |(far, [x, y, z], what): Met| {
            let looks = plane.east * x + plane.north * y + plane.up * z;
            let kind = if what == What::Roof { house.kind } else { Kind::Plain };
            let full = if kind == Kind::Curved { looks.length() } else { 1.0 };
            Seen { far, looks: looks.normalize(), what, kind, full, solid }
        };
        met.into_iter().map(seen).collect()
    }

    /// A picture of them on the bare ellipsoid, in the light of the sun and of a clear sky, with
    /// shadows. Nothing is judged by it: it is to be looked at.
    pub fn picture(&self, view: &View) -> Vec<u8> {
        let from = view.camera.pos;
        let mut rgb = Vec::with_capacity(3 * (view.width * view.height) as usize);
        for (x, y) in (0..view.height).flat_map(|y| (0..view.width).map(move |x| (x, y))) {
            let way = pixel_ray(view, x, y).normalize();
            let ground = ray_ellipsoid(from, way).map(|(near, _)| near).filter(|near| *near > 0.0);
            let seen = self.seen(from, way).filter(|seen| ground.is_none_or(|near| seen.far < near));
            let up = |p: DVec3| {
                let g = ecef_to_geodetic(p);
                surface_normal(g.lat, g.lon)
            };
            let colour = match (&seen, ground) {
                (None, None) => [0.45, 0.62, 0.85],
                (seen, _) => {
                    let far = seen.map_or(ground.unwrap_or(0.0), |seen| seen.far);
                    let place = from + way * far;
                    let (up, looks) = (up(place), seen.map_or(up(place), |seen| seen.looks));
                    let own = match seen.map(|seen| seen.what) {
                        Some(What::Wall) => [0.74, 0.70, 0.62],
                        Some(What::Roof) => [0.62, 0.34, 0.25],
                        Some(What::Floor) => [0.4, 0.4, 0.4],
                        None => [0.36, 0.40, 0.33],
                    };
                    let sun = looks.dot(view.sun_dir).max(0.0);
                    let is_lit = sun > 0.0 && self.seen(place + looks * 0.02, view.sun_dir).is_none();
                    let light = if is_lit { sun } else { 0.0 } + 0.35 * (0.6 + 0.4 * looks.dot(up));
                    own.map(|part| part * light)
                }
            };
            rgb.extend(colour.map(|part: f64| (255.0 * srgb_oetf(part.clamp(0.0, 1.0))).round() as u8));
        }
        rgb
    }
}
