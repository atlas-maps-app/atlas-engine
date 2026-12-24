//! Where the names of countries stand and from how far away they are seen, against distances that are
//! worked out here in another way: from places all along coasts and borders, on a round Earth.
#![forbid(unsafe_code)]

use atlas_assembler::{Country, Edges, Town, names, write_names};
use atlas_geo::names::{Kind, LONGEST, Name, Names};
use atlas_geo::strokes::{LAST_RANK, seen_from};
use atlas_geo::{Areas, Lines, Place, WGS84_A};

/// SplitMix64.
struct Random(u64);

impl Random {
    fn between(&mut self, low: f64, high: f64) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        low + ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64 * (high - low)
    }
}

/// Degrees, latitude first.
type Degrees = [f64; 2];

fn place([lat, lon]: Degrees) -> Place {
    Place::from_degrees(lat, lon).expect("a place")
}

/// How far it is from one place to another one, in kilometres, along a great circle of a ball. The Earth
/// is no ball: close to the equator that is right to about half a percent.
fn km([lat, lon]: Degrees, [other_lat, other_lon]: Degrees) -> f64 {
    let [a, b, dlon] = [lat, other_lat, other_lon - lon].map(f64::to_radians);
    let half = |x: f64| (0.5 * x).sin().powi(2);
    2.0 * WGS84_A / 1000.0 * (half(b - a) + a.cos() * b.cos() * half(dlon)).sqrt().asin()
}

/// The coast and the border below, in pieces as short as on maps, a tenth of a degree: what is straight
/// from one place to the next one goes through the Earth.
fn edges() -> Edges {
    let finely = |[a, b]: [Degrees; 2]| (0..100).map(move |i| place([0, 1].map(|k| a[k] + f64::from(i) / 100.0 * (b[k] - a[k]))));
    let coast: Vec<Place> = (0..COAST.len()).flat_map(|i| finely([COAST[i], COAST[(i + 1) % COAST.len()]])).collect();
    let border = BORDER.windows(2).flat_map(|two| finely([two[0], two[1]])).chain([place(BORDER[2])]).collect::<Vec<Place>>();
    let ends = [coast.len(), border.len()].map(|end| vec![end as u32]);
    let [coast_ends, border_ends] = ends;
    Edges::new(&Areas::new(coast, coast_ends, vec![1]).unwrap(), &Lines::new(border, border_ends, vec![1]).unwrap())
}

fn country(text: &str, spots: &[Degrees], towns: &[Degrees]) -> Country {
    let [spots, towns] = [spots, towns].map(|all| all.iter().map(|at| place(*at)).collect());
    Country { text: text.into(), spots, towns }
}

fn town(text: &str, at: Degrees, level: f64, weight: f64) -> Town {
    Town { text: text.into(), place: place(at), level, weight }
}

/// An island like an hourglass, and a border through its eastern half.
const COAST: [Degrees; 6] = [[-6.0, 10.0], [-1.0, 16.0], [-5.0, 24.0], [5.0, 24.0], [1.0, 16.0], [4.0, 10.0]];
const BORDER: [Degrees; 3] = [[-4.5, 21.0], [0.5, 20.0], [4.0, 21.5]];

/// To the nearest of places all along them.
fn room(at: Degrees) -> f64 {
    const STEPS: i32 = 2000;
    let along = |[a, b]: [Degrees; 2]| {
        let part = move |i: i32| f64::from(i) / f64::from(STEPS);
        (0..=STEPS).map(move |i| km(at, [0, 1].map(|k| a[k] + part(i) * (b[k] - a[k])))).fold(f64::INFINITY, f64::min)
    };
    let coast = (0..COAST.len()).map(|i| [COAST[i], COAST[(i + 1) % COAST.len()]]);
    coast.chain(BORDER.windows(2).map(|two| [two[0], two[1]])).map(along).fold(f64::INFINITY, f64::min)
}

/// From how far away a name is seen, by how long it is: it is as soon as it is no longer than 3.6 times
/// what the country is large, `km`, where a letter is 9.4 pixels wide. That is so on its rank, and not on
/// the one before.
fn check_rank(name: &Name, km: f64) {
    let Name { text, rank, .. } = *name;
    let long = |rank: u8| text.chars().count() as f64 * 9.4 * seen_from(rank) / 1000.0;
    assert!(long(rank) <= 3.6 * km * 1.006, "{text}: {} km long on rank {rank}, for {km} km", long(rank));
    assert!(long(rank - 1) > 3.6 * km / 1.006, "{text}: seen on rank {rank}, but it would be only {} km long before", long(rank - 1));
}

/// It is seen until the country is as wide as 1024 pixels, to half a rank.
fn check_fills(name: &Name, km: f64) {
    let wide = 3.6 * km * 1000.0 / seen_from(name.fills);
    let half = 0.125f64.exp2() * 1.006;
    assert!((1024.0 / half..1024.0 * half).contains(&wide), "{}: {wide} pixels wide on rank {}, for {km} km", name.text, name.fills);
}

#[test]
fn e2e_a_name_stands_where_there_is_most_room_for_it() {
    let edges = edges();
    let mut random = Random(3);
    let mut seen = [false; 2];
    for _ in 0..60 {
        let spots: Vec<Degrees> = (0..4).map(|_| [random.between(-5.0, 5.0), random.between(10.0, 24.0)]).collect();
        let rooms: Vec<f64> = spots.iter().map(|at| room(*at)).collect();
        let most = rooms.iter().copied().fold(0.0, f64::max);
        if rooms.iter().filter(|room| **room > 0.98 * most).count() > 1 {
            continue; // too close to say here which one it is
        }
        let best = (0..4).find(|i| rooms[*i] == most).unwrap();
        // No towns: it is as large as there is room for its name.
        let made = names(&[country("Somewhere", &spots, &[])], &[], &edges).unwrap();
        let name = made.iter().next().unwrap();
        assert_eq!((name.place, name.kind, name.text), (place(spots[best]), Kind::Country, "Somewhere"), "{spots:?}: {rooms:?}");
        // (However small it is.)
        check_fills(&name, most);
        if name.rank < 22 {
            check_rank(&name, most);
        } else {
            assert_eq!(name.rank, 22, "later than the smallest one");
            assert!(9.0 * 9.4 * seen_from(21) / 1000.0 > 3.6 * most / 1.006, "{most} km, and yet seen as late as can be");
        }
        seen[usize::from(name.rank == 22)] = true;
    }
    assert_eq!(seen, [true; 2], "names of large places, and of small ones");
}

/// A map ends at 180 degrees and at the poles, and there it cuts through land. That is no coast.
#[test]
fn e2e_the_end_of_the_map_is_no_coast() {
    let ring = |corners: &[Degrees]| corners.iter().map(|at| place(*at)).collect::<Vec<Place>>();
    // An island on both sides of 180 degrees, and land around each pole as maps have it.
    let west = ring(&[[-4.0, -180.0], [4.0, -180.0], [4.0, -174.0], [-4.0, -174.0]]);
    let east = ring(&[[-4.0, 174.0], [4.0, 174.0], [4.0, 180.0], [-4.0, 180.0]]);
    let cap = |edge: f64, pole: f64| {
        let along = (-18..=18).map(|i| [edge, 10.0 * f64::from(i)]);
        ring(&along.chain([[pole, 180.0], [pole, 0.0], [pole, -180.0]]).collect::<Vec<Degrees>>())
    };
    let rings = [west, east, cap(-70.0, -90.0), cap(70.0, 90.0)];
    let ends: Vec<u32> = (1..=rings.len()).map(|i| rings[..i].concat().len() as u32).collect();
    let areas = Areas::new(rings.concat(), ends, vec![1, 2, 3, 4]).unwrap();
    let edges = Edges::new(&areas, &Lines::new(vec![], vec![], vec![]).unwrap());
    // Of three places the first one is always the farthest from a coast.
    for spots in [
        // It lies on an end of the map, or next to one.
        [[0.0, 180.0], [0.0, 177.0], [0.0, -176.0]],
        [[0.5, -179.9], [0.0, 176.5], [3.0, 178.0]],
        [[-90.0, 0.0], [-80.0, 100.0], [-75.0, 180.0]],
        [[89.9, 180.0], [79.0, -60.0], [81.0, 179.0]],
        // It does not, and is closer to a corner than one that is half a degree from the middle of a long
        // coast, and than one that is as close to the last coast of the ring, which goes back to its beginning.
        [[2.2, -175.8], [0.0, -174.5], [-3.5, -177.0]],
        // One is a degree away from a coast that comes from the end of the map.
        [[2.2, -175.8], [3.0, -177.5], [0.0, -174.5]],
    ] {
        for turn in 0..3 {
            let mut turned = spots;
            turned.rotate_left(turn);
            let made = names(&[country("Middle", &turned, &[])], &[], &edges).unwrap();
            assert_eq!(made.iter().next().unwrap().place, place(spots[0]), "{turned:?}");
        }
    }
}

#[test]
fn e2e_a_country_is_as_large_as_its_towns_are_apart() {
    let edges = edges();
    let spot = [0.1, 16.1]; // in the neck of the hourglass, with room for 110 km
    let narrow = room(spot);
    assert!((90.0..120.0).contains(&narrow), "{narrow}");
    let mut random = Random(5);
    for count in [1, 2, 3, 6, 9] {
        for _ in 0..6 {
            // Some of them all in one corner, one or two far away.
            let mut towns: Vec<Degrees> = (0..count).map(|_| [random.between(-3.0, 2.0), random.between(20.0, 23.0)]).collect();
            towns[0] = [random.between(-20.0, 20.0), random.between(-60.0, 60.0)];
            // Of the distances from the town that is nearest to all together, itself among them, the one in
            // the middle.
            let from = |at: &Degrees| {
                let mut far: Vec<f64> = towns.iter().map(|to| km(*at, *to)).collect();
                far.sort_by(f64::total_cmp);
                (far.iter().sum::<f64>(), far[count / 2])
            };
            let (_, half) = towns.iter().map(from).min_by(|one, other| one.0.total_cmp(&other.0)).unwrap();
            let made = names(&[country("Nowhere Land", &[spot], &towns)], &[], &edges).unwrap();
            let name = made.iter().next().unwrap();
            // (Two towns are both the nearest one. The Earth is no ball, and through it is shorter than
            // along it: for what is far away that is seen, for a few hundred kilometres it is not.)
            if half < 1500.0 && name.rank < 22 {
                check_rank(&name, half.max(narrow));
                check_fills(&name, half.max(narrow));
            }
        }
    }
    // One town alone, or some close together, say little: then it is as large as the room around its name.
    let wide = [0.0, 22.0];
    for towns in [&[[0.5, 21.0]][..], &[[0.5, 21.0], [0.5, 21.2], [0.7, 21.0], [0.6, 21.1]]] {
        let made = names(&[country("Land", &[wide], towns)], &[], &edges).unwrap();
        let name = made.iter().next().unwrap();
        assert!(name.rank < 22 && room(wide) > 150.0, "{}", name.rank);
        check_rank(&name, room(wide));
    }
    // A name of twice as many letters, on the same country, is seen when that is twice as close.
    let rank = |text| names(&[country(text, &[[0.0, 22.5]], &[])], &[], &edges).unwrap().iter().next().unwrap().rank;
    assert_eq!(rank("Abcdefgh"), rank("Abcd") + 4);
    assert_eq!(rank("Äüößéñçø"), rank("Abcdefgh"), "letters count, not bytes");
}

/// From one place to another one on a flat map: kilometres to the east and to the north. That is right to a
/// percent this close to the equator.
fn flat([lat, lon]: Degrees, [other_lat, other_lon]: Degrees) -> [f64; 2] {
    [(other_lon - lon) * 111.32 * (0.5 * (lat + other_lat)).to_radians().cos(), (other_lat - lat) * 110.57]
}

/// How far it is to the nearest coast or border on that map.
fn flat_room(at: Degrees) -> f64 {
    let coast = (0..COAST.len()).map(|i| [COAST[i], COAST[(i + 1) % COAST.len()]]);
    let far = |ends: [Degrees; 2]| {
        let [[a, b], [c, d]] = ends.map(|end| flat(at, end));
        let t = (-(a * (c - a) + b * (d - b)) / ((c - a).powi(2) + (d - b).powi(2))).clamp(0.0, 1.0);
        (a + t * (c - a)).hypot(b + t * (d - b))
    };
    coast.chain(BORDER.windows(2).map(|two| [two[0], two[1]])).map(far).fold(f64::INFINITY, f64::min)
}

/// Which country a place is in: west of the border, or east of it, or in the sea.
fn part([lat, lon]: Degrees) -> Option<bool> {
    let coast = (0..COAST.len()).map(|i| [COAST[i], COAST[(i + 1) % COAST.len()]]);
    let passed = coast.filter(|[a, b]| (a[0] > lat) != (b[0] > lat) && a[1] + (lat - a[0]) / (b[0] - a[0]) * (b[1] - a[1]) > lon);
    let [a, b] = if lat < BORDER[1][0] { [BORDER[0], BORDER[1]] } else { [BORDER[1], BORDER[2]] };
    (passed.count() % 2 == 1).then(|| lon < a[1] + (lat - a[0]) / (b[0] - a[0]) * (b[1] - a[1]))
}

/// A name on that map: its place, the ranks on which it is seen, and how far it reaches to the west and to
/// the east, in pixels.
struct Shown {
    at: Degrees,
    ranks: [f64; 2],
    reach: [f64; 2],
}

/// What is said against a place for the name of a country, as `docs/parts/assembler.md` has it: for how many
/// ranks other names are hidden there or hide it, those that are seen later the less, that it has less room than
/// there could be, and how far it is from where most of it is. (The country is as large as it is, in
/// kilometres: 1.8 times that is from its middle to its end.)
fn against(at: Degrees, label: &Shown, size: f64, others: &[Shown], first: f64) -> f64 {
    let hidden = |other: &Shown| {
        let [east, north] = flat(at, other.at);
        let beside = if east > 0.0 { label.reach[1] + 8.0 + other.reach[0] } else { label.reach[0] + 8.0 + other.reach[1] };
        // Out of each other's way when so many metres are a pixel.
        let pixel = 1000.0 * (east.abs() / beside).max(north.abs() / 24.0);
        let until = (4.0 * (156_543.03 / pixel).log2()).min(label.ranks[1]).min(other.ranks[1]);
        let from = label.ranks[0].max(other.ranks[0]);
        (until - from).max(0.0) * 0.5f64.powf((from - first) / 4.0)
    };
    let [east, north] = flat(label.at, at);
    let room = 1.0 - flat_room(at) / flat_room(label.at);
    others.iter().map(hidden).sum::<f64>() + 4.0 * room.max(0.0) + 8.0 * east.hypot(north) / (1.8 * size)
}

/// Of all places in its country that have at least half as much room as the best one, and that one comes to
/// from there without passing through a narrower place, none is much better for its name.
#[test]
fn e2e_the_name_of_a_country_hides_as_little_as_it_can() {
    let edges = edges();
    let mut random = Random(8);
    let (mut moved, mut sums) = (0, [0.0; 2]);
    for n in 0..800 {
        let spot = [random.between(-4.0, 4.0), random.between(10.5, 23.5)];
        let most = flat_room(spot);
        // (Half of them small, for there it matters what is far away.)
        let Some(side) = part(spot).filter(|_| most > 40.0 && (n % 4 < 2 || most < 100.0)) else { continue };
        // Its towns are close together, so it is as large as there is room for its name.
        let mut near = |far: f64| [spot[0] + random.between(-far, far), spot[1] + random.between(-far, far)];
        let own: Vec<Degrees> = (0..3).map(|_| near(0.1)).collect();
        let others: Vec<Degrees> = (0..n % 12).map(|_| near(3.0)).collect();
        // In every other view there is a larger country, whose name is in its place before.
        let larger = country("Larger", &[near(3.0)], &[[0.0, 0.0], [0.0, 5.0], [0.0, 10.0]]);
        let mut towns: Vec<Town> = own.iter().map(|at| town("Own", *at, 7.0, 1.0)).collect();
        towns.extend(others.iter().enumerate().map(|(i, at)| town(&"Somewhere"[..3 + i % 7], *at, random.between(3.0, 8.0), 1.0)));
        let countries = [larger, country("Smaller", &[spot], &own)];
        let made = names(&countries[1 - n % 2..], &towns, &edges).unwrap();
        let first = names(&countries[..1], &towns, &edges).unwrap();
        let degrees = |place: Place| [place.lat(), place.lon()].map(|n| f64::from(n) / f64::from(Place::DEGREE));
        let mut others: Vec<Shown> = towns
            .iter()
            .map(|town| {
                let long = 7.6 * town.text.len() as f64;
                Shown { at: degrees(town.place), ranks: [(4.0 * town.level).round(), 255.0], reach: [4.0, 4.0 + long] }
            })
            .collect();
        let shown = |name: Name, at: Degrees| {
            let half = 4.7 * name.text.len() as f64;
            Shown { at, ranks: [name.rank, name.fills].map(f64::from), reach: [half; 2] }
        };
        let of = |text: &str| made.iter().find(|name| name.text == text);
        others.extend(of("Larger").map(|name| shown(name, degrees(name.place))));
        // The larger one does not care for the smaller one.
        assert!(n % 2 == 0 || first.iter().any(|name| Some(name) == of("Larger")), "{n}: {:?}", of("Larger"));
        let name = of("Smaller").unwrap();
        let (label, chosen) = (shown(name, spot), degrees(name.place));

        // It has not left its country, and it has room.
        assert_eq!(part(chosen), Some(side), "{n}: from {spot:?} to {chosen:?}");
        assert!(flat_room(chosen) > 0.49 * most, "{n}: room for {} km, not for half of {most}", flat_room(chosen));
        // Other places, up to five times as far away as it has room.
        let far = 5.0 * most / 111.0;
        let anywhere = (0..2000).map(|_| [spot[0] + random.between(-far, far), spot[1] + random.between(-far, far)]);
        // (The neck of the hourglass has room for 108 km: a name that needs more does not pass.)
        let passes = |at: &Degrees| 0.5 * most < 95.0 || (at[1] < 16.0) == (spot[1] < 16.0);
        let could = |at: &Degrees| part(*at) == Some(side) && passes(at) && flat_room(*at) > 0.51 * most;
        let places: Vec<Degrees> = anywhere.filter(could).chain([spot, chosen]).collect();
        // The one that is hidden first is the measure for the others.
        let hides = |at: Degrees, other: &Shown| against(at, &Shown { at, ..shown(name, at) }, 1.0, std::slice::from_ref(other), 0.0) > 0.0;
        let met = others.iter().filter(|other| places.iter().any(|at| hides(*at, other)));
        let first = met.map(|other| other.ranks[0].max(label.ranks[0])).fold(f64::INFINITY, f64::min);
        let against = |at: &Degrees| against(*at, &label, most, &others, first);
        let best = places.iter().map(against).fold(f64::INFINITY, f64::min);
        let [before, now] = [spot, chosen].map(|at| against(&at));
        assert!(now < best + 0.4 && places.len() > 30, "{n}: {now} at {chosen:?}, and {best} at one of {} other places", places.len());
        sums = [sums[0] + before, sums[1] + now];
        moved += usize::from(chosen != spot);
    }
    assert!(moved > 300 && sums[1] < 0.35 * sums[0], "{moved} names moved, for {} instead of {}", sums[1], sums[0]);
    // Where nothing is in its way it stays where there is most room.
    let alone = names(&[country("Smaller", &[[0.0, 13.0]], &[])], &[town("Far", [40.0, 90.0], 4.0, 1.0)], &edges).unwrap();
    assert_eq!(alone.iter().find(|name| name.kind == Kind::Country).unwrap().place, place([0.0, 13.0]));
}

#[test]
fn e2e_names_are_in_the_order_in_which_they_matter() {
    let edges = edges();
    let far = [[0.0, -80.0], [0.0, 80.0], [2.0, 0.0]];
    let countries = [
        // As large as can be, and as small.
        country("Everywhere", &[[0.0, 22.5]], &far),
        country("X", &[[0.0, 16.0]], &[]),
        country("Yz", &[[0.0, 22.5]], &[]),
    ];
    let ranks: Vec<u8> =
        countries.iter().map(|one| names(std::slice::from_ref(one), &[], &edges).unwrap().iter().next().unwrap().rank).collect();
    assert!(ranks[0] == 0 && ranks[1] > 0 && ranks[2] > 0, "{ranks:?}");
    // Of two that are seen together the larger one comes first, also if there is less room for its name.
    let (narrow, wide) = ([0.1, 16.1], [0.0, 22.5]);
    let long = country("Zigzag", &[narrow], &[[0.0, 14.4], [0.0, 16.0], [0.0, 17.6]]);
    let two = names(&[country("Abroad", &[wide], &[]), long], &[], &edges).unwrap();
    let said: Vec<(&str, u8)> = two.iter().map(|name| (name.text, name.rank)).collect();
    assert!(room(narrow) < 0.7 * room(wide) && km([0.0, 14.4], [0.0, 16.0]) > 1.05 * room(wide));
    assert_eq!(said, [("Zigzag", 16), ("Abroad", 16)]);
    // On a coast there is no room at all, but the name of what is there is gone some day.
    let cape = names(&[country("Cape", &[COAST[0]], &[])], &[], &edges).unwrap();
    assert!(cape.iter().all(|name| (name.rank, name.fills) == (22, 254)), "{cape:?}");
    let level = |rank: u8| f64::from(rank) / 4.0;
    let towns = [
        town("Little", [1.0, 11.0], level(ranks[1]), 5.0),
        town("Large", [2.0, 12.0], level(ranks[1]), 5e6),
        town("Late", [3.0, 13.0], 15.5, 9e9),
        // A sixteenth of a level more or less is nothing. Twice the same, but for the place.
        town("First", [2.0, 13.0], 0.12, 1.0),
        town("Twin", [2.0, 15.0], level(ranks[1]), 5e6),
        town("Twin", [2.0, 14.0], level(ranks[1]), 5e6),
        // As large as others, and before them by its name alone.
        town("Also", [2.5, 16.0], level(ranks[1]), 5e6),
    ];
    let made = names(&countries, &towns, &edges).unwrap();
    let order: Vec<(&str, u8)> = made.iter().map(|name| (name.text, name.rank)).collect();
    let mut expected = vec![("Everywhere", 0), ("First", 0), ("X", ranks[1])];
    expected.extend(["Also", "Large", "Twin", "Twin", "Little"].map(|text| (text, ranks[1])));
    expected.insert(if ranks[2] < ranks[1] { 2 } else { expected.len() }, ("Yz", ranks[2]));
    expected.push(("Late", LAST_RANK));
    assert_eq!(order, expected);
    let twins: Vec<Place> = made.iter().filter(|name| name.text == "Twin").map(|name| name.place).collect();
    assert_eq!(twins, [place([2.0, 14.0]), place([2.0, 15.0])]);
    assert!(made.iter().all(|name| (name.kind == Kind::Country) == ["Everywhere", "X", "Yz"].contains(&name.text)));
    assert!(made.iter().all(|name| (name.kind == Kind::Town) == (name.fills == u8::MAX)), "a town fills no picture");

    // The same file, in whatever order all of it is given.
    let file = write_names(&made);
    for turn in 1..6 {
        let (mut countries, mut towns) = (countries.to_vec(), towns.to_vec());
        countries.rotate_left(turn % 3);
        towns.rotate_left(turn);
        towns.swap(0, turn);
        assert_eq!(write_names(&names(&countries, &towns, &edges).unwrap()), file, "{turn}");
    }
    assert_eq!(atlas_gate::names(&file, 1 << 20).unwrap(), made);
}

/// The way through a file, whose format the reader's own tests write for themselves.
#[test]
fn e2e_names_are_read_as_they_were_written() {
    let long = format!("{}h", "Å".repeat(LONGEST / 2));
    let all = [
        (Kind::Town, 0, [-90.0, -180.0], "Łódź"),
        (Kind::Country, 0, [90.0, 180.0], "Côte d’Ivoire"),
        (Kind::Country, 17, [-12.3456789, 98.7654321], "Å"),
        (Kind::Town, LAST_RANK, [12.0, -34.0], &long),
    ];
    let mut names = Names::with_room(4, 100);
    for (kind, rank, at, text) in all {
        // (One that is gone as soon as it is seen, and one that is never gone.)
        let fills = if kind == Kind::Country { rank + 1 } else { u8::MAX };
        names.push(Name { kind, rank, fills, place: place(at), text }).unwrap();
    }
    assert_eq!(names.iter().last().unwrap().text.len(), LONGEST);
    assert_eq!(atlas_gate::names(&write_names(&names), 1 << 20), Ok(names));
}

#[test]
fn e2e_what_cannot_be_a_name_is_refused() {
    let edges = edges();
    let refused = |countries: &[Country], towns: &[Town]| names(countries, towns, &edges).map(|made: Names| made.len()).unwrap_err();
    assert_eq!(refused(&[country("Atlantis", &[], &[[0.0, 20.0]])], &[]), "Atlantis: a country without a place for its name");
    for level in [-0.2, 64.0, f64::NAN, f64::INFINITY] {
        let why = refused(&[], &[town("Brigadoon", [0.0, 20.0], level, 1.0)]);
        assert!(why.starts_with("Brigadoon: a town that is seen from level"), "{why}");
    }
    assert_eq!(refused(&[], &[town("Late", [0.0, 20.0], 15.7, 1.0)]), "Late: a name of a rank beyond the last one");
    let long = "Llanfair".repeat(8);
    assert_eq!(refused(&[], &[town(&long, [0.0, 20.0], 3.0, 1.0)]), format!("{long}: a name without text, or with too much"));
    assert_eq!(refused(&[], &[town("New  York", [0.0, 20.0], 3.0, 1.0)]), "New  York: a name with more than letters and single spaces");
}
