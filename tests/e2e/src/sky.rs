//! Points of light in the sky, as they should look: where in a picture one stands, over which pixels
//! its light is spread, and how the sky is turned at a time. All in `f64`, and all of it another way
//! than the engine's.

use crate::atmosphere_reference::{EARTH, Quadrature, sun_transmittance};
use crate::reference::{project, ray_dips_below_ellipsoid, screen_ray};
use crate::{Rng, SUN, source};
use atlas_camera::Camera;
use atlas_engine::Engine;
use atlas_frame::{Frame, Layer, Line, OutputMode, View};
use atlas_geo::Geodetic;
use atlas_geo::planets::Light;
use atlas_geo::stars::Stars;
use atlas_math::DVec3;
use std::f64::consts::PI;
use std::path::PathBuf;
use std::sync::OnceLock;

/// The light of so many magnitudes, in units of the sun's, whose magnitude is -26.74 (Allen,
/// *Astrophysical Quantities*).
pub fn light_of(magnitude: f64) -> f64 {
    10f64.powf(-0.4 * (magnitude + 26.74))
}

pub fn view(camera: Camera, size: (u32, u32), sun_dir: DVec3) -> View {
    View { camera, width: size.0, height: size.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 }
}

/// A camera on the meridian of Greenwich, so many metres up, that looks north and so many degrees
/// up. (Degrees all, the field of view too.)
pub fn from(lat: f64, alt: f64, up: f64, fov: f64) -> Camera {
    Camera::from_geodetic(Geodetic::from_degrees(lat, 0.0, alt), 0.0, up.to_radians(), 0.0, fov.to_radians())
}

/// Far out, with the Earth behind it and the sun too, turned any way.
pub fn in_space(rng: &mut Rng, size: (u32, u32), fov: f64) -> View {
    let out = rng.direction();
    let camera = Camera::look_at(out * 2.0e7, out * 4.0e7 + rng.direction() * 5.0e6, rng.direction(), fov.to_radians());
    view(camera, size, -camera.forward())
}

/// How large a pixel is in the middle of the picture, in radians.
pub fn pixel_size(view: &View) -> f64 {
    2.0 * (view.camera.fov_y * 0.5).tan() / view.height as f64
}

/// The light that nobody sees any more, for a white of 1 (docs/parts/planets.md): half a step of 8 and of 10
/// bits where they are finest, and 0.004 cd/m^2 where white has 203. (It was 3e-4 for every output: in HDR
/// a faint point lost more of its light than there is to see.)
pub fn unseen(output: OutputMode) -> f64 {
    match output {
        OutputMode::SdrSrgb => 3.06e-4,
        OutputMode::SdrSrgb10 => 7.64e-5,
        _ => 1.97e-5,
    }
}

/// Red, green and blue of a pixel, in the smallest steps that it has.
pub fn codes(output: OutputMode, pixel: &[u8]) -> [f64; 3] {
    let word = || u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]);
    core::array::from_fn(|c| match output {
        // (Two halves that follow each other are one apart, and so are their bits.)
        OutputMode::LinearHdr => u16::from_le_bytes([pixel[2 * c], pixel[2 * c + 1]]) as f64,
        OutputMode::SdrSrgb => pixel[c] as f64,
        _ => (word() >> (10 * c) & 1023) as f64,
    })
}

/// How much light has to come from there, in units of the sun's, so that the brightest pixel is white.
pub fn light_for_white(view: &View, direction: DVec3) -> f64 {
    // (About a thousandth of it: far from the most that a screen has.)
    let light = 1.0e-3 * pixel_size(view).powi(2) / (view.sun_illuminance * view.exposure) as f64;
    light / Point::of(view, Light { direction, light, color: [100; 3] }).most
}

/// The glare that the eye has around a light: so many candela per square metre for every lux that comes
/// from there, at so many degrees from it. That is the part of what the International Commission on
/// Illumination published (CIE 135/1, 1999, by J. Vos and T. van den Berg) that is larger than all others
/// between about a minute of arc and a degree.
fn glare_at(degrees: f64) -> f64 {
    1.5e5 / (1.0 + (degrees / 0.045).powi(2)).powf(1.5)
}

/// How bright the glare looks that is so strong, for a white of 1: what is much weaker than a hundredth of that as
/// bright as it is, and what is much stronger as its logarithm. A hundred times as much light is not a hundred
/// times as bright to an eye. And 0.002 of it nobody misses.
///
/// (Before there was a glare around the Moon the tests expected that of a point as strong as it is published. That
/// was wrong beside the Moon: Jupiter with a thousandth of its light was the larger and the brighter of the two. And
/// the Moon cannot have it like that: to eyes that are used to the light of a full one it would be more than white up
/// to 2.8 degrees around it, and nobody could see a phase. tests/glare.rs says what this law is for.)
pub fn looks(glare: f64) -> f64 {
    without_what_nobody_misses(seems(glare))
}

fn seems(glare: f64) -> f64 {
    const DAZZLES: f64 = 0.01;
    DAZZLES * (1.0 + glare.max(0.0) / DAZZLES).ln()
}

fn without_what_nobody_misses(light: f64) -> f64 {
    (light - 2.0e-3).max(0.0)
}

/// How strong the glare is so many pixels from a light that has as much light as so many pixels of white. `wide` is the
/// width of a point's bell on this screen: two of these are a pixel of an ordinary screen.
pub fn glare_of(light: f64, wide: f64, pixels: f64) -> f64 {
    let ordinary = ORDINARY_PIXEL / (2.0 * wide);
    light * ordinary.to_radians().powi(2) * glare_at(ordinary * pixels)
}

/// How wide the pixel of an ordinary screen is for who sits in front of it, in degrees
/// (<https://www.w3.org/TR/css-values-3/#reference-pixel>).
const ORDINARY_PIXEL: f64 = 0.0213;

/// How much of a pixel the place of a light may be off, for what 32 bits leave out. (Of its direction they leave out
/// a thousandth of a pixel through a lens of half a degree.)
const LOST: f64 = 0.002;
/// A GPU puts the corners of its triangle on a grid of 1/16 of a pixel, or a finer one (`subPixelPrecisionBits`).
const CORNERS: f64 = 0.5 / 16.0;

/// A light at a place of the picture, in pixels from its upper left corner, and as it should look.
/// Everything as on the screen, where white is 1.
pub struct Point {
    pub light: Light,
    /// Where it is, how wide its bell is (one standard deviation), what a pixel right there would have, and
    /// how much of that nobody sees.
    pub at: (f64, f64),
    pub wide: f64,
    pub most: f64,
    pub unseen: f64,
    /// Red, green and blue of it. Nobody sees a colour in what is faint: it has all of it from four
    /// times white on.
    pub color: [f64; 3],
}

/// How wide the bell of a point is on a screen, in its pixels: half of what looks like one. A screen's density is
/// known to it in 15ths. But no less than 0.7 of the screen's own. (It was half of one there, and pulsated:
/// planets.rs has a test for that.)
pub fn bell_width(view: &View) -> f64 {
    (0.5 * (15.0 * view.density as f64).floor() / 15.0).max(0.7)
}

impl Point {
    pub fn of(view: &View, light: Light) -> Self {
        let at = project(view, view.camera.pos + light.direction * 1.0e12).expect("in front of the camera");
        let wide = bell_width(view);
        // All that arrives, spread over the pixels, of which one at the side sees less of the sky
        // than one in the middle. Nothing is more than 2,000 times as bright as white.
        let sees = pixel_size(view).powi(2) * light.direction.dot(view.camera.forward()).powi(3);
        let most = light.light * (view.sun_illuminance * view.exposure) as f64 / (2.0 * PI * wide * wide * sees);
        let color = light.color.map(|share| 1.0 + (0.01 * share as f64 - 1.0) * (0.25 * most).min(1.0));
        Self { light, at, wide, most: most.min(2000.0), unseen: unseen(OutputMode::LinearHdr), color }
    }

    /// The same on another output than the numbers of a float target.
    pub fn on(self, output: OutputMode) -> Self {
        Self { unseen: unseen(output), ..self }
    }

    /// One that has so much in its middle.
    pub fn with(view: &View, (x, y): (f64, f64), most: f64, color: [u8; 3]) -> Self {
        let light = Light { direction: screen_ray(view, x, y).normalize(), light: 1.0, color };
        Self::of(view, Light { light: most * light_for_white(view, light.direction), ..light })
    }

    /// How much there is of its bell at a place, but for so little that nobody sees it.
    pub fn bell(&self, (x, y): (f64, f64)) -> f64 {
        let (dx, dy) = (x - self.at.0, y - self.at.1);
        (self.most * (-(dx * dx + dy * dy) / (2.0 * self.wide * self.wide)).exp() - self.unseen).max(0.0)
    }

    /// Its glare so many pixels from it, if so much of its light comes through the air: that of all that is
    /// more than white, and so cannot be shown. (But for what nobody sees.)
    pub fn glare(&self, pixels: f64, comes: f64) -> f64 {
        looks(self.strong(pixels, comes))
    }

    /// How strong that is, whatever it looks like.
    pub fn strong(&self, pixels: f64, comes: f64) -> f64 {
        let over_white = (self.most * comes - 1.0) * 2.0 * PI * self.wide * self.wide;
        glare_of(over_white, self.wide, pixels)
    }

    /// How far from its middle somebody sees its light or its glare, in pixels. No number if nobody does.
    pub fn reach(&self) -> f64 {
        let bell = self.wide * (2.0 * (self.most / self.unseen).ln()).sqrt();
        let (mut glare, mut none) = (0.0, 100.0 * 2.0 * self.wide);
        while none - glare > 1.0e-3 {
            let middle = 0.5 * (glare + none);
            (glare, none) = if self.glare(middle, 1.0) > 0.0 { (middle, none) } else { (glare, middle) };
        }
        if glare > 0.0 { bell.max(glare) } else { bell }
    }

    /// The least and the most that the middle of a pixel may have of it, where nothing is in the way. Its place
    /// goes through numbers of 32 bits, and that is all that is lost of it. (It was up to a thirtieth of a pixel
    /// while a pixel had it from the corners of its triangle.) Only where it ends a pixel may be just beside them.
    pub fn in_pixel(&self, x: u32, y: u32) -> (f64, f64) {
        self.in_pixel_within(x, y, 0.0)
    }

    /// The same if its place is known to so many pixels only.
    pub fn in_pixel_within(&self, x: u32, y: u32, off: f64) -> (f64, f64) {
        let within = |off: f64| {
            let (bell, glare) = (self.bell_within(x, y, off), self.glare_within(x, y, off, 1.0));
            (bell.0 + glare.0, bell.1 + glare.1)
        };
        let ((least, most), at_its_end) = (within(off), within(off + CORNERS).0 == 0.0);
        (if at_its_end { 0.0 } else { least }, most)
    }

    /// The same of the bell alone.
    pub fn bell_within(&self, x: u32, y: u32, off: f64) -> (f64, f64) {
        let off = off + LOST;
        let shifts = (0..9).map(|n| (x as f64 + 0.5 + (n % 3 - 1) as f64 * off, y as f64 + 0.5 + (n / 3 - 1) as f64 * off));
        shifts.map(|place| self.bell(place)).fold((f64::MAX, 0.0), |(least, most), bell| (least.min(bell), most.max(bell)))
    }

    /// And of the glare, if so much of the light comes through the air.
    pub fn glare_within(&self, x: u32, y: u32, off: f64, comes: f64) -> (f64, f64) {
        let away = (x as f64 + 0.5 - self.at.0).hypot(y as f64 + 0.5 - self.at.1);
        let off = 1.5 * (off + LOST);
        (self.glare(away + off, comes), self.glare((away - off).max(0.0), comes))
    }
}

/// What becomes of a light in a picture, as far as that is certain.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fate {
    Seen,
    /// Nobody would see it anywhere.
    Faint,
    /// It is outside of the picture, and so is all around it.
    Beside,
    /// The air leaves too little of it.
    Dimmed,
    /// It is behind the Earth, and on its way there would be 15 km of ground at the deepest place. (So much light does
    /// not come through the thickest air for that.)
    Set,
    /// It is close to one of these limits.
    Hardly,
}

impl Point {
    pub fn fate(&self, view: &View, air: bool) -> Fate {
        let (pos, to) = (view.camera.pos, self.light.direction);
        let through_the_ground = |deep: f64| ray_dips_below_ellipsoid(pos * (1.0 / (1.0 - deep / 6_371_000.0)), to);
        let outside = |at: f64, size: u32| (-at).max(at - size as f64).max(0.0);
        let beside = outside(self.at.0, view.width).hypot(outside(self.at.1, view.height));
        let sets = through_the_ground(0.0);
        // (Higher than 99 km there is nothing that would take any of it.)
        let comes_through_air = air && !sets && through_the_ground(-99_000.0);
        let red = if comes_through_air { sun_transmittance(&EARTH, pos, to, Quadrature::DEFAULT)[0] } else { 1.0 };
        // (So far from its middle are the corners of the triangle around it.)
        let corners = 2.62 * self.reach() + 1.0;
        match () {
            _ if self.most <= self.unseen => Fate::Faint,
            _ if beside > corners => Fate::Beside,
            _ if air && through_the_ground(15_000.0) => Fate::Set,
            // (What the corners know of the air is rough: 0.75 to 2.6 times as much comes through as here.)
            _ if self.most * red < self.unseen / 3.0 => Fate::Dimmed,
            _ if self.most * red > 2.0 * self.unseen && beside == 0.0 && !sets => Fate::Seen,
            _ => Fate::Hardly,
        }
    }

    /// The most pixels that it may take: those of the triangle around the circle in which there is any of its light, a pixel
    /// larger all around. The triangle has the shape of the one that covers the screen: a right angle and two equal sides.
    pub fn pixels_around(&self) -> f64 {
        (3.0 + 8f64.sqrt()) * (self.reach().max(0.0) + 1.0).powi(2)
    }
}

/// Lights for a picture, many of them close to where somebody begins to see one, on either side of that: at the edge of
/// the Earth, at the sides of the picture, as bright as the least that shows, and as white.
pub fn lights_at_every_limit(rng: &mut Rng, view: &View, output: OutputMode, count: usize) -> Vec<Point> {
    let size = [view.width as f64, view.height as f64];
    let on_the_ground = |[x, y]: [f64; 2]| ray_dips_below_ellipsoid(view.camera.pos, screen_ray(view, x, y));
    let anywhere = |rng: &mut Rng| size.map(|size| rng.range(0.0, size));
    let light = |n: usize| {
        let mut place = anywhere(rng);
        let tries = if n % 3 == 0 { 8 } else { 0 };
        let beyond = (0..tries).map(|_| anywhere(rng)).find(|other| on_the_ground(*other) != on_the_ground(place));
        if let Some(mut other) = beyond {
            // Between the two is the edge.
            for _ in 0..20 {
                let middle = [0.5 * (place[0] + other[0]), 0.5 * (place[1] + other[1])];
                *(if on_the_ground(middle) == on_the_ground(place) { &mut place } else { &mut other }) = middle;
            }
            place[1] += 4.0 * rng.range(-1.0, 1.0).powi(3);
        } else if n % 3 == 1 {
            let (side, far) = (n / 3 % 2, rng.range(-10.0, 150.0));
            place[side] = if n / 6 % 2 == 0 { -far } else { size[side] + far };
        }
        let most = match n / 12 % 3 {
            0 => unseen(output) * 10f64.powf(rng.range(-0.5, 1.0)),
            1 => rng.range(0.9, 1.2),
            _ => 10f64.powf(rng.range(-4.0, 3.5)),
        };
        Point::with(view, (place[0], place[1]), most, [100; 3]).on(output)
    };
    (0..count).map(light).collect()
}

/// How many pixels the lights of a frame take: how many get anything from all its draws but the first, which is that
/// of the globe. The picture does not say so: there a light shows what the globe shows, and itself.
pub fn pixels_for_lights(engine: &mut Engine, frame: &Frame) -> usize {
    let mut lights = Frame::new();
    lights.target = frame.target;
    lights.clear_color = [0.0; 4];
    for packet in &frame.packets()[1..] {
        lights.push(*packet).expect("as many as there were");
    }
    engine.render(&lights).expect("render");
    // (All that is drawn is opaque. What is not has no alpha, and in a float target less than none.)
    let drawn = |pixel: &&[u8]| match frame.target.output {
        OutputMode::LinearHdr => crate::light_of([pixel[6], pixel[7]]) > 0.0,
        _ => pixel[3] >> 6 > 0,
    };
    let bytes = engine.pixels().len() / (frame.target.width * frame.target.height) as usize;
    engine.pixels().chunks_exact(bytes).filter(drawn).count()
}

/// The same frame, but nobody has told the GPU of the glare of the Moon: that is in the last 16 of its 128 bytes for the
/// globe (docs/parts/moon.md).
pub fn without_the_moons_glare(frame: &Frame) -> Frame {
    const MANY: &str = "as many as there were";
    let mut other = Frame::new();
    (other.target, other.clear_color, other.land, other.names) = (frame.target, frame.clear_color, frame.land, frame.names);
    (other.relief, other.turned) = (frame.relief, frame.turned);
    for (n, mut packet) in frame.packets().iter().copied().enumerate() {
        if n == 0 {
            assert_eq!(packet.push_len, 128, "there is nobody to tell");
            packet.push[112..128].fill(0);
        }
        other.push(packet).expect(MANY);
    }
    for layer in Layer::ALL {
        frame.tiles_of(layer).iter().for_each(|tile| other.push_tile_of(layer, *tile).expect(MANY));
    }
    for line in Line::ALL {
        frame.lines_of(line).iter().for_each(|tile| other.push_line(line, *tile).expect(MANY));
    }
    frame.drawn_names().iter().for_each(|name| other.push_name(*name).expect(MANY));
    other
}

/// The least and the greatest that a glare may have of a colour, for a light of so many times white (`bright`) of which so much comes
/// through the air (`exact`), if the engine may be off by such a part of that (`most`), in every colour to the same side. `strong`
/// is how strong the glare is if exactly that comes: red says so.
///
/// (These are the bounds that there were while a glare looked as bright as it is strong. Then they followed by themselves from how
/// much comes: a tenth more of a colour was a tenth more of it in the glare, and more of a light that is little more than white. As
/// it is now, what the air does wrong is hardly seen in how bright the glare is. That is no reason to allow more of it. So the
/// glare is taken as it should look, and as large a part of that is allowed as before.)
pub fn glare_between(exact: [f64; 3], most: [f64; 3], colour: usize, bright: f64, strong: f64) -> (f64, f64) {
    let shown = |way: f64| {
        let comes = |c: usize| exact[c] * (1.0 + way * most[c]);
        let over_white = |red: f64| (bright * red - 1.0).max(0.0);
        let share = if strong > 0.0 { over_white(comes(0)) / over_white(exact[0]) } else { 0.0 };
        comes(colour) / comes(0) * without_what_nobody_misses(share * seems(strong))
    };
    (shown(-1.0), shown(1.0))
}

pub fn pixels((width, height): (u32, u32)) -> impl Iterator<Item = (u32, u32)> {
    (0..height).flat_map(move |y| (0..width).map(move |x| (x, y)))
}

/// Where the axes of the sky point in ECEF at a time: to where the sun was when spring began in the year
/// 2000, a quarter further along the equator of that year, and to its pole.
pub struct Heaven([DVec3; 3]);

impl Heaven {
    /// With every term of how the Earth's axis goes round that J. Lieske and others found (1977), by the
    /// formulas of J. Meeus (*Astronomical Algorithms*, chapter 21), and by the sidereal time that the
    /// International Astronomical Union had from 1982 on.
    pub fn at(unix: f64) -> Self {
        let days = unix / 86_400.0 - 10_957.5; // since 2000 January 1, 12h
        let t = days / 36_525.0;
        let turn = |[once, twice, thrice]: [f64; 3]| (t * (once + t * (twice + t * thrice)) / 3600.0).to_radians();
        let [zeta, z, theta] =
            [[2306.2181, 0.301_88, 0.017_998], [2306.2181, 1.094_68, 0.018_203], [2004.3109, -0.426_65, -0.041_833]].map(turn);
        let clock = (280.460_618_37 + 360.985_647_366_29 * days + 0.000_387_933 * t * t).rem_euclid(360.0).to_radians();
        let there = |ascension: f64, declination: f64| {
            let [(sin_a, cos_a), (sin_d, cos_d), (sin, cos)] = [ascension + zeta, declination, theta].map(f64::sin_cos);
            let (a, b, c) = (cos_d * sin_a, cos * cos_d * cos_a - sin * sin_d, sin * cos_d * cos_a + cos * sin_d);
            let (east, across) = (a.atan2(b) + z - clock, a.hypot(b));
            DVec3::new(across * east.cos(), across * east.sin(), c)
        };
        Self([there(0.0, 0.0), there(0.5 * PI, 0.0), there(0.0, 0.5 * PI)])
    }

    pub fn to_ecef(&self, direction: DVec3) -> DVec3 {
        self.0[0] * direction.x + self.0[1] * direction.y + self.0[2] * direction.z
    }

    pub fn from_ecef(&self, direction: DVec3) -> DVec3 {
        DVec3::new(self.0[0].dot(direction), self.0[1].dot(direction), self.0[2].dot(direction))
    }
}

/// The stars that ship, read as an application reads them.
pub fn shipped() -> &'static Stars {
    static STARS: OnceLock<Stars> = OnceLock::new();
    STARS.get_or_init(|| {
        let file = shipped_star_file();
        let bytes = std::fs::read(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        atlas_gate::stars(&bytes, 1 << 20).expect("stars")
    })
}

pub fn shipped_star_file() -> PathBuf {
    source::root().join("assets/stars.lights")
}

/// What an engine is given of lights whose directions are by the equator of the year 2000.
pub fn stars_of(lights: &[Light]) -> Stars {
    let mut lights = lights.to_vec();
    lights.sort_by(|a, b| b.light.total_cmp(&a.light));
    Stars::new(lights.into_iter()).expect("stars")
}
