//! Memory from the system: as large and as aligned as asked for, and none if there is none.

use atlas_sys::System;
use std::alloc::{GlobalAlloc, Layout};

const SIZES: [usize; 12] = [1, 7, 8, 9, 15, 16, 17, 100, 4095, 4096, 70_000, 3_000_000];

fn layouts() -> impl Iterator<Item = Layout> {
    let aligns = (0..=16).map(|n| 1usize << n);
    aligns.flat_map(|align| SIZES.map(|size| Layout::from_size_align(size, align).expect("a layout")))
}

/// Fills a block with what nobody else writes, and says whether it is still there.
fn mark(block: *mut u8, size: usize) {
    // SAFETY: a block of this size, which is the caller's.
    (0..size).for_each(|i| unsafe { block.add(i).write((i * 31 + 7) as u8) });
}
fn is_marked(block: *mut u8, size: usize) -> bool {
    // SAFETY: as above.
    (0..size).all(|i| unsafe { block.add(i).read() } == (i * 31 + 7) as u8)
}

#[test]
fn blocks_are_aligned_and_keep_what_they_hold() {
    let is_aligned = |block: *mut u8, layout: Layout| !block.is_null() && block.addr() % layout.align() == 0;
    for layout in layouts() {
        // Several at once, so that one that is too small shows.
        // SAFETY: a size above 0.
        let blocks: Vec<*mut u8> = (0..4).map(|_| unsafe { System.alloc(layout) }).collect();
        for &block in &blocks {
            assert!(is_aligned(block, layout), "{layout:?}: {block:?}");
            mark(block, layout.size());
        }
        for block in blocks {
            assert!(is_marked(block, layout.size()), "{layout:?}: written by another");
            // Larger and smaller, it keeps what fits.
            let mut block = (block, layout);
            for size in [layout.size() * 3 + 5, layout.size().div_ceil(2), layout.size() + 64] {
                let kept = size.min(block.1.size());
                // SAFETY: from `System` with this layout, and a size above 0.
                let other = unsafe { System.realloc(block.0, block.1, size) };
                block = (other, Layout::from_size_align(size, layout.align()).expect("a layout"));
                assert!(is_aligned(other, block.1) && is_marked(other, kept), "{layout:?} made {size}");
                mark(other, size);
            }
            // SAFETY: from `System` with this layout.
            unsafe { System.dealloc(block.0, block.1) };
        }
        // Nothing of what was there before.
        // SAFETY: a size above 0.
        let clean = unsafe { System.alloc_zeroed(layout) };
        // SAFETY: a block of this size.
        assert!(is_aligned(clean, layout) && (0..layout.size()).all(|i| unsafe { clean.add(i).read() } == 0), "{layout:?} is not 0");
        // SAFETY: from `System` with this layout.
        unsafe { System.dealloc(clean, layout) };
    }
}

#[test]
fn without_memory_there_is_no_block_and_the_old_one_stays() {
    for align in [1, 16, 64, 4096] {
        let wanted = isize::MAX as usize - 4095;
        let (small, huge) = (Layout::from_size_align(100, align).expect("small"), Layout::from_size_align(wanted, align).expect("huge"));
        // The compiler knows `malloc`: if nobody uses a block it takes for granted that there was one.
        let is_none = |block: *mut u8| std::hint::black_box(block).is_null();
        // SAFETY: sizes above 0; the small block is given back with its layout.
        unsafe {
            assert!(is_none(System.alloc(huge)) && is_none(System.alloc_zeroed(huge)), "{align}");
            let block = System.alloc(small);
            mark(block, 100);
            assert!(is_none(System.realloc(block, small, wanted)) && is_marked(block, 100), "{align}");
            System.dealloc(block, small);
        }
    }
}
