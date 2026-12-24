//! Which parts belong to which building.
//!
//! A relation of the type `building` can say so. Without one a part belongs to the building that
//! it lies in. What stands on one ground is found here; what is to be seen of the
//! building besides its parts is decided where solids are made of them.

use super::gather::{Area, Id, Whole};
use super::outline::{Outline, common, size};
use super::{Not, flat, middle};
use atlas_buildings::steps;
use atlas_geo::cube::to_unit;
use atlas_geo::{WGS84_A, geodetic_to_ecef};
use atlas_math::DVec3;

/// A part belongs to a building if so much of it lies in there.
const SHARE: f64 = 0.5;
/// Whoever maps a part does not hit the wall of its building to the centimetre. If what is outside of
/// two buildings differs by no more than a strip round the part that is so wide, in metres, as much of
/// it is in one as in the other.
const SAME: f64 = 0.125;
/// What a relation calls a part of a building is one if no corner of it is farther from the middle of
/// the building than this, in metres, or than twice the farthest corner of that. (So much always
/// fits in one tile of the finest level with the building: they are 552 m from the middle to a corner at
/// most, and corners can be 1,024 m from there.)
const REACH: f64 = 470.0;
/// How wide the boxes are in which buildings are looked up, on a globe with a radius of 1.
const WIDE: f64 = 1.0 / 32_768.0;
/// No building reaches so far from its middle. (They end 16 km from that of a tile, to each side.)
const WIDEST: f64 = 0.004;

/// A building and its parts, as numbers in the list of areas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// Of the building, or else of the relation that holds the parts together, or of a part that
    /// is alone.
    pub id: Id,
    pub outlines: Vec<usize>,
    pub parts: Vec<usize>,
}

/// Why nothing can be made of an area, if that is known already. (How high a part is can depend on
/// its building.)
pub fn why_not(area: &Area) -> Option<Not> {
    match area {
        _ if area.twice => Some(Not::Twice),
        _ if area.said.gone => Some(Not::Gone),
        _ if area.rings.is_none() => Some(Not::Open),
        _ if area.said.under => Some(Not::Under),
        _ if area.said.building => area.said.heights(1.0).err(),
        _ => None,
    }
}

fn is_there(area: &Area) -> bool {
    why_not(area).is_none()
}

/// Whether it is a building in the ground. Its parts are there too.
fn is_under(area: &Area) -> bool {
    area.said.building && why_not(area) == Some(Not::Under) && area.said.under
}

/// A ball around all corners of an area, on a globe with a radius of 1.
#[derive(Clone, Copy)]
struct Ball {
    middle: DVec3,
    far: f64,
}

impl Ball {
    fn around(area: &Area) -> Self {
        let rings = area.rings.as_deref().unwrap_or_default();
        let middle = middle(rings);
        let far = rings.iter().flatten().map(|place| (to_unit(geodetic_to_ecef(place.geodetic(0.0))) - middle).length());
        Self { middle, far: far.fold(0.0, f64::max) }
    }

    fn touches(&self, other: &Self) -> bool {
        (self.middle - other.middle).length() <= self.far + other.far
    }

    /// The boxes of a grid through space that it reaches into, as far as the ground is in them.
    /// They are 200 m wide, so that there are not many buildings in one, and most buildings are in
    /// one or two. What is wider than any building is in none.
    fn boxes(&self) -> impl Iterator<Item = [i32; 3]> + use<> {
        let far = self.far;
        let [x, y, z] = [self.middle.x, self.middle.y, self.middle.z].map(|at| {
            let of = |at: f64| (at / WIDE).floor() as i32;
            if far < WIDEST { of(at - far)..of(at + far) + 1 } else { 0..0 }
        });
        let all = x.flat_map(move |x| y.clone().map(move |y| [x, y])).flat_map(move |[x, y]| z.clone().map(move |z| [x, y, z]));
        all.filter(|at| {
            let [x, y, z] = at.map(|at| (f64::from(at) + 0.5) * WIDE);
            (DVec3::new(x, y, z).length() - 1.0).abs() < WIDE
        })
    }
}

/// Buildings that can be found by where they are.
struct Map<'a> {
    areas: &'a [Area],
    boxes: Vec<([i32; 3], usize)>,
}

impl<'a> Map<'a> {
    fn of(areas: &'a [Area]) -> Self {
        let buildings = (0..areas.len()).filter(|i| areas[*i].said.building && is_there(&areas[*i]) || is_under(&areas[*i]));
        let mut boxes: Vec<_> = buildings.flat_map(|i| Ball::around(&areas[i]).boxes().map(move |at| (at, i))).collect();
        boxes.sort_unstable();
        Self { areas, boxes }
    }

    /// The building in which most of a part lies, if at least [`SHARE`] of it does. The smallest
    /// one, if several have as much of it, to [`SAME`].
    fn around(&self, part: usize, is_one: impl Fn(usize) -> bool) -> Option<usize> {
        let in_box = |at: [i32; 3]| {
            let first = self.boxes.partition_point(|(other, _)| *other < at);
            self.boxes[first..].iter().take_while(move |(other, _)| *other == at).map(|(_, i)| *i)
        };
        let ball = Ball::around(&self.areas[part]);
        let mut near: Vec<usize> = ball.boxes().flat_map(in_box).filter(|i| is_one(*i)).collect();
        near.sort_unstable();
        near.dedup();
        // (Looking closer takes a hundred times as long.)
        near.retain(|i| ball.touches(&Ball::around(&self.areas[*i])));
        // How wide a strip round the part is as large as what is outside, and how large the building is.
        let outside = |building: usize| {
            let (tile, both) = flat(&[&self.areas[building], &self.areas[part]])?;
            let [building, part] = [0, 1].map(|i| both[i].as_ref().ok().map(|clean| &clean.pieces[..]));
            let (building, part) = (building?, part.filter(|part| !part.is_empty())?);
            let (all, inside, steps) = (size(part) as f64, common(building, part).ok()? as f64, steps(tile.level));
            let strip = (all - inside) / 2.0 / part.iter().map(Outline::walls).sum::<f64>() / steps;
            (inside >= SHARE * all).then_some((strip, size(building) as f64 / (steps * steps)))
        };
        let all: Vec<(usize, f64, f64)> = near.into_iter().filter_map(|i| outside(i).map(|(strip, size)| (i, strip, size))).collect();
        let least = all.iter().map(|(_, strip, _)| *strip).fold(f64::INFINITY, f64::min);
        let same = all.iter().filter(|(_, strip, _)| *strip <= least + SAME);
        same.min_by(|a, b| a.2.total_cmp(&b.2)).map(|(i, ..)| *i)
    }
}

/// Groups that are being filled.
struct Groups<'a> {
    areas: &'a [Area],
    all: Vec<Group>,
    /// For each area the number of the group that it is in.
    of: Vec<Option<usize>>,
}

/// The first group is no building: it has the parts of all that are in the ground.
const CELLAR: usize = 0;

impl Groups<'_> {
    /// Begins a new one, and says which number it has.
    fn begin(&mut self, id: Id) -> usize {
        self.all.push(Group { id, outlines: vec![], parts: vec![] });
        self.all.len() - 1
    }

    fn put(&mut self, i: usize, group: usize, is_part: bool) {
        self.of[i] = Some(group);
        let group = &mut self.all[group];
        if is_part { &mut group.parts } else { &mut group.outlines }.push(i);
    }

    /// Puts it into a group of its own.
    fn alone(&mut self, i: usize) {
        let group = self.begin(self.areas[i].id);
        self.put(i, group, !self.areas[i].said.building);
    }

    /// Whether it is there, and in no group yet.
    fn is_left(&self, i: usize) -> bool {
        self.of[i].is_none() && is_there(&self.areas[i])
    }

    /// Whether it is a building that can have parts.
    fn is_outline(&self, i: usize) -> bool {
        self.of[i].is_some_and(|group| self.all[group].outlines.contains(&i))
    }

    /// Puts together what a relation holds together, but for what is far from its first outline (or from
    /// the first part, if it has none). Says how many of these there are.
    fn hold(&mut self, whole: &Whole) -> u32 {
        let known = whole.members.iter().filter_map(|(id, is_part)| {
            let i = self.areas.binary_search_by_key(id, |area| area.id).ok()?;
            Some((i, *is_part || !self.areas[i].said.building))
        });
        let (outlines, parts): (Vec<(usize, bool)>, Vec<_>) = known.partition(|(_, is_part)| !is_part);
        let is_in_the_ground = !outlines.is_empty() && outlines.iter().all(|(i, _)| is_under(&self.areas[*i]));
        let own = self.begin(Id::Relation(whole.id));
        let (mut first, mut apart) = (None, 0);
        for (i, is_part) in outlines.into_iter().chain(parts) {
            if !self.is_left(i) {
                continue;
            }
            let ball = Ball::around(&self.areas[i]);
            let Ball { middle, far } = *first.get_or_insert(ball);
            if is_in_the_ground {
                self.put(i, CELLAR, true);
            } else if (ball.middle - middle).length() + ball.far <= (REACH / WGS84_A).max(2.0 * far) {
                self.put(i, own, is_part);
            } else {
                apart += 1;
            }
        }
        if let Some(i) = self.all[own].outlines.first() {
            self.all[own].id = self.areas[*i].id;
        }
        apart
    }
}

/// What has been found out about everything that something can be made of.
pub struct Grouped {
    /// In the order of the areas.
    pub groups: Vec<Group>,
    /// So many parts are in none of them: their buildings are in the ground.
    pub under: u32,
    /// What a relation calls a part of a building that is far from there. That is as if nobody had said
    /// it.
    pub apart: u32,
}

/// Puts everything that something can be made of into a building.
pub fn grouped(areas: &[Area], wholes: &[Whole]) -> Grouped {
    let mut groups = Groups { areas, all: Vec::new(), of: vec![None; areas.len()] };
    groups.begin(Id::Way(0));
    let apart = wholes.iter().map(|whole| groups.hold(whole)).sum();
    let left = (0..areas.len()).filter(|i| groups.is_left(*i));
    let (mut parts, buildings): (Vec<usize>, Vec<usize>) = left.partition(|i| areas[*i].said.part);
    buildings.into_iter().for_each(|i| groups.alone(i));
    if !parts.is_empty() {
        // First what is a building as well: if it is in no other one, it can have parts itself.
        // The largest comes first, so that none belongs to what is a part of it.
        let size = |i: usize| match flat(&[&areas[i]]) {
            Some((tile, clean)) => clean[0].as_ref().map_or(0.0, |clean| size(&clean.pieces) as f64 / steps(tile.level).powi(2)),
            None => 0.0,
        };
        parts.sort_by_cached_key(|i| if areas[*i].said.building { (0, -(size(*i) as i64)) } else { (1, 0) });
        let map = Map::of(areas);
        for i in parts {
            let group = map.around(i, |i| groups.is_outline(i)).and_then(|building| groups.of[building]);
            match group.or_else(|| map.around(i, |i| is_under(&areas[i])).map(|_| CELLAR)) {
                Some(group) => groups.put(i, group, true),
                None => groups.alone(i),
            }
        }
    }
    let mut groups = groups.all;
    let under = groups.remove(CELLAR).parts.len() as u32;
    groups.retain(|group| !group.outlines.is_empty() || !group.parts.is_empty());
    groups.iter_mut().for_each(|group| group.parts.sort_unstable());
    groups.sort_by_key(|group| group.outlines.iter().chain(&group.parts).min().copied());
    Grouped { groups, under, apart }
}
