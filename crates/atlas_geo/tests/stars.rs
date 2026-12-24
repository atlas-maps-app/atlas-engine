//! How the sky is turned: against a published example, and against all that is known of how the Earth's
//! axis goes round. And what may be a star.
#![forbid(unsafe_code)]

use atlas_geo::planets::{Light, light_of};
use atlas_geo::stars::{MAX_STARS, Stars, to_ecef};
use atlas_math::DVec3;

/// SplitMix64: the same numbers on every machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }
    fn between(&mut self, least: f64, most: f64) -> f64 {
        least + (most - least) * (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Days since 2000 January 1, 12h.
fn days(unix: f64) -> f64 {
    unix / 86_400.0 - 10_957.5
}

fn toward([ascension, declination]: [f64; 2]) -> DVec3 {
    let [(sin_a, cos_a), (sin_d, cos_d)] = [ascension, declination].map(f64::sin_cos);
    DVec3::new(cos_d * cos_a, cos_d * sin_a, sin_d)
}

/// Where a star that stands there by the equator of the year 2000 stands by that of the date (right
/// ascension and declination in radians). With every term that J. Lieske and others found (1977), by
/// the formulas of J. Meeus (*Astronomical Algorithms*, chapter 21).
fn of_date([ascension, declination]: [f64; 2], unix: f64) -> [f64; 2] {
    let t = days(unix) / 36_525.0;
    let turn = |[once, twice, thrice]: [f64; 3]| (t * (once + t * (twice + t * thrice)) / 3600.0).to_radians();
    let [zeta, z, theta] =
        [[2306.2181, 0.301_88, 0.017_998], [2306.2181, 1.094_68, 0.018_203], [2004.3109, -0.426_65, -0.041_833]].map(turn);
    let [(sin_a, cos_a), (sin_d, cos_d), (sin, cos)] = [ascension + zeta, declination, theta].map(f64::sin_cos);
    let (a, b, c) = (cos_d * sin_a, cos * cos_d * cos_a - sin * sin_d, sin * cos_d * cos_a + cos * sin_d);
    [a.atan2(b) + z, c.asin()]
}

/// How far the Earth has turned under the equinox of the date, as the International Astronomical Union
/// had it from 1982 on.
fn sidereal(unix: f64) -> f64 {
    let t = days(unix) / 36_525.0;
    (280.460_618_37 + 360.985_647_366_29 * days(unix) + 0.000_387_933 * t * t).rem_euclid(360.0).to_radians()
}

/// Seconds of arc.
fn apart(a: DVec3, b: DVec3) -> f64 {
    a.cross(b).length().atan2(a.dot(b)).to_degrees() * 3600.0
}

/// Theta Persei on 2028 November 13.19: example 21.b of J. Meeus, *Astronomical Algorithms*, as
/// <https://pymeeus.readthedocs.io/en/stable/examples/ex-Coordinates.html> has it.
#[test]
fn a_star_is_where_a_published_example_has_it() {
    let hours = |h: f64, m: f64, s: f64| (15.0 * (h + m / 60.0 + s / 3600.0)).to_radians();
    let degrees = |d: f64, m: f64, s: f64| (d + m / 60.0 + s / 3600.0).to_radians();
    let unix = (2_462_088.69 - 2_440_587.5) * 86_400.0;
    let years = days(unix) / 365.25;
    // Its own motion comes first.
    let star = [hours(2.0, 44.0, 11.986 + 0.034_25 * years), degrees(49.0, 13.0, 42.48 - 0.0895 * years)];
    let published = [hours(2.0, 46.0, 11.331), degrees(49.0, 20.0, 54.54)];
    let off = apart(toward(of_date(star, unix)), toward(published));
    assert!(off < 0.01, "the reference itself is {off:.3}\" off");
    let off = apart(to_ecef(unix).rotate(toward(star)), toward([published[0] - sidereal(unix), published[1]]));
    assert!(off < 0.05, "{off:.3}\" off");
}

/// Everywhere in the sky, and with every hour. (docs/parts/stars.md names the numbers.)
#[test]
fn the_sky_is_turned_as_the_earths_axis_goes() {
    let mut r = Random(1977);
    for (years, most) in [(50.0, 0.12), (100.0, 0.48)] {
        let mut worst = 0.0f64;
        for _ in 0..20_000 {
            let unix = 946_728_000.0 + r.between(-years, years) * 365.25 * 86_400.0;
            let star = [r.between(0.0, 360.0).to_radians(), r.between(-1.0, 1.0).asin()];
            let turn = to_ecef(unix);
            // A turn, and nothing else: its square is what a screen's density is made of.
            let square = turn.x * turn.x + turn.y * turn.y + turn.z * turn.z + turn.w * turn.w;
            assert!((square - 1.0).abs() < 1.0e-15, "{square}");
            let [ascension, declination] = of_date(star, unix);
            worst = worst.max(apart(turn.rotate(toward(star)), toward([ascension - sidereal(unix), declination])));
        }
        println!("{years} years: {worst:.3}\"");
        assert!(worst < most, "{worst:.3}\" off in {years} years");
    }
}

/// The sun has -26.74 (docs/parts/planets.md).
fn magnitude(magnitude: f64) -> f64 {
    10f64.powf(-0.4 * (magnitude + 26.74))
}

/// What went in comes out: where it is, how bright, of which colour; and how many are brighter than
/// something.
#[test]
fn stars_are_what_they_were_made_of() {
    let mut r = Random(9110);
    let all: Vec<Light> = (0..500)
        .map(|n| {
            let place = [r.between(0.0, 360.0), r.between(-90.0, 90.0)];
            let direction = toward(place.map(f64::to_radians));
            assert!(apart(atlas_geo::stars::toward(place), direction) < 1.0e-9, "{place:?}");
            let light = magnitude(-1.5 + 0.02 * n as f64);
            assert!((light_of(-1.5 + 0.02 * n as f64) / light - 1.0).abs() < 1.0e-14);
            Light { direction, light, color: [0; 3].map(|_| r.next() as u8) }
        })
        .collect();
    let stars = Stars::new(all.iter().copied()).unwrap();
    assert_eq!((stars.count(), stars.words().len()), (500, 500));
    for (n, light) in all.iter().enumerate() {
        // As the GPU gets it: three numbers as long as it is bright, and its colour.
        let [x, y, z, look] = stars.words()[n];
        let [x, y, z] = [x, y, z].map(|word| f64::from(f32::from_bits(word)));
        assert!((DVec3::new(x, y, z) - light.direction * light.light).length() < 1.0e-7 * light.light, "{n}");
        assert_eq!(look.to_le_bytes(), [light.color[0], light.color[1], light.color[2], 0], "{n}");
        let read = stars.light(n);
        assert_eq!(read.color, light.color);
        assert!((read.light / light.light - 1.0).abs() < 1.0e-7 && (read.direction.length() - 1.0).abs() < 1.0e-15, "{n}: {read:?}");
        assert!(apart(read.direction, light.direction) < 0.02, "{n}: {}\"", apart(read.direction, light.direction));
        assert_eq!([1.009, 1.0, 0.991].map(|part| stars.brighter_than(part * read.light)), [n, n, n + 1], "{n}");
    }
    assert_eq!([0.0, f64::MIN_POSITIVE, 1.0, f64::INFINITY].map(|light| stars.brighter_than(light)), [500, 500, 0, 0]);
}

/// Which star it is that is none.
#[test]
fn what_is_no_star_is_refused() {
    let direction = toward([1.0, 0.5]);
    let star = |light: f64| Light { direction, light, color: [100, 90, 80] };
    let good = [0.0, 1.0, 1.0, 5.0].map(|mag| star(magnitude(mag)));
    assert!(Stars::new(good.into_iter()).is_ok());
    let refused = |n: usize, star: Light| {
        let mut stars = good;
        stars[n] = star;
        Stars::new(stars.into_iter()).err().map(|(n, _)| n)
    };
    for (n, real) in good.into_iter().enumerate() {
        for light in [0.0, 0.99e-17, -1.0e-12, 1.01, f64::INFINITY, f64::NAN] {
            assert_eq!(refused(n, star(light)), Some(n), "{light}");
        }
        for wrong in [f64::NAN, f64::INFINITY, 1.1, 0.0] {
            assert_eq!(refused(n, Light { direction: direction * wrong, ..real }), Some(n), "{wrong}");
        }
    }
    // The faintest and the brightest that there may be, and those that would have to come before.
    assert_eq!([refused(3, star(1.01e-17)), refused(0, star(1.0))], [None; 2]);
    assert_eq!([1, 2, 3].map(|n| refused(n, star(1.001 * good[n - 1].light))), [1, 2, 3].map(Some));

    // So many, and at least one.
    let many = |count: usize| Stars::new(vec![good[0]; count].into_iter()).map(|stars| stars.count());
    assert_eq!(
        [0, MAX_STARS, MAX_STARS + 1].map(many),
        [Err((0, "no star at all")), Ok(MAX_STARS), Err((MAX_STARS, "more stars than there may be"))]
    );
}
