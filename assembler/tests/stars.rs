//! What becomes of a list's stars: where they are, how bright, of which colour, and which are one to the
//! eye. Held against the same worked out here in another way, and against published places, magnitudes
//! and colours. And that the stars that ship are those of the sky.
#![forbid(unsafe_code)]

use atlas_assembler::{stars, write_stars};
use atlas_geo::planets::Light;
use atlas_geo::stars::{Star, Stars};
use atlas_math::DVec3;

/// SplitMix64: the same numbers on every machine.
struct Random(u64);

impl Random {
    fn between(&mut self, least: f64, most: f64) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        least + (most - least) * ((z ^ z >> 31) >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The sun's colour, and its place is known.
fn star(place: [f64; 2], magnitude: f64) -> Star {
    Star { place, rough: false, magnitude, index: Some(0.656) }
}

/// The same, and nobody knows more than roughly where it is, or anything of its colour.
fn rough(place: [f64; 2], magnitude: f64) -> Star {
    Star { rough: true, index: None, ..star(place, magnitude) }
}

fn toward([ascension, declination]: [f64; 2]) -> DVec3 {
    let [(sin_a, cos_a), (sin_d, cos_d)] = [ascension, declination].map(|degrees| degrees.to_radians().sin_cos());
    DVec3::new(cos_d * cos_a, cos_d * sin_a, sin_d)
}

/// Seconds of arc.
fn apart(a: DVec3, b: DVec3) -> f64 {
    a.cross(b).length().atan2(a.dot(b)).to_degrees() * 3600.0
}

/// The sun has -26.74 (docs/parts/planets.md).
fn light_of(magnitude: f64) -> f64 {
    10f64.powf(-0.4 * (magnitude + 26.74))
}

fn magnitude(light: &Light) -> f64 {
    -2.5 * light.light.log10() - 26.74
}

/// The one that is closest to there, and how far away it is.
fn closest(lights: &[Light], place: [f64; 2]) -> (Light, f64) {
    let off = |light: &Light| apart(light.direction, toward(place));
    let light = lights.iter().min_by(|a, b| off(a).total_cmp(&off(b))).unwrap();
    (*light, off(light))
}

/// So many that no two of them are closer than nine degrees.
fn apart_from_each_other(r: &mut Random) -> Vec<Star> {
    let mut stars = Vec::new();
    for ring in 0..10 {
        let up = ring as f64 * 16.0 - 72.0;
        let count = (22.0 * up.to_radians().cos()) as usize;
        for n in 0..count {
            let place = [(n as f64 + r.between(0.0, 0.3)) * 360.0 / count as f64, up + r.between(0.0, 3.0)];
            let index = if r.between(0.0, 1.0) < 0.9 { Some(r.between(-0.3, 2.0)) } else { None };
            stars.push(Star { place, rough: r.between(0.0, 1.0) < 0.1, magnitude: r.between(-1.5, 8.0), index });
        }
    }
    stars
}

/// Each is where the list has it, as bright as its magnitude says, and they are in the order of their
/// light.
#[test]
fn e2e_stars_are_what_the_list_says() {
    let list = apart_from_each_other(&mut Random(61));
    let made = stars(&list);
    assert_eq!((made.len(), list.len() > 100), (list.len(), true));
    assert!(made.windows(2).all(|two| two[0].light >= two[1].light), "not in the order of their light");
    for star in &list {
        let (found, off) = closest(&made, star.place);
        assert!(off < 1.0e-6 && (found.light / light_of(star.magnitude) - 1.0).abs() < 1.0e-9, "{star:?} is {off}\" off, {found:?}");
    }
    assert_eq!(stars(&[]), []);
}

/// Some fraction of white light, linear BT.709, that so many stars of each kind on the main sequence
/// have: made of model spectra of their atmospheres, not of glowing bodies. From J.-V. Harre and
/// R. Heller, *Digital color codes of stars* (2021), table 5, <https://arxiv.org/abs/2101.06254>. Their
/// colour index B - V comes from the table of M. Pecaut and E. Mamajek (2013),
/// <https://www.pas.rochester.edu/~emamajek/EEM_dwarf_UBVIJHK_colors_Teff.txt>.
const PUBLISHED: [(&str, f64, [f64; 3]); 8] = [
    ("B5V", -0.156, [0.414, 0.536, 1.0]),
    ("A0V", 0.000, [0.490, 0.601, 1.0]),
    ("F0V", 0.295, [0.725, 0.773, 1.0]),
    ("F5V", 0.440, [0.869, 0.871, 1.0]),
    ("G2V", 0.650, [1.0, 0.931, 0.905]),
    ("K0V", 0.816, [1.0, 0.872, 0.753]),
    ("K5V", 1.150, [1.0, 0.696, 0.470]),
    ("M0V", 1.420, [1.0, 0.636, 0.354]),
];

/// The colours of stars with these colour indexes.
fn colors(indexes: &[Option<f64>]) -> Vec<[f64; 3]> {
    // (Each half a degree from the next, and fainter: so they stay in this order.)
    let one = |(n, index): (usize, &Option<f64>)| Star { index: *index, ..star([0.5 * n as f64, 0.0], 0.01 * n as f64) };
    let list: Vec<Star> = indexes.iter().enumerate().map(one).collect();
    let made = stars(&list);
    assert_eq!(made.len(), list.len());
    made.iter().map(|light| light.color.map(|part| part as f64 / 100.0)).collect()
}

fn color(index: Option<f64>) -> [f64; 3] {
    colors(&[index])[0]
}

fn luminance([red, green, blue]: [f64; 3]) -> f64 {
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

/// A star's colour is that of its kind, against sunlight, and takes nothing from its brightness.
#[test]
fn e2e_stars_have_the_colours_of_their_kind() {
    // Sunlight is white here: the sun is one of these, a G2V.
    let sun = PUBLISHED[4].2;
    let shown = colors(&PUBLISHED.map(|(_, index, _)| Some(index)));
    for ((kind, _, published), color) in PUBLISHED.into_iter().zip(shown) {
        let against: [f64; 3] = core::array::from_fn(|c| published[c] / sun[c]);
        let expected = against.map(|part| part / luminance(against));
        println!("{kind}: {color:.2?}, published {expected:.2?}");
        let most = [0.10, 0.02, 0.23];
        for c in 0..3 {
            assert!((color[c] / expected[c] - 1.0).abs() < most[c], "{kind}: {color:?}, not {expected:.3?}");
        }
    }
    assert_eq!([color(None), color(Some(0.656))], [[1.0; 3]; 2], "sunlight, and what nobody has said");
    // The larger the index the redder it is, up to the coldest that there are, and it is as bright as
    // before.
    let all = colors(&(-50..600).map(|step| Some(0.01 * f64::from(step))).collect::<Vec<_>>());
    let mut before = [0.0, 0.0, 9.0];
    for (n, color) in all.iter().enumerate() {
        assert!(color[0] >= before[0] && color[2] <= before[2], "{n}: {color:?} after {before:?}");
        assert!((luminance(*color) - 1.0).abs() < 0.0051, "{n}: {color:?} is {:.4} times as bright", luminance(*color));
        before = *color;
    }
    assert!(before[2] < 0.1 && all[0][2] > 2.2, "from {:?} to {before:?}", all[0]);
}

/// Two that are closer than a minute of arc are one, as bright as both, where both are.
#[test]
fn e2e_stars_that_nobody_tells_apart_are_one() {
    let [far, near] = [61.0, 59.0].map(|seconds| seconds / 3600.0);
    let warm = Star { index: Some(1.42), ..star([100.0, 50.0], 1.0) };
    let there = |up: f64| Star { index: Some(-0.156), ..star([100.0, 50.0 + up], 2.0) };
    assert_eq!(stars(&[warm, there(far)]).len(), 2);
    let (a, b) = (light_of(1.0), light_of(2.0));
    for list in [[warm, there(near)], [there(near), warm]] {
        let one = stars(&list);
        assert_eq!(one.len(), 1);
        assert!((one[0].light / (a + b) - 1.0).abs() < 1.0e-9, "{one:?}");
        assert!(apart(one[0].direction, toward([100.0, 50.0 + near * b / (a + b)])) < 0.001, "{one:?}");
        let [warm, cold] = [color(Some(1.42)), color(Some(-0.156))];
        for c in 0..3 {
            let mixed = (warm[c] * a + cold[c] * b) / (a + b);
            assert!((one[0].color[c] as f64 / 100.0 - mixed).abs() < 0.0101, "{one:?}, not {mixed:.3}");
        }
    }
    // Three of them: the light of each counts, for how bright they are and for their colour.
    let third = Star { place: [100.0, 50.0 - near / 3.0], ..there(near) };
    let three = stars(&[warm, there(near / 3.0), third]);
    let all = a + 2.0 * b;
    assert!(three.len() == 1 && (three[0].light / all - 1.0).abs() < 1.0e-9, "{three:?}");
    let [warm_one, cold] = [color(Some(1.42)), color(Some(-0.156))];
    for c in 0..3 {
        let mixed = (warm_one[c] * a + cold[c] * 2.0 * b) / all;
        assert!((three[0].color[c] as f64 / 100.0 - mixed).abs() < 0.0101, "{three:?}, not {mixed:.3}");
    }
    // The colour of one of them alone says what both have.
    let of_one = stars(&[warm, Star { index: None, ..there(near) }])[0].color;
    assert_eq!(of_one.map(|part| part as f64 / 100.0), color(Some(1.42)));
    // Of three in a row the one in the middle is close to both of the others. It is the brightest, so all are one, in
    // whatever order the list has them.
    let row = |seconds: f64, magnitude: f64| star([100.0, 50.0 + seconds / 3600.0], magnitude);
    for list in [[row(0.0, 5.0), row(110.0, 5.0), row(55.0, 1.0)], [row(55.0, 1.0), row(0.0, 5.0), row(110.0, 5.0)]] {
        assert_eq!(stars(&list).len(), 1, "{list:?}");
    }
    // Across the place where right ascension begins again, and around the pole.
    let around = [star([359.999, 0.0], 1.0), star([0.001, 0.0], 2.0), star([0.0, 89.995], 3.0), star([180.0, 89.995], 4.0)];
    assert_eq!(stars(&around).len(), 2);
}

/// What is known only roughly gives its light to the star that is closest, if one is within five minutes
/// of arc, and takes nothing from what is known of that one.
#[test]
fn e2e_a_star_somewhere_there_is_a_half_of_the_one_that_is_there() {
    let up = |minutes: f64| [200.0, -30.0 + minutes / 60.0];
    let (a, b) = (light_of(4.0), light_of(3.0));
    let known = Star { index: Some(1.42), ..star(up(0.0), 4.0) };
    // (Even if there is more of its light.)
    for list in [[known, rough(up(4.9), 3.0)], [rough(up(-4.9), 3.0), known]] {
        let one = stars(&list);
        assert_eq!(one.len(), 1);
        assert!((one[0].light / (a + b) - 1.0).abs() < 1.0e-9 && apart(one[0].direction, toward(up(0.0))) < 1.0e-6, "{one:?}");
        assert_eq!(one[0].color.map(|part| part as f64 / 100.0), color(Some(1.42)));
    }
    assert_eq!(stars(&[known, rough(up(5.1), 3.0)]).len(), 2);
    // Two that are known, and one between them: of these the closer one has it, and they stay two.
    for (minutes, lights) in [(1.4, [a + b, a]), (1.6, [a, a + b])] {
        let two = stars(&[known, rough(up(minutes), 3.0), star(up(3.0), 4.0)]);
        assert_eq!(two.len(), 2, "{minutes}");
        for (place, light) in [up(0.0), up(3.0)].into_iter().zip(lights) {
            let (found, off) = closest(&two, place);
            assert!(off < 1.0e-6 && (found.light / light - 1.0).abs() < 1.0e-9, "{minutes}: {found:?}");
        }
    }
    // Two halves that are known no better are one between them.
    let one = stars(&[rough(up(0.0), 3.0), rough(up(1.0), 3.0)]);
    assert!(one.len() == 1 && apart(one[0].direction, toward(up(0.5))) < 0.01 && one[0].color == [100; 3], "{one:?}");
}

/// The file has them as exactly as its steps are: a few tenths of a second of arc, hundredths of a
/// magnitude, and a few hundredths of colour.
#[test]
fn e2e_what_is_written_of_stars_is_what_is_read() {
    let mut r = Random(4);
    // (One in forty is bright, or they would have more light than a sky may.)
    let list: Vec<Star> = (0..2000)
        .map(|n| {
            let place = [r.between(0.0, 360.0), r.between(-1.0, 1.0).asin().to_degrees()];
            let magnitude = if n % 40 == 0 { r.between(-1.9, 2.0) } else { r.between(2.0, 8.2) };
            Star { place, rough: false, magnitude, index: Some(r.between(-0.3, 5.0)) }
        })
        .collect();
    let made = stars(&list);
    let file = write_stars(&made).unwrap();
    assert_eq!(file.len(), 16 + 8 * made.len());
    let read = all(&atlas_gate::stars(&file, 16 * made.len()).unwrap());
    assert_eq!(read.len(), made.len());
    let mut worst = [0.0f64; 5];
    for (made, read) in made.iter().zip(&read) {
        // (Many have the same magnitude to a hundredth, but those keep their order.)
        let colors = [0, 1, 2].map(|c| (made.color[c] as f64 - read.color[c] as f64).abs());
        let off = [apart(made.direction, read.direction), (magnitude(made) - magnitude(read)).abs(), colors[0], colors[1], colors[2]];
        worst = core::array::from_fn(|n| worst[n].max(off[n]));
    }
    println!("off by {worst:.3?}");
    assert!(worst[0] < 0.24 && worst[1] < 0.00501 && worst[2] <= 3.0 && worst[3] <= 2.0 && worst[4] <= 2.0, "{worst:?}");

    // The poles, where right ascension begins, and what is brighter or fainter than there is room for.
    let ends = [star([0.0, 90.0], 1.0), star([0.0, -90.0], 1.0), star([359.999_99, 0.0], 1.0), star([180.0, 0.0], 1.0)];
    let read = all(&atlas_gate::stars(&write_stars(&stars(&ends)).unwrap(), 64).unwrap());
    assert!(ends.iter().all(|star| closest(&read, star.place).1 < 0.4), "{read:?}");
    for (magnitude, fits) in [(-2.0, true), (-2.1, false), (8.23, true), (8.3, false), (f64::NAN, false)] {
        assert_eq!(write_stars(&stars(&[star([10.0, 0.0], magnitude)])).is_ok(), fits, "{magnitude}");
    }
}

fn all(stars: &Stars) -> Vec<Light> {
    (0..stars.count()).map(|n| stars.light(n)).collect()
}

/// The brightest stars of the Hipparcos catalogue: V and B - V as the European Space Agency lists them,
/// that of double stars for both together (<https://www.cosmos.esa.int/web/hipparcos/brightest>). Their
/// places in hours, minutes, degrees and minutes, for 2000, from A. Fraknoi and others, *Astronomy 2e*
/// (<https://openstax.org/books/astronomy-2e/pages/j-the-brightest-twenty-stars>), and the last five
/// from their pages in Wikipedia.
#[rustfmt::skip]
const BRIGHTEST: [(&str, [f64; 4], f64, f64); 25] = [
    ("Sirius", [6.0, 45.2, -16.0, 43.0], -1.44, 0.01),
    ("Canopus", [6.0, 24.0, -52.0, 42.0], -0.62, 0.16),
    ("Alpha Centauri", [14.0, 39.7, -60.0, 50.0], -0.28, 0.71),
    ("Arcturus", [14.0, 15.7, 19.0, 11.0], -0.05, 1.24),
    ("Vega", [18.0, 36.9, 38.0, 47.0], 0.03, 0.00),
    ("Capella", [5.0, 16.7, 46.0, 0.0], 0.08, 0.80),
    ("Rigel", [5.0, 14.5, -8.0, 12.0], 0.18, -0.03),
    ("Procyon", [7.0, 39.3, 5.0, 14.0], 0.40, 0.43),
    ("Achernar", [1.0, 37.7, -57.0, 14.0], 0.45, -0.16),
    ("Betelgeuse", [5.0, 55.2, 7.0, 24.0], 0.45, 1.85), // (1.50 there, 1.85 on its page in Wikipedia)
    ("Beta Centauri", [14.0, 3.8, -60.0, 22.0], 0.61, -0.23),
    ("Altair", [19.0, 50.8, 8.0, 52.0], 0.76, 0.22),
    ("Acrux", [12.0, 26.6, -63.0, 6.0], 0.77, -0.24),
    ("Aldebaran", [4.0, 35.9, 16.0, 31.0], 0.87, 1.54),
    ("Spica", [13.0, 25.2, -11.0, 10.0], 0.98, -0.24),
    ("Antares", [16.0, 29.4, -26.0, 26.0], 1.06, 1.86),
    ("Pollux", [7.0, 45.3, 28.0, 2.0], 1.16, 0.99),
    ("Fomalhaut", [22.0, 57.6, -29.0, 37.0], 1.17, 0.14),
    ("Beta Crucis", [12.0, 47.7, -59.0, 41.0], 1.25, -0.24),
    ("Deneb", [20.0, 41.4, 45.0, 17.0], 1.25, 0.09),
    ("Regulus", [10.0, 8.4, 11.0, 58.0], 1.36, -0.09),
    ("Adhara", [6.0, 58.6, -28.0, 58.3], 1.50, -0.21),
    ("Castor", [7.0, 34.6, 31.0, 53.3], 1.58, 0.03),
    ("Gacrux", [12.0, 31.2, -57.0, 6.8], 1.59, 1.60),
    ("Shaula", [17.0, 33.6, -37.0, 6.2], 1.62, -0.23),
];

/// Double stars that the list has in two halves: where they are, and how bright both are together, as
/// their pages in Wikipedia have it (Gamma Virginis, Psi Velorum, 70 Ophiuchi, Zeta Aquarii, Mizar,
/// Delta Equulei).
const DOUBLE: [([f64; 4], f64); 6] = [
    ([12.0, 41.66, -1.0, 26.96], 2.74),
    ([9.0, 30.7, -40.0, 28.0], 3.58),
    ([18.0, 5.455, 2.0, 29.0], 4.02),
    ([22.0, 28.83, -0.0, 1.2], 3.65),
    ([13.0, 23.93, 54.0, 55.52], 2.04),
    ([21.0, 14.48, 10.0, 0.42], 4.47),
];

/// Four constellations: right ascension in hours, minutes and seconds, declination in degrees, minutes
/// and seconds, by the equator of 2000 and where the stars were in 1991, when Hipparcos measured them. As
/// Wikipedia's lists of the stars in Orion, Ursa Major, Crux and Cassiopeia have them.
#[rustfmt::skip]
const CONSTELLATIONS: [(&str, [f64; 6]); 26] = [
    ("Betelgeuse", [5.0, 55.0, 10.29, 7.0, 24.0, 25.3]), ("Rigel", [5.0, 14.0, 32.27, -8.0, 12.0, 5.9]),
    ("Bellatrix", [5.0, 25.0, 7.87, 6.0, 20.0, 59.0]), ("Mintaka", [5.0, 32.0, 0.40, -0.0, 17.0, 56.7]),
    ("Alnilam", [5.0, 36.0, 12.81, -1.0, 12.0, 6.9]), ("Alnitak", [5.0, 40.0, 45.52, -1.0, 56.0, 33.3]),
    ("Saiph", [5.0, 47.0, 45.39, -9.0, 40.0, 10.6]), ("Iota Orionis", [5.0, 35.0, 25.98, -5.0, 54.0, 35.6]),
    ("Meissa", [5.0, 35.0, 8.28, 9.0, 56.0, 3.0]),
    ("Dubhe", [11.0, 3.0, 43.84, 61.0, 45.0, 4.0]), ("Merak", [11.0, 1.0, 50.39, 56.0, 22.0, 56.4]),
    ("Phecda", [11.0, 53.0, 49.74, 53.0, 41.0, 41.0]), ("Megrez", [12.0, 15.0, 25.45, 57.0, 1.0, 57.4]),
    ("Alioth", [12.0, 54.0, 1.63, 55.0, 57.0, 35.4]), ("Mizar", [13.0, 23.0, 55.54, 54.0, 55.0, 31.3]),
    ("Alkaid", [13.0, 47.0, 32.55, 49.0, 18.0, 47.9]),
    ("Acrux", [12.0, 26.0, 35.94, -63.0, 5.0, 56.6]), ("Mimosa", [12.0, 47.0, 43.32, -59.0, 41.0, 19.4]),
    ("Gacrux", [12.0, 31.0, 9.93, -57.0, 6.0, 45.2]), ("Delta Crucis", [12.0, 15.0, 8.76, -58.0, 44.0, 56.0]),
    ("Epsilon Crucis", [12.0, 21.0, 21.81, -60.0, 24.0, 4.9]),
    ("Schedar", [0.0, 40.0, 30.39, 56.0, 32.0, 14.7]), ("Caph", [0.0, 9.0, 10.09, 59.0, 9.0, 0.8]),
    ("Gamma Cassiopeiae", [0.0, 56.0, 42.50, 60.0, 43.0, 0.3]), ("Ruchbah", [1.0, 25.0, 48.60, 60.0, 14.0, 7.5]),
    ("Segin", [1.0, 54.0, 23.68, 63.0, 40.0, 12.5]),
];

/// How many stars are brighter than each magnitude from 1 to 6, as the Sunspot Solar Observatory counted
/// them (<https://en.wikipedia.org/wiki/Apparent_magnitude>).
const BRIGHTER: [f64; 6] = [15.0, 48.0, 171.0, 513.0, 1602.0, 4800.0];

/// The stars that ship, against what others have published: each of the brightest in its place, as bright
/// and of the colour that it has, with the halves of double stars together; constellations that everybody
/// knows; and as many as there are.
#[test]
fn e2e_the_stars_that_ship_are_those_of_the_sky() {
    let file = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/stars.lights")).unwrap();
    let shipped = all(&atlas_gate::stars(&file, 16 * 10_000).unwrap());
    // In degrees. (The sign is that of the degrees, also if there are none.)
    let place = |[hours, minutes, degrees, more]: [f64; 4]| [15.0 * (hours + minutes / 60.0), degrees + (more / 60.0).copysign(degrees)];

    let expected = colors(&BRIGHTEST.map(|(_, _, _, index)| Some(index)));
    for ((n, (name, at, v, _)), expected) in BRIGHTEST.into_iter().enumerate().zip(expected) {
        let (star, off) = closest(&shipped, place(at));
        assert!(off < 80.0, "{name} is {off:.0}\" from where it should be");
        assert!((magnitude(&star) - v).abs() < 0.06, "{name} has {:.2}, not {v}", magnitude(&star));
        // None that is brighter is missing here.
        let brighter = shipped.iter().filter(|other| other.light > 1.000_001 * star.light).count();
        assert!(brighter.abs_diff(n) <= 2, "{name} is number {brighter} of all, not {n}");
        // (By what glows with this colour index. The list and the agency's differ by up to 0.05 in it, and the
        // file has its steps.)
        let off: [f64; 3] = core::array::from_fn(|c| (star.color[c] as f64 / 100.0 - expected[c]).abs());
        assert!(off[0] < 0.05 && off[1] < 0.03 && off[2] < 0.08, "{name}: {:?}, not {expected:?}", star.color);
    }
    for (at, v) in DOUBLE {
        let (star, off) = closest(&shipped, place(at));
        // (If neither half has a place that is known better, it may be five minutes off.)
        assert!(off < 300.0 && (magnitude(&star) - v).abs() < 0.04, "{at:?}: {:.2} at {off:.0}\", not {v}", magnitude(&star));
    }
    for (name, [hours, minutes, seconds, degrees, more, still]) in CONSTELLATIONS {
        let (_, off) = closest(&shipped, place([hours, minutes + seconds / 60.0, degrees, more + still / 60.0]));
        // (Caph is the fastest of them: 0.55\" in a year, and it has had nine.)
        assert!(off < 5.5, "{name} is {off:.1}\" from where it should be");
    }
    for (n, published) in BRIGHTER.into_iter().enumerate() {
        let count = shipped.iter().filter(|star| magnitude(star) < n as f64 + 0.999).count();
        assert!((count as f64 / published - 1.0).abs() < 0.04, "{count} are brighter than {}, not {published}", n + 1);
    }
}
