//! A panel of characters over the picture (docs/parts/panel.md) on a display that is turned, as Android has them: every dot of it is
//! where it was asked for, in every pass that a frame can have. (`turned.rs` says how a display is played. A process that plays
//! one can have no other, so this is a file of its own.)
//!
//! Only with the feature: `cargo test -p e2e --features debug --test debug_panel_turned`.
#![forbid(unsafe_code)]

use atlas_engine::surface::Turn;
use atlas_engine::vulkan_trace::android::{self, Window};
use atlas_engine::{Engine, EngineConfig, SurfaceSource};
use atlas_frame::OutputMode;
use e2e::panel::{PASSES, frame_of, give, judge, mixed, numbers};
use e2e::{Rng, gpu_lock};
use std::sync::atomic::{AtomicU32, Ordering};

/// Every pixel is what has to be there, over all that a picture can have, in every pass that there is and on a display that
/// is turned in any way: every letter, in every colour, on a ground that hides any part of what is behind it. What has no
/// character shows the picture as if there were no panel.
#[test]
fn e2e_every_dot_of_a_panel_is_where_it_was_asked_for() {
    let _gpu = gpu_lock();
    static WINDOW: AtomicU32 = AtomicU32::new(0);
    let size = (400, 370);
    android::enter(
        |_| Some(Window { width: 400, height: 370, turns: WINDOW.load(Ordering::Relaxed) }),
        &e2e::vulkan_library().expect("a Vulkan driver"),
    );
    let mut rng = Rng(0x7061_6e65);
    for turn in [Turn::None, Turn::Quarter, Turn::Half, Turn::ThreeQuarters] {
        WINDOW.store(turn as u32, Ordering::Relaxed);
        let surface = Some(SurfaceSource::played(1));
        let config = EngineConfig { width: 0, height: 0, output: OutputMode::SdrSrgb, vulkan_library: None, surface, vsync: true };
        let mut eng = Engine::new(&config).expect("an engine");
        give(&mut eng);
        eng.set_panel(true).unwrap();
        assert_eq!((eng.size(), eng.turn()), (size, turn));
        for (what, features, deep) in PASSES {
            let mut frame = frame_of(size, turn, (features, deep), OutputMode::SdrSrgb);
            let below = {
                assert!(eng.capture_next_frame());
                assert_eq!(eng.render(&frame).unwrap().presents, 1);
                numbers(&eng).0
            };
            let at = [rng.next_u64() as u32 % 16, rng.next_u64() as u32 % 18];
            frame.panel = mixed(&mut rng, at, 2);
            assert!(eng.capture_next_frame());
            assert_eq!(eng.render(&frame).unwrap().presents, 1);
            let changed = judge(what, &eng, &below, &frame.panel);
            assert!(changed > 60_000, "{what}, {turn:?}: only {changed} pixels are others, which would hide a mistake");
        }
    }
}
