//! Flights over the real Earth, and what there is to draw on the way: the engine's own camera, keys
//! and eyes, and rays that find out what is in the picture.
//!
//! The way is worked out with the sines of the machine at hand, and from one machine to the next
//! those may differ in their last bit. What comes out of here are whole numbers, and they do not.

use atlas_camera::{Camera, FlyConfig, FlyControls, Motion};
use atlas_frame::{Features, OutputMode, Sky, View};
use atlas_geo::sun::sun_direction_ecef;
use atlas_geo::{Geodetic, WGS84_A, WGS84_B, ecef_to_geodetic};
use atlas_globe::AURORA_LAYER;
use atlas_globe::look::{Eyes, aurora_in_sight, exposure_for, light_in_view};
use atlas_math::DVec3;

/// Rays across and down the picture. The displays here are 9 to 20, so each stands for a square.
const RAYS: (u32, u32) = (18, 40);
pub const ALL_RAYS: u32 = RAYS.0 * RAYS.1;
/// Moments in a second of a flight.
const MOMENTS: f64 = 60.0;
/// At every fourth of them somebody looks what is in the picture.
const LOOK: usize = 4;

/// What there is to draw at one time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moment {
    /// Of all rays, those that meet the ground, and those that meet nothing but air. The others go
    /// past the Earth.
    pub ground: u32,
    pub air: u32,
    /// Those on whose way an aurora may glow, if it is drawn at all.
    pub aurora: u32,
    /// Triangles of land, lakes and ice.
    pub triangles: u32,
    /// The camera moves, or the eyes are still getting used to the light: every picture is another.
    pub moving: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flight {
    pub name: &'static str,
    moments: Vec<Moment>,
}

impl Flight {
    /// So many seconds with the same to draw.
    pub fn over(moment: Moment, seconds: u32) -> Self {
        Self { name: "always the same", moments: vec![moment; seconds as usize * MOMENTS as usize] }
    }

    pub fn seconds(&self) -> f64 {
        self.moments.len() as f64 / MOMENTS
    }

    fn number(&self, time: f64) -> usize {
        // (What is rounded off a time that `next_move` has told must not lead to the moment before.)
        ((time * MOMENTS + 1.0e-6) as usize).min(self.moments.len() - 1)
    }

    pub fn at(&self, time: f64) -> Moment {
        self.moments[self.number(time)]
    }

    /// When something moves from this time on, or the end if nothing does.
    pub fn next_move(&self, time: f64) -> f64 {
        let from = self.number(time);
        (from + self.moments[from..].iter().take_while(|m| !m.moving).count()) as f64 / MOMENTS
    }
}

/// As in `crates/atlas_app/src/fly.rs`.
const CONFIG: FlyConfig = FlyConfig { speed_per_altitude: 0.8, min_speed: 5.0, min_altitude: Some(2.0), follow_ground: true };
/// Two times (Unix, seconds): noon over Europe, and a night in winter there.
const DAY: f64 = 1.75e9;
const NIGHT: f64 = 1.7661e9;

fn view(camera: Camera, time: f64, exposure: f32) -> View {
    View {
        camera,
        width: 1080,
        height: 2400,
        density: 3.0,
        sun_dir: sun_direction_ecef(time),
        sun_illuminance: core::f32::consts::PI,
        exposure,
    }
}

/// Where a ray enters and leaves the Earth with everything below this height, unless it misses that
/// or has it behind it.
fn through(from: DVec3, dir: DVec3, height: f64) -> Option<(f64, f64)> {
    let size = DVec3::new(1.0 / (WGS84_A + height), 1.0 / (WGS84_A + height), 1.0 / (WGS84_B + height));
    let (o, d) = (from.mul_elem(size), dir.mul_elem(size));
    let (a, b) = (d.dot(d), o.dot(d));
    let under = b * b - a * (o.dot(o) - 1.0);
    let way = (under > 0.0).then(|| ((-b - under.sqrt()) / a, (-b + under.sqrt()) / a));
    way.filter(|(_, leaves)| *leaves > 0.0)
}

/// Whether an aurora may glow at a place: in its layer, and in the oval around either of the magnetic
/// poles, at its widest (docs/parts/aurora.md).
fn may_glow(place: DVec3) -> bool {
    const POLE: DVec3 = DVec3::new(0.047278, -0.152731, 0.987136);
    let from_centre = place.length();
    let north = place.z / from_centre;
    let height = from_centre - (WGS84_A - (WGS84_A - WGS84_B) * north * north);
    let from_pole = (place.dot(POLE).abs() / from_centre).min(1.0).acos().to_degrees();
    let kp = f64::from(Sky::default().kp);
    height > AURORA_LAYER[0] && (8.1 + 1.03 * kp..23.5 + 2.04 * kp).contains(&from_pole)
}

/// Triangles in the picture: what docs/parts/land.md found at its harder places, and in between what
/// lies between them.
fn triangles(height: f64) -> u32 {
    const FOUND: [(f64, f64); 6] =
        [(0.0, 0.0), (2.0e4, 7_757.0), (1.0e5, 11_323.0), (4.0e5, 23_931.0), (3.0e6, 42_593.0), (1.6e7, 71_836.0)];
    let above = FOUND.iter().position(|f| height < f.0).unwrap_or(FOUND.len());
    let Some(&(top, more)) = FOUND.get(above) else { return 71_836 };
    let (bottom, few) = FOUND[above.max(1) - 1];
    // (Rounded, not cut off: at the heights above it is a whole number, but for its last bit.)
    (few + (more - few) * (height - bottom) / (top - bottom)).round() as u32
}

fn look(view: &View) -> Moment {
    const TOP_OF_THE_AIR: f64 = 100_000.0;
    let cam = &view.camera;
    let tan_y = (cam.fov_y * 0.5).tan();
    let tan_x = tan_y * f64::from(view.width) / f64::from(view.height);
    let (right, up, forward) = (cam.right() * tan_x, cam.up() * tan_y, cam.forward());
    let aurora = aurora_in_sight(view, Sky::default().kp, OutputMode::SdrSrgb);
    let mut seen = Moment { triangles: triangles(ecef_to_geodetic(cam.pos).height), ..Moment::default() };
    for ray in 0..ALL_RAYS {
        let (column, row) = (f64::from(ray % RAYS.0), f64::from(ray / RAYS.0));
        // Each column stands a little lower than the one before, by the golden ratio. In rows a whole one
        // would be above a horizon or below it.
        let across = (column + 0.5) / f64::from(RAYS.0) * 2.0 - 1.0;
        let down = (row + (0.618_034 * column + 0.5) % 1.0) / f64::from(RAYS.1) * 2.0 - 1.0;
        let dir = (forward + right * across - up * down).normalize();
        let ground = through(cam.pos, dir, 0.0);
        if ground.is_some() {
            seen.ground += 1;
        } else if through(cam.pos, dir, TOP_OF_THE_AIR).is_some() {
            seen.air += 1;
        }
        if let (true, Some((enters, leaves))) = (aurora, through(cam.pos, dir, AURORA_LAYER[1])) {
            let (from, to) = (enters.max(0.0), ground.map_or(leaves, |way| way.0));
            let place = |i: u32| cam.pos + dir * (from + (to - from) * (f64::from(i) + 0.5) / 12.0);
            seen.aurora += u32::from((0..12).any(|i| may_glow(place(i))));
        }
    }
    seen
}

/// `pilot` moves the camera on to a time, and says whether it does move. It begins at a time (Unix,
/// seconds), and at every second look the eyes want so many times the exposure that they should.
fn fly(
    name: &'static str,
    seconds: u32,
    (begin, brighter): (f64, f32),
    mut camera: Camera,
    mut pilot: impl FnMut(f64, &mut Camera) -> bool,
) -> Flight {
    let light = |camera: Camera, now: f64| exposure_for(light_in_view(&view(camera, begin + now, 1.0), Features::ALL));
    let mut bright = light(camera, 0.0);
    let mut eyes = Eyes::used_to(bright);
    let mut moments: Vec<Moment> = Vec::new();
    for i in 0..seconds as usize * MOMENTS as usize {
        let now = i as f64 / MOMENTS;
        let moves = pilot(now, &mut camera);
        if i % LOOK == 0 {
            bright = light(camera, now) * if i % (2 * LOOK) == 0 { brighter } else { 1.0 };
        }
        let adapting = eyes.adapt(bright, 1.0 / MOMENTS);
        let seen = if i % LOOK == 0 { look(&view(camera, begin + now, eyes.exposure())) } else { moments[i - 1] };
        moments.push(Moment { moving: moves || adapting, ..seen });
    }
    Flight { name, moments }
}

/// Keys that are held from one second to another, and strokes of a finger from one to another, so many
/// points a second to the right and down, over a view 800 points high.
fn by_hand<'a>(keys: &'a [(f64, f64, Motion)], strokes: &'a [(f64, f64, f64, f64)]) -> impl FnMut(f64, &mut Camera) -> bool + use<'a> {
    let mut controls = FlyControls::default();
    move |now, camera| {
        for &(from, to, motion) in keys {
            controls.set(motion, now >= from && now < to);
        }
        for &(from, to, right, down) in strokes {
            if now >= from && now < to {
                controls.drag(right / MOMENTS, down / MOMENTS, 800.0, camera.fov_y);
            }
        }
        let moves = !controls.is_still();
        controls.step(camera, &CONFIG, 1.0 / MOMENTS);
        moves
    }
}

fn along(path: impl Fn(f64) -> Camera) -> impl FnMut(f64, &mut Camera) -> bool {
    move |now, camera| {
        *camera = path(now);
        true
    }
}

fn from(lat: f64, lon: f64, height: f64, heading: f64, pitch: f64) -> Camera {
    // 35 degrees across, as a phone is held.
    let fov_y = 2.0 * (17.5f64.to_radians().tan() * 2400.0 / 1080.0).atan();
    Camera::from_geodetic(Geodetic::from_degrees(lat, lon, height), heading.to_radians(), pitch.to_radians(), 0.0, fov_y)
}

/// Where three of the flights begin: latitude, longitude, height, and how far the camera looks up.
const THE_GLOBE: [f64; 4] = [20.0, 10.0, 1.7e7, -90.0];
const EUROPE: [f64; 4] = [52.0, 15.0, 4.0e6, -90.0];
const FINLAND: [f64; 4] = [60.2, 22.0, 2.0e4, -20.0];

/// Movements, and how long nothing moves after each, in moments. A tap moves the map for a fifteenth of a second.
const TOUCHES: [(u32, u32); 8] = [(30, 12), (30, 12), (4, 12), (4, 12), (60, 30), (45, 12), (90, 60), (30, 200)];

/// Over Europe with a finger that is on the screen and off it again: with rests of a fifth of a second, which are too short for a picture at rest,
/// of half a second and one, and of more than three. It is none of [`flights`], so what these come to is what it was without it.
pub fn restless(further_north: f64, brighter: f32) -> Flight {
    let path = |s: f64| from(52.0 + further_north, 15.0 + 4.0 * s, 4.0e6, 10.0 * s, -90.0);
    let round = TOUCHES.iter().map(|(moves, rests)| moves + rests).sum::<u32>();
    let mut flown = 0.0;
    fly("short rests", 40, (DAY, brighter), path(0.0), move |now, camera| {
        let mut moment = (now * MOMENTS).round() as u32 % round;
        let mut touches = TOUCHES.iter();
        let moves = loop {
            let (moves, rests) = touches.next().expect("less than all of them");
            if moment < moves + rests {
                break moment < *moves;
            }
            moment -= moves + rests;
        };
        if moves {
            flown += 1.0 / MOMENTS;
            *camera = path(flown);
        }
        moves
    })
}

/// The way of the first three of [`flights`], for so many seconds: long enough to see whether a phone gets out of what it once is in. None of
/// these is in a table.
pub fn long(name: &'static str, seconds: u32, further_north: f64, brighter: f32) -> Flight {
    let [lat, lon, height, pitch] = match name {
        "the globe" => THE_GLOBE,
        "Europe" => EUROPE,
        "Finland" => FINLAND,
        _ => unreachable!("no such flight: {name}"),
    };
    let path = move |s: f64| from(lat + further_north, lon + 1.0e-6 * height * s, height, 10.0 * s, pitch);
    fly(name, seconds, (DAY, brighter), path(0.0), along(path))
}

/// All flights, the last two for special purposes: a phone that lies on a table, and ten minutes in
/// which it gets hot.
pub fn flights() -> Vec<Flight> {
    nudged(0.0, 1.0)
}

/// The same, but so many degrees further north, and at every second look so many times brighter. A test
/// shows that a hair of either makes no difference.
pub fn nudged(further_north: f64, brighter: f32) -> Vec<Flight> {
    use Motion::*;
    let (day, night) = ((DAY, brighter), (NIGHT, brighter));
    let at = |lat: f64, lon: f64, height: f64, heading: f64, pitch: f64| from(lat + further_north, lon, height, heading, pitch);
    // Over a place, slowly turning.
    let over = |name, time, [lat, lon, height, pitch]: [f64; 4]| {
        let path = move |s: f64| at(lat, lon + 1.0e-6 * height * s, height, 10.0 * s, pitch);
        fly(name, 30, time, path(0.0), along(path))
    };
    // Down from where the whole Earth is seen, with a look around on the ground, and up again.
    let descent = [
        (0.5, 14.0, Forward),
        (12.0, 13.6, NoseUp),
        (15.0, 19.0, TurnLeft),
        (20.0, 23.0, TurnRight),
        (24.0, 39.0, Up),
        (26.0, 27.5, NoseDown),
    ];
    let turning = [(0.2, 12.0, TurnLeft), (13.0, 20.0, TurnRight), (20.0, 23.0, NoseDown), (24.0, 27.0, NoseUp), (27.0, 30.0, Forward)];
    // A finger that turns the view, lets go and takes hold again.
    let strokes: Vec<_> = (0..20)
        .map(|i| {
            let begin = 0.3 + 1.7 * f64::from(i);
            let (right, down) = [(500.0, 0.0), (-300.0, 120.0), (-400.0, -80.0), (100.0, 260.0), (120.0, -280.0)][i as usize % 5];
            (begin, begin + 0.5 + 0.1 * f64::from(i % 5), right, down)
        })
        .collect();
    // Around the Earth over both poles in two minutes, through day, dusk and night.
    let around = |s: f64| match (10.0 + 3.0 * s) % 360.0 {
        north if north < 90.0 => at(north, 20.0, 2.0e5, 0.0, -25.0),
        south if south < 270.0 => at(180.0 - south, 200.0, 2.0e5, 180.0, -25.0),
        north => at(north - 360.0, 20.0, 2.0e5, 0.0, -25.0),
    };
    let country = |s: f64| {
        let (lat, height) = (48.0 + 6.0 * (s * 0.02).sin(), 3.0e4 + 2.0e4 * (s * 0.1).sin());
        at(lat, 5.0 + 0.05 * s, height, 90.0 + 20.0 * (s * 0.05).sin(), -20.0)
    };
    vec![
        over("the globe", day, THE_GLOBE),
        over("Europe", day, EUROPE),
        over("Finland", day, FINLAND),
        over("an aurora", night, [60.0, 20.0, 4.0e5, -15.0]),
        fly("down and up", 40, day, at(47.0, 11.0, 1.7e7, 0.0, -90.0), by_hand(&descent, &[])),
        fly("turning", 30, day, at(47.0, 11.0, 1.1e4, 0.0, -5.0), by_hand(&turning, &[])),
        fly("a finger", 34, day, at(45.0, 8.0, 3.0e5, 20.0, -35.0), by_hand(&[], &strokes)),
        fly("over the poles", 120, night, around(0.0), along(around)),
        fly("on a table", 30, day, at(52.0, 15.0, 4.0e6, 0.0, -90.0), by_hand(&[], &[])),
        fly("ten minutes", 600, day, country(0.0), along(country)),
    ]
}
