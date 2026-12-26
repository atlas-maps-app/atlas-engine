//! Executes frames on the GPU and reports exactly what they cost.
//!
//! Two kinds of target:
//!
//! * **offscreen**: one colour image, rendered and read back every frame
//!   (tests, screenshots, servers). Synchronous.
//! * **surface**: the swapchain of a window or of a headless surface, with
//!   [`FRAMES_IN_FLIGHT`] frames in flight. A frame is read back only when
//!   asked for ([`Engine::capture_next_frame`]).
//!
//! Steady-state rendering performs no heap allocation, creates no Vulkan
//! objects and uploads nothing but push constants; the tests assert it.
//! The corners of the land's outlines are in the GPU's memory once and for all
//! ([`Engine::set_land`]), and so are the letters of names ([`Engine::set_names`]), the stars
//! ([`Engine::set_stars`]) and buildings ([`Engine::set_houses`]). The image that light and shadow on
//! the ground come from is filled by the first frames ([`Engine::set_relief`]). A frame may have a table of its
//! air, which is drawn in a pass before that of the picture whenever it would be another one than the last. The
//! first frame in which something stands makes what that takes ([`Engine::set_depth`]), and [`Engine::prepare`]
//! makes it before.
//!
//! # Safety boundary
//!
//! Everything public here is safe, whatever a caller passes in: a frame is
//! data, and every packet is checked before it reaches Vulkan. The engine
//! owns every Vulkan object it uses and is the only code that passes their
//! handles on, so the `unsafe` contracts of `atlas_gpu` are met by
//! construction; each block below says which invariant it relies on:
//!
//! * a handle stored in the engine is null or a live object of `self.gpu`;
//! * `slots[k].pending` is set from the submission of slot `k` until its
//!   fence was waited for; frame `n` uses slot `n % FRAMES_IN_FLIGHT` and
//!   starts by waiting for it, so when frame `n` records, every frame up to
//!   `n - FRAMES_IN_FLIGHT` is complete;
//!   nothing a frame in flight uses is destroyed before that frame was
//!   waited for or the whole device was;
//! * while `readback_state` is `Pending`, the GPU may be writing the
//!   readback buffer and nobody reads it.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod air;
mod cover;
mod depth;
mod ground;
mod houses;
mod land;
mod names;
mod on_the_way;
mod packed;
#[cfg(feature = "panel")]
pub mod panel;
mod relief;
mod scaled;
pub mod shaders_gen;
mod stars;
pub mod surface;

pub use on_the_way::OnTheWay;

use air::AirLayer;
use alloc::{string::String, vec::Vec};
use atlas_cover::Table;
use atlas_frame::queue::Queue;
use atlas_frame::{
    DrawPacket, Features, Frame, FrameFull, FrameTarget, Layer, Line, MAX_PACKETS, MAX_PUSH_BYTES, OutputMode, PipelineKey, Sky, View,
    scale,
};
use atlas_geo::cover::Cells;
use atlas_geo::cube::Tile;
use atlas_globe::look::aurora_in_sight;
use atlas_globe::points::{Light, Stars};
use atlas_globe::shaders_gen::{GLOBE_FRAG, GLOBE_VERT};
use atlas_gpu::{
    Bindings, CellKind, Gpu, HearsOfPrograms, HostBuffer, Image, MAX_SWAPCHAIN_IMAGES, PassEnd, ScreenPipelineDesc, SwapchainDesc, TELLS,
};
use atlas_ground::{Ground, Surface};
use atlas_houses::{Houses, Meshes};
use atlas_land::blocks::Blocks;
use atlas_land::{Corners, Land, with_pixels_around};
use atlas_math::{DQuat, DVec3};
use atlas_measure::{AllocScope, FrameStats};
use atlas_names::{Names, Words};
use atlas_relief::Slopes;
use atlas_sys::Instant;
use atlas_vk::*;
use core::ffi::c_void;
use core::ptr::null;
use core::time::Duration;
use cover::CoverLayer;
use depth::DepthLayer;
use ground::GroundLayer;
use houses::HouseLayer;
use land::LandLayer;
use names::{LastPart, NameLayer};
use relief::ReliefLayer;
use scaled::WorldLayer;
use stars::StarLayer;
use surface::Turn;

pub use atlas_gpu::{DeviceInfo, GpuError, GpuMemStats, SurfaceSource, size_at_most};
/// Counts of every Vulkan command issued so far (tests only; see
/// `atlas_vk::trace`).
#[cfg(feature = "trace")]
pub use atlas_vk::trace as vulkan_trace;
pub use atlas_vk::{Entry, in_bundle};
pub use cover::CoverSize;
pub use relief::{MAX_RELIEF_LEVELS, ReliefSize};

/// Distinct pipelines kept alive: as many as one frame can need, one for each packet and two for
/// houses, so that it never evicts one that it is itself using.
pub const MAX_PIPELINES: usize = MAX_PACKETS + 2;

/// Surface targets: frames the CPU may hand over while the GPU still works
/// on earlier ones. Offscreen frames are synchronous.
pub const FRAMES_IN_FLIGHT: usize = 2;

/// Evicted pipelines waiting for the frames that may still use them. One
/// frame evicts at most `MAX_PIPELINES`, and every frame start releases the
/// ones from before, so this is never reached.
const MAX_RETIRED: usize = MAX_PIPELINES * FRAMES_IN_FLIGHT;

/// How long to wait for the GPU before reporting [`GpuError::Timeout`],
/// unless [`Engine::set_frame_timeout`] says otherwise.
pub const DEFAULT_FRAME_TIMEOUT: Duration = Duration::from_secs(30);

/// What to draw and how well. The frame builder turns this plus a [`View`]
/// into packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub features: Features,
    /// Quality tier, 0 = cheapest (see `atlas_globe::ATMOSPHERE_TIERS`).
    pub tier: u8,
    /// Must be the engine's output ([`Engine::output`]).
    pub output: OutputMode,
}

/// Builds the frame: asks every enabled part for its packets. Never
/// allocates, never touches the GPU. The frame is built for a target of the
/// view's size and the settings' output, and only such an engine renders it.
///
/// If the frame wishes for a smaller world ([`Frame::scale`]) that is drawn as large as [`scale::world`] says, with
/// the detail and the width of lines that the view asks for, and enlarged. Names are drawn over it as ever.
pub fn build_frame(frame: &mut Frame, view: &View, settings: &Settings) -> Result<(), FrameFull> {
    build_frame_under(frame, view, &Sky::default(), settings)
}

/// [`build_frame`] under a given sky: activity and movement of the aurora. An
/// aurora that would not show in this picture, because it is out of view or too
/// faint, is off for this frame.
pub fn build_frame_under(frame: &mut Frame, view: &View, sky: &Sky, settings: &Settings) -> Result<(), FrameFull> {
    build_frame_with(frame, view, &Scene { sky: *sky, ..Scene::default() }, settings)
}

/// What there is to be seen.
#[derive(Clone, Copy, Default)]
pub struct Scene<'a> {
    pub sky: Sky,
    /// The land, if there are data, and what is on it. The engine has to have its
    /// corners ([`Engine::set_land`]).
    pub land: Option<&'a Land>,
    /// The names, if there are data. The engine has to have their letters
    /// ([`Engine::set_names`]).
    pub names: Option<&'a Names>,
    /// Buildings, if there are data. The engine has to have their meshes
    /// ([`Engine::set_houses`]).
    pub houses: Option<&'a Houses>,
    /// The ground as a surface with real heights, if there are data. The engine has to have them
    /// ([`Engine::set_ground`]). A picture with some of it has no land and no buildings yet, and no table of its air.
    pub ground: Option<&'a Ground>,
    /// Where the middle of the Moon is, in ECEF metres (`atlas_geo::moon`).
    pub moon: Option<DVec3>,
    /// The planets (`atlas_geo::planets`), or whatever else is a point of light.
    pub planets: &'a [Light],
    /// The stars, if there are data, and how the sky is turned (`atlas_geo::stars::to_ecef`). The
    /// engine has to have them ([`Engine::set_stars`]).
    pub stars: Option<(&'a Stars, DQuat)>,
    /// Light and shadow on the ground: what [`Engine::relief`] says now. 0: there are none.
    pub relief: u32,
    /// Land has the colours of what covers it: what [`Engine::cover`] says now.
    pub cover: bool,
    /// The ground has the colours of photos, where there are some: what [`Engine::photos`] says now.
    pub photos: bool,
    /// The camera moves, and other places will be in sight soon. Then the GPU's program can draw all that is
    /// on and may be on the ground, whether there is any of it in this picture or not. To make another
    /// one whenever the first ice or the last river comes and goes takes a phone longer than many pictures.
    /// (So the program for phones says this at rest, too: the next movement is never far.)
    pub in_motion: bool,
}

/// [`build_frame_under`] a sky, with all else that there is. Land that would not
/// show in this picture is off for this frame, as an aurora is, and so are ice, rivers
/// and borders. (All but the aurora only if nothing moves: [`Scene::in_motion`].)
#[inline]
pub fn build_frame_with(frame: &mut Frame, view: &View, scene: &Scene<'_>, settings: &Settings) -> Result<(), FrameFull> {
    build_frame_turned(frame, view, Turn::None, scene, settings)
}

/// [`build_frame_with`] for a display that is turned like this ([`Engine::turn`]). `view` is as people
/// see it, of the size that they see ([`Engine::size`]). It is drawn turned, so that they see on
/// this display what they would on any other.
pub fn build_frame_turned(frame: &mut Frame, view: &View, turn: Turn, scene: &Scene<'_>, settings: &Settings) -> Result<(), FrameFull> {
    build(frame, view, turn, scene, settings, &mut |frame, image, features| {
        let Some(land) = scene.land.filter(|_| features.contains(Features::LAND)) else { return Features::NONE };
        land.emit_parts(frame, image, features);
        land.less_what_is_missing(features)
    })
}

/// The same with land that comes in blocks, in place of that of the scene. They hear of every picture
/// what is to be seen in it, and if that is no land, that none of them is wanted.
pub fn build_frame_of_blocks(
    frame: &mut Frame,
    view: &View,
    turn: Turn,
    scene: &Scene<'_>,
    blocks: &mut Blocks,
    settings: &Settings,
) -> Result<(), FrameFull> {
    build(frame, view, turn, scene, settings, &mut |frame, image, features| {
        let features = if features.contains(Features::LAND) { features } else { Features::NONE };
        blocks.emit(frame, image, features);
        blocks.less_what_is_missing(features)
    })
}

/// `land` adds what is on the ground, and says which of these parts there may be there.
fn build(
    frame: &mut Frame,
    view: &View,
    turn: Turn,
    scene: &Scene<'_>,
    settings: &Settings,
    land: &mut dyn FnMut(&mut Frame, &View, Features) -> Features,
) -> Result<(), FrameFull> {
    let (turned, smaller);
    // What the world is drawn for: the image that is handed over.
    let mut image = if surface::TURNS && turn != Turn::None {
        turned = turn.view(view);
        &turned
    } else {
        view
    };
    let sky = &scene.sky;
    frame.reset();
    frame.target = FrameTarget { width: image.width, height: image.height, output: settings.output };
    if surface::TURNS {
        frame.turned = turn as u32;
    }
    // Or a smaller one, which is enlarged. (Its size is found as people see it, so it is the same however that is turned.)
    if let Some([width, height]) = scale::world([view.width, view.height], frame.scale) {
        let world = <[u32; 2]>::from(turn.size((width, height)));
        frame.world = Some(world);
        smaller = image.smaller(world);
        image = &smaller;
    }
    let mut features = settings.features;
    if features.contains(Features::AURORA) && !aurora_in_sight(view, sky.kp, settings.output) {
        features = features.without(Features::AURORA);
    }
    // The surface of the ground takes the place of all that is drawn on the ellipsoid, wherever people look: what comes
    // and goes with the mountains in sight would flicker.
    if let Some(ground) = scene.ground.filter(|_| features.contains(Features::GROUND)) {
        features = features.without(Features::LAND).without(Features::BUILDINGS);
        ground.emit(frame, image);
    }
    if frame.pieces().is_empty() {
        features = features.without(Features::GROUND);
    }
    // Where the camera is not above the ground there is no picture of the land, and it has no number.
    let there = land(frame, image, features);
    if scene.in_motion && frame.land.id != 0 {
        frame.may_come = there;
    }
    if !frame.draws_ground() {
        features = features.without(Features::LAND);
    }
    if !frame.draws_ice() {
        features = features.without(Features::ICE);
    }
    for line in Line::ALL {
        if !frame.draws_lines_of(line) {
            features = features.without(line.feature());
        }
    }
    if let Some(names) = scene.names.filter(|_| features.contains(Features::NAMES)) {
        // (These stand upright, and there is room for them or not, in what people see. The engine draws
        // them with a program that knows how that is turned.)
        names.emit(frame, view, settings.output);
    }
    if features.contains(Features::RELIEF) {
        frame.relief = scene.relief;
    }
    frame.cover = scene.cover && features.contains(Features::LAND.with(Features::COVER));
    frame.photos = scene.photos && features.contains(Features::GROUND.with(Features::PHOTOS));
    if let Some(houses) = scene.houses.filter(|_| features.contains(Features::BUILDINGS)) {
        let moon = scene.moon.filter(|_| features.contains(Features::MOON)).map(|place| atlas_globe::moon::moonlight(view, place));
        houses.emit(frame, image, moon, features, settings.output);
    }
    if scene.planets.is_empty() {
        features = features.without(Features::PLANETS);
    }
    let stars = scene.stars.filter(|_| features.contains(Features::STARS));
    if stars.is_none() {
        features = features.without(Features::STARS);
    }
    atlas_globe::emit_with(frame, image, sky, scene.moon, features, settings.tier, settings.output)?;
    if features.contains(Features::PLANETS) {
        atlas_globe::points::emit(frame, image, scene.planets)?;
    }
    if let Some((stars, to_ecef)) = stars {
        atlas_globe::points::emit_stars(frame, image, stars, to_ecef)?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub struct EngineConfig<'a> {
    /// Target size in pixels. A surface that has its own size (a window)
    /// overrides it.
    pub width: u32,
    pub height: u32,
    /// Offscreen: the output that is written. Surface: the output that is
    /// wanted; the engine falls back to SDR when the surface cannot show it,
    /// and from 10 to 8 bits or the other way round (ask [`Engine::output`]).
    pub output: OutputMode,
    /// Vulkan library to open instead of the default search
    /// (`atlas_vk::default_library_candidates`): a loader or a driver. It is
    /// loaded into the process and trusted like the program itself.
    pub vulkan_library: Option<&'a str>,
    /// Present to this surface instead of rendering offscreen.
    pub surface: Option<SurfaceSource>,
    /// Surface only: wait for the display's refresh.
    pub vsync: bool,
}

impl<'a> EngineConfig<'a> {
    /// An offscreen target that is read back every frame.
    pub const fn offscreen(width: u32, height: u32, output: OutputMode, vulkan_library: Option<&'a str>) -> Self {
        Self { width, height, output, vulkan_library, surface: None, vsync: true }
    }
}

/// `VkFormat` and bytes per pixel of an offscreen target for an output mode.
pub const fn target_format(output: OutputMode) -> (u32, u32) {
    match output {
        OutputMode::LinearHdr => (VK_FORMAT_R16G16B16A16_SFLOAT, 8),
        OutputMode::SdrSrgb => (VK_FORMAT_R8G8B8A8_UNORM, 4),
        OutputMode::SdrSrgb10 | OutputMode::Hdr10Pq => (VK_FORMAT_A2B10G10R10_UNORM_PACK32, 4),
    }
}

/// How the bytes of one pixel are laid out in [`Engine::pixels`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelLayout {
    /// Four bytes: red, green, blue, alpha.
    Rgba8,
    /// Four bytes: blue, green, red, alpha.
    Bgra8,
    /// One little-endian `u32`: red in bits 0-9, green 10-19, blue 20-29, alpha 30-31.
    Rgb10A2,
    /// One little-endian `u32`: blue in bits 0-9, green 10-19, red 20-29, alpha 30-31.
    Bgr10A2,
    /// Four little-endian IEEE half floats: red, green, blue, alpha.
    RgbaF16,
}

impl PixelLayout {
    /// Bytes per pixel.
    pub const fn bytes(self) -> u32 {
        match self {
            Self::RgbaF16 => 8,
            _ => 4,
        }
    }

    const fn of(format: u32) -> Option<Self> {
        Some(match format {
            VK_FORMAT_R8G8B8A8_UNORM => Self::Rgba8,
            VK_FORMAT_B8G8R8A8_UNORM => Self::Bgra8,
            VK_FORMAT_A2B10G10R10_UNORM_PACK32 => Self::Rgb10A2,
            VK_FORMAT_A2R10G10B10_UNORM_PACK32 => Self::Bgr10A2,
            VK_FORMAT_R16G16B16A16_SFLOAT => Self::RgbaF16,
            _ => return None,
        })
    }
}

/// What the surface target currently consists of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwapchainInfo {
    /// 0 while the surface has no area (a minimised window).
    pub images: u32,
    pub format: u32,
    pub color_space: u32,
    pub present_mode: u32,
    /// Memory of all images. They belong to the window system, so this is an
    /// estimate (`images * width * height * bytes per pixel`) and is not part
    /// of [`GpuMemStats`].
    pub bytes: u64,
    /// Whether frames can be read back (the surface allows copying).
    pub can_capture: bool,
    /// How its images are turned for the display ([`Engine::turn`]).
    pub turn: Turn,
}

#[derive(Clone, Copy)]
struct CachedPipeline {
    key: PipelineKey,
    /// Which kind of pass it is for: the number of the part that draws what is seen, and whether something
    /// stands there ([`LastPart`]).
    subpass: u32,
    deep: bool,
    pipeline: VkPipeline,
    last_used: u64,
}

/// What one frame in flight owns.
#[derive(Clone, Copy)]
struct FrameSlot {
    cmd: VkCommandBuffer,
    /// Signalled when the frame's commands have finished.
    fence: VkFence,
    /// Surface only: signalled when the swapchain image may be rendered to.
    acquired: VkSemaphore,
    /// The fence was handed to a submission and not waited for since.
    pending: bool,
    /// On a phone: the number of the picture ([`Queue::given`]).
    picture: u32,
}

impl FrameSlot {
    const NULL: Self = Self { cmd: VkCommandBuffer::NULL, fence: VkFence::NULL, acquired: VkSemaphore::NULL, pending: false, picture: 0 };
}

/// Who may touch the readback buffer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Readback {
    /// No frame has been copied into the buffer (or there is no buffer).
    Empty,
    /// The frame submitted in this slot copies into it and has not been
    /// waited for: the buffer is the GPU's.
    Pending(usize),
    /// A whole frame is in the buffer and visible to the host.
    Ready,
}

/// Queries per frame slot: when the GPU starts on a frame and when it is done.
const TIMESTAMPS: u32 = 2;

/// GPU timing, while it is on: two timestamps around every frame.
struct Timing {
    t: TimingFns,
    pool: VkQueryPool,
    /// The bits of a timestamp that count.
    mask: u64,
    /// Nanoseconds per tick.
    period: f64,
    /// When the frame before was done.
    last_end: Option<u64>,
    /// Slots whose frame was submitted with timestamps that were not read yet.
    submitted: [bool; FRAMES_IN_FLIGHT],
    newest_ns: Option<u64>,
}

/// Ticks the GPU spent on a frame that began at `begin` and was done at
/// `end`, when the frame before it was done at `last_end`. Timestamps count
/// within `mask` and wrap around.
///
/// A GPU overlaps frames: this one may begin while the one before is still
/// being shaded. That part of the time is not this frame's.
fn busy_ticks(begin: u64, end: u64, last_end: Option<u64>, mask: u64) -> u64 {
    let since = |t: u64| end.wrapping_sub(t) & mask;
    last_end.map_or(since(begin), |last| since(begin).min(since(last)))
}

/// The programs that a frame is drawn with: one for each packet, and those of its houses. Null where there is none.
struct Resolved {
    packets: [VkPipeline; MAX_PACKETS],
    houses: houses::Programs,
}

impl Resolved {
    const NONE: Self = Self { packets: [VkPipeline::NULL; MAX_PACKETS], houses: [VkPipeline::NULL; 2] };
}

/// What a swapchain has to be built anew for when it changes: width, height and
/// transform.
type SurfaceState = (u32, u32, u32);

fn surface_state(caps: &VkSurfaceCapabilitiesKHR, requested: (u32, u32)) -> SurfaceState {
    let extent = surface::choose_extent(caps, requested);
    (extent.width, extent.height, caps.currentTransform)
}

struct PresentState {
    w: SwapchainFns,
    /// See [`turns`](Self::turns).
    turns: bool,
    /// [`SurfaceSource::most_across`], where a surface turns.
    most_across: u32,
    /// What the application asked for, to choose again for another surface.
    wanted: (OutputMode, bool),
    surface_format: VkSurfaceFormatKHR,
    present_mode: u32,
    /// Null while the surface has no area.
    swapchain: VkSwapchainKHR,
    image_count: usize,
    images: [VkImage; MAX_SWAPCHAIN_IMAGES],
    views: [VkImageView; MAX_SWAPCHAIN_IMAGES],
    framebuffers: [VkFramebuffer; MAX_SWAPCHAIN_IMAGES],
    /// Signalled when rendering to image `k` is done, awaited by its present.
    /// One per image, not per frame slot: a frame's fence says nothing about
    /// the present that follows it. Only acquiring the image again shows that
    /// the display is done with it, and so with the semaphore.
    rendered: [VkSemaphore; MAX_SWAPCHAIN_IMAGES],
    /// The surface's images can be copied from.
    can_capture: bool,
    /// The swapchain's images are made for it. Not before the first capture:
    /// an image that can also be copied may be slower to draw into and show.
    copyable: bool,
    capture_next: bool,
    /// What the surface was like when the swapchain was built.
    built_for: Option<SurfaceState>,
    /// Rebuild the swapchain before the next frame.
    stale: bool,
    /// The surface is gone; nothing can be shown until another is attached.
    lost: bool,
    /// Size to use when the surface does not dictate one.
    requested: (u32, u32),
}

impl PresentState {
    /// Whether its surface leaves the turning of pictures to the engine, as on a phone.
    #[inline]
    fn turns(&self) -> bool {
        surface::TURNS && self.turns
    }
}

// One `Target` exists per engine, inline: boxing the larger variant would
// buy nothing and put a pointer chase into every frame.
#[allow(clippy::large_enum_variant)]
enum Target {
    Offscreen { image: Image, framebuffer: VkFramebuffer },
    Present(PresentState),
}

impl Target {
    /// Of its images. Some are null if there is no image.
    fn views(&self) -> &[VkImageView] {
        match self {
            Self::Offscreen { image, .. } => core::slice::from_ref(&image.view),
            Self::Present(p) => &p.views[..p.image_count],
        }
    }

    fn framebuffer(&self, image: usize) -> VkFramebuffer {
        match self {
            Self::Offscreen { framebuffer, .. } => *framebuffer,
            Self::Present(p) => p.framebuffers[image],
        }
    }

    /// What its images are for once a pass is over.
    fn pass_end(&self) -> PassEnd {
        match self {
            Self::Offscreen { .. } => PassEnd::CopySource,
            Self::Present(_) => PassEnd::Present,
        }
    }
}

/// Usage of the offscreen target: rendered to, then copied out.
const OFFSCREEN_USAGE: u32 = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT;

/// Whether this build counts every Vulkan command (the `trace` feature,
/// meant for tests): a program built this way is not the one that ships.
pub const CALL_TRACING: bool = cfg!(feature = "trace");

/// The rules about the order of Vulkan calls that were broken since the last
/// call of this function, by any engine in the process
/// (`atlas_vk::trace::order`). Always empty unless [`CALL_TRACING`] is on.
pub fn take_order_violations() -> Vec<String> {
    #[cfg(feature = "trace")]
    return atlas_vk::trace::order::take_violations();
    #[cfg(not(feature = "trace"))]
    return Vec::new();
}

/// Pipeline stages of the readback hand-over: after the copy, before the host.
const READBACK_STAGES: (u32, u32) = (VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT);

/// The dependency that hands a readback buffer from the copy that wrote it
/// to the host that reads it.
///
/// A fence says that the commands finished, not that what they wrote is
/// visible to the CPU: that takes a dependency from the copy's write to host
/// reads. Without it a GPU may leave the pixels in a cache when the fence
/// signals.
const fn readback_to_host(buffer: VkBuffer) -> VkBufferMemoryBarrier {
    VkBufferMemoryBarrier {
        srcAccessMask: VK_ACCESS_TRANSFER_WRITE_BIT,
        dstAccessMask: VK_ACCESS_HOST_READ_BIT,
        srcQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
        dstQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
        buffer,
        offset: 0,
        size: VK_WHOLE_SIZE,
        ..VkBufferMemoryBarrier::new()
    }
}

pub struct Engine {
    /// Size of the images that are drawn into.
    width: u32,
    height: u32,
    /// How they hold the picture that people see.
    turn: Turn,
    output: OutputMode,
    format: u32,
    bytes_per_pixel: u32,
    render_pass: VkRenderPass,
    target: Target,
    /// Offscreen: always there. Surface: created by the first capture.
    readback: HostBuffer,
    readback_state: Readback,
    layout: VkPipelineLayout,
    pool: VkCommandPool,
    slots: [FrameSlot; FRAMES_IN_FLIGHT],
    /// On a phone: the frames that wait for its display.
    queue: Queue,
    pipelines: [Option<CachedPipeline>; MAX_PIPELINES],
    /// Evicted pipelines and the frame that evicted them.
    retired: [(VkPipeline, u64); MAX_RETIRED],
    retired_len: usize,
    /// Number of the frame being built, or of the last one. A frame gets its
    /// number when the wait for its slot has succeeded.
    frame_index: u64,
    /// What was copied for the next frame, and how long that had to wait for the GPU.
    uploaded: u64,
    blocked_before: u64,
    timeout_ns: u64,
    /// The last wait for the GPU was in vain. (Phones only.)
    in_vain: bool,
    /// The limit does not hold for images of the display.
    no_limit_for_images: bool,
    /// When the waits of the present call must be over; `None`: never.
    deadline: Option<Instant>,
    /// `None` while the GPU is not timed: then nothing of it exists.
    timing: Option<Timing>,
    /// `None` while there is no land: then nothing of it exists.
    land: Option<LandLayer>,
    /// `None` while there are no names, likewise.
    names: Option<NameLayer>,
    /// `None` while there is no panel, likewise.
    #[cfg(feature = "panel")]
    panel: Option<panel::PanelLayer>,
    /// `None` while there are no stars, likewise.
    stars: Option<StarLayer>,
    /// `None` while there are no light and shadow on the ground, likewise.
    relief: Option<ReliefLayer>,
    /// `None` while nobody knows what covers the ground, likewise.
    cover: Option<CoverLayer>,
    /// `None` while there are no photos of the ground, likewise.
    photos: Option<CoverLayer>,
    /// `None` until a frame has a table of the air or an image of the aurora, likewise.
    air: Option<AirLayer>,
    /// `None` until the world of a frame is enlarged, likewise.
    world: Option<WorldLayer>,
    /// The last frame was refused for want of one: [`lacks_table`](Self::lacks_table).
    lacks_table: bool,
    /// `None` while there are no houses, likewise.
    houses: Option<HouseLayer>,
    /// The ground, if it has a surface.
    ground: Option<GroundLayer>,
    /// `None` while no frame may have something that stands. Most of it waits for the first that does.
    depth: Option<DepthLayer>,
    /// A Vulkan call failed in a way that leaves the frame state unknown.
    /// Nothing more is rendered; dropping the engine still cleans up.
    failed: bool,
    // Declared last: dropped after `Drop::drop` destroyed everything above.
    gpu: Gpu,
}

impl Engine {
    pub fn new(cfg: &EngineConfig<'_>) -> Result<Self, GpuError> {
        let gpu = Gpu::new(cfg.vulkan_library, cfg.surface)?;
        // Start with null handles so that `Drop` cleans up a partial init.
        let mut e = Self {
            width: cfg.width,
            height: cfg.height,
            turn: Turn::None,
            output: cfg.output,
            format: VK_FORMAT_UNDEFINED,
            bytes_per_pixel: 0,
            render_pass: VkRenderPass::NULL,
            target: Target::Offscreen { image: Image::NULL, framebuffer: VkFramebuffer::NULL },
            readback: HostBuffer::NULL,
            readback_state: Readback::Empty,
            layout: VkPipelineLayout::NULL,
            pool: VkCommandPool::NULL,
            slots: [FrameSlot::NULL; FRAMES_IN_FLIGHT],
            queue: Queue::default(),
            pipelines: [None; MAX_PIPELINES],
            retired: [(VkPipeline::NULL, 0); MAX_RETIRED],
            retired_len: 0,
            frame_index: 0,
            uploaded: 0,
            blocked_before: 0,
            timeout_ns: DEFAULT_FRAME_TIMEOUT.as_nanos() as u64,
            in_vain: false,
            no_limit_for_images: false,
            deadline: None,
            timing: None,
            land: None,
            ground: None,
            names: None,
            #[cfg(feature = "panel")]
            panel: None,
            stars: None,
            relief: None,
            cover: None,
            photos: None,
            air: None,
            world: None,
            lacks_table: false,
            houses: None,
            depth: None,
            failed: false,
            gpu,
        };

        // What the target stores.
        let present = match cfg.surface {
            None => {
                (e.format, e.bytes_per_pixel) = target_format(cfg.output);
                // Refuse a target the device cannot provide before anything
                // is created (size, format and usage together).
                e.gpu.check_image(cfg.width, cfg.height, e.format, OFFSCREEN_USAGE)?;
                None
            }
            Some(source) => {
                let wanted = (cfg.output, cfg.vsync);
                let (choice, present_mode) = choose_for_surface(&e.gpu, wanted)?;
                e.output = choice.output;
                e.format = choice.format.format;
                e.bytes_per_pixel = choice.bytes_per_pixel;
                Some(PresentState {
                    w: *e.gpu.swapchain_fns().expect("a Gpu with a surface has the swapchain commands"),
                    turns: source.turns(),
                    most_across: if surface::TURNS { source.most_across() } else { u32::MAX },
                    wanted,
                    surface_format: choice.format,
                    present_mode,
                    swapchain: VkSwapchainKHR::NULL,
                    image_count: 0,
                    images: [VkImage::NULL; MAX_SWAPCHAIN_IMAGES],
                    views: [VkImageView::NULL; MAX_SWAPCHAIN_IMAGES],
                    framebuffers: [VkFramebuffer::NULL; MAX_SWAPCHAIN_IMAGES],
                    rendered: [VkSemaphore::NULL; MAX_SWAPCHAIN_IMAGES],
                    can_capture: false,
                    copyable: false,
                    capture_next: false,
                    built_for: None,
                    stale: true,
                    lost: false,
                    requested: (cfg.width, cfg.height),
                })
            }
        };

        // One render pass for the engine's lifetime: pipelines depend on it,
        // not on the target's size.
        let end = if present.is_some() { PassEnd::Present } else { PassEnd::CopySource };
        e.render_pass = e.gpu.create_color_render_pass(e.format, end)?;
        // One layout for every push-constant-only pipeline: the full
        // guaranteed block, visible to both stages.
        e.layout = e.gpu.create_push_layout(VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT, MAX_PUSH_BYTES as u32)?;
        (e.pool, e.slots[0].cmd) = e.gpu.create_command_pool()?;
        e.slots[0].fence = e.gpu.create_fence()?;

        match present {
            None => {
                let image = e.gpu.create_image(cfg.width, cfg.height, e.format, OFFSCREEN_USAGE)?;
                e.target = Target::Offscreen { image, framebuffer: VkFramebuffer::NULL };
                // SAFETY: the pass and the image's view were created above
                // from this `Gpu` with the same format and this size.
                let fb = unsafe { e.gpu.create_framebuffer(e.render_pass, image.view, cfg.width, cfg.height)? };
                e.target = Target::Offscreen { image, framebuffer: fb };
                e.readback = e.gpu.create_host_buffer(e.frame_bytes(), VK_BUFFER_USAGE_TRANSFER_DST_BIT)?;
            }
            Some(p) => {
                e.target = Target::Present(p);
                for k in 0..FRAMES_IN_FLIGHT {
                    if k > 0 {
                        // SAFETY: `e.pool` is the live pool created above.
                        e.slots[k].cmd = unsafe { e.gpu.allocate_command_buffer(e.pool)? };
                        e.slots[k].fence = e.gpu.create_fence()?;
                    }
                    e.slots[k].acquired = e.gpu.create_semaphore()?;
                }
                // Now rather than in the first frame, so that a surface that
                // cannot be presented to fails here.
                e.update_swapchain(&mut 0)?;
            }
        }
        Ok(e)
    }

    /// Size of the target in pixels, for which the next frame has to be built.
    /// A surface's own size changes at any time; this follows with
    /// [`resize`](Self::resize) and with every frame. (0, 0) while a surface
    /// has no area (a minimised window) or was taken away.
    ///
    /// It is the size that people see. Where a display can be turned, a frame has to be built for
    /// its [`turn`](Self::turn) as well. On a phone it may be less than that of the window, and the system stretches
    /// what is drawn: if the surface wants no more pixels ([`SurfaceSource::at_most`]), and a little with some
    /// old drivers ([`surface::size_for_driver`]).
    #[inline]
    pub fn size(&self) -> (u32, u32) {
        self.turn.size((self.width, self.height))
    }
    /// How far the display is turned, for which the next frame has to be built with
    /// [`build_frame_turned`]. Like the [`size`](Self::size) it changes at any time. Where the
    /// system turns pictures by itself, and without a display, it is [`Turn::None`].
    ///
    /// Whatever goes by what people see, like where a finger is, has nothing to do with it.
    #[inline]
    pub fn turn(&self) -> Turn {
        if surface::TURNS { self.turn } else { Turn::None }
    }
    /// The output actually written (a surface may not support the one asked for).
    #[inline]
    pub fn output(&self) -> OutputMode {
        self.output
    }
    /// How to read [`pixels`](Self::pixels).
    #[inline]
    pub fn pixel_layout(&self) -> PixelLayout {
        PixelLayout::of(self.format).expect("the engine only renders to formats it can describe")
    }
    #[inline]
    pub fn device(&self) -> &DeviceInfo {
        self.gpu.info()
    }
    #[inline]
    pub fn gpu_stats(&self) -> GpuMemStats {
        self.gpu.stats()
    }
    /// From now on `who` hears of every program that the driver makes, before it and after, on a phone.
    /// (Not yet of any that the engine began with, for there are none.)
    pub fn tell_of_programs(&mut self, who: HearsOfPrograms) {
        self.gpu.tell_of_programs(who);
    }
    /// Of how many programs somebody has heard, and how long it took to make them all.
    pub fn programs_heard_of(&self) -> (u32, Duration) {
        self.gpu.programs_heard_of()
    }
    /// Pipelines currently cached.
    pub fn pipeline_count(&self) -> usize {
        self.pipelines.iter().flatten().count()
    }
    /// Evicted pipelines that a frame in flight may still use; they are
    /// destroyed at the start of a later frame.
    #[inline]
    pub fn retired_pipelines(&self) -> usize {
        self.retired_len
    }
    /// The swapchain, for a surface target.
    pub fn swapchain(&self) -> Option<SwapchainInfo> {
        match &self.target {
            Target::Offscreen { .. } => None,
            Target::Present(p) => Some(SwapchainInfo {
                images: p.image_count as u32,
                format: p.surface_format.format,
                color_space: p.surface_format.colorSpace,
                present_mode: p.present_mode,
                bytes: p.image_count as u64 * self.frame_bytes(),
                can_capture: p.can_capture,
                turn: self.turn,
            }),
        }
    }

    /// How long a frame may make the caller wait for the GPU before
    /// [`render`](Self::render) gives up with [`GpuError::Timeout`]. A frame
    /// that was handed over is not lost: the next `render` waits for it
    /// again before it does anything else.
    pub fn set_frame_timeout(&mut self, timeout: Duration) {
        self.timeout_ns = timeout.as_nanos().min(u64::MAX as u128) as u64;
    }

    /// From now on an image of a phone's display is waited for as long as it takes, and the limit holds for
    /// all else. For a system that does so anyway, and complains each time that it is given one.
    pub fn wait_for_images_without_a_limit(&mut self) {
        self.no_limit_for_images = true;
    }

    #[inline]
    fn frame_bytes(&self) -> u64 {
        self.width as u64 * self.height as u64 * self.bytes_per_pixel as u64
    }

    /// The pixels of the last frame that was read back: tightly packed rows
    /// in the target's layout (see [`pixel_layout`](Self::pixel_layout)).
    /// Offscreen: every frame. Surface: frames asked for with
    /// [`capture_next_frame`](Self::capture_next_frame), as they were drawn: turned, if the
    /// display is ([`turn`](Self::turn)).
    ///
    /// Empty when there is nothing to read: before the first frame was read
    /// back, after a resize, and while a frame that timed out is still being
    /// written by the GPU.
    pub fn pixels(&self) -> &[u8] {
        if self.readback_state != Readback::Ready || self.readback.mapped.is_null() {
            return &[];
        }
        // SAFETY: `mapped` points to `size` bytes that stay mapped while the
        // buffer lives, and the buffer lives as long as this borrow (it is
        // only destroyed through `&mut self`). `Ready` means that the frame
        // that wrote the buffer was waited for and no later one writes it;
        // the barrier recorded after the copy made the GPU's writes visible
        // to the host.
        unsafe { core::slice::from_raw_parts(self.readback.mapped, self.readback.size as usize) }
    }

    /// Surface target: also copies the next rendered frame to memory, where
    /// [`pixels`](Self::pixels) finds it (that frame waits for the GPU).
    /// Returns `false` if the target cannot do that; an offscreen target
    /// reads back every frame anyway and returns `true`.
    pub fn capture_next_frame(&mut self) -> bool {
        match &mut self.target {
            Target::Offscreen { .. } => true,
            Target::Present(p) => {
                p.capture_next = p.can_capture && !p.lost;
                // The first capture needs images that can be copied from.
                p.stale |= p.capture_next && !p.copyable;
                p.capture_next
            }
        }
    }

    /// From now on frames are not copied to memory any more, until somebody asks for one again. The next one gets images that
    /// can only be drawn to, as before the first was asked for, and the room for a copy goes. (Out of images that can be copied
    /// from, some GPUs may show slower.) Only the debug package goes on after it has read some.
    #[cfg(feature = "panel")]
    pub fn stop_capturing(&mut self) {
        if let Target::Present(p) = &mut self.target {
            p.stale |= p.copyable;
            (p.copyable, p.capture_next) = (false, false);
        }
    }

    /// Lets go of the surface: call it before the window goes away (on Android
    /// that is whenever the application leaves the screen). Waits for the
    /// frames in flight. The device, the compiled programs and everything
    /// else stay, so coming back is quick. Until
    /// [`attach_surface`](Self::attach_surface) there is nothing to draw on and
    /// `render` returns [`GpuError::SurfaceLost`].
    pub fn detach_surface(&mut self) -> Result<(), GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if !matches!(self.target, Target::Present(_)) {
            return Err(GpuError::NoTarget);
        }
        self.start_clock();
        self.release_swapchain(&mut 0)?;
        // SAFETY: the engine makes one swapchain at a time, and that one is gone.
        unsafe { self.gpu.destroy_surface() };
        self.lose_surface();
        Ok(())
    }

    /// Shows the following frames on `source`, a surface of the kind this
    /// engine was created with, instead of the one that was detached or lost.
    /// Its output and size may differ: ask [`output`](Self::output) and
    /// [`size`](Self::size). After an error there is no surface; this can be
    /// called again.
    pub fn attach_surface(&mut self, source: SurfaceSource) -> Result<(), GpuError> {
        self.detach_surface()?;
        self.gpu.create_surface(source)?;
        let taken = self.take_surface(source.most_across());
        if taken.is_err() {
            // Nothing else can be shown in its window for as long as it is there.
            // SAFETY: no swapchain of it has been made yet.
            unsafe { self.gpu.destroy_surface() };
        }
        taken
    }

    /// Makes what is to be drawn with fit a surface that is new, whose pictures have so many pixels across at the most.
    fn take_surface(&mut self, most_across: u32) -> Result<(), GpuError> {
        let Target::Present(p) = &mut self.target else { return Err(GpuError::NoTarget) };
        if surface::TURNS {
            p.most_across = most_across;
        }
        let (choice, present_mode) = choose_for_surface(&self.gpu, p.wanted)?;
        (p.surface_format, p.present_mode) = (choice.format, present_mode);
        if choice.format.format != self.format || self.render_pass.is_null() {
            // Pass and programs belong to a format. Rare: the same screen.
            self.destroy_retired(u64::MAX);
            self.drop_world();
            if let Some(names) = &mut self.names {
                names.forget(&mut self.gpu, 0);
            }
            #[cfg(feature = "panel")]
            if let Some(panel) = &mut self.panel {
                panel.forget(&mut self.gpu, 0);
            }
            // SAFETY: the engine's own objects, replaced by null; the device
            // is idle (`detach_surface`), and pipelines go before their pass.
            unsafe {
                for slot in &mut self.pipelines {
                    if let Some(c) = slot.take() {
                        self.gpu.destroy_pipeline(c.pipeline);
                    }
                }
                if let Some(depth) = &mut self.depth {
                    depth.destroy(&mut self.gpu);
                }
                self.gpu.destroy_render_pass(core::mem::replace(&mut self.render_pass, VkRenderPass::NULL));
            }
            self.render_pass = self.gpu.create_color_render_pass(choice.format.format, PassEnd::Present)?;
        }
        (self.output, self.format, self.bytes_per_pixel) = (choice.output, choice.format.format, choice.bytes_per_pixel);
        if let Some(land) = &mut self.land {
            land.paint_on(&mut self.gpu, self.format, PassEnd::Present)?;
        }
        if let Some(ground) = &mut self.ground {
            ground.paint_on(&mut self.gpu, self.format, PassEnd::Present)?;
        }
        self.measure_surface()?;
        // Not before all of this has worked: it would be drawn with.
        if let Target::Present(p) = &mut self.target {
            (p.stale, p.lost) = (true, false);
        }
        Ok(())
    }

    /// Surface target: whether frames wait for the display's refresh from now on
    /// ([`EngineConfig::vsync`]), on this surface and on those that are attached later. If that is
    /// something new the next frame gets another swapchain. Returns whether they do wait: a surface
    /// may not be able to do otherwise. (One that is lost cannot be asked. The next frame says so.)
    pub fn set_vsync(&mut self, vsync: bool) -> Result<bool, GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        let Target::Present(p) = &mut self.target else { return Err(GpuError::NoTarget) };
        p.wanted.1 = vsync;
        if p.lost {
            return Ok(vsync);
        }
        match choose_for_surface(&self.gpu, p.wanted) {
            Ok((_, present_mode)) => {
                p.stale |= present_mode != p.present_mode;
                p.present_mode = present_mode;
                Ok(present_mode == VK_PRESENT_MODE_FIFO_KHR)
            }
            Err(GpuError::SurfaceLost) => {
                self.lose_surface();
                Ok(vsync)
            }
            Err(e) => Err(e),
        }
    }

    /// Notes that the surface is gone.
    fn lose_surface(&mut self) {
        if let Target::Present(p) = &mut self.target {
            (p.lost, p.capture_next) = (true, false);
            (self.width, self.height) = (0, 0);
        }
    }

    /// Asks the surface for its size, which the next frame will have.
    fn measure_surface(&mut self) -> Result<(), GpuError> {
        let Target::Present(p) = &self.target else { return Ok(()) };
        match self.gpu.surface_capabilities() {
            Ok(caps) => {
                let (extent, turn) = image_for(&caps, p, self.gpu.info());
                (self.width, self.height) = if surface::has_area(extent) { (extent.width, extent.height) } else { (0, 0) };
                self.turn = turn;
                Ok(())
            }
            Err(GpuError::SurfaceLost) => {
                self.lose_surface();
                Err(GpuError::SurfaceLost)
            }
            Err(e) => Err(e),
        }
    }

    /// Starts the clock for the waits of one call.
    fn start_clock(&mut self) {
        self.deadline = Instant::now().checked_add(Duration::from_nanos(self.timeout_ns));
        if surface::TURNS {
            self.in_vain = false;
        }
    }

    /// Nanoseconds that this call may still wait.
    fn patience(&self) -> u64 {
        self.deadline.map_or(u64::MAX, |d| d.saturating_duration_since(Instant::now()).as_nanos() as u64)
    }

    /// The same for an image of a phone's display: in eighths of the limit while there is one left, and
    /// so the same number in every ordinary frame. (Android's loader hands on each one that is another
    /// than the last.)
    fn patience_in_steps(&self) -> u64 {
        let (left, step) = (self.patience(), (self.timeout_ns / 8).max(1));
        if left < step { left } else { left - left % step }
    }

    /// Waits for every frame in flight and then for the device: after this
    /// nothing the engine owns is in use. An error leaves everything as it was.
    fn wait_for_all(&mut self, blocked_ns: &mut u64) -> Result<(), GpuError> {
        for slot in 0..FRAMES_IN_FLIGHT {
            self.wait_slot(slot, blocked_ns)?;
        }
        // Vulkan offers no time limit for this one. With every frame done all
        // that can be left is the display taking over the last images.
        self.gpu.wait_idle()
    }

    /// Changes the target size. Offscreen: now. A size that the device cannot
    /// provide is refused, and the target stays as it was, as it does after
    /// [`GpuError::Timeout`]. After any other error the engine has the new size,
    /// and frames get [`GpuError::NoTarget`] if they need what could not be made:
    /// the target, or the images that land is drawn with. Surface: the
    /// swapchain is rebuilt before the next frame, with the surface's own
    /// size if it has one (a window) and with this size otherwise; from this
    /// call on [`size`](Self::size) says which. Call it whenever the window
    /// system reports a new size: not every driver notices by itself.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if let Target::Present(p) = &mut self.target {
            if p.lost {
                return Err(GpuError::SurfaceLost);
            }
            p.requested = (width, height);
            p.stale = true;
            return self.measure_surface();
        }
        self.gpu.check_image(width, height, self.format, OFFSCREEN_USAGE)?;
        // A frame that timed out may still be rendering into the target.
        self.start_clock();
        self.wait_for_all(&mut 0)?;
        self.release_what_has_its_size();
        match &mut self.target {
            Target::Present(_) => unreachable!("returned above"),
            Target::Offscreen { image, framebuffer } => {
                self.readback_state = Readback::Empty;
                // SAFETY: the handles are the engine's own (or null) and are
                // replaced by null as they are destroyed; after
                // `wait_for_all` no command buffer uses them.
                unsafe {
                    self.gpu.destroy_framebuffer(core::mem::replace(framebuffer, VkFramebuffer::NULL));
                    self.gpu.destroy_image(core::mem::replace(image, Image::NULL));
                    self.gpu.destroy_host_buffer(core::mem::replace(&mut self.readback, HostBuffer::NULL));
                }
                (self.width, self.height) = (width, height);
                *image = self.gpu.create_image(width, height, self.format, OFFSCREEN_USAGE)?;
                // SAFETY: the engine's pass and the view just created, same format and size.
                *framebuffer = unsafe { self.gpu.create_framebuffer(self.render_pass, image.view, width, height)? };
                let bytes = width as u64 * height as u64 * self.bytes_per_pixel as u64;
                self.readback = self.gpu.create_host_buffer(bytes, VK_BUFFER_USAGE_TRANSFER_DST_BIT)?;
                self.fit_land()
            }
        }
    }

    /// Gives the engine the corners of a land (`atlas_land::Land::new`), of which it
    /// keeps a copy in the GPU's memory, or takes it away. Only an engine that has
    /// a land renders frames with tiles of it. Without one (as an engine starts)
    /// nothing of it exists: no buffer, no image, no program.
    ///
    /// The land there was is gone first, for which the frames in flight are waited
    /// for. If they cannot be waited for ([`GpuError::Timeout`], or worse) it stays.
    /// After an error from then on there is none, and the engine goes on without.
    pub fn set_land(&mut self, corners: Option<&Corners>) -> Result<(), GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if self.land.is_some() {
            self.start_clock();
            self.wait_for_all(&mut 0)?;
            // Some of them may have been made for the land's pass.
            self.destroy_retired(u64::MAX);
            self.drop_land();
        }
        let Some(corners) = corners else { return Ok(()) };
        if self.ground.is_some() {
            return Err(GpuError::InvalidArgument("land on a ground with a surface"));
        }
        let land = self.land.insert(LandLayer::new(
            &mut self.gpu,
            corners,
            self.format,
            self.target.pass_end(),
            self.cover.as_ref().map(|cover| &cover.sheets),
        )?);
        let joined = self.stars.as_mut().map_or(Ok(()), |stars| stars.join(&mut self.gpu, &land.bindings));
        let joined = joined.and_then(|()| self.join_relief());
        // No frame will be drawn any more to images that are stale: the engine may have the size of
        // the next ones already. Whoever makes those fits the land to them.
        let is_stale = self.waits_for_images();
        joined.and_then(|()| if is_stale { Ok(()) } else { self.fit_land() }).inspect_err(|_| self.drop_land())
    }

    /// Copies corners into one of the slots that the land has for some that come and go
    /// (`atlas_land::blocks`), in place of those that were there. Says whether they are there now. Not
    /// if the last frame was drawn with some of the others, and may be in flight: then again after the
    /// next one. For the frame before that it waits, as the next one would.
    ///
    /// How many bytes it was is in the numbers of the next frame ([`FrameStats::upload_bytes`]).
    pub fn put_corners(&mut self, slot: u32, words: &[u32]) -> Result<bool, GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        self.start_clock();
        let index = match self.target {
            Target::Offscreen { .. } => 0,
            _ => (self.frame_index + 1) % FRAMES_IN_FLIGHT as u64,
        };
        let mut blocked_ns = 0;
        self.wait_slot(index as usize, &mut blocked_ns)?;
        self.blocked_before += blocked_ns;
        // The first frame that may be in flight still. (Offscreen none is.)
        let some = self.slots.iter().any(|slot| slot.pending);
        let last = if some { (self.frame_index + 2).saturating_sub(FRAMES_IN_FLIGHT as u64) } else { u64::MAX };
        let land = self.land.as_mut().ok_or(GpuError::InvalidArgument("corners for a land that is not there"))?;
        let is_there = land.put(&mut self.gpu, slot, words, last)?;
        self.uploaded += if is_there { size_of_val(words) as u64 } else { 0 };
        Ok(is_there)
    }

    /// Waits until no frame is in flight. Then [`put_corners`](Self::put_corners) refuses none.
    pub fn wait_for_frames(&mut self) -> Result<(), GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        self.start_clock();
        let mut blocked_ns = 0;
        (0..FRAMES_IN_FLIGHT).try_for_each(|index| self.wait_slot(index, &mut blocked_ns))?;
        self.blocked_before += blocked_ns;
        Ok(())
    }

    /// Makes what the land needs, or a ground with a surface, for the images of the target, of which there are
    /// new ones, or none. The next frame is drawn to them.
    fn fit_land(&mut self) -> Result<(), GpuError> {
        let views = self.target.views();
        if views.iter().any(|view| view.is_null()) {
            return Ok(());
        }
        if let Some(ground) = &mut self.ground {
            ground.fit(&mut self.gpu, views, self.width, self.height)?;
        }
        self.land.as_mut().map_or(Ok(()), |land| land.fit(&mut self.gpu, views, self.width, self.height))
    }

    /// Whether frames may have something that stands ([`Frame::deep`]). Without (as an engine starts)
    /// nothing exists that this takes. With it nothing does either until a frame has something that
    /// stands: then the engine makes a pass with a depth buffer and four samples for a pixel, and the
    /// programs for it. The images of that pass go again when nothing has stood in 60 frames.
    ///
    /// A device without such a depth buffer refuses ([`GpuError::UnsupportedFormat`]). If there is no room for
    /// those images, frames that need them get [`GpuError::NoDepth`]. That is not tried again before the target
    /// has another size, or depth was taken away and given back. To take it away the frames in flight are
    /// waited for. If they cannot be waited for ([`GpuError::Timeout`], or worse) it stays.
    pub fn set_depth(&mut self, on: bool) -> Result<(), GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if on == self.depth.is_some() {
            return Ok(());
        }
        if on {
            self.gpu.check_depth()?;
            self.depth = Some(DepthLayer::NEW);
            return Ok(());
        }
        self.start_clock();
        self.wait_for_all(&mut 0)?;
        // Some of them may have been made for its passes.
        self.destroy_retired(u64::MAX);
        self.drop_depth();
        Ok(())
    }

    /// Destroys all that is for frames in which something stands. No frame in flight uses any of that.
    fn drop_depth(&mut self) {
        let Some(mut depth) = self.depth.take() else { return };
        if let Some(world) = &mut self.world {
            world.part(&mut self.gpu, &scaled::DEEP);
        }
        self.forget_programs(|c| c.deep);
        if let Some(names) = &mut self.names {
            names.flatten(&mut self.gpu);
        }
        #[cfg(feature = "panel")]
        if let Some(panel) = &mut self.panel {
            panel.flatten(&mut self.gpu);
        }
        if let Some(land) = &mut self.land {
            land.flatten(&mut self.gpu);
        }
        depth.destroy(&mut self.gpu);
    }

    /// Makes the pass that `frame` needs because something stands in it, unless it is there. With land
    /// come the programs of the land's: returns how many were made. The engine has land if the frame has.
    fn make_deep_pass(&mut self, frame: &Frame) -> Result<u32, GpuError> {
        let (gpu, end) = (&mut self.gpu, self.target.pass_end());
        let depth = self.depth.as_mut().ok_or(GpuError::FrameMismatch)?;
        match self.land.as_mut().filter(|_| frame.draws_ground()) {
            Some(land) => land.deepen(gpu, end, frame.draws_lines()),
            None => depth.make_pass(gpu, self.format, end).map(|()| 0),
        }
    }

    /// Makes the images of depth, and what connects them with those of the target, unless they are there.
    /// `frame` is drawn to those now, and its pass has been made.
    fn make_deep_images(&mut self, frame: &Frame) -> Result<(), GpuError> {
        let depth = self.depth.as_mut().ok_or(GpuError::FrameMismatch)?;
        if depth.has_no_room {
            return Err(GpuError::NoDepth);
        }
        depth.last_used = self.frame_index;
        let (gpu, views) = (&mut self.gpu, self.target.views());
        let made =
            depth.fit(gpu, self.format, self.width, self.height).and_then(|()| match self.land.as_mut().filter(|_| frame.draws_ground()) {
                Some(land) => land.connect(gpu, views, &depth.images, frame.draws_lines(), [self.width, self.height]),
                None => depth.connect(gpu, views, self.width, self.height),
            });
        // These are the largest images there are. Without them other frames can be drawn all the same.
        made.map_err(|_| {
            depth.has_no_room = true;
            GpuError::NoDepth
        })
    }

    /// The images of depth go when no frame has needed them for long. Every frame up to the one before the
    /// last is complete.
    fn let_depth_rest(&mut self) {
        let now = self.frame_index;
        let rests = |depth: &&mut DepthLayer| !depth.images.color.view.is_null() && now - depth.last_used > depth::REST;
        let Some(depth) = self.depth.as_mut().filter(rests) else { return };
        if let Some(world) = &mut self.world {
            world.part(&mut self.gpu, &scaled::DEEP);
        }
        if let Some(land) = &mut self.land {
            land.disconnect(&mut self.gpu);
        }
        depth.release(&mut self.gpu);
    }

    /// Destroys the land and the programs that draw with it. No frame in flight
    /// uses any of that.
    fn drop_land(&mut self) {
        let Some(mut land) = self.land.take() else { return };
        if let Some(world) = &mut self.world {
            world.part(&mut self.gpu, &scaled::ON_LAND);
        }
        self.leave_first_set();
        land.destroy(&mut self.gpu);
    }

    /// Gives the engine the ground as a surface (`atlas_ground::Maker`), of whose heights it keeps a copy in the GPU's
    /// memory, or takes it away. Only an engine that has it renders frames with pieces of it. Without (as an engine starts)
    /// nothing of it exists: no buffer, no image, no pass, no program.
    ///
    /// There is no land on it yet: an engine with a land refuses it, and one that has it refuses a land. A device without a
    /// depth buffer that can be drawn to refuses ([`GpuError::UnsupportedFormat`]).
    ///
    /// What there was is gone first, as in [`set_land`](Self::set_land), and after an error from then on there is none.
    pub fn set_ground(&mut self, surface: Option<&Surface>) -> Result<(), GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if self.ground.is_some() {
            self.start_clock();
            self.wait_for_all(&mut 0)?;
            // Some of them may have been made for its pass.
            self.destroy_retired(u64::MAX);
            self.drop_ground();
        }
        let Some(surface) = surface else { return Ok(()) };
        if self.land.is_some() {
            return Err(GpuError::InvalidArgument("a ground with a surface under a land"));
        }
        let ground = self.ground.insert(GroundLayer::new(
            &mut self.gpu,
            surface,
            self.format,
            self.target.pass_end(),
            self.photos.as_ref().map(|photos| &photos.sheets),
        )?);
        let joined = self.stars.as_mut().map_or(Ok(()), |stars| stars.join(&mut self.gpu, &ground.bindings));
        let joined = joined.and_then(|()| self.join_relief());
        // (As for a land.)
        let is_stale = self.waits_for_images();
        joined.and_then(|()| if is_stale { Ok(()) } else { self.fit_land() }).inspect_err(|_| self.drop_ground())
    }

    /// Whether a frame with pieces of the ground draws them a second time, to count in each pixel what is behind the ground, as areas on it
    /// will be counted one day. Nobody reads the count yet, and the picture stays as it is: this is there to find out what it costs
    /// (`atlas --measure`). An engine starts without, and so does a ground. A device whose depth buffers have no room for a count
    /// refuses ([`GpuError::UnsupportedFormat`]) and changes nothing. After another error there is no ground.
    pub fn count_behind_ground(&mut self, counts: bool) -> Result<(), GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if self.ground.as_ref().is_none_or(|ground| ground.counts() == counts) {
            return Ok(());
        }
        if counts {
            self.gpu.check_counting()?;
        }
        self.start_clock();
        self.wait_for_all(&mut 0)?;
        self.destroy_retired(u64::MAX);
        // (What is drawn after the ground is made for its pass.)
        self.forget_after_others();
        if let Some(world) = &mut self.world {
            world.part(&mut self.gpu, &scaled::ON_GROUND);
        }
        let end = self.target.pass_end();
        let made = self.ground.as_mut().map_or(Ok(()), |ground| ground.count(&mut self.gpu, counts, end));
        let is_stale = self.waits_for_images();
        made.and_then(|()| if is_stale { Ok(()) } else { self.fit_land() }).inspect_err(|_| self.drop_ground())
    }

    /// Whether the images of the window are gone, or about to be: nothing is made for them any more.
    fn waits_for_images(&self) -> bool {
        matches!(&self.target, Target::Present(p) if p.stale || p.lost)
    }

    /// Destroys the ground's surface and the programs that draw in its pass. No frame in flight uses any of that.
    fn drop_ground(&mut self) {
        let Some(mut ground) = self.ground.take() else { return };
        if let Some(world) = &mut self.world {
            world.part(&mut self.gpu, &scaled::ON_GROUND);
        }
        self.leave_first_set();
        ground.destroy(&mut self.gpu);
    }

    /// Destroys the programs that draw after something else in their pass, and what was made for those that read the land,
    /// or the ground's surface, and something else. No frame in flight uses any of that.
    fn leave_first_set(&mut self) {
        self.forget_after_others();
        if let Some(stars) = &mut self.stars {
            stars.part(&mut self.gpu);
        }
        if let Some(relief) = &mut self.relief {
            relief.part(&mut self.gpu, 0);
        }
        if let Some(air) = &mut self.air {
            air.part(&mut self.gpu, 0);
        }
    }

    /// Destroys the programs that draw after something else in their pass. No frame in flight uses them.
    fn forget_after_others(&mut self) {
        if let Some(names) = &mut self.names {
            // (In such a pass, what is seen is drawn after something else.)
            names.forget(&mut self.gpu, 1);
        }
        #[cfg(feature = "panel")]
        if let Some(panel) = &mut self.panel {
            panel.forget(&mut self.gpu, 1);
        }
        self.forget_programs(|c| c.subpass > 0);
    }

    /// What the globe's program finds in the first of its sets: the mask of the land, or how far away the ground's surface is.
    fn first_set(&self) -> Option<&Bindings> {
        let land = self.land.as_ref().map(|land| &land.bindings);
        land.or(self.ground.as_ref().map(|ground| &ground.bindings))
    }

    /// Lets the engine have light and shadow on the ground, or takes them away. Without (as an engine
    /// starts) nothing of them exists: no image, no buffer, no program. With them the engine has an
    /// image of this size, with nothing in it yet. It says which tile it wants next
    /// ([`wanted_slopes`](Self::wanted_slopes)), and every frame brings into the image what it was given
    /// before ([`give_slopes`](Self::give_slopes)). Once it is full, frames bring nothing any more, and
    /// the buffer that they did it with is gone.
    ///
    /// What there was is gone first, as in [`set_land`](Self::set_land), and after an error from then on
    /// there is none.
    pub fn set_relief(&mut self, size: Option<ReliefSize>) -> Result<(), GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if self.relief.is_some() {
            self.start_clock();
            self.wait_for_all(&mut 0)?;
            self.destroy_retired(u64::MAX);
            self.drop_relief();
        }
        if let Some(size) = size {
            let places = if matches!(self.target, Target::Offscreen { .. }) { 1 } else { FRAMES_IN_FLIGHT + 1 };
            self.relief = Some(ReliefLayer::new(&mut self.gpu, size, places)?);
            self.join_relief().inspect_err(|_| self.drop_relief())?;
        }
        Ok(())
    }

    /// Lets the engine have what covers the ground, or takes it away. Without (as an engine starts) nothing of it exists: no image, no
    /// buffer, no program. With it the engine has an image with so many places, with nothing in them yet
    /// ([`give_cover`](Self::give_cover)), of which the globe's program knows what it is told ([`tell_cover`](Self::tell_cover)).
    ///
    /// The land leads its programs there, so this is for an engine without land: it comes before
    /// [`set_land`](Self::set_land). What there was is gone first, and after an error there is none.
    pub fn set_cover(&mut self, size: Option<CoverSize>) -> Result<(), GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if self.land.is_some() {
            return Err(GpuError::InvalidArgument("what covers the land comes before the land, and goes after it"));
        }
        self.drop_sheets(false)?;
        self.cover = size.map(|size| self.sheets(CellKind::Number, size)).transpose()?;
        Ok(())
    }

    /// Lets the engine have photos of the ground, or takes them away, as [`set_cover`](Self::set_cover) does with what covers it
    /// ([`give_photo`](Self::give_photo), [`tell_photos`](Self::tell_photos)). They lie on a ground with a surface, so they come before
    /// [`set_ground`](Self::set_ground).
    pub fn set_photos(&mut self, size: Option<CoverSize>) -> Result<(), GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if self.ground.is_some() {
            return Err(GpuError::InvalidArgument("photos of the ground come before it, and go after it"));
        }
        self.drop_sheets(true)?;
        self.photos = size.map(|size| self.sheets(CellKind::Colour, size)).transpose()?;
        Ok(())
    }

    fn sheets(&mut self, kind: CellKind, size: CoverSize) -> Result<CoverLayer, GpuError> {
        let rooms = if matches!(self.target, Target::Offscreen { .. }) { 1 } else { FRAMES_IN_FLIGHT + 1 };
        CoverLayer::new(&mut self.gpu, kind, size, rooms)
    }

    /// Destroys what covers the ground, or the photos of it, when no frame in flight uses any of it. Nothing is there that shows it.
    fn drop_sheets(&mut self, photos: bool) -> Result<(), GpuError> {
        if (if photos { &self.photos } else { &self.cover }).is_some() {
            self.start_clock();
            self.wait_for_all(&mut 0)?;
            let there = if photos { self.photos.take() } else { self.cover.take() };
            there.into_iter().for_each(|mut there| there.destroy(&mut self.gpu));
        }
        Ok(())
    }

    /// Whether a frame that is built and rendered now can show what covers the ground ([`Scene::cover`]): somebody has told what is
    /// where.
    pub fn cover(&self) -> bool {
        self.cover.as_ref().is_some_and(CoverLayer::is_told)
    }

    /// The same for photos ([`Scene::photos`]).
    pub fn photos(&self) -> bool {
        self.photos.as_ref().is_some_and(CoverLayer::is_told)
    }

    /// Whether the next frame can bring one more tile along ([`give_cover`](Self::give_cover)). If not, ask again after it.
    pub fn takes_cover(&self) -> bool {
        self.cover.as_ref().is_some_and(CoverLayer::has_room)
    }

    /// The same for one of photos.
    pub fn takes_photos(&self) -> bool {
        self.photos.as_ref().is_some_and(CoverLayer::has_room)
    }

    /// Gives the engine the cells of a tile for one of the places. It keeps a copy, and the next frame brings it into the image, in
    /// place of what is there. Frames in flight still see that.
    pub fn give_cover(&mut self, place: u32, cells: &Cells) -> Result<(), GpuError> {
        let cover = self.cover.as_mut().ok_or(GpuError::InvalidArgument("cells for an engine without cover"))?;
        cover.take(place, cells.as_bytes())
    }

    /// The same for a tile of photos: red, green and blue as sRGB and how much of the photo counts, a byte each, for all cells of a tile
    /// and one of the neighbours' on every side.
    pub fn give_photo(&mut self, place: u32, cells: &[u8]) -> Result<(), GpuError> {
        self.photos.as_mut().ok_or(GpuError::InvalidArgument("cells for an engine without photos"))?.take(place, cells)
    }

    /// What the globe's program is told about the places, from the next frame on.
    pub fn tell_cover(&mut self, table: &Table) -> Result<(), GpuError> {
        self.cover.as_mut().ok_or(GpuError::InvalidArgument("a table for an engine without cover"))?.tell(table);
        Ok(())
    }

    /// The same for photos.
    pub fn tell_photos(&mut self, table: &Table) -> Result<(), GpuError> {
        self.photos.as_mut().ok_or(GpuError::InvalidArgument("a table for an engine without photos"))?.tell(table);
        Ok(())
    }

    /// Gives the engine stars, of which it keeps a copy in the GPU's memory, or takes them away. Only an
    /// engine that has stars renders frames with some of them. Without any (as an engine starts)
    /// nothing of them exists.
    ///
    /// What there was is gone first, as in [`set_land`](Self::set_land), and after an error from
    /// then on there are none.
    pub fn set_stars(&mut self, stars: Option<&Stars>) -> Result<(), GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if self.stars.is_some() {
            self.start_clock();
            self.wait_for_all(&mut 0)?;
            self.destroy_retired(u64::MAX);
            self.drop_stars();
        }
        if let Some(stars) = stars {
            // (Not `first_set`: that borrows all of the engine.)
            let land = self.land.as_ref().map(|land| &land.bindings);
            let first = land.or(self.ground.as_ref().map(|ground| &ground.bindings));
            self.stars = Some(StarLayer::new(&mut self.gpu, stars, first)?);
            self.join_relief().inspect_err(|_| self.drop_stars())?;
        }
        Ok(())
    }

    /// How light and shadow on the ground can be read by a frame that is built and rendered now
    /// ([`Scene::relief`]). 0 if not at all: there are none, or not even the coarsest level of them was
    /// given to the engine yet. From then on the picture gets finer with every level that is complete.
    pub fn relief(&self) -> u32 {
        self.relief.as_ref().map_or(0, ReliefLayer::cells)
    }

    /// The tile whose slopes the engine wants now ([`give_slopes`](Self::give_slopes)): as long as there
    /// is one, the next frame can bring more tiles along. `None` if it has all of them, or if it has as
    /// many as a frame may bring ([`ReliefSize::at_once`]); then ask again after the next frame.
    pub fn wanted_slopes(&self) -> Option<Tile> {
        self.relief.as_ref().and_then(ReliefLayer::wants)
    }

    /// Gives the engine the slopes of the tile that it wants. It keeps a copy, and the next frame brings
    /// it into the image. Those of another tile are refused.
    pub fn give_slopes(&mut self, slopes: &Slopes) -> Result<(), GpuError> {
        self.relief.as_mut().ok_or(GpuError::InvalidArgument("slopes for an engine without relief"))?.take(slopes)
    }

    /// Whether [`render`](Self::render) has just refused a frame because the table that it reads the air from could not be made, or
    /// the image that it reads northern lights from: for want of memory, or because a driver does not do what it should. That does not
    /// end the engine, as other errors do: one without either can be drawn ([`parts`](Self::parts)). The next that has one asks for it
    /// again.
    pub fn lacks_table(&self) -> bool {
        self.lacks_table
    }

    /// What a picture has on here, of what somebody wants. `has_tables`: whether what the air and northern lights come out of can
    /// be made ([`lacks_table`](Self::lacks_table)). If not, every pixel works them out itself. That takes longer, and is no
    /// reason not to show the globe.
    ///
    /// PowerVR's GPUs draw northern lights wrongly that every pixel works out (`docs/DRIVERS.md`). There they come out of their image from
    /// however far away, and where there can be none, there are no lights. (Whoever switches the image off sees what such a GPU makes of
    /// them.)
    pub fn parts(&self, features: Features, has_tables: bool) -> Features {
        air::parts_for_driver(features, self.device().vendor, has_tables)
    }

    /// Makes what the globe's program finds light and shadow with when it reads the land or the stars too, or both, as
    /// far as there are any.
    fn join_relief(&mut self) -> Result<(), GpuError> {
        let land = self.land.as_ref().map(|land| &land.bindings);
        let first = land.or(self.ground.as_ref().map(|ground| &ground.bindings));
        let others = [first, self.stars.as_ref().map(StarLayer::bindings)];
        self.relief.as_mut().map_or(Ok(()), |relief| relief.join(&mut self.gpu, others))
    }

    /// Destroys light and shadow and the programs that read them. No frame in flight uses any of
    /// that.
    fn drop_relief(&mut self) {
        let Some(mut relief) = self.relief.take() else { return };
        self.forget_programs(|c| atlas_globe::reads_relief(&c.key));
        if let Some(air) = &mut self.air {
            air.part(&mut self.gpu, 2);
        }
        relief.destroy(&mut self.gpu);
    }

    /// Destroys the stars and the programs that read them. No frame in flight uses any of that.
    fn drop_stars(&mut self) {
        let Some(mut stars) = self.stars.take() else { return };
        self.forget_programs(|c| atlas_globe::reads_stars(&c.key));
        if let Some(relief) = &mut self.relief {
            relief.part(&mut self.gpu, 1);
        }
        if let Some(air) = &mut self.air {
            air.part(&mut self.gpu, 1);
        }
        stars.destroy(&mut self.gpu);
    }

    /// Destroys the table of the air and the programs that read it. No frame in flight uses any of that.
    fn drop_air(&mut self) {
        let Some(mut air) = self.air.take() else { return };
        self.forget_programs(|c| atlas_globe::reads_tables(&c.key));
        air.destroy(&mut self.gpu);
    }

    /// Gives the engine houses (`atlas_houses::Maker`), of whose meshes it keeps a copy in the GPU's memory,
    /// or takes them away. Only an engine that has houses renders frames with some of them, and it has to
    /// have depth ([`set_depth`](Self::set_depth)). Without any (as an engine starts) nothing of them
    /// exists: no buffer, no program.
    ///
    /// What there was is gone first, as in [`set_land`](Self::set_land), and after an error from
    /// then on there are none.
    pub fn set_houses(&mut self, meshes: Option<&Meshes>) -> Result<(), GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if self.houses.is_some() {
            self.start_clock();
            self.wait_for_all(&mut 0)?;
            self.destroy_retired(u64::MAX);
            self.drop_houses();
        }
        if let Some(meshes) = meshes {
            self.houses = Some(HouseLayer::new(&mut self.gpu, meshes)?);
        }
        Ok(())
    }

    /// Destroys the houses and their programs. No frame in flight uses any of that.
    fn drop_houses(&mut self) {
        let Some(mut houses) = self.houses.take() else { return };
        self.forget_programs(|c| c.key.shader == atlas_houses::SHADER_ID);
        houses.destroy(&mut self.gpu);
    }

    /// Destroys these programs. No frame in flight uses them.
    fn forget_programs(&mut self, these: fn(&CachedPipeline) -> bool) {
        for slot in &mut self.pipelines {
            if let Some(c) = slot.take_if(|c| these(c)) {
                // SAFETY: a pipeline in the cache is live, and it leaves the cache;
                // nothing uses it, per the contract above.
                unsafe { self.gpu.destroy_pipeline(c.pipeline) };
            }
        }
    }

    /// The layout that a program is made for, and drawn with. The engine has what the program reads.
    fn layout_for(&self, key: &PipelineKey) -> VkPipelineLayout {
        if let Some(houses) = self.houses.as_ref().filter(|_| key.shader == atlas_houses::SHADER_ID) {
            return houses.bindings.layout;
        }
        let first = self.first_set().filter(|_| atlas_globe::reads_land(key) || atlas_globe::reads_ground(key));
        let stars = self.stars.as_ref().filter(|_| atlas_globe::reads_stars(key));
        let relief = self.relief.as_ref().filter(|_| atlas_globe::reads_relief(key));
        if let Some(air) = self.air.as_ref().filter(|_| atlas_globe::reads_tables(key)) {
            return air.layout([first.is_some(), stars.is_some(), relief.is_some()]);
        }
        match (relief, stars) {
            (Some(relief), _) => relief.layout([first.is_some(), stars.is_some()]),
            (_, Some(stars)) => stars.layout(first.is_some()),
            _ => first.map_or(self.layout, |first| first.layout),
        }
    }

    /// Gives the engine names and the letters they consist of (`atlas_names::Names::new`), of which
    /// it keeps a copy in the GPU's memory, or takes them away. Only an engine that has names renders
    /// frames with some of them. Without any (as an engine starts) nothing of them exists: no
    /// buffer, no program.
    ///
    /// What there was is gone first, as in [`set_land`](Self::set_land), and after an error from
    /// then on there are none.
    pub fn set_names(&mut self, words: Option<&Words>) -> Result<(), GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if self.names.is_some() {
            self.start_clock();
            self.wait_for_all(&mut 0)?;
            self.drop_names();
        }
        if let Some(words) = words {
            self.names = Some(NameLayer::new(&mut self.gpu, words)?);
        }
        Ok(())
    }

    /// Destroys the names. No frame in flight uses any of them.
    fn drop_names(&mut self) {
        if let Some(mut names) = self.names.take() {
            names.destroy(&mut self.gpu);
        }
    }

    /// The pass that draws `frame`, and which part of it draws what is seen. The engine has land if
    /// the frame has, and depth, and the ground.
    fn last_part(&self, frame: &Frame) -> LastPart {
        if let Some(ground) = self.ground.as_ref().filter(|_| !frame.pieces().is_empty()) {
            return LastPart { pass: ground.pass, subpass: 1, deep: false, turn: self.turn() };
        }
        let (pass, subpass) = match self.land.as_ref().filter(|_| frame.draws_ground()) {
            Some(land) => land.pass(frame.draws_lines(), frame.deep),
            None => (self.pass_without_land(frame.deep), 0),
        };
        LastPart { pass, subpass, deep: frame.deep, turn: self.turn() }
    }

    /// Where the names of `frame` and its panel are drawn: after all else in the last part of its pass, or if its world is
    /// enlarged, after that, in the pass that does it.
    fn upper_part(&self, frame: &Frame) -> LastPart {
        match frame.world {
            None => self.last_part(frame),
            Some(_) => LastPart { pass: self.render_pass, subpass: 0, deep: false, turn: self.turn() },
        }
    }

    /// `deep`: for frames in which something stands. The engine has depth then.
    fn pass_without_land(&self, deep: bool) -> VkRenderPass {
        self.depth.as_ref().filter(|_| deep).map_or(self.render_pass, |depth| depth.pass)
    }

    /// Returns the pipeline for `key`, creating it on first use. `to`: where it draws.
    ///
    /// The caller has checked the packet the key belongs to with its part's
    /// `check_packet`, or the houses, so its settings are valid, and that there is land if it
    /// draws with that, which is what `to` is for then, that there are stars, light and shadow
    /// on the ground, and a table of the air.
    fn pipeline_for(&mut self, key: &PipelineKey, to: LastPart, stats: &mut FrameStats) -> Result<VkPipeline, GpuError> {
        let now = self.frame_index;
        let LastPart { pass, subpass, deep, .. } = to;
        if let Some(c) = self.pipelines.iter_mut().flatten().find(|c| c.key == *key && (c.subpass, c.deep) == (subpass, deep)) {
            c.last_used = now;
            return Ok(c.pipeline);
        }
        let mut room = [0; GLOBE_VERT.len() + GLOBE_FRAG.len()];
        let (vert, frag) = programs(key, &mut room)?;
        // A free slot, else the least recently used pipeline that the current
        // frame is not using (one always exists: MAX_PIPELINES >= MAX_PACKETS).
        let slot = match self.pipelines.iter().position(Option::is_none) {
            Some(free) => free,
            None => {
                let (victim, old) = self
                    .pipelines
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, c)| c.map(|c| (idx, c)))
                    .filter(|(_, c)| c.last_used != now)
                    .min_by_key(|(_, c)| c.last_used)
                    .expect("pipeline cache full of pipelines used by this frame");
                self.retire(old.pipeline)?;
                self.pipelines[victim] = None;
                victim
            }
        };
        if let Some(air) = self.air.as_mut().filter(|_| atlas_globe::reads_tables(key)) {
            // (Not `first_set`: that borrows all of the engine.)
            let first = self.land.as_ref().map(|land| &land.bindings).or(self.ground.as_ref().map(|ground| &ground.bindings));
            let first = first.filter(|_| atlas_globe::reads_land(key) || atlas_globe::reads_ground(key));
            let stars = self.stars.as_ref().filter(|_| atlas_globe::reads_stars(key));
            let relief = self.relief.as_ref().filter(|_| atlas_globe::reads_relief(key));
            air.join(&mut self.gpu, [first, stars.map(StarLayer::bindings)], relief.map(ReliefLayer::cube))?;
        }
        let layout = self.layout_for(key);
        // SAFETY: the layout and the pass are the engine's own live objects.
        // The programs are what `glslc` produced from this repository's shaders
        // for Vulkan 1.1, and the device is no older. They have an entry point
        // `main`, use only the push-constant block of that layout, and the mask,
        // the lines, the stars, the image of slopes, the table of the air and the image of the aurora if the key says so
        // (then there are some, see above), or the meshes of houses, and write one colour. Cut in
        // any way they are valid (`xtask shaders` asks `spirv-val`), and `check_packet`
        // accepted the settings (see above).
        let words = houses::InWords { key, deep };
        let desc = ScreenPipelineDesc { what: if TELLS { &words } else { &"" }, vert, frag, layout, render_pass: pass, subpass, deep };
        let pipeline = unsafe {
            if key.shader == atlas_houses::SHADER_ID {
                self.gpu.create_standing_pipeline(&desc)
            } else if atlas_globe::draws_points(key) {
                self.gpu.create_brightest_pipeline(&desc)
            } else {
                self.gpu.create_screen_pipeline(&desc)
            }
        }?;
        self.pipelines[slot] = Some(CachedPipeline { key: *key, subpass, deep, pipeline, last_used: now });
        stats.pipelines_created += 1;
        Ok(pipeline)
    }

    /// Checks every packet of `frame` and finds its pipeline, and those of its houses. Nothing of a
    /// frame reaches Vulkan before this has accepted all of it.
    fn resolve_pipelines(&mut self, frame: &Frame, out: &mut Resolved, stats: &mut FrameStats) -> Result<(), GpuError> {
        for packet in frame.packets() {
            match packet.key.shader {
                atlas_globe::SHADER_ID => atlas_globe::check_packet(packet).map_err(GpuError::InvalidArgument)?,
                _ => return Err(GpuError::InvalidArgument("a packet names a program that does not exist")),
            }
            let there_is = (frame.draws_ground(), frame.draws_ice());
            if (atlas_globe::reads_land(&packet.key), atlas_globe::reads_ice(&packet.key)) != there_is {
                return Err(GpuError::InvalidArgument("a packet and the frame disagree about whether there is land, or ice"));
            }
            if Line::ALL.into_iter().any(|line| atlas_globe::reads_lines(&packet.key, line) != frame.draws_lines_of(line)) {
                return Err(GpuError::InvalidArgument("a packet and the frame disagree about whether there are rivers, borders or roads"));
            }
            if atlas_globe::reads_ground(&packet.key) == frame.pieces().is_empty() {
                return Err(GpuError::InvalidArgument("a packet and the frame disagree about whether the ground has a surface"));
            }
            if atlas_globe::reads_stars(&packet.key) {
                self.stars.as_ref().ok_or(GpuError::FrameMismatch)?.check(packet)?;
            }
            if atlas_globe::reads_cover(&packet.key) != frame.cover {
                return Err(GpuError::InvalidArgument("a packet and the frame disagree about what covers the ground"));
            }
            if atlas_globe::reads_photos(&packet.key) != frame.photos {
                return Err(GpuError::InvalidArgument("a packet and the frame disagree about photos of the ground"));
            }
            if !atlas_globe::has_relief_of(&packet.key, frame.relief) {
                return Err(GpuError::InvalidArgument("a packet and the frame disagree about light and shadow on the ground"));
            }
            if atlas_globe::reads_air_table(&packet.key) != frame.air.is_some() {
                return Err(GpuError::InvalidArgument("a packet and the frame disagree about whether there is a table of the air"));
            }
            if atlas_globe::reads_aurora(&packet.key) != frame.aurora.is_some() {
                return Err(GpuError::InvalidArgument("a packet and the frame disagree about whether there is an image of the aurora"));
            }
        }
        if let Some(aurora) = &frame.aurora {
            atlas_globe::aurora::check(aurora, [self.width, self.height]).map_err(GpuError::InvalidArgument)?;
            if frame.packets().is_empty() {
                return Err(GpuError::InvalidArgument("an image of the aurora that nobody reads"));
            }
        }
        if frame.moon_air.is_some() && frame.air.is_none() {
            return Err(GpuError::InvalidArgument("a table of the air for the light of the Moon, and none for that of the sun"));
        }
        if frame.relief > 0 && frame.relief != self.relief() {
            return Err(GpuError::FrameMismatch);
        }
        if frame.cover && !(frame.draws_ground() && self.cover()) || frame.photos && !(!frame.pieces().is_empty() && self.photos()) {
            return Err(GpuError::FrameMismatch);
        }
        if frame.draws_ground() {
            let land = self.land.as_mut().ok_or(GpuError::FrameMismatch)?;
            land.check(frame, self.target.views().len(), self.frame_index)?;
        }
        if !frame.pieces().is_empty() {
            self.ground.as_ref().ok_or(GpuError::FrameMismatch)?.check(frame, self.target.views().len())?;
        }
        let is_named = !frame.drawn_names().is_empty();
        if is_named {
            self.names.as_ref().ok_or(GpuError::FrameMismatch)?.check(frame)?;
        }
        if !frame.drawn_houses().is_empty() {
            self.houses.as_ref().ok_or(GpuError::FrameMismatch)?.check(frame)?;
        }
        if frame.deep {
            stats.pipelines_created += self.make_deep_pass(frame)?;
        }
        if let Some(world) = frame.world {
            stats.pipelines_created += self.prepare_world(world)?;
        }
        let (to, upper) = (self.last_part(frame), self.upper_part(frame));
        if let Some(names) = self.names.as_mut().filter(|_| is_named) {
            // SAFETY: the engine's own live pass, or one of the land's.
            stats.pipelines_created += unsafe { names.prepare(&mut self.gpu, upper)? } as u32;
        }
        #[cfg(feature = "panel")]
        {
            stats.pipelines_created += self.prepare_panel(frame, upper)?;
        }
        if frame.air.is_some() || frame.aurora.is_some() {
            self.lacks_table = true; // until there is all of it
            let size = (self.width, self.height);
            stats.pipelines_created += match &mut self.air {
                Some(air) => air.add(&mut self.gpu, self.layout, frame, size)?,
                none => {
                    let (air, made) = AirLayer::new(&mut self.gpu, self.layout, frame, size)?;
                    *none = Some(air);
                    made
                }
            };
            self.lacks_table = false;
        }
        for (slot, packet) in out.packets.iter_mut().zip(frame.packets()) {
            *slot = self.pipeline_for(&packet.key, to, stats)?;
        }
        let houses = self.houses.as_ref().filter(|_| !frame.drawn_houses().is_empty());
        let keys = houses.map_or([None; 2], |houses| houses.keys(frame));
        for (slot, key) in out.houses.iter_mut().zip(keys) {
            if let Some(key) = key {
                *slot = self.pipeline_for(&key, to, stats)?;
            }
        }
        Ok(())
    }

    /// Destroys a pipeline that leaves the cache, now if nothing can be using
    /// it, else once the frames in flight are done. After an error it is
    /// still where it was.
    fn retire(&mut self, pipeline: VkPipeline) -> Result<(), GpuError> {
        if matches!(self.target, Target::Offscreen { .. }) {
            // SAFETY: the pipeline is in the cache, so it is live, and the
            // caller forgets it next. An offscreen frame resolves its
            // pipelines only after the previous frame was waited for, so no
            // command buffer in flight uses it.
            unsafe { self.gpu.destroy_pipeline(pipeline) };
            return Ok(());
        }
        if self.retired_len == MAX_RETIRED {
            // Not reachable (see MAX_RETIRED), but never leak or overflow.
            self.gpu.wait_idle()?;
            self.destroy_retired(u64::MAX);
        }
        self.retired[self.retired_len] = (pipeline, self.frame_index);
        self.retired_len += 1;
        Ok(())
    }

    /// Destroys the retired pipelines that were evicted in frame `up_to` or
    /// earlier. The caller knows that every frame before `up_to` is complete
    /// (or that the device is idle).
    fn destroy_retired(&mut self, up_to: u64) {
        let mut kept = 0;
        for k in 0..self.retired_len {
            let (pipeline, frame) = self.retired[k];
            if frame <= up_to {
                // SAFETY: a retired pipeline is live and referenced only by
                // this list; it was last bound before frame `frame`, and per
                // the contract above those frames are complete.
                unsafe { self.gpu.destroy_pipeline(pipeline) };
            } else {
                self.retired[kept] = (pipeline, frame);
                kept += 1;
            }
        }
        self.retired_len = kept;
    }

    /// Waits until the frame that last used slot `index` has finished.
    fn wait_slot(&mut self, index: usize, blocked_ns: &mut u64) -> Result<(), GpuError> {
        if !self.slots[index].pending {
            return Ok(());
        }
        let fence = self.slots[index].fence;
        let before = Instant::now();
        // SAFETY: the fence is the slot's live fence and was given to a submission.
        let waited = unsafe { (self.gpu.fns().vkWaitForFences)(self.gpu.device(), 1, &fence, VK_TRUE, self.patience()) };
        *blocked_ns += before.elapsed().as_nanos() as u64;
        match waited {
            VK_SUCCESS => {}
            VK_TIMEOUT => {
                if surface::TURNS {
                    self.in_vain = true;
                }
                return Err(GpuError::Timeout);
            }
            result => {
                // Nobody knows any more what the GPU still uses, whoever asked.
                self.failed = true;
                return Err(GpuError::Vk { call: "vkWaitForFences", result });
            }
        }
        // SAFETY: the fence is signalled, so the queue no longer uses it.
        vk("vkResetFences", unsafe { (self.gpu.fns().vkResetFences)(self.gpu.device(), 1, &fence) })?;
        self.slots[index].pending = false;
        if let Some(relief) = &mut self.relief {
            relief.over(&mut self.gpu, index);
        }
        for cover in [&mut self.cover, &mut self.photos].into_iter().flatten() {
            cover.over(index);
        }
        if self.readback_state == Readback::Pending(index) {
            self.readback_state = Readback::Ready;
        }
        self.read_timestamps(index)
    }

    /// Turns the timing of the GPU on or off ([`FrameStats::gpu_ns`]).
    /// Returns whether frames are timed from now on: a device may not be able
    /// to. Off (as an engine starts), nothing of it exists: no query, no
    /// command in any frame.
    pub fn set_gpu_timing(&mut self, on: bool) -> Result<bool, GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if on == self.timing.is_some() {
            return Ok(on);
        }
        if on {
            let info = *self.gpu.info();
            self.timing = self.gpu.create_timestamp_pool(TIMESTAMPS * FRAMES_IN_FLIGHT as u32)?.map(|(pool, t)| Timing {
                t,
                pool,
                mask: u64::MAX >> (64 - info.timestamp_bits.clamp(1, 64)),
                period: info.timestamp_period as f64,
                last_end: None,
                submitted: [false; FRAMES_IN_FLIGHT],
                newest_ns: None,
            });
            return Ok(self.timing.is_some());
        }
        // Out of the way first: nobody wants the times of the last frames.
        let timing = self.timing.take();
        self.start_clock();
        if let Err(e) = self.wait_for_all(&mut 0) {
            self.timing = timing;
            return Err(e);
        }
        if let Some(t) = timing {
            // SAFETY: the engine's own pool; the device is idle.
            unsafe { self.gpu.destroy_query_pool(t.pool) };
        }
        Ok(false)
    }

    /// Reads the timestamps of the frame that used slot `index`, which has
    /// just been waited for.
    fn read_timestamps(&mut self, index: usize) -> Result<(), GpuError> {
        let Some(t) = &mut self.timing else { return Ok(()) };
        if !core::mem::take(&mut t.submitted[index]) {
            return Ok(());
        }
        let mut ticks = [0u64; TIMESTAMPS as usize];
        // SAFETY: the pool is live and holds the slot's queries; the array
        // has room for them at the stride given.
        let result = unsafe {
            (t.t.vkGetQueryPoolResults)(
                self.gpu.device(),
                t.pool,
                index as u32 * TIMESTAMPS,
                TIMESTAMPS,
                size_of_val(&ticks),
                ticks.as_mut_ptr().cast(),
                size_of::<u64>() as u64,
                VK_QUERY_RESULT_64_BIT,
            )
        };
        match result {
            VK_SUCCESS => {
                let [begin, end] = ticks;
                let ns = (busy_ticks(begin, end, t.last_end, t.mask) as f64 * t.period) as u64;
                // No GPU draws a picture in no time. There are phones that say so (docs/DRIVERS.md),
                // and whoever believed them would ask for more and more.
                t.newest_ns = (ns > 0).then_some(ns);
                t.last_end = Some(end);
                Ok(())
            }
            // The frame is finished, so its timestamps should be there. A
            // driver that says otherwise costs a number, not the frame.
            VK_NOT_READY => {
                t.newest_ns = None;
                Ok(())
            }
            result => Err(GpuError::Vk { call: "vkGetQueryPoolResults", result }),
        }
    }

    /// Records the first timestamp of the frame in slot `index`.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass, and slot `index` is not in
    /// flight.
    unsafe fn record_timing_begin(&self, cmd: VkCommandBuffer, index: usize) {
        let Some(t) = &self.timing else { return };
        let first = index as u32 * TIMESTAMPS;
        // SAFETY: per the contract above; the queries exist in the pool.
        unsafe {
            (t.t.vkCmdResetQueryPool)(cmd, t.pool, first, TIMESTAMPS);
            // At the stage where rendering waits for the swapchain image, so
            // that waiting for the display does not count as work.
            (t.t.vkCmdWriteTimestamp)(cmd, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, t.pool, first);
        }
    }

    /// `frame` was submitted in slot `index`: its fence is pending.
    fn mark_submitted(&mut self, index: usize, frame: &Frame) {
        self.slots[index].pending = true;
        if let Some(relief) = &mut self.relief {
            relief.sent(index);
        }
        for cover in [&mut self.cover, &mut self.photos].into_iter().flatten() {
            cover.sent(index);
        }
        if let Some(air) = self.air.as_mut().filter(|_| frame.air.is_some()) {
            air.is_filled(&air::numbers(frame));
        }
        if let Some(t) = &mut self.timing {
            t.submitted[index] = true;
        }
    }

    /// Records the second timestamp.
    ///
    /// # Safety
    /// As for [`record_timing_begin`](Self::record_timing_begin), which was
    /// called for the same command buffer and slot.
    unsafe fn record_timing_end(&self, cmd: VkCommandBuffer, index: usize) {
        let Some(t) = &self.timing else { return };
        // SAFETY: per the contract above.
        unsafe { (t.t.vkCmdWriteTimestamp)(cmd, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, t.pool, index as u32 * TIMESTAMPS + 1) };
    }

    /// Rebuilds the swapchain for the surface's current size. Returns
    /// whether a new one was made: a surface without area has none.
    fn update_swapchain(&mut self, blocked_ns: &mut u64) -> Result<bool, GpuError> {
        let Target::Present(p) = &self.target else { return Ok(false) };
        // Everything that can be found out by asking comes first: an error
        // here leaves the old swapchain in place.
        let caps = self.gpu.surface_capabilities()?;
        let (extent, turn) = image_for(&caps, p, self.gpu.info());
        if !surface::has_area(extent) {
            // `stale` stays set, so every frame looks again.
            (self.width, self.height) = (0, 0);
            if !p.swapchain.is_null() {
                self.release_swapchain(blocked_ns)?;
            }
            return Ok(false);
        }
        // What the surface allows, the device must also be able to do with
        // images of this format and size. Copying out of them (capture) is
        // optional; an error that says nothing about that stays an error.
        let able = |usage| self.gpu.check_image(extent.width, extent.height, self.format, usage);
        able(VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT)?;
        let can_capture = caps.supportedUsageFlags & VK_IMAGE_USAGE_TRANSFER_SRC_BIT != 0
            && match able(VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT) {
                Ok(()) => true,
                Err(GpuError::UnsupportedFormat(_) | GpuError::TargetTooLarge { .. }) => false,
                Err(e) => return Err(e),
            };
        self.wait_for_all(blocked_ns)?;
        self.release_after_idle();
        let Target::Present(p) = &mut self.target else { unreachable!() };
        p.can_capture = can_capture;
        rebuild_swapchain(&mut self.gpu, p, self.render_pass, self.format, &caps, (extent, turn))?;
        (self.width, self.height, self.turn) = (extent.width, extent.height, turn);
        if p.turns() {
            // On Android a surface learns only now what its window is like (or when it is given a
            // picture), and what it said before may be old. It says nothing by itself.
            self.check_whether_stale();
        }
        // (Also if the next frame gets others once more. This one is drawn to these.)
        // These are the largest images there are, and only frames with land need them:
        // without them those get `NoTarget`, and all others are drawn.
        let _without_land = self.fit_land();
        Ok(true)
    }

    /// Destroys what only waited for the frames in flight, and what has the
    /// size of the old swapchain: the capture buffer, and the images of land, aurora and
    /// depth. The device is idle.
    fn release_after_idle(&mut self) {
        self.destroy_retired(u64::MAX);
        self.release_what_has_its_size();
        self.readback_state = Readback::Empty;
        // SAFETY: the engine's own buffer (or null), replaced by null; the
        // caller has waited for the device.
        unsafe { self.gpu.destroy_host_buffer(core::mem::replace(&mut self.readback, HostBuffer::NULL)) };
    }

    /// Destroys the images that are as large as the target, or half as wide and high. No frame is
    /// in flight.
    fn release_what_has_its_size(&mut self) {
        // (The land's framebuffers have images of depth, and the world's have images of all of these.)
        self.release_world();
        if let Some(land) = &mut self.land {
            land.release(&mut self.gpu);
        }
        if let Some(depth) = &mut self.depth {
            depth.release(&mut self.gpu);
            depth.has_no_room = false;
        }
        if let Some(ground) = &mut self.ground {
            ground.release(&mut self.gpu);
        }
        if let Some(air) = &mut self.air {
            air.release(&mut self.gpu);
        }
    }

    /// Destroys the swapchain, if there is one, with everything made for its
    /// images.
    fn release_swapchain(&mut self, blocked_ns: &mut u64) -> Result<(), GpuError> {
        self.wait_for_all(blocked_ns)?;
        self.release_after_idle();
        if let Target::Present(p) = &mut self.target {
            release_images(&mut self.gpu, p);
            // SAFETY: the engine's own swapchain (or null), replaced by null;
            // nothing made from its images is left and the device is idle.
            unsafe { self.gpu.destroy_swapchain(core::mem::replace(&mut p.swapchain, VkSwapchainKHR::NULL)) };
            (p.stale, p.built_for) = (true, None);
        }
        Ok(())
    }

    /// The driver calls the swapchain "suboptimal", or the surface may know more than it did. That
    /// is worth a new one only if the surface has changed since this one was built: some drivers
    /// say it for as long as the screen is turned or scaled, which no new swapchain cures, and
    /// building one for every frame would be ruinous.
    fn check_whether_stale(&mut self) {
        let caps = self.gpu.surface_capabilities();
        let Target::Present(p) = &mut self.target else { return };
        // An error shows again, and is reported, when the next frame rebuilds.
        p.stale |= caps.map_or(true, |c| p.built_for != Some(surface_state(&c, p.requested)));
    }

    /// Renders `frame`.
    ///
    /// Offscreen: waits for the GPU; the pixels are then in
    /// [`pixels`](Self::pixels). Surface: hands the frame to the display and
    /// returns while the GPU may still be working on it; `presents` in the
    /// result is 0 when nothing was presented: the surface has no area, it
    /// changed (the next frame adapts), or the frame was built for a size
    /// the surface no longer has, or for a display that was not turned as it is
    /// now (build the next one for [`size`](Self::size) and
    /// [`turn`](Self::turn)).
    ///
    /// These errors leave the engine usable: [`GpuError::FrameMismatch`]
    /// (the frame was built for another output, for another size of an
    /// offscreen target or turned for one, or with a land, with names, with light and shadow on
    /// the ground, or with depth that the engine does not have),
    /// [`GpuError::InvalidArgument`] (a packet no program
    /// accepts), [`GpuError::Timeout`] (the GPU is still busy; call again),
    /// [`GpuError::SurfaceLost`] (attach another surface),
    /// [`GpuError::TargetTooLarge`] (the surface is larger than the device
    /// can draw), [`GpuError::NoTarget`] (something of the target's size could
    /// not be made, for want of memory; if the frame has land, one without may be drawn all the
    /// same), [`GpuError::NoDepth`] (that was what a frame needs in which something stands; one
    /// in which nothing does is drawn) and [`GpuError::NoSmallerWorld`] (that was what enlarges a world
    /// that is drawn smaller, [`Frame::world`]; one at the scale of 1 is drawn). Any other error is
    /// final: later calls return [`GpuError::Failed`].
    pub fn render(&mut self, frame: &Frame) -> Result<FrameStats, GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if frame.target.output != self.output {
            return Err(GpuError::FrameMismatch);
        }
        let scope = AllocScope::begin();
        let start = Instant::now();
        let mut stats = FrameStats::default();
        let mut blocked_ns = 0u64;
        self.start_clock();
        self.lacks_table = false;
        let result = if matches!(self.target, Target::Offscreen { .. }) {
            self.render_offscreen(frame, &mut stats, &mut blocked_ns)
        } else {
            self.render_surface(frame, &mut stats, &mut blocked_ns)
        };
        self.settle(result)?;
        stats.gpu_wait_ns = blocked_ns + core::mem::take(&mut self.blocked_before);
        // (Besides what the frame itself has copied of the heights.)
        stats.upload_bytes += core::mem::take(&mut self.uploaded);
        stats.gpu_ns = self.timing.as_ref().and_then(|t| t.newest_ns);
        stats.cpu_record_ns = (start.elapsed().as_nanos() as u64).saturating_sub(blocked_ns);
        stats.gpu_mem_bytes = self.gpu.stats().live_bytes;
        stats.heap_allocs = scope.allocs();
        Ok(stats)
    }

    /// Notes what an error means for all that comes after it.
    fn settle(&mut self, result: Result<(), GpuError>) -> Result<(), GpuError> {
        match &result {
            Err(GpuError::SurfaceLost) => self.lose_surface(),
            Ok(())
            | Err(
                GpuError::Timeout
                | GpuError::FrameMismatch
                | GpuError::InvalidArgument(_)
                | GpuError::NoTarget
                | GpuError::NoDepth
                | GpuError::NoSmallerWorld
                | GpuError::TargetTooLarge { .. },
            ) => {}
            // Whatever it was, nothing of it is left, and nothing else needs it.
            Err(_) if self.lacks_table => {}
            Err(_) => self.failed = true,
        }
        result
    }

    /// Makes the programs that a frame like this one needs and that are not there yet, and draws nothing.
    /// The driver has to compile them, and nobody can say how long that takes. Whoever knows what will come
    /// in sight can ask for them while nobody waits for a picture. Then the first frame that shows it makes
    /// none. Returns how many were made.
    ///
    /// The images that a frame needs in which something stands are not made: they are as large as the target
    /// and go when nobody needs them (`docs/parts/depth.md` says what they cost the frame that makes them).
    /// But if its world is to be enlarged ([`Frame::world`]), the image for that is, and it is as large as the target, too.
    ///
    /// Nothing is made if there is no room for more programs beside those of the last frame and those that
    /// were prepared since ([`MAX_PIPELINES`]), and nothing for a display that is turned otherwise than it is
    /// now. The size of the frame does not matter, but for a world that is to be enlarged: there has to be room for that in
    /// the target as it is now. Errors are those of [`render`](Self::render), and mean the same.
    pub fn prepare(&mut self, frame: &Frame) -> Result<u32, GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if frame.target.output != self.output {
            return Err(GpuError::FrameMismatch);
        }
        if matches!(&self.target, Target::Present(p) if p.lost) {
            return Err(GpuError::SurfaceLost); // and with it, it may be, the pass that programs are made for
        }
        let is_offscreen = matches!(self.target, Target::Offscreen { .. });
        if surface::TURNS && self.turn as u32 != frame.turned {
            return if is_offscreen { Err(GpuError::FrameMismatch) } else { Ok(0) };
        }
        let kept = self.pipelines.iter().flatten().filter(|c| c.last_used == self.frame_index).count();
        let houses = if frame.drawn_houses().is_empty() { 0 } else { 2 };
        if kept + frame.packets().len() + houses > MAX_PIPELINES {
            return Ok(0);
        }
        self.start_clock();
        self.lacks_table = false;
        let mut stats = FrameStats::default();
        // (An offscreen frame that timed out may still use a program that makes room for another.)
        let waited = if is_offscreen { self.wait_slot(0, &mut 0) } else { Ok(()) };
        let mut found = Resolved::NONE;
        let made = waited.and_then(|()| self.resolve_pipelines(frame, &mut found, &mut stats));
        self.settle(made)?;
        Ok(stats.pipelines_created)
    }

    /// Waits until the GPU is nearly done with what it was given. Whoever draws one frame after the other and shows
    /// in each where a finger is calls this between two, and looks at the finger then. For a frame that is built
    /// first waits for those before it, and is as old as that when it is seen.
    ///
    /// Returns how much longer to wait, so that no more than one finished frame waits for the display when the next
    /// is begun ([`Queue`]). `refresh` is how long the display shows each at the least. If nobody knows, or if there is no
    /// display that this holds for (only phones have one), it is no time.
    ///
    /// `input` is when the finger was where the last frame shows it, as far as the caller knows
    /// ([`seen_after`](Self::seen_after)).
    ///
    /// `ahead` is the time that the caller needs from here until the next frame is with the GPU: so long before the
    /// last one should be done this returns, and the GPU goes on without a gap. How long a frame takes it is said by
    /// the newest one that is known ([`FrameStats::gpu_ns`]). `None` waits until the last one is done.
    ///
    /// It never takes longer than an eighth of the limit of a frame ([`set_frame_timeout`](Self::set_frame_timeout)), and that this
    /// was not enough is no error: the next frame waits on.
    pub fn catch_up(&mut self, input: Instant, ahead: Option<Duration>, refresh: Option<Duration>) -> Result<Duration, GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        let longest = self.timeout_ns / 8;
        self.deadline = Instant::now().checked_add(Duration::from_nanos(longest));
        // The next frame has to wait for this one anyway. When it is done the GPU goes on with the last one.
        let slot = ((self.frame_index + 1) % FRAMES_IN_FLIGHT as u64) as usize;
        let FrameSlot { pending, picture, .. } = self.slots[slot];
        let on_a_phone = matches!(&self.target, Target::Present(p) if p.turns());
        if on_a_phone {
            self.queue.shows(input.nanoseconds());
        }
        let mut taken = 0;
        let result = match self.wait_slot(slot, &mut 0) {
            Ok(()) => {
                if on_a_phone {
                    let refresh = refresh.map_or(0, |refresh| refresh.as_nanos() as u64);
                    self.ask_the_display(refresh);
                    if pending && refresh > 0 {
                        let took = self.timing.as_ref().and_then(|t| t.newest_ns).unwrap_or(0);
                        taken = self.queue.done(picture, Instant::now().nanoseconds(), took, refresh);
                    }
                }
                self.wait_for_last(ahead)
            }
            Err(GpuError::Timeout) => {
                self.in_vain = false;
                Ok(())
            }
            Err(e) => Err(e),
        };
        self.failed |= result.is_err();
        result.map(|()| Duration::from_nanos(taken.saturating_sub(Instant::now().nanoseconds()).min(longest)))
    }

    /// Asks the display when it has shown pictures, if it is one that tells. (That is some pictures late.)
    fn ask_the_display(&mut self, refresh: u64) {
        let (Some(fns), Target::Present(p)) = (self.gpu.display_timing_fns(), &self.target) else { return };
        let (ask, device, swapchain) = (fns.vkGetPastPresentationTimingGOOGLE, self.gpu.device(), p.swapchain);
        if swapchain.is_null() {
            return;
        }
        let mut pictures = [VkPastPresentationTimingGOOGLE::zeroed(); 10];
        let mut count = 0;
        // SAFETY: the engine's live swapchain, and room for as many as it says.
        let result = unsafe {
            // (Android looks for news when it is asked how many there are. Version 10 does so only then.)
            let result = ask(device, swapchain, &mut count, core::ptr::null_mut());
            count = count.min(pictures.len() as u32);
            if result == VK_SUCCESS && count > 0 { ask(device, swapchain, &mut count, pictures.as_mut_ptr()) } else { VK_NOT_READY }
        };
        if result != VK_SUCCESS && result != VK_INCOMPLETE {
            return; // If something is wrong the next frame finds out.
        }
        let now = Instant::now().nanoseconds();
        for told in pictures.iter().take(count as usize).filter(|told| (1..=now).contains(&told.actualPresentTime)) {
            // (A margin that is less than nothing looks like very much.)
            let (seen, early, margin) = (told.actualPresentTime, told.earliestPresentTime, told.presentMargin as i64);
            self.queue.told(told.presentID, seen, early, margin, refresh);
        }
    }

    /// How long after its input a frame was seen, if the display tells: the last one that it has told of, which is some frames
    /// ago. `None` but on phones, and before [`catch_up`](Self::catch_up) was called after some frames.
    pub fn seen_after(&self) -> Option<Duration> {
        if surface::TURNS { self.queue.seen_after().map(Duration::from_nanos) } else { None }
    }

    /// The last part of [`catch_up`](Self::catch_up). The slot of that frame stays as it is.
    fn wait_for_last(&mut self, ahead: Option<Duration>) -> Result<(), GpuError> {
        let slot = self.slots[(self.frame_index % FRAMES_IN_FLIGHT as u64) as usize];
        let takes = self.timing.as_ref().and_then(|t| t.newest_ns).unwrap_or(0);
        let enough = ahead.map_or(u64::MAX, |ahead| takes.saturating_sub(ahead.as_nanos() as u64));
        let limit = enough.min(self.patience());
        if !slot.pending || limit == 0 {
            return Ok(());
        }
        // SAFETY: the fence is the slot's live fence and was given to a submission.
        match unsafe { (self.gpu.fns().vkWaitForFences)(self.gpu.device(), 1, &slot.fence, VK_TRUE, limit) } {
            VK_SUCCESS | VK_TIMEOUT => Ok(()),
            result => Err(GpuError::Vk { call: "vkWaitForFences", result }),
        }
    }

    fn render_offscreen(&mut self, frame: &Frame, stats: &mut FrameStats, blocked_ns: &mut u64) -> Result<(), GpuError> {
        if (frame.target.width, frame.target.height) != (self.width, self.height) {
            return Err(GpuError::FrameMismatch);
        }
        if surface::TURNS && frame.turned != 0 {
            return Err(GpuError::FrameMismatch); // there is no display
        }
        let Target::Offscreen { image, framebuffer } = &self.target else { unreachable!() };
        let image = image.image;
        if framebuffer.is_null() || self.readback.buffer.is_null() {
            return Err(GpuError::NoTarget);
        }
        // A frame that timed out earlier must finish before its command
        // buffer, its fence and the pipelines it uses are touched.
        self.wait_slot(0, blocked_ns)?;
        self.frame_index += 1;
        self.let_depth_rest();
        self.let_world_rest();
        let mut resolved = Resolved::NONE;
        self.resolve_pipelines(frame, &mut resolved, stats)?;
        if frame.deep {
            self.make_deep_images(frame)?;
        }
        self.join_world(frame)?;
        self.prepare_cover(0)?;
        #[cfg(feature = "panel")]
        self.fill_panel(frame, 0, stats)?;

        let d = self.gpu.fns();
        let cmd = self.slots[0].cmd;
        let submitted;
        // SAFETY: all handles are the engine's live objects; every pointer
        // references a local that outlives the call; the command buffer and
        // the fence are not pending (slot 0 was waited for above); the
        // helpers' contracts hold: the target has a framebuffer, `resolved`
        // holds this frame's pipelines and all of it was checked, the pass
        // leaves the image in TRANSFER_SRC_OPTIMAL and the readback buffer
        // holds one frame and is not being read (`&mut self`).
        unsafe {
            let begin = VkCommandBufferBeginInfo { flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT, ..VkCommandBufferBeginInfo::new() };
            vk("vkBeginCommandBuffer", (d.vkBeginCommandBuffer)(cmd, &begin))?;
            self.record_timing_begin(cmd, 0);
            self.record_air(cmd, frame, stats);
            self.record_copies(cmd, stats);
            self.record_pass(cmd, 0, frame, &resolved, stats);
            self.record_readback(cmd, image);
            self.record_timing_end(cmd, 0);
            vk("vkEndCommandBuffer", (d.vkEndCommandBuffer)(cmd))?;
            let submit = VkSubmitInfo { commandBufferCount: 1, pCommandBuffers: &cmd, ..VkSubmitInfo::new() };
            submitted = vk("vkQueueSubmit", (d.vkQueueSubmit)(self.gpu.queue(), 1, &submit, self.slots[0].fence));
        }
        submitted?;
        self.mark_submitted(0, frame);
        self.readback_state = Readback::Pending(0);
        self.wait_slot(0, blocked_ns)?;
        stats.readback_bytes = self.frame_bytes();
        Ok(())
    }

    fn render_surface(&mut self, frame: &Frame, stats: &mut FrameStats, blocked_ns: &mut u64) -> Result<(), GpuError> {
        if matches!(&self.target, Target::Present(p) if p.lost) {
            return Err(GpuError::SurfaceLost);
        }
        // The frame that used this slot, FRAMES_IN_FLIGHT frames ago, must be
        // done before its command buffer, fence and semaphore are reused. A
        // frame gets its number only once that wait has succeeded, so a
        // timeout cannot make a later frame skip the wait for an earlier one.
        let index = self.frame_index + 1;
        let slot_index = (index % FRAMES_IN_FLIGHT as u64) as usize;
        self.wait_slot(slot_index, blocked_ns)?;
        self.frame_index = index;
        // Every frame up to `index - FRAMES_IN_FLIGHT` is now complete. A
        // pipeline evicted during frame f was last used before f, so it is
        // free once frame f - 1 is complete.
        self.destroy_retired((index + 1).saturating_sub(FRAMES_IN_FLIGHT as u64));
        self.let_depth_rest();
        self.let_world_rest();

        if matches!(&self.target, Target::Present(p) if p.stale) && self.update_swapchain(blocked_ns)? {
            stats.swapchain_recreations = 1;
        }
        let Target::Present(p) = &self.target else { unreachable!() };
        if p.swapchain.is_null() {
            return Ok(()); // a surface without area: nothing to draw on
        }
        if (frame.target.width, frame.target.height) != (self.width, self.height) {
            return Ok(()); // built for a size the surface no longer has
        }
        if surface::TURNS && frame.turned != self.turn as u32 {
            return Ok(()); // the display was turned upside down: the size does not tell
        }
        // A surface may have lost the ability to be copied from meanwhile.
        let capture = p.capture_next && p.copyable;
        let (w, swapchain, on_a_phone) = (p.w, p.swapchain, p.turns());

        // Everything that can fail on its own happens before an image is taken.
        let mut resolved = Resolved::NONE;
        self.resolve_pipelines(frame, &mut resolved, stats)?;
        if frame.deep {
            self.make_deep_images(frame)?;
        }
        self.join_world(frame)?;
        self.prepare_cover(slot_index)?;
        #[cfg(feature = "panel")]
        self.fill_panel(frame, slot_index, stats)?;
        if capture {
            // An earlier capture that timed out may still be writing the buffer.
            if let Readback::Pending(busy) = self.readback_state {
                self.wait_slot(busy, blocked_ns)?;
            }
            if self.readback.buffer.is_null() {
                self.readback = self.gpu.create_host_buffer(self.frame_bytes(), VK_BUFFER_USAGE_TRANSFER_DST_BIT)?;
                self.readback_state = Readback::Empty;
            }
        }

        let slot = self.slots[slot_index];
        let mut image_index = 0u32;
        let limit = match on_a_phone {
            true if self.no_limit_for_images => u64::MAX,
            true => self.patience_in_steps(),
            false => self.patience(),
        };
        let before = Instant::now();
        // SAFETY: the engine's live swapchain; the semaphore has no pending
        // operation (its last wait finished with the slot's fence).
        let acquired =
            unsafe { (w.vkAcquireNextImageKHR)(self.gpu.device(), swapchain, limit, slot.acquired, VkFence::NULL, &mut image_index) };
        *blocked_ns += before.elapsed().as_nanos() as u64;
        let Target::Present(p) = &mut self.target else { unreachable!() };
        let mut suboptimal = false;
        match acquired {
            VK_SUCCESS => {}
            VK_SUBOPTIMAL_KHR => suboptimal = true, // still usable
            VK_ERROR_OUT_OF_DATE_KHR => {
                // Nothing was acquired. The next frame rebuilds, and captures
                // if this one was meant to.
                p.stale = true;
                return Ok(());
            }
            // Nothing was acquired and the semaphore is untouched.
            VK_TIMEOUT | VK_NOT_READY => return Err(GpuError::Timeout),
            VK_ERROR_SURFACE_LOST_KHR => return Err(GpuError::SurfaceLost),
            result => return Err(GpuError::Vk { call: "vkAcquireNextImageKHR", result }),
        }
        if image_index as usize >= p.image_count {
            return Err(GpuError::Vk { call: "vkAcquireNextImageKHR", result: VK_ERROR_INITIALIZATION_FAILED });
        }
        p.capture_next = false;
        let (image, rendered) = (p.images[image_index as usize], p.rendered[image_index as usize]);

        let d = self.gpu.fns();
        let cmd = slot.cmd;
        let submitted;
        // SAFETY: all handles are the engine's live objects; every pointer
        // references a local that outlives the call; the command buffer, the
        // fence and `slot.acquired` are not pending (the slot was waited for
        // above), nor is `rendered`: its last use was the last present of
        // `image`, which is over since `image` was acquired again above;
        // the helpers' contracts hold as in `render_offscreen`, the capture
        // barriers putting the image in TRANSFER_SRC_OPTIMAL for the copy,
        // and no frame in flight writes the readback buffer (waited above).
        unsafe {
            let begin = VkCommandBufferBeginInfo { flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT, ..VkCommandBufferBeginInfo::new() };
            vk("vkBeginCommandBuffer", (d.vkBeginCommandBuffer)(cmd, &begin))?;
            self.record_timing_begin(cmd, slot_index);
            self.record_air(cmd, frame, stats);
            self.record_copies(cmd, stats);
            self.record_pass(cmd, image_index as usize, frame, &resolved, stats);
            if capture {
                // The render pass left the image ready to present, and its
                // dependency made that visible to the transfer stage. Borrow
                // it for a copy, then put it back.
                let range = VkImageSubresourceRange {
                    aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
                    baseMipLevel: 0,
                    levelCount: 1,
                    baseArrayLayer: 0,
                    layerCount: 1,
                };
                let barrier = |src_access, dst_access, old, new| VkImageMemoryBarrier {
                    srcAccessMask: src_access,
                    dstAccessMask: dst_access,
                    oldLayout: old,
                    newLayout: new,
                    srcQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
                    dstQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
                    image,
                    subresourceRange: range,
                    ..VkImageMemoryBarrier::new()
                };
                let to_copy =
                    barrier(0, VK_ACCESS_TRANSFER_READ_BIT, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL);
                (d.vkCmdPipelineBarrier)(
                    cmd,
                    VK_PIPELINE_STAGE_TRANSFER_BIT,
                    VK_PIPELINE_STAGE_TRANSFER_BIT,
                    0,
                    0,
                    null(),
                    0,
                    null(),
                    1,
                    &to_copy,
                );
                self.record_readback(cmd, image);
                let to_present = barrier(0, 0, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR);
                (d.vkCmdPipelineBarrier)(
                    cmd,
                    VK_PIPELINE_STAGE_TRANSFER_BIT,
                    VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT,
                    0,
                    0,
                    null(),
                    0,
                    null(),
                    1,
                    &to_present,
                );
            }
            self.record_timing_end(cmd, slot_index);
            vk("vkEndCommandBuffer", (d.vkEndCommandBuffer)(cmd))?;
            // Rendering waits for the image at the stage that first writes it.
            let wait_stage = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;
            let submit = VkSubmitInfo {
                waitSemaphoreCount: 1,
                pWaitSemaphores: &slot.acquired,
                pWaitDstStageMask: &wait_stage,
                commandBufferCount: 1,
                pCommandBuffers: &cmd,
                signalSemaphoreCount: 1,
                pSignalSemaphores: &rendered,
                ..VkSubmitInfo::new()
            };
            if surface::TURNS {
                self.slots[slot_index].picture = self.queue.given(Instant::now().nanoseconds());
            }
            submitted = vk("vkQueueSubmit", (d.vkQueueSubmit)(self.gpu.queue(), 1, &submit, slot.fence));
        }
        submitted?;
        self.mark_submitted(slot_index, frame);
        if capture {
            self.readback_state = Readback::Pending(slot_index);
        }

        let time = VkPresentTimeGOOGLE { presentID: self.slots[slot_index].picture, desiredPresentTime: 0 };
        let times = VkPresentTimesInfoGOOGLE { swapchainCount: 1, pTimes: &time, ..VkPresentTimesInfoGOOGLE::new() };
        let info = VkPresentInfoKHR {
            // If the display tells of pictures it has to know which one this is.
            pNext: if self.gpu.display_timing_fns().is_some() { (&raw const times).cast() } else { null() },
            waitSemaphoreCount: 1,
            pWaitSemaphores: &rendered,
            swapchainCount: 1,
            pSwapchains: &swapchain,
            pImageIndices: &image_index,
            ..VkPresentInfoKHR::new()
        };
        // A present may block (on the display's queue, or, with a CPU driver,
        // until the frame is rendered): that is waiting, not CPU work.
        let before = Instant::now();
        // SAFETY: the engine's queue and live swapchain; `image_index` was
        // acquired above; the semaphore is signalled by the submission just made.
        let presented = unsafe { (w.vkQueuePresentKHR)(self.gpu.queue(), &info) };
        *blocked_ns += before.elapsed().as_nanos() as u64;
        let Target::Present(p) = &mut self.target else { unreachable!() };
        match presented {
            VK_SUCCESS => stats.presents = 1,
            VK_SUBOPTIMAL_KHR => {
                stats.presents = 1;
                suboptimal = true;
            }
            // The frame was rendered but not shown; the semaphore wait still
            // happens, so the image's semaphore stays consistent.
            VK_ERROR_OUT_OF_DATE_KHR => p.stale = true,
            VK_ERROR_SURFACE_LOST_KHR => return Err(GpuError::SurfaceLost),
            result => return Err(GpuError::Vk { call: "vkQueuePresentKHR", result }),
        }
        if suboptimal {
            self.check_whether_stale();
        }
        if capture {
            // The caller reads the pixels as soon as this returns.
            self.wait_slot(slot_index, blocked_ns)?;
            stats.readback_bytes = self.frame_bytes();
        }
        Ok(())
    }

    /// Makes what covers the ground, and photos of it, ready for a frame in this slot, whose last one is over.
    fn prepare_cover(&mut self, slot: usize) -> Result<(), GpuError> {
        if let Some(cover) = &mut self.cover {
            let told = cover.prepare(&mut self.gpu, slot)?;
            if let Some(land) = &mut self.land {
                land.told = Some(told);
            }
        }
        if let Some(photos) = &mut self.photos {
            let told = photos.prepare(&mut self.gpu, slot)?;
            if let Some(ground) = &mut self.ground {
                ground.told = Some(told);
            }
        }
        Ok(())
    }

    /// Records what the frame brings into images, before its pass: on a GPU that draws in tiles a
    /// copy in the middle of one would break it up.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass. It is submitted next, and then
    /// [`mark_submitted`](Self::mark_submitted) is called.
    unsafe fn record_copies(&self, cmd: VkCommandBuffer, stats: &mut FrameStats) {
        if let Some(relief) = &self.relief {
            // SAFETY: per the contract above; the layer was made by this `Gpu`.
            unsafe { relief.record(&self.gpu, cmd, stats) };
        }
        for cover in [&self.cover, &self.photos].into_iter().flatten() {
            // SAFETY: likewise, and the frame was prepared.
            unsafe { cover.record(&self.gpu, cmd, stats) };
        }
    }

    /// Records the passes that fill the tables of the air, if `frame` has any, as far as they are
    /// others than the last, and the one that fills the image of the aurora, if it has that.
    ///
    /// # Safety
    /// `cmd` is recording outside of a pass, and `resolve_pipelines` accepted `frame`.
    unsafe fn record_air(&self, cmd: VkCommandBuffer, frame: &Frame, stats: &mut FrameStats) {
        if let Some(air) = self.air.as_ref().filter(|_| frame.air.is_some() || frame.aurora.is_some()) {
            // SAFETY: per the contract above; the layer was made with this layout, and `resolve_pipelines` has added
            // what the frame has numbers for.
            unsafe {
                air.record(self.gpu.fns(), cmd, self.layout, &air::numbers(frame), stats);
                if let Some(aurora) = &frame.aurora {
                    air.record_aurora(self.gpu.fns(), cmd, self.layout, aurora, stats);
                }
            }
        }
    }

    /// Records the render pass with the land, or the ground's surface, the houses and every packet of `frame`, and the
    /// one that enlarges it if that is what the frame wants.
    ///
    /// # Safety
    /// `cmd` is recording; the target has an image number `image`, with a
    /// framebuffer; `resolve_pipelines` accepted `frame`, and `resolved` holds
    /// the live pipelines that it found.
    unsafe fn record_pass(&self, cmd: VkCommandBuffer, image: usize, frame: &Frame, resolved: &Resolved, stats: &mut FrameStats) {
        let d = self.gpu.fns();
        let picture = frame.world_size();
        let extent = VkExtent2D { width: picture[0], height: picture[1] };
        // If nothing on the ground is drawn it is the pass without the land's images, and without
        // lines the one that has none for them.
        let land = self.land.as_ref().filter(|_| frame.draws_ground());
        let lines = frame.draws_lines();
        let depth = self.depth.as_ref().filter(|_| frame.deep);
        let ground = self.ground.as_ref().filter(|_| !frame.pieces().is_empty());
        let world = self.world.as_ref().filter(|_| frame.world.is_some());
        let (render_pass, framebuffer) = match (land, depth) {
            // (Passes like those below, that draw somewhere else.)
            _ if world.is_some() => world.map_or(scaled::NOWHERE, |it| it.place(frame)),
            _ if ground.is_some() => ground.map_or((VkRenderPass::NULL, VkFramebuffer::NULL), |it| (it.pass, it.framebuffers[image])),
            (Some(land), _) => (land.pass(lines, frame.deep).0, land.framebuffer(lines, frame.deep, image)),
            (None, Some(depth)) => (depth.pass, depth.framebuffers[image]),
            (None, None) => (self.render_pass, self.target.framebuffer(image)),
        };
        // SAFETY: per the contract above; pointers reference live locals; a
        // checked packet's push constants are a multiple of four bytes, lie
        // inside the packet's array and inside the layout's range, and cover
        // what its program reads; its vertices are the globe's, or those of
        // stars that the engine has.
        unsafe {
            // The target, and with land its samples, their counts (of those the
            // stencil, which is the second word of a clear value), its mask, which is
            // not cleared, and the lines.
            let counts = [0.0, f32::from_bits(atlas_gpu::NOTHING), 0.0, 0.0];
            // Where the brightest remains of all that is drawn, a picture begins with the least that a
            // half float holds: a channel of a float target may be less than none, where a light has a
            // colour that BT.709 cannot show.
            let brightest = frame.packets().first().is_some_and(|packet| atlas_globe::draws_points(&packet.key));
            let begin = if brightest { [-65504.0; 4] } else { frame.clear_color };
            let mut clear = [begin, [0.0; 4], counts, [0.0; 4], [0.0; 4], [0.0; 4], [0.0; 4]];
            let mut count = land.map_or(1, |_| if lines { 5 } else { 3 });
            if depth.is_some() {
                // Then not the target but samples of colour, and of depth, which come last: nothing is
                // farther away than 0.
                let first = land.map_or(1, |_| if lines { 5 } else { 4 });
                (clear[first], clear[first + 1]) = (begin, [0.0; 4]);
                count = first + 2;
            }
            if ground.is_some() {
                count = 2; // the depth of the ground: nothing is farther away than 0
            }
            let clear = clear.map(|color| VkClearValue { color });
            let pass = VkRenderPassBeginInfo {
                renderPass: render_pass,
                framebuffer,
                renderArea: VkRect2D { offset: VkOffset2D { x: 0, y: 0 }, extent },
                clearValueCount: count as u32,
                pClearValues: clear.as_ptr(),
                ..VkRenderPassBeginInfo::new()
            };
            (d.vkCmdBeginRenderPass)(cmd, &pass, VK_SUBPASS_CONTENTS_INLINE);
            // All programs draw to the picture, but for those of the areas: they draw to twice as much, or
            // to some pixels around it, which the scissor throws away.
            let show = |size: [u32; 2]| {
                let [x, y] = [0, 1].map(|i| (picture[i] as f32 - size[i] as f32) * 0.5);
                let viewport = VkViewport { x, y, width: size[0] as f32, height: size[1] as f32, minDepth: 0.0, maxDepth: 1.0 };
                (d.vkCmdSetViewport)(cmd, 0, 1, &viewport);
            };
            let around = land.map(|land| (land, with_pixels_around(&frame.land, self.gpu.info().max_target_dimension)));
            show(around.map_or(picture, |(_, (_, size))| size));
            let scissor = VkRect2D { offset: VkOffset2D { x: 0, y: 0 }, extent };
            (d.vkCmdSetScissor)(cmd, 0, 1, &scissor);
            if let Some((land, (shared, _))) = &around {
                land.record(d, cmd, frame, shared, || show(picture), stats);
            }
            if let Some(ground) = ground {
                ground.record(d, cmd, frame, stats);
            }
            if let Some(houses) = self.houses.as_ref().filter(|_| !frame.drawn_houses().is_empty()) {
                houses.record(d, cmd, &resolved.houses, frame, stats);
                if let Some(land) = land {
                    // The globe reads the mask, and the houses' meshes have taken its place.
                    land.bind(cmd);
                }
            }

            let (mut bound, mut layout) = (VkPipeline::NULL, VkPipelineLayout::NULL);
            for (packet, &pipeline) in frame.packets().iter().zip(&resolved.packets) {
                if pipeline != bound {
                    (d.vkCmdBindPipeline)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, pipeline);
                    (bound, layout) = (pipeline, self.layout_for(&packet.key));
                    stats.pipeline_binds += 1;
                    if let Some(stars) = self.stars.as_ref().filter(|_| atlas_globe::reads_stars(&packet.key)) {
                        stars.bind(cmd, layout);
                    }
                    if let Some(relief) = self.relief.as_ref().filter(|_| atlas_globe::reads_relief(&packet.key)) {
                        relief.bind(cmd, layout);
                    }
                    if let Some(air) = self.air.as_ref().filter(|_| atlas_globe::reads_tables(&packet.key)) {
                        air.bind(cmd, layout, &air::numbers(frame), frame.aurora.is_some());
                    }
                }
                if packet.push_len > 0 {
                    (d.vkCmdPushConstants)(
                        cmd,
                        layout,
                        VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT,
                        0,
                        packet.push_len as u32,
                        packet.push.as_ptr() as *const c_void,
                    );
                    stats.push_constant_bytes += packet.push_len as u32;
                }
                // Light on the ground comes from the upper left as people see it. Where that is in the picture,
                // globe.vert learns from the number of the instance: nothing else has room for it.
                let quarters = if surface::TURNS && atlas_globe::reads_relief(&packet.key) { frame.turned } else { 0 };
                // And how large the image of the aurora is, where that does not follow from what is drawn.
                let is_other = frame.world.is_some() && atlas_globe::reads_aurora(&packet.key);
                let texels = if is_other { atlas_globe::aurora::told(self.width, self.height) } else { 0 };
                (d.vkCmdDraw)(cmd, packet.vertex_count, 1, packet.first_vertex, quarters | texels);
                stats.draw_calls += 1;
                stats.vertices += packet.vertex_count;
            }
            // Names are over all else, and upright, whatever is behind them. A world that is enlarged is that first.
            if frame.world.is_some() {
                (d.vkCmdEndRenderPass)(cmd);
                self.record_enlarging(cmd, image, frame, stats);
            }
            if let Some(names) = self.names.as_ref().filter(|_| !frame.drawn_names().is_empty()) {
                names.record(d, cmd, self.upper_part(frame), frame, stats);
            }
            // And the panel is over those.
            #[cfg(feature = "panel")]
            if let Some(panel) = self.panel.as_ref().filter(|_| !frame.panel.drawn().is_empty()) {
                panel.record(d, cmd, self.upper_part(frame), self.size(), &frame.panel, stats);
            }
            (d.vkCmdEndRenderPass)(cmd);
        }
        stats.passes += 1;
        stats.shaded_pixels += picture.map(u64::from).iter().product::<u64>();
    }

    /// Records the copy of the whole target into the readback buffer and
    /// hands the result over to the host.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass; `image` is the target that
    /// was just rendered, in `TRANSFER_SRC_OPTIMAL`; the readback buffer
    /// exists, holds a full frame, and no other frame in flight writes it.
    unsafe fn record_readback(&self, cmd: VkCommandBuffer, image: VkImage) {
        let d = self.gpu.fns();
        let region = VkBufferImageCopy {
            bufferOffset: 0,
            bufferRowLength: 0,
            bufferImageHeight: 0,
            imageSubresource: VkImageSubresourceLayers {
                aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
                mipLevel: 0,
                baseArrayLayer: 0,
                layerCount: 1,
            },
            imageOffset: VkOffset3D { x: 0, y: 0, z: 0 },
            imageExtent: VkExtent3D { width: self.width, height: self.height, depth: 1 },
        };
        let to_host = readback_to_host(self.readback.buffer);
        let (after, before) = READBACK_STAGES;
        // SAFETY: per the contract above; pointers reference live locals.
        unsafe {
            (d.vkCmdCopyImageToBuffer)(cmd, image, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, self.readback.buffer, 1, &region);
            (d.vkCmdPipelineBarrier)(cmd, after, before, 0, 0, null(), 1, &to_host, 0, null());
        }
    }
}

/// Output, format and present mode for the surface `gpu` has now.
fn choose_for_surface(gpu: &Gpu, wanted: (OutputMode, bool)) -> Result<(surface::SurfaceChoice, u32), GpuError> {
    let (output, vsync) = wanted;
    let mut formats = [VkSurfaceFormatKHR::zeroed(); 64];
    let n = gpu.surface_formats(&mut formats)?;
    // A format may be offered for showing and still not be one the device can
    // draw into: then the next best is taken, not none.
    let mut usable = 0;
    for i in 0..n {
        if gpu.can_render_to(formats[i].format) {
            formats[usable] = formats[i];
            usable += 1;
        }
    }
    let choice =
        surface::choose_surface_format(&formats[..usable], output, cfg!(target_vendor = "apple")).ok_or(GpuError::UnsupportedSurface)?;
    let mut modes = [0u32; 16];
    let m = gpu.surface_present_modes(&mut modes)?;
    Ok((choice, surface::choose_present_mode(&modes[..m], vsync)))
}

/// Destroys what was made for the swapchain's images. The device is idle.
fn release_images(gpu: &mut Gpu, p: &mut PresentState) {
    for k in 0..p.image_count {
        // SAFETY: the engine's own objects, replaced by null; the device is
        // idle. (For the semaphore that is the best an application can know:
        // Vulkan 1.1 has no way to ask whether a present is over.)
        unsafe {
            gpu.destroy_framebuffer(core::mem::replace(&mut p.framebuffers[k], VkFramebuffer::NULL));
            gpu.destroy_image_view(core::mem::replace(&mut p.views[k], VkImageView::NULL));
            gpu.destroy_semaphore(core::mem::replace(&mut p.rendered[k], VkSemaphore::NULL));
        }
    }
    p.image_count = 0;
}

/// The size of the images for the surface as it is now, and how they hold a picture.
fn image_for(caps: &VkSurfaceCapabilitiesKHR, p: &PresentState, device: &DeviceInfo) -> (VkExtent2D, Turn) {
    let extent = surface::choose_extent(caps, p.requested);
    if !p.turns() {
        return (extent, Turn::None);
    }
    let turn = Turn::of(caps);
    let size = size_at_most(turn.size((extent.width, extent.height)), p.most_across);
    let (width, height) = surface::size_for_driver(size, device.vendor, device.driver_version);
    (VkExtent2D { width, height }, turn)
}

/// Replaces the swapchain by one whose images have the size `extent`, which is not empty and
/// within the device's limits, and hold pictures turned by `turn`. The device is idle.
///
/// `p` holds the engine's presentation objects (each null or live, created
/// by `gpu`), `render_pass` is the engine's pass and `format` its format;
/// `caps` is what the surface has just said about itself. The device can make
/// images of this format and size to draw to, and to copy from if
/// `p.can_capture` says so.
fn rebuild_swapchain(
    gpu: &mut Gpu,
    p: &mut PresentState,
    render_pass: VkRenderPass,
    format: u32,
    caps: &VkSurfaceCapabilitiesKHR,
    (extent, turn): (VkExtent2D, Turn),
) -> Result<(), GpuError> {
    release_images(gpu, p);
    let old = core::mem::replace(&mut p.swapchain, VkSwapchainKHR::NULL);
    // Copying out of the images is asked for only once somebody wants it.
    p.copyable = p.can_capture && (p.copyable || p.capture_next);
    p.capture_next &= p.copyable;
    let copy = if p.copyable { VK_IMAGE_USAGE_TRANSFER_SRC_BIT } else { 0 };
    let desc = SwapchainDesc {
        format: p.surface_format,
        extent,
        min_image_count: if p.turns() { surface::choose_image_count_of_a_phone(caps) } else { surface::choose_image_count(caps) },
        usage: VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | copy,
        pre_transform: turn.pre_transform(caps),
        composite_alpha: surface::choose_composite_alpha(caps.supportedCompositeAlpha),
        present_mode: p.present_mode,
    };
    // SAFETY: the format and the present mode were chosen from the surface's
    // own lists; extent, image count, transform, alpha and usage are derived
    // from `caps`, which was just queried (`surface::choose_*` only return
    // supported values; colour attachment usage is always supported), and the
    // device was asked for images like these (see above); `old` is the
    // engine's live swapchain for the same surface, or null. Vulkan retires
    // `old` whether or not the creation succeeds, so it is destroyed either
    // way, with the device idle and its views gone.
    let created = unsafe {
        let created = gpu.create_swapchain(&desc, old);
        gpu.destroy_swapchain(old);
        created
    };
    p.swapchain = created?;

    // SAFETY: the swapchain was just created by `gpu`.
    let count = unsafe { gpu.swapchain_images(p.swapchain, &mut p.images)? };
    for k in 0..count {
        // SAFETY: `p.images[k]` is an image of the live swapchain, which has
        // `format`; the view then matches the engine's pass, and `extent` is
        // the swapchain's.
        unsafe {
            p.views[k] = gpu.create_image_view(p.images[k], format)?;
            // Counted as soon as the view exists, so a failure below is
            // cleaned up by the next rebuild or by `Drop`.
            p.image_count = k + 1;
            p.framebuffers[k] = gpu.create_framebuffer(render_pass, p.views[k], extent.width, extent.height)?;
        }
        p.rendered[k] = gpu.create_semaphore()?;
    }
    p.stale = false;
    p.built_for = Some(surface_state(caps, p.requested));
    Ok(())
}

#[inline]
fn vk(call: &'static str, result: VkResult) -> Result<(), GpuError> {
    if result == VK_SUCCESS { Ok(()) } else { Err(GpuError::Vk { call, result }) }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // Nothing may still be executing what is destroyed below. If that
        // cannot be made sure of, for example because the GPU hangs, all of it
        // stays behind: a leak at the end is better than pulling objects from
        // under a running GPU, or waiting for ever.
        if matches!(&self.target, Target::Present(p) if p.turns()) {
            // On a phone the system waits meanwhile, for its window or for the program's end, and
            // people with it. So it takes no longer than any other call, and nothing is waited for
            // again that has just been waited for in vain.
            if self.in_vain {
                return self.gpu.abandon();
            }
        } else {
            self.timeout_ns = self.timeout_ns.max(DEFAULT_FRAME_TIMEOUT.as_nanos() as u64);
        }
        self.start_clock();
        let done = match self.wait_for_all(&mut 0) {
            // A lost device works on nothing any more.
            Err(GpuError::Vk { result: VK_ERROR_DEVICE_LOST, .. }) => self.gpu.wait_idle(),
            other => other,
        };
        if done.is_err() {
            return self.gpu.abandon();
        }
        self.destroy_retired(u64::MAX);
        self.drop_world();
        self.drop_relief();
        self.drop_depth();
        self.drop_land();
        self.drop_ground();
        for sheets in [self.cover.take(), self.photos.take()] {
            sheets.into_iter().for_each(|mut sheets| sheets.destroy(&mut self.gpu));
        }
        self.drop_names();
        #[cfg(feature = "panel")]
        self.drop_panel();
        self.drop_stars();
        self.drop_air();
        self.drop_houses();
        // SAFETY: every handle is the engine's own, null or live, and is
        // destroyed exactly once here; the device is idle; users are
        // destroyed before what they use (pipelines before layout and pass;
        // framebuffers before views; views before their images or swapchain).
        unsafe {
            for slot in &mut self.pipelines {
                if let Some(c) = slot.take() {
                    self.gpu.destroy_pipeline(c.pipeline);
                }
            }
            if let Some(t) = self.timing.take() {
                self.gpu.destroy_query_pool(t.pool);
            }
            for slot in self.slots {
                self.gpu.destroy_semaphore(slot.acquired);
                self.gpu.destroy_fence(slot.fence);
            }
            self.gpu.destroy_command_pool(self.pool);
            self.gpu.destroy_pipeline_layout(self.layout);
            self.gpu.destroy_host_buffer(self.readback);
            match &self.target {
                Target::Offscreen { image, framebuffer } => {
                    self.gpu.destroy_framebuffer(*framebuffer);
                    self.gpu.destroy_image(*image);
                }
                Target::Present(p) => {
                    for k in 0..p.image_count {
                        self.gpu.destroy_framebuffer(p.framebuffers[k]);
                        self.gpu.destroy_image_view(p.views[k]);
                        self.gpu.destroy_semaphore(p.rendered[k]);
                    }
                    self.gpu.destroy_swapchain(p.swapchain);
                }
            }
            self.gpu.destroy_render_pass(self.render_pass);
        }
    }
}

/// The vertex and the fragment program that `key` asks for, for the driver. It
/// gets the parts that are on and never hears of the others: a program that
/// cannot be cut down to them is an error.
fn programs<'r>(key: &PipelineKey, room: &'r mut [u32]) -> Result<(&'r [u32], &'r [u32]), GpuError> {
    let settings = &key.spec[..key.spec_len as usize];
    match key.shader {
        atlas_globe::SHADER_ID => cut(&packed::whole(&packed::GLOBE_VERT)?, &packed::whole(&packed::GLOBE_FRAG)?, settings, room),
        atlas_houses::SHADER_ID => cut(&packed::whole(&packed::HOUSE_VERT)?, &packed::whole(&packed::HOUSE_FRAG)?, settings, room),
        _ => Err(GpuError::InvalidArgument("a packet names a program that does not exist")),
    }
}

fn cut<'r>(vert: &[u32], frag: &[u32], settings: &[u32], room: &'r mut [u32]) -> Result<(&'r [u32], &'r [u32]), GpuError> {
    let (for_vert, for_frag) = room.split_at_mut(vert.len());
    let vert = atlas_spirv::cut(vert, settings, for_vert).map_err(GpuError::InvalidArgument)?;
    let frag = atlas_spirv::cut(frag, settings, for_frag).map_err(GpuError::InvalidArgument)?;
    Ok((vert, frag))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No shader is checked in that cannot be cut, and no packet gets here that
    /// `check_packet` refuses. This is what happens if one does all the same: the
    /// driver is not handed the whole program, with all that is off in it.
    #[test]
    fn a_program_that_cannot_be_cut_is_an_error() {
        let mut key =
            PipelineKey { shader: atlas_globe::SHADER_ID, spec_len: atlas_globe::SPEC_WORDS as u8, spec: [0; atlas_frame::MAX_SPEC_WORDS] };
        let mut room = [0; GLOBE_VERT.len() + GLOBE_FRAG.len()];
        let (vert, frag) = programs(&key, &mut room).unwrap();
        assert!(vert.len() < GLOBE_VERT.len() && frag.len() < GLOBE_FRAG.len());
        assert_eq!(programs(&key, &mut room[1..]), Err(GpuError::InvalidArgument("no room for the program")));
        key.spec_len -= 1;
        assert_eq!(programs(&key, &mut room), Err(GpuError::InvalidArgument("a setting without a value")));
        key.shader = 0;
        assert_eq!(programs(&key, &mut room), Err(GpuError::InvalidArgument("a packet names a program that does not exist")));
    }

    #[test]
    fn overlapping_frames_are_not_counted_twice() {
        let all = u64::MAX;
        // Alone on the GPU, or after a pause: its own beginning counts.
        assert_eq!(busy_ticks(100, 250, None, all), 150);
        assert_eq!(busy_ticks(100, 250, Some(60), all), 150);
        // Begun while the frame before was still being shaded: only the time
        // after that one was done.
        assert_eq!(busy_ticks(100, 250, Some(220), all), 30);
        // A counter of 36 bits that wraps between beginning and end.
        let bits36 = (1u64 << 36) - 1;
        assert_eq!(busy_ticks(bits36 - 9, 40, None, bits36), 50);
        assert_eq!(busy_ticks(bits36 - 9, 40, Some(10), bits36), 30);
    }

    /// SwiftShader shares memory with the host and does not need the
    /// dependency, so no image test can show a wrong one. This pins it to the
    /// numbers of the Vulkan specification (not to the constants it is built
    /// from): the copy's transfer write, then host reads, whole buffer.
    #[test]
    fn readback_is_handed_to_the_host_after_the_copy() {
        let b = readback_to_host(VkBuffer::NULL);
        assert_eq!(b.sType, 44, "VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER");
        assert_eq!(b.srcAccessMask, 0x1000, "VK_ACCESS_TRANSFER_WRITE_BIT");
        assert_eq!(b.dstAccessMask, 0x2000, "VK_ACCESS_HOST_READ_BIT");
        assert_eq!((b.srcQueueFamilyIndex, b.dstQueueFamilyIndex), (u32::MAX, u32::MAX), "no ownership transfer");
        assert_eq!((b.offset, b.size), (0, u64::MAX), "the whole buffer");
        assert_eq!(READBACK_STAGES, (0x1000, 0x4000), "VK_PIPELINE_STAGE_TRANSFER_BIT, then VK_PIPELINE_STAGE_HOST_BIT");
    }
}
