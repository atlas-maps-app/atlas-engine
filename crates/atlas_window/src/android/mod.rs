//! Android: a `NativeActivity`, without a line of Java and without glue from elsewhere.
//!
//! Android owns the loop of a program. It calls, always on the main thread of the process, and
//! what it calls has to come back soon. The program here owns its loop, as it does on macOS. So
//! it runs on a thread of its own ([`start`]), and this module stands between the two: what the
//! system says is left in [`State`], where the program finds it when it looks ([`Window`]).
//!
//! Three of the calls have to wait for the program:
//! - The window is taken away. Nothing may be drawn into it once that call has returned, so it
//!   returns when the program has let go, however long that takes. (If the GPU hangs, that is twice as
//!   long as the program ever waits for it: for a picture, and then for all that is on its way.)
//! - The window has to be drawn anew, because it has another size or was not to be seen. What is
//!   in it when the call returns is what people see. It waits for a picture, but not for ever.
//! - The activity ends. The call returns when the program has ended.
//!
//! The program itself never waits for the main thread, so they cannot wait for each other.
//!
//! Input is taken from its queue on the main thread, as soon as it comes, and never waits either.
//!
//! Android may end an activity whenever it likes and make it anew later: because something has
//! changed that the manifest does not name, or because it needed the memory. The program leaves here
//! what it wants to have then ([`Window::keep`]), and the system finds it here, whatever the program
//! is doing.

#[cfg(feature = "debug")]
mod debug;
mod files;
mod input;
#[cfg(feature = "stand-in")]
pub mod stand_in;

pub use crate::ndk::ANativeActivity;
use crate::ndk::*;
use crate::{Event, Key, Phase, Touch, Touched, WindowConfig, WindowError};
use alloc::sync::Arc;
use alloc::{boxed::Box, string::String, vec::Vec};
use atlas_gpu::{SurfaceSource, size_at_most};
use atlas_sys::{Instant, PerThread, Thread};
use core::cell::Cell;
use core::ffi::{CStr, c_char, c_int, c_void};
use core::fmt;
use core::marker::PhantomData;
use core::ptr::null_mut;
use core::time::Duration;
pub use files::Shipped;

// Where the functions are that `ndk.rs` declares. (The rest are in the library that every program has.)
#[cfg(not(feature = "stand-in"))]
#[link(name = "android")]
#[link(name = "log")]
unsafe extern "C" {}

/// How many touch screens a window has at most.
pub const TOUCH_SCREENS: usize = 1;

/// The options that the program is started with: `adb shell setprop debug.atlas "--measure"`.
/// (Whoever can set a property that begins like this can also install programs.)
const OPTIONS: &CStr = c"debug.atlas";

/// How long the system waits for a picture that it has asked for. The first one takes as long as
/// it takes to start; meanwhile people look at the last picture of whatever was there before.
const PATIENCE: Duration = Duration::from_secs(1);

/// Events that wait for the program. There are more only if it has not looked for seconds; what
/// was meant with them is over by then.
const MOST_EVENTS: usize = 256;

/// How many bytes a program can leave for the next time.
const MOST_KEPT: usize = u8::MAX as usize;

/// The stack of the program's thread. It is as large as that of a main thread elsewhere; only
/// what is used of it takes memory.
const STACK: usize = 8 << 20;
/// What that thread is called, wherever Android names it.
const THREAD: &CStr = c"atlas";

/// What the system has said, for the program, and what the program has done, for the system.
struct State {
    /// The window that there is.
    window: Option<Given>,
    /// The last number that a window got.
    serial: u64,
    /// The program draws into it, or is about to.
    in_use: bool,
    /// Every window there has been. The program may still have their address.
    kept: Vec<*mut ANativeWindow>,
    /// Between `onStart` and `onStop`: it can be seen.
    started: bool,
    /// How many pictures the system has asked for, and which of them it has got.
    asked: u64,
    shown: u64,
    /// How long the display shows a picture at the least, when it has said so.
    refresh: Option<Duration>,
    events: Vec<Event>,
    /// What the program wants to have if it is made anew: at first what it left the last time.
    for_later: Vec<u8>,
    /// Something is different since the program looked last.
    news: bool,
    /// The activity ends.
    leaving: bool,
    /// The program has ended.
    over: bool,
}

/// A window as the system gave it, or with the size that it has got since.
#[derive(Clone, Copy)]
struct Given {
    window: *mut ANativeWindow,
    /// Another number for another size too: a surface of Vulkan learns about its new size only
    /// when it is made anew, or one picture late (docs/parts/android.md).
    serial: u64,
    size: (u32, u32),
}

impl Given {
    /// Whether anything can be drawn into it.
    fn has_area(&self) -> bool {
        self.size.0 > 0 && self.size.1 > 0
    }
}

struct Shared {
    activity: *mut ANativeActivity,
    files: *mut AAssetManager,
    /// The API level of this Android.
    level: i32,
    /// Pixels along a point, of which there are 160 to an inch. An activity has one density for as
    /// long as it is there: for another one Android makes it anew (`xtask/src/apk.rs` sees to that),
    /// and whoever has its files would go on telling the old one.
    density: f64,
    /// What the program was started with.
    options: String,
    /// It is woken up when there is news for the program; and for the system, when the program has let go
    /// of the window, or shown a picture, or ended.
    state: atlas_sys::Shared<State>,
}

// SAFETY: `activity` and `files` are only given to functions that may be called from any thread, and
// only by the main thread or before the program's thread has ended, for which `onDestroy` waits. The
// windows are only counted (which is atomic) and asked for their size, on the main thread.
unsafe impl Send for Shared {}
// SAFETY: as above; all else is behind the lock.
unsafe impl Sync for Shared {}

impl Shared {
    /// Changes something, and wakes the program.
    fn tell<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state.lock();
        let result = change(&mut state);
        state.news = true;
        drop(state);
        self.state.wake();
        result
    }
}

impl State {
    /// Leaves an event for the program.
    fn push(&mut self, event: Event) {
        // Where a finger was a moment ago is of no interest once it is somewhere else.
        if let Event::Touch(new) = event {
            let new = new.touch();
            for old in self.events.iter_mut().rev() {
                match old {
                    Event::Touch(old) if old.0.phase != Phase::Moved || new.phase != Phase::Moved => break,
                    Event::Touch(old) if old.0.finger == new.finger => {
                        old.0 = new;
                        return;
                    }
                    _ => {}
                }
            }
        }
        if self.events.len() == MOST_EVENTS {
            self.events.clear();
            self.events.push(Event::FocusLost);
        }
        self.events.push(event);
    }
}

/// What belongs to the main thread alone: `ANativeActivity::instance`.
struct Activity {
    shared: Arc<Shared>,
    program: Cell<Option<Thread>>,
    /// Where input comes from; null if there is none.
    queue: Cell<*mut AInputQueue>,
    choreographer: *mut AChoreographer,
}

/// Says that the program has ended, for whatever reason.
struct Ended(Arc<Shared>);

impl Drop for Ended {
    fn drop(&mut self) {
        let shared = &self.0;
        HERE.with(|[mine, _]| mine.set(0));
        let mut state = shared.state.lock();
        #[cfg(feature = "debug")]
        debug::ended(shared.activity, state.leaving);
        (state.over, state.in_use) = (true, false);
        if !state.leaving {
            // SAFETY: the activity is there until `on_destroy` returns, which waits for this
            // thread. This may be called from any one.
            unsafe { ANativeActivity_finish(shared.activity) };
        }
        drop(state);
        shared.state.wake();
    }
}

/// On a program's thread: where its activity's [`Shared`] is, and whether it has opened its window.
/// On all others: nothing.
static HERE: PerThread<2> = PerThread::new();

/// Lets `work` use the activity whose program runs on this thread, if there is one.
fn here<T>(work: impl FnOnce(&Arc<Shared>) -> T) -> Option<T> {
    let mine = HERE.with(|[mine, _]| mine.get()) as usize as *const Arc<Shared>;
    // SAFETY: null, or where `start` has it, on this thread, for as long as it says so here.
    unsafe { mine.as_ref() }.map(work)
}

/// Whether this thread runs the program of an activity.
pub(crate) fn is_here() -> bool {
    here(|_| ()).is_some()
}

/// Begins an activity: `program` runs on a thread of its own from now on, with the options that it
/// is to have, and what the system says of the activity comes to its [`Window`]. When the program
/// ends, so does the activity, and the other way round.
///
/// `left` are the `length` bytes that an activity has left whose place this one takes, or null.
///
/// # Safety
/// To be called on the main thread by `ANativeActivity_onCreate`, once for each activity, with what
/// it was given.
pub unsafe fn start(activity: *mut ANativeActivity, left: *const c_void, length: usize, program: impl FnOnce(&str) + Send + 'static) {
    // SAFETY: per the contract above it is there.
    #[cfg(feature = "debug")]
    let looks_around = unsafe { debug::begin(activity) };
    // SAFETY: per the contract above it is there, and nobody else has a reference to it.
    let (calls, files, android) = unsafe { ((*activity).callbacks, (*activity).assetManager, (*activity).sdkVersion) };
    // SAFETY: as above.
    let density = unsafe { density(files) };
    let options = property(OPTIONS);
    let mut for_later = Vec::with_capacity(MOST_KEPT);
    if !left.is_null() {
        // SAFETY: per the contract above they are there until this returns, and nobody changes them.
        let left = unsafe { core::slice::from_raw_parts(left as *const u8, length) };
        for_later.extend_from_slice(kept_from(left, &options).unwrap_or_default());
    }
    #[cfg(feature = "stand-in")]
    stand_in::tell_of_panics();
    let [maker, model, version, chip] =
        [c"ro.product.manufacturer", c"ro.product.model", c"ro.build.version.release", c"ro.board.platform"].map(property);
    note(format_args!("on a {maker} {model} ({chip}) with Android {version}"));
    note(format_args!("starts on API level {android}, {density} pixels to a point, options \"{options}\""));
    #[cfg(feature = "debug")]
    if looks_around {
        // SAFETY: per the contract above.
        unsafe { debug::look_around(activity, android) };
    }
    let state = State {
        window: None,
        serial: 0,
        in_use: false,
        kept: Vec::new(),
        started: false,
        asked: 0,
        shown: 0,
        refresh: None,
        events: Vec::with_capacity(MOST_EVENTS),
        for_later,
        news: false,
        leaving: false,
        over: false,
    };
    let shared = Arc::new(Shared { activity, files, level: android, density, options, state: atlas_sys::Shared::new(state) });
    let of_the_program = shared.clone();
    let run = move || {
        let ended = Ended(of_the_program);
        HERE.with(|[mine, _]| mine.set(&raw const ended.0 as usize as i64));
        program(&ended.0.options);
        note(format_args!("the program has ended"));
    };
    // (Whoever fails ends the whole process, and nothing is left. In a test it is the thread alone.)
    #[cfg(feature = "stand-in")]
    let run = stand_in::which_may_fail(run);
    let thread = Thread::start(THREAD, STACK, run);
    if let Err(why) = &thread {
        note(format_args!("no thread: {why}"));
        shared.state.lock().over = true;
        // SAFETY: the activity is there, and this may be called from any thread.
        unsafe { ANativeActivity_finish(activity) };
    }
    // SAFETY: this is the main thread, which has a looper; that is all it asks for.
    let choreographer = unsafe { AChoreographer_getInstance() };
    if let Some((register, _)) = refresh_rate_calls(choreographer) {
        // SAFETY: the function has this type (`ndk.rs`), and there is a choreographer. `shared` stays
        // where it is until `on_destroy` has taken this back.
        unsafe { register(choreographer, Some(on_refresh_rate), Arc::as_ptr(&shared) as *mut c_void) };
    }
    let mine = Activity { shared, program: Cell::new(thread.ok()), queue: Cell::new(null_mut()), choreographer };
    // SAFETY: the activity and its table are there and the system reads neither before this
    // returns. What is null in the table is not called.
    unsafe {
        (*activity).instance = Box::into_raw(Box::new(mine)) as *mut c_void;
        (*calls).onStart = Some(on_start);
        (*calls).onSaveInstanceState = Some(on_save);
        (*calls).onStop = Some(on_stop);
        (*calls).onDestroy = Some(on_destroy);
        (*calls).onWindowFocusChanged = Some(on_focus);
        (*calls).onNativeWindowCreated = Some(on_window_created);
        (*calls).onNativeWindowResized = Some(on_window_resized);
        (*calls).onNativeWindowRedrawNeeded = Some(on_redraw_needed);
        (*calls).onNativeWindowDestroyed = Some(on_window_destroyed);
        (*calls).onInputQueueCreated = Some(on_input_queue_created);
        (*calls).onInputQueueDestroyed = Some(on_input_queue_destroyed);
        (*calls).onContentRectChanged = Some(on_layout);
        (*calls).onLowMemory = Some(on_low_memory);
    }
}

/// What the program has kept, out of what an activity has left: how many bytes that is, the bytes, and
/// the options that it had then. With others it is asked for something else, and begins at its start.
fn kept_from<'a>(left: &'a [u8], options: &str) -> Option<&'a [u8]> {
    let (count, rest) = left.split_first()?;
    let (kept, had) = rest.split_at_checked(usize::from(*count))?;
    (had == options.as_bytes()).then_some(kept)
}

// --- What the system calls, on the main thread. The activity is the one that `start` was given,
// and its `instance` is what `start` put there: that is the contract of all of these.

/// # Safety
/// The contract above.
unsafe fn of<'a>(activity: *mut ANativeActivity) -> &'a Activity {
    // SAFETY: it lives until `on_destroy`, the last call, and is only ever borrowed like this.
    unsafe { &*((*activity).instance as *const Activity) }
}

unsafe extern "C" fn on_start(activity: *mut ANativeActivity) {
    // SAFETY: see above.
    let mine = unsafe { of(activity) };
    note(format_args!("can be seen"));
    mine.shared.tell(|state| state.started = true);
}

/// The system wants to know what the next activity is to have that takes the place of this one, should
/// it ever come to that. It has asked for `malloc`, and gives the memory back.
unsafe extern "C" fn on_save(activity: *mut ANativeActivity, length: *mut usize) -> *mut c_void {
    // SAFETY: see above.
    let shared = &unsafe { of(activity) }.shared;
    let state = shared.state.lock();
    let kept = &state.for_later[..];
    let parts = [&[kept.len() as u8], kept, shared.options.as_bytes()];
    let size = if kept.is_empty() { 0 } else { parts.iter().map(|part| part.len()).sum() };
    // SAFETY: the system has room for the length, and there is room for all of the parts, one after the
    // other, if there is any. Nobody else knows of it yet.
    unsafe {
        let left = if size == 0 { null_mut() } else { malloc(size) };
        *length = if left.is_null() { 0 } else { size };
        if !left.is_null() {
            let mut to = left as *mut u8;
            for part in parts {
                core::ptr::copy_nonoverlapping(part.as_ptr(), to, part.len());
                to = to.add(part.len());
            }
        }
        left
    }
}

unsafe extern "C" fn on_stop(activity: *mut ANativeActivity) {
    // SAFETY: see above.
    let mine = unsafe { of(activity) };
    note(format_args!("cannot be seen"));
    #[cfg(feature = "debug")]
    debug::left(activity);
    mine.shared.tell(|state| {
        state.started = false;
        state.push(Event::FocusLost);
    });
}

unsafe extern "C" fn on_focus(activity: *mut ANativeActivity, focus: c_int) {
    // SAFETY: see above.
    let mine = unsafe { of(activity) };
    if focus == 0 {
        mine.shared.tell(|state| state.push(Event::FocusLost));
    }
}

unsafe extern "C" fn on_window_created(activity: *mut ANativeActivity, window: *mut ANativeWindow) {
    // SAFETY: see above; the system has just given this window, and has a reference to it.
    let (mine, size) = unsafe { (of(activity), size_of(window)) };
    note(format_args!("has a window of {} x {}", size.0, size.1));
    mine.shared.tell(|state| {
        if state.over {
            return; // nobody is there to draw into it
        }
        // SAFETY: as above. `on_destroy` gives this reference back.
        unsafe { ANativeWindow_acquire(window) };
        state.kept.push(window);
        state.serial += 1;
        state.window = Some(Given { window, serial: state.serial, size });
    });
}

unsafe extern "C" fn on_window_resized(activity: *mut ANativeActivity, _: *mut ANativeWindow) {
    // SAFETY: see above.
    unsafe { of(activity) }.shared.tell(State::measure);
}

/// Something in the window has another place or another size.
unsafe extern "C" fn on_layout(activity: *mut ANativeActivity, _: *const ARect) {
    // SAFETY: see above.
    unsafe { of(activity) }.shared.tell(State::measure);
}

impl State {
    /// Looks whether the window has another size now, on the main thread. More than one call asks
    /// for this: Android compares with the size that the window had at some time before, not with
    /// the last one, and so it may turn back without `onNativeWindowResized`.
    fn measure(&mut self) {
        let Some(given) = &mut self.window else { return };
        // SAFETY: the window that the system gave last, and has not taken away.
        let size = unsafe { size_of(given.window) };
        if size != given.size {
            note(format_args!("has a window of {} x {} now", size.0, size.1));
            self.serial += 1;
            (given.serial, given.size) = (self.serial, size);
        }
    }
}

unsafe extern "C" fn on_redraw_needed(activity: *mut ANativeActivity, _: *mut ANativeWindow) {
    // SAFETY: see above.
    let shared = &unsafe { of(activity) }.shared;
    let this = shared.tell(|state| {
        state.measure();
        state.asked += 1;
        state.asked
    });
    let begin = Instant::now();
    let mut state = shared.state.lock();
    while state.shown < this && !state.over {
        let Some(rest) = PATIENCE.checked_sub(begin.elapsed()) else {
            note(format_args!("shows a picture later than the system would like"));
            return;
        };
        state.wait_for(rest);
    }
}

unsafe extern "C" fn on_window_destroyed(activity: *mut ANativeActivity, _: *mut ANativeWindow) {
    // SAFETY: see above.
    let shared = &unsafe { of(activity) }.shared;
    shared.tell(|state| state.window = None);
    // It may not be taken again before this returns: there is none to take.
    let mut state = shared.state.lock();
    while state.in_use {
        state.wait();
    }
    note(format_args!("has no window"));
}

unsafe extern "C" fn on_input_queue_created(activity: *mut ANativeActivity, queue: *mut AInputQueue) {
    // SAFETY: see above; the queue is there until `on_input_queue_destroyed`, and so is what
    // `instance` points to. This thread has a looper, the one that all of these calls come from.
    unsafe {
        of(activity).queue.set(queue);
        let looper = ALooper_forThread();
        AInputQueue_attachLooper(queue, looper, ALOOPER_POLL_CALLBACK, Some(input::on_input), (*activity).instance);
    }
}

unsafe extern "C" fn on_input_queue_destroyed(activity: *mut ANativeActivity, queue: *mut AInputQueue) {
    // SAFETY: see above; it is the queue that was attached.
    unsafe {
        AInputQueue_detachLooper(queue);
        of(activity).queue.set(null_mut());
    }
}

unsafe extern "C" fn on_low_memory(_: *mut ANativeActivity) {
    note(format_args!("is told that memory is low"));
}

unsafe extern "C" fn on_destroy(activity: *mut ANativeActivity) {
    // SAFETY: see above. This is the last call for this activity: nobody has a reference to its
    // instance any more.
    let mine = unsafe { Box::from_raw((*activity).instance as *mut Activity) };
    mine.shared.tell(|state| state.leaving = true);
    if let Some(program) = mine.program.take() {
        program.wait();
    }
    for window in core::mem::take(&mut mine.shared.state.lock().kept) {
        // SAFETY: gives back the reference that `on_window_created` took. The program's thread,
        // which was the only one to have its address, is no more.
        unsafe { ANativeWindow_release(window) };
    }
    if let Some((_, unregister)) = refresh_rate_calls(mine.choreographer) {
        // SAFETY: what `start` has registered, on the same thread.
        unsafe { unregister(mine.choreographer, Some(on_refresh_rate), Arc::as_ptr(&mine.shared) as *mut c_void) };
    }
    // SAFETY: the activity is there until this returns.
    unsafe { (*activity).instance = null_mut() };
    note(format_args!("is gone"));
}

/// # Safety
/// `shared` is what `start` has registered this with.
unsafe extern "C" fn on_refresh_rate(nanoseconds: i64, shared: *mut c_void) {
    // SAFETY: per the contract above, and it is there until this is taken back.
    let shared = unsafe { &*(shared as *const Shared) };
    if nanoseconds > 0 {
        shared.tell(|state| state.refresh = Some(Duration::from_nanos(nanoseconds as u64)));
    }
}

type RefreshRateCalls = (AChoreographer_registerRefreshRateCallback, AChoreographer_unregisterRefreshRateCallback);

/// How to be told of the refresh rate, if this Android can do that, and has somebody to ask.
fn refresh_rate_calls(choreographer: *mut AChoreographer) -> Option<RefreshRateCalls> {
    // SAFETY: names that end; null looks through what the process has loaded.
    let (register, unregister) = unsafe {
        let find = |name: &CStr| dlsym(null_mut(), name.as_ptr());
        (find(c"AChoreographer_registerRefreshRateCallback"), find(c"AChoreographer_unregisterRefreshRateCallback"))
    };
    if choreographer.is_null() || register.is_null() || unregister.is_null() {
        return None;
    }
    // SAFETY: the functions of these names have these types, compared with the headers.
    unsafe {
        Some((
            core::mem::transmute::<*mut c_void, AChoreographer_registerRefreshRateCallback>(register),
            core::mem::transmute::<*mut c_void, AChoreographer_unregisterRefreshRateCallback>(unregister),
        ))
    }
}

/// # Safety
/// `window` is a window that somebody has a reference to.
unsafe fn size_of(window: *mut ANativeWindow) -> (u32, u32) {
    // SAFETY: per the contract above. (An error is a negative size.)
    unsafe { (ANativeWindow_getWidth(window).max(0) as u32, ANativeWindow_getHeight(window).max(0) as u32) }
}

/// Pixels along a point.
///
/// # Safety
/// `files` is the asset manager of an activity that is there.
unsafe fn density(files: *mut AAssetManager) -> f64 {
    // SAFETY: per the contract above; a configuration of its own, given back here.
    let dots = unsafe {
        let configuration = AConfiguration_new();
        AConfiguration_fromAssetManager(configuration, files);
        let dots = AConfiguration_getDensity(configuration);
        AConfiguration_delete(configuration);
        dots
    };
    match dots {
        ACONFIGURATION_DENSITY_DEFAULT | ACONFIGURATION_DENSITY_ANY | ACONFIGURATION_DENSITY_NONE => 1.0,
        dots => (f64::from(dots) / f64::from(ACONFIGURATION_DENSITY_MEDIUM)).clamp(0.5, 8.0),
    }
}

/// A property of the system; empty if there is none.
fn property(name: &CStr) -> String {
    let mut value = [0u8; PROP_VALUE_MAX];
    // SAFETY: the name ends, and the value has the room that it may need, its end included.
    unsafe { __system_property_get(name.as_ptr(), value.as_mut_ptr() as *mut c_char) };
    let value = CStr::from_bytes_until_nul(&value).unwrap_or(c"");
    value.to_string_lossy().into_owned()
}

// --- What the program sees.

/// See the crate documentation.
pub struct Window {
    shared: Arc<Shared>,
    /// The number of the window that is drawn into.
    held: Option<u64>,
    /// The size of the pictures for it and how many of their pixels are along a point, and how many of them there may
    /// be across.
    size: (u32, u32),
    density: f64,
    most_across: u32,
    /// What the system had said when the program looked last.
    started: bool,
    refresh: Option<Duration>,
    /// Nothing has been drawn into this surface yet.
    fresh: bool,
    /// The last picture asked for when the program began the present one, and the last one shown.
    asked: u64,
    shown: u64,
    /// A window that could not be drawn into, and when to try again.
    refused: Option<(u64, Instant)>,
    /// How often that has happened since there was a picture last, and when the log last had a line
    /// about it.
    failures: u32,
    complained: Option<Instant>,
    title: String,
    /// Changes places with the ones of the system, so that nothing is ever allocated.
    events: Vec<Event>,
    /// There was a picture that was [painted by hand](Self::paint).
    #[cfg(feature = "debug")]
    by_hand: bool,
    /// It belongs to the program's thread.
    _of_this_thread: PhantomData<*mut c_void>,
}

/// A picture has no more pixels than this across the screen, along its shorter side, if nobody asks for all of them
/// ([`WindowConfig::high_density`]). The display enlarges it, with hardware of its own as a rule. Phones that have 1440
/// come with as many set, and for a GPU they are 44 % less: the first real one needed 20 ms for all of its 4.5 million.
const MOST_ACROSS: u32 = 1080;
/// What has not worked is tried again after this time, then after twice as long, and so on...
const SOON: Duration = Duration::from_millis(50);
/// ...until it has not worked so many times without a picture in between, which takes three seconds.
const ENOUGH: u32 = 7;
/// The log has no more than one line about it in this time.
const COMPLAINS_AFTER: Duration = Duration::from_secs(1);

// A source for surfaces cannot leave this thread. So when the thread has ended nobody has the
// address of a window, and only then are they given back (`on_destroy`).
const _: () = {
    trait Either<T> {
        const OK: () = ();
    }
    impl<T: ?Sized> Either<()> for T {}
    impl<T: ?Sized + Send> Either<u8> for T {}
    // (If it could, there would be two ways to read this, and it would not compile.)
    <SurfaceSource as Either<_>>::OK
};

impl Window {
    /// Waits until the system gives the activity its window. All of the configuration is the
    /// system's business here, but for how many of its pixels are drawn.
    pub fn open(config: &WindowConfig) -> Result<Self, WindowError> {
        let is_first = HERE.with(|[_, opened]| opened.replace(1) == 0);
        let shared = here(Arc::clone).filter(|_| is_first).ok_or(WindowError::NotMainThread)?;
        let mut state = shared.state.lock();
        let given = loop {
            if state.leaving {
                return Err(WindowError::System("the activity ended before it had one"));
            }
            match state.window {
                Some(given) if given.has_area() => break given,
                _ => state.wait(),
            }
        };
        state.in_use = true;
        let mut window = Self {
            held: Some(given.serial),
            size: given.size,
            density: shared.density,
            most_across: if config.high_density { u32::MAX } else { MOST_ACROSS },
            started: state.started,
            refresh: state.refresh,
            fresh: true,
            asked: 0,
            shown: 0,
            refused: None,
            failures: 0,
            complained: None,
            title: String::with_capacity(128),
            events: Vec::with_capacity(MOST_EVENTS),
            #[cfg(feature = "debug")]
            by_hand: false,
            shared: shared.clone(),
            _of_this_thread: PhantomData,
        };
        drop(state);
        window.fits(given.size);
        Ok(window)
    }

    /// Pictures are for a window of this size from now on.
    fn fits(&mut self, window: (u32, u32)) {
        let across = |(width, height): (u32, u32)| f64::from(width.min(height));
        self.size = size_at_most(window, self.most_across);
        self.density = self.shared.density * across(self.size) / across(window);
    }

    /// Hands everything that happened since the last call to `sink`, in order. Does not wait.
    pub fn poll(&mut self, mut sink: impl FnMut(Event)) {
        let mut state = self.shared.state.lock();
        core::mem::swap(&mut self.events, &mut state.events);
        state.news = false;
        let leaving = state.leaving;
        (self.started, self.refresh) = (state.started, state.refresh);
        drop(state);
        self.events.drain(..).for_each(&mut sink);
        if leaving {
            sink(Event::CloseRequested);
        }
    }

    /// Sleeps until something happens or `at_most` has passed, or until it is time to try a window
    /// again that could not be drawn into. As long as nobody can see the window it sleeps until
    /// something happens. Returns whether something has.
    pub fn wait(&mut self, at_most: Duration) -> bool {
        let begin = Instant::now();
        let mut state = self.shared.state.lock();
        let next_try = self.next_try(&state).map(|then| then.saturating_duration_since(begin));
        let at_most = next_try.map_or(at_most, |rest| at_most.min(rest));
        while !state.news {
            if state.started {
                let Some(rest) = at_most.checked_sub(begin.elapsed()) else { return false };
                #[cfg(feature = "debug")]
                let rest = debug::sleeps(self.shared.activity, rest);
                state.wait_for(rest);
            } else {
                state.wait();
            }
        }
        state.news = false;
        true
    }

    /// Has `change` follow what there is to draw into: `None`, let go of it; `Some`, take this
    /// instead. Returns whether there is anything.
    ///
    /// The system waits until the program has let go. So this has to be called often: before each
    /// picture, and whenever [`wait`](Self::wait) returns. If `change` cannot let go, the program
    /// has to end; that lets go of everything.
    pub fn follow_surface<E: fmt::Display>(&mut self, mut change: impl FnMut(Option<SurfaceSource>) -> Result<(), E>) -> Result<bool, E> {
        let there = self.shared.state.lock().window.map(|given| given.serial);
        if self.held == there {
            return Ok(there.is_some());
        }
        if self.held.is_some() {
            change(None)?;
            self.let_go();
        }
        let mut state = self.shared.state.lock();
        // (It may be another one by now, or none.)
        let Some(given) = state.window.filter(Given::has_area) else { return Ok(false) };
        if self.next_try(&state).is_some_and(|then| Instant::now() < then) {
            return Ok(false);
        }
        state.in_use = true;
        drop(state);
        (self.held, self.fresh) = (Some(given.serial), true);
        self.fits(given.size);
        match change(Some(self.surface_of(given))) {
            Ok(()) => Ok(true),
            Err(why) => {
                if self.surface_lost(format_args!("{why}")) {
                    Ok(false)
                } else {
                    Err(why)
                }
            }
        }
    }

    /// When to try the window again that there is, if it could not be drawn into.
    fn next_try(&self, state: &State) -> Option<Instant> {
        let given = state.window.filter(Given::has_area)?;
        let refused = self.refused.filter(|(serial, _)| *serial == given.serial && self.held.is_none());
        refused.map(|(_, then)| then)
    }

    fn let_go(&mut self) {
        (self.held, self.size) = (None, (0, 0));
        self.shared.state.lock().in_use = false;
        self.shared.state.wake();
    }

    /// The surface was lost while it was drawn into, or could not be made, and `why`. The system takes
    /// such a window away, as a rule, and gives another one. If it does not, this one is tried again
    /// after a while. ([`follow_surface`](Self::follow_surface) gives it.)
    ///
    /// The program does not draw into it any more when it calls this. Returns whether it should go on:
    /// not if this has happened again and again, and there was no picture in between.
    pub fn surface_lost(&mut self, why: fmt::Arguments<'_>) -> bool {
        if let Some(serial) = self.held {
            self.failures += 1;
            let (now, pause) = (Instant::now(), SOON * (1 << (self.failures.min(ENOUGH) - 1)));
            self.refused = now.checked_add(pause).map(|then| (serial, then));
            if self.complained.is_none_or(|then| now.saturating_duration_since(then) >= COMPLAINS_AFTER) {
                self.complained = Some(now);
                note(format_args!("has lost its surface ({} in a row): {why}", self.failures));
            }
            self.let_go();
        }
        self.failures < ENOUGH
    }

    /// Whether this is a device that people hold in their hands, and turn around. The system gives
    /// the program what there is to draw on, with the size that it has, and takes it away again:
    /// another size is another surface.
    pub fn is_handheld(&self) -> bool {
        true
    }

    /// Whether the system waits for an image of the display as long as it takes, whatever it was told, and
    /// says so in the log each time: Android 10 does ([its
    /// source](https://android.googlesource.com/platform/frameworks/native/+/refs/heads/android10-release/vulkan/libvulkan/swapchain.cpp)).
    pub fn waits_without_a_limit(&self) -> bool {
        self.is_android_10()
    }

    /// The oldest one that this runs on, with two faults of its own ([`SurfaceSource::not_asked`] is about the other).
    fn is_android_10(&self) -> bool {
        self.shared.level == 29
    }

    /// Whether the system waits for a picture, or has a new window that has never had one.
    pub fn wants_picture(&mut self) -> bool {
        let state = self.shared.state.lock();
        // What is drawn into a window that is of another size by now is not what it waits for.
        if state.window.is_some_and(|given| Some(given.serial) == self.held) {
            self.asked = state.asked;
        }
        self.fresh || self.asked > self.shown
    }

    /// The picture that was begun after the last [`wants_picture`](Self::wants_picture) is on show.
    pub fn picture_shown(&mut self) {
        (self.fresh, self.failures) = (false, 0);
        #[cfg(feature = "debug")]
        debug::shown(self.shared.activity);
        if self.shown != self.asked {
            self.shown = self.asked;
            self.shared.state.lock().shown = self.asked;
            self.shared.state.wake();
        }
    }

    /// The size in pixels of a picture for the window, or nothing while there is none. A window that has more than
    /// 1080 across is larger itself, unless it was opened to have every pixel drawn ([`WindowConfig::high_density`]).
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// How many of those pixels there are along a point.
    pub fn density(&self) -> f64 {
        self.density
    }

    /// Size in points, the unit of [`Touch`].
    pub fn size_in_points(&self) -> (f64, f64) {
        (f64::from(self.size.0) / self.density(), f64::from(self.size.1) / self.density())
    }

    /// Whether anybody can see it.
    pub fn is_visible(&self) -> bool {
        self.started && self.held.is_some()
    }

    /// How often the screen can show a new picture, per second. 60 when it does not say.
    pub fn refresh_rate(&self) -> f64 {
        self.refresh.map_or(60.0, |refresh| 1.0 / refresh.as_secs_f64())
    }

    /// How long it shows a picture at the least, if it says so.
    pub fn refresh(&self) -> Option<Duration> {
        self.refresh
    }

    /// Does nothing for so long, whatever happens meanwhile: [`poll`](Self::poll) tells of it afterwards.
    pub fn pause(&self, time: Duration) {
        let begin = Instant::now();
        let mut state = self.shared.state.lock();
        while let Some(rest) = time.checked_sub(begin.elapsed()).filter(|rest| !rest.is_zero()) {
            state.wait_for(rest);
        }
    }

    /// From now on the screen stays on for as long as people can see the window, also if nobody
    /// touches it.
    pub fn keep_screen_on(&self) {
        // SAFETY: the activity is there as long as this thread is; any thread may call this.
        unsafe { ANativeActivity_setWindowFlags(self.shared.activity, AWINDOW_FLAG_KEEP_SCREEN_ON, 0) };
    }

    /// What the program has [kept](Self::keep) when it was here last, with the same options. It comes
    /// from outside, and may be anything.
    pub fn kept(&self) -> Option<Vec<u8>> {
        Some(self.shared.state.lock().for_later.clone()).filter(|kept| !kept.is_empty())
    }

    /// Keeps this for the next time, in the place of what was kept before: the system may end the
    /// program whenever nobody looks at it, without another word, and start it again when somebody
    /// does. There is room for 255 bytes.
    pub fn keep<const SIZE: usize>(&self, what: &[u8; SIZE]) {
        const { assert!(SIZE <= MOST_KEPT) };
        let mut state = self.shared.state.lock();
        state.for_later.clear();
        state.for_later.extend_from_slice(what);
    }

    /// Where the engine presents its first pictures. Later ones may go elsewhere:
    /// [`follow_surface`](Self::follow_surface).
    pub fn surface(&self) -> SurfaceSource {
        #[cfg(feature = "debug")]
        // SAFETY: the activity is there as long as this thread is.
        unsafe {
            debug::without_a_page(self.shared.activity, self.shared.level);
        }
        let window = self.shared.state.lock().kept.last().copied().unwrap_or(null_mut());
        // SAFETY: a window has been given before this could be opened, and stays in memory until
        // this thread has ended, which a source cannot leave (see above). No other graphics
        // library is in this program.
        self.as_it_is_here(unsafe { SurfaceSource::android(window as *mut c_void) })
    }

    fn surface_of(&self, given: Given) -> SurfaceSource {
        // SAFETY: as in `surface`.
        self.as_it_is_here(unsafe { SurfaceSource::android(given.window as *mut c_void) })
    }

    fn as_it_is_here(&self, source: SurfaceSource) -> SurfaceSource {
        let source = source.at_most(self.most_across);
        if self.is_android_10() { source.not_asked() } else { source }
    }

    /// There is no title: what it would say goes to the log, when it is something new.
    pub fn set_title(&mut self, title: &str) {
        if self.title != title {
            self.title.clear();
            self.title.push_str(title);
            #[cfg(not(feature = "debug"))]
            log(format_args!("{title}"));
            #[cfg(feature = "debug")]
            write_in_passing(format_args!("{title}"));
        }
    }

    /// The size is the system's business.
    pub fn set_size(&mut self, _: u32, _: u32) {}

    // --- Input as if from the user.

    pub fn post_key(&self, key: Key, down: bool) {
        self.shared.tell(|state| state.push(Event::Key { key, down }));
    }

    pub fn post_drag(&self, dx: f64, dy: f64) {
        self.shared.tell(|state| state.push(Event::Drag { dx, dy }));
    }

    pub fn post_close(&self) {
        // SAFETY: the activity is there as long as this thread is; any thread may call this.
        unsafe { ANativeActivity_finish(self.shared.activity) };
    }
}

#[cfg(feature = "debug")]
impl Window {
    /// A picture that is painted by hand, for a page that has nothing to do with the GPU
    /// ([`last_start_failed`](crate::debug::last_start_failed)). To be called before each [`wait`](Self::wait): this follows the
    /// window as [`follow_surface`](Self::follow_surface) does, and has somebody paint if there is something to paint: because the
    /// page `is_new`, or the window is, or the system wants a picture. The picture is as large as [`size`](Self::size) says.
    ///
    /// Whether that is possible. If the very first one is not, the log says why, and the program goes its usual way: all is as
    /// after [`open`](Self::open). It is not possible either in a start that has gone that way before, by this or by
    /// [`surface`](Self::surface), or that is not there to say anything of the last one. Once one was shown Vulkan cannot have the
    /// window any more, so the program ends with the page, or when this says what is wrong.
    pub fn paint(&mut self, is_new: bool, painter: &mut crate::debug::Painter<'_>) -> Result<bool, String> {
        // (From then on Vulkan may have the window, and the processor cannot have it as well.)
        if !self.by_hand && debug::last_start_failed().is_none() {
            return Ok(false);
        }
        if !self.follow_surface(|_| Ok::<(), String>(()))? || !(self.wants_picture() || is_new) {
            return Ok(true);
        }
        // (If it is being taken away, there will be another one, and this comes again.)
        let given = self.shared.state.lock().window.filter(|given| Some(given.serial) == self.held);
        let Some(given) = given else { return Ok(true) };
        // SAFETY: the system has given it, and waits with taking it away until this thread lets go of it, which it does not do here.
        match unsafe { debug::paint(given.window, given.size, self.size, painter) } {
            Ok(()) => {
                self.picture_shown();
                if !core::mem::replace(&mut self.by_hand, true) {
                    debug::ask_the_system();
                }
                Ok(true)
            }
            Err(why) if self.by_hand => {
                if self.surface_lost(format_args!("{why}")) {
                    Ok(true)
                } else {
                    Err(why)
                }
            }
            Err(why) => {
                note(format_args!("nothing is painted by hand: {why}"));
                // SAFETY: the activity is there as long as this thread is.
                unsafe { debug::go_the_usual_way(self.shared.activity, self.shared.level) };
                Ok(false)
            }
        }
    }

    /// Puts all that was collected into one text file in Download/Atlas. With [`Share`](crate::debug::Export::Share)
    /// the phone then asks whom to give it to. Returns the file's name, or why there is none.
    ///
    /// `about` comes first in it: what the program says of itself and of the GPU.
    /// This takes as long as it takes: most of it is Android's, which is asked for its own log.
    pub fn export(&self, how: crate::debug::Export, about: &str) -> Result<String, String> {
        // SAFETY: the activity is there as long as this thread is.
        let result = unsafe { debug::export(self.shared.activity, self.shared.level, how, about) };
        match &result {
            Ok(name) => note(format_args!("all of the log is in Download/Atlas/{name}")),
            Err(why) => note(format_args!("{why}")),
        }
        result
    }

    /// How much the phone slows down what runs on it because it is hot, if it says so: `none`, `light`, `moderate`, `severe` or
    /// worse, from Android 11 on.
    pub fn heat(&self) -> Option<&'static str> {
        debug::heat()
    }

    /// Takes [`keep_screen_on`](Self::keep_screen_on) back. (Only the debug package goes on after it has measured everything.)
    pub fn let_screen_go_dark(&self) {
        // SAFETY: as there.
        unsafe { ANativeActivity_setWindowFlags(self.shared.activity, 0, AWINDOW_FLAG_KEEP_SCREEN_ON) };
    }
}

#[cfg(feature = "debug")]
pub(crate) use debug::last_start_failed;

/// See [`crate::debug::crash`].
#[cfg(feature = "debug")]
pub(crate) fn crash() {
    #[cfg(feature = "stand-in")]
    stand_in::crash(&stand_in::Crash::on_purpose());
    // SAFETY: nothing is at address 8 in any process. So nothing is changed, and the system ends the program: that is
    // what this is for. (In Rust itself such a write means nothing at all. To the processor it does.)
    #[cfg(all(not(feature = "stand-in"), target_arch = "aarch64"))]
    unsafe {
        core::arch::asm!("str wzr, [{at}]", at = in(reg) 8usize);
    }
    // SAFETY: as above.
    #[cfg(all(not(feature = "stand-in"), target_arch = "x86_64"))]
    unsafe {
        core::arch::asm!("mov dword ptr [{at}], 0", at = in(reg) 8usize);
    }
}

// --- The log.

/// Under this name the program is found in the log: `adb logcat -s atlas`.
const TAG: &CStr = c"atlas";

/// Text on its way to the log, a line at a time. A line that is too long goes on in the next.
struct Line {
    /// How much it matters. (Some phones leave out what matters little.)
    priority: c_int,
    text: [u8; 1000],
    length: usize,
    /// It is said again and again, and is no news.
    #[cfg(feature = "debug")]
    in_passing: bool,
}

impl Line {
    fn send(&mut self) {
        if self.length > 0 {
            self.text[self.length] = 0;
            // SAFETY: both end: there is always room for a last zero, and none comes before it.
            unsafe { __android_log_write(self.priority, TAG.as_ptr(), self.text.as_ptr() as *const c_char) };
            #[cfg(feature = "debug")]
            {
                let line = &self.text[..self.length];
                debug::keep(line, self.priority == ANDROID_LOG_ERROR, self.in_passing);
                if !self.in_passing {
                    crate::debug::collect(line);
                }
            }
        }
        self.length = 0;
    }
}

impl fmt::Write for Line {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for c in text.chars() {
            if self.length + c.len_utf8() >= self.text.len() || c == '\n' {
                self.send();
            }
            if c != '\n' && c != '\0' {
                self.length += c.encode_utf8(&mut self.text[self.length..]).len();
            }
        }
        Ok(())
    }
}

/// Writes lines to the log.
fn note(what: fmt::Arguments<'_>) {
    write(ANDROID_LOG_INFO, what);
}

fn write(priority: c_int, what: fmt::Arguments<'_>) {
    let mut line = Line {
        priority,
        text: [0; 1000],
        length: 0,
        #[cfg(feature = "debug")]
        in_passing: false,
    };
    let _ = fmt::Write::write_fmt(&mut line, what);
    line.send();
}

/// The same of what is said twice a second for as long as something moves. The last lines, for a panel, do without it: they
/// are for what happens, and the panel shows the same.
#[cfg(feature = "debug")]
fn write_in_passing(what: fmt::Arguments<'_>) {
    let mut line = Line { priority: ANDROID_LOG_INFO, text: [0; 1000], length: 0, in_passing: true };
    let _ = fmt::Write::write_fmt(&mut line, what);
    line.send();
}

/// Ends the program because something in it is wrong. The log says what and where: nothing else would.
/// This is what the library that Android loads has to call from its `#[panic_handler]`.
#[cfg(target_os = "android")]
pub fn failed(what: &core::panic::PanicInfo<'_>) -> ! {
    use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    /// How many times. To say it may fail as well, which must not go on for ever.
    static FAILED: AtomicUsize = AtomicUsize::new(0);
    if FAILED.fetch_add(1, Relaxed) < 2 {
        say_why(what);
    }
    atlas_sys::fail(what)
}

/// What a program that fails has to say goes to the log, before it is gone.
fn say_why(what: &dyn fmt::Display) {
    write(ANDROID_LOG_ERROR, format_args!("{what}"));
}

/// Writes lines to the system's log, where programs have no other place to write to. Returns
/// whether it did: on the thread of an activity's program.
pub fn log(what: fmt::Arguments<'_>) -> bool {
    is_here() && {
        note(what);
        true
    }
}

/// The same of what went wrong: as an error, which is there when only errors are looked for.
pub fn log_error(what: fmt::Arguments<'_>) -> bool {
    is_here() && {
        write(ANDROID_LOG_ERROR, what);
        true
    }
}

/// The Java of this process, for whoever needs something that nobody else on a phone has. `None` where no program of an activity
/// runs.
#[cfg(feature = "internet")]
pub fn java() -> Option<atlas_sys::java::Machine> {
    // SAFETY: the activity is there for as long as its program runs, and what it has is the Java of the process, which is there for
    // as long as that.
    here(|shared| unsafe { atlas_sys::java::Machine::new((*shared.activity).vm.cast(), shared.level) })
}

/// The folder for what this program knows of this phone alone, which may have to be made first. `None` where no program of an activity runs,
/// or if Android has no folder for it.
///
/// It is the one beside [`folder_of`] that Android leaves out when it makes a copy of what a program has, or moves that to another
/// phone. (`Context.getNoBackupFilesDir()` has this name for it, on every Android so far.)
#[cfg(feature = "internet")]
pub fn folder() -> Option<atlas_sys::Path> {
    // SAFETY: the activity is there for as long as its program runs.
    let folder = here(|shared| unsafe { folder_of(shared.activity) }).filter(|folder| !folder.as_bytes().is_empty())?;
    Some(folder.parent().join("no_backup"))
}

/// Whether a program is on show, for whoever is not on its thread and has to know. This may be there for longer than the program.
#[cfg(feature = "internet")]
pub struct OnShow(Arc<Shared>);

#[cfg(feature = "internet")]
impl OnShow {
    /// Whether people can see it now, or could in a moment: it has a window, and it is between `onStart` and `onStop`. Once either
    /// of the two calls has returned that end this it is over.
    pub fn is(&self) -> bool {
        let state = self.0.state.lock();
        state.started && state.window.is_some()
    }
}

/// Whether the program of this thread is on show. `None` where no program of an activity runs.
#[cfg(feature = "internet")]
pub fn on_show() -> Option<OnShow> {
    here(|shared| OnShow(shared.clone()))
}

/// The same, for whoever has an activity. It has nothing in it if there is none.
///
/// # Safety
/// `activity` is there, as the system has made it.
#[cfg(any(feature = "internet", feature = "debug"))]
unsafe fn folder_of(activity: *mut ANativeActivity) -> atlas_sys::Path {
    // SAFETY: per the contract above. It is a text that ends, or null.
    let folder = unsafe {
        let folder = (*activity).internalDataPath;
        if folder.is_null() { c"" } else { CStr::from_ptr(folder) }
    };
    atlas_sys::Path::from(folder.to_bytes())
}
