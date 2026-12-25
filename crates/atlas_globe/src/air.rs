//! The air of a picture in a small table (docs/parts/atmosphere.md, "The table").
//!
//! What the air sends to the viewer along a ray, and what it lets through, depends on where the viewer
//! is, where the sun is, and the ray. The first two are the same for a whole picture. So every texel of the
//! table is a ray, a small program of the GPU fills it (`shaders/air_table.frag`), and a pixel reads
//! between the four texels around its own ray (`shaders/globe.frag`). Which ray is where both find out
//! from the same two things (`shaders/air.glsl`), and here are the numbers for that. The light of the Moon has
//! another table like it.

use atlas_frame::AIR_WORDS;
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

/// How many texels a table has, across and down: 32 rows for rays that end on the ground, and 64 for those that do
/// not. (`COLUMNS`, `GROUND_ROWS` and `SKY_ROWS` in shaders/air.glsl.)
pub const SIZE: [u32; 2] = [64, 32 + 64];

/// The sun's direction is rounded to steps of this for the table. So while somebody looks in real time it is filled
/// about once a second, however many pictures are drawn meanwhile. When it is filled anew light leaps by what it has
/// changed meanwhile: by less than a step of a display in seven of the eight views that a test looks at, and by 1.9 through
/// a lens of 2 degrees, where the shadow of the Earth ends. (It is not the last table that is kept until the sun is too
/// far off from it. Then the same view would look different after different ways to it.)
const SUN_STEP: f64 = 1.0 / 16384.0;

/// What a table is filled from, narrowed to `f32`: where the viewer is, and the direction to the light. That is the sun, or
/// the Moon, whose light has a table of its own. Pictures with the same numbers have the same table, wherever the
/// camera looks and through whatever lens. First comes the viewer's place in unit space, and |o|² − 1,
/// which is worked out here in `f64` ([`crate::pack_push`]).
pub fn pack(viewer: DVec3, to: DVec3) -> [f32; AIR_WORDS] {
    let o = viewer.mul_elem(DVec3::new(1.0 / WGS84_A, 1.0 / WGS84_A, 1.0 / WGS84_B));
    let [x, y, z] = [to.x, to.y, to.z].map(|x| ((x / SUN_STEP + 0.5).floor() * SUN_STEP) as f32);
    [o.x as f32, o.y as f32, o.z as f32, (o.dot(o) - 1.0) as f32, x, y, z, 0.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_are_the_place_and_the_direction_to_the_nearest_step() {
        let (place, sun) = (DVec3::new(0.0, WGS84_A + 1000.0, 0.0), DVec3::new(0.0, 0.6, 0.8));
        let numbers = pack(place, sun);
        let c = ((WGS84_A + 1000.0) / WGS84_A).powi(2) - 1.0;
        assert_eq!(numbers[..4], [0.0, (1.0 + 1000.0 / WGS84_A) as f32, 0.0, c as f32]);
        // 0.6 is 9830.4 steps, and 0.8 is 13107.2.
        assert_eq!(numbers[4..], [0.0, 9830.0 / 16384.0, 13107.0 / 16384.0, 0.0]);
        assert_ne!(pack(place * 1.000001, sun), numbers);
        assert_ne!(pack(place, DVec3::new(0.0, 0.6001, 0.7999)), numbers);
        // (A third of a step beside it.)
        assert_eq!(pack(place, DVec3::new(0.0, 0.59998, 0.80001)), numbers);
    }
}
