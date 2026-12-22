//! The frame builder's vocabulary.
//!
//! A frame is a fixed-capacity list of [`DrawPacket`]s. Engine parts append
//! packets; the engine executes them. Building a frame never touches the heap
//! and never talks to the GPU, so what a frame will cost is known (and
//! testable) before anything is submitted.
#![forbid(unsafe_code)]

pub mod adaptive;

use atlas_camera::Camera;
use atlas_math::DVec3;

/// Hard cap on draw packets per frame.
pub const MAX_PACKETS: usize = 32;
/// Vulkan guarantees at least 128 bytes of push constants.
pub const MAX_PUSH_BYTES: usize = 128;
/// 32-bit specialization constants per pipeline.
pub const MAX_SPEC_WORDS: usize = 10;

/// Which engine parts are on. A part that is off emits no packets and is
/// specialised out of every shader that mentions it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Features(pub u32);

impl Features {
    pub const NONE: Self = Self(0);
    pub const ATMOSPHERE: Self = Self(1 << 0);
    pub const GRATICULE: Self = Self(1 << 1);
    /// Northern and southern lights.
    pub const AURORA: Self = Self(1 << 2);
    /// Outputs with few steps show what lies between two of them by a fine
    /// pattern. No effect on a float target, which has steps enough.
    pub const DITHER: Self = Self(1 << 3);
    /// The disc of the sun.
    pub const SUN: Self = Self(1 << 4);
    /// The parts of the globe's foundation. Newer parts are named one by one
    /// (`Features::ALL.with(Features::AURORA)`), so that what was built and
    /// tested with this set stays what it was.
    pub const ALL: Self = Self(Self::ATMOSPHERE.0 | Self::GRATICULE.0);

    #[inline]
    pub const fn contains(self, f: Self) -> bool {
        self.0 & f.0 == f.0
    }
    #[inline]
    pub const fn with(self, f: Self) -> Self {
        Self(self.0 | f.0)
    }
    #[inline]
    pub const fn without(self, f: Self) -> Self {
        Self(self.0 & !f.0)
    }
}

/// How the final colour is encoded, and in how many bits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum OutputMode {
    /// Scene-linear BT.709 radiance in a float target (compositing, tests).
    LinearHdr = 0,
    /// Tone-mapped, sRGB-encoded 8-bit.
    SdrSrgb = 1,
    /// HDR10: BT.2020 primaries, SMPTE ST 2084 (PQ), 10-bit.
    Hdr10Pq = 2,
    /// Tone-mapped, sRGB-encoded 10-bit.
    SdrSrgb10 = 3,
}

impl OutputMode {
    /// What becomes of the light, however many bits it is stored in: 0 stays as
    /// it is, 1 tone-mapped sRGB, 2 PQ. The shader's `OUTPUT_MODE`.
    pub const fn encoding(self) -> u32 {
        match self {
            Self::LinearHdr => 0,
            Self::SdrSrgb | Self::SdrSrgb10 => 1,
            Self::Hdr10Pq => 2,
        }
    }

    /// Steps from black to the most a channel can show, or 0 where there are so
    /// many that none is ever seen.
    pub const fn steps(self) -> u32 {
        match self {
            Self::LinearHdr => 0,
            Self::SdrSrgb => 255,
            Self::SdrSrgb10 | Self::Hdr10Pq => 1023,
        }
    }
}

/// Everything a part needs to know about the viewer for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub camera: Camera,
    pub width: u32,
    pub height: u32,
    /// Unit vector from the Earth's centre to the Sun, ECEF.
    pub sun_dir: DVec3,
    /// Sun illuminance at the top of the atmosphere, in scene units.
    pub sun_illuminance: f32,
    /// Linear scale applied to scene radiance before the output transform.
    pub exposure: f32,
}

/// What goes on in the sky, for the parts that show it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sky {
    /// Geomagnetic activity, 0 (quiet) to 9 (extreme storm): how far from the
    /// poles the aurora reaches, and how bright it is.
    pub kp: f32,
    /// Time in seconds, for what moves. Any origin.
    pub seconds: f64,
}

impl Default for Sky {
    /// An ordinary night.
    fn default() -> Self {
        Self { kp: 3.0, seconds: 0.0 }
    }
}

/// Identity of a GPU program: a shader plus its specialization constants.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PipelineKey {
    pub shader: u16,
    pub spec_len: u8,
    pub spec: [u32; MAX_SPEC_WORDS],
}

/// One draw: which program, its push constants, how many vertices.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DrawPacket {
    pub key: PipelineKey,
    pub vertex_count: u32,
    pub push_len: u8,
    pub push: [u8; MAX_PUSH_BYTES],
}

impl DrawPacket {
    pub const EMPTY: Self = Self {
        key: PipelineKey { shader: 0, spec_len: 0, spec: [0; MAX_SPEC_WORDS] },
        vertex_count: 0,
        push_len: 0,
        push: [0; MAX_PUSH_BYTES],
    };

    /// Copies `words` into the push-constant block (native endianness, as the
    /// GPU reads it).
    pub fn set_push_f32(&mut self, words: &[f32]) {
        let n = words.len() * 4;
        assert!(n <= MAX_PUSH_BYTES, "push constants exceed the guaranteed 128 bytes");
        for (dst, w) in self.push.chunks_exact_mut(4).zip(words) {
            dst.copy_from_slice(&w.to_ne_bytes());
        }
        self.push_len = n as u8;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FrameFull;

/// The render target a frame is built for. Packets depend on it (ray
/// directions on the size, the program on the output), so the engine refuses
/// to execute a frame on any other target.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FrameTarget {
    pub width: u32,
    pub height: u32,
    pub output: OutputMode,
}

/// A frame under construction. Allocate once, [`reset`](Frame::reset) per frame.
pub struct Frame {
    len: usize,
    packets: [DrawPacket; MAX_PACKETS],
    pub clear_color: [f32; 4],
    /// What the packets were built for. A fresh frame is built for nothing
    /// (zero size); whoever fills it says what for.
    pub target: FrameTarget,
}

impl Default for Frame {
    fn default() -> Self {
        Self::new()
    }
}

impl Frame {
    pub const fn new() -> Self {
        Self {
            len: 0,
            packets: [DrawPacket::EMPTY; MAX_PACKETS],
            clear_color: [0.0, 0.0, 0.0, 1.0],
            target: FrameTarget { width: 0, height: 0, output: OutputMode::SdrSrgb },
        }
    }
    #[inline]
    pub fn reset(&mut self) {
        self.len = 0;
    }
    #[inline]
    pub fn push(&mut self, p: DrawPacket) -> Result<(), FrameFull> {
        if self.len == MAX_PACKETS {
            return Err(FrameFull);
        }
        self.packets[self.len] = p;
        self.len += 1;
        Ok(())
    }
    #[inline]
    pub fn packets(&self) -> &[DrawPacket] {
        &self.packets[..self.len]
    }
    /// Push-constant bytes this frame will send.
    pub fn push_bytes(&self) -> u32 {
        self.packets().iter().map(|p| p.push_len as u32).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_set_algebra() {
        let f = Features::NONE.with(Features::ATMOSPHERE);
        assert!(f.contains(Features::ATMOSPHERE) && !f.contains(Features::GRATICULE));
        assert_eq!(Features::ALL.without(Features::ATMOSPHERE), Features::GRATICULE);
        assert!(Features::ALL.contains(Features::ALL) && Features::NONE.contains(Features::NONE));
    }

    #[test]
    fn frame_is_bounded_and_reusable() {
        let mut f = Frame::new();
        for _ in 0..MAX_PACKETS {
            assert_eq!(f.push(DrawPacket::EMPTY), Ok(()));
        }
        assert_eq!(f.push(DrawPacket::EMPTY), Err(FrameFull));
        assert_eq!(f.packets().len(), MAX_PACKETS);
        f.reset();
        assert!(f.packets().is_empty());
    }

    #[test]
    fn push_constants_are_packed_native_endian() {
        let mut p = DrawPacket::EMPTY;
        p.set_push_f32(&[1.0, -2.5]);
        assert_eq!(p.push_len, 8);
        assert_eq!(&p.push[0..4], &1.0f32.to_ne_bytes());
        assert_eq!(&p.push[4..8], &(-2.5f32).to_ne_bytes());
    }
}
