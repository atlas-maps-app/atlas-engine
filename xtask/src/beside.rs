//! Runs test files beside each other.
//!
//! One after the other they leave most of a machine idle: of the tests in a file only one draws at a time
//! (`gpu_lock`), and a driver on the CPU does not keep eight processors busy with that. What has to be as
//! if they ran in a row: every test counts once, and what a file prints is in one piece.
//! (`docs/TESTING.md` says how it is to be used.)

use super::ledger::Binary;
use super::libtest::{self, Outcome};
use std::cmp::Reverse;
use std::io::{self, Write};
use std::process::Command;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Mutex, mpsc};
use std::time::Duration;
use std::{env, thread};

/// What measures how long something takes, or has a window go by the clock for some seconds: a test file, or one
/// test of a file as the ledger names it. Beside others these would say how busy the machine is, and so they run
/// when all others are done, one by one. (`e2e_what_measures_time_runs_alone` in rules.rs finds those that are
/// missing.)
const ALONE: [&str; 44] = [
    "assembler/tests/alone.rs::for_what_is_large_the_tiles_are_told_in_few_words",
    "assembler/tests/mosaic.rs::a_coast_that_loses_its_corners_one_by_one_takes_no_longer",
    "assembler/tests/union.rs::detail_in_a_small_place_takes_no_longer",
    "crates/atlas_android/tests/program.rs::e2e_on_android_a_line_takes_about_a_second",
    "crates/atlas_android/tests/program.rs::e2e_on_android_a_surface_that_is_of_no_use_ends_it",
    "crates/atlas_android/tests/program.rs::e2e_on_android_the_best_picture_waits_for_a_moment_of_rest",
    "crates/atlas_android/tests/program.rs::e2e_on_android_the_log_says_what_pictures_cost",
    "crates/atlas_android/tests/program.rs::e2e_on_android_what_takes_too_long_is_not_measured_better",
    "crates/atlas_app/tests/debug_panel.rs",
    "crates/atlas_app/tests/live.rs::e2e_window_a_new_number_glides_in",
    "crates/atlas_app/tests/live.rs::e2e_window_closes_while_a_question_is_on_its_way",
    "crates/atlas_app/tests/live.rs::e2e_window_nobody_is_asked_while_the_lights_are_off",
    "crates/atlas_app/tests/night.rs::e2e_window_draws_a_still_aurora_at_its_own_pace",
    "crates/atlas_app/tests/night.rs::e2e_window_goes_on_after_a_pause_without_a_leap",
    "crates/atlas_app/tests/night.rs::e2e_window_has_the_sun_where_the_clock_says",
    "crates/atlas_app/tests/night.rs::e2e_window_hurries_while_eyes_adapt_and_sleeps_afterwards",
    "crates/atlas_app/tests/night.rs::e2e_window_rests_at_dusk_while_the_sun_goes_down",
    "crates/atlas_app/tests/options.rs::e2e_measuring_says_what_programs_cost",
    "crates/atlas_app/tests/relief.rs::e2e_window_at_rest_has_all_of_the_relief",
    "crates/atlas_app/tests/relief.rs::e2e_window_at_rest_shows_relief_that_comes_late",
    "crates/atlas_app/tests/window.rs::e2e_window_draws_every_pixel_at_rest_and_with_the_key",
    "crates/atlas_app/tests/window.rs::e2e_window_draws_only_when_something_changes",
    "crates/atlas_app/tests/world.rs",
    "crates/atlas_gate/tests/inflate.rs::e2e_the_shortest_blocks_are_not_the_most_expensive",
    "crates/atlas_gate/tests/world.rs::e2e_much_more_takes_much_longer_but_not_very_much",
    "crates/atlas_store/tests/flights.rs::e2e_a_thread_reads_while_somebody_flies",
    "crates/atlas_sys/tests/falling_asleep.rs",
    "crates/atlas_sys/tests/thread.rs::a_time_limit_is_kept",
    "crates/atlas_window/tests/android.rs::e2e_activity_gives_up_a_surface_that_shows_nothing",
    "crates/atlas_window/tests/android.rs::e2e_activity_has_a_picture_when_the_system_asks_for_one",
    "crates/atlas_window/tests/android.rs::e2e_activity_tries_a_surface_again",
    "tests/e2e/tests/aurora.rs::e2e_aurora_takes_no_samples_where_no_oval_is",
    "tests/e2e/tests/blocks.rs::e2e_nobody_writes_where_a_picture_in_flight_reads",
    "tests/e2e/tests/budget.rs",
    "tests/e2e/tests/internet_wire.rs::e2e_internet_a_server_that_takes_its_time_does_not_get_more_of_it",
    "tests/e2e/tests/internet_wire.rs::e2e_internet_nobody_waits_for_an_answer_that_is_not_wanted",
    "tests/e2e/tests/internet_wire.rs::e2e_internet_where_nobody_is_that_is_said_at_once",
    "tests/e2e/tests/names_life.rs::e2e_the_wait_for_names_to_go_begins_when_they_are_told_to",
    "tests/e2e/tests/stars_life.rs::e2e_the_wait_for_stars_to_go_begins_when_they_are_told_to",
    "tests/e2e/tests/timing.rs",
    "tests/e2e/tests/turned.rs::e2e_a_present_that_blocks_is_waiting_and_no_work",
    "tests/e2e/tests/wire.rs::e2e_a_server_that_takes_its_time_does_not_get_more_of_it",
    "tests/e2e/tests/wire.rs::e2e_nobody_waits_for_an_answer_that_is_not_wanted",
    "tests/e2e/tests/wire.rs::e2e_where_nobody_is_that_is_said_at_once",
];

/// Tests that take so long that each is a program of its own, beside the rest of its file: of those in one
/// program only one draws at a time. They begin, or everybody would wait for them at the end.
const LONG: [&str; 2] = [
    "tests/e2e/tests/programs.rs::e2e_a_cut_program_draws_what_the_whole_one_draws",
    "tests/e2e/tests/programs.rs::e2e_the_driver_gets_the_parts_that_are_on_and_nothing_else",
];

/// A program that says what it did as libtest does: a test file, or a part of the tests in it.
pub struct Run {
    pub name: String,
    pub command: Command,
    pub alone: bool,
    /// How long it takes, compared with others.
    pub long: usize,
}

/// What came of it.
#[derive(Debug, PartialEq, Eq)]
pub struct Ran {
    pub name: String,
    pub tests: Vec<(String, Outcome)>,
    pub success: bool,
    pub again: Again,
}

/// Whether this is what came of it the first time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Again {
    No,
    /// It had failed beside others, and this is what came of it alone.
    Alone,
    /// It had failed alone, and this is the last of the runs in which it had to pass twice in a row.
    Twice,
}

/// The tests of a file: all at once, or without those that take long or run alone, and these.
pub fn runs(file: &Binary, source: &str) -> Vec<Run> {
    let start = |options: &[&str], alone: bool, long: usize| {
        let mut command = Command::new(&file.executable);
        // As cargo starts them: in the package's directory.
        command.args(options).current_dir(&file.package_dir).env("CARGO_MANIFEST_DIR", &file.package_dir);
        // Who needs the developer tool has it here, and leaves cargo alone (crates/atlas_app/tests/bundle.rs).
        if let Ok(this) = env::current_exe() {
            command.env("ATLAS_XTASK", this);
        }
        Run { name: file.crate_root.clone(), command, alone, long }
    };
    let of = |list: &[&'static str]| -> Vec<&str> {
        list.iter().filter_map(|name| name.strip_prefix(&*file.crate_root)?.strip_prefix("::")).collect()
    };
    let (long, alone) = (of(&LONG), of(&ALONE));
    if long.is_empty() && alone.is_empty() {
        return vec![start(&[], ALONE.contains(&&*file.crate_root), how_long(source))];
    }
    let others: Vec<&str> = long.iter().chain(&alone).flat_map(|name| ["--skip", name]).collect();
    let mut runs = vec![start(&[&["--exact"], &others[..]].concat(), false, how_long(source))];
    runs.extend(long.iter().map(|name| start(&["--exact", name], false, usize::MAX)));
    if !alone.is_empty() {
        runs.push(start(&[&["--exact"], &alone[..]].concat(), true, 0));
    }
    runs
}

/// A guess at how long a test file takes, compared with others, so that nobody has to keep a list: those that
/// draw take longest, and they draw as often as they have loops (over places, sizes, screens). An order by this
/// was within 3% of the best there is.
fn how_long(source: &str) -> usize {
    if source.contains("gpu_lock(") { source.matches("for ").count() } else { 0 }
}

/// How many run at a time: as many as `ATLAS_TESTS_AT_ONCE` says, or else one more than the machine has pairs of
/// processors.
pub fn at_once() -> Result<usize, String> {
    let processors = thread::available_parallelism().map_or(1, |n| n.get());
    so_many(env::var("ATLAS_TESTS_AT_ONCE").ok().as_deref(), processors)
}

fn so_many(asked: Option<&str>, processors: usize) -> Result<usize, String> {
    let Some(asked) = asked else { return Ok(processors / 2 + 1) };
    asked.parse().ok().filter(|n| *n > 0).ok_or_else(|| format!("ATLAS_TESTS_AT_ONCE={asked} is no number of test files"))
}

/// Runs all of them and returns what came of each, in the same order. The long ones begin, and when none of
/// those is left that may run beside others, the rest runs one by one.
///
/// What fails beside others runs once more, alone, and that counts: a driver on the CPU gives up on a picture
/// after 30 seconds, and that is no defect.
///
/// Alone is not undisturbed: nobody here can stop what else a system does, or what a virtual machine stands on.
/// So what fails though it began alone gets another chance too, but has to pass twice in a row. (Until 2026-12-24
/// it had none. Then three whole checks of four ended with a failure that nobody could repeat, each time of another
/// expectation. In one of them two pictures of the same work had taken 37 and 55 ms, each the fastest of five.)
///
/// The caller has to say which these were.
pub fn run(runs: Vec<Run>, at_once: usize, log: &mut dyn Write) -> io::Result<Vec<Ran>> {
    let mut came: Vec<Option<Ran>> = runs.iter().map(|_| None).collect();
    let (alone, mut beside): (Vec<_>, Vec<_>) = runs.into_iter().enumerate().partition(|(_, run)| run.alone);
    beside.sort_by_key(|(_, run)| Reverse(run.long));
    let (mut again, mut written) = (Vec::new(), Ok(()));
    let work = |(_, run): &mut (usize, Run)| start(run);
    each(beside, at_once, work, |(n, run), (printed, ran)| {
        let one = if ran.success {
            came[n] = Some(ran);
            write!(log, "\n     Running {}\n{printed}", run.name)
        } else {
            again.push((n, run));
            write!(log, "\n     Running {} (fails beside others, and runs once more, alone)\n{}", ran.name, does_not_count(&printed))
        };
        if written.is_ok() {
            written = one;
        }
    });
    written?;
    let again = again.into_iter().map(|(n, run)| (n, run, Again::Alone));
    for (n, mut run, mut again) in again.chain(alone.into_iter().map(|(n, run)| (n, run, Again::No))) {
        let (mut printed, mut ran) = start(&mut run);
        if !ran.success && again == Again::No {
            again = Again::Twice;
            for so_far in ["fails though it runs alone, and has to pass twice in a row", "passes once"] {
                write!(log, "\n     Running {} ({so_far})\n{}", run.name, does_not_count(&printed))?;
                (printed, ran) = start(&mut run);
                if !ran.success {
                    break;
                }
            }
        }
        write!(log, "\n     Running {}\n{printed}", run.name)?;
        came[n] = Some(Ran { again, ..ran });
    }
    Ok(came.into_iter().map(|ran| ran.expect("each of them ran")).collect())
}

/// What a program printed, without the line that sums it up, for whoever adds these up.
fn does_not_count(printed: &str) -> String {
    printed.split_inclusive('\n').filter(|line| !line.starts_with("test result: ")).collect()
}

/// What a program prints, and what came of it. One that cannot be started has failed.
fn start(run: &mut Run) -> (String, Ran) {
    let out = run.command.env_remove("ATLAS_LEDGER_UPDATE").env_remove("RUST_TEST_NOCAPTURE").output();
    let (stdout, stderr, success, how) = match out {
        Ok(out) => (out.stdout, out.stderr, out.status.success(), out.status.to_string()),
        Err(e) => (Vec::new(), Vec::new(), false, format!("cannot be started: {e}")),
    };
    let mut printed = String::from_utf8_lossy(&stdout).into_owned();
    let tests = printed.lines().filter_map(libtest::line).map(|(name, outcome)| (name.to_string(), outcome)).collect();
    let whole = libtest::whole(&printed);
    printed += &String::from_utf8_lossy(&stderr);
    if !success || whole.is_err() {
        printed += &format!("{}: {how}{}\n", run.name, whole.as_ref().err().map_or(String::new(), |why| format!(", {why}")));
    }
    (printed, Ran { name: run.name.clone(), tests, success: success && whole.is_ok(), again: Again::No })
}

/// Does something and says how much memory all programs that this one starts for it take at the most, together, in KB.
/// It asks `ps` so often, and does not see what is over in between. (What they share counts for each. Where there is
/// no `ps`, it is 0.)
pub fn watched<R>(often: Duration, work: impl FnOnce() -> R) -> (R, u64) {
    let (done, over) = mpsc::channel::<()>();
    let watch = move || {
        let mut most = 0;
        loop {
            let table = Command::new("ps").args(["-A", "-o", "pid,ppid,rss"]).output().map_or(Vec::new(), |out| out.stdout);
            most = most.max(below(std::process::id(), &String::from_utf8_lossy(&table)));
            // Nobody ever says something: it is over when the other end is gone.
            if over.recv_timeout(often) != Err(RecvTimeoutError::Timeout) {
                return most;
            }
        }
    };
    thread::scope(|scope| {
        let watch = scope.spawn(watch);
        let came = work();
        drop(done);
        (came, watch.join().expect("nothing in it can fail"))
    })
}

/// The memory of all programs that this one has started, and of those that they have, out of a table of all: the number
/// of each, that of who started it, and its memory.
fn below(top: u32, table: &str) -> u64 {
    let row = |line: &str| {
        let mut words = line.split_whitespace().map(|word| word.parse::<u64>().ok());
        Some([words.next()??, words.next()??, words.next()??])
    };
    let rows: Vec<[u64; 3]> = table.lines().filter_map(row).collect();
    let (mut these, mut sum, mut at) = (vec![u64::from(top)], 0, 0);
    while at < these.len() {
        for [number, by_whom, memory] in &rows {
            if *by_whom == these[at] && !these.contains(number) {
                these.push(*number);
                sum += memory;
            }
        }
        at += 1;
    }
    sum
}

/// Does `work` for every item, for so many at a time and in this order, and hands over what came of each as soon
/// as it is there, one after the other and on the caller's own thread.
pub fn each<T: Send, R: Send>(items: Vec<T>, at_once: usize, work: impl Fn(&mut T) -> R + Sync, mut done: impl FnMut(T, R)) {
    let (items, work) = (&Mutex::new(items.into_iter()), &work);
    let (tell, hear) = mpsc::channel();
    thread::scope(|scope| {
        for _ in 0..at_once {
            let tell = tell.clone();
            scope.spawn(move || {
                loop {
                    // (Not in the head of a loop: the lock would be held as long as the work takes.)
                    let next = items.lock().expect("nobody fails with the lock").next();
                    let Some(mut item) = next else { break };
                    let came = work(&mut item);
                    tell.send((item, came)).expect("somebody listens until all are done");
                }
            });
        }
        drop(tell);
        hear.into_iter().for_each(|(item, came)| done(item, came));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    /// A folder for programs that leave something for each other, gone with the test.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = env::temp_dir().join(format!("atlas-beside-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        /// What a test file could be: a script that runs in here.
        fn run(&self, name: &str, script: &str) -> Run {
            let mut command = Command::new("sh");
            command.args(["-c", script]).current_dir(&self.0);
            Run { name: name.into(), command, alone: false, long: 0 }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Waits until a file is there, but not for ever.
    const WAIT: &str = "wait_for() { n=0; until [ -e $1 ]; do n=$((n+1)); [ $n -lt 1000 ] || exit 3; sleep 0.01; done; }\n";

    /// What libtest prints about one test.
    fn passes(test: &str) -> String {
        format!("echo running 1 test; echo 'test {test} ... ok'; echo 'test result: ok. 1 passed; 0 failed'")
    }

    #[test]
    fn every_file_runs_once_however_many_run_at_a_time() {
        let folder = Folder::new("once");
        for at_once in [1, 2, 7, 30] {
            let one =
                |n| Run { alone: n % 9 == 4, ..folder.run(&format!("file {n}"), &format!("echo x >> {n}; {}", passes(&format!("t{n}")))) };
            let mut log = Vec::new();
            let came = run((0..20).map(one).collect(), at_once, &mut log).unwrap();
            let expected =
                |n| Ran { name: format!("file {n}"), tests: vec![(format!("t{n}"), Outcome::Ok)], success: true, again: Again::No };
            assert_eq!(came, (0..20).map(expected).collect::<Vec<_>>(), "{at_once} at a time");
            assert_eq!(libtest::passed(&String::from_utf8(log).unwrap()), 20);
            for n in 0..20 {
                assert_eq!(fs::read(folder.0.join(n.to_string())).unwrap(), b"x\n", "file {n}, {at_once} at a time");
                fs::remove_file(folder.0.join(n.to_string())).unwrap();
            }
        }
        assert_eq!(run(Vec::new(), 3, &mut Vec::new()).unwrap(), []);
    }

    /// Each of two waits for the other one to begin, and prints a line before that and more after it.
    #[test]
    fn two_run_at_a_time_and_do_not_get_into_each_others_words() {
        let folder = Folder::new("words");
        let one = |name: &str, other: &str| {
            let begins = format!("{WAIT}echo {name} begins; echo {name} complains >&2; touch {name}; wait_for {other}; sleep 0.1");
            folder.run(name, &format!("{begins}; {}", passes(name)))
        };
        let mut log = Vec::new();
        let came = run(vec![one("a", "b"), one("b", "a")], 2, &mut log).unwrap();
        assert!(came.iter().all(|ran| ran.success && ran.again == Again::No), "nobody ran beside them: {came:?}");
        let log = String::from_utf8(log).unwrap();
        let said = |n| {
            let test = format!("running 1 test\ntest {n} ... ok\ntest result: ok. 1 passed; 0 failed\n");
            format!("\n     Running {n}\n{n} begins\n{test}{n} complains\n")
        };
        assert!([["a", "b"], ["b", "a"]].iter().any(|order| log == order.map(said).concat()), "{log}");
    }

    /// Each says how many there are while it runs, and so what is alone; and the log says who begins.
    #[test]
    fn so_many_run_at_a_time_and_what_measures_time_alone() {
        let folder = Folder::new("alone");
        for at_once in [1, 3] {
            // Until there have been so many, everybody waits for more, but not for ever.
            let more = format!("n=$(ls in.* | wc -l); [ $n -lt {at_once} ] && [ ! -e full ] && [ $t -lt 1000 ]");
            let waits = format!("touch in.$$; t=0; while {more}; do t=$((t+1)); sleep 0.01; done; touch full");
            let script = format!("{waits}; echo running 1 test; echo test $n ... ok; rm in.$$; echo 'test result: ok. 1 passed; 0 failed'");
            let runs = (0..12).map(|n| Run { alone: n < 3, long: n % 5, ..folder.run(&format!("file {n}"), &script) });
            let mut log = Vec::new();
            let came = run(runs.collect(), at_once, &mut log).unwrap();
            fs::remove_file(folder.0.join("full")).unwrap();
            let there: Vec<usize> = came.iter().map(|ran| ran.tests[0].0.parse().unwrap()).collect();
            assert_eq!(there[..3], [1; 3], "alone");
            assert_eq!(there.iter().max(), Some(&at_once));
            if at_once == 1 {
                let log = String::from_utf8(log).unwrap();
                let order: Vec<&str> = log.lines().filter_map(|line| line.strip_prefix("     Running file ")).collect();
                assert_eq!(order, ["4", "9", "3", "8", "7", "6", "11", "5", "10", "0", "1", "2"], "the long ones begin");
            }
        }
    }

    #[test]
    fn who_fails_beside_others_runs_once_more_and_that_counts() {
        let folder = Folder::new("again");
        let fails =
            "echo running 1 test; echo 'test t ... FAILED'; echo 'why it failed'; echo 'test result: FAILED. 0 passed; 1 failed'; exit 101";
        // It counts how often it has run, and fails in some of these runs.
        let moody =
            |name: &str, bad: &str| format!("echo x >> {name}; case $(($(wc -l < {name}))) in {bad}) {fails};; esac; {}", passes("t"));
        let runs = vec![
            folder.run("flaky", &format!("if [ -e there ]; then {}; else touch there; {fails}; fi", passes("t"))),
            folder.run("broken", fails),
            folder.run("dies", "echo running 1 test; kill -9 $$"),
            // Nobody hears of the second test, and all seems to be well.
            folder.run("leaves", "echo running 2 tests; echo 'test t ... ok'"),
            Run { alone: true, ..folder.run("alone", &format!("echo x >> alone; {fails}")) },
            Run { command: Command::new("/nobody/has/this"), ..folder.run("gone", "") },
            Run { alone: true, ..folder.run("disturbed", &moody("disturbed", "1")) },
            Run { alone: true, ..folder.run("unsteady", &moody("unsteady", "[13]")) },
        ];
        let mut log = Vec::new();
        let came = run(runs, 2, &mut log).unwrap();
        let outcomes: Vec<_> =
            came.iter().map(|ran| (ran.name.as_str(), ran.tests.iter().map(|t| t.1).collect(), ran.success, ran.again)).collect();
        let expected: [(&str, Vec<Outcome>, bool, Again); 8] = [
            ("flaky", vec![Outcome::Ok], true, Again::Alone),
            ("broken", vec![Outcome::Failed], false, Again::Alone),
            ("dies", vec![], false, Again::Alone),
            ("leaves", vec![Outcome::Ok], false, Again::Alone),
            ("alone", vec![Outcome::Failed], false, Again::Twice),
            ("gone", vec![], false, Again::Alone),
            ("disturbed", vec![Outcome::Ok], true, Again::Twice),
            ("unsteady", vec![Outcome::Failed], false, Again::Twice),
        ];
        assert_eq!(outcomes, expected);
        // Here stood that what fails alone has no second time. It was right as long as alone meant undisturbed, and a
        // system with work of its own has shown that it does not ([`run`]). What cannot pass fails as before.
        let so_often = |name: &str| fs::read_to_string(folder.0.join(name)).unwrap().lines().count();
        assert_eq!(["alone", "disturbed", "unsteady"].map(so_often), [2, 3, 3]);
        // What it said the first time is there, but whoever adds up the results counts each file once.
        let log = String::from_utf8(log).unwrap();
        let count = |what: &str| log.matches(what).count();
        assert_eq!((count("why it failed"), count("test result: ")), (8, 5), "{log}");
        assert_eq!((count("Running flaky (fails beside others, and runs once more, alone)\n"), count("Running flaky\n")), (1, 1), "{log}");
        let named = |why: &str| count(&format!("Running disturbed ({why})\n"));
        assert_eq!((named("fails though it runs alone, and has to pass twice in a row"), named("passes once")), (1, 1), "{log}");
        assert_eq!((count("dies: signal: 9"), count("gone: cannot be started: "), count("leaves: exit status: 0, ")), (2, 2, 2), "{log}");
    }

    /// The tests of a file run once, whether or not some of them run alone.
    #[test]
    fn what_measures_time_is_taken_out_of_its_file() {
        let file = |crate_root: &str| Binary { crate_root: crate_root.into(), package_dir: "/r".into(), executable: "/r/x".into() };
        let runs = |crate_root: &str| -> Vec<(bool, String)> {
            let text = |run: Run| (run.alone, run.command.get_args().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" "));
            super::runs(&file(crate_root), "").into_iter().map(text).collect()
        };
        let test = "e2e_aurora_takes_no_samples_where_no_oval_is";
        assert_eq!(runs("tests/e2e/tests/aurora.rs"), [(false, format!("--exact --skip {test}")), (true, format!("--exact {test}"))]);
        // (Several of one file.)
        let night = runs("crates/atlas_app/tests/night.rs");
        let [(false, others), (true, these)] = &night[..] else { panic!("{night:?}") };
        let these = these.strip_prefix("--exact ").expect("those that are named");
        assert!(these.contains(' '), "{night:?}");
        assert_eq!(*others, format!("--exact --skip {}", these.replace(' ', " --skip ")));
        assert_eq!(runs("tests/e2e/tests/timing.rs"), [(true, String::new())]);
        assert_eq!(runs("tests/e2e/tests/land.rs"), [(false, String::new())]);
        assert_eq!(runs("timing.rs"), [(false, String::new())], "another file of that name");
    }

    /// So do those of a file of which some take long. These begin, whatever others there are.
    #[test]
    fn what_takes_long_has_a_program_of_its_own_and_begins() {
        let file = |crate_root: &str| Binary { crate_root: crate_root.into(), package_dir: "/r".into(), executable: "/r/x".into() };
        let loops = "let _gpu = gpu_lock();\n".to_string() + &"for a in b {\n".repeat(1000);
        let others = super::runs(&file("tests/e2e/tests/land.rs"), &loops);
        let runs = super::runs(&file("tests/e2e/tests/programs.rs"), "");
        let asked = |run: &Run| run.command.get_args().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" ");
        let long = ["e2e_a_cut_program_draws_what_the_whole_one_draws", "e2e_the_driver_gets_the_parts_that_are_on_and_nothing_else"];
        let [rest, first, second] = &runs[..] else { panic!("{} programs", runs.len()) };
        assert_eq!(asked(rest), format!("--exact --skip {} --skip {}", long[0], long[1]));
        assert_eq!([first, second].map(asked), long.map(|name| format!("--exact {name}")));
        assert!(runs.iter().all(|run| !run.alone));
        assert!([first, second].iter().all(|run| run.long > others[0].long) && rest.long < others[0].long);
    }

    #[test]
    fn whoever_needs_the_developer_tool_is_told_where_it_is() {
        let of = |crate_root: &str| Binary { crate_root: crate_root.into(), package_dir: "/r".into(), executable: "/r/x".into() };
        for run in ["tests/e2e/tests/aurora.rs", "tests/e2e/tests/land.rs"].iter().flat_map(|file| super::runs(&of(file), "")) {
            let told = run.command.get_envs().find(|(name, _)| *name == "ATLAS_XTASK").and_then(|(_, program)| program);
            assert_eq!(told, Some(env::current_exe().unwrap().as_os_str()));
        }
    }

    #[test]
    fn a_file_that_draws_takes_the_longer_the_more_loops_it_has() {
        let draws = "let _gpu = gpu_lock();\n";
        let loops = "for a in b {\nfor c in d {\n";
        assert_eq!([draws.to_string() + loops, draws.into(), loops.into()].map(|source| how_long(&source)), [2, 0, 0]);
    }

    #[test]
    fn more_than_half_of_the_processors_are_busy_unless_somebody_says_how_many() {
        assert_eq!([1, 2, 4, 8, 64].map(|processors| so_many(None, processors).unwrap()), [1, 2, 3, 5, 33]);
        assert_eq!([so_many(Some("1"), 8), so_many(Some("12"), 8)], [Ok(1), Ok(12)]);
        for wrong in ["", "0", "-1", "many"] {
            assert_eq!(so_many(Some(wrong), 8), Err(format!("ATLAS_TESTS_AT_ONCE={wrong} is no number of test files")));
        }
    }

    #[test]
    fn memory_is_that_of_all_that_was_started() {
        // Number, by whom, memory. 9 was started by 21, and that by 20.
        let table = "  PID  PPID   RSS\n    1     0     5\n    9    21    30\n   20     1     7\n   21    20   100\n   22     1  1000\nx\n   23    20\n";
        assert_eq!([20, 21, 9, 77].map(|top| below(top, table)), [130, 30, 0, 0]);
        // A program that keeps 30 MB for a while.
        let keeps = "x=$(head -c 30000000 /dev/zero | tr '\\0' x); sleep 1; echo ${#x}";
        let (out, most) = watched(Duration::from_millis(20), || Command::new("sh").args(["-c", keeps]).output().unwrap());
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "30000000");
        assert!(most > 29_000, "{most} KB");
    }
}
