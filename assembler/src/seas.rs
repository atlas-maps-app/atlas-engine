//! Where in a sea there is most room for its name.

use crate::edges::{Edges, squared};
use crate::inside::{self, Edge, Inside};
use crate::{rings, square_km, union};
use atlas_geo::cube::{FACES, Tile, to_unit};
use atlas_geo::{Areas, Place, WGS84_A, WGS84_B, ecef_to_geodetic, geodetic_to_ecef};
use atlas_math::DVec3;

/// An ocean, a sea, or a part of one with a name of its own.
#[derive(Clone, Debug)]
pub struct Sea {
    pub text: String,
    /// Where there is most room for its name: see [`roomiest`].
    pub place: Place,
    /// How large it is, metres: like a country, whose towns are as far from its middle.
    pub size: f64,
    /// As with a town, from which level on it is seen, and until which one at least. It is seen later if it
    /// is too small for its name there, and for longer if it does not fill a picture by then.
    pub levels: [f64; 2],
    /// What its name does not cross when it makes room for others. Without any it stays at its place.
    pub outline: Option<Edges>,
}

impl Sea {
    /// One with these areas, of which some may be `land`, or with what is `within` two corners on the map, in
    /// the south-west and in the north-east. `None` if there is no place for its name.
    ///
    /// It is as large as there is room around its name, or half as large as a square of its size: a long
    /// one has more room for a name than it is wide.
    pub fn of(text: String, areas: &Areas, within: Option<[Place; 2]>, land: &Dry, levels: [f64; 2]) -> Result<Option<Self>, String> {
        let one = match within {
            Some(corners) => union::union(&[part(areas, corners)])?,
            None => union::union(std::slice::from_ref(areas))?,
        };
        let square_km: f64 = one.rings().map(square_km).sum();
        let mut outline = Vec::new();
        for ring in rings::rings(&one)? {
            outline.extend((0..ring.points.len()).flat_map(|i| short([ring.points[i], ring.points[(i + 1) % ring.points.len()]])));
        }
        let Some((place, room)) = roomiest(&one, &outline, land) else {
            return Ok(None);
        };
        Ok(Some(Self { text, place, size: room.max(500.0 * square_km.sqrt()), levels, outline: Some(Edges::of(outline)) }))
    }
}

/// Land, from which names of seas keep away. (What is said of the outline of a sea leaves many islands
/// out.)
pub struct Dry {
    inside: Inside,
    coasts: Vec<Edge>,
}

impl Dry {
    pub fn new(land: &Areas) -> Self {
        Self { inside: Inside::of(inside::edges(land)), coasts: inside::edges(land).collect() }
    }
}

/// What of these areas is within two corners on the map, as one area.
///
/// Side by side: of an edge that crosses one, what is beyond it goes (I. E. Sutherland, G. W. Hodgman,
/// "Reentrant polygon clipping", 1974). Where a ring falls into parts by that, they stay connected by edges
/// along the side, there and back. They enclose nothing, and the union drops them.
fn part(areas: &Areas, [from, to]: [Place; 2]) -> Areas {
    let (mut places, mut ends) = (Vec::new(), Vec::new());
    for ring in areas.rings() {
        let mut ring: Vec<[f64; 2]> = ring.iter().map(|place| [place.lat(), place.lon()].map(f64::from)).collect();
        for (axis, side, beyond) in [(0, from.lat(), -1.0), (1, from.lon(), -1.0), (0, to.lat(), 1.0), (1, to.lon(), 1.0)] {
            let far = |at: &[f64; 2]| beyond * (at[axis] - f64::from(side));
            let mut left = Vec::with_capacity(ring.len() + 4);
            for (i, b) in ring.iter().enumerate() {
                let a = &ring[(i + ring.len() - 1) % ring.len()];
                if (far(a) > 0.0) != (far(b) > 0.0) {
                    let on = far(a) / (far(a) - far(b));
                    left.push([0, 1].map(|k| a[k] + on * (b[k] - a[k])));
                }
                if far(b) <= 0.0 {
                    left.push(*b);
                }
            }
            ring = left;
        }
        let mut ring: Vec<Place> =
            ring.iter().map(|at| Place::new(at[0].round() as i32, at[1].round() as i32).expect("between two places")).collect();
        // (Where it only touches a side there may be less left than a ring has, or one place twice.)
        ring.dedup();
        if ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        if ring.len() > 2 {
            places.extend(ring);
            ends.push(places.len() as u32);
        }
    }
    let areas = if ends.is_empty() { vec![] } else { vec![ends.len() as u32] };
    Areas::new(places, ends, areas).expect("rings, one behind the other")
}

/// From the middle of the Earth, of a place in unit space.
fn metres(place: DVec3) -> DVec3 {
    place.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B))
}

/// No part of an outline is longer than that, in metres. It goes straight through the ground, no deeper
/// than [`DEEP`] below what it stands for. (Twice that has to be less than the kilometre by which a search
/// for the best place may be wrong, or it would not end.)
const SHORT: f64 = 100_000.0;
const DEEP: f64 = 200.0;
/// The globe is nowhere rounder than a ball with this radius.
const ROUND: f64 = WGS84_B / WGS84_A * WGS84_B;

/// An edge in unit space, straight as seen from the middle of the Earth, in such parts.
fn short([from, to]: [DVec3; 2]) -> impl Iterator<Item = [DVec3; 2]> {
    let way = to - from;
    let parts = (way.length() * WGS84_A / SHORT).ceil().max(1.0) as u32;
    let at = move |i: u32| if i == parts { metres(to) } else { metres((from + way * (f64::from(i) / f64::from(parts))).normalize()) };
    (0..parts).map(move |i| [if i == 0 { metres(from) } else { at(i) }, at(i + 1)])
}

/// Where in an area, as [`union`] makes it, it is farthest to any of its outlines and to land, and how
/// far, in metres: where there is most room for a name. There may be a place with a hundredth and a
/// kilometre more. `None` if there is none with a kilometre.
///
/// Six tiles are the whole globe. The one that may have the best place in it is replaced by its
/// quarters, until none can have one that is better by so much. They look only at those edges that may
/// be the nearest one to a place in them. (`None` as well for all of the globe, which has no outline.)
fn roomiest(one: &Areas, outline: &[[DVec3; 2]], land: &Dry) -> Option<(Place, f64)> {
    let ends = |axis: fn(Place) -> i32| {
        let all = || one.places().iter().map(|place| axis(*place));
        Some([all().min()?, all().max()?])
    };
    let (lats, lons) = (ends(Place::lat)?, ends(Place::lon)?);
    let inside = Inside::of(inside::edges(one));
    let mut edges = outline.to_vec();
    // Coasts that are not even in the box around it on the map are farther away than its outline. (And where
    // the map ends in the middle of land that is no coast, but farther away than one.)
    let meet = |[a, b]: [i32; 2], [from, to]: [i32; 2]| a <= to && b >= from;
    let near = land.coasts.iter().filter(|edge| meet(edge.lats(), lats) && meet(edge.lons(), lons));
    let unit = |place: Place| to_unit(geodetic_to_ecef(place.geodetic(0.0)));
    edges.extend(near.flat_map(|edge| short([edge.from, edge.to].map(unit))));
    if edges.is_empty() {
        return None;
    }
    struct Look {
        tile: Tile,
        place: Place,
        /// How much room there is at its middle: below nothing if that is on land.
        room: f64,
        /// No place in it has more.
        can: f64,
        edges: Vec<[DVec3; 2]>,
    }
    let look = |tile: Tile, edges: &[[DVec3; 2]]| {
        let middle = metres(tile.at(0.5, 0.5));
        let corner = |[x, y]: [f64; 2]| (metres(tile.at(x, y)) - middle).length();
        let across = [[0.0, 0.0], [0.0, 1.0], [1.0, 0.0], [1.0, 1.0]].map(corner).into_iter().fold(0.0, f64::max);
        let far: Vec<f64> = edges.iter().map(|edge| squared(middle, edge).sqrt()).collect();
        let away = far.iter().copied().fold(f64::INFINITY, f64::min);
        let edges = edges.iter().zip(&far).filter(|(_, far)| **far <= away + 2.0 * across).map(|(edge, _)| *edge).collect();
        let at = ecef_to_geodetic(middle);
        let place = Place::from_degrees(at.lat.to_degrees(), at.lon.to_degrees()).expect("a place on the globe");
        let [lat, lon] = [place.lat(), place.lon()].map(i64::from);
        if inside.any(lat, lon) && !land.inside.any(lat, lon) {
            return Look { tile, place, room: away, can: away + across, edges };
        }
        // From a middle that is not in the sea the way to any place in it crosses an edge, and that on the
        // globe, not straight through it as `across` goes.
        let way = 2.0 * ROUND * (0.5 * across / ROUND).asin();
        Look { tile, place, room: -away, can: way - away + 2.0 * DEEP, edges }
    };
    let mut looks: Vec<Look> = (0..FACES).map(|face| look(Tile::whole(face), &edges)).collect();
    let mut best = None;
    loop {
        let most = (0..looks.len()).max_by(|one, other| looks[*one].can.total_cmp(&looks[*other].can)).expect("some are left");
        let Look { tile, place, room, can, edges } = looks.swap_remove(most);
        if room > best.map_or(0.0, |(_, room)| room) {
            best = Some((place, room));
        }
        if can < 1.01 * best.map_or(0.0, |(_, room)| room) + 1000.0 {
            return best;
        }
        looks.extend((0..4).map(|i| look(tile.quarter(i), &edges)));
    }
}
