//! Heights of the ground in tiles, out of a picture of the Earth.

use crate::ground::{Extents, FINE, Ground, Picture, Window};
use crate::pack::{Counts, Number, Packed, file};
use atlas_geo::cube::{FACES, Tile};
use atlas_geo::heights::{Bounds, CELLS, Grid, METRE, Room, SIDE, Steps, finer};

/// The largest step, in 64ths of a metre: 256 m.
pub const LARGEST: u32 = 256 * METRE as u32;
/// From a 64th of a metre to the unit of what the picture was made to.
pub const FINER: i32 = FINE / METRE;

/// What became of a level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    /// In metres. No height is off its average by more than half of it.
    pub step: f64,
    pub tiles: usize,
    pub bytes: usize,
    /// How far the ground is above or below its tiles at most, in metres: the finest heights that the
    /// picture is good for, off a surface through those of the level.
    pub off: f64,
    /// The lowest and the highest height on the grids of its tiles, in metres.
    pub lowest: f64,
    pub highest: f64,
}

/// Makes the file that the engine reads, with so many levels, and says what became of each. A step
/// of the last one is so many metres, and on every level before it twice as many, up to 256.
pub fn heights(picture: Picture<'_>, levels: u8, metres: f64) -> Result<(Vec<u8>, Vec<Level>), String> {
    let steps = steps_of(metres, levels)?;
    let mut ground = Ground::new(picture)?;
    let finest = ground.finest();
    if levels == 0 || levels > finest + 1 {
        return Err(format!("{levels} levels, and the cells of the picture are for 1 to {}", finest + 1));
    }

    // Once to count the numbers and once to pack them. All of them would take more memory than
    // anything else here.
    let mut counts = Counts::new();
    walk(&mut ground, &steps, |_, _, numbers, _| {
        counts.count(numbers);
        Ok(())
    })?;
    let chances = counts.chances();
    let count = |level: u8| usize::from(FACES) << (2 * level);
    let mut packed: Vec<Vec<Vec<u8>>> = (0..levels).map(|level| vec![Vec::new(); count(level)]).collect();
    let mut off: Vec<Vec<u16>> = (0..levels).map(|level| vec![0; count(level)]).collect();
    let mut extents: Vec<Extents> = (0..levels).map(Extents::new).collect();
    walk(&mut ground, &steps, |ground, tile, numbers, grids| {
        let level = usize::from(tile.level);
        packed[level][tile.number() as usize] = chances.packed(numbers);
        extents[level].widen(tile, grids[level].extent().map(|height| height * FINER));
        if tile.level + 1 < levels {
            return Ok(());
        }
        // Under a tile of the last level is ground of all that it is in as well.
        ground.finest_in(tile, |window| {
            for (level, grid) in grids.iter().enumerate() {
                let up = tile.level - level as u8;
                let tile = Tile { level: level as u8, x: tile.x >> up, y: tile.y >> up, ..tile };
                let own = &mut off[level][tile.number() as usize];
                *own = farthest(window, finest, tile, grid).max(*own);
            }
        })
    })?;

    let mut made = Vec::new();
    for (((step, packed), extents), off) in steps.iter().zip(&packed).zip(&extents).zip(&off) {
        let [lowest, highest] = extents.whole().map(|height| f64::from(height) / f64::from(FINE));
        let (bytes, off) = (packed.iter().map(Vec::len).sum(), off.iter().max().copied().unwrap_or_default());
        made.push(Level {
            step: f64::from(*step) / f64::from(METRE),
            tiles: packed.len(),
            bytes,
            off: 0.5 * f64::from(off),
            lowest,
            highest,
        });
    }

    // From the finest level of the picture down to the first: what is in a tile is in the coarser one.
    let mut all = ground.extents()?;
    // Its memory is needed for the file.
    drop(ground);
    let mut bounds: Vec<Vec<Bounds>> = Vec::new();
    for level in (0..=finest).rev() {
        if level < finest {
            all = all.coarser();
        }
        if let Some(own) = extents.get(usize::from(level)) {
            all.widen_all(own);
            bounds.push(all.bounds());
        }
    }
    let tiles = packed.into_iter().flatten().zip(bounds.into_iter().rev().flatten()).zip(off.into_iter().flatten());
    let tiles: Vec<Packed> = tiles.map(|((bytes, bounds), off)| Packed { bytes, bounds, off }).collect();
    Ok((file(None, &steps, &chances, &tiles), made))
}

/// The steps of so many levels, in 64ths of a metre: the last one is so many metres, and the one before it always twice as long, up to
/// [`LARGEST`].
pub fn steps_of(metres: f64, levels: u8) -> Result<Vec<u16>, String> {
    let step = (metres * f64::from(METRE)).round();
    if !(1.0..=f64::from(LARGEST)).contains(&step) {
        return Err(format!("steps of {metres} m"));
    }
    // (More than 14 times as long as a 64th of a metre is the largest one already.)
    Ok((0..levels).rev().map(|coarser| ((step as u32) << coarser.min(14)).min(LARGEST) as u16).collect())
}

/// How far heights of the finest level are above or below a tile that they are in, at most, in halves
/// of a metre.
///
/// Its surface goes through its own heights at the corners of a cell. Four of them are on one plane by
/// accident only, so there are two of these surfaces: the cell is cut into two triangles from one of
/// its corners to the opposite one, or between the other two. What [`Grid::height`] says is between
/// both. Here the one counts that is farther off.
pub fn farthest(ground: &Window, finest: u8, tile: Tile, grid: &Grid) -> u16 {
    // Places of the finest level along a side of a cell. All is counted in as many parts of a height.
    let finer = finest - tile.level;
    let side = 1i64 << finer;
    // The cell in which a column or a row is, and how far. The last one of a tile is at the end of one.
    let cell = |at: usize, tile: u32| {
        let at = at - tile as usize * (CELLS << finer);
        let cell = (at >> finer).min(CELLS - 1);
        (cell, (at - (cell << finer)) as i64)
    };
    let mut most = 0;
    for row in ground.rows.clone() {
        let (j, y) = cell(row, tile.y);
        let [below, above] = [&grid.rows()[j], &grid.rows()[j + 1]];
        for (column, height) in ground.columns.clone().zip(ground.row(row)) {
            let (i, x) = cell(column, tile.x);
            let [a, b, c, d] = [below[i], below[i + 1], above[i], above[i + 1]].map(|height| i64::from(height * FINER));
            // Off the plane through three corners, and what the fourth one is off it.
            let over = (i64::from(*height) - a) * side - (b - a) * x - (c - a) * y;
            let bent = a + d - b - c;
            most =
                [over - bent * x.min(y), over - bent * (x + y - side).max(0)].iter().fold(most, |most, off| most.max(off.unsigned_abs()));
        }
    }
    (2 * most).div_ceil(FINE as u64 * side as u64) as u16
}

/// Goes over all tiles of all levels, each after the one that it is a quarter of. Gives away the
/// numbers that tell it, and the heights that come out of them: those of the whole face first, then of
/// all other tiles that it is in, its own last.
fn walk<'a>(
    ground: &mut Ground<'a>,
    steps: &[u16],
    mut each: impl FnMut(&mut Ground<'a>, Tile, &[Number], &[Grid]) -> Result<(), String>,
) -> Result<(), String> {
    let mut teller = Teller::default();
    let mut grids = vec![Grid::flat(); steps.len()];
    let mut waiting: Vec<(Tile, u32)> = (0..FACES).rev().map(|face| (Tile::whole(face), 0)).collect();
    while let Some((tile, quarter)) = waiting.pop() {
        let level = usize::from(tile.level);
        let heights = ground.tile(tile)?;
        let (coarser, own) = grids.split_at_mut(level);
        let numbers = teller.tell(tile, &heights, coarser.last().map(|coarser| (coarser, quarter)), steps[level], &mut own[0])?;
        each(ground, tile, numbers, &grids[..=level])?;
        if level + 1 < steps.len() {
            waiting.extend([3, 2, 1, 0].map(|i| (tile.quarter(i), i)));
        }
    }
    Ok(())
}

/// Tells one tile after the other.
#[derive(Default)]
pub struct Teller {
    keeps_shores: bool,
    room: Room,
    numbers: Vec<Number>,
}

impl Teller {
    /// One with which land stays land, and what is not higher than 0 stays so. Where the nearest step says otherwise the next one is taken,
    /// and that is off by less than a whole step.
    pub fn that_keeps_shores() -> Self {
        Self { keeps_shores: true, ..Self::default() }
    }

    /// The numbers that tell the heights of a tile, for whoever has the one that it is a quarter of, and what he gets to know then.
    /// `quarter` is [`Tile::within`]'s.
    pub fn tell(
        &mut self,
        tile: Tile,
        heights: &[i32],
        above: Option<(&Grid, u32)>,
        step: u16,
        own: &mut Grid,
    ) -> Result<&[Number], String> {
        self.numbers.clear();
        let (step, keeps_shores) = (i32::from(step), self.keeps_shores);
        let mut told = Told { heights, step: step * FINER, keeps_shores, numbers: &mut self.numbers };
        finer(above.map(|above| above.0), above.map_or(0, |above| above.1), step, &mut told, &mut self.room, own);
        // This is what is promised. (It fails where a number is too large to be told.)
        let is_right = |(own, height): (&i32, &i32)| {
            let (off, step) = ((own * FINER - height).abs(), step * FINER);
            let on_a_shore = 2 * height.abs() <= step && off < step;
            if keeps_shores { (2 * off <= step || on_a_shore) && (*own > 0) == (*height > 0) } else { 2 * off <= step }
        };
        if !own.rows().iter().flatten().zip(heights).all(is_right) {
            return Err(format!("{tile:?} has a height that is too many steps away from the others"));
        }
        Ok(&self.numbers)
    }
}

/// Says how many steps the heights of a tile are off, and keeps the numbers.
struct Told<'a> {
    heights: &'a [i32],
    /// In the unit of the heights.
    step: i32,
    keeps_shores: bool,
    numbers: &'a mut Vec<Number>,
}

impl Steps for Told<'_> {
    fn row(&mut self, [column, row]: [usize; 2], expected: &[i32], doubts: &[u8], steps: &mut [i32]) {
        let heights = self.heights[row * SIDE + column..].iter().step_by(2);
        for (i, (((height, expected), doubt), steps)) in heights.zip(expected).zip(doubts).zip(steps).enumerate() {
            // The nearest whole number of them.
            let mut nearest = (2 * (height - expected * FINER) + self.step).div_euclid(2 * self.step);
            if self.keeps_shores {
                let told = expected * FINER + nearest * self.step;
                nearest += i32::from(*height > 0 && told <= 0) - i32::from(*height <= 0 && told > 0);
            }
            // 32767 is the largest that there is a kind for.
            *steps = nearest.clamp(-32767, 32767);
            self.numbers.push(Number { steps: *steps as i16, doubt: *doubt, state: (i % 4) as u8 });
        }
    }
}
