//! `heights`: makes the heights of the ground that ship out of NOAA's ETOPO 2022, or finer ones that
//! do not ship. Out of a picture of a part of the Earth, as the Copernicus DEM has one for every degree, it makes those of that
//! part, from the level on after the last one that ships.

use crate::areas::ship;
use atlas_assembler::{Cutout, Level, Picture};
use atlas_gate::{Heights, tiff};
use atlas_geo::cube::{ABOVE, BELOW, LEFT, RIGHT, Tile, to_unit};
use atlas_geo::heights::CELLS;
use atlas_geo::{Geodetic, geodetic_to_ecef};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

mod surveys;

/// What ships has cells of 12 km on its last level, in the middle of a face, and steps of 20 m there. (One
/// level more would fit into three megabytes with steps of 192 m: `docs/parts/heights.md`.)
const LEVELS: u8 = 4;
const STEP: f64 = 20.0;
const SHIPS: &str = "assets/ground.heights";

/// So much of a picture's file is read to find out where its parts are.
const HEAD: u64 = 1 << 20;
/// So much memory may be taken to read one of them, or a file that was made. As much of the picture
/// stays in memory.
const LIMIT: usize = 64 << 20;

struct Options<'a> {
    check: bool,
    levels: u8,
    step: f64,
    to: &'a str,
    /// What has to be said about a part of the Earth to whoever sees it.
    notice: Option<&'a str>,
    picture: &'a str,
}

/// What is asked for, or `None` if that cannot be made out.
fn options<'a>(args: &[&'a str]) -> Option<Options<'a>> {
    let mut options = Options { check: false, levels: LEVELS, step: STEP, to: SHIPS, notice: None, picture: "" };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match *arg {
            "--check" => options.check = true,
            "--levels" => options.levels = args.next()?.parse().ok()?,
            "--step" => options.step = args.next()?.parse().ok()?,
            "--to" => options.to = args.next()?,
            "--notice" => options.notice = Some(args.next()?),
            picture if options.picture.is_empty() && !picture.starts_with("--") => options.picture = picture,
            _ => return None,
        }
    }
    // What ships is made in one way only.
    let other = options.levels != LEVELS || options.step != STEP || options.notice.is_some();
    (!options.picture.is_empty() && !(other && options.to == SHIPS)).then_some(options)
}

pub fn command(root: &Path, args: &[&str]) -> Result<(), String> {
    if args.contains(&"--survey") {
        return surveys::command(root, args);
    }
    let options = options(args).ok_or(
        "usage: cargo run --release -p xtask -- heights [--check] [--levels N --step METRES --to FILE] <ETOPO_2022_v1_60s_N90W180_surface.tif>\n\
         or, for a part of the Earth: heights --levels N --step METRES --to FILE --notice TEXT <picture.tif>, where TEXT says whose heights they are,\n\
         or that with surveys in it: heights --survey FILE_OR_FOLDER ...",
    )?;
    let name = |why: String| format!("heights: {why}");
    let path = Path::new(options.picture);
    let mut file = File::open(path).map_err(|e| name(format!("{}: {e}", path.display())))?;
    let size = file.metadata().map_err(|e| name(e.to_string()))?.len();
    let picture = tiff::Picture::new(&part(&mut file, 0..size.min(HEAD)).map_err(name)?, size, LIMIT);
    let picture = picture.map_err(|refused| name(format!("{}: {refused}", path.display())))?;
    if let Some(notice) = options.notice {
        let (made, levels) = of_a_part(root, &options, &mut file, &picture, notice).map_err(name)?;
        say(LEVELS, &levels);
        return finished(root, &options, &made, &path.file_name().unwrap_or_default().to_string_lossy());
    }
    let per_degree = picture.whole_earth().ok_or("heights: a picture that is not of the whole Earth")?;
    println!("heights: {} x {} cells, {per_degree} to a degree, in {} parts", picture.columns, picture.rows, picture.tiles());

    let mut room = tiff::Room::default();
    let mut read = |i: usize| {
        let bytes = part(&mut file, picture.range(i))?;
        picture.read(i, &bytes, &mut room).map(|cells| cells.heights.to_vec()).map_err(|refused| refused.to_string())
    };
    let cells = Picture { per_degree, side: picture.side, kept: LIMIT, part: &mut read };
    let (made, levels) = atlas_assembler::heights(cells, options.levels, options.step).map_err(name)?;
    say(0, &levels);
    finished(root, &options, &made, &path.file_name().unwrap_or_default().to_string_lossy())
}

/// What became of every level.
fn say(first: u8, levels: &[Level]) {
    for (level, of) in (first..).zip(levels) {
        println!(
            "heights: level {level}: {} tiles in {} bytes, {:.2} bits for a cell; from {:.1} m to {:.1} m; none is off its average by more than {} m, and the ground is up to {} m away",
            of.tiles,
            of.bytes,
            8.0 * of.bytes as f64 / (of.tiles * CELLS * CELLS) as f64,
            of.lowest,
            of.highest,
            0.5 * of.step,
            of.off
        );
    }
}

/// Finer heights of the part of the Earth that a picture is of. Beside it the ground is the one that ships.
fn of_a_part(
    root: &Path,
    options: &Options<'_>,
    file: &mut File,
    picture: &tiff::Picture,
    notice: &str,
) -> Result<(Vec<u8>, Vec<Level>), String> {
    let [columns, rows] = [picture.columns, picture.rows].map(|cells| cells as usize);
    if picture.whole_earth().is_some() || 4 * columns * rows > LIMIT {
        return Err("a picture of more than a part of the Earth, and of that all is in memory at once".into());
    }
    println!("heights: {columns} x {rows} cells, {:?} to a degree, from {:?} degrees on", picture.per_degree, picture.centre(0, 0));
    let (mut heights, mut room) = (vec![0.0; columns * rows], tiff::Room::default());
    for i in 0..picture.tiles() {
        let bytes = part(file, picture.range(i))?;
        let cells = picture.read(i, &bytes, &mut room).map_err(|refused| refused.to_string())?;
        for (row, of_row) in cells.heights.chunks(cells.columns as usize).enumerate() {
            let at = (cells.row as usize + row) * columns + cells.column as usize;
            heights[at..at + of_row.len()].copy_from_slice(of_row);
        }
    }
    let (ships, coarse) = what_ships(root)?;
    let mut way = coarse.way(&ships);
    let mut around = |s| {
        let (tile, [x, y]) = Tile::seen(s, LEVELS - 1);
        Ok(way.to(tile).map_err(|refused| format!("{SHIPS}: {refused}"))?.ground(x, y))
    };
    let highest = (0..heights.len()).max_by(|a, b| heights[*a].total_cmp(&heights[*b])).unwrap_or(0);
    let cutout = Cutout { first: picture.centre(0, 0), per_degree: picture.per_degree, columns, heights };
    let last = options.levels.checked_sub(1).map(|more| LEVELS + more).ok_or("no levels")?;
    let (made, levels) = atlas_assembler::heights_of_a_part(&cutout, &mut around, [LEVELS, last], options.step, notice)?;

    // What becomes of the highest place that the picture has.
    let [lon, lat] = picture.centre((highest % columns) as u32, (highest / columns) as u32);
    let summit = to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0)));
    let own = Heights::new(&made, made.len() as u64, LIMIT).map_err(|refused| format!("what was made is refused: {refused}"))?;
    let mut way = own.way(&made);
    for level in LEVELS..=last {
        let (tile, [x, y]) = Tile::seen(summit, level);
        let there = way.to(tile).map_err(|refused| refused.to_string())?.ground(x, y);
        println!(
            "heights: the highest place of the picture has {:.1} m, at {lat:.4}, {lon:.4}; level {level} has {there:.1} m there, and says up to {} m",
            cutout.heights[highest],
            own.bounds(tile).map_err(|refused| refused.to_string())?.highest
        );
    }
    Ok((made, levels))
}

/// The file with the heights of the whole Earth, and what it begins with.
fn what_ships(root: &Path) -> Result<(Vec<u8>, Heights), String> {
    let ships = std::fs::read(root.join(SHIPS)).map_err(|e| format!("{SHIPS}: {e}"))?;
    let coarse = Heights::new(&ships, ships.len() as u64, LIMIT).map_err(|refused| format!("{SHIPS}: {refused}"))?;
    Ok((ships, coarse))
}

/// Puts a file where it is wanted, or compares it with what is there, but only if it is right.
fn finished(root: &Path, options: &Options<'_>, made: &[u8], source: &str) -> Result<(), String> {
    let borders = proved(made).map_err(|why| format!("heights: {why}"))?;
    println!("heights: all tiles are read as they were written, and on {borders} borders both neighbours have the same");
    ship(root, "heights", options.to, made, options.check, &[source])
}

fn part(file: &mut File, range: Range<u64>) -> Result<Vec<u8>, String> {
    let mut bytes = vec![0; (range.end - range.start) as usize];
    file.seek(SeekFrom::Start(range.start)).and_then(|_| file.read_exact(&mut bytes)).map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// Reads every tile as the engine will, and compares what neighbours have on their border. Says how
/// many borders there are. (In a part of the Earth not every tile has neighbours on all sides.)
fn proved(file: &[u8]) -> Result<usize, String> {
    let refused = |refused: atlas_gate::Refused| format!("what was made is refused: {refused}");
    let heights = Heights::new(file, file.len() as u64, LIMIT).map_err(refused)?;
    let mut way = heights.way(file);
    let mut borders = 0;
    for level in heights.first_level()..heights.levels() {
        let mut sides: HashMap<Tile, Vec<Vec<i32>>> = HashMap::new();
        for tile in heights.tiles(level) {
            let rows = way.to(tile).map_err(refused)?.rows();
            let side = |side: u8| -> Vec<i32> {
                match side {
                    RIGHT => rows.iter().map(|row| row[CELLS]).collect(),
                    LEFT => rows.iter().map(|row| row[0]).collect(),
                    ABOVE => rows[CELLS].to_vec(),
                    _ => rows[0].to_vec(),
                }
            };
            sides.insert(tile, [RIGHT, LEFT, ABOVE, BELOW].map(side).to_vec());
        }
        for tile in heights.tiles(level) {
            for side in [RIGHT, LEFT, ABOVE, BELOW] {
                let (other, back) = tile.beside(side);
                let Some(others) = sides.get(&other) else {
                    if heights.notice().is_some() {
                        continue;
                    }
                    return Err(format!("{other:?} is not there"));
                };
                if sides[&tile][usize::from(side)] != others[usize::from(back)] {
                    return Err(format!("{tile:?} and {other:?} do not have the same heights on their border"));
                }
                borders += 1;
            }
        }
    }
    // Each was looked at from both sides.
    Ok(borders / 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::areas::tests::Folder;
    use std::fs;

    /// A picture in one part, a height for every degree from 180 degrees west and 90 degrees north
    /// on, as NOAA writes them. (`crates/atlas_gate/tests/tiff.rs` is about what else can be in one.)
    fn picture(columns: usize, height: impl Fn(usize, usize) -> f32) -> Vec<u8> {
        const SIDE: usize = 368;
        let mut bytes = Vec::new();
        for row in 0..SIDE {
            let there = |column: usize| if column < columns && row < 180 { height(column, row) } else { 0.0 };
            let of_row: Vec<[u8; 4]> = (0..SIDE).map(|column| there(column).to_be_bytes()).collect();
            let planes: Vec<u8> = (0..4).flat_map(|i| of_row.iter().map(move |bytes| bytes[i])).collect();
            bytes.extend((0..planes.len()).map(|i| planes[i].wrapping_sub(if i > 0 { planes[i - 1] } else { 0 })));
        }
        let mut tile = vec![0x78, 0x01];
        for (i, part) in bytes.chunks(65_535).enumerate() {
            tile.push(u8::from((i + 1) * 65_535 >= bytes.len()));
            tile.extend([part.len() as u16, !(part.len() as u16)].map(u16::to_le_bytes).concat());
            tile.extend(part);
        }
        let sums = bytes.iter().fold([1u32, 0], |[a, b], byte| [(a + u32::from(*byte)) % 65_521, (b + a + u32::from(*byte)) % 65_521]);
        tile.extend((sums[1] << 16 | sums[0]).to_be_bytes());

        let floats = |numbers: &[f64]| numbers.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
        let (scale, tie) = (floats(&[1.0, 1.0, 1.0]), floats(&[0.0, 0.0, 0.0, -180.0, 90.0, 0.0]));
        let keys = [1u16, 1, 1, 4, 1024, 0, 1, 2, 1025, 0, 1, 1, 2048, 0, 1, 4326, 4096, 0, 1, 3855].map(u16::to_le_bytes).concat();
        let end = 8 + 2 + 12 * 15 + 4;
        let behind = end + scale.len() + tie.len() + keys.len();
        let mut out = b"II*\0\x08\0\0\0\x0f\0".to_vec();
        for (tag, kind, count, number) in [
            (256, 3u16, 1, columns),
            (257, 3, 1, 180),
            (258, 3, 1, 32),
            (259, 3, 1, 8),
            (277, 3, 1, 1),
            (284, 3, 1, 1),
            (317, 3, 1, 3),
            (322, 3, 1, SIDE),
            (323, 3, 1, SIDE),
            (324, 4, 1, behind),
            (325, 4, 1, tile.len()),
            (339, 3, 1, 3),
            (33_550, 12, 3, end),
            (33_922, 12, 6, end + scale.len()),
            (34_735, 3, 20, end + scale.len() + tie.len()),
        ] {
            out.extend([tag, kind].map(u16::to_le_bytes).concat());
            out.extend([count, number as u32].map(u32::to_le_bytes).concat());
        }
        out.extend([0; 4]);
        out.extend([scale, tie, keys, tile].concat());
        out
    }

    impl Folder {
        /// Makes heights of a picture, or `--check`s them.
        fn heights(&self, options: &[&str], picture: &[u8]) -> Result<Vec<u8>, String> {
            let path = self.0.join("ground.tif");
            fs::create_dir_all(&self.0).unwrap();
            fs::write(&path, picture).unwrap();
            let other = ["--levels", "1", "--step", "5", "--to", "made/ground.heights"];
            command(&self.0, &[options, &other, &[path.to_str().unwrap()]].concat())?;
            Ok(fs::read(self.0.join("made/ground.heights")).unwrap())
        }
    }

    fn hills(column: usize, row: usize) -> f32 {
        (column * 37 % 1000 + row * 101 % 700) as f32
    }

    #[test]
    fn heights_are_proved_to_be_made_of_a_picture() {
        let folder = Folder::new();
        let made = folder.heights(&[], &picture(360, hills)).unwrap();
        assert_eq!(folder.heights(&["--check"], &picture(360, hills)).unwrap(), made);
        let why = folder.heights(&["--check"], &picture(360, |column, row| hills(column, row) + 5.0)).unwrap_err();
        assert!(why.contains("made/ground.heights is not what is made of ground.tif"), "{why}");
        // Nor does it write then.
        assert_eq!(folder.heights(&["--check"], &picture(360, hills)).unwrap(), made);
        // Of a part of the Earth there are no tiles.
        let why = folder.heights(&[], &picture(359, hills)).unwrap_err();
        assert_eq!(why, "heights: a picture that is not of the whole Earth");
        let why = folder.heights(&[], &picture(360, |_, row| if row == 90 { -99_999.0 } else { 0.0 })).unwrap_err();
        assert!(why.contains("a height that no ground has"), "{why}");
    }

    #[test]
    fn what_ships_is_made_in_one_way() {
        let ships = options(&["any.tif"]).unwrap();
        assert_eq!((ships.levels, ships.step, ships.to, ships.picture, ships.check), (4, 20.0, "assets/ground.heights", "any.tif", false));
        assert!(options(&["--check", "any.tif"]).unwrap().check);
        let other = options(&["--levels", "7", "--step", "0.5", "--to", "other", "any.tif"]).unwrap();
        assert_eq!((other.levels, other.step, other.to), (7, 0.5, "other"));
        for wrong in [
            &[][..],
            &["--check"],
            &["any.tif", "other.tif"],
            &["any.tif", "--levels"],
            &["--levels", "many", "--to", "other", "any.tif"],
            &["--all", "any.tif"],
            // With other settings something else has to be written.
            &["--levels", "3", "any.tif"],
            &["--step", "10", "any.tif"],
            &["--levels", "3", "--to", "assets/ground.heights", "any.tif"],
        ] {
            assert!(options(wrong).is_none(), "{wrong:?}");
            assert!(command(Path::new(""), wrong).unwrap_err().starts_with("usage: "));
        }
    }

    /// A file with two of its so many tiles exchanged.
    fn exchanged(file: &[u8], tiles: usize, [one, other]: [usize; 2]) -> Vec<u8> {
        let beginning = Heights::beginning(file, LIMIT).unwrap();
        let entries = beginning - 4 - 12 * tiles;
        let mut at = beginning;
        let part = |entry: &[u8]| {
            at += usize::from(u16::from_le_bytes([entry[0], entry[1]]));
            (entry.to_vec(), file[at - usize::from(u16::from_le_bytes([entry[0], entry[1]]))..at].to_vec())
        };
        let mut all: Vec<(Vec<u8>, Vec<u8>)> = file[entries..beginning - 4].chunks(12).map(part).collect();
        all.swap(one, other);
        let (entry, bytes): (Vec<Vec<u8>>, Vec<Vec<u8>>) = all.into_iter().unzip();
        let mut out = [&file[..entries], &entry.concat()].concat();
        let bit = |sum: u32, _| if sum & 1 == 1 { sum >> 1 ^ 0xedb8_8320 } else { sum >> 1 };
        let sum = !out.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), bit));
        out.extend(sum.to_le_bytes());
        out.extend(bytes.concat());
        assert_eq!(out.len(), file.len());
        out
    }

    /// The assembler makes none. So here are some: tiles that are not where they should be.
    #[test]
    fn a_crack_between_tiles_is_noticed() {
        let folder = Folder::new();
        let made = folder.heights(&[], &picture(360, hills)).unwrap();
        // Twelve borders of the cube.
        assert_eq!(proved(&made), Ok(12));
        let mut faces = exchanged(&made, 6, [0, 3]);
        let crack = "do not have the same heights on their border";
        let why = proved(&faces).unwrap_err();
        assert!(why.ends_with(crack), "{why}");

        // A hill that is too low for the steps of the first level: there everything is flat. On the second
        // one the upper left quarter of a face, which has a half of it, is exchanged with the lower left.
        // (It stands on a plain of 400 m, and stood on the level of the sea before. There it is not flat any more, for land stays land,
        // however low it is.)
        let on_it = |i: usize| (100..170).contains(&(i / 720)) && (320..400).contains(&(i % 720));
        let mut part = |_| Ok((0..720 * 360).map(|i| if on_it(i) { 480.0 } else { 400.0 }).collect());
        let hill = Picture { per_degree: 2, side: 720, kept: LIMIT, part: &mut part };
        let (made, levels) = atlas_assembler::heights(hill, 2, 100.0).unwrap();
        assert!([levels[0].lowest, levels[0].highest] == [400.0; 2] && levels[1].highest >= 500.0);
        // Those of the cube, twice as many on the second level, and four inside of each face.
        assert_eq!(proved(&made), Ok(12 + 24 + 24));
        let quarters = exchanged(&made, 30, [6, 8]);
        let why = proved(&quarters).unwrap_err();
        assert!(why.contains("level: 1") && why.ends_with(crack), "{why}");

        // Such a file goes nowhere, and one that is right goes where it should.
        let options = Options { check: false, levels: 2, step: 100.0, to: "made/two.heights", notice: None, picture: "" };
        let there = || fs::read(folder.0.join(options.to)).ok();
        assert_eq!(finished(&folder.0, &options, &quarters, "a hill"), Err(format!("heights: {why}")));
        assert_eq!(there(), None);
        assert_eq!(finished(&folder.0, &options, &made, "a hill"), Ok(()));
        assert_eq!(there(), Some(made));
        // Nor is anything else let in that the engine would refuse.
        let last = faces.len() - 1;
        faces[last] ^= 1;
        assert!(proved(&faces).unwrap_err().starts_with("what was made is refused"));
    }
}
