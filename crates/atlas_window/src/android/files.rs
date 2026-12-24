//! The files that came with the program. Android leaves them in the package, where nothing else
//! has a path to them, and hands out what is in them (its asset manager).

use super::here;
use crate::ndk::*;
use alloc::ffi::CString;
use alloc::vec::Vec;
use atlas_sys::Path;
use core::ffi::c_void;

/// A file that came with the program, open: it can be read once, from its beginning to its end. It
/// stays on the program's thread, which ends before the activity does.
pub struct Shipped(*mut AAsset);

/// So much is asked for at once at most. (The system counts what it has read in 31 bits.)
const PIECE: usize = 1 << 20;

impl Shipped {
    /// Opens the file of this name, on the thread that an activity runs its program on. `None`: the
    /// package has none, or this is another thread.
    pub fn open(name: &Path) -> Option<Self> {
        let (files, name) = (here(|shared| shared.files)?, CString::new(name.as_bytes()).ok()?);
        // SAFETY: the asset manager is that of the activity, which is there until this thread has
        // ended. The name ends.
        let file = unsafe { AAssetManager_open(files, name.as_ptr(), AASSET_MODE_STREAMING) };
        // (One that is null must not even be made: it would be closed.)
        (!file.is_null()).then(|| Self(file))
    }

    /// What is in it, but no more than `most` bytes of that.
    pub fn read(self, most: usize) -> Result<Vec<u8>, &'static str> {
        let mut bytes = Vec::new();
        loop {
            let there = bytes.len();
            bytes.resize(most.min(there + PIECE), 0u8);
            let into = &mut bytes[there..];
            // SAFETY: the file is open, on this thread only, and there is room for so much.
            let read = unsafe { AAsset_read(self.0, into.as_mut_ptr() as *mut c_void, into.len()) };
            let read = usize::try_from(read).map_err(|_| "the system cannot read it")?;
            bytes.truncate(there + read);
            if read == 0 {
                return Ok(bytes);
            }
        }
    }
}

impl Drop for Shipped {
    fn drop(&mut self) {
        // SAFETY: opened by `open`, and nobody has it any more.
        unsafe { AAsset_close(self.0) };
    }
}
