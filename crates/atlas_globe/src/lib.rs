//! Globe part: the WGS84 ellipsoid rendered exactly, per pixel, by ray
//! casting, with an optional graticule and atmosphere.
//!
//! This crate only *describes* the draw (one packet, 80 bytes of push
//! constants, 112 with the Moon, three vertices, no buffers; with
//! planets 128 bytes, and one more such packet for each that can be seen), and
//! what fills the images that it may read ([`air`], [`aurora`]). It
//! never touches the GPU; `atlas_engine` executes the packets.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod air;
pub mod aurora;
pub mod look;
pub mod moon;
pub mod points;
pub mod shaders_gen;

use atlas_frame::{DrawPacket, Features, Frame, FrameFull, Line, MAX_SPEC_WORDS, OutputMode, PipelineKey, Sky, View};
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use core::fmt;
use moon::{Moon, moonlight, pack_moonlight};

/// Shader identity used in [`PipelineKey::shader`].
pub const SHADER_ID: u16 = 1;
/// Size of the push-constant block shared by both stages.
pub const PUSH_BYTES: usize = 80;
/// What the Moon adds to it: 16 for its disc and 16 for its light.
pub const MOON_BYTES: usize = 32;
/// All of it, if there are points of light in the sky: 16 bytes for one, after those of the Moon.
pub const POINTS_BYTES: usize = 128;
/// Number of specialization constants (`constant_id` 0 to 15 and 18 to 24 in globe.frag, 0, 8, 14
/// to 18, 21 and 22 in globe.vert).
pub const SPEC_WORDS: usize = 26;

// Surface look until real data layers exist. Mirrors the constants in
// shaders/globe.frag, and the sea is in the f64 model of the atmosphere once more
// (tests/e2e/src/atmosphere_reference.rs). If they drift apart the tests of pictures fail, and one in
// tests/e2e/tests/rules.rs says which of them differ.
pub const ALBEDO: [f64; 3] = [0.020, 0.060, 0.140];
pub const LAND_ALBEDO: [f64; 3] = [0.130, 0.170, 0.070];
pub const ICE_ALBEDO: [f64; 3] = [0.700, 0.750, 0.800];
pub const ROCK_ALBEDO: [f64; 3] = [0.160, 0.163, 0.135];
pub const BORDER_COLOR: [f64; 3] = [0.900, 0.350, 0.100];
pub const ROAD_COLOR: [f64; 3] = [0.420, 0.400, 0.360];
pub const MOTORWAY_COLOR: [f64; 3] = [0.800, 0.560, 0.200];
pub const GRATICULE_COLOR: [f64; 3] = [0.90, 0.90, 0.90];
pub const GRATICULE_OPACITY: f64 = 0.6;
pub const GRATICULE_STEP_DEG: f64 = 10.0;
pub const GRATICULE_MAX_LAT_DEG: f64 = 85.0;
/// Top of the modelled atmosphere above the ellipsoid, metres.
pub const ATMOSPHERE_HEIGHT: f64 = 100_000.0;

/// Ray-march sample counts of the atmosphere, per quality tier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtmosphereTier {
    /// Samples along the view ray.
    pub view_steps: u8,
    /// Samples towards the sun, per view sample. 1: a formula, for the whole way at once.
    pub sun_steps: u8,
}

/// Tier 0 is the cheapest. In all of them a formula says how deep the air is towards the sun, once for
/// each of the samples along the view ray and once more for the sunlight that reaches the ground. How far
/// each tier is from the truth: `docs/parts/atmosphere.md`.
pub const ATMOSPHERE_TIERS: [AtmosphereTier; 4] = [
    AtmosphereTier { view_steps: 6, sun_steps: 1 },
    AtmosphereTier { view_steps: 10, sun_steps: 1 },
    AtmosphereTier { view_steps: 16, sun_steps: 1 },
    AtmosphereTier { view_steps: 40, sun_steps: 1 },
];
pub const MAX_TIER: u8 = (ATMOSPHERE_TIERS.len() - 1) as u8;

/// How much more a pixel with ground or air costs at each tier with these parts than at the first one, for whoever chooses a tier. It is
/// reckoned from instructions, which were counted in the programs, all sides of all branches (docs/parts/pace.md, "The phone"). A real GPU has
/// prices of its own. Where the air comes out of a table all tiers are one program. So they are where northern lights come out of an image, which
/// is so if the last picture had one ([`Frame::aurora`]). Where every pixel works out its own, that is from so far away that they take
/// up a tenth of the globe at the most; or there is no table, and they may be all over the picture.
pub fn tier_prices(features: Features, has_image: bool) -> [f32; MAX_TIER as usize + 1] {
    const GROUND: f32 = 371.0;
    const AIR: [f32; 4] = [1_231.0, 1_927.0, 2_971.0, 7_147.0];
    const AIR_OUT_OF_A_TABLE: f32 = 226.0;
    const LIGHTS: [f32; 4] = [5_500.0, 7_470.0, 10_430.0, 19_300.0];
    const LIGHTS_OUT_OF_AN_IMAGE: f32 = 1_136.0;
    let has = |part| features.contains(part);
    let has_table = has(Features::ATMOSPHERE.with(Features::AIR_TABLE));
    let prices: [f32; 4] = core::array::from_fn(|tier| {
        let air = if has_table { AIR_OUT_OF_A_TABLE } else { AIR[tier] };
        let lights = match (has_table, has_image) {
            (_, true) => LIGHTS_OUT_OF_AN_IMAGE,
            (true, false) => 0.1 * LIGHTS[tier],
            (false, false) => LIGHTS[tier],
        };
        GROUND + if has(Features::ATMOSPHERE) { air } else { 0.0 } + if has(Features::AURORA) { lights } else { 0.0 }
    });
    prices.map(|price| price / prices[0])
}

/// Samples along each stretch of the view ray inside the aurora's layer, per
/// quality tier.
pub const AURORA_TIERS: [u8; 4] = [4, 6, 9, 18];
/// The aurora's layer, metres above the ellipsoid.
pub const AURORA_LAYER: [f64; 2] = [80_000.0, 330_000.0];

/// The pipeline this configuration needs. Settings that cannot affect the
/// program are normalised away so they never cause a second pipeline.
pub fn pipeline_key(features: Features, tier: u8, output: OutputMode) -> PipelineKey {
    let atmosphere = features.contains(Features::ATMOSPHERE);
    // (Where the ground has a surface there is none yet: a table knows of the ellipsoid only.)
    let table = features.contains(Features::ATMOSPHERE.with(Features::AIR_TABLE)) && !features.contains(Features::GROUND);
    let t = ATMOSPHERE_TIERS[tier.min(MAX_TIER) as usize];
    let (view_steps, sun_steps) = if atmosphere && !table { (t.view_steps as u32, t.sun_steps as u32) } else { (1, 1) };
    let mut spec = [0u32; MAX_SPEC_WORDS];
    spec[0] = atmosphere as u32;
    spec[1] = features.contains(Features::GRATICULE) as u32;
    spec[2] = view_steps;
    spec[3] = sun_steps;
    spec[4] = output.encoding();
    let aurora = features.contains(Features::AURORA);
    spec[5] = aurora as u32;
    spec[6] = if aurora { AURORA_TIERS[tier.min(MAX_TIER) as usize] as u32 } else { 1 };
    let dither = features.contains(Features::DITHER) && output.steps() != 0;
    spec[7] = dither as u32;
    spec[8] = features.contains(Features::SUN) as u32;
    spec[9] = if dither { output.steps() } else { 1 };
    spec[LAND_WORD] = features.contains(Features::LAND) as u32;
    for (word, part) in
        [(ICE_WORD, Features::ICE), (RIVERS_WORD, Features::RIVERS), (BORDERS_WORD, Features::BORDERS), (ROADS_WORD, Features::ROADS)]
    {
        spec[word] = features.contains(Features::LAND.with(part)) as u32;
    }
    spec[MOON_WORD] = features.contains(Features::MOON) as u32;
    let stars = features.contains(Features::STARS);
    if stars || features.contains(Features::PLANETS) {
        spec[POINTS_WORD] = 1;
        spec[FAINTEST_WORD] = (look::unseen(output) as f32).to_bits();
        spec[STARS_WORD] = stars as u32;
    }
    spec[RELIEF_WORD] = features.contains(Features::RELIEF) as u32;
    spec[AIR_TABLE_WORD] = table as u32;
    spec[GROUND_WORD] = features.contains(Features::GROUND) as u32;
    spec[COVER_WORD] = features.contains(Features::LAND.with(Features::COVER)) as u32;
    spec[PHOTOS_WORD] = features.contains(Features::GROUND.with(Features::PHOTOS)) as u32;
    PipelineKey { shader: SHADER_ID, spec_len: SPEC_WORDS as u8, spec }
}

/// Largest sample counts a pipeline key may ask for with the atmosphere on.
/// They bound what the program's arithmetic is asked to do (a count of zero
/// divides by zero, a huge one is a negative `int`), not what a frame costs:
/// that is the tiers' job, and `pipeline_key` asks for nothing else. They are
/// this large because measuring the shader's model apart from its few samples
/// takes that many (`tests/e2e/tests/atmosphere_reference.rs`). With the
/// atmosphere off the two constants are not part of the program and may hold
/// anything.
pub const MAX_VIEW_STEPS: u32 = 8192;
pub const MAX_SUN_STEPS: u32 = 128;
/// The same for the aurora.
pub const MAX_AURORA_STEPS: u32 = 8192;

/// Whether `packet` is one the globe program can execute. The engine asks
/// before it compiles a pipeline or records a draw, because the driver
/// checks none of this: a boolean specialization constant must be 0 or 1,
/// and the program reads the whole push-constant block.
pub fn check_packet(packet: &DrawPacket) -> Result<(), &'static str> {
    if packet.key.shader != SHADER_ID {
        return Err("not a globe packet");
    }
    if packet.key.spec_len as usize != SPEC_WORDS {
        return Err("the globe program takes twenty-six specialization constants");
    }
    let [atmosphere, graticule, view_steps, sun_steps, encoding, aurora, aurora_steps, dither, sun, steps, others @ ..] = packet.key.spec;
    let [others @ .., faintest, stars, relief, _, roads, table, image, ground, cover, photos] = others;
    let switches = [atmosphere, graticule, aurora, dither, sun, stars, relief, roads, table, ground, cover, photos];
    if switches.iter().chain(&others).any(|switch| *switch > 1) {
        return Err("a globe feature constant is not a boolean");
    }
    if table > atmosphere {
        return Err("a table of the air without the air");
    }
    if ground == 1 && (table == 1 || packet.key.spec[LAND_WORD] == 1) {
        return Err("a ground with a surface has no table of the air yet, and no land on it");
    }
    if cover == 1 && !reads_land(&packet.key) {
        return Err("what covers the land without land");
    }
    if photos == 1 && ground == 0 {
        return Err("photos of the ground without a ground");
    }
    if atmosphere == 1 && !((1..=MAX_VIEW_STEPS).contains(&view_steps) && (1..=MAX_SUN_STEPS).contains(&sun_steps)) {
        return Err("globe atmosphere sample counts out of range");
    }
    if aurora == 1 && !(1..=MAX_AURORA_STEPS).contains(&aurora_steps) {
        return Err("globe aurora sample count out of range");
    }
    if !(image == 0 || image == aurora::READS && aurora == 0) {
        return Err("an aurora out of an image and another one");
    }
    if encoding > OutputMode::Hdr10Pq.encoding() {
        return Err("unknown output mode");
    }
    if dither == 1 && encoding == OutputMode::LinearHdr.encoding() {
        return Err("a float target has no steps to dither between");
    }
    if dither == 1 && !matches!(steps, 255 | 1023) {
        return Err("dithering is made for the steps of 8 and of 10 bits");
    }
    if draws_points(&packet.key) && !(1.0e-9..1.0).contains(&f32::from_bits(faintest)) {
        return Err("a point of light has to end where nobody sees it any more");
    }
    if reads_stars(&packet.key) && !draws_points(&packet.key) {
        return Err("stars are points of light");
    }
    let bytes = if draws_points(&packet.key) { POINTS_BYTES } else { PUSH_BYTES + MOON_BYTES * packet.key.spec[MOON_WORD] as usize };
    if packet.push_len as usize != bytes {
        return Err("the globe program reads exactly its push-constant block");
    }
    match (packet.first_vertex, packet.vertex_count) {
        (0, 3) => Ok(()),
        (3, count) if reads_stars(&packet.key) && count > 0 && count % 3 == 0 => Ok(()),
        _ => Err("the globe is one screen-covering triangle, and so is every point of light, but for its size"),
    }
}

/// Where the switches for land and what is on it are among the specialization constants.
const LAND_WORD: usize = 10;
const ICE_WORD: usize = 11;
const RIVERS_WORD: usize = 12;
const BORDERS_WORD: usize = 13;
/// The switches for the Moon, for points of light in the sky, and for stars among them.
const MOON_WORD: usize = 14;
const POINTS_WORD: usize = 15;
/// Where such a point ends: the light that this output does not show ([`look::unseen`]), as an `f32`.
const FAINTEST_WORD: usize = 16;
const STARS_WORD: usize = 17;
/// The switch for light and shadow on the ground, and half the number of texels along a face of the image
/// that they come from, as an `f32`.
const RELIEF_WORD: usize = 18;
pub const RELIEF_HALF_WORD: usize = 19;
/// The switch for roads.
const ROADS_WORD: usize = 20;
/// And that for the table of the air.
const AIR_TABLE_WORD: usize = 21;
/// And that for a ground with a surface.
const GROUND_WORD: usize = 23;
/// The switch for what covers the ground.
const COVER_WORD: usize = 24;
/// And that for photos of it.
const PHOTOS_WORD: usize = 25;
const _: () = assert!(MAX_SPEC_WORDS == SPEC_WORDS);

/// What a program draws, for people: whoever sends the log of a phone on which nothing works can say then what
/// its driver was given last.
pub struct InWords<'a>(pub &'a PipelineKey);

impl fmt::Display for InWords<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        /// What can be on or off, and where that is said.
        const PARTS: [(&str, usize); 16] = [
            ("aurora", 5),
            ("aurora out of an image", aurora::IMAGE_WORD),
            ("sun", 8),
            ("mountains", GROUND_WORD),
            ("land", LAND_WORD),
            ("ice", ICE_WORD),
            ("rivers", RIVERS_WORD),
            ("borders", BORDERS_WORD),
            ("roads", ROADS_WORD),
            ("what covers the ground", COVER_WORD),
            ("photos", PHOTOS_WORD),
            ("Moon", MOON_WORD),
            ("planets", POINTS_WORD),
            ("stars", STARS_WORD),
            ("relief", RELIEF_WORD),
            ("grid", 1),
        ];
        let spec = &self.0.spec;
        f.write_str("the globe, ")?;
        match ATMOSPHERE_TIERS.iter().position(|tier| [u32::from(tier.view_steps), u32::from(tier.sun_steps)] == spec[2..4]) {
            Some(tier) => write!(f, "quality {} of {}", tier + 1, ATMOSPHERE_TIERS.len())?,
            // (In every quality it is the same one.)
            None if spec[AIR_TABLE_WORD] == 1 => f.write_str("air out of a table")?,
            None => f.write_str("no air")?,
        }
        PARTS.into_iter().filter(|(_, word)| spec[*word] == 1).try_for_each(|(part, _)| write!(f, ", {part}"))
    }
}

/// Whether this program reads what there is on the ground in a pixel, which only a
/// frame with tiles of it says.
pub fn reads_land(key: &PipelineKey) -> bool {
    key.shader == SHADER_ID && key.spec[LAND_WORD] == 1
}

/// Whether it tells ice from the rest.
pub fn reads_ice(key: &PipelineKey) -> bool {
    key.shader == SHADER_ID && key.spec[ICE_WORD] == 1
}

/// Whether it draws points of light too ([`points::emit`]). Then a frame may have more packets of it,
/// and of all that they draw on a pixel the brightest has to remain.
pub fn draws_points(key: &PipelineKey) -> bool {
    key.shader == SHADER_ID && key.spec[POINTS_WORD] == 1
}

/// Whether it reads stars, of which the engine has to have some. Then a packet can draw them, as many
/// as a third of its vertices: the first ones of the engine's.
pub fn reads_stars(key: &PipelineKey) -> bool {
    key.shader == SHADER_ID && key.spec[STARS_WORD] == 1
}

/// Whether it reads the table of the air, which only a frame with [`Frame::air`] has filled.
pub fn reads_air_table(key: &PipelineKey) -> bool {
    key.shader == SHADER_ID && key.spec[AIR_TABLE_WORD] == 1
}

/// Whether it reads either of these: a table of the air, or an aurora out of an image.
pub fn reads_tables(key: &PipelineKey) -> bool {
    reads_air_table(key) || reads_aurora(key)
}

/// Whether the ground has a surface, and it reads how far away that is. Only a frame with pieces of it says so.
pub fn reads_ground(key: &PipelineKey) -> bool {
    key.shader == SHADER_ID && key.spec[GROUND_WORD] == 1
}

/// Whether it reads an aurora out of an image, which only a frame with [`Frame::aurora`] has
/// filled.
pub fn reads_aurora(key: &PipelineKey) -> bool {
    key.shader == SHADER_ID && key.spec[aurora::IMAGE_WORD] == aurora::READS
}

/// Which kinds of lines it shows. Only a frame with tiles of them says where there are any.
pub fn reads_lines(key: &PipelineKey, line: Line) -> bool {
    let word = match line {
        Line::Rivers => RIVERS_WORD,
        Line::Borders => BORDERS_WORD,
        Line::Roads => ROADS_WORD,
    };
    key.shader == SHADER_ID && key.spec[word] == 1
}

/// Whether the land has the colours of what covers it, out of tiles that the engine has to have some of.
pub fn reads_cover(key: &PipelineKey) -> bool {
    key.shader == SHADER_ID && key.spec[COVER_WORD] == 1
}

/// Whether the ground has the colours of photos, out of tiles likewise.
pub fn reads_photos(key: &PipelineKey) -> bool {
    key.shader == SHADER_ID && key.spec[PHOTOS_WORD] == 1
}

/// Whether it shows light and shadow on the ground, out of an image that the engine has to have.
pub fn reads_relief(key: &PipelineKey) -> bool {
    key.shader == SHADER_ID && key.spec[RELIEF_WORD] == 1
}

/// Whether it shows light and shadow on the ground out of an image that is so many cells wide
/// ([`Frame::relief`]), and with 0, whether it shows none.
pub fn has_relief_of(key: &PipelineKey, cells: u32) -> bool {
    let words = if key.shader == SHADER_ID { [key.spec[RELIEF_WORD], key.spec[RELIEF_HALF_WORD]] } else { [0; 2] };
    words == relief_words(cells)
}

fn relief_words(cells: u32) -> [u32; 2] {
    [(cells > 0) as u32, (0.5 * cells as f32).to_bits()]
}

/// `|o|² − 1` of a viewer who is far away from the Earth, `o` in units of its radius.
const FAR: f64 = 1.0;
/// Added to how far ahead a place is, so that it is more than [`FAR`] and says so.
const AHEAD: f64 = 2.0;

/// Packs the view into the shader's push-constant block.
///
/// This is the single place where the globe narrows `f64` to `f32` (but for the
/// Moon, `moon::Moon::pack` and `moon::pack_moonlight`, and for points of light,
/// `points::pack`). The camera is expressed
/// in "unit space" (ECEF scaled so the ellipsoid is the unit sphere) and the
/// cancellation-prone term `|o|² − 1` is computed here in `f64`, so the shader's
/// ray/ellipsoid intersection stays within a metre from the surface up to 1000 km
/// of altitude.
///
/// From higher up that puts the ground beside its place by more and more, 7 m at 10 000 km and 49 m at
/// 30 000 km at worst: the distance is what is left of two large numbers then. So from [`FAR`] on the
/// block holds another place, the one straight ahead that is nearest to the Earth's centre, and how
/// far ahead that is. Every ray starts out from there, and the globe is as exact as from close by,
/// whatever the distance is (measured, `docs/parts/globe.md`).
pub fn pack_push(view: &View) -> [f32; PUSH_BYTES / 4] {
    let cam = &view.camera;
    let to_unit = DVec3::new(1.0 / WGS84_A, 1.0 / WGS84_A, 1.0 / WGS84_B);
    // Directions: same scaling, times `a` to keep magnitudes near 1.
    let dir_scale = DVec3::new(1.0, 1.0, WGS84_A / WGS84_B);
    let o = cam.pos.mul_elem(to_unit);
    let f = cam.forward().mul_elem(dir_scale);
    let c = o.dot(o) - 1.0;
    let (o, c) = if c > FAR {
        // (If the centre is behind the viewer, nothing ahead is nearer to it than they are.)
        let ahead = (-o.dot(f) / f.dot(f)).max(0.0);
        (o + f * ahead, ahead + AHEAD)
    } else {
        (o, c)
    };
    let tan_y = (cam.fov_y * 0.5).tan();
    let tan_x = tan_y * view.width as f64 / view.height as f64;
    let r = cam.right().mul_elem(dir_scale) * tan_x;
    let u = cam.up().mul_elem(dir_scale) * tan_y;
    let pixel_angle = 2.0 * tan_y / view.height as f64;
    let s = view.sun_dir;
    [
        o.x as f32,
        o.y as f32,
        o.z as f32,
        c as f32,
        r.x as f32,
        r.y as f32,
        r.z as f32,
        view.exposure,
        u.x as f32,
        u.y as f32,
        u.z as f32,
        pixel_angle as f32,
        f.x as f32,
        f.y as f32,
        f.z as f32,
        0.0,
        s.x as f32,
        s.y as f32,
        s.z as f32,
        view.sun_illuminance,
    ]
}

/// Kp and time in the one float the block has left: Kp in tenths, times 1024,
/// plus the time in seconds modulo 1024. That leaves 1/128 s; the aurora's
/// pattern repeats after 1024 s, so nothing jumps when the time wraps.
pub fn pack_sky(sky: &Sky) -> f32 {
    let kp = if sky.kp.is_finite() { sky.kp.clamp(0.0, 9.0) } else { 0.0 };
    let seconds = if sky.seconds.is_finite() { sky.seconds.rem_euclid(1024.0) } else { 0.0 };
    // Rounded down to the resolution, so that 1023.999 does not become 1024.
    (f64::from(kp * 10.0).round() * 1024.0 + (seconds * 128.0).floor() / 128.0) as f32
}

/// Appends the globe to the frame: exactly one packet.
pub fn emit(frame: &mut Frame, view: &View, features: Features, tier: u8, output: OutputMode) -> Result<(), FrameFull> {
    emit_under(frame, view, &Sky::default(), features, tier, output)
}

/// [`emit`] under a given sky. Light and shadow on the ground are shown if the frame says out of which image
/// ([`Frame::relief`]).
pub fn emit_under(frame: &mut Frame, view: &View, sky: &Sky, features: Features, tier: u8, output: OutputMode) -> Result<(), FrameFull> {
    emit_with(frame, view, sky, None, features, tier, output)
}

/// [`emit_under`] a sky with a Moon: where its middle is, in ECEF metres
/// (`atlas_geo::moon`). Without one the part is off, whatever the features say.
pub fn emit_with(
    frame: &mut Frame,
    view: &View,
    sky: &Sky,
    moon: Option<DVec3>,
    features: Features,
    tier: u8,
    output: OutputMode,
) -> Result<(), FrameFull> {
    let moon = moon.filter(|_| features.contains(Features::MOON)).and_then(|place| Some((Moon::seen(view, place)?, place)));
    let mut packet = DrawPacket::EMPTY;
    packet.key = pipeline_key(if moon.is_some() { features } else { features.without(Features::MOON) }, tier, output);
    packet.key.spec[COVER_WORD] &= u32::from(frame.cover);
    packet.key.spec[PHOTOS_WORD] &= u32::from(frame.photos);
    let relief = relief_words(if features.contains(Features::RELIEF) { frame.relief } else { 0 });
    [packet.key.spec[RELIEF_WORD], packet.key.spec[RELIEF_HALF_WORD]] = relief;
    packet.vertex_count = 3;
    let table = reads_air_table(&packet.key);
    let numbers = air::pack(view.camera.pos, view.sun_dir);
    frame.air = table.then_some(numbers);
    let mut push = pack_push(view);
    frame.aurora = None;
    if features.contains(Features::AURORA) {
        push[SKY_WORD] = pack_sky(sky);
        // (They need no air for that, nor a table of it: how fine the image is goes by how far away the farthest are.)
        let always = features.contains(Features::AURORA_IMAGE_ALWAYS);
        let grid = if always { aurora::Grid::always(numbers[3], push[11]) } else { aurora::Grid::of(numbers[3], push[11], frame.share()) };
        if let Some(grid) = grid.filter(|_| features.contains(Features::AURORA_IMAGE)) {
            frame.aurora = Some(grid.draw([view.width, view.height], &push));
            packet.key = aurora::out_of_an_image(packet.key);
            push[SKY_WORD] = (1.0 / grid.pixels) as f32;
        }
    }
    packet.set_push_f32(&push);
    if let Some((moon, place)) = moon {
        let light = pack_moonlight(view, place, output);
        packet.add_push_f32(&moon.pack());
        packet.add_push_f32(&light);
        frame.moon_air = (table && light[3] > 0.0).then(|| air::pack(view.camera.pos, moonlight(view, place).0));
    }
    if draws_points(&packet.key) {
        // This one is the whole picture: it has no light, or that of the Moon, for its glare.
        let glare = moon.and_then(|(moon, _)| points::pack(view, &packet, &moon.light, true));
        packet.push_len = POINTS_BYTES as u8 - 16;
        packet.add_push_f32(&glare.unwrap_or_default());
    }
    frame.push(packet)
}

/// Where [`pack_sky`] goes in the push block: `cam_f.w`.
const SKY_WORD: usize = 15;

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_camera::Camera;

    fn view() -> View {
        View {
            camera: Camera::look_at(DVec3::new(3.0 * WGS84_A, 0.0, 0.0), DVec3::ZERO, DVec3::Z, 0.8),
            width: 640,
            height: 480,
            density: 1.0,
            sun_dir: DVec3::new(0.0, 1.0, 0.0),
            sun_illuminance: 20.0,
            exposure: 1.0,
        }
    }

    #[test]
    fn emits_exactly_one_packet_of_80_bytes() {
        let mut frame = Frame::new();
        emit(&mut frame, &view(), Features::ALL, 2, OutputMode::LinearHdr).unwrap();
        let p = frame.packets();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].push_len as usize, PUSH_BYTES);
        assert_eq!(p[0].vertex_count, 3);
        assert_eq!(frame.push_bytes(), 80);
    }

    #[test]
    fn key_ignores_settings_of_disabled_parts() {
        // With the atmosphere off, the tier cannot change the program.
        let a = pipeline_key(Features::GRATICULE, 0, OutputMode::SdrSrgb);
        let b = pipeline_key(Features::GRATICULE, 3, OutputMode::SdrSrgb);
        assert_eq!(a, b);
        // With it on, it does.
        let c = pipeline_key(Features::ALL, 0, OutputMode::SdrSrgb);
        let d = pipeline_key(Features::ALL, 3, OutputMode::SdrSrgb);
        assert_ne!(c, d);
        // (40 samples along the ray in the best tier. Why it has no longer 32: tests/tiers.rs.)
        assert_eq!(&d.spec[..5], &[1, 1, 40, 1, 1]);
        // Out-of-range tiers clamp.
        assert_eq!(pipeline_key(Features::ALL, 200, OutputMode::SdrSrgb), d);
    }

    /// Each part has its word as long as it is drawn, and the quality is the one that people see in the log.
    #[test]
    fn a_program_says_what_it_draws() {
        // One goes after the other. What lies on the land goes before it, for without land none of it is drawn. And
        // the program for stars draws planets as well, whether there are any or not.
        let parts = [
            (Features::STARS, "stars"),
            (Features::PLANETS, "planets"),
            (Features::MOON, "Moon"),
            (Features::ICE, "ice"),
            (Features::RIVERS, "rivers"),
            (Features::BORDERS, "borders"),
            (Features::ROADS, "roads"),
            (Features::COVER, "what covers the ground"),
            (Features::LAND, "land"),
            (Features::RELIEF, "relief"),
            (Features::AURORA, "aurora"),
            (Features::SUN, "sun"),
            (Features::GRATICULE, "grid"),
        ];
        let said = |features, tier| InWords(&pipeline_key(features, tier, OutputMode::SdrSrgb)).to_string();
        let mut left = parts.iter().fold(Features::ALL, |features, (part, _)| features.with(*part));
        for (part, word) in parts {
            let with = said(left, 1);
            left = left.without(part);
            assert!(with.split(", ").any(|w| w == word), "no {word}: {with}");
            assert_eq!(said(left, 1), with.replace(&format!(", {word}"), ""));
        }
        assert_eq!(said(left, 1), "the globe, quality 2 of 4");
        // No part is without one, but for the pattern that hides the steps between colours, which nobody would look for.
        let all = Features(u32::MAX).without(Features::DITHER);
        for part in (0..32).map(|n| Features(1 << n)).filter(|part| *part != Features::DITHER) {
            let key = |features| pipeline_key(features, 1, OutputMode::SdrSrgb);
            let (with, without) = (key(all), key(all.without(part)));
            assert_eq!(with == without, InWords(&with).to_string() == InWords(&without).to_string(), "part {part:?}");
        }
        assert_eq!(said(Features::ATMOSPHERE, 0), "the globe, quality 1 of 4");
        assert_eq!(said(Features::ATMOSPHERE, 3), "the globe, quality 4 of 4");
        assert_eq!(said(Features::GRATICULE, 3), "the globe, no air, grid");
        for tier in 0..4 {
            assert_eq!(said(Features::ATMOSPHERE.with(Features::AIR_TABLE), tier), "the globe, air out of a table");
            assert_eq!(said(Features::AIR_TABLE, tier), "the globe, no air");
        }
    }

    /// Tiers cost the same wherever they are the same program, and a better one more wherever they are not.
    #[test]
    fn a_better_tier_costs_more_where_it_is_another_program() {
        let table = Features::ATMOSPHERE.with(Features::AIR_TABLE);
        for (features, has_image) in [(table, false), (table.with(Features::AURORA), true), (Features::NONE, false)] {
            assert_eq!(tier_prices(features, has_image), [1.0; 4], "{features:?}");
        }
        for features in [Features::ATMOSPHERE, Features::ALL, table.with(Features::AURORA)] {
            let prices = tier_prices(features, false);
            assert!(prices[0] == 1.0 && prices.windows(2).all(|pair| pair[1] > 1.1 * pair[0]), "{features:?}: {prices:?}");
        }
    }

    #[test]
    fn the_aurora_has_a_switch_and_its_samples_in_the_key() {
        let key = |features, tier| pipeline_key(features, tier, OutputMode::SdrSrgb).spec;
        let lit = Features::ALL.with(Features::AURORA);
        for tier in 0..=MAX_TIER {
            assert_eq!(key(lit, tier)[5..7], [1, AURORA_TIERS[tier as usize] as u32]);
            assert_eq!(key(lit, tier)[..5], key(Features::ALL, tier)[..5], "it changes nothing of the others");
            assert_eq!(key(Features::ALL, tier)[5..7], [0, 1], "off, the tier leaves no trace");
        }
        assert_eq!(key(lit, 200), key(lit, MAX_TIER));
    }

    #[test]
    fn dithering_is_in_the_key_of_outputs_with_steps_only() {
        for features in [Features::NONE, Features::ALL, Features::ALL.with(Features::AURORA)] {
            let key = |features, output| pipeline_key(features, 2, output);
            let fine = features.with(Features::DITHER);
            for (output, steps) in [(OutputMode::SdrSrgb, 255), (OutputMode::SdrSrgb10, 1023), (OutputMode::Hdr10Pq, 1023)] {
                let (plain, fine) = (key(features, output).spec, key(fine, output).spec);
                assert_eq!((plain[7], fine[7]), (0, 1));
                assert_eq!((plain[9], fine[9]), (1, steps), "{output:?}: off, the steps leave no trace");
                assert_eq!(plain[..7], fine[..7], "it changes nothing of the others");
            }
            assert_eq!(key(features, OutputMode::LinearHdr), key(fine, OutputMode::LinearHdr));
            // In 8 and in 10 bits it is the same program until it is dithered.
            assert_eq!(key(features, OutputMode::SdrSrgb), key(features, OutputMode::SdrSrgb10));
            assert_ne!(key(fine, OutputMode::SdrSrgb), key(fine, OutputMode::SdrSrgb10));
        }
    }

    #[test]
    fn a_packet_with_an_impossible_aurora_is_refused() {
        let mut frame = Frame::new();
        emit(&mut frame, &view(), Features::ALL.with(Features::AURORA), 2, OutputMode::LinearHdr).unwrap();
        let good = frame.packets()[0];
        let with = |switch: u32, samples: u32| {
            let mut p = good;
            (p.key.spec[5], p.key.spec[6]) = (switch, samples);
            check_packet(&p)
        };
        assert_eq!(check_packet(&good), Ok(()));
        assert_eq!((with(1, 1), with(1, MAX_AURORA_STEPS), with(0, 1)), (Ok(()), Ok(()), Ok(())));
        assert!(with(2, 14).is_err(), "neither on nor off");
        assert!(with(1, 0).is_err(), "the shader divides by it");
        assert!(with(1, MAX_AURORA_STEPS + 1).is_err() && with(1, u32::MAX).is_err(), "a frame that never ends");
        let mut short = good;
        short.key.spec_len = 5;
        assert!(check_packet(&short).is_err(), "constants of an older program");
    }

    #[test]
    fn a_packet_with_an_impossible_sun_is_refused() {
        let mut frame = Frame::new();
        emit(&mut frame, &view(), Features::ALL.with(Features::SUN), 2, OutputMode::SdrSrgb).unwrap();
        let mut packet = frame.packets()[0];
        assert_eq!((packet.key.spec[8], check_packet(&packet)), (1, Ok(())));
        packet.key.spec[8] = 0;
        assert_eq!(packet.key, pipeline_key(Features::ALL, 2, OutputMode::SdrSrgb), "it changes nothing of the others");
        for neither in [2, u32::MAX] {
            packet.key.spec[8] = neither;
            assert!(check_packet(&packet).is_err());
        }
    }

    #[test]
    fn ice_has_a_switch_too_that_does_nothing_without_land() {
        let key = |features| pipeline_key(features, 2, OutputMode::SdrSrgb);
        for features in [Features::NONE, Features::ALL.with(Features::SUN)] {
            assert_eq!(key(features.with(Features::ICE)), key(features), "on nothing");
            let land = features.with(Features::LAND);
            let (without, with) = (key(land), key(land.with(Features::ICE)));
            assert_eq!((without.spec[ICE_WORD], with.spec[ICE_WORD]), (0, 1));
            assert_eq!(without.spec[..ICE_WORD], with.spec[..ICE_WORD], "it changes nothing of the others");
            assert!(reads_ice(&with) && reads_land(&with) && !reads_ice(&without));
            assert!(!reads_ice(&PipelineKey { shader: SHADER_ID + 1, ..with }), "another program has constants of its own");
        }
        // Lakes are not the globe's business.
        assert_eq!(key(Features::LAND.with(Features::LAKES)), key(Features::LAND));
        let mut frame = Frame::new();
        emit(&mut frame, &view(), Features::ALL.with(Features::LAND).with(Features::ICE), 2, OutputMode::SdrSrgb).unwrap();
        let mut packet = frame.packets()[0];
        assert_eq!((packet.key.spec[ICE_WORD], check_packet(&packet)), (1, Ok(())));
        for neither in [2, u32::MAX] {
            packet.key.spec[ICE_WORD] = neither;
            assert!(check_packet(&packet).is_err());
        }
    }

    #[test]
    fn rivers_and_borders_have_switches_too() {
        let key = |features| pipeline_key(features, 2, OutputMode::SdrSrgb);
        for features in [Features::NONE, Features::ALL.with(Features::SUN)] {
            for (line, word) in [(Line::Rivers, 12), (Line::Borders, 13), (Line::Roads, 20)] {
                let with = |features: Features| key(features.with(line.feature()));
                assert_eq!(with(features), key(features), "{line:?} on nothing");
                for ground in [features.with(Features::LAND), features.with(Features::LAND).with(Features::ICE)] {
                    let (without, with) = (key(ground), with(ground));
                    assert_eq!((without.spec[word], with.spec[word]), (0, 1), "{line:?}");
                    let mut other = with;
                    other.spec[word] = 0;
                    assert_eq!(other, without, "{line:?} changes something of the others");
                    let read = |key: &PipelineKey| Line::ALL.map(|other| reads_lines(key, other));
                    assert_eq!((read(&without), read(&with)), ([false; 3], Line::ALL.map(|other| other == line)));
                    assert_eq!(read(&PipelineKey { shader: SHADER_ID + 1, ..with }), [false; 3], "constants of another program");
                }
            }
        }
        let mut frame = Frame::new();
        let all = Features::ALL.with(Features::LAND).with(Features::RIVERS).with(Features::BORDERS).with(Features::ROADS);
        emit(&mut frame, &view(), all, 2, OutputMode::SdrSrgb).unwrap();
        let packet = frame.packets()[0];
        assert_eq!((packet.key.spec[10..14].to_vec(), check_packet(&packet)), (vec![1, 0, 1, 1], Ok(())));
        for word in [12, 13, 20] {
            for neither in [2, u32::MAX] {
                let mut packet = packet;
                packet.key.spec[word] = neither;
                assert!(check_packet(&packet).is_err(), "constant {word} is {neither}");
            }
        }
    }

    #[test]
    fn what_covers_the_ground_has_a_switch_and_needs_land_and_tiles() {
        let packet = |features: Features, cover: bool| {
            let mut frame = Frame::new();
            frame.cover = cover;
            emit(&mut frame, &view(), features, 2, OutputMode::SdrSrgb).unwrap();
            frame.packets()[0]
        };
        for features in [Features::NONE, Features::ALL.with(Features::SUN)] {
            let land = features.with(Features::LAND);
            let (bare, without, with) = (packet(features, false), packet(land, false), packet(land.with(Features::COVER), true));
            // Off, or without tiles, or without land, it leaves nothing behind.
            assert_eq!([packet(land, true), packet(land.with(Features::COVER), false)], [without; 2]);
            assert_eq!([packet(features, true), packet(features.with(Features::COVER), true)], [bare; 2]);
            let said = |packet: DrawPacket, word: u32| {
                let mut other = packet;
                other.key.spec[COVER_WORD] = word;
                other
            };
            assert_eq!((with.key.spec[COVER_WORD], said(with, 0)), (1, without), "it changes something of the others");
            let of_another = PipelineKey { shader: SHADER_ID + 1, ..with.key };
            assert_eq!([with.key, without.key, of_another].map(|key| reads_cover(&key)), [true, false, false]);
            assert_eq!([with, without, bare].map(|packet| check_packet(&packet)), [Ok(()); 3]);
            for wrong in [said(bare, 1), said(with, 2), said(with, u32::MAX)] {
                assert!(check_packet(&wrong).is_err(), "constant {COVER_WORD} is {}", wrong.key.spec[COVER_WORD]);
            }
        }
    }

    #[test]
    fn relief_has_a_switch_and_the_width_of_its_image() {
        for features in [Features::NONE, Features::ALL.with(Features::LAND).with(Features::ICE)] {
            let packet = |cells: u32, features: Features| {
                let mut frame = Frame::new();
                frame.relief = cells;
                emit(&mut frame, &view(), features, 2, OutputMode::SdrSrgb).unwrap();
                frame.packets()[0]
            };
            let without = packet(0, features);
            assert_eq!(without.key.spec[RELIEF_WORD..=RELIEF_HALF_WORD], [0, 0]);
            // Off, or without an image, it leaves nothing behind.
            assert_eq!([packet(1024, features), packet(0, features.with(Features::RELIEF))], [without; 2]);
            assert!(!reads_relief(&without.key) && has_relief_of(&without.key, 0) && !has_relief_of(&without.key, 128));
            for (cells, half) in [(128, 64.0f32), (1024, 512.0), (4096, 2048.0)] {
                let with = packet(cells, features.with(Features::RELIEF));
                assert_eq!(with.key.spec[RELIEF_WORD..=RELIEF_HALF_WORD], [1, half.to_bits()]);
                let others = |packet: &DrawPacket| (packet.key.spec[..RELIEF_WORD].to_vec(), packet.push);
                assert_eq!(others(&with), others(&without), "it changes nothing of the others");
                assert!(reads_relief(&with.key) && has_relief_of(&with.key, cells) && check_packet(&with) == Ok(()));
                assert!([0, cells / 2, cells - 1, 2 * cells].iter().all(|other| !has_relief_of(&with.key, *other)));
                let another = PipelineKey { shader: SHADER_ID + 1, ..with.key };
                assert!(!reads_relief(&another) && has_relief_of(&another, 0), "constants of another program");
                for neither in [2, u32::MAX] {
                    let mut packet = with;
                    packet.key.spec[RELIEF_WORD] = neither;
                    assert!(check_packet(&packet).is_err() && !has_relief_of(&packet.key, cells), "a switch is {neither}");
                }
            }
        }
    }

    #[test]
    fn the_land_has_a_switch_in_the_key_and_no_other_value() {
        let key = |features| pipeline_key(features, 2, OutputMode::SdrSrgb);
        for features in [Features::NONE, Features::ALL, Features::ALL.with(Features::AURORA).with(Features::SUN).with(Features::DITHER)] {
            let (without, with) = (key(features), key(features.with(Features::LAND)));
            assert_eq!((without.spec[LAND_WORD], with.spec[LAND_WORD]), (0, 1));
            assert_eq!(without.spec[..LAND_WORD], with.spec[..LAND_WORD], "it changes nothing of the others");
            assert!(reads_land(&with) && !reads_land(&without));
            assert!(!reads_land(&PipelineKey { shader: SHADER_ID + 1, ..with }), "another program has constants of its own");
        }
        let mut frame = Frame::new();
        emit(&mut frame, &view(), Features::ALL.with(Features::LAND), 2, OutputMode::SdrSrgb).unwrap();
        let mut packet = frame.packets()[0];
        assert_eq!((packet.key.spec[LAND_WORD], check_packet(&packet)), (1, Ok(())));
        for neither in [2, u32::MAX] {
            packet.key.spec[LAND_WORD] = neither;
            assert!(check_packet(&packet).is_err());
        }
    }

    #[test]
    fn the_moon_has_a_switch_and_bytes_of_its_own() {
        let key = |features| pipeline_key(features, 2, OutputMode::SdrSrgb);
        let packet = |moon, features: Features| {
            let mut frame = Frame::new();
            emit_with(&mut frame, &view(), &Sky::default(), moon, features, 2, OutputMode::SdrSrgb).unwrap();
            assert_eq!(frame.packets().len(), 1);
            frame.packets()[0]
        };
        let moon_place = DVec3::new(0.0, 4.0e8, 0.0);
        let place = Some(moon_place);
        for features in [Features::NONE, Features::ALL.with(Features::SUN).with(Features::AURORA)] {
            let lit = features.with(Features::MOON);
            let (without, with) = (key(features), key(lit));
            assert_eq!((without.spec[MOON_WORD], with.spec[MOON_WORD]), (0, 1));
            assert_eq!(without.spec[..MOON_WORD], with.spec[..MOON_WORD], "it changes nothing of the others");

            let mut frame = Frame::new();
            emit(&mut frame, &view(), features, 2, OutputMode::SdrSrgb).unwrap();
            let bare = frame.packets()[0];
            let packets = [packet(place, features), packet(None, lit), packet(Some(view().camera.pos), lit)];
            assert_eq!(packets, [bare; 3], "off, without a place, or from inside it there is nothing of it");
            let moon = packet(place, lit);
            assert_eq!((moon.key, moon.push_len, check_packet(&moon)), (with, 112, Ok(())));
            assert_eq!((moon.push[..80].to_vec(), bare.push_len), (bare.push[..80].to_vec(), 80));
            let sent: Vec<f32> = moon.push[80..112].chunks_exact(4).map(|b| f32::from_ne_bytes(b.try_into().unwrap())).collect();
            let light = pack_moonlight(&view(), moon_place, OutputMode::SdrSrgb);
            assert_eq!(sent, [Moon::seen(&view(), moon_place).unwrap().pack(), light].concat());

            // The program reads what its switch says, and a packet has neither less nor more.
            for (packet, lengths) in [(bare, [64, 96, 112]), (moon, [80, 96, 128])] {
                for push_len in lengths {
                    assert!(check_packet(&DrawPacket { push_len, ..packet }).is_err(), "{push_len} bytes");
                }
            }
            for neither in [2, u32::MAX] {
                let mut packet = moon;
                packet.key.spec[MOON_WORD] = neither;
                // (A switch of 2 would ask for more bytes than there are in a packet, too.)
                assert_eq!(check_packet(&packet), Err("a globe feature constant is not a boolean"), "{neither}");
            }
        }
    }

    #[test]
    fn activity_and_time_share_a_float_and_come_out_whole() {
        // As the shader takes them apart, in f32.
        let unpack = |w: f32| {
            let tenths = (w / 1024.0).floor();
            (tenths * 0.1, w - tenths * 1024.0)
        };
        for tenths in 0..=90 {
            let kp = tenths as f32 * 0.1;
            for seconds in [0.0, 1.0 / 128.0, 0.5, 777.375, 1023.0, 1024.0 - 1.0 / 128.0] {
                let (k, s) = unpack(pack_sky(&Sky { kp, seconds }));
                assert!((k - kp).abs() < 1.0e-5, "Kp {kp} became {k}");
                assert_eq!(s as f64, seconds, "at Kp {kp}");
            }
        }
        // Time wraps after 1024 s, never a moment too late, and runs before 1970 too.
        let time = |seconds| unpack(pack_sky(&Sky { kp: 9.0, seconds })).1 as f64;
        assert_eq!((time(1024.0), time(1.7e9), time(-1.0)), (0.0, 1.7e9f64.rem_euclid(1024.0), 1023.0));
        for just_before in [1023.999999, -1.0e-9] {
            let (kp, seconds) = unpack(pack_sky(&Sky { kp: 5.0, seconds: just_before }));
            assert_eq!((kp, seconds), (5.0, 1024.0 - 1.0 / 128.0), "time spills over into the activity");
        }
        // Nonsense becomes a quiet sky, not a broken one.
        for (kp, seconds) in [(f32::NAN, f64::NAN), (f32::INFINITY, f64::INFINITY), (-3.0, 0.0)] {
            assert_eq!(pack_sky(&Sky { kp, seconds }), 0.0);
        }
        assert_eq!(unpack(pack_sky(&Sky { kp: 1.0e30, seconds: 0.0 })).0, 9.0);
    }

    #[test]
    fn push_block_is_in_unit_space() {
        let p = pack_push(&view());
        // Camera at 3a on +X, looking at the centre: the place straight ahead that is nearest to the
        // centre is the centre, 3 ahead. (Until 2026-12-23 the camera's own place was expected here,
        // (3, 0, 0), and c = 8. That was how the block was laid out, and it lost what a picture from
        // far away needs. What has to hold for every camera: the test after this one.)
        assert_eq!(&p[0..4], &[0.0, 0.0, 0.0, 5.0]);
        // Looking down -X.
        assert!((p[12] + 1.0).abs() < 1e-6 && p[13].abs() < 1e-6 && p[14].abs() < 1e-6);
        // Up is +Z, stretched by a/b into unit space.
        let tan_y = (0.4f64).tan();
        assert!((p[10] as f64 - tan_y * WGS84_A / WGS84_B).abs() < 1e-6);
        // Right spans the horizontal half-FOV: tan_y * aspect.
        assert!(((p[4] * p[4] + p[5] * p[5] + p[6] * p[6]).sqrt() as f64 - tan_y * 640.0 / 480.0).abs() < 1e-6);
        assert!((p[11] as f64 - 2.0 * tan_y / 480.0).abs() < 1e-9);
        assert_eq!(&p[16..20], &[0.0, 1.0, 0.0, 20.0]);
    }

    /// Wherever the viewer is and looks: the block says where that is, and from far away it does
    /// so by the place nearest to the centre on the axis of the picture, if that is ahead.
    #[test]
    fn rays_from_far_away_start_out_beside_the_earth() {
        let mut ahead_of = [0; 2];
        for radii in [1.0001, 1.3, 1.41, 1.42, 2.0, 60.0, 4500.0] {
            for n in 0..200 {
                let turn = f64::from(n) * 2.399963;
                let z = (f64::from(n) + 0.5) / 100.0 - 1.0;
                let from = DVec3::new(turn.cos() * (1.0 - z * z).sqrt(), turn.sin() * (1.0 - z * z).sqrt(), z) * (radii * WGS84_A);
                // At the Earth, beside it, or away from it.
                let target = DVec3::new((0.7 * turn).sin(), z, (1.3 * turn).cos()) * (f64::from(n % 5) * WGS84_A);
                let target = if n % 4 == 0 { from * 1.5 + target } else { target };
                let mut v = view();
                v.camera = Camera::look_at(from, target, DVec3::Z, 0.8);
                let p = pack_push(&v).map(f64::from);
                let unit = DVec3::new(1.0 / WGS84_A, 1.0 / WGS84_A, 1.0 / WGS84_B);
                let (o, f) = (from.mul_elem(unit), v.camera.forward().mul_elem(unit * WGS84_A));
                let (place, w) = (DVec3::new(p[0], p[1], p[2]), p[3]);
                let c = o.length() * o.length() - 1.0;
                if c <= 1.0 {
                    assert!((place - o).length() < 1e-7 && (w - c).abs() <= 1e-7 * c.max(1e-3), "{radii} radii away, {n}: {p:?}");
                    continue;
                }
                assert!(w >= 2.0, "{radii} radii away, {n}: {w} does not say so");
                let ahead = w - 2.0;
                assert!((place - f * ahead - o).length() < 2e-7 * radii, "{radii} radii away, {n}: that is not where the viewer is");
                assert_eq!(ahead > 0.0, o.dot(f) < 0.0, "{radii} radii away, {n}: {ahead} ahead");
                if ahead > 0.0 {
                    assert!(
                        place.dot(f).abs() < 1e-7 * place.length().max(1.0),
                        "{radii} radii away, {n}: {place:?} is not the nearest place"
                    );
                }
                ahead_of[usize::from(ahead > 0.0)] += 1;
            }
        }
        assert!(ahead_of.iter().all(|n| *n > 100), "{ahead_of:?}");
    }

    #[test]
    fn c_term_keeps_precision_near_the_surface() {
        // 10 m above the equator: c = (1 + h/a)^2 - 1 ≈ 3.1357e-6. Computing it
        // in f32 from the f32 position would lose it almost entirely.
        let mut v = view();
        v.camera.pos = DVec3::new(WGS84_A + 10.0, 0.0, 0.0);
        let p = pack_push(&v);
        let exact = (1.0 + 10.0 / WGS84_A).powi(2) - 1.0;
        assert!(((p[3] as f64 - exact) / exact).abs() < 1e-7);
        let naive = p[0] * p[0] + p[1] * p[1] + p[2] * p[2] - 1.0;
        assert!(((naive as f64 - exact) / exact).abs() > 1e-3, "f32 path would have been fine?");
    }
}
