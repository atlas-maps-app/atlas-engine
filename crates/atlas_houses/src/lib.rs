//! Buildings on the globe: which tiles of them a picture needs, and in what light they stand.
//!
//! [`Maker`] puts the meshes of all tiles (`atlas_buildings`) into one block of numbers for the GPU's memory
//! ([`Meshes`]) and keeps a list of the tiles ([`Houses`]). For every frame [`Houses::emit`] chooses those that are
//! close enough and in the picture. This crate only describes the draws; `atlas_engine` executes them.
//!
//! They stand on the ellipsoid, as everything on the globe does so far. How they are drawn:
//! `shaders/house.vert`, `shaders/house.frag` and `docs/parts/houses.md`.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod light;
pub mod shaders_gen;

use alloc::vec::Vec;
use atlas_buildings::{Link, Mesh, Solid, Vertex};
use atlas_frame::{
    Features, Frame, HOUSE_WORDS, HOUSES_WORDS, HouseDraw, HousesDraw, MAX_HOUSES, MAX_SPEC_WORDS, NEAR, OutputMode, PipelineKey, View,
};
use atlas_geo::cube::Tile;
use atlas_geo::{Plane, WGS84_A, WGS84_B};
use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use core::f64::consts::PI;
use light::Light;

/// Shader identity used in [`PipelineKey::shader`].
pub const SHADER_ID: u16 = 2;
/// Number of specialization constants (`constant_id` 0 to 5 in house.vert and house.frag).
pub const SPEC_WORDS: usize = 6;
/// Houses that are farther away are not drawn, in metres.
pub const REACH: f64 = 5_000.0;
/// Mirrors the constants in shaders/house.vert; the tests that hold pictures against the reference fail if
/// they drift apart.
pub const WALL_ALBEDO: [f64; 3] = [0.440, 0.420, 0.390];
pub const ROOF_ALBEDO: [f64; 3] = [0.330, 0.260, 0.230];

/// The most corners of a [`Piece`]: so many can be counted in 16 bits.
pub const MAX_CORNERS: usize = u16::MAX as usize;
/// And the most numbers of corners. (A closed mesh has six for a corner, and a few more if there are holes in it.)
pub const MAX_NUMBERS: usize = 8 * MAX_CORNERS;

/// So much work there may be for each byte that all meshes may take (`atlas_buildings::Solid::work`): everybody waits while
/// they are made. A flat building of n corners is n * n of it and takes 34 * n bytes, so buildings of 272 corners each
/// would come to both limits at once. (All of Monaco comes to 0.5 for each of its bytes.)
const WORK: u64 = 8;

/// Why there are no houses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Their meshes would take more memory than allowed.
    TooLarge,
    /// It would take too long to make them: they have too many corners round one thing.
    TooSlow,
    /// One of them is none (`atlas_buildings::Why::Broken`), or has more corners than can be counted.
    Broken,
}

impl Refused {
    pub fn text(self) -> &'static str {
        match self {
            Self::TooLarge => "more buildings than there is room for",
            Self::TooSlow => "buildings with so many corners that it would take too long to show them",
            Self::Broken => "a building of which no mesh can be made",
        }
    }
}

/// Meshes for the GPU's memory. The engine takes a copy; nothing else needs them.
///
/// First two words for each corner ([`Vertex`]): steps to the east and to the north, then steps up and which way it looks.
/// Then the numbers of the corners of all triangles, two in a word. They count from the first corner of their piece,
/// and none is beyond its last one.
pub struct Meshes {
    words: Vec<u32>,
    corners: u32,
    pieces: Vec<Piece>,
    id: u64,
}

/// The mesh of a tile, or of a part of it if it has more corners than can be counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// Its first corner, and how many it has.
    pub corner: u32,
    pub corners: u32,
    /// The first of its numbers, counted from the first of all, and how many there are for flat faces. Those for
    /// curved ones come after them.
    pub first: u32,
    pub flat: u32,
    pub curved: u32,
}

impl Meshes {
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    /// How many corners there are in all. The numbers begin behind them.
    pub fn corners(&self) -> u32 {
        self.corners
    }

    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// Other houses have another one.
    pub fn id(&self) -> u64 {
        self.id
    }
}

/// Where a [`Piece`] is on the globe.
#[derive(Clone, Copy, Debug)]
struct Place {
    plane: Plane,
    /// How long a step is, in metres.
    step: f64,
    /// The middle of the box around it, and how far it reaches from there, in metres on the plane.
    middle: DVec3,
    reach: DVec3,
    /// Whether it has curved faces.
    curved: bool,
}

/// All houses that there are.
pub struct Houses {
    /// One for each piece of the meshes.
    places: Vec<Place>,
    id: u64,
    /// Those that are farther away are not drawn, in metres: [`REACH`], as long as nobody wants to see more.
    pub reach: f64,
}

/// Makes houses, tile after tile.
pub struct Maker {
    /// The most bytes that all meshes may take.
    limit: usize,
    /// How much work all solids up to here were, and the one that was refused for it.
    work: u64,
    corners: Vec<u32>,
    numbers: Vec<u32>,
    pieces: Vec<Piece>,
    places: Vec<Place>,
    at_work: AtWork,
    /// How many steps the building of the last solid stands above the plane of its tile.
    ground: i16,
    /// Room for one solid.
    vertices: Vec<Vertex>,
    indices: Vec<u16>,
    links: Vec<Link>,
}

/// The piece that solids are added to.
struct AtWork {
    plane: Plane,
    /// How many steps a metre has.
    steps: f64,
    /// Its first corner.
    corner: usize,
    /// The numbers of the corners of its flat and of its curved faces.
    flat: Vec<u16>,
    curved: Vec<u16>,
    /// The box around all corners.
    low: [i16; 3],
    high: [i16; 3],
}

impl AtWork {
    fn on(plane: Plane, steps: f64, corner: usize) -> Self {
        Self { plane, steps, corner, flat: Vec::new(), curved: Vec::new(), low: [i16::MAX; 3], high: [i16::MIN; 3] }
    }
}

impl Maker {
    /// `limit`: the most bytes that all meshes may take.
    pub fn new(limit: usize) -> Self {
        let nowhere = Plane { origin: DVec3::ZERO, east: DVec3::X, north: DVec3::Y, up: DVec3::Z };
        Self {
            // (More could not be counted.)
            limit: limit.min(1 << 30),
            work: 0,
            corners: Vec::new(),
            numbers: Vec::new(),
            pieces: Vec::new(),
            places: Vec::new(),
            at_work: AtWork::on(nowhere, 1.0, 0),
            ground: 0,
            vertices: Vec::new(),
            indices: Vec::new(),
            links: Vec::new(),
        }
    }

    /// What is added from now on is in this tile, in which a metre has so many `steps`.
    pub fn tile(&mut self, tile: Tile, steps: f64) {
        self.keep();
        (self.at_work.plane, self.at_work.steps, self.ground) = (Plane::of(tile), steps, 0);
    }

    /// Adds a solid. `joined`: it belongs to the same building as the one before, and stands on the same ground. That is
    /// one height all over, the one that the ellipsoid has where the building begins.
    pub fn add(&mut self, solid: &Solid<'_>, joined: bool) -> Result<(), Refused> {
        self.work = self.work.saturating_add(solid.work());
        if self.work > WORK * self.limit as u64 {
            return Err(Refused::TooSlow);
        }
        let (plane, steps) = (self.at_work.plane, self.at_work.steps);
        if !joined {
            let [east, north] = solid.corners.first().map_or([0; 2], |at| *at).map(|at| f64::from(at) / steps);
            self.ground = (plane.ground(east, north).unwrap_or(0.0) * steps).round() as i16;
        }
        fn at_least<T: Clone + Default>(room: &mut Vec<T>, count: usize) {
            if room.len() < count {
                room.resize(count, T::default());
            }
        }
        let [vertices, indices] = solid.most();
        at_least(&mut self.vertices, vertices);
        at_least(&mut self.indices, indices);
        at_least(&mut self.links, solid.room());
        let mut mesh = Mesh::new(&mut self.vertices, &mut self.indices);
        // (Nobody sees the floor of what stands on the ground.)
        mesh.add(solid, self.ground, solid.bottom > 0, &mut self.links).map_err(|_| Refused::Broken)?;
        let [vertices, flat, curved] = [mesh.vertices().len(), mesh.indices().len(), mesh.curved().len()];

        let there = self.at_work.flat.len() + self.at_work.curved.len();
        let words = self.corners.len() + self.numbers.len() + 2 * vertices + (there + flat + curved).div_ceil(2);
        if 4 * words > self.limit {
            return Err(Refused::TooLarge);
        }
        if flat + curved > MAX_NUMBERS {
            return Err(Refused::Broken);
        }
        if self.corners.len() / 2 - self.at_work.corner + vertices > MAX_CORNERS || there + flat + curved > MAX_NUMBERS {
            self.keep();
        }
        let it = &mut self.at_work;
        let first = (self.corners.len() / 2 - it.corner) as u16;
        for Vertex { at, normal } in &self.vertices[..vertices] {
            let [east, north, up] = at.map(|steps| u32::from(steps as u16));
            let [a, b] = normal.map(|part| u32::from(part as u8));
            self.corners.extend([east | north << 16, up | a << 16 | b << 24]);
            it.low = core::array::from_fn(|i| it.low[i].min(at[i]));
            it.high = core::array::from_fn(|i| it.high[i].max(at[i]));
        }
        it.flat.extend(self.indices[..flat].iter().map(|corner| first + corner));
        it.curved.extend(self.indices[self.indices.len() - curved..].iter().map(|corner| first + corner));
        Ok(())
    }

    /// Puts away the piece at work, if there is anything in it. The next one is in the same tile.
    fn keep(&mut self) {
        let (plane, steps, corner) = (self.at_work.plane, self.at_work.steps, self.corners.len() / 2);
        let done = core::mem::replace(&mut self.at_work, AtWork::on(plane, steps, corner));
        if corner == done.corner {
            return;
        }
        self.pieces.push(Piece {
            corner: done.corner as u32,
            corners: (corner - done.corner) as u32,
            first: 2 * self.numbers.len() as u32,
            flat: done.flat.len() as u32,
            curved: done.curved.len() as u32,
        });
        let curved = !done.curved.is_empty();
        let mut numbers = done.flat.into_iter().chain(done.curved).map(u32::from);
        while let Some(one) = numbers.next() {
            self.numbers.push(one | numbers.next().unwrap_or(0) << 16);
        }
        let step = 1.0 / steps;
        let [low, high] = [done.low, done.high].map(|[x, y, z]| DVec3::new(x.into(), y.into(), z.into()) * step);
        self.places.push(Place { plane, step, middle: (low + high) * 0.5, reach: (high - low) * 0.5, curved });
    }

    /// `None` if there is not a single house.
    pub fn finish(mut self) -> Option<(Houses, Meshes)> {
        self.keep();
        let Self { corners: mut words, numbers, pieces, places, .. } = self;
        let corners = (words.len() / 2) as u32;
        words.extend(numbers);
        // (FNV-1a, but by whole words. Never 0. Where they stand on the globe is no part of it.)
        let id = words.iter().fold(0xcbf2_9ce4_8422_2325u64, |id, word| (id ^ u64::from(*word)).wrapping_mul(0x100_0000_01b3)).max(1);
        (corners > 0).then_some((Houses { places, id, reach: REACH }, Meshes { words, corners, pieces, id }))
    }
}

/// What a picture is seen through: the way to its right, up in it and ahead (ECEF). The first two are so long that at the
/// right and at the upper edge of the picture something is as far aside as it is ahead.
struct Lens {
    eye: DVec3,
    across: DVec3,
    up: DVec3,
    ahead: DVec3,
}

impl Houses {
    /// How many pieces there are ([`Meshes::pieces`]).
    pub fn pieces(&self) -> usize {
        self.places.len()
    }

    /// The middle of the first house (ECEF metres), or of the tile that it is in.
    pub fn somewhere(&self) -> DVec3 {
        self.places.first().map_or(DVec3::ZERO, |place| place.plane.to_world(place.middle))
    }

    /// Adds the houses to a frame that are in the picture and no farther away than [`Self::reach`]: the closest tiles
    /// first, and as many as a frame has room for. Whether there are any. `moon` is as [`Light::of`] wants it.
    ///
    /// (The one who calls it is compiled to be small. Made a part of that, this would be, too, and take longer.)
    #[inline(never)]
    pub fn emit(&self, frame: &mut Frame, view: &View, moon: Option<(DVec3, f64)>, features: Features, output: OutputMode) -> bool {
        let camera = &view.camera;
        let upright = (0.5 * camera.fov_y).tan();
        let across = upright * f64::from(view.width) / f64::from(view.height);
        let lens =
            Lens { eye: camera.pos, across: camera.right() * (1.0 / across), up: camera.up() * (1.0 / upright), ahead: camera.forward() };
        // The closest ones so far, the closest first.
        let mut near = [(0.0, 0u32); MAX_HOUSES];
        let mut count = 0;
        for (piece, place) in self.places.iter().enumerate() {
            let Some(far) = place.in_sight(&lens, self.reach) else { continue };
            let at = near[..count].partition_point(|(other, _)| *other <= far);
            if at < MAX_HOUSES {
                count = (count + 1).min(MAX_HOUSES);
                near.copy_within(at..count - 1, at + 1);
                near[at] = (far, piece as u32);
            }
        }
        if count == 0 {
            return false;
        }
        let light = Light::of(view, moon, features);
        frame.houses = HousesDraw { id: self.id, key: pipeline_key(features, output), push: shared(&light, view) };
        for (_, piece) in &near[..count] {
            let place = &self.places[*piece as usize];
            // (There are no more of them than a frame has room for.)
            let _ = frame.push_house(HouseDraw { piece: *piece, curved: place.curved, push: place.push(&lens, &light) });
        }
        true
    }
}

impl Place {
    /// How far away it is, if that is no more than `most`, and if some of it can be in the picture.
    fn in_sight(&self, lens: &Lens, most: f64) -> Option<f64> {
        let eye = self.plane.from_world(lens.eye) - self.middle;
        let beyond = |at: f64, reach: f64| (at.abs() - reach).max(0.0);
        let far = DVec3::new(beyond(eye.x, self.reach.x), beyond(eye.y, self.reach.y), beyond(eye.z, self.reach.z)).length();
        // Whether some of the box is on the inner side of what bounds the picture there. (A box can be so for each side of
        // the picture and be beside it all the same. Then it is drawn for nothing.)
        let axes = [self.plane.east, self.plane.north, self.plane.up];
        let inside = |way: DVec3, least: f64| {
            let [x, y, z] = axes.map(|axis| axis.dot(way));
            let most = x.abs() * self.reach.x + y.abs() * self.reach.y + z.abs() * self.reach.z;
            most - (x * eye.x + y * eye.y + z * eye.z) >= least
        };
        let Lens { across, up, ahead, .. } = *lens;
        // (What is no number is not near, nor inside.)
        let is_seen = far <= most
            && inside(ahead, NEAR)
            && [ahead + across, ahead - across, ahead + up, ahead - up].into_iter().all(|way| inside(way, 0.0));
        if !is_seen {
            return None;
        }
        self.hidden(lens.eye).map(|_| far)
    }

    /// Up to where the Earth hides what is there, seen from the viewer in the axes of the tile: how much higher that is for a
    /// step to the east, for one to the north, and how high above the viewer it begins. Nothing if all of the piece
    /// is hidden.
    ///
    /// What touches the Earth on its way from the viewer makes a cone, with the horizon on it. Here it is the plane that
    /// touches this cone in the direction of the piece. Beside that line it is higher than the cone, by the square of how far
    /// beside over the diameter of the Earth at most: that is 15 mm for the corners of a tile of level 14.
    fn hidden(&self, eye: DVec3) -> Option<[f64; 3]> {
        let Self { plane, middle, reach, .. } = self;
        // Where the Earth is a ball with a radius of 1.
        let ball = DVec3::new(1.0 / WGS84_A, 1.0 / WGS84_A, 1.0 / WGS84_B);
        let (from, to) = (eye.mul_elem(ball), plane.to_world(*middle).mul_elem(ball));
        if from.dot(to) >= to.length() {
            // It is on this side of the horizon, where the Earth hides nothing. So that is far below all houses.
            return Some([0.0, 0.0, -1.0e9]);
        }
        // Where the horizon is in that direction, and which way the Earth looks there: on a ball that is the same.
        let far = from.dot(from);
        let aside = (to - from * (from.dot(to) / far)).normalize();
        let horizon = from * (1.0 / far) + aside * (1.0 - 1.0 / far).max(0.0).sqrt();
        let [x, y, z] = [plane.east, plane.north, plane.up].map(|axis| axis.dot(horizon.mul_elem(ball)));
        let (east, north) = (-x / z, -y / z);
        let at = *middle - plane.from_world(eye);
        let highest = at.z + reach.z - (east * at.x + north * at.y) + east.abs() * reach.x + north.abs() * reach.y;
        // (Farther than a quarter of the way round the Earth no height is enough.)
        (z > 0.0 && highest > 0.0).then_some([east, north, 0.0])
    }

    /// The push constants of its own: from the last word of `air_x` on in shaders/house.vert. Here, and in [`shared`],
    /// houses are narrowed to `f32`. What is far from the origin is taken from what the viewer is before that, so
    /// nothing gets lost that anybody could see.
    fn push(&self, lens: &Lens, light: &Light) -> [u32; HOUSE_WORDS] {
        let plane = &self.plane;
        let eye = plane.from_world(lens.eye) * (1.0 / self.step);
        let turned = |way: DVec3| [plane.east.dot(way), plane.north.dot(way), plane.up.dot(way)];
        let [east, north, _] = turned(light.from);
        // (In a picture of Vulkan's the second number grows on the way down. What is hidden as a whole is not drawn.)
        let hidden = self.hidden(lens.eye).unwrap_or_default();
        let ways = [lens.across, -lens.up, lens.ahead].map(|way| turned(way * self.step));
        let rows = [0, 1, 2].map(|i| [ways[i][0], ways[i][1], ways[i][2], hidden[i]]);
        narrowed([east, eye.x, eye.y, eye.z, north].iter().chain(rows.iter().flatten()))
    }
}

/// The push constants that all houses of a picture share: how bright each light makes a white surface, as the output
/// shows it, and the light in the air.
fn shared(light: &Light, view: &View) -> [u32; HOUSES_WORDS] {
    let exposure = f64::from(view.exposure);
    let on_white = [light.direct, light.all, light.up, light.side].map(|color| color.map(|light| light * exposure / PI));
    narrowed(on_white.iter().flatten().chain(&light.air.map(|light| light * exposure)))
}

fn narrowed<'a, const N: usize>(mut numbers: impl Iterator<Item = &'a f64>) -> [u32; N] {
    core::array::from_fn(|_| (numbers.next().map_or(0.0, |number| *number) as f32).to_bits())
}

/// The program for flat faces that this configuration needs. Settings that cannot affect it are normalised away, so
/// they never cause a second one.
pub fn pipeline_key(features: Features, output: OutputMode) -> PipelineKey {
    let dither = features.contains(Features::DITHER) && output.steps() != 0;
    let mut spec = [0; MAX_SPEC_WORDS];
    spec[0] = features.contains(Features::ATMOSPHERE) as u32;
    spec[2] = output.encoding();
    spec[3] = dither as u32;
    spec[4] = if dither { output.steps() } else { 1 };
    spec[5] = (NEAR as f32).to_bits();
    PipelineKey { shader: SHADER_ID, spec_len: SPEC_WORDS as u8, spec }
}

/// The one for curved faces that goes with it.
pub fn curved(mut key: PipelineKey) -> PipelineKey {
    key.spec[1] = 1;
    key
}

/// Whether the programs can be made as `houses` says, and whether its numbers and those of `each` are some. The engine
/// asks before it does anything, because the driver checks none of this.
pub fn check(houses: &HousesDraw, each: &[HouseDraw]) -> Result<(), &'static str> {
    let PipelineKey { shader, spec_len, spec: [atmosphere, curved, encoding, dither, steps, near, others @ ..] } = houses.key;
    if shader != SHADER_ID || usize::from(spec_len) != SPEC_WORDS || others.iter().any(|word| *word != 0) {
        return Err("not a program for houses");
    }
    if atmosphere > 1 || curved != 0 || dither > 1 || encoding > OutputMode::Hdr10Pq.encoding() || near != (NEAR as f32).to_bits() {
        return Err("a program for houses with settings that do not exist");
    }
    if dither == 1 && (encoding == OutputMode::LinearHdr.encoding() || !matches!(steps, 255 | 1023)) {
        return Err("dithering is made for the steps of 8 and of 10 bits");
    }
    if each.iter().flat_map(|house| &house.push).chain(&houses.push).any(|word| !f32::from_bits(*word).is_finite()) {
        return Err("houses whose place or light is no number");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_buildings::Roof;
    use atlas_geo::cube::to_unit;
    use atlas_geo::{Geodetic, ecef_to_geodetic, enu_basis, geodetic_to_ecef, ray_ellipsoid};

    const HERE: Tile = Tile { level: 14, face: 2, x: 5_000, y: 9_000 };
    const STEPS: f64 = 32.0;
    const WIDE: i16 = 80;
    const HIGH: i16 = 100;

    /// The way round a square house, from this corner on.
    fn square([x, y]: [i16; 2]) -> [[i16; 2]; 4] {
        [[x, y], [x + WIDE, y], [x + WIDE, y + WIDE], [x, y + WIDE]]
    }

    fn flat(maker: &mut Maker, at: [i16; 2]) -> Result<(), Refused> {
        maker.add(&Solid::prism(&square(at), &[4], 0, HIGH), false)
    }

    /// One with a tent on it, 60 steps high, whose sides count as curved.
    fn tent(maker: &mut Maker, at: [i16; 2]) -> Result<(), Refused> {
        let corners = square(at);
        let foot = |i: usize| [corners[i][0], corners[i][1], 0];
        let nodes = [foot(0), foot(1), foot(2), foot(3), [at[0] + WIDE / 2, at[1] + WIDE / 2, 60]];
        let roof = Roof {
            nodes: &nodes,
            normals: &[[0, 0]; 5],
            ways: &[4, 5, 8, 5, 6, 8, 6, 7, 8, 7, 4, 8],
            ends: &[3, 6, 9, 12],
            faces: &[1, 2, 3, 4],
            ..Roof::default()
        };
        maker.add(&Solid { roof, ..Solid::prism(&corners, &[4], 0, HIGH) }, false)
    }

    /// Where a corner is, in the words for the GPU.
    fn place(meshes: &Meshes, corner: usize) -> [i64; 3] {
        let [a, b] = [meshes.words[2 * corner], meshes.words[2 * corner + 1]];
        [a as i16, (a >> 16) as i16, b as i16].map(i64::from)
    }

    /// Six times how much room there is between some of the triangles and the plane. All of their corners belong to
    /// their piece.
    fn volume(meshes: &Meshes, piece: &Piece, numbers: core::ops::Range<u32>) -> i64 {
        let number = |i: u32| (meshes.words[(2 * meshes.corners + i / 2) as usize] >> (16 * (i % 2))) & 0xffff;
        let corner = |i: u32| {
            assert!(number(i) < piece.corners, "a corner of another piece");
            place(meshes, (piece.corner + number(i)) as usize)
        };
        let of = |i: u32| {
            let [a, b, c] = [corner(i), corner(i + 1), corner(i + 2)];
            a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2]) + a[2] * (b[0] * c[1] - b[1] * c[0])
        };
        numbers.step_by(3).map(of).sum()
    }

    #[test]
    fn a_house_stands_where_the_earth_is() {
        // (5 km wide. In a tile of level 14 the Earth is nowhere so much as half a step away from the plane.)
        let tile = Tile { level: 11, face: 2, x: 600, y: 1_100 };
        let (plane, steps) = (Plane::of(tile), 8.0);
        let mut maker = Maker::new(1 << 20);
        maker.tile(tile, steps);
        let places = [[0, 0], [16_000, 0], [-15_000, -17_000], [9_000, 18_000], [200, -9_000]];
        for at in places {
            flat(&mut maker, at).unwrap();
            // A part of it that begins elsewhere, on the same ground.
            maker.add(&Solid::prism(&square([at[0] / 2, at[1] / 2]), &[4], 0, HIGH), true).unwrap();
        }
        let (houses, meshes) = maker.finish().unwrap();
        assert_eq!((houses.pieces(), meshes.pieces().len()), (1, 1));
        let each = meshes.corners() as usize / (2 * places.len());
        let mut lowest = 0;
        for (i, at) in places.iter().enumerate() {
            let foot = |solid: usize| (0..each).map(|corner| place(&meshes, (2 * i + solid) * each + corner)[2]).min().unwrap();
            let height = |up: i64| {
                let [east, north, up] = [i64::from(at[0]), i64::from(at[1]), up].map(|at| at as f64 / steps);
                ecef_to_geodetic(plane.to_world(DVec3::new(east, north, up))).height
            };
            assert!(height(foot(0)).abs() < 0.501 / steps, "it stands {} m above the Earth", height(foot(0)));
            assert_eq!(foot(1), foot(0), "a part of it stands on other ground");
            lowest = lowest.min(foot(0));
        }
        // (Or this would say nothing: 0.7 m.)
        assert!(lowest <= -5, "{lowest}");
    }

    /// Always the same numbers between 0 and 1.
    fn always_the_same(mut state: u64) -> impl FnMut() -> f64 {
        move || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 32) as f64 / 4_294_967_296.0
        }
    }

    /// What `shaders/house.vert` makes of a corner in 32 bits is held against the same in 64.
    #[test]
    fn a_corner_stays_in_its_place_in_32_bits() {
        let mut some = always_the_same(11);
        // So many metres it is off: seen from no farther away than a tile is wide, and from up to 5 km.
        let mut worst = [0f64; 2];
        for i in 0..200_000 {
            let there = DVec3::new(some() - 0.5, some() - 0.5, some() - 0.5).normalize();
            let plane = Plane::of(Tile::seen(there, 14).0);
            let place = Place { plane, step: 1.0 / STEPS, middle: DVec3::ZERO, reach: DVec3::new(306.0, 306.0, 100.0), curved: false };
            // Somebody who looks at it from any side, through a lens of 50 degrees.
            let corner = [some() - 0.5, some() - 0.5, some()].map(|part| (part * 19_000.0) as i16);
            let to = DVec3::new(f64::from(corner[0]), f64::from(corner[1]), f64::from(corner[2])) * place.step;
            let far = if i % 2 == 0 { 600.0 } else { 5_000.0 };
            let from = to + DVec3::new(some() - 0.5, some() - 0.5, some()).normalize() * (far * some()).max(2.0);
            let eye = plane.to_world(from);
            let ahead = (plane.to_world(to) - eye).normalize();
            let right = ahead.cross(there).normalize();
            let tan = 25f64.to_radians().tan();
            let lens = Lens { eye, across: right * (1.0 / tan), up: right.cross(ahead) * (1.0 / tan), ahead };
            let nothing = Light { from: there, direct: [0.0; 3], all: [0.0; 3], up: [0.0; 3], side: [0.0; 3], air: [0.0; 3] };
            let push = place.push(&lens, &nothing).map(f32::from_bits);
            let way: [f32; 3] = core::array::from_fn(|axis| f32::from(corner[axis]) - push[1 + axis]);
            let row = |row: usize| (0..3).map(|axis| push[5 + 4 * row + axis] * way[axis]).sum::<f32>();
            // It is right ahead.
            let off = DVec3::new(f64::from(row(0)) * tan, f64::from(row(1)) * tan, f64::from(row(2)) - (from - to).length());
            worst[i % 2] = worst[i % 2].max(off.length());
        }
        println!("up to {:.3} mm off its place 600 m away, and {:.3} mm at 5 km", 1e3 * worst[0], 1e3 * worst[1]);
        assert!(worst[0] < 2e-4 && worst[1] < 2e-3, "{worst:?} m");
    }

    #[test]
    fn the_earth_hides_what_no_ray_gets_to() {
        let mut some = always_the_same(7);
        let [mut before, mut behind, mut gone] = [0; 3];
        let mut worst = 0f64;
        for _ in 0..4_000 {
            // From 2 m to 2,000 km above any place, to a tile that is a little on this side of the horizon, or up to 20 degrees
            // behind it, or anywhere on the far side.
            let height = 2.0 * 1.0e6f64.powf(some());
            let [turned, aside] = [some() * 2.0 * PI, some() * 2.0 * PI];
            let below = Geodetic { lat: (2.0 * some() - 1.0).asin(), lon: turned, height };
            let eye = geodetic_to_ecef(below);
            let (east, north, up) = enu_basis(below.lat, below.lon);
            let behind_it = if some() < 0.1 { 3.0 * some() } else { 0.35 * some().powi(4) - 0.002 * some() };
            let way = (WGS84_A / (WGS84_A + height)).acos() + behind_it;
            let there = up * way.cos() + (east * aside.cos() + north * aside.sin()) * way.sin();
            let plane = Plane::of(Tile::seen(to_unit(there * WGS84_A), 14).0);
            let place = Place {
                plane,
                step: 1.0 / STEPS,
                middle: DVec3::new(100.0 * some(), -100.0 * some(), 400.0 * some()),
                reach: DVec3::new(200.0, 150.0, 5.0),
                curved: false,
            };
            // How high a point has to be over a place on the plane for a ray to get there.
            let lowest = |x: f64, y: f64| {
                let is_free = |up: f64| {
                    let to = plane.to_world(DVec3::new(x, y, up)) - eye;
                    ray_ellipsoid(eye, to.normalize()).is_none_or(|(near, far)| near > to.length() || far < 0.0)
                };
                let (mut low, mut high) = (-1.0, 4.0e6);
                for _ in 0..80 {
                    let middle = 0.5 * (low + high);
                    *(if is_free(middle) { &mut high } else { &mut low }) = middle;
                }
                high
            };
            let from = plane.from_world(eye);
            let top = place.middle.z + place.reach.z;
            let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (0.0, 0.0)]
                .map(|(x, y)| (place.middle.x + x * place.reach.x, place.middle.y + y * place.reach.y));
            match place.hidden(eye) {
                None => {
                    gone += 1;
                    assert!(corners.iter().all(|(x, y)| lowest(*x, *y) > top - 0.02), "some of it is to be seen");
                }
                Some([_, _, far]) if far < -1.0e6 => {
                    before += 1;
                    assert!(lowest(place.middle.x, place.middle.y) < 0.02, "the Earth hides some of it");
                }
                Some([to_the_east, to_the_north, above]) => {
                    behind += 1;
                    for (x, y) in corners {
                        let lifted = from.z + to_the_east * (x - from.x) + to_the_north * (y - from.y) + above;
                        let off = lifted - lowest(x, y);
                        // (Not more than its square over the diameter, so far beside: 330 m.)
                        assert!((-0.001..0.0095).contains(&off), "{off} m too much is hidden, from {height} m");
                        worst = worst.max(off);
                    }
                }
            }
        }
        assert!(before > 100 && behind > 300 && gone > 300, "{before} on this side, {behind} behind the horizon, {gone} hidden");
        assert!(worst > 0.002, "{worst}");
    }

    #[test]
    fn a_tile_with_too_many_corners_comes_in_pieces() {
        let mut maker = Maker::new(1 << 24);
        // Nothing comes from a tile that has none.
        maker.tile(Tile { x: 4_999, ..HERE }, STEPS);
        maker.tile(HERE, STEPS);
        // On a grid, every third one with a tent.
        let count = 12_000;
        for i in 0..count {
            let at = [i % 120 - 60, i / 120 - 50].map(|n| (n * 100) as i16);
            if i % 3 == 0 { tent(&mut maker, at) } else { flat(&mut maker, at) }.unwrap();
        }
        maker.tile(Tile { x: 5_001, ..HERE }, STEPS);
        flat(&mut maker, [0, 0]).unwrap();
        let (houses, meshes) = maker.finish().unwrap();
        let pieces = meshes.pieces();
        // (Two at least for the first tile, and one for the second.)
        assert!(pieces.len() >= 3 && houses.pieces() == pieces.len(), "{} pieces", pieces.len());
        let (mut next, mut first) = (0, 0);
        let square = i64::from(WIDE) * i64::from(WIDE);
        let mut inside = [0; 2];
        for piece in pieces {
            assert!(piece.corner == next && piece.first == first && piece.corners as usize <= MAX_CORNERS, "{piece:?}");
            assert!((piece.flat + piece.curved) as usize <= MAX_NUMBERS);
            next += piece.corners;
            first = (first + piece.flat + piece.curved).next_multiple_of(2);
            let curved = piece.first + piece.flat;
            inside[0] += volume(&meshes, piece, piece.first..curved);
            inside[1] += volume(&meshes, piece, curved..curved + piece.curved);
        }
        assert_eq!((next, meshes.words().len() as u32), (meshes.corners(), 2 * meshes.corners() + first / 2));
        // What is under the roofs, and under the tents if there were no walls: they are 100 and 160 steps high.
        let (tents, all) = (i64::from((count + 2) / 3), i64::from(count) + 1);
        let walls = 6 * square * i64::from(HIGH) * all;
        let above = 2 * square * 60 * tents;
        assert_eq!(inside.iter().sum::<i64>(), walls + above);
        // (All of what is curved, by itself.)
        assert!(inside[1] != 0 && pieces.iter().map(|piece| i64::from(piece.curved)).sum::<i64>() == 12 * tents);
        assert_eq!(pieces.last().map(|piece| piece.curved), Some(0));
    }

    #[test]
    fn no_more_memory_than_allowed() {
        let made = |limit: usize, count: i16| {
            let mut maker = Maker::new(limit);
            maker.tile(HERE, STEPS);
            (0..count).try_for_each(|i| flat(&mut maker, [200 * i, 0]))?;
            Ok(maker.finish().map(|(_, meshes)| 4 * meshes.words().len()))
        };
        assert_eq!(made(1 << 20, 0), Ok(None), "nothing is something");
        for count in 1..12 {
            let bytes = made(1 << 20, count).unwrap().unwrap();
            assert_eq!(made(bytes, count), Ok(Some(bytes)));
            assert_eq!(made(bytes - 4, count), Err(Refused::TooLarge));
            assert_eq!(made(bytes, count + 1), Err(Refused::TooLarge));
        }
    }

    /// A comb of so many teeth has four corners for each, and two more.
    fn comb(teeth: i16) -> Vec<[i16; 2]> {
        let tooth = |i: i16| [[4 * i + 4, 0], [4 * i + 2, 0], [4 * i + 2, 90], [4 * i, 90]];
        [[0, -50], [4 * teeth, -50]].into_iter().chain((0..teeth).rev().flat_map(tooth)).collect()
    }

    /// What is cut into triangles takes as long as the square of its corners, and few bytes. So whoever wants to keep
    /// somebody waiting makes buildings of many corners.
    #[test]
    fn no_more_work_than_there_is_time_for() {
        let made = |limit: usize, teeth: i16, count: usize| {
            let comb = comb(teeth);
            let ends = [comb.len() as u16];
            let mut maker = Maker::new(limit);
            maker.tile(HERE, STEPS);
            let added = (0..count).try_for_each(|_| maker.add(&Solid::prism(&comb, &ends, 0, HIGH), false));
            added.map(|()| 4 * maker.finish().unwrap().1.words().len())
        };
        // 1,002 corners each: 1,004,004 of work, of which there may be 8 for each of 1,048,576 bytes.
        assert!(made(1 << 20, 250, 8).unwrap() < 1 << 19);
        assert_eq!(made(1 << 20, 250, 9), Err(Refused::TooSlow));
        // The same corners in smaller buildings are no such thing: those are refused when they are too large.
        let bytes = made(1 << 20, 25, 90).unwrap();
        assert_eq!((made(bytes, 25, 90), made(bytes, 25, 91)), (Ok(bytes), Err(Refused::TooLarge)));
    }

    #[test]
    fn what_is_no_building_is_refused() {
        let mut maker = Maker::new(1 << 20);
        maker.tile(HERE, STEPS);
        // Its way round ends where there is no corner.
        assert_eq!(maker.add(&Solid::prism(&square([0, 0]), &[7], 0, HIGH), false), Err(Refused::Broken));
        // And what is drawn is known by a name: that of what is in the memory.
        let id = |at: [i16; 2]| {
            let mut maker = Maker::new(1 << 20);
            maker.tile(HERE, STEPS);
            flat(&mut maker, at).unwrap();
            let (houses, meshes) = maker.finish().unwrap();
            assert_eq!(houses.id, meshes.id());
            meshes.id()
        };
        assert!(id([0, 0]) == id([0, 0]) && id([0, 0]) != id([0, 1]) && id([0, 0]) != 0);
    }
}
