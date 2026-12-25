//! Android ends a program when it needs its memory, or when something changes that it cannot go on
//! with, and starts it again when people come back. For them it has never been away: the flight goes
//! on where it was.
//!
//! What is kept is what the flight itself changes, which `atlas_gate::Flight` lists. The options are
//! not among it. They are there again; and if they are others than before, somebody wants to see
//! something else, and nothing of what was kept is found (`atlas_window`).

use super::App;
use crate::{Args, complain, say};
use alloc::string::ToString;
use atlas_camera::Camera;
use atlas_frame::Features;
use atlas_gate::{Flight, flight};
use atlas_globe::MAX_TIER;
use atlas_window::Window;

/// The parts that there are, a bit each, up to the newest one.
const PARTS: u32 = 2 * Features::GROUND.0 - 1;

/// Where the flight begins, and with which camera: where the options say, or where it was when the
/// system ended the program.
pub fn start(window: &Window, args: &Args) -> (Flight, Camera) {
    let mut camera = args.camera();
    let (exposure, tier) = (args.exposure_given.then_some(args.exposure), args.tier_given.then_some(args.tier.min(MAX_TIER)));
    let mut begins = Flight { pos: camera.pos, orient: camera.orient, moved: 0.0, exposure, parts: args.features.0, tier };
    if let Some(kept) = window.kept() {
        match flight(&kept, PARTS, MAX_TIER + 1) {
            #[cfg_attr(not(feature = "debug"), allow(unused_mut))]
            Ok(mut there) => {
                say(format_args!("goes on where it was"));
                // (It may be another package now, with other ground in it: `crate::ground::or_that_of_the_package`.)
                #[cfg(feature = "debug")]
                if (there.parts ^ args.features.0) & Features::GROUND.0 != 0 {
                    let of_it = Features::GROUND.0 | Features::LAND.0;
                    there.parts = there.parts & !of_it | args.features.0 & of_it;
                }
                (camera.pos, camera.orient, begins) = (there.pos, there.orient, there);
            }
            Err(why) => complain("begins at its start", &why.to_string()),
        }
    }
    (begins, camera)
}

/// Leaves where the flight is with the window, where the system finds it whenever it likes.
pub fn keep(app: &App) {
    let Camera { pos, orient, .. } = app.camera;
    let (moved, exposure, parts, tier) = (app.moved, app.fixed_exposure, app.wanted.0, app.fixed_tier);
    // (Where somebody has gone to look with the panel it is another time of day only as long as they do.)
    #[cfg(feature = "debug")]
    let moved = moved - app.panel.lent();
    app.window.keep(&Flight { pos, orient, moved, exposure, parts, tier }.bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_args;

    /// Wherever the options take somebody, the flight can go on from there.
    #[test]
    fn goes_on_from_wherever_options_lead() {
        for height in ["-10000", "0", "2", "17000000", "1000000000"] {
            for (lat, lon) in [(-90, 0), (90, 180), (0, -180), (0, 0), (47, 8), (-33, 151)] {
                let place = format!("--window --alt {height} --lat {lat} --lon {lon} --heading 350 --pitch -45 --roll 170");
                for rest in ["", " --exposure 1e-6 --tier 0", " --exposure 1e9 --tier 3 --no-names --no-land", " --ground"] {
                    let args = parse_args((place.clone() + rest).split(' ').map(String::from), false).expect("they are right");
                    let Camera { pos, orient, .. } = args.camera();
                    let (exposure, tier) = (args.exposure_given.then_some(args.exposure), args.tier_given.then_some(args.tier));
                    let there = Flight { pos, orient, moved: 0.0, exposure, parts: args.features.0, tier };
                    assert_eq!(flight(&there.bytes(), PARTS, MAX_TIER + 1), Ok(there), "{place}{rest}");
                }
            }
        }
    }

    /// A part that is newer than what this file knows would make every flight begin anew.
    #[test]
    fn knows_every_part() {
        // (Buildings are on as soon as somebody says where some are, and the ground is a surface if somebody asks for that. The two
        // do not go together.)
        let parts = |words: &str| parse_args(words.split(' ').map(String::from), false).expect("they are right").features.0;
        let all = parts("--window --aurora 3 --buildings FILE") | parts("--window --ground");
        assert_eq!(all, PARTS, "all of them are on at first, and the newest is the last");
    }
}
