//! The numbers that every thread has for itself. This is one test in a file of its own, for it looks at
//! the memory of the whole program, and leaves none of the few keys that the system has for one.
#![forbid(unsafe_code)]

use atlas_sys::PerThread;
use std::sync::Barrier;

/// How much memory this program has, in KB.
fn resident() -> u64 {
    let ps = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().expect("ps");
    String::from_utf8_lossy(&ps.stdout).trim().parse().expect("a number")
}

#[test]
fn every_thread_has_its_own_numbers() {
    const THREADS: usize = 16;
    // Many threads need the numbers for the first time at the same moment.
    for round in 0..100 {
        let numbers: &'static PerThread<2> = Box::leak(Box::new(PerThread::new()));
        let together = Barrier::new(THREADS);
        std::thread::scope(|scope| {
            for thread in 0..THREADS as i64 {
                let together = &together;
                scope.spawn(move || {
                    together.wait();
                    for n in 0..100 {
                        numbers.with(|[count, sum]| {
                            assert_eq!((count.get(), sum.get()), (n, n * thread), "round {round}, thread {thread}");
                            count.set(n + 1);
                            sum.set((n + 1) * thread);
                        });
                    }
                });
            }
        });
        assert_eq!(numbers.with(|[count, sum]| (count.get(), sum.get())), (0, 0), "of a thread that did nothing");
    }

    // The memory goes with the thread: 3,000 of them had 32 KB each.
    static LARGE: PerThread<4096> = PerThread::new();
    let before = resident();
    for _ in 0..3000 {
        std::thread::spawn(|| LARGE.with(|all| all.iter().for_each(|one| one.set(1)))).join().expect("a thread");
    }
    let more = resident().saturating_sub(before);
    assert!(more < 24_000, "{more} KB are left of 96,000");

    // Without a key there are numbers all the same, but they are forgotten.
    let forgets = (0..5000).any(|_| {
        let numbers: &'static PerThread<1> = Box::leak(Box::new(PerThread::new()));
        numbers.with(|[one]| one.set(5));
        let left = numbers.with(|[one]| one.get());
        assert!(left == 5 || left == 0, "{left}");
        left == 0
    });
    assert!(forgets, "the system has more keys than anybody needs");
}
