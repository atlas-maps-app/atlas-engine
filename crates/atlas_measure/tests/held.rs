//! What one thread holds and held at most, byte for byte: the evidence behind
//! limits on memory.
#![forbid(unsafe_code)]

use atlas_measure::{CountingAlloc, HeldScope};
use std::hint::black_box;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn block(bytes: usize) -> Vec<u8> {
    black_box(vec![0; bytes])
}

#[test]
fn what_a_thread_holds_and_held_at_most_is_exact() {
    let now = |scope: &HeldScope| (scope.bytes(), scope.peak());
    let earlier = block(1000);
    let outer = HeldScope::begin();
    assert_eq!(now(&outer), (0, 0));
    let mut some = block(300);
    assert_eq!(now(&outer), (300, 300));
    some.reserve_exact(400);
    assert_eq!(now(&outer), (700, 700));
    some.shrink_to_fit();
    assert_eq!(now(&outer), (300, 700));

    // One inside another begins anew. What it sees, the outer one sees as well.
    let inner = HeldScope::begin();
    assert_eq!(now(&inner), (0, 0));
    drop(block(50));
    assert_eq!((now(&inner), inner.bytes()), ((0, 50), 0));
    drop(inner);
    assert_eq!(now(&outer), (300, 700), "the most there was before the inner one began");
    let inner = HeldScope::begin();
    drop(block(900));
    assert_eq!(now(&inner), (0, 900));
    drop(inner);
    assert_eq!(now(&outer), (300, 1200), "the most there was while the inner one lasted");

    // What was there before counts when it goes.
    drop((some, earlier));
    assert_eq!(now(&outer), (-1000, 1200));

    // Nor is it this thread's business what another one holds.
    std::thread::spawn(|| drop(block(1 << 20))).join().unwrap();
    assert!(outer.peak() < 1 << 20, "{}", outer.peak());
}
