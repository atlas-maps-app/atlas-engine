//! Threads, and what they share.
//!
//! No more than one thread that works for another needs: it is started and waited for, and the two
//! hand things over under a lock and sleep until the other has done so.

use crate::c;
use crate::file::Error;
use alloc::{boxed::Box, sync::Arc};
use core::cell::UnsafeCell;
use core::ffi::{CStr, c_int, c_void};
use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};
use core::ptr::null_mut;
use core::time::Duration;

/// A thread that has been started. Who drops this lets it go on by itself, until the program ends.
#[derive(Debug)]
pub struct Thread(c::ThreadId);

/// What a new thread is given.
struct Begin<F> {
    name: &'static CStr,
    work: F,
}

/// What a new thread runs. If `work` fails the program ends, as everywhere. In a test, which unwinds
/// then, it ends here at the latest, for there is nobody who could take it further.
extern "C" fn begin<F: FnOnce()>(what: *mut c_void) -> *mut c_void {
    // SAFETY: `Thread::start` made it out of a box, for this one call.
    let Begin { name, work } = *unsafe { Box::from_raw(what.cast::<Begin<F>>()) };
    // SAFETY: a text that ends with a 0. (If it is too long the thread has no name.)
    #[cfg(target_vendor = "apple")]
    unsafe {
        c::pthread_setname_np(name.as_ptr());
    }
    // SAFETY: as above, and this thread is there.
    #[cfg(not(target_vendor = "apple"))]
    unsafe {
        c::pthread_setname_np(c::pthread_self(), name.as_ptr());
    }
    work();
    null_mut()
}

/// The size of a stack has to be a multiple of a page's on some systems. No page is larger than this.
const PAGE: usize = 1 << 16;
/// The smallest stack that every system gives: GNU's library refuses less than this on ARM.
const LEAST: usize = 1 << 17;

impl Thread {
    /// Starts one that does `work`, with a stack of `stack` bytes or a little more, and of 128 KB at
    /// least. Whoever looks at the program sees the name, which has 15 letters at most.
    pub fn start<F: FnOnce() + Send + 'static>(name: &'static CStr, stack: usize, work: F) -> Result<Self, Error> {
        let what = Box::into_raw(Box::new(Begin { name, work }));
        let mut thread = c::ThreadId::MIN;
        let how = c::Object::new();
        // SAFETY: `how` is made before it is used, and stays where it is. The thread takes `what` over,
        // which may go to another one, as `F` may.
        let error = unsafe {
            let mut error = c::pthread_attr_init(how.get());
            if error == 0 {
                error = c::pthread_attr_setstacksize(how.get(), stack.max(LEAST).next_multiple_of(PAGE));
                if error == 0 {
                    error = c::pthread_create(&mut thread, how.get(), begin::<F>, what.cast());
                }
                c::pthread_attr_destroy(how.get());
            }
            error
        };
        if error != 0 {
            // SAFETY: made above, and there is no thread that has it.
            drop(unsafe { Box::from_raw(what) });
            return Err(Error::System(error));
        }
        Ok(Self(thread))
    }

    /// Waits until it has ended.
    pub fn wait(self) {
        let thread = self.0;
        core::mem::forget(self); // it is waited for, and so not let go
        // SAFETY: it was started, and is waited for once.
        done(unsafe { c::pthread_join(thread, null_mut()) }, "to wait for a thread");
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: it was started, and nobody has waited for it.
        done(unsafe { c::pthread_detach(self.0) }, "to let a thread go");
    }
}

/// The functions for threads return an error if they are used wrongly, and what they should have done
/// is not done then. Nothing below may go on after that.
#[track_caller]
fn done(error: c_int, what: &str) {
    assert!(error == 0, "{what}: {}", Error::System(error));
}

/// Something that threads share. One of them at a time has it, by [`Shared::lock`], and may sleep until
/// another one has changed it. A clone is the same thing, not another one.
pub struct Shared<T>(Arc<Place<T>>);

struct Place<T> {
    lock: c::Object,
    changed: c::Object,
    value: UnsafeCell<T>,
}

// SAFETY: only who has the lock gets at the value, one thread after the other. So it need be no more
// than such as may go from one to another.
unsafe impl<T: Send> Sync for Place<T> {}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Shared<T> {
    pub fn new(value: T) -> Self {
        let place = Arc::new(Place { lock: c::Object::new(), changed: c::Object::new(), value: UnsafeCell::new(value) });
        // The system wants them to stay where they were made. The `Arc` sees to that.
        let how = c::Object::new();
        // SAFETY: rooms that are large enough, which nobody uses yet, and `how` is made before it is used.
        unsafe {
            done(c::pthread_mutexattr_init(how.get()), "to make a lock");
            // Who has a lock of this kind does not get it once more. Of the usual kind that is not certain: where the
            // processor can, GNU's library may only watch the lock instead of taking it, and then there would be two guards.
            done(c::pthread_mutexattr_settype(how.get(), c::PTHREAD_MUTEX_ERRORCHECK), "to make a lock");
            done(c::pthread_mutex_init(place.lock.get(), how.get()), "to make a lock");
            c::pthread_mutexattr_destroy(how.get());
        }
        // SAFETY: as above.
        #[cfg(target_vendor = "apple")]
        done(unsafe { c::pthread_cond_init(place.changed.get(), core::ptr::null()) }, "to make a condition");
        // It waits until a time by the clock on the wall, which somebody may set, unless told otherwise.
        #[cfg(not(target_vendor = "apple"))]
        {
            let how = c::Object::new();
            // SAFETY: as above, and `how` is made before it is used.
            unsafe {
                done(c::pthread_condattr_init(how.get()), "to make a condition");
                done(c::pthread_condattr_setclock(how.get(), c::CLOCK_STEADY), "to make a condition");
                done(c::pthread_cond_init(place.changed.get(), how.get()), "to make a condition");
                c::pthread_condattr_destroy(how.get());
            }
        }
        Self(place)
    }

    /// Waits until no other thread has it, and has it then. Who has it already would wait for itself: that is a
    /// failure.
    pub fn lock(&self) -> Guard<'_, T> {
        // SAFETY: made by `new`, and there as long as this is.
        done(unsafe { c::pthread_mutex_lock(self.0.lock.get()) }, "to lock");
        Guard { place: &self.0, _on_one_thread: PhantomData }
    }

    /// Wakes every thread that sleeps in [`Guard::wait`] or [`Guard::wait_for`]. This is for whoever has
    /// changed something under the lock, before or after giving it back: who looked before the change
    /// sleeps already, and who looks later sees it.
    pub fn wake(&self) {
        // SAFETY: as above.
        done(unsafe { c::pthread_cond_broadcast(self.0.changed.get()) }, "to wake");
    }
}

impl<T> Drop for Place<T> {
    fn drop(&mut self) {
        // (A guard that somebody forgot leaves it locked. The system refuses then, and that is all.)
        // SAFETY: made by `Shared::new`, and this is the last one who knows them.
        unsafe {
            c::pthread_cond_destroy(self.changed.get());
            c::pthread_mutex_destroy(self.lock.get());
        }
    }
}

/// The value of a [`Shared`], as long as this thread has it.
pub struct Guard<'a, T> {
    place: &'a Place<T>,
    /// Neither `Send` nor `Sync`: who locks has to unlock.
    _on_one_thread: PhantomData<*const ()>,
}

impl<T> Guard<'_, T> {
    /// Gives the value back, sleeps until it has changed, and has it again. It may wake for nothing:
    /// always look whether there is what you wait for, and wait again if not.
    pub fn wait(&mut self) {
        // SAFETY: made by `Shared::new`. This thread has the lock, for the guard cannot leave it, and
        // nobody waits for this condition with another one.
        done(unsafe { c::pthread_cond_wait(self.place.changed.get(), self.place.lock.get()) }, "to wait");
    }

    /// The same, but not for longer than this. Nor does it say why it woke: look at the clock.
    pub fn wait_for(&mut self, at_most: Duration) {
        // What is too long to be counted comes out as a moment, or as none. Who waits asks again anyway.
        let at_most = at_most.min(Duration::from_secs(3600));
        #[cfg(target_vendor = "apple")]
        let until = c::Moment::from(at_most);
        #[cfg(not(target_vendor = "apple"))]
        let until = c::Moment::from(crate::time::since_start().saturating_add(at_most));
        // SAFETY: as above, and it only reads the local.
        let error = unsafe { c::pthread_cond_timedwait(self.place.changed.get(), self.place.lock.get(), &until) };
        // That the time is up is called an error, and is none.
        done(if error == c::ETIMEDOUT { 0 } else { error }, "to wait");
    }
}

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: this thread has the lock, and no other guard: it would not have got it once more.
        unsafe { &*self.place.value.get() }
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as above, and the guard is borrowed for as long.
        unsafe { &mut *self.place.value.get() }
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        // SAFETY: this thread has the lock, and ends to have it here.
        done(unsafe { c::pthread_mutex_unlock(self.place.lock.get()) }, "to unlock");
    }
}
