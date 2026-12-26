//! The aurora out of an image (docs/parts/aurora.md, "Out of an image").
//!
//! How much light comes along a ray takes many samples to find out, and in the next pixel it is
//! nearly the same: nothing in the model is finer than some 5 km. So a picture whose air comes out
//! of a table has an image for its aurora, with fewer texels than the picture has pixels, and every
//! texel gets as many samples as its ray needs. The globe's own program fills it, with nothing but
//! the aurora on. How wide a texel is and how far it is from one sample to the next goes by where
//! the viewer is and by the lens. It does not go by the tier, nor by whether anything moves: so
//! there is no other aurora to change to.

use crate::{MAX_AURORA_STEPS, PUSH_BYTES, SHADER_ID, SPEC_WORDS};
use atlas_frame::{AuroraDraw, MAX_SPEC_WORDS, PipelineKey};
use atlas_geo::WGS84_A;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

/// How wide a texel is where the farthest curtains are that can be seen, in metres.
const TEXEL: f64 = 10_000.0;
/// So far behind the edge of the Earth they are, in metres, if they are 114 km high.
const BEHIND: f64 = 1_211_000.0;
/// No texel is more pixels wide than this, ...
const MOST: f64 = 10.0;
/// ... and none is less: the image has room for one for 2 x 2 pixels.
const LEAST: f64 = 2.0;
/// Where a pixel of the picture is wider than this at the farthest curtains, two of them are too many for a texel:
/// every pixel works out its own aurora. In metres.
const WIDEST: f64 = 9_000.0;
/// How far it is along a ray from one sample to the next, on average, for every metre to the
/// farthest curtains. From 400 km up that is 25 km: a ray that comes down steeply takes 10 samples
/// then, and one that passes the Earth up to 73 on each side of its lowest point.
const STEP: f64 = 0.007;
/// More than a ray ever takes on one side, so that none goes on without end.
const MOST_SAMPLES: u32 = 256;

/// Where a key says what a program has to do with the image (`AURORA_IMAGE` in globe.frag), and the
/// two things that there are.
pub(crate) const IMAGE_WORD: usize = 22;
pub(crate) const READS: u32 = 1;
pub(crate) const FILLS: u32 = 2;
/// Where the push constants of the program that fills it have the number of samples on a way as
/// long as the Earth's radius (in the place of the exposure), how wide a texel looks, and the sun's
/// illuminance.
const SAMPLES_WORD: usize = 7;
const PIXEL_WORD: usize = 11;
const SUN_WORD: usize = 19;

/// The program that fills the image, with three vertices: it works out an aurora, and does nothing
/// else.
pub const FILLER: PipelineKey = {
    let mut spec = [0; MAX_SPEC_WORDS];
    (spec[2], spec[3], spec[5], spec[6], spec[9], spec[IMAGE_WORD]) = (1, 1, 1, MOST_SAMPLES, 1, FILLS);
    PipelineKey { shader: SHADER_ID, spec_len: SPEC_WORDS as u8, spec }
};

/// The program of a picture that reads its aurora out of an image, made of the one that works it
/// out in every pixel. It is the same at every tier.
pub fn out_of_an_image(mut key: PipelineKey) -> PipelineKey {
    (key.spec[5], key.spec[6], key.spec[IMAGE_WORD]) = (0, 1, READS);
    key
}

/// How many texels the image of a picture of this size has across and down. The first one has its
/// middle at the corner of the picture, and there is one behind the last pixel.
pub const fn image_for(width: u32, height: u32) -> [u32; 2] {
    [width / LEAST as u32 + 2, height / LEAST as u32 + 2]
}

/// How large that image is, for a program that reads it to draw a world that is smaller than this picture: it
/// reckons with what it draws, and the image is made for the picture. The number of the instance says so (globe.vert),
/// 15 bits for each side. The two lowest have how the display is turned.
pub const fn told(width: u32, height: u32) -> u32 {
    let [across, down] = image_for(width, height);
    across << 2 | down << 17
}

/// How fine the image is from which a picture reads its aurora.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Grid {
    /// How many pixels a texel is wide and high. Not always a whole number, so that nothing leaps
    /// while a viewer climbs.
    pub pixels: f64,
    /// How far it is along a ray from one sample to the next, in metres.
    pub step: f64,
}

impl Grid {
    /// For a viewer as far from the Earth's centre as the root of `over` and 1, in its radii, and a
    /// pixel that is so wide, as an angle. Nothing, if every pixel has to work out its own aurora,
    /// as from very far away. That goes by the pixels of the picture, of which one has `share` of the
    /// world's on a side ([`Frame::share`](atlas_frame::Frame::share)): in a world that is drawn smaller to
    /// take less time each pixel would else take several times as long, by another program.
    pub fn of(over: f32, pixel: f32, share: f64) -> Option<Self> {
        let (grid, pixel) = Self::and_pixel(over, pixel);
        (pixel * share <= WIDEST).then_some(grid)
    }

    /// The same from however far away, for a GPU that draws them wrongly where every pixel works out its own
    /// (`docs/DRIVERS.md`). From where [`of`](Self::of) says nothing a texel is wider than it should be.
    pub fn always(over: f32, pixel: f32) -> Option<Self> {
        let (grid, pixel) = Self::and_pixel(over, pixel);
        pixel.is_finite().then_some(grid)
    }

    /// And how wide a pixel is where the farthest curtains are, in metres.
    fn and_pixel(over: f32, pixel: f32) -> (Self, f64) {
        let farthest = f64::from(over).max(0.0).sqrt() * WGS84_A + BEHIND;
        let pixel = farthest * f64::from(pixel);
        // (On a way as long as the Earth's radius there has to be one sample. A ray takes six at least.)
        (Self { pixels: (TEXEL / pixel).clamp(LEAST, MOST), step: (STEP * farthest).min(WGS84_A) }, pixel)
    }

    /// What fills it, for a picture of this size. `globe` are the push constants of one in which
    /// every pixel works out its own.
    pub(crate) fn draw(&self, target: [u32; 2], globe: &[f32; PUSH_BYTES / 4]) -> AuroraDraw {
        let mut push = *globe;
        push[SAMPLES_WORD] = (WGS84_A / self.step) as f32;
        push[PIXEL_WORD] = (f64::from(push[PIXEL_WORD]) * self.pixels) as f32; // how wide a texel looks
        push[SUN_WORD] = core::f32::consts::PI; // under this sun light is as many kilorayleighs
        AuroraDraw { push, size: target.map(|pixels| (f64::from(pixels) / self.pixels) as u32 + 2) }
    }
}

/// Whether the program can fill the image like that, of a picture of this size. The engine asks for
/// the same reasons as in [`crate::check_packet`].
pub fn check(aurora: &AuroraDraw, [width, height]: [u32; 2]) -> Result<(), &'static str> {
    let ([across, down], [most_across, most_down]) = (aurora.size, image_for(width, height));
    if across == 0 || down == 0 || across > most_across || down > most_down {
        return Err("the image of an aurora has no room for so many texels");
    }
    if !(aurora.push[SAMPLES_WORD] >= 1.0 && aurora.push[SAMPLES_WORD] <= MAX_AURORA_STEPS as f32) {
        return Err("the image of an aurora takes some samples, and not without end");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check_packet;
    use atlas_frame::{DrawPacket, Features, OutputMode};

    /// (|o|^2 - 1) for somebody so many metres up.
    fn over(height: f64) -> f32 {
        ((1.0 + height / WGS84_A).powi(2) - 1.0) as f32
    }

    /// The angle of a pixel of a phone 3,120 pixels high, with a lens of a radian.
    const PHONE: f32 = 3.2e-4;

    /// A world that is drawn smaller has its lights out of an image where the whole picture has, and nowhere else.
    #[test]
    fn a_smaller_world_has_an_image_where_the_picture_has() {
        let mut both = [0, 0];
        for (step, share) in (0..400).flat_map(|step| [0.9, 0.7, 0.5].map(|share| (step, share))) {
            let over = over(1.0e6 + 1.0e5 * f64::from(step) + 77.0);
            let whole = Grid::of(over, PHONE, 1.0).is_some();
            assert_eq!(Grid::of(over, (f64::from(PHONE) / share) as f32, share).is_some(), whole, "{over} at {share}");
            both[usize::from(whole)] += 1;
        }
        assert!(both.iter().all(|times| *times > 100), "{both:?}");
    }

    /// Somebody climbs from the ground to 20,000 km by a percent at a time, and the lens changes by
    /// as much: neither the width of a texel nor how far it is from one sample to the next changes
    /// by more than that from one picture to the next. And they stay within their limits.
    #[test]
    fn a_grid_changes_by_little() {
        let close = |a: f64, b: f64| (a / b).ln().abs() < 0.0105;
        let close = |a: Grid, b: Grid| close(a.pixels, b.pixels) && close(a.step, b.step);
        let mut last = Grid::of(0.0, PHONE, 1.0).expect("on the ground");
        assert_eq!(last, Grid { pixels: MOST, step: STEP * BEHIND });
        let mut height = 1.0;
        while height < 20.0e6 {
            let grid = Grid::of(over(height), PHONE, 1.0).expect("a pixel is narrow enough");
            assert!(close(grid, last), "{height} m: {grid:?} after {last:?}");
            assert!((LEAST..=MOST).contains(&grid.pixels), "{height} m: {grid:?}");
            assert!((8_000.0..200_000.0).contains(&grid.step), "{height} m: {grid:?}");
            (last, height) = (grid, height * 1.01);
        }
        let mut pixel = 1.0e-5;
        let mut last = Grid::of(over(400.0e3), pixel, 1.0).expect("through a long lens");
        while let Some(grid) = Grid::of(over(400.0e3), pixel, 1.0) {
            assert!(close(grid, last), "{pixel} rad: {grid:?} after {last:?}");
            (last, pixel) = (grid, pixel * 1.01);
        }
        // Where a pixel is 9 km wide at the farthest curtains every one works out its own.
        assert_eq!(last.pixels, LEAST);
        let farthest = (over(400.0e3) as f64).sqrt() * WGS84_A + BEHIND;
        assert!((f64::from(pixel) * farthest / WIDEST - 1.0).abs() < 0.0101, "{pixel}");
    }

    /// Where none may, the image is the same as anywhere else as long as there would be one, and goes on from there without a
    /// leap, with two pixels to a texel, to a hundred times as far as the Moon. The engine takes it from there, too.
    #[test]
    fn a_grid_may_go_on_for_ever() {
        let close = |a: f64, b: f64| (a / b).ln().abs() < 0.0105;
        let (mut height, mut last, mut beyond) = (1.0, None::<Grid>, 0);
        while height < 4.0e10 {
            let (grid, usual) = (Grid::always(over(height), PHONE).expect("an image"), Grid::of(over(height), PHONE, 1.0));
            assert_eq!(usual.unwrap_or(grid), grid, "{height} m");
            if usual.is_none() {
                assert_eq!(grid.pixels, LEAST, "{height} m");
                beyond += 1;
            }
            if let Some(last) = last {
                assert!(close(grid.pixels, last.pixels) && close(grid.step, last.step), "{height} m: {grid:?} after {last:?}");
            }
            assert_eq!(check(&grid.draw([1080, 2404], &[PHONE; PUSH_BYTES / 4]), [1080, 2404]), Ok(()), "{height} m: {grid:?}");
            (last, height) = (Some(grid), height * 1.01);
        }
        assert!(beyond > 100, "{beyond} pictures that have none elsewhere");
        for (over, pixel) in [(f32::INFINITY, PHONE), (0.0, f32::INFINITY), (0.0, f32::NAN)] {
            assert_eq!(Grid::always(over, pixel), None, "{over}, {pixel}");
        }
    }

    /// For what nobody can see there is no image, nor for a pixel that is no number.
    #[test]
    fn a_grid_is_not_made_of_nonsense() {
        for (over, pixel) in [(f32::INFINITY, PHONE), (0.0, f32::INFINITY), (0.0, f32::NAN), (1.0e30, PHONE), (0.0, 1.0)] {
            assert_eq!(Grid::of(over, pixel, 1.0), None, "{over}, {pixel}");
        }
        // (Below the ground is on the ground, and so is no place at all.)
        assert_eq!([-0.1, f32::NAN].map(|over| Grid::of(over, PHONE, 1.0)), [Grid::of(0.0, PHONE, 1.0); 2]);
    }

    /// Whatever the size of the picture, every pixel lies between texels that are drawn on, and
    /// there is room for them. The engine takes it, and refuses the same for a picture of another
    /// size that has no room for it.
    #[test]
    fn every_pixel_lies_between_texels() {
        for pixels in [2.0, 2.0001, 2.5, 3.0, 3.3333, 7.7, 9.9999, 10.0] {
            let grid = Grid { pixels, step: WGS84_A / 200.0 };
            for size in (1..200).chain([1080, 1440, 2160, 3120, 3840, 7680, 16384]) {
                let draw = grid.draw([size, 1], &[PHONE; PUSH_BYTES / 4]);
                let ([across, down], [room, _]) = (draw.size, image_for(size, 1));
                assert!(across <= room && down <= image_for(1, 1)[1], "{size} pixels, {pixels} to a texel: {across} of {room}");
                // The last pixel's middle, in texels from the middle of the first, which is at the
                // corner.
                let last = (f64::from(size) - 0.5) / pixels;
                assert!(last <= f64::from(across - 1), "{size} pixels, {pixels} to a texel: {last} of {across}");
                assert_eq!(check(&draw, [size, 1]), Ok(()));
                assert!((draw.push[PIXEL_WORD] / PHONE - pixels as f32).abs() < 1.0e-4);
                assert_eq!(draw.push[SAMPLES_WORD], 200.0);
            }
        }
        let draw = Grid { pixels: 2.0, step: 25_000.0 }.draw([640, 480], &[0.0; PUSH_BYTES / 4]);
        assert_eq!((draw.size, check(&draw, [640, 480])), ([322, 242], Ok(())));
        assert!(check(&draw, [638, 480]).is_err() && check(&draw, [640, 478]).is_err());
    }

    /// No picture may have the program that fills the image, and only one that works out no aurora
    /// itself may read it.
    #[test]
    fn a_packet_reads_an_image_or_works_out_an_aurora() {
        let lights = Features::ATMOSPHERE.with(Features::AIR_TABLE).with(Features::AURORA);
        let packet = |key: PipelineKey| DrawPacket { key, vertex_count: 3, ..DrawPacket::EMPTY };
        let every_pixel = crate::pipeline_key(lights, 2, OutputMode::SdrSrgb);
        let reads = out_of_an_image(every_pixel);
        let size = |key: PipelineKey| {
            let mut packet = packet(key);
            packet.set_push_f32(&[0.5; PUSH_BYTES / 4]);
            packet
        };
        assert_eq!([every_pixel, reads].map(|key| check_packet(&size(key))), [Ok(()); 2]);
        assert_eq!([every_pixel, reads, FILLER].map(|key| crate::reads_aurora(&key)), [false, true, false]);
        assert!(check_packet(&size(FILLER)).is_err());
        for tier in 0..=crate::MAX_TIER {
            assert_eq!(out_of_an_image(crate::pipeline_key(lights, tier, OutputMode::SdrSrgb)), reads, "tier {tier}");
        }
        // What fills it is the program of a picture that has nothing but an aurora in it.
        let alone = crate::pipeline_key(Features::AURORA, 0, OutputMode::LinearHdr);
        for switch in [0, 1, 4, 5, 7, 8, 10, 11, 12, 13, 14, 15, 17, 18, 20, 21] {
            assert_eq!(FILLER.spec[switch], alone.spec[switch], "setting {switch}");
        }
        // (Until 2026-12-25 one without a table of the air was refused, for the image came only with that. It never read anything of
        // it. Since then an image is there without air as well, and where the ground has a surface.)
        let (mut both, mut no_table) = (every_pixel, reads);
        both.spec[IMAGE_WORD] = READS;
        no_table.spec[21] = 0;
        assert!(check_packet(&size(both)).is_err());
        assert_eq!(check_packet(&size(no_table)), Ok(()));
        assert!(crate::reads_tables(&no_table) && !crate::reads_air_table(&no_table));
        // The switches of the image are none of the key's: a frame says whether there is one.
        for images in [Features::AURORA_IMAGE, Features::AURORA_IMAGE_ALWAYS] {
            assert_eq!(crate::pipeline_key(lights.with(images), 2, OutputMode::SdrSrgb), every_pixel, "{images:?}");
        }
    }
}
