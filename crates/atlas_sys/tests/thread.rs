//! Threads: what is handed over arrives once and in order, nobody sleeps for ever because a call to wake
//! up was lost, and what a thread is given goes with it.

use atlas_sys::{Guard, Instant, Shared, Thread};
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

const STACK: usize = 1 << 17;

/// Runs a test that sleeps for ever if a call to wake up is lost. Nothing in it takes more than a second
/// on an idle machine.
fn unless_it_hangs(work: impl FnOnce() + Send + 'static) {
    let (tell, told) = channel();
    let run = std::thread::spawn(move || {
        work();
        let _ = tell.send(());
    });
    match told.recv_timeout(Duration::from_secs(60)) {
        Err(RecvTimeoutError::Timeout) => panic!("somebody sleeps for ever"),
        _ => run.join().unwrap_or_else(|why| std::panic::resume_unwind(why)),
    }
}

/// Counts how many of them have gone.
struct Counted(Arc<AtomicUsize>);
impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_add(1, SeqCst);
    }
}

#[test]
fn a_thread_does_its_work_and_is_waited_for() {
    let gone = Arc::new(AtomicUsize::new(0));
    let sum = Shared::new(0);
    for n in 1..=2000 {
        let (counted, own) = (Counted(gone.clone()), sum.clone());
        let thread = Thread::start(c"adds", STACK, move || {
            let _counted = counted;
            *own.lock() += n;
        });
        thread.expect("a thread").wait();
        assert_eq!((*sum.lock(), gone.load(SeqCst)), (n * (n + 1) / 2, n), "it has ended, and nothing of it is left");
    }
}

/// Who does not wait lets it go on, and nobody has to be there when it ends.
#[test]
fn a_thread_goes_on_by_itself() {
    unless_it_hangs(|| {
        let (go, ended) = (Shared::new(false), Shared::new(0));
        for _ in 0..50 {
            let (go, ended) = (go.clone(), ended.clone());
            let thread = Thread::start(c"by itself", STACK, move || {
                let mut may = go.lock();
                while !*may {
                    may.wait();
                }
                drop(may);
                *ended.lock() += 1;
                ended.wake();
            });
            drop(thread.expect("a thread"));
        }
        assert_eq!(*ended.lock(), 0);
        *go.lock() = true;
        go.wake();
        let mut all = ended.lock();
        while *all < 50 {
            all.wait();
        }
    });
}

/// What the system calls this thread.
#[cfg(target_vendor = "apple")]
fn own_name() -> String {
    unsafe extern "C" {
        fn pthread_self() -> usize;
        fn pthread_getname_np(thread: usize, name: *mut u8, room: usize) -> i32;
    }
    let mut name = [0; 64];
    // SAFETY: this thread, and room for so many bytes.
    unsafe { pthread_getname_np(pthread_self(), name.as_mut_ptr(), name.len()) };
    std::ffi::CStr::from_bytes_until_nul(&name).expect("a name").to_str().expect("text").to_string()
}

/// (Android has had that function since its version 8 only.)
#[cfg(not(target_vendor = "apple"))]
fn own_name() -> String {
    std::fs::read_to_string("/proc/thread-self/comm").expect("a name").trim_end_matches('\n').to_string()
}

#[test]
fn a_thread_has_the_name_and_the_stack_that_were_asked_for() {
    #[inline(never)]
    fn use_stack(size: usize) -> usize {
        let block = std::hint::black_box([size as u8; 1 << 16]);
        let below = if size > block.len() { use_stack(size - block.len()) } else { 0 };
        below + usize::from(block[size % block.len()] == size as u8)
    }
    let seen = Shared::new((String::new(), 0));
    let own = seen.clone();
    // Without being told macOS would give it 512 KB, and Android one MB.
    let thread = Thread::start(c"fifteen letters", 12_345_678, move || {
        *own.lock() = (own_name(), use_stack(12 << 20 >> 1));
    });
    thread.expect("a thread").wait();
    assert_eq!(*seen.lock(), ("fifteen letters".to_string(), 96));
}

/// Some systems refuse a small stack: then the thread would never start, there and nowhere else.
#[test]
fn a_thread_has_room_whatever_was_asked_for() {
    let seen = Shared::new(0);
    for stack in [0, 1, 1 << 14] {
        let own = seen.clone();
        let work = move || {
            let mut block = [1u8; 80 << 10]; // more than half of what it should have
            *own.lock() += std::hint::black_box(&mut block).iter().map(|one| usize::from(*one)).sum::<usize>();
        };
        Thread::start(c"small", stack, work).expect("a thread").wait();
    }
    assert_eq!(*seen.lock(), 3 * (80 << 10));
}

#[test]
fn a_thread_that_cannot_start_is_an_error() {
    let gone = Arc::new(AtomicUsize::new(0));
    let counted = Counted(gone.clone());
    let thread = Thread::start(c"too much", usize::MAX / 8 * 7, move || drop(counted));
    assert!(thread.is_err(), "a stack that takes nearly every address there is");
    assert_eq!(gone.load(SeqCst), 1, "what it was given is still there");
}

/// The value is in one hand at a time, also between two changes that belong together.
#[test]
fn one_thread_at_a_time_has_the_value() {
    let both = Shared::new((0u64, 0u64));
    let threads: Vec<Thread> = (0..8)
        .map(|_| {
            let both = both.clone();
            let work = move || {
                for _ in 0..50_000 {
                    let mut both = both.lock();
                    both.0 += 1;
                    assert_eq!(both.0, both.1 + 1);
                    both.1 += 1;
                }
            };
            Thread::start(c"counts", STACK, work).expect("a thread")
        })
        .collect();
    threads.into_iter().for_each(Thread::wait);
    assert_eq!(*both.lock(), (400_000, 400_000));
}

/// Who has it and asks for it once more would wait for itself for ever, or have it twice. It is told so.
#[test]
fn nobody_has_the_value_twice() {
    unless_it_hangs(|| {
        let shared = Shared::new(7);
        let own = shared.lock();
        let again = catch_unwind(AssertUnwindSafe(|| *shared.lock() += 1)).expect_err("it is locked already");
        let avoided = std::io::Error::from_raw_os_error(if cfg!(target_vendor = "apple") { 11 } else { 35 });
        assert_eq!(again.downcast_ref::<String>(), Some(&format!("to lock: {avoided}")));
        // Nothing has changed by that: the first one has it still, and gives it back.
        let (others, seen) = (shared.clone(), Arc::new(AtomicUsize::new(0)));
        let sees = seen.clone();
        let other = Thread::start(c"the other", STACK, move || sees.store(*others.lock(), SeqCst)).expect("a thread");
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!((*own, seen.load(SeqCst)), (7, 0));
        drop(own);
        other.wait();
        assert_eq!(seen.load(SeqCst), 7);
    });
}

/// Two threads take turns, and each sleeps until the other one has had its own. There is no time after
/// which they would look by themselves. (A call that comes while one is falling asleep is not met like
/// this: `falling_asleep.rs` is about that.)
#[test]
fn no_call_to_wake_up_is_lost() {
    unless_it_hangs(|| {
        const TURNS: u32 = 100_000;
        let turn = Shared::new(0u32);
        let take_turns = |own: u32, turn: Shared<u32>| {
            move || {
                for n in (own..TURNS).step_by(2) {
                    let mut now = turn.lock();
                    while *now != n {
                        now.wait();
                    }
                    *now = n + 1;
                    // Before the lock is given back, and after it.
                    if n % 3 == 0 {
                        turn.wake();
                        continue;
                    }
                    drop(now);
                    turn.wake();
                }
            }
        };
        let other = Thread::start(c"the other", STACK, take_turns(1, turn.clone())).expect("a thread");
        take_turns(0, turn.clone())();
        other.wait();
        assert_eq!(*turn.lock(), TURNS);
    });
}

/// Some wait for room and others for things, all with the same call: it wakes everybody, and so also the
/// one who is meant. Every thing arrives once.
#[test]
fn whoever_is_meant_wakes_up() {
    unless_it_hangs(|| {
        const EACH: usize = 10_000;
        let room = Shared::new((None, vec![0u8; 3 * EACH]));
        let mut threads = Vec::new();
        for k in 0..3 {
            let (gives, takes) = (room.clone(), room.clone());
            let give = move || {
                for n in 0..EACH {
                    let mut place = gives.lock();
                    while place.0.is_some() {
                        place.wait();
                    }
                    place.0 = Some(k * EACH + n);
                    drop(place);
                    gives.wake();
                }
            };
            let take = move || {
                for _ in 0..EACH {
                    let mut place = takes.lock();
                    let thing = loop {
                        match place.0.take() {
                            Some(thing) => break thing,
                            None => place.wait(),
                        }
                    };
                    place.1[thing] += 1;
                    drop(place);
                    takes.wake();
                }
            };
            threads.push(Thread::start(c"gives", STACK, give).expect("a thread"));
            threads.push(Thread::start(c"takes", STACK, take).expect("a thread"));
        }
        threads.into_iter().for_each(Thread::wait);
        assert!(room.lock().1.iter().all(|times| *times == 1), "a thing came twice, or never");
    });
}

#[test]
fn a_time_limit_is_kept() {
    unless_it_hangs(|| {
        let nothing = Shared::new(false);
        // Nobody calls. It sleeps for that long, and does not only ask the clock again and again.
        for limit in [Duration::ZERO, Duration::from_micros(300), Duration::from_millis(40), Duration::from_millis(1100)] {
            let (start, mut times) = (Instant::now(), 0);
            let mut guard = nothing.lock();
            loop {
                guard.wait_for(limit.saturating_sub(start.elapsed()));
                times += 1;
                if start.elapsed() >= limit {
                    break;
                }
            }
            assert!(times < 20, "{limit:?}: woke {times} times");
        }
        // Somebody calls long before the time is up. It may be as long as one likes. (The second one passes 2^64
        // nanoseconds by so little that a Mac by itself would sleep for a microsecond.)
        let passes = Duration::from_nanos(u64::MAX) + Duration::from_micros(1);
        for limit in [Duration::from_secs(50), passes, Duration::from_secs(1 << 40), Duration::MAX] {
            let start = Instant::now();
            let calls = nothing.clone();
            let caller = Thread::start(c"calls", STACK, move || {
                std::thread::sleep(Duration::from_millis(20));
                *calls.lock() = true;
                calls.wake();
            });
            let (mut there, mut times) = (nothing.lock(), 0);
            while !*there {
                there.wait_for(limit);
                times += 1;
            }
            *there = false;
            drop(there);
            caller.expect("a thread").wait();
            assert!(start.elapsed() < Duration::from_secs(40) && times < 20, "{limit:?}: slept {times} times");
        }
    });
}

#[test]
fn what_is_shared_goes_with_the_last_who_has_it() {
    let gone = Arc::new(AtomicUsize::new(0));
    let first = Shared::new(Counted(gone.clone()));
    let second = first.clone();
    drop(first);
    assert_eq!(gone.load(SeqCst), 0);
    // Somebody never gave it back.
    std::mem::forget(second.lock());
    drop(second);
    assert_eq!(gone.load(SeqCst), 1);
}

/// `To::<T>::ANOTHER_THREAD` tells whether a value of the type `T` may go to another thread: a type's own
/// constant comes before one of a trait, but only where its condition holds.
struct To<T>(PhantomData<T>);

impl<T: Send> To<T> {
    const ANOTHER_THREAD: bool = true;
}

trait Stays {
    const ANOTHER_THREAD: bool = false;
}

impl<T> Stays for To<T> {}

/// What the compiler has to refuse: a lock is given back by the thread that took it, and what may not go
/// to another thread cannot be shared either.
#[test]
fn a_guard_stays_on_its_thread() {
    type Shareless = std::cell::Cell<u8>; // may go to another thread, but not be in two
    assert_eq!([To::<Shareless>::ANOTHER_THREAD, To::<&Shareless>::ANOTHER_THREAD], [true, false]);
    assert_eq!([To::<Guard<'_, u8>>::ANOTHER_THREAD, To::<&Guard<'_, u8>>::ANOTHER_THREAD], [false, false]);
    assert_eq!([To::<Shared<Shareless>>::ANOTHER_THREAD, To::<&Shared<Shareless>>::ANOTHER_THREAD], [true, true]);
    assert_eq!([To::<Shared<*const u8>>::ANOTHER_THREAD, To::<&Shared<*const u8>>::ANOTHER_THREAD], [false, false]);
}
