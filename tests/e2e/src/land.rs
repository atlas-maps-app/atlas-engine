//! Land for the tests: the one that ships, worlds that nobody lives on, and an
//! independent answer to the question where land is.
//!
//! [`Map`] knows Natural Earth's own polygons, in latitude and longitude, and
//! nothing else: no cube, no tiles, no levels, no steps, no GPU. Together with
//! the rays of [`crate::reference`] it says what every pixel has to show.

use crate::reference::screen_ray;
use crate::{Shot, source};
use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::mosaic::{Builder, Cover, Mosaic, STEPS, Size};
use atlas_geo::{Areas, Place, ecef_to_geodetic, ray_ellipsoid};
use atlas_globe::{ALBEDO, LAND_ALBEDO};
use atlas_land::{Corners, Land};
use atlas_math::{DVec3, f16_to_f32};
use std::path::PathBuf;
use std::sync::OnceLock;

/// The file of the land that ships. A test that starts the program names it: the program
/// itself looks for it where the repository has it, seen from the build folder, and that
/// may be anywhere (`CARGO_TARGET_DIR`).
pub fn shipped_file() -> PathBuf {
    source::root().join("assets/land.mosaic")
}

/// Land in all the forms it takes on its way to the GPU.
pub struct World {
    pub mosaic: Mosaic,
    pub land: Land,
    pub corners: Corners,
}

impl World {
    pub fn new(mosaic: Mosaic) -> Self {
        let (land, corners) = Land::new(&mosaic).expect("land that can be drawn");
        Self { mosaic, land, corners }
    }

    /// The land that ships, read as an application reads it.
    pub fn shipped() -> &'static Self {
        static WORLD: OnceLock<World> = OnceLock::new();
        WORLD.get_or_init(|| {
            let file = std::fs::read(shipped_file()).expect("the land that ships");
            Self::new(atlas_gate::mosaic(&file, 64 << 20).expect("the land that ships"))
        })
    }

    /// Gives an engine the land that ships if `features` have land, as the program does,
    /// and returns what a frame needs of it.
    pub fn given(engine: &mut Engine, features: Features) -> Option<&'static Land> {
        let world = features.contains(Features::LAND).then(Self::shipped)?;
        engine.set_land(Some(&world.corners)).expect("land for the engine");
        Some(&world.land)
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
        Self::new(builder.finish().unwrap())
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
        const SQUARE: u16 = STEPS / 4;
        let (piece, place) = self.mosaic.find(atlas_geo::cube::to_unit(p), self.mosaic.levels() - 1);
        for edge in self.mosaic.chains(piece).flat_map(|chain| chain.windows(2)) {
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
        f64::from(u8::from(self.mosaic.winding(piece, place) != 0))
    }
}

fn coarse_areas() -> Areas {
    let file = std::fs::read(source::root().join("assembler/tests/data/ne_110m_land.zip")).expect("Natural Earth's land");
    atlas_gate::shapefile_areas(&atlas_gate::unzip(&file, "ne_110m_land.shp", 1 << 20).unwrap()).unwrap()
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
    /// Whether that could not be told somewhere in it ([`World::shows`]: a half).
    pub unsure: bool,
}

/// A pixel of a picture, across and down, or one beside it.
pub type Pixel = [i32; 2];

/// Asks `shows` for `fine` x `fine` places in a pixel, given in ECEF: 1 for land, 0 for
/// sea, a half for neither.
pub fn seen_in(view: &View, [x, y]: Pixel, fine: u32, shows: impl Fn(DVec3) -> f64) -> Seen {
    let (eye, n) = (view.camera.pos, f64::from(fine));
    let (mut ground, mut land, mut unsure) = (0u32, 0.0, false);
    for i in 0..fine * fine {
        let [dx, dy] = [i % fine, i / fine].map(|at| (f64::from(at) + 0.5) / n);
        let ray = screen_ray(view, f64::from(x) + dx, f64::from(y) + dy).normalize();
        if let Some((near, _)) = ray_ellipsoid(eye, ray).filter(|(near, _)| *near > 0.0) {
            ground += 1;
            let here = shows(eye + ray * near);
            land += here;
            unsure |= here == 0.5;
        }
    }
    Seen { ground: f64::from(ground) / (n * n), land: if ground == 0 { 0.0 } else { land / f64::from(ground) }, unsure }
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
        let once = Picture::new(view, 4, |pixel| seen_in(view, pixel, 1, &shows));
        Self(Picture::new(view, 2, |pixel| {
            let here = once.at(pixel);
            if around(pixel, 2).all(|pixel| once.at(pixel) == here) { here } else { seen_in(view, pixel, 4, &shows) }
        }))
    }

    pub fn at(&self, pixel: Pixel) -> Seen {
        self.0.at(pixel)
    }

    /// Whether all pixels up to `r` away, 2 at most, show the same as far as there is ground
    /// in them: nothing but land (`Some(true)`) or nothing but sea.
    pub fn all_around(&self, pixel: Pixel, r: i32) -> Option<bool> {
        let first = self.at(pixel);
        let whole = |s: Seen| s.land == 0.0 || s.land == 1.0;
        let same = |s: Seen| s.ground == 0.0 || (whole(s) && s.land == first.land);
        (whole(first) && around(pixel, r).all(|pixel| same(self.at(pixel)))).then_some(first.land == 1.0)
    }
}

/// Whether there is something else than `land` in a pixel or in one of those around it, be it
/// so small that the rays of [`Expected`] pass beside it. An outline of a coarser level may be
/// up to 0.7 pixels beside its place, and what a pixel shows in the one next to it.
pub fn something_else_near(view: &View, pixel: Pixel, land: bool, shows: impl Fn(DVec3) -> f64) -> bool {
    around(pixel, 1).any(|pixel| {
        let seen = seen_in(view, pixel, 64, &shows);
        seen.ground > 0.0 && seen.land != f64::from(u8::from(land))
    })
}

/// A frame as an application builds it, with the land of `world` or without any.
pub fn land_frame(view: &View, world: Option<&World>, settings: Settings) -> Frame {
    let mut frame = Frame::new();
    let scene = Scene { sky: Sky::default(), land: world.map(|world| &world.land) };
    build_frame_with(&mut frame, view, &scene, &settings).expect("frame");
    frame
}

/// Draws a picture with land, as an application does.
pub fn shoot_land(engine: &mut Engine, view: &View, world: &World, features: Features, tier: u8) -> (Shot, usize) {
    assert_eq!(engine.output(), OutputMode::LinearHdr, "shoot_land() needs a linear engine");
    let frame = land_frame(view, Some(world), Settings { features, tier, output: OutputMode::LinearHdr });
    let stats = engine.render(&frame).expect("render");
    let (width, height) = engine.size();
    let rgba = engine.pixels().chunks_exact(8).map(|p| [0, 2, 4, 6].map(|i| f16_to_f32(u16::from_le_bytes([p[i], p[i + 1]])))).collect();
    (Shot { width, height, rgba, stats }, frame.tiles().len())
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
    /// Pixels with nothing but land or nothing but sea around them. All of them were right.
    pub clear: u32,
    /// The others, and how much of each was wrong, and which way.
    pub coast: u32,
    off: f64,
    bias: f64,
    /// And those of which nobody can tell so exactly ([`Seen::unsure`]). They are not judged.
    pub unsure: u32,
    /// Pixels that seemed clear until one looked closer.
    pub thin: u32,
    /// Pixels in which the driver has left one sample out ([`Comparison::add`]).
    pub left_out: u32,
    coarser: bool,
}

impl Comparison {
    /// Of outlines on a coarser level than those that are asked ([`something_else_near`]).
    pub fn of_a_coarser_level() -> Self {
        Self { coarser: true, ..Self::default() }
    }

    /// Panics where a pixel is wrong with nothing else near it, unless only one of its four
    /// samples is, and only in three pixels at most.
    ///
    /// For they are the driver's: which way round a triangle goes it takes from the three
    /// corners, rounded and as `f32`, before it cuts off what is behind the viewer or beside
    /// the picture. If a triangle is all but a line it is now and then taken to go the other
    /// way, and is not drawn. The next sample to such a line may be in it.
    pub fn add(&mut self, view: &View, shot: &Shot, shows: impl Fn(DVec3) -> f64 + Sync) {
        let seen = Expected::new(view, &shows);
        for (i, rgba) in shot.rgba.iter().enumerate() {
            let pixel = [i as i32 % shot.width as i32, i as i32 / shot.width as i32];
            let here = seen.at(pixel);
            let Some(land) = land_in(*rgba).filter(|_| here.ground == 1.0) else { continue };
            let Some(expected) = seen.all_around(pixel, 1) else {
                if here.unsure {
                    self.unsure += 1;
                    continue;
                }
                self.coast += 1;
                self.off += (land - here.land).abs();
                self.bias += land - here.land;
                continue;
            };
            if (land - f64::from(u8::from(expected))).abs() < 0.02 {
                self.clear += 1;
                continue;
            }
            // Far off near the horizon a strait can be so thin that every ray passes beside it
            // and one of the GPU's four samples does not.
            let closer = seen_in(view, pixel, 64, &shows).land;
            let mut thin = closer > 0.0 && closer < 1.0 && (land - closer).abs() < 0.3;
            thin |= self.coarser && something_else_near(view, pixel, expected, &shows);
            self.thin += u32::from(thin);
            self.left_out += u32::from(!thin);
            let one_sample = (land - closer).abs() < 0.26 && self.left_out <= 3;
            assert!(thin || one_sample, "pixel {pixel:?}: {land} of it is land instead of {closer}, in {view:?}");
        }
    }

    /// How much of a pixel at a coast is wrong, on average.
    pub fn off(&self) -> f64 {
        self.off / f64::from(self.coast)
    }

    /// How much more land there is in such a pixel than there should be, on average.
    pub fn bias(&self) -> f64 {
        self.bias / f64::from(self.coast)
    }
}
