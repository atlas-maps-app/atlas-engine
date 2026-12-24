//! Roofs that are not flat: from a shape and an outline to faces.
//!
//! What the shapes are is said in OpenStreetMap's wiki
//! (<https://wiki.openstreetmap.org/wiki/Key:roof:shape>). How they lie on an outline follows
//! streets.gl's `getRoofTypeFromOSMRoofShape.ts`, `tagHelpers.ts`, `SkillionRoofBuilder.ts`,
//! `OrientedRoofBuilder.ts`, `GambrelRoofBuilder.ts`, `OrientedSaltboxRoofBuilder.ts`,
//! `CurvedRoofBuilder.ts` and `OnionRoofBuilder.ts`
//! (<https://github.com/StrandedKitty/streets-gl>, MIT License, Copyright (c) 2020-2023
//! StrandedKitty: `docs/port/streets-gl-LICENSE.txt`).
//!
//! * How high skillion, gabled and round roofs are in a place depends on how far across the
//!   building it is. Where they are folded a line goes from wall to wall, and the outline gets a
//!   corner at both of its ends. So the top of every wall is a straight line, and all faces have
//!   corners of the outline only.
//! * Pyramids, domes and onions go up from the outline to a place that sees all of it.
//! * Hipped roofs, and what is made of them, have a face above every wall ([`hipped`]). So do gabled
//!   ones on what is not nearly a rectangle: a house with two wings has two ridges.
//!
//! All of it is laid out in `f64` and rounded to steps. What comes of that is not taken on trust:
//! the mesh that a device will make of it is made and looked at here ([`Solid::is_sound`]).

use super::heights::count;
use super::hipped::{self, ROUNDED, Slopes};
use super::outline::{Corner, Outline, area, edges, grouped, holds, side, traced};
use super::skeleton::{Vec2, dot};
use super::{Roof, Solid};
use atlas_buildings::{CORNERS, Link, Mesh, Vertex, normal};
use std::collections::{HashMap, HashSet};
use std::f64::consts::{FRAC_PI_2, PI};

/// A shape of a roof.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    #[default]
    Flat,
    Skillion,
    Gabled,
    Round,
    Pyramidal,
    Dome,
    Onion,
    Hipped,
    /// Its gables end halfway up.
    HalfHipped,
    /// One of its ends has no gable.
    SideHipped,
    /// One of its gables ends halfway up.
    SideHalfHipped,
    /// Hipped, and steeper below than above.
    Mansard,
    /// Gabled, and steeper below than above.
    Gambrel,
    /// Gabled, but one side goes down farther than the other.
    Saltbox,
    /// Two slopes, and flat between them.
    DoubleSaltbox,
    /// Slopes on all sides, and flat between them.
    QuadrupleSaltbox,
}

impl Kind {
    pub const ALL: [Self; 16] = [
        Self::Flat,
        Self::Skillion,
        Self::Gabled,
        Self::Round,
        Self::Pyramidal,
        Self::Dome,
        Self::Onion,
        Self::Hipped,
        Self::HalfHipped,
        Self::SideHipped,
        Self::SideHalfHipped,
        Self::Mansard,
        Self::Gambrel,
        Self::Saltbox,
        Self::DoubleSaltbox,
        Self::QuadrupleSaltbox,
    ];

    /// The shape that a tag names, if it is one of these, or nearly so.
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "flat" => Self::Flat,
            "skillion" | "lean_to" | "monopitch" | "shed" | "sloped" => Self::Skillion,
            "gabled" | "gable" | "pitched" | "gabled_height_moved" => Self::Gabled,
            "round" => Self::Round,
            "pyramidal" | "pyramid" | "cone" => Self::Pyramidal,
            "dome" => Self::Dome,
            "onion" => Self::Onion,
            "hipped" | "hipped-and-gabled" | "equal_hipped" => Self::Hipped,
            "half-hipped" => Self::HalfHipped,
            "side_hipped" => Self::SideHipped,
            "side_half-hipped" => Self::SideHalfHipped,
            "mansard" => Self::Mansard,
            "gambrel" => Self::Gambrel,
            "saltbox" => Self::Saltbox,
            "double_saltbox" => Self::DoubleSaltbox,
            "quadruple_saltbox" => Self::QuadrupleSaltbox,
            _ => return None,
        })
    }
}

/// Where a roof bends that is steeper below: so far on the way up, and so high.
const BEND: [f64; 2] = [0.3, 0.6];

/// What tags say about a roof, but for how high it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wish {
    pub kind: Kind,
    /// How steep it is, in degrees, if that says anything about a roof of this shape.
    pub angle: Option<f64>,
    /// Where the water runs, in degrees from north to the east, and by how much that may be wrong.
    pub direction: Option<[f64; 2]>,
    /// Whether the ridge goes across the building or along it, if somebody says so.
    pub across: Option<bool>,
    /// The shape is not one of those that are known here, so it is flat.
    pub strange: bool,
}

impl Wish {
    /// `None` if nothing is said about the shape. The second number says how many tags should say
    /// something about it, and do not.
    pub fn of<'a>(tag: impl Fn(&str) -> Option<&'a str>) -> (Option<Self>, u32) {
        let Some(name) = tag("roof:shape") else { return (None, 0) };
        let kind = Kind::named(name);
        let angle = tag("roof:angle").map(|text| count(text.trim_end_matches('°')).filter(|angle| (0.0..=80.0).contains(angle)));
        let direction = tag("roof:direction").map(direction);
        let across = tag("roof:orientation").map(|text| ["along", "across"].iter().position(|name| *name == text));
        let nonsense = [angle == Some(None), direction == Some(None), across == Some(None)].map(u32::from).iter().sum();
        let has_angle = |kind| ![Kind::Flat, Kind::Round, Kind::Dome, Kind::Onion].contains(&kind);
        let wish = Self {
            kind: kind.unwrap_or_default(),
            angle: angle.flatten().filter(|_| kind.is_some_and(has_angle)),
            direction: direction.flatten(),
            across: across.flatten().map(|i| i == 1),
            strange: kind.is_none(),
        };
        (Some(wish), nonsense)
    }
}

/// What is so many degrees from north to the east.
fn towards(angle: f64) -> Vec2 {
    let (east, north) = angle.to_radians().sin_cos();
    [east, north]
}

/// A direction in degrees from north to the east, and by how much it may be wrong. Letters stand
/// for the nearest of 8 or 16 directions. Whoever writes a number has seldom measured it.
fn direction(text: &str) -> Option<[f64; 2]> {
    const NAMES: [&str; 16] = ["N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW", "NW", "NNW"];
    if let Some(i) = NAMES.iter().position(|name| name.eq_ignore_ascii_case(text.trim())) {
        return Some([22.5 * i as f64, if i % 2 == 0 { 22.5 } else { 11.25 }]);
    }
    count(text.trim_end_matches('°')).filter(|angle| (-360.0..=360.0).contains(angle)).map(|angle| [angle.rem_euclid(360.0), 10.0])
}

fn real(p: Corner) -> Vec2 {
    p.map(f64::from)
}

/// From where to where an outline reaches in a direction.
fn reach(outline: &Outline, to: Vec2) -> Vec2 {
    let far = outline.walks[0].iter().map(|p| dot(real(*p), to));
    far.fold([f64::INFINITY, f64::NEG_INFINITY], |[least, most], at| [least.min(at), most.max(at)])
}

fn wide(outline: &Outline, to: Vec2) -> f64 {
    let [from, to] = reach(outline, to);
    to - from
}

/// How many corners it has.
fn size(outline: &Outline) -> usize {
    outline.walks.iter().map(Vec::len).sum()
}

/// The directions of the smallest rectangle around an outline: that along it and that across it.
/// One of its sides is on a side of the hull (H. Freeman and R. Shapira, "Determining the
/// minimum-area encasing rectangle for an arbitrary closed curve", 1975).
fn rectangle(outline: &Outline) -> [Vec2; 2] {
    let hull = hull(&outline.walks[0]);
    let mut best = (f64::INFINITY, [[1.0, 0.0], [0.0, 1.0]]);
    for [a, b] in edges(&hull) {
        let [x, y] = [0, 1].map(|i| f64::from(b[i] - a[i]));
        let along = [x, y].map(|at| at / x.hypot(y));
        let across = [-along[1], along[0]];
        let [long, short] = [wide(outline, along), wide(outline, across)];
        // (Of two that are as small, the first stays, however they are rounded.)
        if long * short < 0.999_999 * best.0 {
            best = (long * short, if long >= short { [along, across] } else { [across, along] });
        }
    }
    best.1
}

/// The corners of an outline that a string around it touches, against the clock (A. M. Andrew,
/// "Another efficient algorithm for convex hulls in two dimensions", 1979).
fn hull(walk: &[Corner]) -> Vec<Corner> {
    let mut all = walk.to_vec();
    all.sort_unstable();
    all.dedup();
    let half = |all: &mut dyn Iterator<Item = &Corner>| {
        let mut half: Vec<Corner> = Vec::new();
        for p in all {
            while let [.., a, b] = half[..] {
                if side(a, b, *p) > 0 {
                    break;
                }
                half.pop();
            }
            half.push(*p);
        }
        half.pop();
        half
    };
    let (mut hull, upper) = (half(&mut all.iter()), half(&mut all.iter().rev()));
    hull.extend(upper);
    hull
}

impl Wish {
    /// The direction in which the height of a roof changes, and where the water runs.
    fn across(&self, outline: &Outline) -> Vec2 {
        let [along, across] = rectangle(outline);
        let own = if self.across == Some(true) { along } else { across };
        let Some([angle, off]) = self.direction else { return own };
        let to = towards(angle);
        // The side of the building that looks there, or nearly so.
        let sides = [along, across, along.map(|at| -at), across.map(|at| -at)];
        let near = sides.into_iter().max_by(|a, b| dot(*a, to).total_cmp(&dot(*b, to))).unwrap_or(to);
        // A ridge is always along a side.
        if self.kind != Kind::Skillion || dot(near, to) >= off.to_radians().cos() { near } else { to }
    }

    /// Whether a roof with a ridge has just one, over all of the building: the outline is nearly a
    /// rectangle, or somebody says how the ridge lies. (But who says it of a block round a yard
    /// means those of its wings. One over the yard as well would be as high as a tower.)
    fn has_one_ridge(&self, outline: &Outline) -> bool {
        /// So much of the smallest rectangle around it is building.
        const FULL: f64 = 0.85;
        let sides = rectangle(outline).map(|side| wide(outline, side));
        let is_said = self.direction.is_some() || self.across.is_some();
        is_said && outline.walks.len() == 1 || outline.area() as f64 >= 2.0 * FULL * sides[0] * sides[1]
    }

    /// How high the roof is on an outline if nobody says it, in steps: as high as its angle makes
    /// it, or as roofs of this shape often are.
    pub fn rise(&self, outline: &Outline) -> f64 {
        /// The tangent of 30 degrees.
        const USUAL: f64 = 0.577;
        let slope = |usual: f64| self.angle.map_or(usual, |angle| angle.to_radians().tan());
        let short = || wide(outline, rectangle(outline)[1]);
        let across = || wide(outline, self.across(outline));
        // How far it is from the walls to the ridge.
        let deep = || match self.has_one_ridge(outline) && [Kind::Gabled, Kind::Gambrel].contains(&self.kind) {
            true => 0.5 * across(),
            false => {
                let slopes = self.slopes(self.kind).or(self.slopes(Kind::Hipped));
                let deepest = slopes.and_then(|slopes| hipped::deepest(outline, slopes));
                deepest.unwrap_or(if outline.walks.len() > 1 { 0.5 * outline.wide() } else { 0.5 * short() })
            }
        };
        match self.kind {
            Kind::Flat => 0.0,
            Kind::Skillion => slope(0.2) * across(),
            Kind::Round => USUAL * 0.5 * across(),
            Kind::Saltbox => slope(USUAL) * 0.7 * across(),
            Kind::DoubleSaltbox => slope(USUAL) * 0.25 * across(),
            Kind::Pyramidal if centre(outline).is_some() => slope(USUAL) * 0.5 * short(),
            Kind::Dome => 0.5 * short(),
            Kind::Onion => short(),
            // Below the bend that is twice as steep, and above it a bit more than half as steep.
            Kind::Mansard | Kind::Gambrel => slope(1.0) * deep(),
            Kind::QuadrupleSaltbox => slope(USUAL) * 0.5 * deep(),
            _ => slope(USUAL) * deep(),
        }
    }

    /// Something with this roof on it: from where it begins to where the roof does, and to where
    /// that ends. If the roof cannot be made on this outline, it has a flat one that is as high.
    pub fn solid(&self, outline: &Outline, [bottom, eaves, top]: [i16; 3]) -> (Solid, Kind) {
        // What has a face above every wall is tried again with less freedom to round it.
        let [faces, hipped] = [self.kind, Kind::Hipped].map(|kind| ROUNDED.map(|rounded| (kind, Some(rounded))));
        let [itself, pointed] = [self.kind, Kind::Pyramidal].map(|kind| [(kind, None)]);
        let ways = match self.kind {
            _ if top <= eaves => vec![],
            Kind::Flat => vec![],
            Kind::Gabled | Kind::Gambrel if self.has_one_ridge(outline) => itself.to_vec(),
            Kind::Gabled | Kind::Gambrel if outline.walks.len() > 1 => faces.to_vec(),
            Kind::Gabled | Kind::Gambrel => [&faces[..], &itself].concat(),
            // Where no place sees all of the outline there is no top, but there are ridges.
            Kind::Pyramidal => [&itself[..], &hipped].concat(),
            _ if self.slopes(self.kind).is_some() => [&faces[..], &pointed].concat(),
            _ => itself.to_vec(),
        };
        for (kind, rounded) in ways {
            if let Some((outline, roof)) = self.on(outline, f64::from(top - eaves), kind, rounded) {
                let solid = Solid::of(&outline, [bottom, eaves], roof);
                if solid.is_sound(kind != Kind::Onion) {
                    return (solid, kind);
                }
            }
        }
        (Solid::of(outline, [bottom, top], Roof::default()), Kind::Flat)
    }

    /// How a roof goes up that has a face above every wall.
    fn slopes(&self, kind: Kind) -> Option<Slopes> {
        let (gables, bend) = match kind {
            Kind::Gabled => ([1.0; 2], None),
            Kind::Gambrel => ([1.0; 2], Some(BEND)),
            Kind::Hipped => ([0.0; 2], None),
            Kind::HalfHipped => ([0.5; 2], None),
            Kind::SideHipped => ([0.0, 1.0], None),
            Kind::SideHalfHipped => ([0.5, 1.0], None),
            Kind::Mansard => ([0.0; 2], Some(BEND)),
            Kind::QuadrupleSaltbox => ([0.0; 2], Some([0.5, 1.0])),
            _ => return None,
        };
        Some(Slopes { gables, front: self.direction.map(|[angle, _]| towards(angle)), bend })
    }

    /// A roof on an outline, `rise` steps high, and the outline with the corners that it needs.
    /// With a face above every wall if it is said how that is rounded. `None` if there is no such
    /// roof on it.
    fn on(&self, outline: &Outline, rise: f64, kind: Kind, rounded: Option<[f64; 2]>) -> Option<(Outline, Roof)> {
        if let Some(rounded) = rounded {
            return hipped::sloped(outline, self.slopes(kind)?, rise, rounded);
        }
        let folded_at = |points: &[Vec2]| folded(outline, self.across(outline), points, rise, false);
        let [at, up] = BEND;
        match kind {
            Kind::Skillion => folded_at(&[[0.0, 1.0], [1.0, 0.0]]),
            Kind::Gabled => folded_at(&[[0.0, 0.0], [0.5, 1.0], [1.0, 0.0]]),
            Kind::Gambrel => folded_at(&[[0.0, 0.0], [0.5 * at, up], [0.5, 1.0], [1.0 - 0.5 * at, up], [1.0, 0.0]]),
            Kind::Saltbox => folded_at(&[[0.0, 0.2], [0.3, 1.0], [1.0, 0.0]]),
            Kind::DoubleSaltbox => folded_at(&[[0.0, 0.0], [0.25, 1.0], [0.75, 1.0], [1.0, 0.0]]),
            Kind::Round => {
                let to = self.across(outline);
                let wide = wide(outline, to);
                // The first piece is the narrowest one.
                let most = PI / (1.0 - 2.0 * NARROW / wide.max(2.0 * NARROW)).acos();
                let n = parts(PI, rise.max(0.5 * wide)).min(most as usize);
                let arc = (0..=n).map(|i| (PI * i as f64 / n as f64).sin_cos());
                folded(outline, to, &arc.map(|(sin, cos)| [0.5 - 0.5 * cos, sin]).collect::<Vec<_>>(), rise, true)
            }
            Kind::Pyramidal => pointed(outline, &[1.0, 0.0].map(|near| Point { near, high: 1.0 - near, to: [-1.0, 1.0] }), rise),
            Kind::Dome => {
                let n = parts(FRAC_PI_2, rise.max(0.5 * wide(outline, rectangle(outline)[1])));
                let arc = (0..=n).map(|i| (FRAC_PI_2 * i as f64 / n as f64).sin_cos());
                let mut arc: Vec<Point> = arc.map(|(sin, cos)| Point { near: cos, high: sin, to: [-sin, cos] }).collect();
                arc[n] = Point { near: 0.0, high: 1.0, to: [-1.0, 0.0] };
                pointed(outline, &arc, rise)
            }
            Kind::Onion => {
                let at = |i: usize| [ONION[i], i as f64 / 9.0];
                let points = (0..10).map(|i| {
                    let ([a, low], [b, high]) = (at(i.max(1) - 1), at(i.min(8) + 1));
                    Point { near: at(i)[0], high: at(i)[1], to: [b - a, high - low] }
                });
                pointed(outline, &points.collect::<Vec<_>>(), rise)
            }
            _ => None,
        }
    }
}

/// How far an onion is from its middle, from the bottom to the top. (`OnionRoofBuilder.ts`)
const ONION: [f64; 10] = [1.0, 1.147, 1.176, 1.147, 1.0, 0.765, 0.412, 0.159, 0.035, 0.0];

/// Into how many straight pieces an arc is cut: so many that none is more than 4 steps away from
/// it. But none goes on for more than 30 degrees or less than 10: light falls on them as on the
/// arc.
fn parts(angle: f64, radius: f64) -> usize {
    // (The middle of a piece is `radius * (1 - cos(half of its angle))` away.)
    let widest = 2.0 * (1.0 - 4.0 / radius.max(4.0)).acos();
    (angle / widest.clamp(PI / 18.0, PI / 6.0) - 1e-9).ceil() as usize
}

/// What is so near to a fold is on it. (The ends of a fold are rounded by up to 0.7 steps. So it
/// does not cross what is not on it.)
const NEAR: f64 = 1.5;
/// Between two folds there is so much room that nothing can be on both of them.
const NARROW: f64 = 2.0 * NEAR + 1.0;

/// A roof whose height depends on how far a place is in one direction. `points`: how far that is,
/// from 0 to 1, and how high the roof is there.
fn folded(outline: &Outline, to: Vec2, points: &[Vec2], rise: f64, curved: bool) -> Option<(Outline, Roof)> {
    let [from, end] = reach(outline, to);
    let wide = end - from;
    let folds: Vec<f64> = points[1..points.len() - 1].iter().map(|point| from + point[0] * wide).collect();
    if [&[from][..], &folds, &[end]].concat().windows(2).any(|two| two[1] - two[0] < NARROW - 1e-6) {
        return None;
    }
    let far = |p: Corner| dot(real(p), to);
    let on = |p: Corner| folds.iter().position(|fold| (far(p) - fold).abs() < NEAR);

    // The outline with a corner wherever a fold ends, and what is on each fold.
    let along = |p: Corner| dot(real(p), [-to[1], to[0]]);
    let mut ends: Vec<Vec<(f64, Corner)>> = vec![vec![]; folds.len()];
    let mut walks = Vec::new();
    for walk in &outline.walks {
        let mut with = Vec::new();
        for [a, b] in edges(walk) {
            with.push(a);
            if let Some(fold) = on(a) {
                ends[fold].push((along(a), a));
            }
            let is_between = |fold: &usize| (far(a) < folds[*fold]) != (far(b) < folds[*fold]) && ![on(a), on(b)].contains(&Some(*fold));
            let mut crossed: Vec<usize> = (0..folds.len()).filter(is_between).collect();
            if far(a) > far(b) {
                crossed.reverse();
            }
            for fold in crossed {
                let part = (folds[fold] - far(a)) / (far(b) - far(a));
                let p = [0, 1].map(|i| (f64::from(a[i]) + part * f64::from(b[i] - a[i])).round() as i32);
                ends[fold].push((along(p), p));
                with.push(p);
            }
        }
        walks.push(with);
    }
    let outline = Outline { walks };
    // (Nobody waits for faces between the folds of more corners either.)
    if size(&outline) > CORNERS {
        return None;
    }

    // A fold goes from one of them to the next where that is inside.
    let walks = &outline.walks;
    let mut all: Vec<[Corner; 2]> = walks.iter().flat_map(|walk| edges(walk)).collect();
    let walls: HashSet<[Corner; 2]> = all.iter().copied().collect();
    for mut ends in ends {
        ends.sort_by(|a, b| a.0.total_cmp(&b.0));
        ends.dedup_by_key(|end| end.1);
        for two in ends.windows(2) {
            let [a, b] = [two[0].1, two[1].1];
            let middle = [0, 1].map(|i| i64::from(a[i]) + i64::from(b[i]));
            let is_wall = walls.contains(&[a, b]) || walls.contains(&[b, a]);
            if !is_wall && walks.iter().filter(|walk| holds(walk, middle)).count() % 2 == 1 {
                all.extend([[a, b], [b, a]]);
            }
        }
    }
    let faces = grouped(traced(all).ok()?);

    // How far across a corner is, and how high the roof is there.
    let part = |p: Corner| on(p).map_or((far(p) - from) / wide, |fold| points[fold + 1][0]);
    let high = |at: f64| {
        let i = points[1..points.len() - 1].iter().take_while(|point| point[0] <= at).count();
        let ([a, low], [b, high]) = (points[i], points[i + 1]);
        (rise * (low + (high - low) * (at - a) / (b - a))).round() as i16
    };
    let corners: Vec<Corner> = walks.iter().flatten().copied().collect();
    let mut roof = Roof { rises: corners.iter().map(|p| high(part(*p))).collect(), ..Roof::default() };
    if curved {
        for (p, rise_here) in corners.iter().zip(&roof.rises) {
            // It is half an ellipse, and this is its normal at the angle at which it is so far
            // across.
            let (sin, cos) = (1.0 - 2.0 * part(*p)).acos().sin_cos();
            let level = -rise * cos;
            roof.nodes.push([p[0] as i16, p[1] as i16, *rise_here]);
            roof.normals.push(looks([level * to[0], level * to[1], 0.5 * wide * sin]));
        }
    }
    if !folds.is_empty() {
        // (Otherwise the whole outline is one face, and nothing needs to be said about it.)
        let first = if curved { corners.len() } else { 0 };
        let mut numbers: HashMap<Corner, u16> = HashMap::new();
        for (i, p) in corners.iter().enumerate() {
            numbers.entry(*p).or_insert((first + i) as u16);
        }
        for walks in faces.into_iter().map(|face| face.walks) {
            for walk in walks {
                roof.ways.extend(walk.iter().map(|p| numbers[p]));
                roof.ends.push(roof.ways.len() as u16);
            }
            roof.faces.push(roof.ends.len() as u16);
        }
    }
    Some((outline, roof))
}

/// A direction in `f64` as a vertex has it.
fn looks(to: [f64; 3]) -> [i8; 2] {
    let length = to.iter().map(|x| x * x).sum::<f64>().sqrt();
    normal(to.map(|x| (x / length * 1e6).round() as i64))
}

/// A place that sees all of an outline, and is not close to any wall: the middle of its area if
/// that one does, or else the middle of all places that do.
fn centre(outline: &Outline) -> Option<Corner> {
    /// So many steps it is away from the line that each wall is on.
    const AWAY: f64 = 2.0;
    let [walk] = &outline.walks[..] else { return None };
    let far = |[a, b]: [Corner; 2], [x, y]: Vec2| {
        let ([ax, ay], [bx, by]) = (real(a), real(b));
        ((bx - ax) * (y - ay) - (x - ax) * (by - ay)) / (bx - ax).hypot(by - ay) - AWAY
    };
    let middle = |ring: &[Vec2]| -> Corner {
        let edges = || (0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()]].map(|p| [p[0] - ring[0][0], p[1] - ring[0][1]]));
        let turn = |[a, b]: [Vec2; 2]| a[0] * b[1] - b[0] * a[1];
        let all = 3.0 * edges().map(turn).sum::<f64>();
        [0, 1].map(|i| (ring[0][i] + edges().map(|edge| turn(edge) * (edge[0][i] + edge[1][i])).sum::<f64>() / all).round() as i32)
    };
    let sees = |p: &Corner| edges(walk).all(|edge| far(edge, real(*p)) > 0.0);
    let own = middle(&walk.iter().map(|p| real(*p)).collect::<Vec<_>>());
    if sees(&own) {
        return Some(own);
    }
    // A square around everything, cut off along each wall.
    let most = 1.0 + f64::from(walk.iter().flatten().map(|at| at.abs()).max()?);
    let mut all = vec![[-most, -most], [most, -most], [most, most], [-most, most]];
    for edge in edges(walk) {
        let mut left = Vec::new();
        for (i, a) in all.iter().enumerate() {
            let b = all[(i + 1) % all.len()];
            let (from, to) = (far(edge, *a), far(edge, b));
            if from >= 0.0 {
                left.push(*a);
            }
            if (from >= 0.0) != (to >= 0.0) {
                left.push([0, 1].map(|i| a[i] + (b[i] - a[i]) * from / (from - to)));
            }
        }
        all = left;
    }
    Some(all).filter(|all| all.len() > 2).map(|all| middle(&all)).filter(sees)
}

/// A place on the way from an outline to the top of a roof.
struct Point {
    /// How much of the way from the middle to the outline is left there.
    near: f64,
    high: f64,
    /// How both go on.
    to: Vec2,
}

/// A roof that goes up from the outline to a place that sees all of it.
fn pointed(outline: &Outline, points: &[Point], rise: f64) -> Option<(Outline, Roof)> {
    let (middle, walk) = (centre(outline)?, &outline.walks[0]);
    let n = walk.len();
    // (An onion is wider than its walls. One of 1.7 km can reach beyond what 16 bits hold.)
    let widest = points.iter().map(|point| point.near).fold(1.0, f64::max);
    let far = |k: usize| walk.iter().map(move |p| f64::from(middle[k]) + widest * f64::from(p[k] - middle[k]));
    if far(0).chain(far(1)).any(|at| at.abs() > f64::from(i16::MAX)) {
        return None;
    }
    let to = |i: usize| [0, 1].map(|k| f64::from(walk[(i + 1) % n][k] - walk[i % n][k]));
    // Where the outline turns by less than 40 degrees, the roof is round.
    let is_round = |i: usize| {
        let (a, b) = (to(i + n - 1), to(i));
        dot(a, b) > 40f64.to_radians().cos() * (dot(a, a) * dot(b, b)).sqrt()
    };
    let place = |i: usize, point: &Point| {
        let p = walk[i % n];
        let [x, y] = [0, 1].map(|k| (f64::from(middle[k]) + point.near * f64::from(p[k] - middle[k])).round() as i16);
        [x, y, (rise * point.high).round() as i16]
    };
    if points.len() == 2 && !(0..n).any(is_round) {
        // Flat faces, each from a wall to the top.
        let (n, top) = (n as u16, place(0, &points[1]));
        let ways = (0..n).flat_map(|i| [i, (i + 1) % n, n]).collect();
        let ends = (1..=n).map(|i| 3 * i).collect();
        return Some((outline.clone(), Roof { nodes: vec![top], ways, ends, faces: (1..=n).collect(), ..Roof::default() }));
    }

    // Which way it looks above a wall.
    let side = |i: usize, point: &Point| {
        let ([x, y], p) = (to(i), real(walk[i % n]));
        let out = [y, -x].map(|at| at / x.hypot(y));
        let far = dot(out, p) - dot(out, real(middle));
        let (level, up) = (rise * point.to[1], -far * point.to[0]);
        [level * out[0], level * out[1], up].map(|at| at / level.hypot(up))
    };
    let mut roof = Roof::default();
    let mut numbers: HashMap<([i16; 3], [i8; 2]), u16> = HashMap::new();
    for i in 0..n {
        // The node at a corner, as the face above wall `i` has it. Where it is round both sides
        // have their say.
        let mut node = |at: usize, point: &Point| {
            let own = side(i, point);
            let other = if is_round(at) && point.near > 0.0 { side(if at == i { i + n - 1 } else { at }, point) } else { own };
            let node = (place(at, point), looks([0, 1, 2].map(|axis| own[axis] + other[axis])));
            let number = *numbers.entry(node).or_insert_with(|| {
                roof.nodes.push(node.0);
                roof.normals.push(node.1);
                (n + roof.nodes.len() - 1) as u16
            });
            (node.0, number)
        };
        for two in points.windows(2) {
            let mut way = [(i, &two[0]), (i + 1, &two[0]), (i + 1, &two[1]), (i, &two[1])].map(|(at, point)| node(at, point)).to_vec();
            way.dedup_by_key(|(at, _)| *at);
            while way.len() > 1 && way[0].0 == way[way.len() - 1].0 {
                way.pop();
            }
            if way.len() > 2 {
                roof.ways.extend(way.iter().map(|(_, node)| node));
                roof.ends.push(roof.ways.len() as u16);
                roof.faces.push(roof.ends.len() as u16);
            }
        }
    }
    Some((outline.clone(), roof))
}

impl Solid {
    /// An outline from one height to another, with a roof on it.
    pub fn of(outline: &Outline, [bottom, top]: [i16; 2], roof: Roof) -> Self {
        let mut end = 0;
        let ends = outline.walks.iter().map(|walk| {
            end += walk.len() as u16;
            end
        });
        // (They were rounded to 16 bits, and nothing has moved away from between them since.)
        let corners = outline.walks.iter().flatten().map(|p| p.map(|at| at as i16)).collect();
        Self { ends: ends.collect(), corners, bottom, top, guessed: false, roof }
    }

    /// Whether the mesh that a device makes of it is closed and has something in it. `up`: whether
    /// every place of the outline has to be below just one place of the roof. (If there are so many
    /// corners that their numbers were cut off to 16 bits, there is no such mesh.)
    fn is_sound(&self, up: bool) -> bool {
        let view = self.view();
        let [vertices, indices] = view.most();
        let (mut vertices, mut indices) = (vec![Vertex::default(); vertices], vec![0; indices]);
        let mut links = vec![Link::default(); view.room()];
        let mut mesh = Mesh::new(&mut vertices, &mut indices);
        if mesh.add(&view, 0, true, &mut links).is_err() {
            return false;
        }
        // Every edge goes both ways, and all that looks up is as large as the outline together.
        let mut ways: Vec<([[i16; 3]; 2], i32)> = Vec::new();
        let (mut above, mut volume) = (0, 0);
        for three in mesh.indices().chunks_exact(3).chain(mesh.curved().chunks_exact(3)) {
            let [a, b, c] = [0, 1, 2].map(|i| mesh.vertices()[usize::from(three[i])].at);
            for [a, b] in [[a, b], [b, c], [c, a]] {
                ways.push(if a < b { ([a, b], 1) } else { ([b, a], -1) });
            }
            let flat = |p: [i16; 3]| [p[0], p[1]].map(i32::from);
            let seen = side(flat(a), flat(b), flat(c));
            above += seen.max(0);
            volume += seen * (i64::from(a[2]) + i64::from(b[2]) + i64::from(c[2]));
        }
        ways.sort_unstable();
        let is_closed = ways.chunk_by(|a, b| a.0 == b.0).all(|same| same.iter().map(|way| way.1).sum::<i32>() == 0);
        let mut begin = 0;
        let walks = self.ends.iter().map(|end| {
            let walk: Vec<Corner> = self.corners[begin..usize::from(*end)].iter().map(|p| p.map(i32::from)).collect();
            begin = usize::from(*end);
            area(&walk)
        });
        is_closed && volume > 0 && (!up || above == walks.sum::<i64>())
    }
}
