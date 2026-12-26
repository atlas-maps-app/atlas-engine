//! `heights --survey`: finer heights of a part of the Earth out of surveys with cells of a few metres, and of the Copernicus DEM around them.

use super::{HEAD, LEVELS, LIMIT, Options, SHIPS, finished, part, say, what_ships};
use atlas_assembler::{Cutout, Piece, Rectangle, Survey, heights_of_surveys};
use atlas_gate::tiff::{self, Plane};
use atlas_geo::cube::Tile;
use std::fs::File;
use std::path::{Path, PathBuf};

const USAGE: &str = "usage: cargo run --release -p xtask -- heights --survey FILE_OR_FOLDER --levels N --step METRES --to FILE --notice TEXT\n    \
                     [--survey FILE_OR_FOLDER]... [--geoid us_nga_egm08_25.tif] [--part WEST,SOUTH,EAST,NORTH] [--within LEVEL WEST,SOUTH,EAST,NORTH]... <picture.tif>...\n\
                     The finest survey comes first. --part is how much of the pictures is taken, --within which tiles there are from a level on, both in degrees.";
/// So much memory may take what is taken of the pictures, and so much of a survey stays in memory.
const OF_PICTURES: usize = 256 << 20;
const OF_A_SURVEY: usize = 192 << 20;
/// So many cells of the geoid are taken beside the pictures: 28 km of latitude.
const BESIDE: i64 = 6;

struct Asked<'a> {
    surveys: Vec<&'a str>,
    geoid: Option<&'a str>,
    part: Option<Rectangle>,
    within: Vec<(u8, Rectangle)>,
    levels: u8,
    step: f64,
    to: &'a str,
    notice: &'a str,
    pictures: Vec<&'a str>,
}

fn rectangle(text: &str) -> Option<Rectangle> {
    let numbers: Vec<f64> = text.split(',').map(|number| number.parse().ok()).collect::<Option<_>>()?;
    let [west, south, east, north] = numbers[..] else { return None };
    let is_one = west < east && south < north && west >= -180.0 && east <= 180.0 && south >= -90.0 && north <= 90.0;
    is_one.then_some([[west, south], [east, north]])
}

fn asked<'a>(args: &[&'a str]) -> Option<Asked<'a>> {
    let mut asked =
        Asked { surveys: vec![], geoid: None, part: None, within: vec![], levels: 0, step: 0.0, to: "", notice: "", pictures: vec![] };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match *arg {
            "--survey" => asked.surveys.push(args.next()?),
            "--geoid" => asked.geoid = Some(args.next()?),
            "--part" => asked.part = Some(rectangle(args.next()?)?),
            "--within" => asked.within.push((args.next()?.parse().ok()?, rectangle(args.next()?)?)),
            "--levels" => asked.levels = args.next()?.parse().ok()?,
            "--step" => asked.step = args.next()?.parse().ok()?,
            "--to" => asked.to = args.next()?,
            "--notice" => asked.notice = args.next()?,
            picture if !picture.starts_with("--") => asked.pictures.push(picture),
            _ => return None,
        }
    }
    let is_all = !(asked.surveys.is_empty() || asked.pictures.is_empty() || asked.to.is_empty() || asked.notice.is_empty());
    // What ships is made in another way.
    (is_all && asked.levels > 0 && asked.step > 0.0 && asked.to != SHIPS).then_some(asked)
}

pub fn command(root: &Path, args: &[&str]) -> Result<(), String> {
    let asked = asked(args).ok_or(USAGE)?;
    let (made, source) = made(root, &asked).map_err(|why| format!("heights: {why}"))?;
    let options = Options { check: false, levels: asked.levels, step: asked.step, to: asked.to, notice: Some(asked.notice), picture: "" };
    finished(root, &options, &made, &source)
}

fn made(root: &Path, asked: &Asked<'_>) -> Result<(Vec<u8>, String), String> {
    let cutout = put_together(&asked.pictures, asked.part)?;
    let [rows, east_of] = [cutout.heights.len() / cutout.columns, cutout.columns - 1];
    let [west, north] = cutout.first;
    let all: Rectangle = [
        [west, north - (rows - 1) as f64 / f64::from(cutout.per_degree[1])],
        [west + east_of as f64 / f64::from(cutout.per_degree[0]), north],
    ];
    println!("heights: {} x {rows} cells of pictures, {:?} to a degree, {all:?}", cutout.columns, cutout.per_degree);
    let geoid = asked.geoid.map(|path| of_the_geoid(Path::new(path), all)).transpose()?;
    let over_the_geoid = |_: f64, _: f64| Ok(0.0);
    let over_the_ellipsoid = |lat: f64, lon: f64| match &geoid {
        Some(geoid) => geoid.at([lon, lat]).ok_or_else(|| format!("a survey at {lat}, {lon}, and the picture is not of that place")),
        None => Err("ArcticDEM is over the ellipsoid, so --geoid is needed".into()),
    };

    let mut sheets = asked.surveys.iter().map(|path| Sheets::open(Path::new(path))).collect::<Result<Vec<_>, _>>()?;
    let mut reads: Vec<_> = sheets.iter_mut().map(Sheets::reader).collect();
    let mut surveys = Vec::new();
    for (plane, cell, pieces, read) in &mut reads {
        println!("heights: a survey on the plane {plane:?} with cells of {cell} m, in {} pieces", pieces.len());
        let over: &dyn Fn(f64, f64) -> Result<f64, String> = match plane {
            Plane::Swiss => &over_the_geoid,
            Plane::Arctic => &over_the_ellipsoid,
        };
        surveys.push(Survey { plane: *plane, cell: *cell, pieces: pieces.clone(), read, over, kept: OF_A_SURVEY });
    }

    let (ships, coarse) = what_ships(root)?;
    let mut way = coarse.way(&ships);
    let mut around = |s| {
        let (tile, [x, y]) = Tile::seen(s, LEVELS - 1);
        Ok(way.to(tile).map_err(|refused| format!("{SHIPS}: {refused}"))?.ground(x, y))
    };
    let last = LEVELS + asked.levels - 1;
    let (made, levels) = heights_of_surveys(surveys, &cutout, &mut around, [LEVELS, last], &asked.within, asked.step, asked.notice)?;
    say(LEVELS, &levels);
    let tiles: usize = levels.iter().map(|level| level.tiles).sum();
    println!("heights: {tiles} tiles in {} bytes", made.len());
    Ok((made, [&asked.surveys[..], &asked.pictures].concat().join(" ")))
}

fn opened(path: &Path) -> Result<(File, u64, Vec<u8>), String> {
    let at = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut file = File::open(path).map_err(at)?;
    let size = file.metadata().map_err(at)?.len();
    let head = part(&mut file, 0..size.min(HEAD))?;
    Ok((file, size, head))
}

/// What a sheet has of a rectangle in degrees goes into `out`, whose first height is at `first` cells from the sheet's own.
struct Window<'a> {
    first: [i64; 2],
    size: [usize; 2],
    out: &'a mut [f32],
}

impl Window<'_> {
    fn needs(&self, column: u32, row: u32, side: u32) -> bool {
        let overlaps = |i: usize, at: u32| i64::from(at) < self.first[i] + self.size[i] as i64 && i64::from(at + side) > self.first[i];
        overlaps(0, column) && overlaps(1, row)
    }

    fn take(&mut self, cells: &tiff::Cells<'_>) {
        for (row, of_row) in (i64::from(cells.row)..).zip(cells.heights.chunks(cells.columns as usize)) {
            let from = self.first[0].max(i64::from(cells.column));
            let end = (self.first[0] + self.size[0] as i64).min(i64::from(cells.column) + of_row.len() as i64);
            if from < end && (self.first[1]..self.first[1] + self.size[1] as i64).contains(&row) {
                let to = (row - self.first[1]) as usize * self.size[0] + (from - self.first[0]) as usize;
                let own = (from - i64::from(cells.column)) as usize;
                self.out[to..to + (end - from) as usize].copy_from_slice(&of_row[own..own + (end - from) as usize]);
            }
        }
    }
}

/// How many cells of so many to a degree one place is from another, if that is a whole number.
fn cells_between(from: f64, to: f64, per_degree: u32) -> Option<i64> {
    let cells = (to - from) * f64::from(per_degree);
    ((cells - cells.round()).abs() < 1e-3).then_some(cells.round() as i64)
}

/// One picture out of several with the same cells. Where a rectangle around all of them has none is the sea: the makers of the Copernicus DEM leave out
/// every sheet that has nothing else.
fn put_together(paths: &[&str], only: Option<Rectangle>) -> Result<Cutout, String> {
    let mut sheets = Vec::new();
    for path in paths {
        let (file, size, head) = opened(Path::new(path))?;
        let picture = tiff::Picture::new(&head, size, LIMIT).map_err(|refused| format!("{path}: {refused}"))?;
        sheets.push((path, file, picture));
    }
    let Some(per_degree) = sheets.first().map(|sheet| sheet.2.per_degree) else { return Err("no picture".into()) };
    let ends = |picture: &tiff::Picture| {
        let ([west, north], [east, south]) = (picture.centre(0, 0), picture.centre(picture.columns - 1, picture.rows - 1));
        [west, -north, east, -south]
    };
    // From west to east and from north to south, where latitudes are counted downwards.
    let mut all = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for (path, _, picture) in &sheets {
        if picture.per_degree != per_degree {
            return Err(format!("{path}: another number of cells to a degree than in the first picture"));
        }
        let own = ends(picture);
        all = [all[0].min(own[0]), all[1].min(own[1]), all[2].max(own[2]), all[3].max(own[3])];
    }
    let [mut from, mut size] = [[0i64; 2], [0i64; 2]];
    for i in 0..2 {
        let cells = f64::from(per_degree[i]);
        let last = ((all[i + 2] - all[i]) * cells).round() as i64;
        let [first, end] = match only {
            Some([[west, south], [east, north]]) => {
                let [begin, end] = [[west, -north][i], [east, -south][i]];
                [(((begin - all[i]) * cells).floor() as i64).clamp(0, last), (((end - all[i]) * cells).ceil() as i64).clamp(0, last)]
            }
            None => [0, last],
        };
        (from[i], size[i]) = (first, end - first + 1);
    }
    if size.iter().any(|size| *size < 2) || 4 * size[0] * size[1] > OF_PICTURES as i64 {
        return Err(format!("{} x {} cells of pictures", size[0], size[1]));
    }
    let size = size.map(|size| size as usize);
    let mut heights = vec![0.0; size[0] * size[1]];
    let mut room = tiff::Room::default();
    for (path, file, picture) in &mut sheets {
        let own = ends(picture);
        let off = [0, 1].map(|i| cells_between(all[i], own[i], per_degree[i]));
        let [Some(x), Some(y)] = off else { return Err(format!("{path}: its cells are not in step with those of the others")) };
        let mut window = Window { first: [from[0] - x, from[1] - y], size, out: &mut heights };
        let across = picture.columns.div_ceil(picture.side);
        for i in 0..picture.tiles() {
            let [column, row] = [i as u32 % across, i as u32 / across].map(|at| at * picture.side);
            if window.needs(column, row, picture.side) {
                let bytes = part(file, picture.range(i))?;
                window.take(&picture.read(i, &bytes, &mut room).map_err(|refused| format!("{path}: {refused}"))?);
            }
        }
    }
    let first = [all[0] + from[0] as f64 / f64::from(per_degree[0]), -(all[1] + from[1] as f64 / f64::from(per_degree[1]))];
    Ok(Cutout { first, per_degree, columns: size[0], heights })
}

/// How high the geoid is above the ellipsoid in a rectangle, and as far around it as a tile can reach on which there is some of a survey.
fn of_the_geoid(path: &Path, [[west, south], [east, north]]: Rectangle) -> Result<Cutout, String> {
    let refused = |refused: atlas_gate::Refused| format!("{}: {refused}", path.display());
    let (mut file, size, head) = opened(path)?;
    let geoid = tiff::Geoid::new(&head, size, LIMIT).map_err(refused)?;
    let (picture, mut room) = (geoid.picture(), tiff::Room::default());
    let ([left, top], per_degree) = (picture.centre(0, 0), picture.per_degree);
    let cells = |degrees: f64, i: usize| degrees * f64::from(per_degree[i]);
    let first = [(cells(west - left, 0).floor() as i64 - BESIDE).max(0), (cells(top - north, 1).floor() as i64 - BESIDE).max(0)];
    let end = [cells(east - left, 0).ceil() as i64 + BESIDE + 1, cells(top - south, 1).ceil() as i64 + BESIDE + 1];
    let size = [0, 1].map(|i| (end[i].min(i64::from([picture.columns, picture.rows][i])) - first[i]).max(0) as usize);
    if size[0] < 2 || size[1] < 2 || 4 * size[0] * size[1] > LIMIT {
        return Err(format!("{}: {} x {} cells of the geoid", path.display(), size[0], size[1]));
    }
    let mut heights = vec![f32::NAN; size[0] * size[1]];
    let mut window = Window { first, size, out: &mut heights };
    let across = picture.columns.div_ceil(picture.side);
    for i in 0..picture.tiles() {
        let [column, row] = [i as u32 % across, i as u32 / across].map(|at| at * picture.side);
        if window.needs(column, row, picture.side) {
            let bytes = part(&mut file, picture.range(i))?;
            window.take(&geoid.read(i, &bytes, &mut room).map_err(refused)?);
        }
    }
    Ok(Cutout { first: picture.centre(first[0] as u32, first[1] as u32), per_degree, columns: size[0], heights })
}

/// The files of a survey, all on the same plane and with the same cells.
struct Sheets {
    plane: Plane,
    cell: f64,
    files: Vec<(PathBuf, File, tiff::Survey)>,
    room: tiff::Room,
}

type Read<'a> = Box<dyn FnMut(usize) -> Result<Vec<f32>, String> + 'a>;

impl Sheets {
    /// A file, or all in a folder whose names end in `.tif`.
    fn open(path: &Path) -> Result<Self, String> {
        let at = |e: std::io::Error| format!("{}: {e}", path.display());
        let mut paths = vec![path.to_path_buf()];
        if path.is_dir() {
            paths =
                std::fs::read_dir(path).map_err(at)?.map(|entry| entry.map(|entry| entry.path())).collect::<Result<_, _>>().map_err(at)?;
            paths.retain(|path| path.extension().is_some_and(|extension| extension == "tif"));
            paths.sort();
        }
        let mut files: Vec<(PathBuf, File, tiff::Survey)> = Vec::new();
        for path in paths {
            let (file, size, head) = opened(&path)?;
            let survey = tiff::Survey::new(&head, size, LIMIT).map_err(|refused| format!("{}: {refused}", path.display()))?;
            if files.first().is_some_and(|(_, _, first)| (first.plane, first.cell) != (survey.plane, survey.cell)) {
                return Err(format!("{}: another plane, or other cells, than those before", path.display()));
            }
            files.push((path, file, survey));
        }
        let (plane, cell) =
            files.first().map(|(_, _, first)| (first.plane, first.cell)).ok_or_else(|| format!("{}: no survey", path.display()))?;
        Ok(Self { plane, cell, files, room: tiff::Room::default() })
    }

    /// Which cells each tile of each file has, and what reads one.
    fn reader(&mut self) -> (Plane, f64, Vec<Piece>, Read<'_>) {
        let (mut pieces, mut of) = (Vec::new(), Vec::new());
        for (i, (_, _, survey)) in self.files.iter().enumerate() {
            // Both are whole numbers of cells: the gate has seen to that.
            let [left, up] = survey.corner.map(|metres| (metres / survey.cell).round() as i64);
            let across = survey.columns.div_ceil(survey.side);
            for tile in 0..survey.tiles() {
                let [column, row] = [tile as u32 % across, tile as u32 / across].map(|at| at * survey.side);
                pieces.push(Piece {
                    number: of.len(),
                    first: [left + i64::from(column), i64::from(row) - up],
                    columns: (survey.columns - column).min(survey.side) as usize,
                    rows: (survey.rows - row).min(survey.side) as usize,
                });
                of.push((i, tile));
            }
        }
        let (files, room) = (&mut self.files, &mut self.room);
        let read = move |number: usize| {
            let (i, tile) = of[number];
            let (path, file, survey) = &mut files[i];
            let bytes = part(file, survey.range(tile))?;
            let cells = survey.read(tile, &bytes, room).map_err(|refused| format!("{}: {refused}", path.display()))?;
            Ok(cells.heights().map(|height| height.unwrap_or(f32::NAN)).collect())
        };
        (self.plane, self.cell, pieces, Box::new(read))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::areas::tests::Folder;
    use atlas_assembler::from_plane;
    use atlas_gate::Heights;
    use atlas_geo::cube::to_unit;
    use atlas_geo::{Geodetic, geodetic_to_ecef};
    use std::fs;

    const TEXT: u16 = 2;
    const U16: u16 = 3;
    const U32: u16 = 4;
    const F64: u16 = 12;

    fn words(numbers: &[u32]) -> Vec<u8> {
        numbers.iter().flat_map(|n| (*n as u16).to_le_bytes()).collect()
    }

    fn floats(numbers: &[f64]) -> Vec<u8> {
        numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
    }

    /// A TIFF file with one more tag for where its tiles are. (`crates/atlas_gate/tests/survey.rs` is about what else can be in one.)
    fn tiff(large: bool, mut tags: Vec<(u16, u16, Vec<u8>)>, tiles: &[Vec<u8>]) -> Vec<u8> {
        let wide = if large { 8 } else { 4 };
        let number = |number: usize| (number as u64).to_le_bytes()[..wide].to_vec();
        tags.push((324, if large { 16 } else { U32 }, vec![0; wide * tiles.len()]));
        tags.push((325, U32, tiles.iter().flat_map(|tile| (tile.len() as u32).to_le_bytes()).collect()));
        tags.sort_by_key(|tag| tag.0);
        let mut out = if large { b"II+\0\x08\0\0\0\x10\0\0\0\0\0\0\0".to_vec() } else { b"II*\0\x08\0\0\0".to_vec() };
        let end = out.len() + if large { 16 + 20 * tags.len() } else { 6 + 12 * tags.len() };
        let mut behind = end + tags.iter().map(|tag| tag.2.len()).filter(|long| *long > wide).sum::<usize>();
        for (_, _, places) in tags.iter_mut().filter(|tag| tag.0 == 324) {
            places.clear();
            for tile in tiles {
                places.extend(number(behind));
                behind += tile.len();
            }
        }
        out.extend(&(tags.len() as u64).to_le_bytes()[..if large { 8 } else { 2 }]);
        let mut more: Vec<u8> = Vec::new();
        for (tag, kind, bytes) in &tags {
            out.extend([*tag, *kind].map(u16::to_le_bytes).concat());
            let long = match *kind {
                TEXT => 1,
                U16 => 2,
                U32 => 4,
                _ => 8,
            };
            out.extend(number(bytes.len() / long));
            if bytes.len() > wide {
                out.extend(number(end + more.len()));
                more.extend(bytes);
            } else {
                out.extend(bytes);
                out.resize(out.len() + wide - bytes.len(), 0);
            }
        }
        out.extend(number(0));
        out.extend(more);
        out.extend(tiles.concat());
        out
    }

    /// The tiles of a picture, row by row, with the bytes of their numbers one after the other or, if they are `predicted`, as technical
    /// note 3 has them.
    fn tiles([columns, rows]: [usize; 2], side: usize, predicted: bool, height: impl Fn(usize, usize) -> f64) -> Vec<Vec<u8>> {
        let mut tiles = Vec::new();
        for (y, x) in (0..rows).step_by(side).flat_map(|y| (0..columns).step_by(side).map(move |x| (y, x))) {
            let mut bytes = Vec::new();
            for row in y..y + side {
                let of_row: Vec<f32> = (x..x + side).map(|column| height(column.min(columns - 1), row.min(rows - 1)) as f32).collect();
                if !predicted {
                    bytes.extend(of_row.iter().flat_map(|height| height.to_le_bytes()));
                    continue;
                }
                let planes: Vec<u8> = (0..4).flat_map(|i| of_row.iter().map(move |height| height.to_be_bytes()[i])).collect();
                bytes.extend((0..planes.len()).map(|i| planes[i].wrapping_sub(if i > 0 { planes[i - 1] } else { 0 })));
            }
            tiles.push(bytes);
        }
        tiles
    }

    /// Bytes as LZW has them that never says a text again: 9 bits for each, and before there are too many texts for that they are forgotten.
    fn lzw(bytes: &[u8]) -> Vec<u8> {
        let parts = bytes.chunks(250).flat_map(|part| [256].into_iter().chain(part.iter().map(|byte| u32::from(*byte))));
        let bits: Vec<u8> = parts.chain([257]).flat_map(|number| (0..9).rev().map(move |bit| (number >> bit & 1) as u8)).collect();
        bits.chunks(8).map(|bits| (0..8).fold(0, |byte, i| byte << 1 | bits.get(i).unwrap_or(&0))).collect()
    }

    /// And as DEFLATE has them that packs nothing.
    fn stored(bytes: &[u8]) -> Vec<u8> {
        let long = bytes.len() as u32;
        let mut out = [&[0x78, 0x01, 1][..], &words(&[long, !long]), bytes].concat();
        let sums = bytes.iter().fold([1u32, 0], |[a, b], byte| [(a + u32::from(*byte)) % 65_521, (b + a + u32::from(*byte)) % 65_521]);
        out.extend((sums[1] << 16 | sums[0]).to_be_bytes());
        out
    }

    /// What all of these files say: how they are packed and cut, how wide a cell is, and where the first one is.
    fn tags(size: [usize; 2], side: usize, [packed, predictor]: [u32; 2], cell: f64, at: [f64; 2]) -> Vec<(u16, u16, Vec<u8>)> {
        let numbers = [(256, size[0] as u32), (257, size[1] as u32), (258, 32), (259, packed), (262, 1), (277, 1), (284, 1)];
        let more = [(317, predictor), (322, side as u32), (323, side as u32), (339, 3)];
        let mut tags: Vec<_> = numbers.into_iter().chain(more).map(|(tag, number)| (tag, U16, words(&[number]))).collect();
        tags.push((33_550, F64, floats(&[cell, cell, 0.0])));
        tags.push((33_922, F64, floats(&[0.0, 0.0, 0.0, at[0], at[1], 0.0])));
        tags
    }

    /// Heights in cells of a second, as in the Copernicus DEM, whose first one is in the middle of `first`: longitude and latitude in seconds.
    fn picture(first: [i32; 2], size: [usize; 2], height: impl Fn(i32, i32) -> f64) -> Vec<u8> {
        let corner = [f64::from(first[0]) - 0.5, f64::from(first[1]) + 0.5].map(|seconds| seconds / 3600.0);
        let mut tags = tags(size, 64, [8, 3], 1.0 / 3600.0, corner);
        tags.push((34_735, U16, words(&[1, 1, 1, 4, 1024, 0, 1, 2, 1025, 0, 1, 1, 2048, 0, 1, 4326, 4096, 0, 1, 3855])));
        let tiles = tiles(size, 64, true, |column, row| height(first[0] + column as i32, first[1] - row as i32));
        tiff(false, tags, &tiles.iter().map(|tile| stored(tile)).collect::<Vec<_>>())
    }

    /// The geoid, 24 heights to a degree from a corner on that is told in 24ths of a degree.
    fn geoid(first: [i32; 2], size: [usize; 2], height: impl Fn(f64) -> f64) -> Vec<u8> {
        let mut tags = tags(size, 16, [8, 3], 1.0 / 24.0, first.map(|at| f64::from(at) / 24.0));
        // (With one number in a cell this says nothing, and that file has a 2.)
        tags.iter_mut().filter(|tag| tag.0 == 284).for_each(|tag| tag.2 = words(&[2]));
        tags.push((34_735, U16, words(&[1, 1, 1, 4, 1024, 0, 1, 2, 1025, 0, 1, 2, 2048, 0, 1, 4326, 4096, 0, 1, 4979])));
        let tiles = tiles(size, 16, true, |_, row| height(f64::from(first[1] - row as i32) / 24.0));
        tiff(false, tags, &tiles.iter().map(|tile| stored(tile)).collect::<Vec<_>>())
    }

    /// A sheet of a survey with cells of 2 m, from its upper left corner on. The height is told for the middle of a cell.
    fn sheet(plane: Plane, corner: [f64; 2], size: [usize; 2], height: impl Fn([f64; 2]) -> f64) -> Vec<u8> {
        let is_arctic = plane == Plane::Arctic;
        let (named, number) = if is_arctic { ([49, 7, 49], 3413) } else { ([15, 8, 15], 2056) };
        let name: &[u8] =
            if is_arctic { b"WGS 84 / NSIDC Sea Ice Polar Stereographic North|WGS 84|\0" } else { b"CH1903+ / LV95|CH1903+|\0" };
        let mut tags = tags(size, 64, [5, if is_arctic { 3 } else { 1 }], 2.0, corner);
        let keys = [
            [1, 1, u32::from(!is_arctic), 7, 1024, 0, 1, 1, 1025, 0, 1, 1, 1026, 34_737, named[0], 0],
            [2049, 34_737, named[1], named[2], 2054, 0, 1, 9102, 3072, 0, 1, number, 3076, 0, 1, 9001],
        ];
        tags.push((34_735, U16, words(&keys.concat())));
        tags.push((34_737, TEXT, name.to_vec()));
        tags.push((42_113, TEXT, b"-9999\0".to_vec()));
        let at = |column: usize, row: usize| [corner[0] + 2.0 * column as f64 + 1.0, corner[1] - 2.0 * row as f64 - 1.0];
        let tiles = tiles(size, 64, is_arctic, |column, row| height(at(column, row)));
        tiff(is_arctic, tags, &tiles.iter().map(|tile| lzw(tile)).collect::<Vec<_>>())
    }

    impl Folder {
        /// With the ground that ships in it, and these files.
        fn with(files: &[(&str, Vec<u8>)]) -> Self {
            let folder = Self::new();
            let ships = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(SHIPS);
            for (name, bytes) in files.iter().chain(&[(SHIPS, fs::read(ships).unwrap())]) {
                let path = folder.0.join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, bytes).unwrap();
            }
            folder
        }

        /// Makes ground of these files. What begins with a point is one of them.
        fn ground(&self, args: &[&str]) -> Result<Vec<u8>, String> {
            let path = |arg: &&str| arg.strip_prefix("./").map_or(arg.to_string(), |name| self.0.join(name).display().to_string());
            let args: Vec<String> = args.iter().chain(&["--to", "made.heights", "--notice", "made up"]).map(path).collect();
            command(&self.0, &args.iter().map(String::as_str).collect::<Vec<_>>())?;
            Ok(fs::read(self.0.join("made.heights")).unwrap())
        }
    }

    /// The height at a place on the finest level that has it, and that level.
    fn shown(file: &[u8], place: Geodetic) -> (u8, f64) {
        let heights = Heights::new(file, file.len() as u64, LIMIT).unwrap();
        let s = to_unit(geodetic_to_ecef(Geodetic { height: 0.0, ..place }));
        let level = (heights.first_level()..heights.levels()).rev().find(|level| heights.bounds(Tile::seen(s, *level).0).is_ok()).unwrap();
        let (tile, [x, y]) = Tile::seen(s, level);
        (level, heights.way(file).to(tile).unwrap().ground(x, y))
    }

    const EAST: i32 = 7 * 3600 + 2358; // 7.655 degrees
    const NORTH: i32 = 46 * 3600;

    /// Four sheets of 320 m in a folder and a second survey that goes on in the south, on the first of two pictures.
    #[test]
    fn sheets_of_surveys_and_pictures_become_one_ground() {
        let slope = |[right, up]: [f64; 2]| 3000.0 + 0.5 * (right - 2_617_000.0) + 0.25 * (up - 1_092_000.0);
        let part = |x: i32, y: i32| {
            let corner = [2_617_000.0 + 320.0 * f64::from(x), 1_092_320.0 + 320.0 * f64::from(y)];
            sheet(Plane::Swiss, corner, [160, 160], slope)
        };
        let folder = Folder::with(&[
            ("swiss/a.tif", part(0, 0)),
            ("swiss/b.tif", part(1, 0)),
            ("swiss/c.tif", part(0, 1)),
            ("swiss/about.txt", b"no sheet".to_vec()),
            ("swiss/d.tif", part(1, 1)),
            ("wide.tif", sheet(Plane::Swiss, [2_617_000.0, 1_092_640.0], [320, 480], slope)),
            // The first one has a column of the second. Nobody has the ground to the west of the second one.
            ("east.tif", picture([EAST, NORTH], [200, 200], |x, _| 2900.0 + 0.5 * f64::from(x - EAST))),
            ("west.tif", picture([EAST - 100, NORTH - 100], [101, 100], |x, _| 2900.0 + 0.5 * f64::from(x - EAST))),
        ]);
        let all = ["--survey", "./swiss", "--survey", "./wide.tif", "--levels", "12", "--step", "0.25", "./east.tif", "./west.tif"];
        let file = folder.ground(&all).unwrap();
        // The middle of all four, and of each. The border of the first survey, and beyond it.
        for [x, y] in [[320.0, 320.0], [160.0, 160.0], [480.0, 160.0], [160.0, 480.0], [480.0, 480.0], [320.0, 0.0], [320.0, -160.0]] {
            let at = [2_617_000.0 + x, 1_092_000.0 + y];
            let (level, metres) = shown(&file, from_plane(Plane::Swiss, at, 0.0));
            assert!(level == 15 && (metres - slope(at)).abs() < 0.3, "{x} {y}: {metres} m on level {level}, and not {}", slope(at));
        }
        let on_pictures =
            |x: i32, y: i32| shown(&file, Geodetic::from_degrees(f64::from(NORTH + y) / 3600.0, f64::from(EAST + x) / 3600.0, 0.0)).1;
        for (x, y) in [(150, -20), (30, -190), (-50, -150), (-2, -120), (1, -120)] {
            let right = 2900.0 + 0.5 * f64::from(x);
            assert!((on_pictures(x, y) - right).abs() < 1.1, "{x} {y}: {} m, and not {right}", on_pictures(x, y));
        }
        // What is not above 0 is told by the nearest step that is not above it either, and there a step is 4 m long.
        let sea = on_pictures(-50, -50);
        assert!((-4.0..=0.0).contains(&sea), "no picture is there, so it is the sea, and not {sea} m");

        // Less of the pictures, and less of the finest level.
        let degrees = |seconds: [i32; 4]| {
            let from = [EAST, NORTH, EAST, NORTH];
            let numbers: Vec<String> = seconds.iter().zip(from).map(|(at, from)| (f64::from(at + from) / 3600.0).to_string()).collect();
            numbers.join(",")
        };
        let middle = from_plane(Plane::Swiss, [2_617_320.0, 1_092_320.0], 0.0);
        let [x, y] =
            [middle.lon.to_degrees() * 3600.0 - f64::from(EAST), middle.lat.to_degrees() * 3600.0 - f64::from(NORTH)].map(|at| at as i32);
        let (only, there) = (degrees([-20, -160, 90, -10]), degrees([x - 1, y - 1, x + 1, y + 1]));
        let less = folder.ground(&[&all[..], &["--part", &only, "--within", "15", &there]].concat()).unwrap();
        let count = |file: &[u8], level: u8| Heights::new(file, file.len() as u64, LIMIT).unwrap().tiles(level).count();
        assert!((1..=4).contains(&count(&less, 15)) && count(&file, 15) > 6, "{} of {} tiles", count(&less, 15), count(&file, 15));
        assert_eq!(count(&less, 14), count(&file, 14));
        assert!(count(&less, 11) < count(&file, 11));
        // (Each is up to half a step off, and not by the same: what is told of a level depends on the one before it.)
        let [less_there, there] = [&less, &file].map(|file| shown(file, middle));
        assert!(less_there.0 == there.0 && (less_there.1 - there.1).abs() <= 0.25, "{less_there:?}, and not {there:?}");
        assert_eq!(shown(&less, from_plane(Plane::Swiss, [2_617_320.0, 1_091_840.0], 0.0)).0, 14);
    }

    /// Four pictures, two beside two, and a survey in one of them are a single slope. From one cell of a picture to the next it rises by 12 m in the east and by 9 m in the
    /// north, so whatever stands a cell beside its place is seen: with all of the pictures, and with a part of them that begins in the first and ends in the last.
    #[test]
    fn every_picture_stands_where_it_says() {
        let slope = |x: f64, y: f64| 3000.0 + 12.0 * x + 9.0 * y;
        let seconds = |at: Geodetic| [at.lon.to_degrees() * 3600.0 - f64::from(EAST), at.lat.to_degrees() * 3600.0 - f64::from(NORTH)];
        let quarter = |x: i32, y: i32| {
            picture([EAST + x, NORTH + y], [100, 100], |column, row| slope(f64::from(column - EAST), f64::from(row - NORTH)))
        };
        let survey = sheet(Plane::Swiss, [2_617_000.0, 1_092_320.0], [160, 160], |at| {
            let [x, y] = seconds(from_plane(Plane::Swiss, at, 0.0));
            slope(x, y)
        });
        let folder = Folder::with(&[
            ("survey.tif", survey),
            ("north_west.tif", quarter(-100, 100)),
            ("north_east.tif", quarter(0, 100)),
            ("south_west.tif", quarter(-100, 0)),
            ("south_east.tif", quarter(0, 0)),
        ]);
        // (The one that is named first is not the one in the corner.)
        let all = ["--survey", "./survey.tif", "--levels", "12", "--step", "0.25"];
        let pictures = ["./south_east.tif", "./north_west.tif", "./south_west.tif", "./north_east.tif"];
        let part = [-70, -80, 60, 75];
        let only: Vec<String> =
            part.iter().zip([EAST, NORTH, EAST, NORTH]).map(|(at, from)| (f64::from(at + from) / 3600.0).to_string()).collect();
        let only = ["--part", &only.join(",")];
        for (name, options, [west, south, east, north]) in [("all", &[][..], [-100, -99, 99, 100]), ("a part", &only[..], part)] {
            let file = folder.ground(&[&all[..], options, &pictures].concat()).unwrap();
            let (mut worst, mut there) = (0f64, [0; 4]);
            // (So close to its end the ground goes over into what ships.)
            for y in (south + 10..north - 9).step_by(5) {
                for x in (west + 10..east - 9).step_by(5) {
                    // Between the middles of cells as well.
                    let at = [f64::from(x) + 0.3, f64::from(y) + 0.6];
                    let place = Geodetic::from_degrees((f64::from(NORTH) + at[1]) / 3600.0, (f64::from(EAST) + at[0]) / 3600.0, 0.0);
                    let (level, metres) = shown(&file, place);
                    assert!(level >= 11, "{name}: {at:?} is only on level {level}");
                    worst = worst.max((metres - slope(at[0], at[1])).abs());
                    there[usize::from(x >= 0) + 2 * usize::from(y > 0)] += 1;
                }
            }
            println!("{name}: {there:?} places in the four pictures, {worst:.2} m off at most");
            assert!(worst < 2.0 && there.iter().all(|there| *there > 80), "{name}: {worst} m off, at {there:?} places");
        }
    }

    #[test]
    fn a_survey_over_the_ellipsoid_needs_the_geoid() {
        let place = from_plane(Plane::Arctic, [2_056_600.0, -1_283_100.0], 0.0);
        let [east, north] = [place.lon, place.lat].map(|at| (at.to_degrees() * 3600.0).round() as i32);
        // It is 40 m above the ellipsoid there, and more in the north.
        let above = |lat: f64| 40.0 + 10.0 * (lat - 67.9);
        let folder = Folder::with(&[
            (
                "arctic.tif",
                sheet(Plane::Arctic, [2_056_400.0, -1_282_900.0], [200, 200], |at| {
                    150.0 + above(from_plane(Plane::Arctic, at, 0.0).lat.to_degrees())
                }),
            ),
            ("around.tif", picture([east - 100, north + 100], [200, 200], |_, _| 100.0)),
            ("geoid.tif", geoid([(east / 150) - 8, (north / 150) + 8], [16, 16], above)),
            ("elsewhere.tif", geoid([(east / 150) + 1, (north / 150) + 8], [16, 16], above)),
        ]);
        let all = ["--survey", "./arctic.tif", "--levels", "10", "--step", "0.25", "./around.tif"];
        let file = folder.ground(&[&all[..], &["--geoid", "./geoid.tif"]].concat()).unwrap();
        let (level, metres) = shown(&file, place);
        assert!(level == 13 && (metres - 150.0).abs() < 0.2, "{metres} m on level {level}");
        assert_eq!(folder.ground(&all).unwrap_err(), "heights: ArcticDEM is over the ellipsoid, so --geoid is needed");
        let why = folder.ground(&[&all[..], &["--geoid", "./elsewhere.tif"]].concat()).unwrap_err();
        assert!(why.contains("a survey at 6") && why.ends_with("and the picture is not of that place"), "{why}");
    }

    #[test]
    fn files_that_do_not_go_together_are_refused() {
        let flat = |_: [f64; 2]| 3000.0;
        let folder = Folder::with(&[
            ("swiss/a.tif", sheet(Plane::Swiss, [2_617_000.0, 1_092_320.0], [160, 160], flat)),
            ("both/a.tif", sheet(Plane::Swiss, [2_617_000.0, 1_092_320.0], [160, 160], flat)),
            ("both/b.tif", sheet(Plane::Arctic, [2_056_400.0, -1_282_900.0], [160, 160], flat)),
            ("none/about.txt", b"no sheet".to_vec()),
            ("around.tif", picture([EAST, NORTH], [200, 200], |_, _| 2900.0)),
            ("far.tif", picture([EAST + 30_000, NORTH - 30_000], [200, 200], |_, _| 2900.0)),
        ]);
        let refused = |args: &[&str]| folder.ground(&[&["--levels", "10", "--step", "0.25"], args].concat()).unwrap_err();
        assert!(refused(&["--survey", "./both", "./around.tif"]).ends_with("b.tif: another plane, or other cells, than those before"));
        assert!(refused(&["--survey", "./none", "./around.tif"]).ends_with("none: no survey"));
        assert!(refused(&["--survey", "./swiss", "./swiss/a.tif"]).contains("a.tif: "));
        assert_eq!(refused(&["--survey", "./swiss", "./around.tif", "./far.tif"]), "heights: 30200 x 30200 cells of pictures");
        assert_eq!(refused(&["--survey", "./swiss", "./around.tif", "--part", "7.0,45.0,7.1,45.1"]), "heights: 1 x 1 cells of pictures");
        for wrong in [
            &["--survey", "./swiss"][..],
            &["--survey"],
            &["./around.tif", "--survey", "./swiss", "--part", "7.7,45.9,7.6,46.0"],
            &["./around.tif", "--survey", "./swiss", "--part", "7.6,45.9,7.7"],
            &["./around.tif", "--survey", "./swiss", "--within", "7.6,45.9,7.7,46.0"],
            &["./around.tif", "--survey", "./swiss", "--check"],
            &["./around.tif", "--survey", "./swiss", "--to", SHIPS],
        ] {
            let why = command(
                &folder.0,
                &[
                    wrong,
                    &["--levels", "10", "--step", "1", "--notice", "made up"],
                    if wrong.contains(&"--to") { &[] } else { &["--to", "made.heights"] },
                ]
                .concat(),
            );
            assert_eq!(why.unwrap_err(), USAGE, "{wrong:?}");
        }
    }
}
