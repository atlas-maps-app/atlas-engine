//! Packs what covers the ground. What is in the file, and how a tile comes out of it again:
//! `crates/atlas_gate/src/cover.rs`.

use super::learn::told;
use super::{CoverLevel, Level, each, hemmed, in_order};
use crate::file::crc32;
use atlas_geo::cover::{CELLS, Room, WHOLE, Weights, chance};
use atlas_geo::cube::{FACES, Tile};
use std::collections::HashMap;

/// A number that says one answer after the other (an arithmetic code).
struct Code {
    /// The lowest number that says what was said so far, and how many there are from it on.
    low: u64,
    range: u32,
    bytes: Vec<u8>,
}

impl Code {
    fn new() -> Self {
        Self { low: 0, range: u32::MAX, bytes: Vec::new() }
    }

    /// The yes has the lower part.
    fn say(&mut self, chance: u32, yes: bool) {
        let bound = self.range / WHOLE * chance;
        if yes {
            self.range = bound;
        } else {
            self.low += u64::from(bound);
            self.range -= bound;
        }
        while self.range < 1 << 24 {
            self.shift();
            self.range <<= 8;
        }
    }

    /// Gives away the highest of the four bytes that are still open.
    fn shift(&mut self) {
        if self.low >> 32 != 0 {
            // One more in the bytes before.
            for byte in self.bytes.iter_mut().rev() {
                *byte = byte.wrapping_add(1);
                if *byte != 0 {
                    break;
                }
            }
        }
        self.bytes.push((self.low >> 24) as u8);
        self.low = (self.low & 0x00ff_ffff) << 8;
    }

    fn end(mut self) -> Vec<u8> {
        // Of all numbers that say the same the one with the most zeros at its end: they are left out.
        let last = self.low + u64::from(self.range) - 1;
        let zeros = (0..32).rev().find(|digits| (last >> digits << digits) >= self.low).unwrap_or(0);
        self.low = last >> zeros << zeros;
        (0..4).for_each(|_| self.shift());
        let long = self.bytes.iter().rposition(|byte| *byte != 0).map_or(0, |last| last + 1);
        self.bytes.truncate(long);
        self.bytes
    }
}

/// What stands in the file for a tile.
enum Packed {
    All(u8),
    Block(Vec<u8>),
}

struct File<'a> {
    levels: &'a [Level],
    /// The answers that tell each tile, without those of which all is of one class.
    answers: Vec<HashMap<Tile, Vec<u8>>>,
    out: Vec<u8>,
    made: Vec<CoverLevel>,
    /// What stands in the blocks of these tiles about their quarters, once those are written.
    lists: HashMap<Tile, Vec<u8>>,
}

fn u40(out: &mut Vec<u8>, number: u64) {
    out.extend_from_slice(&number.to_le_bytes()[..5]);
}

impl File<'_> {
    /// The quarters of a tile, if one of them is made.
    fn finer(&self, tile: Tile) -> Option<[Tile; 4]> {
        let quarters = [0, 1, 2, 3].map(|i| tile.quarter(i));
        let finer = self.levels.get(usize::from(tile.level) + 1)?;
        quarters.iter().any(|quarter| finer.tiles.contains_key(quarter)).then_some(quarters)
    }

    /// Writes the blocks of these tiles, and before them those of all that is finer in their places. Two levels stand together:
    /// right before these are the blocks of their quarters. Whoever reads a little more before a block than it has gets the
    /// next one with it, and has to wait half as often.
    fn piece(&mut self, tiles: &[Tile]) -> Result<Vec<u8>, String> {
        let quarters: Vec<(Tile, [Tile; 4])> = tiles.iter().filter_map(|tile| Some((*tile, self.finer(*tile)?))).collect();
        for quarter in quarters.iter().flat_map(|(_, quarters)| quarters) {
            if let Some(finer) = self.finer(*quarter) {
                let list = self.piece(&finer)?;
                self.lists.insert(*quarter, list);
            }
        }
        for (tile, quarters) in &quarters {
            let list = self.together(quarters)?;
            self.lists.insert(*tile, list);
        }
        self.together(tiles)
    }

    /// Writes the blocks of these tiles, one after the other, and gives back what their list says of them.
    fn together(&mut self, tiles: &[Tile]) -> Result<Vec<u8>, String> {
        let mut packed = Vec::with_capacity(tiles.len());
        for tile in tiles {
            packed.push(self.packed(*tile)?);
        }
        let mut list = Vec::new();
        u40(&mut list, if packed.iter().any(|packed| matches!(packed, Packed::Block(_))) { self.out.len() as u64 } else { 0 });
        for packed in packed {
            let (what, sum) = match packed {
                Packed::All(class) => (u32::from(class), 0),
                Packed::Block(bytes) => {
                    self.out.extend_from_slice(&bytes);
                    (bytes.len() as u32 + 16, crc32(&bytes))
                }
            };
            if what > 16 + atlas_gate::Cover::LONGEST {
                return Err(format!("a tile that takes {} bytes", what - 16));
            }
            list.extend_from_slice(&what.to_le_bytes()[..3]);
            list.extend_from_slice(&sum.to_le_bytes());
        }
        Ok(list)
    }

    /// What stands in the file for a tile. The blocks of all that is finer in its place are written by now.
    fn packed(&mut self, tile: Tile) -> Result<Packed, String> {
        let level = usize::from(tile.level);
        let Some(kept) = self.levels[level].tiles.get(&tile) else { return Ok(Packed::All(self.levels[level].beyond)) };
        let own = &mut self.made[level];
        own.tiles += 1;
        for (x, y) in (0..CELLS).flat_map(|y| (0..CELLS).map(move |x| (x, y))) {
            own.cells[usize::from(kept.at(x, y))] += 1;
        }
        let list = self.lists.remove(&tile);
        let Some(answers) = self.answers[level].remove(&tile) else {
            // All of its quarters have to be as it is.
            let class = kept.at(0, 0);
            let same = [&[0; 5][..], &[class, 0, 0, 0, 0, 0, 0].repeat(4)].concat();
            if list.as_ref().is_none_or(|list| *list == same) {
                self.made[level].plain += 1;
                return Ok(Packed::All(class));
            }
            return Err(format!("{tile:?} has something finer in it than its answers say"));
        };
        let block = [&[u8::from(list.is_some())][..], &list.unwrap_or_default(), &answers].concat();
        self.made[level].bytes += block.len();
        Ok(Packed::Block(block))
    }
}

/// The file that the engine reads, and what became of each level.
pub fn file(levels: &[Level], weights: &Weights, notice: &str, threads: usize) -> Result<(Vec<u8>, Vec<CoverLevel>), String> {
    // From the last level on: what is not of one class there cannot be on the one before it.
    let mut answers: Vec<HashMap<Tile, Vec<u8>>> = Vec::new();
    for (number, level) in levels.iter().enumerate().rev() {
        let finer = answers.last();
        let tiles = in_order(level.tiles.keys().copied().collect());
        let packed = each(&tiles, threads, Room::default, |room, tile| {
            let cells = hemmed(level, *tile);
            // One that has no answers is of one class with its hem and all that is finer in it, and so is one that was not made.
            let whole = |quarter: Tile| !finer.is_some_and(|finer| finer.contains_key(&quarter));
            let same = |quarter: Tile| {
                let level = &levels[number + 1];
                Some(level.tiles.get(&quarter).map_or(level.beyond, |kept| kept.at(0, 0))) == cells.one()
            };
            let quarters = [0, 1, 2, 3].map(|i| tile.quarter(i));
            if cells.one().is_some() && (finer.is_none() || quarters.iter().all(|quarter| whole(*quarter) && same(*quarter))) {
                return Ok(None);
            }
            let mut code = Code::new();
            told(levels, *tile, &cells, room, |by, yes| {
                code.say(chance(by.iter().map(|place| i32::from(weights[*place])).sum()), yes);
            })?;
            Ok(Some(code.end()))
        })?;
        answers.push(tiles.into_iter().zip(packed).filter_map(|(tile, packed)| Some((tile, packed?))).collect());
    }
    answers.reverse();

    let mut out = b"COVER\x01".to_vec();
    out.push(levels.len() as u8);
    out.extend((notice.len() as u16).to_le_bytes());
    out.extend(notice.as_bytes());
    out.extend(weights.iter().map(|weight| *weight as u8));
    let head = out.len();
    let mut file = File { levels, answers, out, made: vec![CoverLevel::default(); levels.len()], lists: HashMap::new() };
    let faces: Vec<Tile> = (0..FACES).map(Tile::whole).collect();
    let list = file.piece(&faces)?;
    let sum = crc32(&[&file.out[..head], &list].concat());
    file.out.extend_from_slice(&list);
    file.out.extend(sum.to_le_bytes());
    Ok((file.out, file.made))
}
