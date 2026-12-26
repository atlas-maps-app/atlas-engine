//! Plays Android for tests: a main thread, whoever calls an activity on it, and the functions of
//! the NDK that the glue uses ([`system`]). So what runs on a phone runs here, call by call.
//!
//! It does what the sources of Android do that docs/parts/android.md links to, and it is strict
//! where a phone would crash, or let a mistake pass for now. Every window, queue, event, asset
//! manager and configuration is an address with nothing behind it, only known here. Using one that is
//! not there, or not any more, is a fault, and a [`Phone`] with a fault ends the test.
//!
//! What it cannot show is in the same document.

pub use super::input::code_from_key;
use super::*;
use crate::ndk::debug::{AThermal_acquireManager, AThermal_registerThermalStatusListener};
use alloc::{format, vec};
use core::sync::atomic::{AtomicUsize, Ordering};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, Once, PoisonError};
use std::thread::JoinHandle;
use std::thread_local;

mod debug;
mod java;
mod server;
pub use debug::{Crash, LIBRARY, Painted, Reader, Report, Sheet, crash, has_room, long_enough, maps};
pub use java::{Exit, Intent, Refusal, SharedFile};
pub use server::{Place, Says, Server, Shows, Talk, Then};

/// From now on the log has what a failure on a program's thread has to say, as
/// `failed` has it say that on a phone.
pub(super) fn tell_of_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |what| {
            // (Other threads have tests to do.)
            if is_here() {
                say_why(what);
            }
            before(what);
        }));
    });
}

/// Does `work`, which may fail.
pub(super) fn which_may_fail(work: impl FnOnce()) -> impl FnOnce() {
    move || drop(std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)))
}

/// What kind of phone it is, and what is on it.
#[derive(Clone)]
pub struct Model {
    /// The API level.
    pub level: i32,
    /// Dots per inch.
    pub dots: i32,
    /// Pictures per second.
    pub refresh_rate: f64,
    /// What `adb shell setprop debug.atlas` was given.
    pub options: String,
    /// What is in the package below `assets/`.
    pub files: Vec<Packed>,
    /// Nobody is there to ask for the refresh rate: `AChoreographer_getInstance` says null, as its
    /// document allows it to.
    pub no_choreographer: bool,
    /// Nor is there any memory, for whoever asks with `malloc`.
    pub no_memory: bool,
    /// The folder that the program has for itself. `None`: there is nothing where the system says that it is.
    pub folder: Option<PathBuf>,
    /// So many bytes may be in that folder when a start has begun its log, or the phone is full. `None`: there is room enough.
    pub room: Option<u64>,
    /// The file that says what is where in the memory of the program.
    pub maps: Option<PathBuf>,
    /// By how many seconds the clocks are ahead of UTC.
    pub ahead: i64,
    /// What reads the log of the system.
    pub reader: Reader,
    /// How the program has ended before, the last time first, as far as Android remembers.
    pub exits: Vec<Exit>,
    /// Where the files are on this machine that a program puts where others see them.
    pub shared: Option<PathBuf>,
    /// How long it takes from its first picture on until a start has gone well, if that is not to be as long as on a real phone.
    pub long_enough: Option<Duration>,
    /// Who is there when the program wants to talk to somebody.
    pub server: Option<Server>,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            level: 34,
            dots: 320,
            refresh_rate: 60.0,
            options: String::new(),
            files: Vec::new(),
            no_choreographer: false,
            no_memory: false,
            folder: None,
            room: None,
            maps: None,
            ahead: 0,
            reader: Reader::default(),
            exits: Vec::new(),
            shared: None,
            long_enough: None,
            server: None,
        }
    }
}

/// A file in the package.
#[derive(Clone)]
pub struct Packed {
    pub name: &'static str,
    pub bytes: Arc<[u8]>,
    /// After so many bytes the system cannot read on, as in a package that was damaged.
    pub breaks_after: Option<usize>,
}

/// A window as people see it: pixels across and down, and how many quarter turns the display is
/// turned from the way it was built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub width: i32,
    pub height: i32,
    pub turns: u32,
}

impl Shape {
    pub fn new(width: i32, height: i32, turns: u32) -> Self {
        Self { width, height, turns }
    }

    /// The same phone, turned by another quarter.
    pub fn turned(self) -> Self {
        Self { width: self.height, height: self.width, turns: (self.turns + 1) % 4 }
    }
}

/// What the system does to an activity, always on the main thread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Start,
    Resume,
    /// What the activity leaves then is what the next one gets ([`Activity::left`]).
    SaveState,
    Pause,
    Stop,
    Focus(bool),
    GiveQueue,
    TakeQueue,
    /// `surfaceCreated`, and the `surfaceChanged` that always follows.
    GiveWindow(Shape),
    /// The window is of another shape from now on. Nobody has been told.
    Shape(Shape),
    /// `surfaceChanged`: tells of what [`Shape`](Self::Shape) has done.
    Changed,
    /// Another window in the place of the one there was, as `surfaceChanged` finds it.
    ReplaceWindow(Shape),
    /// `onGlobalLayout`.
    Layout,
    /// `surfaceRedrawNeeded`.
    Redraw,
    TakeWindow,
    /// Something has changed that the manifest names, and so the activity lives on.
    Configure,
    LowMemory,
    /// `onDestroy`, which takes the window and the queue first if they are still there.
    Destroy,
}

/// Something in an input queue.
#[derive(Clone, Debug)]
pub enum Input {
    Motion {
        source: i32,
        /// What, and in its higher byte the index of the finger that did it.
        action: i32,
        /// Nanoseconds.
        time: i64,
        /// The number of each finger, and where it is in pixels.
        fingers: Vec<(i32, f32, f32)>,
    },
    Key {
        code: i32,
        action: i32,
        repeats: i32,
        /// A keyboard on the screen gets it before the program.
        keyboard_first: bool,
    },
    /// An event of a type that the program does not know.
    Other(i32),
}

/// A touch screen.
pub const SOURCE_TOUCHSCREEN: i32 = 0x1002;
/// A stick or a game pad: what moves is no place.
pub const SOURCE_JOYSTICK: i32 = 0x0100_0010;
/// The key, or the gesture that stands for it, that leaves a program.
pub const KEYCODE_BACK: i32 = 4;

/// The fingers of a hand, and the events that they cause. In each event is where all of them are.
#[derive(Clone, Default)]
pub struct Fingers {
    /// In the order of their numbers, as Android has them.
    down: Vec<(i32, f32, f32)>,
    time: i64,
}

impl Fingers {
    fn event(&self, action: i32, index: usize) -> Input {
        let action = action | (index as i32) << AMOTION_EVENT_ACTION_POINTER_INDEX_SHIFT;
        Input::Motion { source: SOURCE_TOUCHSCREEN, action, time: self.time, fingers: self.down.clone() }
    }

    fn index(&self, finger: i32) -> usize {
        self.down.iter().position(|(f, ..)| *f == finger).expect("this finger is not on the screen")
    }

    /// Lets time pass.
    pub fn after(&mut self, seconds: f64) -> &mut Self {
        self.time += (seconds * 1.0e9) as i64;
        self
    }

    pub fn down(&mut self, finger: i32, x: f32, y: f32) -> Input {
        self.down.push((finger, x, y));
        self.down.sort_by_key(|(f, ..)| *f);
        match self.down.len() {
            1 => self.event(AMOTION_EVENT_ACTION_DOWN, 0),
            _ => self.event(AMOTION_EVENT_ACTION_POINTER_DOWN, self.index(finger)),
        }
    }

    /// Any of them, at once.
    pub fn moved(&mut self, places: &[(i32, f32, f32)]) -> Input {
        for place in places {
            let index = self.index(place.0);
            self.down[index] = *place;
        }
        self.event(AMOTION_EVENT_ACTION_MOVE, 0)
    }

    pub fn up(&mut self, finger: i32) -> Input {
        let index = self.index(finger);
        let event = match self.down.len() {
            1 => self.event(AMOTION_EVENT_ACTION_UP, 0),
            _ => self.event(AMOTION_EVENT_ACTION_POINTER_UP, index),
        };
        self.down.remove(index);
        event
    }

    /// The system takes them for a gesture of its own.
    pub fn cancelled(&mut self) -> Input {
        let event = self.event(AMOTION_EVENT_ACTION_CANCEL, 0);
        self.down.clear();
        event
    }

    /// How many are on the screen.
    pub fn count(&self) -> usize {
        self.down.len()
    }

    /// Whether this one is.
    pub fn is_down(&self, finger: i32) -> bool {
        self.down.iter().any(|(f, ..)| *f == finger)
    }
}

/// What an activity is going through.
#[derive(Clone, Copy, Debug, Default)]
pub struct Life {
    pub started: bool,
    pub resumed: bool,
    pub focus: bool,
    /// Whether it has these, and which.
    pub window: Option<usize>,
    pub queue: Option<usize>,
    /// What the program has asked for its window (`AWINDOW_FLAG_...`).
    pub flags: u32,
    /// The program has asked for its end.
    pub finishing: bool,
    pub gone: bool,
}

struct ActivityState {
    life: Life,
    /// `lastWindowWidth` and `lastWindowHeight`. Android sets them only when it finds another
    /// window in the place of the one there was, and compares with them in all other cases.
    last_size: (i32, i32),
    /// What it has left when it was asked last.
    left: Vec<u8>,
}

struct WindowState {
    shape: Shape,
    references: i32,
    /// Until the call that takes it away has returned.
    given: bool,
    /// For who paints by hand.
    canvas: debug::Canvas,
}

struct QueueState {
    unread: VecDeque<usize>,
    attached: Option<(ALooper_callbackFunc, usize)>,
}

struct EventState {
    input: Input,
    /// Between `getEvent` and `finishEvent`.
    taken: bool,
}

type RefreshRateCallback = (AChoreographer_refreshRateCallback, usize);

#[derive(Default)]
struct Things {
    dots: i32,
    refresh_rate: f64,
    options: String,
    log: Vec<String>,
    /// What of it was said to be an error.
    errors: Vec<String>,
    faults: Vec<String>,
    activities: HashMap<usize, ActivityState>,
    windows: HashMap<usize, WindowState>,
    queues: HashMap<usize, QueueState>,
    events: HashMap<usize, EventState>,
    /// With the dots per inch that each has been filled with.
    configurations: HashMap<usize, i32>,
    /// The asset manager of each activity, with the dots per inch that there were when it was made.
    /// It goes on telling those, whatever becomes of the display: the system changes what the parts of
    /// a program that are written in Java see, and gives them another one.
    assets: HashMap<usize, i32>,
    /// What `malloc` has given and nobody has given back: how many bytes there are at each address.
    memory: HashMap<usize, usize>,
    files: Vec<Packed>,
    /// With how much of each has been read.
    open_files: HashMap<usize, (Packed, usize)>,
    refresh_rate_callbacks: Vec<RefreshRateCallback>,
    /// How many of these have not been told of the refresh rate as it is now.
    refresh_rate_news: bool,
    /// Keys that the program had no use for.
    left_keys: Vec<i32>,
    no_choreographer: bool,
    no_memory: bool,
    /// Seconds for which the phone has slept.
    slept: f64,
    /// What only the debug package asks for.
    debug: debug::Things,
}

struct Android {
    level: i32,
    things: Mutex<Things>,
}

/// The phone that there is.
static HERE: Mutex<Option<Arc<Android>>> = Mutex::new(None);
/// Two at a time would not know whose functions are called.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
/// The last address that anything got, on any phone. A surface that nobody destroys, because a GPU that
/// hangs may be using it, keeps its window: on a real phone nothing else can come to be at that address.
static LAST_ADDRESS: AtomicUsize = AtomicUsize::new(0x1000);
/// How long a call may take before a test gives up. On a phone people are asked after 5 seconds
/// whether to go on waiting; here others may be using the machine.
const TOO_LONG: Duration = Duration::from_secs(30);

thread_local! {
    static IS_MAIN: Cell<bool> = const { Cell::new(false) };
    /// This thread has a phone. It would wait for ever for a second one.
    static HAS_ONE: Cell<bool> = const { Cell::new(false) };
}

/// The window at this address, for as long as anybody may draw into it: until the call that takes
/// it away has returned, and if it is as it was given, for nobody has painted into it by hand. (For whoever
/// plays Vulkan, and has no more than the address.)
pub fn window_at(address: usize) -> Option<Shape> {
    let android = HERE.lock().unwrap_or_else(PoisonError::into_inner).clone()?;
    let things = android.things();
    let window = things.windows.get(&address).filter(|window| window.given && window.canvas.is_untouched());
    window.map(|window| window.shape)
}

/// How many seconds the time of day is ahead of what this machine says, because the phone has slept
/// for so long ([`Phone::sleep`]). For whoever asks for the time in a program on it.
pub fn slept() -> f64 {
    let android = HERE.lock().unwrap_or_else(PoisonError::into_inner).clone();
    android.filter(|_| is_here()).map_or(0.0, |android| android.things().slept)
}

/// An address that nothing else has or had, and with nothing there.
fn new_address() -> usize {
    0x100 + LAST_ADDRESS.fetch_add(0x100, Ordering::Relaxed)
}

fn android() -> Arc<Android> {
    HERE.lock().unwrap_or_else(PoisonError::into_inner).clone().expect("Android is called, but there is no phone")
}

impl Android {
    fn things(&self) -> MutexGuard<'_, Things> {
        self.things.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Things {
    fn fault(&mut self, what: String) {
        self.faults.push(what);
    }

    /// The window at `address`, if it is there for whoever calls `who`.
    fn window(&mut self, who: &str, address: usize) -> Option<&mut WindowState> {
        if !self.windows.contains_key(&address) {
            self.fault(format!("{who}: there is no window at {address:#x} (any more)"));
        }
        self.windows.get_mut(&address)
    }

    fn release(&mut self, address: usize) {
        let Some(window) = self.window("ANativeWindow_release", address) else { return };
        window.references -= 1;
        if window.references == 0 {
            self.windows.remove(&address);
        }
    }

    /// The event at `address`, which the program must have taken and not given back.
    fn event(&mut self, who: &str, address: usize) -> Option<&Input> {
        if self.events.get(&address).is_none_or(|event| !event.taken) {
            self.fault(format!("{who}: the program does not have an event {address:#x}"));
            return None;
        }
        self.events.get(&address).map(|event| &event.input)
    }

    /// What `pick` finds in a motion event.
    fn motion<T: Default>(&mut self, who: &str, address: usize, pick: impl Fn(i32, i64, &[(i32, f32, f32)]) -> Option<T>) -> T {
        let found = match self.event(who, address) {
            Some(Input::Motion { action, time, fingers, .. }) => pick(*action, *time, fingers),
            Some(_) => None,
            None => return T::default(),
        };
        if found.is_none() {
            self.fault(format!("{who}: event {address:#x} has no such thing"));
        }
        found.unwrap_or_default()
    }

    /// The same in the event of a key.
    fn key<T: Default>(&mut self, who: &str, address: usize, pick: impl Fn(i32, i32, i32) -> T) -> T {
        let found = match self.event(who, address) {
            Some(Input::Key { code, action, repeats, .. }) => Some(pick(*code, *action, *repeats)),
            Some(_) => None,
            None => return T::default(),
        };
        if found.is_none() {
            self.fault(format!("{who}: event {address:#x} is not of a key"));
        }
        found.unwrap_or_default()
    }
}

/// The functions that `ndk.rs` declares, under their names and with their types.
///
/// None of them reads or writes at an address that it is given, but for texts, values that are
/// to be filled in, and the activity, which is real.
#[allow(non_snake_case)]
pub mod system {
    pub use super::debug::system::*;
    use super::debug::{acquire_manager, listen_to_heat};
    use super::*;

    /// # Safety
    /// As the real one. So it is for all below.
    pub unsafe extern "C" fn ANativeActivity_finish(activity: *mut ANativeActivity) {
        let android = android();
        let mut things = android.things();
        match things.activities.get_mut(&(activity as usize)) {
            Some(state) if !state.life.gone => state.life.finishing = true,
            _ => things.fault("ANativeActivity_finish: the activity is gone".into()),
        }
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn ANativeActivity_setWindowFlags(activity: *mut ANativeActivity, add: u32, remove: u32) {
        let android = android();
        let mut things = android.things();
        match things.activities.get_mut(&(activity as usize)) {
            Some(state) if !state.life.gone => state.life.flags = state.life.flags & !remove | add,
            _ => things.fault("ANativeActivity_setWindowFlags: the activity is gone".into()),
        }
    }

    const LOOPER: usize = 0x10;
    const CHOREOGRAPHER: usize = 0x20;

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn ALooper_forThread() -> *mut ALooper {
        if IS_MAIN.get() { LOOPER as *mut ALooper } else { null_mut() }
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AInputQueue_attachLooper(
        queue: *mut AInputQueue,
        looper: *mut ALooper,
        ident: c_int,
        callback: Option<ALooper_callbackFunc>,
        data: *mut c_void,
    ) {
        let android = android();
        let mut things = android.things();
        if looper as usize != LOOPER || ident != ALOOPER_POLL_CALLBACK {
            things.fault("AInputQueue_attachLooper: not the looper of the main thread, or not for a callback".into());
        }
        match (things.queues.get_mut(&(queue as usize)), callback) {
            (Some(state), Some(callback)) => state.attached = Some((callback, data as usize)),
            _ => things.fault("AInputQueue_attachLooper: no queue, or no callback".into()),
        }
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AInputQueue_detachLooper(queue: *mut AInputQueue) {
        let android = android();
        let mut things = android.things();
        match things.queues.get_mut(&(queue as usize)) {
            Some(state) if state.attached.is_some() => state.attached = None,
            _ => things.fault("AInputQueue_detachLooper: it is not attached".into()),
        }
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AInputQueue_getEvent(queue: *mut AInputQueue, out: *mut *mut AInputEvent) -> i32 {
        let android = android();
        let mut things = android.things();
        let Some(state) = things.queues.get_mut(&(queue as usize)) else {
            things.fault("AInputQueue_getEvent: there is no such queue".into());
            return -1;
        };
        let Some(address) = state.unread.pop_front() else { return -11 }; // WOULD_BLOCK
        things.events.get_mut(&address).expect("what is in a queue exists").taken = true;
        // SAFETY: per the contract of the real one.
        unsafe { *out = address as *mut AInputEvent };
        0
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AInputQueue_preDispatchEvent(queue: *mut AInputQueue, event: *mut AInputEvent) -> i32 {
        let android = android();
        let mut things = android.things();
        let _ = things.event("AInputQueue_preDispatchEvent", event as usize);
        let Some(state) = things.events.get_mut(&(event as usize)) else { return 0 };
        let Input::Key { keyboard_first: first @ true, .. } = &mut state.input else { return 0 };
        // The keyboard has no use for it either, and so it comes back.
        (*first, state.taken) = (false, false);
        match things.queues.get_mut(&(queue as usize)) {
            Some(state) => state.unread.push_back(event as usize),
            None => things.fault("AInputQueue_preDispatchEvent: there is no such queue".into()),
        }
        1
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AInputQueue_finishEvent(queue: *mut AInputQueue, event: *mut AInputEvent, handled: c_int) {
        let android = android();
        let mut things = android.things();
        if !things.queues.contains_key(&(queue as usize)) {
            things.fault("AInputQueue_finishEvent: there is no such queue".into());
        }
        if let (Some(Input::Key { code, .. }), 0) = (things.event("AInputQueue_finishEvent", event as usize), handled) {
            let code = *code;
            things.left_keys.push(code);
        }
        things.events.remove(&(event as usize));
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AInputEvent_getType(event: *const AInputEvent) -> i32 {
        match android().things().event("AInputEvent_getType", event as usize) {
            Some(Input::Key { .. }) => AINPUT_EVENT_TYPE_KEY,
            Some(Input::Motion { .. }) => AINPUT_EVENT_TYPE_MOTION,
            Some(Input::Other(kind)) => *kind,
            None => 0,
        }
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AInputEvent_getSource(event: *const AInputEvent) -> i32 {
        match android().things().event("AInputEvent_getSource", event as usize) {
            Some(Input::Motion { source, .. }) => *source,
            _ => 0,
        }
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AKeyEvent_getAction(event: *const AInputEvent) -> i32 {
        android().things().key("AKeyEvent_getAction", event as usize, |_, action, _| action)
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AKeyEvent_getKeyCode(event: *const AInputEvent) -> i32 {
        android().things().key("AKeyEvent_getKeyCode", event as usize, |code, _, _| code)
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AKeyEvent_getRepeatCount(event: *const AInputEvent) -> i32 {
        android().things().key("AKeyEvent_getRepeatCount", event as usize, |_, _, repeats| repeats)
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AMotionEvent_getAction(event: *const AInputEvent) -> i32 {
        android().things().motion("AMotionEvent_getAction", event as usize, |action, _, _| Some(action))
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AMotionEvent_getEventTime(event: *const AInputEvent) -> i64 {
        android().things().motion("AMotionEvent_getEventTime", event as usize, |_, time, _| Some(time))
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AMotionEvent_getPointerCount(event: *const AInputEvent) -> usize {
        android().things().motion("AMotionEvent_getPointerCount", event as usize, |_, _, fingers| Some(fingers.len()))
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AMotionEvent_getPointerId(event: *const AInputEvent, index: usize) -> i32 {
        android().things().motion("AMotionEvent_getPointerId", event as usize, |_, _, fingers| fingers.get(index).map(|f| f.0))
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AMotionEvent_getX(event: *const AInputEvent, index: usize) -> f32 {
        android().things().motion("AMotionEvent_getX", event as usize, |_, _, fingers| fingers.get(index).map(|f| f.1))
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AMotionEvent_getY(event: *const AInputEvent, index: usize) -> f32 {
        android().things().motion("AMotionEvent_getY", event as usize, |_, _, fingers| fingers.get(index).map(|f| f.2))
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn ANativeWindow_acquire(window: *mut ANativeWindow) {
        if let Some(window) = android().things().window("ANativeWindow_acquire", window as usize) {
            window.references += 1;
        }
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn ANativeWindow_release(window: *mut ANativeWindow) {
        android().things().release(window as usize);
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn ANativeWindow_getWidth(window: *mut ANativeWindow) -> i32 {
        android().things().window("ANativeWindow_getWidth", window as usize).map_or(-1, |window| window.shape.width)
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn ANativeWindow_getHeight(window: *mut ANativeWindow) -> i32 {
        android().things().window("ANativeWindow_getHeight", window as usize).map_or(-1, |window| window.shape.height)
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AAssetManager_open(files: *mut AAssetManager, name: *const c_char, mode: c_int) -> *mut AAsset {
        let android = android();
        let mut things = android.things();
        if !things.assets.contains_key(&(files as usize)) || mode != AASSET_MODE_STREAMING {
            things.fault("AAssetManager_open: no such files, or not to be read from the beginning to the end".into());
            return null_mut();
        }
        // SAFETY: per the contract of the real one the name ends.
        let name = unsafe { CStr::from_ptr(name) }.to_bytes();
        let Some(file) = things.files.iter().find(|file| file.name.as_bytes() == name).cloned() else { return null_mut() };
        let address = new_address();
        things.open_files.insert(address, (file, 0));
        address as *mut AAsset
    }

    /// Reads less than it is asked for. The real one may, and who asks only once has a part then.
    ///
    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AAsset_read(file: *mut AAsset, into: *mut c_void, most: usize) -> c_int {
        let android = android();
        let mut things = android.things();
        let Some((file, at)) = things.open_files.get_mut(&(file as usize)) else {
            things.fault("AAsset_read: there is no such file (any more)".into());
            return -1;
        };
        let rest = &file.bytes[*at..file.breaks_after.unwrap_or(file.bytes.len())];
        let piece = &rest[..rest.len().min(most).min(60_000)];
        if rest.is_empty() && file.breaks_after.is_some() {
            return -1;
        }
        // SAFETY: per the contract of the real one there is room for `most`.
        unsafe { core::ptr::copy_nonoverlapping(piece.as_ptr(), into as *mut u8, piece.len()) };
        *at += piece.len();
        piece.len() as c_int
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AAsset_close(file: *mut AAsset) {
        let android = android();
        let mut things = android.things();
        if things.open_files.remove(&(file as usize)).is_none() {
            things.fault("AAsset_close: there is no such file (any more)".into());
        }
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AConfiguration_new() -> *mut AConfiguration {
        let android = android();
        let mut things = android.things();
        let address = new_address();
        things.configurations.insert(address, ACONFIGURATION_DENSITY_DEFAULT);
        address as *mut AConfiguration
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AConfiguration_delete(configuration: *mut AConfiguration) {
        let android = android();
        let mut things = android.things();
        if things.configurations.remove(&(configuration as usize)).is_none() {
            things.fault("AConfiguration_delete: there is no such configuration".into());
        }
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AConfiguration_fromAssetManager(out: *mut AConfiguration, files: *mut AAssetManager) {
        let android = android();
        let mut things = android.things();
        let dots = things.assets.get(&(files as usize)).copied();
        match (things.configurations.get_mut(&(out as usize)), dots) {
            (Some(configuration), Some(dots)) => *configuration = dots,
            _ => things.fault("AConfiguration_fromAssetManager: no such configuration, or no such files".into()),
        }
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AConfiguration_getDensity(configuration: *mut AConfiguration) -> i32 {
        let android = android();
        let mut things = android.things();
        match things.configurations.get(&(configuration as usize)) {
            Some(dots) => *dots,
            None => {
                things.fault("AConfiguration_getDensity: there is no such configuration".into());
                0
            }
        }
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn AChoreographer_getInstance() -> *mut AChoreographer {
        if !IS_MAIN.get() {
            android().things().fault("AChoreographer_getInstance: this thread has no looper".into());
            return null_mut();
        }
        if android().things().no_choreographer { null_mut() } else { CHOREOGRAPHER as *mut AChoreographer }
    }

    unsafe extern "C" fn register(
        choreographer: *mut AChoreographer,
        callback: Option<AChoreographer_refreshRateCallback>,
        data: *mut c_void,
    ) {
        let android = android();
        let mut things = android.things();
        match callback {
            Some(callback) if choreographer as usize == CHOREOGRAPHER && IS_MAIN.get() => {
                things.refresh_rate_callbacks.push((callback, data as usize));
                things.refresh_rate_news = true;
            }
            _ => things.fault("AChoreographer_registerRefreshRateCallback: no callback, or no choreographer".into()),
        }
    }

    unsafe extern "C" fn unregister(
        choreographer: *mut AChoreographer,
        callback: Option<AChoreographer_refreshRateCallback>,
        data: *mut c_void,
    ) {
        let android = android();
        let mut things = android.things();
        let given = callback.filter(|_| choreographer as usize == CHOREOGRAPHER).map(|callback| (callback as usize, data as usize));
        let there = things.refresh_rate_callbacks.iter().position(|(callback, data)| Some((*callback as usize, *data)) == given);
        match there {
            Some(place) => drop(things.refresh_rate_callbacks.remove(place)),
            None => things.fault("AChoreographer_unregisterRefreshRateCallback: it was not registered".into()),
        }
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int {
        // SAFETY: per the contract of the real one both are texts that end.
        let (tag, text) = unsafe { (CStr::from_ptr(tag), CStr::from_ptr(text)) };
        let android = android();
        let mut things = android.things();
        match text.to_str() {
            // (Longer than this, and the system cuts it off. And under another name nobody would find it who
            // types what the document says: names are written out here, and not taken from the program.)
            Ok(text) if text.len() < 4000 && tag == c"atlas" && [ANDROID_LOG_INFO, ANDROID_LOG_ERROR].contains(&priority) => {
                things.log.push(text.into());
                if priority == ANDROID_LOG_ERROR {
                    things.errors.push(text.into());
                }
            }
            _ => things.fault(format!("__android_log_write: {tag:?} {text:?}")),
        }
        1
    }

    /// What is in there is anything, as in the real one, but never by chance what it should be.
    ///
    /// # Safety
    /// See above.
    pub unsafe extern "C" fn malloc(size: usize) -> *mut c_void {
        let android = android();
        let mut things = android.things();
        if things.no_memory {
            return null_mut();
        }
        let memory = Box::leak(vec![0xa5_u8; size].into_boxed_slice()).as_mut_ptr();
        things.memory.insert(memory as usize, size);
        memory as *mut c_void
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int {
        // SAFETY: per the contract of the real one the name ends.
        let name = unsafe { CStr::from_ptr(name) };
        let android = android();
        let told = match name.to_bytes() {
            b"debug.atlas" => android.things().options.clone(),
            b"ro.product.manufacturer" => "Nobody".into(),
            b"ro.product.model" => "Stand-in".into(),
            b"ro.board.platform" => "paper".into(),
            // (Android 10 has API level 29, and there are two levels of Android 12.)
            b"ro.build.version.release" => format!("{}", android.level - 19 - i32::from(android.level > 31)),
            _ => String::new(),
        };
        assert!(told.len() < PROP_VALUE_MAX, "a property is not that long");
        // SAFETY: ...and there is room for so much, and for the end.
        unsafe {
            core::ptr::copy_nonoverlapping(told.as_ptr(), value as *mut u8, told.len());
            *value.add(told.len()) = 0;
        }
        told.len() as c_int
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void {
        // SAFETY: per the contract of the real one the name ends.
        let name = unsafe { CStr::from_ptr(name) };
        let android = android();
        if !library.is_null() || android.level < 30 {
            return null_mut();
        }
        match name.to_bytes() {
            b"AThermal_acquireManager" => acquire_manager as AThermal_acquireManager as *mut c_void,
            b"AThermal_registerThermalStatusListener" => listen_to_heat as AThermal_registerThermalStatusListener as *mut c_void,
            b"AChoreographer_registerRefreshRateCallback" => register as AChoreographer_registerRefreshRateCallback as *mut c_void,
            b"AChoreographer_unregisterRefreshRateCallback" => unregister as AChoreographer_unregisterRefreshRateCallback as *mut c_void,
            _ => null_mut(),
        }
    }
}

type Order = (Box<dyn FnOnce() + Send>, Sender<()>);

/// A phone. There is one at a time, and it has one process, that of the program.
pub struct Phone {
    android: Arc<Android>,
    orders: Option<Sender<Order>>,
    main: Option<JoinHandle<()>>,
    _only_one: MutexGuard<'static, ()>,
}

/// A call into the program that may not have returned.
#[must_use]
pub struct Pending {
    what: String,
    returned: Receiver<()>,
}

impl Pending {
    pub fn returns_within(&self, time: Duration) -> bool {
        self.returned.recv_timeout(time).is_ok()
    }

    pub fn wait(self) {
        // (Not all at once: if this process has to stand still for a while then only one of these is over.)
        let returns = (0..300).any(|_| self.returns_within(TOO_LONG / 300));
        assert!(returns, "{} does not return", self.what);
    }
}

impl Phone {
    pub fn new(model: &Model) -> Self {
        assert!(!HAS_ONE.replace(true), "this thread has a phone already");
        let only_one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        let Model { level, dots, refresh_rate, options, files, no_choreographer, no_memory, .. } = model.clone();
        let Model { folder, room, maps, ahead, reader, exits, shared, long_enough, server, .. } = model.clone();
        let mut debug = debug::Things::new(folder, maps, ahead, reader);
        (debug.room, debug.long_enough) = (room, long_enough);
        (debug.java.exits, debug.java.shared, debug.java.servers.one) = (exits, shared, server);
        let things = Things { dots, refresh_rate, options, files, no_choreographer, no_memory, debug, ..Things::default() };
        #[cfg(feature = "debug")]
        super::debug::forget();
        let things = Mutex::new(things);
        let android = Arc::new(Android { level, things });
        *HERE.lock().unwrap_or_else(PoisonError::into_inner) = Some(android.clone());
        let (orders, taken) = channel::<Order>();
        let looper = android.clone();
        let run = move || {
            IS_MAIN.set(true);
            for (order, returned) in taken {
                // (What the system calls is called from Java, which has things of its own to look after when it is done.)
                looper.things().debug.java.comes_from_java();
                order();
                looper.look();
                let mut things = looper.things();
                if let Some(what) = things.debug.java.goes_back() {
                    things.fault(what.into());
                }
                drop(things);
                let _ = returned.send(()); // nobody waits any more after a failure
            }
        };
        let main = std::thread::Builder::new().name("the phone's main thread".into()).spawn(run).expect("a thread");
        Self { android, orders: Some(orders), main: Some(main), _only_one: only_one }
    }

    fn order(&self, what: String, order: impl FnOnce() + Send + 'static) -> Pending {
        let (returned, wait) = channel();
        let orders = self.orders.as_ref().expect("there until the phone is dropped");
        orders.send((Box::new(order), returned)).expect("the main thread goes on until then");
        Pending { what, returned: wait }
    }

    /// Starts the program: a new activity, up to and including its `onCreate`, which is `create`.
    ///
    /// # Safety
    /// `create` is what the program has under the name `ANativeActivity_onCreate`.
    pub unsafe fn launch(&self, create: unsafe extern "C" fn(*mut ANativeActivity, *mut c_void, usize)) -> Activity<'_> {
        // SAFETY: per the contract above.
        unsafe { self.launch_again(&[], create) }
    }

    /// The same for one that takes the place of another, with what that one has left: on this phone,
    /// or on one that was there before ([`Activity::left`]).
    ///
    /// # Safety
    /// As above.
    pub unsafe fn launch_again(&self, left: &[u8], create: unsafe extern "C" fn(*mut ANativeActivity, *mut c_void, usize)) -> Activity<'_> {
        // SAFETY: per the contract above; the activity is new, and so many bytes are there.
        self.create(left, move |activity, left, length| unsafe { create(activity, left, length) })
    }

    /// Starts a program that is not in a library.
    pub fn run(&self, program: impl FnOnce(&str) + Send + 'static) -> Activity<'_> {
        self.run_again(&[], program)
    }

    /// The same for one that takes the place of another.
    pub fn run_again(&self, left: &[u8], program: impl FnOnce(&str) + Send + 'static) -> Activity<'_> {
        // SAFETY: this is called on the main thread with a new activity, once, and so many bytes are there.
        self.create(left, move |activity, left, length| unsafe { start(activity, left, length, program) })
    }

    fn create(&self, left: &[u8], create: impl FnOnce(*mut ANativeActivity, *mut c_void, usize) + Send + 'static) -> Activity<'_> {
        let callbacks = ANativeActivityCallbacks {
            onStart: None,
            onResume: None,
            onSaveInstanceState: None,
            onPause: None,
            onStop: None,
            onDestroy: None,
            onWindowFocusChanged: None,
            onNativeWindowCreated: None,
            onNativeWindowResized: None,
            onNativeWindowRedrawNeeded: None,
            onNativeWindowDestroyed: None,
            onInputQueueCreated: None,
            onInputQueueDestroyed: None,
            onContentRectChanged: None,
            onConfigurationChanged: None,
            onLowMemory: None,
        };
        let mut things = self.android.things();
        let (assets, dots) = (new_address(), things.dots);
        things.assets.insert(assets, dots);
        let folder = things.debug.folder.clone().unwrap_or("/data/user/0/program/files".into());
        let (vm, activity) = things.debug.java.for_an_activity();
        drop(things);
        let folder = std::ffi::CString::new(folder.into_os_string().into_encoded_bytes()).expect("a path has no 0 in it");
        let activity = ANativeActivity {
            callbacks: Box::into_raw(Box::new(callbacks)),
            vm: vm as *mut JavaVM,
            env: null_mut(),
            clazz: activity as jobject,
            internalDataPath: folder.into_raw(),
            externalDataPath: core::ptr::null(),
            sdkVersion: self.android.level,
            instance: null_mut(),
            assetManager: assets as *mut AAssetManager,
            obbPath: core::ptr::null(),
        };
        // (None of the three is ever given back. They are small, and a test does not have many.)
        let address = Box::into_raw(Box::new(activity)) as usize;
        let state = ActivityState { life: Life::default(), last_size: (0, 0), left: Vec::new() };
        self.android.things().activities.insert(address, state);
        let left = left.to_vec().into_boxed_slice();
        let begin = move || {
            // (Nor is this. Whoever still looks there afterwards finds something else.)
            let left = Box::leak(left);
            let there = if left.is_empty() { null_mut() } else { left.as_mut_ptr() as *mut c_void };
            create(address as *mut ANativeActivity, there, left.len());
            left.fill(0xdd);
        };
        self.order("onCreate".into(), begin).wait();
        Activity { phone: self, address }
    }

    /// What the program wrote to the log.
    pub fn log(&self) -> Vec<String> {
        self.android.things().log.clone()
    }

    /// Those lines of it that are errors, by what the program says.
    pub fn errors(&self) -> Vec<String> {
        self.android.things().errors.clone()
    }

    /// What it did wrong.
    pub fn faults(&self) -> Vec<String> {
        self.android.things().faults.clone()
    }

    /// The keys that the program had no use for, since this was asked last. The system does
    /// something with them.
    pub fn left_keys(&self) -> Vec<i32> {
        core::mem::take(&mut self.android.things().left_keys)
    }

    /// How many windows there are, also ones that were taken away but not given back.
    pub fn windows(&self) -> usize {
        self.android.things().windows.len()
    }

    /// Another setting of the display, for the activities that are made from now on. Android makes the
    /// ones anew that there are, because the manifest does not name this ([`Activity::make_way`]).
    pub fn set_dots(&self, dots: i32) {
        self.android.things().dots = dots;
    }

    /// The phone sleeps for so many seconds. The time of day goes on, and what a program measures time
    /// with stands still.
    pub fn sleep(&self, seconds: f64) {
        self.android.things().slept += seconds;
    }

    pub fn set_refresh_rate(&self, refresh_rate: f64) {
        let mut things = self.android.things();
        (things.refresh_rate, things.refresh_rate_news) = (refresh_rate, true);
        drop(things);
        self.order("the refresh rate".into(), || {}).wait();
    }
}

impl Drop for Phone {
    /// Ends what is left of the program, as the system does with the last activity, and says what
    /// was wrong.
    fn drop(&mut self) {
        HAS_ONE.set(false);
        // After a failure nobody can tell what still works. All of it stays as it is.
        if std::thread::panicking() {
            return;
        }
        let left: Vec<usize> = self.android.things().activities.iter().filter(|(_, a)| !a.life.gone).map(|(a, _)| *a).collect();
        for address in left {
            Activity { phone: self, address }.end();
        }
        drop(self.orders.take());
        let ended = self.main.take().is_some_and(|main| main.join().is_ok());
        // (Nobody waits for a thread that waits for a server. Whatever it waits for ends now, as if the system ended the process, and it
        // has a moment for the rest.)
        self.android.things().debug.java.servers.ends = true;
        (0..5000).take_while(|_| self.asks_java()).for_each(|_| std::thread::sleep(Duration::from_millis(1)));
        self.ends();
        *HERE.lock().unwrap_or_else(PoisonError::into_inner) = None;
        let mut things = self.android.things();
        for (what, left) in [
            ("windows", things.windows.len()),
            ("configurations", things.configurations.len()),
            ("open files", things.open_files.len()),
            ("pieces of memory", things.memory.len()),
            ("callbacks for the refresh rate", things.refresh_rate_callbacks.len()),
            ("programs that it has started, or lists for them,", things.debug.left()),
            ("files or connections of Java's, or threads that ask it for something,", things.debug.java.left()),
        ] {
            if left > 0 {
                things.fault(format!("{left} {what} were not given back"));
            }
        }
        assert!(ended && things.faults.is_empty(), "the program made mistakes: {:#?}\n{:#?}", things.faults, things.log);
    }
}

/// An activity, as the system sees it.
#[derive(Clone, Copy)]
pub struct Activity<'a> {
    phone: &'a Phone,
    address: usize,
}

impl Activity<'_> {
    /// Does this, and what the main thread has to do then, and returns when it has been done.
    pub fn does(&self, what: Do) {
        self.begin(what).wait();
    }

    /// One after the other.
    pub fn does_all(&self, what: &[Do]) {
        what.iter().for_each(|what| self.does(*what));
    }

    /// Begins to do this.
    pub fn begin(&self, what: Do) -> Pending {
        let (android, address) = (self.phone.android.clone(), self.address);
        self.phone.order(format!("{what:?}"), move || android.perform(address, what))
    }

    pub fn life(&self) -> Life {
        self.phone.android.things().activities[&self.address].life
    }

    /// The window as it is now.
    pub fn shape(&self) -> Option<Shape> {
        let window = self.life().window?;
        Some(self.phone.android.things().windows[&window].shape)
    }

    /// From `onCreate` until people can use it, in the order of a cold start.
    pub fn open(&self, shape: Shape) {
        self.does_all(&[Do::Start, Do::Resume, Do::GiveQueue, Do::GiveWindow(shape), Do::Layout, Do::Redraw, Do::Focus(true)]);
    }

    /// Something else is on the screen now. Android takes the window before it says that the activity
    /// has stopped, and asks what it leaves after that (before Android 9 it asked before that).
    pub fn leave(&self) {
        self.does_all(&[Do::Focus(false), Do::Pause, Do::TakeWindow, Do::Stop, Do::SaveState]);
    }

    /// The same, with the last three steps the other way round. No document says in which order they
    /// come, so nothing may hang on it.
    pub fn leave_backwards(&self) {
        self.does_all(&[Do::Focus(false), Do::Pause, Do::SaveState, Do::Stop, Do::TakeWindow]);
    }

    /// What it has left when it was asked last.
    pub fn left(&self) -> Vec<u8> {
        self.phone.android.things().activities[&self.address].left.clone()
    }

    /// Ends this activity, from the screen, for another one that takes its place: something has changed
    /// that the manifest does not name, or the system needs the memory. Returns what it leaves for that.
    pub fn make_way(&self) -> Vec<u8> {
        self.leave();
        self.does(Do::Destroy);
        self.left()
    }

    /// And back again.
    pub fn come_back(&self, shape: Shape) {
        self.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(shape), Do::Redraw, Do::Focus(true)]);
    }

    /// People turn the phone, or change the size of the window.
    pub fn reshape(&self, shape: Shape) {
        self.does_all(&[Do::Configure, Do::Shape(shape), Do::Changed, Do::Layout, Do::Redraw]);
    }

    /// Ends it, from wherever it is.
    pub fn end(&self) {
        let life = self.life();
        let steps = [(life.focus, Do::Focus(false)), (life.resumed, Do::Pause), (life.started, Do::Stop), (true, Do::Destroy)];
        steps.into_iter().filter(|(due, _)| *due).for_each(|(_, what)| self.does(what));
    }

    /// Puts something into the input queue, and returns when the main thread has looked.
    pub fn input(&self, input: Input) {
        self.inputs(vec![input]);
    }

    /// Several things at once.
    pub fn inputs(&self, inputs: Vec<Input>) {
        self.begin_input(inputs).wait();
    }

    pub fn begin_input(&self, inputs: Vec<Input>) -> Pending {
        let queue = self.life().queue.expect("this activity has no input queue");
        let mut things = self.phone.android.things();
        for input in inputs {
            let address = new_address();
            things.events.insert(address, EventState { input, taken: false });
            things.queues.get_mut(&queue).expect("it is there").unread.push_back(address);
        }
        drop(things);
        self.phone.order("input".into(), || {})
    }

    /// Whether the system could do this now.
    pub fn allows(&self, what: Do) -> bool {
        let Life { started, resumed, focus, window, queue, gone, .. } = self.life();
        !gone
            && match what {
                Do::Start => !started,
                Do::Resume => started && !resumed,
                Do::Pause => resumed,
                Do::SaveState => !resumed,
                Do::Stop => started && !resumed,
                Do::Focus(on) => on != focus,
                Do::GiveQueue => queue.is_none(),
                Do::TakeQueue => queue.is_some(),
                Do::GiveWindow(_) => window.is_none(),
                Do::Shape(_) | Do::Changed | Do::ReplaceWindow(_) | Do::Redraw | Do::TakeWindow => window.is_some(),
                Do::Layout | Do::Configure | Do::LowMemory => true,
                Do::Destroy => !started,
            }
    }
}

/// Calls the activity's callback of this name, if it has one.
macro_rules! call {
    ($activity:ident.$name:ident($($argument:expr),*)) => {
        // SAFETY: the activity and its callbacks are never given back; the program has put its
        // functions there, whose contract is kept: they are called on the main thread, in an
        // order that `allows` knows.
        unsafe {
            if let Some(callback) = (*(*$activity).callbacks).$name {
                callback($activity $(, $argument)*);
            }
        }
    };
}

impl Android {
    /// What the looper of the main thread does between two calls.
    fn look(&self) {
        let mut things = self.things();
        if core::mem::take(&mut things.refresh_rate_news) {
            let (callbacks, nanoseconds) = (things.refresh_rate_callbacks.clone(), 1.0e9 / things.refresh_rate);
            drop(things);
            for (callback, data) in callbacks {
                // SAFETY: registered with this, and not taken back, or it would not be there.
                unsafe { callback(nanoseconds as i64, data as *mut c_void) };
            }
        } else {
            drop(things);
        }
        loop {
            let there = self.things().queues.iter().find_map(|(queue, state)| {
                let (callback, data) = state.attached.filter(|_| !state.unread.is_empty())?;
                Some((*queue, callback, data, state.unread.len()))
            });
            let Some((queue, callback, data, unread)) = there else { return };
            // SAFETY: attached with this, and not detached. 1 is `ALOOPER_EVENT_INPUT`.
            let goes_on = unsafe { callback(7, 1, data as *mut c_void) };
            let mut things = self.things();
            if things.events.values().any(|event| event.taken) {
                things.fault("an event was not given back".into());
            }
            let Some(state) = things.queues.get_mut(&queue) else { return };
            if goes_on == 0 {
                state.attached = None;
            } else if state.unread.len() >= unread {
                return things.fault("the program does not take its input".into());
            }
        }
    }

    fn life<T>(&self, address: usize, change: impl FnOnce(&mut Life) -> T) -> T {
        change(&mut self.things().activities.get_mut(&address).expect("activities stay known").life)
    }

    fn new_window(&self, address: usize, shape: Shape) -> *mut ANativeWindow {
        let mut things = self.things();
        let window = new_address();
        things.windows.insert(window, WindowState { shape, references: 1, given: true, canvas: debug::Canvas::default() });
        drop(things);
        self.life(address, |life| life.window = Some(window));
        window as *mut ANativeWindow
    }

    /// Copies what is in memory that the program has left, and gives that back.
    fn take_back(&self, memory: *mut c_void, size: usize) -> Vec<u8> {
        let mut things = self.things();
        match things.memory.remove(&(memory as usize)) {
            Some(room) if size <= room => {
                // SAFETY: `malloc` has made this from a box of so many bytes, and left it to nobody else.
                let all = unsafe { Box::from_raw(core::ptr::slice_from_raw_parts_mut(memory as *mut u8, room)) };
                all[..size].to_vec()
            }
            None if memory.is_null() && size == 0 => Vec::new(),
            _ => {
                things.fault(format!("onSaveInstanceState: {size} bytes at {memory:?}, which did not come from `malloc`"));
                Vec::new()
            }
        }
    }

    /// After the call that takes a window away has returned.
    fn window_is_gone(&self, window: usize) {
        let mut things = self.things();
        if let Some(state) = things.windows.get_mut(&window) {
            state.given = false;
        }
        things.release(window);
    }

    fn perform(&self, address: usize, what: Do) {
        let activity = address as *mut ANativeActivity;
        let window = self.life(address, |life| life.window);
        let window_pointer = window.unwrap_or(0) as *mut ANativeWindow;
        match what {
            Do::Start => {
                self.life(address, |life| life.started = true);
                call!(activity.onStart());
            }
            Do::Resume => {
                self.life(address, |life| life.resumed = true);
                call!(activity.onResume());
            }
            Do::SaveState => {
                let mut size = 0;
                // SAFETY: as in `call`.
                let save = unsafe { (*(*activity).callbacks).onSaveInstanceState };
                // SAFETY: as above; there is room for the size.
                let memory = save.map_or(null_mut(), |save| unsafe { save(activity, &mut size) });
                let left = self.take_back(memory, size);
                self.things().activities.get_mut(&address).expect("activities stay known").left = left;
            }
            Do::Pause => {
                self.life(address, |life| life.resumed = false);
                call!(activity.onPause());
            }
            Do::Stop => {
                self.life(address, |life| life.started = false);
                call!(activity.onStop());
            }
            Do::Focus(on) => {
                self.life(address, |life| life.focus = on);
                call!(activity.onWindowFocusChanged(c_int::from(on)));
            }
            Do::GiveQueue => {
                let mut things = self.things();
                let queue = new_address();
                things.queues.insert(queue, QueueState { unread: VecDeque::new(), attached: None });
                drop(things);
                self.life(address, |life| life.queue = Some(queue));
                call!(activity.onInputQueueCreated(queue as *mut AInputQueue));
            }
            Do::TakeQueue => {
                let queue = self.life(address, |life| life.queue.take()).unwrap_or(0);
                call!(activity.onInputQueueDestroyed(queue as *mut AInputQueue));
                let mut things = self.things();
                if let Some(state) = things.queues.remove(&queue) {
                    if state.attached.is_some() {
                        things.fault("the input queue goes, and is still attached".into());
                    }
                    state.unread.iter().for_each(|event| drop(things.events.remove(event)));
                }
            }
            Do::GiveWindow(shape) => {
                let window = self.new_window(address, shape);
                call!(activity.onNativeWindowCreated(window));
                self.perform(address, Do::Changed);
            }
            Do::Shape(shape) => {
                if let Some(state) = self.things().windows.get_mut(&window.unwrap_or(0)) {
                    state.shape = shape;
                }
            }
            Do::Changed => {
                let things = self.things();
                let last = things.activities[&address].last_size;
                let now = things.windows.get(&window.unwrap_or(0)).map(|state| (state.shape.width, state.shape.height));
                drop(things);
                if now != Some(last) {
                    call!(activity.onNativeWindowResized(window_pointer));
                }
            }
            Do::ReplaceWindow(shape) => {
                call!(activity.onNativeWindowDestroyed(window_pointer));
                self.window_is_gone(window.unwrap_or(0));
                let window = self.new_window(address, shape);
                call!(activity.onNativeWindowCreated(window));
                let size = (shape.width, shape.height);
                self.things().activities.get_mut(&address).expect("activities stay known").last_size = size;
            }
            Do::Layout => call!(activity.onContentRectChanged(core::ptr::null())),
            Do::Redraw => call!(activity.onNativeWindowRedrawNeeded(window_pointer)),
            Do::TakeWindow => {
                self.life(address, |life| life.window = None);
                call!(activity.onNativeWindowDestroyed(window_pointer));
                self.window_is_gone(window.unwrap_or(0));
            }
            Do::Configure => call!(activity.onConfigurationChanged()),
            Do::LowMemory => call!(activity.onLowMemory()),
            Do::Destroy => {
                if window.is_some() {
                    self.perform(address, Do::TakeWindow);
                }
                if self.life(address, |life| life.queue).is_some() {
                    self.perform(address, Do::TakeQueue);
                }
                call!(activity.onDestroy());
                // SAFETY: activities are never given back. (What their fields point to is.)
                let (files, in_java) = unsafe { ((*activity).assetManager, (*activity).clazz) };
                self.things().assets.remove(&(files as usize));
                self.things().debug.java.without_an_activity(in_java as usize);
                self.life(address, |life| life.gone = true);
            }
        }
    }
}
