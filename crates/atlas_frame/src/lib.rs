//! The frame builder's vocabulary.
//!
//! A frame is a fixed-capacity list of [`DrawPacket`]s. Engine parts append
//! packets; the engine executes them. Building a frame never touches the heap
//! and never talks to the GPU, so what a frame will cost is known (and
//! testable) before anything is submitted.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod adaptive;
pub mod pace;
#[cfg(feature = "panel")]
pub mod panel;
pub mod queue;
pub mod scale;

use atlas_camera::Camera;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use atlas_math::{DQuat, DVec3};

/// Hard cap on draw packets per frame.
pub const MAX_PACKETS: usize = 32;
/// Vulkan guarantees at least 128 bytes of push constants.
pub const MAX_PUSH_BYTES: usize = 128;
/// Hard cap on the tiles of land in a frame, and on those of every other [`Layer`] and [`Line`].
pub const MAX_TILES: usize = 128;
/// Push constants of the land, in words: first those that all tiles of a frame
/// share, then those of the tile.
pub const LAND_WORDS: usize = 26;
pub const TILE_WORDS: usize = 5;
/// Hard cap on the names in a frame.
pub const MAX_NAMES: usize = 128;
/// Push constants of the names, in words: first those that all names of a frame share,
/// then those of the name.
pub const NAMES_WORDS: usize = 7;
pub const NAME_WORDS: usize = 8;
/// Hard cap on the tiles of houses in a frame.
pub const MAX_HOUSES: usize = 128;
/// Push constants of the houses, in words: first those that all tiles of a frame share, then those
/// of the tile.
pub const HOUSES_WORDS: usize = 15;
pub const HOUSE_WORDS: usize = 17;
/// Hard cap on the pieces of the ground's surface in a frame.
pub const MAX_PIECES: usize = 1024;
/// Push constants of the ground's surface, in words: first those that all pieces on a face of the cube share,
/// then those of the piece.
pub const FACE_WORDS: usize = 22;
pub const PIECE_WORDS: usize = 4;
/// 32-bit specialization constants per pipeline.
pub const MAX_SPEC_WORDS: usize = 26;
/// What the table of a picture's air is filled from, in numbers (`atlas_globe::air`).
pub const AIR_WORDS: usize = 8;
/// And the image of its aurora (`atlas_globe::aurora`).
pub const AURORA_WORDS: usize = 20;

/// Which engine parts are on. A part that is off emits no packets and is
/// specialised out of every shader that mentions it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Features(pub u32);

impl Features {
    pub const NONE: Self = Self(0);
    pub const ATMOSPHERE: Self = Self(1 << 0);
    pub const GRATICULE: Self = Self(1 << 1);
    /// Northern and southern lights.
    pub const AURORA: Self = Self(1 << 2);
    /// Outputs with few steps show what lies between two of them by a fine
    /// pattern. No effect on a float target, which has steps enough.
    pub const DITHER: Self = Self(1 << 3);
    /// The disc of the sun.
    pub const SUN: Self = Self(1 << 4);
    /// Land and coastlines. No effect without the data (`atlas_land`).
    pub const LAND: Self = Self(1 << 5);
    /// The lakes on the land. No effect without the data, or without the land.
    pub const LAKES: Self = Self(1 << 6);
    /// Glaciers, ice sheets and ice shelves. No effect without the data, or without the
    /// land.
    pub const ICE: Self = Self(1 << 7);
    /// Rivers. No effect without the data, or without the land.
    pub const RIVERS: Self = Self(1 << 8);
    /// Borders between countries. No effect without the data, or without the land.
    pub const BORDERS: Self = Self(1 << 9);
    /// Names of countries, seas and towns. No effect without the data (`atlas_names`).
    pub const NAMES: Self = Self(1 << 10);
    /// The Moon. No effect if nobody says where it is.
    pub const MOON: Self = Self(1 << 11);
    /// The planets, as points of light. No effect if nobody says where they are.
    pub const PLANETS: Self = Self(1 << 12);
    /// The stars, likewise. No effect without the data (`atlas_geo::stars`).
    pub const STARS: Self = Self(1 << 13);
    /// Light and shadow on the ground. No effect without the data (`atlas_relief`).
    pub const RELIEF: Self = Self(1 << 14);
    /// Roads. No effect without the data, or without the land.
    pub const ROADS: Self = Self(1 << 15);
    /// The air of a picture comes out of a small table, which is filled when the viewer or the sun has moved,
    /// and not from a way of its own for every pixel. No effect without the atmosphere, nor where the ground has a surface.
    pub const AIR_TABLE: Self = Self(1 << 16);
    /// Buildings. No effect without the data (`atlas_houses`).
    pub const BUILDINGS: Self = Self(1 << 17);
    /// The ground as a surface with real heights. No effect without the data (`atlas_ground`).
    pub const GROUND: Self = Self(1 << 18);
    /// Northern lights come out of an image with fewer texels than the picture has pixels, which is filled before that, and
    /// not from a way of its own for every pixel. (Not from so far away that a pixel is too wide for that.) No effect without
    /// them.
    pub const AURORA_IMAGE: Self = Self(1 << 19);
    /// They do from however far away. For GPUs that draw them wrongly where every pixel works out its own
    /// (`docs/DRIVERS.md`). No effect without that image.
    pub const AURORA_IMAGE_ALWAYS: Self = Self(1 << 20);
    /// Land in the colours of what covers it: woods, fields, towns, rock. No effect without the data (`atlas_cover`), or without
    /// the land.
    pub const COVER: Self = Self(1 << 21);
    /// The ground in the colours of photos from satellites and aeroplanes, where there are some. No effect without the data
    /// (`atlas_cover`), or without land or a ground with a surface.
    pub const PHOTOS: Self = Self(1 << 22);
    /// The parts of the globe's foundation. Newer parts are named one by one
    /// (`Features::ALL.with(Features::AURORA)`), so that what was built and
    /// tested with this set stays what it was.
    pub const ALL: Self = Self(Self::ATMOSPHERE.0 | Self::GRATICULE.0);

    #[inline]
    pub const fn contains(self, f: Self) -> bool {
        self.0 & f.0 == f.0
    }
    #[inline]
    pub const fn with(self, f: Self) -> Self {
        Self(self.0 | f.0)
    }
    #[inline]
    pub const fn without(self, f: Self) -> Self {
        Self(self.0 & !f.0)
    }
}

/// How the final colour is encoded, and in how many bits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum OutputMode {
    /// Scene-linear BT.709 radiance in a float target (compositing, tests).
    LinearHdr = 0,
    /// Tone-mapped, sRGB-encoded 8-bit.
    SdrSrgb = 1,
    /// HDR10: BT.2020 primaries, SMPTE ST 2084 (PQ), 10-bit.
    Hdr10Pq = 2,
    /// Tone-mapped, sRGB-encoded 10-bit.
    SdrSrgb10 = 3,
}

impl OutputMode {
    /// What becomes of the light, however many bits it is stored in: 0 stays as
    /// it is, 1 tone-mapped sRGB, 2 PQ. The shader's `OUTPUT_MODE`.
    pub const fn encoding(self) -> u32 {
        match self {
            Self::LinearHdr => 0,
            Self::SdrSrgb | Self::SdrSrgb10 => 1,
            Self::Hdr10Pq => 2,
        }
    }

    /// Steps from black to the most a channel can show, or 0 where there are so
    /// many that none is ever seen.
    pub const fn steps(self) -> u32 {
        match self {
            Self::LinearHdr => 0,
            Self::SdrSrgb => 255,
            Self::SdrSrgb10 | Self::Hdr10Pq => 1023,
        }
    }
}

/// The most that [`View::density`] can be. No screen has as many, by far.
pub const MAX_DENSITY: f32 = 8.0;

/// Everything a part needs to know about the viewer for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub camera: Camera,
    pub width: u32,
    pub height: u32,
    /// How many of these pixels there are, side by side, where an ordinary screen has one: 1, or
    /// on the screens of phones 2 to 4. Lines are so many times as wide, and look the same.
    /// What is no number from 1 to [`MAX_DENSITY`] is taken for the nearest that is.
    pub density: f32,
    /// Unit vector from the Earth's centre to the Sun, ECEF.
    pub sun_dir: DVec3,
    /// Sun illuminance at the top of the atmosphere, in scene units.
    pub sun_illuminance: f32,
    /// Linear scale applied to scene radiance before the output transform.
    pub exposure: f32,
}

impl View {
    /// The view that draws the same picture turned clockwise by so many quarters, for a display
    /// that wants it like that. The camera is rolled the other way, and what was the width of the
    /// picture is its height. So nothing that draws the world has to know.
    pub fn turned(&self, quarters: u32) -> Self {
        let mut turned = *self;
        let roll = f64::from(quarters % 4) * core::f64::consts::FRAC_PI_2;
        turned.camera.orient = self.camera.orient.mul(DQuat::from_axis_angle(DVec3::Z, roll)).normalize();
        if quarters % 2 == 1 {
            let across = (self.camera.fov_y * 0.5).tan() * f64::from(self.width) / f64::from(self.height);
            turned.camera.fov_y = 2.0 * across.atan();
            (turned.width, turned.height) = (self.height, self.width);
        }
        turned
    }
}

/// What goes on in the sky, for the parts that show it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sky {
    /// Geomagnetic activity, 0 (quiet) to 9 (extreme storm): how far from the
    /// poles the aurora reaches, and how bright it is.
    pub kp: f32,
    /// Time in seconds, for what moves. Any origin.
    pub seconds: f64,
}

impl Default for Sky {
    /// An ordinary night.
    fn default() -> Self {
        Self { kp: 3.0, seconds: 0.0 }
    }
}

/// Identity of a GPU program: a shader plus its specialization constants.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PipelineKey {
    pub shader: u16,
    pub spec_len: u8,
    pub spec: [u32; MAX_SPEC_WORDS],
}

/// One draw: which program, its push constants, how many vertices.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DrawPacket {
    pub key: PipelineKey,
    /// The number of its first vertex, which its program can ask for. (Only stars do not begin at 0.)
    pub first_vertex: u32,
    pub vertex_count: u32,
    pub push_len: u8,
    pub push: [u8; MAX_PUSH_BYTES],
}

impl DrawPacket {
    pub const EMPTY: Self = Self {
        key: PipelineKey { shader: 0, spec_len: 0, spec: [0; MAX_SPEC_WORDS] },
        first_vertex: 0,
        vertex_count: 0,
        push_len: 0,
        push: [0; MAX_PUSH_BYTES],
    };

    /// Copies `words` into the push-constant block (native endianness, as the
    /// GPU reads it).
    pub fn set_push_f32(&mut self, words: &[f32]) {
        self.push_len = 0;
        self.add_push_f32(words);
    }

    /// Appends `words` to it, likewise.
    pub fn add_push_f32(&mut self, words: &[f32]) {
        let from = self.push_len as usize;
        let n = from + words.len() * 4;
        assert!(n <= MAX_PUSH_BYTES, "push constants exceed the guaranteed 128 bytes");
        for (dst, w) in self.push[from..].chunks_exact_mut(4).zip(words) {
            dst.copy_from_slice(&w.to_ne_bytes());
        }
        self.push_len = n as u8;
    }
}

/// What there is on the ground, as areas in tiles (`atlas_land`), in the order in
/// which it is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    Land,
    /// They take away from the land: where one is, it looks like the sea.
    Lakes,
    /// It covers both, and the sea.
    Ice,
}

impl Layer {
    pub const ALL: [Self; 3] = [Self::Land, Self::Lakes, Self::Ice];

    /// The part of the engine that it is.
    pub const fn feature(self) -> Features {
        match self {
            Self::Land => Features::LAND,
            Self::Lakes => Features::LAKES,
            Self::Ice => Features::ICE,
        }
    }
}

/// What there is on the ground as lines in tiles (`atlas_land`). Whatever the order in which they
/// are drawn, the picture is the same.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Line {
    /// On land, not on ice.
    Rivers,
    /// On everything.
    Borders,
    /// On everything but borders. Motorways are wider than other roads, and have another colour.
    Roads,
}

impl Line {
    pub const ALL: [Self; 3] = [Self::Rivers, Self::Borders, Self::Roads];

    /// The part of the engine that it is.
    pub const fn feature(self) -> Features {
        match self {
            Self::Rivers => Features::RIVERS,
            Self::Borders => Features::BORDERS,
            Self::Roads => Features::ROADS,
        }
    }
}

/// What all tiles in a frame share, whatever their layer. `atlas_land` says what the
/// push constants mean, here and in [`TileDraw`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LandDraw {
    /// Whose corners the tiles name: the land's own number, with all that is on it.
    /// The engine draws them only out of that land.
    pub id: u64,
    pub push: [u32; LAND_WORDS],
}

impl LandDraw {
    pub const EMPTY: Self = Self { id: 0, push: [0; LAND_WORDS] };
}

/// One tile of a [`Layer`] or a [`Line`]: which corners of the engine's buffer it consists of, and
/// where they belong. All tiles of areas are drawn by the same program, and all lines by another.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TileDraw {
    pub first: u32,
    pub count: u32,
    pub push: [u32; TILE_WORDS],
}

impl TileDraw {
    pub const EMPTY: Self = Self { first: 0, count: 0, push: [0; TILE_WORDS] };
}

/// What all names in a frame share. `atlas_names` says what the push constants mean, here and
/// in [`NameDraw`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NamesDraw {
    /// Whose letters the names consist of: the engine draws them only out of those.
    pub id: u64,
    pub push: [u32; NAMES_WORDS],
}

impl NamesDraw {
    pub const EMPTY: Self = Self { id: 0, push: [0; NAMES_WORDS] };
}

/// One name: which letters of the engine's buffer it consists of, where it is, and how clearly it is
/// to be seen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NameDraw {
    pub first: u32,
    pub count: u32,
    pub push: [u32; NAME_WORDS],
}

impl NameDraw {
    pub const EMPTY: Self = Self { first: 0, count: 0, push: [0; NAME_WORDS] };
}

/// What all tiles of houses in a frame share. `atlas_houses` says what the push constants mean, here and
/// in [`HouseDraw`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct HousesDraw {
    /// Whose meshes they are: the engine draws them only out of those.
    pub id: u64,
    /// The program for flat faces. That for curved roofs follows from it.
    pub key: PipelineKey,
    pub push: [u32; HOUSES_WORDS],
}

impl HousesDraw {
    pub const EMPTY: Self = Self { id: 0, key: PipelineKey { shader: 0, spec_len: 0, spec: [0; MAX_SPEC_WORDS] }, push: [0; HOUSES_WORDS] };
}

/// A tile of houses, or a part of one: which piece of the engine's meshes it is, whether that has curved
/// roofs (which are drawn by themselves, after everything that is flat), and where it belongs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct HouseDraw {
    pub piece: u32,
    pub curved: bool,
    pub push: [u32; HOUSE_WORDS],
}

impl HouseDraw {
    pub const EMPTY: Self = Self { piece: 0, curved: false, push: [0; HOUSE_WORDS] };
}

/// What the pieces of the ground's surface share in a frame. `atlas_ground` says what the push constants mean,
/// here and in [`PieceDraw`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GroundDraw {
    /// Whose heights they are: the engine draws them only out of those.
    pub id: u64,
    /// For each face of the cube.
    pub push: [[u32; FACE_WORDS]; 6],
}

impl GroundDraw {
    pub const EMPTY: Self = Self { id: 0, push: [[0; FACE_WORDS]; 6] };
}

/// One piece of the ground's surface: on which face of the cube it is, and the push constants of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PieceDraw {
    pub face: u32,
    /// Whether walls hang down from its border, because what is beside it may be another level of detail.
    pub has_walls: bool,
    pub push: [u32; PIECE_WORDS],
}

impl PieceDraw {
    pub const EMPTY: Self = Self { face: 0, has_walls: false, push: [0; PIECE_WORDS] };
}

/// An aurora that is drawn before the picture is: on an image with fewer texels than the picture
/// has pixels, out of which the packets read it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AuroraDraw {
    pub push: [f32; AURORA_WORDS],
    /// So many texels across and down are drawn on, from the image's upper left corner on.
    pub size: [u32; 2],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FrameFull;

/// The render target a frame is built for. Packets depend on it (ray
/// directions on the size, the program on the output), so the engine refuses
/// to execute a frame on any other target.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FrameTarget {
    pub width: u32,
    pub height: u32,
    pub output: OutputMode,
}

/// A picture with depth ([`Frame::deep`]) begins so many metres before the viewer, along the way that he looks:
/// what is closer cannot be seen. This is the one place that says so. The depth of a thing is this divided by
/// how far ahead it is: 1 where the picture begins, and 0 infinitely far away.
pub const NEAR: f64 = 0.1;

/// A frame under construction. Allocate once, [`reset`](Frame::reset) per frame.
pub struct Frame {
    len: usize,
    packets: [DrawPacket; MAX_PACKETS],
    /// How many tiles each layer has, and which.
    tiles_len: [usize; Layer::ALL.len()],
    tiles: [[TileDraw; MAX_TILES]; Layer::ALL.len()],
    /// The same for the lines.
    lines_len: [usize; Line::ALL.len()],
    lines: [[TileDraw; MAX_TILES]; Line::ALL.len()],
    /// Of no meaning in a frame that draws nothing on the ground.
    pub land: LandDraw,
    drawn_len: usize,
    drawn: [NameDraw; MAX_NAMES],
    /// Of no meaning in a frame without names.
    pub names: NamesDraw,
    /// How many cells the image has along a face that says how steep the ground is (`atlas_relief`). 0: the
    /// frame has no light and shadow. The engine draws them only out of an image with so many.
    pub relief: u32,
    /// Whether the land can have the colours of what covers it: the engine has tiles of that (`atlas_cover`).
    pub cover: bool,
    /// Whether the ground can have the colours of photos: the engine has tiles of them.
    pub photos: bool,
    /// What the table is filled from that the packets read, if they read one.
    pub air: Option<[f32; AIR_WORDS]>,
    /// The same for the light of the Moon in that air, if there is any.
    pub moon_air: Option<[f32; AIR_WORDS]>,
    /// The aurora that the packets read, if they read one. (They read a table of the air as well
    /// then.)
    pub aurora: Option<AuroraDraw>,
    standing_len: usize,
    standing: [HouseDraw; MAX_HOUSES],
    /// Of no meaning in a frame without houses.
    pub houses: HousesDraw,
    pieces_len: usize,
    pieces: [PieceDraw; MAX_PIECES],
    /// Of no meaning in a frame without pieces of the ground's surface.
    pub ground: GroundDraw,
    pub clear_color: [f32; 4],
    /// Something stands in this picture: it is drawn with a depth buffer, and a pixel shows the mean of
    /// four samples. Where nothing stands the picture is the same as without.
    pub deep: bool,
    /// What the packets were built for. A fresh frame is built for nothing
    /// (zero size); whoever fills it says what for.
    pub target: FrameTarget,
    /// Parts that are on, for a frame in motion: its programs can draw what there is of them on the
    /// ground whether any of it is in sight or not, so that the next frames need no others. The picture is
    /// the same, but for what the last bit of a number is worth.
    pub may_come: Features,
    /// How far what they draw is turned for a display that wants it so: clockwise, in quarters. The
    /// numbers of names are the same however far, since those stand upright in the picture that people
    /// see. All others were made for a view that is turned ([`View::turned`]).
    pub turned: u32,
    /// Over all else, and upright as names are. The engine has to have what it takes (`Engine::set_panel`).
    #[cfg(feature = "panel")]
    pub panel: panel::Panel,
    /// At how much of its width and height whoever builds the frame may draw the world ([`scale`]). 1:
    /// at all of it. It is a wish of the one who owns the frame, and stays from one picture to the next.
    pub scale: f32,
    /// Everything but the names is drawn for a picture of this size, and that is enlarged to the
    /// target's. `None`: it is drawn to the target.
    pub world: Option<[u32; 2]>,
}

impl Default for Frame {
    fn default() -> Self {
        Self::new()
    }
}

impl Frame {
    pub const fn new() -> Self {
        Self {
            len: 0,
            packets: [DrawPacket::EMPTY; MAX_PACKETS],
            tiles_len: [0; Layer::ALL.len()],
            tiles: [[TileDraw::EMPTY; MAX_TILES]; Layer::ALL.len()],
            lines_len: [0; Line::ALL.len()],
            lines: [[TileDraw::EMPTY; MAX_TILES]; Line::ALL.len()],
            land: LandDraw::EMPTY,
            drawn_len: 0,
            drawn: [NameDraw::EMPTY; MAX_NAMES],
            names: NamesDraw::EMPTY,
            relief: 0,
            cover: false,
            photos: false,
            air: None,
            moon_air: None,
            aurora: None,
            standing_len: 0,
            standing: [HouseDraw::EMPTY; MAX_HOUSES],
            houses: HousesDraw::EMPTY,
            pieces_len: 0,
            pieces: [PieceDraw::EMPTY; MAX_PIECES],
            ground: GroundDraw::EMPTY,
            clear_color: [0.0, 0.0, 0.0, 1.0],
            deep: false,
            target: FrameTarget { width: 0, height: 0, output: OutputMode::SdrSrgb },
            may_come: Features::NONE,
            turned: 0,
            #[cfg(feature = "panel")]
            panel: panel::Panel::NONE,
            scale: 1.0,
            world: None,
        }
    }
    #[inline]
    pub fn reset(&mut self) {
        (self.len, self.land) = (0, LandDraw::EMPTY);
        (self.tiles_len, self.lines_len) = ([0; Layer::ALL.len()], [0; Line::ALL.len()]);
        (self.drawn_len, self.names, self.may_come) = (0, NamesDraw::EMPTY, Features::NONE);
        self.relief = 0;
        self.cover = false;
        self.photos = false;
        (self.air, self.moon_air, self.aurora) = (None, None, None);
        (self.standing_len, self.houses, self.deep) = (0, HousesDraw::EMPTY, false);
        (self.pieces_len, self.ground) = (0, GroundDraw::EMPTY);
        self.world = None;
        #[cfg(feature = "panel")]
        {
            (self.panel.columns, self.panel.rows) = (0, 0);
        }
    }
    /// The size that everything is drawn at but what lies over the world: names, and the panel.
    #[inline]
    pub fn world_size(&self) -> [u32; 2] {
        self.world.unwrap_or([self.target.width, self.target.height])
    }
    /// How many pixels of the world's picture there are where the target has one, side by side: 1, or
    /// less if it is enlarged ([`scale::share`]).
    #[inline]
    pub fn share(&self) -> f64 {
        self.world.map_or(1.0, |world| scale::share([self.target.width, self.target.height], world))
    }
    #[inline]
    pub fn push(&mut self, p: DrawPacket) -> Result<(), FrameFull> {
        if self.len == MAX_PACKETS {
            return Err(FrameFull);
        }
        self.packets[self.len] = p;
        self.len += 1;
        Ok(())
    }
    #[inline]
    pub fn packets(&self) -> &[DrawPacket] {
        &self.packets[..self.len]
    }
    /// Adds a tile of land.
    #[inline]
    pub fn push_tile(&mut self, tile: TileDraw) -> Result<(), FrameFull> {
        self.push_tile_of(Layer::Land, tile)
    }
    #[inline]
    pub fn push_tile_of(&mut self, layer: Layer, tile: TileDraw) -> Result<(), FrameFull> {
        let count = &mut self.tiles_len[layer as usize];
        *self.tiles[layer as usize].get_mut(*count).ok_or(FrameFull)? = tile;
        *count += 1;
        Ok(())
    }
    /// The land in this picture. The engine draws it before the packets, and what is
    /// on it too.
    #[inline]
    pub fn tiles(&self) -> &[TileDraw] {
        self.tiles_of(Layer::Land)
    }
    #[inline]
    pub fn tiles_of(&self, layer: Layer) -> &[TileDraw] {
        &self.tiles[layer as usize][..self.tiles_len[layer as usize]]
    }
    /// How many tiles all layers have.
    #[inline]
    pub fn tile_count(&self) -> usize {
        self.tiles_len.iter().sum()
    }
    /// Adds a tile with lines in it.
    #[inline]
    pub fn push_line(&mut self, line: Line, tile: TileDraw) -> Result<(), FrameFull> {
        let count = &mut self.lines_len[line as usize];
        *self.lines[line as usize].get_mut(*count).ok_or(FrameFull)? = tile;
        *count += 1;
        Ok(())
    }
    #[inline]
    pub fn lines_of(&self, line: Line) -> &[TileDraw] {
        &self.lines[line as usize][..self.lines_len[line as usize]]
    }
    /// How many tiles with lines in them there are, of all kinds of lines.
    #[inline]
    pub fn line_count(&self) -> usize {
        self.lines_len.iter().sum()
    }
    /// Whether anything on the ground is to be drawn: areas or lines.
    #[inline]
    pub fn has_ground(&self) -> bool {
        self.tile_count() + self.line_count() > 0
    }
    /// Whether the programs of this frame can draw something on the ground: some of it is in sight, or
    /// it [`may_come`](Self::may_come).
    #[inline]
    pub fn draws_ground(&self) -> bool {
        self.has_ground() || self.may_come.contains(Features::LAND)
    }
    /// The same of ice.
    #[inline]
    pub fn draws_ice(&self) -> bool {
        !self.tiles_of(Layer::Ice).is_empty() || self.may_come.contains(Features::ICE)
    }
    /// The same of one kind of lines.
    #[inline]
    pub fn draws_lines_of(&self, line: Line) -> bool {
        !self.lines_of(line).is_empty() || self.may_come.contains(line.feature())
    }
    /// The same of any.
    #[inline]
    pub fn draws_lines(&self) -> bool {
        Line::ALL.into_iter().any(|line| self.draws_lines_of(line))
    }
    /// Adds a name. The engine draws them after the packets, in this order.
    #[inline]
    pub fn push_name(&mut self, name: NameDraw) -> Result<(), FrameFull> {
        *self.drawn.get_mut(self.drawn_len).ok_or(FrameFull)? = name;
        self.drawn_len += 1;
        Ok(())
    }
    #[inline]
    pub fn drawn_names(&self) -> &[NameDraw] {
        &self.drawn[..self.drawn_len]
    }
    /// Adds a tile of houses. The engine draws them before the packets, in this order: what comes first
    /// hides what comes later and is farther away, and that costs nothing then. Now something stands in
    /// this picture ([`Self::deep`]).
    #[inline]
    pub fn push_house(&mut self, house: HouseDraw) -> Result<(), FrameFull> {
        *self.standing.get_mut(self.standing_len).ok_or(FrameFull)? = house;
        self.standing_len += 1;
        self.deep = true;
        Ok(())
    }
    #[inline]
    pub fn drawn_houses(&self) -> &[HouseDraw] {
        &self.standing[..self.standing_len]
    }
    /// Adds a piece of the ground's surface. The engine draws them before everything else, in this order. Those on
    /// the same face of the cube should come one after the other: what they share is sent once then.
    #[inline]
    pub fn push_piece(&mut self, piece: PieceDraw) -> Result<(), FrameFull> {
        *self.pieces.get_mut(self.pieces_len).ok_or(FrameFull)? = piece;
        self.pieces_len += 1;
        Ok(())
    }
    #[inline]
    pub fn pieces(&self) -> &[PieceDraw] {
        &self.pieces[..self.pieces_len]
    }
    /// How often the engine has to say what a face shares, for these pieces.
    pub fn face_changes(&self) -> usize {
        usize::from(self.pieces_len > 0) + self.pieces().windows(2).filter(|two| two[0].face != two[1].face).count()
    }
    /// Push-constant bytes this frame will send.
    pub fn push_bytes(&self) -> u32 {
        // (What all tiles share is sent once for the areas, and once for the lines. Where lines may come and
        // none is in sight, the engine draws one tile of them all the same, with nothing in it.)
        let lines = self.line_count().max(usize::from(self.draws_lines()));
        let kinds = [self.tile_count(), lines].into_iter().filter(|tiles| *tiles > 0);
        let land = kinds.map(|tiles| 4 * (LAND_WORDS + tiles * TILE_WORDS)).sum::<usize>();
        let names = if self.drawn_len == 0 { 0 } else { 4 * (NAMES_WORDS + self.drawn_len * NAME_WORDS) };
        // (Those of a tile once more for its curved roofs.)
        let draws = self.standing_len + self.drawn_houses().iter().filter(|house| house.curved).count();
        let houses = if draws == 0 { 0 } else { 4 * (HOUSES_WORDS + draws * HOUSE_WORDS) };
        let ground = 4 * (self.face_changes() * FACE_WORDS + self.pieces_len * PIECE_WORDS);
        // (And of the panel.)
        #[cfg(feature = "panel")]
        let ground = ground + if self.panel.drawn().is_empty() { 0 } else { 4 * panel::PANEL_WORDS };
        // (Where the world is in its picture.)
        let world = if self.world.is_some() { 4 * scale::WORDS } else { 0 };
        self.packets().iter().map(|p| p.push_len as u32).sum::<u32>() + (land + names + houses + ground + world) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_set_algebra() {
        let f = Features::NONE.with(Features::ATMOSPHERE);
        assert!(f.contains(Features::ATMOSPHERE) && !f.contains(Features::GRATICULE));
        assert_eq!(Features::ALL.without(Features::ATMOSPHERE), Features::GRATICULE);
        assert!(Features::ALL.contains(Features::ALL) && Features::NONE.contains(Features::NONE));
    }

    #[test]
    fn frame_is_bounded_and_reusable() {
        let mut f = Frame::new();
        for _ in 0..MAX_PACKETS {
            assert_eq!(f.push(DrawPacket::EMPTY), Ok(()));
        }
        assert_eq!(f.push(DrawPacket::EMPTY), Err(FrameFull));
        assert_eq!(f.packets().len(), MAX_PACKETS);
        f.reset();
        assert!(f.packets().is_empty());
    }

    #[test]
    fn tiles_of_land_are_bounded_and_gone_with_the_next_frame() {
        let mut f = Frame::new();
        assert_eq!((f.tiles().len(), f.push_bytes()), (0, 0));
        f.land = LandDraw { id: 7, push: [1; LAND_WORDS] };
        let tile = |i: usize| TileDraw { first: i as u32, count: 3, push: [i as u32; TILE_WORDS] };
        for i in 0..MAX_TILES {
            assert_eq!(f.push_tile(tile(i)), Ok(()));
            // What all share once, and what is each one's own.
            assert_eq!(f.push_bytes() as usize, 4 * LAND_WORDS + 4 * TILE_WORDS * (i + 1));
        }
        assert_eq!(f.push_tile(TileDraw::EMPTY), Err(FrameFull));
        assert_eq!(f.tiles().len(), MAX_TILES);
        assert!(f.tiles().iter().enumerate().all(|(i, t)| *t == tile(i)), "one too many has replaced one of them");
        // They come on top of the packets.
        let land = f.push_bytes();
        f.push(DrawPacket { push_len: 80, ..DrawPacket::EMPTY }).unwrap();
        assert_eq!(f.push_bytes(), land + 80);
        f.reset();
        assert_eq!((f.tiles().len(), f.land, f.push_bytes()), (0, LandDraw::EMPTY, 0));
    }

    #[test]
    fn every_layer_has_a_list_of_its_own() {
        let mut f = Frame::new();
        let tile = |layer: Layer, i: usize| TileDraw { first: i as u32, count: 3 + layer as u32, push: [i as u32; TILE_WORDS] };
        for i in 0..MAX_TILES {
            for layer in Layer::ALL {
                assert_eq!(f.push_tile_of(layer, tile(layer, i)), Ok(()));
            }
            assert_eq!((f.tile_count(), f.push_bytes() as usize), (3 * (i + 1), 4 * LAND_WORDS + 3 * 4 * TILE_WORDS * (i + 1)));
        }
        for layer in Layer::ALL {
            assert_eq!(f.push_tile_of(layer, TileDraw::EMPTY), Err(FrameFull));
            let tiles = f.tiles_of(layer);
            assert!(tiles.len() == MAX_TILES && tiles.iter().enumerate().all(|(i, t)| *t == tile(layer, i)), "{layer:?}");
        }
        assert_eq!(f.tiles(), f.tiles_of(Layer::Land));
        f.reset();
        assert_eq!((f.tile_count(), f.push_bytes()), (0, 0));
        // What is on the land costs what the land costs, without any of that too.
        f.push_tile_of(Layer::Ice, tile(Layer::Ice, 0)).unwrap();
        assert_eq!((f.tiles().len(), f.push_bytes() as usize), (0, 4 * (LAND_WORDS + TILE_WORDS)));
        // Each has its own switch.
        let parts = Layer::ALL.map(Layer::feature);
        assert_eq!(parts, [Features::LAND, Features::LAKES, Features::ICE]);
        assert!(parts.iter().enumerate().all(|(n, part)| parts.iter().enumerate().all(|(m, other)| part.contains(*other) == (n == m))));
    }

    #[test]
    fn every_kind_of_line_has_a_list_of_its_own() {
        let mut f = Frame::new();
        assert!(!f.has_ground());
        let tile = |line: Line, i: usize| TileDraw { first: i as u32, count: 3 + line as u32, push: [i as u32; TILE_WORDS] };
        for i in 0..MAX_TILES {
            for line in Line::ALL {
                assert_eq!(f.push_line(line, tile(line, i)), Ok(()));
            }
            // They cost what tiles of areas cost, without any of those too.
            assert_eq!((f.line_count(), f.push_bytes() as usize), (3 * (i + 1), 4 * LAND_WORDS + 3 * 4 * TILE_WORDS * (i + 1)));
        }
        assert_eq!((f.tile_count(), f.has_ground()), (0, true));
        for line in Line::ALL {
            assert_eq!(f.push_line(line, TileDraw::EMPTY), Err(FrameFull));
            let tiles = f.lines_of(line);
            assert!(tiles.len() == MAX_TILES && tiles.iter().enumerate().all(|(i, t)| *t == tile(line, i)), "{line:?}");
        }
        let lines = f.push_bytes();
        f.push_tile(TileDraw::EMPTY).unwrap();
        // (What tiles share is sent to those of areas and to those of lines, each for themselves. Once was enough
        // for both until areas were drawn to twice as much as the picture, and lines to the picture alone.)
        let area = 4 * (LAND_WORDS + TILE_WORDS) as u32;
        assert_eq!((f.push_bytes() - lines, f.line_count(), f.tile_count()), (area, 3 * MAX_TILES, 1));
        f.reset();
        assert_eq!((f.line_count(), f.push_bytes(), f.has_ground()), (0, 0, false));
        f.push_tile_of(Layer::Ice, TileDraw::EMPTY).unwrap();
        assert!(f.has_ground());
        // Each has its own switch, and it is no layer's.
        let parts = [Layer::ALL.map(Layer::feature).as_slice(), &Line::ALL.map(Line::feature)].concat();
        assert_eq!(parts[3..], [Features::RIVERS, Features::BORDERS, Features::ROADS]);
        assert!(parts.iter().enumerate().all(|(n, part)| parts.iter().enumerate().all(|(m, other)| part.contains(*other) == (n == m))));
    }

    #[test]
    fn names_are_bounded_and_gone_with_the_next_frame() {
        let mut f = Frame::new();
        assert_eq!((f.drawn_names().len(), f.push_bytes()), (0, 0));
        f.names = NamesDraw { id: 7, push: [1; NAMES_WORDS] };
        let name = |i: usize| NameDraw { first: i as u32, count: 3, push: [i as u32; NAME_WORDS] };
        for i in 0..MAX_NAMES {
            assert_eq!(f.push_name(name(i)), Ok(()));
            // What all share once, and what is each one's own.
            assert_eq!(f.push_bytes() as usize, 4 * NAMES_WORDS + 4 * NAME_WORDS * (i + 1));
        }
        assert_eq!(f.push_name(NameDraw::EMPTY), Err(FrameFull));
        assert_eq!(f.drawn_names().len(), MAX_NAMES);
        assert!(f.drawn_names().iter().enumerate().all(|(i, n)| *n == name(i)), "one too many has replaced one of them");
        // They are no ground, and come on top of all else.
        assert!(!f.has_ground());
        let names = f.push_bytes();
        f.push(DrawPacket { push_len: 80, ..DrawPacket::EMPTY }).unwrap();
        f.push_tile(TileDraw::EMPTY).unwrap();
        assert_eq!(f.push_bytes() as usize, names as usize + 80 + 4 * (LAND_WORDS + TILE_WORDS));
        f.reset();
        assert_eq!((f.drawn_names().len(), f.names, f.push_bytes()), (0, NamesDraw::EMPTY, 0));
        // Its switch is that of no other part.
        let others = Layer::ALL.map(Layer::feature).into_iter().chain(Line::ALL.map(Line::feature));
        assert!(others.chain([Features::ALL]).all(|part| part.0 & Features::NAMES.0 == 0));
    }

    #[test]
    fn relief_is_gone_with_the_next_frame() {
        let mut f = Frame::new();
        assert_eq!((f.relief, f.cover), (0, false));
        (f.relief, f.cover) = (1024, true);
        // It is nothing that is drawn, and nothing that is sent. So it is with what covers the land.
        assert_eq!((f.has_ground(), f.push_bytes(), f.packets().len()), (false, 0, 0));
        f.reset();
        assert_eq!((f.relief, f.cover), (0, false));
        // Its switch is that of no other part.
        let others = Layer::ALL.map(Layer::feature).into_iter().chain(Line::ALL.map(Line::feature));
        let more = [Features::ALL, Features::AURORA, Features::DITHER, Features::SUN, Features::NAMES];
        assert!(others.chain(more).all(|part| part.0 & Features::RELIEF.0 == 0));
        assert_eq!(Features::COVER.0 & (Features::COVER.0 - 1), 0);
        assert!((0..18).all(|bit| Features::COVER.0 != 1 << bit), "the switch of another part");
    }

    #[test]
    fn pieces_of_the_ground_are_bounded_and_gone_with_the_next_frame() {
        let mut f = Frame::new();
        assert_eq!((f.pieces().len(), f.push_bytes()), (0, 0));
        f.ground = GroundDraw { id: 7, push: [[1; FACE_WORDS]; 6] };
        // The first half on one face, then two that take turns: what a face shares is said whenever it changes.
        let face = |i: usize| if i < MAX_PIECES / 2 { 3 } else { i as u32 % 2 };
        let piece = |i: usize| PieceDraw { face: face(i), has_walls: false, push: [i as u32; PIECE_WORDS] };
        for i in 0..MAX_PIECES {
            assert_eq!(f.push_piece(piece(i)), Ok(()));
            let changes = 1 + (i + 1).saturating_sub(MAX_PIECES / 2);
            assert_eq!(f.push_bytes() as usize, 4 * (changes * FACE_WORDS + (i + 1) * PIECE_WORDS));
        }
        assert_eq!(f.push_piece(PieceDraw::EMPTY), Err(FrameFull));
        assert!(f.pieces().len() == MAX_PIECES && f.pieces().iter().enumerate().all(|(i, p)| *p == piece(i)));
        // They are the ground, and nothing stands on it by that.
        assert!(!f.deep && 4 * (FACE_WORDS + PIECE_WORDS) <= MAX_PUSH_BYTES);
        f.reset();
        assert_eq!((f.pieces().len(), f.ground, f.push_bytes()), (0, GroundDraw::EMPTY, 0));
    }

    #[test]
    fn houses_are_bounded_and_gone_with_the_next_frame() {
        let mut f = Frame::new();
        assert_eq!((f.drawn_houses().len(), f.deep, f.push_bytes()), (0, false, 0));
        f.houses = HousesDraw { id: 7, push: [1; HOUSES_WORDS], ..HousesDraw::EMPTY };
        // Every third one has curved roofs, and is drawn in two goes.
        let house = |i: usize| HouseDraw { piece: i as u32, curved: i % 3 == 2, push: [i as u32; HOUSE_WORDS] };
        for i in 0..MAX_HOUSES {
            assert_eq!(f.push_house(house(i)), Ok(()));
            assert_eq!(f.push_bytes() as usize, 4 * HOUSES_WORDS + 4 * HOUSE_WORDS * (i + 1 + (i + 1) / 3));
        }
        assert_eq!(f.push_house(HouseDraw::EMPTY), Err(FrameFull));
        assert!(f.drawn_houses().len() == MAX_HOUSES && f.drawn_houses().iter().enumerate().all(|(i, h)| *h == house(i)));
        // They stand on the ground, and are none.
        assert_eq!((f.deep, f.has_ground()), (true, false));
        // One block has room for what all share and for one tile.
        assert_eq!(4 * (HOUSES_WORDS + HOUSE_WORDS), MAX_PUSH_BYTES);
        f.reset();
        assert_eq!((f.drawn_houses().len(), f.houses, f.deep, f.push_bytes()), (0, HousesDraw::EMPTY, false, 0));
        let others = Layer::ALL.map(Layer::feature).into_iter().chain(Line::ALL.map(Line::feature));
        assert!(
            others
                .chain([Features::ALL, Features::NAMES, Features::STARS, Features::RELIEF])
                .all(|part| part.0 & Features::BUILDINGS.0 == 0)
        );
    }

    #[test]
    fn push_constants_are_packed_native_endian() {
        let mut p = DrawPacket::EMPTY;
        p.set_push_f32(&[1.0, -2.5]);
        assert_eq!(p.push_len, 8);
        assert_eq!(&p.push[0..4], &1.0f32.to_ne_bytes());
        assert_eq!(&p.push[4..8], &(-2.5f32).to_ne_bytes());
    }
}
