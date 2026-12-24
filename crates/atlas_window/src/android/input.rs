//! Fingers and keys, from the system's queue to the program's.

use super::*;

/// Takes what is in the queue. The looper of the main thread calls this when there is something.
///
/// # Safety
/// `data` is the `Activity` whose queue this was attached to. It is on the main thread.
pub unsafe extern "C" fn on_input(_: c_int, _: c_int, data: *mut c_void) -> c_int {
    // SAFETY: per the contract above; it outlives its queue.
    let mine = unsafe { &*(data as *const Activity) };
    let queue = mine.queue.get();
    let mut event = null_mut();
    // SAFETY: the queue is there: it is detached before it goes, on this thread. Each event is
    // looked at between when it is taken and when it is given back, and given back once; one that
    // went to the keyboard on the screen first is not looked at.
    unsafe {
        while AInputQueue_getEvent(queue, &mut event) >= 0 {
            if AInputQueue_preDispatchEvent(queue, event) != 0 {
                continue;
            }
            let taken = match AInputEvent_getType(event) {
                AINPUT_EVENT_TYPE_KEY => take_key(&mine.shared, event),
                AINPUT_EVENT_TYPE_MOTION => take_motion(&mine.shared, event),
                _ => false,
            };
            AInputQueue_finishEvent(queue, event, c_int::from(taken));
        }
    }
    1 // go on calling
}

/// A key. What the program has no use for is left to the system: for the back key, or the gesture
/// that stands for it, that means that the program goes to the background or ends; volume keys
/// change the volume.
///
/// # Safety
/// `event` is the event of a key.
unsafe fn take_key(shared: &Shared, event: *const AInputEvent) -> bool {
    // SAFETY: per the contract above.
    let (code, action, repeats) = unsafe { (AKeyEvent_getKeyCode(event), AKeyEvent_getAction(event), AKeyEvent_getRepeatCount(event)) };
    let Some(key) = key_from_code(code) else { return false };
    match action {
        AKEY_EVENT_ACTION_DOWN if repeats == 0 => shared.tell(|state| state.push(Event::Key { key, down: true })),
        AKEY_EVENT_ACTION_UP => shared.tell(|state| state.push(Event::Key { key, down: false })),
        _ => {}
    }
    true
}

/// Fingers, a pen, or a mouse whose button is down.
///
/// # Safety
/// `event` is the event of something that moves.
unsafe fn take_motion(shared: &Shared, event: *const AInputEvent) -> bool {
    // SAFETY: per the contract above.
    let (source, action, count) =
        unsafe { (AInputEvent_getSource(event), AMotionEvent_getAction(event), AMotionEvent_getPointerCount(event)) };
    // What a stick or a wheel does is no place on the screen.
    if source & AINPUT_SOURCE_CLASS_POINTER == 0 {
        return false;
    }
    let one = (action >> AMOTION_EVENT_ACTION_POINTER_INDEX_SHIFT & 0xff) as usize;
    let (phase, which) = match action & AMOTION_EVENT_ACTION_MASK {
        AMOTION_EVENT_ACTION_DOWN => (Phase::Down, 0..1),
        AMOTION_EVENT_ACTION_POINTER_DOWN => (Phase::Down, one..one + 1),
        AMOTION_EVENT_ACTION_MOVE => (Phase::Moved, 0..count),
        AMOTION_EVENT_ACTION_POINTER_UP => (Phase::Up, one..one + 1),
        AMOTION_EVENT_ACTION_UP => (Phase::Up, 0..1),
        AMOTION_EVENT_ACTION_CANCEL => (Phase::Cancelled, 0..count),
        _ => return false,
    };
    shared.tell(|state| {
        for k in which.filter(|k| *k < count) {
            // SAFETY: per the contract above, and there is a finger of this index.
            let (finger, x, y, time) = unsafe {
                (
                    AMotionEvent_getPointerId(event, k),
                    AMotionEvent_getX(event, k),
                    AMotionEvent_getY(event, k),
                    AMotionEvent_getEventTime(event),
                )
            };
            state.push(Event::Touch(Touched(Touch {
                finger: finger as u32,
                phase,
                x: f64::from(x) / shared.density,
                y: f64::from(y) / shared.density,
                time: time as f64 * 1.0e-9,
            })));
        }
    });
    true
}

/// Which key has which code. (`AKEYCODE_DEL` is what a keyboard calls backspace.)
#[rustfmt::skip]
const KEY_CODES: [(i32, Key); 56] = [
    (AKEYCODE_A, Key::A), (AKEYCODE_B, Key::B), (AKEYCODE_C, Key::C), (AKEYCODE_D, Key::D), (AKEYCODE_E, Key::E),
    (AKEYCODE_F, Key::F), (AKEYCODE_G, Key::G), (AKEYCODE_H, Key::H), (AKEYCODE_I, Key::I), (AKEYCODE_J, Key::J),
    (AKEYCODE_K, Key::K), (AKEYCODE_L, Key::L), (AKEYCODE_M, Key::M), (AKEYCODE_N, Key::N), (AKEYCODE_O, Key::O),
    (AKEYCODE_P, Key::P), (AKEYCODE_Q, Key::Q), (AKEYCODE_R, Key::R), (AKEYCODE_S, Key::S), (AKEYCODE_T, Key::T),
    (AKEYCODE_U, Key::U), (AKEYCODE_V, Key::V), (AKEYCODE_W, Key::W), (AKEYCODE_X, Key::X), (AKEYCODE_Y, Key::Y),
    (AKEYCODE_Z, Key::Z),
    (AKEYCODE_0, Key::Digit0), (AKEYCODE_1, Key::Digit1), (AKEYCODE_2, Key::Digit2), (AKEYCODE_3, Key::Digit3),
    (AKEYCODE_4, Key::Digit4), (AKEYCODE_5, Key::Digit5), (AKEYCODE_6, Key::Digit6), (AKEYCODE_7, Key::Digit7),
    (AKEYCODE_8, Key::Digit8), (AKEYCODE_9, Key::Digit9),
    (AKEYCODE_DPAD_LEFT, Key::Left), (AKEYCODE_DPAD_RIGHT, Key::Right), (AKEYCODE_DPAD_UP, Key::Up), (AKEYCODE_DPAD_DOWN, Key::Down),
    (AKEYCODE_PAGE_UP, Key::PageUp), (AKEYCODE_PAGE_DOWN, Key::PageDown), (AKEYCODE_MOVE_HOME, Key::Home), (AKEYCODE_MOVE_END, Key::End),
    (AKEYCODE_SPACE, Key::Space), (AKEYCODE_ENTER, Key::Return), (AKEYCODE_TAB, Key::Tab), (AKEYCODE_DEL, Key::Backspace),
    (AKEYCODE_ESCAPE, Key::Escape), (AKEYCODE_SHIFT_LEFT, Key::Shift), (AKEYCODE_CTRL_LEFT, Key::Control), (AKEYCODE_ALT_LEFT, Key::Option),
    (AKEYCODE_COMMA, Key::Comma), (AKEYCODE_PERIOD, Key::Period), (AKEYCODE_MINUS, Key::Minus), (AKEYCODE_EQUALS, Key::Equal),
];

fn key_from_code(code: i32) -> Option<Key> {
    KEY_CODES.iter().find(|(c, _)| *c == code).map(|(_, key)| *key)
}

/// The code of a key, for who plays the system.
#[cfg(feature = "stand-in")]
pub fn code_from_key(key: Key) -> i32 {
    KEY_CODES.iter().find(|(_, k)| *k == key).map(|(code, _)| *code).expect("every key has a code")
}
