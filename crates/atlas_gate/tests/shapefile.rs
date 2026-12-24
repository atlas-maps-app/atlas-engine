//! Areas, lines and points out of shapefiles that are written here after ESRI's description of
//! the format (1998), right and with one thing wrong.
#![forbid(unsafe_code)]

use atlas_gate::{Refused, Why, shapefile_areas, shapefile_areas_without_narrow, shapefile_lines, shapefile_points, unzip};
use atlas_geo::{Areas, Lines, Place};
use atlas_measure::{AllocScope, CountingAlloc};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// Longitude and latitude in degrees, the order of the file.
type Corner = (f64, f64);
/// The rings of each shape.
type Shapes<Corner> = Vec<Vec<Vec<Corner>>>;

/// SplitMix64: the same numbers on every machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    /// From `-most` to `most`.
    fn within(&mut self, most: i32) -> i32 {
        (self.below(2 * most as u64 + 1) as i64 - i64::from(most)) as i32
    }
}

/// `kind`: 3 for lines, 5 for areas.
fn shape(kind: u32, number: u32, rings: &[Vec<Corner>]) -> Vec<u8> {
    let corners: Vec<Corner> = rings.concat();
    let bounds = |f: fn(&Corner) -> f64| corners.iter().map(f).fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
    let ((west, east), (south, north)) = (bounds(|c| c.0), bounds(|c| c.1));
    let mut out = number.to_be_bytes().to_vec();
    out.extend((22 + 2 * rings.len() as u32 + 8 * corners.len() as u32).to_be_bytes());
    out.extend(kind.to_le_bytes());
    out.extend([west, south, east, north].map(f64::to_le_bytes).concat());
    out.extend([rings.len() as u32, corners.len() as u32].map(u32::to_le_bytes).concat());
    let mut begin = 0;
    for ring in rings {
        out.extend((begin as u32).to_le_bytes());
        begin += ring.len();
    }
    out.extend(corners.iter().flat_map(|c| [c.0, c.1].map(f64::to_le_bytes).concat()));
    out
}

fn shapefile(shapes: &Shapes<Corner>) -> Vec<u8> {
    shapefile_of(5, shapes)
}

fn shapefile_of(kind: u32, shapes: &Shapes<Corner>) -> Vec<u8> {
    whole(kind, shapes.iter().enumerate().flat_map(|(i, rings)| shape(kind, i as u32 + 1, rings)).collect())
}

/// A point has no box around it: its kind and where it is.
fn shapefile_of_points(points: &[Corner]) -> Vec<u8> {
    let point = |(i, (lon, lat)): (usize, &Corner)| {
        let mut out = [i as u32 + 1, 10].map(u32::to_be_bytes).concat();
        out.extend(1u32.to_le_bytes());
        out.extend([*lon, *lat].map(f64::to_le_bytes).concat());
        out
    };
    whole(1, points.iter().enumerate().flat_map(point).collect())
}

fn whole(kind: u32, shapes: Vec<u8>) -> Vec<u8> {
    let mut out = 9994u32.to_be_bytes().to_vec();
    out.extend([0; 20]);
    out.extend((50 + shapes.len() as u32 / 2).to_be_bytes());
    out.extend([1000u32, kind].map(u32::to_le_bytes).concat());
    out.extend([-180.0, -90.0, 180.0, 90.0, 0.0, 0.0, 0.0, 0.0].map(f64::to_le_bytes).concat());
    out.extend(shapes);
    out
}

fn place((lon, lat): Corner) -> Place {
    Place::from_degrees(lat, lon).unwrap()
}

fn outlines(areas: &Areas) -> Shapes<Place> {
    (0..areas.len()).map(|i| areas.rings_of(i).map(<[_]>::to_vec).collect()).collect()
}

/// Areas of random places: what is in the file, and what has to come out.
fn random_areas(r: &mut Random) -> (Shapes<Corner>, Shapes<Place>) {
    let mut shapes = Vec::new();
    let mut expected = Vec::new();
    for _ in 0..1 + r.below(5) {
        let (mut rings, mut places) = (Vec::new(), Vec::new());
        for _ in 0..1 + r.below(4) {
            let (mut corners, mut ring) = (Vec::new(), Vec::new());
            let n = 3 + r.below(30);
            while (ring.len() as u64) < n {
                let (lat, lon) = (r.within(90 * Place::DEGREE), r.within(180 * Place::DEGREE));
                let place = Place::new(lat, lon).unwrap();
                if ring.contains(&place) {
                    continue;
                }
                ring.push(place);
                // Now and then twice, up to 0.4 steps beside the place.
                for _ in 0..1 + r.below(8) / 7 {
                    let beside = |r: &mut Random, steps: i32| (f64::from(steps) + f64::from(r.within(400)) / 1000.0) / 1e7;
                    corners.push((beside(r, lon), beside(r, lat)));
                }
            }
            corners.push(corners[0]);
            rings.push(corners);
            places.push(ring);
        }
        shapes.push(rings);
        expected.push(places);
    }
    (shapes, expected)
}

#[test]
fn e2e_areas_come_out_as_they_went_in() {
    let mut r = Random(1998);
    let mut doubled = 0;
    for n in 0..500 {
        let (shapes, expected) = random_areas(&mut r);
        let areas = shapefile_areas(&shapefile(&shapes)).unwrap_or_else(|refused| panic!("file {n}: {refused}"));
        assert_eq!(outlines(&areas), expected, "file {n}");
        // All at once, in the same order.
        assert_eq!(areas.rings().map(<[_]>::to_vec).collect::<Vec<_>>(), expected.concat(), "file {n}");
        assert_eq!(areas.places(), expected.concat().concat(), "file {n}");
        doubled += shapes.concat().concat().len() - expected.concat().len() - areas.places().len();
    }
    assert!(doubled > 500, "corners that are the same as the one before: {doubled}");
}

const SQUARE: [Corner; 5] = [(10.0, 50.0), (10.0, 51.0), (11.0, 51.0), (11.0, 50.0), (10.0, 50.0)];
const HOLE: [Corner; 4] = [(10.2, 50.2), (10.8, 50.2), (10.5, 50.8), (10.2, 50.2)];

/// The way data takes: out of an archive, into areas on the globe.
#[test]
fn e2e_from_an_archive_to_areas() {
    let file =
        shapefile(&vec![vec![SQUARE.to_vec(), HOLE.to_vec()], vec![vec![(-180.0, -90.0), (0.0, -60.0), (180.0, -90.0), (-180.0, -90.0)]]]);
    // Stored: the 30 and 46 bytes in front of the names, and the end.
    let sum = !file
        .iter()
        .fold(!0u32, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), |s, _| if s & 1 == 1 { s >> 1 ^ 0xedb8_8320 } else { s >> 1 }));
    let size = (file.len() as u32).to_le_bytes();
    let facts = [&[10, 0, 0, 0, 0, 0, 0, 0, 0, 0][..], &sum.to_le_bytes(), &size, &size, &[1, 0, 0, 0]].concat();
    let mut archive = [&b"PK\x03\x04"[..], &facts, b"a", &file].concat();
    let directory = archive.len() as u32;
    archive.extend([&b"PK\x01\x02\x14\x03"[..], &facts, &[0; 14], b"a"].concat());
    let end = archive.len() as u32;
    archive.extend([&b"PK\x05\x06\0\0\0\0\x01\0\x01\0"[..], &(end - directory).to_le_bytes(), &directory.to_le_bytes(), &[0, 0]].concat());

    let areas = shapefile_areas(&unzip(&archive, "a", 1000).unwrap()).unwrap();
    assert_eq!(areas.len(), 2);
    let degrees = |lat: i32, lon: i32| Place::new(lat * Place::DEGREE, lon * Place::DEGREE).unwrap();
    let rings: Vec<&[Place]> = areas.rings_of(0).collect();
    assert_eq!(rings[0], [degrees(50, 10), degrees(51, 10), degrees(51, 11), degrees(50, 11)]);
    assert_eq!(rings[1].len(), 3);
    assert_eq!(rings[1][2], Place::new(508_000_000, 105_000_000).unwrap());
    assert_eq!(areas.rings_of(1).next().unwrap(), [degrees(-90, -180), degrees(-60, 0), degrees(-90, 180)]);
    // On the ellipsoid, 6 365 km from the centre.
    let ecef = atlas_geo::geodetic_to_ecef(rings[0][2].geodetic(0.0));
    let radius = (ecef.x * ecef.x + ecef.y * ecef.y + ecef.z * ecef.z).sqrt();
    assert!((radius - 6_365_300.0).abs() < 200.0, "{radius}");
    assert!((ecef.y / ecef.x - 11f64.to_radians().tan()).abs() < 1e-12);
}

#[test]
fn e2e_every_broken_rule_of_a_shapefile_is_named() {
    let good = shapefile(&vec![vec![HOLE.to_vec()], vec![SQUARE.to_vec(), HOLE.to_vec()]]);
    assert_eq!(shapefile_areas(&good).unwrap().len(), 2);
    // The second shape: its size, kind, box, number of rings and of corners, the
    // beginnings of the rings, the corners.
    let shape = 100 + 8 + 44 + 4 + 4 * 16;
    let corner = |i: usize| shape + 60 + 16 * i;
    let (bad, rare) = (Why::Malformed, Why::Unsupported);
    let little = |n: u32| n.to_le_bytes().to_vec();
    let big = |n: u32| n.to_be_bytes().to_vec();
    let number = |n: f64| n.to_le_bytes().to_vec();
    let off_the_globe = bad("a corner that is not on the globe");
    let few = bad("a ring of fewer than four corners");
    let contradiction = bad("a size that contradicts itself");
    type Changes = Vec<(usize, Vec<u8>)>;
    let changes: Vec<(&str, usize, Changes, Why)> = vec![
        ("another number at the beginning", 0, vec![(0, big(9995))], bad("something else than a shapefile")),
        ("something where nothing is", 0, vec![(20, big(1))], bad("something else than a shapefile")),
        ("a larger size", good.len(), vec![(24, big(good.len() as u32 / 2 + 1))], Why::Truncated),
        ("a smaller size", good.len() - 2, vec![(24, big(good.len() as u32 / 2 - 1))], bad("more after the end")),
        ("another version", 28, vec![(28, little(1001))], rare("another version than 1000")),
        ("a file of lines", 32, vec![(32, little(3))], rare("shapes that are not areas")),
        ("a file of areas with heights", 32, vec![(32, little(15))], rare("shapes that are not areas")),
        ("a file of areas with measures", 32, vec![(32, little(25))], rare("shapes that are not areas")),
        ("a shape left out", shape, vec![(shape, big(3))], bad("shapes that are not in order")),
        ("a shape twice", shape, vec![(shape, big(1))], bad("shapes that are not in order")),
        ("a shape of 8 GB", shape + 4, vec![(shape + 4, big(!0))], bad("a shape that is larger than the file")),
        (
            "a shape two bytes larger",
            shape + 4,
            vec![(shape + 4, big((good.len() - shape - 8) as u32 / 2 + 1))],
            bad("a shape that is larger than the file"),
        ),
        ("a shape two bytes smaller", shape + 4, vec![(shape + 4, big((good.len() - shape - 8) as u32 / 2 - 1))], contradiction),
        ("a shape that is nothing", shape + 8, vec![(shape + 8, little(0))], rare("a shape that is not an area")),
        ("a line among the areas", shape + 8, vec![(shape + 8, little(3))], rare("a shape that is not an area")),
        ("a ring more", shape + 4, vec![(shape + 44, little(3))], contradiction),
        ("a corner less", shape + 4, vec![(shape + 48, little(8))], contradiction),
        ("four billion of both", shape + 4, vec![(shape + 44, little(!0)), (shape + 48, little(!0))], contradiction),
        ("four rings for a corner", corner(5), vec![(shape + 44, little(6)), (shape + 48, little(8))], bad("a ring that is not closed")),
        ("a corner before the first ring", shape + 52, vec![(shape + 52, little(1))], bad("corners that belong to no ring")),
        ("a ring of three", shape + 60, vec![(shape + 56, little(3))], few),
        (
            "a ring of three at the end",
            corner(6),
            vec![(shape + 56, little(6)), (corner(5), number(10.0)), (corner(5) + 8, number(50.0))],
            few,
        ),
        ("a ring beyond the end", shape + 60, vec![(shape + 56, little(10))], few),
        ("a ring four billion further", shape + 60, vec![(shape + 56, little(!0))], few),
        ("a ring that begins inside another", corner(3), vec![(shape + 56, little(4))], bad("a ring that is not closed")),
        ("a ring that ends further east", corner(4), vec![(corner(4), number(10.000_000_1))], bad("a ring that is not closed")),
        ("a ring that ends further north", corner(4), vec![(corner(4) + 8, number(50.000_000_1))], bad("a ring that is not closed")),
        ("no number", corner(1), vec![(corner(1), number(f64::NAN))], off_the_globe),
        ("no finite number", corner(1), vec![(corner(1) + 8, number(f64::INFINITY))], off_the_globe),
        ("a longitude of 180.0000001", corner(1), vec![(corner(1), number(180.000_000_1))], off_the_globe),
        ("a latitude of -90.0000001", corner(1), vec![(corner(1) + 8, number(-90.000_000_1))], off_the_globe),
        ("metres instead of degrees", corner(1), vec![(corner(1), number(1_113_194.9))], off_the_globe),
        ("a longitude of 1e300", corner(1), vec![(corner(1), number(1e300))], off_the_globe),
        (
            "there and back",
            corner(4),
            vec![(corner(2), number(10.0)), (corner(3), number(10.0)), (corner(3) + 8, number(51.0))],
            bad("a ring that encloses nothing"),
        ),
        (
            "a ring of 100 km that is narrower than a step",
            corner(4),
            vec![(corner(2), number(10.0)), (corner(3), number(10.000_000_04)), (corner(3) + 8, number(51.0))],
            rare("a ring that vanishes in steps of 1e-7 degrees"),
        ),
    ];
    for (name, at, changes, why) in &changes {
        let mut file = good.clone();
        for (at, bytes) in changes {
            assert_ne!(file[*at..at + bytes.len()], bytes[..], "{name}: no change");
            file[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        assert_eq!(shapefile_areas(&file), Err(Refused { at: *at, why: *why }), "{name}");
        // The other way in differs in one point only.
        let other = shapefile_areas_without_narrow(&file);
        if *why == rare("a ring that vanishes in steps of 1e-7 degrees") {
            assert_eq!(other.map(|(areas, left_out)| (areas.rings().len(), left_out)), Ok((2, 1)), "{name}");
        } else {
            assert_eq!(other, Err(Refused { at: *at, why: *why }), "{name}");
        }
    }

    // An area without rings has the size it says.
    let nothing = shapefile(&vec![vec![HOLE.to_vec()], vec![]]);
    assert_eq!(shapefile_areas(&nothing), Err(Refused { at: shape + 44, why: rare("an area without an outline") }));
    // A file without areas is one. So is one that ends at the poles and at the
    // date line, with the error of a computation.
    assert_eq!(shapefile_areas(&shapefile(&vec![])).unwrap().len(), 0);
    let edges = [(-180.000_000_000_000_03, -90.0), (180.000_000_000_000_14, -90.0), (0.0, 90.0), (-180.0, -90.0)];
    let areas = shapefile_areas(&shapefile(&vec![vec![edges.to_vec()]])).unwrap();
    assert_eq!(areas.places(), [(-180.0, -90.0), (180.0, -90.0), (0.0, 90.0)].map(place));
    // Whatever is cut off, it is missed.
    for end in 0..good.len() {
        assert_eq!(shapefile_areas(&good[..end]), Err(Refused { at: end, why: Why::Truncated }), "{end} bytes of it");
    }
}

/// Rings of which rounding leaves nothing, wherever they are: they are left out, and the areas
/// that have no others. What is left is as if they had not been in the file.
#[test]
fn e2e_rings_of_which_rounding_leaves_nothing_can_be_left_out() {
    let mut r = Random(2026);
    let (mut rings_out, mut areas_out) = (0, 0);
    for n in 0..300 {
        let (shapes, _) = random_areas(&mut r);
        let mut with = Vec::new();
        let mut narrow = 0;
        for rings in &shapes {
            let mut more = Vec::new();
            // Of up to 100 km, there and back beside it, by less than half a step. And of
            // millimetres, around a place.
            let mut nothing = |r: &mut Random| {
                let (lon, lat) = (f64::from(r.within(1_790_000_000)) / 1e7, f64::from(r.within(890_000_000)) / 1e7);
                let long = if r.below(2) == 0 { f64::from(r.within(10_000_000)) / 1e7 } else { 0.0 };
                let beside = 0.3e-7;
                narrow += 1;
                vec![(lon, lat), (lon + beside, lat + long), (lon - beside, lat + long + beside), (lon, lat)]
            };
            for ring in rings {
                if r.below(3) == 0 {
                    more.push(nothing(&mut r));
                }
                more.push(ring.clone());
            }
            if r.below(3) == 0 {
                more.push(nothing(&mut r));
            }
            with.push(more);
            if r.below(3) == 0 {
                with.push((0..1 + r.below(2)).map(|_| nothing(&mut r)).collect());
                areas_out += 1;
            }
        }
        let file = shapefile(&with);
        let expected = shapefile_areas(&shapefile(&shapes)).unwrap();
        assert_eq!(shapefile_areas_without_narrow(&file), Ok((expected, narrow)), "file {n}");
        assert_eq!(shapefile_areas(&file).is_ok(), narrow == 0, "file {n}");
        rings_out += narrow;
    }
    assert!(rings_out > 1000 && areas_out > 200, "{rings_out} {areas_out}");
    // Nothing else in the file: no areas.
    let file = shapefile(&vec![vec![vec![(10.0, 50.0), (10.000_000_01, 50.0), (10.0, 50.000_000_01), (10.0, 50.0)]]]);
    let (areas, left_out) = shapefile_areas_without_narrow(&file).unwrap();
    assert_eq!((areas.len(), areas.rings().len(), areas.places().len(), left_out), (0, 0, 0, 1));
}

/// Any bit may be wrong: the format has no checksum. What is let in then is still
/// what [`Areas`] promises.
#[test]
fn e2e_a_damaged_shapefile_gives_areas_or_nothing() {
    let (shapes, _) = random_areas(&mut Random(5));
    let good = shapefile(&shapes);
    let (mut accepted, mut other) = (0, 0);
    let mut file = good.clone();
    let before = shapefile_areas(&good).unwrap();
    for bit in 0..8 * good.len() {
        file[bit / 8] ^= 1 << (bit % 8);
        let without_narrow = shapefile_areas_without_narrow(&file);
        if let Ok((areas, left_out)) = &without_narrow {
            assert!(areas.rings().all(|ring| ring.len() >= 3 && ring.first() != ring.last()), "bit {bit}");
            assert_eq!(areas.rings().len() + left_out, before.rings().len(), "bit {bit}");
        }
        if let Ok(areas) = shapefile_areas(&file) {
            assert_eq!(without_narrow, Ok((areas.clone(), 0)), "bit {bit}");
            accepted += 1;
            other += usize::from(areas != before);
            assert_eq!(areas.len(), before.len(), "bit {bit}");
            assert!(areas.rings().all(|ring| ring.len() >= 3 && ring.first() != ring.last()), "bit {bit}");
        }
        file[bit / 8] ^= 1 << (bit % 8);
    }
    // One bit moves a corner, or adds one that was the same as another.
    assert!(other > 1000 && accepted > other && accepted < 8 * good.len(), "{accepted} of {}, {other} are others", 8 * good.len());
}

/// Memory is reserved for what the size of the file allows, whatever the
/// numbers in it say.
#[test]
fn e2e_memory_for_areas_is_bounded_by_the_file() {
    let measure = |file: &[u8]| {
        let scope = AllocScope::begin();
        let result = shapefile_areas(file).is_ok();
        let cost = (result, scope.allocs(), scope.bytes() as usize);
        let scope = AllocScope::begin();
        let result = shapefile_areas_without_narrow(file).is_ok();
        assert_eq!((result, scope.allocs(), scope.bytes() as usize), cost);
        cost
    };
    let triangles = vec![vec![HOLE.to_vec()]; 1000];
    let mut long = vec![(0.0, 0.0)];
    long.extend((0..10_000).map(|i| (f64::from(i) / 100.0, 1.0)));
    long.push((0.0, 0.0));
    let mut absurd = shapefile(&triangles);
    absurd[100 + 44..][..8].fill(0xff);
    for (file, sound) in [(shapefile(&triangles), true), (shapefile(&vec![vec![long]]), true), (absurd, false)] {
        let (accepted, times, bytes) = measure(&file);
        assert_eq!((accepted, times), (sound, 3));
        assert!(bytes * 10 <= file.len() * 6, "{bytes} for {}", file.len());
    }
    // Nothing for what is no shapefile.
    assert_eq!(measure(&[0; 1000]), (false, 0, 0));
}

fn courses(lines: &Lines) -> Shapes<Place> {
    (0..lines.len()).map(|i| lines.courses_of(i).map(<[_]>::to_vec).collect()).collect()
}

/// Lines of random places: what is in the file, and what has to come out. Some end where they began,
/// some go there and back.
fn random_lines(r: &mut Random) -> (Shapes<Corner>, Shapes<Place>) {
    let (mut shapes, mut expected) = (Vec::new(), Vec::new());
    for _ in 0..1 + r.below(5) {
        let (mut parts, mut places) = (Vec::new(), Vec::new());
        for _ in 0..1 + r.below(4) {
            let (mut corners, mut line): (Vec<Corner>, Vec<Place>) = (Vec::new(), Vec::new());
            let n = 2 + r.below(30);
            while (line.len() as u64) < n {
                let new = Place::new(r.within(90 * Place::DEGREE), r.within(180 * Place::DEGREE)).unwrap();
                // Now and then one that was there before.
                let place = if r.below(8) == 0 && line.len() > 1 { line[r.below(line.len() as u64 - 1) as usize] } else { new };
                if line.last() == Some(&place) {
                    continue;
                }
                line.push(place);
                // And now and then twice, up to 0.4 steps beside the place.
                for _ in 0..1 + r.below(8) / 7 {
                    let beside = |r: &mut Random, steps: i32| (f64::from(steps) + f64::from(r.within(400)) / 1000.0) / 1e7;
                    corners.push((beside(r, place.lon()), beside(r, place.lat())));
                }
            }
            parts.push(corners);
            places.push(line);
        }
        shapes.push(parts);
        expected.push(places);
    }
    (shapes, expected)
}

#[test]
fn e2e_lines_come_out_as_they_went_in() {
    let mut r = Random(1804);
    let (mut doubled, mut closed) = (0, 0);
    for n in 0..500 {
        let (shapes, expected) = random_lines(&mut r);
        let file = shapefile_of(3, &shapes);
        let lines = shapefile_lines(&file).unwrap_or_else(|refused| panic!("file {n}: {refused}"));
        assert_eq!(courses(&lines), expected, "file {n}");
        // All at once, in the same order.
        assert_eq!(lines.courses().map(<[_]>::to_vec).collect::<Vec<_>>(), expected.concat(), "file {n}");
        doubled += shapes.concat().concat().len() - lines.places().len();
        closed += lines.courses().filter(|course| course.first() == course.last()).count();
        // Lines are no areas, and areas no lines.
        let other = Refused { at: 32, why: Why::Unsupported("shapes that are not areas") };
        assert_eq!((shapefile_areas(&file), shapefile_areas_without_narrow(&file)), (Err(other), Err(other)));
    }
    assert!(doubled > 500 && closed > 20, "{doubled} corners that are the same as the one before, {closed} closed lines");
}

const COAST: [Corner; 4] = [(10.0, 50.0), (10.0, 51.0), (11.0, 51.0), (11.0, 50.0)];
const BROOK: [Corner; 3] = [(10.2, 50.2), (10.8, 50.2), (10.5, 50.8)];

#[test]
fn e2e_every_broken_rule_of_a_shapefile_of_lines_is_named() {
    let good = shapefile_of(3, &vec![vec![BROOK.to_vec()], vec![COAST.to_vec(), BROOK.to_vec()]]);
    assert_eq!(shapefile_lines(&good).unwrap().len(), 2);
    // The second shape, and its corners, as with areas.
    let shape = 100 + 8 + 44 + 4 + 3 * 16;
    let corner = |i: usize| shape + 60 + 16 * i;
    let (bad, rare) = (Why::Malformed, Why::Unsupported);
    let little = |n: u32| n.to_le_bytes().to_vec();
    let big = |n: u32| n.to_be_bytes().to_vec();
    let number = |n: f64| n.to_le_bytes().to_vec();
    let few = bad("a line of fewer than two corners");
    let contradiction = bad("a size that contradicts itself");
    type Changes = Vec<(usize, Vec<u8>)>;
    let changes: Vec<(&str, usize, Changes, Why)> = vec![
        ("another number at the beginning", 0, vec![(0, big(9995))], bad("something else than a shapefile")),
        ("a larger size", good.len(), vec![(24, big(good.len() as u32 / 2 + 1))], Why::Truncated),
        ("a smaller size", good.len() - 2, vec![(24, big(good.len() as u32 / 2 - 1))], bad("more after the end")),
        ("another version", 28, vec![(28, little(1001))], rare("another version than 1000")),
        ("a file of areas", 32, vec![(32, little(5))], rare("shapes that are not lines")),
        ("a file of places", 32, vec![(32, little(1))], rare("shapes that are not lines")),
        ("a file of lines with heights", 32, vec![(32, little(13))], rare("shapes that are not lines")),
        ("a shape left out", shape, vec![(shape, big(3))], bad("shapes that are not in order")),
        ("a shape of 8 GB", shape + 4, vec![(shape + 4, big(!0))], bad("a shape that is larger than the file")),
        ("a shape two bytes smaller", shape + 4, vec![(shape + 4, big((good.len() - shape - 8) as u32 / 2 - 1))], contradiction),
        ("a shape that is nothing", shape + 8, vec![(shape + 8, little(0))], rare("a shape that is not a line")),
        ("an area among the lines", shape + 8, vec![(shape + 8, little(5))], rare("a shape that is not a line")),
        ("a part more", shape + 4, vec![(shape + 44, little(3))], contradiction),
        ("a corner less", shape + 4, vec![(shape + 48, little(6))], contradiction),
        ("a corner before the first part", shape + 52, vec![(shape + 52, little(1))], bad("corners that belong to no line")),
        ("a line of one corner", shape + 60, vec![(shape + 56, little(1))], few),
        ("a line of one corner at the end", corner(6), vec![(shape + 56, little(6))], few),
        ("a line without corners", shape + 60, vec![(shape + 56, little(0))], few),
        ("a part beyond the end", shape + 60, vec![(shape + 56, little(8))], few),
        ("a part four billion further", shape + 60, vec![(shape + 56, little(!0))], few),
        ("no number", corner(1), vec![(corner(1), number(f64::NAN))], bad("a corner that is not on the globe")),
        ("a latitude of 90.0000001", corner(6), vec![(corner(6) + 8, number(90.000_000_1))], bad("a corner that is not on the globe")),
        (
            "a line from a place to itself",
            corner(1),
            vec![(shape + 56, little(2)), (corner(1) + 8, number(50.0))],
            rare("a line that vanishes in steps of 1e-7 degrees"),
        ),
        (
            "a line of 3 mm",
            corner(1),
            vec![(shape + 56, little(2)), (corner(1) + 8, number(50.000_000_03))],
            rare("a line that vanishes in steps of 1e-7 degrees"),
        ),
    ];
    for (name, at, changes, why) in &changes {
        let mut file = good.clone();
        for (at, bytes) in changes {
            assert_ne!(file[*at..at + bytes.len()], bytes[..], "{name}: no change");
            file[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        assert_eq!(shapefile_lines(&file), Err(Refused { at: *at, why: *why }), "{name}");
    }
    let nothing = shapefile_of(3, &vec![vec![BROOK.to_vec()], vec![]]);
    assert_eq!(shapefile_lines(&nothing), Err(Refused { at: shape + 44, why: rare("a line without a course") }));
    // What is allowed: no lines at all, one that ends where it began, one that goes there and back, one of a
    // single step, and two corners where one is the end of one part and the beginning of the next.
    assert_eq!(shapefile_lines(&shapefile_of(3, &vec![])).unwrap().len(), 0);
    let step = [(10.0, 50.0), (10.0, 50.000_000_1)];
    for odd in [&SQUARE[..], &[COAST[0], COAST[1], COAST[0]], &step] {
        let lines = shapefile_lines(&shapefile_of(3, &vec![vec![odd.to_vec(), odd.to_vec()]])).unwrap();
        assert_eq!(courses(&lines), [vec![odd.iter().map(|corner| place(*corner)).collect::<Vec<_>>(); 2]]);
    }
    // Whatever is cut off, it is missed.
    for end in 0..good.len() {
        assert_eq!(shapefile_lines(&good[..end]), Err(Refused { at: end, why: Why::Truncated }), "{end} bytes of it");
    }
}

#[test]
fn e2e_a_damaged_shapefile_gives_lines_or_nothing() {
    let (shapes, _) = random_lines(&mut Random(6));
    let good = shapefile_of(3, &shapes);
    let (mut accepted, mut other) = (0, 0);
    let mut file = good.clone();
    let before = shapefile_lines(&good).unwrap();
    for bit in 0..8 * good.len() {
        file[bit / 8] ^= 1 << (bit % 8);
        if let Ok(lines) = shapefile_lines(&file) {
            accepted += 1;
            other += usize::from(lines != before);
            assert_eq!((lines.len(), lines.courses().len()), (before.len(), before.courses().len()), "bit {bit}");
            assert!(lines.courses().all(|line| line.len() >= 2 && line.windows(2).all(|two| two[0] != two[1])), "bit {bit}");
        }
        file[bit / 8] ^= 1 << (bit % 8);
    }
    assert!(other > 1000 && accepted > other && accepted < 8 * good.len(), "{accepted} of {}, {other} are others", 8 * good.len());
}

#[test]
fn e2e_memory_for_lines_is_bounded_by_the_file() {
    let measure = |file: &[u8]| {
        let scope = AllocScope::begin();
        let result = shapefile_lines(file).is_ok();
        (result, scope.allocs(), scope.bytes() as usize)
    };
    let short = vec![vec![COAST[..2].to_vec()]; 1000];
    let long = vec![vec![(0..10_000).map(|i| (f64::from(i) / 100.0, 1.0)).collect()]];
    let mut absurd = shapefile_of(3, &short);
    absurd[100 + 44..][..8].fill(0xff);
    for (file, sound) in [(shapefile_of(3, &short), true), (shapefile_of(3, &long), true), (absurd, false)] {
        let (accepted, times, bytes) = measure(&file);
        assert_eq!((accepted, times), (sound, 3));
        assert!(bytes * 10 <= file.len() * 7, "{bytes} for {}", file.len());
    }
    assert_eq!(measure(&[0; 1000]), (false, 0, 0));
}

#[test]
fn e2e_points_come_out_as_they_went_in() {
    let mut r = Random(1569);
    for n in 0..200 {
        let count = r.below(300) as usize;
        let steps: Vec<(i32, i32)> = (0..count).map(|_| (r.within(180 * Place::DEGREE), r.within(90 * Place::DEGREE))).collect();
        // Up to 0.4 steps beside the place, as numbers in files are. Now and then the same one twice.
        let mut points: Vec<Corner> = Vec::new();
        let mut expected: Vec<Place> = Vec::new();
        for (lon, lat) in steps {
            for _ in 0..1 + r.below(8) / 7 {
                let beside = |r: &mut Random, steps: i32| (f64::from(steps) + f64::from(r.within(400)) / 1000.0) / 1e7;
                points.push((beside(&mut r, lon), beside(&mut r, lat)));
                expected.push(Place::new(lat, lon).unwrap());
            }
        }
        let file = shapefile_of_points(&points);
        assert_eq!(shapefile_points(&file), Ok(expected), "file {n}");
        // They are neither lines nor areas, and those are no points.
        assert_eq!(shapefile_lines(&file).err(), Some(Refused { at: 32, why: Why::Unsupported("shapes that are not lines") }));
        assert_eq!(shapefile_areas(&file).err(), Some(Refused { at: 32, why: Why::Unsupported("shapes that are not areas") }));
    }
}

#[test]
fn e2e_every_broken_rule_of_a_shapefile_of_points_is_named() {
    let good = shapefile_of_points(&[(5.3, 60.4), (-0.1, 51.5), (18.4, -33.9)]);
    assert_eq!(shapefile_points(&good).unwrap(), [(5.3, 60.4), (-0.1, 51.5), (18.4, -33.9)].map(place));
    // The second one: its number, its size, its kind, east and north.
    let second = 100 + 28;
    let (bad, rare) = (Why::Malformed, Why::Unsupported);
    let little = |n: u32| n.to_le_bytes().to_vec();
    let big = |n: u32| n.to_be_bytes().to_vec();
    let number = |n: f64| n.to_le_bytes().to_vec();
    let nowhere = bad("a point that is not on the globe");
    let contradiction = bad("a size that contradicts itself");
    type Changes = Vec<(usize, Vec<u8>)>;
    let changes: Vec<(&str, usize, Changes, Why)> = vec![
        ("another number at the beginning", 0, vec![(0, big(9995))], bad("something else than a shapefile")),
        ("a larger size", good.len(), vec![(24, big(good.len() as u32 / 2 + 1))], Why::Truncated),
        ("a smaller size", good.len() - 2, vec![(24, big(good.len() as u32 / 2 - 1))], bad("more after the end")),
        ("another version", 28, vec![(28, little(999))], rare("another version than 1000")),
        ("a file of lines", 32, vec![(32, little(3))], rare("shapes that are not points")),
        ("a file of points with heights", 32, vec![(32, little(11))], rare("shapes that are not points")),
        ("a file of clouds of points", 32, vec![(32, little(8))], rare("shapes that are not points")),
        ("a point left out", second, vec![(second, big(3))], bad("shapes that are not in order")),
        ("a point twice", second, vec![(second, big(1))], bad("shapes that are not in order")),
        ("a point of 8 GB", second + 4, vec![(second + 4, big(!0))], bad("a shape that is larger than the file")),
        ("a point two bytes smaller", second + 4, vec![(second + 4, big(9))], contradiction),
        ("a point as large as two", second + 4, vec![(second + 4, big(24))], contradiction),
        ("a shape that is nothing", second + 8, vec![(second + 8, little(0))], rare("a shape that is not a point")),
        ("a line among the points", second + 8, vec![(second + 8, little(3))], rare("a shape that is not a point")),
        ("no number", second + 12, vec![(second + 12, number(f64::NAN))], nowhere),
        ("no finite number", second + 12, vec![(second + 20, number(f64::NEG_INFINITY))], nowhere),
        ("a longitude of -180.0000001", second + 12, vec![(second + 12, number(-180.000_000_1))], nowhere),
        ("a latitude of 90.0000001", second + 12, vec![(second + 20, number(90.000_000_1))], nowhere),
    ];
    for (name, at, changes, why) in &changes {
        let mut file = good.clone();
        for (at, bytes) in changes {
            assert_ne!(file[*at..at + bytes.len()], bytes[..], "{name}: no change");
            file[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        assert_eq!(shapefile_points(&file), Err(Refused { at: *at, why: *why }), "{name}");
    }
    // A file without points is one, and points may be at the poles and at the date line.
    assert_eq!(shapefile_points(&shapefile_of_points(&[])), Ok(vec![]));
    let edges = [(-180.0, -90.0), (180.0, 90.0), (0.0, 90.0)];
    assert_eq!(shapefile_points(&shapefile_of_points(&edges)).unwrap(), edges.map(place));
    // Whatever is cut off, it is missed.
    for end in 0..good.len() {
        assert_eq!(shapefile_points(&good[..end]), Err(Refused { at: end, why: Why::Truncated }), "{end} bytes of it");
    }
}

#[test]
fn e2e_a_damaged_shapefile_gives_points_or_nothing() {
    let mut r = Random(7);
    let points: Vec<Corner> = (0..100).map(|_| (f64::from(r.within(179)) + 0.25, f64::from(r.within(89)) + 0.125)).collect();
    let good = shapefile_of_points(&points);
    let before = shapefile_points(&good).unwrap();
    let mut file = good.clone();
    let (mut accepted, mut other) = (0, 0);
    for bit in 0..8 * good.len() {
        file[bit / 8] ^= 1 << (bit % 8);
        if let Ok(places) = shapefile_points(&file) {
            accepted += 1;
            // One bit moves one point, or none if it is one of the box around them, or too small to matter.
            let moved = places.iter().zip(&before).filter(|(a, b)| a != b).count();
            assert!(places.len() == 100 && moved <= 1, "bit {bit}: {} points, {moved} moved", places.len());
            other += moved;
        }
        file[bit / 8] ^= 1 << (bit % 8);
    }
    assert!(other > 1000 && accepted > other && accepted < 8 * good.len(), "{accepted} of {}, {other} are others", 8 * good.len());
}

#[test]
fn e2e_memory_for_points_is_bounded_by_the_file() {
    let measure = |file: &[u8]| {
        let scope = AllocScope::begin();
        let result = shapefile_points(file).is_ok();
        (result, scope.allocs(), scope.bytes() as usize)
    };
    let many = shapefile_of_points(&vec![(1.0, 2.0); 1000]);
    // Eight bytes for each.
    assert_eq!(measure(&many), (true, 1, 8000));
    let mut absurd = many.clone();
    absurd[100 + 4..][..4].fill(0xff);
    assert_eq!(measure(&absurd), (false, 1, 8000));
    assert_eq!(measure(&[0; 1000]), (false, 0, 0));
}
