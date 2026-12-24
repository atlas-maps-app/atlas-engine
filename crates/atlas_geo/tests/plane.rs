//! The plane that touches the ellipsoid in the middle of a tile, against the textbook's radii of
//! curvature.
#![forbid(unsafe_code)]

use atlas_geo::cube::{Tile, to_unit};
use atlas_geo::{Geodetic, Plane, WGS84_A, WGS84_E2, ecef_to_geodetic, geodetic_to_ecef, surface_normal};
use atlas_math::DVec3;

/// Places all over the Earth, some of them at the poles, on the edge between two faces of the cube
/// and at the date line.
fn places() -> Vec<Geodetic> {
    let mut all =
        vec![(90.0, 0.0), (-90.0, 0.0), (89.9999, 77.0), (0.0, 0.0), (0.0, 45.0), (0.0, 180.0), (16.0, -180.0), (43.7311, 7.4197)];
    all.extend((0..400).map(|i| {
        let i = f64::from(i);
        ((2.0 * (i + 0.5) / 400.0 - 1.0).asin().to_degrees(), (i * 137.507_764) % 360.0 - 180.0)
    }));
    all.into_iter().map(|(lat, lon)| Geodetic::from_degrees(lat, lon, 0.0)).collect()
}

#[test]
fn metres_near_a_tile_are_metres_on_the_ellipsoid() {
    for place in places() {
        let tile = Tile::seen(to_unit(geodetic_to_ecef(place)), 14).0;
        let plane = Plane::of(tile);
        let middle = ecef_to_geodetic(plane.origin);
        assert!(middle.height.abs() < 1e-8, "it touches the ellipsoid");
        assert!((to_unit(plane.origin) - tile.at(0.5, 0.5)).length() < 1e-15, "in the middle of the tile");
        assert_eq!(plane.from_world(plane.origin), DVec3::ZERO);
        assert_eq!(plane.ground(0.0, 0.0).map(|z| z.abs() < 1e-8), Some(true));

        // The radius of the meridian and that of the circle across it.
        let (sin, cos) = middle.lat.sin_cos();
        let across = WGS84_A / (1.0 - WGS84_E2 * sin * sin).sqrt();
        let along = across * (1.0 - WGS84_E2) / (1.0 - WGS84_E2 * sin * sin);
        for (east, north) in [(0.0, 0.0), (500.0, 0.0), (0.0, -500.0), (300.0, 400.0), (-1000.0, 1000.0)] {
            // Near a pole a kilometre is many degrees: these radii say little there.
            if cos < 1e-3 {
                continue;
            }
            let there = Geodetic { lat: middle.lat + north / along, lon: middle.lon + east / (across * cos), height: 30.0 };
            let p = plane.from_world(geodetic_to_ecef(there));
            // What is left out are the parts of second order: how much nearer meridians are farther
            // north.
            let bent = 0.6 * (east * east + north * north) * (sin / cos).abs().max(1e-4) / along + 30.0 * 1500.0 / along;
            assert!((p.x - east).abs() < bent + 1e-3 && (p.y - north).abs() < bent + 1e-3, "{p:?} is not at {east} {north}: {middle:?}");
            // And up is up: the surface falls off by the square of the distance over twice the
            // radius.
            let falls = 0.5 * (east * east / across + north * north / along);
            assert!((p.z - (30.0 - falls)).abs() < 1e-3, "{p:?}");
            let ground = plane.ground(p.x, p.y).unwrap();
            assert!((ground + falls).abs() < 1e-3, "{ground} {falls}");
        }
        for p in [DVec3::new(3.0, 4.0, 5.0), DVec3::new(-700.0, 20.0, -1.0), DVec3::new(1e3, 1e3, 8e3)] {
            let world = plane.to_world(p);
            assert!((plane.from_world(world) - p).length() < 1e-8, "there and back");
            assert!(((world - plane.origin).length() - p.length()).abs() < 1e-8, "a metre is a metre");
            // On the surface below it the height is 0.
            let ground = plane.ground(p.x, p.y).unwrap();
            assert!(ecef_to_geodetic(plane.to_world(DVec3::new(p.x, p.y, ground))).height.abs() < 1e-8);
        }
        // To the right of who looks north is the east, and up is away from the Earth.
        assert!((plane.up - surface_normal(middle.lat, middle.lon)).length() < 1e-15);
        assert!((plane.east.cross(plane.north) - plane.up).length() < 1e-15);
        assert!(plane.north.z >= 0.0 && plane.east.z == 0.0);
    }
    let plane = Plane::of(Tile::whole(4));
    assert_eq!(plane.ground(7e6, 0.0), None, "there is nothing below");
}
