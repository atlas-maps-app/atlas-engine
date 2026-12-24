//! The files that came with the program, where the system has them in its keeping: nowhere but on
//! Android. On a desk they are files like all others.

use core::convert::Infallible;
use std::io::{self, Read};
use std::path::Path;

/// A file that came with the program. Here there is no value of this type, and so what deals with it
/// is not in the program.
pub struct Shipped(Infallible);

impl Shipped {
    #[inline(always)]
    pub fn open(_: &Path) -> Option<Self> {
        None
    }
}

impl Read for Shipped {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        match self.0 {}
    }
}
