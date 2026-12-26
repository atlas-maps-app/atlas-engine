//! How large the world is drawn when it is drawn smaller than the picture that people see, and
//! enlarged after that (`docs/parts/pace.md`). Names are not: they are drawn over it, as large as ever.
//!
//! The world's picture is a corner of an image that is as large as the picture, so another
//! scale needs no other image. Its sides are whole [`STEP`]s, so that a scale that changes a little
//! does not change the picture each time.
//!
//! One factor says for both directions how many pixels of the world lie where the picture has one
//! ([`share`]): what is round stays round, and a picture that is turned for the display has the same one.
//! It leaves half a pixel free at each edge at the least. So reading between pixels never comes to what lies
//! around the corner that was drawn, where anything may be.

use crate::View;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

/// The world's sides are so many pixels long, or a multiple of that. It is as large as the tiles that many
/// phones draw a picture in.
pub const STEP: u32 = 16;
/// Between this and the whole it is not worth enlarging: a picture that is this much smaller already costs
/// four fifths, and then a pass more. So no scale between the two is drawn, but this one.
pub const LARGEST: f32 = 0.9;
/// No smaller one is drawn: with a quarter of the pixels coasts are steps.
pub const SMALLEST: f32 = 0.5;

/// How large the world would be drawn for a picture of this size, if it were enlarged. For a small picture
/// that may be no smaller than the picture. (What is no number is the largest.) It grows with the scale.
fn size([width, height]: [u32; 2], scale: f32) -> [u32; 2] {
    let scale = if scale < LARGEST { f64::from(scale.max(SMALLEST)) } else { f64::from(LARGEST) };
    let step = f64::from(STEP);
    let high = ((f64::from(height) * scale / step).round() * step).max(step);
    // As wide as that at the same factor, and up to the next step.
    let wide = (f64::from(width) * (high - 1.0) / f64::from(height.max(1)) + 1.0) / step;
    // (Not a step more because the last bit of a number was lost.)
    let wide = ((wide - 1.0e-9).ceil() * step).max(step);
    [wide as u32, high as u32]
}

/// The same for a picture whose world is drawn at this scale. `None`: it is drawn as large as the picture,
/// because that is what the scale says, or because anything else would be no less.
pub fn world(picture: [u32; 2], scale: f32) -> Option<[u32; 2]> {
    let small = size(picture, scale);
    // (Not `scale >= 1`: what is no number changes nothing.)
    (scale < 1.0 && small[0] <= picture[0] && small[1] < picture[1]).then_some(small)
}

/// The largest world that a picture of this size has at any scale.
pub fn room(picture: [u32; 2]) -> [u32; 2] {
    let largest = size(picture, LARGEST);
    [0, 1].map(|side| largest[side].min(picture[side]))
}

/// How many pixels of a world of this size there are, side by side, where the picture has one.
pub fn share(picture: [u32; 2], world: [u32; 2]) -> f64 {
    let along = |side: usize| (f64::from(world[side]) - 1.0) / f64::from(picture[side].max(1));
    along(0).min(along(1))
}

/// Where in the world's picture, in its pixels, the place is that lies here in the picture that is seen, in
/// pixels of that. (Both are counted from the upper left corner, and the middle of the first pixel is at a half.)
pub fn place(picture: [u32; 2], world: [u32; 2], at: [f64; 2]) -> [f64; 2] {
    let share = share(picture, world);
    [0, 1].map(|side| 0.5 * f64::from(world[side]) + (at[side] - 0.5 * f64::from(picture[side])) * share)
}

/// How many numbers the program that enlarges needs: [`words`].
pub const WORDS: usize = 4;

/// Where the picture finds the world, in parts of the image that the world was drawn in a corner of, across and
/// down: the place of its middle, and how far it is from there to its edges. (The only place where this is narrowed
/// to `f32`. Then it is known to a ten thousandth of a pixel.)
pub fn words(picture: [u32; 2], world: [u32; 2], image: [u32; 2]) -> [f32; WORDS] {
    let parts = |at: [f64; 2]| [0, 1].map(|side| at[side] / f64::from(image[side].max(1)));
    let [middle, end] = [0.5, 1.0].map(|part| place(picture, world, picture.map(|side| f64::from(side) * part)));
    let (at, to) = (parts(middle), parts([end[0] - middle[0], end[1] - middle[1]]));
    [at[0], at[1], to[0], to[1]].map(|word| word as f32)
}

impl View {
    /// The view that draws the same picture into a `world` that is enlarged after that. The camera is the
    /// same but for a rim of about half a pixel that nobody sees, and lines are as wide as they were once they are enlarged.
    pub fn smaller(&self, world: [u32; 2]) -> Self {
        let share = share([self.width, self.height], world);
        let mut smaller = *self;
        let up = (self.camera.fov_y * 0.5).tan() * f64::from(world[1]) / (f64::from(self.height) * share);
        smaller.camera.fov_y = 2.0 * up.atan();
        [smaller.width, smaller.height] = world;
        smaller.density = (f64::from(self.density) * share) as f32;
        smaller
    }

    /// The view that the world is drawn for at this scale ([`Frame::scale`](crate::Frame::scale)): this one, or a smaller one. Whoever brings
    /// what the world is drawn out of asks this one how fine that has to be.
    pub fn of_the_world(&self, scale: f32) -> Self {
        world([self.width, self.height], scale).map_or(*self, |world| self.smaller(world))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DVec3, Frame, FrameTarget, OutputMode};
    use atlas_camera::Camera;

    /// A few numbers in no order (the usual generator of 64 bits, `splitmix64`).
    struct Any(u64);
    impl Any {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ z >> 31
        }
        fn unit(&mut self) -> f64 {
            (self.next() >> 11) as f64 / (1u64 << 53) as f64
        }
        fn size(&mut self) -> [u32; 2] {
            [0; 2].map(|_| 200 + (self.next() % 3900) as u32)
        }
        fn scale(&mut self) -> f32 {
            (0.5 + 0.5 * self.unit()) as f32
        }
    }

    #[test]
    fn a_phone_draws_what_the_plan_says() {
        let phone = [1080, 2400];
        assert_eq!(world(phone, 1.0), None);
        assert_eq!(world(phone, 0.9), Some([976, 2160]));
        assert_eq!(world(phone, 0.95), Some([976, 2160]), "nothing between");
        assert_eq!(world(phone, 0.7), Some([768, 1680]));
        assert_eq!(world(phone, 0.5), Some([544, 1200]));
        assert_eq!(world(phone, 0.1), Some([544, 1200]), "nor less");
        assert_eq!(world(phone, f32::NAN), None);
        // (0.9 as an f32 is a little less than that, and here it is a tie.)
        assert_eq!([0.9, 0.7, 0.5].map(|scale| world([1440, 3120], scale)), [[1296, 2800], [1008, 2176], [736, 1568]].map(Some));
        // How much of the image is drawn at the most, on phones.
        for (picture, most) in [(phone, 0.814), ([720, 1600], 0.821), ([1440, 3200], 0.821), ([1280, 2856], 0.824), ([1440, 3120], 0.808)] {
            let part = |[width, height]: [u32; 2]| f64::from(width) * f64::from(height);
            let drawn = part(room(picture)) / part(picture);
            assert!((most - 0.001..most).contains(&drawn), "{picture:?}: {drawn}");
        }
        assert_eq!(world([20, 100], 0.9), None, "as wide as before, or wider");
        assert_eq!((world([0, 0], 0.7), world([1, 1], 0.5)), (None, None));
    }

    /// Of any picture: whole steps, as many pixels as the scale says but for a step, and no more than fit where the
    /// largest does.
    #[test]
    fn sizes_are_steps_and_fit_the_largest() {
        let mut any = Any(1);
        for _ in 0..20_000 {
            let (picture, scale) = (any.size(), any.scale());
            let largest = room(picture);
            assert!(largest[0] <= picture[0] && largest[1] <= picture[1]);
            let Some(world) = world(picture, scale) else {
                // (A picture so narrow that a step is more than a tenth of it.)
                assert!(picture[0] < 336 || picture[1] < 336 || scale >= 1.0, "{picture:?} at {scale}");
                continue;
            };
            assert!(world.iter().all(|side| side % STEP == 0 && *side > 0));
            assert!(world[0] <= largest[0] && world[1] <= largest[1], "{world:?} in {largest:?}");
            let drawn = f64::from(scale.min(LARGEST));
            assert!((f64::from(world[1]) - drawn * f64::from(picture[1])).abs() <= 8.001, "{picture:?} at {scale}: {world:?}");
            let wide = f64::from(world[0]) - drawn * f64::from(picture[0]);
            // (Half a step of the height, and the pixel that is left free.)
            let slack = 9.0 * f64::from(picture[0]) / f64::from(picture[1]) + 1.0;
            assert!((-slack..slack + 16.0).contains(&wide), "{picture:?} at {scale}: {world:?}");
        }
    }

    /// Every pixel of the picture is read between four of the world's, and none of those is beside it. Next to an edge it
    /// is not read far from it either, in the direction that decides.
    #[test]
    fn nothing_beside_the_world_is_read() {
        let mut any = Any(2);
        for _ in 0..20_000 {
            let picture = any.size();
            let Some(world) = world(picture, any.scale()) else { continue };
            let [first, last] = [[0.5; 2], picture.map(|side| f64::from(side) - 0.5)].map(|at| place(picture, world, at));
            for side in 0..2 {
                assert!(first[side] >= 0.5 && last[side] <= f64::from(world[side]) - 0.5, "{picture:?}, {world:?}");
                assert!((first[side] + last[side] - f64::from(world[side])).abs() < 1e-9, "the middle is in the middle");
            }
            assert!(first[0].min(first[1]) < 1.0, "{picture:?}, {world:?}: {first:?}");
            // A picture that is turned is read at the same places.
            let share = share(picture, world);
            assert_eq!(super::share([picture[1], picture[0]], [world[1], world[0]]), share);
            assert!(share < 1.0);
        }
    }

    /// What a pixel of the picture looks at is what the place in the world's picture looks at that it is read from.
    #[test]
    fn a_smaller_view_looks_at_the_same_places() {
        let ray = |view: &View, at: [f64; 2]| {
            let step = 2.0 * (view.camera.fov_y * 0.5).tan() / f64::from(view.height);
            let right = (at[0] - 0.5 * f64::from(view.width)) * step;
            let up = (0.5 * f64::from(view.height) - at[1]) * step;
            (view.camera.forward() + view.camera.right() * right + view.camera.up() * up).normalize()
        };
        let mut any = Any(3);
        for _ in 0..2_000 {
            let picture = any.size();
            let camera = Camera::look_at(DVec3::new(2.0e7, 1.0e6, 3.0e6), DVec3::ZERO, DVec3::Z, 0.1 + 1.9 * any.unit());
            let view = View {
                camera,
                width: picture[0],
                height: picture[1],
                density: 2.5,
                sun_dir: DVec3::X,
                sun_illuminance: 1.0,
                exposure: 1.0,
            };
            let Some(world) = world(picture, any.scale()) else { continue };
            for quarters in 0..4 {
                let turned = view.turned(quarters);
                let seen = [turned.width, turned.height];
                let world = if quarters % 2 == 0 { world } else { [world[1], world[0]] };
                let small = turned.smaller(world);
                assert_eq!([small.width, small.height], world);
                for _ in 0..5 {
                    let at = seen.map(|side| f64::from(side) * any.unit());
                    let off = (ray(&small, place(seen, world, at)) - ray(&turned, at)).length();
                    assert!(off < 1e-13, "{off:e}");
                }
                let share = share(seen, world);
                assert!((f64::from(small.density) - 2.5 * share).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn a_frame_keeps_the_wish_and_forgets_the_world() {
        let mut frame = Frame::new();
        assert_eq!((frame.scale, frame.world, frame.share()), (1.0, None, 1.0));
        frame.target = FrameTarget { width: 1080, height: 2400, output: OutputMode::SdrSrgb };
        assert_eq!(frame.world_size(), [1080, 2400]);
        (frame.scale, frame.world) = (0.7, world([1080, 2400], 0.7));
        assert_eq!((frame.world_size(), frame.share()), ([768, 1680], 1679.0 / 2400.0));
        frame.reset();
        assert_eq!((frame.scale, frame.world), (0.7, None));
    }
}
