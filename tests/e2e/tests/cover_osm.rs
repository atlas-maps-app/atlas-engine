//! What covers the ground, out of areas of OpenStreetMap that are made up here: what each is, who is on top where two of them are, what is left
//! out, and how far a country goes. Files are written by the test, and read as the assembler reads those of others.
#![forbid(unsafe_code)]

use atlas_assembler::buildings::Id;
use atlas_assembler::{Extract, Left, Shapes, Within};
use atlas_geo::Place;
use atlas_geo::cover::{BARE, BUILT, CROPS, GRASS, ICE, MANGROVES, SHRUBS, TREES, UNKNOWN, WATER, WETLAND};
use atlas_measure::HeldScope;
use e2e::osm::{Map, Tags};
use std::ops::Range;

const WOOD: Tags = &[("natural", "wood")];
const FOREST: Tags = &[("landuse", "forest")];
const MEADOW: Tags = &[("landuse", "meadow")];
const LAKE: Tags = &[("natural", "water")];
const GLACIER: Tags = &[("natural", "glacier")];
const ROCK: Tags = &[("natural", "bare_rock")];
const TOWN: Tags = &[("landuse", "residential")];

/// So many thousandths of a degree east and north of 7 E, 46 N.
fn place(x: f64, y: f64) -> Place {
    Place::from_degrees(46.0 + y / 1000.0, 7.0 + x / 1000.0).unwrap()
}

/// The corners of a square, against the clock from the lower left one.
fn square(x: f64, y: f64, size: f64) -> [Place; 4] {
    [place(x, y), place(x + size, y), place(x + size, y + size), place(x, y + size)]
}

/// All that the maps here have, and more.
fn everything() -> Within<'static> {
    Within::Box([place(-50.0, -50.0), place(150.0, 150.0)])
}

fn read(file: &[u8], corners: usize, within: Within) -> Result<Shapes, String> {
    let mut read = |range: Range<u64>, bytes: &mut Vec<u8>| {
        bytes.clear();
        bytes.extend_from_slice(&file[range.start as usize..range.end as usize]);
        Ok(())
    };
    Shapes::new(Extract { size: file.len() as u64, limit: 1 << 24, corners, read: &mut read }, within)
}

fn shapes(map: &Map, within: Within) -> Result<Shapes, String> {
    read(&map.file(), 1 << 20, within)
}

/// What is at these places of a map.
fn at<const N: usize>(map: &Map, places: [[f64; 2]; N]) -> [u8; N] {
    let shapes = shapes(map, everything()).unwrap();
    places.map(|[x, y]| shapes.at(place(x, y)).unwrap())
}

#[test]
fn e2e_every_kind_of_ground_has_its_class() {
    let kinds: &[(u8, &str, &[&str])] = &[
        (TREES, "natural", &["wood"]),
        (SHRUBS, "natural", &["scrub", "heath", "moor", "shrubbery"]),
        (GRASS, "natural", &["grassland", "fell", "tundra"]),
        (BARE, "natural", &["bare_rock", "rock", "stone", "scree", "shingle", "gravel", "sand", "beach", "dune", "mud", "landslide"]),
        (ICE, "natural", &["glacier"]),
        (WATER, "natural", &["water"]),
        (WETLAND, "natural", &["wetland"]),
        (TREES, "landuse", &["forest", "orchard"]),
        (SHRUBS, "landuse", &["vineyard", "plant_nursery"]),
        (GRASS, "landuse", &["meadow", "grass", "village_green", "recreation_ground", "greenfield", "cemetery"]),
        (CROPS, "landuse", &["farmland", "allotments"]),
        (BUILT, "landuse", &["residential", "commercial", "industrial", "retail", "railway", "construction", "brownfield", "farmyard"]),
        (BUILT, "landuse", &["greenhouse_horticulture", "education", "religious", "garages", "depot"]),
        (BARE, "landuse", &["quarry", "landfill"]),
        (WATER, "landuse", &["reservoir", "basin"]),
        (WATER, "waterway", &["riverbank", "dock"]),
        (GRASS, "leisure", &["park", "golf_course", "pitch", "garden", "playground"]),
        (BUILT, "leisure", &["sports_centre", "stadium"]),
        (GRASS, "tourism", &["camp_site", "caravan_site"]),
        (GRASS, "aeroway", &["aerodrome"]),
        (BUILT, "aeroway", &["apron", "helipad"]),
        (BUILT, "amenity", &["parking", "school", "kindergarten", "college", "university", "hospital", "social_facility", "prison"]),
        (GRASS, "amenity", &["grave_yard"]),
        (BUILT, "power", &["substation"]),
        (BUILT, "man_made", &["wastewater_plant"]),
        // A line round something, what is under the ground or above it, who owns it, and what it is called.
        (UNKNOWN, "natural", &["cliff", "ridge", "coastline", "tree_row", "peak", "Wood", "woods", ""]),
        (UNKNOWN, "landuse", &["military", "winter_sports", "yes"]),
        (UNKNOWN, "leisure", &["nature_reserve", "track"]),
        (UNKNOWN, "aeroway", &["runway", "taxiway"]),
        (UNKNOWN, "building", &["yes"]),
        (UNKNOWN, "place", &["island", "locality"]),
        (UNKNOWN, "boundary", &["protected_area"]),
    ];
    let all: Vec<(u8, Vec<(&str, &str)>)> = kinds
        .iter()
        .flat_map(|(class, key, values)| values.iter().map(move |value| (*class, vec![("name", "natural"), (*key, *value)])))
        .chain([
            // What is there comes before what it is used for, in whatever order it is said.
            (TREES, vec![("landuse", "meadow"), ("natural", "wood")]),
            (BARE, vec![("natural", "sand"), ("leisure", "pitch")]),
            (GRASS, vec![("leisure", "park"), ("landuse", "grass")]),
            // Of `natural` nothing is known here, but of the other.
            (CROPS, vec![("natural", "ridge"), ("landuse", "farmland")]),
            // Wet woods are woods.
            (TREES, vec![("natural", "wetland"), ("wetland", "swamp")]),
            (MANGROVES, vec![("natural", "wetland"), ("wetland", "mangrove")]),
            (WETLAND, vec![("natural", "wetland"), ("wetland", "bog")]),
            // Water under the ground, and a line that ends where it began.
            (UNKNOWN, vec![("natural", "water"), ("tunnel", "culvert")]),
            (UNKNOWN, vec![("natural", "water"), ("location", "underground")]),
            (UNKNOWN, vec![("natural", "water"), ("covered", "yes")]),
            (UNKNOWN, vec![("amenity", "parking"), ("parking", "underground")]),
            (WATER, vec![("natural", "water"), ("tunnel", "no")]),
            // A basin that has water only after rain, unless somebody says that there is some.
            (UNKNOWN, vec![("landuse", "basin"), ("basin", "detention")]),
            (UNKNOWN, vec![("basin", "infiltration"), ("landuse", "basin")]),
            (WATER, vec![("landuse", "basin"), ("basin", "retention")]),
            (WATER, vec![("landuse", "basin"), ("basin", "detention"), ("natural", "water")]),
            (BUILT, vec![("man_made", "wastewater_plant"), ("basin", "detention"), ("landuse", "basin")]),
            (UNKNOWN, vec![("natural", "wood"), ("area", "no")]),
            (TREES, vec![("natural", "wood"), ("area", "yes")]),
        ])
        .collect();
    let mut map = Map::default();
    let corner = |i: usize| [(i % 12) as f64 * 5.0, (i / 12) as f64 * 5.0];
    for (i, (_, tags)) in all.iter().enumerate() {
        let [x, y] = corner(i);
        // Every other one as a relation.
        if i % 2 == 0 {
            map.ring(&square(x, y, 4.0), tags);
        } else {
            let way = map.ring(&square(x, y, 4.0), &[]);
            map.relation(&[(way, "outer")], &[&[("type", "multipolygon")], &tags[..]].concat());
        }
    }
    let shapes = shapes(&map, everything()).unwrap();
    for (i, (class, tags)) in all.iter().enumerate() {
        let [x, y] = corner(i);
        assert_eq!(shapes.at(place(x + 2.0, y + 2.0)), Some(*class), "{tags:?}");
        assert_eq!(shapes.at(place(x + 4.5, y + 2.0)), Some(UNKNOWN), "beside {tags:?}");
    }
    assert_eq!((shapes.left.len(), shapes.twice, shapes.outside), (0, 0, 0));
    // A route or a site with such a tag is no area.
    let mut map = Map::default();
    let way = map.ring(&square(0.0, 0.0, 4.0), &[]);
    map.relation(&[(way, "outer")], &[("type", "site"), ("landuse", "forest")]);
    assert_eq!(at(&map, [[2.0, 2.0]]), [UNKNOWN]);
}

/// In a wood there is a clearing: a meadow of its own, a hole in a relation, or both. And in it there are trees again.
#[test]
fn e2e_a_clearing_is_one_however_it_is_mapped() {
    let relation = |tags: Tags<'static>| [&[("type", "multipolygon")], tags].concat();
    let places = [[10.0, 10.0], [37.0, 50.0], [50.0, 50.0], [120.0, 50.0]];
    // The meadow comes first or last in the file: the smaller one is on top.
    for meadow_first in [true, false] {
        let mut map = Map::default();
        let areas = [(square(0.0, 0.0, 100.0), FOREST), (square(30.0, 30.0, 40.0), MEADOW)];
        for i in if meadow_first { [1, 0] } else { [0, 1] } {
            map.ring(&areas[i].0, areas[i].1);
        }
        assert_eq!(at(&map, places), [TREES, GRASS, GRASS, UNKNOWN]);
    }
    // A hole, whichever way round it goes and whatever it is called, and an island in that.
    for (inner, turned) in [("inner", false), ("inner", true), ("", false), ("outer", true)] {
        let mut map = Map::default();
        let mut hole = square(30.0, 30.0, 40.0);
        if turned {
            hole.reverse();
        }
        let ways = [square(0.0, 0.0, 100.0), hole, square(45.0, 45.0, 10.0)].map(|ring| map.ring(&ring, &[]));
        map.relation(&[(ways[0], "outer"), (ways[1], inner), (ways[2], "outer")], &relation(FOREST));
        assert_eq!(at(&map, places), [TREES, UNKNOWN, TREES, UNKNOWN], "{inner} {turned}");
    }
    // What the way round it says as well does not fill the hole. What the way round the hole says does.
    for (outer, inner, hole) in
        [(FOREST, &[][..], UNKNOWN), (WOOD, &[], UNKNOWN), (&[], MEADOW, GRASS), (WOOD, MEADOW, GRASS), (&[], WOOD, TREES)]
    {
        let mut map = Map::default();
        let ways = [map.ring(&square(0.0, 0.0, 100.0), outer), map.ring(&square(30.0, 30.0, 40.0), inner)];
        map.relation(&[(ways[0], "outer"), (ways[1], "inner")], &relation(FOREST));
        let shapes = shapes(&map, everything()).unwrap();
        assert_eq!(places.map(|[x, y]| shapes.at(place(x, y)).unwrap()), [TREES, hole, hole, UNKNOWN], "{outer:?} {inner:?}");
        assert_eq!(shapes.twice, usize::from(!outer.is_empty()));
        assert_eq!(shapes.count(), [1 + usize::from(!inner.is_empty()), if inner.is_empty() { 8 } else { 12 }]);
    }
    // If the way round it is something else, that is what shows through the hole.
    let mut map = Map::default();
    let ways = [map.ring(&square(0.0, 0.0, 100.0), MEADOW), map.ring(&square(30.0, 30.0, 40.0), &[])];
    map.relation(&[(ways[0], "outer"), (ways[1], "inner")], &relation(FOREST));
    assert_eq!(at(&map, places), [TREES, GRASS, GRASS, UNKNOWN]);
}

#[test]
fn e2e_the_smaller_one_is_on_top_and_water_and_ice_over_all() {
    let scene: [([Place; 4], Tags); 9] = [
        // A park in a town, a pitch in the park, and the ground of a school across the border of both.
        (square(0.0, 0.0, 50.0), TOWN),
        (square(10.0, 10.0, 20.0), &[("leisure", "park")]),
        (square(12.0, 12.0, 4.0), &[("natural", "sand"), ("leisure", "pitch")]),
        (square(25.0, 5.0, 10.0), &[("amenity", "school")]),
        // A wood half in a large lake, a glacier with rocks on it, and a lake on the ice.
        (square(60.0, 0.0, 30.0), LAKE),
        (square(80.0, 10.0, 15.0), WOOD),
        (square(0.0, 60.0, 40.0), GLACIER),
        (square(30.0, 70.0, 20.0), ROCK),
        (square(5.0, 65.0, 5.0), LAKE),
    ];
    let asked = [
        ([5.0, 5.0], BUILT),
        ([20.0, 20.0], GRASS),
        ([14.0, 14.0], BARE),
        ([27.0, 12.0], BUILT),
        ([27.0, 20.0], GRASS),
        ([70.0, 15.0], WATER),
        ([85.0, 15.0], WATER),
        ([92.0, 15.0], TREES),
        ([20.0, 80.0], ICE),
        ([35.0, 80.0], ICE),
        ([45.0, 80.0], BARE),
        ([7.0, 67.0], WATER),
    ];
    // In whatever order they are in the file.
    for turned in 0..scene.len() {
        let mut map = Map::default();
        (0..scene.len()).map(|i| scene[(i * 4 + turned) % scene.len()]).for_each(|(ring, tags)| _ = map.ring(&ring, tags));
        assert_eq!(at(&map, asked.map(|(place, _)| place)), asked.map(|(_, class)| class), "{turned}");
    }
    // Of two that are equally large and equally strong the one with the higher number is on top, and a relation over a way: always the same.
    let mut map = Map::default();
    map.ring(&square(0.0, 0.0, 4.0), MEADOW);
    map.ring(&square(0.0, 0.0, 4.0), WOOD);
    assert_eq!(at(&map, [[1.0, 1.0]]), [TREES]);
}

/// The ground of something with holes is what is left of it: a ring of meadows round a wood is smaller than that, and over its edge.
#[test]
fn e2e_holes_do_not_count_as_ground() {
    let mut map = Map::default();
    let ways = [map.ring(&square(0.0, 0.0, 60.0), &[]), map.ring(&square(4.0, 4.0, 52.0), &[]), map.ring(&square(20.0, 20.0, 4.0), &[])];
    map.relation(&[(ways[0], ""), (ways[1], ""), (ways[2], "")], &[("type", "multipolygon"), ("landuse", "meadow")]);
    map.ring(&square(2.0, 2.0, 50.0), WOOD);
    // (896 and 16 square thousandths of meadows, 2,500 of woods.)
    assert_eq!(at(&map, [[3.0, 3.0], [10.0, 10.0], [22.0, 22.0], [54.0, 54.0]]), [GRASS, TREES, GRASS, UNKNOWN]);
}

/// How large something is does not hang on how it is drawn: at which corner its rings begin, and whether two of them have a side or a corner
/// in common.
#[test]
fn e2e_an_area_is_as_large_as_what_is_filled() {
    let forest: Tags = &[("type", "multipolygon"), ("landuse", "forest")];
    let turned = |mut ring: [Place; 4], by: usize| {
        ring.rotate_left(by);
        ring
    };
    for turn in 0..4 {
        // A wood of two parts, 400 and 324, beside each other or corner to corner, and a village of 361 over the edge of the first. If the second
        // part were a hole in the first, or the first one in the second, the wood would be on top of the village.
        for [x, y] in [[20.0, 0.0], [-18.0, 0.0], [0.0, 20.0], [0.0, -18.0], [20.0, 20.0], [-18.0, -18.0], [20.0, -18.0]] {
            let mut map = Map::default();
            let parts = [map.ring(&square(0.0, 0.0, 20.0), &[]), map.ring(&turned(square(x, y, 18.0), turn), &[])];
            map.relation(&parts.map(|way| (way, "outer")), forest);
            map.ring(&square(0.5, 0.5, 19.0), TOWN);
            assert_eq!(at(&map, [[10.0, 10.0], [0.2, 10.0], [x + 9.0, y + 9.0]]), [BUILT, TREES, TREES], "{x} {y} {turn}");
        }
        // A wood of 900 with two holes of 200 that have a side in common: 500 are left, and a meadow of 620 is under them.
        let mut map = Map::default();
        let hole = |x: f64| [place(x, 5.0), place(x + 10.0, 5.0), place(x + 10.0, 25.0), place(x, 25.0)];
        let ways = [map.ring(&square(0.0, 0.0, 30.0), &[]), map.ring(&hole(5.0), &[]), map.ring(&turned(hole(15.0), turn), &[])];
        map.relation(&[(ways[0], "outer"), (ways[1], "inner"), (ways[2], "inner")], forest);
        map.ring(&[place(-0.5, -0.5), place(30.5, -0.5), place(30.5, 19.5), place(-0.5, 19.5)], MEADOW);
        assert_eq!(at(&map, [[2.0, 2.0], [10.0, 10.0], [20.0, 10.0], [2.0, 29.0]]), [TREES, GRASS, GRASS, TREES], "{turn}");
        // Of two with the same outline the one with the higher number is on top, and a relation over a way, wherever each of them begins.
        for other in 0..4 {
            for (first, second, class) in [(MEADOW, WOOD, TREES), (WOOD, MEADOW, GRASS)] {
                let mut map = Map::default();
                let slanting = [place(0.0, 0.0), place(7.0, 3.0), place(5.0, 9.0), place(-2.0, 4.0)];
                map.ring(&turned(slanting, turn), first);
                map.ring(&turned(slanting, other), second);
                assert_eq!(at(&map, [[2.0, 4.0]]), [class], "{turn} {other}");
                let way = map.ring(&turned(slanting, other), &[]);
                map.relation(&[(way, "")], &[&[("type", "multipolygon")], first].concat());
                map.ring(&turned(slanting, turn), second);
                let own = if first == WOOD { TREES } else { GRASS };
                assert_eq!(at(&map, [[2.0, 4.0]]), [own], "{turn} {other}");
            }
        }
    }
    // A way that crosses itself has two parts, and both are ground: 100 in all, with a pitch of 81 on one of them, and a town of 121 below.
    for turned in [false, true] {
        let mut map = Map::default();
        let place = |x: f64, y: f64| if turned { place(y, x) } else { place(x, y) };
        let ring = |[x, y]: [f64; 2], [a, b]: [f64; 2]| [place(x, y), place(a, y), place(a, b), place(x, b)];
        map.ring(&[place(0.0, 0.0), place(20.0, 10.0), place(20.0, 0.0), place(0.0, 10.0)], WOOD);
        map.ring(&ring([11.0, 0.5], [20.0, 9.5]), &[("leisure", "pitch")]);
        map.ring(&ring([-1.0, 0.0], [10.0, 11.0]), TOWN);
        let shapes = shapes(&map, everything()).unwrap();
        assert_eq!(shapes.left, []);
        let asked = [place(2.0, 5.0), place(10.5, 5.1), place(18.0, 5.0), place(8.0, 9.0)];
        assert_eq!(asked.map(|at| shapes.at(at).unwrap()), [TREES, TREES, GRASS, BUILT]);
    }
}

/// What has very many corners is measured in fewer strips, and is as large as it is nevertheless.
#[test]
fn e2e_what_has_thousands_of_corners_is_as_large_as_it_is() {
    // 100 wide and 100 high, but up to 80 its western edge goes in and out at 30,000 corners, by 5 on average. Upside down it is the same.
    let mut r = Random(26);
    let teeth: Vec<Place> = (0..=30_000).map(|i| place(r.between(0.0, 10.0), f64::from(i) / 375.0)).collect();
    for is_turned in [false, true] {
        let turned = |at: Place| if is_turned { Place::new(2 * place(0.0, 50.0).lat() - at.lat(), at.lon()).unwrap() } else { at };
        let others = [place(0.0, 80.0), place(0.0, 100.0), place(100.0, 100.0), place(100.0, 0.0)];
        let wood: Vec<Place> = teeth.iter().copied().chain(others).map(turned).collect();
        for (part, class) in [(0.999, GRASS), (1.001, TREES)] {
            let mut map = Map::default();
            let high = 96.0 * part;
            map.ring(&wood, WOOD);
            map.ring(&[place(0.0, 0.0), place(100.0, 0.0), place(100.0, high), place(0.0, high)], MEADOW);
            assert_eq!(at(&map, [[50.0, 50.0]]), [class], "{is_turned} {part}");
        }
    }
}

/// A relation may have others among its members. The areas of these say themselves what they are, so nothing is drawn for them, but whoever
/// makes a map hears of it.
#[test]
fn e2e_members_that_are_relations_are_not_followed_but_named() {
    let multipolygon = |tags: Tags<'static>| [&[("type", "multipolygon")], tags].concat();
    let mut map = Map::default();
    let [wood, clearing, more] = [square(0.0, 0.0, 20.0), square(5.0, 5.0, 10.0), square(20.0, 0.0, 10.0)].map(|ring| map.ring(&ring, &[]));
    let clearing = map.relation(&[(clearing, "outer")], &multipolygon(MEADOW));
    let more = map.relation(&[(more, "outer")], &multipolygon(ROCK));
    let wood =
        map.whole(&[(Id::Relation(clearing), "inner"), (Id::Way(wood), "outer"), (Id::Relation(more), "outer")], &multipolygon(FOREST));
    // Without a way of its own there is nothing to draw, whatever its members are. And what is left out is not named twice.
    let without = map.whole(&[(Id::Relation(wood), "outer")], &multipolygon(FOREST));
    let broken = map.whole(&[(Id::Relation(wood), "outer"), (Id::Way(4711), "outer")], &multipolygon(FOREST));
    // A border has whatever is in the country, and nobody has to hear of that.
    let border = map.ring(&square(0.0, 0.0, 40.0), &[]);
    let tags = [("boundary", "administrative"), ("admin_level", "2"), ("ISO3166-1", "HH")];
    map.whole(&[(Id::Way(border), "outer"), (Id::Relation(wood), "subarea")], &tags);
    let shapes = shapes(&map, Within::Country("HH")).unwrap();
    assert_eq!([[2.0, 2.0], [10.0, 10.0], [25.0, 5.0]].map(|[x, y]| shapes.at(place(x, y))), [Some(TREES), Some(GRASS), Some(BARE)]);
    assert_eq!(shapes.nested, [Id::Relation(wood)]);
    assert_eq!(shapes.left, [(Id::Relation(without), Left::NoWays), (Id::Relation(broken), Left::Missing)]);
}

/// Whatever is not whole is left out, with its number and the reason. Nothing else is touched by that.
#[test]
fn e2e_what_is_broken_is_left_out_and_named() {
    let mut map = Map::default();
    let multipolygon = |tags: Tags<'static>| [&[("type", "multipolygon")], tags].concat();
    let mut expected = Vec::new();
    let mut left = |id: Id, why: Left| expected.push((id, why));
    // A way that does not come back, one through a node that is not in the file, one that is a line there and back, and one of a single node.
    let row = map.row(&square(0.0, 0.0, 10.0));
    left(Id::Way(map.way(&row, WOOD)), Left::Open);
    left(Id::Way(map.way(&[row[0], row[1], 4711, row[3], row[0]], WOOD)), Left::Missing);
    left(Id::Way(map.way(&[row[0], row[1], row[0]], WOOD)), Left::Empty);
    left(Id::Way(map.way(&[row[0]], WOOD)), Left::Open);
    left(Id::Way(map.way(&[row[0], row[0]], WOOD)), Left::Empty);
    // Of a relation two ways that are not the whole way round, one that is not there, one with such a node, and none at all.
    let halves = [map.way(&row[..3], &[]), map.way(&[row[2], row[3]], &[])];
    left(Id::Relation(map.relation(&[(halves[0], "outer"), (halves[1], "outer")], &multipolygon(FOREST))), Left::Open);
    let rock = map.ring(&square(20.0, 0.0, 10.0), ROCK);
    left(Id::Relation(map.relation(&[(rock, "outer"), (9999, "inner")], &multipolygon(ROCK))), Left::Missing);
    let hole = map.way(&[row[0], row[1], 4711, row[0]], &[]);
    left(Id::Relation(map.relation(&[(rock, "outer"), (hole, "inner")], &multipolygon(ROCK))), Left::Missing);
    // (Of this one it was once said that nothing is inside of its outline. It has none.)
    left(Id::Relation(map.relation(&[], &multipolygon(FOREST))), Left::NoWays);
    // And what is right.
    map.ring(&square(40.0, 0.0, 10.0), MEADOW);
    let end = map.way(&[row[3], row[0]], &[]);
    map.relation(&[(halves[1], "outer"), (end, "outer"), (halves[0], "outer")], &multipolygon(GLACIER));

    let shapes = shapes(&map, everything()).unwrap();
    let (mut found, mut expected) = (shapes.left.clone(), expected);
    found.sort_unstable();
    expected.sort_unstable();
    assert_eq!(found, expected);
    // The rock says itself what it is, as nobody else can.
    assert_eq!((shapes.count()[0], shapes.twice), (3, 0));
    assert_eq!([[5.0, 5.0], [25.0, 5.0], [45.0, 5.0]].map(|[x, y]| shapes.at(place(x, y))), [Some(ICE), Some(BARE), Some(GRASS)]);
}

/// The border of a country, as a relation of two ways. In what is taken out of it another one lies.
fn border(map: &mut Map, code: &str, ring: &[Place; 4], hole: Option<&[Place; 4]>) -> i64 {
    let corners = map.row(ring);
    let ways = [map.way(&corners[..3], &[]), map.way(&[corners[0], corners[3], corners[2]], &[])];
    let hole = hole.map(|hole| (map.ring(hole, &[]), "inner"));
    let members: Vec<(i64, &str)> = ways.map(|way| (way, "outer")).into_iter().chain(hole).collect();
    map.relation(&members, &[("type", "boundary"), ("boundary", "administrative"), ("admin_level", "2"), ("ISO3166-1", code)])
}

#[test]
fn e2e_a_country_ends_at_its_border() {
    let mut map = Map::default();
    map.ring(&square(-40.0, -40.0, 180.0), WOOD);
    map.ring(&square(200.0, 200.0, 10.0), WOOD);
    border(&mut map, "AA", &square(0.0, 0.0, 100.0), Some(&square(40.0, 40.0, 20.0)));
    // Another one beside it, and the same one once more, with the sea. Whatever comes first in the file.
    border(&mut map, "BB", &square(-30.0, 0.0, 30.0), None);
    border(&mut map, "BB", &square(-30.0, -30.0, 60.0), None);
    border(&mut map, "CC", &square(-30.0, -30.0, 60.0), None);
    border(&mut map, "CC", &square(-30.0, 0.0, 30.0), None);
    let [a, b, c] = ["AA", "BB", "CC"].map(|code| shapes(&map, Within::Country(code)).unwrap());
    let asked = [[10.0, 10.0], [50.0, 50.0], [-10.0, 10.0], [-10.0, -10.0], [101.0, 10.0]].map(|[x, y]| place(x, y));
    assert_eq!(asked.map(|at| a.at(at)), [Some(TREES), None, None, None, None]);
    for one in [b, c] {
        assert_eq!(asked.map(|at| one.at(at)), [None, None, Some(TREES), None, None]);
    }
    // What a map has of it is the same, and nothing beyond it.
    assert_eq!((a.count()[0], a.outside), (2, 1));
    let cells = |shapes: &Shapes| (0..shapes.sheets().len()).flat_map(|i| shapes.classes(i)).filter(|class| *class == TREES).count();
    // 2,000 x 2,000 cells for a tenth of a degree.
    assert_eq!(cells(&a), 2000 * 2000 - 400 * 400);
    assert!(a.sheets().len() <= 9, "{}", a.sheets().len());
    let km = a.square_km(2).unwrap();
    let expected = 0.0096 * 111.2 * 111.2 * 46.05f64.to_radians().cos();
    assert!((km[usize::from(TREES)] / expected - 1.0).abs() < 1e-3 && km.iter().sum::<f64>() == km[usize::from(TREES)], "{km:?}");

    // One that nobody knows, one by another name for its code, one that is a state of one, and one whose border is not all there.
    assert_eq!(shapes(&map, Within::Country("DD")).err().unwrap(), "nothing in the file says that it is the border of DD");
    let mut map = Map::default();
    let way = map.ring(&square(0.0, 0.0, 10.0), &[]);
    let country = |level: &'static str, key: &'static str| {
        [("type", "boundary"), ("boundary", "administrative"), ("admin_level", level), (key, "EE")]
    };
    map.relation(&[(way, "outer")], &country("4", "ISO3166-1"));
    assert!(shapes(&map, Within::Country("EE")).is_err());
    let whole = map.relation(&[(way, "outer"), (4711, "outer")], &country("2", "ISO3166-1"));
    let why = shapes(&map, Within::Country("EE")).err().unwrap();
    assert_eq!(why, format!("the border of EE, relation {whole}, is not there as a whole: the file is not that of a country"));
    map.relation(&[(way, "outer")], &country("2", "ISO3166-1:alpha2"));
    assert_eq!(shapes(&map, Within::Country("EE")).unwrap().at(place(5.0, 5.0)), Some(UNKNOWN));
}

/// A country with an island at the other end of the Earth has the sheets of both, and none between them. The whole Earth is no country.
#[test]
fn e2e_a_country_may_be_in_two_places() {
    let mut map = Map::default();
    let home = map.ring(&square(0.0, 0.0, 200.0), WOOD);
    let away = [(-20.0, -175.0), (-20.0, -174.8), (-19.9, -174.8)].map(|(lat, lon)| Place::from_degrees(lat, lon).unwrap());
    let away = map.ring(&away, MEADOW);
    let tags = [("boundary", "administrative"), ("admin_level", "2"), ("ISO3166-1", "FF")];
    map.relation(&[(home, "outer"), (away, "outer")], &tags);
    // Round the Earth, 40 degrees wide.
    let round = [(-20.0, -179.0), (-20.0, 179.0), (20.0, 179.0), (20.0, -179.0)].map(|(lat, lon)| Place::from_degrees(lat, lon).unwrap());
    let round = map.ring(&round, &[]);
    map.relation(&[(round, "outer")], &[tags[0], tags[1], ("ISO3166-1", "GG")]);
    let shapes = shapes(&map, Within::Country("FF")).unwrap();
    let places: Vec<[u32; 2]> = shapes.sheets().iter().map(|sheet| sheet.place).collect();
    // 7 E, 46 N is where four sheets meet, and a fifth of a degree is four of them long. Those in the middle see nothing of the border.
    let home = |[x, y]: &[u32; 2]| (3739..=3744).contains(x) && (875..=880).contains(y);
    let is_all = (3740..3744).all(|x| (876..880).all(|y| places.contains(&[x, y])));
    // The triangle is in two rows of four, or it touches one more on some side.
    let rest = places.iter().filter(|place| !home(place)).count();
    assert!(is_all && (8..=15).contains(&rest) && places.iter().all(|at| home(at) || at[0] < 110), "{places:?}");
    assert!(places.is_sorted_by_key(|[x, y]| (*y, *x)), "{places:?}");
    assert!([[3741, 877], [3742, 878]].iter().all(|at| {
        let sheet = places.iter().position(|place| place == at).unwrap();
        shapes.classes(sheet).iter().all(|class| *class == TREES)
    }));
    let away = Place::from_degrees(-19.95, -174.83).unwrap();
    assert_eq!([place(20.0, 20.0), away].map(|at| shapes.at(at)), [Some(TREES), Some(GRASS)]);
    let ends = [(-90.0, -180.0), (90.0, 180.0)].map(|(lat, lon)| Place::from_degrees(lat, lon).unwrap());
    for within in [Within::Country("GG"), Within::Box(ends)] {
        assert_eq!(self::shapes(&map, within).err().unwrap(), "it is too large to be a country");
    }
}

/// SplitMix64.
struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ z >> 31) % n
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + self.below(1 << 40) as f64 / (1u64 << 40) as f64 * (high - low)
    }

    fn shuffle<T>(&mut self, list: &mut [T]) {
        for i in 1..list.len() {
            list.swap(i, self.below(i as u64 + 1) as usize);
        }
    }
}

/// Whether a place is inside of an odd number of rings, by the edges to the south of it and in another arithmetic than the assembler's.
/// `None` on an edge.
fn inside(rings: &[Vec<Place>], at: Place) -> Option<bool> {
    is_odd(rings.iter().flat_map(|ring| (0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()]])), at)
}

/// The same of edges, in whatever order they come and whatever belongs together.
fn is_odd(edges: impl Iterator<Item = [Place; 2]>, at: Place) -> Option<bool> {
    let mut odd = false;
    for edge in edges {
        let [a, b] = edge.map(|p| [i128::from(p.lon() - at.lon()), i128::from(p.lat() - at.lat())]);
        let turn = a[0] * b[1] - a[1] * b[0];
        if turn == 0 && a[0] * b[0] <= 0 && a[1] * b[1] <= 0 {
            return None;
        }
        // From west to east with the place on its left, or back with it on its right.
        if (a[0] <= 0) != (b[0] <= 0) {
            odd ^= (turn > 0) == (b[0] > a[0]);
        }
    }
    Some(odd)
}

/// Things that lie all over a country are named in the list of each of its sheets. A small file can have many of them, so the lists have a limit.
#[test]
fn e2e_a_small_file_cannot_ask_for_long_lists() {
    let mut map = Map::default();
    let all = 10.0;
    for _ in 0..200 {
        map.ring(&[place(0.0, 0.0), place(all, 0.0), place(0.0, all)], WOOD);
    }
    let [low, high] = [Place::new(-10_000_000, -10_000_000), Place::new(10_000_000, 10_000_000)].map(Option::unwrap);
    let wide = Within::Box([low, high]);
    let few = read(&map.file(), 1 << 20, wide).unwrap();
    assert!(few.sheets().len() > 1000, "{}", few.sheets().len());
    // Each of these goes from one end of it to the other.
    for i in 0..200 {
        map.ring(&[low, Place::new(9_000_000, 9_000_000 + i).unwrap(), Place::new(-9_000_000, 9_000_000).unwrap()], WOOD);
    }
    let why = read(&map.file(), 100_000, wide).err().unwrap();
    assert_eq!(why, "what is wanted lies over the sheets of the map more than 100000 times");
    assert!(read(&map.file(), 1 << 20, wide).is_ok());
}

/// Areas of up to 300 corners at random, of any size and across the borders of sheets, some with holes: each cell has the class of what is
/// uppermost at its middle, and so has every place that is asked for.
#[test]
fn e2e_every_cell_has_what_is_in_its_middle() {
    let mut r = Random(20_261_226);
    let mut map = Map::default();
    let mut all: Vec<(f64, u8, Vec<Vec<Place>>)> = Vec::new();
    let kinds = [(WOOD, TREES), (MEADOW, GRASS), (TOWN, BUILT), (ROCK, BARE), (LAKE, WATER), (GLACIER, ICE)];
    for _ in 0..60 {
        let (tags, class) = kinds[r.below(6) as usize];
        let [x, y, size] = [r.between(0.0, 100.0), r.between(0.0, 100.0), 2.0f64.powf(r.between(0.0, 5.5))];
        // A star with a hole of half its size: no two edges cross.
        let corners = 3 + r.below(300);
        let mut star = |size: f64| -> Vec<Place> {
            let turn = |i: u64| (i as f64 + 0.5) / corners as f64 * std::f64::consts::TAU;
            let far: Vec<f64> = (0..corners).map(|_| size * r.between(0.8, 1.0)).collect();
            (0..corners).map(|i| place(x + far[i as usize] * turn(i).cos(), y + far[i as usize] * turn(i).sin())).collect()
        };
        let mut rings = vec![star(size)];
        if corners % 3 == 0 && corners > 12 {
            rings.push(star(0.5 * size));
        }
        let ways: Vec<(i64, &str)> = rings.iter().map(|ring| (map.ring(ring, &[]), "outer")).collect();
        map.relation(&ways, &[&[("type", "multipolygon")], tags].concat());
        let ground = |ring: &Vec<Place>| {
            let at = |i: usize| [ring[i % ring.len()].lon(), ring[i % ring.len()].lat()].map(f64::from);
            let twice: f64 = (0..ring.len()).map(|i| (at(i), at(i + 1))).map(|(a, b)| (b[0] - a[0]) * (a[1] + b[1])).sum();
            twice.abs()
        };
        let size = 2.0 * ground(&rings[0]) - rings.iter().map(ground).sum::<f64>();
        all.push((size, class, rings));
    }
    // (All are near each other, so that a degree is as wide for one as for another, to 0.1 %.)
    all.sort_by(|a, b| (a.1 >= ICE).cmp(&(b.1 >= ICE)).then(b.0.total_cmp(&a.0)));
    assert!(
        all.windows(2).all(|two| (two[0].0 / two[1].0 - 1.0).abs() > 2e-3 || (two[0].1 >= ICE) != (two[1].1 >= ICE)),
        "two of one size"
    );
    let expected = |at: Place| {
        let mut class = UNKNOWN;
        for (_, own, rings) in &all {
            if inside(rings, at)? {
                class = *own;
            }
        }
        Some(class)
    };
    let shapes = shapes(&map, Within::Box([place(0.0, 0.0), place(100.0, 100.0)])).unwrap();
    let mut seen = std::collections::BTreeMap::<u8, usize>::new();
    for (number, sheet) in shapes.sheets().iter().enumerate() {
        let classes = shapes.classes(number);
        assert_eq!(classes.len(), 1_000_000);
        for _ in 0..8000 {
            let [column, row] = [r.below(1000), r.below(1000)];
            // Half a cell and whole ones: a cell is 500 steps wide.
            let middle = |sheet: u32, cell: u64| (i64::from(sheet) * 1000 + cell as i64) * 500 + 250;
            let lat = 900_000_000 - middle(sheet.place[1], row);
            let lon = middle(sheet.place[0], column) - 1_800_000_000;
            let at = Place::new(lat as i32, lon as i32).unwrap();
            let is_in =
                [at.lat() - place(0.0, 0.0).lat(), at.lon() - place(0.0, 0.0).lon()].iter().all(|steps| (0..1_000_000).contains(steps));
            let class = classes[(row * 1000 + column) as usize];
            if !is_in {
                assert_eq!((class, shapes.at(at)), (UNKNOWN, None), "{at:?}");
            } else if let Some(expected) = expected(at) {
                assert_eq!((class, shapes.at(at)), (expected, Some(expected)), "{at:?}");
                *seen.entry(class).or_default() += 1;
            }
        }
    }
    assert!(seen.len() == 7 && seen.values().all(|n| *n > 300), "{seen:?}");
}

/// Memory goes by what is wanted, and whoever calls says how much that may be. A map may have any number of other things.
#[test]
fn e2e_only_what_is_wanted_takes_memory() {
    const WANTED: usize = 200_000;
    let mut map = Map::default();
    // Woods of 1,000 corners each, and two other nodes for each of these.
    for wood in 0..WANTED / 1000 {
        let [x, y] = [(wood % 15) as f64 * 5.0, (wood / 15) as f64 * 5.0];
        let turn = |i: usize| i as f64 / 1000.0 * std::f64::consts::TAU;
        let round: Vec<Place> = (0..1000).map(|i| place(x + 2.0 * turn(i).cos(), y + 2.0 * turn(i).sin())).collect();
        map.ring(&round, WOOD);
        let road: Vec<Place> = (0..2000).map(|i| place(x, y + i as f64 * 0.001)).collect();
        map.row(&road);
    }
    let file = map.file();
    let scope = HeldScope::begin();
    let shapes = read(&file, WANTED + 1000, everything()).unwrap();
    let peak = scope.peak() as usize;
    assert_eq!(shapes.count(), [WANTED / 1000, WANTED]);
    // All ways are in one block of the file, and that is in memory twice. The other nodes alone would be 6 MB.
    assert!(peak < 40 * WANTED + 3_000_000, "{peak} bytes");
    assert_eq!(read(&file, WANTED - 1, everything()).err().unwrap(), format!("what is wanted has more than {} corners", WANTED - 1));
    // Broken files are refused with the gate's words, and what cannot be read with those of who reads.
    let why = read(&file[..file.len() - 1], WANTED + 1000, everything()).err().unwrap();
    assert!(why.starts_with("incomplete: it ends"), "{why}");
    let mut nothing = |_: Range<u64>, _: &mut Vec<u8>| Err("no such disk".to_string());
    let extract = Extract { size: 100, limit: 1 << 20, corners: 1, read: &mut nothing };
    assert_eq!(Shapes::new(extract, everything()).err().unwrap(), "no such disk");
}

/// Corners that many areas have in common, seven by seven of them, and 36 fields between these.
struct Net {
    corners: Vec<Place>,
}

impl Net {
    const SIDE: usize = 6;
    const FIELDS: usize = Self::SIDE * Self::SIDE;

    fn new(r: &mut Random) -> Self {
        let corner = |i: usize, r: &mut Random| {
            let [x, y] = [i % (Self::SIDE + 1), i / (Self::SIDE + 1)].map(|n| 10.0 * n as f64 + r.between(-2.0, 2.0));
            place(x, y)
        };
        Self { corners: (0..(Self::SIDE + 1).pow(2)).map(|i| corner(i, r)).collect() }
    }

    /// The numbers of the corners of a field, one after the other round it.
    fn round(field: usize) -> [usize; 4] {
        let first = field / Self::SIDE * (Self::SIDE + 1) + field % Self::SIDE;
        [first, first + 1, first + Self::SIDE + 2, first + Self::SIDE + 1]
    }

    /// How large a field is, and a place in it.
    fn field(&self, field: usize) -> (f64, Place) {
        let corners = Self::round(field).map(|i| [self.corners[i].lon(), self.corners[i].lat()].map(i64::from));
        let twice: i64 = (0..4).map(|i| [corners[i], corners[(i + 1) % 4]]).map(|[a, b]| (b[0] - a[0]) * (a[1] + b[1])).sum();
        let [lon, lat] = [0, 1].map(|i| corners.iter().map(|corner| corner[i]).sum::<i64>() / 4);
        (twice.abs() as f64 * (lat as f64 / 1e7).to_radians().cos(), Place::new(lat as i32, lon as i32).unwrap())
    }

    /// Ways round some fields, as many as it happens, each of them any piece of the outlines and in any direction. Some end where they begin.
    fn ways(r: &mut Random, fields: &[usize]) -> Vec<Vec<usize>> {
        // What is between two of them is no edge of both together.
        let mut edges = std::collections::BTreeSet::new();
        for corners in fields.iter().map(|field| Self::round(*field)) {
            for [a, b] in (0..4).map(|i| [corners[i], corners[(i + 1) % 4]]) {
                let edge = [a.min(b), a.max(b)];
                if !edges.remove(&edge) {
                    edges.insert(edge);
                }
            }
        }
        let mut edges: Vec<[usize; 2]> = edges.into_iter().collect();
        let mut ways = Vec::new();
        while !edges.is_empty() {
            let mut way = edges.swap_remove(r.below(edges.len() as u64) as usize).to_vec();
            // On to the next edge, or it ends here.
            while r.below(12) > 0 && way.first() != way.last() {
                let at = way[way.len() - 1];
                let next: Vec<usize> = (0..edges.len()).filter(|i| edges[*i].contains(&at)).collect();
                // (Every corner has an even number of edges, so there is one but at the first corner's own.)
                let Some(next) = (!next.is_empty()).then(|| next[r.below(next.len() as u64) as usize]) else { break };
                let [a, b] = edges.swap_remove(next);
                way.push(if a == at { b } else { a });
            }
            if r.below(2) == 0 {
                way.reverse();
            }
            ways.push(way);
        }
        ways
    }
}

/// A way through corners of a net.
struct Way {
    corners: Vec<usize>,
    /// Its own tags and class, if it says something.
    kind: Option<(Tags<'static>, u8)>,
}

/// What is made of ways, each with whether it is said to go round a hole. Some are named twice.
struct Relation {
    ways: Vec<(usize, bool)>,
    kind: (Tags<'static>, u8),
    /// Whether it has another relation among its members too.
    nested: bool,
}

/// Areas at random on a net. Numbers in the file are places in these lists, from 1 on.
struct Scene {
    net: Net,
    ways: Vec<Way>,
    relations: Vec<Relation>,
}

/// What is there: its number, class and edges, which fields are inside of it and how large these are together.
struct There {
    id: Id,
    class: u8,
    edges: Vec<[Place; 2]>,
    fields: Vec<bool>,
    size: f64,
}

impl Scene {
    fn new(r: &mut Random) -> Self {
        let kinds: [(Tags, u8); 6] = [(WOOD, TREES), (MEADOW, GRASS), (TOWN, BUILT), (ROCK, BARE), (LAKE, WATER), (GLACIER, ICE)];
        let net = Net::new(r);
        let (mut ways, mut relations) = (Vec::new(), Vec::new());
        for _ in 0..4 + r.below(8) {
            // Some fields of a rectangle, each in one of up to three parts that are drawn for themselves. Or one round the other: a hole in it,
            // and something in the hole.
            let is_nested = r.below(6) == 0;
            let from = [0; 2].map(|_: u64| r.below(5));
            let to = from.map(|from| from + 1 + r.below(5 - from));
            let parts = if is_nested { 1 } else { 1 + r.below(3) };
            let mut fields = vec![Vec::new(); parts as usize];
            for field in 0..Net::FIELDS {
                let at = [field % Net::SIDE, field / Net::SIDE].map(|n| n as u64);
                let from_edge = at.iter().map(|n| (*n).min(Net::SIDE as u64 - 1 - n)).min();
                let is_in =
                    if is_nested { from_edge != Some(1) } else { (0..2).all(|i| (from[i]..=to[i]).contains(&at[i])) && r.below(5) > 0 };
                if is_in {
                    fields[r.below(parts) as usize].push(field);
                }
            }
            let kind = kinds[r.below(6) as usize];
            let mut members = Vec::new();
            for fields in &fields {
                for corners in Net::ways(r, fields) {
                    members.push((ways.len(), r.below(3) == 0));
                    // Some ways say something, often the same as what is made of them.
                    let other = kinds[r.below(6) as usize];
                    ways.push(Way { corners, kind: [None, None, Some(kind), Some(other)][r.below(4) as usize] });
                }
            }
            // Up to three relations are made of the same ways, and some of these are named twice.
            for i in 0..1 + r.below(3) {
                if !members.is_empty() && r.below(3) == 0 {
                    let (way, is_hole) = members[r.below(members.len() as u64) as usize];
                    members.push((way, !is_hole));
                }
                r.shuffle(&mut members);
                let kind = if i == 0 { kind } else { kinds[r.below(6) as usize] };
                relations.push(Relation { ways: members.clone(), kind, nested: r.below(8) == 0 });
            }
        }
        // In any order in the file.
        let mut order: Vec<usize> = (0..ways.len()).collect();
        r.shuffle(&mut order);
        let number = |way: usize| order.iter().position(|other| *other == way).unwrap();
        relations.iter_mut().flat_map(|relation| &mut relation.ways).for_each(|way| way.0 = number(way.0));
        r.shuffle(&mut relations);
        let mut ways: Vec<Option<Way>> = ways.into_iter().map(Some).collect();
        let ways = order.iter().filter_map(|way| ways[*way].take()).collect();
        Self { net, ways, relations }
    }

    fn map(&self) -> Map {
        let mut map = Map::default();
        map.row(&self.net.corners);
        for Way { corners, kind } in &self.ways {
            let nodes: Vec<i64> = corners.iter().map(|corner| *corner as i64 + 1).collect();
            map.way(&nodes, kind.map_or(&[], |kind| kind.0));
        }
        for (i, Relation { ways, kind, nested }) in self.relations.iter().enumerate() {
            let role = |is_hole: bool| if is_hole { "inner" } else { ["outer", ""][i % 2] };
            let ways = ways.iter().map(|(way, is_hole)| (Id::Way(*way as i64 + 1), role(*is_hole)));
            let members: Vec<(Id, &str)> = nested.then_some((Id::Relation(1), "inner")).into_iter().chain(ways).collect();
            map.whole(&members, &[&[("type", "multipolygon")], kind.0].concat());
        }
        map
    }

    /// Everything that is there, what is left out, and how many ways a relation speaks for.
    fn expected(&self) -> (Vec<There>, Vec<(Id, Left)>, usize) {
        let edges_of = |way: usize| self.ways[way].corners.windows(2).map(|two| [0, 1].map(|i| self.net.corners[two[i]]));
        let fields: Vec<(f64, Place)> = (0..Net::FIELDS).map(|field| self.net.field(field)).collect();
        let there = |id: Id, class: u8, edges: Vec<[Place; 2]>| {
            let its: Vec<bool> = fields.iter().map(|(_, middle)| is_odd(edges.iter().copied(), *middle).unwrap()).collect();
            let size = its.iter().zip(&fields).filter(|(is_its, _)| **is_its).map(|(_, field)| field.0).sum();
            There { id, class, edges, fields: its, size }
        };
        let (mut all, mut left, mut is_said) = (Vec::new(), Vec::new(), vec![false; self.ways.len()]);
        for (i, relation) in self.relations.iter().enumerate() {
            let id = Id::Relation(i as i64 + 1);
            // A way that is named twice is meant once, and what is said first counts.
            let mut own: Vec<(usize, bool)> = Vec::new();
            for way in &relation.ways {
                if own.iter().all(|other| other.0 != way.0) {
                    own.push(*way);
                }
            }
            if own.is_empty() {
                left.push((id, Left::NoWays));
                continue;
            }
            let class = relation.kind.1;
            all.push(there(id, class, own.iter().flat_map(|(way, _)| edges_of(*way)).collect()));
            for (way, _) in own.iter().filter(|(way, is_hole)| !is_hole && self.ways[*way].kind.is_some_and(|kind| kind.1 == class)) {
                is_said[*way] = true;
            }
        }
        for (i, way) in self.ways.iter().enumerate().filter(|(i, _)| !is_said[*i]) {
            let (id, Some((_, class))) = (Id::Way(i as i64 + 1), way.kind) else { continue };
            if way.corners.first() == way.corners.last() {
                all.push(there(id, class, edges_of(i).collect()));
            } else {
                left.push((id, Left::Open));
            }
        }
        (all, left, is_said.iter().filter(|is_said| **is_said).count())
    }
}

/// Areas at random that have edges and corners in common: in one piece or in many, with holes in holes, made of ways that begin and end
/// anywhere, some of which are named twice, say something themselves or belong to several relations. What is where, is asked here of the edges
/// alone: from what is inside there is an odd number of them to one side. Nothing here knows what a ring is.
#[test]
fn e2e_areas_at_random_are_what_their_edges_say() {
    let mut r = Random(1_126_202);
    let (mut seen, mut met) = ([0usize; 12], [0usize; 5]);
    for n in 0..150 {
        let scene = Scene::new(&mut r);
        let map = scene.map();
        let (all, mut left, twice) = scene.expected();
        let nested: Vec<Id> =
            scene.relations.iter().zip(1..).filter(|(one, _)| one.nested && !one.ways.is_empty()).map(|(_, i)| Id::Relation(i)).collect();
        // Every third file has one kind in a block, and the others all kinds together.
        let file = if n % 3 == 0 { map.file() } else { map.mixed(1 + r.below(90) as usize) };
        let shapes = read(&file, 1 << 20, everything()).unwrap_or_else(|why| panic!("map {n}: {why}"));
        let mut found = shapes.left.clone();
        found.sort_unstable();
        left.sort_unstable();
        assert_eq!((found, shapes.twice, &shapes.nested, shapes.count()[0]), (left, twice, &nested, all.len()), "map {n}");

        let mut unclear = 0;
        for _ in 0..300 {
            let at = place(r.between(-4.0, 64.0), r.between(-4.0, 64.0));
            let is_in: Option<Vec<bool>> = all.iter().map(|one| is_odd(one.edges.iter().copied(), at)).collect();
            // (On an edge both would be right.)
            let Some(is_in) = is_in else { continue };
            let mut there: Vec<&There> = all.iter().zip(is_in).filter(|(_, is_in)| *is_in).map(|(one, _)| one).collect();
            // Water and ice over the others, then the smaller one, and of two that are the same the one with the higher number.
            let is_over = |one: &There| one.class == WATER || one.class == ICE;
            let by_size = |a: &There, b: &There| if a.fields == b.fields { std::cmp::Ordering::Equal } else { b.size.total_cmp(&a.size) };
            there.sort_by(|a, b| is_over(a).cmp(&is_over(b)).then(by_size(a, b)).then(a.id.cmp(&b.id)));
            if let [.., a, b] = there[..] {
                if is_over(a) == is_over(b) && a.class != b.class {
                    met[0] += usize::from(a.fields == b.fields);
                    // (What a degree of longitude is, is not the same here and there to the last bit.)
                    if a.fields != b.fields && (a.size / b.size - 1.0).abs() < 1e-3 {
                        unclear += 1;
                        continue;
                    }
                }
            }
            let expected = there.last().map_or(UNKNOWN, |top| top.class);
            let names: Vec<_> = there.iter().map(|one| (one.id, one.class, one.size)).collect();
            assert_eq!(shapes.at(at), Some(expected), "map {n}, {at:?}: {names:?}");
            seen[usize::from(expected)] += 1;
        }
        for (sum, n) in met[1..].iter_mut().zip([shapes.twice, shapes.left.len(), shapes.nested.len(), unclear]) {
            *sum += n;
        }
    }
    // All of that has happened, and what is not clear hardly ever.
    let of_each: Vec<usize> = [UNKNOWN, TREES, GRASS, BUILT, BARE, WATER, ICE].iter().map(|class| seen[usize::from(*class)]).collect();
    assert!(of_each.iter().all(|n| *n > 1000), "{of_each:?}");
    let [ties, twice, left, nested, unclear] = met;
    assert!(ties > 500 && twice > 500 && left > 500 && nested > 50 && unclear < 1000, "{met:?}");
}
