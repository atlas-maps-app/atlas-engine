//! What only the debug package has (docs/parts/debug.md), as a panel finds it: the last lines of the log. The phone is
//! the stand-in that `android.rs` has, too.
//!
//! All of the process has the same lines. There is one phone at a time, so while a test has it nobody else writes any.
#![forbid(unsafe_code)]

use atlas_measure::{AllocScope, CountingAlloc, heap_tracking_active};
use atlas_window::android::stand_in::{Model, Phone, Shape};
use atlas_window::debug::{crash, lines, newest};
use atlas_window::ndk::AWINDOW_FLAG_KEEP_SCREEN_ON;
use atlas_window::{Window, WindowConfig, log, log_error};
use std::sync::{Arc, Mutex};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// The lines from this number on, each with its number.
fn from(first: u64) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    lines(first, &mut |number, line| out.push((number, line.to_string())));
    out
}

/// Runs a program from its start to its end.
fn run(phone: &Phone, program: impl FnOnce() + Send + 'static) {
    let done = Arc::new(Mutex::new(false));
    let told = done.clone();
    let activity = phone.run(move |_| {
        program();
        *told.lock().unwrap() = true;
    });
    activity.end(); // which waits for it
    assert!(*done.lock().unwrap(), "the program has failed: {:#?}", phone.errors());
}

/// Whoever wrote them, and whether as an error or not: what the system says of the activity on one thread, and what the
/// program says on another. The last 200 are there, as the log has them, and each has the number after the one before.
#[test]
fn e2e_debug_has_the_last_lines_of_the_log() {
    let phone = Phone::new(&Model::default());
    let before = newest();
    run(&phone, || {
        for n in 0..250 {
            if n % 7 == 0 {
                log_error(format_args!("wrong {n}"))
            } else {
                log(format_args!("line {n}"))
            };
        }
    });
    let log = phone.log();
    assert!(log.iter().any(|line| line.starts_with("on a Nobody")) && log.last().is_some_and(|line| line == "is gone"), "{log:#?}");
    assert_eq!(newest() - before, log.len() as u64, "one number for each line");
    let there = from(0);
    assert_eq!(there.len(), 200);
    let numbered = (before + 1..).zip(log.iter().cloned());
    assert_eq!(there, numbered.skip(log.len() - 200).collect::<Vec<_>>());
    // Whoever has some of them asks for the rest.
    assert_eq!(from(newest() - 2), there[197..]);
    assert_eq!(from(newest() + 1), []);
}

/// Lines of all lengths, from one letter to as many as a line has at most. Whatever is there after each is whole, and is the
/// end of what was written; and nothing has gone that there was room for: 200 lines, or 30 KB of them.
#[test]
fn e2e_debug_no_line_is_written_over_while_it_is_there() {
    let phone = Phone::new(&Model::default());
    run(&phone, || {
        let (mut written, mut shortest, mut fewest) = (Vec::new(), usize::MAX, usize::MAX);
        let mut random = 1u32;
        for n in 0..6000 {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            // Short ones for a while, then long ones, then any.
            let most = [40, 999, 300][n / 500 % 3];
            let long = 1 + (random >> 16) as usize % most;
            // Letters of one byte and of three, so that a line that is cut or mixed with another one is no text any more.
            let mut line = n.to_string();
            line.truncate(long);
            for letter in "\u{6d77}a".chars().cycle() {
                if line.len() + letter.len_utf8() > long {
                    break;
                }
                line.push(letter);
            }
            log(format_args!("{line}"));
            written.push(line);
            let there = from(0);
            // (At first those of others are there as well.)
            let there = &there[there.len().saturating_sub(written.len())..];
            let end = &written[written.len() - there.len()..];
            assert!(there.iter().map(|(_, line)| line).eq(end), "after line {n}: {there:#?}");
            assert!(there.windows(2).all(|two| two[1].0 == two[0].0 + 1) && there.last().is_some_and(|last| last.0 == newest()));
            if written.len() > 250 {
                let bytes = end.iter().map(String::len).sum::<usize>();
                assert!(there.len() == 200 || bytes > 30_000, "after line {n}: {} lines of {bytes} bytes", there.len());
                (shortest, fewest) = (shortest.min(bytes), fewest.min(there.len()));
            }
        }
        assert!(shortest < 6000 && fewest < 70, "both limits are reached: {shortest} bytes, {fewest} lines");
    });
}

/// Where the camera is and how quick the pictures are goes to the system's log twice a second while something moves. After two
/// minutes there would be nothing else among the last lines, and a panel shows the same.
#[test]
fn e2e_debug_what_is_said_all_the_time_is_not_among_the_last_lines() {
    let phone = Phone::new(&Model::default());
    let before = newest();
    let activity = phone.run(|_| {
        let config = WindowConfig { title: "", width: 0, height: 0, high_density: true, take_focus: true };
        let mut window = Window::open(&config).expect("a window");
        for n in 0..300 {
            window.set_title(&format!("title {n}"));
        }
        log(format_args!("something happens"));
    });
    activity.open(Shape::new(1080, 2400, 0));
    activity.end();
    let (titles, others): (Vec<String>, Vec<String>) = phone.log().into_iter().partition(|line| line.starts_with("title "));
    assert_eq!(titles, (0..300).map(|n| format!("title {n}")).collect::<Vec<_>>(), "the system's log has them all");
    assert!(others.contains(&"something happens".to_string()));
    assert_eq!(from(before + 1).into_iter().map(|(_, line)| line).collect::<Vec<_>>(), others);
}

/// A panel may write to the log itself while it reads it, and that is over when it has seen what there was.
#[test]
fn e2e_debug_whoever_reads_the_lines_may_write_some() {
    let phone = Phone::new(&Model::default());
    run(&phone, || {
        for n in 0..50 {
            log(format_args!("line {n}"));
        }
        let (first, mut seen) = (newest() - 49, 0);
        lines(first, &mut |number, line| {
            assert_eq!((number, line), (first + seen, &*format!("line {seen}")));
            log(format_args!("has seen {line}"));
            seen += 1;
        });
        assert_eq!((seen, newest()), (50, first + 99));
        // Also if what is written meanwhile takes the place of what was to come: that is left out.
        let mut numbers = Vec::new();
        lines(0, &mut |number, _| {
            for n in 0..150 {
                log(format_args!("{n}"));
            }
            numbers.push(number);
        });
        assert!(numbers.len() < 5 && numbers.windows(2).all(|two| two[0] < two[1]), "{numbers:?}");
    });
}

/// A panel looks at the lines before every picture, and lines are written while people fly: neither asks for memory.
#[test]
fn e2e_debug_lines_take_no_memory() {
    let phone = Phone::new(&Model::default());
    run(&phone, || {
        assert!(heap_tracking_active());
        log(format_args!("the first one"));
        let scope = AllocScope::begin();
        for n in 0..1000 {
            log(format_args!("line {n}"));
        }
        // (This phone keeps them all, and makes room for each and for its list.)
        assert!((1000..1100).contains(&scope.allocs()), "{}", scope.allocs());
        let (scope, mut letters) = (AllocScope::begin(), 0);
        (0..100).for_each(|n| lines(n, &mut |_, line| letters += line.len()));
        assert_eq!((scope.allocs(), letters), (0, 100 * 200 * "line 999".len()));
    });
}

/// Who asks for a crash gets one on a phone. This one counts them, so that whoever has a button for it can be tested.
#[test]
fn e2e_debug_a_crash_is_what_was_asked_for() {
    let phone = Phone::new(&Model::default());
    run(&phone, || {
        log(format_args!("before"));
        crash();
        log(format_args!("after"));
        crash();
    });
    assert_eq!(phone.crashes(), 2);
}

/// While it measures by itself the screen stays on. Whoever goes on after that gets it back as it was: a phone that never goes dark
/// any more is empty in the evening.
#[test]
fn e2e_debug_the_screen_may_go_dark_again() {
    let phone = Phone::new(&Model::default());
    let (tell, hear) = std::sync::mpsc::channel();
    let (go_on, wait) = std::sync::mpsc::channel();
    let activity = phone.run(move |_| {
        let config = WindowConfig { title: "", width: 0, height: 0, high_density: true, take_focus: true };
        let window = Window::open(&config).expect("a window");
        for step in [Window::keep_screen_on, Window::let_screen_go_dark, Window::let_screen_go_dark] {
            step(&window);
            tell.send(()).expect("the test is there");
            wait.recv().expect("the test is there");
        }
    });
    activity.open(Shape::new(1080, 2400, 0));
    for flags in [AWINDOW_FLAG_KEEP_SCREEN_ON, 0, 0] {
        hear.recv().expect("the program is there");
        assert_eq!(activity.life().flags, flags);
        go_on.send(()).expect("the program is there");
    }
    activity.end();
    assert_eq!(phone.faults(), [""; 0]);
}
