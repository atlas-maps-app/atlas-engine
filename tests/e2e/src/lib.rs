//! Harness shared by the edge-to-edge tests.
//!
//! Edge to edge means: build a frame from a camera the way an application
//! does, execute it on a real Vulkan implementation, read the pixels back and
//! judge *them*. GPU tests never skip: without a Vulkan driver they fail with
//! instructions.
#![forbid(unsafe_code)]

pub mod atmosphere_reference;
pub mod aurora_reference;
pub mod buildings;
pub mod cover;
pub mod enlarging;
pub mod eye;
pub mod failing;
pub mod ground;
pub mod land;
pub mod life;
pub mod lines;
pub mod middle;
pub mod names;
pub mod near;
pub mod northern_lights;
pub mod osm;
#[cfg(feature = "panel")]
pub mod panel;
/// The programs of the panel, which the engine has with its feature alone: what holds for every program holds for these too.
#[path = "../../../crates/atlas_engine/src/panel/shaders_gen.rs"]
pub mod panel_gen;
pub mod phones;
pub mod photos;
pub mod probe_gen;
pub mod reference;
pub mod registers;
pub mod relief;
pub mod roofs;
pub mod shim;
pub mod sky;
pub mod slopes;
pub mod source;
pub mod spirv;
pub mod street;
pub mod walks;

use atlas_camera::Camera;
use atlas_engine::vulkan_trace::answers::{CapabilitiesChanged, change_surface_capabilities};
use atlas_engine::{Engine, EngineConfig, PixelLayout, Settings, SurfaceSource, build_frame, vulkan_trace};
use atlas_frame::{DrawPacket, Features, Frame, FrameTarget, OutputMode, View};
use atlas_geo::WGS84_A;
use atlas_math::{DVec3, f16_to_f32};
use atlas_measure::FrameStats;
use atlas_vk::VkExtent2D;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

/// Every e2e binary counts heap allocations.
#[global_allocator]
static ALLOC: atlas_measure::CountingAlloc = atlas_measure::CountingAlloc;

/// Scene unit: 1.0 is the radiance of a white Lambertian surface lit head-on
/// by the sun in space, so the sun's illuminance is π.
pub const SUN: f32 = core::f32::consts::PI;

/// The program that a test starts: the one that cargo built for it, `built`, or that of the same name in
/// the folder that `ATLAS_PROGRAMS` names. That is how ci has the same tests look at what ships.
pub fn program(built: &str) -> std::path::PathBuf {
    let built = std::path::Path::new(built);
    std::env::var_os("ATLAS_PROGRAMS").map_or(built.into(), |folder| std::path::Path::new(&folder).join(built.file_name().expect("a name")))
}

/// Gives a program a second name, where a test wants to start it. It is no copy: what another test starts while this one
/// writes has the copy open for writing as well, and Linux starts no program that is ("Text file busy").
pub fn second_name(program: impl AsRef<std::path::Path>, name: &std::path::Path) {
    let _ = std::fs::remove_file(name);
    if std::fs::hard_link(&program, name).is_err() {
        // (From one file system to another there are only copies.)
        std::fs::copy(&program, name).expect("the program where a test starts it");
    }
}

/// Whether the program said at its end that the order of its Vulkan calls was watched, as it has to if it
/// was built for tests. What ships cannot watch it, and so must not say so.
pub fn watched(out: &str) -> bool {
    out.contains("the order of Vulkan calls was watched") != std::env::var_os("ATLAS_PROGRAMS").is_some()
}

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
///
/// Hold it for the whole test, engines included: when it is given back, every
/// Vulkan call made in the meantime must have followed the order rules of
/// `atlas_vk::trace::order` (semaphores, fences, objects in flight).
pub fn gpu_lock() -> GpuLock {
    static LOCK: Mutex<()> = Mutex::new(());
    let lock = GpuLock { _guard: LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) };
    // Tests of one file share a process, in any order: nobody is told of images
    // that the test before has acquired.
    vulkan_trace::order::take_images_acquired();
    lock
}

/// See [`gpu_lock`].
pub struct GpuLock {
    _guard: MutexGuard<'static, ()>,
}

impl Drop for GpuLock {
    fn drop(&mut self) {
        let violations = vulkan_trace::order::take_violations();
        // A test that failed already says why.
        if !std::thread::panicking() {
            assert!(violations.is_empty(), "Vulkan calls out of order:\n  {}", violations.join("\n  "));
        }
    }
}

pub fn engine(width: u32, height: u32, output: OutputMode) -> Engine {
    let lib = vulkan_library();
    match Engine::new(&EngineConfig::offscreen(width, height, output, lib.as_deref())) {
        Ok(e) => e,
        Err(e) => panic!(
            "cannot start Vulkan ({e}); library = {lib:?}.\n\
             Edge-to-edge tests need a Vulkan implementation: set ATLAS_VK_LIB to a Vulkan loader or driver \
             (for example SwiftShader's libvk_swiftshader)."
        ),
    }
}

/// An engine that presents to a headless surface: the whole swapchain path
/// (acquire, render with frames in flight, present, rebuild) without a window.
pub fn surface_engine(width: u32, height: u32, output: OutputMode) -> Engine {
    let lib = vulkan_library();
    let cfg = EngineConfig { width, height, output, vulkan_library: lib.as_deref(), surface: Some(SurfaceSource::HEADLESS), vsync: true };
    match Engine::new(&cfg) {
        Ok(e) => e,
        Err(e) => panic!(
            "cannot present on a headless surface ({e}); library = {lib:?}.\n\
             The presentation tests need a Vulkan implementation with VK_KHR_surface, VK_EXT_headless_surface and \
             VK_KHR_swapchain (SwiftShader has them): set ATLAS_VK_LIB."
        ),
    }
}

/// Until the returned value is dropped every surface has the size of a window that is 1280 x 720,
/// whatever an application asks for.
///
/// Vulkan lets a surface have a size of its own, as windows on macOS, Windows, Android and X11 do, or leave it
/// to the program, as Wayland's do. One without a window may do either: SwiftShader's is 1280 x 720,
/// Mesa's is as large as the engine asks for. A test that asks for a size only to have everything made
/// again, and goes on with pictures of the size before, is about windows of the first kind. On a driver of
/// the second it would do something else than it says, so it plays that window. (On SwiftShader this
/// changes nothing. What the second kind has to do: `e2e_a_surface_may_leave_its_size_to_the_engine`.)
#[must_use]
pub fn window_with_a_size_of_its_own() -> CapabilitiesChanged {
    change_surface_capabilities(|c| c.currentExtent = OWN_SIZE)
}

/// See [`window_with_a_size_of_its_own`].
pub const OWN_SIZE: VkExtent2D = VkExtent2D { width: 1280, height: 720 };

/// The light that a number in a float target stands for: a half float, the low byte first.
///
/// Light that falls between two half floats, which are up to 0.1 % apart, becomes one of them, and
/// Vulkan leaves to a driver which. SwiftShader takes the one that is nearer. Mesa's takes the one that is
/// less, so that its pictures seem darker by 0.04 % on average, which is more than some tests allow
/// the engine in all. What such a driver was given is half a step more, as likely as not, and so it is
/// read here: to half a step, on either kind (`e2e_a_half_float_is_read_as_the_light_it_was_made_of`).
pub fn light_of(half: [u8; 2]) -> f32 {
    let half = u16::from_le_bytes(half);
    // Nothing is nothing, and what is exactly one is no light that fell there by chance: it is how opaque
    // a picture is, or a letter's ink. Beyond the largest half float there is no other.
    let is_between = !matches!(half & 0x7fff, 0 | 0x3c00 | 0x7bff..);
    if is_between && cuts_light() { 0.5 * (f16_to_f32(half) + f16_to_f32(half + 1)) } else { f16_to_f32(half) }
}

/// Whether the driver takes the lesser one of two half floats for light between them: it is asked
/// once, by a picture of its own.
pub fn cuts_light() -> bool {
    static CUTS: OnceLock<bool> = OnceLock::new();
    *CUTS.get_or_init(|| {
        let [less, more] = [0x3c00, 0x3c01];
        let between = 0.25 * f16_to_f32(less) + 0.75 * f16_to_f32(more);
        let kept = sea_of_light(&mut engine(4, 4, OutputMode::LinearHdr), between);
        assert!([less, more].contains(&kept), "{between} became {}", f16_to_f32(kept));
        kept == less
    })
}

/// Where a number between 0 and 1 stands among the 1024 steps of an output of ten bits, and how far
/// between two of them. The step that it is shown as is the one that is nearest to that.
///
/// Vulkan prefers the nearer one of the two steps beside a number, but allows the other. Mesa's driver makes
/// sixteen bits of the number and drops the last six. So nothing is step 0 there as well, and one
/// step 1023, but what is dark in between is shown up to half a step darker: as if it stood so much lower.
/// (Doing the same at the end of the globe's program, with SwiftShader, gave the numbers in `dither` that
/// Mesa's driver had given.)
pub fn step_of_ten_bits(number: f64) -> f64 {
    if cuts_to_ten_bits() { (number * 65535.0 / 64.0 - 0.5).clamp(0.0, 1023.0) } else { number * 1023.0 }
}

/// Whether the driver drops bits instead of taking the nearer one of two steps: it is asked once, by a
/// picture of its own.
fn cuts_to_ten_bits() -> bool {
    static CUTS: OnceLock<bool> = OnceLock::new();
    *CUTS.get_or_init(|| {
        let light = 0.023f32;
        let number = 1023.0 * reference::srgb_oetf(reference::tonemap_aces(f64::from(light)));
        let less = number.floor();
        assert!((0.6..0.8).contains(&(number - less)), "{number} tells no two drivers apart");
        let shown = f64::from(sea_of_light(&mut engine(4, 4, OutputMode::SdrSrgb10), light));
        assert!([less, less + 1.0].contains(&shown), "{number} became {shown}");
        shown == less
    })
}

/// Draws a picture that is as bright as this all over, and says what the driver has made of it, bit for
/// bit: a half float, or one of 1024 steps. It is the green of the sea, from above in full sun, through a
/// lens so long that it is all the same.
pub fn sea_of_light(engine: &mut Engine, light: f32) -> u16 {
    const GREEN: f32 = 0.06; // so much of the light that falls on it comes back from the sea
    let (width, height) = engine.size();
    let above = DVec3::new(1.0, 0.0, 0.0);
    let view = View { exposure: light / GREEN, ..orbit_view(0.0, 0.0, 2.0, 0.01, width, height, above) };
    engine.render(&globe_frame(&view, Features::NONE, 0, engine.output())).expect("a picture of the sea");
    let first = [0, 1, 2, 3].map(|at| engine.pixels()[at]);
    match engine.output() {
        OutputMode::LinearHdr => u16::from_le_bytes([first[2], first[3]]),
        OutputMode::SdrSrgb10 => (u32::from_le_bytes(first) >> 10 & 1023) as u16,
        other => panic!("{other:?}: nobody has asked for that yet"),
    }
}

/// One globe frame, as an application builds it.
pub fn globe_frame(view: &View, features: Features, tier: u8, output: OutputMode) -> Frame {
    let mut frame = Frame::new();
    build_frame(&mut frame, view, &Settings { features, tier, output }).expect("frame");
    frame
}

/// A globe frame whose "atmosphere view steps" constant is `view_steps`: a
/// distinct pipeline per value, for exercising the pipeline cache beyond the
/// thirty programs the settings can ask for. With the atmosphere off the
/// constant is unused, so these programs are cheap and draw the same image.
pub fn stepped_frame(view: &View, features: Features, view_steps: u32, output: OutputMode) -> Frame {
    let mut packet = DrawPacket::EMPTY;
    packet.key = atlas_globe::pipeline_key(features, 0, output);
    packet.key.spec[2] = view_steps;
    packet.vertex_count = 3;
    packet.set_push_f32(&atlas_globe::pack_push(view));
    let mut frame = Frame::new();
    frame.target = FrameTarget { width: view.width, height: view.height, output };
    frame.push(packet).expect("frame");
    frame
}

/// 8-bit RGB of every pixel of an 8-bit target, whatever its channel order.
pub fn decode_rgb8(layout: PixelLayout, bytes: &[u8]) -> Vec<[u8; 3]> {
    let order: [usize; 3] = match layout {
        PixelLayout::Rgba8 => [0, 1, 2],
        PixelLayout::Bgra8 => [2, 1, 0],
        other => panic!("decode_rgb8: {other:?} is not an 8-bit target"),
    };
    bytes.chunks_exact(4).map(|p| order.map(|c| p[c])).collect()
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
        density: 1.0,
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
        let path = source::artefacts("").join(format!("{name}.png"));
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
    let rgba = engine.pixels().chunks_exact(8).map(|p| [0, 2, 4, 6].map(|i| light_of([p[i], p[i + 1]]))).collect();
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
