//! What a list says about stars, as what eyes see of them (`docs/parts/stars.md`).

use atlas_geo::planets::{Light, light_of};
use atlas_geo::stars::{Star, toward};
use atlas_math::DVec3;

/// Eyes do not tell stars apart that are closer to each other than this, in seconds of arc.
const ONE_TO_THE_EYE: f64 = 60.0;
/// A star may be so far from where it is said to be roughly: half a hundredth of an hour in right
/// ascension, half a hundredth of a degree in declination, and what its other half is away.
const ROUGHLY: f64 = 300.0;
/// The sun: its colour index B - V, and how hot it is, in kelvin.
const SUN: (f64, f64) = (0.656, 5772.0);

/// Stars as eyes see them, the brightest first. Those that eyes do not tell apart are one, as bright as
/// they are together. So is one that is known only roughly to be where another one is. Directions are by
/// the Earth's equator of the year 2000.
pub fn stars(list: &[Star]) -> Vec<Light> {
    let glowing = glowing();
    // Those that are known well come first, and of these the brightest.
    let mut list: Vec<&Star> = list.iter().collect();
    list.sort_by(|a, b| a.rough.cmp(&b.rough).then(a.magnitude.total_cmp(&b.magnitude)));
    let mut seen: Vec<Seen> = Vec::new();
    // (There are a few thousand. It takes no cleverness to find those that are close.)
    for star in list {
        let one = Seen::of(star, &glowing);
        let near = (if star.rough { ROUGHLY } else { ONE_TO_THE_EYE } / 3600.0).to_radians().cos();
        let nearness = |other: &Seen| other.direction.dot(one.direction);
        match seen.iter_mut().filter(|other| nearness(other) > near).max_by(|a, b| nearness(a).total_cmp(&nearness(b))) {
            Some(other) => other.add(&one),
            None => seen.push(one),
        }
    }
    seen.sort_by(|a, b| b.light.total_cmp(&a.light));
    seen.iter().map(Seen::light).collect()
}

struct Seen {
    direction: DVec3,
    rough: bool,
    /// As a part of the sun's.
    light: f64,
    /// Red, green and blue in the light of which the colour is known, as a part of what there is in as
    /// much sunlight; and how much light that is.
    color: [f64; 3],
    colored: f64,
}

impl Seen {
    fn of(star: &Star, glowing: &[Glow]) -> Self {
        let light = light_of(star.magnitude);
        let (color, colored) = star.index.map_or(([1.0; 3], 0.0), |index| (color(index, glowing), light));
        Self { direction: toward(star.place), rough: star.rough, light, color, colored }
    }

    /// Another one that is so close that they are one.
    fn add(&mut self, other: &Self) {
        let mix = |here: f64, there: f64| if there > 0.0 { there / (here + there) } else { 0.0 };
        // (Its place says nothing if it is not known as well.)
        if other.rough == self.rough {
            let share = mix(self.light, other.light);
            self.direction = (self.direction * (1.0 - share) + other.direction * share).normalize();
        }
        let share = mix(self.colored, other.colored);
        self.color = core::array::from_fn(|n| self.color[n] * (1.0 - share) + other.color[n] * share);
        self.light += other.light;
        self.colored += other.colored;
    }

    fn light(&self) -> Light {
        Light { direction: self.direction, light: self.light, color: self.color.map(|part| (100.0 * part).round() as u8) }
    }
}

/// A body that glows: its colour index B - V, and red, green and blue (linear BT.709) in its light, as
/// a part of what there is in as much sunlight.
struct Glow {
    index: f64,
    color: [f64; 3],
}

/// Such bodies from 2,000 K on, which is as cold as stars are, up to 100,000 K, where being hotter does not
/// make them bluer. Each is 1% hotter than the one before.
///
/// Their spectra are Planck's. The filters B and V are bells around 442 and 551 nanometres, and what
/// red, green and blue are comes from the fits of C. Wyman, P. Sloan and P. Shirley (2013) to the
/// colour matching functions of 1931.
fn glowing() -> Vec<Glow> {
    let glow = |nm: f64, kelvin: f64| nm.powi(-5) / ((1.438_777e7 / (nm * kelvin)).exp() - 1.0);
    let bell =
        |nm: f64, middle: f64, below: f64, above: f64| (-0.5 * ((nm - middle) * if nm < middle { below } else { above }).powi(2)).exp();
    let seen = |kelvin: f64| {
        let (mut filters, mut xyz) = ([0.0; 2], [0.0; 3]);
        for nm in (350..780).map(f64::from) {
            let here = glow(nm, kelvin);
            // (Filters count photons, of which the light of a longer wave has more.)
            filters[0] += here * nm * bell(nm, 442.0, 1.0 / 40.0, 1.0 / 40.0);
            filters[1] += here * nm * bell(nm, 551.0, 1.0 / 37.4, 1.0 / 37.4);
            let x = [(0.362, 442.0, 0.0624, 0.0374), (1.056, 599.8, 0.0264, 0.0323), (-0.065, 501.1, 0.0490, 0.0382)];
            let y = [(0.821, 568.8, 0.0213, 0.0247), (0.286, 530.9, 0.0613, 0.0322)];
            let z = [(1.217, 437.0, 0.0845, 0.0278), (0.681, 459.0, 0.0385, 0.0725)];
            for (sum, bells) in xyz.iter_mut().zip([&x[..], &y, &z]) {
                *sum += here * bells.iter().map(|(much, middle, below, above)| much * bell(nm, *middle, *below, *above)).sum::<f64>();
            }
        }
        let [x, y, z] = xyz;
        let rgb = [3.2406 * x - 1.5372 * y - 0.4986 * z, -0.9689 * x + 1.8758 * y + 0.0415 * z, 0.0557 * x - 0.2040 * y + 1.0570 * z];
        (-2.5 * (filters[0] / filters[1]).log10(), rgb)
    };
    let sun = seen(SUN.1);
    let hot = (0..).map(|n| 2000.0 * 1.01f64.powi(n)).take_while(|kelvin| *kelvin < 100_000.0);
    let glow = |kelvin: f64| {
        let (index, rgb) = seen(kelvin);
        let color: [f64; 3] = core::array::from_fn(|n| rgb[n] / sun.1[n]);
        let bright = 0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2];
        Glow { index: index - sun.0 + SUN.0, color: color.map(|part| part / bright) }
    };
    hot.map(glow).collect()
}

/// The colour of what glows and has this colour index, or the closest one there is.
fn color(index: f64, glowing: &[Glow]) -> [f64; 3] {
    // The hotter the bluer.
    let after = glowing.partition_point(|glow| glow.index > index).clamp(1, glowing.len() - 1);
    let (colder, hotter) = (&glowing[after - 1], &glowing[after]);
    let share = ((colder.index - index) / (colder.index - hotter.index)).clamp(0.0, 1.0);
    core::array::from_fn(|n| colder.color[n] * (1.0 - share) + hotter.color[n] * share)
}
