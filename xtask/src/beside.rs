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
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Mutex, mpsc};
use std::time::Duration;
use std::{env, fs, thread};

/// What measures how long something takes, or shows a window, which goes by the clock: a test file, or one test
/// of a file as the ledger names it. Beside others these would say how busy the machine is, and so they run when
/// all others are done, one by one. (`e2e_what_measures_time_runs_alone` in rules.rs finds those that are missing.)
const ALONE: [&str; 15] = [
    "assembler/tests/mosaic.rs::a_coast_that_loses_its_corners_one_by_one_takes_no_longer",
    "assembler/tests/union.rs::detail_in_a_small_place_takes_no_longer",
    "crates/atlas_app/tests/names.rs",
    "crates/atlas_app/tests/night.rs",
    "crates/atlas_app/tests/window.rs",
    "crates/atlas_gate/tests/inflate.rs::e2e_the_shortest_blocks_are_not_the_most_expensive",
    "crates/atlas_gate/tests/world.rs::e2e_much_more_takes_much_longer_but_not_very_much",
    "crates/atlas_store/tests/flights.rs::e2e_a_thread_reads_while_somebody_flies",
    "crates/atlas_sys/tests/falling_asleep.rs",
    "crates/atlas_sys/tests/thread.rs::a_time_limit_is_kept",
    "tests/e2e/tests/aurora.rs::e2e_aurora_takes_no_samples_where_no_oval_is",
    "tests/e2e/tests/budget.rs",
    "tests/e2e/tests/names_life.rs::e2e_the_wait_for_names_to_go_begins_when_they_are_told_to",
    "tests/e2e/tests/stars_life.rs::e2e_the_wait_for_stars_to_go_begins_when_they_are_told_to",
    "tests/e2e/tests/timing.rs",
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
    /// Whether it had failed beside others, and this is what came of it alone.
    pub again: bool,
}

/// The tests of a file: all at once, or without those that run alone, and these.
pub fn runs(file: &Binary, source: &str) -> Vec<Run> {
    let start = |options: &[&str], alone: bool| {
        let mut command = Command::new(&file.executable);
        // As cargo starts them: in the package's directory.
        command.args(options).current_dir(&file.package_dir).env("CARGO_MANIFEST_DIR", &file.package_dir);
        Run { name: file.crate_root.clone(), command, alone, long: how_long(source) }
    };
    let these: Vec<&str> = ALONE.iter().filter_map(|a| a.strip_prefix(&file.crate_root)?.strip_prefix("::")).collect();
    if these.is_empty() {
        return vec![start(&[], ALONE.contains(&&*file.crate_root))];
    }
    let others: Vec<&str> = these.iter().flat_map(|name| ["--skip", name]).collect();
    vec![start(&[&["--exact"], &others[..]].concat(), false), start(&[&["--exact"], &these[..]].concat(), true)]
}

/// A guess at how long a test file takes, compared with others, so that nobody has to keep a list: those that
/// draw take longest, and they draw as often as they have loops (over places, sizes, screens). An order by this
/// was within 3% of the best there is.
fn how_long(source: &str) -> usize {
    if source.contains("gpu_lock(") { source.matches("for ").count() } else { 0 }
}

/// How test files share the machine.
///
/// A driver on the CPU starts a thread for every processor, in every program, and these look out for work for a
/// while before they sleep: with 5 programs on 8 processors there would be 40 of them, in each other's way. So it
/// is told to start fewer in what runs beside others. What runs alone has the driver as everybody has it.
pub struct Share {
    /// How many run at a time.
    pub at_once: usize,
    /// How many threads a driver starts in each. (0: as many as it likes.)
    pub threads: usize,
    /// Where they start: there SwiftShader looks for a file with its settings.
    folder: PathBuf,
}

impl Share {
    /// As many at a time as `ATLAS_TESTS_AT_ONCE` says, or else one more than the machine has pairs of processors.
    /// As many threads as `ATLAS_TESTS_DRIVER_THREADS` says, or else as there are processors for each.
    pub fn of_this_machine(folder: PathBuf) -> Result<Self, String> {
        let processors = thread::available_parallelism().map_or(1, |n| n.get());
        let at_once = so_many(env::var("ATLAS_TESTS_AT_ONCE").ok().as_deref(), processors)?;
        let threads = threads(env::var("ATLAS_TESTS_DRIVER_THREADS").ok().as_deref(), at_once, processors)?;
        Self::new(at_once, threads, folder).map_err(|e| format!("settings for a driver: {e}"))
    }

    pub fn new(at_once: usize, threads: usize, folder: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("SwiftShader.ini"), format!("[Processor]\nThreadCount={threads}\n"))?;
        Ok(Self { at_once, threads, folder })
    }

    /// How a program starts beside others that would start like this alone.
    fn command(&self, alone: &Command) -> Command {
        let mut command = Command::new(alone.get_program());
        command.args(alone.get_args());
        for (name, value) in alone.get_envs() {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        if self.threads > 0 {
            // Mesa's driver goes by the environment.
            command.current_dir(&self.folder).env("LP_NUM_THREADS", self.threads.to_string());
        } else if let Some(folder) = alone.get_current_dir() {
            command.current_dir(folder);
        }
        command
    }
}

fn so_many(asked: Option<&str>, processors: usize) -> Result<usize, String> {
    let Some(asked) = asked else { return Ok(processors / 2 + 1) };
    asked.parse().ok().filter(|n| *n > 0).ok_or_else(|| format!("ATLAS_TESTS_AT_ONCE={asked} is no number of test files"))
}

fn threads(asked: Option<&str>, at_once: usize, processors: usize) -> Result<usize, String> {
    let Some(asked) = asked else { return Ok(if at_once > 1 { processors.div_ceil(at_once) } else { 0 }) };
    asked.parse().map_err(|_| format!("ATLAS_TESTS_DRIVER_THREADS={asked} is no number of threads"))
}

/// Runs all of them and returns what came of each, in the same order. The long ones begin, and when none of
/// those is left that may run beside others, the rest runs one by one.
///
/// What fails beside others runs once more, alone, and that counts: a driver on the CPU gives up on a picture
/// after 30 seconds, and that is no defect. The caller has to say which these were.
pub fn run(runs: Vec<Run>, share: &Share, log: &mut dyn Write) -> io::Result<Vec<Ran>> {
    let mut came: Vec<Option<Ran>> = runs.iter().map(|_| None).collect();
    let (alone, mut beside): (Vec<_>, Vec<_>) = runs.into_iter().enumerate().partition(|(_, run)| run.alone);
    beside.sort_by_key(|(_, run)| Reverse(run.long));
    let (mut again, mut written) = (Vec::new(), Ok(()));
    let work = |(_, run): &mut (usize, Run)| start(&run.name, &mut share.command(&run.command));
    each(beside, share.at_once, work, |(n, run), (printed, ran)| {
        let one = if ran.success {
            came[n] = Some(ran);
            write!(log, "\n     Running {}\n{printed}", run.name)
        } else {
            again.push((n, run));
            // (Without the line that sums it up, for whoever adds these up: this does not count.)
            let printed: String = printed.split_inclusive('\n').filter(|line| !line.starts_with("test result: ")).collect();
            write!(log, "\n     Running {} (fails beside others, and runs once more, alone)\n{printed}", ran.name)
        };
        if written.is_ok() {
            written = one;
        }
    });
    written?;
    let again = again.into_iter().map(|(n, run)| (n, run, true));
    for (n, mut run, again) in again.chain(alone.into_iter().map(|(n, run)| (n, run, false))) {
        let (printed, ran) = start(&run.name, &mut run.command);
        write!(log, "\n     Running {}\n{printed}", run.name)?;
        came[n] = Some(Ran { again, ..ran });
    }
    Ok(came.into_iter().map(|ran| ran.expect("each of them ran")).collect())
}

/// What a program prints, and what came of it. One that cannot be started has failed.
fn start(name: &str, command: &mut Command) -> (String, Ran) {
    let out = command.env_remove("ATLAS_LEDGER_UPDATE").env_remove("RUST_TEST_NOCAPTURE").output();
    let (stdout, stderr, success, how) = match out {
        Ok(out) => (out.stdout, out.stderr, out.status.success(), out.status.to_string()),
        Err(e) => (Vec::new(), Vec::new(), false, format!("cannot be started: {e}")),
    };
    let mut printed = String::from_utf8_lossy(&stdout).into_owned();
    let tests = printed.lines().filter_map(libtest::line).map(|(name, outcome)| (name.to_string(), outcome)).collect();
    let whole = libtest::whole(&printed);
    printed += &String::from_utf8_lossy(&stderr);
    if !success || whole.is_err() {
        printed += &format!("{name}: {how}{}\n", whole.as_ref().err().map_or(String::new(), |why| format!(", {why}")));
    }
    (printed, Ran { name: name.to_string(), tests, success: success && whole.is_ok(), again: false })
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

    /// So many at a time, and nothing else is another one than alone.
    fn share(at_once: usize) -> Share {
        Share { at_once, threads: 0, folder: PathBuf::new() }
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
            let came = run((0..20).map(one).collect(), &share(at_once), &mut log).unwrap();
            let expected = |n| Ran { name: format!("file {n}"), tests: vec![(format!("t{n}"), Outcome::Ok)], success: true, again: false };
            assert_eq!(came, (0..20).map(expected).collect::<Vec<_>>(), "{at_once} at a time");
            assert_eq!(libtest::passed(&String::from_utf8(log).unwrap()), 20);
            for n in 0..20 {
                assert_eq!(fs::read(folder.0.join(n.to_string())).unwrap(), b"x\n", "file {n}, {at_once} at a time");
                fs::remove_file(folder.0.join(n.to_string())).unwrap();
            }
        }
        assert_eq!(run(Vec::new(), &share(3), &mut Vec::new()).unwrap(), []);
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
        let came = run(vec![one("a", "b"), one("b", "a")], &share(2), &mut log).unwrap();
        assert!(came.iter().all(|ran| ran.success && !ran.again), "nobody ran beside them: {came:?}");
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
            let came = run(runs.collect(), &share(at_once), &mut log).unwrap();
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
        let runs = vec![
            folder.run("flaky", &format!("if [ -e there ]; then {}; else touch there; {fails}; fi", passes("t"))),
            folder.run("broken", fails),
            folder.run("dies", "echo running 1 test; kill -9 $$"),
            // Nobody hears of the second test, and all seems to be well.
            folder.run("leaves", "echo running 2 tests; echo 'test t ... ok'"),
            Run { alone: true, ..folder.run("alone", &format!("echo x >> alone; {fails}")) },
            Run { command: Command::new("/nobody/has/this"), ..folder.run("gone", "") },
        ];
        let mut log = Vec::new();
        let came = run(runs, &share(2), &mut log).unwrap();
        let outcomes: Vec<_> =
            came.iter().map(|ran| (ran.name.as_str(), ran.tests.iter().map(|t| t.1).collect(), ran.success, ran.again)).collect();
        let expected: [(&str, Vec<Outcome>, bool, bool); 6] = [
            ("flaky", vec![Outcome::Ok], true, true),
            ("broken", vec![Outcome::Failed], false, true),
            ("dies", vec![], false, true),
            ("leaves", vec![Outcome::Ok], false, true),
            ("alone", vec![Outcome::Failed], false, false),
            ("gone", vec![], false, true),
        ];
        assert_eq!(outcomes, expected);
        assert_eq!(fs::read(folder.0.join("alone")).unwrap(), b"x\n", "alone there is no second time");
        // What it said the first time is there, but whoever adds up the results counts each file once.
        let log = String::from_utf8(log).unwrap();
        let count = |what: &str| log.matches(what).count();
        assert_eq!((count("why it failed"), count("test result: ")), (4, 3), "{log}");
        assert_eq!((count("Running flaky (fails beside others, and runs once more, alone)\n"), count("Running flaky\n")), (1, 1), "{log}");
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
        assert_eq!(runs("tests/e2e/tests/timing.rs"), [(true, String::new())]);
        assert_eq!(runs("tests/e2e/tests/land.rs"), [(false, String::new())]);
        assert_eq!(runs("timing.rs"), [(false, String::new())], "another file of that name");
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

    #[test]
    fn each_has_its_part_of_the_processors_unless_somebody_says_how_many() {
        let by_itself = |at_once, processors| threads(None, at_once, processors).unwrap();
        assert_eq!([by_itself(5, 8), by_itself(3, 4), by_itself(12, 8), by_itself(1, 8)], [2, 2, 1, 0]);
        assert_eq!([threads(Some("0"), 5, 8), threads(Some("3"), 1, 8)], [Ok(0), Ok(3)]);
        for wrong in ["", "-1", "all"] {
            assert_eq!(threads(Some(wrong), 5, 8), Err(format!("ATLAS_TESTS_DRIVER_THREADS={wrong} is no number of threads")));
        }
    }

    /// Each says what a driver in it is told.
    #[test]
    fn who_runs_beside_others_tells_the_driver_to_start_fewer_threads() {
        let folder = Folder::new("share");
        let says = "told=$(tail -n 1 SwiftShader.ini 2> /dev/null),$LP_NUM_THREADS; echo running 1 test; echo \"test $told$MORE ... ok\"; \
                    echo test result: 1";
        let there = folder.0.join("there");
        let again = format!("[ -e '{0}' ] || {{ touch '{0}'; exit 1; }}; {says}", there.display());
        let told = |threads: usize| -> Vec<(String, bool)> {
            let _ = fs::remove_file(&there);
            let runs = [("beside", says, false), ("alone", says, true), ("again", again.as_str(), false)].map(|(name, script, alone)| {
                let mut run = Run { alone, ..folder.run(name, script) };
                run.command.env_remove("LP_NUM_THREADS").env("MORE", "!");
                run
            });
            let share = Share::new(2, threads, folder.0.join("place")).unwrap();
            let came = run(runs.into(), &share, &mut Vec::new()).unwrap();
            came.into_iter().map(|ran| (ran.tests[0].0.clone(), ran.again)).collect()
        };
        let nothing = |again| (",!".to_string(), again);
        assert_eq!(told(3), [("ThreadCount=3,3!".into(), false), nothing(false), nothing(true)]);
        assert_eq!(told(0), [nothing(false), nothing(false), nothing(true)]);
    }
}
