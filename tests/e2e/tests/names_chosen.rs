//! Which names a picture has, in thousands of views from anywhere: those that matter most and have room,
//! none that nobody could see, no two in each other's way, and all of them gradually, however the camera
//! moves. No GPU is needed for that: a frame says it. (That a picture shows what a frame says:
//! `names.rs`.)
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_frame::{Frame, MAX_DENSITY, MAX_NAMES, OutputMode, View};
use atlas_geo::names::{Kind, Name};
use atlas_geo::strokes::{FARTHEST, LAST_RANK};
use atlas_geo::{Place, WGS84_A, WGS84_B, geodetic_to_ecef, surface_normal};
use atlas_math::{DQuat, DVec3};
use atlas_text::{EDGE, STEPS, UNITS};
use e2e::Rng;
use e2e::land::{Pixels, World, anywhere, lit, turned};
use e2e::names::{Named, Seen, lean_of, made_up, size_of};
use e2e::reference::project;

/// Pictures of any shape, and how dense a screen is.
const SCREENS: [(Pixels, f32); 6] =
    [((1280, 720), 1.0), ((3840, 2160), 1.0), ((1080, 2400), 3.0), ((7680, 4320), 1.5), ((640, 480), 1.0), ((2000, 300), 2.0)];

fn choose(view: &View, named: &Named) -> Vec<Seen> {
    let mut frame = Frame::new();
    named.chosen.emit(&mut frame, view, OutputMode::SdrSrgb);
    named.seen(&frame)
}

/// Half of all views are of some town, for most of the globe has none, and one in eight is of a town that is
/// just coming over the horizon. One in 64 is as full as a picture can be.
fn some_view(rng: &mut Rng, n: usize, named: &Named) -> View {
    let (size, density) = SCREENS[n / 2 % SCREENS.len()];
    let mut place = |among: usize| named.at((rng.next_u64() % among as u64) as usize).place.geodetic(0.0);
    let view = match n % 64 {
        5 => {
            let look = [rng.range(0.0, 360.0), rng.range(-90.0, -70.0), 0.0, 50.0];
            return turned(rng.range(45.0, 52.0), rng.range(5.0, 25.0), rng.range(1.5e6, 2.5e6), look, (7680, 4320));
        }
        // (Those that matter most: there is hardly anything of others so far away.)
        rest if rest % 8 == 1 => at_the_horizon(geodetic_to_ecef(place(1500)), rng, size),
        rest if rest % 2 == 1 => anywhere(rng, n / 8, size),
        _ => {
            let place = place(named.names.len());
            let look = [rng.range(0.0, 360.0), rng.range(-90.0, 0.0), rng.range(-30.0, 30.0), rng.range(30.0, 90.0)];
            turned(place.lat.to_degrees(), place.lon.to_degrees(), 10f64.powf(rng.range(2.5, 7.3)), look, size)
        }
    };
    View { density, ..view }
}

/// From where a place is on the horizon, or not far behind or before it, and somewhere in the picture: from 10 m
/// up to 2,000 km.
fn at_the_horizon(place: DVec3, rng: &mut Rng, size: Pixels) -> View {
    // (Where the Earth is a ball that is easy to say, and what is on a line with the horizon stays there.)
    let ball = DVec3::new(1.0 / WGS84_A, 1.0 / WGS84_A, 1.0 / WGS84_B);
    let at = place.mul_elem(ball);
    let aside = at.cross(rng.direction()).normalize();
    let high = 1.0 + 10f64.powf(rng.range(-5.8, -0.5));
    let far = (1.0 / high).acos() * (1.0 + rng.range(-0.15, 0.02));
    let eye = (at * far.cos() + aside * far.sin()) * high;
    let pos = eye.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B));
    let mut camera = Camera::look_at(pos, place, eye, rng.range(0.4, 1.4));
    camera.orient = DQuat::from_axis_angle(rng.direction(), rng.range(0.0, 0.4) * camera.fov_y).mul(camera.orient);
    lit(camera, size)
}

/// Does something with so many views, on all processors. They are the same ones on every machine: each has
/// random numbers of its own.
fn in_views<T: Send>(seed: u64, count: usize, named: &Named, f: impl Fn(usize, &View) -> T + Sync) -> Vec<T> {
    let parts = std::thread::available_parallelism().map_or(1, |n| n.get());
    let part = |part: usize| {
        let numbers = |n: usize| Rng(Rng((seed << 32) | (n as u64 + 1)).next_u64() | 1);
        (part..count).step_by(parts).map(|n| f(n, &some_view(&mut numbers(n), n, named))).collect::<Vec<_>>()
    };
    std::thread::scope(|scope| {
        let all: Vec<_> = (0..parts).map(|n| scope.spawn(move || part(n))).collect();
        all.into_iter().flat_map(|one| one.join().expect("a part")).collect()
    })
}

/// Left, above, right, below, in pixels.
type Around = [f64; 4];

/// What there is to know about a name in a view, but for the other names.
struct Fact {
    /// Where its first letter begins.
    origin: [f64; 2],
    /// How high the viewer is above the ground at its place, if that went on straight, as a part of how high
    /// above the ground right below. Below 0 the name is behind the horizon.
    above: f64,
    /// On which rank names are that begin to be seen when the ground is as large as there.
    rank: f64,
}

/// What the Earth is taken for when it is asked how large the ground is somewhere.
#[derive(Clone, Copy, PartialEq)]
enum Earth {
    Itself,
    /// What becomes of it, and of all around it, if it is drawn out from pole to pole until it is a ball.
    Ball,
}

/// From where a place is. How large the ground is around it is found out by looking right at it, and at what
/// is ten metres to the east and to the north.
fn fact(view: &View, named: &Named, name: &Name, earth: Earth) -> Option<Fact> {
    let origin = named.origin(view, name)?;
    let (place, cam) = (name.place.geodetic(0.0), &view.camera);
    let (mut at, mut eye, mut normal, mut high) = (geodetic_to_ecef(place), cam.pos, surface_normal(place.lat, place.lon), cam.altitude());
    if earth == Earth::Ball {
        (at, eye) = (at.mul_elem(DVec3::new(1.0, 1.0, WGS84_A / WGS84_B)), eye.mul_elem(DVec3::new(1.0, 1.0, WGS84_A / WGS84_B)));
        (normal, high) = (at.normalize(), eye.length() - WGS84_A);
    }
    let way = (at - eye).normalize();
    let east = DVec3::new(-place.lon.sin(), place.lon.cos(), 0.0);
    let north = normal.cross(east);
    let side = if way.dot(east).abs() < 0.8 { east } else { north };
    let to_it = View { camera: Camera::look_at(eye, at, side, cam.fov_y), ..*view };
    let [here, one, other] = [DVec3::ZERO, east, north].map(|way| project(&to_it, at + way * 10.0));
    let (here, one, other) = (here?, one?, other?);
    let [a, b, c, d] = [one.0 - here.0, one.1 - here.1, other.0 - here.0, other.1 - here.1];
    let pixels = (a * d - b * c).abs().sqrt() / 10.0 / f64::from(view.density);
    Some(Fact { origin, above: (eye - at).dot(normal) / high, rank: 4.0 * (FARTHEST * pixels).log2() })
}

/// So many ranks later than in a picture of 1024 pixels something fills this one, from one end to the other.
fn later(view: &View) -> f64 {
    let [_, _, width, height] = whole(view);
    4.0 * (width.max(height) / 1024.0).log2()
}

/// In units: left, above, right, below, seen from where its first letter begins on the line.
type InUnits = [f64; 4];

/// Where the ink of a name is.
fn ink_of(named: &Named, name: &Name) -> InUnits {
    let step = f64::from(UNITS) / f64::from(STEPS);
    let mut ink = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for (letter, begins) in named.set(name).0 {
        let image = named.letters.at(letter);
        let wide = usize::from(image.size[0]);
        for (i, _) in image.samples.iter().enumerate().filter(|(_, sample)| **sample >= EDGE) {
            let down = -(f64::from(image.from[1]) + (i / wide) as f64) * step;
            let across = begins + (f64::from(image.from[0]) + (i % wide) as f64) * step - lean_of(name) * down;
            ink = [ink[0].min(across), ink[1].min(down), ink[2].max(across), ink[3].max(down)];
        }
    }
    ink
}

/// In pixels of an ordinary screen.
fn around(view: &View, name: &Name, fact: &Fact, units: InUnits) -> Around {
    let density = f64::from(view.density);
    [0, 1, 2, 3].map(|k| fact.origin[k % 2] / density + units[k] * size_of(name) / f64::from(UNITS))
}

/// How far two are apart, in the direction in which they are farther. Below 0 if they overlap.
fn apart(one: &Around, other: &Around) -> f64 {
    let across = (one[0] - other[2]).max(other[0] - one[2]);
    across.max((one[1] - other[3]).max(other[1] - one[3]))
}

/// All of a picture, in pixels of an ordinary screen.
fn whole(view: &View) -> Around {
    [0.0, 0.0, f64::from(view.width) / f64::from(view.density), f64::from(view.height) / f64::from(view.density)]
}

/// The least and the most of some numbers.
fn ends(all: impl Iterator<Item = f64>) -> [f64; 2] {
    all.fold([f64::INFINITY, f64::NEG_INFINITY], |[least, most], n| [least.min(n), most.max(n)])
}

/// It takes the room of its type: 800 units above the line that it stands on and 240 below it, and what it
/// leans.
fn room_of(named: &Named, name: &Name) -> InUnits {
    let lean = lean_of(name);
    [-240.0 * lean, -800.0, named.set(name).1 + 800.0 * lean, 240.0]
}

/// Whoever reads a name can see its place, or could if it were not just beside the picture, and no two
/// names are in each other's way.
#[test]
fn e2e_names_that_are_shown_can_be_read() {
    let named = Named::shipped();
    let found = in_views(0x4e41, 6000, named, |n, view| {
        let seen = choose(view, named);
        assert!(seen.len() <= MAX_NAMES);
        let (mut rooms, mut closest, mut beside) = (Vec::<(Around, f64)>::new(), f64::INFINITY, f64::NEG_INFINITY);
        for (i, one) in seen.iter().enumerate() {
            let name = named.at(one.which);
            let fact = fact(view, named, &name, Earth::Itself).expect("a name in front of the viewer");
            let what = || format!("view {n}, {name:?}");
            assert!(one.clear > 0.0 && one.clear <= 1.0, "{}: {}", what(), one.clear);
            // It is seen from half of the way on, from nothing to all there is of it. That is half a rank, and
            // from the horizon a fifth of how high the viewer is.
            assert!(fact.above > 0.099, "{}: behind the horizon, or right on it", what());
            let [more, rest] = [fact.rank - f64::from(name.rank), f64::from(name.fills) + later(view) - fact.rank];
            assert!(more > 0.2, "{}: on rank {}", what(), fact.rank);
            assert!(rest > 0.2, "{}: still there on rank {}", what(), fact.rank);
            // In the order in which they matter, none twice.
            assert!(i == 0 || seen[i - 1].which < one.which, "{}: not in its place", what());
            beside = beside.max(apart(&around(view, &name, &fact, ink_of(named, &name)), &whole(view)));
            // What there is of one that matters more is not there for this one, as far as it is closer than
            // eight pixels, from room to room. So the clearer two are, the farther away from each other.
            let room = around(view, &name, &fact, room_of(named, &name));
            for (other, clear) in &rooms {
                let least = 8.0 * (clear + one.clear) / (1.0 + clear);
                // (Where the middle of a dot is the engine knows to a hundredth of a pixel.)
                assert!(apart(&room, other) > least - 0.01, "{}: {} pixels, not {least}", what(), apart(&room, other));
                closest = closest.min(apart(&room, other));
            }
            rooms.push((room, one.clear));
        }
        (seen.len(), closest, beside)
    });
    let names: usize = found.iter().map(|one| one.0).sum();
    let (closest, beside) = (ends(found.iter().map(|one| one.1))[0], ends(found.iter().map(|one| one.2))[1]);
    // (Names are drawn until their room is eight pixels away from the picture, and above and below the ink of
    // most of them there is more room.)
    assert!(names > 20_000 && (0.0..8.0).contains(&closest) && beside < 12.0, "{names}, {closest}, {beside}");
    // The last of as many as there can be are too faint to be seen.
    let full = found.iter().filter(|one| one.0 > MAX_NAMES - 6).count();
    assert!(full > 40, "only {full} pictures are as full as they can be");
    // No ink reaches out of its room but accents on capitals, by less than three pixels of the eight.
    let out = |name: Name| {
        let (ink, room) = (ink_of(named, &name), room_of(named, &name));
        (room[1] - ink[1]).max(ink[3] - room[3]) * size_of(&name) / f64::from(UNITS)
    };
    assert!((1.0..3.0).contains(&ends(named.names.iter().map(out))[1]), "{:?}", ends(named.names.iter().map(out)));
}

/// The name of a sea is where the map has no land, or where it has a lake.
#[test]
fn e2e_names_of_seas_stand_in_the_water() {
    let (named, world) = (Named::shipped(), World::everything());
    let (mut seas, mut dry) = (0, Vec::new());
    for name in named.names.iter().filter(|name| name.kind == Kind::Sea) {
        let [land, lake, _] = world.layers_at(geodetic_to_ecef(name.place.geodetic(0.0)));
        seas += 1;
        if land > 0.5 && lake < 0.5 {
            dry.push(name.text);
        }
    }
    assert!(seas == 294 && dry.is_empty(), "{seas}, {dry:?}");
}

/// Of a name, by its place alone.
struct Candidate {
    which: usize,
    at: Around,
    /// How much of it there is: from 0 to 1.
    own: f64,
    /// Whether it is all there even if the ground around it is some percent larger or smaller.
    surely: bool,
}

/// All names that a view might have, by the facts, and by what `docs/parts/names.md` says of them.
fn candidates(view: &View, named: &Named, earth: Earth) -> Vec<Candidate> {
    let later = later(view);
    let of = |(which, name): (usize, Name)| {
        let fact = fact(view, named, &name, earth)?;
        let ranks = (fact.rank - f64::from(name.rank)).min(f64::from(name.fills) + later - fact.rank);
        let at = around(view, &name, &fact, room_of(named, &name));
        let beside = apart(&at, &whole(view));
        let own = (ranks / 0.5).min(fact.above / 0.2).clamp(0.0, 1.0) * (1.0 - beside / 32.0).clamp(0.0, 1.0);
        let surely = ranks > 0.6 && fact.above > 0.21 && beside < -0.1;
        (own > 0.0).then_some(Candidate { which, at, own, surely })
    };
    named.names.iter().enumerate().filter_map(of).collect()
}

/// What has room is there. A name is missing only where one that matters more is close to its place, or as
/// many are there as a picture can have. And how much there is of each is what the rule says.
#[test]
fn e2e_a_picture_has_every_name_that_it_has_room_for() {
    let named = Named::shipped();
    let found = in_views(0x524f, 1600, named, |n, view| {
        let seen = choose(view, named);
        let clear = |which: usize| seen.iter().find(|one| one.which == which).map_or(0.0, |one| one.clear);
        // Whatever the rule is: what has nothing near it that matters more, and is in the middle of all that is
        // said of it, has to be there.
        let (mut before, mut sum, mut free) = (Vec::<Around>::new(), 0.0, 0);
        for one in candidates(view, named, Earth::Itself) {
            let alone = before.iter().all(|other| apart(&one.at, other) > 8.1) && sum < MAX_NAMES as f64 - 10.0;
            if alone && one.surely {
                free += 1;
                assert!(clear(one.which) == 1.0, "view {n}: {:?} has room, and is {} clear", named.at(one.which), clear(one.which));
            }
            (before, sum) = ([before, vec![one.at]].concat(), sum + 1.0);
        }
        // The rule, by which the engine takes the Earth for a ball: one after the other, each takes from all
        // that matter less as much as there is of it, as far as they are closer than eight pixels.
        let (mut taken, mut sum, mut most, mut in_the_way) = (Vec::<(Around, f64)>::new(), 0.0, 0.0f64, 0);
        let all = candidates(view, named, Earth::Ball);
        for one in &all {
            let near = |other: &(Around, f64)| (1.0 - apart(&one.at, &other.0) / 8.0).clamp(0.0, 1.0) * other.1;
            let limit = ((MAX_NAMES as f64 - sum) / 8.0).clamp(0.0, 1.0);
            let own = one.own * limit * taken.iter().map(|other| 1.0 - near(other)).product::<f64>();
            let expected = if apart(&one.at, &whole(view)) < 8.0 { (2.0 * own - 1.0).max(0.0) } else { 0.0 };
            let differs = (clear(one.which) - expected).abs();
            assert!(differs < 0.01, "view {n}: {:?} is {} clear, not {expected}", named.at(one.which), clear(one.which));
            most = most.max(differs);
            // (Where there can be half of a name at most, none is seen that matters less.)
            in_the_way += usize::from(own > 0.0 && limit > 0.5);
            (taken, sum) = ([taken, vec![(one.at, own)]].concat(), sum + (2.0 * own).min(1.0));
        }
        assert!(seen.iter().all(|one| all.iter().any(|other| other.which == one.which)), "view {n}: a name out of nowhere");
        // (The engine cannot keep more of them than 256.)
        assert!(in_the_way < 200, "view {n}: {in_the_way} names are in the way of others");
        (seen.len(), free, most, in_the_way)
    });
    let sum = |of: fn(&(usize, usize, f64, usize)) -> usize| found.iter().map(of).sum::<usize>();
    let (names, free) = (sum(|f| f.0), sum(|f| f.1));
    assert!(names > 6000 && free > 5000, "{names}, {free}, {}", ends(found.iter().map(|f| f.2))[1]);
}

/// The engine asks how large the ground is seen as if the Earth were a ball that somebody has flattened, by which
/// it is wrong by three hundredths of a rank at most. Where the horizon is is the same for both.
#[test]
fn e2e_a_ball_is_nearly_what_the_earth_is() {
    let named = Named::shipped();
    let found = in_views(0x6261, 1000, named, |n, view| {
        let mut off = Vec::new();
        for name in named.names.iter().step_by(1 + n % 7) {
            let both = [Earth::Itself, Earth::Ball].map(|earth| fact(view, named, &name, earth));
            let [Some(one), Some(ball)] = both else { continue };
            assert_eq!(one.above > 1e-9, ball.above > 1e-9, "view {n}, {name:?}: {} and {}", one.above, ball.above);
            if one.above > 1e-4 {
                assert!((one.above / ball.above - 1.0).abs() < 0.01, "view {n}, {name:?}: {} and {}", one.above, ball.above);
                off.push(ball.rank - one.rank);
            }
        }
        (off.len(), ends(off.into_iter()))
    });
    let count: usize = found.iter().map(|one| one.0).sum();
    let [least, _] = ends(found.iter().map(|one| one.1[0]));
    let [_, most] = ends(found.iter().map(|one| one.1[1]));
    assert!(count > 100_000 && least > -0.03 && most < 0.03 && most - least > 0.02, "{count}: {least} to {most}");
}

/// How wide some countries are, from west to east, in kilometres: from atlases, not from the map.
const WIDE: [(&str, f64); 14] = [
    ("Brazil", 4300.0),
    ("India", 2900.0),
    ("Iran", 1650.0),
    ("Egypt", 1200.0),
    ("Spain", 1050.0),
    ("France", 950.0),
    ("Germany", 640.0),
    ("Iceland", 490.0),
    ("Ireland", 280.0),
    ("Jamaica", 235.0),
    ("Luxembourg", 57.0),
    ("Christmas Island", 19.0),
    ("Norfolk Island", 8.0),
    ("Nauru", 5.0),
];

/// Whoever comes closer sees the name of a country as long as the country is not much larger than the picture,
/// and not much longer, however large either is.
#[test]
fn e2e_a_country_has_its_name_until_it_fills_the_picture() {
    let named = Named::shipped();
    for (text, km) in WIDE {
        let which =
            named.names.iter().position(|name| name.kind == Kind::Country && name.text == text).unwrap_or_else(|| panic!("no {text}"));
        let place = named.at(which).place.geodetic(0.0);
        for (size, density) in SCREENS {
            // From right above, up from the ground. In a flat world the picture shows so many kilometres from one
            // end to the other.
            let [_, _, width, height] = [0.0, 0.0, f64::from(size.0), f64::from(size.1)];
            let shows = |up: f64| up / 1000.0 * 2.0 * 20f64.to_radians().tan() * width.max(height) / height;
            let there = |up: f64| {
                let view = turned(place.lat.to_degrees(), place.lon.to_degrees(), up, [0.0, -90.0, 0.0, 40.0], size);
                choose(&View { density, ..view }, named).iter().any(|one| one.which == which)
            };
            let mut up = 100.0;
            while !there(up) && up < 1e8 {
                up *= 1.02;
            }
            let part = shows(up) / km;
            assert!((0.45..2.2).contains(&part), "{text}, {size:?}: gone in a picture of {} km", shows(up));
        }
    }
}

/// Whoever looks down on an ocean sees its name, from where the globe is a bit more than half as high as the
/// picture down to where the picture shows two thousand kilometres from one end to the other. (Gone when an ocean
/// is as wide as the picture it would hardly ever be there: no picture of a globe shows as much of it. From
/// farther away names of countries are in the way of some: that of Brazil hides the one of the South Atlantic.)
#[test]
fn e2e_an_ocean_has_its_name_from_far_away_and_from_close_by() {
    let named = Named::shipped();
    let oceans: Vec<(usize, Name)> = named.names.iter().enumerate().filter(|(_, name)| name.text.ends_with(" Ocean")).collect();
    assert_eq!(oceans.len(), 7);
    let screens: [(Pixels, f32, f64); 2] = [((1280, 720), 1.0, 1.25e6), ((1080, 2400), 3.0, 2.2e6)];
    for (which, name) in oceans {
        assert_eq!(name.kind, Kind::Sea, "{}", name.text);
        let [lat, lon] = [name.place.lat(), name.place.lon()].map(|n| f64::from(n) / f64::from(Place::DEGREE));
        for (size, density, closest) in screens {
            // By an eighth closer from one to the next, and a little beside it, as somebody would be.
            for step in 0..24 {
                let high = 1.9e7 * 0.875f64.powi(step);
                let aside = [lat - 3.0 * high / 1.9e7, lon + 4.0 * high / 1.9e7];
                let view = View { density, ..turned(aside[0], aside[1], high.max(closest), [0.0, -90.0, 0.0, 50.0], size) };
                let clear = choose(&view, named).iter().find(|one| one.which == which).map_or(0.0, |one| one.clear);
                assert!(clear == 1.0, "{} from {high} m in a picture of {size:?}: {clear} clear", name.text);
            }
        }
    }
}

/// Countries with room for two names, and their capitals. (Where Natural Earth would have the names of these
/// countries, ten of them hide the capital for one level to almost five.)
const CAPITALS: [(&str, &str); 24] = [
    ("Spain", "Madrid"),
    ("Belgium", "Brussels"),
    ("Poland", "Warsaw"),
    ("Germany", "Berlin"),
    ("France", "Paris"),
    ("United Kingdom", "London"),
    ("Italy", "Rome"),
    ("Slovenia", "Ljubljana"),
    ("Ukraine", "Kyiv"),
    ("Turkey", "Ankara"),
    ("Lebanon", "Beirut"),
    ("Armenia", "Yerevan"),
    ("Iran", "Tehran"),
    ("Bangladesh", "Dhaka"),
    ("Japan", "Tokyo"),
    ("South Korea", "Seoul"),
    ("Rwanda", "Kigali"),
    ("Kenya", "Nairobi"),
    ("Burkina Faso", "Ouagadougou"),
    ("Brazil", "Brasília"),
    ("Costa Rica", "San José"),
    ("El Salvador", "San Salvador"),
    ("Mexico", "Mexico City"),
    ("Chile", "Santiago"),
];

/// The name of a country stands where that of its capital can be seen, too: from a level after its own rank on
/// the capital is there, and from a level after the later one of the two on both are, until the country fills the
/// picture.
#[test]
fn e2e_a_country_does_not_hide_its_capital() {
    let named = Named::shipped();
    let size = (1920, 1080);
    let mut together = 0;
    for texts in CAPITALS {
        let which = |kind: Kind, text: &str| {
            let place = named.names.iter().position(|name| name.kind == kind && name.text == text);
            place.unwrap_or_else(|| panic!("no {text}"))
        };
        let (country, capital) = (which(Kind::Country, texts.0), which(Kind::Town, texts.1));
        let [from, own, fills] = [named.at(capital).rank, named.at(country).rank, named.at(country).fills].map(f64::from);
        let place = named.at(capital).place.geodetic(0.0);
        for i in 0..200 {
            // From right above, with the north above, from where the middle of the picture is seen on this rank.
            let rank = from + 4.0 + 0.25 * f64::from(i);
            let up = FARTHEST * (-0.25 * rank).exp2() * f64::from(size.1) / (2.0 * 20f64.to_radians().tan());
            let view = turned(place.lat.to_degrees(), place.lon.to_degrees(), up, [0.0, -90.0, 0.0, 40.0], size);
            let seen = choose(&view, named);
            let there = |which: usize| seen.iter().any(|one| one.which == which);
            assert!(there(capital), "{texts:?}: no capital on rank {rank}, and its own is {from}");
            if rank >= own + 4.0 && rank < fills {
                assert!(there(country), "{texts:?}: no country on rank {rank}, and its own are {own} to {fills}");
                together += 1;
            }
        }
    }
    // (Brazil fills the picture before.)
    assert!(together > 700, "{together}");
}

/// Towns, and where they are, from an atlas: degrees. (Twelve are called otherwise in the table that they come
/// from, Maradi for instance Niamey, and Bandar Lampung is there twice.)
const TOWNS: [(&str, [f64; 2]); 26] = [
    ("Niamey", [13.5, 2.1]),
    ("Maradi", [13.5, 7.1]),
    ("Shenyang", [41.8, 123.4]),
    ("Mudanjiang", [44.6, 129.6]),
    ("Tianmen", [30.7, 113.2]),
    ("Huai'an", [33.6, 119.0]),
    ("Bogotá", [4.6, -74.1]),
    ("Astana", [51.2, 71.4]),
    ("Odesa", [46.5, 30.7]),
    ("Benghazi", [32.1, 20.1]),
    ("Visakhapatnam", [17.7, 83.2]),
    ("Nashik", [20.0, 73.8]),
    ("Solapur", [17.7, 75.9]),
    ("Bandar Lampung", [-5.4, 105.3]),
    ("Reykjavík", [64.1, -21.9]),
    ("Longyearbyen", [78.2, 15.6]),
    ("Murmansk", [69.0, 33.1]),
    ("Anchorage", [61.2, -149.9]),
    ("Honolulu", [21.3, -157.9]),
    ("Quito", [-0.2, -78.5]),
    ("Ushuaia", [-54.8, -68.3]),
    ("Cape Town", [-33.9, 18.4]),
    ("Nairobi", [-1.3, 36.8]),
    ("New Delhi", [28.6, 77.2]),
    ("Suva", [-18.1, 178.4]),
    ("Tarawa", [1.4, 173.0]),
];

/// Countries and other parts of the Earth, and between which latitudes and longitudes they are.
const COUNTRIES: [(&str, [f64; 4]); 16] = [
    ("Svalbard and Jan Mayen Islands", [76.4, 80.9, 10.4, 33.6]),
    ("Norway", [57.9, 71.2, 4.5, 31.2]),
    ("Tokelau", [-9.5, -8.5, -172.6, -171.1]),
    ("New Zealand", [-47.4, -34.3, 166.3, 178.6]),
    ("Hong Kong", [22.1, 22.6, 113.8, 114.5]),
    ("Macau", [22.1, 22.3, 113.5, 113.7]),
    ("Guinea-Bissau", [10.8, 12.7, -16.8, -13.6]),
    ("Åland", [59.7, 60.7, 19.2, 21.3]),
    ("Curaçao", [12.0, 12.5, -69.3, -68.7]),
    ("São Tomé and Príncipe", [-0.1, 1.8, 6.4, 7.5]),
    ("St. Barthélemy", [17.8, 18.0, -63.0, -62.7]),
    ("Russia", [41.1, 77.8, 27.3, 180.0]),
    ("United States of America", [24.5, 49.4, -124.8, -66.9]),
    ("Chile", [-55.9, -17.5, -75.7, -66.4]),
    ("Fiji", [-19.2, -15.7, 176.9, 180.0]),
    ("South Africa", [-34.9, -22.1, 16.4, 32.9]),
];

/// Oceans, seas, and what is smaller, and where they are, from an atlas: degrees, and how many kilometres from
/// there their names may be. (That of the Caspian Sea is in its southern part, where it is widest. Of the last eight
/// the table has an outline that takes in more than what has the name, or an English name that is another one's.)
const SEAS: [(&str, [f64; 2], f64); 40] = [
    ("North Atlantic Ocean", [30.0, -45.0], 1500.0),
    ("South Atlantic Ocean", [-30.0, -15.0], 1500.0),
    ("North Pacific Ocean", [30.0, -170.0], 1500.0),
    ("South Pacific Ocean", [-30.0, -125.0], 1500.0),
    ("Indian Ocean", [-20.0, 80.0], 1500.0),
    ("Arctic Ocean", [85.0, 180.0], 800.0),
    ("Mediterranean Sea", [35.0, 18.0], 500.0),
    ("Caribbean Sea", [15.0, -75.0], 700.0),
    ("Gulf of Mexico", [25.0, -90.0], 400.0),
    ("Hudson Bay", [60.0, -86.0], 400.0),
    ("Labrador Sea", [58.0, -54.0], 500.0),
    ("Norwegian Sea", [67.0, 2.0], 400.0),
    ("Barents Sea", [74.0, 38.0], 500.0),
    ("North Sea", [56.0, 3.0], 250.0),
    ("Baltic Sea", [57.0, 19.0], 250.0),
    ("Black Sea", [43.4, 34.3], 250.0),
    ("Caspian Sea", [41.9, 50.7], 500.0),
    ("Red Sea", [20.0, 38.5], 450.0),
    ("Persian Gulf", [27.0, 51.0], 250.0),
    ("Arabian Sea", [15.0, 65.0], 600.0),
    ("Bay of Bengal", [15.0, 88.0], 500.0),
    ("South China Sea", [14.0, 115.0], 650.0),
    ("Sea of Japan", [40.0, 135.0], 350.0),
    ("Sea of Okhotsk", [54.0, 149.0], 400.0),
    ("Bering Sea", [58.0, -178.0], 600.0),
    ("Coral Sea", [-18.0, 157.0], 600.0),
    ("Tasman Sea", [-39.0, 160.0], 600.0),
    ("Weddell Sea", [-73.0, -45.0], 500.0),
    ("English Channel", [50.2, -1.5], 150.0),
    ("Adriatic Sea", [42.7, 16.0], 220.0),
    ("Strait of Gibraltar", [35.95, -5.5], 20.0),
    ("Bosporus", [41.12, 29.08], 15.0),
    ("Irish Sea", [53.7, -4.8], 90.0),
    ("Bristol Channel", [51.35, -3.8], 60.0),
    ("Gulf St Vincent", [-35.0, 138.0], 50.0),
    ("White Sea", [65.5, 37.5], 90.0),
    ("Øresund", [55.8, 12.75], 25.0),
    ("Curonian Lagoon", [55.1, 21.0], 25.0),
    ("Cook Inlet", [60.0, -152.2], 100.0),
    ("Hangzhou Bay", [30.35, 121.3], 60.0),
];

/// The names that ship are those of what is there.
#[test]
fn e2e_names_stand_at_what_they_are_the_names_of() {
    let named = Named::shipped();
    let all = |kind: Kind, text: &str| {
        let found = named.names.iter().filter(|name| name.kind == kind && name.text == text);
        found.map(|name| [name.place.lat(), name.place.lon()].map(|n| f64::from(n) / f64::from(Place::DEGREE))).collect::<Vec<_>>()
    };
    let km = |a: [f64; 2], b: [f64; 2]| {
        let up = |[lat, lon]: [f64; 2]| surface_normal(lat.to_radians(), lon.to_radians());
        (up(a) - up(b)).length() * WGS84_A / 1000.0
    };
    for (text, there) in TOWNS {
        let found = all(Kind::Town, text);
        assert!(found.len() == 1 && km(found[0], there) < 20.0, "{text}: at {found:?}, not once at {there:?}");
    }
    for (text, there, far) in SEAS {
        let found = all(Kind::Sea, text);
        assert!(found.len() == 1 && km(found[0], there) < far, "{text}: at {found:?}, not once at {there:?}");
    }
    for (text, [south, north, west, east]) in COUNTRIES {
        let found = all(Kind::Country, text);
        let inside = |[lat, lon]: &[f64; 2]| (south..=north).contains(lat) && (west..=east).contains(lon);
        assert!(found.len() == 1 && found.iter().all(inside), "{text}: at {found:?}");
    }
    // Where there is more than one town the name of the whole is not that of the first one.
    for (country, town) in [("Svalbard and Jan Mayen Islands", "Longyearbyen"), ("Tokelau", "Atafu")] {
        let [one, other] = [all(Kind::Country, country)[0], all(Kind::Town, town)[0]];
        assert!(km(one, other) > 50.0, "{country} at {one:?}, and {town} at {other:?}");
    }
}

/// Nothing jumps. However a camera moves, by a small part of a pixel no name becomes much clearer or
/// fainter, by a smaller one even less, and none appears or vanishes at once, neither at the edge of the
/// picture nor at the horizon.
#[test]
fn e2e_names_come_and_go_gradually() {
    let named = Named::shipped();
    let inks: Vec<InUnits> = named.names.iter().map(|name| ink_of(named, &name)).collect();
    for part in [1.0, 0.25, 0.0625, 0.015625, 1.0 / 256.0, 1.0 / 1024.0] {
        let found = in_views(0x636f, 48_000, named, |n, view| {
            // Everything at once: ahead, aside, up, and turning, each as far as moves the middle of the picture
            // by so much of a pixel.
            let mut rng = Rng(n as u64 + 1);
            let zoom = f64::from(view.height) / (2.0 * (0.5 * view.camera.fov_y).tan());
            let step = part * f64::from(view.density) / zoom;
            let mut other = *view;
            other.camera.pos = view.camera.pos + rng.direction() * (step * view.camera.altitude());
            other.camera.orient = DQuat::from_axis_angle(rng.direction(), step).mul(view.camera.orient);
            let [before, after] = [view, &other].map(|view| choose(view, named));
            let clear = |all: &[Seen], which: usize| all.iter().find(|one| one.which == which).map_or(0.0, |one| one.clear);
            let mut most = 0.0f64;
            for which in before.iter().chain(&after).map(|one| one.which) {
                let change = (clear(&before, which) - clear(&after, which)).abs();
                // Whether there is anything of it in the picture, with its halo.
                let name = named.at(which);
                let [one, two] = [view, &other].map(|view| named.origin(view, &name).expect("a name in front of the viewer"));
                let ink = [0, 1, 2, 3].map(|k| (one[k % 2] / f64::from(view.density)) + inks[which][k] * size_of(&name) / f64::from(UNITS));
                if apart(&ink, &whole(view)) < 2.5 {
                    // (At the ends of a wide picture everything goes farther than in the middle.)
                    let went = (one[0] - two[0]).hypot(one[1] - two[1]) / f64::from(view.density);
                    most = most.max(change / went.max(part));
                }
            }
            most
        });
        // The same for every step, however small it is: that is what "gradually" means. And at least one
        // name in a thousand pictures does change by a tenth of that.
        let most = ends(found.iter().copied())[1];
        let changed = found.iter().filter(|change| **change > 0.02).count();
        assert!(most < 0.3 && changed > 48, "{part}: {most}, {changed}");
    }
}

/// Around the place where the equator meets the first meridian there is one every four degrees, in no order
/// that the globe knows of. In a picture of 7680 by 4320 pixels from far away all of them have room.
fn crowd() -> Named {
    let mut places: Vec<[f64; 2]> = (0..441).map(|i| [i / 21, i % 21].map(|n| f64::from(n - 10) * 4.0)).collect();
    let mut rng = Rng(7);
    for i in (1..places.len()).rev() {
        places.swap(i, (rng.next_u64() % (i as u64 + 1)) as usize);
    }
    let all: Vec<_> = places.iter().enumerate().map(|(i, place)| (Kind::Town, (i / 150) as u8, *place, "Ix")).collect();
    made_up(&all)
}

/// A picture has at most as many names as [`MAX_NAMES`] says, and those are the ones that matter most.
#[test]
fn e2e_a_picture_that_is_full_has_the_names_that_matter_most() {
    let named = crowd();
    let view = turned(0.0, 0.0, 13.0e6, [0.0, -90.0, 0.0, 50.0], (7680, 4320));
    // All of them have room, by the facts.
    let at: Vec<Around> = candidates(&view, &named, Earth::Itself).into_iter().filter(|one| one.surely).map(|one| one.at).collect();
    assert!(at.len() == named.names.len(), "{} of them are in the picture", at.len());
    assert!((0..at.len()).all(|i| at[..i].iter().all(|other| apart(&at[i], other) > 8.0)), "some are too close to each other");
    let seen = choose(&view, &named);
    assert_eq!(seen.iter().map(|one| one.which).collect::<Vec<_>>(), (0..seen.len()).collect::<Vec<_>>());
    // All are there but the last ones, of which there is less and less: from half on they are seen.
    let clear: Vec<f64> = seen.iter().map(|one| one.clear).collect();
    assert_eq!(clear, [vec![1.0; MAX_NAMES - 7], vec![0.75, 0.5, 0.25]].concat());
}

/// However many names are too far away to be seen yet, what is right in front of the viewer has its name.
#[test]
fn e2e_what_is_hardly_there_keeps_nothing_out() {
    // From 60 km above the equator, towards the north: 250 towns that are 330 km away, and one that is near.
    let far = (0..250).map(|i| (0.0032 * f64::from(i) - 0.4).sin_cos()).map(|(sin, cos)| [3.0 * cos, 3.0 * sin]);
    let mut all: Vec<_> = far.map(|place| (Kind::Town, 28, place, "Far")).collect();
    all.push((Kind::Town, 28, [0.6, 0.0], "Near"));
    let named = made_up(&all);
    let view = turned(0.0, 0.0, 60_000.0, [0.0, -35.0, 0.0, 50.0], (1280, 670));
    let there: Vec<f64> = candidates(&view, &named, Earth::Ball).iter().map(|one| one.own).collect();
    assert!(there.len() == 251 && there[..250].iter().all(|own| (0.03..0.06).contains(own)) && there[250] == 1.0, "{there:?}");
    assert_eq!(choose(&view, &named), [Seen { which: 250, clear: 1.0 }]);
}

/// The last name of a full picture goes as gradually as one that matters more comes in at the edge.
#[test]
fn e2e_a_picture_that_is_full_changes_gradually() {
    let named = crowd();
    let inks: Vec<InUnits> = named.names.iter().map(|name| ink_of(&named, &name)).collect();
    // So close that not all of them are in the picture. The view goes along the equator, by a quarter of a
    // pixel each time.
    let (height, size) = (6.0e6, (5000, 4320));
    let pixel = height * 2.0 * 25f64.to_radians().tan() / f64::from(size.1);
    let picture = |step: u32| {
        let view = turned(0.0, (0.25 * f64::from(step) * pixel / WGS84_A).to_degrees(), height, [0.0, -90.0, 0.0, 50.0], size);
        let mut clear = vec![0.0; named.names.len()];
        choose(&view, &named).iter().for_each(|one| clear[one.which] = one.clear);
        (view, clear)
    };
    let (_, mut before) = picture(0);
    let (mut most, mut full, mut gone) = (0.0f64, 0, 0);
    for step in 1..2400 {
        let (view, now) = picture(step);
        full += usize::from(now.iter().filter(|clear| **clear > 0.0).count() > MAX_NAMES - 6);
        for which in (0..now.len()).filter(|which| now[*which] != before[*which]) {
            // (What is beside the picture may come and go as it likes.)
            let name = named.at(which);
            let fact = fact(&view, &named, &name, Earth::Itself).expect("a name in front of the viewer");
            if apart(&around(&view, &name, &fact, inks[which]), &whole(&view)) < 2.5 {
                most = most.max((now[which] - before[which]).abs());
                gone += usize::from(now[which] == 0.0);
            }
        }
        before = now;
    }
    // At the edge a name comes from nothing to all there is of it in 32 pixels, and with it as much goes as
    // the picture has too many, four times as fast: up to an eighth in a pixel.
    assert!(full > 300 && gone >= 2 && most < 0.25 * 0.125 * 1.5, "{full}, {gone}, {most}");
}

/// A frame has the same names whatever the camera saw before, and a picture that is so many times as
/// large on a screen that is so many times as dense has the same ones, all as many times as large.
#[test]
fn e2e_names_depend_on_nothing_but_the_view() {
    let named = Named::shipped();
    let drawn =
        |frame: &Frame| frame.drawn_names().iter().map(|name| (name.first, name.count, name.push.map(f32::from_bits))).collect::<Vec<_>>();
    let once = |view: &View| {
        let mut frame = Frame::new();
        named.chosen.emit(&mut frame, view, OutputMode::SdrSrgb);
        drawn(&frame)
    };
    let mut frame = Frame::new();
    let (mut rng, mut names) = (Rng(0x7374), 0);
    for n in 0..3000 {
        let view = View { width: 1000, height: 700, density: 1.0, ..some_view(&mut rng, n, named) };
        frame.reset();
        named.chosen.emit(&mut frame, &view, OutputMode::SdrSrgb);
        let one = once(&view);
        assert_eq!(drawn(&frame), one, "view {n} after others");
        names += one.len();
        let times = [2, 3, 4][n % 3];
        let large = once(&View { width: 1000 * times, height: 700 * times, density: times as f32, ..view });
        assert_eq!(one.len(), large.len(), "view {n}, {times} times as large");
        for (one, large) in one.iter().zip(&large) {
            assert_eq!((one.0, one.1), (large.0, large.1), "view {n}, {times} times as large");
            let factors = [times as f32, 1.0, 1.0, 1.0, 1.0, times as f32, times as f32];
            for k in 0..7 {
                let (one, large) = (one.2[k] * factors[k], large.2[k]);
                assert!((one - large).abs() < 1e-3, "view {n}, {times} times as large, number {k}: {one}, {large}");
            }
            assert_eq!(one.2[7..], large.2[7..], "view {n}, {times} times as large leans as far");
        }
        // What is no density is the nearest that is one.
        if n < 300 {
            for (density, nearest) in
                [(f32::NAN, 1.0), (-3.0, 1.0), (0.0, 1.0), (0.5, 1.0), (100.0, MAX_DENSITY), (f32::INFINITY, MAX_DENSITY)]
            {
                assert_eq!(once(&View { density, ..view }), once(&View { density: nearest, ..view }), "view {n}, density {density}");
            }
        }
    }
    assert!(names > 5000, "{names}");
}

/// Whatever a camera is, there is a frame without names, or one with names that can be drawn.
#[test]
fn e2e_cameras_that_nobody_expects_have_names_or_none() {
    let named = Named::shipped();
    let good = turned(48.0, 11.0, 700_000.0, [0.0, -90.0, 0.0, 60.0], (1280, 720));
    assert!(choose(&good, named).len() > 10);
    let odd = [0.0, -0.0, 1.0, -1.0, 1e-300, 1e300, -1e300, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MIN_POSITIVE];
    let mut views = vec![good];
    for n in odd {
        let place = |f: &dyn Fn(DVec3) -> DVec3| {
            let mut view = good;
            view.camera.pos = f(view.camera.pos);
            view
        };
        views.push(place(&|_| DVec3::new(n, n, n)));
        views.push(place(&|at| at * n));
        views.push(place(&|at| DVec3::new(n, at.y, at.z)));
        views.push(place(&|at| DVec3::new(at.x, at.y, n)));
        for fov in [n, std::f64::consts::PI, std::f64::consts::PI + n] {
            let mut view = good;
            view.camera.fov_y = fov;
            views.push(view);
        }
        let mut view = good;
        view.camera.orient = DQuat::from_axis_angle(DVec3::new(n, 1.0, 0.0), n);
        views.push(view);
        views.push(View { density: n as f32, ..good });
    }
    // On the ground, in it, and in the middle of the Earth.
    for part in [1.0, 1.0 - 1e-16, 1.0 - 1e-9, 0.999, 0.5, 1e-9] {
        let mut view = good;
        view.camera.pos = geodetic_to_ecef(named.at(0).place.geodetic(0.0)) * part;
        views.push(view);
        view.camera.pos = DVec3::new(WGS84_A * part, 0.0, 0.0);
        views.push(view);
    }
    for size in [(0, 0), (0, 720), (1280, 0), (1, 1), (u32::MAX, u32::MAX), (u32::MAX, 1), (1, u32::MAX)] {
        views.push(View { width: size.0, height: size.1, ..good });
    }
    for (n, view) in views.iter().enumerate() {
        let mut frame = Frame::new();
        let any = named.chosen.emit(&mut frame, view, OutputMode::SdrSrgb);
        assert_eq!(any, !frame.drawn_names().is_empty(), "view {n}");
        let push = frame.names.push.map(f32::from_bits);
        assert!(!any || push.iter().all(|n| n.is_finite()), "view {n}, {view:?}: {push:?}");
        for name in frame.drawn_names() {
            let push = name.push.map(f32::from_bits);
            assert!(push.iter().all(|n| n.is_finite()), "view {n}, {view:?}: {push:?}");
            assert!((0.0..=1.0).contains(&push[4]), "view {n}: {push:?}");
        }
    }
}

/// Over ground that is 4,500 m high names stand on that: each is at its place up there, and from so many metres over the ground there are the same names as
/// without it, when their places and the viewer are that much lower. So it is, too, for a viewer who is lower than the highest name of all.
#[test]
fn e2e_names_stand_on_high_ground_as_on_low_ground() {
    let named = Named::shipped();
    let (mut lifted, _) = atlas_names::Names::new(&named.names, &named.letters).expect("names");
    let peak = named.at(100).place.geodetic(0.0);
    let height = |place: DVec3| if (place - geodetic_to_ecef(peak)).length() < 1.0 { 8800.0 } else { 4500.0 };
    lifted.stand_on(height);
    let mut rng = Rng(29);
    let (mut same, mut other, mut worst) = (0, 0, 0f64);
    let mut frame = Frame::new();
    for n in 0..3000 {
        let (size, density) = SCREENS[n % SCREENS.len()];
        let town = named.at((rng.next_u64() % named.names.len() as u64) as usize).place.geodetic(0.0);
        let look = [rng.range(0.0, 360.0), rng.range(-90.0, -10.0), 0.0, rng.range(30.0, 70.0)];
        let (lat, lon) = (town.lat.to_degrees(), town.lon.to_degrees() + rng.range(-0.01, 0.01));
        let up = 10f64.powf(rng.range(1.5, 5.0));
        let [low, high] = [up, up + 4500.0].map(|up| View { density, ..turned(lat, lon, up, look, size) });
        frame.reset();
        named.chosen.emit(&mut frame, &low, OutputMode::SdrSrgb);
        let below = named.seen(&frame);
        frame.reset();
        lifted.emit(&mut frame, &high, OutputMode::SdrSrgb);
        let above = named.seen(&frame);
        for (seen, drawn) in above.iter().zip(frame.drawn_names()) {
            let name = named.at(seen.which);
            // (From a name's place to its first letter it is as far wherever that is. So the way there is that of the place itself.)
            let place = name.place.geodetic(0.0);
            let ground = atlas_geo::Geodetic { height: height(geodetic_to_ecef(place)), ..place };
            let there = project(&high, geodetic_to_ecef(ground)).expect("in sight");
            let (Some(flat), Some(origin)) = (project(&high, geodetic_to_ecef(place)), named.origin(&high, &name)) else { continue };
            let wanted = [origin[0] - flat.0 + there.0, origin[1] - flat.1 + there.1];
            let [x, y] = [5, 6].map(|i| f64::from(f32::from_bits(drawn.push[i])));
            worst = worst.max((x - wanted[0]).hypot(y - wanted[1]));
        }
        let both = below.iter().filter(|seen| above.iter().any(|other| other.which == seen.which)).count();
        same += both;
        other += below.len() + above.len() - 2 * both;
    }
    println!("{same} names in both, {other} in one, {worst} pixels off");
    assert!(worst < 0.05 && same > 2000 && other < same / 50, "{same} {other} {worst}");
}

/// A town of the last rank there is, on ground that is 4,500 m high, begins to be seen from as far over that as it does over the sea.
#[test]
fn e2e_a_town_on_high_ground_begins_where_it_does_at_the_sea() {
    let size = (1280, 720);
    let zoom = f64::from(size.1) / (2.0 * 25f64.to_radians().tan());
    // (All of it is there half a rank after it begins, and half of it is drawn as nothing: 0.4 ranks, from 2,400 m.)
    let far = FARTHEST * zoom * (-0.25 * (f64::from(LAST_RANK) + 0.4)).exp2();
    let town = made_up(&[(Kind::Town, LAST_RANK, [30.0, 90.0], "Nagqu")]);
    let mut frame = Frame::new();
    let mut is_seen = |names: &atlas_names::Names, up: f64| {
        frame.reset();
        names.emit(&mut frame, &turned(30.0, 90.0, up, [0.0, -90.0, 0.0, 50.0], size), OutputMode::SdrSrgb);
        !frame.drawn_names().is_empty()
    };
    assert!(is_seen(&town.chosen, far) && !is_seen(&town.chosen, far + 4500.0), "{far} m");
    let (mut lifted, _) = atlas_names::Names::new(&town.names, &town.letters).expect("names");
    lifted.stand_on(|_| 4500.0);
    assert!(is_seen(&lifted, far + 4500.0), "not from {far} m over the ground");
}
