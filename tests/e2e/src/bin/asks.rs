//! `asks TIMES SECONDS WANTED ROOM`: asks as the program does, by the connection that it has, and says what came of it. For
//! tests, behind their fence (`near.rs`). **Without the fence it asks nobody.**
//!
//! WANTED is for how many milliseconds somebody wants to know, and ROOM how many bytes there is room for. With the feature `internet`
//! it can ask by a Java, as the program does on a phone (`near::java`).
#![forbid(unsafe_code)]

use atlas_gate::ask::Ask;
use atlas_live::{Https, Nothing, Wire};
use std::process::ExitCode;
use std::time::Instant;

fn main() -> ExitCode {
    if !e2e::near::is_fenced() {
        eprintln!("asks: this is not behind the fence, so nobody is asked");
        return ExitCode::FAILURE;
    }
    #[cfg(feature = "internet")]
    if let Some(java) = e2e::near::java() {
        // (A thread of its own, as in the program, which Java has not seen before. What it is called Java hears from the program.)
        let wire = Https { java: Some(java), ..Https::default() };
        let asks = std::thread::Builder::new().name("atlas-live".into()).spawn(move || ask(wire));
        let is_done = asks.expect("a thread").join().is_ok();
        atlas_sys::java::leave(if is_done { 0 } else { 1 });
    }
    ask(Https::default());
    ExitCode::SUCCESS
}

fn ask(mut wire: Https) {
    let mut numbers = std::env::args().skip(1).map(|a| a.parse::<u64>().expect("a number"));
    let mut next = || numbers.next().expect("TIMES SECONDS WANTED ROOM");
    let (times, seconds, wanted, room) = (next(), next(), next(), next());
    for n in 0..times {
        // (So that what is left of the one before could be gone.)
        std::thread::sleep(std::time::Duration::from_millis(if n == 0 { 0 } else { 300 }));
        // (Tests that look at how long it took run alone: `xtask/src/beside.rs`.)
        let (begin, mut room) = (Instant::now(), vec![0xAA; room as usize]);
        let since = || Instant::now().duration_since(begin).as_millis();
        let ask = Ask::kp(e2e::near::MOMENT).expect("a day of the list");
        let came = wire.carry(ask, &mut room, seconds as u32, &|| since() < u128::from(wanted));
        let took = since();
        match came {
            Ok(length) => {
                assert!(room[length..].iter().all(|byte| *byte == 0xAA), "it wrote behind the end of what came");
                let bytes: String = room[..length].iter().map(|byte| format!("{byte:02x}")).collect();
                println!("{took} came {bytes}");
            }
            Err(Nothing::Unsent(why)) => println!("{took} unsent {why}"),
            Err(Nothing::Unanswered(why)) => println!("{took} unanswered {why}"),
        }
    }
}
