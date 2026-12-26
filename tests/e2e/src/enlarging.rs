//! What a GPU may make of a world that is drawn smaller and enlarged: each pixel is the mean of the four around a place.

use crate::{cuts_light, step_of_ten_bits};
use atlas_engine::{Engine, PixelLayout};
use atlas_frame::scale;

/// The four numbers of every pixel as the target stores them, from 0 to 1 but for a float target; and how far it is from
/// one that can be stored to the next, there.
pub fn numbers(layout: PixelLayout, bytes: &[u8]) -> Vec<[(f64, f64); 4]> {
    let half = |b: &[u8]| {
        let bits = u16::from_le_bytes([b[0], b[1]]);
        let (sign, exponent, rest) = (bits >> 15, i32::from(bits >> 10 & 31), f64::from(bits & 1023));
        let step = f64::from(exponent.max(1) - 25).exp2();
        let size = if exponent == 0 { rest * step } else { (1024.0 + rest) * step };
        (if sign == 1 { -size } else { size }, step)
    };
    let of = |p: &[u8]| match layout {
        PixelLayout::RgbaF16 => [0, 2, 4, 6].map(|at| half(&p[at..])),
        PixelLayout::Rgba8 | PixelLayout::Bgra8 => [0, 1, 2, 3].map(|at| (f64::from(p[at]) / 255.0, 1.0 / 255.0)),
        _ => {
            let word = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            [0, 10, 20]
                .map(|at| (f64::from(word >> at & 1023) / 1023.0, 1.0 / 1023.0))
                .into_iter()
                .chain([(f64::from(word >> 30) / 3.0, 1.0 / 3.0)])
                .collect::<Vec<_>>()
                .try_into()
                .unwrap()
        }
    };
    bytes.chunks_exact(layout.bytes() as usize).map(of).collect()
}

/// How the last picture of an engine follows from its world.
pub struct Enlarged {
    /// How many steps of what the target stores the worst number is from the mean, beyond a 128th of what lies between the
    /// four: a GPU knows its place between two pixels in parts of 256, in each direction.
    over: f64,
    /// Which number that is.
    what: String,
    /// Whether every number is the mean as a driver has it that works it out in whole steps of an image with 8 bits: first of
    /// two pixels side by side, twice, and then of these two. It knows its place in parts of 256. Either it takes the nearer step
    /// each time, or the lesser one.
    in_steps: [bool; 2],
    /// How many steps four pixels are apart where that is most.
    pub contrast: f64,
}

impl Enlarged {
    /// Of an engine that has drawn a picture of this size with a world of that.
    ///
    /// Where a driver takes the lesser one of two half floats that light lies between, and not the nearer one, the mean is up to
    /// a whole step more than what is there, and none less: half a step from the middle between the two
    /// ([`crate::light_of`]). With ten bits it is as [`step_of_ten_bits`] says.
    pub fn of(eng: &mut Engine, picture: [u32; 2], world: [u32; 2]) -> Self {
        let layout = eng.pixel_layout();
        let shown = numbers(layout, eng.pixels());
        let drawn = numbers(layout, &eng.world_pixels(world).unwrap());
        let has_8_bits = matches!(layout, PixelLayout::Rgba8 | PixelLayout::Bgra8);
        let mut all = Self { over: 0.0, what: String::new(), in_steps: [has_8_bits; 2], contrast: 0.0 };
        for (n, shown) in shown.iter().enumerate() {
            let pixel = [n as u32 % picture[0], n as u32 / picture[0]].map(|at| f64::from(at) + 0.5);
            let place = scale::place(picture, world, pixel).map(|at| at - 0.5);
            let four = |from: [usize; 2]| {
                let at = |right: usize, down: usize| {
                    let [x, y] = [(from[0] + right).min(world[0] as usize - 1), (from[1] + down).min(world[1] as usize - 1)];
                    drawn[y * world[0] as usize + x]
                };
                [at(0, 0), at(1, 0), at(0, 1), at(1, 1)]
            };
            let (from, part) = (place.map(|at| at.floor() as usize), place.map(|at| at - at.floor()));
            for (channel, (found, step)) in shown.iter().enumerate() {
                let [a, b, c, d] = four(from).map(|pixel| pixel[channel].0);
                let (upper, lower) = (a + (b - a) * part[0], c + (d - c) * part[0]);
                let right = upper + (lower - upper) * part[1];
                let less = right.signum() * (right - found) / step;
                let off = match layout {
                    PixelLayout::RgbaF16 if cuts_light() => (less - 0.5).abs(),
                    PixelLayout::Rgb10A2 | PixelLayout::Bgr10A2 if channel < 3 => (step_of_ten_bits(right) - found / step).abs(),
                    _ => less.abs(),
                };
                let (most, least) = ([a, b, c, d].into_iter().fold(f64::MIN, f64::max), [a, b, c, d].into_iter().fold(f64::MAX, f64::min));
                let between = (most - least) / step;
                all.contrast = all.contrast.max(between);
                if off - between / 128.0 > all.over {
                    all.over = off - between / 128.0;
                    all.what = format!("{layout:?}, {world:?}, pixel {n}, {channel}: {found} for {right}, between {least} and {most}");
                }
            }
            // (Which of two parts of 256 is nearer may go by the last bit of a place.)
            for (in_steps, half) in all.in_steps.iter_mut().zip([128, 0]) {
                *in_steps = *in_steps
                    && (0..4).all(|channel| {
                        let found = (shown[channel].0 * 255.0).round() as i32;
                        let means = (0..9).map(|n| {
                            let place = [0, 1].map(|side| ((place[side] * 256.0).round() as i32 + [n % 3, n / 3][side] - 1).max(0));
                            let [a, b, c, d] =
                                four(place.map(|at| at as usize >> 8)).map(|pixel| (pixel[channel].0 * 255.0).round() as i32);
                            let mean = |a: i32, b: i32, part: i32| a + (((b - a) * part + half) >> 8);
                            let [right, down] = place.map(|at| at & 255);
                            mean(mean(a, b, right), mean(c, d, right), down)
                        });
                        let (least, most) = means.fold((i32::MAX, i32::MIN), |(least, most), mean| (least.min(mean), most.max(mean)));
                        (least..=most).contains(&found)
                    });
            }
        }
        all
    }

    /// Whether every number is the mean to half a step of what the target stores, beyond what no GPU has to know better.
    pub fn is_the_mean(&self) -> bool {
        self.over <= 0.52
    }

    /// Whether it is so only as that is worked out in whole steps, which Mesa's driver does. Such a mean is up to a step beside the
    /// true one, on ARM up to two below it, and another one if the picture is on its side: first come other two of the four then.
    pub fn is_so_in_steps(&self) -> bool {
        !self.is_the_mean() && self.in_steps.contains(&true)
    }
}

impl std::fmt::Display for Enlarged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let how = match self.in_steps {
            _ if !self.is_so_in_steps() => "",
            [true, _] => ", as in whole steps, each the nearer one",
            _ => ", as in whole steps, each the lesser one",
        };
        write!(
            f,
            "{:.2} steps beside the mean at the most{how} ({}), and four pixels are up to {:.0} apart",
            self.over, self.what, self.contrast
        )
    }
}
