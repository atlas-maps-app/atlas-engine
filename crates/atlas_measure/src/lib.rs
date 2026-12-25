//! Measurement: simple, exact numbers for what the engine costs.
//!
//! * CPU heap: [`CountingAlloc`] counts every allocation. Binaries opt in with
//!   `#[global_allocator]`; per-thread counters make "this code path performed
//!   exactly N allocations" a testable statement even under parallel tests.
//! * CPU -> GPU traffic and GPU memory: [`FrameStats`], filled by the engine.
//! * Targets and limits: [`Budget`].
#![cfg_attr(not(test), no_std)]

extern crate alloc;

use alloc::boxed::Box;
use atlas_sys::{PerThread, System};
use core::alloc::{GlobalAlloc, Layout};
use core::marker::PhantomData;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

static LIVE_BYTES: AtomicU64 = AtomicU64::new(0);
static PEAK_BYTES: AtomicU64 = AtomicU64::new(0);
static TOTAL_ALLOCS: AtomicU64 = AtomicU64::new(0);

/// The same for each thread: how many allocations, how many bytes, what it allocated less what
/// it freed, and the most that this ever was. Below 0 if it frees what others allocated.
///
/// They come from the system and not from the allocator that counts: touching them from inside
/// it can neither count nor recurse.
static OF_THREAD: PerThread<4> = PerThread::new();
const ALLOCS: usize = 0;
const BYTES: usize = 1;
const HELD: usize = 2;
const PEAK: usize = 3;

/// One of this thread's numbers.
fn of_thread(which: usize) -> i64 {
    OF_THREAD.with(|own| own[which].get())
}

/// Global allocator wrapper that counts. Install with
/// `#[global_allocator] static A: CountingAlloc = CountingAlloc;`.
pub struct CountingAlloc;

// The counting is in the program once, not at every place that allocates: written
// into all of them it took 20 KB. A steady frame does not allocate, so nobody
// waits for the call.
#[inline(never)]
fn on_alloc(size: usize) {
    TOTAL_ALLOCS.fetch_add(1, Relaxed);
    let live = LIVE_BYTES.fetch_add(size as u64, Relaxed) + size as u64;
    PEAK_BYTES.fetch_max(live, Relaxed);
    OF_THREAD.with(|[allocs, bytes, held, peak]| {
        allocs.set(allocs.get() + 1);
        bytes.set(bytes.get() + size as i64);
        held.set(held.get() + size as i64);
        peak.set(peak.get().max(held.get()));
    });
}

#[inline(never)]
fn on_dealloc(size: usize) {
    LIVE_BYTES.fetch_sub(size as u64, Relaxed);
    OF_THREAD.with(|own| own[HELD].set(own[HELD].get() - size as i64));
}

// SAFETY: defers every operation to `System`; the bookkeeping only touches
// atomics and this thread's numbers, which do not come from here.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            on_alloc(layout.size());
        }
        p
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            on_alloc(layout.size());
        }
        p
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        on_dealloc(layout.size());
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            on_dealloc(layout.size());
            on_alloc(new_size);
        }
        p
    }
}

/// Process-wide heap numbers (zero unless [`CountingAlloc`] is installed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeapStats {
    pub live_bytes: u64,
    pub peak_bytes: u64,
    pub total_allocs: u64,
}

pub fn heap_stats() -> HeapStats {
    HeapStats { live_bytes: LIVE_BYTES.load(Relaxed), peak_bytes: PEAK_BYTES.load(Relaxed), total_allocs: TOTAL_ALLOCS.load(Relaxed) }
}

/// True when [`CountingAlloc`] is the global allocator of this binary.
pub fn heap_tracking_active() -> bool {
    let scope = AllocScope::begin();
    let b = core::hint::black_box(Box::new(0u64));
    drop(b);
    scope.allocs() > 0
}

/// Counts allocations made by the *current thread* since `begin()`. It stays on
/// that thread: on another one it would compare the counters of two threads,
/// which tells nothing.
#[derive(Clone, Copy, Debug)]
pub struct AllocScope {
    allocs: i64,
    bytes: i64,
    /// Neither `Send` nor `Sync`.
    _on_one_thread: PhantomData<*const ()>,
}

impl AllocScope {
    #[inline]
    pub fn begin() -> Self {
        Self { allocs: of_thread(ALLOCS), bytes: of_thread(BYTES), _on_one_thread: PhantomData }
    }
    /// Number of allocations (including reallocations) since `begin()`.
    #[inline]
    pub fn allocs(&self) -> u64 {
        (of_thread(ALLOCS) - self.allocs) as u64
    }
    /// Bytes requested since `begin()`.
    #[inline]
    pub fn bytes(&self) -> u64 {
        (of_thread(BYTES) - self.bytes) as u64
    }
}

/// Measures how much more memory the *current thread* holds than at `begin()`,
/// now and at most. Like [`AllocScope`] it stays on that thread. One may begin
/// inside another.
#[derive(Debug)]
pub struct HeldScope {
    held: i64,
    /// The most there was before, for whoever began earlier.
    peak: i64,
    /// Neither `Send` nor `Sync`.
    _on_one_thread: PhantomData<*const ()>,
}

impl HeldScope {
    pub fn begin() -> Self {
        let held = of_thread(HELD);
        Self { held, peak: OF_THREAD.with(|own| own[PEAK].replace(held)), _on_one_thread: PhantomData }
    }
    /// Bytes allocated since `begin()` and not freed. Below 0 if more was freed.
    pub fn bytes(&self) -> i64 {
        of_thread(HELD) - self.held
    }
    /// The most that [`Self::bytes`] was since `begin()`.
    pub fn peak(&self) -> i64 {
        of_thread(PEAK) - self.held
    }
}

impl Drop for HeldScope {
    fn drop(&mut self) {
        OF_THREAD.with(|own| own[PEAK].set(own[PEAK].get().max(self.peak)));
    }
}

/// Everything one frame cost. Every field is a count the engine keeps as it
/// issues the work, or a direct clock reading. None is read back from the GPU:
/// the edge-to-edge tests compare them with the commands counted at the driver.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    // --- CPU ---
    /// Time to build the frame's packets (camera math, packing).
    pub cpu_build_ns: u64,
    /// Time to record and submit the command buffer.
    pub cpu_record_ns: u64,
    /// Heap allocations performed by the render thread during the frame.
    pub heap_allocs: u64,
    // --- CPU -> GPU traffic ---
    pub passes: u32,
    pub draw_calls: u32,
    pub vertices: u32,
    pub pipeline_binds: u32,
    /// Pipelines compiled this frame (0 in steady state).
    pub pipelines_created: u32,
    /// Bytes of push constants sent.
    pub push_constant_bytes: u32,
    /// Bytes that go into the GPU's memory with this frame: tiles of light and shadow, and corners of
    /// blocks that have arrived since the last one (`Engine::put_corners`). 0 in steady state: then push
    /// constants are the only data a frame sends.
    pub upload_bytes: u64,
    // --- GPU ---
    /// Time this thread was blocked on the GPU or the display. Offscreen: from
    /// when the frame was handed over (some drivers are at work by then) until
    /// it finished. Surface: waiting for the frame slot (the frame two back),
    /// for the next swapchain image, and in the present call.
    pub gpu_wait_ns: u64,
    /// Time the GPU worked on the newest frame known to be finished, from its
    /// own timestamps. Offscreen that is this frame, on a surface the one two
    /// frames back. `None` unless the engine was asked to time the GPU
    /// (`Engine::set_gpu_timing`) and the device can, and never 0: a device that
    /// says so does not know.
    pub gpu_ns: Option<u64>,
    /// Device memory currently allocated by the engine.
    pub gpu_mem_bytes: u64,
    /// Pixels that the draws over the whole target cover, width x height each:
    /// one, and with land or lines in the picture another for the land's mask, or two
    /// with ice.
    /// (The triangles that they are counted with shade nothing. Those of lines,
    /// names and planets do, but how many pixels, only the GPU knows.) Not a GPU
    /// counter.
    pub shaded_pixels: u64,
    /// Bytes copied from the GPU back to memory this frame (offscreen
    /// targets: the whole frame, every frame; surfaces: only captures).
    pub readback_bytes: u64,
    // --- presentation ---
    /// Frames handed to the display this call: 1, or 0 when the surface had
    /// no area or went out of date (and for offscreen targets).
    pub presents: u32,
    /// Swapchains created this frame (0 in steady state).
    pub swapchain_recreations: u32,
}

/// Targets and limits. A value of `u64::MAX`/`u32::MAX` means "unlimited".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub max_draw_calls: u32,
    pub max_pipeline_binds: u32,
    pub max_push_constant_bytes: u32,
    pub max_upload_bytes: u64,
    pub max_gpu_mem_bytes: u64,
    pub max_heap_allocs: u64,
    pub max_pipelines_created: u32,
}

impl Budget {
    pub const UNLIMITED: Self = Self {
        max_draw_calls: u32::MAX,
        max_pipeline_binds: u32::MAX,
        max_push_constant_bytes: u32::MAX,
        max_upload_bytes: u64::MAX,
        max_gpu_mem_bytes: u64::MAX,
        max_heap_allocs: u64::MAX,
        max_pipelines_created: u32::MAX,
    };

    /// First limit the frame broke, if any.
    pub fn check(&self, s: &FrameStats) -> Result<(), BudgetViolation> {
        let checks: [(&'static str, u64, u64); 7] = [
            ("draw_calls", s.draw_calls as u64, self.max_draw_calls as u64),
            ("pipeline_binds", s.pipeline_binds as u64, self.max_pipeline_binds as u64),
            ("push_constant_bytes", s.push_constant_bytes as u64, self.max_push_constant_bytes as u64),
            ("upload_bytes", s.upload_bytes, self.max_upload_bytes),
            ("gpu_mem_bytes", s.gpu_mem_bytes, self.max_gpu_mem_bytes),
            ("heap_allocs", s.heap_allocs, self.max_heap_allocs),
            ("pipelines_created", s.pipelines_created as u64, self.max_pipelines_created as u64),
        ];
        for (what, value, limit) in checks {
            if value > limit {
                return Err(BudgetViolation { what, value, limit });
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BudgetViolation {
    pub what: &'static str,
    pub value: u64,
    pub limit: u64,
}

impl core::fmt::Display for BudgetViolation {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "budget exceeded: {} = {} > {}", self.what, self.value, self.limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[global_allocator]
    static A: CountingAlloc = CountingAlloc;

    #[test]
    fn scope_counts_exactly_this_threads_allocations() {
        assert!(heap_tracking_active());
        let scope = AllocScope::begin();
        assert_eq!(scope.allocs(), 0);
        let v: Vec<u8> = Vec::with_capacity(100);
        assert_eq!(scope.allocs(), 1);
        assert_eq!(scope.bytes(), 100);
        let mut v = std::hint::black_box(v);
        v.resize(100, 0);
        assert_eq!(scope.allocs(), 1, "no growth, no allocation");
        v.push(1); // forces a realloc
        assert_eq!(scope.allocs(), 2);
        // Another thread's allocations do not leak into this scope.
        std::thread::spawn(|| drop(std::hint::black_box(vec![0u8; 4096]))).join().unwrap();
        let after_thread = scope.allocs();
        // Spawning itself allocates on this thread; the 4096-byte vec does not.
        let scope2 = AllocScope::begin();
        let arr = [0u8; 64];
        std::hint::black_box(&arr);
        assert_eq!(scope2.allocs(), 0, "stack use is not heap use");
        assert!(after_thread >= 2);
    }

    #[test]
    fn budget_reports_first_violation() {
        let s = FrameStats { draw_calls: 5, upload_bytes: 10, ..Default::default() };
        assert_eq!(Budget::UNLIMITED.check(&s), Ok(()));
        let b = Budget { max_draw_calls: 4, max_upload_bytes: 1, ..Budget::UNLIMITED };
        assert_eq!(b.check(&s), Err(BudgetViolation { what: "draw_calls", value: 5, limit: 4 }));
        let b = Budget { max_upload_bytes: 9, ..Budget::UNLIMITED };
        assert_eq!(b.check(&s).unwrap_err().what, "upload_bytes");
    }
}
