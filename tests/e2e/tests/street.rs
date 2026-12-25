//! Buildings on the globe, in pictures: held against what somebody sees who stands there (`e2e::eye` and
//! `e2e::street`), and against the light that sun and sky send.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, MAX_HOUSES, OutputMode, View};
use atlas_gate::buildings::File;
use atlas_geo::{Place, enu_basis, geodetic_to_ecef};
use atlas_globe::moon::moonlight;
use atlas_houses::REACH;
use atlas_houses::light::{GROUND, Light};
use atlas_math::{DQuat, DVec3, f16_to_f32};
use e2e::atmosphere_reference::{EARTH, Quadrature, henyey_greenstein, pixel_dir, ray_radiance, rayleigh_phase, sun_transmittance};
use e2e::buildings::{LIMIT, Metres};
use e2e::eye::Town;
use e2e::osm::Map;
use e2e::reference::project;
use e2e::sky::codes;
use e2e::street::{Built, HAZE, Street, Verdict, build, file_of, village};
use e2e::{Rng, engine, gpu_lock};
use std::f64::consts::{PI, TAU};

/// Where a village is, and how to look at it.
struct There {
    metres: Metres,
    axes: (DVec3, DVec3, DVec3),
}

impl There {
    fn at(place: Place) -> Self {
        let g = place.geodetic(0.0);
        Self { metres: Metres::around(place), axes: enu_basis(g.lat, g.lon) }
    }

    /// So many metres to the east, to the north and up.
    fn point(&self, [east, north, up]: [f64; 3]) -> DVec3 {
        geodetic_to_ecef(self.metres.place([east, north]).geodetic(up))
    }

    /// The direction to something so many degrees above the horizon, and so many to the east from north.
    fn way(&self, high: f64, aside: f64) -> DVec3 {
        let ((sin, cos), (east, north, up)) = (aside.to_radians().sin_cos(), self.axes);
        (north * cos + east * sin) * high.to_radians().cos() + up * high.to_radians().sin()
    }

    /// What somebody sees who looks from one place to another, under so many degrees.
    fn look(&self, from: [f64; 3], to: [f64; 3], fov: f64, size: (u32, u32), sun_dir: DVec3, exposure: f32) -> View {
        let (from, to) = (self.point(from), self.point(to));
        // (Straight down, north is above.)
        let high = if (to - from).normalize().cross(self.axes.2).length() > 0.01 { self.axes.2 } else { self.axes.1 };
        let camera = Camera::look_at(from, to, high, fov.to_radians());
        View { camera, width: size.0, height: size.1, density: 1.0, sun_dir, sun_illuminance: e2e::SUN, exposure }
    }
}

/// Everything that a globe has without any data.
fn all() -> Features {
    [Features::SUN, Features::DITHER, Features::MOON, Features::BUILDINGS].into_iter().fold(Features::ALL, Features::with)
}

fn frame(view: &View, scene: &Scene, features: Features, output: OutputMode) -> Frame {
    let mut frame = Frame::new();
    build_frame_with(&mut frame, view, scene, &Settings { features, tier: 1, output }).unwrap();
    frame
}

/// Red, green and blue of all pixels: numbers of the output from 0 to 1, or light if it has no steps.
fn pixels(engine: &mut Engine, frame: &Frame) -> Vec<[f64; 3]> {
    engine.render(frame).unwrap();
    let output = engine.output();
    let size = if output == OutputMode::LinearHdr { 8 } else { 4 };
    let light = |bits: f64| f64::from(f16_to_f32(bits as u16));
    let number = |code: f64| if output == OutputMode::LinearHdr { light(code) } else { code / f64::from(output.steps()) };
    engine.pixels().chunks_exact(size).map(|pixel| codes(output, pixel).map(number)).collect()
}

fn with(built: &Built, size: (u32, u32), output: OutputMode) -> Engine {
    let mut engine = engine(size.0, size.1, output);
    engine.set_depth(true).unwrap();
    engine.set_houses(Some(&built.meshes)).unwrap();
    engine
}

/// A picture of some buildings, and what an eye says to it.
struct Judged {
    verdict: Verdict,
    /// How many pieces of them were drawn.
    drawn: usize,
    /// Which pixels are not as they are without them.
    changed: Vec<bool>,
}

/// `moon`: where it is, if there is one.
fn judged(name: &str, built: &Built, view: &View, moon: Option<DVec3>, features: Features, output: OutputMode) -> Judged {
    let mut engine = with(built, (view.width, view.height), output);
    let scene = Scene { houses: Some(&built.houses), moon, ..Scene::default() };
    let frames = [scene, Scene { houses: None, ..scene }].map(|scene| frame(view, &scene, features, output));
    let [shown, bare] = frames.each_ref().map(|frame| pixels(&mut engine, frame));
    let street = Street::new(&built.town, view, moon.map(|place| moonlight(view, place)), features, output);
    let verdict = street.drawn_by(engine.device().name()).judge(&shown, &bare);
    println!(
        "{name}: {} pixels without a building, {} of buildings alone, {} of both; {:.1} steps of play, {:.2} from its end; {} wrong",
        verdict.free,
        verdict.full,
        verdict.mixed,
        verdict.play,
        verdict.worst,
        verdict.wrong.len()
    );
    let changed = shown.iter().zip(&bare).map(|(a, b)| a != b).collect();
    Judged { verdict, drawn: frames[0].drawn_houses().len(), changed }
}

#[test]
fn e2e_a_village_looks_as_it_does_to_an_eye() {
    let _gpu = gpu_lock();
    const SIZE: (u32, u32) = (320, 200);
    /// Where the sun is, or by night the Moon: how high, and how far to the east from north.
    struct Shot {
        name: &'static str,
        place: (f64, f64),
        from: [f64; 3],
        to: [f64; 3],
        fov: f64,
        sun: [f64; 2],
        moon: Option<[f64; 2]>,
        exposure: f32,
        output: OutputMode,
        features: Features,
        /// At least so many pixels show only buildings, and so many something else as well: only where what is seen of a
        /// building ends.
        least: [usize; 2],
    }
    let day = Shot {
        name: "in a street",
        place: (52.0, 21.0),
        from: [-20.0, -95.0, 2.0],
        to: [-20.0, 100.0, 9.0],
        fov: 60.0,
        sun: [38.0, 140.0],
        moon: None,
        exposure: 1.4,
        output: OutputMode::SdrSrgb,
        features: all(),
        least: [15_000, 700],
    };
    let shots = [
        Shot {
            name: "from a roof",
            from: [0.0, 0.0, 62.0],
            to: [60.0, 80.0, 0.0],
            fov: 70.0,
            sun: [17.0, 260.0],
            exposure: 2.0,
            output: OutputMode::Hdr10Pq,
            place: (-33.9, 18.4),
            least: [8_000, 1_000],
            ..day
        },
        Shot {
            name: "from five kilometres",
            from: [-3300.0, -3300.0, 700.0],
            to: [0.0, 0.0, 10.0],
            fov: 4.0,
            sun: [55.0, 200.0],
            output: OutputMode::LinearHdr,
            place: (0.0, -78.5),
            // (From there each of them hides most of the ground behind it.)
            least: [3_000, 700],
            ..day
        },
        Shot {
            name: "from above",
            from: [0.0, 0.0, 900.0],
            to: [0.0, 0.0, 0.0],
            fov: 22.0,
            sun: [30.0, 90.0],
            output: OutputMode::SdrSrgb10,
            place: (43.7311, 7.4197),
            least: [3_000, 1_200],
            ..day
        },
        Shot {
            name: "at dusk",
            from: [-150.0, -90.0, 60.0],
            to: [0.0, 0.0, 10.0],
            sun: [-3.0, 300.0],
            exposure: 250.0,
            place: (71.0, -180.0),
            least: [8_000, 1_000],
            ..day
        },
        Shot {
            name: "by moonlight",
            from: [150.0, 40.0, 30.0],
            to: [0.0, 0.0, 10.0],
            sun: [-50.0, 20.0],
            moon: Some([42.0, 190.0]),
            exposure: 5.0e5,
            least: [8_000, 1_000],
            ..day
        },
        Shot {
            name: "without air",
            from: [150.0, -140.0, 25.0],
            to: [0.0, 0.0, 10.0],
            features: all().without(Features::ATMOSPHERE),
            least: [8_000, 700],
            ..day
        },
        day,
    ];
    let mut complaints = Vec::new();
    for shot in shots {
        let there = There::at(Place::from_degrees(shot.place.0, shot.place.1).unwrap());
        let built = build(&village(Place::from_degrees(shot.place.0, shot.place.1).unwrap(), 5));
        let view = there.look(shot.from, shot.to, shot.fov, SIZE, there.way(shot.sun[0], shot.sun[1]), shot.exposure);
        let moon = shot.moon.map(|[high, aside]| view.camera.pos + there.way(high, aside) * 384_400_000.0);
        let Judged { verdict, .. } = judged(shot.name, &built, &view, moon, shot.features, shot.output);
        let mut complain = |what: String| complaints.push(format!("{}: {what}", shot.name));
        if !verdict.wrong.is_empty() {
            complain(format!("{} pixels are wrong, as {:?}", verdict.wrong.len(), &verdict.wrong[..verdict.wrong.len().min(5)]));
        }
        if verdict.full < shot.least[0] || verdict.mixed < shot.least[1] {
            complain(format!("hardly anything to see, {} and {} pixels", verdict.full, verdict.mixed));
        }
        // (Else anything would do. Steps of ten bits are a quarter of those of eight.)
        if verdict.play >= if shot.output == OutputMode::SdrSrgb10 { 4.0 * 14.0 } else { 14.0 } {
            complain(format!("{} steps of play", verdict.play));
        }
    }
    assert!(complaints.is_empty(), "{}", complaints.join("\n"));
}

/// One building from so close that each of its faces is many pixels wide, without air, in numbers that have no steps. So the
/// judge lets nothing through but what the ways that its corners look are off.
fn from_close_by(name: &str, corners: u32, tags: &[(&str, &str)], [from, to]: [[f64; 3]; 2], sun: [f64; 2]) {
    const SIZE: (u32, u32) = (48, 32);
    let there = There::at(Place::from_degrees(47.0, 8.0).unwrap());
    let corner = |i| {
        let (sin, cos) = (TAU * (f64::from(i) + 0.5) / f64::from(corners)).sin_cos();
        there.metres.place([12.0 * cos, 12.0 * sin])
    };
    let mut map = Map::default();
    map.ring(&(0..corners).map(corner).collect::<Vec<_>>(), &[&[("building", "yes")], tags].concat());
    let built = build(&map);
    let view = there.look(from, to, 50.0, SIZE, there.way(sun[0], sun[1]), 1.0);
    let Judged { verdict, .. } = judged(name, &built, &view, None, all().without(Features::ATMOSPHERE), OutputMode::LinearHdr);
    assert!(
        verdict.wrong.is_empty(),
        "{name}: {} pixels are wrong, as {:?}",
        verdict.wrong.len(),
        &verdict.wrong[..5.min(verdict.wrong.len())]
    );
    assert!(verdict.full > (SIZE.0 * SIZE.1 / 4) as usize, "{name}: {} pixels of it", verdict.full);
}

/// On a dome the light of a low sun ends between two corners, where the dome turns away from it, and not at the next one.
#[test]
fn e2e_sunlight_ends_where_a_dome_turns_away() {
    let _gpu = gpu_lock();
    let dome = [("height", "16"), ("roof:shape", "dome"), ("roof:height", "12")];
    from_close_by("a dome", 12, &dome, [[-10.0, -12.0, 28.0], [0.0, 0.0, 8.0]], [12.0, 90.0]);
}

/// The floor of a house on stilts looks straight down, and gets what the ground gives back.
#[test]
fn e2e_the_floor_of_a_house_on_stilts_looks_down() {
    let _gpu = gpu_lock();
    let raised = [("height", "12"), ("min_height", "6")];
    from_close_by("a floor", 4, &raised, [[-9.0, -11.0, 1.7], [2.0, 1.0, 6.0]], [10.0, 90.0]);
}

/// What falls on a surface is what the sky of the tests sends there, and what the ground gives back.
#[test]
fn e2e_a_building_stands_in_the_light_of_sun_and_sky() {
    let mut rng = Rng(17);
    let there = There::at(Place::from_degrees(47.0, 8.0).unwrap());
    let place = there.point([0.0, 0.0, 1.0]);
    let up = there.axes.2;
    // How far it may be off on flat roofs, on walls and on slopes: as the document says (docs/parts/houses.md). Late in the
    // dusk light comes from a narrow strip above the horizon only, and on walls that is not what the program makes of it.
    let (usual, late) = ([0.10, 0.10, 0.20], [0.10, 0.30, 0.35]);
    // (None of these is a row of the table.)
    for (high, allowed) in
        [(80.0, usual), (57.0, usual), (41.0, usual), (21.0, usual), (8.0, usual), (1.2, usual), (-2.2, usual), (-4.0, late), (-5.2, late)]
    {
        let sun = there.way(high, 77.0);
        let view = there.look([0.0, 0.0, 1.0], [0.0, 10.0, 1.0], 60.0, (100, 100), sun, 1.0);
        let light = Light::of(&view, None, Features::ALL);
        assert_eq!(light.from, sun);
        // The whole sky in steps of up to 6 degrees, closer to each other at the horizon.
        const ROWS: u32 = 16;
        const COLUMNS: u32 = 60;
        let ways: Vec<(DVec3, f64)> = (0..ROWS * COLUMNS)
            .map(|i| {
                let [row, column] = [i / COLUMNS, i % COLUMNS].map(|i| f64::from(i) + 0.5);
                let part = row / f64::from(ROWS);
                let (level, (sin, cos)) = ((1.0 - part.powi(4)).sqrt(), (TAU * column / f64::from(COLUMNS)).sin_cos());
                let way = (there.axes.0 * cos + there.axes.1 * sin) * level + up * (part * part);
                (way, 2.0 * part / f64::from(ROWS) * TAU / f64::from(COLUMNS))
            })
            .collect();
        let sky: Vec<(DVec3, [f64; 3])> = std::thread::scope(|scope| {
            let parts = ways.chunks(ways.len().div_ceil(8)).map(|ways| {
                scope.spawn(move || {
                    let of = |(way, wide): &(DVec3, f64)| {
                        (
                            *way,
                            ray_radiance(&EARTH, place, *way, sun, f64::from(e2e::SUN), Quadrature::DEFAULT).rgb.map(|light| light * wide),
                        )
                    };
                    ways.iter().map(of).collect::<Vec<_>>()
                })
            });
            parts.collect::<Vec<_>>().into_iter().flat_map(|part| part.join().unwrap()).collect()
        });
        let direct = if high > 0.0 { sun_transmittance(&EARTH, place, sun, Quadrature::DEFAULT) } else { [0.0; 3] };
        let mut worst = [[0f64; 2]; 3];
        for i in 0..300 {
            // Flat roofs, walls, and slopes of up to 60 degrees.
            let (kind, (sin, cos)) = (i % 3, rng.range(0.0, TAU).sin_cos());
            let tilt = [0.0, PI / 2.0, rng.range(0.1, PI / 3.0)][kind];
            let looks = (there.axes.0 * cos + there.axes.1 * sin) * tilt.sin() + up * tilt.cos();
            let got = light.on(looks, up);
            for c in 0..3 {
                let sent: f64 = sky.iter().map(|(way, light)| light[c] * way.dot(looks).max(0.0)).sum();
                let back = 0.5 * (1.0 - tilt.cos()) * GROUND[c] * direct[c] * high.to_radians().sin().max(0.0) * PI;
                let from_the_sun = direct[c] * looks.dot(sun).max(0.0) * PI;
                // The part from everywhere else, and all of it.
                let off = got[c] - from_the_sun - sent - back;
                worst[kind][0] = worst[kind][0].max((off / (sent + back)).abs());
                worst[kind][1] = worst[kind][1].max((off / (sent + back + from_the_sun)).abs());
            }
        }
        println!("sun at {high} degrees: off by {worst:.3?} of what comes from the sky, and of all light, on flat roofs, walls and slopes");
        assert!((0..3).all(|kind| worst[kind][0] < allowed[kind]), "sun at {high} degrees: {worst:?}");
    }
}

/// The air before a building, in one closed form and with the same light all the way (`shaders/house.vert`), is what
/// many small steps add up to.
#[test]
fn e2e_the_air_before_a_building_is_what_small_steps_add_up_to() {
    let (mut rng, nobody) = (Rng(31), Town::default());
    let there = There::at(Place::from_degrees(47.0, 8.0).unwrap());
    let up = there.axes.2;
    // The lower the sun is, the more its light grows with height, and dust is lower down than air. The program has one light
    // for both. (No picture here has so low a sun; what the judge of pictures lets through is `HAZE`.)
    for (high, allowed) in [(80.0, HAZE), (45.0, HAZE), (20.0, HAZE), (10.0, HAZE), (5.0, 0.06), (2.0, 0.11), (0.5, 0.17)] {
        let mut worst = [0f64; 2];
        for height in [2.0, 30.0, 150.0, 400.0, 1_000.0, 2_500.0, 4_500.0] {
            let view = there.look([0.0, 0.0, height], [0.0, 10.0, 0.0], 60.0, (100, 100), there.way(high, 77.0), 1.0);
            let street = Street::new(&nobody, &view, None, Features::ALL, OutputMode::LinearHdr);
            for _ in 0..200 {
                let (aside, sideways) = (rng.range(0.0, TAU).sin_cos(), rng.range(1.0, (REACH * REACH - height * height).sqrt()));
                let way = there.point([sideways * aside.0, sideways * aside.1, rng.range(0.0, 100.0)]) - view.camera.pos;
                let (clear, haze) = street.through_air(view.camera.pos, way.normalize(), way.length());
                let [closed_clear, closed_haze] = closed(&street.light, up, height, way);
                for c in 0..3 {
                    worst[0] = worst[0].max((closed_clear[c] - clear[c]).abs());
                    worst[1] = worst[1].max((closed_haze[c] / haze[c] - 1.0).abs());
                }
            }
        }
        println!(
            "sun at {high} degrees: up to {:.5} of the light too much or too little comes through, and {:.4} of the haze",
            worst[0], worst[1]
        );
        assert!(worst[0] < 0.002 && worst[1] < allowed, "sun at {high} degrees: {worst:?}");
    }
}

/// What the vertex program makes of the air on a way (in metres, from so high above the ground on): how much light it lets
/// through, and how much it adds.
fn closed(light: &Light, up: DVec3, height: f64, way: DVec3) -> [[f64; 3]; 2] {
    let (far, rise, mu) = (way.length(), way.dot(up), way.normalize().dot(light.from));
    let dense = [EARTH.rayleigh_scale_height, EARTH.mie_scale_height].map(|scale| {
        let (middle, half) = (height + 0.5 * rise, 0.5 * rise / scale);
        (-middle / scale).exp() * if half.abs() < 1.0e-6 { 1.0 } else { half.sinh() / half }
    });
    let phases = [rayleigh_phase(mu), henyey_greenstein(EARTH.mie_g, mu)];
    let lost: [f64; 3] = std::array::from_fn(|c| EARTH.rayleigh_scattering[c] * dense[0] + EARTH.mie_extinction * dense[1]);
    let clear = lost.map(|lost| (-lost * far).exp());
    let sent: [f64; 3] =
        std::array::from_fn(|c| EARTH.rayleigh_scattering[c] * dense[0] * phases[0] + EARTH.mie_scattering * dense[1] * phases[1]);
    [clear, std::array::from_fn(|c| light.air[c] * sent[c] / lost[c] * (1.0 - clear[c]))]
}

/// In a dusk that takes an hour nothing jumps, also when the Moon takes over from the sun.
#[test]
fn e2e_dusk_comes_without_a_step() {
    let there = There::at(Place::from_degrees(47.0, 8.0).unwrap());
    let up = there.axes.2;
    let moon = there.way(35.0, 200.0);
    // Walls, slopes and a flat roof.
    let sides = (0..24).map(|i| there.way([0.0, 30.0, 60.0][i % 3], 45.0 * (i / 3) as f64));
    let walls: Vec<DVec3> = sides.chain([up]).collect();
    // While the disc of the sun sets, up to 0.25% of it goes in every thousandth of a degree: it is 0.533 degrees wide, and
    // in the middle 4 / pi times as wide as on average. A wall loses so much then of what the whole disc gave it. All else
    // comes from the sky, which gets darker by at most 5.7% in a hundredth of a degree (that is how its table falls).
    for moon in [Some((moon, 2.0e-6)), None] {
        let at = |high: f64| {
            let view = there.look([0.0, 0.0, 30.0], [0.0, 10.0, 1.0], 60.0, (100, 100), there.way(high, 280.0), 1.0);
            let light = Light::of(&view, moon, Features::ALL);
            walls.iter().map(|looks| light.on(*looks, up)).collect::<Vec<_>>()
        };
        let [whole, gone] = [0.28, -0.28].map(at);
        let mut before = at(3.0);
        let mut fastest = (0f64, 0.0);
        for i in 1..=15_000 {
            // A quarter of a second on the equator.
            let high = 3.0 - f64::from(i) * 0.001;
            let now = at(high);
            for (wall, (a, b)) in before.iter().flatten().zip(now.iter().flatten()).enumerate() {
                assert!(*b > 0.0, "black, or less, at {high} degrees");
                let [whole, gone] = [&whole, &gone].map(|light| light[wall / 3][wall % 3]);
                let sets = if high.abs() < 0.28 { 0.0025 * (whole - gone).max(0.0) } else { 0.0 };
                let step = ((a - b).abs() - sets) / a.min(*b);
                if step > fastest.0 {
                    fastest = (step, high);
                }
            }
            before = now;
        }
        println!("by up to {:.5} of itself in a thousandth of a degree, at {:.3} degrees", fastest.0, fastest.1);
        assert!(fastest.0 < 0.006, "a step of {} at {} degrees", fastest.0, fastest.1);
    }
}

/// From `grain` to `shown` the two programs say the same, but for the exposure.
#[test]
fn e2e_a_building_and_the_ground_go_through_the_same_curves() {
    let text = |file: &str| std::fs::read_to_string(format!("{}/../../shaders/{file}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let part = |text: &str, from: &str, to: &str| {
        let begin = text.find(from).unwrap_or_else(|| panic!("no {from:?}"));
        let end = begin + text[begin..].find(to).unwrap_or_else(|| panic!("no {to:?}"));
        text[begin..end].to_string()
    };
    let [house, globe] = ["house.frag", "globe.frag"].map(text);
    for (from, to) in [("float grain(", "\n}\n"), ("vec3 tonemap_aces(", "\n}\n"), ("vec3 srgb_oetf(", "\n}\n"), ("vec3 pq_oetf(", "\n}\n")]
    {
        assert_eq!(part(&house, from, to), part(&globe, from, to));
    }
    let own = part(&house, "vec3 shown(", "\n}\n");
    let theirs = part(&globe, "vec3 shown(", "\n}\n");
    assert_eq!(own, theirs.replace("radiance * pc.cam_r.w", "radiance"), "(but for the exposure)");
}

/// A house with straight walls, so many metres to the east and to the north, so wide and so high.
fn block(map: &mut Map, metres: &Metres, [x, y]: [f64; 2], wide: f64, high: &str) {
    let ring = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]].map(|[dx, dy]| metres.place([x + dx * wide, y + dy * wide]));
    map.ring(&ring, &[("building", "yes"), ("height", high)]);
}

/// What is too large for the steps of a tile of level 14 is in a tile of a lower level, and its steps are twice as long, or
/// four times. A pier of 2.4 km and a wall of 5 km stand among small houses in place, as large as they are and behind as much
/// air as those.
#[test]
fn e2e_what_is_too_large_for_a_small_tile_stands_among_small_houses() {
    let _gpu = gpu_lock();
    const SIZE: (u32, u32) = (240, 120);
    let there = There::at(Place::from_degrees(41.3, 19.4).unwrap());
    let mut map = Map::default();
    for (north, [long, wide], high) in [(0.0, [2_400.0, 30.0], "12"), (400.0, [5_000.0, 20.0], "40")] {
        let ring = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]].map(|[x, y]| there.metres.place([x * long, north + y * wide]));
        map.ring(&ring, &[("building", "yes"), ("height", high)]);
    }
    for i in 0..12 {
        block(&mut map, &there.metres, [f64::from(i) * 200.0 - 1_100.0, [-60.0, 70.0][i as usize % 2]], 30.0, "25");
    }
    let file = file_of(&map);
    let levels: Vec<u8> = File::new(&file, LIMIT).unwrap().tiles().map(|(tile, _)| tile.level).collect();
    let built = build(&map);
    let view = there.look([-2_600.0, -700.0, 260.0], [0.0, 0.0, 0.0], 24.0, SIZE, there.way(35.0, 200.0), 1.0);
    let Judged { verdict, .. } = judged("a pier", &built, &view, None, all(), OutputMode::LinearHdr);
    let some = &verdict.wrong[..verdict.wrong.len().min(5)];
    assert!(some.is_empty(), "{} pixels are wrong, as {some:?}", verdict.wrong.len());
    // Tiles of three levels are to be seen, and not just a little.
    let mut seen = [0; 3];
    for pixel in 0..SIZE.0 * SIZE.1 {
        let [x, y] = [pixel % SIZE.0, pixel / SIZE.0].map(|at| f64::from(at) + 0.5);
        if let Some(first) = built.town.seen(view.camera.pos, pixel_dir(&view, x, y)) {
            seen[usize::from(levels[built.tiles[first.solid] as usize]) - 12] += 1;
        }
    }
    assert!(seen.iter().all(|pixels| *pixels > 100), "{seen:?} pixels of buildings in tiles of levels 12, 13 and 14");
}

/// The Earth hides what stands behind the horizon, from its foot up: as much of it as a ray says that meets the
/// ellipsoid before it meets the building.
#[test]
fn e2e_what_stands_behind_the_horizon_is_hidden() {
    let _gpu = gpu_lock();
    const SIZE: (u32, u32) = (240, 160);
    // (A place that is not in the middle of a tile.)
    let there = There::at(Place::from_degrees(50.0, 14.0).unwrap());
    // How high the viewer is and how far away, how wide the building is and how high, how many degrees the picture is
    // high, and how many metres of the building are above the horizon: its height, less the square of how
    // far it is behind the horizon over the diameter of the Earth. (That from space is worked out on the ellipse of the
    // meridian instead.)
    let cases = [
        ("on this side", 2.0, 4_900.0, 10.0, "10", 0.5, 10.0),
        ("a little behind", 2.0, 8_000.0, 10.0, "10", 0.3, 9.3),
        ("the most of it", 2.0, 15_000.0, 10.0, "10", 0.25, 2.2),
        ("the same through another lens", 2.0, 15_000.0, 10.0, "10", 1.0, 2.2),
        ("nearly all", 2.0, 16_000.0, 10.0, "10", 0.15, 0.6),
        ("all", 2.0, 17_000.0, 10.0, "10", 0.15, 0.0),
        ("a tower", 2.0, 100_000.0, 50.0, "828", 0.25, 120.0),
        ("from a hill", 300.0, 80_000.0, 30.0, "40", 0.1, 14.1),
        ("from space", 1.0e6, 3_417_000.0, 100.0, "828", 0.1, 599.0),
        ("the far side", 1.0e6, 15_000_000.0, 100.0, "828", 30.0, 0.0),
    ];
    for (name, height, away, wide, high, fov, left) in cases {
        let mut map = Map::default();
        block(&mut map, &there.metres, [0.0, 0.0], wide, high);
        let mut built = build(&map);
        built.houses.reach = f64::INFINITY;
        let top: f64 = high.parse().unwrap();
        let view = there.look([0.0, -away, height], [0.0, 0.0, top - 0.5 * left], fov, SIZE, there.way(30.0, 210.0), 1.0);
        let Judged { verdict, drawn, .. } = judged(name, &built, &view, None, all().without(Features::ATMOSPHERE), OutputMode::SdrSrgb);
        let some = &verdict.wrong[..verdict.wrong.len().min(5)];
        assert!(some.is_empty(), "{name}: {} pixels are wrong, as {some:?}", verdict.wrong.len());
        // What is hidden as a whole is not even drawn.
        assert_eq!(drawn, usize::from(left > 0.0), "{name}");
        // As many pixels as it should have, but for its edges.
        let pixel = fov.to_radians() / f64::from(SIZE.1) * (view.camera.pos - there.point([0.0, 0.0, top])).length();
        let [across, down] = [wide, left].map(|metres| metres / pixel);
        let (least, most) = ((across - 1.5) * (down - 1.5).max(0.0), (across + 2.5) * (down + 2.5));
        let count = (verdict.full + verdict.mixed) as f64;
        assert!(
            (least..=if left > 0.0 { most } else { 0.0 }).contains(&count),
            "{name}: {count} pixels instead of {across:.1} x {down:.1}"
        );
    }
}

/// Where the horizon cuts a roof, that is drawn too wide: as wide as its eaves. It is never wider than that, nor higher
/// than it is.
#[test]
fn e2e_a_roof_behind_the_horizon_is_no_wider_than_its_eaves() {
    let _gpu = gpu_lock();
    const SIZE: (u32, u32) = (240, 160);
    let there = There::at(Place::from_degrees(50.0, 14.0).unwrap());
    // A pyramid of 6 m on walls of 3 m, and a house without a roof that is as high.
    let made = |tags: &[(&str, &str)]| {
        let ring = [[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]].map(|at| there.metres.place(at));
        let mut map = Map::default();
        map.ring(&ring, &[&[("building", "yes"), ("height", "9")], tags].concat());
        let mut built = build(&map);
        built.houses.reach = f64::INFINITY;
        built
    };
    let (pyramid, prism) = (made(&[("roof:shape", "pyramidal"), ("roof:height", "6")]), made(&[]));
    // So many metres of it are above the horizon.
    for (away, left) in [(11_230.0, 6.0), (12_620.0, 4.5), (13_790.0, 3.0), (14_830.0, 1.5)] {
        let view = there.look([0.0, -away, 2.0], [0.0, 0.0, 9.0 - 0.5 * left], 0.15, SIZE, there.way(30.0, 210.0), 1.0);
        let judge = |name, built| judged(name, built, &view, None, all().without(Features::ATMOSPHERE), OutputMode::SdrSrgb);
        let [own, full] = [judge("a pyramid", &pyramid), judge("a prism", &prism)];
        assert!(full.verdict.wrong.is_empty(), "the walls of a prism are cut where they should be");
        assert!(own.changed.iter().zip(&full.changed).all(|(own, full)| *full || !*own), "it is somewhere where not even a prism is");
        // A triangle that is as high as it should be, and as wide as the house, not as the roof is there.
        let pixel = 0.15f64.to_radians() / f64::from(SIZE.1) * away;
        let [true_one, drawn] = [20.0 * left / 6.0, 20.0].map(|wide| 0.5 * wide * left / (pixel * pixel));
        let edges = 2.0 * (20.0 + 2.0 * left) / pixel;
        let [seen, there] = [own.verdict.full + own.verdict.mixed, own.changed.iter().filter(|is_so| **is_so).count()].map(|n| n as f64);
        println!("{left} m: {seen} pixels should show it ({true_one:.0} reckoned), {there} do ({drawn:.0} reckoned)");
        assert!((seen - true_one).abs() < edges && (there - drawn).abs() < edges, "{left} m");
        assert!((own.verdict.wrong.len() as f64) < drawn - true_one + edges, "{left} m");
    }
}

/// Everything up to 5 km is there, and nothing farther.
#[test]
fn e2e_buildings_are_seen_from_five_kilometres() {
    let _gpu = gpu_lock();
    const SIZE: (u32, u32) = (64, 64);
    let there = There::at(Place::from_degrees(50.0, 14.0).unwrap());
    for (away, is_seen) in [(1_000.0, true), (4_980.0, true), (5_030.0, false), (9_000.0, false)] {
        let mut map = Map::default();
        block(&mut map, &there.metres, [0.0, away], 10.0, "20");
        let built = build(&map);
        let view = there.look([0.0, 0.0, 10.0], [0.0, away, 10.0], (30.0 / away).atan().to_degrees(), SIZE, there.way(30.0, 180.0), 1.0);
        let (with_it, without) = (Scene { houses: Some(&built.houses), ..Scene::default() }, Scene::default());
        let frames = [with_it, without].map(|scene| frame(&view, &scene, all(), OutputMode::SdrSrgb));
        assert_eq!(frames[0].drawn_houses().len(), usize::from(is_seen), "{away} m away, and it goes to {REACH} m");
        let mut engine = with(&built, SIZE, OutputMode::SdrSrgb);
        let [with_it, without] = frames.each_ref().map(|frame| pixels(&mut engine, frame));
        // (It is a third as wide as the picture, and two thirds as high.)
        let changed = with_it.iter().zip(&without).filter(|(a, b)| a != b).count();
        assert_eq!(changed, if is_seen { changed.clamp(700, 1100) } else { 0 }, "{away} m away it changes {changed} pixels");
    }
}

/// Large houses, 480 m apart. (A tile is about 600 m wide.)
fn plain(there: &There) -> (Built, Vec<[f64; 2]>) {
    let places: Vec<[f64; 2]> = (0..19 * 19).map(|i| [i % 19 - 9, i / 19 - 9].map(|i| f64::from(i) * 480.0)).collect();
    let mut map = Map::default();
    places.iter().for_each(|place| block(&mut map, &there.metres, *place, 300.0, "20"));
    (build(&map), places)
}

/// Of more tiles than a frame has room for the nearest are drawn.
#[test]
fn e2e_the_nearest_buildings_come_first() {
    let _gpu = gpu_lock();
    const SIZE: (u32, u32) = (400, 400);
    let there = There::at(Place::from_degrees(50.0, 14.0).unwrap());
    let (built, places) = plain(&there);
    let view = there.look([700.0, 300.0, 3_000.0], [700.0, 300.0, 0.0], 150.0, SIZE, there.way(60.0, 180.0), 1.0);
    let (with_them, without) = (Scene { houses: Some(&built.houses), ..Scene::default() }, Scene::default());
    let frames = [with_them, without].map(|scene| frame(&view, &scene, all(), OutputMode::SdrSrgb));
    assert_eq!(frames[0].drawn_houses().len(), MAX_HOUSES);
    let mut engine = with(&built, SIZE, OutputMode::SdrSrgb);
    let [with_them, without] = frames.each_ref().map(|frame| pixels(&mut engine, frame));
    // How far the farthest is that is there, and the nearest that is not.
    let (mut there_to, mut gone_from, mut count) = (0f64, f64::INFINITY, [0; 2]);
    for [x, y] in places {
        let roof = there.point([x, y, 20.0]);
        let (right, down) = project(&view, roof).unwrap();
        if !(1.0..399.0).contains(&right) || !(1.0..399.0).contains(&down) {
            continue;
        }
        let (i, far) = (down as usize * 400 + right as usize, (roof - view.camera.pos).length());
        if with_them[i] != without[i] {
            there_to = there_to.max(far)
        } else {
            gone_from = gone_from.min(far)
        }
        count[usize::from(with_them[i] == without[i])] += 1;
    }
    println!("{count:?} there and gone, up to {there_to:.0} m and from {gone_from:.0} m on");
    // (It is the tile that counts, from its nearest place on, and not the middle of a house.)
    assert!(count[0] >= MAX_HOUSES && count[1] > 20 && gone_from > there_to - 700.0, "{count:?}, {there_to}, {gone_from}");
}

/// Whatever somebody sees of a building, its tile is drawn.
#[test]
fn e2e_no_building_in_the_picture_is_forgotten() {
    let (mut rng, there) = (Rng(23), There::at(Place::from_degrees(50.0, 14.0).unwrap()));
    let (built, _) = plain(&there);
    let (mut seen, mut left_out) = (0, 0);
    for _ in 0..400 {
        let from = [rng.range(-3000.0, 3000.0), rng.range(-3000.0, 3000.0), 25.0 + 1500.0 * rng.unit().powi(3)];
        let to = [rng.range(-3000.0, 3000.0), rng.range(-3000.0, 3000.0), 0.0];
        let size = [(100, 100), (240, 100), (50, 110)][(rng.unit() * 3.0) as usize];
        let mut view = there.look(from, to, rng.range(5.0, 110.0), size, there.way(30.0, 180.0), 1.0);
        view.camera =
            Camera { orient: view.camera.orient.mul(DQuat::from_axis_angle(DVec3::Z, rng.range(0.0, 6.3))).normalize(), ..view.camera };
        let frame = frame(&view, &Scene { houses: Some(&built.houses), ..Scene::default() }, all(), OutputMode::SdrSrgb);
        let drawn: Vec<u32> = frame.drawn_houses().iter().map(|house| house.piece).collect();
        left_out += built.houses.pieces() - drawn.len();
        if drawn.len() == MAX_HOUSES {
            continue; // some may be missing
        }
        for i in 0..400 {
            // On its sides, too.
            let [x, y] = [i % 20, i / 20].map(|i| f64::from(i) / 19.0);
            let way = pixel_dir(&view, x * f64::from(size.0), y * f64::from(size.1));
            if let Some(house) = built.town.seen(view.camera.pos, way).filter(|house| house.far < REACH) {
                seen += 1;
                assert!(drawn.contains(&built.tiles[house.solid]), "one is {} m away and not drawn", house.far);
            }
        }
    }
    println!("{seen} rays met one of them");
    // Most of them are not in the picture, and then they are not drawn.
    assert!(seen > 30_000 && left_out > 400 * built.houses.pieces() / 2, "{seen} {left_out}");
}
