//! The thread: that it brings what is new, and that nobody ever waits for it. What it does when is
//! tested without it (`rounds.rs`).
#![forbid(unsafe_code)]

mod common;

use atlas_live::Live;
use atlas_measure::{AllocScope, CountingAlloc};
use common::{Folder, Server, gfz};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const KP: atlas_ask::Source = atlas_ask::Source::Kp;
/// A machine that has much to do may take its time. Nothing here is measured by the clock.
const LONG: Duration = Duration::from_secs(100);

/// Says so when it is dropped: the thread has its server, and drops it at its end.
struct AtTheEnd(Sender<()>);

impl Drop for AtTheEnd {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

fn now() -> i64 {
    atlas_sys::unix_time() as i64
}

/// Waits until there is news.
fn wait_for_news(live: &Live) {
    let begin = std::time::Instant::now();
    while live.news() == 0 {
        assert!(begin.elapsed() < LONG, "there is no news");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn ended(end: &Receiver<()>) {
    end.recv_timeout(LONG).expect("the thread goes on");
}

#[test]
fn e2e_what_is_new_is_there_without_waiting() {
    let folder = Folder::new();
    for start in 0..2 {
        let (at_the_end, end) = channel();
        let (at_the_end, mut before) = (AtTheEnd(at_the_end), now());
        let server = Server(move |ask, wanted: &dyn Fn() -> bool| {
            let _ = &at_the_end;
            assert!(wanted());
            Ok(gfz(ask, now()))
        });
        let live = Live::start(KP, &folder.path(), server).unwrap();
        wait_for_news(&live);
        let scope = AllocScope::begin();
        assert_eq!(live.news(), 1);
        assert_eq!(scope.allocs(), 0, "looking whether there is news allocates");
        let told = live.told();
        // The second time the answer is the one from the disk.
        assert_eq!((told.asked, told.answers, &told.wrong), (1 - start, 1 - start, &None));
        if start == 1 {
            before -= LONG.as_secs() as i64;
        }
        assert!((before..=now()).contains(&told.answered));
        assert!(told.kp(now()).is_some());
        // It sleeps now, for minutes, and wakes because nobody wants it any more.
        drop(live);
        ended(&end);
    }
}

/// A server that does not answer, not even when it is told that nobody waits for it: whoever draws
/// pictures does not notice, and neither does whoever switches it off. What comes after that is thrown
/// away.
#[test]
fn e2e_nobody_waits_for_a_server_that_hangs() {
    let folder = Folder::new();
    let ((asked, was_asked), (answer, answered), (at_the_end, end)) = (channel(), channel::<()>(), channel());
    let at_the_end = AtTheEnd(at_the_end);
    let server = Server(move |ask, wanted: &dyn Fn() -> bool| {
        let _ = &at_the_end;
        asked.send(wanted()).unwrap();
        answered.recv_timeout(LONG).unwrap();
        asked.send(wanted()).unwrap();
        Ok(gfz(ask, now()))
    });
    let live = Live::start(KP, &folder.path(), server).unwrap();
    assert_eq!(was_asked.recv_timeout(LONG), Ok(true));
    let kept = std::fs::read(folder.file()).unwrap();
    assert_eq!((live.news(), live.told()), (0, atlas_live::Told::default()));
    drop(live);
    // All of this was while the server had not answered yet: only now it may.
    answer.send(()).unwrap();
    assert_eq!(was_asked.recv_timeout(LONG), Ok(false));
    ended(&end);
    assert!(std::fs::read(folder.file()).unwrap() == kept, "an answer that nobody wanted was kept");
    let there = atlas_gate::kept(&kept, "kp").unwrap();
    assert_eq!((there.answered, there.failures, there.today), (0, 1, 1));
}

/// A thread that has no use any more ends, and what it has found out can still be told.
#[test]
fn e2e_a_thread_that_has_no_use_ends() {
    // It has asked once before, seven hours ago, and could not read the answer. (This is the second time.)
    let folder = Folder::new();
    let (at_the_end, end) = channel();
    let at_the_end = AtTheEnd(at_the_end);
    let mut rounds = atlas_live::Rounds::new(
        KP,
        &folder.path(),
        Server(move |_, _: &dyn Fn() -> bool| {
            let _ = &at_the_end;
            Ok(common::answer(404, ""))
        }),
    );
    assert!(rounds.round(now() - 7 * 3600, 0, &|| true).is_some());
    assert_eq!(rounds.round(now(), 0, &|| true), None);
    assert_eq!(
        rounds.told().line(KP, now()),
        "asked 2, answered 0, failed 0, refused 2, 358 bytes out, 76 in; kp.gfz.de: the answer is 404"
    );
    drop(rounds);
    ended(&end);
}
