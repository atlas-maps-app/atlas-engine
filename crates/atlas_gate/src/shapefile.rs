//! Points, lines and areas out of an ESRI shapefile (the `.shp`), whose coordinates are longitude
//! and latitude in degrees.

use crate::reader::Reader;
use crate::{Refused, Why};
use alloc::vec::Vec;
use atlas_geo::{Areas, Lines, Place};

/// The kinds of shape that are read, by their numbers in the format.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Points = 1,
    Lines = 3,
    Areas = 5,
}

impl Kind {
    /// How many corners a part of a shape has at least, as the file has them: a ring begins and ends
    /// with the same one.
    const fn fewest(self) -> usize {
        match self {
            Self::Points => 1,
            Self::Lines => 2,
            Self::Areas => 4,
        }
    }

    /// What a file with other shapes in it is, and what another shape in a file is.
    const fn others(self) -> [&'static str; 2] {
        match self {
            Self::Points => ["shapes that are not points", "a shape that is not a point"],
            Self::Lines => ["shapes that are not lines", "a shape that is not a line"],
            Self::Areas => ["shapes that are not areas", "a shape that is not an area"],
        }
    }
}

/// How many bytes a corner takes up.
const CORNER: usize = 16;

/// What is in a file: the corners of all parts, where in them each part ends, and where in the parts
/// each shape ends.
struct Shapes {
    places: Vec<Place>,
    part_ends: Vec<u32>,
    shape_ends: Vec<u32>,
    /// Rings that are not in it.
    left_out: usize,
}

/// Reads the areas of a shapefile, in the order of the file.
///
/// Corners are rounded to the steps of [`Place`], which moves them by 8 mm at
/// most. One that is the same as the one before it is left out; the outline
/// stays what it is.
///
/// Every ring ends where it began and has three corners or more. Whether it
/// crosses itself or another one, or runs back on its own way and encloses
/// nothing, is not looked at.
///
/// Memory is reserved three times, no more than 0.6 times the size of `file`.
pub fn shapefile_areas(file: &[u8]) -> Result<Areas, Refused> {
    areas(file, false).map(|(areas, _)| areas)
}

/// As [`shapefile_areas`], but rings of which rounding leaves nothing are left out, and areas
/// that have no others. Says how many rings that were. (They are narrower than the diagonal of a
/// step, 16 mm. Natural Earth's glaciers have one.)
pub fn shapefile_areas_without_narrow(file: &[u8]) -> Result<(Areas, usize), Refused> {
    areas(file, true)
}

fn areas(file: &[u8], without_narrow: bool) -> Result<(Areas, usize), Refused> {
    let Shapes { places, part_ends, shape_ends, left_out } = read(file, Kind::Areas, without_narrow)?;
    let areas = Areas::new(places, part_ends, shape_ends);
    areas.map(|areas| (areas, left_out)).ok_or(Refused { at: file.len(), why: Why::Malformed("areas that are none") })
}

/// Reads the lines of a shapefile, in the order of the file.
///
/// Corners are rounded and left out as those of areas are. What is left of every part of a line has
/// two of them or more. Whether it crosses itself or another one is not looked at.
///
/// Memory is reserved three times, no more than 0.7 times the size of `file`.
pub fn shapefile_lines(file: &[u8]) -> Result<Lines, Refused> {
    let Shapes { places, part_ends, shape_ends, .. } = read(file, Kind::Lines, false)?;
    Lines::new(places, part_ends, shape_ends).ok_or(Refused { at: file.len(), why: Why::Malformed("lines that are none") })
}

/// Reads the points of a shapefile, in the order of the file, rounded as the corners of areas are.
///
/// Memory is reserved once, less than 0.3 times the size of `file`.
pub fn shapefile_points(file: &[u8]) -> Result<Vec<Place>, Refused> {
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    let mut r = begin(file, Kind::Points)?;
    // Each has its number, its size, its kind, and a corner.
    let mut places = Vec::with_capacity((file.len() - r.at) / (12 + CORNER));
    while r.at < file.len() {
        let start = r.at;
        if shape(&mut r, Kind::Points, places.len() as u32 + 1)? != 4 + CORNER as u64 {
            return refuse(start + 4, Why::Malformed("a size that contradicts itself"));
        }
        let (lon, lat) = (r.f64()?, r.f64()?);
        let Some(place) = Place::from_degrees(lat, lon) else {
            return refuse(start + 12, Why::Malformed("a point that is not on the globe"));
        };
        places.push(place);
    }
    Ok(places)
}

/// Reads what is said about the file as a whole. What comes next is its first shape.
fn begin(file: &[u8], kind: Kind) -> Result<Reader<'_>, Refused> {
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    let mut r = Reader { input: file, at: 0, short: Why::Truncated };
    if r.u32_big()? != 9994 || r.bytes(20)? != [0; 20] {
        return refuse(0, Why::Malformed("something else than a shapefile"));
    }
    // Sizes count pairs of bytes.
    let size = 2 * u64::from(r.u32_big()?);
    if size > file.len() as u64 {
        return refuse(file.len(), Why::Truncated);
    }
    if size < file.len() as u64 {
        return refuse(size as usize, Why::Malformed("more after the end"));
    }
    if r.u32()? != 1000 {
        return refuse(28, Why::Unsupported("another version than 1000"));
    }
    if r.u32()? != kind as u32 {
        return refuse(32, Why::Unsupported(kind.others()[0]));
    }
    // The box around everything. It says nothing that the corners do not say.
    r.bytes(64)?;
    Ok(r)
}

/// Reads what every shape begins with, whatever its kind is. Returns how many bytes it has after its
/// number and its size: the four of its kind, and what comes next.
fn shape(r: &mut Reader, kind: Kind, number: u32) -> Result<u64, Refused> {
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    let start = r.at;
    if r.u32_big()? != number {
        return refuse(start, Why::Malformed("shapes that are not in order"));
    }
    let size = 2 * u64::from(r.u32_big()?);
    if size > (r.input.len() - r.at) as u64 {
        return refuse(start + 4, Why::Malformed("a shape that is larger than the file"));
    }
    if r.u32()? != kind as u32 {
        return refuse(start + 8, Why::Unsupported(kind.others()[1]));
    }
    Ok(size)
}

fn read(file: &[u8], kind: Kind, without_narrow: bool) -> Result<Shapes, Refused> {
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    let of = |areas: &'static str, lines: &'static str| if kind == Kind::Areas { areas } else { lines };
    let mut r = begin(file, kind)?;
    // How many bytes the smallest ones take up.
    let part = 4 + kind.fewest() * CORNER;
    let whole = 8 + 44 + part;
    let mut places: Vec<Place> = Vec::with_capacity(file.len() / CORNER);
    let mut part_ends: Vec<u32> = Vec::with_capacity(file.len() / part);
    let mut shape_ends: Vec<u32> = Vec::with_capacity(file.len() / whole);
    let (mut shapes, mut left_out) = (0, 0);
    while r.at < file.len() {
        let start = r.at;
        shapes += 1;
        let size = shape(&mut r, kind, shapes)?;
        // The box around it.
        r.bytes(32)?;
        let (parts, corners) = (r.u32()?, r.u32()?);
        if size != 44 + 4 * u64::from(parts) + 16 * u64::from(corners) {
            return refuse(start + 4, Why::Malformed("a size that contradicts itself"));
        }
        if parts == 0 {
            return refuse(start + 44, Why::Unsupported(of("an area without an outline", "a line without a course")));
        }
        let begins = r.bytes(4 * parts as usize)?;
        let mut begins = begins.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap_or_default()));
        let mut begin = begins.next().unwrap_or(0);
        if begin != 0 {
            return refuse(start + 52, Why::Malformed(of("corners that belong to no ring", "corners that belong to no line")));
        }
        for end in begins.chain([corners]) {
            // The last corner of a ring is the first one again.
            if end > corners || end < begin.saturating_add(kind.fewest() as u32) {
                return refuse(r.at, Why::Malformed(of("a ring of fewer than four corners", "a line of fewer than two corners")));
            }
            let (start, from) = (r.at, places.len());
            let mut last = None;
            for _ in begin..end {
                let at = r.at;
                let (lon, lat) = (r.f64()?, r.f64()?);
                let Some(place) = Place::from_degrees(lat, lon) else {
                    return refuse(at, Why::Malformed("a corner that is not on the globe"));
                };
                if last != Some(place) {
                    places.push(place);
                }
                last = Some(place);
            }
            begin = end;
            if kind == Kind::Lines {
                if places.len() < from + 2 {
                    return refuse(r.at - CORNER, Why::Unsupported("a line that vanishes in steps of 1e-7 degrees"));
                }
                part_ends.push(places.len() as u32);
                continue;
            }
            if last != Some(places[from]) {
                return refuse(r.at - CORNER, Why::Malformed("a ring that is not closed"));
            }
            places.pop();
            if places.len() < from + 3 {
                // There and back in the file, or only after rounding?
                let corners = || file[start..r.at].chunks_exact(CORNER);
                let steps = corners().zip(corners().skip(1)).filter(|(one, next)| one != next).count();
                let nothing = Why::Malformed("a ring that encloses nothing");
                let narrow = Why::Unsupported("a ring that vanishes in steps of 1e-7 degrees");
                if steps < 3 || !without_narrow {
                    return refuse(r.at - CORNER, if steps < 3 { nothing } else { narrow });
                }
                // As if it had not been there.
                places.truncate(from);
                left_out += 1;
            } else {
                part_ends.push(places.len() as u32);
            }
        }
        if part_ends.len() as u32 > shape_ends.last().copied().unwrap_or(0) {
            shape_ends.push(part_ends.len() as u32);
        }
    }
    Ok(Shapes { places, part_ends, shape_ends, left_out })
}
