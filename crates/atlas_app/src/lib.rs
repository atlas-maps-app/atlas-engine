//! `atlas`: renders the globe, into a PNG or into a window to fly in, and
//! prints exactly what a frame cost. ([`main`] is the program for a terminal,
//! `activity` the one for Android.)
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod buildings;
mod cover;
mod fly;
/// What only some packages have, for its tests.
#[cfg(feature = "internet")]
pub use fly::internet;
#[cfg(feature = "debug")]
pub use fly::panel;
#[cfg(feature = "panel")]
pub use fly::sheet;
mod ground;
mod kp;
mod land;
mod live;
/// The lights of the package with internet, and nothing else of it, for a test.
#[cfg(all(feature = "internet", feature = "stand-in"))]
pub use live::{Lights, lights};
mod names;
mod numbers;
mod relief;
mod requests;
mod stars;
mod world;

use alloc::string::{String, ToString};
use alloc::{format, vec::Vec};
use atlas_camera::Camera;
use atlas_engine::{Engine, EngineConfig, Entry, GpuError, PixelLayout, Scene, Settings, SurfaceSource};
use atlas_frame::{Features, Frame, MAX_DENSITY, OutputMode, Sky, View, scale};
use atlas_geo::planets::{Light, planets};
use atlas_geo::stars::{Stars, to_ecef};
use atlas_geo::{Geodetic, moon::moon_ecef, sun::sun_direction_ecef};
use atlas_globe::MAX_TIER;
use atlas_math::{DQuat, DVec3};
use atlas_measure::{AllocScope, FrameStats};
use atlas_sys::{ExitCode, Instant, Path, eprint, eprintln, print, println};
use core::fmt::{Arguments, Display};
use core::time::Duration;

const USAGE: &str = "\
atlas - globe renderer

  --window               open a window and fly (keys are printed at the start)
  --out FILE.png         write the frame (sdr: 8 bits, sdr10: 16, hdr10: 16, PQ with cICP)
  --size WxH             target size                         [1280x720]
  --density N            lines and names are N times as large, for screens with N
                         small pixels where others have one
                                                       [1, a window: the display's]
  --output MODE          sdr | sdr10 | hdr10 | linear        [sdr]
                         (8 bits where a display does not offer the others)
  --lat DEG --lon DEG    camera position                     [20, 10]
  --alt METRES           height above the ellipsoid          [12000000]
  --heading DEG          clockwise from north                [0]
  --pitch DEG            up from the horizon, -90 = down     [-90]
  --roll DEG             bank clockwise                      [0]
  --fov DEG              vertical field of view              [45]
  --time UNIX_SECONDS    moment (of sun, Moon and all else in the sky) [now]
  --exposure X           linear exposure (a window adapts)   [1]
  --tier N               quality tier 0..3 (a window chooses) [2]
  --scale S | auto       draw the world at S times the width and height, 0.5 to 1,
                         and enlarge it; names stay sharp. From 0.9 on it is
                         drawn at 0.9, and at 1 as large as the picture. auto: a
                         window does so by itself while something moves, as far as
                         its GPU would be late for all pixels             [auto]
  --aurora KP            northern and southern lights, KP 0 (quiet) to 9 (storm)
                         (a window shows them where it is dark enough)   [3]
  --kp FILE              the same, as an answer of GFZ Potsdam has it that you have
                         fetched yourself (--requests says from where)
  --live kp              as strong as they are now: ask GFZ Potsdam for it, eight times a
                         day and never more than 24 times. Without this nobody is ever
                         asked for anything. So far on a Mac only
  --no-aurora            turn the aurora part off
  --land FILE            the land of the Earth                [land.mosaic, which
                         comes with the program]
  --lakes FILE           the lakes on it                      [lakes.mosaic, for the
                         program's own land only]
  --ice FILE             its glaciers, ice sheets and shelves [ice.mosaic, likewise]
  --rivers FILE          its rivers                          [rivers.strokes, likewise]
  --borders FILE         the borders between countries       [borders.strokes, likewise]
  --roads FILE           its roads. None come with the program: its document about
                         roads says how a file with them is made
  --world FILE           all of that but roads in one file, of which only what
                         is in view is read; not with one of the six above
  --names FILE           names of countries, seas and towns  [places.names, which
                         comes with the program]
  --letters FILE         the letters they are written with   [open_sans.letters, likewise]
  --no-names             turn the names off
  --stars FILE           the stars                           [stars.lights, likewise]
  --heights FILE         the heights of the ground, for light and shadow on it
                                                             [ground.heights, likewise]
  --cover FILE           what covers the ground: woods, fields, towns, as `xtask cover`
                         makes it. None comes with the program
  --photos FILE          --ground with photos on it from satellites and aeroplanes, as
                         `xtask photos` makes it of them. None come with the program
  --buildings FILE       buildings, as `xtask buildings` makes them of a map. None come
                         with the program
  --ground               a first try: the ground as a surface with real heights, out of
                         the file of --heights, with cells of 12.5 km. So far without
                         land, its lines and buildings on it. From above 2000 km all
                         is sea
  --finer FILE           finer ground for a part of it, as `xtask heights` makes it of a
                         map, and with that --ground. In a package that has one the name
                         is finer. More than once: of two for the same place the first
  --no-land              turn the land part off, and with it what is on it
  --no-lakes             turn the lakes part off
  --no-ice               turn the ice part off
  --no-rivers            turn the rivers part off
  --no-borders           turn the borders part off
  --no-roads             turn the roads part off
  --no-atmosphere        turn the atmosphere part off
  --no-air-table         work the air out anew for every pixel
  --no-aurora-image      work northern lights out anew for every pixel
  --no-graticule         turn the graticule part off
  --no-sun               turn the disc of the sun off
  --no-moon              turn the Moon off
  --no-planets           turn the planets off
  --no-stars             turn the stars off
  --no-relief            turn light and shadow on the ground off
  --no-dither            turn off the fine pattern that hides the steps of
                         8 and 10 bit colours
  --frames N             frames to render                    [1]
  --measure              print what the frames cost
  --present              present to a headless surface (the swapchain path)
                         instead of rendering offscreen; the surface sets the size
  --high-density         window: draw every pixel of a high-density display
  --script FILE          window: take the input from a file (for tests). It can
                         write files, too (`capture`): play your own only
  --requests             print every request that the program could ever send to
                         somebody, which it does with --live only
  --vulkan PATH          Vulkan loader or driver (else ATLAS_VK_LIB, else the
                         system's; inside an app bundle always the bundle's)
";

struct Args {
    out: Option<String>,
    width: u32,
    height: u32,
    density: Option<f32>,
    output: OutputMode,
    lat: f64,
    lon: f64,
    alt: f64,
    heading: f64,
    pitch: f64,
    roll: f64,
    fov: f64,
    time: Option<f64>,
    exposure: f32,
    /// The exposure was given; a window otherwise chooses by itself.
    exposure_given: bool,
    tier: u8,
    /// The tier was given, not left to the default.
    tier_given: bool,
    /// How large the world is drawn against the picture ([`Frame::scale`]). `None`: a window chooses, and all else
    /// has all pixels.
    scale: Option<f32>,
    features: Features,
    /// Geomagnetic activity, for the aurora.
    kp: f32,
    /// The file that has it, if it was not given as a number.
    kp_file: Option<String>,
    /// What was measured, and when, if it is out of that file.
    kp_from: Option<atlas_gate::Kp>,
    /// Somebody may be asked how strong it is now.
    live: bool,
    frames: u32,
    measure: bool,
    present: bool,
    window: bool,
    /// Nothing is drawn. The program says what it could ask for.
    requests: bool,
    high_density: bool,
    script: Option<String>,
    vulkan: Option<String>,
    /// The files with the land and with what is on it, if not those that come with the
    /// program.
    land: Option<String>,
    lakes: Option<String>,
    ice: Option<String>,
    rivers: Option<String>,
    borders: Option<String>,
    roads: Option<String>,
    world: Option<String>,
    /// And those with the names, and the letters for them.
    names: Option<String>,
    letters: Option<String>,
    /// And the one with the stars.
    stars: Option<String>,
    /// And the one with the heights of the ground.
    heights: Option<String>,
    /// The files with finer heights of parts of the Earth. None come with the program.
    finer: Vec<String>,
    /// The file with what covers the ground. None comes with the program.
    cover: Option<String>,
    /// The file with photos of the ground, likewise.
    photos: Option<String>,
    /// The file with buildings. None come with the program.
    buildings: Option<String>,
    /// The program's own file, and whether it is in an application bundle.
    program: Option<Path>,
    bundled: bool,
}

impl Args {
    /// The camera the options describe.
    fn camera(&self) -> Camera {
        Camera::from_geodetic(
            Geodetic::from_degrees(self.lat, self.lon, self.alt),
            self.heading.to_radians(),
            self.pitch.to_radians(),
            self.roll.to_radians(),
            self.fov.to_radians(),
        )
    }
}

/// Unix time now, seconds.
fn now() -> f64 {
    let now = atlas_sys::unix_time();
    // (A phone that is only played can sleep all the same.)
    #[cfg(feature = "stand-in")]
    let now = now + atlas_window::android::stand_in::slept();
    now
}

fn view_from(camera: Camera, (width, height): (u32, u32), density: f32, unix_time: f64, exposure: f32) -> View {
    View {
        camera,
        width,
        height,
        density,
        sun_dir: sun_direction_ecef(unix_time),
        // Scene unit: 1.0 = a white Lambertian surface lit head-on by the sun.
        sun_illuminance: core::f32::consts::PI,
        exposure,
    }
}

/// Where the Moon is at this time. What is off is not worked out.
fn moon_at(features: Features, unix_time: f64) -> Option<DVec3> {
    features.contains(Features::MOON).then(|| moon_ecef(unix_time))
}

/// The same for the planets: one set of them, or none.
fn planets_at(features: Features, unix_time: f64) -> Option<[Light; 5]> {
    features.contains(Features::PLANETS).then(|| planets(unix_time))
}

/// The same for the stars, and how the sky is turned.
fn stars_at(features: Features, stars: Option<&Stars>, unix_time: f64) -> Option<(&Stars, DQuat)> {
    stars.filter(|_| features.contains(Features::STARS)).map(|stars| (stars, to_ecef(unix_time)))
}

/// `alone`: nobody gave any options.
fn parse_args(mut it: impl Iterator<Item = String>, alone: bool) -> Result<Args, String> {
    let program = atlas_sys::program_file();
    let bundled = program.as_ref().is_some_and(|program| atlas_engine::in_bundle(program.as_bytes()));
    let mut a = Args {
        out: None,
        width: 1280,
        height: 720,
        density: None,
        output: OutputMode::SdrSrgb,
        lat: 20.0,
        lon: 10.0,
        alt: 12_000_000.0,
        heading: 0.0,
        pitch: -90.0,
        roll: 0.0,
        fov: 45.0,
        time: None,
        exposure: 1.0,
        exposure_given: false,
        tier: 2,
        tier_given: false,
        scale: None,
        features: [
            Features::AIR_TABLE,
            Features::AURORA_IMAGE,
            Features::SUN,
            Features::DITHER,
            Features::LAND,
            Features::LAKES,
            Features::ICE,
            Features::RIVERS,
            Features::BORDERS,
            Features::ROADS,
            Features::NAMES,
            Features::MOON,
            Features::PLANETS,
            Features::STARS,
            Features::RELIEF,
        ]
        .into_iter()
        .fold(Features::ALL, Features::with),
        kp: Sky::default().kp,
        kp_file: None,
        kp_from: None,
        live: false,
        frames: 1,
        measure: false,
        present: false,
        window: false,
        requests: false,
        high_density: false,
        script: None,
        // Inside an application bundle the bundle's own driver is the only
        // one: nothing in the environment can put another in its place.
        vulkan: if bundled { None } else { atlas_sys::variable(c"ATLAS_VK_LIB") },
        land: None,
        lakes: None,
        ice: None,
        rivers: None,
        borders: None,
        roads: None,
        world: None,
        names: None,
        letters: None,
        stars: None,
        heights: None,
        finer: Vec::new(),
        cover: None,
        photos: None,
        buildings: None,
        program,
        bundled,
    };
    // Started from the Finder there are no options: open the window.
    a.window = bundled && alone;
    let (mut no_aurora, mut ground) = (false, false);
    while let Some(flag) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        fn num<T: core::str::FromStr>(name: &str, v: String) -> Result<T, String> {
            v.parse().map_err(|_| format!("{name}: cannot parse '{v}'"))
        }
        // A number that makes sense. "nan" and "inf" are numbers to Rust, and a
        // picture seen from there never comes to rest.
        let mut real = |least: f64, most: f64| {
            let v = value(&flag)?;
            let x = numbers::real(&v).ok_or_else(|| format!("{flag}: cannot parse '{v}'"))?;
            if (least..=most).contains(&x) { Ok(x) } else { Err(format!("{flag} goes from {least} to {most}")) }
        };
        match flag.as_str() {
            "--out" => a.out = Some(value("--out")?),
            "--size" => {
                let v = value("--size")?;
                let (w, h) = v.split_once('x').ok_or("--size expects WxH")?;
                a.width = num("--size", w.to_string())?;
                a.height = num("--size", h.to_string())?;
                if a.width == 0 || a.height == 0 || a.width > 16384 || a.height > 16384 {
                    return Err("--size out of range".into());
                }
            }
            "--density" => a.density = Some(real(1.0, MAX_DENSITY.into())? as f32),
            "--output" => {
                a.output = match value("--output")?.as_str() {
                    "sdr" => OutputMode::SdrSrgb,
                    "sdr10" => OutputMode::SdrSrgb10,
                    "hdr10" => OutputMode::Hdr10Pq,
                    "linear" => OutputMode::LinearHdr,
                    other => return Err(format!("--output: unknown mode '{other}'")),
                }
            }
            "--lat" => a.lat = real(-90.0, 90.0)?,
            "--lon" => a.lon = real(-360.0, 360.0)?,
            "--alt" => a.alt = real(-10_000.0, 1.0e9)?,
            "--heading" => a.heading = real(-360.0, 360.0)?,
            "--pitch" => a.pitch = real(-90.0, 90.0)?,
            "--roll" => a.roll = real(-360.0, 360.0)?,
            "--fov" => a.fov = real(1.0, 170.0)?,
            "--time" => a.time = Some(real(-1.0e11, 1.0e11)?),
            "--exposure" => (a.exposure, a.exposure_given) = (real(1.0e-6, 1.0e9)? as f32, true),
            "--tier" => {
                (a.tier, a.tier_given) = (num("--tier", value("--tier")?)?, true);
                if a.tier > MAX_TIER {
                    return Err(format!("--tier goes from 0 to {MAX_TIER}"));
                }
            }
            "--scale" => {
                let v = value("--scale")?;
                let scale = numbers::real(&v).filter(|scale| (scale::SMALLEST.into()..=1.0).contains(scale));
                a.scale =
                    if v == "auto" { None } else { Some(scale.ok_or(format!("--scale: auto, or from {} to 1", scale::SMALLEST))? as f32) };
            }
            "--frames" => a.frames = num::<u32>("--frames", value("--frames")?)?.max(1),
            "--vulkan" if bundled => return Err("--vulkan: this copy of the program uses its own driver only".into()),
            "--vulkan" => a.vulkan = Some(value("--vulkan")?),
            "--aurora" => (a.kp, a.kp_file, a.features) = (real(0.0, 9.0)? as f32, None, a.features.with(Features::AURORA)),
            "--kp" => (a.kp_file, a.features) = (Some(value("--kp")?), a.features.with(Features::AURORA)),
            "--live" => {
                live::check(&value("--live")?)?;
                (a.live, a.features) = (true, a.features.with(Features::AURORA));
            }
            "--no-aurora" => no_aurora = true,
            "--land" => a.land = Some(value("--land")?),
            "--lakes" => a.lakes = Some(value("--lakes")?),
            "--ice" => a.ice = Some(value("--ice")?),
            "--rivers" => a.rivers = Some(value("--rivers")?),
            "--borders" => a.borders = Some(value("--borders")?),
            "--roads" => a.roads = Some(value("--roads")?),
            "--world" => a.world = Some(value("--world")?),
            "--names" => a.names = Some(value("--names")?),
            "--letters" => a.letters = Some(value("--letters")?),
            "--no-names" => a.features = a.features.without(Features::NAMES),
            "--stars" => a.stars = Some(value("--stars")?),
            "--heights" => a.heights = Some(value("--heights")?),
            "--cover" => (a.cover, a.features) = (Some(value("--cover")?), a.features.with(Features::COVER)),
            "--photos" => {
                // (There is nothing else that they could lie on.)
                (a.photos, a.features, ground) = (Some(value("--photos")?), a.features.with(Features::PHOTOS), true);
            }
            "--buildings" => (a.buildings, a.features) = (Some(value("--buildings")?), a.features.with(Features::BUILDINGS)),
            "--ground" => ground = true,
            "--finer" => {
                a.finer.push(value("--finer")?);
                ground = true;
            }
            "--no-land" => a.features = a.features.without(Features::LAND),
            "--no-lakes" => a.features = a.features.without(Features::LAKES),
            "--no-ice" => a.features = a.features.without(Features::ICE),
            "--no-rivers" => a.features = a.features.without(Features::RIVERS),
            "--no-borders" => a.features = a.features.without(Features::BORDERS),
            "--no-roads" => a.features = a.features.without(Features::ROADS),
            "--no-atmosphere" => a.features = a.features.without(Features::ATMOSPHERE),
            "--no-air-table" => a.features = a.features.without(Features::AIR_TABLE),
            "--no-aurora-image" => a.features = a.features.without(Features::AURORA_IMAGE),
            "--no-graticule" => a.features = a.features.without(Features::GRATICULE),
            "--no-sun" => a.features = a.features.without(Features::SUN),
            "--no-moon" => a.features = a.features.without(Features::MOON),
            "--no-planets" => a.features = a.features.without(Features::PLANETS),
            "--no-stars" => a.features = a.features.without(Features::STARS),
            "--no-relief" => a.features = a.features.without(Features::RELIEF),
            "--no-dither" => a.features = a.features.without(Features::DITHER),
            "--measure" => a.measure = true,
            "--requests" => a.requests = true,
            "--present" => a.present = true,
            "--window" => a.window = true,
            "--high-density" => a.high_density = true,
            "--script" => a.script = Some(value("--script")?),
            "--help" | "-h" => return Err(String::new()),
            other => return Err(format!("unknown option '{other}'")),
        }
    }
    // A window follows the light as eyes do, so that by night there is
    // something to see; a single picture has the exposure of the day.
    if a.window {
        a.features = a.features.with(Features::AURORA);
    }
    if no_aurora {
        a.features = a.features.without(Features::AURORA);
    }
    if ground {
        // Nothing lies on it yet, so nobody can have both.
        let on_it = [&a.land, &a.lakes, &a.ice, &a.rivers, &a.borders, &a.roads, &a.world, &a.buildings, &a.cover];
        if on_it.iter().any(|file| file.is_some()) {
            return Err("--ground has no land, no cover, no lines and no buildings on it yet: it does not go with a file of them".into());
        }
        a.features = a.features.with(Features::GROUND).without(Features::LAND);
    }
    if a.window && (a.out.is_some() || a.present || a.measure) {
        return Err("--window does not go with --out, --present or --measure".into());
    }
    if a.world.is_some() && [&a.land, &a.lakes, &a.ice, &a.rivers, &a.borders, &a.roads].iter().any(|file| file.is_some()) {
        return Err("--world does not go with --land, --lakes, --ice, --rivers, --borders or --roads".into());
    }
    if a.script.is_some() && !a.window {
        return Err("--script needs --window".into());
    }
    if a.out.is_some() && a.output == OutputMode::LinearHdr {
        return Err("--out cannot store linear float frames; use --output sdr, sdr10 or hdr10".into());
    }
    // It used to draw a picture then, and to throw it away without a word.
    if a.out.is_none() && !(a.measure || a.window || a.requests) {
        return Err("nothing to do: say --window, --out FILE.png or --measure".into());
    }
    Ok(a)
}

/// Whose work is in a picture, if somebody asks that to be said: the ground, and what covers it or the photos on it. (What covers the ground lies
/// on land, and a ground with a surface has none. So it is never more.)
fn whose<'a>(ground: Option<&'a ground::Given>, covering: Option<&'a cover::Covering>) -> [Option<&'a str>; 2] {
    let photos = ground.and_then(|it| it.photos.as_ref());
    let heights = ground.and_then(|it| it.notice.as_deref());
    [heights, photos.or(covering).map(cover::Covering::notice).filter(|notice| heights != Some(notice))]
}

/// With those in it, and with who has measured what is shown.
fn save_png(path: &str, engine: &Engine, whose: [Option<&str>; 2], measured: Option<&str>) -> Result<(), String> {
    let (w, h) = engine.size();
    let px = engine.pixels();
    let unsupported = |what: &str| format!("cannot store {what} as PNG");
    // Ten bits per channel packed in a u32; `red_shift` is where red starts.
    let ten_bit = |red_shift: u32| -> Vec<u16> {
        let widen = |v: u32| (((v & 0x3ff) << 6) | ((v & 0x3ff) >> 4)) as u16;
        px.chunks_exact(4)
            .flat_map(|p| {
                let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                [widen(v >> red_shift), widen(v >> 10), widen(v >> (20 - red_shift))]
            })
            .collect()
    };
    let mut png = match (engine.output(), engine.pixel_layout()) {
        (OutputMode::SdrSrgb, PixelLayout::Rgba8) => {
            let rgb: Vec<u8> = px.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
            atlas_png::encode_rgb8(w, h, &rgb)
        }
        (OutputMode::SdrSrgb, PixelLayout::Bgra8) => {
            let rgb: Vec<u8> = px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
            atlas_png::encode_rgb8(w, h, &rgb)
        }
        (output, layout @ (PixelLayout::Rgb10A2 | PixelLayout::Bgr10A2)) => {
            let rgb = ten_bit(if layout == PixelLayout::Rgb10A2 { 0 } else { 20 });
            let encode = if output == OutputMode::Hdr10Pq { atlas_png::encode_rgb16_pq } else { atlas_png::encode_rgb16 };
            encode(w, h, &rgb)
        }
        (output, layout) => return Err(unsupported(&format!("{output:?} frames stored as {layout:?}"))),
    };
    for notice in whose.into_iter().chain([measured]).flatten() {
        png = atlas_png::with_copyright(png, notice);
    }
    atlas_sys::write_file(&Path::from(path), &png).map_err(|e| e.to_string())
}

/// How long something took in every frame, in nanoseconds: the one in the middle, and, since what
/// people see is the picture that comes late, the slowest too. The first frame is not counted if
/// there are others: it may have to wait for what they find ready.
fn times(all: &mut [u64]) -> String {
    let counted = if all.len() > 1 { &mut all[1..] } else { all };
    counted.sort_unstable();
    let of_a_hundred = |n: usize| counted[(n * counted.len()).div_ceil(100) - 1];
    format!("{} ns (median; 99 of 100 within {}, the slowest {})", counted[counted.len() / 2], of_a_hundred(99), of_a_hundred(100))
}

/// The programs that had to be made for the GPU on the way, and what people saw of that.
#[derive(Clone, Copy, Default)]
struct Made {
    programs: u32,
    /// How long that took, in nanoseconds.
    time: u64,
    /// How long the longest picture was there, in nanoseconds.
    longest: u64,
}

impl Made {
    /// One more picture, and how long it took to come. If programs had to be made for it, that is most of
    /// what the processor did in the engine.
    fn count(&mut self, stats: &FrameStats, took: Duration) {
        if stats.pipelines_created > 0 {
            self.programs += stats.pipelines_created;
            self.time += stats.cpu_record_ns;
        }
        self.longest = self.longest.max(took.as_nanos() as u64);
    }
}

fn run(a: &Args) -> Result<(), String> {
    let config = EngineConfig {
        surface: a.present.then_some(SurfaceSource::HEADLESS),
        ..EngineConfig::offscreen(a.width, a.height, a.output, a.vulkan.as_deref())
    };
    let mut engine = Engine::new(&config).map_err(|e| e.to_string())?;
    // A surface has its own size and may not support the output asked for.
    let (width, height) = engine.size();
    let output = engine.output();
    if width == 0 || height == 0 {
        return Err("the surface has no area".into());
    }
    let time = a.time.unwrap_or_else(now);
    let mut lights = live::Lights::new(a);
    let sky = Sky { kp: lights.wait(a.features.contains(Features::AURORA), time, 0.0), seconds: time };
    // (As below, the first picture brings all of it along. Without land nobody opens the file.)
    let covers = a.cover.as_ref().filter(|_| a.features.contains(Features::LAND));
    let covering = cover::give(covers, u32::MAX, &mut engine)?;
    let mut earth = land::give(a, a.features, &mut engine)?;
    let mut names = names::give(a, a.features, &mut engine)?;
    let stars = stars::give(a, a.features, &mut engine)?;
    // (The first picture brings all of it along: nobody wants to see how it gets finer.)
    let relief = relief::give(a, a.features, u32::MAX, Duration::MAX, &mut engine)?.map_or(0, |_| engine.relief());
    let houses = buildings::give(a, a.features, &mut engine)?;
    let mut ground = ground::give(a, a.features, u32::MAX, &mut engine)?;
    // (What covers the land is not drawn where there is a ground with a surface, and photos lie on nothing else.)
    let photos = ground.as_mut().and_then(|it| it.photos.take());
    let has_photos = photos.is_some();
    let mut covering = photos.or(covering);
    ground::Given::carry(ground.as_ref(), names.as_mut());
    let mut camera = a.camera();
    camera.lift(&ground::Over { given: ground.as_ref(), size: (width, height) });
    if camera != a.camera() {
        say(format_args!("ground: that place is in it, or closer than 2 m. The picture is from 2 m above"));
    }
    let view = view_from(camera, (width, height), a.density.unwrap_or(1.0), time, a.exposure);
    let features = land::present(a.features, earth.as_ref());
    let features = if names.is_some() { features } else { features.without(Features::NAMES) };
    let features = if stars.is_some() { features } else { features.without(Features::STARS) };
    let features = if relief > 0 { features } else { features.without(Features::RELIEF) };
    let (moon, planets) = (moon_at(features, time), planets_at(features, time));
    let (names, planets, stars) = (names.as_ref(), planets.as_slice().as_flattened(), stars_at(features, stars.as_ref(), time));
    // (Its land is `earth`.)
    let scene = Scene {
        sky,
        land: None,
        names,
        houses: houses.as_ref(),
        ground: ground.as_ref().map(|it| &it.ground),
        moon,
        planets,
        stars,
        relief,
        cover: covering.is_some() && !has_photos,
        photos: has_photos,
        in_motion: false,
    };
    let mut settings = Settings { features: engine.parts(features, true), tier: a.tier, output };
    // The GPU's own clock is read only if somebody wants to know. Not every device has one.
    let timed = a.measure && engine.set_gpu_timing(true).map_err(|e| e.to_string())?;

    let mut frame = Frame::new();
    frame.scale = a.scale.unwrap_or(1.0);
    let mut first = FrameStats::default();
    let mut last = FrameStats::default();
    let mut gpu_ns = Vec::with_capacity(a.frames as usize);
    let mut wait_ns = Vec::with_capacity(a.frames as usize);
    let mut build_ns = Vec::with_capacity(a.frames as usize);
    let mut record_ns = Vec::with_capacity(a.frames as usize);
    let mut steady_allocs = 0u64;
    let mut presents = 0u32;
    let mut interval_ns = Vec::with_capacity(a.frames as usize);
    let mut made = Made::default();
    for i in 0..a.frames {
        if a.out.is_some() && i + 1 == a.frames && !engine.capture_next_frame() {
            return Err("this surface cannot be read back, so --out has nothing to store".into());
        }
        let scope = AllocScope::begin();
        let t = Instant::now();
        // (Nobody waits for a window here, and what is kept has to show all that there is.)
        if let Some(covering) = &mut covering {
            covering.bring(&mut engine, &view.of_the_world(frame.scale), true)?;
        }
        land::build(earth.as_mut(), &mut engine, &mut frame, &view, scene, &settings, true)?.map_err(|e| e.to_string())?;
        let built = t.elapsed().as_nanos() as u64;
        let mut drawn = engine.render(&frame);
        if let Some(why) = drawn.as_ref().err().filter(|_| engine.lacks_table()) {
            let features = engine.parts(settings.features, false);
            without_a_table(why, settings.features.without(features));
            settings.features = features;
            land::build(earth.as_mut(), &mut engine, &mut frame, &view, scene, &settings, true)?.map_err(|e| e.to_string())?;
            drawn = engine.render(&frame);
        }
        if drawn.as_ref().is_err_and(|why| draws_all_pixels(why, &mut frame)) {
            land::build(earth.as_mut(), &mut engine, &mut frame, &view, scene, &settings, true)?.map_err(|e| e.to_string())?;
            drawn = engine.render(&frame);
        }
        let mut stats = drawn.map_err(|e| e.to_string())?;
        stats.cpu_build_ns = built;
        stats.heap_allocs = scope.allocs();
        if i == 0 {
            first = stats;
        } else {
            steady_allocs += stats.heap_allocs;
        }
        last = stats;
        gpu_ns.extend(stats.gpu_ns);
        wait_ns.push(stats.gpu_wait_ns);
        build_ns.push(stats.cpu_build_ns);
        record_ns.push(stats.cpu_record_ns);
        let took = t.elapsed();
        interval_ns.push(took.as_nanos() as u64);
        made.count(&stats, took);
        presents += stats.presents;
    }

    if let Some(path) = &a.out {
        let measured = lights.whose();
        save_png(path, &engine, whose(ground.as_ref(), covering.as_ref()), measured.as_deref()).map_err(|e| format!("{path}: {e}"))?;
    }

    if a.measure {
        let mode = match output {
            OutputMode::SdrSrgb => "sdr",
            OutputMode::SdrSrgb10 => "sdr10",
            OutputMode::Hdr10Pq => "hdr10",
            OutputMode::LinearHdr => "linear",
        };
        let g = engine.gpu_stats();
        println!("device           {}", harmless(engine.device().name()));
        match engine.device().entry {
            Entry::Loader => println!("entered through  a Vulkan loader"),
            Entry::Driver { interface } => println!("entered through  the driver itself (interface version {interface})"),
        }
        if atlas_engine::CALL_TRACING {
            println!("call tracing     ON: every Vulkan command goes through a counter (a test build, not the shipping program)");
        }
        // (Where the ground has a surface no air comes out of a table.)
        let pieces = frame.pieces().len();
        let features = if pieces > 0 { settings.features.without(Features::AIR_TABLE) } else { settings.features };
        let on = |part| if features.contains(part) { "on" } else { "off" };
        println!(
            "frame            {}x{} {mode}, tier {}, atmosphere {}, graticule {}, aurora {}, sun {}, dithering {}, land {}, lakes {}, ice {}, rivers {}, borders {}, names {}, moon {}, planets {}, stars {}, relief {}, ground {}, buildings {}, air table {}, aurora image {}, cover {}, photos {}, roads {}",
            width,
            height,
            settings.tier,
            on(Features::ATMOSPHERE),
            on(Features::GRATICULE),
            on(Features::AURORA),
            on(Features::SUN),
            on(Features::DITHER),
            on(Features::LAND),
            // On nothing there is nothing.
            on(Features::LAND.with(Features::LAKES)),
            on(Features::LAND.with(Features::ICE)),
            on(Features::LAND.with(Features::RIVERS)),
            on(Features::LAND.with(Features::BORDERS)),
            on(Features::NAMES),
            on(Features::MOON),
            on(Features::PLANETS),
            on(Features::STARS),
            on(Features::RELIEF),
            if pieces > 0 { "on" } else { "off" },
            on(Features::BUILDINGS),
            on(Features::ATMOSPHERE.with(Features::AIR_TABLE)),
            on(Features::AURORA.with(Features::AURORA_IMAGE)),
            on(Features::LAND.with(Features::COVER)),
            if frame.photos { "on" } else { "off" },
            on(Features::LAND.with(Features::ROADS)),
        );
        if let Some([width, height]) = frame.world {
            println!("world            {width}x{height}, enlarged");
        }
        if let Some(kp) = a.kp_from.filter(|_| !a.live && features.contains(Features::AURORA)) {
            println!("kp               {}", kp::from(kp));
        }
        if let Some(line) = lights.line() {
            println!("live kp          {line}");
        }
        println!("frames           {}", a.frames);
        println!("first frame      {} ns, not counted below if there are others", interval_ns[0]);
        let blocked = if engine.swapchain().is_some() {
            ", wall clock: a slot, the next image, present"
        } else {
            ", wall clock: handed over to finished, with the copy back"
        };
        let clocks = [
            ("frame interval", &mut interval_ns, ", build to return"),
            ("cpu build     ", &mut build_ns, ""),
            ("cpu record    ", &mut record_ns, ""),
            ("gpu at work   ", &mut gpu_ns, ", by its own clock"),
            ("waited for it ", &mut wait_ns, blocked),
        ];
        for (name, ns, what) in clocks {
            match ns.len() {
                // On a surface a frame's time comes with the second one after it.
                0 if timed && engine.swapchain().is_some() && a.frames < 3 => println!("{name}   not known yet (--frames 3 or more)"),
                0 => println!("{name}   no timer in this device"),
                _ => println!("{name}   {}{what}", times(ns)),
            }
        }
        if atlas_measure::heap_tracking_active() {
            println!("heap allocs      first frame {}, later frames {} total", first.heap_allocs, steady_allocs);
        } else {
            println!("heap allocs      (not tracked: built without the `measure` feature)");
        }
        println!("passes           {}", last.passes);
        println!("draw calls       {}", last.draw_calls);
        println!("vertices         {}", last.vertices);
        println!("pipeline binds   {}", last.pipeline_binds);
        println!("pipelines built  first frame {}, last frame {}", first.pipelines_created, last.pipelines_created);
        println!("programs made    {} in {} ns, longest picture {} ns", made.programs, made.time, made.longest);
        println!("push constants   {} bytes", last.push_constant_bytes);
        println!("uploads          first frame {}, last frame {} bytes", first.upload_bytes, last.upload_bytes);
        println!("shaded pixels    {}", last.shaded_pixels);
        if let Some(sc) = engine.swapchain() {
            println!("presents         {presents} of {} frames", a.frames);
            println!(
                "swapchain        {} images, {:?}, present mode {}, {} bytes (owned by the surface)",
                sc.images,
                engine.pixel_layout(),
                sc.present_mode,
                sc.bytes
            );
        }
        println!("readback         {} bytes", last.readback_bytes);
        println!("gpu memory       {} bytes in {} allocations ({} objects)", g.live_bytes, g.live_allocations, g.live_objects);
    }
    Ok(())
}

/// Says something to whoever started the program: in the terminal, or in the system's log where
/// there is none.
fn say(what: Arguments<'_>) {
    if !atlas_window::log(what) {
        println!("{what}");
    }
}

/// What somebody else may have thought up, as it can be shown: what would command the terminal, or
/// turn the direction of writing around so that a line reads as another, is left out, and seen to be.
fn harmless(text: &str) -> String {
    let turns = |c| matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    text.chars().map(|c| if c.is_control() || turns(c) { char::REPLACEMENT_CHARACTER } else { c }).collect()
}

/// Says what went wrong. A file's name or a line of a script may be in it.
fn complain(what: &str, why: &str) {
    let text = harmless(why);
    if !atlas_window::log_error(format_args!("{what}: {text}")) {
        eprintln!("{what}: {text}");
    }
}

/// The GPU could not make the table that the air comes out of, or the image that northern lights do. So there is neither now. What is on
/// then says [`Engine::parts`], and `gone` is what was on before.
fn without_a_table(why: &GpuError, gone: Features) {
    complain("no table of the air and no image of northern lights", &why.to_string());
    if gone.contains(Features::AURORA) {
        complain("no northern lights", "this GPU draws them wrongly without that image");
    }
}

/// Whether the GPU could not make what it takes to enlarge a smaller world. Then that is said, and the world is as large as the
/// picture whenever `frame` is built from now on. (Nobody but this knows what to do about it, whoever asked for the frame.)
fn draws_all_pixels(why: &GpuError, frame: &mut Frame) -> bool {
    let is_so = *why == GpuError::NoSmallerWorld;
    if is_so {
        complain("the world is not enlarged", "the GPU could not make what it needs");
        frame.scale = 1.0;
    }
    is_so
}

/// Says which program the GPU's driver makes now, and once it is there how long that took. If a driver
/// never comes back from one, this is the last that there is to read.
fn tells_of_a_program(what: &dyn Display, took: Option<Duration>) {
    match took {
        None => say(format_args!("makes a program: {what}")),
        Some(took) => say(format_args!("made in {} ms", took.as_millis())),
    }
}

/// The program on Android: always in a window. `options` are what somebody gave it from outside
/// (docs/parts/android.md).
#[cfg(any(target_os = "android", feature = "stand-in"))]
pub fn activity(options: &str) {
    /// The angle of view is that of the shorter side there. From this height the globe takes as
    /// much of it as it does on a desk.
    const USUAL: &str = "--window --fov 35 --alt 17000000";
    /// (On a desk that is for pictures without a window.)
    const MEASURE: &str = "--measure";
    #[cfg(feature = "debug")]
    ground::tell_of_the_package();
    let measure = options.split_whitespace().any(|option| option == MEASURE);
    let given = USUAL.split(' ').chain(options.split_whitespace().filter(|option| *option != MEASURE)).map(String::from);
    let ran = parse_args(given, false).and_then(|args| {
        let mut args = Args { measure, ..args };
        if args.requests {
            say(format_args!("{}", requests::all()));
            return Ok(());
        }
        kp::give(&mut args)?;
        fly::run(&args)
    });
    if let Err(why) = ran {
        complain("error", &why);
    }
}

/// The program for a terminal. (It stands alone. As a part of what starts it, it would not be compiled to be small.)
#[inline(never)]
pub fn main() -> ExitCode {
    let given = atlas_sys::args().and_then(|words| parse_args(words.iter().skip(1).cloned(), words.len() == 1));
    let mut args = match given {
        Ok(a) => a,
        // Somebody asked for the help, and may want to page through it.
        Err(msg) if msg.is_empty() => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(msg) => {
            complain("error", &msg);
            eprint!("\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if args.requests {
        println!("{}", requests::all());
        return ExitCode::SUCCESS;
    }
    let ran = kp::give(&mut args).and_then(|()| if args.window { fly::run(&args) } else { run(&args) });
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            complain("error", &msg);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::times;

    #[test]
    fn what_a_frame_took_is_said_with_the_slowest_ones() {
        // The first one is left out as long as there are others.
        assert_eq!(times(&mut [7]), "7 ns (median; 99 of 100 within 7, the slowest 7)");
        assert_eq!(times(&mut [900, 7]), "7 ns (median; 99 of 100 within 7, the slowest 7)");
        // Of a hundred, one may be slower than the second number, of two hundred two.
        let mut hundred: Vec<u64> = [5000].into_iter().chain((1..=100).rev()).collect();
        assert_eq!(times(&mut hundred), "51 ns (median; 99 of 100 within 99, the slowest 100)");
        let mut more: Vec<u64> = [5000].into_iter().chain((1..=200).rev()).collect();
        assert_eq!(times(&mut more), "101 ns (median; 99 of 100 within 198, the slowest 200)");
        // Of fewer the slowest is the one that is too slow.
        assert_eq!(times(&mut [5000, 30, 10, 20]), "20 ns (median; 99 of 100 within 30, the slowest 30)");
    }
}
