//! The thread: that it brings what is new, and that nobody ever waits for it. What it does when is
//! tested without it (`rounds.rs`).
#![forbid(unsafe_code)]

mod common;

use atlas_gate::ask::Source;
use atlas_live::{Live, Told};
use atlas_measure::{AllocScope, CountingAlloc};
use common::{Folder, Server, answer, gfz};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const KP: Source = Source::Kp;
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

/// Waits until this is so, and says what is known then. Nobody asks for it before there is news. (It does not
/// wait for ever, and measures nothing: on a busy machine it waits longer.)
fn wait_until(live: &Live, what: &str, so: impl Fn(&Told) -> bool) -> Told {
    const STEP: Duration = Duration::from_millis(5);
    let mut seen = 0;
    for _ in 0..LONG.as_millis() / STEP.as_millis() {
        if live.news() != seen {
            seen = live.news();
            let told = live.told();
            if so(&told) {
                return told;
            }
        }
        std::thread::sleep(STEP);
    }
    panic!("{what}: {:?}", live.told());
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
        let told = wait_until(&live, "an answer", |told| told.answered != 0);
        // Once that it asks, and once what came. The second time the answer is the one from the disk.
        let news = live.news();
        assert_eq!(news, 2 - start);
        let scope = AllocScope::begin();
        assert_eq!(live.news(), news);
        assert_eq!(scope.allocs(), 0, "looking whether there is news allocates");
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
/// pictures does not notice, and neither does whoever switches it off. What was known before is there
/// all the time. What comes after that is thrown away.
#[test]
fn e2e_nobody_waits_for_a_server_that_hangs() {
    let folder = Folder::new();
    // There is an answer from five hours ago.
    let (asked, begin) = (now() - 5 * 3600, now().div_euclid(common::DAY) * common::DAY - common::DAY);
    let sent = String::from_utf8(gfz(atlas_gate::ask::Ask::kp(now()).unwrap(), now())).unwrap();
    let (_, before) = sent.split_once("\r\n\r\n").unwrap();
    let there =
        atlas_gate::Kept { asked, again: asked + 900, answered: asked, used: asked, answer: before.as_bytes(), ..Default::default() };
    std::fs::write(folder.file(), there.bytes("kp")).unwrap();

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
    // It was told before the question was sent.
    let told = live.told();
    assert_eq!((live.news(), told.asked, told.answers, told.failed), (1, 1, 0, 0));
    assert_eq!(told.wrong.as_deref(), Some("it has not answered yet"));
    assert!(told.kp(now()).is_some_and(|kp| kp.begins >= begin && kp.thirds == common::thirds(kp.begins)));
    drop(live);
    // All of this was while the server had not answered yet: only now it may.
    answer.send(()).unwrap();
    assert_eq!(was_asked.recv_timeout(LONG), Ok(false));
    ended(&end);
    assert!(std::fs::read(folder.file()).unwrap() == kept, "an answer that nobody wanted was kept");
    let there = atlas_gate::kept(&kept, "kp").unwrap();
    assert_eq!((there.answered, there.failures, there.answer), (told.answered, 1, before.as_bytes()));
}

/// Whoever makes a single picture has nothing else to do, and waits: for the answer, or until it is clear that there is none, or
/// that nobody has to be asked. But not for ever.
#[test]
fn e2e_who_makes_one_picture_waits_for_the_answer() {
    let folder = Folder::new();
    let hangs = Duration::from_millis(300);
    for (start, asked) in [(0, 1), (1, 0)] {
        let server = Server(move |ask, _: &dyn Fn() -> bool| {
            std::thread::sleep(hangs);
            Ok(gfz(ask, now()))
        });
        let live = Live::start(KP, &folder.path(), server).unwrap();
        assert!(live.settle(LONG));
        let told = live.told();
        assert_eq!((told.asked, told.answers, told.is_asking(), told.kp(now()).is_some()), (asked, asked, false, true), "start {start}");
        // It is clear from then on.
        assert!(live.settle(Duration::ZERO));
    }
    let nobody = Folder::new();
    let (answer, answered) = channel::<()>();
    let server = Server(move |_, _: &dyn Fn() -> bool| {
        let _ = answered.recv_timeout(LONG);
        Ok(Vec::new())
    });
    let live = Live::start(KP, &nobody.path(), server).unwrap();
    wait_until(&live, "a question", Told::is_asking);
    assert!(!live.settle(hangs) && live.told().is_asking(), "it hangs, and nobody waits any longer");
    answer.send(()).unwrap();
}

/// A server that refuses is no reason for the thread to end: a later start would not know why nothing is
/// new. It ends when nobody wants to know any more, and what it has found out can be told until then.
#[test]
fn e2e_a_thread_that_has_no_use_ends() {
    let folder = Folder::new();
    for start in 0..2 {
        let (at_the_end, end) = channel();
        let at_the_end = AtTheEnd(at_the_end);
        let live = Live::start(
            KP,
            &folder.path(),
            Server(move |_, _: &dyn Fn() -> bool| {
                let _ = &at_the_end;
                Ok(answer(404, ""))
            }),
        )
        .unwrap();
        if start == 0 {
            let told = wait_until(&live, "an answer", |told| told.refused != 0);
            assert_eq!(
                told.line(KP, now()),
                "asked 1, answered 0, failed 0, refused 1, not sent 0, 151 bytes out, 38 in; kp.gfz.de: the answer is 404"
            );
        }
        // It sleeps for hours now, and the second one does not ask anybody.
        assert_eq!(end.recv_timeout(Duration::from_millis(300)), Err(std::sync::mpsc::RecvTimeoutError::Timeout));
        assert_eq!(live.told().asked, 1 - start);
        drop(live);
        ended(&end);
    }
}
