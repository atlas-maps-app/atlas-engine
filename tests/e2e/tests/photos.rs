//! Photos of the ground, as they are seen: every pixel has the colour of the photo at the place on the map that it is over. What the photo
//! shows the tests make up themselves, so they know it without tiles and cells. Where a pixel is an eye in 64 bits says (`e2e::ground`). A
//! picture is held against the same one with grey ground: all else in it is the same, so what it is brighter by is the colour and
//! nothing else. (What photos cost, and that they come through whatever happens to an engine, is what `photos_life.rs` is about.)
#![forbid(unsafe_code)]

use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::cover::CELLS;
use atlas_geo::cube::{face_of, to_face};
use atlas_geo::{Geodetic, WGS84_A, ecef_to_geodetic};
use atlas_ground::{Ground, Surface};
use atlas_math::DVec3;
use e2e::ground::{Globe, Look, Seen, degree_of_mountains, degree_with_a_wall, with_a_degree};
use e2e::land::turned;
use e2e::photos::{Photo, Photos, under, waves};
use e2e::reference::pixel_ray;
use e2e::{Rng, Shot, engine, gpu_lock, light_of};

const SIZE: (u32, u32) = (160, 100);
const PHOTOS: Features = Features::GROUND.with(Features::PHOTOS);
/// How much of the light a grey ground gives back. (Of 255 steps it is one without a rest.)
const GREY: f64 = 0.527_115;

/// The upper left corner of the degree that has mountains, in the Alps.
const FIRST: [f64; 2] = [7.0, 46.5];

fn shoot(engine: &mut Engine, view: &View, ground: &Ground, features: Features) -> Shot {
    let mut frame = Frame::new();
    let scene = Scene { ground: Some(ground), photos: engine.photos(), ..Scene::default() };
    build_frame_with(&mut frame, view, &scene, &Settings { features, tier: 1, output: OutputMode::LinearHdr }).expect("a frame");
    assert_eq!(frame.photos, features.contains(PHOTOS));
    let stats = engine.render(&frame).expect("a picture");
    let rgba = engine.pixels().chunks_exact(8).map(|p| [0, 2, 4, 6].map(|i| light_of([p[i], p[i + 1]]))).collect();
    Shot { width: view.width, height: view.height, rgba, stats }
}

/// A picture with these photos, on this ground, and the same without any and with grey ones. How much coarser than it would like it reads them.
struct Shots {
    with: Shot,
    without: Shot,
    grey: Shot,
    coarser: f64,
}

struct Studio {
    engine: Engine,
    ground: Ground,
    surface: Surface,
    globe: Globe,
}

impl Studio {
    fn new(degree: &[u8]) -> Self {
        let (ground, surface, globe) = with_a_degree(degree);
        Self { engine: engine(SIZE.0, SIZE.1, OutputMode::LinearHdr), ground, surface, globe }
    }

    /// `make` gives the engine room for photos.
    fn picture<P: Photo>(&mut self, view: &View, features: Features, make: impl FnOnce(&mut Engine) -> Photos<P>) -> (Shot, Photos<P>) {
        self.engine.set_ground(None).unwrap();
        let mut photos = make(&mut self.engine);
        self.engine.set_ground(Some(&self.surface)).unwrap();
        photos.bring(&mut self.engine, view);
        (shoot(&mut self.engine, view, &self.ground, features), photos)
    }

    fn shots<P: Photo>(&mut self, view: &View, make: impl FnOnce(&mut Engine) -> Photos<P>) -> Shots {
        let grey = |_: DVec3, _: u8| ([GREY; 3], 1.0);
        let (grey, _) = self.picture(view, PHOTOS, |engine| Photos::new(engine, 6, 0..1, None, grey));
        let (with, photos) = self.picture(view, PHOTOS, make);
        let without = shoot(&mut self.engine, view, &self.ground, Features::GROUND);
        Shots { with, without, grey, coarser: photos.choice.coarser().into() }
    }

    /// What an eye sees in each pixel, and the place that this is over.
    fn looks(&self, view: &View, step: f64) -> Vec<(Look, DVec3)> {
        let places = (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x, y)));
        let look = |(x, y)| {
            let look = self.globe.look(view, x, y, step);
            let far = if look.seen == Seen::Sky { 0.0 } else { look.far };
            (look, under(ecef_to_geodetic(view.camera.pos + pixel_ray(view, x, y).normalize() * far)))
        };
        places.map(look).collect()
    }
}

impl Shots {
    /// How much of the light the ground gives back in a pixel. `None` where it is too dark to say.
    fn seen(&self, x: u32, y: u32) -> Option<[f64; 3]> {
        let (with, grey) = (self.with.at(x, y), self.grey.at(x, y));
        grey[..3].iter().all(|c| *c > 0.05).then(|| [0, 1, 2].map(|c| f64::from(with[c]) / f64::from(grey[c]) * GREY))
    }
}

/// How long a pixel is on the ground, in units of the Earth's radius: between how wide and how long it is stands the root of both.
fn along(view: &View, look: &Look, (x, y): (u32, u32), away: DVec3) -> f64 {
    let ray = pixel_ray(view, x, y);
    let wide = look.far / ray.length() * 2.0 * (0.5 * view.camera.fov_y).tan() / f64::from(view.height);
    wide / WGS84_A / (-ray.normalize().dot(away)).max(0.1).sqrt()
}

/// The level on which a cell is one to two pixels wide there.
fn wanted(at: DVec3, along: f64) -> f64 {
    let middle = to_face(face_of(at), at).z;
    (2.0 / CELLS as f64 * middle.powf(1.5) / along).log2()
}

/// Every pixel within one mountainside has the colour of the photo at the place straight below it, from close by and from far away. On a mountain of 5 km that is 17 m from the
/// one towards the middle of the Earth.
#[test]
fn e2e_every_place_has_the_colour_of_its_photo() {
    let _gpu = gpu_lock();
    let mut studio = Studio::new(&degree_of_mountains(FIRST));
    let (mut judged, mut worst, mut coarse, mut rng) = (0, 0f64, 0, Rng(0x7068_6f74));
    for n in 0..16 {
        // From 6 to 30 km up, where the mountains are 5 km high, more or less.
        let height = 10f64.powf(rng.range(3.78, 4.48));
        let place = [FIRST[1] - rng.range(0.35, 0.65), FIRST[0] + rng.range(0.35, 0.65)];
        let look = [rng.range(0.0, 360.0), if n % 3 == 0 { -90.0 } else { rng.range(-60.0, -20.0) }, 0.0, rng.range(20.0, 50.0)];
        let view = turned(place[0], place[1], height, look, SIZE);
        let looks = studio.looks(&view, 50.0);
        let at = |x: u32, y: u32| looks[(y * SIZE.0 + x) as usize];
        // Colours that change so slowly that cells of two pixels are good enough.
        let middle = at(SIZE.0 / 2, SIZE.1 / 2).0.far * 2.0 * (0.5 * view.camera.fov_y).tan() / f64::from(SIZE.1) / WGS84_A;
        let photo = waves(n + 1, 60.0 * middle);
        let shots = studio.shots(&view, |engine| Photos::new(engine, 112, 0..15, None, |at, _| (photo(at), 1.0)));
        coarse += u32::from(shots.coarser > 0.0);
        if n == 1 {
            shots.with.save("photos on mountains");
        }
        for (x, y) in (1..SIZE.1 - 1).flat_map(|y| (1..SIZE.0 - 1).map(move |x| (x, y))) {
            let (look, place) = at(x, y);
            let around = [at(x - 1, y), at(x + 1, y), at(x, y - 1), at(x, y + 1)];
            if look.seen != Seen::Land || around.iter().any(|(beside, _)| beside.triangle != look.triangle) {
                continue;
            }
            let (Some(seen), right) = (shots.seen(x, y), photo(place)) else { continue };
            let around = around.map(|(_, place)| photo(place));
            for c in 0..3 {
                // (What a cell stands for is up to two pixels wide, a triangle may lie half a step of a GPU's grid beside its place, and a photo has 255 steps.)
                let beside = around.iter().map(|one| (one[c] - right[c]).abs()).fold(0.0, f64::max) * shots.coarser.exp2();
                worst = worst.max((seen[c] - right[c]).abs() - 0.6 * beside);
                assert!(
                    (seen[c] - right[c]).abs() < 0.6 * beside + 0.006,
                    "picture {n}, pixel {x} {y}, colour {c}: {seen:?} and not {right:?}"
                );
            }
            judged += 1;
        }
    }
    println!("{judged} pixels, at most {worst:.4} off, {coarse} pictures with too few places");
    assert!(judged > 30_000, "only {judged} pixels");
}

/// Which levels are seen in a pixel, and how much of each: photos that are red the more the finer they are.
fn by_level(_: DVec3, level: u8) -> ([f64; 3], f64) {
    ([0.05 * f64::from(level), 0.3, 0.3], 1.0)
}

/// Each pixel reads the level on which a cell is one to two pixels wide there, and in the last quarter before the next one so much of that. Where there are too few
/// places it is a coarser one, for all pixels alike, and no finer one than there is. (On a slope that is seen from the side a pixel is longer.)
#[test]
fn e2e_every_pixel_reads_its_own_level() {
    let _gpu = gpu_lock();
    let mut studio = Studio::new(&degree_with_a_wall(FIRST, 1000.0, 4000.0));
    let (mut judged, mut mixed, mut finest, mut crowded) = (0, 0, 0, 0);
    for (n, (places, levels)) in [(112, 15), (112, 15), (112, 10), (16, 15), (8, 15), (112, 15)].into_iter().enumerate() {
        let look = [[90.0, -90.0], [70.0, -35.0], [250.0, -50.0], [90.0, -60.0], [10.0, -90.0], [265.0, -12.0]][n];
        let view = turned(
            FIRST[1] - 0.5,
            FIRST[0] + [0.4, 0.05, 0.6, 0.1, 0.5, 0.6][n],
            [30e3, 6e3, 9e3, 15e3, 60e3, 5e3][n],
            [look[0], look[1], 0.0, 40.0],
            SIZE,
        );
        let looks = studio.looks(&view, 50.0);
        let shots = studio.shots(&view, |engine| Photos::new(engine, places, 0..levels, None, by_level));
        crowded += u32::from(shots.coarser > 0.0);
        for (at, (look, place)) in looks.iter().enumerate() {
            let (x, y) = (at as u32 % SIZE.0, at as u32 / SIZE.0);
            let Some(seen) = shots.seen(x, y).filter(|_| look.seen == Seen::Land) else { continue };
            // (Its slope is in the light that it has, but not which way that goes. So only what is flat or goes up to the east is judged: that is all of it.)
            let on = ecef_to_geodetic(view.camera.pos + pixel_ray(&view, x, y).normalize() * look.far);
            let (east, _, up) = atlas_geo::enu_basis(on.lat, on.lon);
            let steep = look.place[2].to_radians();
            let is_wall = look.place[2] > 20.0;
            let away = if is_wall { up * steep.cos() - east * steep.sin() } else { up * steep.cos() + east * steep.sin() };
            let level = (wanted(*place, along(&view, look, (x, y), away)) - shots.coarser).clamp(0.0, f64::from(levels - 1));
            let right = level.floor() + (4.0 * level.fract() - 3.0).clamp(0.0, 1.0);
            let seen = seen[0] / 0.05;
            // (Between two mountainsides a pixel has something of both.)
            let near = |level: f64| level.floor() + (4.0 * level.fract() - 3.0).clamp(0.0, 1.0);
            let [least, most] = [near((level - 0.03).max(0.0)), near(level + 0.03).min(f64::from(levels - 1))];
            if (seen > least - 0.1) && (seen < most + 0.1) {
                judged += 1;
                mixed += u32::from(right.fract() > 0.1 && right.fract() < 0.9);
                finest += u32::from(right > f64::from(levels) - 1.1);
            } else {
                let is_edge = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(right, down)| {
                    let beside = (x as i32 + right, y as i32 + down);
                    let inside = (0..SIZE.0 as i32).contains(&beside.0) && (0..SIZE.1 as i32).contains(&beside.1);
                    inside && looks[(beside.1 * SIZE.0 as i32 + beside.0) as usize].0.triangle != look.triangle
                });
                assert!(is_edge, "picture {n}, pixel {x} {y}: level {seen} and not {right}, {} coarser", shots.coarser);
            }
        }
    }
    println!("{judged} pixels, {mixed} of them between two levels, {finest} of the finest; {crowded} pictures with too few places");
    assert!(judged > 60_000 && mixed > 5000 && finest > 1000 && crowded >= 2);
}

/// A world that is drawn smaller and enlarged reads tiles for its own pixels, which are larger. Those that are asked for by the view that it is drawn
/// for are all that it needs, and fewer: with all those of the whole picture as well it is the same to the last bit.
#[test]
fn e2e_an_enlarged_world_reads_what_is_asked_for_it() {
    let _gpu = gpu_lock();
    let studio = Studio::new(&degree_of_mountains(FIRST));
    // (Larger than the other pictures: of a small one no smaller world is drawn.)
    const LARGE: (u32, u32) = (480, 320);
    let mut engine = engine(LARGE.0, LARGE.1, OutputMode::LinearHdr);
    let view = turned(FIRST[1] - 0.8, FIRST[0] + 0.4, 16_000.0, [20.0, -40.0, 0.0, 40.0], LARGE);
    let mut pictures = Vec::new();
    for asks in [view.of_the_world(0.5), view] {
        engine.set_ground(None).unwrap();
        let mut photos = Photos::new(&mut engine, 112, 0..15, None, by_level);
        engine.set_ground(Some(&studio.surface)).unwrap();
        photos.bring(&mut engine, &asks);
        assert_eq!(photos.choice.coarser(), 0.0);
        let mut frame = Frame::new();
        frame.scale = 0.5;
        let scene = Scene { ground: Some(&studio.ground), photos: engine.photos(), ..Scene::default() };
        build_frame_with(&mut frame, &view, &scene, &Settings { features: PHOTOS, tier: 1, output: OutputMode::LinearHdr })
            .expect("a frame");
        assert!(frame.world.is_some_and(|world| world[0] < 250), "{:?}", frame.world);
        engine.render(&frame).expect("a picture");
        pictures.push((photos.choice.seen().len(), engine.pixels().to_vec()));
    }
    let [(few, one), (many, other)] = &pictures[..] else { unreachable!() };
    assert!(few < many, "{few} tiles, and {many} for the whole picture");
    assert!(one == other, "a tile is missing that it reads");
}

/// Where a photo ends the ground is what it is without, to the last bit, and where it counts half it is half of each. From so far away that there is no
/// photo so coarse it is as without everywhere.
#[test]
fn e2e_beside_a_photo_the_ground_is_as_without() {
    let _gpu = gpu_lock();
    let mut studio = Studio::new(&degree_of_mountains(FIRST));
    let middle = under(Geodetic::from_degrees(FIRST[1] - 0.5, FIRST[0] + 0.5, 0.0));
    // All of it for 6 km, then less and less, and nothing from 9 km on.
    let share = |at: DVec3| ((9000.0 - (at - middle).length() * WGS84_A) / 3000.0).clamp(0.0, 1.0);
    let photo = |at: DVec3, _: u8| ([0.6, 0.3, 0.2], share(at));
    let view = turned(FIRST[1] - 0.5, FIRST[0] + 0.5, 40_000.0, [20.0, -90.0, 0.0, 45.0], SIZE);
    let looks = studio.looks(&view, 100.0);
    let shots = studio.shots(&view, |engine| Photos::new(engine, 112, 5..14, Some((middle, 9000.0 / WGS84_A)), photo));
    shots.with.save("a photo ends");
    let mut counts = [0; 3];
    for (at, (look, place)) in looks.iter().enumerate() {
        let (x, y) = (at as u32 % SIZE.0, at as u32 / SIZE.0);
        assert_eq!(look.seen, Seen::Land);
        let there = share(*place);
        let far = (*place - middle).length() * WGS84_A;
        // (On a slope that is seen from the side a cell may be 1.2 km wide.)
        if far > 10_500.0 {
            assert_eq!(shots.with.at(x, y), shots.without.at(x, y), "pixel {x} {y} is {far} m away");
            counts[0] += 1;
            continue;
        }
        let Some(seen) = shots.seen(x, y) else { continue };
        for c in 0..3 {
            let bare = f64::from(shots.without.at(x, y)[c]) / f64::from(shots.grey.at(x, y)[c]) * GREY;
            let right = bare * (1.0 - there) + [0.6, 0.3, 0.2][c] * there;
            // (A pixel is 330 m wide, and with it changes by a ninth how much it counts. The mountains are 5 km high, and lean out.)
            assert!(
                (seen[c] - right).abs() < 0.12 * (bare - [0.6, 0.3, 0.2][c]).abs() + 0.006,
                "pixel {x} {y}: {seen:?}, colour {c} should be {right}"
            );
        }
        counts[if there == 1.0 { 2 } else { 1 }] += 1;
    }
    println!("{counts:?} pixels without, with some and with all of it");
    assert!(counts.iter().all(|count| *count > 700), "{counts:?}");
    let view = turned(FIRST[1] - 0.5, FIRST[0] + 0.5, 1.9e6, [20.0, -90.0, 0.0, 45.0], SIZE);
    let shots = studio.shots(&view, |engine| Photos::new(engine, 112, 5..14, Some((middle, 9000.0 / WGS84_A)), photo));
    assert!(shots.with.rgba == shots.without.rgba, "there is something of a photo that nobody can show");
}

/// While a tile is on its way the coarser one is shown that is there. And where there is none at all the ground is as it is without photos.
#[test]
fn e2e_a_photo_that_is_not_there_yet_is_shown_coarser() {
    let _gpu = gpu_lock();
    let mut studio = Studio::new(&degree_of_mountains(FIRST));
    let view = turned(FIRST[1] - 0.5, FIRST[0] + 0.5, 8_000.0, [0.0, -80.0, 0.0, 15.0], SIZE);
    let grey = |_: DVec3, _: u8| ([GREY; 3], 1.0);
    let (grey, _) = studio.picture(&view, PHOTOS, |engine| Photos::new(engine, 6, 0..1, None, grey));
    studio.engine.set_ground(None).unwrap();
    let mut photos = Photos::new(&mut studio.engine, 112, 7..14, None, by_level);
    studio.engine.set_ground(Some(&studio.surface)).unwrap();
    photos.choice.look(&view);
    photos.tell(&mut studio.engine);
    let nothing = shoot(&mut studio.engine, &view, &studio.ground, PHOTOS);
    let without = shoot(&mut studio.engine, &view, &studio.ground, Features::GROUND);
    assert!(nothing.rgba == without.rgba, "nothing is there, and something is shown");
    for level in 5..=11 {
        photos.bring_up_to(&mut studio.engine, &view, level);
        let shot = shoot(&mut studio.engine, &view, &studio.ground, PHOTOS);
        if level < 7 {
            assert!(shot.rgba == without.rgba, "level {level} has no cells");
            continue;
        }
        for (x, y) in (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x, y))) {
            let seen = f64::from(shot.at(x, y)[0]) / f64::from(grey.at(x, y)[0]) * GREY / 0.05;
            assert!((seen - f64::from(level)).abs() < 0.12, "pixel {x} {y}: level {seen} and not {level}");
        }
    }
}

/// Where a face of the cube ends there is no line, and nothing is upside down on any of the six: the same waves go on over every edge and every corner.
#[test]
fn e2e_photos_go_on_over_the_edges_of_the_cube() {
    let _gpu = gpu_lock();
    let mut studio = Studio::new(&degree_of_mountains(FIRST));
    let mut faces = [0; 6];
    // Land beside an edge or a corner: Arabia, Iraq, Siberia, Kansas, Mexico, Chile, Antarctica, Australia, and the middle of Africa and of Asia.
    for (n, (lat, lon)) in [
        (25.0, 45.0),
        (35.26, 45.0),
        (45.0, 90.0),
        (45.0, 0.5),
        (35.2, -106.0),
        (24.0, -102.0),
        (-28.0, -68.0),
        (-80.0, 60.0),
        (-25.0, 134.9),
        (22.0, 10.0),
        (34.0, 90.0),
        (50.0, 90.0),
    ]
    .into_iter()
    .enumerate()
    {
        let view = turned(lat, lon, 4e5, [30.0 * n as f64, -90.0, 0.0, 40.0], SIZE);
        let looks = studio.looks(&view, 400.0);
        let photo = waves(n as u64 + 50, 40.0 * 2912.0 / WGS84_A);
        let shots = studio.shots(&view, |engine| Photos::new(engine, 112, 0..12, None, |at, _| (photo(at), 1.0)));
        for (at, (look, place)) in looks.iter().enumerate() {
            let (x, y) = (at as u32 % SIZE.0, at as u32 / SIZE.0);
            let Some(seen) = shots.seen(x, y).filter(|_| look.seen == Seen::Land) else { continue };
            let right = photo(*place);
            // (A pixel is 2.9 km wide, and the ground up to 6 km high. From straight above that hardly moves anything.)
            assert!((0..3).all(|c| (seen[c] - right[c]).abs() < 0.05), "{lat} {lon}, pixel {x} {y}: {seen:?} and not {right:?}");
            faces[usize::from(face_of(*place))] += 1;
        }
    }
    println!("{faces:?} pixels on each face");
    assert!(faces.iter().all(|count| *count > 3000), "{faces:?}");
}

/// Photos lie on the ground. On the sea around it there are none, whatever they show there.
#[test]
fn e2e_there_are_no_photos_on_the_sea() {
    let _gpu = gpu_lock();
    let mut studio = Studio::new(&degree_of_mountains(FIRST));
    let white = |_: DVec3, _: u8| ([1.0; 3], 1.0);
    let view = turned(43.3, 7.5, 1e5, [0.0, -60.0, 0.0, 60.0], SIZE);
    let looks = studio.looks(&view, 200.0);
    let shots = studio.shots(&view, |engine| Photos::new(engine, 112, 0..12, None, white));
    let is_sea = |at: usize| looks[at].0.seen == Seen::Sea;
    let wide = SIZE.0 as usize;
    let (mut sea, mut land) = (0, 0);
    for at in (0..looks.len()).filter(|at| at % wide > 0 && at % wide < wide - 1 && *at > wide && at + wide < looks.len()) {
        let same = shots.with.rgba[at] == shots.without.rgba[at];
        let all = [at, at - 1, at + 1, at - wide, at + wide];
        if all.iter().all(|at| is_sea(*at)) {
            assert!(same, "pixel {at} of the sea has something of a photo");
            sea += 1;
        } else if all.iter().all(|at| looks[*at].0.seen == Seen::Land) {
            assert!(!same, "pixel {at} of the land has nothing of a photo");
            land += 1;
        }
    }
    assert!(sea > 2000 && land > 2000, "{sea} of the sea, {land} of the land");
}
