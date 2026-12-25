//! The Earth out of one file, block by block, is drawn as if it were in memory as a whole. And where some
//! of it is missing, what is there of it is drawn in its place.
#![forbid(unsafe_code)]

use atlas_assembler::{Content, write_world_for};
use atlas_camera::Camera;
use atlas_frame::{Features, Frame, Layer, Line, TILE_WORDS, TileDraw, View};
use atlas_gate::{Below, Block, Place, Refused, Room, Why};
use atlas_geo::cube::{ABOVE, BELOW, LEFT, RIGHT, Tile, axes, face_of, to_face, to_unit};
use atlas_geo::mosaic::{self, Corner, Cover, Mosaic};
use atlas_geo::strokes::{self, Strokes};
use atlas_geo::{Geodetic, WGS84_A, WGS84_B, ecef_to_geodetic, geodetic_to_ecef, ray_ellipsoid};
use atlas_land::blocks::{Blocks, Job, Tools};
use atlas_land::size::{SLOT, Words};
use atlas_land::{Corners, Ground, Land, Lines, fans, lines};
use atlas_math::DVec3;
use atlas_measure::{AllocScope, CountingAlloc, HeldScope};
use atlas_store::Limits;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::OnceLock;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// SplitMix64: the same numbers on every machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn range(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn direction(&mut self) -> DVec3 {
        let (z, around) = (self.range(-1.0, 1.0), self.range(0.0, 6.3));
        let across = (1.0 - z * z).sqrt();
        DVec3::new(across * around.cos(), across * around.sin(), z)
    }
    /// A direction in which there is something in every world here.
    fn place(&mut self) -> DVec3 {
        loop {
            let place = self.direction();
            if FULL.contains(&face_of(place)) {
                return place;
            }
        }
    }
    /// From over a place, given as a direction from the centre: near and far, and in any direction from up to
    /// straight down.
    fn view(&mut self, place: DVec3) -> View {
        let on = ecef_to_geodetic(place.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)));
        let height = 10f64.powf(self.range(3.0, 7.8));
        let pitch = if self.below(2) == 0 { -90.0 } else { self.range(-90.0, 20.0) };
        let at = Geodetic { height, ..on };
        let camera = Camera::from_geodetic(at, self.range(0.0, 6.3), f64::to_radians(pitch), 0.0, self.range(10.0, 90.0).to_radians());
        let [width, height] = [[1440, 900], [400, 900], [2880, 1800], [640, 360]][self.below(4)];
        let density = [1.0, 1.0, 2.0, 3.0][self.below(4)];
        View { camera, width, height, density, sun_dir: DVec3::X, sun_illuminance: 1.0, exposure: 1.0 }
    }
}

// ----------------------------------------------------------------------------------- the world --

/// The layers of a file, in the order in which they are drawn.
const NAMES: [&str; 5] = ["land", "lakes", "ice", "rivers", "borders"];
const AREAS: Range<usize> = 0..3;
const LINES: Range<usize> = 3..5;

const ALL: [Features; 5] = [Features::LAND, Features::LAKES, Features::ICE, Features::RIVERS, Features::BORDERS];

fn on(kinds: impl IntoIterator<Item = usize>) -> Features {
    kinds.into_iter().fold(Features::NONE, |set, kind| set.with(ALL[kind]))
}

/// What a tile has in it, as it is found by somebody who reads the whole file.
struct Piece {
    /// Which block it is in.
    block: usize,
    /// Of an area.
    cover: Cover,
    /// Outlines, or lines.
    chains: Vec<Vec<Corner>>,
}

impl Piece {
    /// Whether an area has a place in it, given in steps.
    fn holds(&self, place: [f64; 2]) -> bool {
        match self.cover {
            Cover::Part { corner } => mosaic::winding(self.chains.iter().map(Vec::as_slice), corner, place) != 0,
            cover => cover == Cover::All,
        }
    }
}

/// Where a block is, which kind of thing is in it, and the level of its first tiles.
type Where = (Range<u64>, usize, u8);

/// The same world as one file and as a whole.
struct World {
    file: Vec<u8>,
    levels: u8,
    blocks: Vec<Where>,
    pieces: HashMap<(usize, Tile), Piece>,
    land: Land,
    corners: Corners,
}

impl World {
    fn new([land, lakes, ice]: [Mosaic; 3], [rivers, borders]: [Strokes; 2], bytes: usize) -> Self {
        let areas = [Content::Areas(&land), Content::Areas(&lakes), Content::Areas(&ice)];
        let layers: Vec<_> = NAMES.into_iter().zip(areas.into_iter().chain([Content::Lines(&rivers), Content::Lines(&borders)])).collect();
        let mut words = Words::default();
        let takes = |content: Content, i: usize| match content {
            Content::Areas(mosaic) => words.of_area(mosaic, i),
            Content::Lines(strokes) => words.of_lines(strokes, i),
        };
        let file = write_world_for(&layers, bytes, SLOT, takes).unwrap();
        let ground = Ground { land: &land, lakes: Some(&lakes), ice: Some(&ice) };
        let (all, corners) = Land::with(ground, Lines { rivers: Some(&rivers), borders: Some(&borders), roads: None })
            .unwrap_or_else(|unfit| panic!("{unfit:?}"));
        let (blocks, pieces) = read(&file);
        Self { file, levels: land.levels(), blocks, pieces, land: all, corners }
    }

    fn piece(&self, kind: usize, tile: Tile) -> Option<&Piece> {
        self.pieces.get(&(kind, tile))
    }
}

/// All blocks of a file, and all their pieces.
fn read(file: &[u8]) -> (Vec<Where>, HashMap<(usize, Tile), Piece>) {
    let layers = atlas_gate::world(&file[..file.len().min(4096)]).unwrap().layers;
    let mut room = Room::of(&layers, usize::MAX).unwrap();
    let (mut blocks, mut pieces) = (Vec::new(), HashMap::new());
    let mut next: Vec<(usize, Place, Option<Below>)> = Vec::new();
    for (i, layer) in layers.iter().enumerate() {
        next.push((i, *layer.first().place, None));
    }
    while let Some((layer, place, above)) = next.pop() {
        let block = Block { layer: &layers[layer], place: &place, above: above.as_ref().map(|above| &above.words[place.words()]) };
        let range = place.range();
        let (content, below) = block.read(&file[range.start as usize..range.end as usize], &mut room).unwrap();
        let (which, kind) = (blocks.len(), NAMES.iter().position(|name| *name == layers[layer].name()).unwrap());
        let level = match content {
            atlas_gate::Content::Areas(mosaic) => mosaic.pieces()[0].tile.level,
            atlas_gate::Content::Lines(strokes) => strokes.pieces()[0].tile.level,
        };
        match content {
            atlas_gate::Content::Areas(mosaic) => pieces.extend(mosaic.pieces().iter().enumerate().map(|(i, piece)| {
                let chains = mosaic.chains(i).map(<[Corner]>::to_vec).collect();
                ((kind, piece.tile), Piece { block: which, cover: piece.cover, chains })
            })),
            atlas_gate::Content::Lines(strokes) => pieces.extend(strokes.pieces().iter().enumerate().map(|(i, piece)| {
                let chains = strokes.of(i).map(|stroke| stroke.corners.to_vec()).collect();
                ((kind, piece.tile), Piece { block: which, cover: Cover::None, chains })
            })),
        }
        next.extend(below.blocks(&layers[layer]).map(|block| (layer, *block.place, Some(below.clone()))));
        blocks.push((range, kind, level));
    }
    (blocks, pieces)
}

/// What ships.
fn earth() -> &'static World {
    static EARTH: OnceLock<World> = OnceLock::new();
    EARTH.get_or_init(|| {
        let file = |name: &str| std::fs::read(format!("{}/../../assets/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let areas = ["land", "lakes", "ice"].map(|name| atlas_gate::mosaic(&file(&format!("{name}.mosaic")), usize::MAX).unwrap());
        let lines = ["rivers", "borders"].map(|name| atlas_gate::strokes(&file(&format!("{name}.strokes")), usize::MAX).unwrap());
        World::new(areas, lines, 16 << 10)
    })
}

/// Straight down on a place, from so many metres.
fn over(place: DVec3, height: f64) -> View {
    let view = Random(0).view(place);
    let at = Geodetic { height, ..ecef_to_geodetic(place.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B))) };
    let camera = Camera::from_geodetic(at, 0.0, f64::to_radians(-90.0), 0.0, 1.0);
    View { camera, width: 1440, height: 900, density: 1.0, ..view }
}

/// Three faces that meet at a corner of the cube.
const FULL: [u8; 3] = [0, 2, 4];

/// What there is of a kind in a tile.
#[derive(Default)]
struct Has {
    /// Outlines, or lines, of which so many at the end are dashes.
    chains: Vec<Vec<Corner>>,
    dashes: usize,
    /// An area covers all of it.
    is_all: bool,
    /// There is more to say about its quarters.
    is_finer: bool,
}

/// A world of which somebody says what is in each tile, one kind after the other.
fn made(levels: u8, bytes: usize, mut what: impl FnMut(usize, Tile) -> Has) -> World {
    // In the order in which a builder wants to know it. And how many chains, and corners.
    let mut all = |kind: usize| {
        let (mut tiles, mut all) = ((0..6).map(Tile::whole).collect::<Vec<_>>(), Vec::new());
        while let Some(tile) = tiles.get(all.len()).copied() {
            let has = what(kind, tile);
            tiles.extend((0..4).filter(|_| has.is_finer).map(|i| tile.quarter(i)));
            all.push(has);
        }
        let corners = all.iter().flat_map(|has| &has.chains).map(Vec::len).sum();
        let chains = all.iter().map(|has| has.chains.len()).sum();
        (all, chains, corners)
    };
    let areas = [0, 1, 2].map(|kind| {
        let (all, chains, corners) = all(kind);
        let mut areas = mosaic::Builder::new(levels, mosaic::Size { pieces: all.len(), chains, corners }).unwrap();
        for has in all {
            has.chains.iter().for_each(|chain| areas.chain_of(chain).unwrap());
            let cover = match has.chains.len() {
                _ if has.is_all => Cover::All,
                0 => Cover::None,
                _ => Cover::Part { corner: false },
            };
            areas.end_piece(cover, has.is_finer).unwrap();
        }
        areas.finish().unwrap()
    });
    let lines = [3, 4].map(|kind| {
        let (all, strokes, corners) = all(kind);
        let mut lines = strokes::Builder::new(levels, strokes::Size { pieces: all.len(), strokes, corners }).unwrap();
        for has in all {
            for (i, chain) in has.chains.iter().enumerate() {
                if i + has.dashes < has.chains.len() { lines.stroke_of(chain, 0) } else { lines.dash_of(chain, 0) }.unwrap();
            }
            lines.end_piece(has.is_finer).unwrap();
        }
        lines.finish().unwrap()
    });
    World::new(areas, lines, bytes)
}

/// Something of a kind close to each side of a tile, in every tile somewhere else: small triangles, or short lines.
fn at_all_sides(kind: usize, r: &mut Random) -> Vec<Vec<Corner>> {
    let [a, b, c, d] = [(); 4].map(|()| 100 + r.below(3896) as u16);
    if LINES.contains(&kind) {
        return [[[a, 0], [a, 50]], [[4096, b], [4050, b]], [[c, 4096], [c, 4050]], [[0, d], [50, d]]].map(Vec::from).to_vec();
    }
    let all = [
        [[a, 0], [a + 40, 60], [a - 40, 60], [a, 0]],
        [[4096, b], [4036, b + 40], [4036, b - 40], [4096, b]],
        [[c, 4096], [c - 40, 4036], [c + 40, 4036], [c, 4096]],
        [[0, d], [60, d - 40], [60, d + 40], [0, d]],
    ];
    all.map(Vec::from).to_vec()
}

/// On these faces every tile of every level has something of every kind close to each of its sides, and in each
/// tile it is somewhere else. Rivers are whole lines, and borders dashes.
fn full() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut r = Random(3);
        made(7, 300, |kind, tile| {
            let (chains, is_full) = (at_all_sides(kind, &mut r), FULL.contains(&tile.face));
            let dashes = if kind == LINES.end - 1 { chains.len() } else { 0 };
            if is_full { Has { chains, dashes, is_finer: tile.level < 6, ..Has::default() } } else { Has::default() }
        })
    })
}

/// The same faces are nothing but land. In every coarse tile there is something of a lake and of ice close to its sides,
/// and a third of the finer ones are all lake, or all ice.
fn covered() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut r = Random(6);
        made(7, 300, |kind, tile| {
            let (chains, is_all) = (at_all_sides(kind, &mut r), kind == 0 || (tile.level > 2 && r.below(3) == 0));
            match FULL.contains(&tile.face) && AREAS.contains(&kind) {
                false => Has::default(),
                true if is_all => Has { is_all, ..Has::default() },
                true => Has { chains, is_finer: tile.level < 6, ..Has::default() },
            }
        })
    })
}

/// The same faces, and in every tile whole lines and dashes, of rivers and of borders.
fn lined() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut r = Random(8);
        made(7, 300, |kind, tile| match (FULL.contains(&tile.face), kind) {
            (false, _) | (_, 1 | 2) => Has::default(),
            (_, 0) => Has { is_all: true, ..Has::default() },
            _ => Has { chains: at_all_sides(kind, &mut r), dashes: 2, is_finer: tile.level < 6, ..Has::default() },
        })
    })
}

/// On the same faces every second tile of the third and of the fourth level has nothing of a kind in it, each kind in other
/// places.
fn patchy() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut r = Random(22);
        made(7, 600, |kind, tile| {
            let is_bare = !FULL.contains(&tile.face) || ((2..4).contains(&tile.level) && r.below(2) == 0);
            if is_bare { Has::default() } else { Has { chains: at_all_sides(kind, &mut r), is_finer: tile.level < 6, ..Has::default() } }
        })
    })
}

/// A place 200 km from where two faces meet, as a direction from the centre.
fn beside_a_face() -> DVec3 {
    Tile::whole(FULL[0]).at(0.97, 0.6).normalize()
}

/// Around that place there is land in twelve levels, with outlines in each tile that is no farther from it than about a dozen
/// tiles.
fn deep() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut r = Random(10);
        made(12, 300, |kind, tile| {
            let far = (tile.at(0.5, 0.5).normalize() - beside_a_face()).length() * f64::from(1u32 << tile.level);
            let is_full = kind == 0 && FULL.contains(&tile.face) && far < 24.0;
            if is_full { Has { chains: at_all_sides(kind, &mut r), is_finer: tile.level < 11, ..Has::default() } } else { Has::default() }
        })
    })
}

// --------------------------------------------------------------------- what draws, and its memory --

/// Blocks, and a GPU that remembers what is copied to it.
struct Drawer {
    world: &'static World,
    blocks: Blocks,
    fixed: Vec<u32>,
    slots: Vec<Vec<u32>>,
    tools: Tools,
    /// On their way, and which blocks they are.
    out: Vec<(usize, Job)>,
    /// Which blocks are there. (It is known if either all that have been read are copied, or none.)
    came: Vec<bool>,
    /// Those that have been read since.
    read: Vec<usize>,
    /// The slots that the last picture has something from.
    shown: HashSet<u32>,
}

fn limits(blocks: u32, orders: u32) -> Limits {
    Limits { blocks, words: 4 << 20, orders, memory: usize::MAX }
}

fn new(file: &[u8], limits: &Limits) -> (Blocks, Corners) {
    let world = atlas_gate::world(&file[..file.len().min(4096)]).unwrap();
    let Ok(new) = Blocks::new(&world.layers, limits) else { panic!("it cannot be drawn") };
    // (In a frame that is the number of no land at all: in motion it would be drawn as if none could come.)
    assert_ne!(new.1.id(), 0);
    new
}

impl Drawer {
    fn new(world: &'static World, blocks: u32, orders: u32) -> Self {
        let (all, corners) = new(&world.file, &limits(blocks, orders));
        let (tools, slots) = (all.tools(usize::MAX).unwrap(), vec![Vec::new(); corners.slots()]);
        let (came, out, read) = (vec![false; world.blocks.len()], Vec::with_capacity(orders as usize), Vec::with_capacity(4096));
        Self { world, blocks: all, fixed: corners.words().to_vec(), slots, tools, out, came, read, shown: HashSet::new() }
    }

    /// Which blocks are to be read next: only such as have what is on.
    fn ask(&mut self, features: Features) {
        while let Some(job) = self.blocks.to_read() {
            let block = self.world.blocks.iter().position(|(range, ..)| *range == job.range()).expect("a block of this file");
            assert!(features.contains(ALL[self.world.blocks[block].1]), "{} for {features:?}", NAMES[self.world.blocks[block].1]);
            self.out.push((block, job));
        }
    }

    /// One of those that are on their way has been read, or cannot be.
    fn read(&mut self, i: usize, is_lost: bool) {
        let (block, mut job) = self.out.swap_remove(i);
        if is_lost {
            job.refuse();
        } else {
            let range = job.range();
            job.bytes().copy_from_slice(&self.world.file[range.start as usize..range.end as usize]);
            job.make(&mut self.tools).unwrap();
            self.read.push(block);
        }
        self.blocks.arrived(job);
    }

    /// All that has been read is copied, but for those that `is_busy`. Never to where the last picture has
    /// something from.
    fn copy(&mut self, mut is_busy: impl FnMut() -> bool) {
        let (slots, shown) = (&mut self.slots, &self.shown);
        let copied = self.blocks.put(|slot, words| {
            assert!(!shown.contains(&slot), "something else in slot {slot}, while it is shown");
            let is_there = !is_busy();
            if is_there {
                slots[slot as usize].clear();
                slots[slot as usize].extend_from_slice(words);
            }
            Ok::<_, ()>(is_there)
        });
        copied.unwrap();
        if self.blocks.counts().on_their_way as usize == self.out.len() {
            self.read.drain(..).for_each(|block| self.came[block] = true);
        }
    }

    /// The picture of what is there.
    fn picture(&mut self, view: &View, features: Features) -> Frame {
        let mut frame = Frame::new();
        let is_any = self.blocks.emit(&mut frame, view, features);
        assert_eq!(is_any, frame.has_ground());
        self.remember(&frame);
        frame
    }

    /// Which slots are shown now.
    fn remember(&mut self, frame: &Frame) {
        let words = AREAS.chain(LINES).flat_map(|kind| drawn(frame, kind)).map(|tile| tile.first as usize);
        self.shown.clear();
        self.shown.extend(words.filter_map(|word| Some((word.checked_sub(self.fixed.len())? / Corners::SLOT_WORDS) as u32)));
    }

    /// A picture, and nothing is missing in it that can be had.
    fn finish(&mut self, view: &View, features: Features) -> Frame {
        loop {
            self.copy(|| false);
            let frame = self.picture(view, features);
            self.ask(features);
            if self.out.is_empty() {
                let counts = self.blocks.counts();
                assert_eq!((counts.on_their_way, counts.waiting, counts.without_room), (0, 0, 0), "{counts:?}");
                return frame;
            }
            while !self.out.is_empty() {
                self.read(0, false);
            }
        }
    }

    /// The corners that a tile has. They end where those of its slot do, or before.
    fn words(&self, tile: &TileDraw) -> &[u32] {
        let (from, count) = (tile.first as usize, tile.count as usize);
        match from.checked_sub(self.fixed.len()) {
            None => &self.fixed[from..][..count],
            Some(behind) => &self.slots[behind / Corners::SLOT_WORDS][behind % Corners::SLOT_WORDS..][..count],
        }
    }
}

// --------------------------------------------------------------------------------- the pictures --

fn drawn(frame: &Frame, kind: usize) -> &[TileDraw] {
    if AREAS.contains(&kind) { frame.tiles_of(Layer::ALL[kind]) } else { frame.lines_of(Line::ALL[kind - LINES.start]) }
}

/// The picture by one who has everything.
fn whole(world: &World, view: &View, features: Features) -> Frame {
    let mut frame = Frame::new();
    world.land.emit_parts(&mut frame, view, features);
    frame
}

/// Which tile it is, from what the shader gets to know: its face and its level, and how far its lower left
/// corner is from the place under the viewer, along the axes of the cube and in steps of the last level.
fn tile_of(view: &View, levels: u8, push: &[u32; TILE_WORDS]) -> Tile {
    let at = to_unit(view.camera.pos);
    let at = [at.x, at.y, at.z].map(|part| part / at.x.abs().max(at.y.abs()).max(at.z.abs()));
    let half = f64::from(2048u32 << (levels - 1));
    let (out, side, finer) = (push[3] & 3, push[3] >> 2 & 1, push[3] >> 4 & 15);
    let face = (0..6).find(|face| axes(*face)[2] == out as usize && u32::from(face % 2) == side).expect("a face");
    let [x, y] = [0, 1].map(|i| {
        let axis = axes(face)[i];
        let tiles = (f64::from(push[axis] as i32) + (at[axis] * half).floor() + half) / f64::from(4096u32 << finer);
        assert!((tiles - tiles.round()).abs() < 1e-3, "it begins at {tiles} tiles");
        tiles.round() as u32
    });
    Tile { level: levels - 1 - finer as u8, face, x, y }
}

fn tiles_of(world: &World, view: &View, frame: &Frame, kind: usize) -> Vec<Tile> {
    drawn(frame, kind).iter().map(|tile| tile_of(view, world.levels, &tile.push)).collect()
}

/// The tile of a level where a place is, that is seen from the centre in this direction.
fn tile_at(s: DVec3, level: u8) -> Tile {
    let q = to_face(face_of(s), s);
    let tiles = f64::from(1u32 << level);
    let [x, y] = [q.x / q.z, q.y / q.z].map(|at| ((at + 1.0) * 0.5 * tiles) as u32);
    Tile { level, face: face_of(s), x, y }
}

/// The place so much of the way along a side of a tile, or as much beyond it.
fn on_side(tile: Tile, side: u8, along: f64, beyond: f64) -> DVec3 {
    match side {
        RIGHT => tile.at(1.0 + beyond, along),
        LEFT => tile.at(-beyond, along),
        ABOVE => tile.at(along, 1.0 + beyond),
        _ => tile.at(along, -beyond),
    }
}

/// Which of these tiles, of which none is in another, is beside a place on a side of one of them.
fn beside(tiles: &HashSet<Tile>, tile: Tile, side: u8, along: f64) -> Option<Tile> {
    let place = on_side(tile, side, along, 1e-4);
    (0..16).map(|level| tile_at(place, level)).find(|other| tiles.contains(other))
}

/// Whether a place on the ground is in the picture.
fn is_seen(view: &View, s: DVec3) -> bool {
    let camera = &view.camera;
    let to = s.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)) - camera.pos;
    let (up, far) = ((0.5 * camera.fov_y).tan(), to.dot(camera.forward()));
    let across = up * f64::from(view.width) / f64::from(view.height);
    let is_ahead = far > 0.0 && to.dot(camera.right()).abs() < across * far && to.dot(camera.up()).abs() < up * far;
    is_ahead && to_unit(camera.pos).dot(s) > 1.0
}

/// Squares along the side of a tile, as a power of two (`docs/parts/land.md`). Beside a tile there may be others
/// that are finer by so many levels: they have a corner wherever it has one.
fn squares(level: u8) -> u8 {
    [4, 4, 3, 3, 3, 2, 2][usize::from(level.min(6))]
}

/// How far it is from the viewer to the nearest place of a tile, in unit space.
fn how_far(view: &View, tile: Tile) -> f64 {
    let (at, mut nearest, mut reach) = (to_unit(view.camera.pos), [0.5, 0.5], 0.5);
    let to = |[x, y]: [f64; 2]| (tile.at(x, y) - at).length();
    for _ in 0..25 {
        let around = |i: i32| [0, 1].map(|axis| (nearest[axis] + f64::from([i % 5, i / 5][axis] - 2) * 0.5 * reach).clamp(0.0, 1.0));
        nearest = (0..25).map(around).min_by(|a, b| to(*a).total_cmp(&to(*b))).expect("they are 25");
        reach *= 0.6;
    }
    to(nearest)
}

/// Where the side of a tile goes past the viewer it has a corner ahead and the next one behind, which are close to each
/// other in the picture. They are rounded to sixteenths of a pixel (`shaders/land.vert`), and that turns the line that they
/// make. By how many pixels does it miss the places on the side that are in the picture, at most? (The corners are given
/// on the unit sphere.)
fn misses_by(view: &View, corners: [DVec3; 2]) -> f64 {
    let (camera, at) = (&view.camera, to_unit(view.camera.pos));
    let (up, height, size) = (at.normalize(), at.length() - 1.0, [view.width, view.height].map(f64::from));
    let (pixel, sight) = (2.0 * (0.5 * camera.fov_y).tan() / size[1], (height * (2.0 + height)).sqrt());
    // How many pixels across and down from the middle of the picture, times how far ahead, and that.
    let [a, b] = corners.map(|corner| {
        let mut x = corner - up;
        if height < 0.5 * (1.0 + height) * x.dot(x) {
            // Behind the horizon it is mirrored above it, and nothing comes up to the viewer.
            let edge = (x - up * x.dot(up)).normalize() * (sight / (1.0 + height));
            let y = x - edge + up * (height / (1.0 + height));
            x += (up * (1.0 / (1.0 + height)) + edge) * y.dot(y);
            let high = x.dot(up);
            x = x - up * (high - height + 0.5 * sight * (x - up * high).length()).max(0.0);
        }
        let to = (x - up * height).mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B));
        DVec3::new(to.dot(camera.right()) / pixel, -to.dot(camera.up()) / pixel, to.dot(camera.forward()))
    });
    // The part of the way from one to the other that is in the picture.
    let (mut from, mut to) = (0.0f64, 1.0f64);
    for i in 0..4 {
        let [one, other] = [a, b].map(|p| 0.5 * size[i / 2] * p.z + [p.x, -p.x, p.y, -p.y][i]);
        match (one < 0.0, other < 0.0) {
            (true, true) => return 0.0,
            (true, false) => from = from.max(one / (one - other)),
            (false, true) => to = to.min(one / (one - other)),
            (false, false) => {}
        }
    }
    if from >= to {
        return 0.0;
    }
    let sixteenth = |at: f64, far: f64| (at / far * 16.0).round() / 16.0 * far;
    let [c, d] = [a, b].map(|p| DVec3::new(sixteenth(p.x, p.z), sixteenth(p.y, p.z), p.z));
    let line = c.cross(d);
    let misses = |part: f64| {
        let p = a + (b - a) * part;
        (line.dot(p) / (line.x.hypot(line.y) * p.z)).abs()
    };
    misses(from).max(misses(to))
}

/// The tiles that a picture is made of if it should be of these ones, but of some of them only coarser ones are
/// there. `meet`: neighbours have to fit together, seen from there. None is coarser than it has to be for that. `past`: also
/// not where a side goes past the viewer.
fn in_place_of(wanted: &[Tile], there: impl Fn(Tile) -> u8, meet: Option<&View>, past: bool) -> HashSet<Tile> {
    let mut levels: HashMap<Tile, u8> = wanted.iter().map(|tile| (*tile, there(*tile).min(tile.level))).collect();
    let (all, mut is_done) = (wanted.iter().copied().collect::<HashSet<_>>(), meet.is_none());
    let far: HashMap<Tile, f64> = wanted.iter().filter_map(|tile| Some((*tile, how_far(meet.filter(|_| past)?, *tile)))).collect();
    // Whether two of different levels would meet closer to the viewer than a square of the coarser one is wide.
    let is_past = |tiles: [Tile; 2], level: u8| {
        let square = 2.0 / f64::from(1u32 << (level + squares(level)));
        past && tiles.iter().all(|tile| far[tile] < square)
    };
    while !is_done {
        is_done = true;
        let mut lower = |levels: &mut HashMap<Tile, u8>, tile: Tile, most: u8| {
            if levels[&tile] > most {
                levels.insert(tile, most);
                is_done = false;
            }
        };
        for tile in wanted {
            for side in [RIGHT, LEFT, ABOVE, BELOW] {
                // (Beside a finer one it finds one of several. All of those find this one.)
                let Some(other) = beside(&all, *tile, side, 0.5) else { continue };
                let level = levels[tile].min(levels[&other]);
                let most = level + if is_past([*tile, other], level) { 0 } else { squares(level) };
                lower(&mut levels, *tile, most);
                lower(&mut levels, other, most);
            }
            // All of a tile that is drawn in place of finer ones is drawn.
            let level = levels[tile];
            for other in wanted.iter().filter(|other| level < tile.level && other.level >= level && other.above(level) == tile.above(level))
            {
                lower(&mut levels, *other, level);
            }
        }
    }
    levels.iter().map(|(tile, level)| tile.above(*level)).collect()
}

/// On a finer screen, and with a very wide lens, dashes are drawn in tiles of their own, that are larger than those
/// of whole lines (`docs/parts/lines.md`).
fn has_two_sizes(view: &View) -> bool {
    let pixel = 2.0 * (0.5 * view.camera.fov_y).tan() / f64::from(view.height);
    view.density > 1.0 || mosaic::PIXELS * pixel > 1.0
}

/// How far a tile is from the place opposite the viewer, as an angle at the centre, by a grid of places in it.
fn from_opposite(view: &View, tile: Tile) -> f64 {
    let opposite = to_unit(view.camera.pos).normalize() * -1.0;
    let places = (0..=32).flat_map(|i| (0..=32).map(move |k| tile.at(f64::from(i) / 32.0, f64::from(k) / 32.0)));
    places.map(|place| place.dot(opposite).clamp(-1.0, 1.0).acos()).fold(f64::INFINITY, f64::min)
}

/// Whatever is missing: no place is drawn twice in one layer, what is drawn is what the file has in that tile,
/// and areas have their corners where those of their neighbours are, as far as that is in the picture. The place
/// opposite the viewer is in no tile, nor within a square of one: it is everywhere around the picture.
fn check(drawer: &Drawer, view: &View, frame: &Frame, what: &str) {
    let world = drawer.world;
    for kind in AREAS.chain(LINES) {
        let tiles = tiles_of(world, view, frame, kind);
        let all: HashSet<Tile> = tiles.iter().copied().collect();
        let is_twice = |tile: &Tile| (0..tile.level).any(|level| all.contains(&tile.above(level)));
        if AREAS.contains(&kind) || !has_two_sizes(view) {
            assert!(all.len() == tiles.len() && !all.iter().any(is_twice), "{what}, {}: a place is drawn twice", NAMES[kind]);
        }
        for (tile, draw) in tiles.iter().zip(drawn(frame, kind)) {
            let what = || format!("{what}, {}: {tile:?}", NAMES[kind]);
            let words = drawer.words(draw);
            if (draw.first as usize) < drawer.fixed.len() {
                // Something that covers all of it is drawn on every level.
                let is_all =
                    (0..=tile.level).any(|level| world.piece(kind, tile.above(level)).is_some_and(|piece| piece.cover == Cover::All));
                assert!(is_all, "{} is not all covered", what());
            } else {
                let piece = world.piece(kind, *tile).unwrap_or_else(|| panic!("{} is not in the file", what()));
                if AREAS.contains(&kind) {
                    let words: HashSet<u32> = words.iter().map(|word| word & !fans::BEGINS).collect();
                    let is_there = piece.chains.iter().flatten().all(|corner| words.contains(&fans::word(*corner)));
                    assert!(is_there && !piece.chains.is_empty(), "{} has other corners", what());
                } else {
                    let firsts: HashSet<u32> = piece.chains.iter().map(|stroke| lines::word(lines::BEGINS, stroke[0])).collect();
                    let is_there = words.iter().filter(|word| *word >> 26 == lines::BEGINS).all(|word| firsts.contains(word));
                    assert!(is_there && words[0] >> 26 == lines::BEGINS, "{} has other lines", what());
                }
            }
            let square = 2.0 / f64::from(1u32 << (tile.level + squares(tile.level)));
            assert!(!AREAS.contains(&kind) || from_opposite(view, *tile) > square, "{} is opposite", what());
            for side in [RIGHT, LEFT, ABOVE, BELOW].into_iter().filter(|_| AREAS.contains(&kind)) {
                let places = (0..32).map(|n| (f64::from(n) + 0.5) / 32.0).filter(|along| is_seen(view, on_side(*tile, side, *along, 0.0)));
                for (along, other) in places.filter_map(|along| Some((along, beside(&all, *tile, side, along)?))) {
                    let (level, finer) = (tile.level.min(other.level), tile.level.saturating_sub(other.level));
                    assert!(tile.level.abs_diff(other.level) <= squares(level), "{} does not fit to {other:?}", what());
                    // If they are not of one level, the coarser one has a corner there every 2^n steps of this one.
                    let steps = if other.level == tile.level { 0 } else { u32::from(12 - squares(level) + finer) };
                    assert_eq!(draw.push[4] >> (4 * side) & 15, steps, "{} beside {other:?}", what());
                    if finer > 0 {
                        // The finer one is drawn an eighth of a pixel beyond that side. So nothing shows between them.
                        let wide = 1.0 / f64::from(1u32 << (squares(level) - finer));
                        let first = (along * f64::from(1u32 << (squares(level) - finer))).floor() * wide;
                        let off = misses_by(view, [first, first + wide].map(|along| on_side(*tile, side, along, 0.0)));
                        assert!(off < 0.125, "{} beside {other:?} is off by {off} pixels", what());
                    }
                }
            }
        }
    }
}

/// The place on the ground that is seen in a picture, `x` and `y` going from -1 to 1 across and up. As a direction from
/// the centre, on the sphere that the ellipsoid is in unit space.
fn seen(view: &View, [x, y]: [f64; 2]) -> Option<DVec3> {
    let camera = &view.camera;
    let up = (0.5 * camera.fov_y).tan();
    let across = up * f64::from(view.width) / f64::from(view.height);
    let ray = camera.forward() + camera.right() * (x * across) + camera.up() * (y * up);
    let (near, _) = ray_ellipsoid(camera.pos, ray).filter(|(near, _)| *near > 0.0)?;
    Some(to_unit(camera.pos + ray * near).normalize())
}

/// Where in a tile a place is, in steps.
fn steps_in(tile: Tile, s: DVec3) -> [f64; 2] {
    let q = to_face(tile.face, s);
    let tiles = f64::from(1u32 << tile.level);
    [(q.x / q.z, tile.x), (q.y / q.z, tile.y)].map(|(at, x)| 4096.0 * ((at + 1.0) * 0.5 * tiles - f64::from(x)))
}

/// What one sees where these layers are drawn: 0 is the sea or a lake, 1 is land and 2 is ice.
fn shown([land, lake, ice]: [bool; 3]) -> usize {
    if ice { 2 } else { usize::from(land && !lake) }
}

/// At any place of a picture it has to show what the finest pieces say that are there, or coarser ones that it draws in
/// their place: ice over land, and land but where a lake is. Returns how many places have been looked at.
fn check_what_is_seen(drawer: &Drawer, r: &mut Random, view: &View, frame: &Frame, what: &str) -> [u32; 3] {
    let world = drawer.world;
    let tiles = AREAS.map(|kind| tiles_of(world, view, frame, kind).into_iter().collect::<HashSet<_>>()).collect::<Vec<_>>();
    let mut places = [0; 3];
    for _ in 0..150 {
        let Some(s) = seen(view, [r.range(-1.0, 1.0), r.range(-1.0, 1.0)]) else { continue };
        let levels = tiles.iter().map(|tiles| (0..world.levels).find(|level| tiles.contains(&tile_at(s, *level)))).collect::<Vec<_>>();
        // (Where nothing is drawn there is nothing, or a lake as large as its tile.)
        let Some(finest) = levels.iter().flatten().copied().max() else { continue };
        let is_there = |kind: usize, level: u8| {
            let piece = world.piece(kind, tile_at(s, level)).filter(|piece| drawer.came[piece.block]);
            piece.map(|piece| piece.holds(steps_in(tile_at(s, level), s)))
        };
        let drawn: Vec<bool> =
            levels.iter().enumerate().map(|(kind, level)| level.is_some_and(|level| is_drawn(world, kind, s, level))).collect();
        let right: Vec<bool> = levels
            .iter()
            .enumerate()
            .map(|(kind, level)| (0..=level.unwrap_or(finest)).rev().find_map(|level| is_there(kind, level)).unwrap_or(false))
            .collect();
        let [is, should] = [&drawn, &right].map(|layers| shown([layers[0], layers[1], layers[2]]));
        assert_eq!(is, should, "{what}: {s:?} at levels {levels:?}, drawn {drawn:?}, there {right:?}");
        places[is] += 1;
    }
    places
}

/// Whatever is there: a place that is land in every piece that has it, from its face down to the finest one that the view
/// asks for, is shown as land, and so on for lakes, ice and the sea. (Where they do not agree it is up to what is there.)
/// `whole` is the picture of one who has everything. Returns how many places have been looked at.
fn check_that_nothing_is_open(world: &World, r: &mut Random, view: &View, frame: &Frame, whole: &Frame, what: &str) -> [u32; 3] {
    let [tiles, all] = [frame, whole]
        .map(|frame| AREAS.map(|kind| tiles_of(world, view, frame, kind).into_iter().collect::<HashSet<_>>()).collect::<Vec<_>>());
    let level_at = |tiles: &HashSet<Tile>, s: DVec3| (0..world.levels).find(|level| tiles.contains(&tile_at(s, *level)));
    let mut places = [0; 3];
    for _ in 0..40 {
        let Some(s) = seen(view, [r.range(-1.0, 1.0), r.range(-1.0, 1.0)]) else { continue };
        let finest = all.iter().filter_map(|tiles| level_at(tiles, s)).max().unwrap_or(world.levels - 1);
        let says = [0, 1, 2].map(|kind| {
            let pieces = (0..=finest).filter_map(|level| Some((level, world.piece(kind, tile_at(s, level))?)));
            let mut holds = pieces.map(|(level, piece)| piece.holds(steps_in(tile_at(s, level), s)));
            let first = holds.next().unwrap_or(false);
            holds.all(|other| other == first).then_some(first)
        });
        let [Some(land), Some(lake), Some(ice)] = says else { continue };
        let should = shown([land, lake, ice]);
        let drawn = [0, 1, 2].map(|kind| level_at(&tiles[kind], s).is_some_and(|level| is_drawn(world, kind, s, level)));
        assert_eq!(shown(drawn), should, "{what}: {s:?}, down to level {finest}, drawn {drawn:?}");
        places[should] += 1;
    }
    places
}

/// Whether an area is drawn at a place, in the tile of this level.
fn is_drawn(world: &World, kind: usize, s: DVec3, level: u8) -> bool {
    let mut pieces = (0..=level).rev().filter_map(|level| world.piece(kind, tile_at(s, level)).map(|piece| (level, piece)));
    pieces.next().is_some_and(|(level, piece)| piece.holds(steps_in(tile_at(s, level), s)))
}

// ------------------------------------------------------------------------------------ the tests --

/// How many tiles of each kind there are.
fn counts(frame: &Frame) -> [usize; 5] {
    [0, 1, 2, 3, 4].map(|kind| drawn(frame, kind).len())
}

/// Asserts that two pictures are the same, whatever memory their corners are in.
fn same(drawer: &Drawer, frame: &Frame, whole: &Frame, what: &str) {
    assert_eq!(counts(frame), counts(whole), "{what}");
    let corners = drawer.world.corners.words();
    for kind in AREAS.chain(LINES) {
        let one: Vec<_> = drawn(frame, kind).iter().map(|tile| (tile.push, drawer.words(tile))).collect();
        let other: Vec<_> =
            drawn(whole, kind).iter().map(|tile| (tile.push, &corners[tile.first as usize..][..tile.count as usize])).collect();
        // (In what order they were found does not matter, and it is not always the same.)
        let [a, b] = [&one, &other].map(|tiles| tiles.iter().collect::<HashSet<_>>());
        assert!(a == b, "{what}, {}", NAMES[kind]);
    }
    assert!(!frame.has_ground() || frame.land.push == whole.land.push, "{what}");
}

/// Anywhere on the Earth, with all of it and with some of it: once all that is wanted has been read it is the
/// same picture, tile by tile and corner by corner.
#[test]
fn e2e_what_is_there_is_drawn_as_if_all_were_there() {
    let world = earth();
    let mut r = Random(1);
    let mut drawer = Drawer::new(world, 160, 4);
    let mut tiles = [0; 5];
    for n in 0..400 {
        let place = r.direction();
        let view = r.view(place);
        // Mostly all of it.
        let features = on((0..5).filter(|_| n % 3 > 0 || r.below(4) > 0));
        let (frame, whole) = (drawer.finish(&view, features), whole(world, &view, features));
        let what = format!("view {n}, {features:?}, {view:?}");
        same(&drawer, &frame, &whole, &what);
        check(&drawer, &view, &frame, &what);
        tiles = [0, 1, 2, 3, 4].map(|kind| tiles[kind] + counts(&frame)[kind]);
    }
    println!("{tiles:?} tiles");
    assert!(tiles.iter().all(|n| *n > 300), "{tiles:?}");
}

/// On a very large display there is no room for all tiles that are small enough, and some of those that stay large have no
/// quarter that is in the picture. They are read all the same. Else a much coarser one is drawn in place of each, and of
/// all others that are in it, for as long as somebody stands still, and nothing says that anything is missing.
#[test]
fn e2e_a_large_tile_is_read_though_none_of_its_quarters_is_in_the_picture() {
    let world = earth();
    let views: [(&str, [f64; 6]); 2] = [
        ("over the North Sea", [53.76130144214406, 4.161211154259645, 3587659.88, 178.89156, -88.900528, 43.581369]),
        ("over Germany", [52.0, 10.0, 3.0e6, 0.0, -90.0, 45.0]),
    ];
    for (what, [lat, lon, height, heading, pitch, fov]) in views {
        let [heading, pitch, fov] = [heading, pitch, fov].map(f64::to_radians);
        let camera = Camera::from_geodetic(Geodetic::from_degrees(lat, lon, height), heading, pitch, 0.0, fov);
        let view = View { camera, width: 7680, height: 4320, density: 1.0, ..over(DVec3::X, height) };
        // There is room for everything, so nothing is coarser for want of that.
        let mut drawer = Drawer::new(world, world.blocks.len() as u32, 4);
        let (frame, whole) = (drawer.finish(&view, on(0..5)), whole(world, &view, on(0..5)));
        for kind in AREAS.chain(LINES) {
            let [got, wanted] = [&frame, &whole].map(|frame| tiles_of(world, &view, frame, kind).into_iter().collect::<HashSet<_>>());
            let coarser: Vec<_> = got.difference(&wanted).collect();
            assert!(coarser.is_empty(), "{what}, {}: {coarser:?} in place of others", NAMES[kind]);
        }
        same(&drawer, &frame, &whole, what);
    }
}

/// In a world that has something of everything everywhere it is known what has to be drawn, whatever is there: of lines the
/// finest that there is, and of areas the finest that fit together. Returns how many tiles are coarser than the view asks
/// for, how many of these only because of their neighbours, how many though these have all that is asked for, too, and how
/// many could be finer if they were not right beside the viewer.
fn check_the_finest(drawer: &Drawer, view: &View, frame: &Frame, whole: &Frame, kinds: Range<usize>, what: &str) -> [usize; 4] {
    let world = drawer.world;
    let mut coarser = [0; 4];
    for kind in kinds {
        // The finest level that is there.
        let there = |tile: Tile| {
            let is_there = |level: &u8| drawer.came[world.piece(kind, tile.above(*level)).expect("it is full").block];
            (0..=tile.level).take_while(is_there).last()
        };
        let wanted = tiles_of(world, view, whole, kind);
        let got: HashSet<Tile> = tiles_of(world, view, frame, kind).into_iter().collect();
        if !wanted.iter().any(|tile| there(*tile).is_some()) {
            assert!(got.is_empty(), "{what}, {}", NAMES[kind]);
            continue;
        }
        let [expected, farther] =
            [true, false].map(|past| in_place_of(&wanted, |tile| there(tile).unwrap(), AREAS.contains(&kind).then_some(view), past));
        assert_eq!(got, expected, "{what}, {}", NAMES[kind]);
        coarser[3] += farther.difference(&expected).count();
        let (all, has) = (wanted.iter().copied().collect(), |tile: Tile| there(tile) == Some(tile.level));
        for tile in wanted.iter().filter(|tile| !got.contains(tile)) {
            let mut others = [RIGHT, LEFT, ABOVE, BELOW].into_iter().filter_map(|side| beside(&all, *tile, side, 0.5));
            coarser[0] += 1;
            coarser[1] += usize::from(has(*tile));
            coarser[2] += usize::from(has(*tile) && others.all(has));
        }
    }
    coarser
}

/// Whatever has been read, is still on its way or cannot be read.
#[test]
fn e2e_in_place_of_what_is_missing_the_finest_is_drawn_that_is_there() {
    let world = full();
    let mut r = Random(2);
    let all = world.blocks.len() as u32;
    let (mut pictures, mut coarser, mut lowered) = (0, 0, 0);
    for round in 0..36 {
        let mut drawer = Drawer::new(world, all, 24);
        // How many of a hundred cannot be read, and of those with large tiles.
        let [lost, first] = [[0, 0], [2, 30], [10, 10], [40, 40], [0, 50]][round % 5];
        let kinds = if round % 3 == 0 { LINES } else { AREAS };
        for n in 0..2 {
            // Around the corner of the cube, and anywhere on the three faces.
            let is_close = first > 10 && r.below(2) == 0;
            let near = if is_close { 0.03 } else { [0.1, 1.0][r.below(2)] };
            let mut place = r.direction() * near + DVec3::new(1.0, 1.0, 1.0) * (1.0 / 3f64.sqrt());
            if !FULL.contains(&face_of(place)) {
                place = r.place();
            }
            let mut view = r.view(place.normalize());
            if is_close {
                // The smallest tiles, where the faces meet, of which some have only large ones.
                view = View { density: view.density, ..over(place.normalize(), r.range(2e5, 5e5)) };
            }
            let features = on(kinds.clone().filter(|kind| *kind != 1 || r.below(3) > 0));
            let whole = whole(world, &view, features);
            loop {
                let frame = drawer.picture(&view, features);
                let what = format!("round {round}, view {n}, {features:?}, {view:?}");
                if r.below(3) == 0 {
                    pictures += 1;
                    check(&drawer, &view, &frame, &what);
                    let [all, because_of_others, ..] = check_the_finest(&drawer, &view, &frame, &whole, kinds.clone(), &what);
                    (coarser, lowered) = (coarser + all, lowered + because_of_others);
                }
                drawer.ask(features);
                if drawer.out.is_empty() {
                    break;
                }
                // Some of them come, in any order.
                for _ in 0..=r.below(drawer.out.len()) {
                    let i = r.below(drawer.out.len());
                    let of_large = (1..3).contains(&world.blocks[drawer.out[i].0].2);
                    drawer.read(i, r.below(100) < if of_large { first } else { lost });
                }
                drawer.copy(|| false);
            }
        }
    }
    println!("{pictures} pictures, {coarser} coarser tiles, {lowered} because of their neighbours, {all} blocks");
    assert!(pictures > 150 && coarser > 2000 && lowered > 50, "{pictures} {coarser} {lowered}");
}

/// In a world of many levels tiles get finer step by step from where something is missing: what is beside a coarse one is
/// coarser than it could be, and what is beside that is, too.
#[test]
fn e2e_what_is_missing_is_felt_by_the_neighbours_of_neighbours() {
    let world = deep();
    let mut r = Random(13);
    let (mut pictures, mut coarser) = (0, [0; 4]);
    for round in 0..16 {
        let mut drawer = Drawer::new(world, world.blocks.len() as u32, 24);
        // Down to about that place, with so many pixels that there are tiles of some levels between the coarsest and
        // the finest.
        let place = (beside_a_face() + r.direction() * 0.004).normalize();
        let at = ecef_to_geodetic(place.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)));
        let at = Geodetic { height: 10f64.powf(r.range(4.5, 5.5)), ..at };
        let camera = Camera::from_geodetic(at, r.range(0.0, 6.3), r.range(-1.5, -1.2), 0.0, 0.8);
        let view = View { camera, width: 5120, height: 2880, ..over(place, 1e5) };
        let features = on([0]);
        let whole = whole(world, &view, features);
        let wanted: HashSet<Tile> = tiles_of(world, &view, &whole, 0).into_iter().collect();
        for _ in 0..100 {
            let Some(s) = seen(&view, [r.range(-1.0, 1.0), r.range(-1.0, 1.0)]) else { continue };
            assert!((0..world.levels).any(|level| wanted.contains(&tile_at(s, level))), "it is not full at {s:?}: {view:?}");
        }
        loop {
            let frame = drawer.picture(&view, features);
            let what = format!("round {round}, {view:?}");
            check(&drawer, &view, &frame, &what);
            let more = check_the_finest(&drawer, &view, &frame, &whole, 0..1, &what);
            (pictures, coarser) = (pictures + 1, [0, 1, 2, 3].map(|i| coarser[i] + more[i]));
            drawer.ask(features);
            if drawer.out.is_empty() {
                break;
            }
            for _ in 0..=r.below(drawer.out.len()) {
                let i = r.below(drawer.out.len());
                // Of those with large tiles every other one cannot be read.
                let is_lost = (1..4).contains(&world.blocks[drawer.out[i].0].2) && r.below(2) == 0;
                drawer.read(i, is_lost);
            }
            drawer.copy(|| false);
        }
    }
    println!("{pictures} pictures, {coarser:?} coarser tiles, {} blocks", world.blocks.len());
    assert!(pictures > 50 && coarser[2] > 100, "{pictures} {coarser:?}");
}

/// From a few metres up to some kilometres over the ground, and as close to where two tiles meet, whatever is there of them.
/// How the corners of a side that goes past the viewer are rounded decides where it is in the picture. So no other tile may
/// have corners on it that this one does not know of.
#[test]
fn e2e_beside_the_viewer_no_two_levels_meet() {
    let (world, features) = (full(), on([0]));
    let mut r = Random(21);
    let (mut pictures, mut views, mut coarser) = (0, 0, [0; 4]);
    while views < 60 {
        let (tile, side) = (tile_at(r.place(), 1 + r.below(5) as u8), [RIGHT, LEFT, ABOVE, BELOW][r.below(4)]);
        let place = on_side(tile, side, r.range(0.0, 1.0), 10f64.powf(r.range(-6.0, -1.0)) * [1.0, -1.0][r.below(2)]).normalize();
        if !FULL.contains(&face_of(place)) {
            continue;
        }
        let on = ecef_to_geodetic(place.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)));
        let at = Geodetic { height: 10f64.powf(r.range(0.5, 4.0)), ..on };
        let camera = Camera::from_geodetic(at, r.range(0.0, 6.3), r.range(-0.6, 0.1), 0.0, r.range(0.6, 1.2));
        let view = View { camera, ..over(place, 1e5) };
        let whole = whole(world, &view, features);
        let mut drawer = Drawer::new(world, world.blocks.len() as u32, 24);
        views += 1;
        loop {
            let frame = drawer.picture(&view, features);
            let what = format!("view {views}, {view:?}");
            check(&drawer, &view, &frame, &what);
            let more = check_the_finest(&drawer, &view, &frame, &whole, 0..1, &what);
            (pictures, coarser) = (pictures + 1, [0, 1, 2, 3].map(|i| coarser[i] + more[i]));
            drawer.ask(features);
            if drawer.out.is_empty() {
                break;
            }
            for _ in 0..=r.below(drawer.out.len()) {
                let i = r.below(drawer.out.len());
                drawer.read(i, r.below(8) == 0);
            }
            drawer.copy(|| false);
        }
    }
    println!("{pictures} pictures, {coarser:?} coarser tiles");
    assert!(pictures > 200 && coarser[3] > 100, "{pictures} {coarser:?}");
}

/// Where all of a tile is lake, or ice, nobody draws the land under it. But a coarser tile that is drawn in place of that, for
/// something beside it is missing, does not say so. Then the land has to be there.
#[test]
fn e2e_land_is_drawn_unless_something_is_drawn_over_all_of_it() {
    let world = covered();
    let mut r = Random(14);
    let (mut places, mut laid_bare) = ([0; 3], 0);
    for round in 0..24 {
        let mut drawer = Drawer::new(world, world.blocks.len() as u32, 24);
        // Around the corner of the cube, where the smallest tiles are beside large ones if something is missing.
        let place = r.direction() * 0.03 + DVec3::new(1.0, 1.0, 1.0) * (1.0 / 3f64.sqrt());
        let (view, features) = (over(place.normalize(), r.range(2e5, 5e5)), on(AREAS));
        let whole = whole(world, &view, features);
        let wanted: HashSet<Tile> = AREAS.flat_map(|kind| tiles_of(world, &view, &whole, kind)).collect();
        loop {
            let frame = drawer.picture(&view, features);
            let what = format!("round {round}, {view:?}");
            check(&drawer, &view, &frame, &what);
            let tiles = AREAS.map(|kind| tiles_of(world, &view, &frame, kind).into_iter().collect::<HashSet<_>>()).collect::<Vec<_>>();
            let level_at = |tiles: &HashSet<Tile>, s: DVec3| (0..world.levels).find(|level| tiles.contains(&tile_at(s, *level)));
            let has_land = world.piece(0, Tile::whole(FULL[0])).is_some_and(|piece| drawer.came[piece.block]);
            for _ in 0..if has_land { 100 } else { 0 } {
                let Some(s) = seen(&view, [r.range(-1.0, 1.0), r.range(-1.0, 1.0)]).filter(|s| FULL.contains(&face_of(*s))) else {
                    continue;
                };
                // Whether the finest that is there covers all of its tile.
                let finest = level_at(&wanted, s).unwrap_or(world.levels - 1);
                let covers = |kind: usize| {
                    let there = |level: &u8| world.piece(kind, tile_at(s, *level)).is_some_and(|piece| drawer.came[piece.block]);
                    let last = (0..=finest).take_while(there).last().and_then(|level| world.piece(kind, tile_at(s, level)));
                    last.is_some_and(|piece| piece.cover == Cover::All)
                };
                let drawn = [0, 1, 2].map(|kind| level_at(&tiles[kind], s).is_some_and(|level| is_drawn(world, kind, s, level)));
                // (Once nothing is missing neither the land nor the lake is drawn where that covers all of a tile.)
                let is_lake = drawn[1] || (covers(1) && tiles[..2].iter().all(|tiles| level_at(tiles, s).is_none()));
                let (is, should) = (shown(drawn), shown([true, is_lake, drawn[2]]));
                assert_eq!(is, should, "{what}: {s:?}, drawn {drawn:?}");
                places[is] += 1;
                // The land is seen, though that would cover it.
                laid_bare += u32::from(is == 1 && (covers(1) || covers(2)));
            }
            drawer.ask(features);
            if drawer.out.is_empty() {
                break;
            }
            for _ in 0..=r.below(drawer.out.len()) {
                let i = r.below(drawer.out.len());
                let is_lost = (1..3).contains(&world.blocks[drawer.out[i].0].2) && r.below(10) == 0;
                drawer.read(i, is_lost);
            }
            drawer.copy(|| false);
        }
    }
    println!("{places:?} places, {laid_bare} of them under something that is not drawn");
    assert!(places.iter().all(|n| *n > 1000) && laid_bare > 100, "{places:?} {laid_bare}");
}

/// Whole lines and dashes are drawn in tiles of two sizes on a finer screen, if a frame has room for both. What is drawn in
/// place of those that are missing takes room, too. (`Frame` ends the program if somebody has not asked.)
#[test]
fn e2e_a_picture_full_of_lines_has_room_for_what_is_drawn_in_place_of_others() {
    let world = lined();
    let mut r = Random(15);
    let (mut pictures, mut most) = (0, 0);
    for round in 0..40 {
        let mut drawer = Drawer::new(world, world.blocks.len() as u32, 24);
        // Towards the horizon, where the most tiles are, and very many pixels.
        let place = (DVec3::new(1.0, 1.0, 1.0) * (1.0 / 3f64.sqrt()) + r.direction() * 0.6).normalize();
        let at = ecef_to_geodetic(place.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)));
        let (height, lens) = (10f64.powf(r.range(4.5, 6.8)), r.range(0.2, 1.4));
        let pitch = (r.range(-0.6, 0.2) * lens - (WGS84_A / (WGS84_A + height)).acos()).max(-1.57);
        let camera = Camera::from_geodetic(Geodetic { height, ..at }, r.range(0.0, 6.3), pitch, 0.0, lens);
        let view = View { camera, width: 7680, height: 4320, density: 1.2, ..over(place, 1e5) };
        let features = on(LINES);
        loop {
            let frame = drawer.picture(&view, features);
            check(&drawer, &view, &frame, &format!("round {round}, {view:?}"));
            (pictures, most) = (pictures + 1, LINES.map(|kind| drawn(&frame, kind).len()).max().unwrap().max(most));
            drawer.ask(features);
            if drawer.out.is_empty() {
                break;
            }
            for _ in 0..=r.below(drawer.out.len()) {
                drawer.read(r.below(drawer.out.len()), false);
            }
            drawer.copy(|| false);
        }
    }
    println!("{pictures} pictures, with up to {most} tiles of a kind");
    assert!(pictures > 200 && most > 120, "{pictures} {most}");
}

/// Lakes that are larger than the tiles that they are in, and ice: Lake Superior, Lake Victoria, the Caspian Sea, and
/// Greenland.
const COVERED: [[f64; 2]; 4] = [[47.7, -87.5], [-1.0, 33.0], [42.0, 50.5], [72.0, -40.0]];

/// For whoever stands still, wherever that is, and in whatever order blocks come: what is shown of a place is never
/// coarser than before, and always what the finest say that are there of each layer. In the end it is the picture of one
/// who has everything.
#[test]
fn e2e_who_stands_still_sees_it_get_finer_and_nothing_go() {
    let world = earth();
    let mut r = Random(4);
    let all = world.blocks.len() as u32;
    let mut drawer = Drawer::new(world, all, 6);
    let (mut pictures, mut steps, mut places) = (0, 0, [0; 3]);
    for n in 0..60 {
        if n % 6 == 0 {
            drawer = Drawer::new(world, all, 6);
        }
        let [lat, lon] = COVERED[n / 2 % 4];
        let covered = to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat + r.range(-2.0, 2.0), lon + r.range(-2.0, 2.0), 0.0)));
        let place = if n % 2 == 0 { covered } else { r.direction() };
        let (view, features) = (r.view(place), on(0..5));
        let whole = whole(world, &view, features);
        let what = format!("view {n}, {view:?}");
        let kinds = 0..if has_two_sizes(&view) { AREAS.end } else { LINES.end };
        let wanted: Vec<_> = kinds.map(|kind| tiles_of(world, &view, &whole, kind)).collect();
        let mut levels: Vec<Vec<Option<u8>>> = wanted.iter().map(|tiles| vec![None; tiles.len()]).collect();
        let last = loop {
            let frame = drawer.picture(&view, features);
            check(&drawer, &view, &frame, &what);
            let seen = check_what_is_seen(&drawer, &mut r, &view, &frame, &what);
            places = [0, 1, 2].map(|i| places[i] + seen[i]);
            pictures += 1;
            for (kind, (wanted, levels)) in wanted.iter().zip(&mut levels).enumerate() {
                let all: HashSet<Tile> = tiles_of(world, &view, &frame, kind).into_iter().collect();
                for (tile, before) in wanted.iter().zip(levels) {
                    let level = (0..=tile.level).find(|level| all.contains(&tile.above(*level)));
                    assert!(level >= *before, "{what}, {}: {level:?} after {before:?} in {tile:?}", NAMES[kind]);
                    steps += u32::from(level > *before);
                    *before = level;
                }
            }
            drawer.ask(features);
            let counts = drawer.blocks.counts();
            if (counts.on_their_way, counts.waiting) == (0, 0) {
                assert_eq!((counts.without_room, counts.refused), (0, 0), "{what}");
                break frame;
            }
            for _ in 0..r.below(drawer.out.len() + 1) {
                drawer.read(r.below(drawer.out.len()), false);
            }
            let is_busy = r.below(4) == 0;
            drawer.copy(|| is_busy);
        };
        same(&drawer, &last, &whole, &what);
    }
    println!("{pictures} pictures, {steps} times finer, {places:?} places");
    assert!(pictures > 250 && steps > 700 && places.iter().all(|n| *n > 1000), "{pictures} {steps} {places:?}");
}

/// An area whose outlines go round the place opposite the viewer would go round the whole picture. So a face that has it
/// in it, or close beside it, is not drawn while its quarters are missing, and the other faces are.
#[test]
fn e2e_a_face_that_would_go_round_the_picture_waits_for_its_quarters() {
    let world = full();
    let mut r = Random(11);
    let (mut waits, mut whole_faces) = (0, 0);
    for n in 0..80 {
        let mut drawer = Drawer::new(world, world.blocks.len() as u32, 24);
        // On the other side of the globe, or nearly.
        let opposite = DVec3::new(1.0, 1.0, 1.0) * (1.0 / 3f64.sqrt()) + r.direction() * r.range(0.0, 0.9);
        let (view, features) = (over(opposite.normalize() * -1.0, 10f64.powf(r.range(7.1, 7.8))), on(AREAS));
        let whole = whole(world, &view, features);
        drawer.picture(&view, features);
        drawer.ask(features);
        while let Some(i) = drawer.out.iter().position(|(block, _)| world.blocks[*block].2 == 0) {
            drawer.read(i, false);
        }
        drawer.copy(|| false);
        let frame = drawer.picture(&view, features);
        let what = format!("view {n}, {view:?}");
        check(&drawer, &view, &frame, &what);
        for kind in AREAS {
            let [got, wanted] = [&frame, &whole].map(|frame| tiles_of(world, &view, frame, kind));
            for face in FULL.map(Tile::whole) {
                let is_wanted = wanted.iter().any(|tile| tile.above(0) == face);
                let (is_drawn, far) = (got.contains(&face), from_opposite(&view, face));
                // (An eighth of the globe's radius, which is a square of a face.)
                assert!(!is_drawn || (far > 0.125 && is_wanted), "{what}: {face:?} is drawn, {far} from there");
                assert!(is_drawn || far < 0.18 || !is_wanted, "{what}: {face:?} is missing, {far} from there");
                waits += u32::from(!is_drawn && is_wanted);
                whole_faces += u32::from(is_drawn);
            }
        }
        let last = drawer.finish(&view, features);
        same(&drawer, &last, &whole, &what);
    }
    println!("{waits} faces had to wait, {whole_faces} were drawn as a whole");
    assert!(waits > 50 && whole_faces > 50, "{waits} {whole_faces}");
}

/// What is read first, after the coarsest of everything, is what most of the picture is waiting for. (How much of it that
/// is is only reckoned roughly, and as if nothing of a tile were beside the picture. On the whole it is nine tenths of what
/// it could be.)
#[test]
fn e2e_what_most_of_the_picture_waits_for_is_read_first() {
    let world = full();
    let mut r = Random(9);
    let (mut most, mut got) = (0, 0);
    for _ in 0..12 {
        let mut drawer = Drawer::new(world, world.blocks.len() as u32, 1);
        let place = r.place();
        // From a low place along the ground.
        let at =
            Geodetic { height: 10f64.powf(r.range(4.5, 6.0)), ..ecef_to_geodetic(place.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B))) };
        let camera = Camera::from_geodetic(at, r.range(0.0, 6.3), -0.5, 0.0, 1.0);
        let (view, features) = (View { camera, ..over(place, 1e5) }, on(AREAS));
        let whole = whole(world, &view, features);
        let wanted: HashSet<Tile> = tiles_of(world, &view, &whole, 0).into_iter().collect();
        let places: Vec<(DVec3, Tile)> = (0..64 * 40)
            .filter_map(|i| seen(&view, [(f64::from(i % 64) + 0.5) / 32.0 - 1.0, (f64::from(i / 64) + 0.5) / 20.0 - 1.0]))
            .filter_map(|s| Some((s, (0..world.levels).map(|level| tile_at(s, level)).find(|tile| wanted.contains(tile))?)))
            .collect();
        loop {
            drawer.picture(&view, features);
            drawer.ask(features);
            let Some((block, _)) = drawer.out.first() else { break };
            // Of each block that could be read next, how many places wait for it.
            let mut waiting: HashMap<usize, u32> = HashMap::new();
            for (kind, (_, tile)) in AREAS.flat_map(|kind| places.iter().map(move |place| (kind, place))) {
                let mut way = (0..=tile.level).map(|level| world.pieces[&(kind, tile.above(level))].block);
                if let Some(missing) = way.find(|block| !drawer.came[*block]) {
                    *waiting.entry(missing).or_default() += 1;
                }
            }
            // (The coarsest come before all others, whoever waits for them.)
            if !is_coarsest(world, *block) {
                most += waiting.values().max().copied().unwrap_or(0);
                got += waiting.get(block).copied().unwrap_or(0);
            }
            drawer.read(0, false);
            drawer.copy(|| false);
        }
    }
    println!("{got} of {most} places");
    assert!(got > most * 17 / 20, "{got} of {most} places");
}

/// Asserts that nothing takes memory.
#[track_caller]
fn quiet<T>(what: impl FnOnce() -> T) -> T {
    let all = AllocScope::begin();
    let out = what();
    assert_eq!(all.allocs(), 0, "it takes its memory at the beginning");
    out
}

/// The blocks that have the faces of a layer, or the quarters of those of an area. They are always to be there.
fn is_coarsest(world: &World, block: usize) -> bool {
    let (_, kind, level) = world.blocks[block];
    level < if AREAS.contains(&kind) { 2 } else { 1 }
}

/// Flights over the Earth, and over a world full of everything, with room for less than there is in view: down to a place,
/// along the ground and to another one, while blocks come late or never and the GPU is still busy with some of the slots.
/// No picture takes any memory, nor does a block that has been read before; none has anything in it that is not in the
/// file, or anything twice, and nothing is open in it; nothing is copied to where a picture has something from; and the
/// coarsest of everything is read once, and stays.
#[test]
fn e2e_a_flight_takes_no_memory_and_shows_nothing_wrong() {
    let mut r = Random(5);
    let mut frame = Frame::new();
    // So many blocks were read, so many of them again, and so many copied. So many had to wait for the picture before.
    let (mut read, mut again, mut copied, mut left, mut waited) = (0, 0, 0, 0, 0);
    let (mut places, mut lost, mut without_room) = ([0; 3], 0, 0);
    for n in 0..12 {
        // In every third, over far more than there is room for, blocks are there with the next picture.
        let (world, more, is_quick) = [(earth(), 3, false), (earth(), 15, false), (full(), 40, true)][n % 3];
        let coarsest = always(world);
        println!("flight {n}: {coarsest} of {} blocks are always there, and room for {more} more", world.blocks.len());
        let mut drawer = Drawer::new(world, coarsest + more, 4);
        drawer.slots.iter_mut().for_each(|slot| slot.reserve(SLOT));
        let mut was_there = HashSet::new();
        let [mut from, to] = [(); 2].map(|()| r.place());
        if n % 4 > 1 && !is_quick {
            // Ice, and lakes that are larger than a tile.
            let [lat, lon] = COVERED[3 - n % 3];
            from = to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0)));
        }
        let (low, seed) = (r.range(0.003, 0.05), r.next());
        // Twice the same: much of it is read again.
        for round in 0..2 {
            let mut r = Random(seed);
            // In one of two a part of the file has gone bad. Before the second round it is good again.
            let is_bad = |block: usize| n % 2 == 1 && round == 0 && !is_coarsest(world, block) && block % 3 == 0;
            drawer.blocks.try_again();
            for i in 0..50 {
                let t = f64::from(i) / 50.0;
                let place = if t < 0.4 { from } else { (from * (1.0 - 0.3 * (t - 0.4)) + to * (0.3 * (t - 0.4))).normalize() };
                let mut view = if is_quick { over(place, 1.0) } else { r.view(place) };
                let height = low * (3.0 / low).powf((1.0 - 2.5 * t).max(0.0));
                view.camera.pos = place.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)) * (1.0 + height);
                let what = format!("flight {n}, picture {i}: {view:?}");
                loop {
                    frame.reset();
                    quiet(|| drawer.blocks.emit(&mut frame, &view, on(0..5)));
                    drawer.remember(&frame);
                    check(&drawer, &view, &frame, &what);
                    while let Some(job) = quiet(|| drawer.blocks.to_read()) {
                        let block = world.blocks.iter().position(|(range, ..)| *range == job.range()).expect("a block of this file");
                        assert!(!is_coarsest(world, block) || !was_there.contains(&block), "{what}: {block} did not stay");
                        drawer.out.push((block, job));
                    }
                    // The very first picture waits for all that there is room for, as the program does.
                    let is_first = (round, i) == (0, 0) && !drawer.out.is_empty();
                    for _ in 0..if is_quick || is_first { drawer.out.len() } else { r.below(drawer.out.len() + 1) } {
                        let i = r.below(drawer.out.len());
                        let (block, is_lost) = (drawer.out[i].0, is_bad(drawer.out[i].0));
                        (read, lost) = (read + usize::from(!is_lost), lost + usize::from(is_lost));
                        if is_lost || was_there.insert(block) {
                            drawer.read(i, is_lost);
                        } else {
                            quiet(|| drawer.read(i, false));
                            again += 1;
                        }
                    }
                    // The GPU has no time for one of three.
                    quiet(|| {
                        drawer.copy(|| {
                            let is_busy = !is_quick && r.below(3) == 0;
                            copied += usize::from(!is_busy);
                            is_busy
                        });
                    });
                    if !is_first {
                        break;
                    }
                }
                let seen = check_that_nothing_is_open(world, &mut r, &view, &frame, &whole(world, &view, on(0..5)), &what);
                places = [0, 1, 2].map(|i| places[i] + seen[i]);
                let counts = drawer.blocks.counts();
                waited += if is_quick { counts.on_their_way } else { 0 };
                without_room += u32::from(counts.without_room > 0);
            }
            // The rest comes, so that the next flight begins with nothing on its way.
            while !drawer.out.is_empty() {
                read += 1;
                drawer.read(0, false);
            }
        }
        left += drawer.blocks.counts().on_their_way as usize;
    }
    // The others came when their slot had another block, or none.
    let late = read - copied - left;
    println!("{read} blocks were read, {again} of them again and {late} for nothing. {waited} had to wait, {lost} were lost");
    println!("{places:?} places, and {without_room} pictures without room for all of it");
    assert!(again > 60 && late > 5 && waited > 20 && lost > 60 && without_room > 200, "{again} {late} {waited} {lost} {without_room}");
    assert!(places.iter().all(|n| *n > 1000), "{places:?}");
}

/// Whoever waits for all that has been ordered, picture by picture, sees the same every time: in whatever order the blocks
/// come, where some of them never do, and where there is no room for all that is in view. (So the same script gives the
/// same pictures, however long a disk takes.)
#[test]
fn e2e_who_waits_sees_the_same_every_time() {
    let mut r = Random(12);
    let (mut without_room, mut refused) = (0, 0);
    for (n, (world, more)) in [(earth(), 4), (full(), 20), (earth(), 20)].into_iter().enumerate() {
        let coarsest = always(world);
        let mut place = r.place();
        let flight: Vec<View> = (0..6)
            .map(|_| {
                place = (place + r.direction() * 0.2).normalize();
                r.view(place)
            })
            .collect();
        let [one, other] = [r.next(), r.next()].map(|seed| {
            let mut r = Random(seed);
            let mut drawer = Drawer::new(world, coarsest + more, 4);
            let pictures = flight.iter().map(|view| {
                loop {
                    drawer.copy(|| false);
                    let frame = drawer.picture(view, on(0..5));
                    drawer.ask(on(0..5));
                    let counts = drawer.blocks.counts();
                    if counts.on_their_way == 0 {
                        without_room += u32::from(counts.without_room > 0);
                        refused += u32::from(counts.refused > 0);
                        let tiles =
                            |kind| drawn(&frame, kind).iter().map(|tile| (tile.push, drawer.words(tile).to_vec())).collect::<Vec<_>>();
                        return [0, 1, 2, 3, 4].map(tiles);
                    }
                    while !drawer.out.is_empty() {
                        let i = r.below(drawer.out.len());
                        drawer.read(i, drawer.out[i].0 % 9 == 4);
                    }
                }
            });
            pictures.collect::<Vec<_>>()
        });
        for (i, (one, other)) in one.iter().zip(&other).enumerate() {
            assert!(one == other, "flight {n}, picture {i}: {:?}", flight[i]);
        }
    }
    println!("{without_room} pictures without room for all of it, {refused} with something that cannot be read");
    assert!(without_room > 6 && refused > 20, "{without_room} {refused}");
}

/// How many blocks of a world always have to be there.
fn always(world: &World) -> u32 {
    (0..world.blocks.len()).filter(|block| is_coarsest(world, *block)).count() as u32
}

/// There is room for one block more than have to be there, or for a few, and a view wants two, or many. Whoever stands still
/// comes to rest, wherever that is, and no block is read twice for that.
#[test]
fn e2e_in_however_little_room_whoever_stands_still_comes_to_rest() {
    let mut r = Random(16);
    let (mut short, mut most) = (0, 0);
    for (n, world) in [earth(), full(), earth(), covered(), earth(), lined()].into_iter().enumerate() {
        for round in 0..50 {
            let (place, more) = (r.place(), 1 + r.below(8) as u32);
            let mut drawer = Drawer::new(world, always(world) + more, 4);
            let (view, mut came, mut pictures) = (r.view(place), HashMap::new(), 0);
            loop {
                drawer.picture(&view, on(0..5));
                drawer.ask(on(0..5));
                let counts = drawer.blocks.counts();
                if counts.on_their_way == 0 {
                    assert_eq!(counts.waiting, 0);
                    short += u32::from(counts.without_room > 0);
                    break;
                }
                drawer.out.iter().for_each(|(block, _)| *came.entry(*block).or_insert(0) += 1);
                while !drawer.out.is_empty() {
                    drawer.read(0, false);
                }
                drawer.copy(|| false);
                pictures += 1;
                let twice = came.values().filter(|n| **n > 1).count();
                assert!(twice == 0 && pictures < 200, "world {n}, view {round}: {twice} blocks twice, {pictures} pictures of {view:?}");
            }
            most = most.max(pictures);
        }
    }
    println!("{short} views without room for all of it, at rest after {most} pictures at most");
    assert!(short > 100, "{short}");
}

/// Whoever moves by a hand's breadth from picture to picture sees another view each time, and what is in it hardly changes. So
/// next to nothing is read for that in however little room: a block matters as much when it is there as it did while it
/// was missing, also if there is hardly anything in it. Many look along the ground, where what is close by is far larger than
/// the rest of its tile, and tiles with nothing in them are beside others that are full.
#[test]
fn e2e_who_hardly_moves_does_not_read_the_same_over_and_over() {
    let mut r = Random(17);
    let (mut short, mut again) = (0, 0);
    for round in 0..180 {
        let (world, place) = if round % 3 == 0 { (earth(), r.direction()) } else { (patchy(), r.place()) };
        let more = 1 + r.below(8) as u32;
        let mut drawer = Drawer::new(world, always(world) + more, 4);
        let (mut view, step) = (r.view(place), r.direction() * 0.1);
        if round % 2 == 1 {
            let at = Geodetic { height: 10f64.powf(r.range(3.0, 5.0)), ..ecef_to_geodetic(view.camera.pos) };
            view.camera = Camera::from_geodetic(at, r.range(0.0, 6.3), r.range(-0.4, 0.0), 0.0, 0.8);
        }
        let mut read = 0;
        for picture in 0..60 {
            view.camera.pos += step;
            drawer.copy(|| false);
            drawer.picture(&view, on(0..5));
            drawer.ask(on(0..5));
            read += if picture < 30 { 0 } else { drawer.out.len() };
            while !drawer.out.is_empty() {
                drawer.read(0, false);
            }
        }
        short += u32::from(drawer.blocks.counts().without_room > 0);
        again += u32::from(read > 0);
        if read > 0 {
            println!("round {round}: {read} blocks in 30 pictures, room for {more}: {view:?}");
        }
    }
    println!("{short} views without room for all of it, {again} in which something is still read");
    assert!(short > 100 && again == 0, "{short} {again}");
}

// ---------------------------------------------------------------------------- what is refused --

/// Areas and lines with the same in every tile of so many levels.
fn small(levels: u8, chain: &[Corner], is_finer: bool) -> (Mosaic, Strokes) {
    let pieces = if is_finer { 6 * (4usize.pow(levels.into()) - 1) / 3 } else { 6 };
    let corners = pieces * chain.len();
    let mut areas = mosaic::Builder::new(levels, mosaic::Size { pieces, chains: pieces, corners }).unwrap();
    let mut lines = strokes::Builder::new(levels, strokes::Size { pieces, strokes: pieces, corners }).unwrap();
    while let Some(tile) = areas.tile() {
        areas.chain_of(chain).unwrap();
        areas.end_piece(Cover::Part { corner: false }, is_finer && tile.level + 1 < levels).unwrap();
        lines.stroke_of(chain, 0).unwrap();
        lines.end_piece(is_finer && tile.level + 1 < levels).unwrap();
    }
    (areas.finish().unwrap(), lines.finish().unwrap())
}

const SQUARE: [Corner; 5] = [[100, 100], [3000, 100], [3000, 3000], [100, 3000], [100, 100]];

fn file(layers: &[(&str, Content)]) -> Vec<u8> {
    atlas_assembler::write_world(layers, 1000).unwrap()
}

/// What cannot be drawn is refused at the beginning, by name, and so is what would take more memory than it may.
/// What is allowed is taken, and no more.
#[test]
fn e2e_what_cannot_be_drawn_is_refused_by_name() {
    let why = |layers: &[(&str, Content)], limits: Limits| {
        let file = file(layers);
        Blocks::new(&atlas_gate::world(&file).unwrap().layers, &limits).err().map(|unfit| (unfit.part, unfit.why))
    };
    let ((areas, lines), (flat, _), (deep, deep_lines)) = (small(3, &SQUARE, true), small(1, &SQUARE, true), small(4, &SQUARE, true));
    let (land, few) = (("land", Content::Areas(&areas)), limits(8, 2));
    assert_eq!(why(&[land], few), None);
    assert_eq!(why(&[land, ("rivers", Content::Lines(&lines))], few), None);
    // Nobody has to know what else there is.
    assert_eq!(why(&[land, ("roads", Content::Areas(&deep))], few), None);
    let swapped = "areas in place of lines, or lines in place of areas";
    let levels = "layers that do not have the same levels";
    for (layers, part, expected) in [
        (vec![("ice", Content::Areas(&areas))], Features::LAND, "a file without land"),
        (vec![("land", Content::Lines(&lines))], Features::LAND, swapped),
        (vec![land, ("rivers", Content::Areas(&areas))], Features::RIVERS, swapped),
        (vec![land, ("ice", Content::Lines(&lines))], Features::ICE, swapped),
        (vec![("land", Content::Areas(&flat))], Features::LAND, "land of one level only"),
        (vec![land, ("lakes", Content::Areas(&deep))], Features::LAKES, levels),
        (vec![land, ("borders", Content::Lines(&deep_lines))], Features::BORDERS, levels),
    ] {
        assert_eq!(why(&layers, few), Some((part, expected)));
    }

    let layers = &atlas_gate::world(&earth().file[..4096]).unwrap().layers;
    // Nor does anybody have to know what a later version of a layer is.
    let mut later = layers.clone();
    let of = |name: &str| layers.iter().position(|layer| layer.name() == name).unwrap();
    later[of("ice")].version += 1;
    assert!(Blocks::new(&later, &few).is_ok_and(|(_, corners)| !corners.has_ice()));
    later[of("land")].version += 1;
    assert_eq!(Blocks::new(&later, &few).err().map(|unfit| unfit.why), Some("a file without land"));

    let new = |limits: Limits| {
        let held = HeldScope::begin();
        let made = Blocks::new(layers, &limits);
        // (The corners that are always there belong to the engine.)
        let corners = made.as_ref().map_or(0, |(_, corners)| 4 * corners.words().len() as i64);
        (held.bytes() - corners, made.err().map(|unfit| unfit.why))
    };
    let words = layers.iter().map(|layer| layer.largest.words).max().unwrap().div_ceil(1024) * 1024;
    for (blocks, orders) in [(1, 1), (64, 4), (160, 7)] {
        let limits = Limits { memory: 0, words: blocks * words, ..limits(blocks, orders) };
        let size = Blocks::memory(layers, &limits);
        assert_eq!(new(Limits { memory: size as usize - 1, ..limits }), (0, Some("more memory than it may take")));
        let (held, refused) = new(Limits { memory: size as usize, ..limits });
        assert_eq!(refused, None);
        assert!((size as f64 * 0.98..=size as f64).contains(&(held as f64)), "{held} bytes, and not {size}");
    }
    // A vertex has a number of 32 bits, and there are three for every word.
    let most = u32::MAX / 3 / Corners::SLOT_WORDS as u32;
    assert_eq!(new(Limits { memory: 1 << 20, ..limits(most, 1) }).1, Some("more than can be counted"));
    assert_eq!(new(Limits { memory: 1 << 20, ..limits(u32::MAX, 1) }).1, Some("more than can be counted"));
    assert_eq!(new(Limits { memory: 1 << 20, ..limits(most - 1, 1) }).1, Some("more memory than it may take"));
}

/// Behind the corners that are always there a line begins, as behind all of a land. In motion, where no line is in sight
/// yet, the engine draws the last two of them, and so that is no edge. (`line.vert`: a corner with 63 in place of a rank.)
/// Without lines in the file there is no such corner.
#[test]
fn e2e_what_is_always_there_ends_where_a_line_begins() {
    let (areas, lines) = small(3, &SQUARE, true);
    let words = |layers: &[(&str, Content)]| new(&file(layers), &limits(8, 2)).1.words().to_vec();
    let land = ("land", Content::Areas(&areas));
    let bare = words(&[land, ("ice", Content::Areas(&areas))]);
    for name in ["rivers", "borders"] {
        let all = words(&[land, (name, Content::Lines(&lines))]);
        assert_eq!(all.split_last(), Some((&(63 << 26), &bare[..])), "{name}");
    }
}

/// Blocks with something in them that cannot be drawn, though the file is right: they are refused, once, and the rest
/// is drawn.
#[test]
fn e2e_a_block_that_cannot_be_drawn_is_left_out() {
    let (good, good_lines) = small(3, &SQUARE, true);
    // An outline that goes up and down so often that it takes more than a slot.
    let mut comb: Vec<Corner> = vec![[1, 1], [4095, 1]];
    let (areas, lines) = small(3, &SQUARE, false);
    comb.extend((1..=4094).rev().map(|x| [x, if x % 2 == 0 { 4000 } else { 2 }]).filter(|corner| corner[0] > 1));
    comb.push([1, 1]);
    let (large, large_lines) = small(2, &comb, true);
    let (two, two_lines) = small(2, &SQUARE, true);
    let near = "that nobody can see any closer";
    let much = "too many corners";
    for (layers, kind, why) in [
        ([("land", Content::Areas(&areas)), ("rivers", Content::Lines(&good_lines))], 0, near),
        ([("land", Content::Areas(&good)), ("rivers", Content::Lines(&lines))], 3, near),
        ([("land", Content::Areas(&large)), ("rivers", Content::Lines(&two_lines))], 0, much),
        ([("land", Content::Areas(&two)), ("rivers", Content::Lines(&large_lines))], 3, much),
    ] {
        let file = file(&layers);
        let (mut blocks, _) = new(&file, &limits(200, 2));
        let mut tools = blocks.tools(usize::MAX).unwrap();
        let (view, features) = (over(DVec3::X, 2e6), on(0..5));
        let mut refused = 0;
        for _ in 0..200 {
            blocks.emit(&mut Frame::new(), &view, features);
            while let Some(mut job) = blocks.to_read() {
                let range = job.range();
                job.bytes().copy_from_slice(&file[range.start as usize..range.end as usize]);
                if let Err(Refused { why: Why::Malformed(said), .. }) = job.make(&mut tools) {
                    assert!(said.contains(why), "{said}");
                    refused += 1;
                }
                blocks.arrived(job);
            }
            blocks.put(|_, _| Ok::<_, ()>(true)).unwrap();
        }
        let mut frame = Frame::new();
        assert!(blocks.emit(&mut frame, &view, features));
        let shown = counts(&frame).map(|n| n > 0);
        assert_eq!(shown, [kind != 0, false, false, kind != 3, false], "{why}");
        let counts = blocks.counts();
        assert_eq!((counts.on_their_way, counts.waiting, counts.refused), (0, 0, refused), "{why}");
        assert!(refused > 0 && blocks.to_read().is_none());
        // Somebody says that it is worth another try.
        blocks.try_again();
        blocks.emit(&mut Frame::new(), &view, features);
        assert!(blocks.to_read().is_some());
    }
}

/// Jobs belong to the blocks that they are from. Others may come, when the land has been changed for another one
/// while they were out: nothing happens.
#[test]
fn e2e_a_job_of_another_land_changes_nothing() {
    let world = earth();
    let (view, features) = (over(DVec3::X, 2e6), on(0..5));
    // (The other one has fewer orders, and no place for all of these.)
    let [mut one, mut other] = [4, 2].map(|orders| Drawer::new(world, 20, orders));
    one.picture(&view, features);
    other.picture(&view, features);
    one.ask(features);
    other.ask(features);
    let before = (one.blocks.counts(), other.blocks.counts());
    assert_eq!((before.0.on_their_way, before.1.on_their_way), (4, 2));
    while !one.out.is_empty() {
        let (_, mut job) = one.out.remove(0);
        let range = job.range();
        job.bytes().copy_from_slice(&world.file[range.start as usize..range.end as usize]);
        job.make(&mut one.tools).unwrap();
        other.blocks.arrived(job);
    }
    other.blocks.put(|_, _| -> Result<bool, ()> { panic!("it is not from here") }).unwrap();
    assert_eq!((one.blocks.counts(), other.blocks.counts()), before);
    assert!(other.blocks.to_read().is_none());
}

/// Who sees no land wants none, and what has been on its way for the picture before is not asked for again.
#[test]
fn e2e_what_is_off_or_out_of_sight_is_not_read() {
    let world = earth();
    let mut drawer = Drawer::new(world, 20, 4);
    let view = over(DVec3::X, 2e6);
    let nowhere = View { camera: Camera { pos: DVec3::X * 1000.0, ..view.camera }, ..view };
    for (view, features) in [(&view, Features::NONE), (&nowhere, on(0..5))] {
        let frame = drawer.picture(view, features);
        assert!(!frame.has_ground());
        assert!(drawer.blocks.to_read().is_none(), "{features:?}");
        assert_eq!(drawer.blocks.counts().waiting, 0);
    }
    drawer.picture(&view, on(0..5));
    assert!(drawer.blocks.to_read().is_some());
    drawer.picture(&view, Features::NONE);
    assert!(drawer.blocks.to_read().is_none());
}
