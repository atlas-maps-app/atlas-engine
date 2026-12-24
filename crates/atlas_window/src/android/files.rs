//! The files that came with the program. Android leaves them in the package, where nothing else
//! has a path to them, and hands out what is in them (its asset manager).

use super::FILES;
use crate::ndk::*;
use core::ffi::c_void;
use std::ffi::CString;
use std::io::{self, Read};
use std::path::Path;

/// A file that came with the program, open: it can be read once, from its beginning to its end. It
/// stays on the program's thread, which ends before the activity does.
pub struct Shipped(*mut AAsset);

/// So much is asked for at once at most. (The system counts what it has read in 31 bits.)
const PIECE: usize = 1 << 20;

impl Shipped {
    /// Opens the file of this name, on the thread that an activity runs its program on. `None`: the
    /// package has none, or this is another thread.
    pub fn open(name: &Path) -> Option<Self> {
        let (files, name) = (FILES.get(), CString::new(name.as_os_str().as_encoded_bytes()).ok()?);
        if files.is_null() {
            return None;
        }
        // SAFETY: the asset manager is that of the activity, which is there until this thread has
        // ended. The name ends.
        let file = unsafe { AAssetManager_open(files, name.as_ptr(), AASSET_MODE_STREAMING) };
        // (One that is null must not even be made: it would be closed.)
        (!file.is_null()).then(|| Self(file))
    }
}

impl Read for Shipped {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        // SAFETY: the file is open, on this thread only, and there is room for so much.
        let read = unsafe { AAsset_read(self.0, into.as_mut_ptr() as *mut c_void, into.len().min(PIECE)) };
        usize::try_from(read).map_err(|_| io::Error::other("the system cannot read it"))
    }
}

impl Drop for Shipped {
    fn drop(&mut self) {
        // SAFETY: opened by `open`, and nobody has it any more.
        unsafe { AAsset_close(self.0) };
    }
}
