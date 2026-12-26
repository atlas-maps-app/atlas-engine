//! `cover`: makes tiles of what covers the ground out of ESA's WorldCover, and judges them by it. With `--osm` it makes them out of
//! OpenStreetMap ([`osm`]).

mod osm;

use atlas_assembler::{ClassMap, CoverLevel, Sheet, cover};
use atlas_gate::tiff::Classes;
use atlas_gate::{Cover, CoverWay, Covered};
use atlas_geo::cover::{CELLS, CLASSES, Cells, UNKNOWN, WATER};
use atlas_geo::cube::{ABOVE, BELOW, FACES, LEFT, RIGHT, Tile};
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_math::DVec3;
use std::collections::HashMap;
use std::fmt::{Display, Formatter};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// With cells of 20 m on the last level, in the middle of a face.
const LEVELS: u8 = 12;
/// What ESA wants to be said wherever its data is shown.
const NOTICE: &str =
    "© ESA WorldCover project 2021 / Contains modified Copernicus Sentinel data (2021) processed by ESA WorldCover consortium";
/// What the classes are called, by their numbers.
const NAMES: [&str; CLASSES as usize] =
    ["unknown", "trees", "shrubs", "grass", "crops", "built", "bare", "ice", "water", "wetland", "mangroves", "moss"];

/// So much of a picture's file is read to find out where its parts are, and so much memory may be taken for one of them.
const HEAD: u64 = 1 << 20;
const LIMIT: usize = 16 << 20;
/// Places at which the tiles are compared with the map.
const PLACES: usize = 1_000_000;

struct Options<'a> {
    levels: u8,
    /// A file is made, or one that is there is judged.
    make: bool,
    /// What there is where no sheet is.
    beyond: u8,
    file: &'a str,
    pictures: Vec<&'a str>,
}

/// What is asked for, or `None` if that cannot be made out.
fn options<'a>(args: &[&'a str]) -> Option<Options<'a>> {
    let mut options = Options { levels: LEVELS, make: true, beyond: UNKNOWN, file: "", pictures: Vec::new() };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match *arg {
            "--levels" => options.levels = args.next()?.parse().ok()?,
            // ESA has no sheet where there is only sea. Whoever has all the others can say so.
            "--sea" => options.beyond = WATER,
            "--to" | "--of" if options.file.is_empty() => (options.make, options.file) = (*arg == "--to", args.next()?),
            picture if !picture.starts_with("--") => options.pictures.push(picture),
            _ => return None,
        }
    }
    (!options.file.is_empty() && !options.pictures.is_empty()).then_some(options)
}

pub fn command(args: &[&str]) -> Result<(), String> {
    if args.contains(&"--osm") {
        return osm::command(args);
    }
    let options = options(args).ok_or(
        "usage: cargo run --release -p xtask -- cover [--levels N] [--sea] <--to|--of> FILE <ESA_WorldCover_10m_2021_v200_N42E006_Map.tif>...",
    )?;
    let name = |why: String| format!("cover: {why}");
    let sheets = options.pictures.iter().map(|path| Known::new(Path::new(path))).collect::<Result<Vec<_>, _>>().map_err(name)?;
    let map = Map::new(sheets).map_err(name)?;
    println!("cover: {} sheets of {} x {} cells, {} to a degree", map.sheets.len(), map.cells, map.cells, map.per_degree);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());

    if options.make {
        let start = Instant::now();
        let part = |sheet: usize, part: usize| map.sheets[sheet].part(part);
        let Map { per_degree, cells, side, .. } = map;
        let of = ClassMap { per_degree, cells, side, sheets: &map.places, beyond: options.beyond, part: &part, threads };
        let (made, levels) = cover(&of, options.levels, NOTICE).map_err(name)?;
        for (number, level) in levels.iter().enumerate() {
            println!("cover: level {number}: {}", said(level));
        }
        println!("cover: {} bytes, made in {:.1} s on {threads} threads", made.len(), start.elapsed().as_secs_f64());
        proved(&made).map_err(name)?;
        fs::write(options.file, made).map_err(|e| name(format!("{}: {e}", options.file)))?;
        println!("cover: wrote {}", options.file);
    }
    let file = fs::read(options.file).map_err(|e| name(format!("{}: {e}", options.file)))?;
    println!("cover: {}", proved(&file).map_err(name)?);
    let judged = judged(&map, &file).map_err(name)?;
    judged.iter().for_each(|line| println!("cover: {line}"));
    Ok(())
}

/// The share of each class that there is, in %.
fn told(shares: &[f64; CLASSES as usize]) -> String {
    let some = shares.iter().zip(NAMES).filter(|(share, _)| **share > 0.0);
    some.map(|(share, name)| format!("{name} {:.2}", 100.0 * share)).collect::<Vec<_>>().join(", ")
}

fn said(level: &CoverLevel) -> String {
    let known: u64 = level.cells.iter().skip(1).sum();
    let mut shares = level.cells.map(|count| count as f64 / known.max(1) as f64);
    shares[usize::from(UNKNOWN)] = 0.0;
    let blocks = level.tiles - level.plain;
    format!(
        "{} tiles, {} of them of one class, the others in {} bytes, {:.0} each; %: {}",
        level.tiles,
        level.plain,
        level.bytes,
        level.bytes as f64 / blocks.max(1) as f64,
        told(&shares)
    )
}

fn read(file: &mut File, range: Range<u64>) -> Result<Vec<u8>, String> {
    let mut bytes = vec![0; (range.end - range.start) as usize];
    file.seek(SeekFrom::Start(range.start)).and_then(|_| file.read_exact(&mut bytes)).map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// A file of WorldCover. It is open only while something is read from it: the Earth has 2,651, and a program may have no more than 256
/// open at once on some systems.
struct Known {
    path: PathBuf,
    classes: Classes,
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn opened(path: &Path) -> Result<File, String> {
    File::open(path).map_err(|e| format!("{}: {e}", path.display()))
}

impl Known {
    fn new(path: &Path) -> Result<Self, String> {
        let mut file = opened(path)?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        let head = read(&mut file, 0..size.min(HEAD))?;
        let classes = Classes::new(&head, size, LIMIT).map_err(|refused| format!("{}: {refused}", name(path)))?;
        Ok(Self { path: path.into(), classes })
    }

    /// The classes of a part. Inside of a file nothing is known only on the open sea, where WorldCover does not look.
    fn part(&self, part: usize) -> Result<Vec<u8>, String> {
        let range = self.classes.picture().range(part);
        let bytes = read(&mut opened(&self.path)?, range)?;
        let mut room = Vec::new();
        let classes = self.classes.read(part, &bytes, &mut room).map_err(|refused| format!("{}: {refused}", name(&self.path)))?;
        Ok(classes.iter().map(|class| if *class == UNKNOWN { WATER } else { *class }).collect())
    }
}

/// Files of WorldCover that lie side by side.
struct Map {
    sheets: Vec<Known>,
    places: Vec<Sheet>,
    per_degree: u32,
    cells: u32,
    side: u32,
}

impl Map {
    fn new(sheets: Vec<Known>) -> Result<Self, String> {
        let first = sheets[0].classes.picture();
        let (per_degree, cells, side) = (first.per_degree[0], first.columns, first.side);
        let mut places = Vec::with_capacity(sheets.len());
        for sheet in &sheets {
            let picture = sheet.classes.picture();
            let alike = picture.per_degree == [per_degree; 2] && [picture.columns, picture.rows] == [cells; 2] && picture.side == side;
            // How many cells there are west of its first one, and north of it. The centre of that is half a cell further.
            let before = [
                180 * i64::from(per_degree) + i64::from(picture.first[0]).div_euclid(2),
                90 * i64::from(per_degree) - (i64::from(picture.first[1]) + 1).div_euclid(2),
            ];
            let odd = picture.first.iter().all(|half| half % 2 != 0);
            if !alike || !odd || before.iter().any(|before| *before < 0 || before % i64::from(cells) != 0) {
                return Err(format!("{}: a sheet that does not lie beside the others", name(&sheet.path)));
            }
            places.push(Sheet { place: before.map(|before| (before / i64::from(cells)) as u32) });
        }
        Ok(Self { sheets, places, per_degree, cells, side })
    }
}

/// What was found when every tile was read as the engine will.
#[derive(Debug, Default)]
struct Proof {
    blocks: usize,
    borders: usize,
    /// How long a block took, in microseconds.
    mean: f64,
    median: f64,
    most: f64,
}

impl Display for Proof {
    fn fmt(&self, f: &mut Formatter) -> std::fmt::Result {
        write!(
            f,
            "all {} blocks are read, and on {} borders both neighbours have the same; one takes {:.0} µs to unpack on average, half of them \
             {:.0} at most, the slowest {:.0}",
            self.blocks, self.borders, self.mean, self.median, self.most
        )
    }
}

/// What a tile has around it and next to that: on each side its hem and its own cells beside that, and at each corner the cell of the hem
/// and its own. Corner 0 is the lower left one, 1 the one to the right of it, 2 and 3 are above.
#[derive(Clone)]
struct Around {
    sides: [[Vec<u8>; 2]; 4],
    corners: [[u8; 2]; 4],
}

impl Around {
    fn of(cells: &Cells) -> Self {
        let rows = cells.rows();
        let column = |x: usize| -> Vec<u8> { rows[1..=CELLS].iter().map(|row| row[x]).collect() };
        let row = |y: usize| rows[y][1..=CELLS].to_vec();
        let sides = [RIGHT, LEFT, ABOVE, BELOW].map(|side| match side {
            RIGHT => [column(CELLS + 1), column(CELLS)],
            LEFT => [column(0), column(1)],
            ABOVE => [row(CELLS + 1), row(CELLS)],
            _ => [row(0), row(1)],
        });
        let [hem, own] = [[0, CELLS + 1], [1, CELLS]];
        Self { sides, corners: [0, 1, 2, 3].map(|i| [rows[hem[i / 2]][hem[i % 2]], rows[own[i / 2]][own[i % 2]]]) }
    }
}

/// The tile that touches this one at a corner, and at which of its own corners. There is none at a corner of the cube.
fn at_corner(tile: Tile, corner: usize) -> Option<(Tile, usize)> {
    let ways = [[LEFT, RIGHT][corner % 2], [BELOW, ABOVE][corner / 2]];
    // First over the edge of the face, if there is one: from there on it is straight.
    let first = usize::from(tile.beside(ways[0]).0.face == tile.face);
    let (beside, back) = tile.beside(ways[first]);
    // Along an edge both faces count the same way.
    let on = [corner % 2, corner / 2][1 - first];
    let along = if back < ABOVE { [BELOW, ABOVE][on] } else { [LEFT, RIGHT][on] };
    let (other, _) = beside.beside(along);
    let across = usize::from(matches!(back, RIGHT | ABOVE));
    let its = if back < ABOVE { across + 2 * (1 - on) } else { 2 * across + (1 - on) };
    (other.face == beside.face).then_some((other, its))
}

/// How many borders the tiles of a level have, if both neighbours have the same cells there on each, and those that touch at a corner
/// have too. `plain` has all tiles of one class, of coarser levels too.
fn fitting(all: &HashMap<Tile, Around>, plain: &HashMap<Tile, u8>) -> Result<usize, String> {
    // The class of all of a tile that has no cells.
    let one = |tile: Tile| (0..=tile.level).rev().find_map(|level| plain.get(&tile.above(level))).copied();
    for (tile, around) in all {
        for side in [RIGHT, LEFT, ABOVE, BELOW] {
            let (other, back) = tile.beside(side);
            let [hem, own] = &around.sides[usize::from(side)];
            let right = match all.get(&other) {
                Some(other) => {
                    let [their_hem, theirs] = &other.sides[usize::from(back)];
                    hem == theirs && own == their_hem
                }
                // It is of one class, or in one that is. That is so with its own hem, but where nothing is known.
                None => match one(other) {
                    Some(UNKNOWN) => hem.iter().all(|cell| *cell == UNKNOWN),
                    Some(class) => hem.iter().chain(own).all(|cell| *cell == class),
                    None => false,
                },
            };
            if !right {
                return Err(format!("{tile:?} and {other:?} do not have the same cells on their border"));
            }
        }
        for (corner, [hem, own]) in around.corners.into_iter().enumerate() {
            let theirs = match at_corner(*tile, corner) {
                Some((other, its)) => all.get(&other).map(|other| other.corners[its][1]).or_else(|| one(other)),
                None => Some(own),
            };
            if theirs != Some(hem) {
                return Err(format!("{tile:?} has another cell beyond its corner {corner} than there is"));
            }
        }
    }
    Ok(4 * all.len())
}

/// Reads every tile as the engine will, and compares the hem of each with its neighbours.
fn proved(file: &[u8]) -> Result<Proof, String> {
    let refused = |refused: atlas_gate::Refused| format!("what was made is refused: {refused}");
    let cover = Cover::whole(file).map_err(refused)?;
    let mut way = CoverWay::new(&cover, file);
    let mut proof = Proof::default();
    let mut took: Vec<f64> = Vec::new();
    // What each tile is: of one class, or level by level what is on its sides.
    let mut plain = HashMap::new();
    let mut level: Vec<Tile> = (0..FACES).map(Tile::whole).collect();
    for _ in 0..cover.levels() {
        let (mut all, mut next) = (HashMap::new(), Vec::new());
        for tile in level {
            // What it is a quarter of is there after that.
            if let Some((coarser, _)) = tile.within() {
                way.to(coarser).map_err(refused)?;
            }
            let start = Instant::now();
            match way.to(tile).map_err(refused)? {
                Covered::Cells(cells) => {
                    took.push(start.elapsed().as_secs_f64() * 1e6);
                    all.insert(tile, Around::of(cells));
                    next.extend([0, 1, 2, 3].map(|i| tile.quarter(i)));
                }
                Covered::All(class) => {
                    plain.insert(tile, class);
                }
                Covered::Coarser(_) => {}
            }
        }
        proof.borders += fitting(&all, &plain)?;
        proof.blocks += all.len();
        level = next;
    }
    took.sort_by(f64::total_cmp);
    proof.mean = took.iter().sum::<f64>() / took.len().max(1) as f64;
    proof.median = took.get(took.len() / 2).copied().unwrap_or(0.0);
    proof.most = took.last().copied().unwrap_or(0.0);
    Ok(proof)
}

/// Compares the class of every level with that of the map, at places that are spread evenly over its sheets. The map is read cell by
/// cell for that, by its own columns and rows.
fn judged(map: &Map, file: &[u8]) -> Result<Vec<String>, String> {
    let mut random = random();
    let degrees = f64::from(map.cells) / f64::from(map.per_degree);
    let across = map.cells.div_ceil(map.side);
    // By part, so that each is read once.
    let mut places: Vec<([usize; 2], usize, Tile, [f64; 2])> = Vec::with_capacity(PLACES);
    let finest = Cover::whole(file).map_err(|refused| refused.to_string())?.levels() - 1;
    while places.len() < PLACES {
        let sheet = (random() * map.sheets.len() as f64) as usize;
        let [west, north] = map.places[sheet].place.map(|before| f64::from(before) * degrees);
        let [x, y] = [random() * degrees, random() * degrees];
        let (lon, lat) = ((west - 180.0 + x).to_radians(), (90.0 - north - y).to_radians());
        // A degree of longitude is shorter the farther north or south it is.
        if random() > lat.cos() {
            continue;
        }
        let [column, row] = [x, y].map(|at| ((at * f64::from(map.per_degree)) as u32).min(map.cells - 1));
        let part = (row / map.side * across + column / map.side) as usize;
        let wide = map.side.min(map.cells - column / map.side * map.side);
        let (tile, at) = seen(lon, lat, finest);
        places.push(([sheet, part], (row % map.side * wide + column % map.side) as usize, tile, at));
    }
    places.sort_by_key(|(part, cell, ..)| (*part, *cell));
    let (mut own, mut last) = (Vec::new(), None);
    let mut asked: Vec<Asked> = Vec::with_capacity(PLACES);
    for (part, cell, tile, at) in places {
        if last != Some(part) {
            own = map.sheets[part[0]].part(part[1])?;
            last = Some(part);
        }
        asked.push((tile, at, own[cell]));
    }
    compared(file, asked, |class| class != WATER, "on land")
}

/// A place in a tile of the finest level, and the class that it should have.
type Asked = (Tile, [f64; 2], u8);

/// Numbers from 0 to 1, the same every time (SplitMix64).
fn random() -> impl FnMut() -> f64 {
    let mut state = 11u64;
    move || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (state ^ state >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ z >> 31) as f64 / (u64::MAX as f64 + 1.0)
    }
}

/// The tile of a level in which a place is, and where in it. Longitude and latitude in radians.
fn seen(lon: f64, lat: f64, level: u8) -> (Tile, [f64; 2]) {
    let beta = (lat.tan() * (WGS84_B / WGS84_A)).atan();
    Tile::seen(DVec3::new(beta.cos() * lon.cos(), beta.cos() * lon.sin(), beta.sin()), level)
}

/// Compares the classes that all levels of a file have at these places with those that they should have. `counts` says which places are
/// told of by themselves, and `which` what these are called.
fn compared(file: &[u8], mut asked: Vec<Asked>, counts: impl Fn(u8) -> bool, which: &str) -> Result<Vec<String>, String> {
    let refused = |refused: atlas_gate::Refused| refused.to_string();
    let cover = Cover::whole(file).map_err(refused)?;
    let (mut way, finest) = (CoverWay::new(&cover, file), cover.levels() - 1);
    asked.sort_by_key(|(tile, ..)| tile.number());
    let all = asked.len().max(1) as f64;
    let shares = |count: [u64; CLASSES as usize]| told(&count.map(|count| count as f64 / all));

    let mut count = [0u64; CLASSES as usize];
    asked.iter().for_each(|(.., class)| count[usize::from(*class)] += 1);
    let mut lines = vec![format!("at {} places the map has, in %: {}", asked.len(), shares(count))];
    for level in (0..=finest).rev() {
        let (mut count, mut some, mut right, mut same) = ([0u64; CLASSES as usize], 0u64, 0u64, 0u64);
        for (tile, at, class) in &asked {
            let up = finest - level;
            let inside = |number: u32, at: f64| (f64::from(number % (1 << up)) + at) / f64::from(1u32 << up);
            let own = match way.to(tile.above(level)).map_err(refused)? {
                Covered::All(class) => class,
                Covered::Cells(cells) => cells.at(inside(tile.x, at[0]), inside(tile.y, at[1])),
                Covered::Coarser(_) => UNKNOWN,
            };
            count[usize::from(own)] += 1;
            same += u64::from(own == *class);
            if counts(*class) {
                some += 1;
                right += u64::from(own == *class);
            }
        }
        lines.push(format!(
            "level {level}: the same class at {:.2} % of the places, at {:.2} % of those {which}; {}",
            100.0 * same as f64 / all,
            100.0 * right as f64 / some.max(1) as f64,
            shares(count)
        ));
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::areas::tests::Folder;
    use atlas_geo::cover::{CROPS, TREES};

    /// A sheet of 3 x 3 degrees with 40 cells to a degree, as ESA writes them. `first` is its corner in the north-west: degrees
    /// east and north. (`crates/atlas_gate/tests/tiff.rs` is about what else can be in one.)
    fn sheet([east, north]: [i32; 2], number: impl Fn(f64, f64) -> u8) -> Vec<u8> {
        const CELLS: usize = 120;
        const SIDE: usize = 64;
        let part = |tile: usize| {
            let (x, y) = (tile % 2 * SIDE, tile / 2 * SIDE);
            let at = |i: usize| {
                let (column, row) = (x + i % SIDE, y + i / SIDE);
                let degrees = |cell: usize| (cell as f64 + 0.5) / 40.0;
                if column < CELLS && row < CELLS { number(f64::from(east) + degrees(column), f64::from(north) - degrees(row)) } else { 0 }
            };
            let bytes: Vec<u8> = (0..SIDE * SIDE).map(at).collect();
            let sums = bytes.iter().fold([1u32, 0], |[a, b], byte| [(a + u32::from(*byte)) % 65_521, (b + a + u32::from(*byte)) % 65_521]);
            let size = [bytes.len() as u16, !(bytes.len() as u16)].map(u16::to_le_bytes).concat();
            [&[0x78, 0x01, 0x01][..], &size, &bytes, &(sums[1] << 16 | sums[0]).to_be_bytes()].concat()
        };
        let parts = [0, 1, 2, 3].map(part);
        let floats = |numbers: &[f64]| numbers.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
        let (scale, tie) = (floats(&[1.0 / 40.0, 1.0 / 40.0, 0.0]), floats(&[0.0, 0.0, 0.0, f64::from(east), f64::from(north), 0.0]));
        let keys = [1u16, 1, 0, 3, 1024, 0, 1, 2, 1025, 0, 1, 1, 2048, 0, 1, 4326].map(u16::to_le_bytes).concat();
        let end = 8 + 2 + 12 * 15 + 4;
        let (places, sizes) = (end + scale.len() + tie.len() + keys.len(), 16);
        let first = places + 2 * sizes;
        let mut out = b"II*\0\x08\0\0\0\x0f\0".to_vec();
        for (tag, kind, count, number) in [
            (256, 3u16, 1, CELLS),
            (257, 3, 1, CELLS),
            (258, 3, 1, 8),
            (259, 3, 1, 8),
            (277, 3, 1, 1),
            (284, 3, 1, 1),
            (317, 3, 1, 1),
            (322, 3, 1, SIDE),
            (323, 3, 1, SIDE),
            (324, 4, 4, places),
            (325, 4, 4, places + sizes),
            (339, 3, 1, 1),
            (33_550, 12, 3, end),
            (33_922, 12, 6, end + scale.len()),
            (34_735, 3, 16, end + scale.len() + tie.len()),
        ] {
            out.extend([tag, kind].map(u16::to_le_bytes).concat());
            out.extend([count, number as u32].map(u32::to_le_bytes).concat());
        }
        out.extend([0; 4]);
        out.extend([scale, tie, keys].concat());
        let long = parts[0].len();
        out.extend((0..4).flat_map(|i| ((first + i * long) as u32).to_le_bytes()));
        out.extend((0..4).flat_map(|_| (long as u32).to_le_bytes()));
        out.extend(parts.concat());
        out
    }

    impl Folder {
        fn sheets(&self, sheets: &[Vec<u8>]) -> Vec<String> {
            fs::create_dir_all(&self.0).unwrap();
            let write = |(i, sheet): (usize, &Vec<u8>)| {
                let path = self.0.join(format!("{i}.tif"));
                fs::write(&path, sheet).unwrap();
                path.to_str().unwrap().to_string()
            };
            sheets.iter().enumerate().map(write).collect()
        }

        /// What was written, or why nothing was.
        fn cover(&self, levels: &str, sheets: &[Vec<u8>]) -> Result<Vec<u8>, String> {
            let (paths, to) = (self.sheets(sheets), self.0.join("made.cover"));
            let _ = fs::remove_file(&to);
            let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
            let done = command(&[&["--levels", levels, "--to", to.to_str().unwrap()], &paths[..]].concat());
            // Nothing is written then.
            assert_eq!(done.is_ok(), to.exists());
            done.map(|()| fs::read(to).unwrap())
        }
    }

    /// Woods in the north-west of a slanting line, fields beyond it.
    fn slanting(lon: f64, lat: f64) -> u8 {
        if lat - 43.5 > 0.7 * (lon - 9.0) { 10 } else { 40 }
    }

    /// Across the border between two sheets, and across the edge of a face of the cube.
    #[test]
    fn tiles_are_made_of_sheets_and_judged_by_them() {
        let folder = Folder::new();
        let two = [sheet([6, 45], slanting), sheet([9, 45], slanting)];
        let file = folder.cover("5", &two).unwrap();
        let cover = Cover::whole(&file).unwrap();
        assert_eq!((cover.levels(), cover.notice()), (5, NOTICE));
        let mut way = CoverWay::new(&cover, &file);
        let mut at = |lon: f64, lat: f64| {
            let (lon, beta) = (lon.to_radians(), (lat.to_radians().tan() * WGS84_B / WGS84_A).atan());
            let (tile, [x, y]) = Tile::seen(DVec3::new(beta.cos() * lon.cos(), beta.cos() * lon.sin(), beta.sin()), 4);
            match way.to(tile).unwrap() {
                Covered::All(class) => (tile.face, class),
                Covered::Cells(cells) => (tile.face, cells.at(x, y)),
                Covered::Coarser(level) => panic!("only level {level}"),
            }
        };
        assert_eq!(
            [at(6.2, 44.0), at(8.9, 43.7), at(9.1, 43.3), at(11.8, 42.2), at(9.0, 44.97), at(12.3, 43.0)].map(|(_, class)| class),
            [TREES, TREES, CROPS, CROPS, TREES, UNKNOWN]
        );
        assert_eq!([at(9.0, 44.0).0, at(9.0, 44.97).0], [0, 4], "both faces");

        // It is judged by the same sheets, and by others.
        let map =
            |sheets: &[Vec<u8>]| Map::new(folder.sheets(sheets).iter().map(|path| Known::new(Path::new(path)).unwrap()).collect()).unwrap();
        let same = |lines: &[String]| -> f64 { lines[1].split(' ').nth(6).unwrap().parse().unwrap() };
        let right = judged(&map(&two), &file).unwrap();
        assert!(right[1].starts_with("level 4: the same class at ") && same(&right) > 98.0, "{right:?}");
        assert_eq!(right.len(), 6);
        let other = [sheet([6, 45], |lon, lat| 50 - slanting(lon, lat)), two[1].clone()];
        let wrong = judged(&map(&other), &file).unwrap();
        assert!((45.0..55.0).contains(&same(&wrong)), "{wrong:?}");
        // On the open sea ESA's files have nothing. That is water.
        let sea = folder.cover("4", &[sheet([6, 45], |lon, lat| if lon < 7.5 { 0 } else { slanting(lon, lat) })]).unwrap();
        let mut way = CoverWay::new(Cover::whole(&sea).unwrap(), &sea);
        let Covered::Cells(cells) = way.to(Tile::whole(0)).unwrap() else { panic!("a face of one class") };
        let seen: std::collections::BTreeSet<u8> = cells.as_bytes().iter().copied().collect();
        assert_eq!(seen, [UNKNOWN, TREES, CROPS, WATER].into());
    }

    /// Where no sheet is nothing is known, or there is sea, if whoever has all sheets says so.
    #[test]
    fn beyond_the_sheets_is_sea_if_that_is_said() {
        let folder = Folder::new();
        let paths = folder.sheets(&[sheet([6, 45], slanting)]);
        let to = folder.0.join("made.cover");
        for (options, beyond) in [(&["--levels", "2"][..], UNKNOWN), (&["--levels", "2", "--sea"], WATER)] {
            command(&[options, &["--to", to.to_str().unwrap(), &paths[0]]].concat()).unwrap();
            let file = fs::read(&to).unwrap();
            let mut way = CoverWay::new(Cover::whole(&file).unwrap(), &file);
            assert_eq!(way.to(Tile::whole(1)).unwrap(), Covered::All(beyond));
            let mut seen = std::collections::BTreeSet::new();
            for tile in (0..4).map(|i| Tile::whole(0).quarter(i)) {
                match way.to(tile).unwrap() {
                    Covered::All(class) => _ = seen.insert(class),
                    Covered::Cells(cells) => seen.extend(cells.as_bytes()),
                    Covered::Coarser(level) => panic!("only level {level}"),
                }
            }
            assert_eq!(seen, [beyond, TREES, CROPS].into());
        }
    }

    /// The whole Earth has more sheets than a program may have open.
    #[test]
    fn a_sheet_is_open_only_while_it_is_read() {
        let folder = Folder::new();
        let path = &folder.sheets(&[sheet([6, 45], slanting)])[0];
        let known = Known::new(Path::new(path)).unwrap();
        assert_eq!(known.part(3).unwrap().len(), 56 * 56);
        fs::remove_file(path).unwrap();
        assert!(known.part(3).unwrap_err().starts_with(path));
    }

    /// Whoever goes round a corner of a tile comes to the one that touches it there, wherever faces meet.
    #[test]
    fn the_tile_at_a_corner_is_the_one_that_is_seen_there() {
        let mut none = 0;
        for tile in (0..FACES).flat_map(|face| (0..16).map(move |i| Tile { level: 2, face, x: i % 4, y: i / 4 })) {
            for corner in 0..4 {
                let [x, y] = [corner % 2, corner / 2].map(|on| on as f64);
                let here = tile.at(x, y);
                let Some((other, its)) = at_corner(tile, corner) else {
                    // At a corner of the cube all three axes are as far away.
                    assert!((here.x.abs() - here.y.abs()).abs() < 1e-9 && (here.x.abs() - here.z.abs()).abs() < 1e-9);
                    none += 1;
                    continue;
                };
                let there = other.at((its % 2) as f64, (its / 2) as f64);
                assert!((there - here).length() < 1e-9, "{tile:?} {corner} {other:?} {its}");
                assert!(other != tile && (0..4).all(|side| tile.beside(side).0 != other), "{tile:?} {corner} {other:?}");
            }
        }
        assert_eq!(none, 24);
    }

    #[test]
    fn what_is_asked_for_is_understood_or_said_to_be_wrong() {
        let made = options(&["--to", "x.cover", "a.tif", "b.tif"]).unwrap();
        assert_eq!((made.levels, made.make, made.file, made.pictures), (12, true, "x.cover", vec!["a.tif", "b.tif"]));
        assert_eq!([made.beyond, options(&["--sea", "--to", "x.cover", "a.tif"]).unwrap().beyond], [UNKNOWN, WATER]);
        let judged = options(&["a.tif", "--levels", "9", "--of", "x.cover"]).unwrap();
        assert_eq!((judged.levels, judged.make, judged.file, judged.pictures), (9, false, "x.cover", vec!["a.tif"]));
        for wrong in [
            &[][..],
            &["a.tif"],
            &["--to", "x.cover"],
            &["--to"],
            &["--to", "x", "--of", "y", "a.tif"],
            &["--levels", "many", "--to", "x", "a.tif"],
            &["--all", "--to", "x", "a.tif"],
        ] {
            assert!(options(wrong).is_none(), "{wrong:?}");
            assert!(command(wrong).unwrap_err().starts_with("usage: "));
        }
    }

    #[test]
    fn sheets_that_do_not_fit_are_refused() {
        let folder = Folder::new();
        let good = sheet([6, 45], slanting);
        let beside = "a sheet that does not lie beside the others";
        assert_eq!(folder.cover("3", &[good.clone(), sheet([7, 45], slanting)]).unwrap_err(), format!("cover: 1.tif: {beside}"));
        assert_eq!(folder.cover("3", &[sheet([6, 44], slanting)]).unwrap_err(), format!("cover: 0.tif: {beside}"));
        assert_eq!(folder.cover("3", &[good.clone(), good.clone()]).unwrap_err(), "cover: sheet 1 is where another one is");
        let why = folder.cover("3", &[sheet([6, 45], |_, _| 11)]).unwrap_err();
        assert!(why.starts_with("cover: 0.tif: not supported: a class that is not known here"), "{why}");
        let why = folder.cover("3", &[good[..300].to_vec()]).unwrap_err();
        assert!(why.starts_with("cover: 0.tif: incomplete"), "{why}");
        assert_eq!(folder.cover("0", &[good]).unwrap_err(), "cover: 0 levels, and there can be 1 to 16");
    }

    /// One wrong cell is enough, on any side, in the hem or beside it, whether the neighbour has cells or is of one class.
    #[test]
    fn a_wrong_cell_on_a_border_is_noticed() {
        let level: Vec<Tile> = (0..FACES).flat_map(|face| [0, 1, 2, 3].map(|i| Tile::whole(face).quarter(i))).collect();
        // Woods everywhere. Of one class are a tile and, a level above, the last face.
        let mut plain = HashMap::from([(level[2], TREES), (Tile::whole(5), TREES)]);
        let woods: HashMap<Tile, Around> =
            level.iter().filter(|tile| tile.face < 5 && **tile != level[2]).map(|tile| (*tile, Around::of(&Cells::all(TREES)))).collect();
        assert_eq!(fitting(&woods, &plain), Ok(4 * 19));
        for (tile, side, which) in woods.keys().flat_map(|tile| (0..4).flat_map(move |side| [0, 1].map(|which| (*tile, side, which)))) {
            let mut wrong = woods.clone();
            wrong.get_mut(&tile).unwrap().sides[side][which][100] = CROPS;
            assert!(fitting(&wrong, &plain).is_err(), "{tile:?} {side} {which}");
        }
        // At a corner that tiles share, and at one of the cube, where the hem has the tile's own cell.
        for (tile, corner) in woods.keys().flat_map(|tile| (0..4).map(move |corner| (*tile, corner))) {
            let mut wrong = woods.clone();
            wrong.get_mut(&tile).unwrap().corners[corner][0] = CROPS;
            assert!(fitting(&wrong, &plain).is_err(), "{tile:?} {corner}");
        }
        // Beside unknown ground the hem has to be unknown, and nothing is known of the other's.
        plain.insert(level[2], UNKNOWN);
        assert!(fitting(&woods, &plain).is_err());
        let mut beside = woods.clone();
        for side in [RIGHT, LEFT, ABOVE, BELOW] {
            let (other, back) = level[2].beside(side);
            beside.get_mut(&other).unwrap().sides[usize::from(back)][0].fill(UNKNOWN);
        }
        assert!(fitting(&beside, &plain).is_err());
        for (other, its) in (0..4).filter_map(|corner| at_corner(level[2], corner)) {
            beside.get_mut(&other).unwrap().corners[its][0] = UNKNOWN;
        }
        assert_eq!(fitting(&beside, &plain), Ok(4 * 19));
        // A neighbour that is missing altogether fits nothing.
        plain.remove(&level[2]);
        assert!(fitting(&beside, &plain).is_err());
    }

    /// The assembler makes none. So here are some: faces that are not where they should be.
    #[test]
    fn a_seam_between_tiles_is_noticed() {
        let folder = Folder::new();
        let file = folder.cover("1", &[sheet([6, 45], slanting), sheet([9, 45], slanting)]).unwrap();
        assert_eq!(proved(&file).unwrap().borders, 8);
        // The blocks of the only two faces that have some, and what the end of the file says of them.
        let end = file.len() - 51;
        let entry = |face: usize| end + 5 + 7 * face..end + 12 + 7 * face;
        let long = |face: usize| usize::from(u16::from_le_bytes([file[entry(face).start], file[entry(face).start + 1]])) - 16;
        let start = end - long(0) - long(4);
        let (own, other) = file[start..end].split_at(long(0));
        let mut list = file[end..end + 47].to_vec();
        list[5..12].copy_from_slice(&file[entry(4)]);
        list[33..40].copy_from_slice(&file[entry(0)]);
        let sum = |bytes: &[u8]| {
            let bit = |sum: u32, _| if sum & 1 == 1 { sum >> 1 ^ 0xedb8_8320 } else { sum >> 1 };
            !bytes.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), bit))
        };
        let sum = sum(&[&file[..start], &list].concat());
        let exchanged = [&file[..start], other, own, &list, &sum.to_le_bytes()].concat();
        let why = proved(&exchanged).unwrap_err();
        assert!(why.ends_with("do not have the same cells on their border"), "{why}");
        // Nor is anything else let in that the engine would refuse.
        let mut damaged = file.clone();
        damaged[end - 1] ^= 1;
        assert!(proved(&damaged).unwrap_err().starts_with("what was made is refused"));
    }
}
