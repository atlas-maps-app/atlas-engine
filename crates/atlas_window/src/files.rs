//! The files that came with the program, where the system has them in its keeping: nowhere but on
//! Android. On a desk they are files like all others.

use alloc::vec::Vec;
use atlas_sys::Path;
use core::convert::Infallible;

/// A file that came with the program. Here there is no value of this type, and so what deals with it
/// is not in the program.
pub struct Shipped(Infallible);

impl Shipped {
    #[inline(always)]
    pub fn open(_: &Path) -> Option<Self> {
        None
    }

    pub fn read(self, _: usize) -> Result<Vec<u8>, &'static str> {
        match self.0 {}
    }
}
