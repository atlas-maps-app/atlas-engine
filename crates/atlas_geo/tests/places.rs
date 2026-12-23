//! Places in whole steps, and areas and lines made of them.
#![forbid(unsafe_code)]

use atlas_geo::{Areas, Geodetic, Lines, Place, WGS84_A, WGS84_B, geodetic_to_ecef};

fn distance(a: Geodetic, b: Geodetic) -> f64 {
    let (a, b) = (geodetic_to_ecef(a), geodetic_to_ecef(b));
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2) + (a.z - b.z).powi(2)).sqrt()
}

#[test]
fn e2e_a_place_is_the_nearest_step() {
    // Exact for whole steps, which are degrees with seven decimals.
    assert_eq!(Place::from_degrees(59.913_868_8, 10.752_245_4), Place::new(599_138_688, 107_522_454));
    assert_eq!(Place::from_degrees(-54.8, -68.3), Place::new(-548_000_000, -683_000_000));
    // To the nearest one, on both sides of zero.
    for (degrees, steps) in [(0.4e-7, 0), (0.6e-7, 1), (1.4e-7, 1), (-0.4e-7, 0), (-0.6e-7, -1), (-1.4e-7, -1)] {
        assert_eq!(Place::from_degrees(degrees, degrees), Place::new(steps, steps), "{degrees}");
    }
    // Rounding moves nothing by more than half a step each way: 8 mm.
    let mut most = 0f64;
    for i in 0..100_000 {
        let (lat, lon) = (f64::from(i) * 0.001_777_777_7 - 88.888, f64::from(i) * 0.003_567_890_1 - 178.39);
        let place = Place::from_degrees(lat, lon).unwrap();
        most = most.max(distance(place.geodetic(0.0), Geodetic::from_degrees(lat, lon, 0.0)));
    }
    assert!((0.0070..0.0079).contains(&most), "{most} m");
    // And a step is 11 mm at most: at the equator, and along a meridian.
    let origin = Place::new(0, 0).unwrap().geodetic(0.0);
    let east = distance(origin, Place::new(0, 1).unwrap().geodetic(0.0));
    let north = distance(Place::new(899_999_999, 0).unwrap().geodetic(0.0), Place::new(900_000_000, 0).unwrap().geodetic(0.0));
    assert!((east - WGS84_A * 1e-7f64.to_radians()).abs() < 1e-8 && east < 0.0112, "{east}");
    assert!((north - WGS84_A * WGS84_A / WGS84_B * 1e-7f64.to_radians()).abs() < 1e-8 && north < 0.0112, "{north}");
}

#[test]
fn e2e_there_is_nothing_beyond_the_poles_and_the_date_line() {
    let (lat, lon) = (90 * Place::DEGREE, 180 * Place::DEGREE);
    for (lat, lon) in [(lat, lon), (-lat, lon), (lat, -lon), (-lat, -lon)] {
        let place = Place::new(lat, lon).unwrap();
        assert_eq!((place.lat(), place.lon()), (lat, lon));
        assert_eq!(Place::new(lat + lat.signum(), lon), None);
        assert_eq!(Place::new(lat, lon + lon.signum()), None);
        let degrees = (f64::from(lat) / 1e7, f64::from(lon) / 1e7);
        assert_eq!(Place::from_degrees(degrees.0, degrees.1), Some(place));
        assert_eq!(Place::from_degrees(degrees.0 * 1.000_000_01, degrees.1), None);
        assert_eq!(Place::from_degrees(degrees.0, degrees.1 * 1.000_000_01), None);
        let there = place.geodetic(5.0);
        assert_eq!((there.lat, there.lon, there.height), (degrees.0.to_radians(), degrees.1.to_radians(), 5.0));
    }
    for none in [Place::new(i32::MIN, 0), Place::new(0, i32::MIN), Place::new(i32::MAX, i32::MAX)] {
        assert_eq!(none, None);
    }
    for odd in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300, -1e300, 429.496_729_6] {
        assert_eq!((Place::from_degrees(odd, 0.0), Place::from_degrees(0.0, odd)), (None, None), "{odd}");
    }
}

/// What the type says about its rings is checked, whoever makes one.
#[test]
fn e2e_areas_are_what_they_promise() {
    let [a, b, c, d] = [(0, 0), (0, 9), (9, 9), (9, 0)].map(|(lat, lon)| Place::new(lat, lon).unwrap());
    let areas = |places: &[Place], rings: &[u32], areas: &[u32]| Areas::new(places.to_vec(), rings.to_vec(), areas.to_vec());
    let good = areas(&[a, b, c, d, a, b, c, d, c, b], &[4, 7, 10], &[2, 3]).unwrap();
    assert_eq!((good.len(), good.is_empty()), (2, false));
    assert_eq!(good.rings_of(0).collect::<Vec<_>>(), [&[a, b, c, d][..], &[a, b, c]]);
    assert_eq!(good.rings_of(1).collect::<Vec<_>>(), [[d, c, b]]);
    assert_eq!(good.rings().len(), 3);
    assert!(good.rings().flatten().eq(good.places()));
    let none = areas(&[], &[], &[]).unwrap();
    assert_eq!((none.len(), none.is_empty(), none.rings().len()), (0, true, 0));

    for (what, wrong) in [
        ("two places", areas(&[a, b], &[2], &[1])),
        ("the first place again at the end", areas(&[a, b, c, a], &[4], &[1])),
        ("a place twice", areas(&[a, b, b, c], &[4], &[1])),
        ("a place in no ring", areas(&[a, b, c, d], &[3], &[1])),
        ("a ring that ends beyond the places", areas(&[a, b, c], &[4], &[1])),
        ("rings that go back", areas(&[a, b, c, d, a, b], &[4, 3, 6], &[3])),
        ("an empty ring", areas(&[a, b, c], &[3, 3], &[2])),
        ("a ring in no area", areas(&[a, b, c, a, b, c], &[3, 6], &[1])),
        ("an area of rings that do not exist", areas(&[a, b, c], &[3], &[2])),
        ("an area without a ring", areas(&[a, b, c], &[3], &[0, 1])),
        ("places, and no ring", areas(&[a, b, c], &[], &[])),
    ] {
        assert_eq!(wrong, None, "{what}");
    }
}

/// And so is what the other type says about its courses.
#[test]
fn e2e_lines_are_what_they_promise() {
    let [a, b, c, d] = [(0, 0), (0, 9), (9, 9), (9, 0)].map(|(lat, lon)| Place::new(lat, lon).unwrap());
    let lines = |places: &[Place], courses: &[u32], lines: &[u32]| Lines::new(places.to_vec(), courses.to_vec(), lines.to_vec());
    // The second one ends where it began, and goes there and back.
    let good = lines(&[a, b, c, d, a, b, a, d, c], &[4, 7, 9], &[2, 3]).unwrap();
    assert_eq!((good.len(), good.is_empty()), (2, false));
    assert_eq!(good.courses_of(0).collect::<Vec<_>>(), [&[a, b, c, d][..], &[a, b, a]]);
    assert_eq!(good.courses_of(1).collect::<Vec<_>>(), [[d, c]]);
    assert_eq!(good.courses().len(), 3);
    assert!(good.courses().flatten().eq(good.places()));
    let none = lines(&[], &[], &[]).unwrap();
    assert_eq!((none.len(), none.is_empty(), none.courses().len()), (0, true, 0));

    for (what, wrong) in [
        ("one place", lines(&[a], &[1], &[1])),
        ("a place twice", lines(&[a, b, b, c], &[4], &[1])),
        ("a place in no course", lines(&[a, b, c], &[2], &[1])),
        ("a course that ends beyond the places", lines(&[a, b], &[3], &[1])),
        ("courses that go back", lines(&[a, b, c, d, a], &[4, 2, 5], &[3])),
        ("an empty course", lines(&[a, b], &[2, 2], &[2])),
        ("a course in no line", lines(&[a, b, c, d], &[2, 4], &[1])),
        ("a line of courses that do not exist", lines(&[a, b], &[2], &[2])),
        ("a line without a course", lines(&[a, b], &[2], &[0, 1])),
        ("places, and no course", lines(&[a, b], &[], &[])),
    ] {
        assert_eq!(wrong, None, "{what}");
    }
}
