//! Files: what is read and written is what is there, whatever the system does in pieces, and what is wrong
//! is said in the system's own words, as std says it.

use atlas_sys::{Error, File, Growing, Path, make_folder, read_file, remove_file, rename_file, replace_file, write_file, write_to};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// A folder of a test's own, which goes with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("atlas-sys-{}-{name}", std::process::id()));
        fs::create_dir_all(&folder).expect("a folder");
        Self(folder)
    }
    /// For std and for `atlas_sys`.
    fn at(&self, name: &str) -> (PathBuf, Path) {
        let path = self.0.join(name);
        (path.clone(), Path::from(path.to_str().expect("a path of letters")))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Bytes that are nowhere like elsewhere.
fn bytes(count: usize) -> Vec<u8> {
    (0..count as u32).flat_map(|n| n.wrapping_mul(0x9e37_79b9).to_le_bytes()).take(count).collect()
}

#[test]
fn what_is_in_a_file_is_read_from_any_place() {
    let folder = Folder::new("read");
    let (std_path, path) = folder.at("some bytes");
    let there = bytes(100_000);
    fs::write(&std_path, &there).expect("write");
    assert_eq!(read_file(&path, 100_000), Ok(there.clone()));
    assert_eq!(read_file(&path, 99_999), Err(Error::TooLarge));

    let file = File::open(&path).expect("a file");
    assert_eq!(file.size(), Ok(100_000));
    for (place, room, count) in
        [(0, 10, 10), (99_990, 10, 10), (99_991, 10, 9), (99_999, 1, 1), (100_000, 5, 0), (1 << 40, 5, 0), (7, 0, 0)]
    {
        let mut into = vec![0xee; room];
        assert_eq!(file.read_at(place, &mut into), Ok(count), "{room} at {place}");
        let from = (place as usize).min(there.len());
        assert!(into[..count] == there[from..from + count] && into[count..].iter().all(|b| *b == 0xee), "{room} at {place}");
    }
    // The system has no number for such a place, and neither has what is a little behind it.
    for place in [1 << 63, u64::MAX - 3, u64::MAX] {
        let refused = file.read_at(place, &mut [0; 8]).map_err(|e| e.to_string());
        assert_eq!(refused, Err("Invalid argument (os error 22)".to_string()), "{place}");
    }
    // It grows and shrinks while it is open.
    fs::write(&std_path, bytes(120_000)).expect("write");
    assert_eq!((file.size(), file.read_at(119_999, &mut [0; 4])), (Ok(120_000), Ok(1)));
    fs::write(&std_path, []).expect("write");
    assert_eq!((file.size(), file.read_at(0, &mut [0; 4]), read_file(&path, 5)), (Ok(0), Ok(0), Ok(vec![])));
    // It is gone, but who has it open keeps it.
    fs::write(&std_path, b"still here").expect("write");
    fs::remove_file(&std_path).expect("remove");
    let mut into = [0; 10];
    assert_eq!((file.read_at(0, &mut into), &into), (Ok(10), b"still here"));
    assert!(!path.is_file());
}

/// Places beyond what 32 bits can say. (The file has holes, so it takes no room.)
#[test]
fn a_file_may_have_more_than_four_gigabytes() {
    let folder = Folder::new("large");
    let (std_path, path) = folder.at("large");
    let end = (5u64 << 30) + 3;
    let mut made = fs::File::create(&std_path).expect("a file");
    made.seek(SeekFrom::Start(end - 3)).and_then(|_| made.write_all(b"end")).expect("write");
    let file = File::open(&path).expect("a file");
    let mut into = [1; 8];
    assert_eq!((file.size(), file.read_at(end - 5, &mut into)), (Ok(end), Ok(5)));
    assert_eq!(&into, b"\0\0end\x01\x01\x01");
    assert_eq!(read_file(&path, 1 << 20), Err(Error::TooLarge));
}

/// Several threads read from one file at once: nobody moves a place that others share.
#[test]
fn threads_share_a_file() {
    let folder = Folder::new("shared");
    let (std_path, path) = folder.at("shared");
    let there = bytes(1 << 20);
    fs::write(&std_path, &there).expect("write");
    let file = File::open(&path).expect("a file");
    std::thread::scope(|scope| {
        for thread in 0..8usize {
            let (file, there) = (&file, &there);
            scope.spawn(move || {
                let mut into = [0; 1000];
                for n in 0..2000 {
                    let place = (n * 7919 + thread * 104_729) % (there.len() - into.len());
                    assert_eq!(file.read_at(place as u64, &mut into), Ok(into.len()));
                    assert!(into[..] == there[place..][..into.len()], "thread {thread} at {place}");
                }
            });
        }
    });
}

#[test]
fn a_file_is_made_and_replaced_whole() {
    let folder = Folder::new("write");
    let (std_path, path) = folder.at("written");
    for there in [bytes(300_000), vec![], bytes(10)] {
        assert_eq!(write_file(&path, &there), Ok(()));
        assert!(fs::read(&std_path).expect("read") == there, "{} bytes", there.len());
    }
    // Who may read it is as with std.
    let (by_std, _) = folder.at("by std");
    fs::write(&by_std, []).expect("write");
    let mode = |path: &PathBuf| fs::metadata(path).expect("a file").permissions().mode();
    assert_eq!(mode(&std_path), mode(&by_std));
}

#[test]
fn what_is_wrong_is_said_as_std_says_it() {
    let folder = Folder::new("wrong");
    let (secret, _) = folder.at("secret");
    fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o000).open(&secret).expect("a file");
    fs::write(folder.at("file").0, b"x").expect("write");
    let long = "n".repeat(2000);
    let names = ["none", "no folder/none", "file/none", "secret", long.as_str(), ""];
    for name in names {
        let (std_path, path) = if name.is_empty() { (PathBuf::new(), Path::from("")) } else { folder.at(name) };
        let text = |e: Error| e.to_string();
        assert_eq!(read_file(&path, 100).map_err(text), fs::read(&std_path).map_err(|e| e.to_string()), "to read {name:.20}");
        if name != "none" {
            assert_eq!(write_file(&path, b"x").map_err(text), fs::write(&std_path, b"x").map_err(|e| e.to_string()), "to write {name:.20}");
        }
    }
    // A folder cannot be written, and is no file. A 0 would be the end of the name.
    let (std_path, path) = folder.at(".");
    assert_eq!(write_file(&path, b"x").map_err(|e| e.to_string()), fs::write(std_path, b"x").map_err(|e| e.to_string()));
    let (_, file) = folder.at("file");
    assert!(file.is_file() && !path.is_file() && !folder.at("none").1.is_file());
    let cut = Path::from([file.as_bytes(), b"\0 and more"].concat().as_slice());
    assert!(!cut.is_file() && read_file(&cut, 100).is_err() && write_file(&cut, b"y").is_err());
    assert_eq!(read_file(&file, 100), Ok(b"x".to_vec()));
}

/// What is there is the old one or the new one, and nobody but its user may read it.
#[test]
fn a_file_is_replaced_whole_or_not_at_all() {
    let folder = Folder::new("replace");
    let (std_path, path) = folder.at("kept");
    let (beside, _) = folder.at("kept.new");
    let others = |path: &PathBuf| fs::metadata(path).expect("a file").permissions().mode() & 0o777;
    // One that all may read is there before, or none, and once something is left from the last time.
    fs::write(&std_path, b"from before").expect("write");
    for there in [bytes(300_000), vec![], bytes(10)] {
        fs::write(&beside, b"half of something").expect("write");
        assert_eq!(replace_file(&path, &there), Ok(()));
        assert!(fs::read(&std_path).expect("read") == there, "{} bytes", there.len());
        assert_eq!((others(&std_path), beside.exists()), (0o600, false));
    }
    // Whoever has the old one open goes on with it: the bytes in it are not touched.
    let old = File::open(&path).expect("a file");
    assert_eq!(replace_file(&path, b"new"), Ok(()));
    let mut into = [0; 10];
    assert_eq!((old.read_at(0, &mut into), into.to_vec(), read_file(&path, 9)), (Ok(10), bytes(10), Ok(b"new".to_vec())));

    // If it cannot be done, everything is as it was. (Something that is no file is in the way, once of each name.)
    fs::create_dir(&beside).expect("a folder");
    assert!(replace_file(&path, b"other").is_err() && beside.is_dir());
    fs::remove_dir(&beside).expect("remove");
    let (std_taken, taken) = folder.at("taken");
    fs::create_dir(&std_taken).expect("a folder");
    assert!(replace_file(&taken, b"other").is_err() && std_taken.is_dir() && !folder.at("taken.new").0.exists());
    assert_eq!(read_file(&path, 9), Ok(b"new".to_vec()));
    let nowhere = folder.at("no folder/none").1;
    assert_eq!(replace_file(&nowhere, b"x").map_err(|e| e.to_string()), Err("No such file or directory (os error 2)".to_string()));
}

/// What is added comes behind all that is there by then, and whoever looks finds it. What has the name already is not opened.
#[test]
fn a_file_grows() {
    let folder = Folder::new("grow");
    let (std_path, path) = folder.at("growing");
    let there = || fs::read(&std_path).expect("read");
    let file = Growing::new(&path).expect("a file");
    let mut other = fs::OpenOptions::new().append(true).open(&std_path).expect("a file");
    assert_eq!((there(), fs::metadata(&std_path).expect("a file").permissions().mode() & 0o777), (vec![], 0o600));
    assert_eq!((file.add(b"one, "), file.add(b""), file.add(b"two, ")), (Ok(()), Ok(()), Ok(())));
    assert_eq!(there(), b"one, two, ");
    other.write_all(b"somebody else's, ").expect("write");
    assert_eq!((file.add(b"three"), there()), (Ok(()), b"one, two, somebody else's, three".to_vec()));
    other.set_len(3).expect("shorter");
    let large = bytes(300_000);
    assert_eq!(file.add(&large), Ok(()));
    assert!(there() == [b"one", &large[..]].concat());

    let (link, to_a_link) = folder.at("a link");
    std::os::unix::fs::symlink(folder.at("elsewhere").0, &link).expect("a link");
    let refused = "File exists (os error 17)";
    assert_eq!(
        [&path, &to_a_link].map(|path| Growing::new(path).map_err(|e| e.to_string()).err()),
        [Some(refused.into()), Some(refused.into())]
    );
    assert!(there().len() == 300_003 && !folder.at("elsewhere").0.exists());
    let nowhere = Growing::new(&folder.at("no folder/none").1).map_err(|e| e.to_string());
    assert_eq!(nowhere.err(), Some("No such file or directory (os error 2)".to_string()));
}

/// What is written to the number of a file goes where whoever has opened it is, and it stays theirs.
#[test]
fn a_file_that_somebody_else_has_opened_is_written_to() {
    let folder = Folder::new("number");
    let (path, _) = folder.at("theirs");
    let mut theirs = fs::File::create(&path).expect("a file");
    theirs.write_all(b"before, ").expect("write");
    let large = bytes(300_000);
    for part in [&b"now, "[..], b"", &large] {
        // SAFETY: it is open until the test is over.
        assert_eq!(unsafe { write_to(theirs.as_raw_fd(), part) }, Ok(()));
    }
    theirs.write_all(b", after").expect("it is still open");
    assert!(fs::read(&path).expect("read") == [b"before, now, ", &large[..], b", after"].concat());
    let to_read = fs::File::open(&path).expect("a file");
    // SAFETY: as above.
    let refused = unsafe { write_to(to_read.as_raw_fd(), b"no") }.map_err(|why| why.to_string());
    assert_eq!(refused, Err("Bad file descriptor (os error 9)".to_string()));
}

/// Several threads add lines of their own, and each is there, whole.
#[test]
fn threads_add_to_a_file() {
    let folder = Folder::new("add");
    let (_, path) = folder.at("growing");
    let file = Growing::new(&path).expect("a file");
    std::thread::scope(|scope| {
        for thread in 0..4 {
            let file = &file;
            scope
                .spawn(move || (0..500).for_each(|n| assert_eq!(file.add(format!("{thread} {n} {}\n", "a".repeat(n)).as_bytes()), Ok(()))));
        }
    });
    let text = String::from_utf8(read_file(&path, 1 << 20).expect("read")).expect("text");
    let mut next = [0; 4];
    for line in text.lines() {
        let words: Vec<&str> = line.split(' ').collect();
        let thread: usize = words[0].parse().expect("a thread");
        assert_eq!(words[1..], [next[thread].to_string(), "a".repeat(next[thread])]);
        next[thread] += 1;
    }
    assert_eq!(next, [500; 4]);
}

#[test]
fn files_get_other_names_and_go() {
    let folder = Folder::new("names");
    let ((std_old, old), (std_new, new)) = (folder.at("old"), folder.at("new"));
    let text = |e: Error| e.to_string();
    for there in [false, true] {
        fs::write(&std_old, b"this one").expect("write");
        if there {
            fs::write(&std_new, b"in the way").expect("write");
        }
        assert_eq!((rename_file(&old, &new), std_old.exists(), read_file(&new, 9)), (Ok(()), false, Ok(b"this one".to_vec())));
    }
    let by_std = fs::rename(&std_old, &std_new).map_err(|e| e.to_string());
    assert_eq!(rename_file(&old, &new).map_err(text), by_std);
    assert_eq!((remove_file(&new), std_new.exists(), remove_file(&new)), (Ok(()), false, Ok(())));
    // A folder is no file, and a 0 would be the end of the name.
    fs::create_dir(&std_old).expect("a folder");
    assert_eq!(remove_file(&old).map_err(text), fs::remove_file(&std_old).map_err(|e| e.to_string()));
    assert!(remove_file(&old).is_err() && std_old.is_dir());
    fs::write(&std_new, b"x").expect("write");
    let cut = Path::from([new.as_bytes(), b"\0 and more"].concat().as_slice());
    assert!(remove_file(&cut).is_err() && rename_file(&cut, &old).is_err() && rename_file(&new, &cut).is_err() && std_new.is_file());
}

/// Linux makes some files up while one reads them: it does not say where they end, but whoever asks for what is at a place gets
/// it. (A Mac has none of these.)
#[test]
fn what_the_system_makes_up_is_read_piece_by_piece() {
    let path = "/proc/self/maps";
    if !fs::exists(path).expect("an answer") {
        return;
    }
    let file = File::open(&path.into()).expect("a file");
    // (EINVAL. So nobody takes such a file for an empty one.)
    assert_eq!((file.size(), read_file(&path.into(), 1 << 20)), (Err(Error::System(22)), Err(Error::System(22))));
    // The memory of this program changes while it is read. So this looks for what stays: where this function is.
    let here = what_the_system_makes_up_is_read_piece_by_piece as fn() as usize;
    for piece in [100, 4096, 70_000] {
        let (mut all, mut room) = (Vec::new(), vec![0; piece]);
        while let Ok(count @ 1..) = file.read_at(all.len() as u64, &mut room) {
            all.extend_from_slice(&room[..count]);
        }
        let all = String::from_utf8(all).expect("text");
        let place = |line: &&str| {
            let (from, to) = line.split_once(' ').and_then(|(place, _)| place.split_once('-')).expect("a place");
            let [from, to] = [from, to].map(|n| usize::from_str_radix(n, 16).expect("a number"));
            (from..to).contains(&here)
        };
        let lines: Vec<&str> = all.lines().filter(place).collect();
        assert!(lines.len() == 1 && lines[0].contains(" r-xp "), "{piece} at a time: {lines:?}");
    }
}

/// Nobody but its user may look into a folder that is made here. One that is there stays as it is.
#[test]
fn a_folder_is_made_where_there_is_none() {
    let folder = Folder::new("folders");
    let (std_path, path) = folder.at("ours");
    let mode = |path: &PathBuf| fs::metadata(path).expect("a folder").permissions().mode() & 0o7777;
    assert_eq!(make_folder(&path), Ok(()));
    assert_eq!((std_path.is_dir(), mode(&std_path)), (true, 0o700));
    fs::write(std_path.join("something"), b"in it").expect("write");
    fs::set_permissions(&std_path, fs::Permissions::from_mode(0o755)).expect("another mode");
    assert_eq!(make_folder(&path), Ok(()));
    assert_eq!((fs::read(std_path.join("something")).expect("read"), mode(&std_path)), (b"in it".to_vec(), 0o755));
    // Not the ones that it would have to be in.
    let nowhere = folder.at("none/ours").1;
    assert_eq!(make_folder(&nowhere).map_err(|e| e.to_string()), Err("No such file or directory (os error 2)".to_string()));
    assert_eq!(make_folder(&Path::from("a\0b")).map_err(|e| e.to_string()), Err("Invalid argument (os error 22)".to_string()));
}

/// Somebody may have put something there that waits for a reader, or that leads elsewhere.
#[test]
fn what_is_in_the_place_of_a_file_is_replaced_and_not_opened() {
    let folder = Folder::new("in the way");
    let (std_other, other) = folder.at("of somebody else");
    fs::write(&std_other, b"theirs").expect("write");
    for name in ["kept", "kept.new"] {
        for link in [false, true] {
            let (in_the_way, _) = folder.at(name);
            // Both ends of the pipe are open here. So if it were opened after all, nobody would wait for the other
            // end: the test would fail, and not stand still.
            let _both_ends = if link {
                std::os::unix::fs::symlink(&std_other, &in_the_way).expect("a link");
                None
            } else {
                assert!(Command::new("mkfifo").arg(&in_the_way).status().expect("mkfifo").success());
                Some(fs::OpenOptions::new().read(true).write(true).open(&in_the_way).expect("both ends"))
            };
            let (std_path, path) = folder.at("kept");
            assert_eq!(replace_file(&path, b"ours"), Ok(()), "{name}, {link}");
            assert!(fs::symlink_metadata(&std_path).expect("a file").is_file(), "{name}, {link}");
            assert_eq!((read_file(&path, 9), read_file(&other, 9)), (Ok(b"ours".to_vec()), Ok(b"theirs".to_vec())), "{name}, {link}");
            fs::remove_file(&std_path).expect("remove");
        }
    }
}

/// To open a pipe that nobody writes to would take for ever, and some devices do something then.
#[test]
fn what_is_no_file_is_not_opened() {
    let folder = Folder::new("others");
    let (std_pipe, pipe) = folder.at("pipe");
    assert!(Command::new("mkfifo").arg(&std_pipe).status().expect("mkfifo").success());
    let (_, own_folder) = folder.at(".");
    for path in [Path::from("/dev/null"), Path::from("/dev/zero"), Path::from("/"), own_folder, pipe] {
        assert_eq!(read_file(&path, 100), Err(Error::NotAFile), "{path}");
        assert_eq!(File::open(&path).map(|_| ()), Err(Error::NotAFile), "{path}");
        assert!(!path.is_file(), "{path}");
    }
    // A link to a file is one.
    let (std_file, _) = folder.at("file");
    fs::write(&std_file, b"linked").expect("write");
    let (std_link, link) = folder.at("link");
    std::os::unix::fs::symlink(&std_file, &std_link).expect("a link");
    assert_eq!(read_file(&link, 100), Ok(b"linked".to_vec()));
}

unsafe extern "C" {
    fn signal(number: i32, handler: usize) -> usize;
    fn siginterrupt(number: i32, interrupts: i32) -> i32;
    fn pthread_self() -> usize;
    fn pthread_kill(thread: usize, number: i32) -> i32;
    fn fcntl(file: i32, what: i32, ...) -> i32;
}
const SIGUSR1: i32 = if cfg!(target_vendor = "apple") { 30 } else { 10 };
extern "C" fn nothing(_: i32) {}

/// A pipe takes a file in pieces, and signals come in between: they interrupt it before it has
/// written anything, and after a part.
#[test]
fn all_of_it_arrives_whatever_comes_in_between() {
    let folder = Folder::new("pipe");
    let (std_pipe, pipe) = folder.at("pipe");
    assert!(Command::new("mkfifo").arg(&std_pipe).status().expect("mkfifo").success());
    // SAFETY: a function that does nothing may be called at any time.
    unsafe {
        signal(SIGUSR1, nothing as extern "C" fn(i32) as usize);
        siginterrupt(SIGUSR1, 1);
    }
    let there = bytes(3_000_000);
    let (tell, told) = std::sync::mpsc::channel();
    let over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let writes = scope.spawn(|| {
            // SAFETY: always works.
            tell.send(unsafe { pthread_self() }).expect("somebody listens");
            assert_eq!(write_file(&pipe, &there), Ok(()));
        });
        let writer = told.recv().expect("a thread");
        let reads = scope.spawn(|| {
            // The first of them come while it waits for somebody who reads.
            std::thread::sleep(Duration::from_millis(30));
            let mut reader = fs::File::open(&std_pipe).expect("the pipe");
            let mut arrived = Vec::new();
            let mut piece = [0; 10_007];
            loop {
                match reader.read(&mut piece).expect("read") {
                    // A signal may come while both open the pipe. Then the writer has to open it once more, and for that
                    // moment nobody writes, which looks like the end. Taking it for the end was a mistake of this test:
                    // it failed when the machine was busy. It asks for no less than before: all bytes have to arrive, and
                    // `write_file` has to say Ok.
                    0 if arrived.is_empty() && !over.load(Ordering::Acquire) => {}
                    0 => break,
                    count => arrived.extend_from_slice(&piece[..count]),
                }
                std::thread::sleep(Duration::from_micros(200));
            }
            assert!(arrived == there, "{} bytes of {} arrived, or others", arrived.len(), there.len());
        });
        while !writes.is_finished() {
            // SAFETY: the system knows the thread, also after its end, until somebody has waited for it, or has
            // let it go. Both can only happen after this loop, for `writes` is still there.
            unsafe { pthread_kill(writer, SIGUSR1) };
            std::thread::sleep(Duration::from_micros(300));
        }
        let written = writes.join();
        over.store(true, Ordering::Release);
        // If it gave up before somebody read, that one waits for a writer, and would for ever: one who opens the pipe
        // and closes it again lets it go on.
        while !reads.is_finished() {
            drop(fs::File::options().read(true).write(true).open(&std_pipe).expect("the pipe"));
            std::thread::sleep(Duration::from_millis(1));
        }
        written.expect("all of it is written");
    });
    // Somebody who reads goes away: that is said.
    std::thread::scope(|scope| {
        scope.spawn(|| drop(fs::File::open(&std_pipe).expect("the pipe")));
        assert_eq!(write_file(&pipe, &there).map_err(|e| e.to_string()), Err("Broken pipe (os error 32)".to_string()));
    });
}

/// Whoever starts another program while a file is open does not hand it over.
#[test]
fn an_open_file_stays_in_this_program() {
    const F_GETFD: i32 = 1;
    const FD_CLOEXEC: i32 = 1;
    let folder = Folder::new("own");
    let (std_path, path) = folder.at("file");
    fs::write(&std_path, b"x").expect("write");
    let file = File::open(&path).expect("a file");
    let number = format!("{file:?}").trim_matches(|c: char| !c.is_ascii_digit()).parse().expect("its number");
    // SAFETY: only asks for what is said of an open file.
    assert_eq!(unsafe { fcntl(number, F_GETFD) }, FD_CLOEXEC);
}

#[test]
fn paths_have_folders_and_names() {
    for (path, folder) in [("/a/b", "/a"), ("a/b", "a"), ("/a", "/"), ("a", "."), ("a/b/c.d", "a/b")] {
        assert_eq!(Path::from(path).parent(), Path::from(folder), "{path}");
    }
    assert_eq!(Path::from("/a").join("b").join("../c").as_bytes(), b"/a/b/../c");
    assert_eq!(Path::from("").join("b").as_bytes(), b"b", "it is where the program was started, not in `/`");
    // What is no text is shown as std shows it.
    let odd = [b'/', 0xff, b'a', 0xe2, 0x82, b'/', 0xc3, 0xa4];
    let std_path: &std::ffi::OsStr = std::os::unix::ffi::OsStrExt::from_bytes(&odd);
    assert_eq!(Path::from(&odd).to_string(), std::path::Path::new(std_path).display().to_string());
}
