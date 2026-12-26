//! Photos of the ground in tiles, out of pictures whose cells are so many metres wide on a plane. `atlas_gate::Photos` reads what is
//! made here.
//!
//! 1. The pictures are put together as light ([`PhotoSources`]). Those with cells of one size on one plane are one layer, and have copies in which
//!    a cell is as wide as two, four, eight and so on.
//! 2. A cell of a tile gets the light at its middle, out of the copy whose cells are about as wide as its own: between the middles of four cells
//!    it changes evenly. Where two layers have some the finer one counts.
//! 3. There is a photo at a corner of the tile's blocks if all cells of the four blocks around it have some light.
//! 4. Every tile is told after the coarser one, as whoever reads it will have it, and not as it was meant ([`Teller`]). With what the chances begin
//!    is learned from some of the tiles.
//!
//! What is in a cell depends on the pictures and on where on its face the cell is, and on nothing else. So what neighbours have in common
//! is the same in both, and is told alike.

use crate::code::Code;
use crate::cover::{around, each};
use crate::file::crc32;
use crate::{from_plane, to_plane};
use atlas_gate::tiff::Plane;
use atlas_geo::cube::{FACES, Tile, from_face};
use atlas_geo::photo::{
    Answers, BLOCK, BLOCKS, CELLS, CORNERS, Cells, Chances, HEM, MAX_LEVELS, MAX_STEP, PLACES, Room, SIDE, WAVES, WHOLE, Waves, finer,
};
use atlas_geo::{Place, WGS84_A, WGS84_B, ecef_to_geodetic, geodetic_to_ecef};
use atlas_math::DVec3;
use std::collections::{HashMap, HashSet};
use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

/// Light of a cell: red, green and blue, 65,534 for all of it.
type Light = [u16; 3];
/// A cell without any picture.
pub const NOTHING: Light = [u16::MAX; 3];

/// Cells along a side of a piece of a copy.
const PIECE: i64 = 256;
/// What is further away from the middle of a layer than its own corners by this much is not looked for on its plane, as an angle. (Far away
/// from what they are made for some projections come back to where they began.)
const BESIDE: f64 = 0.1;
/// Waves are rounded down until they are so close to the next step. Fewer are left then, and what they are off by hardly grows.
const ROUND: f64 = 0.35;
/// The chances are learned from about so many tiles.
const LEARNED: usize = 400;

/// Pictures with cells of one size on one plane.
struct Layer {
    plane: Plane,
    cell: f64,
    /// The level whose cells are about as wide.
    finest: u8,
    /// The pieces of each copy, the finest first. Cells are counted to the east and to the south.
    copies: Vec<HashMap<[i64; 2], Vec<Light>>>,
    /// To the west, the east, the north and the south, in cells.
    ends: [i64; 4],
}

/// The light that comes back from the ground, out of any number of pictures.
#[derive(Default)]
pub struct PhotoSources {
    layers: Vec<Layer>,
}

impl PhotoSources {
    /// A part of a picture: rows of so many cells from the north-west on, whose upper left corner is there on the plane, in metres. The corner has to be
    /// that of a whole cell. A cell that is there already stays.
    pub fn add(&mut self, plane: Plane, cell: f64, corner: [f64; 2], columns: usize, cells: &[Light]) -> Result<(), String> {
        let first = [corner[0] / cell, -corner[1] / cell].map(f64::round);
        if (first[0] * cell - corner[0]).abs() + (first[1] * cell + corner[1]).abs() > 1e-3 * cell || columns == 0 {
            return Err(format!("a picture at {corner:?} whose cells of {cell} m do not begin with a whole one"));
        }
        let [left, top] = first.map(|at| at as i64);
        let at = self.layers.iter().position(|layer| layer.plane == plane && layer.cell == cell).unwrap_or(self.layers.len());
        if at == self.layers.len() {
            let finest = finest(cell).ok_or_else(|| format!("no level has cells of {cell} m"))?;
            self.layers.push(Layer { plane, cell, finest, copies: vec![HashMap::new()], ends: [left, left, top, top] });
        }
        let layer = &mut self.layers[at];
        let rows = cells.len() / columns;
        let ends = [left, left + columns as i64, top, top + rows as i64];
        layer.ends = std::array::from_fn(|i| if i % 2 == 0 { layer.ends[i].min(ends[i]) } else { layer.ends[i].max(ends[i]) });
        let pieces = &mut layer.copies[0];
        for (row, line) in cells.chunks_exact(columns).enumerate() {
            for (column, light) in line.iter().enumerate() {
                let (piece, at) = piece([left + column as i64, top + row as i64]);
                let own = &mut pieces.entry(piece).or_insert_with(|| vec![NOTHING; (PIECE * PIECE) as usize])[at];
                if *own == NOTHING {
                    *own = *light;
                }
            }
        }
        Ok(())
    }

    /// Makes the copies. A cell of one is the middle of four, if all of them are there.
    fn finish(&mut self) {
        for layer in &mut self.layers {
            layer.copies.truncate(1);
            for _ in 0..layer.finest {
                let last = &layer.copies[layer.copies.len() - 1];
                let mut next: HashMap<[i64; 2], Vec<Light>> = HashMap::new();
                for ([left, top], cells) in last {
                    let (own, _) = piece([left * PIECE / 2, top * PIECE / 2]);
                    let first = [left & 1, top & 1].map(|half| half * PIECE / 2);
                    let into = next.entry(own).or_insert_with(|| vec![NOTHING; (PIECE * PIECE) as usize]);
                    for (y, x) in (0..PIECE / 2).flat_map(|y| (0..PIECE / 2).map(move |x| (y, x))) {
                        let four = [[0, 0], [1, 0], [0, 1], [1, 1]].map(|[i, j]| cells[((2 * y + j) * PIECE + 2 * x + i) as usize]);
                        if !four.contains(&NOTHING) {
                            let middle = |c: usize| ((four.iter().map(|light| u32::from(light[c])).sum::<u32>() + 2) / 4) as u16;
                            into[((first[1] + y) * PIECE + first[0] + x) as usize] = [middle(0), middle(1), middle(2)];
                        }
                    }
                }
                next.retain(|_, cells| cells.iter().any(|light| *light != NOTHING));
                layer.copies.push(next);
            }
        }
        // Where two have some the finer one counts.
        self.layers.sort_by(|a, b| a.cell.total_cmp(&b.cell));
    }
}

/// In which piece a cell is, and where in it.
fn piece(cell: [i64; 2]) -> ([i64; 2], usize) {
    let [x, y] = cell.map(|at| at.rem_euclid(PIECE));
    (cell.map(|at| at.div_euclid(PIECE)), (y * PIECE + x) as usize)
}

/// The level whose cells are about as wide as these. All cells of a side together are two of the Earth's radii if each is as wide as in the
/// middle of a face, where they are widest, and 1.45 as they are on average. A quarter of the way around the Earth by 1.35, which is taken
/// here, is 1.16. So on average those of the finest level are 0.9 to 1.8 times as wide as the picture's: 2.2 m for 2 m, and 14 cm for 10 cm.
fn finest(cell: f64) -> Option<u8> {
    let level = (WGS84_A * FRAC_PI_2 / CELLS as f64 / cell / 1.35).log2().round();
    (0.0..f64::from(MAX_LEVELS)).contains(&level).then_some(level as u8)
}

/// How bright a cell is as sRGB has it, from 0 to 255, for each light.
fn srgb() -> Vec<f32> {
    let of = |light: u32| {
        let light = f64::from(light.min(65_534)) / 65_534.0;
        (255.0 * if light <= 0.003_130_8 { 12.92 * light } else { 1.055 * light.powf(1.0 / 2.4) - 0.055 }) as f32
    };
    (0..=u32::from(u16::MAX)).map(of).collect()
}

/// Looks up light, and remembers in which piece the last one was.
struct Look<'a> {
    layer: &'a Layer,
    copy: usize,
    last: Option<([i64; 2], Option<&'a Vec<Light>>)>,
}

impl Look<'_> {
    fn at(&mut self, cell: [i64; 2]) -> Option<Light> {
        let (own, at) = piece(cell);
        let cells = match self.last {
            Some((last, cells)) if last == own => cells,
            _ => self.layer.copies[self.copy].get(&own),
        };
        self.last = Some((own, cells));
        cells.map(|cells| cells[at]).filter(|light| *light != NOTHING)
    }

    /// The light at a place, in cells of the copy.
    fn light(&mut self, place: [f64; 2]) -> Option<[f32; 3]> {
        let from = place.map(|at| (at - 0.5).floor());
        let [x, y] = [place[0] - 0.5 - from[0], place[1] - 0.5 - from[1]].map(|part| part as f32);
        let [left, top] = from.map(|at| at as i64);
        let mut sum = [0.0; 3];
        for (cell, share) in [([0, 0], (1.0 - x) * (1.0 - y)), ([1, 0], x * (1.0 - y)), ([0, 1], (1.0 - x) * y), ([1, 1], x * y)] {
            let light = self.at([left + cell[0], top + cell[1]])?;
            sum.iter_mut().zip(light).for_each(|(sum, light)| *sum += share * f32::from(light));
        }
        Some(sum)
    }
}

/// What a tile should look like.
struct Meant {
    planes: [Vec<i16>; 3],
    corners: [[bool; CORNERS]; CORNERS],
}

/// Blocks that are looked at along a side: one more on every side than the tile has.
const LOOKED: usize = BLOCKS + 2;

/// Everything that is the same for all tiles.
struct Maker<'a> {
    layers: &'a [Layer],
    /// The middle of each, seen from the centre of the Earth, and how far what is on it is from there at the most, as a cosine.
    reach: Vec<(DVec3, f64)>,
    srgb: Vec<f32>,
    /// All tiles in which something may be.
    wanted: HashSet<Tile>,
    steps: [u16; 2],
    first: [u8; PLACES],
}

/// Where that is on a plane, in metres to the east and to the south.
fn on_plane(plane: Plane, s: DVec3) -> [f64; 2] {
    let [east, north] = to_plane(plane, ecef_to_geodetic(s.normalize().mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B))));
    [east, -north]
}

/// The direction in unit space of a place on a plane, in metres to the east and to the south.
fn seen(plane: Plane, [east, south]: [f64; 2]) -> DVec3 {
    atlas_geo::cube::to_unit(geodetic_to_ecef(from_plane(plane, [east, -south], 0.0))).normalize()
}

impl Maker<'_> {
    fn meant(&self, tile: Tile) -> Option<Meant> {
        // Of the whole face so many cells are to the left of the first one that is looked at, and below it.
        let first = [tile.x, tile.y].map(|at| i64::from(at) * CELLS as i64 - (HEM + BLOCK) as i64);
        let along = (CELLS as f64) * f64::from(1u32 << tile.level);
        let mut light: Vec<Option<[f32; 3]>> = vec![None; (LOOKED * BLOCK).pow(2)];
        for (layer, (middle, reach)) in self.layers.iter().zip(&self.reach) {
            let Some(copy) = layer.finest.checked_sub(tile.level).map(usize::from) else { continue };
            if layer.copies[copy].is_empty() {
                continue;
            }
            // Where the corners of the blocks are is worked out, and in between it is on straight lines: some 10 µm off for a block of 20 m.
            let wide = layer.cell * f64::from(1u32 << copy);
            let corners: Vec<Option<[f64; 2]>> = (0..(LOOKED + 1).pow(2))
                .map(|i| {
                    let [x, y] = [i % (LOOKED + 1), i / (LOOKED + 1)];
                    let on = |first: i64, block: usize| 2.0 * (first + (block * BLOCK) as i64) as f64 / along - 1.0;
                    let s = from_face(tile.face, DVec3::new(on(first[0], x), on(first[1], y), 1.0)).normalize();
                    (s.dot(*middle) > *reach).then(|| on_plane(layer.plane, s).map(|metres| metres / wide))
                })
                .collect();
            let mut look = Look { layer, copy, last: None };
            for (x, y) in (0..LOOKED).flat_map(|y| (0..LOOKED).map(move |x| (x, y))) {
                let at = |x: usize, y: usize| corners[y * (LOOKED + 1) + x];
                let (Some(a), Some(b), Some(c), Some(d)) = (at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)) else { continue };
                for (i, j) in (0..BLOCK).flat_map(|j| (0..BLOCK).map(move |i| (i, j))) {
                    let own = &mut light[(y * BLOCK + j) * LOOKED * BLOCK + x * BLOCK + i];
                    if own.is_none() {
                        let [u, v] = [i, j].map(|at| (at as f64 + 0.5) / BLOCK as f64);
                        let on = |k: usize| (a[k] * (1.0 - u) + b[k] * u) * (1.0 - v) + (c[k] * (1.0 - u) + d[k] * u) * v;
                        *own = look.light([on(0), on(1)]);
                    }
                }
            }
        }
        let wide = LOOKED * BLOCK;
        let is_whole = |x: usize, y: usize| {
            light[y * BLOCK * wide..][..BLOCK * wide].chunks_exact(wide).all(|row| row[x * BLOCK..][..BLOCK].iter().all(Option::is_some))
        };
        let whole: Vec<bool> = (0..LOOKED * LOOKED).map(|i| is_whole(i % LOOKED, i / LOOKED)).collect();
        let is = |x: usize, y: usize| whole[y * LOOKED + x];
        let corners: [[bool; CORNERS]; CORNERS] =
            std::array::from_fn(|y| std::array::from_fn(|x| is(x, y) && is(x + 1, y) && is(x, y + 1) && is(x + 1, y + 1)));
        if !corners.as_flattened().contains(&true) {
            return None;
        }
        let mut planes = [0; 3].map(|_| Vec::with_capacity(SIDE * SIDE));
        for row in light.chunks_exact(wide).skip(BLOCK).take(SIDE) {
            for light in &row[BLOCK..][..SIDE] {
                let [r, g, b] = light.unwrap_or_default().map(|light| self.srgb[(light + 0.5) as usize]);
                for (plane, own) in planes.iter_mut().zip([4.0 * (r + 2.0 * g + b), 8.0 * (r - b), 4.0 * (2.0 * g - r - b)]) {
                    plane.push(own.round() as i16);
                }
            }
        }
        Some(Meant { planes, corners })
    }
}

/// Hears the answers that tell a tile.
trait Hears {
    fn is(&mut self, place: usize, yes: bool);
    fn either(&mut self, yes: bool);
}

/// Counts them: no and yes.
struct Counts(Vec<[u64; 2]>);

impl Hears for Counts {
    fn is(&mut self, place: usize, yes: bool) {
        self.0[place][usize::from(yes)] += 1;
    }
    fn either(&mut self, _: bool) {}
}

/// Packs them.
struct Packs {
    chances: Chances,
    code: Code,
}

impl Hears for Packs {
    fn is(&mut self, place: usize, yes: bool) {
        self.code.say(self.chances.of(place), yes);
        self.chances.learn(place, yes);
    }
    fn either(&mut self, yes: bool) {
        self.code.say(WHOLE / 2, yes);
    }
}

/// Tells a tile.
struct Teller<'a, H> {
    meant: &'a Meant,
    steps: [u16; 2],
    hears: &'a mut H,
}

impl<H: Hears> Answers for Teller<'_, H> {
    fn is(&mut self, place: usize, right: bool) -> bool {
        self.hears.is(place, right);
        right
    }

    fn either(&mut self, right: bool) -> bool {
        self.hears.either(right);
        right
    }

    fn corner(&self, column: usize, row: usize) -> bool {
        self.meant.corners[row][column]
    }

    /// Each wave is rounded by itself, and not after what it costs: that would depend on what was told before it, and a block that two tiles have in
    /// common would become another one in each.
    fn waves(&self, plane: usize, column: usize, row: usize, expected: &[i16; BLOCK * BLOCK]) -> Waves {
        let step = f64::from(self.steps[usize::from(plane > 0)]);
        // (The root of 8 times 64 makes one of the waves.)
        let scale = (1.0 / (64.0 * 64.0 * 8.0)) / step;
        let meant = &self.meant.planes[plane][(row * SIDE + column) * BLOCK..];
        let mut across = [0i32; BLOCK * BLOCK];
        for ((meant, expected), across) in meant.chunks(SIDE).zip(expected.chunks_exact(BLOCK)).zip(across.chunks_exact_mut(BLOCK)) {
            for (across, along) in across.iter_mut().zip(&WAVES) {
                *across = (0..BLOCK).map(|cell| along[cell] * (i32::from(meant[cell]) - i32::from(expected[cell]))).sum();
            }
        }
        std::array::from_fn(|i| {
            let along = &WAVES[i / BLOCK];
            let sum: i64 = (0..BLOCK).map(|cell| i64::from(along[cell]) * i64::from(across[cell * BLOCK + i % BLOCK])).sum();
            let high = sum as f64 * scale;
            ((high.abs() + ROUND).floor() * high.signum()) as i32
        })
    }
}

/// A tile that was told.
struct Told {
    tile: Tile,
    /// Its answers, if there is a photo in it.
    answers: Option<Vec<u8>>,
    /// By how much red, green and blue are off in the cells that are shown as a whole, squared, and how many cells that are.
    off: (f64, u64),
}

/// What became of a level.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PhotoLevel {
    /// Tiles that are in the file, and those in which there is a photo.
    pub tiles: usize,
    pub photos: usize,
    /// Of all of them.
    pub bytes: usize,
    /// Cells that are shown as a whole, and by how much their colours are off on average (the root of the mean square), of 255.
    pub cells: u64,
    pub off: f64,
}

impl Maker<'_> {
    /// Tells a tile, or only counts what the answers are. What whoever reads it will have is in `out`.
    fn tell(&self, tile: Tile, above: Option<&Cells>, counts: Option<&mut Counts>, room: &mut Room, out: &mut Cells) -> Told {
        let quarter = tile.within().map_or(0, |(_, quarter)| quarter);
        let Some(meant) = self.meant(tile) else {
            let mut nobody = Teller { meant: &NOBODY, steps: self.steps, hears: &mut Counts(Vec::new()) };
            finer(above, quarter, false, self.steps, &mut nobody, room, out);
            return Told { tile, answers: None, off: (0.0, 0) };
        };
        let answers = if let Some(counts) = counts {
            finer(above, quarter, true, self.steps, &mut Teller { meant: &meant, steps: self.steps, hears: counts }, room, out);
            Vec::new()
        } else {
            let mut packs = Packs { chances: Chances::new(&self.first), code: Code::new() };
            finer(above, quarter, true, self.steps, &mut Teller { meant: &meant, steps: self.steps, hears: &mut packs }, room, out);
            packs.code.end()
        };
        let mut off = (0.0, 0);
        for (column, row) in (HEM..SIDE - HEM).flat_map(|row| (HEM..SIDE - HEM).map(move |column| (column, row))) {
            if out.share(column, row) == 255 {
                let [light, warm, green] = [0, 1, 2].map(|plane| f64::from(meant.planes[plane][row * SIDE + column]) / 16.0);
                let right = [light - green + warm, light + green, light - green - warm];
                off.0 += out.colour(column, row).iter().zip(right).map(|(own, right)| (f64::from(*own) - right).powi(2)).sum::<f64>();
                off.1 += 1;
            }
        }
        Told { tile, answers: Some(answers), off }
    }

    /// A tile and all that is finer in its place.
    fn below(
        &self,
        tile: Tile,
        above: Option<&Cells>,
        mut counts: Option<&mut Counts>,
        rooms: &mut (Room, Vec<Cells>),
        told: &mut Vec<Told>,
    ) {
        let mut own = rooms.1.pop().unwrap_or_default();
        told.push(self.tell(tile, above, counts.as_deref_mut(), &mut rooms.0, &mut own));
        for quarter in (0..4).map(|i| tile.quarter(i)).filter(|quarter| self.wanted.contains(quarter)) {
            self.below(quarter, Some(&own), counts.as_deref_mut(), rooms, told);
        }
        rooms.1.push(own);
    }

    /// All tiles, or those of which one is learned: the coarse ones one after the other, and then what is finer in the place of each, on several
    /// threads.
    fn all(&self, threads: usize, learn: bool) -> Result<(Vec<Told>, Counts), String> {
        let (mut told, mut counts, mut room) = (Vec::new(), Counts(vec![[0; 2]; PLACES]), Room::default());
        let mut last: Vec<(Tile, Option<Arc<Cells>>)> =
            (0..FACES).map(Tile::whole).filter(|tile| self.wanted.contains(tile)).map(|tile| (tile, None)).collect();
        while !last.is_empty() && last.len() < 16 * threads.max(1) {
            let mut next = Vec::new();
            for (tile, above) in last {
                let mut own = Cells::default();
                told.push(self.tell(tile, above.as_deref(), learn.then_some(&mut counts), &mut room, &mut own));
                let own = Arc::new(own);
                next.extend(
                    (0..4)
                        .map(|i| tile.quarter(i))
                        .filter(|quarter| self.wanted.contains(quarter))
                        .map(|quarter| (quarter, Some(own.clone()))),
                );
            }
            last = next;
        }
        if learn {
            // Every so many of them.
            let every = self.wanted.len().div_ceil(LEARNED);
            last = last.into_iter().step_by(every).collect();
        }
        let made = each(
            &last,
            threads,
            || (Room::default(), Vec::new()),
            |rooms, (tile, above)| {
                let (mut told, mut counts) = (Vec::new(), Counts(if learn { vec![[0; 2]; PLACES] } else { Vec::new() }));
                self.below(*tile, above.as_deref(), learn.then_some(&mut counts), rooms, &mut told);
                Ok((told, counts))
            },
        )?;
        for (more, own) in made {
            told.extend(more);
            counts.0.iter_mut().zip(own.0).for_each(|(sum, own)| (0..2).for_each(|i| sum[i] += own[i]));
        }
        Ok((told, counts))
    }
}

/// For a tile of which nobody asks anything.
static NOBODY: Meant = Meant { planes: [Vec::new(), Vec::new(), Vec::new()], corners: [[false; CORNERS]; CORNERS] };

/// What the file says about itself.
#[derive(Clone, Copy, Debug)]
pub struct PhotoAbout<'a> {
    /// What the place is called, when the photos were taken, and whose they are.
    pub name: &'a str,
    pub when: &'a str,
    pub notice: &'a str,
}

/// Makes the file that the engine reads, and says what became of each level. Waves are told in whole `steps`, in 16ths of one of
/// the 255 that a colour has: for the brightness, and for the differences.
pub fn photos(
    mut sources: PhotoSources,
    about: PhotoAbout<'_>,
    steps: [u16; 2],
    threads: usize,
) -> Result<(Vec<u8>, Vec<PhotoLevel>), String> {
    if steps.iter().any(|step| *step == 0 || *step > MAX_STEP) {
        return Err(format!("steps of {steps:?} 16ths, and there can be 1 to {MAX_STEP}"));
    }
    sources.finish();
    let layers = &sources.layers;
    let frame = frame(layers)?;
    let reach = layers.iter().map(reach).collect();
    let mut maker = Maker { layers, reach, srgb: srgb(), wanted: wanted(layers), steps, first: [128; PLACES] };
    let (_, Counts(counts)) = maker.all(threads, true)?;
    for (first, [no, yes]) in maker.first.iter_mut().zip(counts) {
        // (Of one that hardly ever came nothing is known.)
        *first = ((256 * (yes + 1)) / (no + yes + 2)).clamp(1, 254) as u8;
    }
    let (told, _) = maker.all(threads, false)?;
    let levels = usize::from(layers.iter().map(|layer| layer.finest).max().unwrap_or(0)) + 1;
    let mut made = vec![PhotoLevel::default(); levels];
    for told in &told {
        let own = &mut made[usize::from(told.tile.level)];
        own.photos += usize::from(told.answers.is_some());
        own.off += told.off.0;
        own.cells += told.off.1;
    }
    made.iter_mut().for_each(|own| own.off = (own.off / (3 * own.cells.max(1)) as f64).sqrt());
    let answers: HashMap<Tile, Vec<u8>> = told.into_iter().filter_map(|told| Some((told.tile, told.answers?))).collect();
    let there = answers.keys().flat_map(|tile| (0..=tile.level).map(|level| tile.above(level))).collect();
    let head = head(about, frame, levels as u8, steps, &maker.first)?;
    let mut file = File { answers, there, out: head, made };
    // Its place comes behind the head, once it is known what is in the file.
    let start = file.out.len();
    file.out.resize(start + 5 + 7 * usize::from(FACES) + 4, 0);
    let faces: Vec<Tile> = (0..FACES).map(Tile::whole).collect();
    let list = file.piece(&faces)?;
    let File { mut out, made, .. } = file;
    let size = out.len() as u64;
    out[7..12].copy_from_slice(&size.to_le_bytes()[..5]);
    out[start..start + list.len()].copy_from_slice(&list);
    let end = start + list.len();
    let sum = crc32(&out[..end]);
    out[end..end + 4].copy_from_slice(&sum.to_le_bytes());
    Ok((out, made))
}

/// All tiles of the finest level of each layer in which something of it may be, and all that they are in.
fn wanted(layers: &[Layer]) -> HashSet<Tile> {
    // Cells of the layer between two places that are looked at. A tile has more than twice as many each way.
    const APART: i64 = 64;
    let mut all = HashSet::new();
    for layer in layers {
        let mut here = HashSet::new();
        for piece in layer.copies[0].keys() {
            for (x, y) in (0..=PIECE / APART).flat_map(|y| (0..=PIECE / APART).map(move |x| (x, y))) {
                let at = [piece[0] * PIECE + x * APART, piece[1] * PIECE + y * APART].map(|cells| cells as f64 * layer.cell);
                here.insert(Tile::seen(seen(layer.plane, at), layer.finest).0);
            }
        }
        // (A place can be so close to the border of a tile that something is in the next one.)
        let beside: Vec<Tile> = here.iter().flat_map(|tile| around(*tile)).collect();
        for tile in here.into_iter().chain(beside) {
            (0..=tile.level).for_each(|level| _ = all.insert(tile.above(level)));
        }
    }
    all
}

/// The corners of a layer, and places between them, on the plane.
fn outline(layer: &Layer) -> Vec<[f64; 2]> {
    let [west, east, north, south] = layer.ends.map(|cells| cells as f64 * layer.cell);
    let steps = (0..=16).map(|step| f64::from(step) / 16.0);
    steps
        .flat_map(|t| {
            [
                [west + t * (east - west), north],
                [west + t * (east - west), south],
                [west, north + t * (south - north)],
                [east, north + t * (south - north)],
            ]
        })
        .collect()
}

fn reach(layer: &Layer) -> (DVec3, f64) {
    let [west, east, north, south] = layer.ends.map(|cells| cells as f64 * layer.cell);
    let middle = seen(layer.plane, [(west + east) / 2.0, (north + south) / 2.0]);
    let least = outline(layer).iter().map(|at| seen(layer.plane, *at).dot(middle)).fold(1.0, f64::min);
    (middle, (least.clamp(-1.0, 1.0).acos() + BESIDE).min(3.0).cos())
}

/// Between which degrees the pictures are: south-west and north-east.
fn frame(layers: &[Layer]) -> Result<[Place; 2], String> {
    let places: Vec<[f64; 2]> = layers
        .iter()
        .flat_map(|layer| outline(layer).into_iter().map(|[east, south]| from_plane(layer.plane, [east, -south], 0.0)))
        .map(|place| [place.lat, place.lon].map(f64::to_degrees))
        .collect();
    let first = places.first().ok_or("no pictures")?[1];
    // (Seen from the first one, so that it can go over the line where the date changes.)
    let from = |lon: f64| (lon - first + 540.0).rem_euclid(360.0) - 180.0;
    let ends = places.iter().fold([90.0, 180.0, -90.0, -180.0], |ends: [f64; 4], [lat, lon]| {
        [ends[0].min(*lat), ends[1].min(from(*lon)), ends[2].max(*lat), ends[3].max(from(*lon))]
    });
    let steps = |degrees: f64| degrees * f64::from(Place::DEGREE);
    let lon = |degrees: f64| (degrees + first + 540.0).rem_euclid(360.0) - 180.0;
    let low = Place::new(steps(ends[0]).floor() as i32, steps(lon(ends[1])).floor() as i32);
    let high = Place::new(steps(ends[2]).ceil() as i32, steps(lon(ends[3])).ceil() as i32);
    low.zip(high).map(|(low, high)| [low, high]).ok_or_else(|| "pictures that are not on the globe".to_string())
}

/// The beginning of the file, up to what the faces are.
fn head(about: PhotoAbout<'_>, frame: [Place; 2], levels: u8, steps: [u16; 2], first: &[u8; PLACES]) -> Result<Vec<u8>, String> {
    let mut out = b"PHOTOS\x01\0\0\0\0\0".to_vec();
    out.push(levels);
    for place in frame {
        out.extend(place.lat().to_le_bytes());
        out.extend(place.lon().to_le_bytes());
    }
    steps.iter().for_each(|step| out.extend(step.to_le_bytes()));
    let texts = [(about.name, 100), (about.when, 100), (about.notice, 1000)];
    for (text, most) in texts {
        if !atlas_gate::is_seen(text) || text.len() > most {
            return Err(format!(
                "{text:?} is no text for a file of photos: it has nothing that is seen, a sign that nobody sees, or more than {most} bytes"
            ));
        }
        out.extend((text.len() as u16).to_le_bytes());
    }
    texts.iter().for_each(|(text, _)| out.extend(text.as_bytes()));
    out.extend(first);
    Ok(out)
}

struct File {
    /// Of all tiles in which there is a photo.
    answers: HashMap<Tile, Vec<u8>>,
    /// These, and all that they are in.
    there: HashSet<Tile>,
    out: Vec<u8>,
    made: Vec<PhotoLevel>,
}

impl File {
    /// The quarters of a tile, if there is something in one of them.
    fn finer(&self, tile: Tile) -> Option<[Tile; 4]> {
        let quarters = [0, 1, 2, 3].map(|i| tile.quarter(i));
        quarters.iter().any(|quarter| self.there.contains(quarter)).then_some(quarters)
    }

    /// Writes the blocks of these tiles, and before them those of all that is finer in their places. What comes back is what is said of them. As in the file of what
    /// covers the ground two levels stand together: whoever reads a little more before a block has the next one with it.
    fn piece(&mut self, tiles: &[Tile]) -> Result<Vec<u8>, String> {
        let mut lists: HashMap<Tile, Vec<u8>> = HashMap::new();
        let quarters: Vec<(Tile, [Tile; 4])> = tiles.iter().filter_map(|tile| Some((*tile, self.finer(*tile)?))).collect();
        for quarter in quarters.iter().flat_map(|(_, quarters)| quarters) {
            if let Some(finer) = self.finer(*quarter) {
                lists.insert(*quarter, self.piece(&finer)?);
            }
        }
        for (tile, quarters) in &quarters {
            let list = self.together(quarters, &lists)?;
            lists.insert(*tile, list);
        }
        self.together(tiles, &lists)
    }

    /// Writes the blocks of these tiles, one after the other, and gives back what their list says of them.
    fn together(&mut self, tiles: &[Tile], lists: &HashMap<Tile, Vec<u8>>) -> Result<Vec<u8>, String> {
        let (mut list, start) = (Vec::new(), self.out.len() as u64);
        for tile in tiles {
            let (quarters, answers) = (lists.get(tile), self.answers.get(tile));
            let what = u8::from(quarters.is_some()) | u8::from(answers.is_some()) << 1;
            let long = if what == 0 { 0 } else { 1 + quarters.map_or(0, Vec::len) + answers.map_or(0, Vec::len) };
            if long > atlas_gate::Photos::LONGEST as usize {
                return Err(format!("a tile that takes {long} bytes"));
            }
            list.extend_from_slice(&(long as u32).to_le_bytes()[..3]);
            if what == 0 {
                list.extend([0; 4]);
                continue;
            }
            let from = self.out.len();
            self.out.push(what);
            self.out.extend(quarters.into_iter().chain(answers).flatten());
            list.extend(crc32(&self.out[from..]).to_le_bytes());
            let own = &mut self.made[usize::from(tile.level)];
            own.tiles += 1;
            own.bytes += long;
        }
        let first = if self.out.len() as u64 == start { 0 } else { start };
        Ok([&first.to_le_bytes()[..5], &list].concat())
    }
}
