//! How active the aurora is, out of an answer that somebody has fetched and named (`--kp`).

use crate::Args;
use alloc::format;
use alloc::string::{String, ToString};
use atlas_frame::Features;
use atlas_gate::ask::Source;
use atlas_sys::Path;

/// Puts the number of the file in the place of the one that was given or is usual, if a file was named
/// and an aurora is wanted. It is the one of the moment that is shown.
pub fn give(args: &mut Args) -> Result<(), String> {
    let Some(file) = args.kp_file.as_ref().filter(|_| args.features.contains(Features::AURORA)) else { return Ok(()) };
    let about = Source::Kp.about();
    let wrong = |why: String| format!("{file}: {why}");
    let answer = atlas_sys::read_file(&Path::from(file), about.most).map_err(|e| wrong(e.to_string()))?;
    let index = atlas_gate::kp_index(&answer).map_err(|e| wrong(e.to_string()))?;
    let moment = args.time.unwrap_or_else(crate::now) as i64;
    let Some(kp) = index.at(moment) else {
        let Some(last) = index.last() else { return Err(wrong("there is no number in it".to_string())) };
        let far = if moment < last.begins { "after" } else { "before" };
        let hours = (moment.abs_diff(last.begins) / 3600) as usize;
        return Err(wrong(format!("there is no number for this moment in it, the last one begins {hours} h {far} it")));
    };
    args.kp = kp.value();
    // (It is less than nine hours old. So the time of day says which day it was.)
    let hour = (kp.begins.rem_euclid(86_400) / 3600) as usize;
    args.kp_from = Some(format!("{:.2}, for the three hours from {hour:02}:00 UTC on ({})", kp.value(), about.credit));
    Ok(())
}
