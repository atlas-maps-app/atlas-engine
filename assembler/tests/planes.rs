//! Places on the planes of surveys: against what those who made the planes have published, against 50 digits, and against what makes a map
//! one that keeps all angles.
#![forbid(unsafe_code)]

use atlas_assembler::{from_plane, to_plane};
use atlas_gate::tiff::Plane;
use atlas_geo::{Geodetic, enu_basis, geodetic_to_ecef};

/// SplitMix64: the same numbers on every machine.
fn random(seed: &mut u64) -> f64 {
    *seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let z = (*seed ^ *seed >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ z >> 31) >> 11) as f64 / (1u64 << 53) as f64
}

/// How many metres one place is from another.
fn apart(a: Geodetic, b: Geodetic) -> f64 {
    (geodetic_to_ecef(a) - geodetic_to_ecef(b)).length()
}

fn seconds([degrees, minutes, seconds]: [f64; 3]) -> f64 {
    degrees + minutes / 60.0 + seconds / 3600.0
}

/// The five points of the numerical example in swisstopo's document "Formulas and constants for the calculation of the Swiss conformal
/// cylindrical projection and for the transformation between coordinate systems", chapter 7.1
/// (<https://www.swisstopo.admin.ch/dam/en/sd-web/c46Fz-MHIc3u/refsys-EN.pdf>): longitude, latitude and height in ETRS89, then where that is in
/// LV95. It says itself that its numbers can be off by less than a millimetre, because they are rounded. (ETRS89 has the ellipsoid GRS 80, whose
/// poles are a tenth of a millimetre away from those of WGS84.)
#[test]
fn e2e_places_in_switzerland_are_where_swisstopo_says() {
    let points = [
        ("Zimmerwald", [7.0, 27.0, 54.983506], [46.0, 52.0, 37.540562], 947.149, [2_602_030.740, 1_191_775.030]),
        ("Chrischona", [7.0, 40.0, 6.983077], [47.0, 34.0, 1.385301], 504.935, [2_617_306.920, 1_268_507.870]),
        ("Pfaender", [9.0, 47.0, 3.697723], [47.0, 30.0, 55.172797], 1089.372, [2_776_668.590, 1_265_372.250]),
        ("La Givrine", [6.0, 6.0, 7.326361], [46.0, 27.0, 14.690021], 1258.274, [2_497_312.650, 1_145_626.140]),
        ("Monte Generoso", [9.0, 1.0, 16.389053], [45.0, 55.0, 45.438020], 1685.027, [2_722_759.060, 1_087_648.190]),
    ];
    for (name, lon, lat, height, [east, north]) in points {
        let place = Geodetic::from_degrees(seconds(lat), seconds(lon), height);
        let own = to_plane(Plane::Swiss, place);
        let off = (own[0] - east).hypot(own[1] - north);
        assert!(off < 0.001, "{name}: {own:?} is {off} m off");
        let off = apart(from_plane(Plane::Swiss, [east, north], height), place);
        assert!(off < 0.001, "{name}: {off} m off on the way back");
    }
}

/// Worked out with 50 digits by `tests/data/ask_planes.py`, from Geneva to the Engadin, and all around the pole.
#[test]
fn e2e_places_on_planes_are_right_to_a_hundredth_of_a_millimetre() {
    let mut seen = 0;
    for line in include_str!("data/planes.txt").lines().skip(1) {
        let (name, numbers) = line.split_once(' ').unwrap();
        let numbers: Vec<f64> = numbers.split(' ').map(|number| number.parse().unwrap()).collect();
        let [lat, lon, height, right, up] = numbers[..] else { panic!("{line}") };
        let plane = if name == "2056" { Plane::Swiss } else { Plane::Arctic };
        let place = Geodetic::from_degrees(lat, lon, height);
        let own = to_plane(plane, place);
        let off = (own[0] - right).hypot(own[1] - up);
        assert!(off < 1e-5, "{line}: {own:?} is {off} m off");
        let off = apart(from_plane(plane, [right, up], height), place);
        assert!(off < 1e-5, "{line}: {off} m off on the way back");
        seen += 1;
    }
    assert_eq!(seen, 15);
}

#[test]
fn e2e_every_place_comes_back_from_its_plane() {
    let mut seed = 2056;
    let mut between = |from: f64, to: f64| from + (to - from) * random(&mut seed);
    let mut worst = 0.0f64;
    for _ in 0..20_000 {
        let height = between(-500.0, 9000.0);
        for (plane, at) in
            [(Plane::Swiss, [between(2.48e6, 2.84e6), between(1.07e6, 1.3e6)]), (Plane::Arctic, [between(-4e6, 4e6), between(-4e6, 4e6)])]
        {
            let place = from_plane(plane, at, height);
            assert_eq!(place.height, height);
            assert!(place.lon.abs() <= std::f64::consts::PI && place.lat > 0.5, "{place:?}");
            let back = to_plane(plane, place);
            worst = worst.max((back[0] - at[0]).hypot(back[1] - at[1]));
        }
    }
    assert!(worst < 1e-5, "{worst} m");
    // The pole itself, and one step beside it.
    let pole = from_plane(Plane::Arctic, [0.0; 2], 0.0);
    assert_eq!(pole.lat, std::f64::consts::FRAC_PI_2);
    assert!(to_plane(Plane::Arctic, pole).iter().all(|at| at.abs() < 1e-8));
    let beside = to_plane(Plane::Arctic, from_plane(Plane::Arctic, [0.0, -2.0], 0.0));
    assert!(beside[0].abs() < 1e-8 && (beside[1] + 2.0).abs() < 1e-8, "{beside:?}");
}

/// Both maps keep angles: around each place they are as much larger in all directions, and by as much as their makers say. The Arctic one has
/// the scale of the ground at 70 degrees north ([EPSG 3413](https://epsg.io/3413)). That of Switzerland has it along the line through Bern, and
/// the farther from that the larger it is, by one in cosh, on a sphere of 6,378,816 m.
#[test]
fn e2e_planes_keep_angles_and_have_the_scale_that_they_should() {
    let mut seed = 3413;
    // Metres on the map for one metre to the east, and for one to the north, as steps right and up.
    let steps = |plane: Plane, place: Geodetic| {
        let from = geodetic_to_ecef(place);
        let (east, north, _) = enu_basis(place.lat, place.lon);
        [east, north].map(|way| {
            let [there, back] = [100.0, -100.0].map(|far| to_plane(plane, atlas_geo::ecef_to_geodetic(from + way * far)));
            [(there[0] - back[0]) / 200.0, (there[1] - back[1]) / 200.0]
        })
    };
    let scale_of = |plane: Plane, place: Geodetic| {
        let [east, north] = steps(plane, place);
        // A quarter turn to the left of the one is the other.
        let off = (north[0] + east[1]).hypot(north[1] - east[0]);
        assert!(off < 2e-7, "{plane:?} {place:?}: {east:?} and {north:?}");
        (east[0].hypot(east[1]), east[1].atan2(east[0]).to_degrees())
    };
    for _ in 0..2000 {
        let (lat, lon) = (45.8 + 2.0 * random(&mut seed), 6.0 + 4.5 * random(&mut seed));
        // On Bessel's ellipsoid the height is another one, of which some 50 m are left at WGS84's 0.
        let place = Geodetic::from_degrees(lat, lon, 0.0);
        let [_, up] = to_plane(Plane::Swiss, place);
        let (scale, _) = scale_of(Plane::Swiss, place);
        let own = ((up - 1_200_000.0) / 6_378_816.0).cosh();
        assert!((scale - own).abs() < 1.5e-5, "{lat} {lon}: {scale}, not {own}");

        let place = Geodetic::from_degrees(50.0 + 39.9 * random(&mut seed), 360.0 * random(&mut seed) - 180.0, 0.0);
        let (_, turned) = scale_of(Plane::Arctic, place);
        // At 45 degrees west north is up, and it turns with the longitude.
        let off = (turned - (place.lon.to_degrees() + 45.0) + 540.0).rem_euclid(360.0) - 180.0;
        assert!(off.abs() < 1e-3, "{place:?}: turned by {turned}");
        let on_the_line = scale_of(Plane::Arctic, Geodetic { lat: 70f64.to_radians(), ..place }).0;
        assert!((on_the_line - 1.0).abs() < 1e-7, "{on_the_line}");
    }
    // Nobody may take the height for nothing: at the Matterhorn it moves a place by 11 cm.
    let [low, high] = [0.0, 4530.0].map(|height| to_plane(Plane::Swiss, Geodetic::from_degrees(45.9764, 7.6586, height)));
    let moved = (low[0] - high[0]).hypot(low[1] - high[1]);
    assert!((0.10..0.13).contains(&moved), "{moved} m");
}
