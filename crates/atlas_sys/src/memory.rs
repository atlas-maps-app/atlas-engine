//! Memory, and numbers that every thread has for itself.

use crate::c;
use core::alloc::{GlobalAlloc, Layout};
use core::cell::Cell;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicUsize, Ordering};

/// The system's own allocator, as `std::alloc::System`.
pub struct System;

/// What `malloc` aligns every block to that is large enough to need it: two addresses. (C asks for
/// that much on each of the systems here.)
const ALIGNED: usize = 2 * size_of::<usize>();

/// Whether `malloc` aligns such a block as it should be. It need not align a block to more than the
/// block has bytes.
fn is_plain(layout: Layout) -> bool {
    layout.align() <= ALIGNED && layout.align() <= layout.size()
}

// SAFETY: every block comes from `malloc` and its kin, all of which `free` takes back, and is as
// large and aligned as asked. They return null if there is no memory, and never unwind.
unsafe impl GlobalAlloc for System {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if is_plain(layout) {
            // SAFETY: any size will do.
            return unsafe { c::malloc(layout.size()) }.cast();
        }
        let mut block = null_mut();
        // It takes no alignment less than that of an address.
        let align = layout.align().max(size_of::<usize>());
        // (macOS once got alignments of more than 2 GB wrong. Nobody asks for one.)
        // SAFETY: a power of two and a multiple of an address's size; it writes to the local.
        let error = unsafe { c::posix_memalign(&mut block, align, layout.size()) };
        if error == 0 { block.cast() } else { null_mut() }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if is_plain(layout) {
            // Fresh pages are 0 already, which only the system knows.
            // SAFETY: any size will do.
            return unsafe { c::calloc(1, layout.size()) }.cast();
        }
        // SAFETY: the caller's layout.
        let block = unsafe { self.alloc(layout) };
        if !block.is_null() {
            // SAFETY: a fresh block of this size.
            unsafe { block.write_bytes(0, layout.size()) };
        }
        block
    }

    unsafe fn dealloc(&self, block: *mut u8, _: Layout) {
        // SAFETY: the caller got it from here and does not use it any more.
        unsafe { c::free(block.cast()) }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller sees to it that the size is not too large for the alignment.
        let wanted = unsafe { Layout::from_size_align_unchecked(size, layout.align()) };
        if is_plain(wanted) {
            // SAFETY: the caller's block. What it holds goes with it.
            return unsafe { c::realloc(block.cast(), size) }.cast();
        }
        // SAFETY: a fresh block for what fits, then the caller's is given back.
        unsafe {
            let fresh = self.alloc(wanted);
            if !fresh.is_null() {
                fresh.copy_from_nonoverlapping(block, size.min(layout.size()));
                self.dealloc(block, layout);
            }
            fresh
        }
    }
}

/// Makes a key a number that is not 0, and this number the key again. On Android a key is an `int` with
/// its highest bit set, and so negative: as a `usize` it gets as many ones in front as there is room, and
/// loses them again when it is cut to its size. (A macro, so that the test has it for the keys of all
/// systems and not only for those of the one that it runs on.)
macro_rules! number_and_key {
    ($key:ty) => {
        fn number_of(key: $key) -> usize {
            key as usize + 1
        }
        fn key_of(number: usize) -> $key {
            (number - 1) as $key
        }
    };
}
number_and_key!(c::ThreadKey);

/// `N` numbers that every thread has for itself, all 0 at first. To touch them neither uses the
/// program's allocator nor what the language has for this (`thread_local!` is a part of std).
pub struct PerThread<const N: usize> {
    /// The system's key to them, as `number_of` has it. 0: nobody has needed it yet.
    key: AtomicUsize,
}

impl<const N: usize> PerThread<N> {
    #[allow(clippy::new_without_default)] // made once, as a static
    pub const fn new() -> Self {
        Self { key: AtomicUsize::new(0) }
    }

    /// The key, which the first thread that asks makes for all.
    fn key(&self) -> Option<c::ThreadKey> {
        let there = self.key.load(Ordering::Acquire);
        if there != 0 {
            return Some(key_of(there));
        }
        let mut key = 0;
        // SAFETY: writes to the local. `free` is right for what `with` stores under it: a block of
        // `calloc`'s that nobody else knows. The system calls it when a thread ends.
        if unsafe { c::pthread_key_create(&mut key, Some(c::free)) } != 0 {
            return None;
        }
        match self.key.compare_exchange(0, number_of(key), Ordering::Release, Ordering::Acquire) {
            Ok(_) => Some(key),
            Err(first) => {
                // Another thread was faster. All use its key.
                // SAFETY: just made, and nothing is stored under it.
                unsafe { c::pthread_key_delete(key) };
                Some(key_of(first))
            }
        }
    }

    /// Lets `work` use this thread's numbers. If there is no memory for them it gets some that are
    /// forgotten afterwards.
    pub fn with<R>(&self, work: impl FnOnce(&[Cell<i64>; N]) -> R) -> R {
        let forgotten = [const { Cell::new(0) }; N];
        let Some(key) = self.key() else { return work(&forgotten) };
        // SAFETY: the key is live: nobody deletes it.
        let mut own = unsafe { c::pthread_getspecific(key) };
        if own.is_null() {
            // SAFETY: a fresh block, which is stored for this thread or given back.
            unsafe {
                own = c::calloc(N, size_of::<i64>());
                if !own.is_null() && c::pthread_setspecific(key, own) != 0 {
                    c::free(own);
                    own = null_mut();
                }
            }
        }
        // SAFETY: null, or this thread's block of `N` numbers, 0 or what was stored there. No
        // other thread knows it, and it stays while this one runs, that is as long as `work` does.
        match unsafe { own.cast::<[Cell<i64>; N]>().as_ref() } {
            Some(own) => work(own),
            None => work(&forgotten),
        }
    }
}

#[cfg(test)]
mod tests {
    use core::ffi::{c_int, c_uint, c_ulong};

    #[test]
    fn a_key_is_the_same_after_it_was_a_number() {
        macro_rules! check {
            ($key:ty, $keys:expr) => {{
                number_and_key!($key);
                for key in $keys {
                    assert_ne!(number_of(key), 0, "{key}: as if there were none");
                    assert_eq!(key_of(number_of(key)), key);
                }
            }};
        }
        // Android's: the highest bit, and which one it is.
        check!(c_int, [c_int::MIN, c_int::MIN + 1, c_int::MIN + 129, 0, 1]);
        // Linux's and macOS's count from 0 or a little above.
        check!(c_uint, [0, 1, 1023, 1 << 31]);
        check!(c_ulong, [0, 1, 511, 1 << (c_ulong::BITS - 1)]);
    }
}
