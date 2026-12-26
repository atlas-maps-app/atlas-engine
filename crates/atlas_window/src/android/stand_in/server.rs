//! Plays what is behind Java's connections: one server, as a test describes it, and what becomes of whoever wants to talk to it.
//! What waits on a phone waits here as well, until somebody closes it or its time is over.
//!
//! It does what one would not expect of Android where Android does (docs/parts/ask.md has the links): a good certificate is good
//! for every name unless somebody asks for more. And it does not let anybody close what another thread still uses, for that is where
//! Android and other Javas differ.

use super::java::{Answer, Given, Object, Wrong, fault};
use super::*;
use std::sync::atomic::AtomicBool;
use std::thread::{self, ThreadId};

/// Who is there when a program asks Java for a connection. (If a [`Model`] has none, nobody knows any name.)
#[derive(Clone)]
pub struct Server {
    /// What there is at each of the addresses that its name has.
    pub places: Vec<Place>,
    /// For as long as this is so nobody says which these are. Java knows no limit for that.
    pub search: Arc<AtomicBool>,
    pub shows: Shows,
    /// For as long as this is so it does not show that. And once it has, for as long nobody gets to close the connection.
    pub holds: Arc<AtomicBool>,
    /// What it says to what it has heard, and what comes after that.
    pub says: Says,
    /// So many bytes come at a time at most.
    pub piece: usize,
}

pub type Says = Arc<dyn Fn(&[u8]) -> (Vec<u8>, Then) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The server.
    Answers,
    /// Nobody, and that is said.
    Refuses,
    /// Nobody, and nothing is said.
    Silent,
}

/// What a server shows of itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    /// A good certificate for its name.
    Right,
    /// One that is good, for another name.
    OtherName,
    /// One that is not good.
    Bad,
    /// It speaks TLS 1.1 and nothing newer.
    TooOld,
    /// Nothing. It has taken the connection, and that is all.
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// It says that this was all.
    Ends,
    /// The connection is cut.
    Cut,
    /// It says nothing more.
    Waits,
}

/// A connection, as far as it got.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Talk {
    /// To which of the server's addresses, and to which port.
    pub place: Option<usize>,
    pub port: i32,
    /// Whom the server was told that it is asked for.
    pub host: Option<String>,
    /// The versions that the program was ready to speak.
    pub versions: Vec<String>,
    /// It knows who the server is, and what is said is secret.
    pub is_secret: bool,
    /// What the server has heard after that.
    pub heard: Vec<u8>,
    pub is_closed: bool,
}

/// What there is of a connection in Java: a socket, and one that is on top of it.
#[derive(Default)]
pub(super) struct Line {
    talk: Talk,
    checks_the_name: bool,
    /// So long may it be silent.
    silence: Option<Duration>,
    /// Somebody has begun to use the one on top, and which thread waits in it.
    is_used: bool,
    waits: Option<ThreadId>,
    /// Nothing more is to be heard.
    is_deaf: bool,
    /// What the server says, how much of it was read, and what comes then.
    answer: Option<(Vec<u8>, usize, Then)>,
}

/// What a connection is to be like.
#[derive(Clone, Default)]
pub(super) struct Demands {
    whose_name: Option<String>,
    versions: Vec<String>,
}

#[derive(Default)]
pub(super) struct Servers {
    pub one: Option<Server>,
    lines: Vec<Arc<Mutex<Line>>>,
    /// The phone is about to go. Whoever still waits for something does not get it.
    pub ends: bool,
}

fn of<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn throws<T>(class: &'static str, words: &str) -> Result<T, Wrong> {
    Err(Wrong::Throws((class, words.into())))
}

fn thing(object: Object) -> Result<Answer, Wrong> {
    Ok(Answer::Thing(Some(object)))
}

/// How the words begin of what was thrown because of a certificate.
const CERTIFICATE: &str = "CertificateException: ";

/// The cause of what was thrown, if it had one.
pub(super) fn cause(words: &str) -> Option<Object> {
    words.strip_prefix(CERTIFICATE).map(|words| Object::Thrown("java/security/cert/CertificateException", words.into()))
}

/// What something is as well that was thrown.
pub(super) fn is_as_well(thrown: &str) -> &'static [&'static str] {
    match thrown {
        "java/net/UnknownHostException" | "java/net/SocketException" => &["java/io/IOException"],
        "java/net/ConnectException" => &["java/net/SocketException", "java/io/IOException"],
        "java/net/SocketTimeoutException" => &["java/io/InterruptedIOException", "java/io/IOException"],
        "javax/net/ssl/SSLHandshakeException" => &["javax/net/ssl/SSLException", "java/io/IOException"],
        _ => &[],
    }
}

impl Servers {
    /// Connections that nobody has closed.
    pub fn open(&self) -> usize {
        self.lines.iter().filter(|line| !of(line).talk.is_closed).count()
    }

    pub fn talks(&self) -> Vec<Talk> {
        self.lines.iter().map(|line| of(line).talk.clone()).collect()
    }

    /// What the methods do that have to do with a connection. `waited`: for so long this one has not come back.
    pub fn does(&mut self, on: &Object, name: &str, given: &[Given], waited: Duration) -> Option<Result<Answer, Wrong>> {
        use Given::{Number, Thing, YesNo};
        Some(match (name, on, given) {
            ("getAllByName", _, [Thing(Some(Object::Text(_)))]) => match &self.one {
                _ if self.ends => throws("java/net/UnknownHostException", "the phone goes"),
                Some(server) if server.search.load(Ordering::SeqCst) => Err(Wrong::NotYet),
                Some(Server { places, .. }) if !places.is_empty() => {
                    let all = (0..places.len()).map(|n| Some(Object::Address(n))).collect();
                    thing(Object::Things("java/net/InetAddress", Arc::new(Mutex::new(all))))
                }
                _ => throws("java/net/UnknownHostException", "No address associated with hostname"),
            },
            ("NO_PROXY", ..) => thing(Object::Straight),
            // (There is one that takes nothing. It goes by whatever proxy the phone has.)
            ("<init>", _, [Thing(Some(Object::Straight))]) => {
                let line = Arc::new(Mutex::new(Line::default()));
                self.lines.push(line.clone());
                thing(Object::Socket(line))
            }
            ("<init>", _, [Thing(Some(Object::Address(place))), Number(port)]) => thing(Object::Door(*place, *port)),
            ("connect", Object::Socket(line), [Thing(Some(Object::Door(place, port))), Number(limit)]) => {
                let mut line = of(line);
                if *limit <= 0 {
                    return Some(fault("it would wait for ever"));
                }
                (line.talk.place, line.talk.port) = (Some(*place), *port);
                match self.one.as_ref().and_then(|server| server.places.get(*place)) {
                    _ if line.talk.is_closed || self.ends => throws("java/net/SocketException", "Socket closed"),
                    Some(Place::Answers) => Ok(Answer::Nothing),
                    Some(Place::Silent) if waited < Duration::from_millis(*limit as u64) => Err(Wrong::NotYet),
                    Some(Place::Silent) => throws("java/net/SocketTimeoutException", "failed to connect"),
                    _ => throws("java/net/ConnectException", "failed to connect: ECONNREFUSED (Connection refused)"),
                }
            }

            ("getInstance", _, [Thing(Some(Object::Text(version)))]) if version == "TLS" => thing(Object::Context(Arc::default())),
            ("init", Object::Context(is_ready), [Thing(None), Thing(None), Thing(None)]) => {
                *of(is_ready) = true;
                Ok(Answer::Nothing)
            }
            ("getSocketFactory", Object::Context(is_ready), []) => {
                if *of(is_ready) {
                    thing(Object::Factory)
                } else {
                    throws("java/lang/IllegalStateException", "SSLContext is not initialized.")
                }
            }
            (
                "createSocket",
                Object::Factory,
                [Thing(Some(Object::Socket(line))), Thing(Some(Object::Text(host))), Number(port), YesNo(closes_both)],
            ) => {
                let mut there = of(line);
                if there.talk.is_closed || there.talk.place.is_none() {
                    return Some(throws("java/net/SocketException", "Socket is not connected."));
                }
                if there.talk.port != *port || !closes_both {
                    return Some(fault("another port, or nobody will close what is below"));
                }
                there.talk.host = Some(host.clone());
                thing(Object::Secret(line.clone()))
            }
            ("getSSLParameters", Object::Secret(_), []) => {
                // (As the oldest Android has it that this program is for.)
                let versions = ["TLSv1", "TLSv1.1", "TLSv1.2", "TLSv1.3"].map(String::from).to_vec();
                thing(Object::Demands(Arc::new(Mutex::new(Demands { whose_name: None, versions }))))
            }
            ("setEndpointIdentificationAlgorithm", Object::Demands(demands), [Thing(Some(Object::Text(how)))]) => {
                of(demands).whose_name = Some(how.clone());
                Ok(Answer::Nothing)
            }
            ("setProtocols", Object::Demands(demands), [Thing(Some(Object::Things(_, all)))]) => {
                let all: Option<Vec<String>> =
                    of(all).iter().map(|one| if let Some(Object::Text(text)) = one { Some(text.clone()) } else { None }).collect();
                let Some(all) = all else { return Some(throws("java/lang/IllegalArgumentException", "protocols contains null")) };
                of(demands).versions = all;
                Ok(Answer::Nothing)
            }
            ("setSSLParameters", Object::Secret(line), [Thing(Some(Object::Demands(demands)))]) => {
                let (mut line, demands) = (of(line), of(demands).clone());
                line.checks_the_name = demands.whose_name.as_deref() == Some("HTTPS");
                line.talk.versions = demands.versions;
                Ok(Answer::Nothing)
            }
            ("setSoTimeout", Object::Secret(line), [Number(limit)]) => {
                if *limit <= 0 {
                    return Some(fault("it would wait for ever"));
                }
                let mut line = of(line);
                if line.talk.is_closed {
                    return Some(throws("java/net/SocketException", "Socket closed"));
                }
                line.silence = Some(Duration::from_millis(*limit as u64));
                Ok(Answer::Nothing)
            }
            ("shutdownInput", Object::Socket(line), []) => {
                let mut line = of(line);
                match line.talk.place {
                    _ if line.talk.is_closed => throws("java/net/SocketException", "Socket is closed"),
                    None => throws("java/net/SocketException", "Socket is not connected"),
                    Some(_) => {
                        line.is_deaf = true;
                        Ok(Answer::Nothing)
                    }
                }
            }
            ("startHandshake", Object::Secret(line), []) => self.shakes_hands(&mut of(line), waited),
            ("getOutputStream", Object::Secret(line), []) => thing(Object::To(line.clone())),
            ("getInputStream", Object::Secret(line), []) => thing(Object::From(line.clone())),
            ("write", Object::To(line), [Thing(Some(Object::Bytes(bytes)))]) => {
                let (mut line, server) = (of(line), self.one.as_ref()?);
                if line.talk.is_closed {
                    return Some(throws("java/net/SocketException", "Socket closed"));
                }
                if !line.talk.is_secret {
                    return Some(fault("the question goes out before anybody knows who hears it"));
                }
                line.talk.heard.extend_from_slice(&of(bytes));
                let (says, then) = (server.says)(&line.talk.heard);
                line.answer = Some((says, 0, then));
                Ok(Answer::Nothing)
            }
            ("read", Object::From(line), [Thing(Some(Object::Bytes(into))), Number(from), Number(most)]) => {
                self.reads(&mut of(line), &mut of(into), (*from as usize, *most as usize), waited)
            }

            ("close", Object::Secret(line), []) => {
                let mut line = of(line);
                if line.waits.is_some_and(|thread| thread != thread::current().id()) {
                    return Some(fault("another thread is in there, and nobody has promised how long this takes"));
                }
                if line.talk.is_secret && !self.ends && self.holds() {
                    return Some(Err(Wrong::NotYet));
                }
                line.talk.is_closed = true;
                Ok(Answer::Nothing)
            }
            ("close", Object::Socket(line), []) => {
                let mut line = of(line);
                line.talk.is_closed = true;
                if line.is_used {
                    return Some(fault("its number is free now, and what is on top of it may still write to it"));
                }
                Ok(Answer::Nothing)
            }
            _ => return None,
        })
    }

    /// What nobody has any more and nobody has closed.
    pub fn tidy_up(&mut self) {
        self.lines.retain(|line| of(line).talk.is_closed || Arc::strong_count(line) > 1);
    }

    fn holds(&self) -> bool {
        self.one.as_ref().is_some_and(|server| server.holds.load(Ordering::SeqCst))
    }

    /// Whoever is in a connection of this kind waits there for what the server says next.
    fn waits(&self, line: &mut Line, waited: Duration) -> Result<Answer, Wrong> {
        let is_patient = !self.ends && line.silence.is_none_or(|silence| waited < silence);
        line.waits = is_patient.then(|| thread::current().id());
        if is_patient { Err(Wrong::NotYet) } else { throws("java/net/SocketTimeoutException", "Read timed out") }
    }

    fn shakes_hands(&self, line: &mut Line, waited: Duration) -> Result<Answer, Wrong> {
        line.is_used = true;
        let handshake = "javax/net/ssl/SSLHandshakeException";
        let speaks = |version: &str| line.talk.versions.iter().any(|speaks| speaks == version);
        let good = match self.one.as_ref().map_or(Shows::Nothing, |server| server.shows) {
            _ if line.talk.is_closed => return throws("java/net/SocketException", "Socket is closed"),
            _ if line.is_deaf => {
                line.waits = None;
                return throws(handshake, "Connection closed by peer");
            }
            Shows::Nothing => return self.waits(line, waited),
            _ if self.holds() => return self.waits(line, waited),
            Shows::TooOld if !speaks("TLSv1.1") => return throws(handshake, "Failure in SSL library: TLSV1_ALERT_PROTOCOL_VERSION"),
            Shows::Bad => false,
            Shows::OtherName => !line.checks_the_name,
            Shows::Right | Shows::TooOld => true,
        };
        if !good {
            return throws(handshake, &format!("{CERTIFICATE}it is not good, or for somebody else"));
        }
        (line.talk.is_secret, line.waits) = (true, None);
        Ok(Answer::Nothing)
    }

    fn reads(&self, line: &mut Line, into: &mut [u8], (from, most): (usize, usize), waited: Duration) -> Result<Answer, Wrong> {
        if line.talk.is_closed {
            return throws("java/net/SocketException", "Socket closed");
        }
        let Some(into) = into.get_mut(from..from + most) else {
            return throws("java/lang/ArrayIndexOutOfBoundsException", "there is no room for so much");
        };
        line.waits = None;
        let piece = self.one.as_ref().map_or(0, |server| server.piece);
        match &mut line.answer {
            Some((says, read, _)) if *read < says.len() => {
                let count = (says.len() - *read).min(into.len()).min(piece);
                into[..count].copy_from_slice(&says[*read..][..count]);
                *read += count;
                Ok(Answer::Number(count as i32))
            }
            Some((_, _, Then::Ends)) => Ok(Answer::Number(-1)),
            _ if line.is_deaf => Ok(Answer::Number(-1)),
            Some((_, _, Then::Cut)) => throws("java/net/SocketException", "Connection reset"),
            Some((_, _, Then::Waits)) | None => self.waits(line, waited),
        }
    }
}
