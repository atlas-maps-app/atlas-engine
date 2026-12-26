//! Buildings out of OpenStreetMap: from outlines and tags to solids in the tiles of the globe.
//!
//! 1. What says that it is a building or a part of one is looked up in the file ([`gather`]), and
//!    how high it is in what its tags say ([`heights`]).
//! 2. Parts are put to the buildings that they belong to ([`parts`]).
//! 3. A building goes to the tile that its middle is in, with all of its parts. Their corners are
//!    taken to the plane that touches the ellipsoid in the middle of that tile, and rounded to the
//!    steps of the tile (`atlas_buildings::steps`).
//! 4. Outlines that no mesh could be made of are repaired ([`outline`]). Where parts say what a
//!    building looks like, its own outline is left out.
//! 5. A roof is laid on what is left ([`roofs`]).
//!
//! Nothing is left out in silence: [`Counts`] says what became of everything.

mod file;
mod gather;
mod heights;
mod hipped;
mod outline;
mod parts;
mod roofs;
mod skeleton;

pub use file::{Written, check, write};
pub use gather::Id;
pub use outline::Outline;
pub use roofs::Kind;
pub use skeleton::{Skeleton, skeleton};

use atlas_buildings::{CORNERS, steps};
use atlas_geo::cube::{Tile, to_unit};
use atlas_geo::{Place, Plane, enu_basis, geodetic_to_ecef};
use atlas_math::DVec3;
use gather::{Area, Gathered};
pub(crate) use gather::{Rows, joined};
use heights::{Heights, Said};
use outline::{Clean, Corner, common, size, without};
use parts::{Group, Grouped};
use roofs::Wish;
use std::collections::BTreeMap;

/// The level of the tiles in which buildings are. They are 780 m wide in the middle of a face of
/// the cube, and 370 m at its corners.
pub const LEVEL: u8 = 14;
/// What reaches too far out of its tile goes to a larger one. What does not even fit in one of
/// these, up to 12 km wide, is no building.
const LARGEST: u8 = 10;
/// If its parts leave no more than this of a building, they are all there is of it. (streets.gl's
/// rule: `VectorBuildingOutlinesCleaner.ts`, <https://github.com/StrandedKitty/streets-gl>, MIT
/// License, Copyright (c) 2020-2023 StrandedKitty: `docs/port/streets-gl-LICENSE.txt`.)
const LEFT: f64 = 0.1;
/// If they leave more than this, only what stands out of it has been mapped.
const MOST: f64 = 0.5;
/// A building whose height differs by no more than this from that of its highest part, in metres,
/// says how high that one is.
const SAME: f64 = 0.5;
/// Walls that go along each other for so many metres are beside each other.
const BESIDE: f64 = 1.0;

/// What stands on the ground, or is held up by something that does: an outline from one height to
/// another, with a roof. `atlas_buildings::Solid` says what the numbers mean.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Solid {
    pub corners: Vec<[i16; 2]>,
    pub ends: Vec<u16>,
    pub bottom: i16,
    pub top: i16,
    /// Whether nobody says how high it is. (Whoever makes a mesh of it need not know.)
    pub guessed: bool,
    pub roof: Roof,
}

/// `atlas_buildings::Roof` says what the numbers mean.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roof {
    pub rises: Vec<i16>,
    pub nodes: Vec<[i16; 3]>,
    pub normals: Vec<[i8; 2]>,
    pub ways: Vec<u16>,
    pub ends: Vec<u16>,
    pub faces: Vec<u16>,
}

impl Solid {
    /// How high it is with its roof.
    pub fn highest(&self) -> i32 {
        let nodes = self.roof.nodes.iter().map(|node| node[2]);
        i32::from(self.top) + i32::from(self.roof.rises.iter().copied().chain(nodes).fold(0, i16::max))
    }

    /// As whoever makes a mesh of it wants it.
    pub fn view(&self) -> atlas_buildings::Solid<'_> {
        let Roof { rises, nodes, normals, ways, ends, faces } = &self.roof;
        let roof = atlas_buildings::Roof { rises, nodes, normals, ways, ends, faces };
        atlas_buildings::Solid { corners: &self.corners, ends: &self.ends, bottom: self.bottom, top: self.top, roof }
    }
}

/// Everything that stands on the same ground: a building with its parts, or what they leave of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Building {
    pub id: Id,
    pub solids: Vec<Solid>,
}

/// What became of everything that says it is a building or a part of one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub said: u32,
    /// Of these: what is a part of a building.
    pub parts: u32,
    /// These are all the others.
    pub built: u32,
    /// Said a second time by a relation that has it as an outline.
    pub twice: u32,
    /// Its outline does not close, or not all of it is in the file.
    pub open: u32,
    /// It is not there yet, or not any more.
    pub gone: u32,
    /// It lies in the ground.
    pub under: u32,
    /// It is a sheet: it ends where it begins.
    pub sheet: u32,
    /// There is nothing inside of its outline.
    pub empty: u32,
    /// It is larger than any building.
    pub huge: u32,
    /// Its parts are where it is.
    pub covered: u32,

    /// Places that say they are a building. Nobody knows how large it is, so nothing is built of
    /// them, and they are in none of the other counts.
    pub points: u32,

    /// Ways that a relation names once more. They are left out there, and in none of the other counts.
    pub repeated: u32,

    /// Of those that are built: outlines that cross or touch themselves or each other.
    pub cut: u32,
    /// Those that are in several pieces.
    pub parted: u32,
    /// Pieces of them that were left out, because they are as thin as what comes of rounding.
    pub thin: u32,
    /// Buildings of which only that is there what their parts leave of them.
    pub rest: u32,
    /// Those of them that say no more than how high their highest part is. So the rest is as high as
    /// a part beside it, or as others of its kind.
    pub lowered: u32,
    /// Parts that no building is there for.
    pub alone: u32,
    /// What a relation calls a part of a building that is far from there. That is as if nobody had said
    /// it.
    pub apart: u32,
    /// Those of which nobody says how high they are. They are as high as others of their kind, or as a
    /// part beside them.
    pub guessed: u32,
    /// Tags that should say something about heights or roofs, and do not.
    pub nonsense: u32,
    /// How many roofs there are of each of [`Kind::ALL`], but for the flat ones: those are all the
    /// others. (What is in several pieces has a roof on each.)
    pub roofs: [u32; Kind::ALL.len()],
    /// Those of a shape that is not known here. They are flat.
    pub strange: u32,
    /// Those of a shape that cannot be made on their outline, nor one like it. They are flat as
    /// well.
    pub plain: u32,
}

/// The buildings of a file, in the order in which they stand there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Buildings {
    pub tiles: BTreeMap<Tile, Vec<Building>>,
    pub counts: Counts,
}

/// Where the middle of a building is, seen from the centre of the Earth.
fn middle(rings: &[Vec<Place>]) -> DVec3 {
    let all = rings.iter().flatten().map(|place| to_unit(geodetic_to_ecef(place.geodetic(0.0))));
    all.fold(DVec3::ZERO, |sum, p| sum + p).normalize()
}

/// The corners in steps of a tile. `None` if one is so far away that it cannot be counted.
fn rounded(rings: &[Vec<Place>], tile: Tile) -> Option<Vec<Vec<Corner>>> {
    let (plane, steps) = (Plane::of(tile), steps(tile.level));
    let round = |place: &Place| {
        let p = plane.from_world(geodetic_to_ecef(place.geodetic(0.0)));
        let [x, y] = [p.x, p.y].map(|metres| (metres * steps).round());
        (x.abs().max(y.abs()) <= f64::from(i16::MAX)).then_some([x as i32, y as i32])
    };
    rings.iter().map(|ring| ring.iter().map(round).collect()).collect()
}

/// Where north is in the plane of a tile, at a place in it: so many degrees to the east. (That
/// counts near the poles only: 10 km from there it may be 2 degrees.)
fn north(tile: Tile, place: &Place) -> f64 {
    let (plane, place) = (Plane::of(tile), place.geodetic(0.0));
    let (at, (_, north, _)) = (geodetic_to_ecef(place), enu_basis(place.lat, place.lon));
    let way = plane.from_world(at + north) - plane.from_world(at);
    way.x.atan2(way.y).to_degrees()
}

/// A length in steps of a tile, or `None` if that are too many.
fn high(metres: f64, tile: Tile) -> Option<i16> {
    let n = (metres * steps(tile.level)).round();
    (n <= f64::from(i16::MAX)).then_some(n as i16)
}

/// Why something is not built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Not {
    Twice,
    Open,
    Gone,
    Under,
    Sheet,
    Empty,
    Huge,
    Covered,
}

impl Counts {
    fn leave_out(&mut self, why: Not) {
        *match why {
            Not::Twice => &mut self.twice,
            Not::Open => &mut self.open,
            Not::Gone => &mut self.gone,
            Not::Under => &mut self.under,
            Not::Sheet => &mut self.sheet,
            Not::Empty => &mut self.empty,
            Not::Huge => &mut self.huge,
            Not::Covered => &mut self.covered,
        } += 1;
    }
}

/// The outlines of areas in the steps of one tile: of that in which the middle of the first one is,
/// or of a larger one if not all of them fit. `None` if they do not even fit in the largest.
fn flat(areas: &[&Area]) -> Option<(Tile, Vec<Result<Clean, Not>>)> {
    let rings: Vec<&[Vec<Place>]> = areas.iter().map(|area| area.rings.as_deref().unwrap_or_default()).collect();
    let middle = middle(rings.first()?);
    let tiles = (LARGEST..=LEVEL).rev().map(|level| Tile::seen(middle, level).0);
    let clean = |rings: Vec<Vec<Corner>>| {
        // (What has more corners is refused by `outline::clean` too, but that takes longer.)
        let clean = (rings.iter().map(Vec::len).sum::<usize>() <= CORNERS).then(|| outline::clean(rings));
        clean.and_then(Result::ok).ok_or(Not::Huge)
    };
    for tile in tiles {
        let all: Option<Vec<_>> = rings.iter().map(|rings| rounded(rings, tile)).collect();
        if let Some(all) = all {
            return Some((tile, all.into_iter().map(clean).collect()));
        }
    }
    None
}

/// Something that is there.
struct Shape {
    said: Said,
    pieces: Vec<Outline>,
    /// How high above the ground it begins, its walls end, and the highest of its roofs does.
    heights: [i16; 3],
    /// Whether each piece has a roof of its own, no higher than that.
    is_own: bool,
}

/// How high something is, in steps: [`Shape::heights`] and [`Shape::is_own`].
fn measured(said: &Said, pieces: &[Outline], tile: Tile) -> Result<([i16; 3], bool), Not> {
    let rise = |piece: &Outline| said.roof.map_or(0.0, |wish| wish.rise(piece));
    let highest = pieces.iter().map(rise).fold(0.0, f64::max);
    let Heights { bottom, eaves, top, is_own } = said.heights(highest / steps(tile.level))?;
    let (bottom, top) = high(bottom, tile).zip(high(top, tile)).ok_or(Not::Huge)?;
    let top = top.max(bottom.checked_add(1).ok_or(Not::Huge)?);
    let eaves = high(eaves, tile).ok_or(Not::Huge)?.clamp(bottom, top);
    Ok(([bottom, eaves, top], is_own))
}

impl Shape {
    fn of(said: Said, clean: Result<Clean, Not>, tile: Tile, counts: &mut Counts) -> Result<Self, Not> {
        said.heights(1.0)?;
        let clean = clean?;
        if clean.pieces.is_empty() {
            return Err(Not::Empty);
        }
        let (heights, is_own) = measured(&said, &clean.pieces, tile)?;
        counts.cut += u32::from(clean.cut);
        counts.parted += u32::from(clean.pieces.len() > 1);
        counts.thin += clean.thin;
        Ok(Self { said, pieces: clean.pieces, heights, is_own })
    }

    /// From where to where it is above the ground.
    fn span(&self) -> [i16; 2] {
        [self.heights[0], self.heights[2]]
    }

    /// Whether a part says what is there instead of the building that it belongs to. It does so if
    /// one of them is as high up as the other one, or as a part of it: it is higher or lower there,
    /// or there is a passage below. Otherwise both are there, one on the other. A building that
    /// does not say how high it is leaves it all to its parts.
    fn replaces(&self, building: &Self) -> bool {
        let within = |a: [i16; 2], b: [i16; 2]| a[0] >= b[0] && a[1] <= b[1];
        building.said.is_silent() || within(self.span(), building.span()) || within(building.span(), self.span())
    }

    /// Whether it is as high as the highest of its parts, to so many steps. Only those count that say it
    /// themselves: one that takes its height from here says nothing about it. And the highest has to
    /// stand on the ground, or with half of it at least above parts that do. What is above a passage is
    /// no tower.
    fn is_as_high_as_a_part(&self, parts: &[&Self], same: f64) -> bool {
        let [bottom, _, top] = self.heights;
        let own = || parts.iter().filter(|part| part.said.says_height());
        let higher = |part: &Self| f64::from(part.heights[2]) - f64::from(top);
        let ground: Vec<&[Outline]> = parts.iter().filter(|part| part.heights[0] <= bottom).map(|part| &part.pieces[..]).collect();
        let is_above = |part: &Self| without(&part.pieces, &ground).is_ok_and(|left| 2 * size(&left) <= size(&part.pieces));
        let stands = |part: &Self| part.heights[0] <= bottom || is_above(part);
        own().all(|part| higher(part) <= same) && own().any(|part| higher(part) >= -same && stands(part))
    }

    /// Finds out how high that is what its parts have left of it, which is so much of its area. Whether
    /// that is another height than its own.
    ///
    /// The wiki wants a building to be as high as the highest of its parts. So whoever is as high as
    /// that says nothing about the rest, and nor does whoever says nothing. A strip between the nave
    /// and the wall of a church is not as high as its tower: it is flat, and as high as the walls of
    /// the lowest part beside it that stands on the ground. But if most of a building is left, only
    /// its tower has been mapped. Then the rest is as high as others of its kind.
    fn settle(&mut self, parts: &[&Self], left: f64, tile: Tile) -> bool {
        let ([bottom, _, top], steps) = (self.heights, steps(tile.level));
        if !self.said.is_silent() && !self.is_as_high_as_a_part(parts, SAME * steps) {
            return false;
        }
        if left > MOST {
            let said = self.said.unsaid();
            let usual = measured(&said, &self.pieces, tile).ok().filter(|(heights, _)| heights[2] < top);
            let Some((heights, is_own)) = usual else { return false };
            (self.said, self.heights, self.is_own) = (said, heights, is_own);
            return true;
        }
        let standing = || parts.iter().filter(|part| part.heights[0] <= bottom && part.heights[1] > bottom);
        let beside = standing().filter(|part| outline::beside(&self.pieces, &part.pieces) >= BESIDE * steps);
        let walls = |part: &&Self| part.heights[1];
        let Some(end) = beside.map(walls).min().or_else(|| standing().map(walls).min()) else { return false };
        self.said = Said { roof: None, ..self.said.unsaid() };
        (self.heights, self.is_own) = ([bottom, end, end], false);
        true
    }

    fn solids(&self, counts: &mut Counts) -> Vec<Solid> {
        let wish: Wish = self.said.roof.unwrap_or_default();
        let mut solid = |piece: &Outline| {
            // All pieces have walls of one height. But a shed beside a hall does not have the roof of
            // the hall, nor does the strip that a part leaves of it.
            let [bottom, eaves, highest] = self.heights;
            let rise = if self.is_own { wish.rise(piece).round() } else { f64::INFINITY };
            let top = (f64::from(eaves) + rise).clamp(f64::from(bottom + 1), f64::from(highest)) as i16;
            let (mut solid, kind) = wish.solid(piece, [bottom, eaves, top]);
            solid.guessed = self.said.is_silent();
            counts.roofs[kind as usize] += u32::from(kind != Kind::Flat);
            counts.strange += u32::from(wish.strange);
            counts.plain += u32::from(kind == Kind::Flat && wish.kind != Kind::Flat);
            solid
        };
        self.pieces.iter().map(&mut solid).collect()
    }
}

/// Of each part the outline that most of it lies in. (The wiki allows one outline for a building, but
/// a relation may have more. If a part is in none of them, it is the first one.)
fn homes(outlines: &[Result<Clean, Not>], parts: &[Result<Clean, Not>]) -> Vec<usize> {
    let within = |part: &Clean, i: usize| {
        let outline = outlines[i].as_ref().ok()?;
        common(&outline.pieces, &part.pieces).ok()
    };
    let home = |part: &Result<Clean, Not>| {
        let part = part.as_ref().ok().filter(|_| outlines.len() > 1)?;
        (0..outlines.len()).rev().max_by_key(|i| within(part, *i).unwrap_or(0))
    };
    parts.iter().map(|part| home(part).unwrap_or(0)).collect()
}

/// Makes solids of a building and its parts.
fn build(group: &Group, areas: &[Area], counts: &mut Counts) -> Option<(Tile, Building)> {
    let all: Vec<&Area> = group.outlines.iter().chain(&group.parts).map(|i| &areas[*i]).collect();
    let Some((tile, flat)) = flat(&all) else {
        all.iter().for_each(|_| counts.leave_out(Not::Huge));
        return None;
    };
    let n = group.outlines.len();
    let homes = homes(&flat[..n], &flat[n..]);
    // Each with the number of its outline, or of the one that it is a part of.
    let (mut outlines, mut parts) = (Vec::new(), Vec::new());
    for (i, (area, clean)) in all.iter().zip(flat).enumerate() {
        let home = if i < n { i } else { homes[i - n] };
        let mut said = if i < n || n == 0 { area.said } else { area.said.within(&all[home].said) };
        let place = area.rings.iter().flatten().flatten().next();
        if let Some(([angle, _], place)) = said.roof.as_mut().and_then(|roof| roof.direction.as_mut()).zip(place) {
            *angle += north(tile, place);
        }
        match Shape::of(said, clean, tile, counts) {
            Ok(shape) => if i < n { &mut outlines } else { &mut parts }.push((home, shape)),
            Err(why) => counts.leave_out(why),
        }
    }
    let mut there = Vec::new();
    for (i, mut outline) in outlines {
        let instead = parts.iter().filter(|(_, part)| part.replaces(&outline)).map(|(_, part)| &part.pieces[..]);
        let instead: Vec<&[Outline]> = instead.collect();
        if !instead.is_empty() {
            // (What falls into pieces with more corners than any building has is none.)
            let Ok(rest) = without(&outline.pieces, &instead) else {
                counts.leave_out(Not::Huge);
                continue;
            };
            let left = size(&rest) as f64 / size(&outline.pieces) as f64;
            if left <= LEFT {
                counts.leave_out(Not::Covered);
                continue;
            }
            counts.rest += 1;
            outline.pieces = rest;
            if left < 1.0 {
                let own: Vec<&Shape> = parts.iter().filter(|(home, _)| *home == i).map(|(_, part)| part).collect();
                counts.lowered += u32::from(outline.settle(&own, left, tile));
            }
        }
        there.push(outline);
    }
    if n == 0 {
        counts.alone += parts.len() as u32;
    }
    there.extend(parts.into_iter().map(|(_, part)| part));
    counts.built += there.len() as u32;
    counts.guessed += there.iter().map(|shape| u32::from(shape.said.is_silent())).sum::<u32>();
    counts.nonsense += there.iter().map(|shape| shape.said.nonsense).sum::<u32>();
    let solids: Vec<Solid> = there.iter().flat_map(|shape| shape.solids(counts)).collect();
    (!solids.is_empty()).then_some((tile, Building { id: group.id, solids }))
}

/// The buildings in a file of OpenStreetMap. `limit`: as many bytes as one of its blocks may take.
pub fn buildings(file: &[u8], limit: usize) -> Result<Buildings, String> {
    let Gathered { areas, wholes, points, repeated } = gather::gathered(file, limit)?;
    let mut all = Buildings { counts: Counts { points, repeated, ..Counts::default() }, ..Buildings::default() };
    let counts = &mut all.counts;
    for area in &areas {
        counts.said += 1;
        counts.parts += u32::from(area.said.part);
        // (The others are in one of the groups.)
        if let Some(why) = parts::why_not(area) {
            counts.leave_out(why);
        }
    }
    let Grouped { groups, under, apart } = parts::grouped(&areas, &wholes);
    counts.under += under;
    counts.apart = apart;
    for group in &groups {
        if let Some((tile, building)) = build(group, &areas, counts) {
            all.tiles.entry(tile).or_default().push(building);
        }
    }
    Ok(all)
}
