//! What only the debug package asks of a phone, played like all the rest: a folder, the time of day, and what the system does
//! when a thread has crashed.

use super::*;
use crate::ndk::debug::*;
use core::ffi::c_long;
use core::ops::Range;
use core::sync::atomic::AtomicI32;

/// The number of the last process or thread, on any phone: each has another one.
static LAST_NUMBER: AtomicI32 = AtomicI32::new(4000);

fn new_number() -> c_int {
    LAST_NUMBER.fetch_add(1, Ordering::Relaxed) + 1
}

thread_local! {
    static THREAD: c_int = new_number();
}

/// Where the library with the program is on this phone.
pub const LIBRARY: Range<usize> = 0x7a_1000_0000..0x7a_1012_3000;

/// What the system knows of a signal, in as many bytes as it takes.
type Info = [u64; 16];

/// A signal for a thread, and what that was doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crash {
    pub signal: c_int,
    /// Above 0 if the processor or the system has said that something was wrong. Else somebody has sent it.
    pub code: c_int,
    /// Which address was asked for; or which process it was.
    pub address: u64,
    /// x0 to x30.
    pub registers: [u64; 31],
    pub stack: u64,
    pub instruction: u64,
}

impl Crash {
    /// What `debug::crash` does: it writes to the address 8.
    pub fn on_purpose() -> Self {
        let (registers, stack) = (core::array::from_fn(|n| n as u64), 0x7f_f000_0000);
        Self { signal: SIGSEGV, code: 1, address: 8, registers, stack, instruction: LIBRARY.start as u64 + 0x1234 }
    }
}

/// What Android has reported of a crash, after which there is no program any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub signal: c_int,
    pub code: c_int,
    pub address: u64,
    /// In which thread, and how long the log was by then that the program keeps itself.
    pub thread: c_int,
    pub log: u64,
}

type Hook = Box<dyn FnOnce() + Send>;

/// What the program does that reads the log of the system, when it is started.
#[derive(Clone, Debug)]
pub enum Reader {
    /// It says half of this at once, and the rest before it ends, which is after so many looks at it, with this status: 0 if all
    /// is well.
    Says { lines: String, looks: usize, status: c_int },
    /// It says this and does not end.
    Hangs { lines: String },
    /// It says this and ends, but the system has not kept how.
    Lost { lines: String },
    /// It cannot be started, and this is why.
    Missing(c_int),
}

impl Default for Reader {
    fn default() -> Self {
        Self::Says { lines: String::new(), looks: 0, status: 0 }
    }
}

/// What another program does first with its files: a file under a number, and a number that stands for another one as well.
#[derive(PartialEq, Eq)]
enum FirstOfAll {
    Open(c_int, PathBuf, c_int, u32),
    Same(c_int, c_int),
}

/// Another program that was started.
struct Child {
    /// It ends after so many looks at it, with this status, or was to be ended by then.
    looks: usize,
    /// (`None`: nobody gets to know.)
    status: Option<c_int>,
    hangs: bool,
    /// What it still has to say, and where to.
    rest: Option<(PathBuf, String)>,
}

/// What is painted by hand into a window.
#[derive(Default)]
pub(super) struct Canvas {
    /// The size and the kind of the pictures, as the program wants them: 0 where it has said nothing.
    wanted: [i32; 3],
    /// The window is the processor's, for as long as it is there.
    is_in_use: bool,
    open: Option<Open>,
}

impl Canvas {
    /// Vulkan can have the window, and finds it as an activity gets it.
    pub fn is_untouched(&self) -> bool {
        !self.is_in_use && self.wanted == [0; 3]
    }
}

/// The picture that is being painted.
struct Open {
    size: (usize, usize),
    row: usize,
    /// How much of the memory is the picture's, row by row with what is between them. What is behind it is nobody's, and still has
    /// [`NOBODYS`] in it at the end.
    own: usize,
    memory: Vec<u32>,
}

const NOBODYS: u32 = 0xdead_beef;

/// What a window gives to whoever paints by hand. It says so with each picture, and need not go by what they have asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sheet {
    pub size: (i32, i32),
    /// So many pixels are from one row to the next.
    pub row: i32,
    /// One of `WINDOW_FORMAT_…`, or none that anybody knows.
    pub kind: i32,
    pub has_memory: bool,
}

/// A picture that was painted by hand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Painted {
    /// How many there have been on this phone with this one.
    pub count: usize,
    pub size: (usize, usize),
    /// Row by row, with nothing between them.
    pub pixels: Vec<u32>,
}

pub(super) struct Things {
    pub folder: Option<PathBuf>,
    pub room: Option<u64>,
    pub long_enough: Option<Duration>,
    /// The last picture that was painted by hand, and for how many more there is no memory.
    painted: Option<Painted>,
    no_canvas: usize,
    /// What windows give in the place of what they were asked for.
    sheet: Option<Sheet>,
    maps: Option<PathBuf>,
    ahead: i64,
    /// The number of the one process that there is.
    pid: c_int,
    /// Whom the system calls for a signal.
    actions: HashMap<c_int, Action>,
    /// Signals on their way, each with the thread that it is for.
    sent: Vec<(c_int, c_int, Info)>,
    reports: Vec<Report>,
    /// What is to happen when a function is called, and in which call from now on.
    hooks: HashMap<&'static str, (usize, Hook)>,
    /// How long all threads together wanted to sleep.
    slept: Duration,
    reader: Reader,
    /// How often that was started; who still runs, for how many looks, and how it ends; and what the next one is to do first.
    started: usize,
    children: HashMap<c_int, Child>,
    first_of_all: HashMap<usize, Vec<FirstOfAll>>,
    pub java: java::Java,
    /// How hot the phone is, and who wants to know. (`None`: it does not know itself.)
    heat: Option<c_int>,
    listeners: Vec<(AThermal_StatusCallback, usize)>,
}

impl Default for Things {
    fn default() -> Self {
        Self::new(None, None, 0, Reader::default())
    }
}

impl Things {
    pub fn new(folder: Option<PathBuf>, maps: Option<PathBuf>, ahead: i64, reader: Reader) -> Self {
        let own = |signal| {
            let handler: unsafe extern "C" fn(c_int, *mut siginfo_t, *mut c_void) = androids_own;
            let flags = SA_SIGINFO | SA_ONSTACK | SA_EXPOSE_TAGBITS;
            (signal, Action { sa_flags: flags, sa_sigaction: Some(handler), sa_mask: sigset_t { sig: [0] }, sa_restorer: None })
        };
        Self {
            folder,
            room: None,
            long_enough: None,
            painted: None,
            no_canvas: 0,
            sheet: None,
            ahead,
            maps,
            pid: new_number(),
            actions: [SIGABRT, SIGBUS, SIGFPE, SIGILL, SIGSEGV, SIGSYS, SIGTRAP].map(own).into(),
            // (Whoever counts what a crash takes of memory is not to find any of this.)
            sent: Vec::with_capacity(16),
            reports: Vec::with_capacity(16),
            hooks: HashMap::new(),
            slept: Duration::ZERO,
            reader,
            started: 0,
            children: HashMap::new(),
            first_of_all: HashMap::new(),
            java: java::Java::default(),
            heat: Some(ATHERMAL_STATUS_NONE),
            listeners: Vec::new(),
        }
    }

    /// Other programs that nobody has waited for, and lists that were not given back.
    pub fn left(&self) -> usize {
        self.children.len() + self.first_of_all.len()
    }
}

/// Who makes Android's own report of a crash, and ends the program.
unsafe extern "C" fn androids_own(signal: c_int, info: *mut siginfo_t, _: *mut c_void) {
    let android = android();
    let mut things = android.things();
    // SAFETY: as `Android::signal` has made it.
    let (code, address) = unsafe { (SI_CODE.read(info.cast()), SI_ADDR.read(info.cast())) };
    let log = things.debug.folder.as_ref().and_then(|folder| std::fs::metadata(folder.join("log.0")).ok()).map_or(0, |log| log.len());
    things.debug.reports.push(Report { signal, code, address, thread: THREAD.with(|number| *number), log });
}

/// A function of the system is called: this may be the time for what was to happen in such a call.
fn passing(function: &'static str) {
    let android = android();
    let mut things = android.things();
    let hooks = &mut things.debug.hooks;
    match hooks.get_mut(function) {
        Some((calls @ 2.., _)) => *calls -= 1,
        Some(_) => {
            let (_, hook) = hooks.remove(function).expect("it was there");
            drop(things);
            hook();
        }
        None => {}
    }
}

/// This thread crashes. Afterwards it goes on, which it would not on a phone.
pub fn crash(crash: &Crash) {
    android().signal(crash);
}

/// [`Model::long_enough`](super::Model::long_enough)
pub fn long_enough() -> Option<Duration> {
    android().things().debug.long_enough
}

/// Whether there is room on this phone for all that is in the program's folder by now: [`Model::room`](super::Model::room).
pub fn has_room() -> Result<(), atlas_sys::Error> {
    let android = android();
    let things = android.things();
    let files = things.debug.folder.iter().filter_map(|folder| std::fs::read_dir(folder).ok()).flatten();
    let there: u64 = files.filter_map(|file| file.ok()?.metadata().ok()).map(|about| about.len()).sum();
    if things.debug.room.is_some_and(|room| there > room) { Err(atlas_sys::Error::NO_ROOM) } else { Ok(()) }
}

/// The file in which this phone says what is where in memory.
pub fn maps() -> atlas_sys::Path {
    let file = android().things().debug.maps.clone().unwrap_or("/nowhere".into());
    (&file.into_os_string().into_encoded_bytes()).into()
}

impl Android {
    /// A signal comes to this thread. Whoever has asked for those is called. What that one sends to the same thread comes when
    /// it is done. If it has sent nothing, a processor that has come to a mistake comes to the same one again.
    fn signal(&self, crash: &Crash) {
        let (mut info, mut thread) = ([0u64; 16], [0u64; 600]);
        // The tag of a piece of memory is only for those who have asked for it.
        let with_tag = self.things().debug.actions[&crash.signal].sa_flags & SA_EXPOSE_TAGBITS != 0 || crash.code <= 0;
        let address = if with_tag { crash.address } else { crash.address & (u64::MAX >> 8) };
        // SAFETY: both have room for what the headers say, and nobody else has them.
        unsafe {
            SI_CODE.write(info.as_mut_ptr().cast(), crash.code);
            SI_ADDR.write(info.as_mut_ptr().cast(), address);
            REGISTERS.write(thread.as_mut_ptr().cast(), crash.registers);
            STACK_POINTER.write(thread.as_mut_ptr().cast(), crash.stack);
            INSTRUCTION.write(thread.as_mut_ptr().cast(), crash.instruction);
        }
        let number = THREAD.with(|number| *number);
        for _ in 0..10 {
            let things = self.things();
            let reports = things.debug.reports.len();
            let handler = things.debug.actions[&crash.signal].sa_sigaction;
            drop(things);
            let Some(handler) = handler else { return };
            // SAFETY: what the program has given for this, and what it is to be called with.
            unsafe { handler(crash.signal, info.as_mut_ptr().cast(), thread.as_mut_ptr().cast()) };
            let mut things = self.things();
            let sent = things.debug.sent.iter().position(|(to, ..)| *to == number).map(|at| things.debug.sent.remove(at));
            if let Some((_, signal, again)) = sent {
                assert_eq!((signal, again), (crash.signal, info), "another signal than the one that came was sent on");
            } else if things.debug.reports.len() > reports || crash.code <= 0 {
                return;
            }
        }
        panic!("the program crashes for ever");
    }
}

impl Phone {
    /// How often it has crashed by now.
    pub fn crashes(&self) -> usize {
        self.android.things().debug.reports.len()
    }

    /// How often the program that reads the log of the system was started.
    pub fn asked_for_its_log(&self) -> usize {
        self.android.things().debug.started
    }

    /// The last picture that the program has painted by hand, into whichever window.
    pub fn painted(&self) -> Option<Painted> {
        self.android.things().debug.painted.clone()
    }

    /// There is no memory for the next pictures that are painted by hand, so many of them.
    pub fn has_no_canvas(&self, times: usize) {
        self.android.things().debug.no_canvas = times;
    }

    /// From now on each window gives this to whoever paints by hand; with `None` what they ask for.
    pub fn gives(&self, sheet: Option<Sheet>) {
        self.android.things().debug.sheet = sheet;
    }

    /// The process of the program ends. Its activities have to be gone by then.
    pub fn ends(&self) {
        #[cfg(feature = "debug")]
        crate::android::debug::end();
    }

    /// The number of its one process.
    pub fn pid(&self) -> c_int {
        self.android.things().debug.pid
    }

    /// A thread of the program crashes: the one that calls this. Afterwards it goes on, which it would not on a phone.
    pub fn crash(&self, crash: &Crash) {
        self.android.signal(crash);
    }

    /// What Android has reported by now.
    pub fn reports(&self) -> Vec<Report> {
        self.android.things().debug.reports.clone()
    }

    /// How long the threads of the program wanted to sleep by now, all together. (On a busy machine it is longer.)
    pub fn slept(&self) -> Duration {
        self.android.things().debug.slept
    }

    /// This happens in the next call of the function with this name, on the thread that calls it.
    pub fn in_the_next(&self, function: &'static str, happens: impl FnOnce() + Send + 'static) {
        self.in_call(1, function, happens);
    }

    /// The same, but in the one after so many: 1 is the next one.
    pub fn in_call(&self, call: usize, function: &'static str, happens: impl FnOnce() + Send + 'static) {
        self.android.things().debug.hooks.insert(function, (call, Box::new(happens)));
    }
}

const THERMAL_MANAGER: usize = 0x30;

/// `WINDOW_FORMAT_RGB_565`: 5, 6 and 5 bits. An activity without Java has windows of this kind if it does not ask for another one.
const RGB_565: i32 = 4;

pub(super) unsafe extern "C" fn acquire_manager() -> *mut AThermalManager {
    if android().things().debug.heat.is_some() { THERMAL_MANAGER as *mut AThermalManager } else { null_mut() }
}

pub(super) unsafe extern "C" fn listen_to_heat(
    manager: *mut AThermalManager,
    callback: Option<AThermal_StatusCallback>,
    data: *mut c_void,
) -> c_int {
    let android = android();
    let mut things = android.things();
    let Some(callback) = callback.filter(|_| manager as usize == THERMAL_MANAGER) else {
        things.fault("AThermal_registerThermalStatusListener: no manager, or no callback".into());
        return 22;
    };
    things.debug.listeners.push((callback, data as usize));
    drop(things);
    tell_of_heat(&android);
    0
}

/// Tells all who want to know how hot it is, on a thread that the program has not made.
fn tell_of_heat(android: &Arc<Android>) {
    let things = android.things();
    let (heat, listeners) = (things.debug.heat.unwrap_or(-1), things.debug.listeners.clone());
    drop(things);
    let tell = move || {
        for (callback, data) in listeners {
            // SAFETY: registered with this, for as long as the process runs.
            unsafe { callback(data as *mut c_void, heat) };
        }
    };
    std::thread::spawn(tell).join().expect("whoever wants to know how hot it is failed");
}

impl Phone {
    /// It is so hot from now on; or does not know, if this is before the program starts.
    pub fn set_heat(&self, heat: Option<c_int>) {
        self.android.things().debug.heat = heat;
        tell_of_heat(&self.android);
    }
}

/// The functions that `ndk/debug.rs` declares.
#[allow(non_snake_case)]
pub mod system {
    use super::*;

    /// # Safety
    /// As the real one. So it is for all below.
    pub unsafe extern "C" fn localtime_r(moment: *const c_long, into: *mut Calendar) -> *mut Calendar {
        let ahead = android().things().debug.ahead;
        // SAFETY: per the contract of the real one there is a moment.
        let local = unsafe { *moment } + ahead;
        let (mut day, second) = (local.div_euclid(86_400), local.rem_euclid(86_400) as c_int);
        assert!(day >= 0, "a moment before there were phones");
        let (weekday, mut year, mut month) = ((day + 4) % 7, 1970, 0);
        let leaps = |year: i64| i64::from(year % 4 == 0 && (year % 100 != 0 || year % 400 == 0));
        while day >= 365 + leaps(year) {
            day -= 365 + leaps(year);
            year += 1;
        }
        let day_of_year = day;
        for days in [31, 28 + leaps(year), 31, 30, 31, 30, 31, 31, 30, 31, 30] {
            if day < days {
                break;
            }
            (day, month) = (day - days, month + 1);
        }
        let calendar = Calendar {
            tm_sec: second % 60,
            tm_min: second / 60 % 60,
            tm_hour: second / 3600,
            tm_mday: day as c_int + 1,
            tm_mon: month,
            tm_year: year as c_int - 1900,
            tm_wday: weekday as c_int,
            tm_yday: day_of_year as c_int,
            tm_isdst: 0,
            tm_gmtoff: ahead as c_long,
            tm_zone: c"HERE".as_ptr(),
        };
        // SAFETY: ...and room for what it is called.
        unsafe { into.write(calendar) };
        into
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn nanosleep(how_long: *const Pause, _: *mut Pause) -> c_int {
        // SAFETY: per the contract of the real one it is there.
        let how_long = unsafe { Duration::new((*how_long).tv_sec as u64, (*how_long).tv_nsec as u32) };
        android().things().debug.slept += how_long;
        passing("nanosleep");
        std::thread::sleep(how_long);
        0
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn getpid() -> c_int {
        android().things().debug.pid
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn gettid() -> c_int {
        passing("gettid");
        THREAD.with(|number| *number)
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn sigaction(signal: c_int, action: *const Action, before: *mut Action) -> c_int {
        let android = android();
        let mut things = android.things();
        let Some(there) = things.debug.actions.get_mut(&signal) else {
            things.fault(format!("sigaction: signal {signal} is nothing that ends a program"));
            return -1;
        };
        // SAFETY: per the contract of the real one both are there, or null. (None of it has to be given back.)
        unsafe {
            if !before.is_null() {
                before.write(core::ptr::read(there));
            }
            if !action.is_null() {
                *there = action.read();
            }
        }
        // It has to hear what the system knows, on a stack that is not full, and the same signal has to wait meanwhile.
        if (there.sa_flags, there.sa_mask.sig, there.sa_sigaction.is_some()) != (SA_SIGINFO | SA_ONSTACK | SA_EXPOSE_TAGBITS, [0], true) {
            things.fault(format!("sigaction: signal {signal} goes to nobody, or not like this"));
        }
        0
    }

    /// Only for the one call that is needed. (The real one takes as many arguments as the call has.)
    ///
    /// # Safety
    /// See above.
    pub unsafe extern "C" fn syscall(number: c_long, pid: c_int, thread: c_int, signal: c_int, info: *mut siginfo_t) -> c_long {
        let android = android();
        let mut things = android.things();
        if number != SYS_rt_tgsigqueueinfo || pid != things.debug.pid || thread != THREAD.with(|number| *number) {
            things.fault(format!("syscall: {number} for thread {thread} of process {pid}"));
            return -1;
        }
        // SAFETY: per the contract of the real one it is there, as `Android::signal` has made it.
        let info = unsafe { info.cast::<Info>().read() };
        things.debug.sent.push((thread, signal, info));
        0
    }

    /// The window at this address, for somebody who paints. (It is not enough that somebody still knows it.)
    fn canvas<'a>(things: &'a mut super::super::Things, who: &str, window: *mut ANativeWindow) -> Option<&'a mut WindowState> {
        if !things.window(who, window as usize)?.given {
            things.fault(format!("{who}: the window was taken away"));
            return None;
        }
        things.windows.get_mut(&(window as usize))
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn ANativeWindow_setBuffersGeometry(window: *mut ANativeWindow, width: i32, height: i32, format: i32) -> i32 {
        let android = android();
        let mut things = android.things();
        let Some(window) = canvas(&mut things, "ANativeWindow_setBuffersGeometry", window) else { return -19 };
        if width < 0 || height < 0 || (width == 0) != (height == 0) {
            return -22;
        }
        window.canvas.wanted = [width, height, format];
        0
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn ANativeWindow_lock(
        window: *mut ANativeWindow,
        picture: *mut ANativeWindow_Buffer,
        changed: *mut ARect,
    ) -> i32 {
        let android = android();
        let mut things = android.things();
        if things.debug.no_canvas > 0 {
            things.debug.no_canvas -= 1;
            return -12;
        }
        let sheet = things.debug.sheet;
        let Some(window) = canvas(&mut things, "ANativeWindow_lock", window) else { return -19 };
        let (shape, canvas) = (window.shape, &mut window.canvas);
        let [width, height, format] = canvas.wanted;
        let size = if width == 0 { (shape.width, shape.height) } else { (width, height) };
        let kind = if format == 0 { RGB_565 } else { format };
        // (The chips of phones like rows of so many bytes. And here there is always something between them.)
        let row = (size.0 as usize + 1).next_multiple_of(64) as i32;
        let Sheet { size: (width, height), row, kind, has_memory } = sheet.unwrap_or(Sheet { size, row, kind, has_memory: true });
        // (Of the last row there is no more than what one sees. Where a picture cannot be painted all of it is nobody's, and it is as
        // much as somebody would write who does not know that.)
        let [across, down, row_long] = [width, height, row].map(|long| long.max(0) as usize);
        let is_right = kind == WINDOW_FORMAT_RGBA_8888 && has_memory && width > 0 && height > 0 && row >= width;
        let own = if is_right { row_long * (down - 1) + across } else { 0 };
        let mut memory = vec![NOBODYS; row_long.max(across) * down + 64];
        let bits = if has_memory { memory.as_mut_ptr().cast() } else { null_mut() };
        canvas.is_in_use = true;
        let was_open = canvas.open.replace(Open { size: (across, down), row: row_long, own, memory }).is_some();
        if was_open || !changed.is_null() {
            things.fault("ANativeWindow_lock: one after the other, and all of it".into());
            return -38;
        }
        // SAFETY: per the contract of the real one there is room for it.
        unsafe { picture.write(ANativeWindow_Buffer { width, height, stride: row, format: kind, bits, reserved: [0; 6] }) };
        0
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn ANativeWindow_unlockAndPost(window: *mut ANativeWindow) -> i32 {
        let android = android();
        let mut things = android.things();
        let Some(window) = canvas(&mut things, "ANativeWindow_unlockAndPost", window) else { return -19 };
        let Some(Open { size, row, own, memory }) = window.canvas.open.take() else {
            things.fault("ANativeWindow_unlockAndPost: nobody paints".into());
            return -38;
        };
        let (picture, behind) = memory.split_at(own);
        let pixels = picture.chunks(row.max(1)).flat_map(|row| &row[..size.0]).copied().collect();
        if behind.iter().any(|word| *word != NOBODYS) {
            things.fault("ANativeWindow_unlockAndPost: somebody has painted beside the picture".into());
        }
        let count = things.debug.painted.as_ref().map_or(0, |last| last.count) + 1;
        things.debug.painted = Some(Painted { count, size, pixels });
        0
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn posix_spawn_file_actions_init(files: *mut posix_spawn_file_actions_t) -> c_int {
        let address = new_address();
        android().things().debug.first_of_all.insert(address, Vec::new());
        // SAFETY: per the contract of the real one there is room for it.
        unsafe { files.write(address as posix_spawn_file_actions_t) };
        0
    }

    /// One more thing on a list that is there.
    unsafe fn first(files: *mut posix_spawn_file_actions_t, what: FirstOfAll) -> c_int {
        let android = android();
        let mut things = android.things();
        // SAFETY: per the contract of those that call this.
        match things.debug.first_of_all.get_mut(&(unsafe { *files } as usize)) {
            Some(list) => list.push(what),
            None => things.fault("a list for posix_spawn that is not there".into()),
        }
        0
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn posix_spawn_file_actions_addopen(
        files: *mut posix_spawn_file_actions_t,
        number: c_int,
        file: *const c_char,
        how: c_int,
        who: u32,
    ) -> c_int {
        // SAFETY: per the contract of the real one the name ends, and there is a list.
        unsafe { first(files, FirstOfAll::Open(number, path(file), how, who)) }
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn posix_spawn_file_actions_adddup2(
        files: *mut posix_spawn_file_actions_t,
        number: c_int,
        as_well: c_int,
    ) -> c_int {
        // SAFETY: per the contract of the real one there is a list.
        unsafe { first(files, FirstOfAll::Same(number, as_well)) }
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn posix_spawn_file_actions_destroy(files: *mut posix_spawn_file_actions_t) -> c_int {
        let android = android();
        let mut things = android.things();
        // SAFETY: per the contract of the real one it is there.
        if things.debug.first_of_all.remove(&(unsafe { *files } as usize)).is_none() {
            things.fault("posix_spawn_file_actions_destroy: it is not there".into());
        }
        0
    }

    /// # Safety
    /// The name ends.
    unsafe fn path(name: *const c_char) -> PathBuf {
        // SAFETY: per the contract above.
        unsafe { CStr::from_ptr(name) }.to_str().expect("a path of letters").into()
    }

    /// Only for the one program that there is, and for nothing but what the document says of it. (All is written out here, and not
    /// taken from the program.)
    ///
    /// # Safety
    /// See above.
    pub unsafe extern "C" fn posix_spawn(
        child: *mut c_int,
        file: *const c_char,
        files: *const posix_spawn_file_actions_t,
        how: *const posix_spawnattr_t,
        arguments: *const *mut c_char,
        surroundings: *const *mut c_char,
    ) -> c_int {
        let mut words = Vec::new();
        // SAFETY: per the contract of the real one the names end, and so does the list of them with null.
        let (file, first_of_all) = unsafe {
            while !(*arguments.add(words.len())).is_null() {
                words.push(path(*arguments.add(words.len())));
            }
            (path(file), *files as usize)
        };
        let android = android();
        let mut things = android.things();
        let words: Vec<&str> = words.iter().filter_map(|word| word.to_str()).collect();
        let into = match things.debug.first_of_all.get(&first_of_all).map(Vec::as_slice) {
            // (To write, made if it is not there, emptied if it is, for its user alone.)
            Some([FirstOfAll::Open(1, into, 0x241, 0o600), FirstOfAll::Same(1, 2)]) => into.clone(),
            _ => PathBuf::new(),
        };
        let expected = ["logcat", "-b", "main,system,crash", "-v", "threadtime", "-t", "1500"];
        let right = file.as_os_str() == "/system/bin/logcat" && words == expected && how.is_null() && surroundings.is_null();
        if !right || into.as_os_str().is_empty() {
            things.fault(format!("posix_spawn: {file:?} {words:?} into {into:?}"));
            return 22;
        }
        things.debug.started += 1;
        // (Whoever asks while another thread is still being told has not waited for that, and hands on half of it.)
        if !things.debug.children.is_empty() {
            things.fault("posix_spawn: the system is asked for its log twice at once".into());
        }
        let (lines, started) = match things.debug.reader.clone() {
            Reader::Says { mut lines, looks, status } => {
                let half = (0..=lines.len() / 2).rev().find(|at| lines.is_char_boundary(*at)).unwrap_or(0);
                let rest = lines.split_off(half);
                (lines, Child { looks, status: Some(status), hangs: false, rest: Some((into.clone(), rest)) })
            }
            // (Two seconds, for whoever looks each millisecond.)
            Reader::Hangs { lines } => (lines, Child { looks: 2000, status: None, hangs: true, rest: None }),
            Reader::Lost { lines } => (lines, Child { looks: 1, status: None, hangs: false, rest: None }),
            Reader::Missing(why) => return why,
        };
        std::fs::write(into, lines).expect("the folder of the phone is there");
        let number = new_number();
        things.debug.children.insert(number, started);
        // SAFETY: per the contract of the real one there is room for it.
        unsafe { child.write(number) };
        0
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn waitpid(child: c_int, status: *mut c_int, how: c_int) -> c_int {
        passing("waitpid");
        let android = android();
        let mut things = android.things();
        let ended = match things.debug.children.get_mut(&child) {
            Some(Child { looks: 0, status, hangs, rest }) => {
                let (ended, hangs) = (*status, *hangs);
                if let Some((into, rest)) = rest.take() {
                    let file = std::fs::OpenOptions::new().append(true).open(into);
                    file.and_then(|mut file| std::io::Write::write_all(&mut file, rest.as_bytes())).expect("it is there");
                }
                if hangs {
                    things.fault("waitpid: nobody ends what does not end by itself".into());
                }
                ended
            }
            Some(there) if how == WNOHANG => {
                there.looks -= 1;
                return 0;
            }
            there => {
                let what = if there.is_some() { "may take for ever" } else { "is not there" };
                things.fault(format!("waitpid: {child} {what}"));
                return -1;
            }
        };
        things.debug.children.remove(&child);
        let Some(ended) = ended else { return -1 };
        // SAFETY: per the contract of the real one there is room for it.
        unsafe { status.write(ended) };
        child
    }

    /// # Safety
    /// See above.
    pub unsafe extern "C" fn kill(child: c_int, signal: c_int) -> c_int {
        let android = android();
        let mut things = android.things();
        match things.debug.children.get_mut(&child) {
            Some(there) if signal == SIGKILL => *there = Child { looks: 0, status: Some(signal), hangs: false, rest: None },
            _ => things.fault(format!("kill: {child} with {signal}")),
        }
        0
    }

    pub fn library() -> Range<usize> {
        LIBRARY
    }

    /// As on a phone whose addresses have 39 bits. (Others have 48, or 52.)
    pub fn without_signature(address: u64) -> u64 {
        address & ((1 << 39) - 1)
    }
}
