//! The allocator's books: every way memory is asked for, grown, shrunk and
//! given back must show in them, byte for byte. They are the evidence behind
//! "a steady frame allocates nothing".
//!
//! The numbers are those of the whole process, so this file holds one test:
//! nothing runs beside it but the test harness, which now and then touches the
//! heap too. A round it disturbs is repeated. That cannot hide a defect: one
//! that miscounts does so in every round, by whole blocks.
#![forbid(unsafe_code)]

use atlas_measure::{AllocScope, CountingAlloc, heap_stats};
use std::hint::black_box;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// [live bytes, peak bytes, requests], counted from the start of a round. The
/// peak is the highest number of live bytes, less those live at the start.
type Books = [i64; 3];

fn books() -> Books {
    let now = heap_stats();
    [now.live_bytes, now.peak_bytes, now.total_allocs].map(|v| v as i64)
}

/// One pass over all four entry points of the allocator, in blocks of `unit`
/// bytes. Returns (step, what the books say, what they must say).
fn round(unit: usize) -> Vec<(&'static str, Books, Books)> {
    let u = unit as i64;
    // Room for the results first: taking notes must not move the books.
    let mut seen = Vec::with_capacity(8);
    let [live_then, peak_then, requests_then] = books();
    let thread = AllocScope::begin();
    let mut check = |step, live: i64, peak: i64, requests: i64| {
        let [live_now, peak_now, requests_now] = books();
        // The peak never goes down, not between rounds either.
        let expected = [live, peak.max(peak_then - live_then), requests];
        seen.push((step, [live_now - live_then, peak_now - live_then, requests_now - requests_then], expected));
    };

    let mut grown: Vec<u8> = black_box(Vec::with_capacity(unit));
    check("allocate 1", u, u, 1);
    let zeroed = black_box(vec![0u8; 2 * unit]);
    check("allocate 2, zeroed", 3 * u, 3 * u, 2);
    let (requests, bytes) = (thread.allocs(), thread.bytes());
    if (requests, bytes) != (2, 3 * unit as u64) {
        // Given back without ever having been counted, it would take the live
        // bytes below zero and everything after it down with them.
        std::mem::forget(zeroed);
        panic!(
            "after `with_capacity(n)` and `vec![0; 2 n]`, n = {unit}: {requests} requests for {bytes} bytes were counted, not 2 for 3 n"
        );
    }
    grown.reserve_exact(4 * unit);
    let mut resized = black_box(grown);
    check("grow the first from 1 to 4", 6 * u, 6 * u, 3);
    drop(zeroed);
    check("free the zeroed 2", 4 * u, 6 * u, 3);
    resized.shrink_to(3 * unit);
    let resized = black_box(resized);
    check("shrink from 4 to 3", 3 * u, 6 * u, 4);
    let last = black_box(vec![1u8; unit]);
    check("allocate 1, below the peak", 4 * u, 6 * u, 5);
    drop((resized, last));
    check("free everything", 0, 6 * u, 5);

    // This thread's own count, which no other thread can disturb: five
    // requests, for 1 + 2 + 4 + 3 + 1 blocks.
    assert_eq!(
        (thread.allocs(), thread.bytes()),
        (5, 11 * unit as u64),
        "requests and bytes counted for this thread, in blocks of {unit} bytes"
    );
    seen
}

#[test]
fn live_and_peak_bytes_are_exact_for_every_kind_of_request() {
    const ROUNDS: usize = 40;
    let mut last = Vec::new();
    for k in 1..=ROUNDS {
        // Larger every time, so that every round sets a new peak.
        last = round(k << 18);
        if last.iter().all(|(_, found, expected)| found == expected) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let wrong = last.iter().filter(|(_, found, expected)| found != expected);
    let lines = wrong.map(|(step, found, expected)| format!("\n  {step}: [live, peak, requests] = {found:?}, expected {expected:?}"));
    panic!("wrong in all of {ROUNDS} rounds, the last in blocks of {} bytes:{}", ROUNDS << 18, lines.collect::<String>());
}
