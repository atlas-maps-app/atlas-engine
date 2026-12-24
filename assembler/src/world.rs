//! Writes areas and lines in tiles into one file, in blocks that can be read by themselves. What
//! is in the file: `crates/atlas_gate/src/world.rs`.

use crate::file::crc32;
use atlas_geo::cube::Tile;
use atlas_geo::mosaic::{Corner, Cover, Mosaic, STEPS};
use atlas_geo::strokes::Strokes;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, VecDeque};

/// What a layer consists of.
#[derive(Clone, Copy)]
pub enum Content<'a> {
    Areas(&'a Mosaic),
    Lines(&'a Strokes),
}

/// The file that the engine reads: layers with their names, in blocks of about so many bytes. (One
/// that has a tile with more in it is larger.)
pub fn write_world(layers: &[(&str, Content)], bytes: usize) -> Result<Vec<u8>, String> {
    write_world_for(layers, bytes, usize::MAX, |_, _| 0)
}

/// The same for somebody who has slots of the same size, and puts each block into one: none needs more
/// than `slot`. How much a piece needs of it is what `takes` says. Four quarters are always in one block, and
/// so are the faces. If these alone need more there is no such file, and an error says where they are.
pub fn write_world_for(
    layers: &[(&str, Content)],
    bytes: usize,
    slot: usize,
    mut takes: impl FnMut(Content, usize) -> usize,
) -> Result<Vec<u8>, String> {
    let mut named: BTreeMap<&str, Tree> = BTreeMap::new();
    for (name, content) in layers {
        if name.is_empty() || name.len() > 8 || name.bytes().any(|c| !c.is_ascii_lowercase()) {
            return Err(format!("{name:?} is not the name of a layer: 1 to 8 small letters"));
        }
        let tile = match content {
            Content::Areas(mosaic) => mosaic.tile(),
            Content::Lines(strokes) => strokes.tile(),
        };
        if tile.is_some() {
            return Err(format!("{name} is of one tile, and not of the whole Earth"));
        }
        if named.insert(name, Tree::of(*content, &mut takes)).is_some() {
            return Err(format!("two layers with the name {name}"));
        }
    }
    let head = HEAD + named.len() * LAYER + 4;
    if head > 4096 {
        return Err(format!("{} layers are too many", named.len()));
    }
    // What is near each other on the globe is near each other in the file, too: level by level along a
    // curve that leaves no neighbour far behind, and the layers side by side.
    let mut blocks: Vec<Block> = Vec::new();
    for (layer, (name, tree)) in named.iter().enumerate() {
        blocks.extend(tree.blocks(layer, name, bytes, slot).map_err(|why| format!("{name}: {why}"))?);
    }
    blocks.sort_by_key(|block| (block.tile.map_or((0, 0), |tile| (tile.level + 1, along(tile))), block.layer));
    let mut end = head as u64;
    let mut places = HashMap::new();
    for (i, block) in blocks.iter_mut().enumerate() {
        block.at = end;
        end += block.bytes() as u64;
        places.insert((block.layer, block.tile), i);
    }
    // The places of blocks have the sums of these, which are therefore finished first. Here they all
    // stand behind it. (A reader does not ask for that.)
    let mut written: Vec<Vec<u8>> = vec![Vec::new(); blocks.len()];
    for i in (0..blocks.len()).rev() {
        let below = blocks[i].below.iter().map(|tile| places[&(blocks[i].layer, Some(*tile))]);
        let mut out: Vec<u8> = below.flat_map(|below| blocks[below].place(&written[below])).collect();
        out.extend(&blocks[i].bits);
        written[i] = out;
    }
    let mut out = b"WORLD\0\0\x01".to_vec();
    // It is about the whole Earth.
    out.extend([0; 10]);
    out.extend(end.to_le_bytes());
    out.push(named.len() as u8);
    for (layer, (name, tree)) in named.iter().enumerate() {
        out.extend(name.as_bytes());
        out.resize(out.len() + 8 - name.len(), 0);
        out.extend([tree.kind, 1, tree.levels]);
        let mut largest = [0; 6];
        for block in blocks.iter().filter(|block| block.layer == layer) {
            largest.iter_mut().zip(block.extent()).for_each(|(most, n)| *most = n.max(*most));
        }
        out.extend(largest.iter().flat_map(|n| n.to_le_bytes()));
        let first = places[&(layer, None)];
        out.extend(blocks[first].place(&written[first]));
    }
    out.extend(crc32(&out).to_le_bytes());
    out.extend(written.iter().flatten());
    Ok(out)
}

/// Bytes before the first layer, and for each of them.
const HEAD: usize = 8 + 10 + 8 + 1;
const LAYER: usize = 8 + 3 + 24 + PLACE;

/// Where a tile is on Hilbert's curve through all of its level.
fn along(tile: Tile) -> u64 {
    let (mut x, mut y) = (tile.x, tile.y);
    let mut at = u64::from(tile.face);
    for bit in (0..tile.level).rev() {
        let (right, upper) = (x >> bit & 1, y >> bit & 1);
        at = 4 * at + u64::from((3 * right) ^ upper);
        let rest = (1 << bit) - 1;
        (x, y) = (x & rest, y & rest);
        if upper == 0 {
            if right == 1 {
                (x, y) = (rest - x, rest - y);
            }
            (x, y) = (y, x);
        }
    }
    at
}

// -------------------------------------------------------------------------------------- blocks --

struct Chain<'a> {
    /// 64 more for a dash.
    rank: u8,
    corners: &'a [Corner],
}

struct Piece {
    tile: Tile,
    /// 0 nothing, 1 all, 2 or 3 a part.
    cover: usize,
    quarters: Option<usize>,
    /// Which piece it is a quarter of, and which quarter.
    above: Option<(usize, usize)>,
    chains: core::ops::Range<usize>,
    /// How much of a slot it needs.
    takes: usize,
}

/// Areas or lines, as they are written.
struct Tree<'a> {
    kind: u8,
    levels: u8,
    pieces: Vec<Piece>,
    chains: Vec<Chain<'a>>,
}

impl<'a> Tree<'a> {
    fn of(content: Content<'a>, takes: &mut impl FnMut(Content, usize) -> usize) -> Self {
        let (kind, levels, mut pieces, chains): (_, _, Vec<Piece>, Vec<Chain>) = match content {
            Content::Areas(mosaic) => {
                let pieces = mosaic.pieces().iter().enumerate().map(|(i, piece)| {
                    let cover = match piece.cover {
                        Cover::None => 0,
                        Cover::All => 1,
                        Cover::Part { corner } => 2 + usize::from(corner),
                    };
                    let (quarters, takes) = (piece.quarters(), takes(content, i));
                    Piece { tile: piece.tile, cover, quarters, above: None, chains: mosaic.numbers(i), takes }
                });
                let chains = (0..mosaic.size().chains).map(|n| Chain { rank: 0, corners: mosaic.chain(n) });
                (1, mosaic.levels(), pieces.collect(), chains.collect())
            }
            Content::Lines(strokes) => {
                let pieces = strokes.pieces().iter().enumerate().map(|(i, piece)| {
                    let chains = strokes.numbers(i);
                    let cover = if chains.is_empty() { 0 } else { 2 };
                    Piece { tile: piece.tile, cover, quarters: piece.quarters(), above: None, chains, takes: takes(content, i) }
                });
                let chains = (0..strokes.pieces().len()).flat_map(|i| {
                    // Dashes are the last ones.
                    let whole = strokes.of(i).len() - strokes.dashes(i);
                    let rank = move |n: usize, rank: u8| if n < whole { rank } else { rank + 64 };
                    strokes.of(i).enumerate().map(move |(n, stroke)| Chain { rank: rank(n, stroke.rank), corners: stroke.corners })
                });
                (2, strokes.levels(), pieces.collect(), chains.collect())
            }
        };
        for i in 0..pieces.len() {
            if let Some(quarters) = pieces[i].quarters {
                (0..4).for_each(|q| pieces[quarters + q].above = Some((i, q)));
            }
        }
        Tree { kind, levels, pieces, chains }
    }

    fn blocks(&self, layer: usize, name: &str, bytes: usize, slot: usize) -> Result<Vec<Block>, String> {
        let items: Vec<Vec<Item>> = (0..self.pieces.len()).map(|i| self.items(i)).collect();
        let cut = self.cut([bytes.saturating_mul(8), slot], |i| [items[i].iter().map(Item::bits).sum(), self.pieces[i].takes]);
        let mut all = Vec::new();
        // Blocks to be made: which piece is above each, and with which it begins.
        let mut next = VecDeque::from([(None, 0..6)]);
        while let Some((above, first)) = next.pop_front() {
            let mut pieces: Vec<usize> = first.collect();
            let mut below: Vec<usize> = Vec::new();
            let mut list: Vec<Item> = Vec::new();
            let mut n = 0;
            while let Some(i) = pieces.get(n).copied() {
                let piece = &self.pieces[i];
                let mut mark = piece.cover;
                if let Some(quarters) = piece.quarters {
                    let quarters = quarters..quarters + 4;
                    if cut[i] {
                        mark += 8;
                        below.push(i);
                        next.push_back((Some(i), quarters));
                    } else {
                        mark += 4;
                        pieces.extend(quarters);
                    }
                }
                list.push(Item::Symbol(KIND, mark));
                list.extend(&items[i]);
                n += 1;
            }
            let takes = pieces.iter().fold(0, |all: usize, i| all.saturating_add(self.pieces[*i].takes));
            if takes > slot {
                let tiles = above.map_or("the six faces".into(), |i| format!("the quarters of {:?}", self.pieces[i].tile));
                return Err(format!("{tiles} need {takes}, and a slot has {slot}"));
            }
            let chains = || pieces.iter().flat_map(|i| &self.chains[self.pieces[*i].chains.clone()]);
            all.push(Block {
                layer,
                tile: above.map(|i| self.pieces[i].tile),
                number: self.number(name, above),
                sizes: [pieces.len(), chains().count(), chains().map(|chain| chain.corners.len()).sum()],
                words: below.iter().map(|i| self.words(*i).len()).sum(),
                below: below.iter().map(|i| self.pieces[*i].tile).collect(),
                bits: coded(&list),
                at: 0,
            });
        }
        Ok(all)
    }

    /// Which pieces have their quarters in a block of their own, so that no block has many more bits than
    /// the first of `most`, nor needs more of its slot than the second. From the finest pieces up: a block
    /// takes in all that is below its first pieces, and gives away the heaviest until it fits (Kundu and
    /// Misra 1977). What is heavy goes by that of which it has too much, or by how much more it has of both.
    fn cut(&self, most: [usize; 2], weigh: impl Fn(usize) -> [usize; 2]) -> Vec<bool> {
        let add = |a: [usize; 2], b: [usize; 2]| [0, 1].map(|n| a[n].saturating_add(b[n]));
        let mut cut = vec![false; self.pieces.len()];
        // What is below a piece, as far as it is in the same block.
        let mut below = vec![[0; 2]; self.pieces.len()];
        let mut fit = |first: core::ops::Range<usize>, below: &[[usize; 2]]| {
            let mut finer: Vec<usize> = first.clone().filter(|i| self.pieces[*i].quarters.is_some()).collect();
            let mut own = first.map(&weigh).fold([0; 2], add);
            loop {
                let all = finer.iter().map(|i| below[*i]).fold(own, add);
                let parts = [0, 1].map(|n| all[n] as f64 / most[n].max(1) as f64);
                let more = usize::from(parts[1] > parts[0]);
                let heaviest = (0..finer.len()).max_by_key(|n| (below[finer[*n]][more], finer[*n]));
                let Some(heaviest) = heaviest.filter(|_| parts[more] > 1.0) else { return all };
                cut[finer.swap_remove(heaviest)] = true;
                own = add(own, [8 * PLACE, 0]);
            }
        };
        for i in (0..self.pieces.len()).rev() {
            if let Some(quarters) = self.pieces[i].quarters {
                below[i] = fit(quarters..quarters + 4, &below);
            }
        }
        fit(0..6, &below);
        cut
    }

    /// What a block has to know of the piece above it.
    fn words(&self, i: usize) -> Vec<u32> {
        let mut words = Vec::new();
        for chain in &self.chains[self.pieces[i].chains.clone()] {
            words.extend([u32::from(chain.rank), chain.corners.len() as u32]);
            words.extend(chain.corners.iter().map(|corner| u32::from(corner[0]) | u32::from(corner[1]) << 16));
        }
        words
    }

    /// What makes the sum of the block below a piece, or of the first one, fit nowhere else.
    fn number(&self, name: &str, above: Option<usize>) -> u32 {
        let mut eight = [0; 8];
        eight[..name.len()].copy_from_slice(name.as_bytes());
        let name = u64::from_le_bytes(eight);
        let mut all = vec![name as u32, (name >> 32) as u32];
        if let Some(i) = above {
            let Tile { level, face, x, y } = self.pieces[i].tile;
            all.extend([level.into(), face.into(), x, y]);
            all.extend(self.words(i));
        }
        let mix = |n: u64, k: u32| (n.rotate_left(23) ^ u64::from(k)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        (all.into_iter().fold(0, mix) >> 32) as u32
    }
}

/// Bytes for the place of a block.
const PLACE: usize = 8 + 4 + 24;

struct Block {
    layer: usize,
    /// The tile whose quarters it begins with. The faces have none.
    tile: Option<Tile>,
    /// What its sum has besides that of its bytes.
    number: u32,
    /// Pieces, chains and corners.
    sizes: [usize; 3],
    /// The tiles of the blocks below it, and how many words the pieces above these have.
    below: Vec<Tile>,
    words: usize,
    bits: Vec<u8>,
    at: u64,
}

impl Block {
    fn bytes(&self) -> usize {
        PLACE * self.below.len() + self.bits.len()
    }

    fn extent(&self) -> [u32; 6] {
        let [pieces, chains, corners] = self.sizes;
        [self.bytes(), pieces, chains, corners, self.below.len(), self.words]
            .map(|n| u32::try_from(n).expect("what is in a block is counted with 32 bits"))
    }

    fn place(&self, written: &[u8]) -> Vec<u8> {
        let mut out = self.at.to_le_bytes().to_vec();
        out.extend((crc32(written) ^ self.number).to_le_bytes());
        out.extend(self.extent().iter().flat_map(|n| n.to_le_bytes()));
        out
    }
}

// -------------------------------------------------------------------------------------- pieces --

/// What the bits of a block are made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    /// A symbol of a table.
    Symbol(usize, usize),
    /// Which of so many that are as likely as each other.
    Even(u32, u32),
}

impl Item {
    /// About how many it needs.
    fn bits(&self) -> usize {
        match self {
            Item::Symbol(..) => 4,
            Item::Even(n, _) => n.ilog2() as usize,
        }
    }
}

// The tables, and how many symbols each of them has.
const KIND: usize = 0;
const CHAIN: usize = 1;
const RANK: usize = 2;
const FREE: usize = 3;
const LAST: usize = 4;
const ON: usize = 5;
const SIZE: usize = 7;
const TURN: usize = 12;
const SYMBOLS: [usize; 14] = [12, 4, 8, 4, 38, 38, 38, 14, 14, 14, 14, 14, 16, 16];

const FOLLOWS: usize = 0;
const LEFT_OUT: usize = 1;
const FOLLOWS_NONE: usize = 2;
const NO_MORE: usize = 3;

const STEP: usize = 0;
const END: usize = 1;
const CLOSE: usize = 2;
const GONE: usize = 3;
const KNOWN: usize = 4;
const NEW: usize = 13;
/// So far aside of the straight way a new corner is at most.
const WIDE: i32 = 12;

type P = [i32; 2];
const T: i32 = STEPS as i32;

fn inside(p: P) -> bool {
    p.iter().all(|at| (0..=T).contains(at))
}

fn near(a: P, b: P) -> bool {
    a[0].abs_diff(b[0]) <= 1 && a[1].abs_diff(b[1]) <= 1
}

fn less(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

/// A chain of the piece above as one of its quarters sees it.
struct Above {
    rank: u8,
    corners: Vec<P>,
}

impl Above {
    fn of(chain: &Chain, q: usize) -> Self {
        let origin = [q as i32 % 2 * T, q as i32 / 2 * T];
        let mut corners: Vec<P> = chain.corners.iter().map(|corner| less(corner.map(|at| 2 * i32::from(at)), origin)).collect();
        // A closed chain has no beginning: it is looked at from a corner outside, if one is.
        let last = corners.len() - 1;
        if corners[0] == corners[last] && inside(corners[0]) {
            if let Some(i) = corners.iter().rposition(|p| !inside(*p)) {
                corners.pop();
                corners.rotate_left(i);
                corners.push(corners[0]);
            }
        }
        Self { rank: chain.rank, corners }
    }

    fn at(&self, i: usize) -> Option<P> {
        self.corners.get(i).copied()
    }

    /// The corner before a way that begins there.
    fn before(&self, i: usize) -> P {
        self.corners[i.saturating_sub(1)]
    }

    /// How many different ones there are.
    fn len(&self) -> usize {
        self.corners.len() - usize::from(self.corners[0] == self.corners[self.corners.len() - 1])
    }

    /// Where the next way comes into the quarter, from corner `i` on.
    fn next(&self, i: usize) -> Option<usize> {
        (i..self.corners.len()).find(|i| inside(self.corners[*i]) && (*i == 0 || !inside(self.corners[i - 1])))
    }
}

/// Goes through the ways of the piece above, as the reader does.
struct Ways<'a> {
    all: &'a [Above],
    chain: usize,
    at: usize,
}

impl Ways<'_> {
    /// The next one: its chain, and the corner with which it begins.
    fn next(&mut self) -> Option<At> {
        while let Some(chain) = self.all.get(self.chain) {
            if let Some(at) = chain.next(self.at) {
                self.at = at;
                return Some((self.chain, at));
            }
            (self.chain, self.at) = (self.chain + 1, 0);
        }
        None
    }
}

impl Tree<'_> {
    /// All that is written about a piece, but for its mark.
    fn items(&self, i: usize) -> Vec<Item> {
        let mut out = Vec::new();
        let piece = &self.pieces[i];
        if piece.cover < 2 {
            return out;
        }
        let above: Vec<Above> = match piece.above {
            Some((above, q)) => self.chains[self.pieces[above].chains.clone()].iter().map(|chain| Above::of(chain, q)).collect(),
            None => Vec::new(),
        };
        let chains = &self.chains[piece.chains.clone()];
        let corners: Vec<Vec<P>> = chains.iter().map(|chain| chain.corners.iter().map(|corner| corner.map(i32::from)).collect()).collect();
        let follows = followed(&above, chains, &corners);
        let mut ways = Ways { all: &above, chain: 0, at: 0 };
        let mut coming = ways.next();
        let (mut last, mut rank) = ([T / 2; 2], 0);
        for ((chain, corners), way) in chains.iter().zip(&corners).zip(follows) {
            while way.is_some_and(|way| coming.is_some_and(|coming| coming < way)) {
                out.push(Item::Symbol(CHAIN, LEFT_OUT));
                ways.at += 1;
                coming = ways.next();
            }
            if let Some((above, at)) = way {
                // (The chain before cannot have gone over it: what is outside is two steps away at least,
                // and no corner is that far from the one that it is.)
                debug_assert_eq!(coming, way);
                out.push(Item::Symbol(CHAIN, FOLLOWS));
                ways.at = follow(&mut out, corners, Some((&ways.all[above], at)), last);
                coming = ways.next();
            } else {
                out.push(Item::Symbol(CHAIN, FOLLOWS_NONE));
                if self.kind == 2 {
                    number(&mut out, RANK, u32::from(chain.rank - rank));
                }
                follow(&mut out, corners, None, last);
            }
            (last, rank) = (corners[corners.len() - 1], chain.rank);
        }
        while coming.is_some() {
            out.push(Item::Symbol(CHAIN, LEFT_OUT));
            ways.at += 1;
            coming = ways.next();
        }
        out.push(Item::Symbol(CHAIN, NO_MORE));
        out
    }
}

/// A chain that could follow a way.
struct Pair {
    chain: usize,
    way: At,
    /// How many corners are guided if it does, and others before it as well.
    guided: usize,
    /// The one of these that comes before it.
    from: Option<usize>,
}

/// A chain of the piece above, and one of its corners.
type At = (usize, usize);

/// Which way of the piece above each chain follows, if any: those in the same order that guide the
/// most corners.
fn followed(above: &[Above], chains: &[Chain], corners: &[Vec<P>]) -> Vec<Option<At>> {
    // Ways by their first corners.
    let mut ways = Ways { all: above, chain: 0, at: 0 };
    let mut by_corner: HashMap<P, Vec<At>> = HashMap::new();
    while let Some((chain, at)) = ways.next() {
        (at..at + 4)
            .map_while(|i| above[chain].at(i))
            .take_while(|p| inside(*p))
            .for_each(|p| by_corner.entry(p).or_default().push((chain, at)));
        ways.at += 1;
    }
    let mut pairs: Vec<Pair> = Vec::new();
    for (chain, corners) in corners.iter().enumerate() {
        let around = |p: P| (0..9).map(move |i| [p[0] + i / 3 - 1, p[1] + i % 3 - 1]);
        let mut here: Vec<At> =
            corners.iter().take(8).flat_map(|p| around(*p)).filter_map(|p| by_corner.get(&p)).flatten().copied().collect();
        here.sort_unstable();
        here.dedup();
        // Of the same rank, and not so far away that no step says it.
        here.retain(|(way, at)| {
            let first = less(corners[0], above[*way].before(*at));
            above[*way].rank == chains[chain].rank && ring(first).0 < 1 << (SYMBOLS[SIZE] - 1)
        });
        let before = pairs.len();
        for way in here {
            let best = pairs[..before].iter().enumerate().filter(|(_, pair)| pair.way < way).max_by_key(|(_, pair)| pair.guided);
            let (guided, from) = best.map_or((0, None), |(i, pair)| (pair.guided, Some(i)));
            pairs.push(Pair { chain, way, guided: guided + corners.len(), from });
        }
    }
    let mut follows = vec![None; corners.len()];
    let mut next = pairs.iter().enumerate().max_by_key(|(_, pair)| pair.guided).map(|(i, _)| i);
    while let Some(i) = next {
        follows[pairs[i].chain] = Some(pairs[i].way);
        next = pairs[i].from;
    }
    follows
}

/// The corners of a chain, along a way or by themselves. How far the way was followed.
fn follow(out: &mut Vec<Item>, corners: &[P], way: Option<(&Above, usize)>, end_before: P) -> usize {
    let mut t = way.map_or(0, |(_, at)| at);
    let ahead = |t: usize| way.and_then(|(above, _)| above.at(t));
    let mut last = way.map_or(end_before, |(above, at)| above.before(at));
    let mut table = ON + 1;
    let mut rest = corners.iter().copied().enumerate();
    if way.is_none() {
        rest.next();
        step(out, SIZE + 4, [0, 0], less(corners[0], last));
        (last, table) = (corners[0], FREE);
    }
    for (i, p) in rest {
        if i > 1 && i + 1 == corners.len() && p == corners[0] {
            out.push(Item::Symbol(table, CLOSE));
            return t;
        }
        // One that is known, perhaps after some that are gone.
        let mut found = None;
        for gone in 0..8 {
            let Some(next) = ahead(t + gone) else { break };
            if near(next, p) {
                found = Some((gone, less(p, next)));
            }
            if found.is_some() || !inside(next) {
                break;
            }
        }
        if let Some((gone, [x, y])) = found {
            out.extend(vec![Item::Symbol(table, GONE); gone]);
            out.push(Item::Symbol(table, KNOWN + (3 * x + y + 4) as usize));
            t += gone + 1;
        } else if let Some((aside, along)) = ahead(t).and_then(|next| between(last, next, p)) {
            out.extend([Item::Symbol(table, (NEW as i32 + WIDE + aside) as usize), along]);
        } else {
            out.push(Item::Symbol(table, STEP));
            let before = if i > 1 { less(corners[i - 1], corners[i - 2]) } else { [0, 0] };
            let size = before[0].abs().max(before[1].abs());
            step(out, SIZE + [1, 8, 32].iter().filter(|than| size >= **than).count(), before, less(p, last));
        }
        table = if i > 0 && p.iter().any(|at| *at == 0 || *at == T) {
            LAST
        } else if way.is_some_and(|(above, _)| t < above.len()) {
            ON + usize::from(found.is_some())
        } else if way.is_none() {
            FREE
        } else {
            LAST
        };
        last = p;
    }
    out.push(Item::Symbol(table, END));
    t
}

/// How far aside of the straight way from `a` to `b` the corner `p` is, and how far along it, if it
/// can be said like that.
fn between(a: P, b: P, p: P) -> Option<(i32, Item)> {
    let d = less(b, a);
    let steep = usize::from(d[1].abs() > d[0].abs());
    let long = d[steep].abs();
    let along = (p[steep] - a[steep]) * d[steep].signum();
    if along < 1 || along >= long {
        return None;
    }
    let aside = p[1 - steep] - a[1 - steep] - (((d[1 - steep] + long) * along + long / 2) / long - along);
    (aside.abs() <= WIDE).then_some((aside, Item::Even(long as u32 - 1, along as u32 - 1)))
}

fn number(out: &mut Vec<Item>, table: usize, n: u32) {
    let bits = u32::BITS - n.leading_zeros();
    out.push(Item::Symbol(table, bits as usize));
    if bits > 0 {
        out.push(Item::Even(1 << (bits - 1), n - (1 << (bits - 1))));
    }
}

/// A step, seen from the one before it: how large it is, into which of 16 sectors it goes, and where
/// to in that.
fn step(out: &mut Vec<Item>, size: usize, before: P, step: P) {
    let (large, at) = ring(step);
    number(out, size, large);
    if large == 0 {
        return;
    }
    let sector = 2 * at / large;
    let (large_before, at_before) = ring(before);
    out.push(match (2 * at_before).checked_div(large_before) {
        Some(before) => Item::Symbol(TURN + 1, ((sector + 16 - before) % 16) as usize),
        None => Item::Symbol(TURN, sector as usize),
    });
    let [from, to] = [sector, sector + 1].map(|sector| (sector * large).div_ceil(2));
    out.push(Item::Even(to - from, at - from));
}

/// How large a step is, along the axis along which it is larger, and where on the square of all
/// that are as large: against the clock from the lower right corner.
fn ring([x, y]: P) -> (u32, u32) {
    let large = x.abs().max(y.abs());
    let at = if x == large && y < large {
        large + y
    } else if y == large && x > -large {
        3 * large - x
    } else if x == -large && y > -large {
        5 * large - y
    } else {
        7 * large + x
    };
    (large as u32, at as u32)
}

// ---------------------------------------------------------------------------------------- bits --

/// No code is longer.
const LONGEST: u32 = 9;

/// Tables with the codes that make this the shortest, and all of it in them.
fn coded(items: &[Item]) -> Vec<u8> {
    let mut counts = SYMBOLS.map(|symbols| vec![0u64; symbols]);
    for item in items {
        if let Item::Symbol(table, symbol) = item {
            counts[*table][*symbol] += 1;
        }
    }
    let lengths = counts.map(lengths);
    let codes = lengths.each_ref().map(|lengths| codes(lengths));
    let mut out = Bits::default();
    // The first of two in the lower half of a byte.
    let all: Vec<u32> = lengths.iter().flatten().copied().collect();
    all.chunks(2).for_each(|two| out.put(8, two[1] << 4 | two[0]));
    for item in items {
        match *item {
            Item::Symbol(table, symbol) => out.put(lengths[table][symbol], codes[table][symbol]),
            Item::Even(n, which) => {
                let bits = n.ilog2();
                // So many need one bit less than the others.
                let short = (2 << bits) - n;
                if which < short { out.put(bits, which) } else { out.put(bits + 1, which + short) }
            }
        }
    }
    [out.done(), vec![0; 8]].concat()
}

/// How long the codes are (Huffman 1952): 0 for what does not occur. If one would be longer than may
/// be, rare symbols are taken for more frequent ones.
fn lengths(mut counts: Vec<u64>) -> Vec<u32> {
    // The reader takes only codes that leave nothing open: that takes two at least.
    while counts.iter().filter(|n| **n > 0).count() < 2 {
        *counts.iter_mut().find(|n| **n == 0).expect("a table has two symbols at least") = 1;
    }
    loop {
        // Trees, the lightest first. Each has the symbols in it.
        let mut trees: BinaryHeap<Reverse<(u64, Vec<usize>)>> =
            counts.iter().enumerate().filter(|(_, n)| **n > 0).map(|(symbol, n)| Reverse((*n, vec![symbol]))).collect();
        let mut lengths = vec![0; counts.len()];
        while let (Some(Reverse(one)), Some(Reverse(other))) = (trees.pop(), trees.pop()) {
            let both = [one.1, other.1].concat();
            both.iter().for_each(|symbol| lengths[*symbol] += 1);
            trees.push(Reverse((one.0 + other.0, both)));
        }
        if lengths.iter().all(|length| *length <= LONGEST) {
            return lengths;
        }
        counts.iter_mut().filter(|n| **n > 0).for_each(|n| *n = *n / 2 + 1);
    }
}

/// The codes that belong to these lengths: the shorter ones first, and the symbols in their order.
fn codes(lengths: &[u32]) -> Vec<u32> {
    let (mut code, mut codes) = (0, vec![0; lengths.len()]);
    for length in 1..=LONGEST {
        code *= 2;
        for (symbol, _) in lengths.iter().enumerate().filter(|(_, own)| **own == length) {
            codes[symbol] = code;
            code += 1;
        }
    }
    codes
}

/// The first bit is the highest of its byte.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    open: u32,
    count: u32,
}

impl Bits {
    fn put(&mut self, count: u32, bits: u32) {
        for i in (0..count).rev() {
            self.open = self.open << 1 | bits >> i & 1;
            self.count += 1;
            if self.count == 8 {
                self.bytes.push(self.open as u8);
                (self.open, self.count) = (0, 0);
            }
        }
    }

    fn done(mut self) -> Vec<u8> {
        self.put((8 - self.count) % 8, 0);
        self.bytes
    }
}
