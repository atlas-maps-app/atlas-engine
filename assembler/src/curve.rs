//! The way of an edge of the map over the globe, worked out with nothing but what every computer rounds in
//! the same way. ([`crate::rings`] does the same with the sine of the system's library. What ships was made
//! so on a Mac, and has to come out again to the last byte for whoever checks it there.)

use crate::rings::{LONGEST, OFF, POINTS};
use crate::sine::sine_and_cosine;
use atlas_geo::{Place, WGS84_A, WGS84_B, WGS84_E2};
use atlas_math::DVec3;

/// The direction of a place in unit space, from latitude and longitude in steps. What is on the meridians of
/// 0, 90 and 180 degrees, where tiles have a border, or in a pole, is there to the last bit.
pub fn direction(lat: f64, lon: f64) -> DVec3 {
    let [[up, out], [y, x]] = [lat, lon].map(sine_and_cosine);
    // Out to the surface of the ellipsoid, whose axes are 1 here.
    let far = 1.0 / (1.0 - WGS84_E2 * up * up).sqrt();
    DVec3::new(far * out * x, far * out * y, far * (WGS84_B / WGS84_A) * up)
}

/// An edge of the map on the globe, without its last point, in as many parts as its curve asks for. (Why it
/// is so many, `rings.rs` says.)
pub fn along(a: Place, b: Place) -> impl ExactSizeIterator<Item = DVec3> {
    let [from, to] = [a, b].map(|p| [p.lat(), p.lon()].map(f64::from));
    let steps = [to[0] - from[0], to[1] - from[1]];
    let [north, east] = steps.map(|steps| (steps / f64::from(Place::DEGREE)).to_radians());
    // The sine of its latitude farthest from the equator, and the cosine of the nearest one.
    let [a, b] = [from[0].abs(), to[0].abs()];
    let far = sine_and_cosine(a.max(b))[0];
    let near = sine_and_cosine(if (from[0] < 0.0) == (to[0] < 0.0) { a.min(b) } else { 0.0 })[1];
    let long = (north * north + east * near * (east * near)).sqrt();
    let off = east.abs() * far * (long + north * north / long) / 8.0;
    let parts = (off / OFF).sqrt().max(steps[0].abs().max(steps[1].abs()) / LONGEST).ceil().max(1.0);
    (0..parts as u32).map(move |part| {
        let t = f64::from(part) / parts;
        direction(from[0] + t * steps[0], from[1] + t * steps[1])
    })
}

/// Refuses edges whose curves have too many points, before anybody makes them.
pub fn check_edges(edges: impl Iterator<Item = [Place; 2]>) -> Result<(), String> {
    let points: usize = edges.map(|[a, b]| along(a, b).len() - 1).sum();
    if points > POINTS { Err(format!("outlines with more than {POINTS} points on their curves")) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_geo::{Geodetic, cube, geodetic_to_ecef};

    /// Edges all over the map. Their points are where the globe has them, by the sine of a system's library,
    /// and between two of them the way is less than half a step of the map beside where the map has it.
    #[test]
    fn a_curve_is_where_the_globe_has_it() {
        let degree = f64::from(Place::DEGREE);
        let mut most = 0.0f64;
        for i in 1..400 {
            let part = |k: f64| (f64::from(i) * k).fract() * 2.0 - 1.0;
            let place = |lat: f64, lon: f64| Place::from_degrees(89.0 * part(lat), 179.0 * part(lon)).unwrap();
            let [a, b] = [place(0.618_034, 0.754_878), place(0.569_840, 0.324_718)];
            let on_the_globe = |t: f64| {
                let [lat, lon] = [[a.lat(), b.lat()], [a.lon(), b.lon()]].map(|ends| ends.map(f64::from)).map(|[a, b]| a + t * (b - a));
                cube::to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat / degree, lon / degree, 0.0)))
            };
            let end = direction(f64::from(b.lat()), f64::from(b.lon()));
            let points: Vec<DVec3> = along(a, b).chain([end]).collect();
            let parts = points.len() - 1;
            for (k, point) in points.iter().enumerate() {
                let off = (*point - on_the_globe(k as f64 / parts as f64)).length();
                assert!(off < 1e-14, "{a:?} to {b:?}: point {k} of {parts} is {off} beside its place");
            }
            for k in [0, parts / 3, parts / 2, parts - 1] {
                let (map, from, way) = (on_the_globe((k as f64 + 0.5) / parts as f64), points[k], (points[k + 1] - points[k]).normalize());
                // (Across the way as it is seen from the middle of the Earth.)
                most = most.max(((map - from) - way * (map - from).dot(way)).cross(map).length());
            }
        }
        let step = (1.0 / degree).to_radians();
        assert!((0.35..0.5).contains(&(most / step)), "{} steps", most / step);
    }
}
