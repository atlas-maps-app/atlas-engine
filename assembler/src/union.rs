//! Areas made into one: what lies in any of them, without the borders between those that
//! touch and without what lies inside of others.
//!
//! All of it happens on the map, in whole steps of latitude and longitude, and every decision
//! is exact. Only a place where two outlines cross has to be rounded to a step. Cut there, both
//! are bent a little and may cross others that they did not cross before. One after the other
//! that adds up: two that lie almost on each other were carried away by hundreds of steps. So
//! all are rounded at once (snap rounding: J. D. Hobby, "Practical segment intersection with
//! finite precision output", 1999): every outline is bent to every corner and every place where
//! others cross that it comes near to, that is whose square of one step it passes. Then no two
//! cross, and none is farther than half a step to each side from where it was: 8 mm at most.

use crate::inside::{self, Edge};
use atlas_geo::{Areas, Place};

/// Outlines that cross each other more often than this are those of no map. (A thousand edges
/// from pole to pole can do it half as often.)
const CROSSINGS: usize = 1_000_000;
/// Nor are edges cut more often than this. Where two cross, both are. What is above that comes of
/// outlines that lie on each other: a thousand copies of an edge on which another area has a
/// thousand corners are a million parts.
const CUTS: usize = 4 * CROSSINGS;
/// Nor do they come near each other more often than this, each time to be compared. (Those of
/// Natural Earth's finest land do it about a million times.) What is above that are thousands of long
/// edges side by side, or thousands that meet in one place.
const LOOKS: usize = 200 * CROSSINGS;

/// How much of this was done so far. All parts in which a map is worked on have one limit together.
#[derive(Default, Debug)]
pub struct Spent {
    crossings: usize,
    cuts: usize,
    /// How often an edge was compared with others near it, and with places.
    looks: [usize; 2],
}

/// What lies in any of the areas, as one area. All of its rings have it on their left, those
/// around it as well as those around holes, and every hole has a ring of its own.
pub fn union(all: &[Areas]) -> Result<Areas, String> {
    united(all).map(|(one, _)| one)
}

/// The same, and whether any place lies in more than one of them.
pub fn united(all: &[Areas]) -> Result<(Areas, bool), String> {
    let mut edges = Vec::with_capacity(all.iter().map(|areas| areas.places().len()).sum());
    let mut before = 0;
    for areas in all {
        edges.extend(inside::edges(areas).map(|edge| Edge { area: before + edge.area, ..edge }));
        before += areas.len() as u32;
    }
    let (outline, overlap) = outline(apart(&edges, &mut Spent::default())?);
    Ok((rings(outline), overlap))
}

/// Every area by itself, first the one that `order` says, with what lies in it on the left of all its
/// rings. Nothing of the others matters. One in which nothing lies is left out.
pub fn each(areas: &Areas, order: &[usize]) -> Result<Areas, String> {
    let (mut places, mut ring_ends, mut area_ends) = (Vec::with_capacity(areas.places().len()), Vec::new(), Vec::new());
    let mut spent = Spent::default();
    for area in order {
        let edges: Vec<Edge> = inside::edges_of(areas, *area).collect();
        let mut edges = apart(&edges, &mut spent)?;
        turn(&mut edges);
        let one = rings(edges.into_iter().map(|edge| [edge.from, edge.to]).collect());
        if one.is_empty() {
            continue;
        }
        for ring in one.rings() {
            places.extend_from_slice(ring);
            ring_ends.push(places.len() as u32);
        }
        area_ends.push(ring_ends.len() as u32);
    }
    Ok(Areas::new(places, ring_ends, area_ends).expect("the rings of areas"))
}

/// Longitude and latitude, as numbers to count with.
fn xy(p: Place) -> [i64; 2] {
    [p.lon().into(), p.lat().into()]
}

/// Twice the area of the triangle `a`, `b`, `p`: above 0 if `p` is on the left of the way from
/// `a` to `b`. (Up to 6.5e18: just what an `i64` holds, but more is made of it.)
pub fn side(a: Place, b: Place, p: Place) -> i128 {
    let ([ax, ay], [bx, by], [px, py]) = (xy(a), xy(b), xy(p));
    i128::from(bx - ax) * i128::from(py - ay) - i128::from(px - ax) * i128::from(by - ay)
}

/// Where two edges cross that do not only touch, in whole steps.
fn crossing(a: &Edge, b: &Edge) -> Option<Place> {
    let (from, to) = (side(b.from, b.to, a.from), side(b.from, b.to, a.to));
    let (begin, end) = (side(a.from, a.to, b.from), side(a.from, a.to, b.to));
    if from == 0 || to == 0 || begin == 0 || end == 0 || (from > 0) == (to > 0) || (begin > 0) == (end > 0) {
        return None;
    }
    // So far on the way along `a`: `from` of `from - to`. To the nearest step.
    let (part, whole) = if from > 0 { (from, from - to) } else { (-from, to - from) };
    let ([ax, ay], [bx, by]) = (xy(a.from), xy(a.to));
    let at = |a: i64, b: i64| a + (2 * i128::from(b - a) * part + whole).div_euclid(2 * whole) as i64;
    Place::new(at(ay, by) as i32, at(ax, bx) as i32)
}

/// Whether an edge passes the square of one step around a place. The square's lower and left
/// sides belong to it: it is all that is rounded to that place.
fn passes(edge: &Edge, p: Place) -> bool {
    let ([ax, ay], [bx, by]) = (xy(edge.from), xy(edge.to));
    // How far the edge is from the middle of the square, and how far away it may be to touch a
    // corner. Both times twice its length.
    let (far, corner) = (2 * side(edge.from, edge.to, p), i128::from((bx - ax).abs() + (by - ay).abs()));
    // If it does no more than touch one, that has to be the lower left one.
    far.abs() < corner || (far.abs() == corner && (bx > ax) != (by > ay) && (far > 0) == (bx > ax))
}

/// Strips of latitude in which edges and places are compared with each other. They are as high as
/// an edge is on average, or a part of one if they will be cut into so many. So they are few, on
/// average up to three to a part, and there is little in each: on a map of the Earth as well as
/// on one of a harbour.
struct Strips(i32);

impl Strips {
    fn of(edges: &[Edge], parts: usize) -> Self {
        let height = |edge: &Edge| i64::from(edge.lats()[1]) - i64::from(edge.lats()[0]);
        let all: i64 = edges.iter().map(height).sum();
        Self((all / parts.max(1) as i64).max(1) as i32)
    }

    /// The strip in which a latitude is, counted from the south pole.
    fn at(&self, lat: i32) -> i32 {
        (lat + 90 * Place::DEGREE) / self.0
    }

    /// From where to where an edge is in a strip, from west to east, and a step more.
    fn reach(&self, edge: &Edge, strip: i32) -> [i64; 2] {
        let ([ax, ay], [west, east]) = (xy(edge.from).map(|at| at as f64), edge.lons().map(f64::from));
        let steps = |[from, to]: [i32; 2]| f64::from(to) - f64::from(from);
        // Endless if it goes along a parallel: then it is there from end to end.
        let slope = steps([edge.from.lon(), edge.to.lon()]) / steps([edge.from.lat(), edge.to.lat()]);
        let south = f64::from(strip) * f64::from(self.0) - f64::from(90 * Place::DEGREE) - 0.5;
        let [a, b] = [south, south + f64::from(self.0)].map(|lat| (ax + slope * (lat - ay)).clamp(west, east));
        [a.min(b).floor() as i64 - 1, a.max(b).ceil() as i64 + 1]
    }
}

/// Refuses to compare edges with what is near them more often than [`LOOKS`].
fn enough(looks: usize) -> Result<(), String> {
    if looks > LOOKS { Err(format!("outlines that come near each other more than {LOOKS} times")) } else { Ok(()) }
}

/// The places at which edges cross each other, once for every two that do.
fn crossings(edges: &[Edge], spent: &mut Spent) -> Result<Vec<Place>, String> {
    let strips = Strips::of(edges, edges.len());
    let west = |edge: &Edge| edge.lons()[0];
    let mut coming: Vec<&Edge> = edges.iter().collect();
    coming.sort_unstable_by_key(|edge| edge.lats()[0]);
    let mut coming = coming.into_iter().peekable();
    let (mut places, mut looks) = (Vec::new(), spent.looks[0]);
    let most = CROSSINGS - spent.crossings;
    // With those of the others that begin before `a` ends. All of them begin as far west as it
    // does, or further east.
    let mut compare = |a: &Edge, others: &[&Edge]| {
        let near = others.iter().take_while(|b| west(b) < a.lons()[1]).inspect(|_| looks += 1);
        places.extend(near.filter_map(|b| crossing(a, b)));
        enough(looks)?;
        if places.len() > most { Err(format!("outlines that cross each other more than {CROSSINGS} times")) } else { Ok(()) }
    };
    // Strip by strip from south to north, with those that pass it from west to east. Two are
    // compared when the second of them comes.
    let (mut here, mut new): (Vec<&Edge>, Vec<&Edge>) = Default::default();
    let mut now = 0;
    loop {
        here.retain(|edge| strips.at(edge.lats()[1]) >= now);
        if here.is_empty() {
            // On to where the next one begins.
            let Some(edge) = coming.peek() else {
                spent.crossings += places.len();
                spent.looks[0] = looks;
                return Ok(places);
            };
            now = strips.at(edge.lats()[0]);
        }
        while let Some(edge) = coming.next_if(|edge| strips.at(edge.lats()[0]) == now) {
            new.push(edge);
        }
        new.sort_unstable_by_key(|edge| west(edge));
        for (i, a) in new.iter().enumerate() {
            compare(a, &new[i + 1..])?;
            compare(a, &here[here.partition_point(|b| west(b) < west(a))..])?;
        }
        for a in &here {
            compare(a, &new[new.partition_point(|b| west(b) <= west(a))..])?;
        }
        here.append(&mut new);
        here.sort_unstable_by_key(|edge| west(edge));
        now += 1;
    }
}

/// The same edges in parts, which meet nowhere but at their ends.
pub fn apart(edges: &[Edge], spent: &mut Spent) -> Result<Vec<Edge>, String> {
    let mut places = crossings(edges, spent)?;
    let strips = Strips::of(edges, edges.len() + places.len());
    // If none cross, all stay where they are, and are cut only where others end on them.
    let bent = !places.is_empty();
    // Every end is where the next edge of its ring begins.
    places.extend(edges.iter().map(|edge| edge.from));
    let order = |p: &Place| (strips.at(p.lat()), i64::from(p.lon()), p.lat());
    places.sort_unstable_by_key(order);
    places.dedup();
    let mut parts = Vec::with_capacity(edges.len().max(places.len()));
    let (mut on, mut looks) = (Vec::new(), spent.looks[1]);
    let most = edges.len() + CUTS - spent.cuts;
    for edge in edges {
        let [south, north] = edge.lats();
        let [west, east] = edge.lons();
        for strip in strips.at(south)..=strips.at(north) {
            let [from, to] = strips.reach(edge, strip);
            let first = places.partition_point(|p| order(p) < (strip, from, i32::MIN));
            let near = places[first..].iter().take_while(|p| order(p) <= (strip, to, i32::MAX)).inspect(|_| looks += 1);
            on.extend(near.copied().filter(|p| {
                let beside = !(south..=north).contains(&p.lat()) || !(west..=east).contains(&p.lon());
                !beside && if bent { passes(edge, *p) } else { side(edge.from, edge.to, *p) == 0 }
            }));
            enough(looks)?;
        }
        // On its way it goes only north or only south, and only east or only west.
        let [x, y] = xy(edge.from);
        on.sort_unstable_by_key(|p| (xy(*p)[0] - x).abs() + (xy(*p)[1] - y).abs());
        parts.extend(on.windows(2).map(|two| Edge { from: two[0], to: two[1], area: edge.area }));
        on.clear();
        if parts.len() > most {
            return Err(format!("outlines that meet each other more than {CUTS} times"));
        }
    }
    spent.cuts += parts.len().saturating_sub(edges.len());
    spent.looks[1] = looks;
    Ok(parts)
}

/// An edge that has begun and not ended, from the end that comes first to the other one, and in how
/// many areas lies what is beyond it, as far as the next one to the east. (A place comes before
/// another one if it is further south, or as far and further west.)
struct Passed {
    from: Place,
    to: Place,
    beyond: i32,
}

/// Says of all edges in how many areas lies what is on their left and what is on their right, seen
/// from the end that comes first: of all at once that have the same ends. `cross` is how many they
/// are after one more edge, on the way from west to east.
///
/// From place to place where edges end or begin, from south to north and on a parallel from west
/// to east. The edges that pass there are kept from west to east, each with the number beyond it:
/// that is the same from one end of it to the other, since nothing crosses it.
pub fn sides(edges: &mut [Edge], cross: impl Fn(i32, &Edge) -> i32, mut say: impl FnMut([Place; 2], [i32; 2], &[Edge])) {
    let ends = |edge: &Edge| if edge.from < edge.to { [edge.from, edge.to] } else { [edge.to, edge.from] };
    edges.sort_unstable_by_key(ends);
    let mut places: Vec<Place> = edges.iter().flat_map(ends).collect();
    places.sort_unstable();
    places.dedup();
    // From west to east.
    let mut passed: Vec<Passed> = Vec::new();
    let mut edges = &*edges;
    for at in places {
        // Those to the west of the place, then those that end there, then all others.
        let west = passed.partition_point(|edge| side(edge.from, edge.to, at) < 0);
        let ended = passed[west..].iter().take_while(|edge| edge.to == at).count();
        let begun;
        (begun, edges) = edges.split_at(edges.iter().take_while(|edge| ends(edge)[0] == at).count());
        let mut begun: Vec<&[Edge]> = begun.chunk_by(|a, b| ends(a) == ends(b)).collect();
        // From west to east. (One that goes east along the parallel is the last.)
        begun.sort_unstable_by(|a, b| side(at, ends(&a[0])[1], ends(&b[0])[1]).cmp(&0));
        let mut areas = if west > 0 { passed[west - 1].beyond } else { 0 };
        let begun = begun.into_iter().map(|same| {
            let ([from, to], left) = (ends(&same[0]), areas);
            areas = same.iter().fold(left, &cross);
            say([from, to], [left, areas], same);
            Passed { from, to, beyond: areas }
        });
        passed.splice(west..west + ended, begun);
    }
}

/// Two ends of an edge, turned so that the areas on its left stay there, or come there if it has none.
fn turned([from, to]: [Place; 2], left: i32) -> [Place; 2] {
    if left > 0 { [from, to] } else { [to, from] }
}

/// Every area by itself: turns its edges so that it is on their left, and leaves out those that have it
/// on both sides, or on none.
fn turn(edges: &mut Vec<Edge>) {
    // Whoever crosses one of its edges leaves or enters it. Those that stay take the place of those before.
    let (mut begin, mut stay, mut own) = (0, 0, Vec::new());
    while begin < edges.len() {
        let area = edges[begin].area;
        let end = begin + edges[begin..].iter().take_while(|edge| edge.area == area).count();
        let cross = |inside: i32, _: &Edge| 1 - inside;
        sides(&mut edges[begin..end], cross, |ends, [left, right], _| {
            if left != right {
                let [from, to] = turned(ends, left);
                own.push(Edge { from, to, area });
            }
        });
        edges[stay..stay + own.len()].copy_from_slice(&own);
        (begin, stay) = (end, stay + own.len());
        own.clear();
    }
    edges.truncate(stay);
}

/// The edges that have the areas on one side only, turned so that this is their left one. And
/// whether any has more than one area on a side.
fn outline(mut edges: Vec<Edge>) -> (Vec<[Place; 2]>, bool) {
    turn(&mut edges);
    // Then all together. Each has its area on its left now, so it can be told who leaves one. (To
    // know which ones they are is not needed, and with many in each other they were many.)
    let (mut outline, mut overlap) = (Vec::new(), false);
    let cross = |areas: i32, edge: &Edge| if edge.from < edge.to { areas - 1 } else { areas + 1 };
    sides(&mut edges, cross, |ends, [left, right], _| {
        // (What is on the left of one is on the right of the one before.)
        overlap |= right > 1;
        if (left > 0) != (right > 0) {
            outline.push(turned(ends, left));
        }
    });
    (outline, overlap)
}

/// All the edges in rows, end to beginning, as the rings of one area. Where more than two edges
/// meet, each goes on with the one that has the same part of what is outside on its right.
fn rings(mut outline: Vec<[Place; 2]>) -> Areas {
    outline.sort_unstable();
    let mut used = vec![false; outline.len()];
    let (mut places, mut ring_ends) = (Vec::with_capacity(outline.len()), Vec::new());
    for first in 0..outline.len() {
        if used[first] {
            continue;
        }
        let mut edge = first;
        loop {
            used[edge] = true;
            let [from, at] = outline[edge];
            places.push(from);
            // The last one that is met on the way round this place, with the clock, from where
            // the edge comes from: from there on it is all outside.
            let begin = outline.partition_point(|next| next[0] < at);
            let turn = |next: &[Place; 2]| side(at, from, next[1]).signum();
            let next = (begin..outline.len())
                .take_while(|i| outline[*i][0] == at)
                .max_by(|a, b| {
                    let (a, b) = (&outline[*a], &outline[*b]);
                    turn(a).cmp(&turn(b)).then(side(at, a[1], b[1]).cmp(&0))
                })
                .expect("an outline goes on wherever it comes to");
            if next == first {
                break;
            }
            // Every edge follows one other. So it ends.
            assert!(!used[next], "outlines that cross each other");
            edge = next;
        }
        ring_ends.push(places.len() as u32);
    }
    let area_ends = if ring_ends.is_empty() { vec![] } else { vec![ring_ends.len() as u32] };
    Areas::new(places, ring_ends, area_ends).expect("rings of three corners or more")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (Two that begin at one longitude had been compared twice, and 602,253 crossings were
    /// refused as more than a million.)
    #[test]
    fn two_edges_cross_once() {
        let place = |lat: i32, lon: i32| Place::new(lat, lon).unwrap();
        // Forty lines that all cross each other, from one longitude to another or not quite, in as
        // many strips as there are places or in few.
        for (apart, high) in [(0, 1000), (0, 10_000_000), (1, 1000), (1, 10_000_000)] {
            let line = |i: i32| Edge { from: place(i * high, i * apart), to: place(-i * high - i, 1_000_000_000 - i * i * apart), area: 0 };
            let mut lines: Vec<Edge> = (1..=40).map(line).collect();
            // Some go the other way.
            lines.iter_mut().step_by(3).for_each(|edge| std::mem::swap(&mut edge.from, &mut edge.to));
            assert_eq!(crossings(&lines, &mut Spent::default()).unwrap().len(), 40 * 39 / 2, "{apart} {high}");
        }
    }
}
