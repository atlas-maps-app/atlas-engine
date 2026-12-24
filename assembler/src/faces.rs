//! Rings on the globe, cut where they go from one face of the cube to the next.

use crate::rings::Ring;
use atlas_geo::cube;
use atlas_math::DVec3;
use std::borrow::Borrow;

/// A part of an outline on one face. It goes from one edge of the face to another, or it
/// is closed, and then ends with its first point.
pub struct Line {
    pub face: u8,
    /// Across and up, from -1 to 1.
    pub points: Vec<[f64; 2]>,
    /// What the whole outline encloses, as [`Ring::area`].
    pub area: f64,
}

/// Where the ways from `a`, on the face, to `b`, not on it, leaves the face, and the face
/// that it comes to. All in unit space.
///
/// On the edge two coordinates have the same size to the last bit. So both faces put the
/// place on their very edge, and equally far along it.
fn leave(face: u8, a: DVec3, b: DVec3) -> (DVec3, u8) {
    let (a, b) = (cube::to_face(face, a), cube::to_face(face, b));
    let distances = |p: DVec3| [p.z - p.x, p.z + p.x, p.z - p.y, p.z + p.y];
    let (da, db) = (distances(a), distances(b));
    let (mut side, mut t) = (0, f64::INFINITY);
    for i in 0..4 {
        if db[i] < 0.0 {
            // Not below 0, which `da` may be by rounding.
            let here = da[i].max(0.0) / (da[i].max(0.0) - db[i]);
            if here < t {
                (side, t) = (i, here);
            }
        }
    }
    let p = a + (b - a) * t;
    let sign = if side % 2 == 0 { 1.0 } else { -1.0 };
    let (p, beyond) = if side < 2 {
        let out = (p.z + sign * p.x) * 0.5;
        (DVec3::new(sign * out, p.y.clamp(-out, out), out), DVec3::X)
    } else {
        let out = (p.z + sign * p.y) * 0.5;
        (DVec3::new(p.x.clamp(-out, out), sign * out, out), DVec3::Y)
    };
    (cube::from_face(face, p), cube::face_of(cube::from_face(face, beyond * sign)))
}

fn on_face(face: u8, p: DVec3) -> bool {
    let q = cube::to_face(face, p);
    q.x.abs() <= q.z && q.y.abs() <= q.z
}

/// A way over the globe, cut where it goes from one face to the next: every part, on which face
/// it is, and its points there. Each begins where the one before it ends.
pub fn parts(points: impl IntoIterator<Item = DVec3>) -> Vec<(u8, Vec<[f64; 2]>)> {
    let on = |face: u8, p: DVec3| {
        let q = cube::to_face(face, p);
        [q.x / q.z, q.y / q.z]
    };
    let mut points = points.into_iter();
    let mut parts = Vec::new();
    let Some(mut a) = points.next() else { return parts };
    let mut face = cube::face_of(a);
    let mut part = vec![on(face, a)];
    for b in points {
        // The shortest way between two places meets three edges at most.
        for _ in 0..4 {
            if on_face(face, b) {
                break;
            }
            let (edge, next) = leave(face, a, b);
            part.push(on(face, edge));
            parts.push((face, std::mem::replace(&mut part, vec![on(next, edge)])));
            (a, face) = (edge, next);
        }
        assert!(on_face(face, b), "a way over the globe that does not arrive");
        part.push(on(face, b));
        a = b;
    }
    parts.push((face, part));
    parts
}

/// All parts of all rings.
pub fn lines(rings: impl IntoIterator<Item = impl Borrow<Ring>>) -> Vec<Line> {
    let mut lines = Vec::new();
    for ring in rings {
        let ring = ring.borrow();
        let mut parts = parts(ring.points.iter().chain(&ring.points[..1]).copied());
        // The ring began somewhere on a face: what came first goes on from what comes last.
        if parts.len() > 1 && parts[0].0 == parts[parts.len() - 1].0 {
            let (face, mut points) = parts.pop().expect("two or more");
            points.extend_from_slice(&parts[0].1[1..]);
            parts[0] = (face, points);
        }
        lines.extend(parts.into_iter().map(|(face, points)| Line { face, points, area: ring.area }));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(points: Vec<DVec3>) -> Ring {
        Ring { points, area: 1.0 }
    }

    fn direction(line: &Line, i: usize) -> DVec3 {
        let [x, y] = line.points[i];
        cube::from_face(line.face, DVec3::new(x, y, 1.0))
    }

    /// Whether a point is on the very edge of its face.
    fn on_edge([x, y]: [f64; 2]) -> bool {
        x.abs().max(y.abs()) == 1.0
    }

    /// The lines of a ring one after the other are the ring, and every one begins exactly
    /// where the one before it ends.
    fn check(points: Vec<DVec3>) -> usize {
        let lines = lines(&[ring(points.clone())]);
        let ends = |line: &Line| (direction(line, 0), direction(line, line.points.len() - 1));
        // Ends that belong together have the same two numbers along the edge, but for the sign.
        for line in &lines {
            assert!(line.points.iter().all(|[x, y]| x.abs() <= 1.0 && y.abs() <= 1.0));
            let (first, last) = (line.points[0], *line.points.last().unwrap());
            if lines.len() == 1 {
                assert_eq!(first, last, "closed");
            } else {
                assert!(on_edge(first) && on_edge(last), "{first:?} {last:?}");
            }
        }
        if lines.len() > 1 {
            for i in 0..lines.len() {
                let (end, begin) = (ends(&lines[i]).1, ends(&lines[(i + 1) % lines.len()]).0);
                let sizes = |p: DVec3| {
                    let mut s = [p.x.abs(), p.y.abs(), p.z.abs()];
                    s.sort_by(f64::total_cmp);
                    s
                };
                assert_eq!(sizes(end), sizes(begin), "the same place to the last bit");
                assert!((end - begin).length() < 1e-15);
            }
        }
        // Every point of the ring is there, in its order, and nothing but edges between.
        let mut all: Vec<DVec3> = lines
            .iter()
            .flat_map(|line| (0..line.points.len()).filter(|i| !on_edge(line.points[*i])).map(|i| direction(line, i).normalize()))
            .collect();
        all.dedup_by(|a, b| (*a - *b).length() < 1e-14);
        if all.len() > 1 && (all[0] - *all.last().unwrap()).length() < 1e-14 {
            all.pop();
        }
        assert_eq!(all.len(), points.len());
        let begin = points.iter().position(|p| (p.normalize() - all[0]).length() < 1e-14).unwrap();
        for (i, p) in all.iter().enumerate() {
            assert!((points[(begin + i) % points.len()].normalize() - *p).length() < 1e-14);
        }
        lines.len()
    }

    #[test]
    fn a_ring_is_cut_where_it_leaves_a_face_and_nowhere_else() {
        let p = |x, y, z| DVec3::new(x, y, z);
        assert_eq!(check(vec![p(1.0, -0.1, -0.1), p(1.0, 0.1, -0.1), p(1.0, 0.0, 0.1)]), 1);
        // Over one edge and back.
        assert_eq!(check(vec![p(1.0, 0.9, -0.1), p(0.9, 1.0, -0.1), p(0.9, 1.0, 0.1), p(1.0, 0.9, 0.1)]), 2);
        // Once around a corner.
        assert_eq!(check(vec![p(1.0, 0.9, 0.9), p(0.9, 1.0, 0.9), p(0.9, 0.9, 1.0)]), 3);
        // Around the equator, and around the globe over both poles.
        let around = |n: u32, axis: fn(f64, f64) -> DVec3| {
            (0..n).map(|i| (f64::from(i) + 0.3) / f64::from(n) * std::f64::consts::TAU).map(|t| axis(t.cos(), t.sin())).collect()
        };
        assert_eq!(check(around(40, |c, s| DVec3::new(c, s, 0.01))), 4);
        assert_eq!(check(around(40, |c, s| DVec3::new(c, 0.01, s))), 4);
    }

    #[test]
    fn no_way_is_too_close_to_a_corner_or_an_edge() {
        let mut seed = 1u64;
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 52) as f64 - 1.0
        };
        let mut cut = [0; 8];
        for i in 0..20_000 {
            // Triangles of every size at a corner of the cube or on one of its edges.
            let size = 10f64.powi(-(i % 16));
            let corner = DVec3::new(random().signum(), random().signum(), if i % 3 == 0 { random() } else { random().signum() });
            let points: Vec<DVec3> = (0..3).map(|_| corner + DVec3::new(random(), random(), random()) * (0.7 * size)).collect();
            let lines = lines(&[ring(points.clone())]);
            cut[lines.len().min(7)] += 1;
            for line in &lines {
                assert!(line.points.iter().all(|[x, y]| x.abs() <= 1.0 && y.abs() <= 1.0));
                let (first, last) = (line.points[0], *line.points.last().unwrap());
                assert!((lines.len() == 1 && first == last) || (on_edge(first) && on_edge(last)));
            }
        }
        // A triangle meets the three edges at a corner in four points at most.
        assert!(cut[1..5].iter().all(|n| *n > 1000) && cut[5..] == [0; 3], "all kinds of them: {cut:?}");
    }
}
