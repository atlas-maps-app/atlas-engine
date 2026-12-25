//! The ground as a surface with real heights, from the file that ships to the pixel. What a pixel should show an eye in
//! `f64` finds by walking along its ray: that knows no pieces, no triangles on a screen, no depth and no GPU, only how
//! high the ground is under a place.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::vulkan_trace::answers::{Report, change_reports};
use atlas_engine::{Engine, GpuError, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_gate::Heights;
use atlas_geo::cube::Tile;
use atlas_geo::{Geodetic, Place, ecef_to_geodetic, enu_basis, geodetic_to_ecef, ray_ellipsoid};
use atlas_globe::LAND_ALBEDO;
use atlas_ground::{Ground, Maker, STEP, Surface};
use atlas_measure::{AllocScope, heap_tracking_active};
use atlas_vk::VK_FORMAT_D32_SFLOAT_S8_UINT;
use e2e::ground::{Globe, Look, Seen, rough_degree, whole_globe};
use e2e::land::{World, from};
use e2e::life::told;
use e2e::reference::pixel_ray;
use e2e::street::{build, village};
use e2e::{Shot, engine, gpu_lock, light_of};
use std::f64::consts::PI;
use std::sync::OnceLock;

/// The finest level of the file that ships.
const LEVEL: u8 = 3;

struct Shipped {
    ground: Ground,
    surface: Surface,
    globe: Globe,
}

fn shipped() -> &'static Shipped {
    static SHIPPED: OnceLock<Shipped> = OnceLock::new();
    SHIPPED.get_or_init(|| {
        let file = std::fs::read(e2e::source::root().join("assets/ground.heights")).expect("a file that ships");
        let heights = Heights::new(&file, file.len() as u64, 1 << 20).expect("a file with nothing wrong in it");
        let (mut way, mut maker, mut globe) = (heights.way(&file), Maker::new(LEVEL), Globe::default());
        for n in 0..6 << (2 * LEVEL) {
            let tile = Tile { level: LEVEL, face: (n >> (2 * LEVEL)) as u8, x: n & 7, y: n >> LEVEL & 7 };
            let grid = way.to(tile).expect("a tile with nothing wrong in it");
            maker.add(tile, grid);
            globe.add(tile, grid);
        }
        let (ground, surface) = maker.finish().expect("some ground");
        Shipped { ground, surface, globe }
    })
}

fn ground_under(at: Geodetic) -> f64 {
    shipped().globe.ground_under(at)
}

/// Whoever stands over a place and looks along a heading (clockwise from north), so far up from the horizon. All in degrees.
fn standing(lat: f64, lon: f64, over: f64, heading: f64, pitch: f64, fov: f64, (width, height): (u32, u32)) -> View {
    let mut at = Geodetic::from_degrees(lat, lon, 0.0);
    at.height = ground_under(at) + over;
    let eye = geodetic_to_ecef(at);
    let (east, north, up) = enu_basis(at.lat, at.lon);
    let ((sin, cos), (rise, level)) = (heading.to_radians().sin_cos(), pitch.to_radians().sin_cos());
    let ahead = (north * cos + east * sin) * level + up * rise;
    // The sun is low, and ahead: so how light a place is says how far away it is.
    let sun_dir = ((north * cos + east * sin) * 0.98 + up * 0.2).normalize();
    let camera = Camera::look_at(eye, eye + ahead, if pitch < -80.0 { north } else { up }, fov.to_radians());
    View { camera, width, height, density: 1.0, sun_dir, sun_illuminance: 20.0, exposure: 1.0 }
}

fn frame_of(view: &View, features: Features, output: OutputMode) -> Frame {
    let mut frame = Frame::new();
    fill(&mut frame, view, features, output);
    frame
}

/// The same by somebody who has no such ground.
fn frame_without(view: &View, features: Features, output: OutputMode) -> Frame {
    let mut frame = Frame::new();
    build_frame_with(&mut frame, view, &Scene::default(), &Settings { features, tier: 1, output }).expect("a frame");
    frame
}

fn fill(frame: &mut Frame, view: &View, features: Features, output: OutputMode) {
    let scene = Scene { ground: Some(&shipped().ground), ..Scene::default() };
    build_frame_with(frame, view, &scene, &Settings { features, tier: 1, output }).expect("a frame");
}

fn shoot(engine: &mut Engine, view: &View, features: Features) -> Shot {
    picture_of(engine, view, &frame_of(view, features, OutputMode::LinearHdr))
}

fn picture_of(engine: &mut Engine, view: &View, frame: &Frame) -> Shot {
    let stats = engine.render(frame).expect("a picture");
    let rgba = engine.pixels().chunks_exact(8).map(|p| [0, 2, 4, 6].map(|i| light_of([p[i], p[i + 1]]))).collect();
    Shot { width: view.width, height: view.height, rgba, stats }
}

const SIZE: (u32, u32) = (160, 100);

/// The Himalaya, the Alps and the Andes, from close to the ground and from far above it, and a coast from straight above.
fn places() -> [(&'static str, View); 6] {
    [
        ("the Himalaya from the plain", standing(26.6, 86.6, 3000.0, 5.0, 0.0, 40.0, SIZE)),
        ("the Himalaya from 40 km", standing(24.6, 86.4, 40_000.0, 8.0, -5.0, 46.0, SIZE)),
        ("Tibet from two metres", standing(29.0, 88.0, 2.0, 200.0, 0.0, 60.0, SIZE)),
        ("the Alps from the south", standing(44.8, 8.8, 6000.0, 330.0, -1.0, 50.0, SIZE)),
        ("the Andes from the sea", standing(-33.0, -74.5, 9000.0, 90.0, -1.0, 40.0, SIZE)),
        ("Sicily from above", standing(37.5, 14.0, 300_000.0, 0.0, -90.0, 60.0, SIZE)),
    ]
}

/// A GPU puts the corners of triangles on a grid: SwiftShader on one of 1/16 of a pixel, most others on one of 1/256. So a plain far
/// away is up to half a step of that beside its place. Seen flat along the ground, that is higher or lower: so many metres for a view.
const HALF_A_STEP: f64 = 1.1 / 32.0;

/// What a picture shows is held against the eye in 64 bits, pixel by pixel. Each has to show sky, sea or land as that does. Only where
/// one of these ends and another begins may it be the other one, and where land is so little higher than the ellipsoid that the GPU
/// cannot tell, or water so little lower. And it has to be as light. As a slope's light is that of its triangle, pixels between two
/// of them are left out, but where the ground is lit as if it were flat light says how far away a place is, and there it is as light
/// as those around it or something between them. Says how many pixels were judged by their light on a slope, and on land in all.
fn judge(name: &str, view: &View, shot: &Shot, globe: &Globe, step: f64) -> [u32; 2] {
    let looks: Vec<Look> = (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x, y))).map(|(x, y)| globe.look(view, x, y, step)).collect();
    let at = |x: u32, y: u32| looks[(y * SIZE.0 + x) as usize];
    let (mut others, mut judged, mut low, mut land, mut worst) = (0, 0, 0, 0, 0f64);
    let (mut slopes, mut worst_slope) = (0, 0f64);
    for (x, y) in (1..SIZE.1 - 1).flat_map(|y| (1..SIZE.0 - 1).map(move |x| (x, y))) {
        let own = at(x, y);
        let seen = own.seen;
        let around = (y - 1..=y + 1).flat_map(|y| (x - 1..=x + 1).map(move |x| (x, y)));
        land += u32::from(seen == Seen::Land);
        if around.clone().any(|(x, y)| at(x, y).seen != seen) {
            continue;
        }
        judged += 1;
        let shown = shot.at(x, y).map(f64::from);
        let is_same = match seen {
            Seen::Sky => shown[1] == 0.0,
            // (The sea is bluer than green, and the land greener than blue.)
            Seen::Sea => shown[2] > shown[1],
            Seen::Land => shown[1] > shown[2],
        };
        let pixel = view.camera.fov_y / f64::from(SIZE.1);
        // (Water beside a coast is as little lower.)
        if !is_same && seen != Seen::Sky && shown[1] > 0.0 {
            let (eye, way) = (view.camera.pos, pixel_ray(view, x, y).normalize());
            let far = ray_ellipsoid(eye, way).map_or(f64::MAX, |(near, _)| near);
            if globe.surface_under(ecef_to_geodetic(eye + way * far)).abs() < far * pixel * HALF_A_STEP {
                low += 1;
                continue;
            }
        }
        if !is_same {
            others += 1;
            println!("{name}: at {x}, {y} is {own:?}, and shown is {shown:?}");
            continue;
        }
        let light = own.light[1];
        let off = |least: f64, most: f64| (least - shown[1]).max(shown[1] - most).max(0.0) / light.max(1e-2);
        if around.clone().all(|(x, y)| at(x, y).triangle == own.triangle) && seen != Seen::Sky {
            slopes += u32::from(seen == Seen::Land);
            // (In parts of what ground gets that the sun is right above. A triangle that is a few pixels wide leans a little more or
            // less when its corners are put on a GPU's grid.)
            worst_slope = worst_slope.max((shown[1] - light).abs() / (LAND_ALBEDO[1] * f64::from(view.sun_illuminance) / PI));
        } else if seen == Seen::Land && own.far * pixel > 800.0 {
            let lights = around.map(|(x, y)| at(x, y).light[1]);
            let (least, most) = lights.fold((f64::MAX, 0f64), |(least, most), light| (least.min(light), most.max(light)));
            worst = worst.max(off(least, most));
        }
    }
    println!(
        "{name}: {judged} pixels judged, {land} of land, {low} too low to tell, {others} show something else; light is {worst_slope:.5} off \
         at most in {slopes} pixels of a slope, and {worst:.5} from far away"
    );
    // (From 40 km the plain of the Ganges is 500 km away. There nobody can tell 190 m from none, and much of it is lower than that: 21
    // pixels. It was 9, and fewer than 20 had been asked for, as long as low land was wrongly water in the file. The others have none.)
    let most = if name == "the Himalaya from 40 km" { 25 } else { 5 };
    assert!(others == 0 && low <= most, "{name}: {others} and {low}");
    assert!(worst < 0.003 && worst_slope < 0.005, "{name}: the light is {worst} off, and {worst_slope} on slopes");
    assert!(judged > 10_000, "{name}: only {judged} pixels say anything");
    [slopes, land]
}

#[test]
fn e2e_the_ground_is_where_64_bits_see_it() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    eng.set_ground(Some(&shipped().surface)).unwrap();
    let mut sum = [0; 2];
    for (i, (name, view)) in places().into_iter().enumerate() {
        let shot = shoot(&mut eng, &view, Features::GROUND);
        if i == 0 {
            shot.save("the ground from the plain");
        }
        // (Cells are 9 km wide at least.)
        let more = judge(name, &view, &shot, &shipped().globe, 700.0);
        sum = [sum[0] + more[0], sum[1] + more[1]];
    }
    assert!(sum[0] > 10_000 && sum[1] > 30_000, "{sum:?} pixels of slopes, and of land");
}

/// The same with finer ground for a part of the Earth, which is so rough that nothing coarser will do. All around it is the ground that
/// ships, up to 1,500 m higher or lower, and between the two is a wall and no gap.
#[test]
fn e2e_finer_ground_and_its_walls_are_where_64_bits_see_them() {
    let _gpu = gpu_lock();
    // A degree of Tibet.
    let (ship, file) = (whole_globe(), rough_degree([87.0, 30.0]));
    let [whole, finer] =
        [&ship, &file].map(|file| Heights::new(file, file.len() as u64, 1 << 20).expect("a file with nothing wrong in it"));
    let (mut maker, mut globe) = (Maker::new(LEVEL), Globe::default());
    for (heights, bytes, levels) in [(&whole, &ship, LEVEL..LEVEL + 1), (&finer, &file, 4..6)] {
        let mut way = heights.way(bytes);
        for tile in levels.flat_map(|level| heights.tiles(level)) {
            let grid = way.to(tile).expect("a tile");
            maker.add(tile, grid);
            globe.add(tile, grid);
        }
    }
    let (ground, surface) = maker.finish().expect("some ground");
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    eng.set_ground(Some(&surface)).unwrap();
    let mut sum = [0; 2];
    for (name, [lat, lon, height], heading, pitch) in [
        ("from the south, before the wall", [28.85, 87.5, 7000.0], 0.0, -4.0),
        ("from the middle", [29.5, 87.5, 7500.0], 60.0, -10.0),
        ("over the edge", [29.6, 87.1, 9000.0], 250.0, -12.0),
        ("from above", [29.3, 87.7, 40_000.0], 0.0, -85.0),
    ] {
        let view = from(lat, lon, height, [heading, pitch, 50.0], SIZE);
        let view = View { sun_illuminance: 20.0, sun_dir: standing(lat, lon, 0.0, heading + 70.0, 0.0, 50.0, SIZE).sun_dir, ..view };
        let mut frame = Frame::new();
        let settings = Settings { features: Features::GROUND, tier: 1, output: OutputMode::LinearHdr };
        build_frame_with(&mut frame, &view, &Scene { ground: Some(&ground), ..Scene::default() }, &settings).expect("a frame");
        let shot = picture_of(&mut eng, &view, &frame);
        if sum[0] == 0 {
            shot.save("finer ground from its south");
        }
        let more = judge(name, &view, &shot, &globe, 100.0);
        sum = [sum[0] + more[0], sum[1] + more[1]];
    }
    assert!(sum[0] > 5_000 && sum[1] > 30_000, "{sum:?} pixels of slopes, and of land");
}

/// An engine that has no ground refuses a frame with some, and one that has it draws a frame without as if there were none: to the
/// last bit of the picture, and in every word that the driver is told. Such a frame is one for which nobody asked for the ground, and
/// one from so high up that none of it is drawn. Land and such a ground do not go together yet, whichever comes first.
#[test]
fn e2e_a_ground_that_is_off_is_absent() {
    let _gpu = gpu_lock();
    let sdr = OutputMode::SdrSrgb;
    let mut eng = engine(SIZE.0, SIZE.1, sdr);
    let (_, view) = places()[1];
    let without = frame_of(&view, Features::ALL, sdr);
    let with = frame_of(&view, Features::ALL.with(Features::GROUND), sdr);
    assert!(without.pieces().is_empty() && !with.pieces().is_empty());
    // (A table of the air stays once there was one.)
    eng.render(&frame_without(&view, Features::ALL.with(Features::AIR_TABLE), sdr)).unwrap();
    eng.render(&without).unwrap();
    let (plain, bare) = (eng.pixels().to_vec(), eng.gpu_stats());
    assert!(matches!(eng.render(&with), Err(GpuError::FrameMismatch | GpuError::InvalidArgument(_))));

    eng.set_ground(Some(&shipped().surface)).unwrap();
    eng.render(&without).unwrap();
    assert!(eng.pixels() == plain, "a picture without the ground looks like another one in an engine that has it");
    eng.render(&with).unwrap();
    assert!(eng.pixels() != plain, "nobody sees the mountains");

    // (With a table of the air and without one. From 2,000 km up on there are no pieces, though somebody asks for them.)
    let mut innocent = engine(SIZE.0, SIZE.1, sdr);
    let high = standing(28.0, 87.0, 2_100_000.0, 0.0, -80.0, 50.0, SIZE);
    let table = Features::ALL.with(Features::AIR_TABLE);
    for (what, view, features, asked) in [
        ("not asked for", view, Features::ALL, Features::ALL),
        ("not asked for, with a table", view, table, table),
        ("too far below", high, Features::ALL, Features::ALL.with(Features::GROUND)),
        ("too far below, with a table", high, table, table.with(Features::GROUND)),
    ] {
        let flat = frame_without(&view, features, sdr);
        let frame = frame_of(&view, asked, sdr);
        assert!(frame.pieces().is_empty(), "{what}");
        // (The first time programs are made. And after a frame with mountains nothing of them stays.)
        innocent.render(&flat).unwrap();
        for before in [&frame, &with] {
            eng.render(&frame).unwrap();
            eng.render(before).unwrap();
            assert_eq!(told(&mut innocent, &flat), told(&mut eng, &frame), "{what}");
            assert!(innocent.pixels() == eng.pixels(), "{what}: another picture");
        }
    }
    drop(innocent);
    let world = World::with_lines();
    assert!(eng.set_land(Some(&world.corners)).is_err(), "land on the surface of the ground");

    eng.set_ground(None).unwrap();
    eng.render(&without).unwrap();
    assert!(eng.pixels() == plain);
    let now = eng.gpu_stats();
    assert_eq!((now.live_bytes, now.live_allocations), (bare.live_bytes, bare.live_allocations), "something of it is still there");
    eng.set_land(Some(&world.corners)).unwrap();
    assert!(eng.set_ground(Some(&shipped().surface)).is_err(), "the surface of the ground under land");
}

/// Buildings and the ground both hide what is behind them, each with a depth of its own kind, and are not drawn together yet: where
/// somebody asks for the ground there are no buildings, whether any mountain is in sight or not. So nothing comes and goes. An
/// engine may have both, and only one of the two has an image of depth at a time that a frame needs.
#[test]
fn e2e_there_are_no_buildings_where_the_ground_has_a_surface() {
    let _gpu = gpu_lock();
    let sdr = OutputMode::SdrSrgb;
    let place = Place::from_degrees(60.4, 5.3).unwrap();
    let built = build(&village(place, 3));
    let mut eng = engine(SIZE.0, SIZE.1, sdr);
    eng.set_ground(Some(&shipped().surface)).unwrap();
    eng.set_houses(Some(&built.meshes)).unwrap();
    eng.set_depth(true).unwrap();
    let mut only_ground = engine(SIZE.0, SIZE.1, sdr);
    only_ground.set_ground(Some(&shipped().surface)).unwrap();
    let mut only_houses = engine(SIZE.0, SIZE.1, sdr);
    only_houses.set_houses(Some(&built.meshes)).unwrap();
    only_houses.set_depth(true).unwrap();
    let scene = Scene { ground: Some(&shipped().ground), houses: Some(&built.houses), ..Scene::default() };
    let frame = |view: &View, features: Features| {
        let mut frame = Frame::new();
        build_frame_with(&mut frame, view, &scene, &Settings { features, tier: 1, output: sdr }).expect("a frame");
        frame
    };
    let (both, houses) = (Features::ALL.with(Features::GROUND).with(Features::BUILDINGS), Features::ALL.with(Features::BUILDINGS));
    // The village, from its south: with mountains behind it, and looking down at it from straight above.
    let (mut with_pieces, mut turns) = (0, 0);
    for (heading, pitch) in [(0.0, -8.0), (0.0, -30.0), (90.0, -60.0), (0.0, -89.0), (180.0, -12.0), (0.0, 60.0)] {
        let view = from(60.3978, 5.3, 160.0, [heading, pitch, 60.0], SIZE);
        let (of_both, of_houses) = (frame(&view, both), frame(&view, houses));
        assert!(of_both.drawn_houses().is_empty() && !of_both.deep, "buildings on the ground, looking {heading}, {pitch}");
        with_pieces += u32::from(!of_both.pieces().is_empty());
        turns += u32::from(!of_houses.drawn_houses().is_empty());
        // In turns, as when somebody switches one of them on and off.
        for _ in 0..2 {
            eng.render(&of_both).unwrap();
            only_ground.render(&of_both).unwrap();
            assert!(eng.pixels() == only_ground.pixels(), "another ground beside buildings, looking {heading}, {pitch}");
            eng.render(&of_houses).unwrap();
            only_houses.render(&of_houses).unwrap();
            assert!(eng.pixels() == only_houses.pixels(), "other buildings beside the ground, looking {heading}, {pitch}");
        }
    }
    assert!(with_pieces > 3 && turns > 2, "{with_pieces} pictures with the ground, {turns} with buildings");
    // Whoever builds a frame with both by hand is refused.
    let view = from(60.3978, 5.3, 160.0, [0.0, -8.0, 60.0], SIZE);
    let mut wrong = frame(&view, both);
    wrong.deep = true;
    assert!(matches!(eng.render(&wrong), Err(GpuError::InvalidArgument(_))));
    eng.render(&frame(&view, both)).unwrap();
}

/// A frame like the one before allocates nothing, makes nothing for the GPU, and says what it costs.
#[test]
fn e2e_the_ground_costs_what_it_says() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let sdr = OutputMode::SdrSrgb;
    let mut eng = engine(SIZE.0, SIZE.1, sdr);
    let bare = eng.gpu_stats();
    eng.set_ground(Some(&shipped().surface)).unwrap();
    let with = eng.gpu_stats();
    // The heights of all pieces, the list of corners, and an image of depth. (Drivers may round it up.)
    let bytes = 4 * shipped().surface.words().len() as u64 + 2 * atlas_ground::NUMBERS as u64 + 4 * u64::from(SIZE.0 * SIZE.1);
    let more = with.live_bytes - bare.live_bytes;
    assert!((bytes..bytes + 256 * 1024).contains(&more), "{more} bytes instead of {bytes}");
    let (_, view) = places()[1];
    let features = Features::ALL.with(Features::GROUND);
    let mut frame = Frame::new();
    for _ in 0..3 {
        fill(&mut frame, &view, features, sdr);
        eng.render(&frame).unwrap();
    }
    let before = eng.gpu_stats();
    let scope = AllocScope::begin();
    fill(&mut frame, &view, features, sdr);
    let stats = eng.render(&frame).unwrap();
    assert_eq!((stats.heap_allocs, scope.allocs()), (0, 0));
    assert_eq!(eng.gpu_stats(), before, "a steady frame made something for the GPU");
    let pieces = frame.pieces().len() as u32;
    assert_eq!((stats.passes, stats.draw_calls), (1, pieces + 1));
    assert_eq!(stats.vertices, pieces * atlas_ground::NUMBERS as u32 + 3);
    assert_eq!(stats.push_constant_bytes, frame.push_bytes());
}

/// Whoever wants to know what it costs to count behind the ground gets the same picture, out of twice as many triangles and a depth buffer
/// that has more in it. Whoever does not is told nothing of it, and a device that has no such buffer goes on as before.
#[test]
fn e2e_counting_behind_the_ground_changes_no_picture() {
    let _gpu = gpu_lock();
    let sdr = OutputMode::SdrSrgb;
    let mut eng = engine(SIZE.0, SIZE.1, sdr);
    eng.count_behind_ground(true).expect("there is nothing to do without a ground");
    eng.set_ground(Some(&shipped().surface)).unwrap();
    let frame = frame_of(&places()[0].1, Features::ALL.with(Features::GROUND), sdr);
    let pieces = frame.pieces().len() as u32;
    eng.render(&frame).unwrap();
    let (plain, before, as_told) = (eng.pixels().to_vec(), eng.gpu_stats(), told(&mut eng, &frame));

    let none = change_reports(|report| {
        if let Report::Format(VK_FORMAT_D32_SFLOAT_S8_UINT, about) = report {
            about.optimalTilingFeatures = 0;
        }
    });
    assert!(matches!(eng.count_behind_ground(true), Err(GpuError::UnsupportedFormat(VK_FORMAT_D32_SFLOAT_S8_UINT))));
    drop(none);
    assert_eq!((told(&mut eng, &frame), eng.gpu_stats()), (as_told.clone(), before), "refused, and something is new");

    for _ in 0..2 {
        eng.count_behind_ground(true).unwrap();
        for _ in 0..3 {
            eng.render(&frame).unwrap();
        }
        let steady = eng.gpu_stats();
        let stats = eng.render(&frame).unwrap();
        assert_eq!((stats.heap_allocs, eng.gpu_stats()), (0, steady));
        assert_eq!((stats.passes, stats.draw_calls), (1, 2 * pieces + 1), "each piece once more, in the same pass");
        assert!(eng.pixels() == plain, "another picture");
        // (A count for each pixel. How a driver packs the two is its own business.)
        assert!(steady.live_bytes >= before.live_bytes + u64::from(SIZE.0 * SIZE.1), "{steady:?} after {before:?}");

        eng.count_behind_ground(false).unwrap();
        eng.render(&frame).unwrap();
        assert_eq!(told(&mut eng, &frame), as_told, "something of it is still there");
        let now = eng.gpu_stats();
        assert_eq!((now.live_bytes, now.live_objects), (before.live_bytes, before.live_objects));
    }
}

/// The height that the ground is kept in is that of the file, to half a step of it.
#[test]
fn a_step_of_height_is_a_quarter_of_a_metre() {
    assert_eq!(STEP, 0.25);
    let everest = Geodetic::from_degrees(27.988, 86.925, 0.0);
    // (A cell is 12.5 km wide, and has the height of all that is in it. So a peak is lower than it is.)
    assert!((5000.0..8849.0).contains(&ground_under(everest)));
    assert_eq!(ground_under(Geodetic::from_degrees(0.0, -30.0, 0.0)), 0.0, "the Atlantic");
}
