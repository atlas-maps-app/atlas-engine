//! A question to a server on its way, for the one who asks: how far it has got, as those note it who make the connection, and when
//! it is over, whatever they do. On a Mac the system makes one (`connection.rs`), on Android Java does (`java/connection.rs`).

use crate::thread::{Guard, Shared};
use crate::time::Instant;
use alloc::vec::Vec;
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

/// Why nothing comes of it when nobody wants it to.
pub(crate) const NOT_WANTED: &str = "nobody wants to know any more";

/// So often it is asked whether the answer is still wanted.
const LOOKS: Duration = Duration::from_millis(100);

/// How far a question has got.
pub(crate) struct Happened {
    /// The server is the one that it should be, and what is said to it is secret.
    pub ready: bool,
    /// Nothing more will come.
    pub over: bool,
    /// The first thing that went wrong.
    pub wrong: Option<&'static str>,
    /// What has come: no more than there is room for from the beginning.
    came: Vec<u8>,
    most: usize,
}

impl Happened {
    pub fn nothing(most: usize) -> Self {
        Self { ready: false, over: false, wrong: None, came: Vec::with_capacity(most), most }
    }

    /// Something has come. (It is never more than was asked for.) Says how much more there is room for.
    pub fn take(&mut self, bytes: &[u8]) -> usize {
        let left = self.most - self.came.len();
        self.came.extend_from_slice(&bytes[..bytes.len().min(left)]);
        self.most - self.came.len()
    }

    fn why(&self) -> &'static str {
        self.wrong.unwrap_or("the connection has failed")
    }
}

/// Has the question sent when there is a server that may have it, by `send`, and puts into `room` what comes back, up to the end of
/// the connection or of the room. Says how many bytes that are. `more` asks for what comes next, up to so many bytes.
///
/// All of it together takes no longer than `limit` from `begin` on, and ends soon after `wanted` says no.
pub(crate) fn wait_for_the_answer(
    known: &Shared<Happened>,
    room: &mut [u8],
    (begin, limit): (Instant, Duration),
    wanted: &dyn Fn() -> bool,
    send: &dyn Fn(),
    more: &dyn Fn(usize),
) -> Result<usize, NoAnswer> {
    // Sleeps until something is so, or nothing more will come, but not for ever.
    let wait = |so: &dyn Fn(&Happened) -> bool| -> Result<Guard<'_, Happened>, &'static str> {
        loop {
            // (Before each look, so that nobody goes on who is not wanted any more, also if all is there at the first one.)
            if !wanted() {
                return Err(NOT_WANTED);
            }
            let mut happened = known.lock();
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
    send();
    let mut there = 0;
    // (What was looked at last stays locked until it is copied. More may come at any time, also after the end: after a reset the
    // system hands over what it still had.)
    let happened = loop {
        more(room.len() - there);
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
