//! What is a building in a file of OpenStreetMap, or a part of one, and where its corners are.
//!
//! A file names places first, then the ways that go through them, then what is made of several
//! ways. So it is read three times, the other way round. Each time only what is needed for the
//! buildings found so far is kept: how much that is goes by them, and not by the size of the file.
//!
//! What a relation says of a building, the way round it often says as well, or says more. The relation
//! knows the holes. So it takes over what its ways say, if all of it is in the file.

use super::heights::Said;
use atlas_gate::osm::{Block, File, Kind, Tags};
use atlas_geo::Place;
use std::collections::HashSet;
use std::ops::Range;

/// Where something is said on the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Id {
    Way(i64),
    Relation(i64),
}

/// Something with outlines, as it is mapped.
pub struct Area {
    pub id: Id,
    pub said: Said,
    /// The places of its outlines. Whatever is inside an odd number of them belongs to it. `None`
    /// if they do not close, or if not all of them are in the file.
    pub rings: Option<Vec<Vec<Place>>>,
    /// Whether it is said a second time by a relation, which knows its holes too.
    pub twice: bool,
}

/// What a relation of the type `building` holds together.
pub struct Whole {
    pub id: i64,
    /// Whether it says that it is a part.
    pub members: Vec<(Id, bool)>,
}

/// Courses of numbers, one after the other.
#[derive(Default)]
pub struct Rows {
    pub all: Vec<i64>,
    pub ends: Vec<usize>,
}

impl Rows {
    pub fn push(&mut self, row: impl IntoIterator<Item = i64>) {
        self.all.extend(row);
        self.ends.push(self.all.len());
    }

    pub fn range(&self, i: usize) -> Range<usize> {
        let begin = if i == 0 { 0 } else { self.ends[i - 1] };
        begin..self.ends[i]
    }

    pub fn row(&self, i: usize) -> &[i64] {
        &self.all[self.range(i)]
    }
}

/// Reads all blocks of a file from the beginning.
fn blocks(file: &[u8], limit: usize, mut see: impl FnMut(&Block)) -> Result<(), String> {
    let mut file = File::new(file, limit).map_err(|refused| refused.to_string())?;
    let mut block = Block::default();
    while file.next(&mut block).map_err(|refused| refused.to_string())? {
        see(&block);
    }
    Ok(())
}

/// What a file says about buildings.
pub struct Gathered {
    /// Everything that says it is a building or a part of one, sorted by [`Id`].
    pub areas: Vec<Area>,
    /// What belongs together because somebody said so.
    pub wholes: Vec<Whole>,
    /// So many places say that they are a building. How large it is nobody knows.
    pub points: u32,
    /// So many ways are named by a relation that has named them already.
    pub repeated: u32,
}

/// Finds all buildings in a file. `limit`: as much as one block of it may take.
pub fn gathered(file: &[u8], limit: usize) -> Result<Gathered, String> {
    let is_building = |tags: Tags| Said::of(|key| tags.get(key));
    // Relations, with the ways that their outlines are made of, and whether those go round it.
    let mut relations: Vec<(i64, Said)> = Vec::new();
    let (mut members, mut outer, mut repeated) = (Rows::default(), Vec::new(), 0);
    let mut wholes = Vec::new();
    blocks(file, limit, |block| {
        for relation in block.relations() {
            match relation.tags.get("type") {
                Some("multipolygon") => {
                    let Some(said) = is_building(relation.tags) else { continue };
                    // (Whoever names a way twice does not mean that it is round nothing.)
                    let all = relation.members().filter(|(kind, ..)| *kind == Kind::Way);
                    let mut ways: Vec<(i64, bool)> = all.map(|(_, id, role)| (id, role != "inner")).collect();
                    let (named, mut seen) = (ways.len(), HashSet::new());
                    ways.retain(|(id, _)| seen.insert(*id));
                    repeated += (named - ways.len()) as u32;
                    relations.push((relation.id, said));
                    members.push(ways.iter().map(|way| way.0));
                    outer.extend(ways.iter().map(|way| way.1));
                }
                Some("building") => {
                    let id = |kind, id| match kind {
                        Kind::Way => Some(Id::Way(id)),
                        Kind::Relation => Some(Id::Relation(id)),
                        Kind::Node => None,
                    };
                    let members = relation.members().filter_map(|(kind, member, role)| Some((id(kind, member)?, role == "part")));
                    wholes.push(Whole { id: relation.id, members: members.collect() });
                }
                _ => {}
            }
        }
    })?;
    let sorted = |mut all: Vec<i64>| {
        all.sort_unstable();
        all.dedup();
        all
    };
    let wanted = sorted(members.all.clone());

    // Ways that are buildings, and those that relations asked for.
    let mut ways: Vec<(i64, Said)> = Vec::new();
    let (mut own, mut asked, mut found) = (Rows::default(), Rows::default(), Vec::new());
    blocks(file, limit, |block| {
        for way in block.ways() {
            if let Some(said) = is_building(way.tags) {
                ways.push((way.id, said));
                own.push(way.nodes.iter().copied());
            }
            if wanted.binary_search(&way.id).is_ok() {
                found.push(way.id);
                asked.push(way.nodes.iter().copied());
            }
        }
    })?;

    // The places of all of them.
    let nodes = sorted([&own.all[..], &asked.all].concat());
    let mut places: Vec<Option<Place>> = vec![None; nodes.len()];
    let mut points = 0;
    blocks(file, limit, |block| {
        for node in block.nodes() {
            points += u32::from(is_building(node.tags).is_some_and(|said| !said.gone));
            if let Ok(i) = nodes.binary_search(&node.id) {
                places[i] = Some(node.place);
            }
        }
    })?;
    let place = |node: &i64| nodes.binary_search(node).ok().and_then(|i| places[i]);
    let ring = |nodes: &[i64]| nodes[1..].iter().map(place).collect::<Option<Vec<Place>>>();

    let of_way = ways.into_iter().enumerate().map(|(i, (id, said))| {
        let nodes = own.row(i);
        let closed = nodes.len() > 1 && nodes.first() == nodes.last();
        Area { id: Id::Way(id), said, rings: if closed { ring(nodes).map(|ring| vec![ring]) } else { None }, twice: false }
    });
    let mut areas: Vec<Area> = of_way.collect();
    let mut of_relations = Vec::new();
    for (i, (id, said)) in relations.into_iter().enumerate() {
        // (Files are in order: so are those that were found.)
        let ways: Option<Vec<&[i64]>> = members.row(i).iter().map(|id| found.binary_search(id).ok().map(|i| asked.row(i))).collect();
        let rings = ways.and_then(|ways| joined(&ways)).filter(|rings| !rings.is_empty());
        let rings: Option<Vec<Ring>> = rings.and_then(|rings| {
            let placed = |(ways, nodes): (Vec<usize>, Vec<i64>)| Some(Ring { ways, places: ring(&nodes)? });
            rings.into_iter().map(placed).collect()
        });
        let mut area = Area { id: Id::Relation(id), said, rings: None, twice: false };
        // If a piece is missing nobody knows what is round what. Then its ways are what they say. And
        // what is not there takes nothing from what is.
        if let Some(rings) = rings.filter(|_| !said.gone) {
            area.take_over(rings, members.row(i), &outer[members.range(i)], &mut areas);
        }
        of_relations.push(area);
    }
    areas.extend(of_relations);
    Ok(Gathered { areas, wholes, points, repeated })
}

/// One of the outlines of a relation.
struct Ring {
    /// The ways that it is made of, as numbers in the list of its members.
    ways: Vec<usize>,
    places: Vec<Place>,
}

impl Ring {
    /// Its corners as numbers in a plane. (What is near a pole or on both sides of the date line looks
    /// odd there, but goes round the same things.)
    fn flat(&self) -> impl Iterator<Item = [[f64; 2]; 2]> + '_ {
        let at = |i: usize| [self.places[i].lon(), self.places[i].lat()].map(f64::from);
        (0..self.places.len()).map(move |i| [at(i), at((i + 1) % self.places.len())])
    }

    fn size(&self) -> f64 {
        self.flat().map(|[[ax, ay], [bx, by]]| (bx - ax) * (ay + by)).sum::<f64>().abs()
    }

    /// Whether the middle of the first edge of another one is inside of it.
    fn holds(&self, other: &Self) -> bool {
        let Some([[ax, ay], [bx, by]]) = other.flat().next() else { return false };
        let [x, y] = [0.5 * (ax + bx), 0.5 * (ay + by)];
        let beyond = |[[ax, ay], [bx, by]]: &[[f64; 2]; 2]| (*ay > y) != (*by > y) && x < ax + (y - ay) * (bx - ax) / (by - ay);
        self.flat().filter(beyond).count() % 2 == 1
    }
}

impl Area {
    /// Gives a relation its outlines. What the ways round it say about the same thing is said a second
    /// time by the relation, and counts where that says nothing.
    ///
    /// If they do not all say the same, each of them stands for itself, with the holes in it that the
    /// relation knows. What is left of the relation is one more building.
    fn take_over(&mut self, rings: Vec<Ring>, ids: &[i64], outer: &[bool], areas: &mut [Self]) {
        // The ways round each outline that are buildings themselves, or parts of one. The first that is
        // the same of the two as the relation says what that one is.
        let known = |ring: &Ring| -> Vec<usize> {
            let ways = ring.ways.iter().filter(|way| outer[**way]);
            let known = ways.filter_map(|way| areas.binary_search_by_key(&Id::Way(ids[*way]), |area| area.id).ok());
            known.filter(|way| !areas[*way].said.gone).collect()
        };
        let known: Vec<Vec<usize>> = rings.iter().map(known).collect();
        let is_like = |said: &Said| self.said.building && said.building || self.said.part && said.part;
        let own: Vec<Option<usize>> = known.iter().map(|ways| ways.iter().copied().find(|way| is_like(&areas[*way].said))).collect();
        let mut all = own.iter().flatten().map(|way| self.said.or(&areas[*way].said));
        let first = all.next();
        let is_one = all.all(|other| Some(other) == first);
        // (What is made of several ways is none that could stand for itself.)
        let alone = own.iter().zip(&rings).map(|(way, ring)| way.filter(|_| !is_one && ring.ways.len() == 1));
        let alone: Vec<Option<usize>> = alone.collect();

        let (mut left, mut is_left) = (Vec::new(), is_one);
        let (mut holes, mut twice) = (Vec::new(), Vec::<usize>::new());
        for (i, ring) in rings.iter().enumerate().filter(|(i, _)| alone[*i].is_none()) {
            let around = (0..rings.len()).filter_map(|other| Some((alone[other]?, &rings[other]))).filter(|(_, other)| other.holds(ring));
            match around.map(|(way, other)| (way, other.size())).min_by(|a, b| a.1.total_cmp(&b.1)) {
                Some((way, _)) => holes.push((way, i)),
                None => {
                    left.push(i);
                    is_left |= ring.ways.iter().any(|way| outer[*way]);
                }
            }
            twice.extend(&known[i]);
        }
        let said = own.iter().zip(&alone).find_map(|(way, alone)| way.filter(|_| alone.is_none()));
        let said = said.map_or(self.said, |way| self.said.or(&areas[way].said));
        for (way, i) in holes {
            areas[way].rings.get_or_insert_default().push(rings[i].places.clone());
        }
        for way in alone.into_iter().flatten() {
            let Said { building, part, nonsense, .. } = areas[way].said;
            areas[way].said = Said { building, part, nonsense, ..self.said.or(&areas[way].said) };
        }
        for way in twice {
            let way = &mut areas[way];
            way.said.building &= !self.said.building;
            way.said.part &= !self.said.part;
            way.twice = !way.said.building && !way.said.part;
        }
        self.said = said;
        self.twice = !is_left;
        self.rings = Some(left.into_iter().map(|i| rings[i].places.clone()).collect());
    }
}

/// Ways that go on where others end, as rings: which ways each is made of, and its nodes, the first of
/// which comes again at its end. `None` if one is left over that leads nowhere.
///
/// Where more than two ways end in one place it does not matter which of them go on in each other:
/// the edges are the same, and so is what is inside an odd number of times.
pub fn joined(ways: &[&[i64]]) -> Option<Vec<(Vec<usize>, Vec<i64>)>> {
    let ends = |i: usize| Some([*ways[i].first()?, *ways[i].last()?]);
    let mut open: Vec<usize> = Vec::new();
    let mut rings = Vec::new();
    for (i, way) in ways.iter().enumerate() {
        let [first, last] = ends(i)?;
        if first != last {
            open.push(i);
        } else if way.len() > 1 {
            rings.push((vec![i], way.to_vec()));
        }
    }
    while let Some(i) = open.pop() {
        let (mut from, mut ring) = (vec![i], ways[i].to_vec());
        while ring.first() != ring.last() {
            let at = ring.last()?;
            let next = open.iter().position(|i| ends(*i).is_some_and(|ends| ends.contains(at)))?;
            let next = open.swap_remove(next);
            if ways[next].first() == Some(at) {
                ring.extend(&ways[next][1..]);
            } else {
                ring.extend(ways[next].iter().rev().skip(1));
            }
            from.push(next);
        }
        from.sort_unstable();
        rings.push((from, ring));
    }
    // (In the order of the ways, whichever way round each of them goes.)
    rings.sort_unstable();
    Some(rings)
}
