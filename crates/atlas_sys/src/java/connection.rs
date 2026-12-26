//! One question to a server by HTTPS, and its answer, on Android, where nobody but Java has HTTPS. It makes the connection and keeps
//! it secret, and every byte inside of it is the caller's. That is a socket, and nothing above one: what Java has there adds lines of
//! its own, follows an answer to somewhere else, and keeps connections for the next time.
//!
//! **Java waits as long as it likes.** For the address of a server it knows no limit at all, and in a handshake it begins to count
//! anew with each piece that comes. So a thread of its own does all of it, and the one who asked sleeps beside it, as beside the
//! system on a Mac. When nobody wants to know any more, or the time is over, it ends what Java waits for, and waits for nothing
//! itself: the other one has a share of all that it needs, closes the connection, and ends as well.
//! (`docs/parts/ask.md` says what is promised of a connection, and how it is tested.)

use super::names::*;
use super::*;
use crate::file::with_an_end;
use crate::question::{Happened, NOT_WANTED, NoAnswer, wait_for_the_answer};
use crate::thread::{Shared, Thread};
use crate::time::Instant;
use NoAnswer::Unsent;
use core::time::Duration;

/// What the thread is called that waits for Java.
const THREAD: &CStr = c"atlas-asks";
/// As much as Java gives to threads of its own. (What it does with a certificate goes deep.)
const STACK: usize = 1 << 20;
/// The one for HTTPS.
const PORT: i32 = 443;
/// So many addresses of a server are tried at most, one after the other.
const PLACES: i32 = 4;
/// So many bytes are taken from Java at a time.
const PIECE: usize = 4096;
/// So much longer than the one who asked, in milliseconds, Java waits for a server that says nothing.
const SPARE: i32 = 1000;

const DEAF: &str = "Java does not talk to this program";
const NOT_DONE: &str = "Java does not do what it is asked for";
/// (Nobody hears of this one.)
const GONE: &str = "nobody waits for it any more";

/// Asks `host` as [`https`](crate::https) does on a Mac: the same comes of it, and the same is promised. (Why nobody could be asked it says
/// in the same words, or in one of its own where Java has refused something.) `name` is what the thread is called that asks. It gets no
/// more than that from Java.
///
/// One place in the program may use this, `crates/atlas_live/src/wire.rs`, for what may be asked is not decided here.
/// `tests/e2e/tests/rules.rs` holds that place, and what it hands over.
pub fn https(
    machine: Machine,
    name: &CStr,
    host: &str,
    text: &[u8],
    room: &mut [u8],
    limit: Duration,
    wanted: &dyn Fn() -> bool,
) -> Result<usize, NoAnswer> {
    assert!(!room.is_empty());
    let begin = Instant::now();
    let host = with_an_end(host.as_bytes()).ok().filter(|host| host.is_ascii()).ok_or(Unsent("this is no name of a server"))?;
    // It is this thread that closes the connection if need be, and so Java has to listen to it as well.
    let java = Java::new(machine, name).map_err(|_| Unsent(DEAF))?;
    let line = Line {
        happened: Shared::new(Happened::nothing(room.len())),
        orders: Shared::new(Orders { go: false, gone: false, open: None, is_there: false }),
    };
    let (theirs, errand) = (line.clone(), Errand { host, text: text.to_vec(), begin, limit });
    // (The other thread begins with a question to whoever knows the addresses, and nobody can end that any more.)
    if !wanted() {
        return Err(Unsent(NOT_WANTED));
    }
    Thread::start(THREAD, STACK, move || theirs.go_there(machine, &errand)).map_err(|_| Unsent("there is no thread for it"))?;
    let result = wait_for_the_answer(&line.happened, room, (begin, limit), wanted, &|| line.order(|orders| orders.go = true), &|_| {});
    line.leave(&java);
    result
}

/// What there is to do.
struct Errand {
    /// With a 0 at its end.
    host: Vec<u8>,
    text: Vec<u8>,
    begin: Instant,
    limit: Duration,
}

impl Errand {
    /// The part of the time that is left, in milliseconds, for Java. (For it 0 is no limit.)
    fn left(&self, parts: i32) -> i32 {
        let left = self.limit.saturating_sub(self.begin.elapsed()).as_millis() / parts.max(1) as u128;
        left.clamp(1, i32::MAX as u128) as i32
    }
}

/// What both threads have to do with.
#[derive(Clone)]
struct Line {
    happened: Shared<Happened>,
    orders: Shared<Orders>,
}

/// What the one who asked wants of the other one, and what there is to end.
struct Orders {
    /// The question may go out.
    go: bool,
    /// Nobody waits for an answer any more.
    gone: bool,
    /// The connection, as far as there is one, for the one who asked. Whoever takes it out of here gives it back.
    open: Option<Kept>,
    /// It has come to the server, and belongs to what is on top of it from then on.
    is_there: bool,
}

/// Something of Java's that every thread may use, until one of them gives it back.
struct Kept(jobject);

// SAFETY: that is what this kind of reference is for.
unsafe impl Send for Kept {}

impl Line {
    fn order(&self, what: impl FnOnce(&mut Orders)) {
        what(&mut self.orders.lock());
        self.orders.wake();
    }

    fn note<T>(&self, what: impl FnOnce(&mut Happened) -> T) -> T {
        let result = what(&mut self.happened.lock());
        self.happened.wake();
        result
    }

    /// Whether the question may go out. It waits until that is clear.
    fn may_go(&self) -> bool {
        let mut orders = self.orders.lock();
        while !orders.go && !orders.gone {
            orders.wait();
        }
        !orders.gone
    }

    /// The one who asked can end this from now on, as long as it is on its way. Nothing begins if nobody waits any more.
    fn begins(&self, java: &Java, socket: jobject) -> Result<(), &'static str> {
        let kept = java.keep(socket)?;
        let mut orders = self.orders.lock();
        let gone = orders.gone;
        let spare = if gone { Some(kept) } else { orders.open.replace(kept) };
        drop(orders);
        java.give_back(spare);
        if gone { Err(GONE) } else { Ok(()) }
    }

    fn is_there(&self) -> Result<(), &'static str> {
        let mut orders = self.orders.lock();
        orders.is_there = true;
        if orders.gone { Err(GONE) } else { Ok(()) }
    }

    /// The one who asked waits no more, not even for this: whatever the other one waits for ends now.
    fn leave(&self, java: &Java) {
        let mut orders = self.orders.lock();
        orders.gone = true;
        let (open, is_there) = (orders.open.take(), orders.is_there);
        drop(orders);
        self.orders.wake();
        if let Some(open) = &open {
            // On its way it can be closed. After that something uses it that is on top of it, and writes to it by its number, which the
            // next file of the program would have if this were closed. And the one on top has things to say to the server before it
            // closes, and locks that whoever waits in it may have: how long that takes is up to whoever has made it. But nobody is
            // kept from saying that nothing more is to be heard from the one below. (If Java refuses that, the other one ends when
            // there was silence for long enough.)
            let _ = java.call(if is_there { &HEAR_NO_MORE } else { &CLOSE }, open.0, &[]);
        }
        java.give_back(open);
    }

    /// The thread that waits for Java, from its beginning to its end.
    fn go_there(&self, machine: Machine, errand: &Errand) {
        let over = |wrong| self.note(|happened| (happened.wrong, happened.over) = (wrong, true));
        let Ok(java) = Java::new(machine, THREAD) else { return over(Some(DEAF)) };
        let mut open = NONE;
        let wrong = self.talk(&java, errand, &mut open).err();
        let theirs = self.orders.lock().open.take();
        java.give_back(theirs);
        over(wrong);
        // (Nobody has to wait for this either.)
        if !open.is_null() {
            java.close(open);
        }
    }

    /// Looks for the server at one of its addresses after the other, until somebody is there, and does then what this is all about.
    /// What is `open` afterwards has to be closed.
    fn talk(&self, java: &Java, errand: &Errand, open: &mut jobject) -> Result<(), &'static str> {
        let host = java.text(&errand.host)?;
        let places = java.one(&ADDRESSES, NONE, &[thing(host)])?;
        let straight = java.one(&NO_PROXY, NONE, &[])?;
        let count = java.count(places).min(PLACES);
        let mut why = "nobody says where the server is";
        for n in 0..count {
            *open = java.one(&SOCKET, NONE, &[thing(straight)])?;
            // Each of them gets the same part of the time, and what comes after that as well.
            let limit = errand.left(count - n + 1);
            let Err(how) = java.apart(|| self.connect(java, *open, places, n, limit)).unwrap_or(Err(NOT_DONE)) else {
                // (Whoever closes the one on top closes the other one with it.)
                *open = self.secret(java, *open, host)?;
                self.make_sure(java, errand, *open)?;
                return self.ask(java, errand, *open);
            };
            why = how;
            java.close(core::mem::replace(open, NONE));
        }
        Err(why)
    }

    fn connect(&self, java: &Java, socket: jobject, places: jobject, n: i32, limit: i32) -> Result<(), &'static str> {
        let door = java.one(&DOOR, NONE, &[thing(java.place(places, n)?), number(PORT)])?;
        self.begins(java, socket)?;
        java.call(&CONNECT, socket, &[thing(door), number(limit)])?;
        self.is_there()
    }

    /// One on top of a connection, for what nobody else may read.
    fn secret(&self, java: &Java, socket: jobject, host: jobject) -> Result<jobject, &'static str> {
        // This one is new, and knows nothing of a connection before: no session, no ticket. Whose word counts for a certificate, and
        // what is left to chance, is the system's business: that is what the three nothings say.
        let context = java.one(&CONTEXT, NONE, &[thing(java.text(b"TLS\0")?)])?;
        java.call(&BEGIN, context, &[thing(NONE); 3])?;
        let factory = java.one(&FACTORY, context, &[])?;
        java.one(&SECRET_ON_TOP, factory, &[thing(socket), thing(host), number(PORT), yes()])
    }

    /// Sees to it that the server is the one that it should be.
    fn make_sure(&self, java: &Java, errand: &Errand, secret: jobject) -> Result<(), &'static str> {
        let parameters = java.one(&PARAMETERS, secret, &[])?;
        // Without this Android takes a good certificate for any name.
        java.call(&WHOSE_NAME_COUNTS, parameters, &[thing(java.text(b"HTTPS\0")?)])?;
        java.call(&VERSIONS, parameters, &[thing(java.texts(&[b"TLSv1.3\0", b"TLSv1.2\0"])?)])?;
        java.call(&TAKE_PARAMETERS, secret, &[thing(parameters)])?;
        // (If the one who asked cannot end it, it ends all the same when there is silence for so long.)
        java.call(&SILENCE_AT_MOST, secret, &[number(errand.left(1).saturating_add(SPARE))])?;
        java.call(&HANDSHAKE, secret, &[]).map(|_| ())
    }

    /// Sends the question once it may go out, and takes what comes back.
    fn ask(&self, java: &Java, errand: &Errand, secret: jobject) -> Result<(), &'static str> {
        // Whatever can go wrong before the question is out does so now.
        let (to, from) = (java.one(&TO_THERE, secret, &[])?, java.one(&FROM_THERE, secret, &[])?);
        let (text, piece) = (java.bytes(&errand.text)?, java.room(PIECE)?);

        self.note(|happened| happened.ready = true);
        if !self.may_go() {
            return Err(GONE);
        }
        java.call(&WRITE, to, &[thing(text)])?;
        let mut left = self.note(|happened| happened.take(&[]));
        while left > 0 {
            let most = left.min(PIECE);
            let count =
                java.apart(|| java.number(&READ, from, &[thing(piece), number(0), number(most as i32)])).unwrap_or(Err(NOT_DONE))?;
            // (Less than nothing is the end.)
            let Ok(count) = usize::try_from(count) else { break };
            let mut some = [0; PIECE];
            let some = &mut some[..count.min(most)];
            java.take(piece, some)?;
            left = self.note(|happened| happened.take(some));
        }
        Ok(())
    }
}

/// In the place of something of Java's.
const NONE: jobject = null_mut();

/// What the lines above ask for. Each of these says why, if nothing comes of it.
///
/// Nobody but those lines can call them, and they do so with what each signature says. `xtask abi` has found every one of those in
/// Android's own classes, and what is handed over is looked at by the phone that is played (`crates/atlas_window/tests/internet.rs`)
/// and by a real Java that was told to be strict (`tests/e2e/tests/internet_wire.rs`).
impl Java {
    fn call(&self, member: &Member, on: jobject, arguments: &[jvalue]) -> Result<Answer, &'static str> {
        // SAFETY: as said above.
        unsafe { self.ask(member, on, arguments) }.map_err(|refused| self.why(refused))
    }

    /// Something that there has to be.
    fn one(&self, member: &Member, on: jobject, arguments: &[jvalue]) -> Result<jobject, &'static str> {
        match self.call(member, on, arguments)? {
            Answer::Thing(thing) if !thing.is_null() => Ok(thing),
            _ => Err(NOT_DONE),
        }
    }

    fn number(&self, member: &Member, on: jobject, arguments: &[jvalue]) -> Result<i32, &'static str> {
        if let Answer::Number(number) = self.call(member, on, arguments)? { Ok(number) } else { Err(NOT_DONE) }
    }

    /// (If Java refuses that it is told so once more. After that it has to close the connection by itself, when it sees that nobody has
    /// it any more. What is closed already may be closed again.)
    fn close(&self, socket: jobject) {
        let _ = (0..2).any(|_| self.call(&CLOSE, socket, &[]).is_ok());
    }

    /// What was thrown, in our words.
    fn why(&self, refused: Refused) -> &'static str {
        let Refused::Thrown(thrown) = refused else { return NOT_DONE };
        let words = self.apart(|| {
            if self.is_a(thrown, &UNKNOWN_HOST) {
                // (Java does not say which of the two it is.)
                "nobody says where the server is, or there is no connection"
            } else if self.is_a(thrown, &NOT_SECRET) {
                // Who does not like the certificate has thrown something else, and this was thrown because of that.
                // SAFETY: whatever is thrown has this.
                let cause = unsafe { self.ask(&CAUSE, thrown, &[]) };
                match cause {
                    Ok(Answer::Thing(cause)) if self.is_a(cause, &BAD_CERTIFICATE) => {
                        "the server does not show a good certificate for its name"
                    }
                    _ => "there is no way to talk to the server in secret",
                }
            } else if self.is_a(thrown, &CONNECTION_FAILED) {
                "nobody answers, or the connection was cut"
            } else if self.is_a(thrown, &NOT_ALLOWED) {
                "this phone does not let the program ask anybody"
            } else {
                NOT_DONE
            }
        });
        words.unwrap_or(NOT_DONE)
    }

    /// (Null would be of every class.)
    fn is_a(&self, thing: jobject, class: &Member) -> bool {
        // SAFETY: a class is asked for with nothing.
        let class = unsafe { self.ask(class, NONE, &[]) };
        // SAFETY: `jni` belongs to this thread, as do both of these.
        matches!(class, Ok(Answer::Thing(class)) if !thing.is_null() && unsafe { IsInstanceOf.get(self.jni)(self.jni, thing, class) } != 0)
    }

    /// What a function of the table has given, if nothing was thrown and it is something.
    fn made(&self, thing: jobject) -> Result<jobject, &'static str> {
        self.is_well().ok_or_else(|| self.why(self.thrown()))?;
        if thing.is_null() { Err(NOT_DONE) } else { Ok(thing) }
    }

    /// A text with a 0 at its end, for Java.
    fn text(&self, text: &[u8]) -> Result<jstring, &'static str> {
        let text = CStr::from_bytes_with_nul(text).map_err(|_| NOT_DONE)?;
        self.say(text).map_err(|refused| self.why(refused)).and_then(|text| self.made(text))
    }

    fn texts(&self, texts: &[&[u8]]) -> Result<jobject, &'static str> {
        let (jni, class) = (self.jni, self.one(&TEXT, NONE, &[])?);
        // SAFETY: `jni` belongs to this thread, as does the class. There is nothing in it at first.
        let all = self.made(unsafe { NewObjectArray.get(jni)(jni, texts.len() as i32, class, NONE) })?;
        for (n, text) in texts.iter().enumerate() {
            let text = self.text(text)?;
            // SAFETY: as above, and there are so many places.
            unsafe { SetObjectArrayElement.get(jni)(jni, all, n as i32, text) };
            self.made(all)?;
        }
        Ok(all)
    }

    /// How many there are in a row of things.
    fn count(&self, all: jobject) -> i32 {
        // SAFETY: as above. It is one, by the signature of who has given it.
        unsafe { GetArrayLength.get(self.jni)(self.jni, all) }
    }

    fn place(&self, all: jobject, n: i32) -> Result<jobject, &'static str> {
        // SAFETY: as above.
        self.made(unsafe { GetObjectArrayElement.get(self.jni)(self.jni, all, n) })
    }

    /// Room for so many bytes.
    fn room(&self, count: usize) -> Result<jobject, &'static str> {
        // SAFETY: as above.
        self.made(unsafe { NewByteArray.get(self.jni)(self.jni, count as i32) })
    }

    /// These bytes.
    fn bytes(&self, bytes: &[u8]) -> Result<jobject, &'static str> {
        let room = self.room(bytes.len())?;
        // SAFETY: as above. So many are there, and there is room for them.
        unsafe { SetByteArrayRegion.get(self.jni)(self.jni, room, 0, bytes.len() as i32, bytes.as_ptr().cast()) };
        self.made(room)
    }

    /// The first bytes that are in there.
    fn take(&self, room: jobject, into: &mut [u8]) -> Result<(), &'static str> {
        // SAFETY: as above. There is room for so many here, and if there are not so many there it throws something.
        unsafe { GetByteArrayRegion.get(self.jni)(self.jni, room, 0, into.len() as i32, into.as_mut_ptr().cast()) };
        self.made(room).map(|_| ())
    }

    /// The same thing for every thread, until it is given back.
    fn keep(&self, thing: jobject) -> Result<Kept, &'static str> {
        // SAFETY: as above.
        self.made(unsafe { NewGlobalRef.get(self.jni)(self.jni, thing) }).map(Kept)
    }

    fn give_back(&self, kept: Option<Kept>) {
        if let Some(kept) = kept {
            // SAFETY: it was made by `keep`, and nobody else has it: whoever has it has taken it out of where it was.
            unsafe { DeleteGlobalRef.get(self.jni)(self.jni, kept.0) };
        }
    }
}
