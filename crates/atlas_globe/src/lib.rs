//! Globe part: the WGS84 ellipsoid rendered exactly, per pixel, by ray
//! casting, with an optional graticule and atmosphere.
//!
//! This crate only *describes* the draw (one packet, 80 bytes of push
//! constants, three vertices, no buffers, no textures). It never touches the
//! GPU; `atlas_engine` executes the packet.
#![forbid(unsafe_code)]

pub mod shaders_gen;

use atlas_frame::{DrawPacket, Features, Frame, FrameFull, MAX_SPEC_WORDS, OutputMode, PipelineKey, View};
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_math::DVec3;

/// Shader identity used in [`PipelineKey::shader`].
pub const SHADER_ID: u16 = 1;
/// Size of the push-constant block shared by both stages.
pub const PUSH_BYTES: usize = 80;
/// Number of specialization constants (`constant_id` 0..5 in globe.frag).
pub const SPEC_WORDS: usize = 5;

// Surface look until real data layers exist. Mirrors the constants in
// shaders/globe.frag; the reference-render tests fail if they drift apart.
pub const ALBEDO: [f64; 3] = [0.020, 0.060, 0.140];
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
    /// Samples towards the sun, per view sample.
    pub sun_steps: u8,
}

/// Tier 0 is the cheapest. Density evaluations per sky pixel are
/// `view_steps * (1 + sun_steps)`: 18, 40, 80, 288. A ground pixel costs
/// `sun_steps` more, for the sunlight that reaches the ground: 20, 43, 84,
/// 296. How far each tier is from the truth: `docs/parts/atmosphere.md`.
pub const ATMOSPHERE_TIERS: [AtmosphereTier; 4] = [
    AtmosphereTier { view_steps: 6, sun_steps: 2 },
    AtmosphereTier { view_steps: 10, sun_steps: 3 },
    AtmosphereTier { view_steps: 16, sun_steps: 4 },
    AtmosphereTier { view_steps: 32, sun_steps: 8 },
];
pub const MAX_TIER: u8 = (ATMOSPHERE_TIERS.len() - 1) as u8;

/// The pipeline this configuration needs. Settings that cannot affect the
/// program are normalised away so they never cause a second pipeline.
pub fn pipeline_key(features: Features, tier: u8, output: OutputMode) -> PipelineKey {
    let atmosphere = features.contains(Features::ATMOSPHERE);
    let t = ATMOSPHERE_TIERS[tier.min(MAX_TIER) as usize];
    let (view_steps, sun_steps) = if atmosphere { (t.view_steps as u32, t.sun_steps as u32) } else { (1, 1) };
    let mut spec = [0u32; MAX_SPEC_WORDS];
    spec[0] = atmosphere as u32;
    spec[1] = features.contains(Features::GRATICULE) as u32;
    spec[2] = view_steps;
    spec[3] = sun_steps;
    spec[4] = output as u32;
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

/// Whether `packet` is one the globe program can execute. The engine asks
/// before it compiles a pipeline or records a draw, because the driver
/// checks none of this: a boolean specialization constant must be 0 or 1,
/// and the program reads the whole push-constant block.
pub fn check_packet(packet: &DrawPacket) -> Result<(), &'static str> {
    if packet.key.shader != SHADER_ID {
        return Err("not a globe packet");
    }
    if packet.key.spec_len as usize != SPEC_WORDS {
        return Err("the globe program takes five specialization constants");
    }
    let [atmosphere, graticule, view_steps, sun_steps, output] = packet.key.spec[..SPEC_WORDS] else {
        unreachable!("SPEC_WORDS is five");
    };
    if atmosphere > 1 || graticule > 1 {
        return Err("a globe feature constant is not a boolean");
    }
    if atmosphere == 1 && !((1..=MAX_VIEW_STEPS).contains(&view_steps) && (1..=MAX_SUN_STEPS).contains(&sun_steps)) {
        return Err("globe atmosphere sample counts out of range");
    }
    if output > OutputMode::Hdr10Pq as u32 {
        return Err("unknown output mode");
    }
    if packet.push_len as usize != PUSH_BYTES {
        return Err("the globe program reads exactly its push-constant block");
    }
    if packet.vertex_count != 3 {
        return Err("the globe is one screen-covering triangle");
    }
    Ok(())
}

/// Packs the view into the shader's push-constant block.
///
/// This is the single place where the globe narrows `f64` to `f32`. The
/// camera is expressed in "unit space" (ECEF scaled so the ellipsoid is the
/// unit sphere) and the cancellation-prone term `|o|² − 1` is computed here in
/// `f64`, so the shader's ray/ellipsoid intersection stays within a metre from
/// the surface up to 1000 km of altitude. Higher up the `f32` camera position
/// limits it: 7 m at 10 000 km, 49 m at 30 000 km, far below a pixel there
/// (measured, `docs/parts/globe.md`).
pub fn pack_push(view: &View) -> [f32; PUSH_BYTES / 4] {
    let cam = &view.camera;
    let to_unit = DVec3::new(1.0 / WGS84_A, 1.0 / WGS84_A, 1.0 / WGS84_B);
    // Directions: same scaling, times `a` to keep magnitudes near 1.
    let dir_scale = DVec3::new(1.0, 1.0, WGS84_A / WGS84_B);
    let o = cam.pos.mul_elem(to_unit);
    let c = o.dot(o) - 1.0;
    let tan_y = (cam.fov_y * 0.5).tan();
    let tan_x = tan_y * view.width as f64 / view.height as f64;
    let r = cam.right().mul_elem(dir_scale) * tan_x;
    let u = cam.up().mul_elem(dir_scale) * tan_y;
    let f = cam.forward().mul_elem(dir_scale);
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

/// Appends the globe to the frame: exactly one packet.
pub fn emit(frame: &mut Frame, view: &View, features: Features, tier: u8, output: OutputMode) -> Result<(), FrameFull> {
    let mut packet = DrawPacket::EMPTY;
    packet.key = pipeline_key(features, tier, output);
    packet.vertex_count = 3;
    packet.set_push_f32(&pack_push(view));
    frame.push(packet)
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_camera::Camera;

    fn view() -> View {
        View {
            camera: Camera::look_at(DVec3::new(3.0 * WGS84_A, 0.0, 0.0), DVec3::ZERO, DVec3::Z, 0.8),
            width: 640,
            height: 480,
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
        assert_eq!(&d.spec[..5], &[1, 1, 32, 8, 1]);
        // Out-of-range tiers clamp.
        assert_eq!(pipeline_key(Features::ALL, 200, OutputMode::SdrSrgb), d);
    }

    #[test]
    fn push_block_is_in_unit_space() {
        let p = pack_push(&view());
        // Camera at 3a on +X -> unit-space (3, 0, 0), c = 8.
        assert_eq!(&p[0..4], &[3.0, 0.0, 0.0, 8.0]);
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
