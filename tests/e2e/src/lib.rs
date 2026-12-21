//! Harness shared by the edge-to-edge tests.
//!
//! Edge to edge means: build a frame from a camera the way an application
//! does, execute it on a real Vulkan implementation, read the pixels back and
//! judge *them*. GPU tests never skip: without a Vulkan driver they fail with
//! instructions.

pub mod reference;

use atlas_camera::Camera;
use atlas_engine::{Engine, EngineConfig, Settings, build_frame};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::WGS84_A;
use atlas_math::{DVec3, f16_to_f32};
use atlas_measure::FrameStats;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

/// Every e2e binary counts heap allocations.
#[global_allocator]
static ALLOC: atlas_measure::CountingAlloc = atlas_measure::CountingAlloc;

/// Scene unit: 1.0 is the radiance of a white Lambertian surface lit head-on
/// by the sun in space, so the sun's illuminance is π.
pub const SUN: f32 = core::f32::consts::PI;

/// Vulkan library for the tests: `ATLAS_VK_LIB`, else a SwiftShader CPU driver
/// found on this machine, else `None` (engine default search).
pub fn vulkan_library() -> Option<String> {
    if let Ok(p) = std::env::var("ATLAS_VK_LIB") {
        return Some(p);
    }
    // SwiftShader ships inside Chromium-based applications. It is a complete,
    // deterministic CPU implementation of Vulkan: ideal for tests.
    let suffix = "Libraries/libvk_swiftshader.dylib";
    let mut found = Vec::new();
    if let Ok(apps) = std::fs::read_dir("/Applications") {
        for app in apps.filter_map(Result::ok) {
            let frameworks = app.path().join("Contents/Frameworks");
            let Ok(entries) = std::fs::read_dir(&frameworks) else { continue };
            for fw in entries.filter_map(Result::ok) {
                let versions = fw.path().join("Versions");
                let Ok(vs) = std::fs::read_dir(&versions) else { continue };
                for v in vs.filter_map(Result::ok) {
                    let candidate = v.path().join(suffix);
                    if candidate.exists() {
                        found.push(candidate);
                    }
                }
            }
        }
    }
    found.sort();
    found.first().map(|p| p.to_string_lossy().into_owned())
}

/// Serialises GPU work so timings and CPU-driver thread pools do not fight.
pub fn gpu_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn engine(width: u32, height: u32, output: OutputMode) -> Engine {
    let lib = vulkan_library();
    match Engine::new(&EngineConfig { width, height, output, vulkan_library: lib.as_deref() }) {
        Ok(e) => e,
        Err(e) => panic!(
            "cannot start Vulkan ({e}); library = {lib:?}.\n\
             Edge-to-edge tests need a Vulkan implementation: set ATLAS_VK_LIB to a Vulkan loader or driver \
             (for example SwiftShader's libvk_swiftshader)."
        ),
    }
}

/// Camera at `distance_radii` equatorial radii from the Earth's centre, above
/// the given geocentric direction, looking at the centre with north up.
pub fn orbit_view(lat_deg: f64, lon_deg: f64, distance_radii: f64, fov_deg: f64, width: u32, height: u32, sun_dir: DVec3) -> View {
    let (lat, lon) = (lat_deg.to_radians(), lon_deg.to_radians());
    let dir = DVec3::new(lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin());
    View {
        camera: Camera::look_at(dir * (distance_radii * WGS84_A), DVec3::ZERO, DVec3::Z, fov_deg.to_radians()),
        width,
        height,
        sun_dir: sun_dir.normalize(),
        sun_illuminance: SUN,
        exposure: 1.0,
    }
}

/// A frame read back as linear floats.
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<[f32; 4]>,
    pub stats: FrameStats,
}

impl Shot {
    #[inline]
    pub fn at(&self, x: u32, y: u32) -> [f32; 4] {
        self.rgba[(y * self.width + x) as usize]
    }
    pub fn luminance(&self, x: u32, y: u32) -> f32 {
        let p = self.at(x, y);
        0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
    }
    /// Writes a tone-mapped PNG under target/e2e-artifacts for inspection.
    pub fn save(&self, name: &str) -> PathBuf {
        let rgb: Vec<u8> = self
            .rgba
            .iter()
            .flat_map(|p| [0, 1, 2].map(|c| (reference::srgb_oetf(reference::tonemap_aces(p[c] as f64)) * 255.0 + 0.5) as u8))
            .collect();
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/e2e-artifacts");
        std::fs::create_dir_all(&dir).expect("artifact dir");
        let path = dir.join(format!("{name}.png"));
        std::fs::write(&path, atlas_png::encode_rgb8(self.width, self.height, &rgb)).expect("write artifact");
        path
    }
}

/// Builds and renders one frame into a linear-float engine; returns the pixels.
pub fn shoot(engine: &mut Engine, view: &View, features: Features, tier: u8) -> Shot {
    assert_eq!(engine.output(), OutputMode::LinearHdr, "shoot() needs a linear engine");
    let mut frame = Frame::new();
    build_frame(&mut frame, view, &Settings { features, tier, output: OutputMode::LinearHdr }).expect("frame");
    let stats = engine.render(&frame).expect("render");
    let (width, height) = engine.size();
    let rgba = engine.pixels().chunks_exact(8).map(|p| [0, 2, 4, 6].map(|i| f16_to_f32(u16::from_le_bytes([p[i], p[i + 1]])))).collect();
    Shot { width, height, rgba, stats }
}

/// Renders in an encoded output mode; returns the raw target bytes.
pub fn shoot_encoded(engine: &mut Engine, view: &View, features: Features, tier: u8) -> Vec<u8> {
    let mut frame = Frame::new();
    build_frame(&mut frame, view, &Settings { features, tier, output: engine.output() }).expect("frame");
    engine.render(&frame).expect("render");
    engine.pixels().to_vec()
}

/// Small deterministic PRNG (xorshift64*), so "random" poses are the same on
/// every run and every machine.
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
    /// Uniformly distributed unit vector.
    pub fn direction(&mut self) -> DVec3 {
        let z = self.range(-1.0, 1.0);
        let a = self.range(0.0, core::f64::consts::TAU);
        let r = (1.0 - z * z).sqrt();
        DVec3::new(r * a.cos(), r * a.sin(), z)
    }
}
