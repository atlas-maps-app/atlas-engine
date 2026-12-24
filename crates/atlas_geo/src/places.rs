//! Positions as map data has them: whole steps of latitude and longitude, on the
//! ellipsoid's surface.

use crate::Geodetic;
use alloc::vec::Vec;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use core::ops::Range;

/// A position on the surface, in steps of 1e-7 degrees, which is how
/// OpenStreetMap stores them. Steps are 11 mm apart at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Place {
    lat: i32,
    lon: i32,
}

impl Place {
    /// Steps in a degree.
    pub const DEGREE: i32 = 10_000_000;

    /// From steps. `None` if there is no such latitude or longitude: they end at
    /// 90 and 180 degrees.
    pub const fn new(lat: i32, lon: i32) -> Option<Self> {
        if lat.unsigned_abs() <= 90 * Self::DEGREE as u32 && lon.unsigned_abs() <= 180 * Self::DEGREE as u32 {
            Some(Self { lat, lon })
        } else {
            None
        }
    }

    /// The step nearest to a position in degrees. `None` if that is no latitude
    /// or longitude, or no number.
    pub fn from_degrees(lat: f64, lon: f64) -> Option<Self> {
        let steps = |degrees: f64| (degrees * f64::from(Self::DEGREE)).round();
        let (lat, lon) = (steps(lat), steps(lon));
        // What is not finite or too large for an `i32` is no latitude either.
        let fits = |steps: f64| steps.abs() <= f64::from(i32::MAX);
        if fits(lat) && fits(lon) { Self::new(lat as i32, lon as i32) } else { None }
    }

    /// In steps.
    pub const fn lat(self) -> i32 {
        self.lat
    }

    /// In steps.
    pub const fn lon(self) -> i32 {
        self.lon
    }

    /// The same position in radians, `height` metres above the ellipsoid.
    pub fn geodetic(self, height: f64) -> Geodetic {
        let degrees = |steps: i32| f64::from(steps) / f64::from(Self::DEGREE);
        Geodetic::from_degrees(degrees(self.lat), degrees(self.lon), height)
    }
}

/// Areas on the surface: land, lakes, countries. Each is outlined by one ring of
/// places or several: islands, and holes within them. Whatever is inside an odd
/// number of an area's rings belongs to it.
///
/// A ring has at least three places. It goes on from the last one to the first,
/// which is not repeated, and no place is followed by the same place. Between
/// two places it is straight in latitude and longitude.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Areas {
    places: Vec<Place>,
    ring_ends: Vec<u32>,
    area_ends: Vec<u32>,
}

impl Areas {
    /// From the places of all rings, one after the other, where in them each ring
    /// ends, and where in the rings each area ends. `None` if that is not as
    /// promised above.
    pub fn new(places: Vec<Place>, ring_ends: Vec<u32>, area_ends: Vec<u32>) -> Option<Self> {
        let ring = |r: Range<usize>| {
            let ring = &places[r];
            ring.len() >= 3 && ring.first() != ring.last() && ring.windows(2).all(|two| two[0] != two[1])
        };
        let sound = parts(&ring_ends, places.len())?.all(ring) && parts(&area_ends, ring_ends.len())?.all(|area| !area.is_empty());
        sound.then_some(Self { places, ring_ends, area_ends })
    }

    /// How many areas there are.
    pub fn len(&self) -> usize {
        self.area_ends.len()
    }

    pub fn is_empty(&self) -> bool {
        self.area_ends.is_empty()
    }

    /// The places of all rings.
    pub fn places(&self) -> &[Place] {
        &self.places
    }

    /// The rings of all areas.
    pub fn rings(&self) -> impl ExactSizeIterator<Item = &[Place]> {
        (0..self.ring_ends.len()).map(|i| &self.places[part(&self.ring_ends, i)])
    }

    /// The rings of area `i`. Panics if there is no such area.
    pub fn rings_of(&self, i: usize) -> impl ExactSizeIterator<Item = &[Place]> {
        part(&self.area_ends, i).map(|i| &self.places[part(&self.ring_ends, i)])
    }
}

/// Lines on the surface: rivers, borders, roads. Each has one course or several: a river on both
/// sides of a lake is one line all the same.
///
/// A course has at least two places, and no place is followed by the same place. It may end
/// where it began. Between two places it is straight in latitude and longitude.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lines {
    places: Vec<Place>,
    course_ends: Vec<u32>,
    line_ends: Vec<u32>,
}

impl Lines {
    /// From the places of all courses, one after the other, where in them each course ends, and
    /// where in the courses each line ends. `None` if that is not as promised above.
    pub fn new(places: Vec<Place>, course_ends: Vec<u32>, line_ends: Vec<u32>) -> Option<Self> {
        let course = |r: Range<usize>| r.len() >= 2 && places[r].windows(2).all(|two| two[0] != two[1]);
        let sound = parts(&course_ends, places.len())?.all(course) && parts(&line_ends, course_ends.len())?.all(|line| !line.is_empty());
        sound.then_some(Self { places, course_ends, line_ends })
    }

    /// How many lines there are.
    pub fn len(&self) -> usize {
        self.line_ends.len()
    }

    pub fn is_empty(&self) -> bool {
        self.line_ends.is_empty()
    }

    /// The places of all courses.
    pub fn places(&self) -> &[Place] {
        &self.places
    }

    /// The courses of all lines.
    pub fn courses(&self) -> impl ExactSizeIterator<Item = &[Place]> {
        (0..self.course_ends.len()).map(|i| &self.places[part(&self.course_ends, i)])
    }

    /// The courses of line `i`. Panics if there is no such line.
    pub fn courses_of(&self, i: usize) -> impl ExactSizeIterator<Item = &[Place]> {
        part(&self.line_ends, i).map(|i| &self.places[part(&self.course_ends, i)])
    }
}

/// The part that ends at `ends[i]` and begins where the one before it ends.
fn part(ends: &[u32], i: usize) -> Range<usize> {
    (if i == 0 { 0 } else { ends[i - 1] as usize })..ends[i] as usize
}

/// All parts, if they follow each other and the last one ends at `end`.
fn parts(ends: &[u32], end: usize) -> Option<impl Iterator<Item = Range<usize>>> {
    let follow = ends.is_sorted() && ends.last().map_or(0, |last| *last as usize) == end;
    follow.then(|| (0..ends.len()).map(|i| part(ends, i)))
}
