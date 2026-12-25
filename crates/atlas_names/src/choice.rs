//! Which names a picture has room for.
//!
//! What is chosen depends on the camera alone, not on the frame before nor on the time, and it changes
//! gradually: when the camera moves by a little, no name appears, vanishes or jumps, it becomes a little
//! clearer or fainter. So a camera that stands still needs no further frame.
//!
//! Every name has a number that says how much there is of it, from 0 to 1. First only its own place says
//! so: whether it is in sight, close enough, and in the picture. Then all that matter more take away from
//! it, one after the other: of two names in each other's way the second one has what the first one leaves.
//! And a name is seen only as far as there is more than half of it. So never are two of them seen on top
//! of each other, and where one gives way to another one the one is gone just when the other one comes.

use crate::{MIDDLE, Names, Spot};
use atlas_frame::{Frame, MAX_NAMES, NAME_WORDS, NameDraw, NamesDraw, OutputMode, View};
use atlas_geo::names::{Kind, PICTURE, type_of_sea};
use atlas_geo::strokes::FARTHEST;
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use atlas_text::UNITS;

// All lengths in the picture are in pixels of an ordinary screen (`View::density`), and all numbers have
// 64 bits until they are in a frame: `words` is the one place where 32 are left of them.

/// How large the type of a country's name is, of a town's that is seen from far away, and of others.
const COUNTRY: f64 = 17.0;
const LARGE: f64 = 15.0;
const TOWN: f64 = 13.0;
/// The last rank of the towns whose names are larger: they are seen on level 4 already.
const LARGE_UNTIL: u8 = 16;
/// The names of oceans and seas lean to the right: so much for each unit up.
const LEAN: f64 = 0.2;
/// How far the halo goes.
const HALO: f64 = 1.5;
/// In so many ranks a name goes from nothing to all there is of it. (Four ranks are twice as close.)
const RISE: f64 = 0.5;
/// How high above the ground at a name's place the viewer has to stand for all of the name to be there, as a
/// part of how high that is above the ground right below: at the horizon it is nothing.
const OVER: f64 = 0.2;
/// So close to each other two names begin to be in each other's way.
const NEAR: f64 = 8.0;
/// Names that are beside the picture count too, but none that is farther away from it than this.
const BESIDE: f64 = 32.0;
/// How high the box around a name is above the line that it stands on, and how deep below it, in units.
const ABOVE: f64 = 800.0;
const BELOW: f64 = 240.0;
/// Of as many names as there can be, there is less and less of the last so many. (Each has all that changes
/// in those before it on its back.)
const LAST: f64 = 8.0;
/// So many names can be in the way of others, seen or not.
const TAKEN: usize = 2 * MAX_NAMES;

/// Colours as an output has them: of countries, of towns and of the halo, which hides a part only of
/// what is behind it.
struct Colors {
    country: [f64; 3],
    sea: [f64; 3],
    town: [f64; 3],
    halo: [f64; 3],
}

const HIDES: f64 = 0.72;
/// `#ffe7b3`, `#a9d3ff`, `#ffffff` and `#0b1118`, by [`OutputMode::encoding`]. White is as bright as the brightest
/// paper: 203 candela per square metre where that can be said.
const COLORS: [Colors; 3] = [
    Colors { country: [1.0, 0.7991, 0.4508], sea: [0.3968, 0.6514, 1.0], town: [1.0; 3], halo: [0.00335, 0.00561, 0.00913] },
    Colors { country: [1.0, 0.9059, 0.702], sea: [0.6627, 0.8275, 1.0], town: [1.0; 3], halo: [0.0431, 0.0667, 0.0941] },
    Colors { country: [0.5709, 0.5587, 0.5076], sea: [0.5109, 0.5342, 0.5764], town: [0.5807; 3], halo: [0.1436, 0.1555, 0.1811] },
];

/// Left, above, right, below.
type Box = [f64; 4];

/// A name that is in the way of those that matter less.
#[derive(Clone, Copy)]
struct Taken {
    at: Box,
    /// How much there is of it: from 0 to 1.
    own: f64,
}

/// What all names of a picture are seen from, in unit space.
struct Seat {
    eye: DVec3,
    /// How high that is above the ellipsoid right below. (Above the ground of a name it is as much less as that is higher.)
    high: f64,
    /// From there something is seen as large as on level 0.
    far: f64,
    /// So many ranks later than one of [`PICTURE`] pixels is this picture full of something.
    later: f64,
}

/// Numbers as a frame has them.
fn words<const N: usize>(numbers: [f64; N]) -> [u32; N] {
    numbers.map(|n| (n as f32).to_bits())
}

/// How far two boxes are apart. Below 0 if they are on top of each other.
fn apart(one: &Box, other: &Box) -> f64 {
    let across = (one[0] - other[2]).max(other[0] - one[2]);
    let down = (one[1] - other[3]).max(other[1] - one[3]);
    across.max(down)
}

impl Names {
    /// Adds the names to a frame that this picture has room for. Whether there are any.
    ///
    /// (The one who calls it is compiled to be small. Made a part of that, this would be, too, and take
    /// longer.)
    #[inline(never)]
    pub fn emit(&self, frame: &mut Frame, view: &View, output: OutputMode) -> bool {
        // (Not `clamp`, which leaves what is no number as it is.)
        let density = f64::from(if view.density >= 1.0 { view.density.min(atlas_frame::MAX_DENSITY) } else { 1.0 });
        let [width, height] = [view.width, view.height].map(|n| f64::from(n) / density);
        let cam = &view.camera;
        let eye = cam.pos.mul_elem(DVec3::new(1.0 / WGS84_A, 1.0 / WGS84_A, 1.0 / WGS84_B));
        // So many pixels wide is what is as large as it is far away, in the middle of the picture.
        let zoom = height / (2.0 * (0.5 * cam.fov_y).tan());
        let later = 4.0 * (width.max(height) / PICTURE).log2();
        let seat = Seat { eye, high: eye.length() - 1.0, far: FARTHEST * zoom / WGS84_A, later };
        // The rank that is seen where the viewer is closest to the ground. (Beside a mountain a name can be as close as anything: half a metre.)
        let closest = if self.highest > 0.0 { (seat.high - self.highest).max(1e-7) } else { seat.high };
        let last = 4.0 * (seat.far / closest).log2();
        if !last.is_finite() || width == 0.0 {
            return false;
        }
        let axes = [cam.right(), -cam.up(), cam.forward()];
        let mut taken = [Taken { at: [0.0; 4], own: 0.0 }; TAKEN];
        let (mut count, mut sum) = (0, 0.0);
        let colors = &COLORS[output.encoding() as usize];
        for spot in &self.spots {
            // (Where there can be half of a name at most, none is seen any more, nor any that matters less.)
            let left = (MAX_NAMES as f64 - sum) / LAST;
            if f64::from(spot.rank) >= last || left <= 0.5 || count == TAKEN {
                break;
            }
            let Some((at, own)) = seen(spot, &seat) else { continue };
            let there = at.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B));
            let [across, down, ahead] = axes.map(|axis| axis.dot(there));
            let place = [across, down].map(|n| n / ahead * zoom);
            // (What is no number comes of a camera whose orientation is no rotation.)
            if ahead <= 0.0 || !(place[0] + place[1]).is_finite() {
                continue;
            }
            let place = [place[0] + 0.5 * width, place[1] + 0.5 * height];
            // Where its first letter begins, and the box around it.
            let of_all = [0.5 * f64::from(spot.wide), MIDDLE];
            let (size, middle, lean, ink) = match spot.kind {
                Kind::Country => (COUNTRY, of_all, 0.0, colors.country),
                Kind::Sea => (type_of_sea(spot.rank), of_all, LEAN, colors.sea),
                Kind::Town => (if spot.rank <= LARGE_UNTIL { LARGE } else { TOWN }, self.dot, 0.0, colors.town),
            };
            let unit = size / f64::from(UNITS);
            let at = [place[0] - (middle[0] + lean * middle[1]) * unit, place[1] + middle[1] * unit];
            let wide = [-lean * BELOW, f64::from(spot.wide) + lean * ABOVE].map(|across| at[0] + across * unit);
            let around = [wide[0], at[1] - ABOVE * unit, wide[1], at[1] + BELOW * unit];
            let beside = apart(&around, &[0.0, 0.0, width, height]);
            let mut own = own * (1.0 - beside / BESIDE).clamp(0.0, 1.0) * left.min(1.0);
            for other in &taken[..count] {
                if own <= 0.0 {
                    break;
                }
                let apart = apart(&around, &other.at);
                if apart < NEAR {
                    own *= 1.0 - other.own * (1.0 - apart / NEAR).min(1.0);
                }
            }
            if own <= 0.0 {
                continue;
            }
            taken[count] = Taken { at: around, own };
            // (One that is seen counts as a whole one, so there are never more than [`MAX_NAMES`].)
            (count, sum) = (count + 1, sum + (2.0 * own).min(1.0));
            let clear = 2.0 * own - 1.0;
            // (An accent on a capital and the halo reach out of the box: they may still be in the picture.)
            if clear > 0.0 && beside < NEAR {
                let push = [size * density, ink[0], ink[1], ink[2], clear, at[0] * density, at[1] * density, lean];
                let _ = frame.push_name(NameDraw { first: spot.first, count: u32::from(spot.count), push: words(push) });
            }
        }
        const { assert!(NAME_WORDS == 8) };
        if frame.drawn_names().is_empty() {
            return false;
        }
        let [red, green, blue] = colors.halo;
        let pixel = [view.width, view.height].map(|n| 2.0 / f64::from(n));
        let push = [red, green, blue, HIDES, pixel[0], pixel[1], HALO * density];
        frame.names = NamesDraw { id: self.id, push: words(push) };
        true
    }
}

/// Where a name is from the viewer, in unit space, and how much there is of it by its place alone:
/// nothing behind the horizon, where it is too far away, or where nothing else is in the picture.
fn seen(spot: &Spot, seat: &Seat) -> Option<(DVec3, f64)> {
    let way = spot.at - seat.eye;
    // How high the viewer stands above the ground there, if it went on straight: at the horizon it is 0.
    let down = -way.dot(spot.at);
    if down <= 0.0 {
        return None;
    }
    let squared = way.length_squared();
    let distance = squared.sqrt();
    // What lies on the ground is as long there as it is seen straight from above, across, and shorter
    // up and down by what the way goes down. The size that counts is between the two.
    let rank = 4.0 * (seat.far / distance).log2() + 2.0 * (down / distance).log2();
    let [more, rest] = [rank - f64::from(spot.rank), f64::from(spot.fills) + seat.later - rank];
    // (By the ranks alone a name would be there at once that comes over the horizon.)
    let own = (more.min(rest) / RISE).min(down / (OVER * (seat.high - f64::from(spot.above)))).min(1.0);
    (own > 0.0).then_some((way, own))
}
