//! The connection that Java makes for a question on a phone (docs/parts/ask.md), step by step: on the phone that is played, with
//! a server that each test describes. (A real Java that talks to a real server on this machine is in
//! `tests/e2e/tests/internet_wire.rs`.)
#![forbid(unsafe_code)]

use atlas_sys::NoAnswer::{self, Unanswered, Unsent};
use atlas_sys::java::https;
use atlas_window::android::stand_in::{Model, Phone, Place, Refusal, Server, Shows, Talk, Then};
use std::ffi::CString;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::Duration;

const HOST: &str = "server.test";
const QUESTION: &[u8] = b"What is it like up there?";
const ANSWER: &[u8] = b"It is quiet, and there is some green light in the north. That is all for now.";
const ROOM: usize = 200;
/// What the thread of a program is called, which is the one that asks here.
const ASKS: &str = "atlas";
const LONG: Duration = Duration::from_secs(60);

const NOT_WANTED: &str = "nobody wants to know any more";
const TOO_LATE: &str = "there was no whole answer in time";
const CERTIFICATE: &str = "the server does not show a good certificate for its name";
const NOT_SECRET: &str = "there is no way to talk to the server in secret";
const NOBODY: &str = "nobody answers, or the connection was cut";

fn server() -> Server {
    Server {
        places: vec![Place::Answers],
        search: Arc::default(),
        shows: Shows::Right,
        holds: Arc::default(),
        says: Arc::new(|_| (ANSWER.to_vec(), Then::Ends)),
        piece: 1000,
    }
}

/// Something that is so until somebody says that it is not.
fn holds() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(true))
}

fn phone(server: Server) -> Phone {
    Phone::new(&Model { server: Some(server), ..Model::default() })
}

type Came = Result<Vec<u8>, NoAnswer>;

/// Asks on this phone, by a thread that is there for that, as the program does. Says what came of it.
fn ask(phone: &Phone, room: usize, limit: Duration, wanted: impl Fn() -> bool + Send + 'static) -> Came {
    let (tell, told) = channel();
    phone.run(move |_| {
        let (java, name) = (atlas_window::java().expect("the Java of the phone"), CString::new(ASKS).expect("a name"));
        let mut there = vec![0xaa; room];
        let came = https(java, &name, HOST, QUESTION, &mut there, limit, &wanted);
        let came = came.map(|length| {
            assert!(there[length..].iter().all(|byte| *byte == 0xaa), "it wrote behind the end of what came");
            there[..length].to_vec()
        });
        tell.send(came).expect("somebody wants to know");
    });
    told.recv().unwrap_or_else(|_| panic!("it has failed: {:#?}", phone.errors()))
}

/// The same, for whoever has time.
fn ask_in_peace(phone: &Phone) -> Came {
    ask(phone, ROOM, LONG, || true)
}

/// The same, but once Java waits for something `then` is done, and what `wanted` has is over: that somebody wants to know.
fn ask_until_it_waits(phone: &Phone, limit: Duration, wanted: &Arc<AtomicBool>, then: impl FnOnce()) -> Came {
    std::thread::scope(|all| {
        let theirs = wanted.clone();
        let asks = all.spawn(move || ask(phone, ROOM, limit, move || theirs.load(Ordering::SeqCst)));
        while phone.waits() == 0 && !asks.is_finished() {
            std::thread::sleep(Duration::from_millis(1));
        }
        then();
        wanted.store(false, Ordering::SeqCst);
        asks.join().expect("an end")
    })
}

/// What the server knows of it once no thread of the program asks Java for anything any more. It does not take long until then.
fn talks(phone: &Phone) -> Vec<Talk> {
    for _ in 0..20_000 {
        if !phone.asks_java() {
            return phone.talks();
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("a thread is left that asks Java for something: {:#?}", phone.talks());
}

/// One connection, to the port for HTTPS, without a proxy, in one of the two versions that are secret enough. The server hears the
/// question and nothing else, and then the connection is closed. (That everything of Java's is given back is looked at by the phone
/// when it goes, here and in all other tests.)
#[test]
fn e2e_internet_a_question_goes_out_and_nothing_else() {
    let phone = phone(server());
    assert_eq!(ask_in_peace(&phone), Ok(ANSWER.to_vec()));
    let expected = Talk {
        place: Some(0),
        port: 443,
        host: Some(HOST.into()),
        versions: vec!["TLSv1.3".into(), "TLSv1.2".into()],
        is_secret: true,
        heard: QUESTION.to_vec(),
        is_closed: true,
    };
    assert_eq!(talks(&phone), [expected]);
}

/// An answer is told as soon as all of it is there. How long it takes to close the connection after that is up to whoever has made it, and
/// nobody has to wait for it: then the time might be over, and the answer would be lost.
#[test]
fn e2e_internet_nobody_waits_for_a_goodbye() {
    let holds = Arc::new(AtomicBool::new(false));
    let theirs = holds.clone();
    let says = move |_: &[u8]| {
        theirs.store(true, Ordering::SeqCst);
        (ANSWER.to_vec(), Then::Ends)
    };
    let phone = phone(Server { holds: holds.clone(), says: Arc::new(says), ..server() });
    assert_eq!(ask(&phone, ROOM, Duration::from_secs(10), || true), Ok(ANSWER.to_vec()));
    assert!(matches!(&phone.talks()[..], [Talk { is_closed: false, .. }]), "{:?}", phone.talks());
    holds.store(false, Ordering::SeqCst);
    assert!(matches!(&talks(&phone)[..], [Talk { is_closed: true, .. }]), "{:?}", phone.talks());
}

/// Whatever Java refuses, by throwing something or by giving nothing, and whether or not it can be asked what that was: there is a
/// reason and no answer, everything is closed and given back, and "nothing was sent" is said only if that is so. And it is said at once:
/// nobody here waits for anybody, so nobody may say that the time was over.
#[test]
fn e2e_internet_java_may_refuse_every_step() {
    let hows = [Refusal::GivesNothing, Refusal::Throws].into_iter().chain((0..5).map(Refusal::ThrowsTwice));
    for how in hows {
        let (mut step, mut whole, mut unsent) = (0, 0, 0);
        loop {
            step += 1;
            // (In three pieces, so that one can be missing.)
            let phone = phone(Server { piece: 30, ..server() });
            phone.refuse(step, how);
            let came = ask(&phone, ROOM, Duration::from_secs(20), || true);
            let talks = talks(&phone);
            if phone.asked() < step {
                assert_eq!(came, Ok(ANSWER.to_vec()), "{how:?}: nothing was refused");
                break;
            }
            let heard = talks.iter().any(|talk| !talk.heard.is_empty());
            match came {
                Ok(some) => {
                    assert!(heard && ANSWER.starts_with(&some), "{how:?} {step}: {some:?}");
                    whole += usize::from(some == ANSWER);
                }
                Err(Unsent(why)) => {
                    assert!(!heard && !["", TOO_LATE].contains(&why), "{how:?} {step}: {why}, and the server has heard {talks:?}");
                    unsent += 1;
                }
                Err(Unanswered(why)) => assert!(!["", TOO_LATE].contains(&why), "{how:?} {step}: {why}"),
            }
            // (Whoever is refused twice may not even get to close it. Then Java does.)
            if let Refusal::ThrowsTwice(_) = how {
                phone.tidies_up();
            }
            assert!(phone.talks().iter().all(|talk| talk.is_closed), "{how:?} {step}: {talks:?}");
        }
        // After the last byte there is the end to be heard of, in 4 steps, and the connection to be closed, in 3. Nothing else can go wrong
        // and leave the answer whole: whatever is refused is noticed.
        assert_eq!(whole, 4 + 3, "{how:?}: of {step} steps");
        assert!(unsent > 60, "{how:?}: {unsent} of {step} steps are before the question");
        // (docs/parts/ask.md has this number.)
        println!("{how:?}: {} steps", step - 1);
    }
}

/// Android takes a good certificate for any name, unless it is asked to look at that as well. A server that shows none that is good
/// for its name hears nothing, nor does one that speaks nothing which is secret enough.
#[test]
fn e2e_internet_a_server_that_is_not_who_it_should_be_hears_nothing() {
    for (shows, why) in [(Shows::OtherName, CERTIFICATE), (Shows::Bad, CERTIFICATE), (Shows::TooOld, NOT_SECRET)] {
        let phone = phone(Server { shows, ..server() });
        assert_eq!(ask_in_peace(&phone), Err(Unsent(why)), "{shows:?}");
        let talks = talks(&phone);
        assert!(matches!(&talks[..], [Talk { is_secret: false, is_closed: true, heard, .. }] if heard.is_empty()), "{shows:?}: {talks:?}");
    }
}

/// Where Java waits, and there is no end to that: whoever does not want to know any more, or has no more time, is told so while it still
/// waits. The other thread is told that nothing more comes, closes the connection, and ends as well.
#[test]
fn e2e_internet_whoever_goes_waits_for_nobody() {
    let waits = |_: &[u8]| (Vec::new(), Then::Waits);
    let cases = [
        ("somebody to say where the server is", Server { search: holds(), ..server() }, TOO_LATE),
        // (Java gives that up by itself, so that there is time left for what comes after it.)
        ("the server to come to the door", Server { places: vec![Place::Silent], ..server() }, NOBODY),
        ("it to say who it is", Server { holds: holds(), ..server() }, TOO_LATE),
        ("its answer", Server { says: Arc::new(waits), ..server() }, TOO_LATE),
    ];
    for (what, server, too_late) in cases {
        for (limit, why) in [(LONG, NOT_WANTED), (Duration::from_millis(400), too_late)] {
            server.search.store(what.starts_with("somebody"), Ordering::SeqCst);
            let phone = phone(server.clone());
            let came =
                if why == NOT_WANTED { ask_until_it_waits(&phone, limit, &holds(), || {}) } else { ask(&phone, ROOM, limit, || true) };
            // (Nothing ends the search for an address. But he is back, and it still goes on.)
            server.search.store(false, Ordering::SeqCst);
            let talks = talks(&phone);
            let is_out = talks.iter().any(|talk| !talk.heard.is_empty());
            assert_eq!(came, Err(if is_out { Unanswered(why) } else { Unsent(why) }), "it waits for {what}");
            assert!(is_out == what.ends_with("answer") || !is_out && why == TOO_LATE, "it waits for {what}: {talks:?}");
            assert!(talks.iter().all(|talk| talk.is_closed && !(talk.is_secret && !is_out)), "it waits for {what}: {talks:?}");
            // (Who learned only then where the server is did not go there any more.)
            let to = talks.iter().filter(|talk| talk.place.is_some()).count();
            assert_eq!(to, usize::from(!what.starts_with("somebody")), "it waits for {what}: {talks:?}");
        }
    }
}

/// Nobody wants to know it from the beginning: somebody has turned it off while the question was written down. Then Java is not asked for
/// anything, above all not for the address of the server: whoever knows that would hear a name for which nobody is asked any more.
#[test]
fn e2e_internet_nobody_is_looked_for_whom_nobody_wants_to_ask() {
    const TIMES: usize = 50;
    let phone = phone(server());
    for _ in 0..TIMES {
        assert_eq!(ask(&phone, ROOM, LONG, || false), Err(Unsent(NOT_WANTED)));
    }
    // (The other thread would need a moment before it gets to that.)
    std::thread::sleep(Duration::from_millis(200));
    // The one who asks has said to Java who it is, which takes two steps. The other one would have begun with the same two.
    assert_eq!((talks(&phone), phone.asked()), (vec![], 2 * TIMES));
}

/// If Java does nothing of what the one who asked tells it, the other one ends all the same, by the limit that Java has for silence.
/// And a question that nobody waits for any more does not go out, although the server is ready in the end.
#[test]
fn e2e_internet_what_nobody_can_end_ends_by_itself() {
    for (shows, limit) in [(Shows::Nothing, Duration::from_secs(2)), (Shows::Right, LONG)] {
        let holds = holds();
        let phone = phone(Server { shows, holds: holds.clone(), ..server() });
        let came = ask_until_it_waits(&phone, limit, &self::holds(), || phone.refuses_all_to(ASKS));
        // (On a machine with much else to do the two seconds may be over first.)
        assert!(came == Err(Unsent(NOT_WANTED)) || shows == Shows::Nothing && came == Err(Unsent(TOO_LATE)), "{shows:?}: {came:?}");
        holds.store(false, Ordering::SeqCst);
        let talks = talks(&phone);
        assert!(matches!(&talks[..], [Talk { heard, is_closed: true, .. }] if heard.is_empty()), "{shows:?}: {talks:?}");
        assert_eq!(talks[0].is_secret, shows == Shows::Right, "{talks:?}");
    }
}

/// Nobody wants to know it any more just when the server has said who it is, and everything is ready. Then nothing goes out, and
/// whoever waits for the word does not wait for ever.
#[test]
fn e2e_internet_at_the_last_moment_it_can_still_be_left() {
    for _ in 0..20 {
        // (The server shows what it has at the moment at which nobody wants to know any more: it is the same thing.)
        let holds = holds();
        let phone = phone(Server { holds: holds.clone(), ..server() });
        assert_eq!(ask_until_it_waits(&phone, LONG, &holds, || {}), Err(Unsent(NOT_WANTED)));
        let talks = talks(&phone);
        assert!(matches!(&talks[..], [Talk { heard, is_closed: true, .. }] if heard.is_empty()), "{talks:?}");
    }
}

/// Of a server with more than one address each gets its turn, up to four of them, and none is left open.
#[test]
fn e2e_internet_every_address_has_its_turn() {
    use Place::{Answers, Refuses, Silent};
    for (places, came, to) in [
        (vec![Refuses, Refuses, Refuses, Answers], Ok(ANSWER.to_vec()), 4),
        (vec![Refuses; 6], Err(Unsent(NOBODY)), 4),
        (vec![Answers, Silent], Ok(ANSWER.to_vec()), 1),
        (vec![], Err(Unsent("nobody says where the server is, or there is no connection")), 0),
    ] {
        let phone = phone(Server { places: places.clone(), ..server() });
        assert_eq!(ask_in_peace(&phone), came, "{places:?}");
        let talks = talks(&phone);
        assert_eq!(talks.iter().map(|talk| talk.place).collect::<Vec<_>>(), (0..to).map(Some).collect::<Vec<_>>(), "{places:?}");
        assert!(talks.iter().all(|talk| talk.is_closed), "{places:?}");
    }
    // One where nobody says anything does not take all of the time: there is some left for the others, and for what comes then.
    let phone = phone(Server { places: vec![Silent, Silent, Answers], ..server() });
    assert_eq!(ask(&phone, ROOM, Duration::from_secs(4), || true), Ok(ANSWER.to_vec()));
}

/// An answer comes in as many pieces as it likes. What there is no room for is left where it is, and what was there before a
/// connection was cut is handed on.
#[test]
fn e2e_internet_an_answer_has_an_end_here_or_none() {
    let some =
        |count: usize, then: Then| -> Server { Server { piece: 7, says: Arc::new(move |_| (ANSWER[..count].to_vec(), then)), ..server() } };
    let whole = ANSWER.len();
    for (name, server, room, came) in [
        ("in pieces", some(whole, Then::Ends), ROOM, Ok(whole)),
        ("no more room, and it goes on", some(whole, Then::Waits), 20, Ok(20)),
        ("just as much room", some(whole, Then::Waits), whole, Ok(whole)),
        ("cut in the middle", some(30, Then::Cut), ROOM, Ok(30)),
        ("cut before it begins", some(0, Then::Cut), ROOM, Err(Unanswered(NOBODY))),
        ("no answer at all", some(0, Then::Ends), ROOM, Ok(0)),
    ] {
        let phone = phone(server);
        assert_eq!(ask(&phone, room, LONG, || true), came.map(|count| ANSWER[..count].to_vec()), "{name}");
        assert_eq!(talks(&phone).len(), 1, "{name}: asked again");
    }
}

/// What a phone says that does not let the program out, and one that has no server behind its names.
#[test]
fn e2e_internet_a_phone_may_let_nobody_out() {
    let phone = Phone::new(&Model::default());
    assert_eq!(ask_in_peace(&phone), Err(Unsent("nobody says where the server is, or there is no connection")));
    assert_eq!(talks(&phone), []);
    drop(phone);

    // It says so when it is asked where the server is: what throws there is a `SecurityException`.
    let mut said = Vec::new();
    for step in 1..20 {
        let phone = self::phone(server());
        phone.refuse(step, Refusal::Throws);
        said.push(ask_in_peace(&phone));
    }
    assert!(said.contains(&Err(Unsent("this phone does not let the program ask anybody"))), "{said:?}");
    // Nobody but the thread of a program has the Java of a phone.
    assert!(atlas_window::java().is_none());
}
