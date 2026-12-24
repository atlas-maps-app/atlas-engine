//! The Earth in one file: what the engine's reader takes out of it, block by block, is what went in,
//! corner for corner; and each block is where a view needs it.
#![forbid(unsafe_code)]

use atlas_assembler::{Content, write_world, write_world_for};
use atlas_gate::{Block, Extent, Layer, Room, World, world};
use atlas_geo::cube::Tile;
use atlas_geo::mosaic::{self, Corner, Cover, Mosaic, STEPS};
use atlas_geo::strokes::{self, LAST_RANK, Strokes};
use std::collections::HashMap;
use std::ops::Range;

/// What is in a tile: 0 nothing, 1 all, 2 or 3 a part, whether it has quarters, and its chains with
/// their ranks (which outlines do not have), 64 more for a dash.
type Piece = (usize, bool, Vec<(u8, Vec<Corner>)>);

fn of_mosaic(mosaic: &Mosaic) -> Vec<(Tile, Piece)> {
    let piece = |(i, piece): (usize, &mosaic::Piece)| {
        let what = match piece.cover {
            Cover::None => 0,
            Cover::All => 1,
            Cover::Part { corner } => 2 + usize::from(corner),
        };
        (piece.tile, (what, piece.quarters().is_some(), mosaic.chains(i).map(|chain| (0, chain.to_vec())).collect()))
    };
    mosaic.pieces().iter().enumerate().map(piece).collect()
}

fn of_strokes(strokes: &Strokes) -> Vec<(Tile, Piece)> {
    let piece = |(i, piece): (usize, &strokes::Piece)| {
        let whole = strokes.of(i).len() - strokes.dashes(i);
        let rank = |n: usize, rank: u8| if n < whole { rank } else { rank + 64 };
        let lines: Vec<_> = strokes.of(i).enumerate().map(|(n, stroke)| (rank(n, stroke.rank), stroke.corners.to_vec())).collect();
        (piece.tile, (if lines.is_empty() { 0 } else { 2 }, piece.quarters().is_some(), lines))
    };
    strokes.pieces().iter().enumerate().map(piece).collect()
}

fn of(content: &Content) -> HashMap<Tile, Piece> {
    match content {
        Content::Areas(mosaic) => of_mosaic(mosaic),
        Content::Lines(strokes) => of_strokes(strokes),
    }
    .into_iter()
    .collect()
}

/// A block that has been read: of which layer it is, whose quarters it begins with, the tiles of its
/// pieces, and where it is.
struct Seen {
    layer: usize,
    tile: Option<Tile>,
    tiles: Vec<Tile>,
    range: Range<u64>,
    extent: Extent,
}

/// Reads a block and all below it, one after the other in the same memory. What is in their tiles, and
/// which blocks there are.
fn read(file: &[u8], room: &mut Room, layer: usize, block: &Block, all: &mut HashMap<Tile, Piece>, seen: &mut Vec<Seen>) {
    let (range, extent) = (block.range(), block.extent());
    let bytes = &file[range.start as usize..range.end as usize];
    let (content, below) =
        block.read(bytes, room).unwrap_or_else(|refused| panic!("{}, the block at {}: {refused}", block.layer.name(), range.start));
    let below = below.clone();
    let pieces = match content {
        atlas_gate::Content::Areas(mosaic) => of_mosaic(mosaic),
        atlas_gate::Content::Lines(strokes) => of_strokes(strokes),
    };
    let tiles = pieces.iter().map(|(tile, _)| *tile).collect();
    for (tile, mut piece) in pieces {
        // It has quarters here, or in a block below.
        piece.1 |= below.blocks(block.layer).any(|block| block.tile() == Some(tile));
        assert!(all.insert(tile, piece).is_none(), "{tile:?} is there twice");
    }
    seen.push(Seen { layer, tile: block.tile(), tiles, range, extent });
    below.blocks(block.layer).for_each(|block| read(file, room, layer, &block, all, seen));
}

/// Writes layers, reads them, and compares. The blocks of all layers, as they stand in the file.
fn there_and_back(layers: &[(&str, Content)], bytes: usize) -> (Vec<u8>, World, Vec<Seen>) {
    all_of(write_world(layers, bytes).unwrap(), layers)
}

/// Reads all that is in a file, and compares.
fn all_of(file: Vec<u8>, layers: &[(&str, Content)]) -> (Vec<u8>, World, Vec<Seen>) {
    let head = world(&file).unwrap_or_else(|refused| panic!("{refused}"));
    assert_eq!((head.bytes, head.layers.len()), (file.len() as u64, layers.len()));
    let mut all = Vec::new();
    let mut room = Room::of(&head.layers, usize::MAX).unwrap();
    for (name, content) in layers {
        let i = head.layers.iter().position(|layer| layer.name() == *name).expect("a layer");
        let layer = &head.layers[i];
        let kind = if matches!(content, Content::Areas(_)) { Layer::AREAS } else { Layer::LINES };
        assert_eq!((layer.kind, layer.version), (kind, 1));
        let (mut out, mut blocks) = (HashMap::new(), Vec::new());
        read(&file, &mut room, i, &layer.first(), &mut out, &mut blocks);
        // (What is not the same is too much to be printed.)
        assert!(out == of(content), "{name} in {} blocks", blocks.len());
        // What the head says about the largest is so, and not more.
        let most = |of: fn(&Extent) -> u32| blocks.iter().map(|block| of(&block.extent)).max().unwrap();
        let largest = Extent {
            bytes: most(|e| e.bytes),
            pieces: most(|e| e.pieces),
            chains: most(|e| e.chains),
            corners: most(|e| e.corners),
            below: most(|e| e.below),
            words: most(|e| e.words),
        };
        assert_eq!(layer.largest, largest, "{name}");
        all.extend(blocks);
    }
    // Block after block, from the head to the end of the file.
    all.sort_by_key(|block| block.range.start);
    let mut end = 27 + 71 * layers.len() as u64 + 4;
    for block in &all {
        assert_eq!(block.range.start, end);
        end = block.range.end;
    }
    assert_eq!(end, file.len() as u64);
    (file, head, all)
}

fn shipped(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../assets/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn e2e_what_ships_comes_out_corner_for_corner() {
    let [land, lakes, ice] =
        ["land", "lakes", "ice"].map(|name| atlas_gate::mosaic(&shipped(&format!("{name}.mosaic")), usize::MAX).unwrap());
    let [rivers, borders] =
        ["rivers", "borders"].map(|name| atlas_gate::strokes(&shipped(&format!("{name}.strokes")), usize::MAX).unwrap());
    let layers = [
        ("land", Content::Areas(&land)),
        ("lakes", Content::Areas(&lakes)),
        ("ice", Content::Areas(&ice)),
        ("rivers", Content::Lines(&rivers)),
        ("borders", Content::Lines(&borders)),
    ];
    let (file, head, blocks) = there_and_back(&layers, 16 << 10);
    // In the order of their names, whatever order they came in.
    let names: Vec<&str> = head.layers.iter().map(Layer::name).collect();
    assert_eq!(names, ["borders", "ice", "lakes", "land", "rivers"]);
    println!("{} bytes in {} blocks", file.len(), blocks.len());
    assert!(file.len() < 2_285_000, "{} bytes: all five were 6,237,740", file.len());
    assert!(blocks.len() < 210, "{} blocks", blocks.len());
    // A block that is much larger than it should be would take as much more memory. Only the first can
    // not be helped: it has all faces, whatever is in them.
    let largest = |first: bool| blocks.iter().filter(|block| block.tile.is_none() == first).map(|block| block.extent.bytes).max().unwrap();
    assert!(largest(true) < 33 << 10 && largest(false) < 18 << 10, "{} and {} bytes", largest(true), largest(false));
}

/// SplitMix64: the same numbers on every machine.
struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ z >> 31) % n
    }
    fn about(&mut self, n: i32) -> i32 {
        self.below(2 * n as u64 + 1) as i32 - n
    }
}

type P = [i32; 2];
const T: i32 = STEPS as i32;

fn inside(p: P) -> bool {
    p.iter().all(|at| (0..=T).contains(at))
}

/// Goes on with a corner, if it is another one than the last.
fn go_on(chain: &mut Vec<Corner>, p: P) {
    let corner = p.map(|at| at.clamp(0, T) as u16);
    if chain.last() != Some(&corner) {
        chain.push(corner);
    }
}

/// Makes a chain go round, if it has corners enough for that.
fn close(mut chain: Vec<Corner>) -> Option<Vec<Corner>> {
    while chain.len() > 1 && chain.first() == chain.last() {
        chain.pop();
    }
    (chain.len() > 2).then(|| [&chain[..], &chain[..1]].concat())
}

/// What a piece could show of a chain of the one above it: some corners are gone, some are new, and the
/// others moved by a step. Often enough one of them is on the border.
fn finer(r: &mut Random, chain: &[Corner], quarter: i32) -> Vec<Vec<Corner>> {
    let origin = [quarter % 2 * T, quarter / 2 * T];
    let mut chains = vec![Vec::new()];
    for corner in chain {
        let p = [0, 1].map(|axis| 2 * i32::from(corner[axis]) - origin[axis]);
        if !inside(p) {
            chains.push(Vec::new());
            continue;
        }
        let chain = chains.last_mut().expect("there is one");
        while r.below(4) == 0 {
            let far = [2, 30, 3000][r.below(3) as usize];
            go_on(chain, p.map(|at| at + r.about(far)));
        }
        if r.below(8) > 0 {
            go_on(chain, p.map(|at| at + r.about(1)));
        }
    }
    chains
}

/// A chain that nothing above says anything about.
fn alone(r: &mut Random) -> Vec<Corner> {
    let mut chain = Vec::new();
    let mut p = [r.below(4097) as i32, r.below(4097) as i32];
    for _ in 0..2 + r.below(9) {
        let far = 1 << r.below(14);
        p = p.map(|at| (at + r.about(far)).clamp(0, T));
        go_on(&mut chain, p);
    }
    chain
}

/// Pieces that refine each other, as far down as it happens.
fn some_pieces(r: &mut Random, areas: bool, levels: u8) -> Vec<(Tile, Piece)> {
    let mut pieces: Vec<(Tile, Piece)> = (0..6).map(|face| (Tile::whole(face), (0, false, Vec::new()))).collect();
    // Which is above each, and which quarter of it it is.
    let mut above = vec![None; 6];
    let mut i = 0;
    while i < pieces.len() {
        let mut chains: Vec<(u8, Vec<Corner>)> = Vec::new();
        if let Some((above, quarter)) = above[i] {
            let (_, (_, _, coarse)): &(Tile, Piece) = &pieces[above];
            for (rank, chain) in coarse {
                let round = chain.first() == chain.last();
                let finer = finer(r, chain, quarter).into_iter();
                chains.extend(
                    finer
                        .filter_map(|chain| if areas || round && r.below(3) > 0 { close(chain) } else { Some(chain) })
                        .map(|chain| (*rank, chain)),
                );
            }
        }
        for _ in 0..r.below(4) {
            // (A line in three is a dash.)
            let rank = if areas { 0 } else { r.below(u64::from(LAST_RANK) + 1) as u8 + 64 * u8::from(r.below(3) == 0) };
            let chain = alone(r);
            chains.extend((if areas || r.below(3) == 0 { close(chain) } else { Some(chain) }).map(|chain| (rank, chain)));
        }
        chains.retain(|(_, chain)| chain.len() > 1);
        chains.sort_by_key(|(rank, _)| *rank);
        let tile = pieces[i].0;
        let finer = tile.level + 1 < levels && (i < 6 || r.below(4) == 0);
        if finer {
            for quarter in 0..4 {
                above.push(Some((i, quarter)));
                pieces.push((tile.quarter(quarter as u32), (0, false, Vec::new())));
            }
        }
        let what = if !chains.is_empty() {
            2 + if areas { r.below(2) as usize } else { 0 }
        } else if areas {
            r.below(2) as usize
        } else {
            0
        };
        pieces[i].1 = (what, finer, chains);
        i += 1;
    }
    pieces
}

fn count(pieces: &[(Tile, Piece)]) -> [usize; 3] {
    let chains = || pieces.iter().flat_map(|(_, (_, _, chains))| chains);
    [pieces.len(), chains().count(), chains().map(|(_, chain)| chain.len()).sum()]
}

fn mosaic_of(pieces: &[(Tile, Piece)], levels: u8) -> Mosaic {
    let [pieces_, chains, corners] = count(pieces);
    let mut out = mosaic::Builder::new(levels, mosaic::Size { pieces: pieces_, chains, corners }).unwrap();
    for (_, (what, finer, chains)) in pieces {
        chains.iter().for_each(|(_, chain)| out.chain_of(chain).unwrap());
        let cover = [Cover::None, Cover::All, Cover::Part { corner: false }, Cover::Part { corner: true }][*what];
        out.end_piece(cover, *finer).unwrap();
    }
    out.finish().unwrap()
}

fn strokes_of(pieces: &[(Tile, Piece)], levels: u8) -> Strokes {
    let [pieces_, strokes, corners] = count(pieces);
    let mut out = strokes::Builder::new(levels, strokes::Size { pieces: pieces_, strokes, corners }).unwrap();
    for (_, (_, finer, chains)) in pieces {
        chains
            .iter()
            .for_each(|(rank, chain)| if *rank < 64 { out.stroke_of(chain, *rank) } else { out.dash_of(chain, rank - 64) }.unwrap());
        out.end_piece(*finer).unwrap();
    }
    out.finish().unwrap()
}

/// Whatever the tiles are, in blocks of every size: also chains that run along the border from one
/// end to the other, are one step long, or have nothing to do with what is above them.
#[test]
fn e2e_whatever_is_in_the_tiles_comes_out_as_it_went_in() {
    let mut r = Random(4);
    let mut most = 0;
    for _ in 0..200 {
        let levels = 1 + r.below(8) as u8;
        let (areas, lines) = (some_pieces(&mut r, true, levels), some_pieces(&mut r, false, levels));
        let (areas, lines) = (mosaic_of(&areas, levels), strokes_of(&lines, levels));
        let bytes = 1 << r.below(16);
        let (_, _, blocks) = there_and_back(&[("some", Content::Lines(&lines)), ("more", Content::Areas(&areas))], bytes);
        most = most.max(blocks.len());
    }
    assert!(most > 30, "{most} blocks at most");
}

/// A line in the piece above comes from its far side to the near side of the left quarter: that is
/// two tiles, and no step in the file is so long.
#[test]
fn e2e_a_way_from_the_far_side_of_the_other_quarter() {
    let coarse = vec![[STEPS, 100], [0, 100], [300, 300]];
    // The first corner is not the same, but the others are.
    let fine = vec![[0, 210], [600, 600], [900, 700]];
    let mut pieces: Vec<(Tile, Piece)> = (0..6).map(|face| (Tile::whole(face), (0, false, Vec::new()))).collect();
    pieces[0].1 = (2, true, vec![(7, coarse)]);
    pieces.extend((0..4).map(|quarter| (Tile::whole(0).quarter(quarter), (0, false, Vec::new()))));
    pieces[6].1 = (2, false, vec![(7, fine)]);
    there_and_back(&[("line", Content::Lines(&strokes_of(&pieces, 2)))], 1 << 16);
}

/// Every tile of the first levels, each with a line.
fn everywhere(levels: u8) -> Strokes {
    let mut pieces: Vec<(Tile, Piece)> = (0..6).map(|face| (Tile::whole(face), (0, false, Vec::new()))).collect();
    let mut i = 0;
    while i < pieces.len() {
        let tile = pieces[i].0;
        let finer = tile.level + 1 < levels;
        if finer {
            pieces.extend((0..4).map(|quarter| (tile.quarter(quarter), (0, false, Vec::new()))));
        }
        pieces[i].1 = (2, finer, vec![(3, vec![[1, 2], [300, 4]])]);
        i += 1;
    }
    strokes_of(&pieces, levels)
}

/// What is near each other on the globe is near each other in the file: level after level, each along
/// a way that goes from a tile to one beside it, and what all layers have in a tile next to each
/// other.
#[test]
fn e2e_neighbours_lie_side_by_side() {
    let all = everywhere(6);
    // As small as it can be cut: the quarters of every tile are a block.
    let (_, _, blocks) = there_and_back(&[("a", Content::Lines(&all)), ("b", Content::Lines(&all)), ("c", Content::Lines(&all))], 0);
    assert_eq!(blocks.len(), 3 * (1 + 6 * (1 + 4 + 16 + 64 + 256)));
    let mut before: Option<Tile> = None;
    let mut faces = Vec::new();
    for three in blocks.chunks(3) {
        assert_eq!([three[0].layer, three[1].layer, three[2].layer], [0, 1, 2]);
        let tile = three[0].tile;
        assert!(three.iter().all(|block| block.tile == tile));
        let Some(tile) = tile else {
            assert_eq!(before, None, "the first blocks come first");
            continue;
        };
        match before {
            Some(last) if (last.level, last.face) == (tile.level, tile.face) => {
                assert!((0..4).any(|side| last.beside(side).0 == tile), "{tile:?} is not beside {last:?}");
            }
            _ => faces.push((tile.level, tile.face)),
        }
        before = Some(tile);
    }
    let in_order: Vec<(u8, u8)> = (0..5).flat_map(|level| (0..6).map(move |face| (level, face))).collect();
    assert_eq!(faces, in_order, "level by level, and face by face");
}

/// The places of the blocks below count as well: where there is little in the tiles, a block is made of
/// these.
#[test]
fn e2e_no_block_is_much_larger_than_was_asked_for() {
    let all = everywhere(7);
    let (_, _, blocks) = there_and_back(&[("all", Content::Lines(&all))], 1000);
    let most = blocks.iter().map(|block| block.extent.below).max().unwrap();
    let largest = blocks.iter().map(|block| block.extent.bytes).max().unwrap();
    println!("{} blocks, the largest of {largest} bytes, and at most {most} below one", blocks.len());
    assert!(most > 15 && largest < 1200, "{largest} bytes, and {most} blocks below one");
    // As large as they like: one block. (The number of bits in the second is just too large to be counted.)
    for bytes in [1 << 30, usize::MAX / 8 + 1, usize::MAX] {
        assert_eq!(there_and_back(&[("all", Content::Lines(&all))], bytes).2.len(), 1);
    }
}

/// Whoever has slots of the same size gets no block that needs more than one. How much a tile needs has
/// nothing to do with its bytes here. No block is cut off that would have fitted into the one above it, and
/// if four quarters alone need too much an error says which they are.
#[test]
fn e2e_no_block_needs_more_than_a_slot() {
    let mut r = Random(7);
    let (areas, lines) = (some_pieces(&mut r, true, 6), some_pieces(&mut r, false, 6));
    let (areas, lines) = (mosaic_of(&areas, 6), strokes_of(&lines, 6));
    let layers = [("areas", Content::Areas(&areas)), ("lines", Content::Lines(&lines))];
    let needs = |tile: &Tile| [0, 3, 20, 100][(tile.x * 7 + tile.y * 13 + u32::from(tile.level) + u32::from(tile.face)) as usize % 4];
    let tile = |content: Content, i: usize| match content {
        Content::Areas(mosaic) => mosaic.pieces()[i].tile,
        Content::Lines(strokes) => strokes.pieces()[i].tile,
    };
    let write = |bytes: usize, slot: usize| write_world_for(&layers, bytes, slot, |content, i| needs(&tile(content, i)));
    let need = |block: &Seen| block.tiles.iter().map(needs).sum::<usize>();
    let cut = |bytes: usize, slot: usize| all_of(write(bytes, slot).unwrap(), &layers).2;
    // (Six tiles need 600 at most.)
    for (bytes, slot) in [(usize::MAX, 600), (usize::MAX, 800), (usize::MAX, 1000), (1000, 600), (700, 600)] {
        let blocks = cut(bytes, slot);
        let most = blocks.iter().map(need).max().unwrap();
        println!("{bytes} bytes, slots of {slot}: {} blocks, of which none needs more than {most}", blocks.len());
        assert!(blocks.len() > 5 && most <= slot && most > slot / 2);
        if bytes < usize::MAX {
            // Each of the two cuts something off that the other one would have left where it is.
            assert!(blocks.len() > cut(bytes, usize::MAX).len() && blocks.len() > cut(usize::MAX, slot).len());
            continue;
        }
        for block in blocks.iter().filter(|block| block.tile.is_some()) {
            let above = blocks.iter().find(|above| above.layer == block.layer && above.tiles.iter().any(|tile| Some(*tile) == block.tile));
            assert!(need(block) + need(above.unwrap()) > slot, "{:?} was cut off for nothing", block.tile);
        }
    }
    // What all of a layer needs is enough for one block, and one less is not.
    let whole = |content: &Content| of(content).keys().map(needs).sum::<usize>();
    let more = whole(&layers[0].1).max(whole(&layers[1].1));
    assert_eq!((cut(usize::MAX, more).len(), cut(usize::MAX, more - 1).len()), (2, 3));
    // Without slots it is as if nobody had asked.
    assert!(write(1000, usize::MAX).unwrap() == write_world(&layers, 1000).unwrap());

    // One tile needs more than the others.
    let (heavy, above) = (Tile { level: 2, face: 3, x: 2, y: 1 }, Tile { level: 1, face: 3, x: 1, y: 0 });
    let all = everywhere(4);
    let with = |heavy: Tile, slot: usize| {
        let needs = |content: Content, i: usize| if tile(content, i) == heavy { 100 } else { 10 };
        write_world_for(&[("all", Content::Lines(&all))], usize::MAX, slot, needs)
    };
    assert!(with(heavy, 130).is_ok() && with(Tile::whole(4), 150).is_ok());
    assert_eq!(with(heavy, 129).unwrap_err(), format!("all: the quarters of {above:?} need 130, and a slot has 129"));
    assert_eq!(with(Tile::whole(4), 149).unwrap_err(), "all: the six faces need 150, and a slot has 149");
    // What needs the most goes first, and not what has the most bytes.
    let (heavy, long) = (Tile::whole(3), Tile::whole(4));
    let mut line = Vec::new();
    while line.len() < 1000 {
        go_on(&mut line, [r.below(4097) as i32, r.below(4097) as i32]);
    }
    let mut pieces: Vec<(Tile, Piece)> = (0..6).map(|face| (Tile::whole(face), (0, face == 3 || face == 4, Vec::new()))).collect();
    pieces.extend([heavy, long].iter().flat_map(|above| (0..4).map(|quarter| (above.quarter(quarter), (0, false, Vec::new())))));
    pieces[10].1 = (2, false, vec![(0, line)]);
    let lines = strokes_of(&pieces, 2);
    let layers = [("lines", Content::Lines(&lines))];
    let needs = |content: Content, i: usize| if tile(content, i) == heavy.quarter(0) { 100 } else { 10 };
    let (_, _, blocks) = all_of(write_world_for(&layers, usize::MAX, 150, needs).unwrap(), &layers);
    assert_eq!(blocks.iter().map(|block| block.tile).collect::<Vec<_>>(), [None, Some(heavy)]);
    // More than can be counted is too much as well.
    let endless = write_world_for(&[("all", Content::Lines(&all))], usize::MAX, usize::MAX - 1, |_, _| usize::MAX);
    assert_eq!(endless.unwrap_err(), format!("all: the six faces need {}, and a slot has {}", usize::MAX, usize::MAX - 1));
}

/// The same layers are the same file, in whatever order they are given.
#[test]
fn e2e_the_same_layers_are_the_same_file() {
    let mut r = Random(5);
    let (areas, lines) = (some_pieces(&mut r, true, 5), some_pieces(&mut r, false, 5));
    let (areas, lines) = (mosaic_of(&areas, 5), strokes_of(&lines, 5));
    let one = write_world(&[("lines", Content::Lines(&lines)), ("areas", Content::Areas(&areas))], 1 << 10).unwrap();
    let other = write_world(&[("areas", Content::Areas(&areas)), ("lines", Content::Lines(&lines))], 1 << 10).unwrap();
    assert!(one.len() > 2000 && one == other);
}

/// A file has the whole Earth. What is in one tile, as it comes out of a block, begins with its
/// quarters, and would become the faces of another Earth.
#[test]
fn what_is_in_one_tile_is_no_layer() {
    let tile = Tile::whole(2).quarter(1);
    let empty = mosaic::Size { pieces: 4, chains: 0, corners: 0 };
    let mut areas = mosaic::Builder::of(Some(tile), 3, empty).unwrap();
    (0..4).for_each(|_| areas.end_piece(Cover::All, false).unwrap());
    let areas = areas.finish().unwrap();
    // As many as there are faces, and more: nothing but the tile tells that these are none.
    let mut lines = strokes::Builder::of(Some(tile), 4, strokes::Size { pieces: 8, strokes: 0, corners: 0 }).unwrap();
    (0..8).for_each(|i| lines.end_piece(i == 0).unwrap());
    let lines = lines.finish().unwrap();
    for (name, content) in [("areas", Content::Areas(&areas)), ("lines", Content::Lines(&lines))] {
        let refused = write_world(&[(name, content)], 1 << 10).unwrap_err();
        assert_eq!(refused, format!("{name} is of one tile, and not of the whole Earth"));
    }
}

#[test]
#[should_panic(expected = "areas of one tile have no file of their own")]
fn areas_of_one_tile_have_no_file() {
    let mut areas = mosaic::Builder::of(Some(Tile::whole(0)), 2, mosaic::Size { pieces: 4, chains: 0, corners: 0 }).unwrap();
    (0..4).for_each(|_| areas.end_piece(Cover::None, false).unwrap());
    atlas_assembler::write(&areas.finish().unwrap());
}

#[test]
#[should_panic(expected = "lines of one tile have no file of their own")]
fn lines_of_one_tile_have_no_file() {
    let mut lines = strokes::Builder::of(Some(Tile::whole(0)), 2, strokes::Size { pieces: 4, strokes: 0, corners: 0 }).unwrap();
    (0..4).for_each(|_| lines.end_piece(false).unwrap());
    atlas_assembler::write_strokes(&lines.finish().unwrap());
}

#[test]
fn a_file_without_an_order_is_refused() {
    let lines = everywhere(1);
    let refused =
        |names: &[&str]| write_world(&names.iter().map(|name| (*name, Content::Lines(&lines))).collect::<Vec<_>>(), 1 << 10).unwrap_err();
    for name in ["", "Land", "a b", "land1", "landmarks", "ä"] {
        assert_eq!(refused(&["land", name]), format!("{name:?} is not the name of a layer: 1 to 8 small letters"));
    }
    assert_eq!(refused(&["land", "ice", "land"]), "two layers with the name land");
    let names: Vec<String> = (0..58u8).map(|i| [b'a' + i / 26, b'a' + i % 26].map(char::from).iter().collect()).collect();
    let mut names: Vec<&str> = names.iter().map(String::as_str).collect();
    assert_eq!(refused(&names), "58 layers are too many");
    // One less, and nothing in any of them.
    names.pop();
    let layers: Vec<(&str, Content)> = names.iter().map(|name| (*name, Content::Lines(&lines))).collect();
    assert_eq!(there_and_back(&layers, 1 << 10).2.len(), 57);
}
