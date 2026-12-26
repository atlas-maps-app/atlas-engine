//! What covers a country, out of the areas in a file of OpenStreetMap: which there are, who is on top, and which class each cell of a map has.
//!
//! The file is read three times, but no part of it more than twice: first the relations, then the ways that have a kind or are asked for by these,
//! then the places that they go through. How much memory that takes goes by what is wanted, and not by the size of the file.

use super::Sheet;
use super::kinds;
use super::outlines::{self, CELLS, Outlines, Rings};
use crate::buildings::{Id, Rows, joined};
use atlas_gate::osm::{Block, Kind, Mark, Pieces, Tags};
use atlas_geo::Place;
use atlas_geo::cover::{CLASSES, UNKNOWN};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Reads these bytes of a file, in place of what the list held.
type Reading<'a> = dyn FnMut(Range<u64>, &mut Vec<u8>) -> Result<(), String> + 'a;

/// A file of OpenStreetMap that whoever calls has open.
pub struct Extract<'a> {
    /// In bytes.
    pub size: u64,
    /// As many bytes as one of its blocks may take.
    pub limit: usize,
    /// As many corners as all may have that is wanted of it. Each takes up to 40 bytes for a while. And so many times may something be in a
    /// sheet of the map, for 4 bytes each.
    pub corners: usize,
    pub read: &'a mut Reading<'a>,
}

/// What of the Earth is looked at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Within<'a> {
    /// A country, by the two letters that it has in ISO 3166-1. All of its border has to be in the file.
    Country(&'a str),
    /// From one corner to the other: the south-west and the north-east.
    Box([Place; 2]),
}

/// Why something is left out though it has a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Left {
    /// Its outline does not close.
    Open,
    /// Not all of it is in the file.
    Missing,
    /// It has no way of its own, but only relations or places, or nothing.
    NoWays,
    /// There is nothing inside of its outline.
    Empty,
}

/// Something that covers the ground.
struct Shape {
    class: u8,
    id: Id,
    rings: Rings,
    square_km: f64,
}

/// What covers a part of the Earth.
pub struct Shapes {
    outlines: Outlines,
    /// From the lowest to the one on top.
    shapes: Vec<Shape>,
    border: Rings,
    sheets: Vec<Sheet>,
    /// Where each sheet is in the list of them.
    numbers: HashMap<[u32; 2], usize>,
    /// Which shapes are in each sheet, from the lowest on.
    there: Vec<Vec<u32>>,
    /// What is left out, with its number in OpenStreetMap.
    pub left: Vec<(Id, Left)>,
    /// What is there as its ways say, though it has relations among its members too. These are not followed: they say themselves what they are.
    pub nested: Vec<Id>,
    /// So many ways are left out because a relation says the same of them.
    pub twice: usize,
    /// So many shapes are nowhere in what is looked at.
    pub outside: usize,
    /// Up to when the file has what was changed, in seconds since the beginning of 1970, if it says so.
    pub as_of: Option<i64>,
    /// Where one gets what has been changed since then, if it says so. (Nobody has checked that it is an address.)
    pub updates: Option<String>,
}

/// Reads blocks from where the file is on, until it is said that this is enough.
fn blocks(pieces: &mut Pieces, extract: &mut Extract, mut see: impl FnMut(Mark, &Block) -> Result<bool, String>) -> Result<(), String> {
    let (mut block, mut bytes) = (Block::default(), Vec::new());
    while let Some(range) = pieces.wants().map_err(|refused| refused.to_string())? {
        (extract.read)(range, &mut bytes)?;
        // (Not earlier: before the first block the file has its header, and that is read once only.)
        let mark = pieces.mark();
        if pieces.take(&bytes, &mut block).map_err(|refused| refused.to_string())? && !see(mark, &block)? {
            break;
        }
    }
    Ok(())
}

/// Relations that are wanted.
#[derive(Default)]
struct Relations {
    /// What each is, or `None` for a border.
    all: Vec<(i64, Option<u8>)>,
    /// Whether it has relations among its members.
    nested: Vec<bool>,
    /// The ways that each is made of, and whether they go round it.
    members: Rows,
    outer: Vec<bool>,
    /// Where the first block with ways begins.
    ways: Option<Mark>,
}

/// The class of an area with these tags.
fn class(tags: Tags) -> Option<u8> {
    kinds::class(|key| tags.get(key))
}

impl Relations {
    fn read(pieces: &mut Pieces, extract: &mut Extract, within: Within) -> Result<Self, String> {
        let mut new = Self::default();
        let is_border = |tags: Tags| {
            let Within::Country(code) = within else { return false };
            let is = |key: &str, value: &str| tags.get(key) == Some(value);
            is("boundary", "administrative") && is("admin_level", "2") && (is("ISO3166-1", code) || is("ISO3166-1:alpha2", code))
        };
        let most = extract.corners;
        blocks(pieces, extract, |mark, block| {
            if new.ways.is_none() && block.ways().len() > 0 {
                new.ways = Some(mark);
            }
            for relation in block.relations() {
                let class = class(relation.tags).filter(|_| relation.tags.get("type") == Some("multipolygon"));
                for what in [is_border(relation.tags).then_some(None), class.map(Some)].into_iter().flatten() {
                    new.all.push((relation.id, what));
                    new.nested.push(relation.members().any(|(kind, ..)| kind == Kind::Relation));
                    // (Whoever names a way twice does not mean that it is round nothing.)
                    let mut seen = HashSet::new();
                    let ways = relation.members().filter(|(kind, id, _)| *kind == Kind::Way && seen.insert(*id));
                    let ways: Vec<(i64, bool)> = ways.map(|(_, id, role)| (id, role != "inner")).collect();
                    new.members.push(ways.iter().map(|way| way.0));
                    new.outer.extend(ways.iter().map(|way| way.1));
                }
            }
            // (They take less than a corner does.)
            has_room(most, new.members.all.len() + new.all.len())?;
            Ok(true)
        })?;
        Ok(new)
    }
}

/// Ways that are wanted, in the order of their numbers.
#[derive(Default)]
struct Ways {
    /// What each is, if it is something by itself.
    all: Vec<(i64, Option<u8>)>,
    nodes: Rows,
}

impl Ways {
    fn read(pieces: &mut Pieces, extract: &mut Extract, relations: &Relations) -> Result<Self, String> {
        let mut new = Self::default();
        let Some(mark) = relations.ways else { return Ok(new) };
        let mut asked = relations.members.all.clone();
        asked.sort_unstable();
        asked.dedup();
        pieces.go_to(mark);
        let most = extract.corners;
        blocks(pieces, extract, |_, block| {
            for way in block.ways() {
                let class = class(way.tags);
                if class.is_some() || asked.binary_search(&way.id).is_ok() {
                    new.all.push((way.id, class));
                    new.nodes.push(way.nodes.iter().copied());
                }
            }
            has_room(most, new.nodes.all.len() + new.all.len())?;
            Ok(block.relations().len() == 0)
        })?;
        Ok(new)
    }

    fn find(&self, id: i64) -> Option<usize> {
        self.all.binary_search_by_key(&id, |way| way.0).ok()
    }
}

/// Whether so many corners are not too many.
fn has_room(most: usize, corners: usize) -> Result<(), String> {
    if corners > most { Err(format!("what is wanted has more than {most} corners")) } else { Ok(()) }
}

/// Rings, by the numbers of the nodes at their corners, and then by their places.
#[derive(Default)]
struct Corners {
    rows: Rows,
}

/// Stands for a place that is not in the file.
const NOWHERE: i64 = i64::MIN;

impl Corners {
    /// Adds rings, and says which ones they are. The first node of each comes again at its end.
    fn push<'a>(&mut self, rings: impl Iterator<Item = &'a [i64]>) -> Range<usize> {
        let first = self.rows.ends.len();
        rings.for_each(|ring| self.rows.push(ring[1..].iter().copied()));
        first..self.rows.ends.len()
    }

    /// Finds the places of all nodes, and puts them there instead of the nodes.
    fn find(&mut self, extract: &mut Extract) -> Result<(), String> {
        let mut nodes = self.rows.all.clone();
        nodes.sort_unstable();
        nodes.dedup();
        nodes.shrink_to_fit();
        let mut places = vec![NOWHERE; nodes.len()];
        let mut next = 0;
        // Both are in the order of their numbers.
        blocks(&mut Pieces::new(extract.size, extract.limit), extract, |_, block| {
            for node in block.nodes() {
                next += nodes[next..].iter().take_while(|wanted| **wanted < node.id).count();
                if nodes.get(next) == Some(&node.id) {
                    places[next] = i64::from(node.place.lat()) << 32 | i64::from(node.place.lon() as u32);
                }
            }
            Ok(block.ways().len() + block.relations().len() == 0)
        })?;
        self.rows.all.iter_mut().for_each(|node| *node = nodes.binary_search(node).map_or(NOWHERE, |i| places[i]));
        Ok(())
    }

    /// Puts rings to the outlines, if all of their places are known.
    fn put(&self, rings: Range<usize>, outlines: &mut Outlines) -> Option<Rings> {
        let is_there = rings.clone().all(|ring| self.rows.row(ring).iter().all(|place| *place != NOWHERE));
        let first = outlines.len();
        is_there.then(|| {
            let place = |place: &i64| Place::new((place >> 32) as i32, *place as i32);
            rings.for_each(|ring| outlines.push(self.rows.row(ring).iter().filter_map(place)));
            first..outlines.len()
        })
    }
}

/// What is wanted of a file, and how the rings of it go. Nothing says yet where that is not whole.
struct Found {
    relations: Relations,
    /// What each way is, if it is something by itself.
    ways: Vec<(i64, Option<u8>)>,
    corners: Corners,
    /// Which of the rings are those of each relation, and of each way that is something by itself.
    of_relations: Vec<Result<Range<usize>, Left>>,
    of_ways: Vec<(usize, Result<Range<usize>, Left>)>,
    as_of: Option<i64>,
    updates: Option<String>,
}

impl Found {
    fn read(extract: &mut Extract, within: Within) -> Result<Self, String> {
        let mut pieces = Pieces::new(extract.size, extract.limit);
        let relations = Relations::read(&mut pieces, extract, within)?;
        let ways = Ways::read(&mut pieces, extract, &relations)?;
        let mut corners = Corners::default();
        let mut of_relations = Vec::with_capacity(relations.all.len());
        for i in 0..relations.all.len() {
            let nodes = |id: &i64| ways.find(*id).map(|way| ways.nodes.row(way));
            let there: Option<Vec<&[i64]>> = relations.members.row(i).iter().map(nodes).collect();
            let there = there.ok_or(Left::Missing).and_then(|ways| if ways.is_empty() { Err(Left::NoWays) } else { Ok(ways) });
            let rings = there.and_then(|ways| joined(&ways).ok_or(Left::Open));
            of_relations.push(rings.map(|rings| corners.push(rings.iter().map(|(_, nodes)| &nodes[..]))));
            has_room(extract.corners, corners.rows.all.len())?;
        }
        let mut of_ways = Vec::new();
        for (i, _) in ways.all.iter().enumerate().filter(|(_, (_, class))| class.is_some()) {
            let nodes = ways.nodes.row(i);
            let is_closed = nodes.len() > 1 && nodes.first() == nodes.last();
            of_ways.push((i, if is_closed { Ok(corners.push(std::iter::once(nodes))) } else { Err(Left::Open) }));
        }
        has_room(extract.corners, corners.rows.all.len())?;
        let Ways { all: ways, nodes } = ways;
        // (That is room for the places.)
        drop(nodes);
        corners.find(extract)?;
        let updates = pieces.updates().map(str::to_string);
        Ok(Self { relations, ways, corners, of_relations, of_ways, as_of: pieces.as_of(), updates })
    }
}

/// What is whole of that, and where.
struct Known {
    outlines: Outlines,
    shapes: Vec<Shape>,
    border: Rings,
    left: Vec<(Id, Left)>,
    nested: Vec<Id>,
    twice: usize,
}

impl Known {
    fn new(found: Found, within: Within) -> Result<Self, String> {
        let Found { relations, ways, corners, of_relations, of_ways, .. } = found;
        let (mut outlines, mut left) = (Outlines::new(corners.rows.all.len() + 4), Vec::new());
        // The outlines of something, and how much ground is inside.
        let mut put = |id: Id, rings: Result<Range<usize>, Left>, outlines: &mut Outlines| {
            let rings = rings.and_then(|rings| corners.put(rings, outlines).ok_or(Left::Missing));
            let found = rings.map(|rings| (rings.clone(), outlines.square_km(rings)));
            let found = found.and_then(|found| if found.1 > 0.0 { Ok(found) } else { Err(Left::Empty) });
            found.map_err(|why| left.push((id, why))).ok()
        };
        let (mut shapes, mut borders, mut nested) = (Vec::new(), Vec::new(), Vec::new());
        let mut is_said = vec![false; ways.len()];
        for (i, rings) in of_relations.into_iter().enumerate() {
            let (id, class) = relations.all[i];
            let Some((rings, square_km)) = put(Id::Relation(id), rings, &mut outlines) else { continue };
            let Some(class) = class else {
                borders.push((rings, square_km));
                continue;
            };
            shapes.push(Shape { class, id: Id::Relation(id), rings, square_km });
            nested.extend(relations.nested[i].then_some(Id::Relation(id)));
            // What a relation says of an area the way round it often says too. But only the relation knows its holes.
            let members = relations.members.range(i);
            for (way, _) in relations.members.all[members.clone()].iter().zip(&relations.outer[members]).filter(|(_, outer)| **outer) {
                let Ok(way) = ways.binary_search_by_key(way, |way| way.0) else { continue };
                is_said[way] |= ways[way].1 == Some(class);
            }
        }
        let mut twice = 0;
        for (way, rings) in of_ways {
            let (id, Some(class)) = ways[way] else { continue };
            if is_said[way] {
                twice += 1;
            } else if let Some((rings, square_km)) = put(Id::Way(id), rings, &mut outlines) {
                shapes.push(Shape { class, id: Id::Way(id), rings, square_km });
            }
        }
        let border = match within {
            Within::Box([low, high]) => {
                let corners = [(low, low), (low, high), (high, high), (high, low)];
                let first = outlines.len();
                outlines.push(corners.into_iter().filter_map(|(lat, lon)| Place::new(lat.lat(), lon.lon())));
                first..outlines.len()
            }
            Within::Country(code) => {
                // Some countries have two borders, one of them round their sea as well. The other one is taken.
                let smallest = borders.into_iter().min_by(|a, b| a.1.total_cmp(&b.1));
                let why = || match relations.all.iter().find(|(_, class)| class.is_none()) {
                    None => format!("nothing in the file says that it is the border of {code}"),
                    Some((id, _)) => {
                        format!("the border of {code}, relation {id}, is not there as a whole: the file is not that of a country")
                    }
                };
                smallest.ok_or_else(why)?.0
            }
        };
        Ok(Self { outlines, shapes, border, left, nested, twice })
    }
}

impl Shapes {
    /// Cells to a degree, both ways. ([`crate::ClassMap`] says what a map is.)
    pub const PER_DEGREE: u32 = outlines::PER_DEGREE;
    /// Cells along a side of a sheet. Each of them is one part.
    pub const CELLS: u32 = CELLS;

    /// Finds everything that covers a part of the Earth.
    pub fn new(mut extract: Extract, within: Within) -> Result<Self, String> {
        let found = Found::read(&mut extract, within)?;
        let (as_of, updates) = (found.as_of, found.updates.clone());
        let Known { outlines, mut shapes, border, left, nested, twice } = Known::new(found, within)?;
        // Who is on top: water and ice over everything else. Of others, and among these, the smaller one.
        shapes.sort_by(|a, b| {
            let over = |shape: &Shape| kinds::is_over_others(shape.class);
            over(a).cmp(&over(b)).then(b.square_km.total_cmp(&a.square_km)).then(a.id.cmp(&b.id))
        });
        let around = outlines.around(border.clone());
        let sheets = outlines.sheets(border.clone()).ok_or("it is too large to be a country")?;
        let numbers: HashMap<[u32; 2], usize> = sheets.iter().enumerate().map(|(i, sheet)| (sheet.place, i)).collect();
        let (mut there, mut outside, mut times) = (vec![Vec::new(); sheets.len()], 0, 0);
        for (i, shape) in shapes.iter().enumerate() {
            let near = outlines.around(shape.rings.clone()).and(&around);
            let its = near.iter().flat_map(|near| near.sheets()).filter_map(|place| numbers.get(&place));
            let in_so_many = its.map(|sheet| there[*sheet].push(i as u32)).count();
            outside += usize::from(in_so_many == 0);
            times += in_so_many;
            // (A file of a few KB can hold things that all lie over a whole continent.)
            if times > extract.corners {
                return Err(format!("what is wanted lies over the sheets of the map more than {} times", extract.corners));
            }
        }
        Ok(Self { outlines, shapes, border, sheets, numbers, there, left, nested, twice, outside, as_of, updates })
    }

    /// How many shapes there are, and how many corners they have.
    pub fn count(&self) -> [usize; 2] {
        [self.shapes.len(), self.shapes.iter().map(|shape| self.outlines.corners(shape.rings.clone())).sum()]
    }

    /// The sheets of the map in which something of the country is.
    pub fn sheets(&self) -> &[Sheet] {
        &self.sheets
    }

    /// The classes of the cells of a sheet, row by row from the north-west on. Beyond the border nothing is known.
    pub fn classes(&self, sheet: usize) -> Vec<u8> {
        self.seen(sheet).into_iter().map(|class| if class == BEYOND { UNKNOWN } else { class }).collect()
    }

    /// The same, with [`BEYOND`] for what is beyond the border.
    fn seen(&self, sheet: usize) -> Vec<u8> {
        let side = CELLS as usize;
        let mut rows = vec![Vec::new(); side];
        let mut classes = vec![UNKNOWN; side * side];
        for shape in self.there[sheet].iter().map(|i| &self.shapes[*i as usize]) {
            let fill = |row: usize, cells: Range<usize>| classes[row * side..][cells].fill(shape.class);
            self.outlines.fill(shape.rings.clone(), self.sheets[sheet], &mut rows, fill);
        }
        let mut inside = vec![BEYOND; side * side];
        self.outlines.fill(self.border.clone(), self.sheets[sheet], &mut rows, |row, cells| {
            let cells = row * side + cells.start..row * side + cells.end;
            inside[cells.clone()].copy_from_slice(&classes[cells]);
        });
        inside
    }

    /// How much ground each class covers, in square kilometres on a ball.
    pub fn square_km(&self, threads: usize) -> Result<[f64; CLASSES as usize], String> {
        let sheets: Vec<usize> = (0..self.sheets.len()).collect();
        let of_sheets = super::each(
            &sheets,
            threads,
            || (),
            |(), sheet| {
                let mut count = [0u32; CLASSES as usize];
                self.seen(*sheet).into_iter().filter(|class| *class != BEYOND).for_each(|class| count[usize::from(class)] += 1);
                // (The middle of a sheet stands for all of it: it is 5 km from north to south.)
                let lat = 90.0 - (f64::from(self.sheets[*sheet].place[1]) + 0.5) * f64::from(CELLS) / f64::from(Self::PER_DEGREE);
                let km = 111.2 / f64::from(Self::PER_DEGREE);
                Ok(count.map(|n| f64::from(n) * km * km * lat.to_radians().cos()))
            },
        )?;
        Ok(std::array::from_fn(|class| of_sheets.iter().map(|sheet| sheet[class]).sum()))
    }

    /// The class at a place, asked of the shapes themselves. `None` beyond the border.
    pub fn at(&self, place: Place) -> Option<u8> {
        let sheet = outlines::Around::of(std::iter::once(place)).sheets().next()?;
        let there = &self.there[*self.numbers.get(&sheet)?];
        let holds = |rings: &Rings| self.outlines.holds(rings.clone(), place);
        holds(&self.border).then(|| {
            let on_top = there.iter().rev().map(|i| &self.shapes[*i as usize]).find(|shape| holds(&shape.rings));
            on_top.map_or(UNKNOWN, |shape| shape.class)
        })
    }
}

/// Stands for what is beyond the border.
const BEYOND: u8 = u8::MAX;
