//! What the debug package writes down when it crashes (docs/parts/debug.md), and that Android hears of it all the same. The phone
//! is the stand-in that `android.rs` has, too. No thread really crashes here: the stand-in does what the system does then.
#![forbid(unsafe_code)]

use atlas_measure::{AllocScope, CountingAlloc, heap_tracking_active};
use atlas_window::android::stand_in::{Crash, Do, LIBRARY, Model, Phone, Report};
use atlas_window::log;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::Duration;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// Longer than anything here takes on a busy machine.
const TOO_LONG: Duration = Duration::from_secs(60);

/// What is where in memory, as the system lists it, on a phone where the program lies in its package.
const MAPS: &str = "\
12c00000-32c00000 rw-p 00000000 00:00 0                                  [anon:dalvik-main space (region space)]
7a10000000-7a10080000 r--p 00004000 fe:2e 7311                           /data/app/~~a==/program-b==/base.apk
7a10080000-7a10123000 r-xp 00084000 fe:2e 7311                           /data/app/~~a==/program-b==/base.apk
7b52000000-7b52400000 r-xp 00000000 fe:09 1822                           /vendor/lib64/hw/vulkan.of-a-phone.so
7ff0000000-7ff0800000 rw-p 00000000 00:00 0                              [stack]
";

/// The folder of a phone, and beside it the list of what is where. Both go with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("atlas-crash-{}-{name}", std::process::id()));
        fs::create_dir_all(folder.join("files")).expect("a folder");
        fs::write(folder.join("maps"), MAPS).expect("a file");
        Self(folder)
    }

    /// A phone with it, whose program has begun, and has nothing more to say: it would do so on a thread of its own, at any time.
    fn phone(&self) -> Phone {
        self.phone_ahead(0)
    }

    /// The same where the clocks are so many seconds ahead of UTC.
    fn phone_ahead(&self, ahead: i64) -> Phone {
        let (folder, maps) = (Some(self.0.join("files")), Some(self.0.join("maps")));
        let phone = Phone::new(&Model { folder, maps, ahead, ..Model::default() });
        let activity = phone.run(|_| ());
        activity.does(Do::Start);
        activity.end();
        phone
    }

    fn log(&self) -> String {
        fs::read_to_string(self.0.join("files/log.0")).expect("a file of text")
    }

    /// What the log says of a crash: all from there on, without the time.
    fn crash(&self) -> String {
        let log = self.log();
        let at = log.find("== The program has crashed").unwrap_or_else(|| panic!("no word of it: {log}"));
        assert_eq!(log[..at].rsplit_once('\n').expect("a line before it").1.len(), 13, "the time is in front of it");
        assert_eq!(log.matches("== The program has crashed").count(), 1);
        log[at..].to_string()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// In the driver, which our library has called.
fn in_the_driver() -> Crash {
    let mut registers = core::array::from_fn(|n| 0x0101_0101_0101_0101 * n as u64);
    registers[30] = LIBRARY.start as u64 + 0x9_abcd;
    Crash { signal: 11, code: 1, address: 0xdead_beef, registers, stack: 0x7f_f012_3450, instruction: 0x7b_5212_3456 }
}

/// Everything that a crash has to say is in the file by the time that Android hears of it, which is with the same signal.
#[test]
fn e2e_debug_a_crash_is_written_down_before_android_ends_the_program() {
    let names = [(4, "ILL"), (5, "TRAP"), (6, "ABRT"), (7, "BUS"), (8, "FPE"), (11, "SEGV"), (31, "SYS")];
    for (signal, name) in names {
        let folder = Folder::new(name);
        let phone = folder.phone();
        let crash = Crash { signal, code: 2, ..in_the_driver() };
        phone.crash(&crash);
        let [Report { thread, log, .. }] = phone.reports()[..] else { panic!("{:?}", phone.reports()) };
        assert_eq!(phone.reports(), [Report { signal, code: 2, address: crash.address, thread, log }]);
        assert_eq!(log, folder.log().len() as u64, "Android has ended the program before all was said");
        let mut expected = format!(
            "== The program has crashed: signal {signal} (SIG{name}), code 2, address 0x00000000deadbeef, in thread {thread}\n\
             pc  0x0000007b52123456\n\
             lr  0x0000007a1009abcd is library + 0x000000000009abcd\n\
             sp  0x0000007ff0123450\n"
        );
        for (n, value) in crash.registers.iter().enumerate() {
            let end = if n % 4 == 3 || n == 30 { "\n" } else { "  " };
            expected += &format!("{:<3} 0x{value:016x}{end}", format!("x{n}"));
        }
        expected += &MAPS.lines().skip(2).take(2).map(|line| format!("{line}\n")).collect::<String>();
        assert_eq!(folder.crash(), expected);
    }
}

/// A program that gives itself up sends itself a signal, and nothing would come after that if it were only looked at. The log
/// says who has sent it.
#[test]
fn e2e_debug_a_signal_that_was_sent_reaches_android() {
    for code in [0, -1, -6] {
        let folder = Folder::new(&format!("sent{code}"));
        let phone = folder.phone();
        let crash = Crash { signal: 6, code, address: phone.pid() as u64 | 10_123 << 32, ..in_the_driver() };
        phone.crash(&crash);
        let [Report { signal, code: reported, address, thread, .. }] = phone.reports()[..] else { panic!("{:?}", phone.reports()) };
        assert_eq!((signal, reported, address), (6, code, crash.address));
        let first =
            format!("== The program has crashed: signal 6 (SIGABRT), code {code}, sent by process {}, in thread {thread}\n", phone.pid());
        assert!(folder.crash().starts_with(&first), "{}", folder.crash());
    }
}

/// The upper bits of an address may say more than where it leads: to which piece of memory it belongs, without which Android's report
/// could not say what was wrong, or that nobody has changed it. Of the second kind is the place where a function goes back to.
#[test]
fn e2e_debug_a_crash_has_addresses_with_all_that_a_processor_says() {
    let folder = Folder::new("signed");
    let phone = folder.phone();
    let mut crash = Crash { address: 0xb400_007b_1234_5670, ..in_the_driver() };
    crash.registers[30] |= 0x35_a480_0000_0000;
    phone.crash(&crash);
    assert_eq!(phone.reports()[0].address, crash.address);
    let said = folder.crash();
    let expected = [
        "code 1, address 0xb400007b12345670, in thread ",
        "\nlr  0x0000007a1009abcd is library + 0x000000000009abcd\n",
        "  x30 0x0035a4fa1009abcd\n7a10080000-7a10123000 r-xp ",
    ];
    assert!(expected.iter().all(|words| said.contains(words)), "{said}");
}

/// The time in front of it is the one that the clocks of the place show, as in all other lines, also where these are behind UTC.
#[test]
fn e2e_debug_a_crash_says_when_it_was() {
    let of_the_day = |line: &str| -> i64 {
        let numbers = line[..12].split([':', '.']).map(|number| number.parse::<i64>().expect("a number"));
        numbers.zip([3_600_000, 60_000, 1000, 1]).map(|(number, one)| number * one).sum()
    };
    for ahead in [-5 * 3600, -9 * 3600 - 1800, 0, 5 * 3600 + 1800] {
        let folder = Folder::new(&format!("ahead{ahead}"));
        folder.phone_ahead(ahead).crash(&in_the_driver());
        let log = folder.log();
        let crash = log.lines().find(|line| line.contains("== The program has crashed")).expect("it is there");
        let since = (of_the_day(crash) - of_the_day(&log)).rem_euclid(24 * 3_600_000);
        assert!(since < 60_000, "{ahead}: {since} ms after the first line: {crash}");
    }
}

/// Two threads that crash at the same time do not write into each other's words, and the second one does not end the program
/// before the first one has said all.
#[test]
fn e2e_debug_two_threads_crash_at_once() {
    let folder = Folder::new("two");
    let phone = folder.phone();
    let (first, second) = (in_the_driver(), Crash { signal: 7, address: 0x1234, ..in_the_driver() });
    let ((begins, has_begun), (goes_on, may_go_on), (ends, has_ended)) = (channel(), channel(), channel());
    // The first one stands still in the middle of it...
    phone.in_the_next("gettid", move || {
        begins.send(()).expect("somebody waits");
        may_go_on.recv_timeout(TOO_LONG).expect("nobody lets it go on");
    });
    std::thread::scope(|threads| {
        let one = threads.spawn(|| phone.crash(&first));
        has_begun.recv_timeout(TOO_LONG).expect("it crashes");
        // ...until the second one waits for it, and that takes as long as the first one does.
        let go = goes_on.clone();
        phone.in_the_next("nanosleep", move || {
            go.send(()).expect("it still waits");
            has_ended.recv_timeout(TOO_LONG).expect("the first one ends");
        });
        let two = threads.spawn(|| phone.crash(&second));
        while !one.is_finished() && !two.is_finished() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = goes_on.send(()); // (in case that the second one has not waited)
        one.join().expect("the first thread");
        let _ = ends.send(());
        two.join().expect("the second thread");
    });
    let (whole, reports) = (folder.log().len() as u64, phone.reports());
    assert!(folder.crash().contains("signal 11 (SIGSEGV)"));
    assert!(reports.iter().all(|report| report.log == whole), "{reports:?}, and the file has {whole} bytes");
    let said: Vec<(i32, u64)> = reports.iter().map(|report| (report.signal, report.address)).collect();
    assert_eq!(said, [(11, first.address), (7, second.address)]);
}

/// But it does not wait for ever: the first one may have come to a place that nobody comes back from.
#[test]
fn e2e_debug_nobody_waits_for_ever_for_a_thread_that_has_crashed() {
    let folder = Folder::new("stuck");
    let phone = folder.phone();
    let ((begins, has_begun), (goes_on, may_go_on)) = (channel(), channel());
    phone.in_the_next("gettid", move || {
        begins.send(()).expect("somebody waits");
        may_go_on.recv_timeout(TOO_LONG).expect("nobody lets it go on");
    });
    // (If the second one is still there after a thousand looks, the first one goes on. Then this test ends in any case.)
    static WAITS_FOR_EVER: AtomicBool = AtomicBool::new(false);
    let go = goes_on.clone();
    phone.in_call(1000, "nanosleep", move || {
        WAITS_FOR_EVER.store(true, Ordering::SeqCst);
        go.send(()).expect("it still waits");
    });
    std::thread::scope(|threads| {
        threads.spawn(|| phone.crash(&in_the_driver()));
        has_begun.recv_timeout(TOO_LONG).expect("it crashes");
        phone.crash(&Crash { signal: 7, ..in_the_driver() });
        let reports: Vec<i32> = phone.reports().iter().map(|report| report.signal).collect();
        let _ = goes_on.send(());
        assert!(!WAITS_FOR_EVER.load(Ordering::SeqCst));
        assert_eq!(reports, [7], "Android has to hear of the second one meanwhile");
        assert_eq!(phone.slept(), Duration::from_millis(100));
    });
    assert!(folder.crash().contains("signal 11 (SIGSEGV)"));
}

/// If something else goes wrong while a crash is written down, Android hears of that one first, and nothing comes round again.
/// (If the same goes wrong once more, the system ends the program by itself: that signal has to wait until this one is done.)
#[test]
fn e2e_debug_a_crash_while_one_is_written_down_goes_to_android() {
    let folder = Folder::new("nested");
    let phone = folder.phone();
    phone.in_the_next("gettid", || atlas_window::android::stand_in::crash(&Crash { signal: 7, address: 1, ..in_the_driver() }));
    phone.crash(&in_the_driver());
    let reports: Vec<(i32, u64)> = phone.reports().iter().map(|report| (report.signal, report.address)).collect();
    assert_eq!(reports, [(7, 1), (11, in_the_driver().address)]);
    assert!(folder.crash().contains("address 0x00000000deadbeef"));
}

/// The thread that crashes may be the one that hands out memory. What the program does then takes none: the second crash, which
/// goes to Android without it, costs the stand-in as much as the first one.
#[test]
fn e2e_debug_a_crash_takes_no_memory() {
    assert!(heap_tracking_active());
    let folder = Folder::new("memory");
    let phone = folder.phone();
    let [first, second] = [0; 2].map(|_| {
        let scope = AllocScope::begin();
        phone.crash(&in_the_driver());
        scope.allocs()
    });
    assert_eq!(first, second);
    assert_eq!((phone.reports().len(), folder.crash().contains("x30 ")), (2, true));
}

/// However long the log is, there is room for a crash. And without a list of what is in memory, or with one that makes no
/// sense, the rest of it is there.
#[test]
fn e2e_debug_a_crash_has_room_and_needs_no_list() {
    let lines = [
        String::new(),
        "z".repeat(9000),
        format!("{}\n7b52000000-7b52400000 {}\n", "7".repeat(5000), "/".repeat(3000)),
        "-\n-\n7b52000000\n".into(),
    ];
    for (n, list) in lines.into_iter().enumerate() {
        let folder = Folder::new(&format!("full{n}"));
        fs::write(folder.0.join("maps"), &list).expect("a file");
        let phone = folder.phone();
        let activity = phone.run(|_| {
            for n in 0..12_000 {
                log(format_args!("{n} {}", "a".repeat(100)));
            }
        });
        activity.does(Do::Start);
        activity.end();
        assert!(folder.log().ends_with(" unless the program crashes.\n"));
        phone.crash(&in_the_driver());
        let (said, whole) = (folder.crash(), folder.log().len());
        assert!(said.contains("x30 0x0000007a1009abcd\n") && whole < 1 << 20, "{whole} bytes: {said}");
        let after = said.split_once("x30 0x0000007a1009abcd\n").expect("there").1;
        assert_eq!(after, if n == 2 { format!("7b52000000-7b52400000 {}\n", "/".repeat(477)) } else { String::new() });
    }
}

/// Where there is no file to write to, the program leaves everything to Android.
#[test]
fn e2e_debug_without_a_file_android_is_not_disturbed() {
    let phone = Phone::new(&Model::default());
    phone.run(|_| ()).does(Do::Start);
    phone.crash(&in_the_driver());
    assert_eq!(phone.reports().iter().map(|report| (report.signal, report.log)).collect::<Vec<_>>(), [(11, 0)]);
}

/// The button for it on the panel, from the thread of the program.
#[test]
fn e2e_debug_a_crash_on_purpose_is_one() {
    let folder = Folder::new("purpose");
    let phone = folder.phone();
    let activity = phone.run(|_| atlas_window::debug::crash());
    activity.does(Do::Start);
    activity.end();
    assert_eq!((phone.crashes(), phone.reports()[0].signal, phone.reports()[0].address), (1, 11, 8));
    assert!(folder.crash().contains("address 0x0000000000000008"));
}
