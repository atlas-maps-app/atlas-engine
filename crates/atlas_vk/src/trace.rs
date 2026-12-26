//! Counts every Vulkan command the engine issues (`trace` feature, tests only).
//!
//! The engine's own `FrameStats` are counted by the engine. A budget that is
//! checked only against the engine's own bookkeeping proves little, so with
//! this feature every command table is replaced by trampolines that count the
//! call and then jump to the driver. Tests read the counts and assert, for
//! example, that a steady-state frame issues exactly fourteen commands and
//! none of them creates an object.
//!
//! Limits: one Vulkan driver per process (the driver's entry points are kept
//! in statics), and the counters are process-wide, so tests that read them
//! must not run Vulkan code concurrently.

pub mod android;
pub mod answers;
pub mod costs;
pub mod journal;
pub mod order;
pub mod stage;

use alloc::vec::Vec;
use answers::Returned;
use journal::Describe;

use core::ffi::c_void;
use core::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;

/// Storage of one command table.
pub trait Table {
    /// The commands, in the table's order.
    const NAMES: &'static [&'static str];
    /// Per command: the driver's entry point, and how often it was called.
    fn slots() -> (&'static [AtomicPtr<c_void>], &'static [AtomicU64]);
}

type Registered = (&'static [&'static str], &'static [AtomicU64]);
static TABLES: Mutex<Vec<Registered>> = Mutex::new(Vec::new());

/// Called by a table's `traced()`: remembers the driver's entry point of
/// command `index` and makes the table's counters visible to [`counts`].
///
/// # Safety
/// `real` is the driver's command number `index` of table `T`: the trampoline
/// will call it with that command's type.
pub unsafe fn install<T: Table>(index: usize, real: *mut c_void) {
    let (slots, hits) = T::slots();
    if let Err(existing) = slots[index].compare_exchange(core::ptr::null_mut(), real, Ordering::Relaxed, Ordering::Relaxed) {
        let name = T::NAMES[index];
        assert!(existing == real, "trace: {name} resolved to two addresses; tracing supports one Vulkan driver per process");
    }
    let mut tables = TABLES.lock().unwrap_or_else(|e| e.into_inner());
    if !tables.iter().any(|(_, h)| core::ptr::eq(h.as_ptr(), hits.as_ptr())) {
        tables.push((T::NAMES, hits));
    }
}

/// How often each command has been called since the process started, sorted
/// by name. A command that sits in two tables is reported once.
pub fn counts() -> Vec<(&'static str, u64)> {
    let tables = TABLES.lock().unwrap_or_else(|e| e.into_inner());
    let mut out: Vec<(&'static str, u64)> = Vec::new();
    for (names, hits) in tables.iter() {
        for (name, hit) in names.iter().zip(hits.iter()) {
            let n = hit.load(Ordering::Relaxed);
            match out.iter_mut().find(|(have, _)| have == name) {
                Some((_, total)) => *total += n,
                None => out.push((name, n)),
            }
        }
    }
    out.sort_unstable_by_key(|(name, _)| *name);
    out
}

/// The commands called since `before` (an earlier [`counts`]), without the
/// ones that were not called.
pub fn since(before: &[(&'static str, u64)]) -> Vec<(&'static str, u64)> {
    counts()
        .into_iter()
        .filter_map(|(name, now)| {
            let was = before.iter().find(|(n, _)| *n == name).map_or(0, |(_, c)| *c);
            (now > was).then_some((name, now - was))
        })
        .collect()
}

/// How many calls the driver has not returned from yet.
static UNDER_WAY: AtomicU32 = AtomicU32::new(0);

/// Whether the driver is at something right now. One that has no GPU may take seconds to make a program or for a picture, and nothing
/// is counted meanwhile: whoever waits for a program to come to rest has to know.
pub fn is_at_work() -> bool {
    UNDER_WAY.load(Ordering::Relaxed) > 0
}

/// A call, for as long as it takes.
struct Call;

impl Call {
    fn begins() -> Self {
        UNDER_WAY.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        UNDER_WAY.fetch_sub(1, Ordering::Relaxed);
    }
}

macro_rules! trampolines {
    ($( $name:ident ( $($a:ident : $A:ident),* ); )*) => {$(
        /// Counts the call, writes it down if a journal is kept, and
        /// forwards it to the driver, unless a test answers in its place.
        ///
        /// # Safety
        /// The contract of the Vulkan command this trampoline stands for.
        #[allow(clippy::too_many_arguments, clippy::missing_transmute_annotations)]
        pub unsafe extern "system" fn $name<T: Table, const I: usize, R: Returned, $($A: Describe),*>($($a: $A),*) -> R {
            let (slots, hits) = T::slots();
            hits[I].fetch_add(1, Ordering::Relaxed);
            let _call = Call::begins();
            // SAFETY: these are the command's arguments, and what the command
            // may read behind them may be read here.
            unsafe { journal::call(T::NAMES[I], |j| { $( j.argument(&$a); )* }) };
            let answer = answers::due(T::NAMES[I]);
            if let Some(r) = answer.filter(|a| !a.done).and_then(|a| R::from_result(a.result)) {
                return r;
            }
            // SAFETY: `slots[I]` holds the driver's entry point that this
            // trampoline replaced (`traced()` stored it before handing the
            // trampoline out). `traced()` instantiates the trampoline with
            // exactly that entry's argument and return types, so the pointer
            // has this type; the caller upholds the command's own contract.
            unsafe {
                let real: unsafe extern "system" fn($($A),*) -> R = core::mem::transmute(slots[I].load(Ordering::Relaxed));
                let result = real($($a),*);
                answer.and_then(|a| R::from_result(a.result)).unwrap_or(result)
            }
        }
    )*};
}

trampolines! {
    t1(a: A);
    t2(a: A, b: B);
    t3(a: A, b: B, c: C);
    t4(a: A, b: B, c: C, d: D);
    t5(a: A, b: B, c: C, d: D, e: E);
    t6(a: A, b: B, c: C, d: D, e: E, f: F);
    t7(a: A, b: B, c: C, d: D, e: E, f: F, g: G);
    t8(a: A, b: B, c: C, d: D, e: E, f: F, g: G, h: H);
    t9(a: A, b: B, c: C, d: D, e: E, f: F, g: G, h: H, i: J);
    t10(a: A, b: B, c: C, d: D, e: E, f: F, g: G, h: H, i: J, j: K);
}
