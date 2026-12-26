//! `photos`: makes tiles out of photos of the ground, and says what is in such a file.

use atlas_assembler::{PhotoAbout, PhotoLevel, PhotoSources, photos};
use atlas_gate::tiff::{Photo, Room};
use atlas_gate::{PhotoWay, Photos, UnpackedPhoto};
use atlas_geo::cube::{FACES, Tile};
use atlas_geo::photo::{BLOCK, CORNERS, Cells, HEM, SIDE};
use std::collections::HashMap;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::time::Instant;

/// In 16ths of one of the 255 steps that a colour has.
const STEP: u16 = 160;
/// How much of the light in one of swisstopo's photos counts as what the ground gives back (`docs/parts/photos.md`).
const LIGHT: f64 = 0.584;
/// So much memory may be taken for a part of a photo.
const LIMIT: usize = 16 << 20;
/// More cells all pictures together may not have. Each takes 8 bytes while a file is made: its light is 6, and the copies in coarser cells are a third as
/// much again. So these are 4.3 GB, and more than that few machines can spare. 120 squares of 1 km in cells of 2 m and four in cells of
/// 10 cm have 430 million, and fit into it.
const MOST_CELLS: u64 = 1 << 29;

struct Options<'a> {
    /// A file is made, or one that is there is read.
    make: bool,
    file: &'a str,
    name: &'a str,
    when: &'a str,
    /// Whose photos they are, as whoever has them wants it to be said. Nobody else can know that, so nothing stands for it if it is not said.
    notice: &'a str,
    step: u16,
    pictures: Vec<&'a str>,
}

/// What is asked for, or `None` if that cannot be made out.
fn options<'a>(args: &[&'a str]) -> Option<Options<'a>> {
    let mut options = Options { make: true, file: "", name: "", when: "", notice: "", step: STEP, pictures: Vec::new() };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match *arg {
            "--to" | "--of" if options.file.is_empty() => (options.make, options.file) = (*arg == "--to", args.next()?),
            "--name" => options.name = args.next()?,
            "--when" => options.when = args.next()?,
            "--notice" => options.notice = args.next()?,
            "--step" => options.step = args.next()?.parse().ok()?,
            picture if !picture.starts_with("--") => options.pictures.push(picture),
            _ => return None,
        }
    }
    // All of this is needed to make one, and none of it to read one.
    let is_said = [options.name, options.when, options.notice].map(|text| !text.is_empty());
    let is_right = is_said == [options.make; 3] && options.pictures.is_empty() != options.make;
    (!options.file.is_empty() && is_right).then_some(options)
}

pub fn command(args: &[&str]) -> Result<(), String> {
    let options = options(args).ok_or(
        "usage: cargo run --release -p xtask -- photos --to FILE --name PLACE --when DAY --notice TEXT [--step N] <swissimage-dop10_...tif>...,\n\
         \x20      where TEXT says whose photos they are\n\
         \x20      cargo run --release -p xtask -- photos --of FILE",
    )?;
    let named = |why: String| format!("photos: {why}");
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    if options.make {
        let start = Instant::now();
        // Before any of them is unpacked.
        let mut cells = 0;
        for path in &options.pictures {
            let (_, photo) = opened(Path::new(path)).map_err(|why| named(format!("{path}: {why}")))?;
            cells += u64::from(photo.columns) * u64::from(photo.rows);
            if cells > MOST_CELLS {
                let [cells, most] = [cells, MOST_CELLS].map(|cells| cells.div_ceil(1_000_000));
                return Err(named(format!(
                    "{path}: with this one the pictures have {cells} million cells together, and more than {most} million do not fit into memory"
                )));
            }
        }
        let mut sources = PhotoSources::default();
        for path in &options.pictures {
            add(&mut sources, Path::new(path)).map_err(|why| named(format!("{path}: {why}")))?;
        }
        println!("photos: {} pictures, read in {:.1} s", options.pictures.len(), start.elapsed().as_secs_f64());
        let start = Instant::now();
        let about = PhotoAbout { name: options.name, when: options.when, notice: options.notice };
        let (made, levels) = photos(sources, about, [options.step; 2], threads).map_err(named)?;
        for (number, level) in levels.iter().enumerate().filter(|(_, level)| level.tiles > 0) {
            println!("photos: level {number}: {}", said(level));
        }
        println!("photos: {} bytes, made in {:.1} s on {threads} threads", made.len(), start.elapsed().as_secs_f64());
        proved(&made).map_err(named)?;
        fs::write(options.file, made).map_err(|e| named(format!("{}: {e}", options.file)))?;
        println!("photos: wrote {}", options.file);
    }
    let file = fs::read(options.file).map_err(|e| named(format!("{}: {e}", options.file)))?;
    let head = Photos::new(&file[..file.len().min(Photos::FIRST)], file.len() as u64).map_err(|refused| named(refused.to_string()))?;
    let [low, high] = head.frame().map(|place| [place.lat(), place.lon()].map(|steps| f64::from(steps) * 1e-7));
    println!(
        "photos: {}, {}, {}: {:.4} to {:.4} degrees north, {:.4} to {:.4} east, {} levels, {} bytes",
        head.name(),
        head.when(),
        head.notice(),
        low[0],
        high[0],
        low[1],
        high[1],
        head.levels(),
        head.bytes()
    );
    let proof = proved(&file).map_err(named)?;
    println!(
        "photos: all {} blocks are read, and at {} borders both neighbours have the same; one takes {:.1} ms to unpack on average, half of them {:.1} at most, the longest {:.1}",
        proof.blocks, proof.borders, proof.mean, proof.median, proof.most
    );
    Ok(())
}

fn said(level: &PhotoLevel) -> String {
    if level.cells == 0 {
        return format!("{} tiles, {} of them with photos, {} bytes", level.tiles, level.photos, level.bytes);
    }
    format!(
        "{} tiles, {} of them with photos, {} bytes, {:.0} each; {:.2} bits for a cell that is shown, colours are off by {:.2} of 255 ({:.1} dB)",
        level.tiles,
        level.photos,
        level.bytes,
        level.bytes as f64 / level.tiles as f64,
        8.0 * level.bytes as f64 / level.cells as f64,
        level.off,
        20.0 * (255.0 / level.off.max(1e-9)).log10()
    )
}

/// One of swisstopo's photos, and what it says of itself.
fn opened(path: &Path) -> Result<(Vec<u8>, Photo), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let photo = Photo::new(&bytes, bytes.len() as u64, LIMIT).map_err(|refused| refused.to_string())?;
    Ok((bytes, photo))
}

/// Takes the light out of it.
fn add(sources: &mut PhotoSources, path: &Path) -> Result<(), String> {
    let (bytes, photo) = opened(path)?;
    let light: Vec<u16> = (0..=255).map(light).collect();
    let mut room = Room::default();
    for tile in 0..photo.tiles() {
        let range = photo.range(tile);
        let shown = photo.read(tile, &bytes[range.start as usize..range.end as usize], &mut room).map_err(|refused| refused.to_string())?;
        let cells: Vec<[u16; 3]> = shown.colours.iter().map(|colour| colour.map(|part| light[usize::from(part)])).collect();
        let corner = [photo.corner[0] + f64::from(shown.column) * photo.cell, photo.corner[1] - f64::from(shown.row) * photo.cell];
        sources.add(photo.plane, photo.cell, corner, shown.columns as usize, &cells)?;
    }
    Ok(())
}

/// The light that a number in a photo stands for.
fn light(part: u8) -> u16 {
    let part = f64::from(part) / 255.0;
    let light = if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) };
    (65_534.0 * LIGHT * light).round() as u16
}

/// What was found when every tile was read as the engine will.
#[derive(Debug, Default)]
struct Proof {
    blocks: usize,
    borders: usize,
    /// How long a block took, in milliseconds.
    mean: f64,
    median: f64,
    most: f64,
}

/// What two tiles have in common on one side: the colours of eight rows or columns, and the corners of their blocks.
type Strip = (Vec<[u8; 3]>, Vec<bool>);

/// The strips to the left, to the right, below and above.
fn strips(cells: &Cells) -> [Strip; 4] {
    let end = (SIDE - 2 * HEM) / BLOCK;
    [(0, true), (end, true), (0, false), (end, false)].map(|(first, upright)| {
        let on = |across: usize, along: usize| if upright { (across, along) } else { (along, across) };
        let colours = (0..SIDE).flat_map(|along| (first * BLOCK..(first + 1) * BLOCK).map(move |across| on(across, along)));
        let corners = (0..CORNERS).flat_map(|along| (first..first + 2).map(move |across| on(across, along)));
        (colours.map(|(x, y)| cells.colour(x, y)).collect(), corners.map(|(x, y)| cells.corner(x, y)).collect())
    })
}

/// Reads all of a file, and compares what neighbours have in common. The file may be somebody else's: it takes no more time and memory than what is
/// in it is worth.
fn proved(file: &[u8]) -> Result<Proof, String> {
    let head = Photos::new(file, file.len() as u64).map_err(|refused| refused.to_string())?;
    let mut way = PhotoWay::new(&head, file);
    let (mut proof, mut spent) = (Proof::default(), Vec::new());
    // How long all blocks are that were read, one after the other.
    let mut read = 0;
    // A strip has 6 KB, and a tile can stand in ten bytes. So of what neighbours have to agree about 64 bits are kept.
    let short = |strip: Strip| {
        let mut sum = DefaultHasher::new();
        strip.hash(&mut sum);
        sum.finish()
    };
    let mut tiles: Vec<Tile> = (0..FACES).map(Tile::whole).collect();
    while !tiles.is_empty() {
        let (mut next, mut known) = (Vec::new(), HashMap::new());
        for tile in tiles {
            // (Those that it is in are read before it is timed.)
            let above = tile.within().map(|(above, _)| way.to(above)).transpose().map_err(|refused| refused.to_string())?.flatten();
            let Some(place) = head.place(tile, above).map_err(|refused| refused.to_string())? else { continue };
            // Whoever makes a file names each block once. Where all quarters are the same one 5 KB are more tiles than anybody can count.
            read += place.range().end - place.range().start;
            if read > file.len() as u64 {
                return Err(format!(
                    "{tile:?}: a file that names the same blocks again and again: they are longer together than all of it"
                ));
            }
            let start = Instant::now();
            let found: Option<&UnpackedPhoto> = way.to(tile).map_err(|refused| format!("{tile:?}: {refused}"))?;
            let time = start.elapsed().as_secs_f64() * 1e3;
            let Some(found) = found else { continue };
            proof.blocks += 1;
            next.extend((0..4).filter(|i| found.quarters()[*i as usize]).map(|i| tile.quarter(i)));
            if let Some(cells) = found.cells().filter(|cells| cells.is_some()) {
                spent.push(time);
                known.insert(tile, strips(cells).map(short));
            }
        }
        for (tile, own) in &known {
            for (other, sides) in [(Tile { x: tile.x + 1, ..*tile }, [1, 0]), (Tile { y: tile.y + 1, ..*tile }, [3, 2])] {
                let Some(theirs) = known.get(&other) else { continue };
                if own[sides[0]] != theirs[sides[1]] {
                    return Err(format!("{tile:?} and {other:?} do not agree about their border"));
                }
                proof.borders += 1;
            }
        }
        tiles = next;
    }
    spent.sort_by(f64::total_cmp);
    proof.mean = spent.iter().sum::<f64>() / spent.len().max(1) as f64;
    proof.median = spent.get(spent.len() / 2).copied().unwrap_or(0.0);
    proof.most = spent.last().copied().unwrap_or(0.0);
    Ok(proof)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::areas::tests::Folder;
    use atlas_assembler::from_plane;
    use atlas_gate::tiff::Plane;
    use atlas_geo::cube::to_unit;
    use atlas_geo::geodetic_to_ecef;
    use atlas_geo::photo::PLACES;

    /// Cells along a side of a tile of a photo here.
    const CELLS: usize = 128;

    /// A photo of one tile.
    fn photo(corner: [f64; 2], grey: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        photo_of([1, 1], corner, grey)
    }

    /// A photo as swisstopo writes them, in cells of 10 m, with one grey for each block of 8 x 8 cells, and with so many tiles to the right and down.
    /// `corner` is the north-west. (`crates/atlas_gate/tests/photo.rs` is about what else can be in one.)
    fn photo_of(tiles: [usize; 2], corner: [f64; 2], grey: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        let part = |what: u8, bytes: &[u8]| [&[0xff, what], &(bytes.len() as u16 + 2).to_be_bytes()[..], bytes].concat();
        let stream = |inside: &[u8]| [&[0xff, 0xd8], inside, &[0xff, 0xd9]].concat();
        // Waves in steps of 1. Codes: four digits for how many a number has, and one for a block that has nothing but its first wave.
        let steps = |number: u8| part(0xdb, &[&[number][..], &[1; 64]].concat());
        let four = [&[0, 0, 0, 12][..], &[0; 12], &(0..12).collect::<Vec<u8>>()].concat();
        let one = [&[1][..], &[0; 16]].concat();
        let codes = |kind: u8, codes: &[u8]| part(0xc4, &[&[kind], codes].concat());
        let tables = stream(&[steps(0), steps(1), codes(0, &four), codes(0x10, &one), codes(1, &four), codes(0x11, &one)].concat());

        let of_tile = |tile: usize| {
            let first = [tile % tiles[0], tile / tiles[0]].map(|tile| tile * CELLS / 8);
            let (mut bits, mut before) = (String::new(), 0i32);
            for block in 0..(CELLS / 8) * (CELLS / 8) {
                let wave = 8 * (i32::from(grey(first[0] + block % (CELLS / 8), first[1] + block / (CELLS / 8))) - 128);
                let more = wave - before;
                before = wave;
                let long = 32 - more.unsigned_abs().leading_zeros() as usize;
                bits += &format!("{long:04b}");
                if long > 0 {
                    bits += &format!("{:0long$b}", if more < 0 { more + (1 << long) - 1 } else { more });
                }
                // Nothing else, and no colour.
                bits += "0 0000 0 0000 0".replace(' ', "").as_str();
            }
            bits += &"1".repeat(bits.len().next_multiple_of(8) - bits.len());
            let bytes = bits.as_bytes().chunks(8).map(|byte| byte.iter().fold(0u8, |all, bit| all << 1 | (bit - b'0')));
            let cells: Vec<u8> = bytes.flat_map(|byte| if byte == 0xff { vec![0xff, 0] } else { vec![byte] }).collect();
            let side = [0, CELLS as u8];
            let shape = part(0xc0, &[&[8][..], &side, &side, &[3, 1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1]].concat());
            stream(&[shape, part(0xda, &[3, 1, 0, 2, 0x11, 3, 0x11, 0, 63, 0]), cells].concat())
        };
        written(tiles, CELLS, corner, tables, &(0..tiles[0] * tiles[1]).map(of_tile).collect::<Vec<_>>())
    }

    /// The file of a photo whose tiles have so many cells along a side, and are these streams.
    fn written(tiles: [usize; 2], side: usize, corner: [f64; 2], tables: Vec<u8>, streams: &[Vec<u8>]) -> Vec<u8> {
        let words = |numbers: &[u16]| numbers.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
        let longs = |numbers: &[u32]| numbers.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
        let floats = |numbers: &[f64]| numbers.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
        let sizes: Vec<u32> = streams.iter().map(|stream| stream.len() as u32).collect();
        let mut tags = vec![
            (256u16, 3u16, words(&[(tiles[0] * side) as u16])),
            (257, 3, words(&[(tiles[1] * side) as u16])),
            (258, 3, words(&[8, 8, 8])),
            (259, 3, words(&[7])),
            (262, 3, words(&[6])),
            (277, 3, words(&[3])),
            (284, 3, words(&[1])),
            (322, 3, words(&[side as u16])),
            (323, 3, words(&[side as u16])),
            (324, 4, vec![0; 4 * streams.len()]),
            (325, 4, longs(&sizes)),
            (339, 3, words(&[1, 1, 1])),
            (347, 7, tables),
            (530, 3, words(&[1, 1])),
            (532, 5, longs(&[0, 1, 255, 1, 128, 1, 255, 1, 128, 1, 255, 1])),
            (33_550, 12, floats(&[10.0, 10.0, 0.0])),
            (33_922, 12, floats(&[0.0, 0.0, 0.0, corner[0], corner[1], 0.0])),
            (34_735, 3, words(&[1, 1, 0, 4, 1024, 0, 1, 1, 1025, 0, 1, 1, 3072, 0, 1, 2056, 3076, 0, 1, 9001])),
        ];
        let end = 10 + 12 * tags.len() + 4;
        let behind: usize = tags.iter().map(|(_, _, bytes)| bytes.len()).filter(|long| *long > 4).sum();
        let at = |tile: usize| (end + behind) as u32 + sizes[..tile].iter().sum::<u32>();
        tags[9].2 = longs(&(0..streams.len()).map(at).collect::<Vec<_>>());
        let (mut out, mut rest) = ([&b"II*\0\x08\0\0\0"[..], &words(&[tags.len() as u16])].concat(), Vec::new());
        for (tag, kind, bytes) in tags {
            let one = [1, 1, 1, 2, 4, 8, 1, 1][usize::from(kind).min(7)].max(if kind == 12 { 8 } else { 1 });
            out.extend(words(&[tag, kind]));
            out.extend(longs(&[(bytes.len() / one) as u32]));
            if bytes.len() > 4 {
                out.extend(longs(&[(end + rest.len()) as u32]));
                rest.extend(bytes);
            } else {
                out.extend(&bytes);
                out.resize(out.len() + 4 - bytes.len(), 0);
            }
        }
        [out, vec![0; 4], rest, streams.concat()].concat()
    }

    /// What was written, or why nothing was.
    fn made(folder: &Folder, options: &[&str], photos: &[Vec<u8>]) -> Result<Vec<u8>, String> {
        fs::create_dir_all(&folder.0).unwrap();
        let to = folder.0.join("made.photos");
        let _ = fs::remove_file(&to);
        let paths: Vec<String> = (0..photos.len()).map(|i| folder.0.join(format!("{i}.tif")).to_str().unwrap().to_string()).collect();
        paths.iter().zip(photos).for_each(|(path, photo)| fs::write(path, photo).unwrap());
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        let done = command(&[&["--to", to.to_str().unwrap()], options, &paths[..]].concat());
        assert_eq!(done.is_ok(), to.exists(), "nothing is written if anything is wrong");
        done.map(|()| fs::read(to).unwrap())
    }

    const SAYS: [&str; 6] = ["--name", "Nowhere", "--when", "2023", "--notice", "©swisstopo"];
    const WEST: [f64; 2] = [2_620_000.0, 1_100_000.0];
    const EAST: [f64; 2] = [2_621_280.0, 1_100_000.0];

    /// The colour at a place on the plane, on the finest level. There has to be a photo.
    fn colour_at(file: &[u8], [east, north]: [f64; 2]) -> [u8; 3] {
        let photos = Photos::new(file, file.len() as u64).unwrap();
        let place = to_unit(geodetic_to_ecef(from_plane(Plane::Swiss, [east, north], 0.0)));
        let (tile, at) = Tile::seen(place, photos.levels() - 1);
        let mut way = PhotoWay::new(&photos, file);
        let cells = way.to(tile).unwrap().unwrap().cells().unwrap();
        let [x, y] = at.map(|at| (256.0 * at) as usize + HEM);
        assert_eq!(cells.share(x, y), 255);
        cells.colour(x, y)
    }

    /// Whether a colour is this grey of a photo: so bright that it gives back 0.584 of the light.
    #[track_caller]
    fn is_grey(colour: [u8; 3], grey: f64) {
        let right = 255.0 * (1.055 * (0.584 * ((grey / 255.0 + 0.055) / 1.055).powf(2.4)).powf(1.0 / 2.4) - 0.055);
        assert!(colour.iter().all(|part| (f64::from(*part) - right).abs() < 2.0), "{colour:?} and not {right}");
    }

    /// Two photos beside each other, light in the west and dark in the east.
    #[test]
    fn photos_are_put_together_as_light() {
        let folder = Folder::new();
        let file = made(&folder, &SAYS, &[photo(EAST, |_, _| 40), photo(WEST, |_, _| 220)]).unwrap();
        let photos = Photos::new(&file, file.len() as u64).unwrap();
        assert_eq!([photos.name(), photos.when(), photos.notice()], ["Nowhere", "2023", "©swisstopo"]);
        for (east, grey) in [(2_620_640.0, 220.0), (2_621_920.0, 40.0)] {
            is_grey(colour_at(&file, [east, 1_099_360.0]), grey);
        }
        // And read again it says the same.
        let path = folder.0.join("made.photos");
        command(&["--of", path.to_str().unwrap()]).unwrap();
        fs::write(&path, &file[..file.len() - 1]).unwrap();
        assert!(command(&["--of", path.to_str().unwrap()]).is_err());
    }

    /// Real photos have many tiles, in rows from the north to the south.
    #[test]
    fn the_tiles_of_a_photo_are_where_they_belong() {
        let folder = Folder::new();
        let greys = [[200, 60], [90, 230], [30, 150]];
        let of = |x: usize, y: usize| greys[y / (CELLS / 8)][x / (CELLS / 8)];
        let file = made(&folder, &SAYS, &[photo_of([2, 3], WEST, of)]).unwrap();
        for (row, column) in (0..3).flat_map(|row| [(row, 0), (row, 1)]) {
            // The middle of the tile, which is 1,280 m wide.
            let place = [WEST[0] + 1280.0 * (f64::from(column) + 0.5), WEST[1] - 1280.0 * (f64::from(row) + 0.5)];
            is_grey(colour_at(&file, place), f64::from(greys[row as usize][column as usize]));
        }
    }

    /// Whose photos they are is said by whoever has them, and by nobody else.
    #[test]
    fn nobody_is_named_whom_nobody_has_named() {
        let folder = Folder::new();
        let good = [photo(WEST, |x, y| (16 * x + y) as u8)];
        let why = made(&folder, &SAYS[..4], &good).unwrap_err();
        assert!(why.starts_with("usage") && why.contains("--notice TEXT"), "{why}");
        let file = made(&folder, &[&SAYS[..4], &["--notice", "a canton, 2023"]].concat(), &good).unwrap();
        assert_eq!(Photos::new(&file, file.len() as u64).unwrap().notice(), "a canton, 2023");
        assert!(!file.windows(9).any(|part| part == b"swisstopo"));
        let why = made(&folder, &[&SAYS[..4], &["--notice", " "]].concat(), &good).unwrap_err();
        assert!(why.contains("nothing that is seen"), "{why}");
    }

    /// Two photos of 314 million cells in 2 MB. One could be held, both together could not, and that is said before anything is unpacked.
    #[test]
    fn more_cells_than_can_be_held_are_refused() {
        let folder = Folder::new();
        // (Not one byte less may say that it is a tile of so many cells.)
        let tile = vec![0; 3 * 1024 * 1024 / 512];
        let large = written([20, 15], 1024, [2_500_000.0, 1_290_000.0], vec![0xff, 0xd8, 0xff, 0xd9], &vec![tile; 300]);
        let one = made(&folder, &SAYS, std::slice::from_ref(&large)).unwrap_err();
        assert!(one.contains("0.tif: ") && one.contains("something else than a JPEG stream"), "{one}");
        let both = made(&folder, &SAYS, &[large.clone(), large]).unwrap_err();
        assert!(both.contains("1.tif: with this one the pictures have 630 million cells together"), "{both}");
    }

    #[test]
    fn what_is_no_photo_is_named() {
        let folder = Folder::new();
        let good = photo(WEST, |x, y| (16 * x + y) as u8);
        assert!(made(&folder, &SAYS, std::slice::from_ref(&good)).is_ok());
        let why = made(&folder, &SAYS, &[good.clone(), good[..good.len() - 1].to_vec()]).unwrap_err();
        assert!(why.contains("1.tif: "), "{why}");
        assert!(
            made(&folder, &["--name", "a", "--when", "b", "--notice", "c", "--step", "0"], std::slice::from_ref(&good))
                .unwrap_err()
                .contains("steps")
        );
        // (Each has one thing wrong. So the credit, without which nothing is made any more, stands in all of them.)
        for wrong in [
            &["--notice", "c", "--name", "a"][..],
            &["--notice", "c", "--when", "b"],
            &["--notice", "c", "--name", "a", "--when", "b", "--steps", "3"],
            &["--notice", "c", "--name", "a", "--when", "b", "--step", "x"],
        ] {
            assert!(made(&folder, wrong, std::slice::from_ref(&good)).unwrap_err().starts_with("usage"), "{wrong:?}");
        }
        for wrong in [
            &[][..],
            &["--of"],
            &["--to", "a", "--name", "b", "--when", "c", "--notice", "d"],
            &["--of", "a", "b"],
            &["--of", "a", "--to", "b"],
        ] {
            assert!(command(wrong).unwrap_err().starts_with("usage"), "{wrong:?}");
        }
    }

    /// The proof compares what both have. Tiles of two files do not agree, and those of one do.
    #[test]
    fn borders_that_differ_are_seen() {
        let folder = Folder::new();
        let greys = [|x: usize, y: usize| (13 * x + 5 * y) as u8, |x: usize, y: usize| (255 - 13 * x - 3 * y) as u8];
        let files = greys.map(|grey| made(&folder, &SAYS, &[photo(WEST, grey), photo(EAST, grey)]).unwrap());
        assert!(files.iter().all(|file| proved(file).unwrap().borders > 0));
        let strips_of = |file: &[u8]| {
            let photos = Photos::new(file, file.len() as u64).unwrap();
            let (mut way, mut all) = (PhotoWay::new(&photos, file), HashMap::new());
            let mut tiles: Vec<Tile> = (0..FACES).map(Tile::whole).collect();
            while let Some(tile) = tiles.pop() {
                if let Some(found) = way.to(tile).unwrap() {
                    tiles.extend((0..4).filter(|i| found.quarters()[*i as usize]).map(|i| tile.quarter(i)));
                    all.extend(found.cells().filter(|cells| cells.is_some()).map(|cells| (tile, strips(cells))));
                }
            }
            all
        };
        let [one, other] = files.each_ref().map(|file| strips_of(file));
        let beside = one.iter().filter_map(|(tile, own)| {
            let next = Tile { x: tile.x + 1, ..*tile };
            Some((own, one.get(&next)?, other.get(&next)?))
        });
        let beside: Vec<_> = beside.collect();
        assert!(!beside.is_empty());
        assert!(beside.iter().all(|(own, same, _)| own[1] == same[0]) && beside.iter().any(|(own, _, other)| own[1] != other[0]));
    }

    fn crc32(data: &[u8]) -> u32 {
        !data.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), |sum, _| sum >> 1 ^ (0xedb8_8320 & (sum & 1).wrapping_neg())))
    }

    /// Where a file says what its faces are.
    fn faces_at(file: &[u8]) -> usize {
        39 + [33, 35, 37].map(|at| usize::from(u16::from_le_bytes([file[at], file[at + 1]]))).iter().sum::<usize>() + PLACES
    }

    /// The file with something else in the block of a tile, and with sums that fit all the way up to its beginning.
    fn changed(file: &[u8], tile: Tile, change: impl Fn(&mut [u8])) -> Vec<u8> {
        let photos = Photos::new(file, file.len() as u64).unwrap();
        let mut way = PhotoWay::new(&photos, file);
        let blocks: Vec<std::ops::Range<usize>> = (0..=tile.level)
            .map(|level| {
                let above = level.checked_sub(1).and_then(|level| way.to(tile.above(level)).unwrap());
                let range = photos.place(tile.above(level), above).unwrap().unwrap().range();
                range.start as usize..range.end as usize
            })
            .collect();
        let mut out = file.to_vec();
        change(&mut out[blocks[usize::from(tile.level)].clone()]);
        for level in (0..=tile.level).rev() {
            let sum = crc32(&out[blocks[usize::from(level)].clone()]);
            let (list, number) = match tile.above(level).within() {
                None => (faces_at(file), tile.face as usize),
                Some((_, quarter)) => (blocks[usize::from(level) - 1].start + 1, quarter as usize),
            };
            out[list + 5 + 7 * number + 3..][..4].copy_from_slice(&sum.to_le_bytes());
        }
        let end = faces_at(file) + 5 + 6 * 7;
        let sum = crc32(&out[..end]);
        out[end..end + 4].copy_from_slice(&sum.to_le_bytes());
        out
    }

    /// A file can be right in every byte, and two neighbours have other colours at their border all the same. That is what the proof is for.
    #[test]
    fn a_file_whose_neighbours_differ_is_not_written() {
        let folder = Folder::new();
        let grey = |x: usize, y: usize| (37 * x + 91 * y) as u8;
        let file = made(&folder, &SAYS, &[photo_of([2, 2], WEST, grey)]).unwrap();
        let borders = proved(&file).unwrap().borders;
        // A tile of the finest level that has one above it.
        let place = to_unit(geodetic_to_ecef(from_plane(Plane::Swiss, [WEST[0] + 1280.0, WEST[1] - 1280.0], 0.0)));
        let levels = Photos::new(&file, file.len() as u64).unwrap().levels();
        let (own, _) = Tile::seen(place, levels - 1);
        assert!(borders > 0);
        let cells_of = |file: &[u8], tile: Tile| {
            let photos = Photos::new(file, file.len() as u64).unwrap();
            let mut way = PhotoWay::new(&photos, file);
            way.to(tile).ok()??.cells().filter(|cells| cells.is_some()).cloned()
        };
        // How many cells of its uppermost rows are others than those of the lowest of the one above, if both are tiles.
        let differ = |file: &[u8], tile: Tile| {
            let (own, above) = (cells_of(file, tile)?, cells_of(file, Tile { y: tile.y + 1, ..tile })?);
            let all = (0..SIDE).flat_map(|x| (0..2 * HEM).map(move |y| (x, y)));
            Some(all.filter(|(x, y)| own.colour(*x, SIDE - 2 * HEM + y) != above.colour(*x, *y)).count())
        };
        let tile = [own, Tile { y: own.y - 1, ..own }].into_iter().find(|tile| differ(&file, *tile).is_some()).unwrap();
        assert_eq!(differ(&file, tile), Some(0));
        let mut seen = 0;
        for part in [2, 3, 5, 9] {
            let other = changed(&file, tile, |block| {
                let at = block.len() / part;
                block[at] ^= 0x10;
            });
            // (Not every change gives a tile, nor other colours up there.)
            if differ(&other, tile).is_some_and(|cells| cells > 0) {
                let why = proved(&other).unwrap_err();
                assert!(why.contains("do not agree about their border"), "{why}");
                seen += 1;
            }
        }
        assert!(seen > 0, "none of the changes is of use here");
    }

    /// On each level four blocks stand once, and all tiles of the level before name them. With 20 levels that is 4^19 tiles in 3 KB.
    #[test]
    fn a_file_that_names_its_blocks_again_and_again_is_refused() {
        let folder = Folder::new();
        let good = made(&folder, &SAYS, &[photo(WEST, |x, y| (16 * x + y) as u8)]).unwrap();
        let list = |first: usize, blocks: &[Vec<u8>]| {
            let of = |block: &Vec<u8>| [&(block.len() as u32).to_le_bytes()[..3], &crc32(block).to_le_bytes()].concat();
            [&first.to_le_bytes()[..5], &blocks.iter().flat_map(of).collect::<Vec<u8>>()].concat()
        };
        // (The one with fewer goes first: 1,365 tiles are read in no time, should nobody stop.)
        for levels in [6, 20] {
            let mut file = good[..faces_at(&good)].to_vec();
            file[12] = levels;
            let head = file.len();
            file.resize(head + 5 + 6 * 7 + 4, 0);
            // The last ones have photos.
            let mut blocks = vec![vec![2, 1]; 4];
            for _ in 1..levels {
                let own = list(file.len(), &blocks);
                blocks.iter().for_each(|block| file.extend(block));
                blocks = vec![[&[1][..], &own].concat(); 4];
            }
            let faces = [list(file.len(), &blocks[..1]), vec![0; 5 * 7]].concat();
            file.extend(&blocks[0]);
            let size = file.len();
            file[7..12].copy_from_slice(&size.to_le_bytes()[..5]);
            file[head..head + faces.len()].copy_from_slice(&faces);
            let sum = crc32(&file[..head + faces.len()]);
            file[head + faces.len()..][..4].copy_from_slice(&sum.to_le_bytes());
            // Each tile by itself is one, down to the finest.
            let photos = Photos::new(&file, size as u64).unwrap();
            let mut finest = Tile::whole(0);
            while finest.level < levels - 1 {
                finest = finest.quarter(3);
            }
            assert!(size < 4000 && PhotoWay::new(&photos, &file).to(finest).unwrap().unwrap().cells().unwrap().is_some());
            let path = folder.0.join("again.photos");
            fs::write(&path, &file).unwrap();
            let why = command(&["--of", path.to_str().unwrap()]).unwrap_err();
            assert!(why.contains("names the same blocks again and again"), "{why}");
        }
    }
}
