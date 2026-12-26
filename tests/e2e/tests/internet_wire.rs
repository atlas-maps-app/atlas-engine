//! The connection by which the program asks somebody on a phone, where it is Java's (`atlas_sys/src/java/connection.rs`), with a real
//! Java: the one of this machine, which is told to be strict with whoever calls it. What `wire.rs` looks at for a Mac's connection is
//! looked at here for this one, on the line itself or by the server that was asked, behind the same fence (`near.rs`).
//!
//! It is Java that is real here, and not Android: what the phone's own TLS does otherwise stands in `docs/parts/ask.md`. And the phone
//! that is played (`crates/atlas_window/tests/internet.rs`) has all that can go wrong in between.
#![forbid(unsafe_code)]

use atlas_gate::ask::Ask;
use e2e::near::{Came, Fenced, HOST, Hello, MOMENT, Seen, Server, Shows, Speaks, Then, has_java, near, says, serves};
use std::io::Write;
use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

const ASKS: &str = env!("CARGO_BIN_EXE_asks_by_java");
/// As much as the program has room for.
const ROOM: usize = 12_289;
/// The versions that a server here speaks, each of them one only.
const NEW: Speaks = Speaks::Tls13;
const OLD: Speaks = Speaks::Tls12;
const TOO_OLD: Speaks = Speaks::Tls11;
const EVER: u32 = 1_000_000;

const NOBODY: &str = "nobody answers, or the connection was cut";
const TOO_LATE: &str = "there was no whole answer in time";

fn question() -> String {
    Ask::kp(MOMENT).expect("a day of the list").text()
}

fn answer() -> Vec<u8> {
    let content = "{\"Kp\":[2.333],\"datetime\":[\"2026-12-24T00:00:00Z\"],\"meta\":{\"source\":\"a test\"},\"status\":[\"pre\"]}";
    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{content}", content.len()).into_bytes()
}

fn unsent(why: &str) -> Came {
    Came::Unsent(why.to_string())
}

fn unanswered(why: &str) -> Came {
    Came::Unanswered(why.to_string())
}

/// A program that asks this server by Java.
fn java(server: &Server) -> Fenced<'static> {
    near().fenced(server.port).by_java(&[])
}

/// Asks once, by somebody who has time.
fn ask(fenced: &Fenced) -> Came {
    fenced.ask(ASKS, 1, 30, EVER, ROOM).remove(0).1
}

/// The server got the question, all of it and nothing else, and on the line there was one thing as long as that.
fn got_the_question(seen: &Seen, version: Speaks) {
    assert_eq!(String::from_utf8_lossy(&seen.question), question(), "{}", seen.complaint);
    // What makes it secret adds 17 bytes, and some Javas 16 more that say nothing, or 24 or 16 in the older version.
    let is_it = |length: &&usize| if version == NEW { [151 + 17, 151 + 17 + 16] } else { [151 + 24, 151 + 16] }.contains(*length);
    let records = Hello::records(&seen.from);
    assert_eq!(records.iter().filter(is_it).count(), 1, "{records:?}");
    assert!(records.iter().filter(|length| !is_it(length)).all(|length| *length < 100), "something else was sent: {records:?}");
}

/// The 151 bytes, whatever the version, and not one of Java's own. (With what sits above a socket there it would have added who it is,
/// and what it likes to get.) What is said before anything is secret has the name of the server and the versions, and no protocols.
#[test]
fn e2e_internet_the_server_gets_the_question_and_nothing_else() {
    if !has_java("that the server gets the question from Java and nothing else") {
        return;
    }
    assert_eq!(question().len(), 151);
    for version in [NEW, OLD] {
        let server = Server::new(Shows::Right, version, says(&answer()));
        let fenced = java(&server);
        assert_eq!(ask(&fenced), Came::Bytes(answer()), "{version:?}");
        assert_eq!(fenced.said(), ["thread atlas-live", "thread atlas-asks", "led from [127, 0, 0, 1] 443"], "{version:?}");
        let seen = server.seen();
        assert_eq!(seen.len(), 1, "one connection for one question");
        got_the_question(&seen[0], version);

        let hello = Hello::read(&seen[0].from);
        let name = [&[0, HOST.len() as u8 + 3, 0, 0, HOST.len() as u8], HOST.as_bytes()].concat();
        assert_eq!(hello.extension(0), Some(&name[..]));
        assert_eq!(hello.extension(43), Some(&[4, 3, 4, 3, 3][..]), "TLS 1.3 and 1.2");
        assert_eq!(hello.extension(16), None, "protocols: {hello:?}");
    }
}

/// A program that is built with the feature `internet` asks by a Java, or it asks nobody. A Mac has a way of its own, and that is none for it: the
/// phones that are played run on a Mac, and one that has lost its Java would ask the real server. (Here is the fence, and the server that it
/// would reach is one of ours.)
#[test]
fn e2e_internet_without_a_java_nobody_is_asked() {
    if !cfg!(target_os = "macos") || !serves("that nobody is asked where there is no Java") {
        return;
    }
    let server = Server::new(Shows::Right, NEW, says(&answer()));
    let fenced = near().fenced(server.port);
    assert_eq!(ask(&fenced), unsent("this system has no connection yet"));
    assert_eq!((server.seen().len(), fenced.said()), (0, vec![]));
}

/// Java is told to be strict, and says so if it is called in a way that is not right. **Whatever it says by itself is no answer, and the test
/// that has asked fails.** (Here it only says what it was told, for it is called as it should be.)
#[test]
fn e2e_internet_nobody_overlooks_what_java_complains_about() {
    if !has_java("that a test fails if Java complains") {
        return;
    }
    let server = Server::new(Shows::Right, NEW, says(&answer()));
    assert_eq!(ask(&java(&server)), Came::Bytes(answer()));
    let speaks = near().fenced(server.port).by_java(&["-XX:+PrintCommandLineFlags".to_string()]);
    let failed = std::panic::catch_unwind(|| ask(&speaks)).expect_err("nobody has seen that Java says something");
    let why = failed.downcast_ref::<String>().expect("a text");
    assert!(why.starts_with("Java says something by itself: ") && why.contains("-XX:+PrintCommandLineFlags"), "{why}");
}

/// A server that does not show a good certificate for its name hears nothing, nor does one that speaks only what is not secret enough.
/// And nobody else is asked about it.
#[test]
fn e2e_internet_a_server_that_is_not_who_it_should_be_hears_nothing() {
    if !has_java("that a server hears nothing from Java which is not who it should be") {
        return;
    }
    let certificate = "the server does not show a good certificate for its name";
    let cases = [
        ("an authority that nobody knows", Shows::Right, NEW, false, certificate),
        ("another name", Shows::OtherName, NEW, true, certificate),
        ("the same in the older version", Shows::OtherName, OLD, true, certificate),
        ("a certificate that is over", Shows::Old, NEW, true, certificate),
        ("one whose authority is not shown", Shows::NotAll, NEW, true, certificate),
        ("a version that is too old", Shows::Right, TOO_OLD, true, "there is no way to talk to the server in secret"),
    ];
    let before = near().asked_about();
    for (name, shows, version, known, why) in cases {
        let server = Server::new(shows, version, says(&answer()));
        let fenced = if known { java(&server) } else { java(&server).stranger() };
        assert_eq!(ask(&fenced), unsent(why), "{name}");
        let seen = server.seen();
        assert_eq!((seen.len(), &seen[0].question[..]), (1, &[][..]), "{name}");
        let records = Hello::records(&seen[0].from);
        assert!(records.iter().all(|length| *length < 100), "{name}: something was sent: {records:?}");
    }
    let server = Server::new(Shows::AskMe, NEW, says(&answer()));
    assert_eq!(ask(&java(&server)), Came::Bytes(answer()));
    sleep(Duration::from_millis(500));
    assert_eq!(near().asked_about(), before, "somebody was asked about a certificate");
}

/// Each question has a connection of its own, and nothing in it comes from the one before: no ticket, no session, nothing that is sent
/// before the server has said who it is. (A Java keeps all of that by itself, if it is asked for the usual way to be secret.)
#[test]
fn e2e_internet_no_question_knows_of_the_one_before() {
    if !has_java("that no question of Java's knows of the one before") {
        return;
    }
    for version in [NEW, OLD] {
        let server = Server::new(Shows::Right, version, says(&answer()));
        let came = java(&server).ask(ASKS, 3, 30, EVER, ROOM);
        assert!(came.iter().all(|(_, came)| *came == Came::Bytes(answer())), "{version:?}: {came:?}");
        let seen = server.seen();
        assert_eq!(seen.iter().map(|seen| seen.alone).collect::<Vec<_>>(), [true; 3], "a connection for each, one at a time");
        for (n, one) in seen.iter().enumerate() {
            got_the_question(one, version);
            let hello = Hello::read(&one.from);
            // (This Java says that it would take a ticket. It has none. Android does not even say that.)
            assert!(hello.extension(35).is_none_or(<[u8]>::is_empty), "{version:?}: it has a ticket");
            for (number, what) in [(41, "a key from before"), (42, "something that is sent early")] {
                assert_eq!(hello.extension(number), None, "{version:?}: it has {what}");
            }
            for before in &seen[..n] {
                let theirs = Hello::read(&before.from);
                assert!(hello.session.is_empty() || hello.session != theirs.session, "{version:?}: it goes on with a session");
                // (In the first thing that a server says: after its version, and 32 bytes by chance.)
                let at = 5 + 4 + 2 + 32;
                let session = &before.to[at + 1..][..usize::from(before.to[at])];
                let has = |mark: &[u8]| mark.len() > 8 && one.from.windows(mark.len()).any(|some| some == mark);
                assert!(!has(session) || version == NEW && session == theirs.session, "{version:?}: it goes on with the server's session");
                assert!(hello.extension(51).is_none() || hello.extension(51) != theirs.extension(51), "{version:?}: the same key twice");
            }
        }
    }
}

/// "It is somewhere else now" is an answer like any other, and no proxy that this Java was told of gets to see anything.
#[test]
fn e2e_internet_nobody_leads_a_question_somewhere_else() {
    if !has_java("that nobody leads a question of Java's somewhere else") {
        return;
    }
    let elsewhere = Server::silent();
    let there = format!("127.0.0.1:{}", elsewhere.port);
    let moved = format!("HTTP/1.1 301 Moved Permanently\r\nLocation: https://{there}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .into_bytes();
    let server = Server::new(Shows::Right, NEW, says(&moved));
    let proxies: Vec<String> = ["socksProxy", "https.proxy", "http.proxy"]
        .iter()
        .flat_map(|kind| [format!("-D{kind}Host=127.0.0.1"), format!("-D{kind}Port={}", elsewhere.port)])
        .collect();
    let fenced = near().fenced(server.port).by_java(&proxies);
    assert_eq!(ask(&fenced), Came::Bytes(moved));
    assert_eq!((server.seen().len(), elsewhere.seen().len()), (1, 0));
}

/// One time for all of it, from the beginning on. Java has none that would do: it counts anew with each piece that comes, also in the
/// middle of a handshake, and so a server could keep it for as long as it likes.
#[test]
fn e2e_internet_a_server_that_takes_its_time_does_not_get_more_of_it() {
    if !has_java("that a server which takes its time does not get more of it from Java") {
        return;
    }
    let waits = |_: &[u8], _: &mut _| Then::Waits;
    let drips = |_: &[u8], to: &mut std::process::ChildStdin| {
        for byte in answer().iter().cycle().take(400) {
            if to.write_all(&[*byte]).and_then(|()| to.flush()).is_err() {
                break;
            }
            sleep(Duration::from_millis(50));
        }
        Then::Waits
    };
    for (name, server, right) in [
        ("nothing at all", Server::silent(), unsent as fn(&str) -> Came),
        ("one byte of its greeting after the other", Server::slow(), unsent),
        ("nothing after the question", Server::new(Shows::Right, NEW, Arc::new(waits)), unanswered),
        ("one byte after the other", Server::new(Shows::Right, NEW, Arc::new(drips)), unanswered),
    ] {
        // (Java has much to do the first time that it is to be secret, and this counts as well. After that there have to be some bytes.)
        let (took, came) = java(&server).ask(ASKS, 1, 5, EVER, ROOM).remove(0);
        assert_eq!(came, right(TOO_LATE), "{name}");
        assert!((5000..15_000).contains(&took), "{name}: it took {took} ms");
        assert_eq!(server.seen().len(), 1, "{name}: asked again");
    }
}

/// Whoever does not want to know any more waits for nobody, and the line is let go of, though the program goes on.
#[test]
fn e2e_internet_nobody_waits_for_an_answer_that_is_not_wanted() {
    if !has_java("that nobody waits for an answer to Java that is not wanted") {
        return;
    }
    for server in [Server::silent(), Server::slow()] {
        for (took, came) in java(&server).ask(ASKS, 3, 30, 1500, ROOM) {
            assert_eq!(came, unsent("nobody wants to know any more"));
            assert!((1500..10_000).contains(&took), "it took {took} ms");
        }
        assert!(server.seen().iter().all(|seen| seen.alone), "one is still connected when the next one comes");
    }
}

/// What is more than there is room for is left where it is, and of an answer that breaks off there is what came.
#[test]
fn e2e_internet_an_answer_has_an_end_here_or_none() {
    if !has_java("what becomes of an answer to Java without an end, or of half of one") {
        return;
    }
    let endless = |_: &[u8], to: &mut std::process::ChildStdin| {
        while to.write_all(&[b'a'; 1000]).is_ok() {}
        Then::Waits
    };
    let server = Server::new(Shows::Right, NEW, Arc::new(endless));
    assert_eq!(ask(&java(&server)), Came::Bytes(vec![b'a'; ROOM]));
    assert_eq!(server.seen().len(), 1);

    for there in [answer().len() - 20, 0] {
        let some = answer()[..there].to_vec();
        let cut = {
            let some = some.clone();
            move |_: &[u8], to: &mut std::process::ChildStdin| {
                to.write_all(&some).and_then(|()| to.flush()).expect("somebody listens");
                Then::Cut
            }
        };
        let server = Server::new(Shows::Right, NEW, Arc::new(cut));
        let came = ask(&java(&server));
        assert!(came == Came::Bytes(some) || there == 0 && came == unanswered(NOBODY), "{there}: {came:?}");
        assert_eq!(server.seen().len(), 1, "{there}: asked again");
    }
}

/// Where nobody is, or nobody knows where that would be, that is said, and nothing was sent.
#[test]
fn e2e_internet_where_nobody_is_that_is_said_at_once() {
    if !has_java("what Java says where nobody is") {
        return;
    }
    let nobody = std::net::TcpListener::bind("127.0.0.1:0").and_then(|free| free.local_addr()).expect("a port").port();
    for (name, to, why) in [
        ("nobody listens", "127.0.0.1", NOBODY),
        // (The fence is what is in the way here.)
        ("nothing gets out of this machine", "192.0.2.1", NOBODY),
        ("no name is known", "", "nobody says where the server is, or there is no connection"),
    ] {
        let fenced = near().fenced(nobody).to(to).by_java(&[]);
        let (took, came) = fenced.ask(ASKS, 1, 30, EVER, ROOM).remove(0);
        assert_eq!(came, unsent(why), "{name}");
        assert!(took < 10_000, "{name}: it took {took} ms");
    }
}
