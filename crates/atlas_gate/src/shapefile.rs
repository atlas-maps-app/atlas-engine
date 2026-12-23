//! Areas out of an ESRI shapefile (the `.shp`), whose coordinates are longitude
//! and latitude in degrees.

use crate::reader::Reader;
use crate::{Refused, Why};
use atlas_geo::{Areas, Place};

/// The one kind of shape that is an area.
const POLYGON: u32 = 5;

// How many bytes the smallest ones take up.
const CORNER: usize = 16;
const RING: usize = 4 + 4 * CORNER;
const AREA: usize = 8 + 44 + RING;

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
    read(file, false).map(|(areas, _)| areas)
}

/// As [`shapefile_areas`], but rings of which rounding leaves nothing are left out, and areas
/// that have no others. Says how many rings that were. (They are narrower than the diagonal of a
/// step, 16 mm. Natural Earth's glaciers have one.)
pub fn shapefile_areas_without_narrow(file: &[u8]) -> Result<(Areas, usize), Refused> {
    read(file, true)
}

fn read(file: &[u8], without_narrow: bool) -> Result<(Areas, usize), Refused> {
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
    if r.u32()? != POLYGON {
        return refuse(32, Why::Unsupported("shapes that are not areas"));
    }
    // The box around everything. It says nothing that the corners do not say.
    r.bytes(64)?;

    let mut places: Vec<Place> = Vec::with_capacity(file.len() / CORNER);
    let mut ring_ends: Vec<u32> = Vec::with_capacity(file.len() / RING);
    let mut area_ends: Vec<u32> = Vec::with_capacity(file.len() / AREA);
    let (mut shapes, mut left_out) = (0, 0);
    while r.at < file.len() {
        let start = r.at;
        shapes += 1;
        if r.u32_big()? != shapes {
            return refuse(start, Why::Malformed("shapes that are not in order"));
        }
        let size = 2 * u64::from(r.u32_big()?);
        if size > (file.len() - r.at) as u64 {
            return refuse(start + 4, Why::Malformed("a shape that is larger than the file"));
        }
        if r.u32()? != POLYGON {
            return refuse(start + 8, Why::Unsupported("a shape that is not an area"));
        }
        // The box around it.
        r.bytes(32)?;
        let (rings, corners) = (r.u32()?, r.u32()?);
        if size != 44 + 4 * u64::from(rings) + 16 * u64::from(corners) {
            return refuse(start + 4, Why::Malformed("a size that contradicts itself"));
        }
        if rings == 0 {
            return refuse(start + 44, Why::Unsupported("an area without an outline"));
        }
        let begins = r.bytes(4 * rings as usize)?;
        let mut begins = begins.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap_or_default()));
        let mut begin = begins.next().unwrap_or(0);
        if begin != 0 {
            return refuse(start + 52, Why::Malformed("corners that belong to no ring"));
        }
        for end in begins.chain([corners]) {
            // The last corner is the first one again.
            if end > corners || end < begin.saturating_add(4) {
                return refuse(r.at, Why::Malformed("a ring of fewer than four corners"));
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
                ring_ends.push(places.len() as u32);
            }
            begin = end;
        }
        if ring_ends.len() as u32 > area_ends.last().copied().unwrap_or(0) {
            area_ends.push(ring_ends.len() as u32);
        }
    }
    let areas = Areas::new(places, ring_ends, area_ends);
    areas.map(|areas| (areas, left_out)).ok_or(Refused { at: file.len(), why: Why::Malformed("areas that are none") })
}
