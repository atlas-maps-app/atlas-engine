//! What only one can have at a time. This test has a program of its own: whoever starts another one, as the tests
//! for files do, shares what is open with it for a moment, and nobody can have it then.
#![forbid(unsafe_code)]

use atlas_sys::{Alone, Path};
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::time::Duration;

/// The name of the test below, which starts itself once more.
const ALONE: &str = "only_one_has_it_and_the_system_takes_it_back";
/// Where the other program finds the file that it locks.
const LOCK: &str = "ATLAS_SYS_TEST_LOCK";

/// Of many threads one gets it, another program does not, and if that one is killed it is free again.
#[test]
fn only_one_has_it_and_the_system_takes_it_back() {
    if let Ok(path) = std::env::var(LOCK) {
        let alone = Alone::at(&Path::from(&path)).expect("a file").expect("nobody else has it");
        println!("locked");
        std::thread::sleep(Duration::from_secs(600));
        drop(alone);
        return;
    }
    let folder = std::env::temp_dir().join(format!("atlas-sys-{}-alone", std::process::id()));
    fs::create_dir_all(&folder).expect("a folder");
    let at = |name: &str| Path::from(folder.join(name).to_str().expect("a path of letters"));
    let (std_path, path) = (folder.join("lock"), at("lock"));
    let free = || Alone::at(&path).expect("a file").is_some();
    // Whoever made the file is told that nobody had it before, and nobody else is.
    let is_first = || Alone::at(&path).expect("a file").expect("nobody else has it").is_first();
    assert!(is_first() && !is_first());
    fs::remove_file(&std_path).expect("remove it");
    assert!(is_first() && !is_first());
    assert!(free() && free(), "it was not given back");
    assert_eq!(fs::metadata(&std_path).expect("a file").permissions().mode() & 0o777, 0o600);
    for _ in 0..200 {
        let start = std::sync::Barrier::new(8);
        // Everybody keeps what they got until all have tried.
        let got = std::thread::scope(|scope| {
            let all: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        Alone::at(&path).expect("a file")
                    })
                })
                .collect();
            all.into_iter().map(|thread| thread.join().expect("a thread")).collect::<Vec<_>>()
        });
        assert_eq!(got.iter().flatten().count(), 1);
    }

    let mut other = Command::new(std::env::current_exe().expect("this program"));
    other.args([ALONE, "--exact", "--nocapture"]).env(LOCK, &std_path).stdout(std::process::Stdio::piped());
    let mut other = other.spawn().expect("start it");
    let mut said = Vec::new();
    while !String::from_utf8_lossy(&said).contains("locked") {
        let mut byte = [0];
        assert_eq!(other.stdout.as_mut().expect("what it says").read(&mut byte).expect("read"), 1, "it ended");
        said.push(byte[0]);
    }
    assert!(!free(), "another program has it, and we too");
    other.kill().expect("stop it");
    other.wait().expect("its end");
    assert!(free(), "nobody has it, and it is not free");
    // Where nothing can be made nobody has it.
    assert!(Alone::at(&at("no folder/lock")).is_err() && Alone::at(&at(".")).is_err());
    fs::remove_dir_all(&folder).expect("remove");
}
