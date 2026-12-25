//! What a picture with buildings has to look like. It judges `atlas_houses`, the engine's way to draw them, and
//! `shaders/house.*`.
//!
//! Where there is a wall or a roof `eye.rs` says, which knows nothing of triangles, and what the Earth hides says a ray
//! that meets the ellipsoid. A pixel has four samples, and each of them shows what a ray through it meets, or what is
//! there without any building. Around each ray there are
//! others: the corners of a triangle are only so close to their places ([`BESIDE`], [`HALF_A_STEP`]). If one of
//! them meets something else, a sample may show either.
//!
//! What light comes from there is worked out in `f64`. The light on a surface is that of `atlas_houses::light`, which
//! `tests/street.rs` holds against the sky and the sun of the tests. What the air does to it on its way is
//! added up in small steps, with the atmosphere of the tests. Which way a surface looks is known to a mesh only so
//! well ([`TURNED`]). So there is a least and a most of each colour. Both go through the curve of the output,
//! and a pixel has to show the mean of what its samples do.

use crate::Rng;
use crate::atmosphere_reference::{EARTH, Quadrature, henyey_greenstein, in_shadow, pixel_dir, rayleigh_phase, sun_transmittance};
use crate::buildings::{LIMIT, Metres, NOTICE, read, round, winged};
use crate::eye::{Kind, Seen, Town, What};
use crate::land::from;
use crate::osm::Map;
use crate::reference::{bt709_to_bt2020, pq_oetf, srgb_oetf, tonemap_aces};
use atlas_assembler::buildings::write;
use atlas_engine::{Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_gate::buildings::{File, Room};
use atlas_geo::{Geodetic, Place, Plane, ecef_to_geodetic, geodetic_to_ecef, ray_ellipsoid, surface_normal};
use atlas_houses::light::{Color, Light};
use atlas_houses::{Houses, Maker, Meshes, ROOF_ALBEDO, WALL_ALBEDO};
use atlas_math::DVec3;
use std::f64::consts::{PI, SQRT_2};
use std::sync::Mutex;

/// Where in a pixel its four samples are (Vulkan's `standardSampleLocations`).
pub const SAMPLES: [(f64, f64); 4] = [(0.375, 0.125), (0.875, 0.375), (0.125, 0.625), (0.625, 0.875)];
/// So far a corner may be beside its place, in pixels, across and down: half a step of the GPU's grid, of which
/// a pixel has 16 at least (`subPixelPrecisionBits`), and what is lost by 32 bits in a tile of 600 m,
/// 0.15 mm, from 10 m away.
pub const BESIDE: f64 = 0.5 / 16.0 + 0.015;
/// Buildings stand on whole steps of 1/32 m: up to half of one above or below the ellipsoid.
pub const HALF_A_STEP: f64 = 0.5 / 32.0;
/// And so many degrees a surface may look another way than the face that it is a part of: a wall or a flat roof, a
/// slope, a curved roof (`e2e_a_mesh_is_where_an_eye_sees_the_house`). On a curved one the program goes from corner to corner
/// as [`Seen::full`] does.
pub const TURNED: [f64; 3] = [0.7, 2.0, 4.0];
/// The program takes the light in the air for the same all the way, and works out at the corners what comes from
/// there: so far that may be off, as a part of it. (`tests/street.rs` says how far it is.)
pub const HAZE: f64 = 0.04;

/// Some buildings in a light, and who looks at them.
pub struct Street<'a> {
    town: &'a Town,
    view: &'a View,
    output: OutputMode,
    /// On surfaces.
    pub light: Light,
    /// And in the air, if there is some: so much every [`Self::HIGH`] metres from the ground on.
    air: Vec<Color>,
    /// The driver decides beside each sample which surface is the closest one there: on the other side of the pixel's middle.
    /// (SwiftShader does, as `crates/atlas_gpu/tests/depth.rs` finds out.)
    is_turned: bool,
}

/// The least and the most of red, green and blue.
type Range = [[f64; 2]; 3];

/// What a sample may show.
#[derive(Clone, Copy, Default)]
struct Sample {
    /// What is there without any building.
    free: bool,
    building: Option<Range>,
}

/// What came out of a picture.
#[derive(Debug, Default)]
pub struct Verdict {
    /// So many pixels show no building at all, only buildings, or some of both.
    pub free: usize,
    pub full: usize,
    pub mixed: usize,
    /// How far apart the least and the most are that a pixel may show, on average, in steps of the output (of 255 if
    /// it has none).
    pub play: f64,
    /// The farthest that a pixel is outside of that, in the same steps.
    pub worst: f64,
    /// Those that show what they may not, and what: where they are, what is there, the least and the most.
    pub wrong: Vec<((u32, u32), [f64; 3], Range)>,
}

/// Of some numbers the least and the most.
fn both(range: [f64; 2], x: f64) -> [f64; 2] {
    [range[0].min(x), range[1].max(x)]
}

impl<'a> Street<'a> {
    const HIGH: f64 = 100.0;

    /// `moon`: as [`Light::of`] wants it.
    pub fn new(town: &'a Town, view: &'a View, moon: Option<(DVec3, f64)>, features: Features, output: OutputMode) -> Self {
        let is_turned = false;
        let light = Light::of(view, moon, features);
        let eye = ecef_to_geodetic(view.camera.pos);
        // Of the sun, or of the Moon if it is that one's light.
        let strong = f64::from(view.sun_illuminance) * moon.filter(|(way, _)| *way == light.from).map_or(1.0, |(_, share)| share);
        let at = |height: f64| {
            let place = geodetic_to_ecef(Geodetic { height: height.max(1.0), ..eye });
            if in_shadow(place, light.from) {
                [0.0; 3]
            } else {
                sun_transmittance(&EARTH, place, light.from, Quadrature::DEFAULT).map(|part| part * strong)
            }
        };
        let most = (eye.height.max(200.0) / Self::HIGH).ceil() as u32 + 1;
        let air =
            if features.contains(Features::ATMOSPHERE) { (0..=most).map(|i| at(f64::from(i) * Self::HIGH)).collect() } else { vec![] };
        Self { town, view, output, light, air, is_turned }
    }

    /// The same for a picture that this device has drawn.
    pub fn drawn_by(self, name: &str) -> Self {
        Self { is_turned: name.starts_with("SwiftShader"), ..self }
    }

    /// What a sample may show whose ray goes this `way`, up to the ground. It is one thing, but for a driver that looks
    /// `beside`: at the ray on the other side of the pixel's middle.
    fn closest(&self, from: DVec3, [way, beside]: [DVec3; 2], ground: f64) -> Vec<Seen> {
        if !self.is_turned {
            return self.town.seen(from, way).filter(|seen| seen.far < ground).into_iter().collect();
        }
        // The plane of each of them goes on to there. How deep it is in the picture is one over how far ahead, and on a
        // plane that changes evenly from pixel to pixel. (What is no longer ahead at all is behind the globe.)
        let camera = &self.view.camera;
        let pixels = f64::from(self.view.height) / 2.0 / (camera.fov_y / 2.0).tan();
        let deep = |seen: &Seen| {
            let above = seen.looks.dot(way) * seen.far;
            let [here, there] = [way, beside].map(|way| seen.looks.dot(way) / above / way.dot(camera.forward()));
            // But a wall that is seen from its side may be as narrow in the picture as its corners are off. Then it goes on much
            // faster, or slower: by as much as it is narrower, or wider, than it should be.
            let Some([a, b]) = self.town.ends(seen, from, way) else { return [there; 2] };
            let (wide, off) = ((1.0 / a - 1.0 / b).abs() * above.abs() * pixels, 2.0 * SQRT_2 * BESIDE);
            let ends = [wide + off, (wide - off).max(1e-9)].map(|drawn| here + (there - here) * wide / drawn);
            [ends[0].min(ends[1]), ends[0].max(ends[1])]
        };
        let all: Vec<_> =
            self.town.all_seen(from, way).into_iter().filter(|seen| seen.far < ground).map(|seen| (deep(&seen), seen)).collect();
        let closest = all.iter().map(|([least, _], _)| *least).fold(0.0, f64::max);
        all.into_iter().filter(|([_, most], _)| *most > 0.0 && *most >= closest).map(|(_, seen)| seen).collect()
    }

    /// How much of the light from so far away arrives, and how much the air adds on the way.
    pub fn through_air(&self, from: DVec3, way: DVec3, far: f64) -> (Color, Color) {
        let (mut clear, mut haze) = ([1.0; 3], [0.0; 3]);
        if self.air.is_empty() {
            return (clear, haze);
        }
        let parts = (far / 100.0).ceil().clamp(4.0, 50.0);
        let mu = way.dot(self.light.from);
        let phases = [
            EARTH.rayleigh_scattering.map(|beta| beta * rayleigh_phase(mu)),
            [EARTH.mie_scattering * henyey_greenstein(EARTH.mie_g, mu); 3],
        ];
        for i in 0..parts as u32 {
            let height = ecef_to_geodetic(from + way * (far * (f64::from(i) + 0.5) / parts)).height.max(0.0);
            let dense = EARTH.density(height);
            let lost = EARTH.transmittance(dense.map(|dense| dense * far / parts));
            let (below, part) = ((height / Self::HIGH) as usize, height / Self::HIGH % 1.0);
            for c in 0..3 {
                let light = self.air[below][c] * (1.0 - part) + self.air[(below + 1).min(self.air.len() - 1)][c] * part;
                let sent = dense[0] * phases[0][c] + dense[1] * phases[1][c];
                haze[c] += clear[c] * lost[c].sqrt() * light * sent * far / parts;
                clear[c] *= lost[c];
            }
        }
        (clear, haze)
    }

    /// What the output shows for some light.
    fn shown(&self, light: Color) -> Color {
        match self.output {
            OutputMode::LinearHdr => light,
            OutputMode::SdrSrgb | OutputMode::SdrSrgb10 => light.map(|x| srgb_oetf(tonemap_aces(x))),
            OutputMode::Hdr10Pq => bt709_to_bt2020(light).map(|x| pq_oetf((x * 203.0 / 10_000.0).clamp(0.0, 1.0))),
        }
    }

    /// The least and the most of what somebody sees of it. (More light never makes any number of an output smaller.)
    fn looks(&self, seen: &Seen, from: DVec3, way: DVec3) -> Range {
        let place = ecef_to_geodetic(from + way * seen.far);
        let up = surface_normal(place.lat, place.lon);
        let turned = TURNED[seen.kind as usize].to_radians();
        // The cosine of the angle to some direction, if that angle may be a little smaller or larger.
        let falls = |to: DVec3| {
            let angle = seen.looks.dot(to).clamp(-1.0, 1.0).acos();
            [(angle + turned).min(PI).cos(), (angle - turned).max(0.0).cos()].map(|part| part * seen.full)
        };
        let light = &self.light;
        let flat = light.from - up * light.from.dot(up);
        let (level, high) = (flat.length(), light.from.dot(up).abs());
        let aside = falls(flat.normalize()).map(|part| part * level);
        // (The program takes what is a little below the horizon for as much above it.)
        let direct = falls(flat + up * high).map(|part| part.max(0.0));
        let high = falls(up);
        // What is steeper than 87 degrees counts as a wall, but for curved roofs.
        let kinds = match (seen.what, seen.kind) {
            (What::Roof, Kind::Curved) => [true, true],
            (What::Roof, _) => high.map(|up| up > 0.05),
            _ => [false, false],
        };
        let (clear, haze) = self.through_air(from, way, seen.far);
        let exposure = f64::from(self.view.exposure);
        let ends = [0, 1].map(|end| {
            core::array::from_fn(|c| {
                let product = |a: f64, b: [f64; 2]| if end == 0 { (a * b[0]).min(a * b[1]) } else { (a * b[0]).max(a * b[1]) };
                let gets = product(light.direct[c], direct) + light.all[c] + product(light.up[c], high) + product(light.side[c], aside);
                let albedo = kinds.map(|is_roof| if is_roof { ROOF_ALBEDO[c] } else { WALL_ALBEDO[c] });
                let own = gets * if end == 0 { albedo[0].min(albedo[1]) } else { albedo[0].max(albedo[1]) } / PI;
                let haze = haze[c] * (1.0 + HAZE * (2 * end) as f64 - HAZE);
                (own * clear[c] + haze) * exposure
            })
        });
        let [least, most] = ends.map(|light| self.shown(light));
        core::array::from_fn(|c| [least[c], most[c]])
    }

    /// What the sample at a place of the picture may show, by so many rays across and down.
    fn sample(&self, (x, y): (f64, f64), rays: u32) -> Sample {
        let eye = self.view.camera.pos;
        let g = ecef_to_geodetic(eye);
        let up = surface_normal(g.lat, g.lon);
        let mut sample = Sample::default();
        // As if the buildings stood a little higher, or lower.
        let heights = if rays > 1 { &[0.0, -HALF_A_STEP, HALF_A_STEP][..] } else { &[0.0] };
        for height in heights {
            let from = eye + up * *height;
            for i in 0..rays * rays {
                let off = |i: u32| if rays == 1 { 0.0 } else { BESIDE * (f64::from(2 * i) / f64::from(rays - 1) - 1.0) };
                let ways = [x, 2.0 * x.floor() + 1.0 - x].map(|x| pixel_dir(self.view, x + off(i % rays), y + off(i / rays)));
                let ground = ray_ellipsoid(from, ways[0]).map_or(f64::INFINITY, |(near, _)| if near > 0.0 { near } else { f64::INFINITY });
                let all = self.closest(from, ways, ground);
                sample.free |= all.is_empty();
                let mut add = |seen: &Seen, way: DVec3| {
                    let new = self.looks(seen, from, way);
                    let old = sample.building.unwrap_or(new);
                    sample.building = Some(core::array::from_fn(|c| both(both(old[c], new[c][0]), new[c][1])));
                };
                for seen in all {
                    add(&seen, ways[0]);
                    // The program runs once for all samples of a pixel that a triangle covers, in one place that is in both. On
                    // a curved roof that may look another way than the sample does.
                    for (right, down) in [(0.5, 0.5)].into_iter().chain(SAMPLES).filter(|_| seen.kind == Kind::Curved) {
                        let way = pixel_dir(self.view, x.floor() + right, y.floor() + down);
                        let is_same = |other: &Seen| (other.solid, other.kind) == (seen.solid, seen.kind);
                        self.town.seen(from, way).filter(is_same).iter().for_each(|other| add(other, way));
                    }
                }
            }
        }
        sample
    }

    /// What a pixel may show, by so many rays for each sample. `without`: what it shows if there are no buildings.
    /// `None`: just that.
    fn pixel(&self, (x, y): (u32, u32), without: [f64; 3], rays: u32) -> Option<(Range, [bool; 2])> {
        let samples = SAMPLES.map(|(right, down)| self.sample((f64::from(x) + right, f64::from(y) + down), rays));
        samples.iter().any(|sample| sample.building.is_some()).then(|| {
            let range = core::array::from_fn(|c| {
                let of = |sample: &Sample| match (sample.building, sample.free) {
                    (Some(range), true) => both(range[c], without[c]),
                    (Some(range), false) => range[c],
                    (None, _) => [without[c]; 2],
                };
                let four = samples.map(|sample| of(&sample));
                [0, 1].map(|end| four.iter().map(|range| range[end]).sum::<f64>() / 4.0)
            });
            (range, [samples.iter().any(|sample| sample.free), samples.iter().any(|sample| !sample.free)])
        })
    }

    /// Holds a picture against it. `with`: red, green and blue of all pixels, as the output's numbers from 0 to 1, or as
    /// light if it has no steps. `without`: the same without any building.
    pub fn judge(&self, with: &[[f64; 3]], without: &[[f64; 3]]) -> Verdict {
        let steps = f64::from(self.output.steps());
        // A number goes to the next step, and before that up to half a step to either side (dithering); the mean of
        // the four goes to a step, too. A float has steps of a thousandth, which is less than what the lighting may
        // be off anyway.
        let unit = if steps > 0.0 { steps } else { 255.0 };
        let off = |x: f64| if steps > 0.0 { 1.5 } else { unit * (2.0e-3 * x + 1.0e-4) };
        let outside = |shown: [f64; 3], range: Range| {
            let one = |c: usize| (range[c][0] - shown[c]).max(shown[c] - range[c][1]) * unit - off(shown[c]);
            one(0).max(one(1)).max(one(2))
        };
        let width = self.view.width;
        let rows = Mutex::new(0..self.view.height);
        let verdict = Mutex::new(Verdict { worst: f64::NEG_INFINITY, ..Verdict::default() });
        let work = || {
            while let Some(y) = { rows.lock().unwrap().next() } {
                for x in 0..width {
                    let i = (y * width + x) as usize;
                    let mut found = self.pixel((x, y), without[i], 2);
                    let mut far = found.map_or(0.0, |(range, _)| outside(with[i], range));
                    let is_wrong = |found: &Option<_>, far: f64| far > 0.0 || (found.is_none() && with[i] != without[i]);
                    if is_wrong(&found, far) {
                        // Something may be so narrow that all of these rays are beside it.
                        found = self.pixel((x, y), without[i], 24);
                        far = found.map_or(f64::INFINITY, |(range, _)| outside(with[i], range));
                    }
                    let mut all = verdict.lock().unwrap();
                    if is_wrong(&found, far) {
                        all.wrong.push(((x, y), with[i], found.map_or(without[i].map(|x| [x; 2]), |(range, _)| range)));
                    }
                    let Some((range, [some_free, some_built])) = found else {
                        all.free += 1;
                        continue;
                    };
                    all.worst = all.worst.max(far);
                    all.play += range.iter().map(|[least, most]| most - least).sum::<f64>() / 3.0 * unit;
                    *(if some_free { &mut all.mixed } else { &mut all.full }) += usize::from(some_built || some_free);
                }
            }
        };
        std::thread::scope(|scope| (0..std::thread::available_parallelism().map_or(4, |n| n.get())).for_each(|_| drop(scope.spawn(work))));
        let mut verdict = verdict.into_inner().unwrap();
        verdict.play /= (verdict.full + verdict.mixed).max(1) as f64;
        verdict
    }
}

/// Buildings out of a file, as a device has them (`atlas_houses`), and as somebody sees them.
pub struct Built {
    pub houses: Houses,
    pub meshes: Meshes,
    pub town: Town,
    /// Which tile of the file each of its solids is in.
    pub tiles: Vec<u32>,
}

/// The engine's own file of the buildings on a map.
pub fn file_of(map: &Map) -> Vec<u8> {
    write(&read(map).tiles, NOTICE).unwrap().file
}

/// All of what a file of buildings goes through: a map, its solids in tiles, the engine's own file, and what the gate
/// makes of that.
pub fn build(map: &Map) -> Built {
    let file = file_of(map);
    let file = File::new(&file, LIMIT).unwrap();
    let (mut maker, mut town, mut room) = (Maker::new(LIMIT), Town::default(), Room::of(&file.size));
    let mut tiles = Vec::new();
    for (number, (tile, mut solids)) in file.tiles().enumerate() {
        let (plane, steps) = (Plane::of(tile), file.steps(tile.level));
        let mut ground = 0.0;
        maker.tile(tile, steps);
        while let Some(next) = solids.next(&mut room).unwrap() {
            maker.add(&next.solid, next.joined).unwrap();
            if !next.joined {
                let [east, north] = next.solid.corners[0].map(|at| f64::from(at) / steps);
                ground = plane.ground(east, north).unwrap();
            }
            town.add(tile, ground, &next.solid);
            tiles.push(number as u32);
        }
    }
    let (houses, meshes) = maker.finish().expect("a building");
    Built { houses, meshes, town, tiles }
}

/// A village with roofs of all shapes on the coast of Norway, and a look at it from its south, 250 m away.
pub fn in_sight(size: (u32, u32)) -> (Built, View) {
    let [lat, lon] = [60.4, 5.3];
    let view = from(lat - 0.0022, lon, 60.0, [0.0, -12.0, 60.0], size);
    (build(&village(Place::from_degrees(lat, lon).unwrap(), 3)), view)
}

/// Adds what is seen of these buildings from there to a frame, whatever that shows. They have air and are dithered.
pub fn add_to(frame: &mut Frame, built: &Built, view: &View, output: OutputMode) {
    let mut near = Frame::new();
    let features = Features::ATMOSPHERE.with(Features::DITHER).with(Features::BUILDINGS);
    let scene = Scene { houses: Some(&built.houses), ..Scene::default() };
    build_frame_with(&mut near, view, &scene, &Settings { features, tier: 0, output }).unwrap();
    assert!(near.drawn_houses().iter().any(|house| house.curved), "no building with a curved roof is in sight");
    frame.houses = near.houses;
    near.drawn_houses().iter().for_each(|house| frame.push_house(*house).unwrap());
}

/// Roofs of 13 of the 16 shapes that there are, on 7 by 7 plots of 40 m around a place: houses with straight walls or
/// many corners, some around a yard, some on stilts, one of them a tower of 60 m. Between them there are streets.
pub fn village(around: Place, seed: u64) -> Map {
    const SHAPES: [&str; 15] = [
        "flat",
        "gabled",
        "hipped",
        "skillion",
        "dome",
        "gambrel",
        "flat",
        "round",
        "half-hipped",
        "pyramidal",
        "mansard",
        "onion",
        "flat",
        "saltbox",
        "side_hipped",
    ];
    let (mut rng, mut map, metres) = (Rng(seed), Map::default(), Metres::around(around));
    for plot in 0..49 {
        let middle = [plot % 7, plot / 7].map(|i| f64::from(i - 3) * 40.0);
        let (sin, cos) = [0.0, 0.0, 0.3, rng.range(0.0, 6.0)][plot as usize % 4].sin_cos();
        let mut rings = match plot % 5 {
            0 => vec![round(&mut rng, 7 + plot as u32 % 6, 9.0, 14.0)],
            1 => vec![round(&mut rng, 12, 12.0, 14.0), round(&mut rng, 5, 3.0, 5.0)],
            _ => vec![winged(&mut rng, 1 + plot as u32 % 3, |rng| rng.range(4.0, 8.0))],
        };
        // (A house with wings begins at its western end.)
        let west = rings[0].iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
        let east = rings[0].iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
        let place = |p: &[f64; 2]| {
            let x = p[0] - 0.5 * (west + east);
            metres.place([middle[0] + cos * x - sin * p[1], middle[1] + sin * x + cos * p[1]])
        };
        let ways: Vec<(i64, &str)> =
            rings.iter_mut().map(|ring| (map.ring(&ring.iter().map(place).collect::<Vec<_>>(), &[]), "")).collect();
        let height = if plot == 24 { 60.0 } else { rng.range(6.0, 25.0) };
        let [height, roof, bottom] = [height, 0.3 * height.min(12.0), if plot % 9 == 4 { 3.0 } else { 0.0 }].map(|m| format!("{m:.2}"));
        let shape = SHAPES[plot as usize % SHAPES.len()];
        let tags = [("type", "multipolygon"), ("building", "yes"), ("roof:shape", shape), ("height", &height)];
        map.relation(&ways, &[&tags[..], &[("roof:height", &roof), ("min_height", &bottom)]].concat());
    }
    map
}
