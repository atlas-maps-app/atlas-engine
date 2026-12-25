//! Land for the tests, and what is on it: that which ships, worlds that nobody lives
//! on, and an independent answer to the question what is where.
//!
//! [`Map`] knows Natural Earth's own polygons, or those that a test makes up, in
//! latitude and longitude, and nothing else: no cube, no tiles, no levels, no steps,
//! no GPU. Together with the rays of [`crate::reference`] it says what every pixel
//! has to show.

use crate::light_of;
use crate::lines::{shipped_strokes, some_roads};
use crate::reference::screen_ray;
use crate::{Rng, SUN, Shot, engine, source};
use atlas_assembler::{Content, write_world_for};
use atlas_camera::Camera;
use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::mosaic::{Builder, Cover, Mosaic, STEPS, Size};
use atlas_geo::strokes::Strokes;
use atlas_geo::{Areas, Geodetic, Place, WGS84_A, WGS84_B, ecef_to_geodetic, ray_ellipsoid};
use atlas_globe::{ALBEDO, ICE_ALBEDO, LAND_ALBEDO};
use atlas_land::size::{SLOT, Words};
use atlas_land::{Corners, Ground, Land, Lines};
use atlas_math::DVec3;
use std::f64::consts::TAU;
use std::path::PathBuf;
use std::sync::OnceLock;

/// The file of the land that ships. A test that starts the program names it: the program
/// itself looks for it where the repository has it, seen from the build folder, and that
/// may be anywhere (`CARGO_TARGET_DIR`).
pub fn shipped_file() -> PathBuf {
    file_of("land")
}

/// The files of land, lakes and ice.
pub fn shipped_files() -> [PathBuf; 3] {
    ["land", "lakes", "ice"].map(file_of)
}

fn file_of(what: &str) -> PathBuf {
    source::root().join("assets").join(format!("{what}.mosaic"))
}

/// Land in all the forms it takes on its way to the GPU, and what is on it.
pub struct World {
    pub mosaic: Mosaic,
    pub lakes: Option<Mosaic>,
    pub ice: Option<Mosaic>,
    pub rivers: Option<Strokes>,
    pub borders: Option<Strokes>,
    pub roads: Option<Strokes>,
    pub land: Land,
    pub corners: Corners,
}

impl World {
    /// Land with nothing on it.
    pub fn new(mosaic: Mosaic) -> Self {
        let (land, corners) = Land::new(&mosaic).expect("land that can be drawn");
        Self { mosaic, lakes: None, ice: None, rivers: None, borders: None, roads: None, land, corners }
    }

    pub fn of(mosaic: Mosaic, lakes: Option<Mosaic>, ice: Option<Mosaic>) -> Self {
        let ground = Ground { land: &mosaic, lakes: lakes.as_ref(), ice: ice.as_ref() };
        let (land, corners) = Land::of(ground).expect("a ground that can be drawn");
        Self { mosaic, lakes, ice, rivers: None, borders: None, roads: None, land, corners }
    }

    /// The same with lines on it.
    pub fn with(mosaic: Mosaic, lakes: Option<Mosaic>, ice: Option<Mosaic>, rivers: Option<Strokes>, borders: Option<Strokes>) -> Self {
        Self::with_all(mosaic, [lakes, ice], [rivers, borders, None])
    }

    /// Land with nothing but lines on it: rivers, borders and roads.
    pub fn with_roads(mosaic: Mosaic, lines: [Option<Strokes>; 3]) -> Self {
        Self::with_all(mosaic, [None, None], lines)
    }

    /// Land with lakes and ice, and with rivers, borders and roads.
    pub fn with_all(mosaic: Mosaic, [lakes, ice]: [Option<Mosaic>; 2], [rivers, borders, roads]: [Option<Strokes>; 3]) -> Self {
        let ground = Ground { land: &mosaic, lakes: lakes.as_ref(), ice: ice.as_ref() };
        let lines = Lines { rivers: rivers.as_ref(), borders: borders.as_ref(), roads: roads.as_ref() };
        let (land, corners) = Land::with(ground, lines).expect("a ground that can be drawn");
        Self { mosaic, lakes, ice, rivers, borders, roads, land, corners }
    }

    /// The land that ships, read as an application reads it.
    pub fn shipped() -> &'static Self {
        static WORLD: OnceLock<World> = OnceLock::new();
        WORLD.get_or_init(|| Self::new(shipped_mosaic(0)))
    }

    /// The same with the lakes and the ice that ship.
    pub fn everything() -> &'static Self {
        static WORLD: OnceLock<World> = OnceLock::new();
        WORLD.get_or_init(|| Self::of(shipped_mosaic(0), Some(shipped_mosaic(1)), Some(shipped_mosaic(2))))
    }

    /// And that with the rivers and the borders that ship.
    pub fn with_lines() -> &'static Self {
        static WORLD: OnceLock<World> = OnceLock::new();
        WORLD.get_or_init(|| {
            let [rivers, borders] = shipped_strokes().map(Some);
            Self::with(shipped_mosaic(0), Some(shipped_mosaic(1)), Some(shipped_mosaic(2)), rivers, borders)
        })
    }

    /// All that ships, with roads that do not: there are a few, which are made up.
    pub fn with_some_roads() -> &'static Self {
        static WORLD: OnceLock<World> = OnceLock::new();
        WORLD.get_or_init(|| {
            let [rivers, borders] = shipped_strokes().map(Some);
            Self::with_all(shipped_mosaic(0), [Some(shipped_mosaic(1)), Some(shipped_mosaic(2))], [rivers, borders, Some(some_roads())])
        })
    }

    /// Gives an engine the land that ships if `features` have land, as the program does, and
    /// what is on it if they have any of that. Returns what a frame needs of it.
    pub fn given(engine: &mut Engine, features: Features) -> Option<&'static Land> {
        let any = |parts: [Features; 2]| parts.iter().any(|part| features.contains(*part));
        let world = if features.contains(Features::ROADS) {
            Self::with_some_roads()
        } else if any([Features::RIVERS, Features::BORDERS]) {
            Self::with_lines()
        } else if any([Features::LAKES, Features::ICE]) {
            Self::everything()
        } else {
            Self::shipped()
        };
        world.given_to(engine, features)
    }

    pub fn given_to(&'static self, engine: &mut Engine, features: Features) -> Option<&'static Land> {
        let world = features.contains(Features::LAND).then_some(self)?;
        engine.set_land(Some(&world.corners)).expect("land for the engine");
        Some(&world.land)
    }

    /// The same as one file, in blocks of about so many bytes (`xtask world` makes such a one).
    pub fn in_one_file(&self, bytes: usize) -> Vec<u8> {
        let areas = [("land", Some(&self.mosaic)), ("lakes", self.lakes.as_ref()), ("ice", self.ice.as_ref())];
        let areas = areas.into_iter().filter_map(|(name, all)| Some((name, Content::Areas(all?))));
        let lines = [("rivers", self.rivers.as_ref()), ("borders", self.borders.as_ref())];
        let lines = lines.into_iter().filter_map(|(name, all)| Some((name, Content::Lines(all?))));
        let mut words = Words::default();
        let takes = |content: Content, i: usize| match content {
            Content::Areas(mosaic) => words.of_area(mosaic, i),
            Content::Lines(strokes) => words.of_lines(strokes, i),
        };
        write_world_for(&areas.chain(lines).collect::<Vec<_>>(), bytes, SLOT, takes).expect("a file")
    }

    /// Natural Earth's land for maps at 1:110 million, the same that [`Map::coarse`]
    /// knows, in as many levels as the land that ships.
    pub fn coarse() -> &'static Self {
        static WORLD: OnceLock<World> = OnceLock::new();
        WORLD.get_or_init(|| Self::new(atlas_assembler::mosaic(&coarse_areas(), 7).expect("tiles")))
    }

    /// Nothing but land, wherever one looks: any gap between two tiles shows.
    pub fn without_sea(levels: u8) -> Self {
        let mut builder = Builder::new(levels, Size { pieces: 6, chains: 0, corners: 0 }).unwrap();
        (0..6).for_each(|_| builder.end_piece(Cover::All, false).unwrap());
        Self::new(builder.finish().unwrap())
    }

    /// Land where this one has sea, and sea where it has land, with the very same
    /// coast.
    pub fn turned_inside_out(&self) -> Self {
        Self::new(self.all_but_the_land())
    }

    fn all_but_the_land(&self) -> Mosaic {
        let mut builder = Builder::new(self.mosaic.levels(), self.mosaic.size()).unwrap();
        for (i, piece) in self.mosaic.pieces().iter().enumerate() {
            for chain in self.mosaic.chains(i) {
                chain.iter().rev().for_each(|corner| builder.corner(*corner).unwrap());
                builder.end_chain().unwrap();
            }
            let cover = match piece.cover {
                Cover::None => Cover::All,
                Cover::All => Cover::None,
                Cover::Part { corner } => Cover::Part { corner: !corner },
            };
            builder.end_piece(cover, piece.quarters().is_some()).unwrap();
        }
        builder.finish().unwrap()
    }

    /// Whether there is land at a place given in ECEF, 1 or 0, by the outlines on the last
    /// level, in `f64`. (Not independent of the tiles, but of their drawing;
    /// `assembler/tests/mosaic.rs` holds the tiles against the map.)
    ///
    /// A half where it cannot be told: an edge that is longer than 45 steps or leaves its
    /// square, a quarter of the tile wide, is cut, and where it is cut it goes to a whole
    /// step (`atlas_land::fans`). So it may run up to three quarters of a step, 36 m,
    /// beside its line.
    pub fn shows(&self, p: DVec3) -> f64 {
        shown_by(&self.mosaic, p)
    }

    /// The same of the lakes and the ice as well.
    pub fn layers_at(&self, p: DVec3) -> Layers {
        let of = |mosaic: &Option<Mosaic>| mosaic.as_ref().map_or(0.0, |mosaic| shown_by(mosaic, p));
        [self.shows(p), of(&self.lakes), of(&self.ice)]
    }
}

/// As [`World::shows`] says.
fn shown_by(mosaic: &Mosaic, p: DVec3) -> f64 {
    const SQUARE: u16 = STEPS / 4;
    let (piece, place) = mosaic.find(atlas_geo::cube::to_unit(p), mosaic.levels() - 1);
    for edge in mosaic.chains(piece).flat_map(|chain| chain.windows(2)) {
        let low = [0, 1].map(|axis| edge[0][axis].min(edge[1][axis]));
        let high = [0, 1].map(|axis| edge[0][axis].max(edge[1][axis]));
        if [0, 1].iter().any(|axis| place[*axis] < f64::from(low[*axis]) - 0.75 || place[*axis] > f64::from(high[*axis]) + 0.75) {
            continue;
        }
        let [from, to] = [edge[0], edge[1]].map(|end| end.map(f64::from));
        let along = [to[0] - from[0], to[1] - from[1]];
        let length = along[0].hypot(along[1]);
        let leaves = (0..2).any(|axis| low[axis] < high[axis] && low[axis] / SQUARE != (high[axis] - 1) / SQUARE);
        let beside = ((place[0] - from[0]) * along[1] - (place[1] - from[1]) * along[0]).abs() / length;
        if (length > 45.0 || leaves) && beside < 0.75 {
            return 0.5;
        }
    }
    f64::from(u8::from(mosaic.winding(piece, place) != 0))
}

fn shipped_mosaic(n: usize) -> Mosaic {
    let file = std::fs::read(&shipped_files()[n]).expect("a file that ships");
    atlas_gate::mosaic(&file, 64 << 20).expect("a file that ships")
}

/// What a place on the ground can be: nothing else, in a picture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// The sea and lakes, which look the same.
    Water,
    Land,
    Ice,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Water, Self::Land, Self::Ice];
}

/// How much of something each [`Kind`] has, 0 to 1.
pub type Shares = [f64; 3];

/// Whether there is land at a place, a lake, and ice: 1 for yes, 0 for no, a half for what
/// cannot be told.
pub type Layers = [f64; 3];

/// What one sees of them. Ice is over everything, and lakes are only on land.
pub fn visible([land, lake, ice]: Layers) -> Shares {
    let dry = land.min(1.0 - lake);
    [(1.0 - dry).min(1.0 - ice), dry.min(1.0 - ice), ice]
}

/// Natural Earth's land for maps at 1:110 million.
pub fn coarse_areas() -> Areas {
    let file = std::fs::read(source::root().join("assembler/tests/data/ne_110m_land.zip")).expect("Natural Earth's land");
    atlas_gate::shapefile_areas(&atlas_gate::unzip(&file, "ne_110m_land.shp", 1 << 20).unwrap()).unwrap()
}

/// Natural Earth's land for maps at 1:110 million with lakes and ice on it that nobody has ever
/// seen, and a map of each [`Layer`](atlas_frame::Layer). Lakes have islands, some of them reach
/// across a coast; ice is on land, on lakes and at sea. All that reaches beyond 80 degrees is
/// under ice to its very coast. Many of them overlap, on the maps: the world is made of what is
/// in any of them.
pub fn made_up() -> &'static (World, [Map; 3]) {
    static MADE: OnceLock<(World, [Map; 3])> = OnceLock::new();
    MADE.get_or_init(|| {
        let (land, mut rng) = (coarse_areas(), Rng(0x1a4e_51ce));
        let polar = |area: &usize| land.rings_of(*area).flatten().any(|place| place.lat().abs() > 80 * Place::DEGREE);
        let polar = (0..land.len()).filter(polar).map(|area| land.rings_of(area).map(<[Place]>::to_vec).collect());
        let lakes: Vec<_> = (0..700).map(|_| blob(&mut rng, [-0.6, 0.7], true)).collect();
        let ice = (0..150).map(|_| blob(&mut rng, [0.0, 0.9], false)).chain(polar).collect();
        let [lakes, ice] = [lakes, ice].map(areas_of);
        let one = |areas: &Areas| atlas_assembler::union(std::slice::from_ref(areas)).expect("one area");
        let tiles = |areas: &Areas| atlas_assembler::mosaic(&one(areas), 7).expect("tiles");
        let world = World::of(tiles(&land), Some(tiles(&lakes)), Some(tiles(&ice)));
        (world, [land, lakes, ice].map(|areas| Map::new(&areas)))
    })
}

/// The rings of an area anywhere between 75 degrees north and south, with a wavy outline whose
/// radius is ten to the power of something in `radius`, in degrees, and an island in the middle
/// if there is to be one.
fn blob(rng: &mut Rng, radius: [f64; 2], island: bool) -> Vec<Vec<Place>> {
    let (lat, radius) = (rng.range(-1.0, 1.0).asin().to_degrees().clamp(-75.0, 75.0), 10f64.powf(rng.range(radius[0], radius[1])));
    let across = 1.0 / lat.to_radians().cos();
    let lon = rng.range(-1.0, 1.0) * (179.0 - 1.6 * radius * across);
    // Between 0.45 and 1.55 of its radius, so that the island stays inside.
    let mut ring = |radius: f64| {
        let (corners, waves) = (rng.range(12.0, 80.0) as u32, [(); 2].map(|()| rng.range(0.0, TAU)));
        let place = |i: u32| {
            let turn = TAU * f64::from(i) / f64::from(corners);
            let radius = radius * (1.0 + 0.35 * (3.0 * turn + waves[0]).sin() + 0.2 * (7.0 * turn + waves[1]).sin());
            Place::from_degrees(lat + radius * turn.cos(), lon + radius * turn.sin() * across).expect("a place")
        };
        (0..corners).map(place).collect::<Vec<_>>()
    };
    if island { vec![ring(radius), ring(0.25 * radius)] } else { vec![ring(radius)] }
}

fn areas_of(all: Vec<Vec<Vec<Place>>>) -> Areas {
    let (mut places, mut ring_ends, mut area_ends) = (Vec::new(), Vec::new(), Vec::new());
    for area in all {
        for ring in area {
            places.extend(ring);
            ring_ends.push(places.len() as u32);
        }
        area_ends.push(ring_ends.len() as u32);
    }
    Areas::new(places, ring_ends, area_ends).expect("areas")
}

/// Latitude and longitude, in degrees.
type Degrees = [f64; 2];

/// Outlines on a map, and which of them any meridian meets.
pub struct Map {
    /// For every degree of longitude: the edges that are there, and of which area.
    columns: Vec<Vec<(usize, [Degrees; 2])>>,
}

impl Map {
    /// Natural Earth's land for maps at 1:110 million.
    pub fn coarse() -> &'static Self {
        static MAP: OnceLock<Map> = OnceLock::new();
        MAP.get_or_init(|| Self::new(&coarse_areas()))
    }

    pub fn new(areas: &Areas) -> Self {
        let mut columns = vec![Vec::new(); 361];
        let degrees = |p: Place| [p.lat(), p.lon()].map(|steps| f64::from(steps) / f64::from(Place::DEGREE));
        for area in 0..areas.len() {
            for ring in areas.rings_of(area) {
                for (i, from) in ring.iter().enumerate() {
                    let edge = [degrees(*from), degrees(ring[(i + 1) % ring.len()])];
                    let [a, b] = edge.map(|end| (end[1] + 180.0) as usize);
                    columns[a.min(b)..=a.max(b)].iter_mut().for_each(|column| column.push((area, edge)));
                }
            }
        }
        Self { columns }
    }

    /// Whether there is land: on the way north from there the outline of some area
    /// is crossed an odd number of times. (Areas do not overlap.)
    pub fn holds(&self, [lat, lon]: Degrees) -> bool {
        let north_of = |[a, b]: [Degrees; 2]| (a[1] <= lon) != (b[1] <= lon) && a[0] + (lon - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) > lat;
        let mut crossed: Vec<usize> =
            self.columns[(lon + 180.0) as usize].iter().filter(|(_, edge)| north_of(*edge)).map(|(area, _)| *area).collect();
        crossed.sort_unstable();
        crossed.chunk_by(|a, b| a == b).any(|edges| edges.len() % 2 == 1)
    }

    /// Whether there is land at a place given in ECEF, 1 or 0.
    pub fn shows(&self, p: DVec3) -> f64 {
        let place = ecef_to_geodetic(p);
        f64::from(u8::from(self.holds([place.lat.to_degrees(), place.lon.to_degrees()])))
    }
}

/// What one pixel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    /// How much of it the ground covers, 0 to 1, by rays.
    pub ground: f64,
    /// How much of that ground is land.
    pub land: f64,
    /// And how much is ice. The rest is water.
    pub ice: f64,
    /// Whether that could not be told somewhere in it ([`World::shows`]: a half).
    pub unsure: bool,
    /// Whether the outline of some layer goes through it, be it one that nobody can see: a coast
    /// under ice.
    pub outline: bool,
}

impl Seen {
    /// The one kind that all of its ground is, if there is only one.
    pub fn only(self) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| self.shares()[*kind as usize] == 1.0)
    }

    pub fn shares(self) -> Shares {
        [1.0 - self.land - self.ice, self.land, self.ice]
    }
}

/// A pixel of a picture, across and down, or one beside it.
pub type Pixel = [i32; 2];

/// Asks `shows` for `fine` x `fine` places in a pixel, given in ECEF: 1 for land, 0 for
/// sea, a half for neither.
pub fn seen_in(view: &View, pixel: Pixel, fine: u32, shows: impl Fn(DVec3) -> f64) -> Seen {
    all_seen_in(view, pixel, fine, |p| [shows(p), 0.0, 0.0])
}

/// The same with all that is on the land.
pub fn all_seen_in(view: &View, pixel: Pixel, fine: u32, shows: impl Fn(DVec3) -> Layers) -> Seen {
    let (mut ground, mut land, mut ice, mut unsure, mut layers) = (0u32, 0.0, 0.0, false, [0.0; 3]);
    for place in ground_in(view, pixel.map(f64::from), 1.0, fine) {
        ground += 1;
        let there = shows(place);
        let here = visible(there);
        land += here[Kind::Land as usize];
        ice += here[Kind::Ice as usize];
        unsure |= here.contains(&0.5);
        layers.iter_mut().zip(there).for_each(|(sum, is)| *sum += is);
    }
    let of_the_ground = |some: f64| if ground == 0 { 0.0 } else { some / f64::from(ground) };
    let outline = layers.iter().any(|sum| *sum != 0.0 && *sum != f64::from(ground));
    Seen { ground: f64::from(ground) / f64::from(fine * fine), land: of_the_ground(land), ice: of_the_ground(ice), unsure, outline }
}

/// Where the ground is that `fine` x `fine` rays meet, in ECEF. They go through a square of the
/// picture that has its first corner at a place in it and a `side` of so many pixels.
fn ground_in(view: &View, [x, y]: [f64; 2], side: f64, fine: u32) -> impl Iterator<Item = DVec3> {
    let eye = view.camera.pos;
    (0..fine * fine).filter_map(move |i| {
        let [dx, dy] = [i % fine, i / fine].map(|at| (f64::from(at) + 0.5) / f64::from(fine) * side);
        let ray = screen_ray(view, x + dx, y + dy).normalize();
        ray_ellipsoid(eye, ray).filter(|(near, _)| *near > 0.0).map(|(near, _)| eye + ray * near)
    })
}

/// Where the four samples of a pixel are: Vulkan's "standard sample locations".
const SAMPLES: [[f64; 2]; 4] = [[0.375, 0.125], [0.875, 0.375], [0.125, 0.625], [0.625, 0.875]];

/// Whether the four samples of a pixel can have seen so much of each kind if no outline of any
/// layer is farther than `off` pixels beside its place, across or down. (Every layer is simplified
/// by itself. Between a lake that ends at the coast and that coast there may be land then, though on
/// the map nobody sees any.)
fn samples_see(view: &View, pixel: Pixel, shares: Shares, exact: f64, off: f64, shows: impl Fn(DVec3) -> Layers) -> bool {
    // What all samples up to this one can have seen together.
    let mut together = vec![[0.0; 3]];
    for sample in SAMPLES {
        // Of every layer: whether it is missing somewhere that near, and whether it is there.
        let mut layers = [[false; 2]; 3];
        let corner = [0, 1].map(|axis| f64::from(pixel[axis]) + sample[axis] - off);
        for place in ground_in(view, corner, 2.0 * off, 65) {
            layers.iter_mut().zip(shows(place)).for_each(|(layer, is)| *layer = [layer[0] || is < 1.0, layer[1] || is > 0.0]);
        }
        let all = (0..8).map(|set| [0, 1, 2].map(|layer| set >> layer & 1));
        let possible = all.filter(|set| (0..3).all(|layer| layers[layer][set[layer]])).map(|set| visible(set.map(|is| is as f64)));
        let with = |seen: Shares| together.iter().map(move |sum: &Shares| [0, 1, 2].map(|kind| sum[kind] + 0.25 * seen[kind]));
        together = possible.flat_map(with).collect();
        together.sort_unstable_by(|a, b| a.partial_cmp(b).expect("numbers"));
        together.dedup();
    }
    together.iter().any(|sum| sum.iter().zip(shares).all(|(a, b)| (a - b).abs() < exact))
}

/// Something about every pixel of a picture and those beside it, up to a number of them.
struct Picture {
    beside: i32,
    width: i32,
    seen: Vec<Seen>,
}

impl Picture {
    fn new(view: &View, beside: i32, pixel: impl Fn(Pixel) -> Seen + Sync) -> Self {
        let [width, height] = [view.width, view.height].map(|n| n as i32 + 2 * beside);
        let mut seen = vec![Seen::default(); (width * height) as usize];
        // Every thread takes some rows.
        let rows = (height as usize).div_ceil(std::thread::available_parallelism().map_or(1, |n| n.get())).max(1) as i32;
        std::thread::scope(|scope| {
            for (n, part) in seen.chunks_mut((rows * width) as usize).enumerate() {
                let pixel = &pixel;
                scope.spawn(move || {
                    let place = |i: i32| [i % width - beside, n as i32 * rows + i / width - beside];
                    part.iter_mut().enumerate().for_each(|(i, seen)| *seen = pixel(place(i as i32)));
                });
            }
        });
        Self { beside, width, seen }
    }

    fn at(&self, [x, y]: Pixel) -> Seen {
        self.seen[((y + self.beside) * self.width + x + self.beside) as usize]
    }
}

/// All pixels up to `r` away from one, itself included.
fn around([x, y]: Pixel, r: i32) -> impl Iterator<Item = Pixel> {
    (y - r..=y + r).flat_map(move |y| (x - r..=x + r).map(move |x| [x, y]))
}

/// What every pixel of a picture has to show, and those up to two beside it: a coast or the
/// horizon may run right along its border.
pub struct Expected(Picture);

impl Expected {
    /// By 16 rays for a pixel, but by the one in its middle where those in the pixels up to
    /// two away all meet the same.
    pub fn new(view: &View, shows: impl Fn(DVec3) -> f64 + Sync) -> Self {
        Self::of_all(view, |p| [shows(p), 0.0, 0.0])
    }

    /// The same with all that is on the land.
    pub fn of_all(view: &View, shows: impl Fn(DVec3) -> Layers + Sync) -> Self {
        let once = Picture::new(view, 4, |pixel| all_seen_in(view, pixel, 1, &shows));
        Self(Picture::new(view, 2, |pixel| {
            let here = once.at(pixel);
            if around(pixel, 2).all(|pixel| once.at(pixel) == here) { here } else { all_seen_in(view, pixel, 4, &shows) }
        }))
    }

    pub fn at(&self, pixel: Pixel) -> Seen {
        self.0.at(pixel)
    }

    /// Whether all pixels up to `r` away, 2 at most, show the same as far as there is ground
    /// in them: nothing but land (`Some(true)`) or nothing but sea.
    pub fn all_around(&self, pixel: Pixel, r: i32) -> Option<bool> {
        self.only(pixel, r).map(|kind| kind == Kind::Land)
    }

    /// The same for a picture with ice in it: which one of the three all of them show.
    pub fn only(&self, pixel: Pixel, r: i32) -> Option<Kind> {
        let first = self.at(pixel).only()?;
        around(pixel, r).map(|pixel| self.at(pixel)).all(|s| s.ground == 0.0 || s.only() == Some(first)).then_some(first)
    }
}

/// Whether there is something else than `land` in a pixel or in one of those around it, be it
/// so small that the rays of [`Expected`] pass beside it. An outline of a coarser level may be
/// up to 0.7 pixels beside its place, and what a pixel shows in the one next to it.
pub fn something_else_near(view: &View, pixel: Pixel, land: bool, shows: impl Fn(DVec3) -> f64) -> bool {
    something_near_but(if land { Kind::Land } else { Kind::Water }, view, pixel, |p| [shows(p), 0.0, 0.0])
}

/// The same with all that is on the land. An outline that cannot be seen is something, too: if a
/// lake ends a little beyond the coast, or a coast is under the edge of the ice, and both are
/// moved a little, each in its own way, some of the land between them may show.
pub fn something_near_but(kind: Kind, view: &View, pixel: Pixel, shows: impl Fn(DVec3) -> Layers) -> bool {
    around(pixel, 1).any(|pixel| {
        let seen = all_seen_in(view, pixel, 64, &shows);
        seen.ground > 0.0 && (seen.outline || seen.only() != Some(kind))
    })
}

/// Of a picture, in pixels.
pub type Pixels = (u32, u32);

/// From above a place, looking down by `pitch` (in degrees, all of them), with the sun
/// behind the viewer.
pub fn from(lat: f64, lon: f64, height: f64, [heading, pitch, fov]: [f64; 3], size: Pixels) -> View {
    turned(lat, lon, height, [heading, pitch, 0.0, fov], size)
}

/// The same with the head on one side.
pub fn turned(lat: f64, lon: f64, height: f64, look: [f64; 4], size: Pixels) -> View {
    let [heading, pitch, roll, fov] = look.map(f64::to_radians);
    lit(Camera::from_geodetic(Geodetic::from_degrees(lat, lon, height), heading, pitch, roll, fov), size)
}

pub fn lit(camera: Camera, (width, height): Pixels) -> View {
    View { camera, width, height, density: 1.0, sun_dir: camera.pos.normalize(), sun_illuminance: SUN, exposure: 1.0 }
}

/// An exposure for picture `n` of a test, from 1 to 2, each as far as can be from those before it.
///
/// Light becomes a number of 16 bits. Seen from close by all of the ground is in the same light, and with
/// one exposure for all pictures a colour is at one and the same place between two such numbers in every
/// pixel of them all. What it is off by there does not go away, however many pixels are added up.
pub fn exposure_of_its_own(n: usize) -> f32 {
    (n as f64 * 0.618_033_988_749_895).fract().exp2() as f32
}

/// From 2 m to 50,000 km over any place, in any direction from up to down. Every fourth
/// one is close to an edge of the cube that the tiles are on, every eighth to a corner.
pub fn anywhere(rng: &mut Rng, n: usize, size: Pixels) -> View {
    let mut under = rng.direction();
    if n % 4 == 3 {
        under = by_an_edge(rng, n / 4, 10f64.powf(-1.0 - 5.0 * (n % 64) as f64 / 64.0));
    }
    let place = ecef_to_geodetic(under * (WGS84_A / under.length()));
    let look = [rng.range(0.0, 360.0), rng.range(-90.0, 10.0), rng.range(20.0, 100.0)];
    from(place.lat.to_degrees(), place.lon.to_degrees(), 10f64.powf(rng.range(0.3, 7.7)), look, size)
}

/// A direction close to an edge of the cube that the tiles are on, for every second `n` to a
/// corner. `far`: by how much of half a face it may be beside it.
pub fn by_an_edge(rng: &mut Rng, n: usize, far: f64) -> DVec3 {
    let mut near = |far: f64| 1.0 + rng.range(-1.0, 1.0) * far;
    let mut p = [1.0, near(far), if n % 2 == 1 { near(far) } else { near(1.0) - 1.0 }];
    p.iter_mut().for_each(|v| *v = if rng.unit() < 0.5 { -*v } else { *v });
    p.rotate_left(n / 2 % 3);
    DVec3::new(p[0] * WGS84_A, p[1] * WGS84_A, p[2] * WGS84_B)
}

/// An engine that draws `world`.
pub fn engine_with(world: &World, size: Pixels) -> Engine {
    let mut engine = engine(size.0, size.1, OutputMode::LinearHdr);
    engine.set_land(Some(&world.corners)).unwrap();
    engine
}

/// A frame as an application builds it, with the land of `world` or without any.
pub fn land_frame(view: &View, world: Option<&World>, settings: Settings) -> Frame {
    let mut frame = Frame::new();
    let scene = Scene { land: world.map(|world| &world.land), ..Scene::default() };
    build_frame_with(&mut frame, view, &scene, &settings).expect("frame");
    frame
}

/// Draws a picture with land, as an application does.
pub fn shoot_land(engine: &mut Engine, view: &View, world: &World, features: Features, tier: u8) -> (Shot, usize) {
    assert_eq!(engine.output(), OutputMode::LinearHdr, "shoot_land() needs a linear engine");
    let frame = land_frame(view, Some(world), Settings { features, tier, output: OutputMode::LinearHdr });
    let stats = engine.render(&frame).expect("render");
    let (width, height) = engine.size();
    let rgba = engine.pixels().chunks_exact(8).map(|p| [0, 2, 4, 6].map(|i| light_of([p[i], p[i + 1]]))).collect();
    (Shot { width, height, rgba, stats }, frame.tiles().len())
}

/// How much of a pixel each [`Kind`] has, from its colour alone. `None` where it is black.
/// The picture must have nothing but the globe in it, and what is on that.
///
/// The three colours are not so far from lying in one plane, with black: half floats, which
/// are right to a 2000th, tell the shares to a 50th.
pub fn shares_in(rgba: [f32; 4]) -> Option<Shares> {
    let vector = |rgb: [f64; 3]| DVec3::new(rgb[0], rgb[1], rgb[2]);
    let [water, land, ice] = [ALBEDO, LAND_ALBEDO, ICE_ALBEDO].map(vector);
    let seen = vector([rgba[0], rgba[1], rgba[2]].map(f64::from));
    // seen = brightness * (w water + l land + i ice), w + l + i = 1: Cramer's rule.
    let shares = [land.cross(ice), ice.cross(water), water.cross(land)].map(|others| seen.dot(others) / water.dot(land.cross(ice)));
    let brightness = shares.iter().sum::<f64>();
    (seen.z > 0.0).then(|| shares.map(|share| share / brightness))
}

/// How much of a pixel is land, from its colour alone: in the light of the sun, however
/// bright, red and blue have another ratio on land than at sea. `None` where it is black.
/// The picture must have nothing but the globe and its land in it.
pub fn land_in(rgba: [f32; 4]) -> Option<f64> {
    let [red, blue] = [rgba[0], rgba[2]].map(f64::from);
    // red / blue = (sea red + f (land red - sea red)) / (sea blue + f (land blue - sea blue))
    let (dr, db) = (LAND_ALBEDO[0] - ALBEDO[0], LAND_ALBEDO[2] - ALBEDO[2]);
    (blue > 0.0).then(|| (red * ALBEDO[2] - blue * ALBEDO[0]) / (blue * dr - red * db))
}

/// Compares pictures of nothing but the globe and its land with what they have to show.
#[derive(Default, Debug)]
pub struct Comparison {
    /// Pixels with nothing but water around them, or nothing but land, or nothing but ice. All
    /// of them were right.
    pub clear: [u32; 3],
    /// The others, and how much of each [`Kind`] was wrong in them, and which way.
    pub coast: u32,
    off: Shares,
    bias: Shares,
    /// And those of which nobody can tell so exactly ([`Seen::unsure`]). They are not judged.
    pub unsure: u32,
    /// Pixels that seemed clear until one looked closer.
    pub thin: u32,
    /// And those of them that are right only sample by sample ([`Comparison::within`]).
    pub by_samples: u32,
    /// Pixels in which the driver has left one sample out ([`Comparison::add`]).
    pub left_out: u32,
    coarser: bool,
    /// As [`Comparison::within`] says.
    within: Option<f64>,
}

impl Comparison {
    /// Of outlines on a coarser level than those that are asked ([`something_else_near`]).
    pub fn of_a_coarser_level() -> Self {
        Self { coarser: true, ..Self::default() }
    }

    /// As strict as ever, but for pixels that seemed clear and have an outline in them all the same:
    /// around something that is thinner than the distance of two rays, as a tongue of ice near the
    /// horizon. No outline is farther beside its place than so many pixels, and each of the four samples
    /// there has to show what it can show then ([`samples_see`]).
    pub fn within(pixels: f64) -> Self {
        Self { within: Some(pixels), ..Self::default() }
    }

    /// Panics where a pixel is wrong with nothing else near it, unless only one of its four
    /// samples is, and only in three pixels at most.
    ///
    /// For they are the driver's: which way round a triangle goes it takes from the three
    /// corners, rounded and as `f32`, before it cuts off what is behind the viewer or beside
    /// the picture. If a triangle is all but a line it is now and then taken to go the other
    /// way, and is not drawn. The next sample to such a line may be in it.
    pub fn add(&mut self, view: &View, shot: &Shot, shows: impl Fn(DVec3) -> f64 + Sync) {
        let shares = |rgba| land_in(rgba).map(|land| [1.0 - land, land, 0.0]);
        self.compare(view, shot, |p| [shows(p), 0.0, 0.0], shares, 0.02);
    }

    /// The same for a picture of all that is on the land.
    pub fn add_all(&mut self, view: &View, shot: &Shot, shows: impl Fn(DVec3) -> Layers + Sync) {
        self.compare(view, shot, shows, shares_in, 0.05);
    }

    /// `shares`: what a colour says, to `exact`.
    fn compare(
        &mut self,
        view: &View,
        shot: &Shot,
        shows: impl Fn(DVec3) -> Layers + Sync,
        shares: impl Fn([f32; 4]) -> Option<Shares>,
        exact: f64,
    ) {
        let seen = Expected::of_all(view, &shows);
        for (i, rgba) in shot.rgba.iter().enumerate() {
            let pixel = [i as i32 % shot.width as i32, i as i32 / shot.width as i32];
            let here = seen.at(pixel);
            let Some(shown) = shares(*rgba).filter(|_| here.ground == 1.0) else { continue };
            // How much of the pixel is not what it should be.
            let apart = |should: Shares| shown.iter().zip(should).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            let Some(expected) = seen.only(pixel, 1) else {
                if here.unsure {
                    self.unsure += 1;
                    continue;
                }
                self.coast += 1;
                for (kind, should) in here.shares().into_iter().enumerate() {
                    self.off[kind] += (shown[kind] - should).abs();
                    self.bias[kind] += shown[kind] - should;
                }
                continue;
            };
            if apart(here.shares()) < exact {
                self.clear[expected as usize] += 1;
                continue;
            }
            // Far off near the horizon a strait can be so thin that every ray passes beside it
            // and one of the GPU's four samples does not.
            let closer = all_seen_in(view, pixel, 64, &shows);
            let mut thin = closer.only().is_none() && apart(closer.shares()) < 0.3;
            if !thin && closer.outline && self.within.is_some_and(|off| samples_see(view, pixel, shown, exact, off, &shows)) {
                self.by_samples += 1;
                thin = true;
            }
            thin |= self.coarser && something_near_but(expected, view, pixel, &shows);
            self.thin += u32::from(thin);
            self.left_out += u32::from(!thin);
            let one_sample = apart(closer.shares()) < 0.26 && self.left_out <= 3;
            assert!(thin || one_sample, "pixel {pixel:?}: {shown:?} (water, land, ice) instead of {closer:?}, in {view:?}");
        }
    }

    /// How much of a pixel at a coast is wrong, on average.
    pub fn off(&self) -> f64 {
        self.off_of(Kind::Land)
    }

    /// How much more land there is in such a pixel than there should be, on average.
    pub fn bias(&self) -> f64 {
        self.bias_of(Kind::Land)
    }

    /// How much more or less of a kind there is than there should be, on average, in a pixel
    /// where any two of them meet.
    pub fn off_of(&self, kind: Kind) -> f64 {
        self.off[kind as usize] / f64::from(self.coast)
    }

    /// How much more of it there is.
    pub fn bias_of(&self, kind: Kind) -> f64 {
        self.bias[kind as usize] / f64::from(self.coast)
    }

    /// All pixels with nothing else around them.
    pub fn all_clear(&self) -> u32 {
        self.clear.iter().sum()
    }
}
