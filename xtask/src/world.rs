//! `world`: puts all layers that ship into one file, in blocks that are read by themselves
//! (`docs/parts/store.md`).

use crate::areas::ship;
use atlas_assembler::Content;
use atlas_gate::{Block, Layer, Room};
use atlas_geo::cube::Tile;
use atlas_land::size::{SLOT, Words};
use std::fs;
use std::path::Path;

/// About so many bytes a block has: smaller ones would cost more bytes than they save a view
/// (`docs/parts/store.md`). Whoever reads the file goes by what it says itself.
const BLOCK: usize = 16 << 10;

pub fn command(root: &Path, options: &[&str]) -> Result<(), String> {
    let check = options.first() == Some(&"--check");
    let [ships] = options[usize::from(check)..] else {
        return Err("usage: cargo run -p xtask -- world [--check] <FILE>".into());
    };
    let refused = |path: &str, refused| format!("world: {path} is refused: {refused}");
    let read = |path: &str| fs::read(root.join(path)).map_err(|e| format!("world: {path}: {e}"));
    let areas = |path: &str| atlas_gate::mosaic(&read(path)?, usize::MAX).map_err(|why| refused(path, why));
    let lines = |path: &str| atlas_gate::strokes(&read(path)?, usize::MAX).map_err(|why| refused(path, why));
    let paths = ["assets/borders.strokes", "assets/ice.mosaic", "assets/lakes.mosaic", "assets/land.mosaic", "assets/rivers.strokes"];
    let [borders, ice, lakes, land, rivers] = paths;
    let (borders, ice, lakes, land, rivers) = (lines(borders)?, areas(ice)?, areas(lakes)?, areas(land)?, lines(rivers)?);
    let layers = [
        ("borders", Content::Lines(&borders)),
        ("ice", Content::Areas(&ice)),
        ("lakes", Content::Areas(&lakes)),
        ("land", Content::Areas(&land)),
        ("rivers", Content::Lines(&rivers)),
    ];
    let mut words = Words::default();
    let takes = |content: Content, i: usize| needs(&mut words, &content, i);
    let file = atlas_assembler::write_world_for(&layers, BLOCK, SLOT, takes).map_err(|why| format!("world: {why}"))?;
    // Nothing that the engine would not take or has no room for, and nothing but what went in.
    let world = atlas_gate::world(&file).map_err(|why| refused("what was made", why))?;
    for (name, content) in &layers {
        let layer = world.layer(name).ok_or_else(|| format!("world: {name} is not in it"))?;
        let [blocks, bytes, corners, most] = compare(&file, layer, content, SLOT).map_err(|why| format!("world: {name}: {why}"))?;
        println!(
            "world: {name}: {bytes} bytes in {blocks} blocks, {:.2} bits for each of {corners} corners; to read them \
             takes {} bytes of memory, one leaves at most {} for those below it, and at most {} for the GPU",
            8.0 * bytes as f64 / corners.max(1) as f64,
            Room::memory(&[*layer]),
            layer.largest.kept(),
            4 * most
        );
    }
    ship(root, "world", ships, &file, check, &paths)
}

fn tile(all: &Content, i: usize) -> Tile {
    match all {
        Content::Areas(mosaic) => mosaic.pieces()[i].tile,
        Content::Lines(strokes) => strokes.pieces()[i].tile,
    }
}

fn quarters(all: &Content, i: usize) -> Option<usize> {
    match all {
        Content::Areas(mosaic) => mosaic.pieces()[i].quarters(),
        Content::Lines(strokes) => strokes.pieces()[i].quarters(),
    }
}

/// How many words of the GPU's memory what is in a piece needs.
fn needs(words: &mut Words, all: &Content, i: usize) -> usize {
    match all {
        Content::Areas(mosaic) => words.of_area(mosaic, i),
        Content::Lines(strokes) => words.of_lines(strokes, i),
    }
}

/// Whether the same is in two pieces.
fn same(one: &Content, i: usize, other: &Content, k: usize) -> bool {
    let what = match (one, other) {
        (Content::Areas(one), Content::Areas(other)) => {
            one.pieces()[i].cover == other.pieces()[k].cover && one.chains(i).eq(other.chains(k))
        }
        (Content::Lines(one), Content::Lines(other)) => one.dashes(i) == other.dashes(k) && one.of(i).eq(other.of(k)),
        _ => false,
    };
    what && tile(one, i) == tile(other, k)
}

/// Reads every block of a layer, and compares each piece with the one that went in. None may need more words
/// of the GPU's memory than a slot has. How many blocks, bytes and corners there are, and the most words.
fn compare(file: &[u8], layer: &Layer, all: &Content, slot: usize) -> Result<[usize; 4], String> {
    let mut sizes = [0; 4];
    compare_block(file, &layer.first(), all, (0..6).collect(), slot, &mut sizes)?;
    Ok(sizes)
}

/// The same for a block and all that are below it. It begins with these pieces of the whole.
fn compare_block(
    file: &[u8],
    block: &Block,
    all: &Content,
    mut whole: Vec<usize>,
    slot: usize,
    sizes: &mut [usize; 4],
) -> Result<(), String> {
    let place = block.range().start as usize..block.range().end as usize;
    let bytes = file.get(place.clone()).ok_or("a block beyond the end")?;
    // (Each has memory of its own, because it is still needed when those below it are read.)
    let mut room = Room::of(&[*block.layer], usize::MAX).map_err(|refused| refused.to_string())?;
    let (read, below) = block.read(bytes, &mut room).map_err(|refused| format!("the block at {} is refused: {refused}", place.start))?;
    let read = match read {
        atlas_gate::Content::Areas(mosaic) => Content::Areas(mosaic),
        atlas_gate::Content::Lines(strokes) => Content::Lines(strokes),
    };
    let mut blocks = below.blocks(block.layer);
    let mut i = 0;
    while let Some(k) = whole.get(i).copied() {
        let tile = tile(all, k);
        if !same(&read, i, all, k) {
            return Err(format!("what comes out for {tile:?} is not what went in"));
        }
        match (quarters(&read, i), quarters(all, k)) {
            (Some(_), Some(first)) => whole.extend(first..first + 4),
            (None, Some(first)) => {
                let block = blocks.next().ok_or_else(|| format!("{tile:?} has lost its quarters"))?;
                compare_block(file, &block, all, (first..first + 4).collect(), slot, sizes)?;
            }
            (Some(_), None) => return Err(format!("{tile:?} has quarters that nobody gave it")),
            (None, None) => {}
        }
        i += 1;
    }
    if blocks.next().is_some() {
        return Err(format!("the block at {} has another below it that nobody gave it", place.start));
    }
    let mut count = Words::default();
    let words = (0..whole.len()).fold(0, |all: usize, i| all.saturating_add(needs(&mut count, &read, i)));
    if words > slot {
        return Err(format!("the block at {} needs {words} words of the GPU's memory, and a slot has {slot}", place.start));
    }
    for (size, n) in sizes.iter_mut().zip([1, bytes.len(), block.extent().corners as usize]) {
        *size += n;
    }
    sizes[3] = sizes[3].max(words);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::areas::tests::Folder;
    use atlas_assembler::{write, write_strokes};
    use atlas_geo::mosaic::{self, Corner, Cover, Mosaic};
    use atlas_geo::strokes::{self, Strokes};

    const RING: [Corner; 4] = [[100, 100], [900, 100], [500, 700], [100, 100]];

    /// A face with an island and its quarters, of which one has a corner more and a second island; the
    /// other faces are empty.
    fn islands(at: u16, second: u16) -> Mosaic {
        let mut out = mosaic::Builder::new(2, mosaic::Size { pieces: 10, chains: 3, corners: 13 }).unwrap();
        let part = Cover::Part { corner: false };
        out.chain_of(&RING).unwrap();
        out.end_piece(part, true).unwrap();
        (1..6).for_each(|_| out.end_piece(Cover::None, false).unwrap());
        out.chain_of(&[[200, 200], [1800, 200], [at, 1400], [900, 1300], [200, 200]]).unwrap();
        out.chain_of(&[[3000, 3000], [3100, 3000], [3000, second], [3000, 3000]]).unwrap();
        out.end_piece(part, false).unwrap();
        (7..10).for_each(|_| out.end_piece(Cover::None, false).unwrap());
        out.finish().unwrap()
    }

    fn island(at: u16) -> Mosaic {
        islands(at, 3100)
    }

    /// So much on one face that no slot has room for it.
    fn comb() -> Mosaic {
        let teeth = (0..2000).flat_map(|n| [[2 * n + 1, 4000], [2 * n + 2, 100]]);
        let ring: Vec<Corner> = [[1, 50]].into_iter().chain(teeth).chain([[4000, 50], [1, 50]]).collect();
        let mut out = mosaic::Builder::new(1, mosaic::Size { pieces: 6, chains: 1, corners: ring.len() }).unwrap();
        out.chain_of(&ring).unwrap();
        out.end_piece(Cover::Part { corner: false }, false).unwrap();
        (1..6).for_each(|_| out.end_piece(Cover::None, false).unwrap());
        out.finish().unwrap()
    }

    fn lines_to(rank: u8, to: Corner) -> Strokes {
        with_one(|out| out.stroke_of(&[RING[0], to], rank))
    }

    fn with_one(line: impl Fn(&mut strokes::Builder) -> Result<(), &'static str>) -> Strokes {
        let mut out = strokes::Builder::new(1, strokes::Size { pieces: 6, strokes: 1, corners: 2 }).unwrap();
        line(&mut out).unwrap();
        (0..6).for_each(|_| out.end_piece(false).unwrap());
        out.finish().unwrap()
    }

    fn line(rank: u8) -> Strokes {
        lines_to(rank, RING[1])
    }

    #[test]
    fn what_is_made_of_all_layers_is_proved_to_be_made_of_them() {
        let folder = Folder::new();
        let assets = folder.0.join("assets");
        fs::create_dir_all(&assets).unwrap();
        let areas = |name: &str, mosaic: &Mosaic| fs::write(assets.join(format!("{name}.mosaic")), write(mosaic)).unwrap();
        let lines = |name: &str, strokes: &Strokes| fs::write(assets.join(format!("{name}.strokes")), write_strokes(strokes)).unwrap();
        for (i, name) in ["land", "lakes", "ice"].into_iter().enumerate() {
            areas(name, &island(1000 + i as u16));
        }
        lines("rivers", &line(3));
        assert_eq!(command(&folder.0, &["earth.world"]).unwrap_err().split(": ").nth(1), Some("assets/borders.strokes"));
        lines("borders", &line(9));
        command(&folder.0, &["earth.world"]).unwrap();
        let made = fs::read(folder.0.join("earth.world")).unwrap();
        // Each layer has what its own file has.
        let world = atlas_gate::world(&made).unwrap();
        let first = |name: &str| {
            let layer = *world.layer(name).unwrap();
            (layer, &made[layer.first().range().start as usize..layer.first().range().end as usize])
        };
        let mut room = Room::of(&world.layers, 1 << 20).unwrap();
        for (i, name) in ["land", "lakes", "ice"].into_iter().enumerate() {
            let (layer, bytes) = first(name);
            let expected = island(1000 + i as u16);
            assert_eq!(layer.first().read(bytes, &mut room).unwrap().0, atlas_gate::Content::Areas(&expected), "{name}");
        }
        for (name, rank) in [("rivers", 3), ("borders", 9)] {
            let (layer, bytes) = first(name);
            assert_eq!(layer.first().read(bytes, &mut room).unwrap().0, atlas_gate::Content::Lines(&line(rank)), "{name}");
        }

        command(&folder.0, &["--check", "earth.world"]).unwrap();
        lines("rivers", &line(4));
        let why = command(&folder.0, &["--check", "earth.world"]).unwrap_err();
        assert!(why.starts_with("world: earth.world is not what is made of assets/borders.strokes and"), "{why}");
        // Nor does it write then.
        assert_eq!(fs::read(folder.0.join("earth.world")).unwrap(), made);
        // What the engine would have no room for is not packed, nor what it would not take.
        areas("land", &comb());
        let why = command(&folder.0, &["earth.world"]).unwrap_err();
        let most = Words::default().of_area(&comb(), 0);
        assert_eq!((why, most > SLOT), (format!("world: land: the six faces need {most}, and a slot has {SLOT}"), true));
        fs::write(assets.join("ice.mosaic"), &made).unwrap();
        let why = command(&folder.0, &["earth.world"]).unwrap_err();
        assert!(why.starts_with("world: assets/ice.mosaic is refused: "), "{why}");
        for options in [&[][..], &["--check"], &["one", "two"]] {
            assert!(command(&folder.0, options).is_err_and(|why| why.starts_with("usage: ")), "{options:?}");
        }
    }

    #[test]
    fn what_comes_out_is_compared_with_what_went_in() {
        /// Bytes before the first block, if there is one layer.
        const HEAD: usize = 102;
        let (one, other) = (island(1000), island(1001));
        let compare = |file: &[u8], layer: &Layer, all: &Content| super::compare(file, layer, all, SLOT);
        let words = |i: usize| Words::default().of_area(&one, i);
        // (On the face, and in the one of its quarters that has anything.)
        let (face, quarter) = (words(0), words(6));
        assert!(face > 0 && quarter > face);
        // Two blocks: the quarters are in one below.
        for bytes in [0, 1 << 16] {
            let file = atlas_assembler::write_world(&[("one", Content::Areas(&one))], bytes).unwrap();
            let layer = atlas_gate::world(&file).unwrap().layers[0];
            let (blocks, most) = if bytes == 0 { (2, quarter) } else { (1, face + quarter) };
            assert_eq!(compare(&file, &layer, &Content::Areas(&one)), Ok([blocks, file.len() - HEAD, 13, most]));
            // What the GPU needs for it has to fit into a slot.
            assert!(super::compare(&file, &layer, &Content::Areas(&one), most).is_ok());
            let why = super::compare(&file, &layer, &Content::Areas(&one), most - 1).unwrap_err();
            let at = if bytes == 0 { layer.first().range().end } else { HEAD as u64 };
            assert_eq!(why, format!("the block at {at} needs {most} words of the GPU's memory, and a slot has {}", most - 1));
            // The first outline in a tile, or the second one.
            for other in [&other, &islands(1000, 3101)] {
                let why = compare(&file, &layer, &Content::Areas(other)).unwrap_err();
                assert_eq!(why, "what comes out for Tile { level: 1, face: 0, x: 0, y: 0 } is not what went in");
            }
            let why = compare(&file[..file.len() - 1], &layer, &Content::Areas(&one)).unwrap_err();
            assert_eq!(why, "a block beyond the end");
            let why = compare(&file, &layer, &Content::Lines(&line(1))).unwrap_err();
            assert_eq!(why, "what comes out for Tile { level: 0, face: 0, x: 0, y: 0 } is not what went in");
        }
        // A line of another rank, or to another place, or a dash with the same rank at the same place.
        let file = atlas_assembler::write_world(&[("line", Content::Lines(&line(3)))], 1 << 16).unwrap();
        let layer = atlas_gate::world(&file).unwrap().layers[0];
        let most = Words::default().of_lines(&line(3), 0);
        assert_eq!(compare(&file, &layer, &Content::Lines(&line(3))), Ok([1, file.len() - HEAD, 2, most]));
        let dash = with_one(|out| out.dash_of(&RING[..2], 3));
        for other in [&line(4), &lines_to(3, [900, 101]), &dash] {
            let why = compare(&file, &layer, &Content::Lines(other)).unwrap_err();
            assert_eq!(why, "what comes out for Tile { level: 0, face: 0, x: 0, y: 0 } is not what went in");
        }
        let file = atlas_assembler::write_world(&[("dash", Content::Lines(&dash))], 1 << 16).unwrap();
        let layer = atlas_gate::world(&file).unwrap().layers[0];
        assert!(compare(&file, &layer, &Content::Lines(&dash)).is_ok());
        // A piece less or more.
        let mut flat = mosaic::Builder::new(1, mosaic::Size { pieces: 6, chains: 1, corners: 4 }).unwrap();
        flat.chain_of(&RING).unwrap();
        flat.end_piece(Cover::Part { corner: false }, false).unwrap();
        (1..6).for_each(|_| flat.end_piece(Cover::None, false).unwrap());
        let flat = flat.finish().unwrap();
        let face = "Tile { level: 0, face: 0, x: 0, y: 0 }";
        for (written, whole, bytes, why) in [
            (&one, &flat, 1 << 16, format!("{face} has quarters that nobody gave it")),
            (&flat, &one, 1 << 16, format!("{face} has lost its quarters")),
            (&one, &flat, 0, format!("the block at {HEAD} has another below it that nobody gave it")),
        ] {
            let file = atlas_assembler::write_world(&[("one", Content::Areas(written))], bytes).unwrap();
            let layer = atlas_gate::world(&file).unwrap().layers[0];
            assert_eq!(compare(&file, &layer, &Content::Areas(whole)), Err(why));
        }
    }
}
