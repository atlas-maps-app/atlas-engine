//! The ground as a surface with real heights, from the file that ships to the pixel. What a pixel should show an eye in
//! `f64` finds by walking along its ray: that knows no pieces, no triangles on a screen, no depth and no GPU, only how
//! high the ground is under a place.
#![forbid(unsafe_code)]

use atlas_camera::touch::{Finger, Hand};
use atlas_camera::{Camera, LOWEST};
use atlas_engine::vulkan_trace::answers::{Report, change_reports};
use atlas_engine::{Engine, GpuError, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_gate::Heights;
use atlas_geo::cube::{Tile, to_unit};
use atlas_geo::heights::Grid;
use atlas_geo::{Geodetic, Place, WGS84_A, WGS84_B, ecef_to_geodetic, enu_basis, geodetic_to_ecef, ray_ellipsoid};
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_globe::{ICE_ALBEDO, LAND_ALBEDO, ROCK_ALBEDO};
use atlas_ground::{Ground, Maker, STEP, Surface};
use atlas_math::DVec3;
use atlas_measure::{AllocScope, heap_tracking_active};
use atlas_vk::VK_FORMAT_D32_SFLOAT_S8_UINT;
use e2e::ground::{Globe, Look, Seen, bare_ground, degree_of_mountains, degree_with_a_wall, is_sea, rough_degree, tile_of, whole_globe};
use e2e::land::{World, from, lit, turned};
use e2e::life::told;
use e2e::northern_lights::{AIRLESS, NIGHT, blocks, in_steps, off, worked_out};
use e2e::reference::{pixel_ray, srgb_oetf};
use e2e::street::{build, village};
use e2e::{SUN, Shot, engine, gpu_lock, light_of};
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
/// cannot tell, or water so little lower. And it has to be as light: within one triangle as light as the eye says, and where triangles, pieces
/// or a ridge and what is behind it meet as light as something around it. Says how many pixels were judged by their light within a
/// triangle, how many on land in all, and in how many of these all around is made of the same: there every bound is one for the light alone, as it was before there was rock and
/// snow. `border`: only so many rows and columns at each side of the picture are asked for.
fn judge(name: &str, view: &View, shot: &Shot, globe: &Globe, step: f64, border: u32) -> [u32; 3] {
    let (width, height) = (view.width, view.height);
    let is_in = |x: u32, y: u32, wide: u32| x.min(width - 1 - x).min(y.min(height - 1 - y)) < wide;
    let all = || (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    // (One row more is looked at, for what is around the last one that is asked for.)
    let looks: Vec<Option<Look>> = all().map(|(x, y)| is_in(x, y, border + 1).then(|| globe.look(view, x, y, step))).collect();
    let at = |x: u32, y: u32| looks[(y * width + x) as usize].expect("a pixel at the border");
    let (mut others, mut judged, mut low, mut land, mut worst) = (0, 0, 0, 0, 0f64);
    let (mut slopes, mut worst_slope) = (0, 0f64);
    let (mut between, mut worst_between, mut dots) = (0, 0f64, 0);
    let mut one_colour = 0;
    for (x, y) in all().filter(|(x, y)| is_in(*x, *y, border)) {
        let own = at(x, y);
        let seen = own.seen;
        let columns = x.saturating_sub(1)..(x + 2).min(width);
        let around = (y.saturating_sub(1)..(y + 2).min(height)).flat_map(|y| columns.clone().map(move |x| (x, y)));
        land += u32::from(seen == Seen::Land);
        if around.clone().any(|(x, y)| at(x, y).seen != seen) {
            continue;
        }
        judged += 1;
        let shown = shot.at(x, y).map(f64::from);
        let is_same = match seen {
            Seen::Sky => shown[1] == 0.0,
            Seen::Sea => is_sea(shot.at(x, y)),
            Seen::Land => shown[1] > 0.0 && !is_sea(shot.at(x, y)),
        };
        let pixel = view.camera.fov_y / f64::from(height);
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
        let (light, full) = (own.light[1], own.albedo[1] * f64::from(view.sun_illuminance) / PI);
        if seen == Seen::Land {
            let lights = around.clone().map(|(x, y)| at(x, y).light[1]);
            let (least, most) = lights.fold((f64::MAX, 0f64), |(least, most), light| (least.min(light), most.max(light)));
            // (In parts of what the lightest ground around it can give: snow and rock are beside each other.)
            let lightest = around.clone().map(|(x, y)| at(x, y).albedo[1]).fold(0.0, f64::max) / own.albedo[1];
            let off = (least - shown[1]).max(shown[1] - most) / (full * lightest);
            between += 1;
            one_colour += u32::from(around.clone().all(|(x, y)| at(x, y).albedo == own.albedo));
            worst_between = worst_between.max(off);
            dots += u32::from(off > 0.02);
        }
        let off = |least: f64, most: f64| (least - shown[1]).max(shown[1] - most).max(0.0) / light.max(1e-2);
        if around.clone().all(|(x, y)| at(x, y).triangle == own.triangle) && seen != Seen::Sky {
            slopes += u32::from(seen == Seen::Land);
            // (In parts of what ground gets that the sun is right above. A triangle that is a few pixels wide leans a little more or
            // less when its corners are put on a GPU's grid.)
            worst_slope = worst_slope.max((shown[1] - light).abs() / full);
        } else if seen == Seen::Land && own.far * pixel > 800.0 {
            // (What a GPU's grid for corners makes higher or lower is a little more or less snow, too.)
            let apart = own.far * pixel * HALF_A_STEP;
            let lights = around.flat_map(|(x, y)| [-apart, 0.0, apart].map(|by| at(x, y).if_higher(by)));
            let (least, most) = lights.fold((f64::MAX, 0f64), |(least, most), light| (least.min(light), most.max(light)));
            worst = worst.max(off(least, most));
        }
    }
    println!(
        "{name}: {judged} pixels judged, {land} of land, {low} too low to tell, {others} show something else; light is {worst_slope:.5} off \
         at most in {slopes} pixels of a slope, and {worst:.5} from far away; of {between} on land {dots} are lighter or darker than \
         all around, by {worst_between:.4} at most; {one_colour} have one colour around them"
    );
    // (From 40 km the plain of the Ganges is 500 km away. There nobody can tell 190 m from none, and much of it is lower than that: 21
    // pixels. It was 9, and fewer than 20 had been asked for, as long as low land was wrongly water in the file. The others have none.)
    let most = if name == "the Himalaya from 40 km" { 25 } else { 5 };
    assert!(others == 0 && low <= most, "{name}: {others} and {low}");
    assert!(worst < 0.003 && worst_slope < 0.005, "{name}: the light is {worst} off, and {worst_slope} on slopes");
    // (Something smaller than a pixel may be in one, and in none of those around it.)
    assert!(dots * 1000 <= between.max(1000) && worst_between < 0.1, "{name}: {dots} dots among {between} pixels, {worst_between}");
    assert!(judged > if border < height { 3000 } else { 10_000 }, "{name}: only {judged} pixels say anything");
    [slopes, land, one_colour]
}

#[test]
fn e2e_the_ground_is_where_64_bits_see_it() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    eng.set_ground(Some(&shipped().surface)).unwrap();
    let mut sum = [0; 3];
    for (i, (name, view)) in places().into_iter().enumerate() {
        let shot = shoot(&mut eng, &view, Features::GROUND);
        if i == 0 {
            shot.save("the ground from the plain");
        }
        // (Cells are 9 km wide at least.)
        let more = judge(name, &view, &shot, &shipped().globe, 700.0, u32::MAX - 1);
        sum = [0, 1, 2].map(|i| sum[i] + more[i]);
    }
    assert!(sum[0] > 10_000 && sum[1] > 30_000 && sum[2] > 10_000, "{sum:?} pixels of slopes, of land, and of land with one colour");
    // A GPU draws in blocks of 2 x 2 pixels, and with an odd size some of them end outside of the picture. The last row and the last
    // column are like all others. (They were too dark when slopes came from the pixels beside each other.)
    let odd = (601, 337);
    let view = standing(28.9, 86.6, 3000.0, 185.0, -25.0, 50.0, odd);
    let mut eng = engine(odd.0, odd.1, OutputMode::LinearHdr);
    eng.set_ground(Some(&shipped().surface)).unwrap();
    let shot = shoot(&mut eng, &view, Features::GROUND);
    let [slopes, land, _] = judge("the borders of a picture of an odd size", &view, &shot, &shipped().globe, 700.0, 2);
    assert!(slopes > 1500 && land > 1500, "{slopes} pixels of slopes, and {land} of land");
}

/// Northern lights over mountains come out of an image, as those over a sea do, with air and without. Nobody sees any on a mountain
/// from below them, or through one: there a picture is the one without lights, to the last bit. All else is what 256 samples in every
/// pixel say, from below the lights and from above them.
///
/// (Until 2026-12-25 every pixel worked them out where the ground has a surface, for that has no table of the air. Then a phone's GPU
/// was seen to do so wrongly: docs/DRIVERS.md.)
#[test]
fn e2e_northern_lights_over_mountains_come_out_of_an_image() {
    const WIDE: (u32, u32) = (320, 200);
    let _gpu = gpu_lock();
    let mut eng = engine(WIDE.0, WIDE.1, OutputMode::LinearHdr);
    eng.set_ground(Some(&shipped().surface)).unwrap();
    // Alaska's highest mountains, from the valley in their south, and from high over the Pacific. How far a pixel is off, and the mean
    // of 4 x 4, in steps of a display: 10% more than was measured.
    for (name, [lat, lon, over], [heading, pitch, lens], kp, allowed) in [
        ("from the valley", [62.0, -150.5, 500.0], [345.0, 4.0, 12.0], 4.0, [3.6, 3.4]),
        ("from above them", [45.3, -150.6, 300_000.0], [0.0, -16.8, 3.0], 8.0, [2.9, 2.8]),
    ] {
        let view = standing(lat, lon, over, heading, pitch, lens, WIDE);
        let sky = Sky { kp, seconds: 300.0 };
        let of = |view: &View, features: Features, ground: Option<&Ground>| {
            let mut frame = Frame::new();
            let settings = Settings { features, tier: 1, output: OutputMode::LinearHdr };
            build_frame_with(&mut frame, view, &Scene { sky, ground, ..Scene::default() }, &settings).expect("a frame");
            frame
        };
        let ground = Some(&shipped().ground);
        // Where the sun is overhead only the sky has no light at all.
        let up = view.camera.pos.normalize();
        let day = picture_of(&mut eng, &view, &of(&View { sun_dir: up, ..view }, Features::GROUND, ground));
        let is_ground = |x: u32, y: u32| day.luminance(x, y) > 0.0;
        let view = View { sun_dir: up * -1.0, sun_illuminance: SUN, exposure: NIGHT_EXPOSURE, ..view };
        let pixels = || (0..WIDE.1).flat_map(|y| (0..WIDE.0).map(move |x| (x, y)));
        for features in [AIRLESS, NIGHT].map(|lights| lights.with(Features::GROUND)) {
            let frame = of(&view, features, ground);
            let key = &frame.packets()[0].key;
            assert!(
                atlas_globe::reads_ground(key) && atlas_globe::reads_aurora(key) && !atlas_globe::reads_air_table(key),
                "{name}: {key:?}"
            );
            assert!(frame.aurora.is_some() && frame.air.is_none(), "{name}, {features:?}");
            let picture = picture_of(&mut eng, &view, &frame);
            let dark = picture_of(&mut eng, &view, &of(&view, features.without(Features::AURORA), ground));
            let flat = picture_of(&mut eng, &view, &of(&view, features.without(Features::GROUND), None));
            let many = picture_of(&mut eng, &view, &worked_out(frame, sky, 256));
            let steps = |shot: &Shot, x, y| in_steps(&[0, 1, 2].map(|c| f64::from(shot.at(x, y)[c])));
            if over < 80_000.0 {
                let mut hidden = 0;
                for (x, y) in pixels().filter(|(x, y)| is_ground(*x, *y)) {
                    assert_eq!(
                        picture.at(x, y).map(f32::to_bits),
                        dark.at(x, y).map(f32::to_bits),
                        "{name}, {features:?}: lights on the ground at {x}, {y}"
                    );
                    hidden += u32::from(steps(&flat, x, y)[1] > steps(&dark, x, y)[1] + 5.0);
                }
                // (Air takes most of what there is so close above the horizon.)
                let least = if features.contains(Features::ATMOSPHERE) { 100 } else { 500 };
                assert!(hidden > least, "{name}, {features:?}: mountains hide lights in {hidden} pixels");
            }
            let lit = pixels()
                .filter(|(x, y)| is_ground(*x, *y) == (over > 80_000.0) && steps(&many, *x, *y)[1] > steps(&dark, *x, *y)[1] + 5.0)
                .count();
            assert!(lit > 2_000, "{name}, {features:?}: only {lit} pixels show any");
            let [shown, right] = [&picture, &many].map(|shot| pixels().map(|(x, y)| steps(shot, x, y)).collect::<Vec<_>>());
            let apart = [1, 4].map(|k| {
                let [shown, right] = [&shown, &right].map(|picture| blocks(picture, WIDE.0 as usize, k));
                (shown.iter().zip(&right).map(|(a, b)| off(a, b).powi(2)).sum::<f64>() / shown.len() as f64).sqrt()
            });
            println!("{name}, {features:?}: {lit} pixels with lights, off by {apart:.2?}");
            assert!(
                apart.iter().zip(allowed).all(|(off, allowed)| *off < allowed),
                "{name}, {features:?}: off by {apart:.2?}, {allowed:?} allowed"
            );
        }
    }
}

/// The same with finer ground for a part of the Earth, which is so rough that nothing coarser will do. All around it is the ground that
/// ships, up to 1,500 m higher or lower, and between the two is a wall and no gap.
#[test]
fn e2e_finer_ground_and_its_walls_are_where_64_bits_see_them() {
    let _gpu = gpu_lock();
    let (ground, surface, globe) = with_a_degree(&rough_degree([87.0, 30.0]));
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    eng.set_ground(Some(&surface)).unwrap();
    let mut sum = [0; 3];
    for (name, [lat, lon, height], [heading, pitch, roll]) in [
        ("from the south, before the wall", [28.85, 87.5, 7000.0], [0.0, -4.0, 0.0]),
        ("from the middle", [29.5, 87.5, 7500.0], [60.0, -10.0, 0.0]),
        ("over the edge", [29.6, 87.1, 9000.0], [250.0, -12.0, 0.0]),
        ("from above", [29.3, 87.7, 40_000.0], [0.0, -85.0, 0.0]),
        // For whoever looks up a little a plain looks away from the picture, and to its lower edge for whoever is upside down.
        ("looking up", [29.5, 87.5, 7500.0], [150.0, 12.0, 0.0]),
        ("upside down", [29.5, 87.5, 7500.0], [240.0, 12.0, 180.0]),
    ] {
        let view = turned(lat, lon, height, [heading, pitch, roll, 50.0], SIZE);
        let view = View { sun_illuminance: 20.0, sun_dir: standing(lat, lon, 0.0, heading + 70.0, 0.0, 50.0, SIZE).sun_dir, ..view };
        let mut frame = Frame::new();
        let settings = Settings { features: Features::GROUND, tier: 1, output: OutputMode::LinearHdr };
        build_frame_with(&mut frame, &view, &Scene { ground: Some(&ground), ..Scene::default() }, &settings).expect("a frame");
        let shot = picture_of(&mut eng, &view, &frame);
        if sum[0] == 0 {
            shot.save("finer ground from its south");
        }
        let more = judge(name, &view, &shot, &globe, 100.0, u32::MAX - 1);
        sum = [0, 1, 2].map(|i| sum[i] + more[i]);
    }
    assert!(sum[0] > 5_000 && sum[1] > 30_000, "{sum:?} pixels of slopes, and of land");
}

/// Whoever pulls the mountains about with a finger, from where the program takes people to see Mount Everest and from the middle of mountains that are rougher than
/// any, goes in no step much farther than over a plain that is as high as what they hold. (The ground behind a camera can be steeper than the way to that. Then it
/// lifted whoever went back, who had to go farther back for that, where it was higher still, for up to five kilometres.)
#[test]
fn e2e_no_stroke_in_the_mountains_throws_the_camera() {
    struct Around<'a>(&'a Ground, &'a Surface, bool);
    impl atlas_camera::Ground for Around<'_> {
        fn seen(&self, camera: &Camera, direction: DVec3) -> f64 {
            self.0.seen(self.1, &View { camera: *camera, ..from(0.0, 0.0, 1.0, [0.0, 0.0, 60.0], SCREEN) }, direction)
        }
        fn under(&self, camera: &Camera) -> Option<f64> {
            self.2.then(|| self.0.highest(self.1, camera.pos, LOWEST))
        }
    }
    const SCREEN: (u32, u32) = (1080, 2340);
    const PHONE: (f64, f64) = (411.0, 891.0);
    let ship = shipped();
    let (rough, rough_surface, _) = with_a_degree(&rough_degree([87.0, 30.0]));
    let mut rng = e2e::Rng(77);
    let (mut steps, mut lifted) = (0, 0);
    for (ground, surface, [lat, lon, height, heading, pitch]) in
        [(&ship.ground, &ship.surface, [27.85, 86.8, 6500.0, 34.0, 2.0]), (&rough, &rough_surface, [29.5, 87.5, 0.0, 187.0, -49.0])]
    {
        let [over, level] = [true, false].map(|lifts| Around(ground, surface, lifts));
        let mut camera = from(lat, lon, height, [heading, pitch, 68.7], SCREEN).camera;
        for stroke in 0..200 {
            if stroke % 8 == 0 {
                // Every now and then from the beginning, or from close over the ground somewhere around there.
                let away = if stroke % 16 == 0 { 0.0 } else { 0.2 };
                let [lat, lon] = [lat, lon].map(|at| at + away * rng.range(-1.0, 1.0));
                let turned = if stroke % 16 == 0 { [heading, pitch] } else { [rng.range(0.0, 360.0), rng.range(-70.0, 0.0)] };
                camera = from(lat, lon, if stroke % 16 == 0 { height } else { 0.0 }, [turned[0], turned[1], 68.7], SCREEN).camera;
                camera.lift(&over);
            }
            let mut hand = Hand::default();
            let finger = |[x, y]: [f64; 2], time| Finger { id: 1, x, y, time };
            let (mut at, way) = ([rng.range(40.0, 370.0), rng.range(200.0, 850.0)], rng.range(0.0, 2.0 * PI).sin_cos());
            let fast = rng.range(2.0, 60.0);
            hand.down_over(&over, &mut camera, PHONE, finger(at, 0.0));
            for step in 1..=12 {
                at = [at[0] + way.0 * fast, at[1] + way.1 * fast];
                hand.moved(finger(at, f64::from(step) / 60.0));
                let (before, mut there, mut other) = (camera, camera, hand);
                other.step_over(&level, &mut there, PHONE, 1.0 / 60.0);
                hand.step_over(&over, &mut camera, PHONE, 1.0 / 60.0);
                let [far, wanted] = [camera, there].map(|camera| (camera.pos - before.pos).length());
                assert!(far < 3.0 * wanted + 10.0, "stroke {stroke}, step {step}: {far} m, and {wanted} m over a plain");
                (steps, lifted) = (steps + 1, lifted + u32::from(camera.pos != there.pos));
            }
        }
    }
    println!("{steps} steps, {lifted} of which the ground had a say in");
    assert!(lifted > 100, "{lifted} of {steps}");
}

/// The ground that ships, and finer one out of this file for a part of the Earth.
fn with_a_degree(file: &[u8]) -> (Ground, Surface, Globe) {
    let ship = &whole_globe()[..];
    let [whole, finer] = [ship, file].map(|file| Heights::new(file, file.len() as u64, 1 << 20).expect("a file with nothing wrong in it"));
    let (mut maker, mut globe) = (Maker::new(LEVEL), Globe::default());
    for (heights, bytes, levels) in [(&whole, ship, LEVEL..LEVEL + 1), (&finer, file, LEVEL + 1..finer.levels())] {
        let mut way = heights.way(bytes);
        for tile in levels.flat_map(|level| heights.tiles(level)) {
            let grid = way.to(tile).expect("a tile");
            maker.add(tile, grid);
            globe.add(tile, grid);
        }
    }
    let (ground, surface) = maker.finish().expect("some ground");
    (ground, surface, globe)
}

/// So many pixels of a picture show the sea.
fn sea_in(shot: &Shot) -> usize {
    shot.rgba.iter().filter(|light| is_sea(**light)).count()
}

/// Where two pieces meet nobody sees the sea between them. All that is in sight here is land, so whatever is as blue as the sea is a hole.
/// Walls that went straight down were a line for whoever looked along them, and beside a line there is room for a hole.
#[test]
fn e2e_no_hole_is_between_two_pieces() {
    let _gpu = gpu_lock();
    // Between two faces of the cube, over the Balkans. Each counts the corners there from a place of its own.
    let size = (1600, 900);
    let look = [341.67470525, -84.436493469, 84.100281638, 45.0];
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    eng.set_ground(Some(&shipped().surface)).unwrap();
    let view = turned(42.90922826309143, 22.113356195105812, 91_780.406_77, look, size);
    let holes = sea_in(&shoot(&mut eng, &view, Features::GROUND));
    println!("between two faces: {holes}");
    assert!(holes == 0, "{holes} holes between two faces of the cube");
    drop(eng);
    // Between two levels, from straight above.
    let (ground, surface, _) = with_a_degree(&degree_of_mountains([87.0, 30.0]));
    let size = (960, 540);
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    eng.set_ground(Some(&surface)).unwrap();
    let settings = Settings { features: Features::GROUND, tier: 1, output: OutputMode::LinearHdr };
    let mut frame = Frame::new();
    for n in STRAIGHT_DOWN {
        // (Somewhere over the degree, and from 5 to 300 km up.)
        let some = |i: u32| (f64::from(n) * [0.754_877_666, 0.569_840_291, 0.618_033_989, 0.324_717_957][i as usize]).fract();
        let up = 5000.0 * 60f64.powf(some(2));
        let view = turned(29.0 + some(0), 87.0 + some(1), 6500.0 + up, [360.0 * some(3), -90.0, 0.0, 50.0], size);
        frame.reset();
        build_frame_with(&mut frame, &view, &Scene { ground: Some(&ground), ..Scene::default() }, &settings).expect("a frame");
        let holes = sea_in(&picture_of(&mut eng, &view, &frame));
        println!("between two levels, {n}, {up:.0} m up: {holes}");
        assert!(holes == 0, "{holes} holes between two levels, {n}, {up:.0} m up");
    }
    drop(eng);
    // Before each corner of finer ground that is higher than all around it, where two walls meet. The feet of both stand outside, and if each did so only
    // its own way there would be a gap between them, 700 m wide at the ground.
    let (tile, _) = Tile::seen(to_unit(geodetic_to_ecef(Geodetic::from_degrees(29.5, 87.5, 0.0))), LEVEL + 1);
    let (ground, surface, _) = with_a_tile(tile, &tile_of(|_, _| 7000.0));
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    eng.set_ground(Some(&surface)).unwrap();
    for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        let place = |x: f64, y: f64, height: f64| {
            let low = tile.at(x, y).mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B));
            geodetic_to_ecef(Geodetic { height, ..ecef_to_geodetic(low) })
        };
        // (From 50 km.)
        let [before, beside] = [x, y].map(|at| at + 0.06 * (2.0 * at - 1.0));
        let eye = place(before, beside, 8000.0);
        let view = lit(Camera::look_at(eye, place(x, y, 5500.0), eye, 0.15), size);
        frame.reset();
        build_frame_with(&mut frame, &view, &Scene { ground: Some(&ground), ..Scene::default() }, &settings).expect("a frame");
        let shot = picture_of(&mut eng, &view, &frame);
        let (holes, land) = (sea_in(&shot), shot.rgba.iter().filter(|light| light[1] > 0.0 && !is_sea(**light)).count());
        println!("before the corner {x}, {y}: {holes}, and {land} pixels of land");
        assert!(holes == 0 && land > shot.rgba.len() / 2, "{holes} holes before the corner {x}, {y}, and {land} pixels of land");
    }
}

/// The ground that ships, and one finer tile in it.
fn with_a_tile(tile: Tile, grid: &Grid) -> (Ground, Surface, Globe) {
    let ship = whole_globe();
    let whole = Heights::new(&ship, ship.len() as u64, 1 << 20).expect("a file with nothing wrong in it");
    let (mut maker, mut globe, mut way) = (Maker::new(LEVEL), Globe::default(), whole.way(&ship));
    for tile in whole.tiles(LEVEL) {
        let grid = way.to(tile).expect("a tile");
        maker.add(tile, grid);
        globe.add(tile, grid);
    }
    maker.add(tile, grid);
    globe.add(tile, grid);
    let (ground, surface) = maker.finish().expect("some ground");
    (ground, surface, globe)
}

/// On gentle hills with the sun 3 degrees over the horizon a tenth of a degree is 3% of the light. If slopes came in steps like that they would be seen as
/// rings. So from each pixel to the next one light changes as an eye in 64 bits says, and by no more than one step of a picture with 8 bits besides.
#[test]
fn e2e_a_gentle_slope_has_no_rings() {
    let _gpu = gpu_lock();
    let (tile, _) = Tile::seen(to_unit(geodetic_to_ecef(Geodetic::from_degrees(29.5, 87.5, 0.0))), LEVEL + 1);
    // Up to 1.4 degrees steep, with cells of 5 km.
    let hills = tile_of(|x, y| 6500.0 + 400.0 * (0.3 * x as f64).sin() * (0.3 * y as f64).cos());
    let (ground, surface, globe) = with_a_tile(tile, &hills);
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    eng.set_ground(Some(&surface)).unwrap();
    let (mut pairs, mut changes, mut worst, mut off) = (0, 0, 0f64, 0f64);
    // (From the last one a pixel is 400 to 600 m wide. There light is halfway from that on slopes to that on a map.)
    for (n, (heading, pitch, height)) in
        [(0.0, -20.0, 1e4), (100.0, -35.0, 1e4), (200.0, -60.0, 1e4), (300.0, -90.0, 1e4), (40.0, -70.0, 4e4)].into_iter().enumerate()
    {
        let middle = tile.at(0.3 + 0.1 * n as f64, 0.45).mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B));
        let at = ecef_to_geodetic(middle);
        let (lat, lon) = (at.lat.to_degrees(), at.lon.to_degrees());
        let (east, north, up) = enu_basis(at.lat, at.lon);
        let sun_dir = (east * 0.6 + north * 0.8) * f64::to_radians(3.0).cos() + up * f64::to_radians(3.0).sin();
        let view = View { sun_dir, sun_illuminance: 20.0, ..from(lat, lon, height, [heading, pitch, 60.0], SIZE) };
        let mut frame = Frame::new();
        let settings = Settings { features: Features::GROUND, tier: 1, output: OutputMode::LinearHdr };
        build_frame_with(&mut frame, &view, &Scene { ground: Some(&ground), ..Scene::default() }, &settings).expect("a frame");
        let shot = picture_of(&mut eng, &view, &frame);
        let looks: Vec<Look> =
            (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x, y))).map(|(x, y)| globe.look(&view, x, y, 300.0)).collect();
        // (Half of the screen's light is what most of it has.)
        let land = || looks.iter().filter(|look| look.seen == Seen::Land).map(|look| look.light[1]);
        let bright = 0.2 / (land().sum::<f64>() / land().count() as f64);
        let step = |light: f64| 255.0 * srgb_oetf(light * bright);
        let place = |x: u32, y: u32| (y * SIZE.0 + x) as usize;
        let shown = |i: usize| f64::from(shot.rgba[i][1]);
        for (x, y) in (0..SIZE.1 - 1).flat_map(|y| (0..SIZE.0 - 1).map(move |x| (x, y))) {
            for (one, other) in [(place(x, y), place(x + 1, y)), (place(x, y), place(x, y + 1))] {
                // (Where one hill ends before another one light changes at once.)
                if looks[one].seen != Seen::Land || looks[one].triangle != looks[other].triangle {
                    continue;
                }
                let more = step(looks[one].light[1]) - step(looks[other].light[1]);
                pairs += 1;
                changes += u32::from(more.abs() > 0.02);
                off = off.max((shown(one) / looks[one].light[1] - 1.0).abs());
                worst = worst.max((step(shown(one)) - step(shown(other)) - more).abs());
            }
        }
    }
    println!("{pairs} pairs of pixels, in {changes} the light changes; at most {worst} steps off, and {off} of the light itself");
    assert!(pairs > 50_000 && changes > pairs / 2, "{pairs} {changes}");
    assert!(worst < 1.0, "{worst} steps of the light from one pixel to the next");
    assert!(off < 0.02, "{off} of the light");
}

/// Views in which walls that went straight down left holes on SwiftShader, whose grid for corners is 1/16 of a pixel.
const STRAIGHT_DOWN: [u32; 4] = [45, 116, 118, 147];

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

/// A GPU need not let shaders read more than 128 MB in one buffer. One that says so of a smaller one refuses the ground that ships,
/// clearly, and draws on without it.
#[test]
fn e2e_a_ground_too_large_for_a_gpu_is_refused() {
    let _gpu = gpu_lock();
    let _changed = change_reports(|report| {
        if let Report::Device(device) = report {
            device.limits.maxStorageBufferRange = 1 << 20;
        }
    });
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    let live = |eng: &Engine| (eng.gpu_stats().live_bytes, eng.gpu_stats().live_allocations);
    let before = live(&eng);
    assert_eq!(eng.set_ground(Some(&shipped().surface)), Err(GpuError::InvalidArgument("a buffer larger than shaders can read")));
    assert_eq!(live(&eng), before);
    let (_, view) = places()[1];
    eng.render(&frame_without(&view, Features::ALL, OutputMode::SdrSrgb)).expect("a picture without the ground");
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

/// The ground is made of what height, steepness and latitude say: green low down, rock where it is steep and above the trees, snow higher up, and all that is
/// between them. Each pixel within a triangle is held against that in all three colours.
#[test]
fn e2e_the_ground_is_green_rock_and_snow_where_it_should_be() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    // The upper left corner of a degree, how high its plains are, and what the two are made of.
    for (first, [low, high], [below, above]) in [
        ([7.0, 46.0], [500.0, 4000.0], [LAND_ALBEDO, ICE_ALBEDO]),
        // The same height is green at the equator and white far in the north.
        ([36.0, 0.5], [1500.0, 5700.0], [LAND_ALBEDO, ICE_ALBEDO]),
        ([87.0, 75.5], [900.0, 1500.0], [ICE_ALBEDO, ICE_ALBEDO]),
        // In the south all of it is lower.
        ([169.0, -43.5], [1000.0, 3000.0], [LAND_ALBEDO, ICE_ALBEDO]),
        // Close to a pole some snow is as low as the sea.
        ([-40.0, 82.5], [40.0, 1200.0], [bare_ground(82.0, 40.0, 0.0), ICE_ALBEDO]),
    ] {
        let (ground, surface, globe) = with_a_degree(&degree_with_a_wall(first, low, high));
        eng.set_ground(Some(&surface)).unwrap();
        // How many pixels are green, rock and snow and nothing else, and how many something between them.
        let (mut kinds, mut worst) = ([0; 4], 0f64);
        let settings = |tier| Settings { features: Features::GROUND, tier, output: OutputMode::LinearHdr };
        let scene = Scene { ground: Some(&ground), ..Scene::default() };
        // (Over the plain in the west, the wall, the plain on top of it, and three times the slope.)
        for (n, east) in [0.1, 0.22, 0.4, 0.6, 0.75, 0.9].into_iter().enumerate() {
            let [lat, lon] = [first[1] - 0.5, first[0] + east];
            let view = turned(lat, lon, high + 4000.0, [30.0, -90.0, 0.0, 50.0], SIZE);
            let mut frame = Frame::new();
            build_frame_with(&mut frame, &view, &scene, &settings(1)).expect("a frame");
            let shot = picture_of(&mut eng, &view, &frame);
            if first[0] == 7.0 && n == 1 {
                shot.save("a wall of rock between green and snow");
            }
            for tier in [0, 2, 3] {
                frame.reset();
                build_frame_with(&mut frame, &view, &scene, &settings(tier)).expect("a frame");
                assert!(picture_of(&mut eng, &view, &frame).rgba == shot.rgba, "tier {tier} shows other ground");
            }
            let looks: Vec<Look> =
                (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x, y))).map(|(x, y)| globe.look(&view, x, y, 100.0)).collect();
            let place = |x: u32, y: u32| (y * SIZE.0 + x) as usize;
            let full = f64::from(view.sun_illuminance) / PI;
            for (x, y) in (1..SIZE.1 - 1).flat_map(|y| (1..SIZE.0 - 1).map(move |x| (x, y))) {
                let look = looks[place(x, y)];
                let around = [place(x - 1, y), place(x + 1, y), place(x, y - 1), place(x, y + 1)];
                if look.seen != Seen::Land || around.iter().any(|&i| looks[i].triangle != look.triangle) {
                    continue;
                }
                let kind = [LAND_ALBEDO, ROCK_ALBEDO, ICE_ALBEDO].iter().position(|only| *only == look.albedo).unwrap_or(3);
                kinds[kind] += 1;
                // (On a GPU's grid for corners a triangle lies up to half a step beside its place, and with it all that changes along it.)
                for c in 0..3 {
                    let [west, east, below, over] = around.map(|i| looks[i].light[c]);
                    let beside = HALF_A_STEP * ((east - west).abs() + (over - below).abs());
                    let off = (f64::from(shot.at(x, y)[c]) - look.light[c]).abs();
                    worst = worst.max((off - beside) / full);
                }
            }
            // What is flat gets all of the light, and gives back what is said above, whatever the rule of the eye says.
            let flat = match n {
                0 => below,
                2 => above,
                _ => continue,
            };
            let light = view.sun_dir.dot(enu_basis(lat.to_radians(), lon.to_radians()).2) * full;
            let shown = shot.at(SIZE.0 / 2, SIZE.1 / 2);
            for c in 0..3 {
                let given = f64::from(shown[c]) / light;
                assert!((given - flat[c]).abs() < 0.002, "{first:?}, plain {n}: {given} of colour {c}, and it should be {}", flat[c]);
            }
        }
        println!("{first:?}: pixels that are green, rock, snow, and between: {kinds:?}; at most {worst:.5} of the light off");
        assert!(worst < 0.002, "{first:?}: {worst} of the light off");
        assert!(kinds[2] > 1000 && kinds[3] > 1000, "{first:?}: {kinds:?} pixels of green, rock, snow and between");
        // (A lower wall has few pixels that are rock and nothing else.)
        assert!(kinds[1] > 100 || high - low < 2000.0, "{first:?}: {kinds:?} pixels of green, rock, snow and between");
        assert!(kinds[0] > 500 || below != LAND_ALBEDO, "{first:?}: {kinds:?} pixels of green, rock, snow and between");
    }
}

/// What the eye above goes by, in numbers that a person can look at. And no edge is in it: a metre higher, a tenth of a degree steeper or a kilometre farther
/// north no colour changes by more than a step of a picture with 8 bits, at a light in which snow is white.
#[test]
fn what_the_ground_is_made_of_has_no_edge() {
    // A meadow in the Alps, a wall there at the height of the sea and one as high as the snow, flat ground up there.
    assert_eq!([bare_ground(46.0, 500.0, 0.0), bare_ground(46.0, 500.0, 20.0)], [LAND_ALBEDO; 2]);
    assert_eq!([bare_ground(46.0, 0.0, 51.0), bare_ground(46.0, 4000.0, 51.0), bare_ground(0.0, 10.0, 90.0)], [ROCK_ALBEDO; 3]);
    assert_eq!([bare_ground(46.0, 4000.0, 0.0), bare_ground(75.0, 1500.0, 5.0), bare_ground(-80.0, 2000.0, 0.0)], [ICE_ALBEDO; 3]);
    assert_eq!([bare_ground(0.0, 1500.0, 0.0), bare_ground(30.0, 3000.0, 10.0)], [LAND_ALBEDO; 2]);
    // At 2,000 m Italy is green and New Zealand is not.
    assert!(bare_ground(44.0, 2000.0, 0.0) == LAND_ALBEDO && bare_ground(-44.0, 2000.0, 0.0) != LAND_ALBEDO);
    let steps =
        |one: [f64; 3], other: [f64; 3]| (0..3).map(|c| 255.0 * (srgb_oetf(one[c]) - srgb_oetf(other[c])).abs()).fold(0.0, f64::max);
    let mut worst = [0f64; 3];
    for north in (-90..90).step_by(3).map(f64::from) {
        for steep in (0..70).step_by(5).map(f64::from) {
            for metres in (0..9000).step_by(7).map(f64::from) {
                let here = bare_ground(north, metres, steep);
                let near = [
                    bare_ground(north, metres + 1.0, steep),
                    bare_ground(north, metres, steep + 0.1),
                    bare_ground(north + 0.009, metres, steep),
                ];
                worst = [0, 1, 2].map(|i| worst[i].max(steps(here, near[i])));
            }
        }
    }
    println!("a metre higher, 0.1 degrees steeper, a kilometre farther north: {worst:?} steps at most");
    assert!(worst.iter().all(|worst| *worst < 1.0), "{worst:?} steps from one place to the next");
}
