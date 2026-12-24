//! Where the names of countries and seas stand and from how far away they are seen, against distances
//! that are worked out here in another way: from places all along coasts and borders, on a round Earth.
#![forbid(unsafe_code)]

use atlas_assembler::{Country, Dry, Edges, Sea, Town, names, names_with_seas, write_names};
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
    against_with(&flat_room, at, label, size, others, first)
}

/// The same where there is as much room as this says.
fn against_with(room: &dyn Fn(Degrees) -> f64, at: Degrees, label: &Shown, size: f64, others: &[Shown], first: f64) -> f64 {
    let hidden = |other: &Shown| {
        let [east, north] = flat(at, other.at);
        let beside = if east > 0.0 { label.reach[1] + 8.0 + other.reach[0] } else { label.reach[0] + 8.0 + other.reach[1] };
        // Out of each other's way when so many metres are a pixel.
        let pixel = 1000.0 * (east.abs() / beside).max(north.abs() / 24.0);
        let until = (4.0 * (156_543.03 / pixel).log2()).min(label.ranks[1]).min(other.ranks[1]);
        let from = label.ranks[0].max(other.ranks[0]);
        // (Where none of them meets it nobody is the first.)
        if until > from { (until - from) * 0.5f64.powf((from - first) / 4.0) } else { 0.0 }
    };
    let [east, north] = flat(label.at, at);
    let room = 1.0 - room(at) / room(label.at);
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

/// Rings on the map: all around a pole they go along its ends, and what lies on both sides of the 180th
/// meridian has one on each.
type Rings = Vec<Vec<Degrees>>;

/// The outline of what is between two corners on the map.
fn between([[south, west], [north, east]]: [Degrees; 2]) -> Rings {
    vec![vec![[south, west], [south, east], [north, east], [north, west]]]
}

/// By how often a way to the north meets an outline.
fn inside(rings: &Rings, [lat, lon]: Degrees) -> bool {
    let edges = rings.iter().flat_map(|ring| (0..ring.len()).map(|i| (ring[i], ring[(i + 1) % ring.len()])));
    let north = |(a, b): (Degrees, Degrees)| (a[1] <= lon) != (b[1] <= lon) && a[0] + (lon - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) > lat;
    edges.filter(|edge| north(*edge)).count() % 2 == 1
}

/// Which way a place is from the middle of a ball.
fn way([lat, lon]: Degrees) -> [f64; 3] {
    let [(up, out), (east, on)] = [lat, lon].map(|angle| angle.to_radians().sin_cos());
    [out * on, out * east, up]
}

/// Places all along its outlines, but for the ends of the map, three kilometres apart at most.
fn coast_of(rings: &Rings) -> Vec<[f64; 3]> {
    let end = |[lat, lon]: Degrees| lon.abs() == 180.0 || lat.abs() == 90.0;
    let edges = rings.iter().flat_map(|ring| (0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()]]));
    let along = |[a, b]: [Degrees; 2]| {
        let steps = (40.0 * (b[0] - a[0]).hypot(b[1] - a[1])).ceil() as i32;
        (0..steps).map(move |i| way([0, 1].map(|k| a[k] + f64::from(i) / f64::from(steps) * (b[k] - a[k]))))
    };
    edges.filter(|[a, b]| !(end(*a) && end(*b))).flat_map(along).collect()
}

/// How far it is from a place to the nearest one of those, kilometres.
fn room_in(coast: &[[f64; 3]], at: Degrees) -> f64 {
    let at = way(at);
    let nearest = coast.iter().map(|other| (0..3).map(|k| at[k] * other[k]).sum::<f64>()).fold(-1.0, f64::max);
    WGS84_A / 1000.0 * nearest.min(1.0).acos()
}

/// The most room there is anywhere in what all of these enclose: on a grid, and then on finer ones around those
/// places that have nearly as much as the best one.
fn most_room(all_of: &[&Rings], coast: &[[f64; 3]]) -> f64 {
    let ends = |k: usize| {
        let all = |rings: &Rings| {
            let all = || rings.iter().flatten().map(|at| at[k]);
            [all().fold(f64::INFINITY, f64::min), all().fold(f64::NEG_INFINITY, f64::max)]
        };
        all_of.iter().map(|rings| all(rings)).reduce(|one, other| [one[0].max(other[0]), one[1].min(other[1])]).expect("an outline")
    };
    let ([south, north], [west, east]) = (ends(0), ends(1));
    let look = |at: Degrees| (if all_of.iter().all(|rings| inside(rings, at)) { room_in(coast, at) } else { 0.0 }, at);
    let mut step = [(north - south) / 40.0, (east - west) / 40.0];
    let grid = |i: i32| [south + f64::from(i / 41) * step[0], west + f64::from(i % 41) * step[1]];
    let mut all: Vec<(f64, Degrees)> = (0..41 * 41).map(grid).map(look).collect();
    let most = |all: &[(f64, Degrees)]| all.iter().map(|one| one.0).fold(0.0, f64::max);
    for _ in 0..3 {
        let enough = 0.93 * most(&all);
        step = step.map(|step| step / 3.0);
        let around = |(_, [lat, lon]): (f64, Degrees)| {
            (0..9).map(move |i| [lat + f64::from(i / 3 - 1) * step[0], lon + f64::from(i % 3 - 1) * step[1]])
        };
        all = all.into_iter().filter(|one| one.0 > enough).flat_map(around).map(look).collect();
    }
    most(&all)
}

/// A water with a coast that goes in and out all around, `wide` degrees from its middle or so, and islands
/// in it. The ends of straight pieces are a degree apart, or less.
fn water(random: &mut Random, [lat, lon]: Degrees, wide: f64) -> Rings {
    let mut coast = |[lat, lon]: Degrees, wide: f64, deep: f64| {
        let waves: Vec<[f64; 2]> = (2..7).map(|_| [random.between(0.0, deep), random.between(0.0, 6.3)]).collect();
        let corner = |i: i32| {
            let angle = f64::from(i) * std::f64::consts::TAU / 90.0;
            let wave = |(n, [high, from]): (usize, &[f64; 2])| high * (angle * (n + 2) as f64 + from).sin();
            let far = wide * (1.0 + waves.iter().enumerate().map(wave).sum::<f64>());
            [lat + far * angle.sin(), lon + far * angle.cos() / lat.to_radians().cos()]
        };
        (0..90).map(corner).collect::<Vec<Degrees>>()
    };
    let mut rings = vec![coast([lat, lon], wide, 0.18)];
    for (south, east) in [(0.3, 0.1), (-0.25, 0.3), (0.05, -0.35)] {
        rings.push(coast([lat + south * wide, lon + east * wide / lat.to_radians().cos()], 0.07 * wide, 0.1));
    }
    rings
}

/// Rings that are one area together.
fn areas_of(rings: &Rings) -> Areas {
    let ends = rings.iter().scan(0, |end, ring| {
        *end += ring.len() as u32;
        Some(*end)
    });
    Areas::new(rings.iter().flatten().map(|at| place(*at)).collect(), ends.collect(), vec![rings.len() as u32]).expect("areas")
}

fn degrees(place: Place) -> Degrees {
    [place.lat(), place.lon()].map(|steps| f64::from(steps) / f64::from(Place::DEGREE))
}

fn nothing() -> Areas {
    Areas::new(vec![], vec![], vec![]).unwrap()
}

fn no_land() -> Dry {
    Dry::new(&nothing())
}

/// Its name is in the water, and no other place in it has more room, to a hundredth and a kilometre.
#[test]
fn e2e_the_name_of_a_sea_stands_where_the_sea_is_widest() {
    let mut random = Random(11);
    let mut waters: Vec<(String, Rings)> = Vec::new();
    for n in 0..24 {
        let at = [random.between(-65.0, 65.0), random.between(-150.0, 150.0)];
        let wide = [0.15, 0.8, 3.0, 9.0][n % 4];
        waters.push((format!("{wide} degrees around {at:?}"), water(&mut random, at, wide)));
    }
    // On both sides of the end of the map, nearly all of it on the left one: 170 to 188 degrees.
    let halves = |from: f64, to: f64| vec![[-9.0, from], [-9.0, to], [-7.0, to], [-3.0, to], [4.0, to], [4.0, from]];
    waters.push(("the end of the map".into(), vec![halves(170.0, 180.0), halves(-180.0, -172.0)]));
    // All around a pole, with a coast that is farther away in the west of Greenland.
    let far = |i: i32| 78.0 - 6.0 * (f64::from(i * 5 - 180) + 100.0).to_radians().cos();
    let mut polar: Vec<Degrees> = (0..=72).map(|i| [far(i), f64::from(i * 5 - 180)]).collect();
    polar.extend([[90.0, 180.0], [90.0, -180.0]]);
    waters.push(("the Arctic".into(), vec![polar.clone()]));
    waters.push(("the other pole".into(), vec![polar.iter().map(|[lat, lon]| [-lat, *lon]).collect()]));

    // And one more time each, with islands that its own outlines do not have, but the map of land has. (It
    // has something else far away, too.)
    let elsewhere = vec![[1.0, 1.0], [1.0, 2.0], [2.0, 1.5]];
    let known: Vec<_> = waters.iter().map(|(what, rings)| (what, rings, no_land(), rings)).collect();
    let coasts: Vec<_> = waters.iter().map(|(what, rings)| (what, vec![rings[0].clone()], rings[1..].to_vec(), rings)).collect();
    let unknown = coasts.iter().filter(|(_, _, islands, _)| islands.len() == 3).map(|(what, coast, islands, rings)| {
        (*what, coast, Dry::new(&areas_of(&[islands.clone(), vec![elsewhere.clone()]].concat())), *rings)
    });
    let unknown: Vec<_> = unknown.collect();
    assert_eq!((known.len(), unknown.len()), (27, 24));
    for (what, drawn, land, rings) in known.iter().chain(&unknown) {
        let sea = Sea::of("Mare".into(), &areas_of(drawn), None, land, [3.0, 7.5]).unwrap();
        let sea = sea.unwrap_or_else(|| panic!("{what}: no place for a name"));
        let at = degrees(sea.place);
        assert!(inside(rings, at), "{what}: {at:?} is on land");
        let coast = coast_of(rings);
        let (room, most) = (room_in(&coast, at), most_room(&[rings], &coast));
        // (To half a hundredth more, for the Earth is no ball.)
        assert!(room > 0.985 * most - 1.0, "{what}: {room} km at {at:?}, but somewhere {most}");
        // How large it is: what a square of that size is wide, half of it, or the room if that is more.
        let square = |ring: &Vec<Degrees>| {
            let strip = |i: usize| {
                let [a, b] = [ring[i], ring[(i + 1) % ring.len()]].map(|at| at.map(f64::to_radians));
                (b[1] - a[1]) * 0.5 * (a[0].sin() + b[0].sin()) * (WGS84_A / 1000.0).powi(2)
            };
            (0..ring.len()).map(strip).sum::<f64>().abs()
        };
        let parts: Vec<f64> = drawn.iter().map(square).collect();
        let all = if what.starts_with("the") { parts.iter().sum() } else { 2.0 * parts[0] - parts.iter().sum::<f64>() };
        let size = room.max(0.5 * all.sqrt());
        assert!((sea.size / 1000.0 / size - 1.0).abs() < 0.012, "{what}: {} m, not {size} km", sea.size);
        assert_eq!((sea.text.as_str(), sea.levels), ("Mare", [3.0, 7.5]));
    }
    // A long one is larger than it is wide.
    let canal = vec![vec![[10.0, 20.0], [10.0, 24.0], [10.4, 24.0], [10.4, 20.0]]];
    let sea = Sea::of("Canal".into(), &areas_of(&canal), None, &no_land(), [3.0, 7.5]).unwrap().unwrap();
    let (at, room) = (degrees(sea.place), room_in(&coast_of(&canal), degrees(sea.place)));
    assert!((at[0] - 10.2).abs() < 0.02 && (20.0..22.3).contains(&room), "{at:?}, {room} km");
    assert!((69_000.0..70_500.0).contains(&sea.size), "{} m", sea.size);
    // With less than a kilometre of room there may be no place for a name, and with 200 m there is none.
    let pond = |wide: f64| vec![vec![[10.0, 20.0], [10.0, 20.0 + wide], [10.0 + wide, 20.0 + wide], [10.0 + wide, 20.0]]];
    let of = |rings: &Rings, land: &Dry| Sea::of("Lake".into(), &areas_of(rings), None, land, [3.0, 7.5]).unwrap();
    assert!(of(&pond(0.0036), &no_land()).is_none() && of(&pond(0.03), &no_land()).is_some());
    // Nor is there one where all of it is land by the other map.
    let all = Dry::new(&areas_of(&vec![vec![[9.0, 19.0], [9.0, 21.0], [11.0, 21.0], [11.0, 19.0]]]));
    assert!(of(&pond(0.03), &all).is_none());

    // Two round ones that are as large as oceans, the larger one around a corner of the cube on which the search
    // begins: the middles of the three faces that meet there are far outside of it.
    let round = |[lat, lon]: Degrees, wide: f64| {
        let ([up, out], wide) = ([lat.to_radians().sin(), lat.to_radians().cos()], wide.to_radians());
        let corner = |i: i32| {
            let ahead = f64::from(-4 * i).to_radians();
            let north = up * wide.cos() + out * wide.sin() * ahead.cos();
            [north.asin().to_degrees(), lon + (ahead.sin() * wide.sin() * out).atan2(wide.cos() - up * north).to_degrees()]
        };
        (0..90).map(corner).collect::<Vec<Degrees>>()
    };
    let (corner, face) = ([2f64.sqrt().recip().atan().to_degrees(), 45.0], [0.0, -90.0]);
    let sea = of(&vec![round(face, 26.2), round(corner, 27.2)], &no_land()).unwrap();
    assert!(km(degrees(sea.place), corner) < 60.0, "{:?}", degrees(sea.place));
    // All of the globe has no outline, so it has no place that is farther from it than others. But it has one
    // that is farthest from an island.
    let globe = between([[-90.0, -180.0], [90.0, 180.0]]);
    assert!(of(&globe, &no_land()).is_none());
    let island = Dry::new(&areas_of(&vec![round([20.0, 60.0], 1.0)]));
    let far = degrees(of(&globe, &island).unwrap().place);
    assert!(km(far, [-20.0, -120.0]) < 1500.0, "{far:?}");
}

/// If only a part of its outline counts, between two corners on the map, that has the name as if there were
/// nothing else.
#[test]
fn e2e_the_name_of_a_sea_stands_in_the_part_of_it_that_somebody_says() {
    let mut random = Random(31);
    let mut empty = 0;
    for n in 0..36 {
        let at = [random.between(-60.0, 60.0), random.between(-150.0, 150.0)];
        let wide = [0.8, 3.0, 9.0][n % 3];
        let rings = water(&mut random, at, wide);
        // A window of its size or smaller, half of it beside the water sometimes.
        let mut near = |k: usize| (at[k] + wide * random.between(-1.6, 1.6), wide * random.between(0.2, 1.0));
        let (lat, lon) = (near(0), near(1));
        let corners = [[lat.0 - lat.1, lon.0 - lon.1], [lat.0 + lat.1, lon.0 + lon.1]];
        let window = between(corners);
        let sea = Sea::of("Mare".into(), &areas_of(&rings), Some(corners.map(place)), &no_land(), [3.0, 7.5]).unwrap();
        let coast = [coast_of(&rings), coast_of(&window)].concat();
        let most = most_room(&[&window, &rings], &coast);
        let Some(sea) = sea else {
            assert!(most < 2.0, "{n}: no place for a name, but one with room for {most} km");
            empty += 1;
            continue;
        };
        let (place, room) = (degrees(sea.place), room_in(&coast, degrees(sea.place)));
        assert!(inside(&window, place) && inside(&rings, place), "{n}: {place:?} is beside it");
        assert!(room > 0.985 * most - 1.0, "{n}: {room} km at {place:?}, but somewhere {most}");
        // How much of the window is water: by places in it, each for as much as a degree is long there.
        let places = (0..14_400).map(|i| [i / 120, i % 120].map(|k| (f64::from(k) + 0.5) / 120.0));
        let of_window = places.map(|part| [0, 1].map(|k| corners[0][k] + part[k] * (corners[1][k] - corners[0][k])));
        let water: f64 = of_window.filter(|at| inside(&rings, *at)).map(|at| at[0].to_radians().cos()).sum::<f64>() / 14_400.0;
        let degree = WGS84_A / 1000.0 * 1f64.to_radians();
        let size = room.max(0.5 * (water * 4.0 * lat.1 * lon.1).sqrt() * degree);
        assert!((sea.size / 1000.0 / size - 1.0).abs() < 0.02, "{n}: {} m, not {size} km", sea.size);
    }
    assert!((1..8).contains(&empty), "{empty}");
    // The outline falls into two parts there, which only touch the window's side between them.
    let fork = vec![vec![[0.0, 0.0], [0.0, 9.0], [5.0, 9.0], [5.0, 7.0], [1.0, 7.0], [1.0, 3.0], [5.0, 3.0], [5.0, 0.0]]];
    let of = |corners: [Degrees; 2]| Sea::of("Fork".into(), &areas_of(&fork), Some(corners.map(place)), &no_land(), [3.0, 7.5]).unwrap();
    let wider = of([[2.0, -1.0], [4.0, 10.0]]).unwrap();
    let at = degrees(wider.place);
    assert!((at[0] - 3.0).abs() < 0.02 && ((at[1] - 1.5).abs() < 0.52 || (at[1] - 8.0).abs() < 0.02), "{at:?}");
    // Between its teeth there is nothing of it, nor where it only touches the window, along a side or at a corner.
    for corners in [[[2.0, 4.0], [4.0, 6.0]], [[1.0, 3.0], [5.0, 7.0]], [[5.0, 9.0], [6.0, 10.0]], [[5.0, -1.0], [6.0, 10.0]]] {
        assert!(of(corners).is_none(), "{corners:?}");
    }
}

/// It makes room for the names of countries and towns, and for those of larger seas, but it does not leave its
/// water, nor pass where that is narrow. And none of the others stands anywhere else than without it.
#[test]
fn e2e_the_name_of_a_sea_makes_room_for_all_others() {
    let mut random = Random(21);
    let (mut moved, mut sums) = (0, [0.0; 2]);
    for n in 0..90 {
        let middle = [random.between(-4.0, 4.0), random.between(30.0, 140.0)];
        let wide = [0.4, 1.0, 3.0][n % 3];
        let rings = water(&mut random, middle, wide);
        let coast = coast_of(&rings);
        // Its outline is its own, and its islands are land for all.
        let (outline, islands) = (areas_of(&vec![rings[0].clone()]), areas_of(&rings[1..].to_vec()));
        let edges = Edges::new(&islands, &Lines::new(vec![], vec![], vec![]).unwrap());
        let levels = [random.between(3.0, 7.0), 0.0];
        let sea = Sea::of("Mare Nostrum".into(), &outline, None, &Dry::new(&islands), levels).unwrap().unwrap();
        let (start, size) = (degrees(sea.place), sea.size / 1000.0);
        let mut near = |far: f64| [0, 1].map(|k| start[k] + random.between(-far, far) * wide);
        // A country on an island that is as large as a third of the water, and a sea that this one is a part of.
        let ring = &rings[1];
        let on_land = [0, 1].map(|k| ring.iter().map(|at| at[k]).sum::<f64>() / ring.len() as f64);
        let countries = [country("Insula", &[on_land], &[near(0.4), near(0.4), near(0.4)])];
        let larger = Sea { text: "Oceanus".into(), place: place(near(0.5)), size: 3.0 * sea.size, levels: [1.0, 0.0], outline: None };
        let places: Vec<Degrees> = (0..n % 11).map(|_| near(0.8)).collect();
        let towns: Vec<Town> =
            places.iter().enumerate().map(|(i, at)| town(&"Somewhere"[..3 + i % 7], *at, random.between(3.0, 8.0), 1.0)).collect();
        // In every other view the larger one is there, whichever of them is named first.
        let seas = [sea.clone(), larger.clone(), sea.clone()];
        let seas = &seas[[0, 1][n % 2]..][..[1, 2][n % 2]];
        let made = names_with_seas(&countries, seas, &towns, &edges).unwrap();
        let of = |text: &str| made.iter().find(|name| name.text == text);
        let without = names(&countries, &towns, &edges).unwrap();
        let others: Vec<Name> = made.iter().filter(|name| name.kind != Kind::Sea).collect();
        assert_eq!(others, without.iter().collect::<Vec<Name>>(), "{n}");
        // One without an outline stays, whatever is there.
        assert_eq!(of("Oceanus").map(|name| name.place), (n % 2 == 1).then_some(larger.place), "{n}");

        let shown = |name: Name| {
            let half = 0.5 * name.text.len() as f64 * if name.kind == Kind::Sea { 0.5 * type_on(name.rank) } else { 9.4 };
            Shown { at: degrees(name.place), ranks: [name.rank, name.fills].map(f64::from), reach: [half; 2] }
        };
        let town = |town: &Town| {
            let long = 7.6 * town.text.len() as f64;
            Shown { at: degrees(town.place), ranks: [(4.0 * town.level).round(), 255.0], reach: [4.0, 4.0 + long] }
        };
        let mut others: Vec<Shown> = towns.iter().map(town).collect();
        others.extend(["Insula", "Oceanus"].iter().filter_map(|text| of(text)).map(shown));
        let name = of("Mare Nostrum").unwrap();
        let label = Shown { at: start, ..shown(name) };
        let (chosen, room) = (degrees(name.place), |at: Degrees| room_in(&coast, at));
        let most = room(start);
        assert!(inside(&rings, chosen) && room(chosen) > 0.49 * most, "{n}: from {start:?} to {chosen:?}: {} of {most} km", room(chosen));

        // Other places in its water. It needs half as much room there and on its way. That goes in steps of an
        // eighth, straight to the north or to the east, so that it is less than a tenth away from any other way.
        let far = 1.4 * wide;
        let anywhere = (0..1200).map(|_| [start[0] + random.between(-far, far), start[1] + random.between(-far, far)]);
        let places: Vec<Degrees> = anywhere.filter(|at| inside(&rings, *at) && room(*at) > 0.6 * most).chain([start, chosen]).collect();
        let hides = |at: Degrees, other: &Shown| {
            against_with(&|_| 1.0, at, &Shown { at, ranks: label.ranks, reach: label.reach }, 1.0, std::slice::from_ref(other), 0.0) > 0.0
        };
        let met = others.iter().filter(|other| places.iter().any(|at| hides(*at, other)));
        let first = met.map(|other| other.ranks[0].max(label.ranks[0])).fold(f64::INFINITY, f64::min);
        let against = |at: Degrees| against_with(&room, at, &label, size, &others, first);
        let [before, now] = [start, chosen].map(against);
        // (There may be another way if there is no straight one.)
        let comes = |at: Degrees| (1..20).all(|i| room([0, 1].map(|k| start[k] + f64::from(i) / 20.0 * (at[k] - start[k]))) > 0.6 * most);
        let better = places.iter().find(|at| against(**at) < now - 0.4 && comes(**at));
        assert!(better.is_none() && places.len() > 30, "{n}: {now} at {chosen:?}, but better at {better:?}, one of {}", places.len());
        sums = [sums[0] + before, sums[1] + now];
        moved += usize::from(chosen != start);
    }
    assert!(moved > 45 && sums[1] < 0.75 * sums[0], "{moved} names moved, for {} instead of {}", sums[1], sums[0]);
}

/// How large the type is in which a sea's name is drawn that is seen from this rank on, in pixels.
fn type_on(rank: u8) -> f64 {
    [(8, 18.0), (18, 15.0)].iter().find(|(last, _)| rank <= *last).map_or(13.0, |(_, size)| *size)
}

/// Two in one channel do not hide each other: from the rank on that both are seen on, they are side by side, but
/// no farther apart than that takes.
#[test]
fn e2e_two_seas_in_one_channel_have_their_names_side_by_side() {
    // Widest in the middle, by little, and no way out to the north or to the south.
    let channel = vec![vec![[-0.2, 20.0], [-0.25, 25.0], [-0.2, 30.0], [0.2, 30.0], [0.25, 25.0], [0.2, 20.0]]];
    let nothing = Edges::new(&nothing(), &Lines::new(vec![], vec![], vec![]).unwrap());
    let sea = Sea::of("Mare Nostrum".into(), &areas_of(&channel), None, &no_land(), [6.5, 0.0]).unwrap().unwrap();
    assert!(km(degrees(sea.place), [0.0, 25.0]) < 50.0, "{:?}", degrees(sea.place));
    for text in ["Sea", "Ocean", "Oceanus"] {
        let larger = Sea { text: text.into(), place: sea.place, size: 2.0 * sea.size, levels: [2.0, 12.0], outline: None };
        let made = names_with_seas(&[], &[sea.clone(), larger], &[], &nothing).unwrap();
        let of = |text: &str| made.iter().find(|name| name.text == text).unwrap();
        let (one, other) = (of("Mare Nostrum"), of(text));
        assert_eq!((one.rank, other.place), (26, sea.place), "{text}");
        let half = |name: &Name| 0.25 * type_on(name.rank) * name.text.len() as f64;
        let needed = (half(&one) + 8.0 + half(&other)) * seen_from(26) / 1000.0;
        // To a step, which is an eighth of the room there is.
        let apart = km(degrees(one.place), degrees(other.place));
        assert!((apart - needed).abs() < 27.8 / 8.0, "{text}: {apart} km, and {needed} needed");
    }
}

/// They are seen from the level on that somebody says, if by then they are no longer than the sea is wide, and
/// until that fills a picture, or until the level that somebody says if that is later.
#[test]
fn e2e_a_sea_is_seen_when_its_name_has_room() {
    let edges = edges();
    let sea = |size: f64, levels: [f64; 2]| Sea { text: "Mare Nostrum".into(), place: place([0.0, 40.0]), size, levels, outline: None };
    let made = |size: f64, levels: [f64; 2]| {
        let made = names_with_seas(&[], &[sea(size, levels)], &[], &edges).unwrap();
        let name = made.iter().next().unwrap();
        assert_eq!((name.kind, name.place, name.text), (Kind::Sea, place([0.0, 40.0]), "Mare Nostrum"));
        Name { text: "Mare Nostrum", ..name }
    };
    let mut random = Random(17);
    let (mut told, mut fits, mut late, mut longer, mut types) = (0, 0, 0, 0, [0; 3]);
    for _ in 0..400 {
        let km = 10f64.powf(random.between(0.5, 3.8));
        let levels = [random.between(0.0, 9.0), random.between(0.0, 12.0)];
        let ([said, until], name) = (levels.map(|level| (4.0 * level).round() as u8), made(1000.0 * km, levels));
        let seen = name.rank;
        // Twelve letters, each half as wide as its type is large, which is smaller on later ranks.
        let long = |rank: u8| 12.0 * 0.5 * type_on(rank) * seen_from(rank) / 1000.0;
        assert!(seen >= said && long(seen) <= 3.6 * km * 1.006, "{km} km, levels {levels:?}: {} km long on rank {seen}", long(seen));
        if seen > said {
            assert!(long(seen - 1) > 3.6 * km / 1.006, "{km} km, levels {levels:?}: seen on rank {seen}, but it had room before");
            fits += 1;
        } else {
            told += 1;
        }
        types[[18.0, 15.0, 13.0].iter().position(|size| *size == type_on(seen)).unwrap()] += 1;
        if name.fills == until && until > seen + 1 {
            // It fills the picture by then, or did so before.
            assert!(3600.0 * km > 1024.0 / 0.125f64.exp2() / 1.006 * seen_from(until), "{km} km, levels {levels:?}: {name:?}");
            longer += 1;
        } else if name.fills > seen + 1 {
            assert!(name.fills > until, "{km} km, levels {levels:?}: {name:?}");
            check_fills(&name, km);
        } else {
            // It has been as wide as that already when somebody wants it to be seen: it is, for a moment.
            assert!(name.fills > seen && 3600.0 * km > 1024.0 * 0.9 * seen_from(seen + 1), "{km} km, levels {levels:?}: {name:?}");
            late += 1;
        }
    }
    assert!(
        told > 80 && fits > 80 && late > 10 && longer > 80 && types.iter().all(|n| *n > 20),
        "{told}, {fits}, {late}, {longer}, {types:?}"
    );
    // However small it is, later than any country begins to be seen.
    assert!(made(3000.0, [2.0, 3.0]).rank > 40);

    let refused = |size: f64, levels: [f64; 2]| names_with_seas(&[], &[sea(size, levels)], &[], &edges).map(|made| made.len()).unwrap_err();
    let why =
        |size: f64, [from, until]: [f64; 2]| format!("Mare Nostrum: a sea {size} m large that is seen from level {from} until {until}");
    for level in [-0.2, 63.9, 64.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for levels in [[level, 9.0], [2.0, level]] {
            assert_eq!(refused(1e6, levels), why(1e6, levels));
        }
    }
    // (One of a metre has room for its name nowhere, not even right in front of the viewer. The last rank is 62.)
    for (size, levels) in [(0.0, [2.0, 9.0]), (-1.0, [2.0, 9.0]), (f64::NAN, [2.0, 9.0]), (1.0, [2.0, 9.0]), (1e6, [15.7, 9.0])] {
        assert_eq!(refused(size, levels), why(size, levels));
    }
    assert_eq!([made(1e6, [15.5, 9.0]).rank, made(1e6, [15.5, 9.0]).fills], [62, 63]);
}

/// Of those that begin to be seen together countries come first, then seas, the largest one first, and
/// then towns.
#[test]
fn e2e_seas_come_after_countries_and_before_towns() {
    let edges = edges();
    let sea =
        |text: &str, size: f64, level: f64| Sea { text: text.into(), place: place([0.0, 40.0]), size, levels: [level, 0.0], outline: None };
    let one = country("Yz", &[[0.0, 22.5]], &[]);
    let rank = names(std::slice::from_ref(&one), &[], &edges).unwrap().iter().next().unwrap().rank;
    let level = f64::from(rank) / 4.0;
    let seas = [sea("Small", 2e6, level), sea("Early", 9e6, level - 1.0), sea("Large", 3e6, level), sea("Late", 9e6, level + 0.25)];
    let towns = [town("Town", [1.0, 11.0], level, 9e9)];
    let made = names_with_seas(&[one], &seas, &towns, &edges).unwrap();
    let order: Vec<(&str, Kind)> = made.iter().map(|name| (name.text, name.kind)).collect();
    let expected = [
        ("Early", Kind::Sea),
        ("Yz", Kind::Country),
        ("Large", Kind::Sea),
        ("Small", Kind::Sea),
        ("Town", Kind::Town),
        ("Late", Kind::Sea),
    ];
    assert_eq!(order, expected);
    assert_eq!(atlas_gate::names(&write_names(&made), 1 << 20).unwrap(), made);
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
        (Kind::Sea, 17, [43.5, 9.0], "Ligurian Sea"),
        (Kind::Town, LAST_RANK, [12.0, -34.0], &long),
    ];
    let mut names = Names::with_room(5, 120);
    for (kind, rank, at, text) in all {
        // (Some that are gone as soon as they are seen, and some that are never gone.)
        let fills = if kind == Kind::Town { u8::MAX } else { rank + 1 };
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
