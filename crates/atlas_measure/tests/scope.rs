//! What a count of one thread's requests can be used for.
#![forbid(unsafe_code)]

use atlas_measure::{AllocScope, HeldScope};
use core::marker::PhantomData;

/// `To::<T>::ANOTHER_THREAD` tells whether a value of the type `T` may go to
/// another thread: a type's own constant comes before one of a trait, but only
/// where its condition holds.
struct To<T>(PhantomData<T>);

impl<T: Send> To<T> {
    const ANOTHER_THREAD: bool = true;
}

trait Stays {
    const ANOTHER_THREAD: bool = false;
}

impl<T> Stays for To<T> {}

#[test]
fn a_scope_stays_on_the_thread_it_counts() {
    // The yardstick can tell.
    assert_eq!([To::<u64>::ANOTHER_THREAD, To::<*const u64>::ANOTHER_THREAD], [true, false]);
    // There the difference would be one between the counters of two threads.
    // Nor may another thread look at it where it is.
    assert_eq!([To::<AllocScope>::ANOTHER_THREAD, To::<&AllocScope>::ANOTHER_THREAD], [false, false]);
    assert_eq!([To::<HeldScope>::ANOTHER_THREAD, To::<&HeldScope>::ANOTHER_THREAD], [false, false]);
}
