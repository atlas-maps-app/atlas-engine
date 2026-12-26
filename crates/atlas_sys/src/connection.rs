//! One question to a server by HTTPS, and its answer. Network.framework makes the connection and keeps it secret,
//! and every byte inside of it is the caller's: nothing here knows HTTP, and so nothing here adds to it, follows an
//! answer to somewhere else, or keeps anything.
//!
//! The system does all of it on threads of its own, and calls blocks (closures of C) when something has happened. They
//! write it down in an [`Exchange`], and the thread that asked sleeps until they do. Each block owns a share of that,
//! so whoever gives up need not wait for the system: what still comes is written where nobody looks any more, and the
//! last one of them takes it away. (`docs/parts/ask.md` says what is promised of a connection, and how it is tested.)

use crate::c;
use crate::file::with_an_end;
use crate::thread::{Guard, Shared};
use crate::time::Instant;
use alloc::{sync::Arc, vec::Vec};
use core::ffi::{CStr, c_int, c_void};
use core::ptr::{null, null_mut};
use core::time::Duration;

/// Why there is no answer. Which of the two it is depends on how far this has got, and on no error of the system's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoAnswer {
    /// Nothing was sent: nobody was reached, or not the one who should be.
    Unsent(&'static str),
    /// It went out, or some of it, or that cannot be said.
    Unanswered(&'static str),
}

use NoAnswer::{Unanswered, Unsent};

/// The one for HTTPS.
const PORT: &CStr = c"443";
/// So often it is asked whether the answer is still wanted.
const LOOKS: Duration = Duration::from_millis(100);

/// Asks `host`, which has to show a certificate for this name before anything is sent, and then sends it `text` and nothing
/// else. What comes back is put into `room`, up to the end of the connection or of the room, and is so many bytes. Whether
/// that is all of an answer only the answer can tell: a connection that was cut ends as well. There has to be room for one byte
/// at least: the system is asked for no more than fits, and nobody can ask it for nothing.
///
/// All of it together takes no longer than `limit`, and ends soon after `wanted` says no.
///
/// One place in the program may use this, `crates/atlas_live/src/wire.rs`, for what may be asked is not decided here.
/// `tests/e2e/tests/rules.rs` holds that place, and what it hands over.
pub fn https(host: &str, text: &[u8], room: &mut [u8], limit: Duration, wanted: &dyn Fn() -> bool) -> Result<usize, NoAnswer> {
    assert!(!room.is_empty());
    let begin = Instant::now();
    let host = with_an_end(host.as_bytes()).map_err(|_| Unsent("this is no name of a server"))?;
    // SAFETY: texts that end with a 0, and a queue that does one thing after the other, as they do if nothing is said. The
    // system's log does not hear of what shares this context.
    let (queue, privacy) = unsafe {
        let privacy = c::nw_privacy_context_create(c"atlas".as_ptr());
        c::nw_privacy_context_disable_logging(privacy);
        (c::dispatch_queue_create(c"atlas".as_ptr(), null_mut()), privacy)
    };
    let happened = Happened { ready: false, over: false, wrong: None, came: Vec::with_capacity(room.len()), most: room.len() };
    let exchange = Arc::new(Exchange { host, queue, privacy, happened: Shared::new(happened) });
    let connection = Connection::begin(&exchange);

    // Sleeps until something is so, or nothing more will come, but not for ever.
    let wait = |so: &dyn Fn(&Happened) -> bool| -> Result<Guard<'_, Happened>, &'static str> {
        loop {
            // (Before each look, so that nobody goes on who is not wanted any more, also if all is there at the first one.)
            if !wanted() {
                return Err("nobody wants to know any more");
            }
            let mut happened = exchange.happened.lock();
            if happened.over || so(&happened) {
                return Ok(happened);
            }
            let left = limit.saturating_sub(begin.elapsed());
            if left.is_zero() {
                return Err("there was no whole answer in time");
            }
            happened.wait_for(left.min(LOOKS));
        }
    };
    // (Both can be so: "waiting", and a moment later the server is there after all. Then it was over before, and nothing is sent.)
    let happened = wait(&|happened| happened.ready).map_err(Unsent)?;
    if happened.over {
        return Err(Unsent(happened.why()));
    }
    drop(happened);
    // From here on nobody can say that the server has nothing, whatever goes wrong.
    connection.send(text);
    let mut there = 0;
    // (What was looked at last stays locked until it is copied. More may come at any time, also after the end: after a reset the
    // system hands over what it still had.)
    let happened = loop {
        connection.receive(room.len() - there);
        let happened = wait(&|happened| happened.came.len() > there).map_err(Unanswered)?;
        there = happened.came.len();
        if there == room.len() || happened.over {
            break happened;
        }
    };
    if happened.came.is_empty() && happened.wrong.is_some() {
        return Err(Unanswered(happened.why()));
    }
    // (If it ended in disorder after something had come, that may be all the same: some servers hang up when they are done.)
    room[..there].copy_from_slice(&happened.came);
    Ok(there)
}

/// What the system and the thread that asked share.
struct Exchange {
    /// With a 0 at its end.
    host: Vec<u8>,
    queue: c::Queue,
    /// What the system remembers of connections, it remembers for all that share one of these. Nobody shares this one.
    privacy: c::Privacy,
    happened: Shared<Happened>,
}

struct Happened {
    /// The server is the one that it should be, and what is said to it is secret.
    ready: bool,
    /// Nothing more will come.
    over: bool,
    /// The first thing that went wrong.
    wrong: Option<&'static str>,
    /// What has come: no more than there is room for from the beginning.
    came: Vec<u8>,
    most: usize,
}

impl Happened {
    fn why(&self) -> &'static str {
        self.wrong.unwrap_or("the connection has failed")
    }
}

// SAFETY: the text is only read, a queue and a context may be used from every thread, and the rest has a lock.
unsafe impl Send for Exchange {}
unsafe impl Sync for Exchange {}

impl Exchange {
    /// Something has happened, and whoever sleeps should know. (These two stand alone, or each of those who call them would
    /// have a copy.)
    #[inline(never)]
    fn note(&self, what: &dyn Fn(&mut Happened)) {
        what(&mut self.happened.lock());
        self.happened.wake();
    }

    /// It has gone wrong. Only the first reason counts: the others follow from it.
    #[inline(never)]
    fn fail(&self, why: &'static str, is_over: bool) {
        self.note(&|happened| {
            happened.wrong = happened.wrong.or(Some(why));
            happened.over |= is_over;
        });
    }
}

impl Drop for Exchange {
    fn drop(&mut self) {
        // SAFETY: made by `https`, and given back once. (The connection has shares of its own.) Mostly this is when the
        // connection has gone, and then nothing is left that anybody would need of what is known of it. Without being told
        // the system keeps that for as long as the program runs.
        unsafe {
            c::nw_privacy_context_flush_cache(self.privacy);
            c::nw_release(self.privacy);
            c::dispatch_release(self.queue);
        }
    }
}

/// A connection of the system's, for one question. It is closed when this goes.
struct Connection<'a> {
    exchange: &'a Arc<Exchange>,
    connection: c::Connection,
}

impl<'a> Connection<'a> {
    fn begin(exchange: &'a Arc<Exchange>) -> Self {
        // SAFETY: all of these are the system's own things, of the kinds that it wants there; what is made here is given
        // back once, at the end, and the connection has shares of its own. The texts end with a 0, and the system copies them.
        // It copies the blocks as well, before it returns.
        let connection = unsafe {
            let endpoint = c::nw_endpoint_create_host(exchange.host.as_ptr().cast(), PORT.as_ptr());
            let demands = Block::new(configure as c::ToConfigure, Arc::as_ptr(exchange));
            let parameters = c::nw_parameters_create_secure_tcp(demands.at(), c::_nw_parameters_configure_protocol_default_configuration);
            // (Of proxies nothing is said: it takes one only if the user has set it.)
            c::nw_parameters_set_privacy_context(parameters, exchange.privacy);
            let connection = c::nw_connection_create(endpoint, parameters);
            c::nw_connection_set_queue(connection, exchange.queue);
            let news = Block::new(changed as c::WhenChanged, Arc::as_ptr(exchange));
            c::nw_connection_set_state_changed_handler(connection, news.at());
            c::nw_connection_start(connection);
            [parameters, endpoint].into_iter().for_each(|object| c::nw_release(object));
            connection
        };
        Self { exchange, connection }
    }

    fn send(&self, text: &[u8]) {
        let then = Block::new(sent as c::WhenSent, Arc::as_ptr(self.exchange));
        // SAFETY: as above, and the system copies the text: nobody tells it how to free it.
        unsafe {
            let data = c::dispatch_data_create(text.as_ptr().cast(), text.len(), null_mut(), null());
            // (There is a word in the place of the block for what may be sent early, or twice. This may not.)
            c::nw_connection_send(self.connection, data, c::_nw_content_context_default_message, true, then.at());
            c::dispatch_release(data);
        }
    }

    /// Asks for what comes next, up to so many bytes.
    fn receive(&self, most: usize) {
        let then = Block::new(received as c::WhenReceived, Arc::as_ptr(self.exchange));
        // SAFETY: as above.
        unsafe { c::nw_connection_receive(self.connection, 1, u32::try_from(most).unwrap_or(u32::MAX), then.at()) }
    }
}

impl Drop for Connection<'_> {
    fn drop(&mut self) {
        // SAFETY: made by `begin`, and given back once. The system closes it, and lets its blocks go after that.
        unsafe {
            c::nw_connection_cancel(self.connection);
            c::nw_release(self.connection);
        }
    }
}

/// How a closure of C begins, which it calls a block, as [clang lays it out](https://clang.llvm.org/docs/Block-ABI-Apple.html).
/// `F` is the type of its function, which gets the closure itself first. What comes after this is the business of
/// whoever has made it.
#[repr(C)]
pub struct Closure<F> {
    kind: *const c_void,
    flags: c_int,
    reserved: c_int,
    call: F,
    about: *const About,
}

/// A closure of ours. It has a share of an [`Exchange`]. This one is on the stack, and whoever wants to keep it copies it.
#[repr(C)]
struct Block<F> {
    closure: Closure<F>,
    /// From `Arc::as_ptr`.
    with: *const Exchange,
}

/// What a block says of itself: how large it is, what to do when it was copied, and when a copy goes.
#[repr(C)]
struct About {
    reserved: usize,
    size: usize,
    copied: unsafe extern "C" fn(*mut c_void, *const c_void),
    gone: unsafe extern "C" fn(*const c_void),
}

/// That these two functions are there.
const COUNTED: c_int = 1 << 25;

/// (All have the same size: a function is an address, whatever its type is.)
static ABOUT: About = About { reserved: 0, size: size_of::<Block<c::ToConfigure>>(), copied, gone };

impl<F> Block<F> {
    fn new(call: F, with: *const Exchange) -> Self {
        let kind = (&raw const c::_NSConcreteStackBlock).cast();
        Self { closure: Closure { kind, flags: COUNTED, reserved: 0, call, about: &ABOUT }, with }
    }

    /// For a function of the system's, which copies it. (This one has no share. Whoever has made it has.)
    fn at(&self) -> *const Closure<F> {
        (&raw const *self).cast()
    }
}

/// What a block of ours has a share of.
///
/// # Safety
/// It is one of ours.
unsafe fn share(block: c::Itself) -> *const Exchange {
    // SAFETY: as said above, and the place of the field does not depend on the type of the function.
    unsafe { (*block.cast::<Block<c::ToConfigure>>()).with }
}

unsafe extern "C" fn copied(copy: *mut c_void, _: *const c_void) {
    // SAFETY: the system calls this once for a copy of a block of ours, while whoever has made that is still there.
    unsafe { Arc::increment_strong_count(share(copy)) }
}

unsafe extern "C" fn gone(copy: *const c_void) {
    // SAFETY: and this once when the copy goes, which took a share in `copied`.
    unsafe { Arc::decrement_strong_count(share(copy)) }
}

/// Says what is demanded of the server, before the connection begins.
unsafe extern "C" fn configure(block: c::Itself, options: c::ProtocolOptions) {
    // SAFETY: the system hands over the options of a new connection, and a block of ours, which has a share until this returns.
    // What is copied here is given back.
    unsafe {
        let exchange = &*share(block);
        let options = c::nw_tls_copy_sec_protocol_options(options);
        // The name that the certificate has to be for.
        c::sec_protocol_options_set_tls_server_name(options, exchange.host.as_ptr().cast());
        c::sec_protocol_options_set_min_tls_protocol_version(options, c::tls_protocol_version_TLSv12);
        // Nothing by which a server knows somebody again who has asked before. (A session of TLS 1.2 is not gone on with either
        // because nobody shares the privacy context, or because of the second line. Each of them alone was enough.)
        c::sec_protocol_options_set_tls_tickets_enabled(options, false);
        c::sec_protocol_options_set_tls_resumption_enabled(options, false);
        let certificate = Block::new(judge as c::ToJudge, share(block));
        c::sec_protocol_options_set_verify_block(options, certificate.at(), exchange.queue);
        c::sec_release(options);
    }
}

/// The server has shown its certificate. Nothing of the question has been sent yet, and nothing is unless this says yes.
unsafe extern "C" fn judge(block: c::Itself, _: c::Metadata, shown: c::Shown, answer: *const Closure<c::ToSay>) {
    // SAFETY: the system hands over what the server has shown, a block of its own that wants to know, and ours, as above.
    unsafe {
        let trust = c::sec_trust_copy_ref(shown);
        // Nobody else is asked about it: neither for a certificate that is missing, nor whether one was taken back.
        let alone = !trust.is_null() && c::SecTrustSetNetworkFetchAllowed(trust, 0) == 0;
        let good = alone && c::SecTrustEvaluateWithError(trust, null_mut());
        if !trust.is_null() {
            c::CFRelease(trust);
        }
        if !good {
            (*share(block)).fail("the server does not show a good certificate for its name", false);
        }
        ((*answer).call)(answer.cast(), good);
    }
}

/// The connection has got further, or it has failed.
unsafe extern "C" fn changed(block: c::Itself, state: c::State, failure: c::Failure) {
    // SAFETY: a failure of the system's or none, and a block of ours, as above.
    let (exchange, why) = unsafe { (&*share(block), why(failure)) };
    match state {
        c::nw_connection_state_ready => exchange.note(&|happened| happened.ready = true),
        // "Waiting" is that it has failed, and that the system will try again whenever something changes, for ever.
        c::nw_connection_state_waiting | c::nw_connection_state_failed => exchange.fail(why, true),
        _ => {}
    }
}

/// The question is on its way, or it is not. Then nothing will come, and the system says so where that is waited for.
unsafe extern "C" fn sent(block: c::Itself, failure: c::Failure) {
    if !failure.is_null() {
        // SAFETY: as above.
        let (exchange, why) = unsafe { (&*share(block), why(failure)) };
        exchange.fail(why, false);
    }
}

/// Something has come, or nothing more will.
unsafe extern "C" fn received(block: c::Itself, data: c::Data, _: c::Context, last: bool, failure: c::Failure) {
    let (mut bytes, mut count) = (null(), 0);
    // SAFETY: as above. The bytes stay where they are until the map is given back.
    unsafe {
        let map = if data.is_null() { null_mut() } else { c::dispatch_data_create_map(data, &mut bytes, &mut count) };
        let bytes = if count == 0 { &[] } else { core::slice::from_raw_parts(bytes.cast::<u8>(), count) };
        let exchange = &*share(block);
        exchange.note(&|happened| {
            // (It is never more than was asked for.)
            let left = happened.most - happened.came.len();
            happened.came.extend_from_slice(&bytes[..count.min(left)]);
            happened.over |= last && failure.is_null();
        });
        if !failure.is_null() {
            exchange.fail(why(failure), true);
        }
        if !map.is_null() {
            c::dispatch_release(map);
        }
    }
}

/// What the system says of a failure, in our words.
///
/// # Safety
/// It is one of the system's, or none.
#[inline(never)]
unsafe fn why(failure: c::Failure) -> &'static str {
    if failure.is_null() {
        return "the connection has failed";
    }
    // SAFETY: as said above.
    let (domain, code) = unsafe { (c::nw_error_get_error_domain(failure), c::nw_error_get_error_code(failure)) };
    match (domain, code) {
        (c::nw_error_domain_dns, _) => "nobody says where the server is",
        (c::nw_error_domain_posix, c::EPERM | c::EADDRNOTAVAIL | c::ENETDOWN | c::ENETUNREACH | c::EHOSTDOWN | c::EHOSTUNREACH) => {
            "there is no connection"
        }
        (c::nw_error_domain_tls, _) => "there is no way to talk to the server in secret",
        _ => "nobody answers, or the connection was cut",
    }
}
