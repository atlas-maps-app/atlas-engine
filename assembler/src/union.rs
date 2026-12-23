//! Areas made into one: what lies in any of them, without the borders between those that
//! touch and without what lies inside of others.
//!
//! All of it happens on the map, in whole steps of latitude and longitude, and every decision
//! is exact. Only a place where two outlines cross has to be rounded to a step. That moves
//! them by 8 mm at most, and once more where they then cross something else.

use crate::inside::{self, Edge, Inside};
use atlas_geo::{Areas, Place};

/// Strips of latitude in which edges are compared with each other, a tenth of a degree each.
const STRIPS: i64 = 1800;
/// Of the sphere with the surface of the ellipsoid.
const EARTH_RADIUS_KM: f64 = 6371.007;

/// What lies in any of the areas, as one area. All of its rings have it on their left, those
/// around it as well as those around holes, and every hole has a ring of its own.
pub fn union(all: &[Areas]) -> Areas {
    let mut edges = Vec::with_capacity(all.iter().map(|areas| areas.places().len()).sum());
    let mut before = 0;
    for areas in all {
        edges.extend(inside::edges(areas).map(|edge| Edge { area: before + edge.area, ..edge }));
        before += areas.len() as u32;
    }
    // It ends: every part is shorter than what was cut, and in whole steps. (A rounded place is
    // still in the box around its edge, whose longest way is the edge.)
    while cut(&mut edges) {}
    rings(outline(edges))
}

/// Longitude and latitude, as numbers to count with.
fn xy(p: Place) -> [i64; 2] {
    [p.lon().into(), p.lat().into()]
}

/// Twice the area of the triangle `a`, `b`, `p`: above 0 if `p` is on the left of the way from
/// `a` to `b`. (Up to 2.6e19, too much for an `i64`.)
fn side(a: Place, b: Place, p: Place) -> i128 {
    let ([ax, ay], [bx, by], [px, py]) = (xy(a), xy(b), xy(p));
    i128::from(bx - ax) * i128::from(py - ay) - i128::from(px - ax) * i128::from(by - ay)
}

/// Whether `p`, which is on the line through `a` and `b`, is between them.
fn between(a: Place, b: Place, p: Place) -> bool {
    let ([ax, ay], [bx, by], [px, py]) = (xy(a), xy(b), xy(p));
    p != a && p != b && (ax.min(bx)..=ax.max(bx)).contains(&px) && (ay.min(by)..=ay.max(by)).contains(&py)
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

/// Cuts all edges where they meet others elsewhere than at their ends. Whether there were any
/// such places: because they are rounded, edges may meet again afterwards.
fn cut(edges: &mut Vec<Edge>) -> bool {
    let strip = |lat: i32| (i64::from(lat) + i64::from(90 * Place::DEGREE)) * STRIPS / i64::from(180 * Place::DEGREE + 1);
    // Every edge in every strip that it passes, from west to east.
    let mut strips: Vec<(i64, i32, u32)> = Vec::with_capacity(edges.len());
    for (i, edge) in edges.iter().enumerate() {
        let (south, north) = (edge.from.lat().min(edge.to.lat()), edge.from.lat().max(edge.to.lat()));
        strips.extend((strip(south)..=strip(north)).map(|strip| (strip, edge.from.lon().min(edge.to.lon()), i as u32)));
    }
    strips.sort_unstable();
    let mut cuts: Vec<(u32, Place)> = Vec::new();
    for (k, &(strip, _, i)) in strips.iter().enumerate() {
        let a = &edges[i as usize];
        let east = a.from.lon().max(a.to.lon());
        for &(_, _, j) in strips[k + 1..].iter().take_while(|other| other.0 == strip && other.1 <= east) {
            let b = &edges[j as usize];
            if let Some(p) = crossing(a, b) {
                cuts.extend([(i, p), (j, p)].into_iter().filter(|(k, p)| ![edges[*k as usize].from, edges[*k as usize].to].contains(p)));
                continue;
            }
            for (edge, k, other) in [(a, i, b), (b, j, a)] {
                let touches = |p: &Place| side(edge.from, edge.to, *p) == 0 && between(edge.from, edge.to, *p);
                cuts.extend([other.from, other.to].into_iter().filter(touches).map(|p| (k, p)));
            }
        }
    }
    // In the order in which they are on their edge.
    let along = |&(k, p): &(u32, Place)| {
        let ([ax, ay], [bx, by], [px, py]) = (xy(edges[k as usize].from), xy(edges[k as usize].to), xy(p));
        (k, i128::from(bx - ax) * i128::from(px - ax) + i128::from(by - ay) * i128::from(py - ay), p)
    };
    cuts.sort_unstable_by_key(along);
    cuts.dedup();
    for here in cuts.chunk_by(|a, b| a.0 == b.0) {
        let i = here[0].0 as usize;
        let (to, mut from) = (edges[i].to, here[0].1);
        edges[i].to = from;
        for next in here[1..].iter().map(|cut| cut.1).chain([to]) {
            edges.push(Edge { from, to: next, ..edges[i] });
            from = next;
        }
    }
    !cuts.is_empty()
}

/// The edges that have the areas on one side only, turned so that this is their left one. They
/// meet nowhere but at their ends.
fn outline(mut edges: Vec<Edge>) -> Vec<[Place; 2]> {
    let ends = |edge: &Edge| [edge.from.min(edge.to), edge.from.max(edge.to)];
    edges.sort_unstable_by_key(|edge| (ends(edge), edge.area));
    let inside = Inside::of(edges.iter().copied());
    let mut outline = Vec::new();
    let odd = |areas: &[u32]| areas.chunk_by(|a, b| a == b).filter(|same| same.len() % 2 == 1).count();
    for same in edges.chunk_by(|a, b| ends(a) == ends(b)) {
        // A place comes before another one if it is further south, or as far and further west.
        let [first, last] = ends(&same[0]);
        // From the middle of the edge to the west. That is on its left on the way north. If it
        // goes west itself: from just north of it, which is on its left on the way east.
        let middle = [xy(first), xy(last)];
        let mut areas: Vec<u32> = inside.west_of(middle[0][1] + middle[1][1], middle[0][0] + middle[1][0]).map(|edge| edge.area).collect();
        areas.sort_unstable();
        let left = odd(&areas) > 0;
        // Whoever crosses the edge leaves or enters the areas that it belongs to.
        areas.extend(same.iter().map(|edge| edge.area));
        areas.sort_unstable();
        let right = odd(&areas) > 0;
        if left != right {
            outline.push(if left { [first, last] } else { [last, first] });
        }
    }
    outline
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

/// The same without its holes of less than so many square kilometres: where areas should touch
/// and do not quite, because each was drawn apart from the other.
pub fn filled(one: &Areas, smallest: f64) -> Areas {
    let (mut places, mut ring_ends) = (Vec::with_capacity(one.places().len()), Vec::new());
    for ring in one.rings().filter(|ring| !(-smallest..0.0).contains(&square_km(ring))) {
        places.extend_from_slice(ring);
        ring_ends.push(places.len() as u32);
    }
    let area_ends = one.rings().take(1).map(|_| ring_ends.len() as u32).collect();
    Areas::new(places, ring_ends, area_ends).expect("rings of an area")
}

/// What a ring encloses, on a globe that is a sphere. Less than 0 if that is on its right.
pub fn square_km(ring: &[Place]) -> f64 {
    let radians = |steps: i64| (steps as f64 / f64::from(Place::DEGREE)).to_radians();
    let height = |p: Place| radians(p.lat().into()).sin();
    let edges = (0..ring.len()).map(|i| (ring[i], ring[(i + 1) % ring.len()]));
    // Below every edge there is a strip down to the first corner's parallel.
    let strips = edges.map(|(a, b)| radians(xy(a)[0] - xy(b)[0]) * ((height(a) + height(b)) * 0.5 - height(ring[0])));
    strips.sum::<f64>() * EARTH_RADIUS_KM * EARTH_RADIUS_KM
}
