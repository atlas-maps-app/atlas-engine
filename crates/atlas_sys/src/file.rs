//! Files, and where they are.

use crate::c;
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::{CStr, c_int};
use core::fmt;

/// Why a file cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The system says so, with this number.
    System(c_int),
    /// It is something else: a folder, a pipe, a device.
    NotAFile,
    /// It has more bytes than wanted.
    TooLarge,
}

impl Error {
    /// Why the system's last function failed.
    pub(crate) fn last() -> Self {
        Self::System(c::last_error())
    }
}

impl fmt::Display for Error {
    /// The system's words and its number, as std says it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let number = match self {
            Self::System(number) => *number,
            Self::NotAFile => return f.write_str("not a file"),
            Self::TooLarge => return f.write_str("too large"),
        };
        let mut text = [0; 128];
        // SAFETY: writes a text that ends with a 0 into the local, of which it is told the size.
        unsafe { c::strerror_r(number, text.as_mut_ptr().cast(), text.len()) };
        let text = CStr::from_bytes_until_nul(&text).unwrap_or_default();
        write!(f, "{} (os error {number})", Lossy(text.to_bytes()))
    }
}

/// Bytes as text. What is none is seen to be.
struct Lossy<'a>(&'a [u8]);

impl fmt::Display for Lossy<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for chunk in self.0.utf8_chunks() {
            f.write_str(chunk.valid())?;
            if !chunk.invalid().is_empty() {
                f.write_str("\u{fffd}")?;
            }
        }
        Ok(())
    }
}

/// Where a file is, in the system's own bytes: on Linux a name need not be text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Path(pub(crate) Vec<u8>);

impl<T: AsRef<[u8]> + ?Sized> From<&T> for Path {
    fn from(name: &T) -> Self {
        Self(name.as_ref().to_vec())
    }
}

impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Lossy(&self.0).fmt(f)
    }
}

impl Path {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// The folder that it is in, which is the one where the program was started if it does not say.
    pub fn parent(&self) -> Self {
        match self.0.iter().rposition(|c| *c == b'/') {
            Some(slash) => Self(self.0[..slash.max(1)].to_vec()),
            None => Self::from("."),
        }
    }

    /// What is called `name` in this folder.
    pub fn join(&self, name: &str) -> Self {
        // Without a folder in front of it a `/` would mean the one that has all others in it.
        let slash = if self.0.is_empty() { "" } else { "/" };
        Self([&self.0, slash.as_bytes(), name.as_bytes()].concat())
    }

    /// Whether there is a file, and nothing else of that name.
    pub fn is_file(&self) -> bool {
        self.for_the_system().and_then(|path| is_ordinary(&path)) == Ok(true)
    }

    /// With a 0 at its end, as the system takes it. One in the middle would name another file.
    fn for_the_system(&self) -> Result<Vec<u8>, Error> {
        if self.0.contains(&0) {
            return Err(Error::System(c::EINVAL));
        }
        let mut path = Vec::with_capacity(self.0.len() + 1);
        path.extend_from_slice(&self.0);
        path.push(0);
        Ok(path)
    }
}

/// Whether what has this name is an ordinary file. (The name ends with a 0.)
fn is_ordinary(path: &[u8]) -> Result<bool, Error> {
    let mut about = c::About::NOTHING;
    // SAFETY: a text that ends with a 0, and room for all that is known of a file.
    if unsafe { c::stat(path.as_ptr().cast(), &mut about) } != 0 {
        return Err(Error::last());
    }
    Ok(about.mode & c::S_IFMT == c::S_IFREG)
}

/// The most that is read or written at once: macOS refuses more than 2 GB.
const AT_ONCE: usize = 1 << 30;

/// Asks again as long as a signal comes in between.
fn undisturbed(mut ask: impl FnMut() -> isize) -> Result<usize, Error> {
    loop {
        if let Ok(count) = usize::try_from(ask()) {
            return Ok(count);
        }
        if c::last_error() != c::EINTR {
            return Err(Error::last());
        }
    }
}

/// Opens what has this name, which ends with a 0. A program that is started meanwhile does not get it.
fn open(path: &[u8], how: c_int) -> Result<c_int, Error> {
    const ALL_MAY_READ_AND_WRITE: c_int = 0o666; // a file that is made, less what the user's `umask` takes away
    // SAFETY: a text that ends with a 0, and the third argument that goes with `O_CREAT`.
    let opened = undisturbed(|| unsafe { c::open(path.as_ptr().cast(), how | c::O_CLOEXEC, ALL_MAY_READ_AND_WRITE) } as isize)?;
    Ok(opened as c_int)
}

/// Writes all of it.
pub(crate) fn write_all(file: c_int, mut bytes: &[u8]) -> Result<(), Error> {
    while !bytes.is_empty() {
        let most = bytes.len().min(AT_ONCE);
        // SAFETY: the bytes are there. (A number that is no open file is an error, no more.)
        let count = undisturbed(|| unsafe { c::write(file, bytes.as_ptr().cast(), most) })?;
        if count == 0 {
            return Err(Error::System(c::EIO)); // and no word why: one might try for ever
        }
        bytes = &bytes[count.min(most)..];
    }
    Ok(())
}

/// A file that is open for reading. Any thread may read from it, several at once too.
#[derive(Debug)]
pub struct File(c_int);

impl File {
    /// Opens it, if it is one. Anything else is not even opened: from a pipe one might wait for
    /// ever, and a device may do something.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let path = path.for_the_system()?;
        if !is_ordinary(&path)? {
            return Err(Error::NotAFile);
        }
        open(&path, c::O_RDONLY).map(Self)
    }

    /// How many bytes it has.
    pub fn size(&self) -> Result<u64, Error> {
        // SAFETY: an open file.
        u64::try_from(unsafe { c::lseek(self.0, 0, c::SEEK_END) }).map_err(|_| Error::last())
    }

    /// Reads what is at `place`, and returns how many bytes that are: fewer than there is room for
    /// only if the file ends there.
    pub fn read_at(&self, place: u64, room: &mut [u8]) -> Result<usize, Error> {
        let mut there = 0;
        while there < room.len() {
            let rest = &mut room[there..];
            // No file has a place that the system has no number for.
            let place = place.checked_add(there as u64).and_then(|place| c::Offset::try_from(place).ok());
            let place = place.ok_or(Error::System(c::EINVAL))?;
            // SAFETY: an open file, and room for so many bytes.
            let count = undisturbed(|| unsafe { c::pread(self.0, rest.as_mut_ptr().cast(), rest.len().min(AT_ONCE), place) })?;
            if count == 0 {
                break;
            }
            there += count;
        }
        Ok(there)
    }
}

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: an open file, which nobody uses any more.
        unsafe { c::close(self.0) };
    }
}

/// All that is in a file, if that is no more than `most` bytes. (What the system makes up as one reads has no size,
/// such as the files in Linux's `/proc`. That is empty here, or an error.)
pub fn read_file(path: &Path, most: usize) -> Result<Vec<u8>, Error> {
    let file = File::open(path)?;
    let size = usize::try_from(file.size()?).ok().filter(|size| *size <= most).ok_or(Error::TooLarge)?;
    let mut bytes = alloc::vec![0; size];
    let there = file.read_at(0, &mut bytes)?;
    bytes.truncate(there); // It may be shorter by now. If it is longer, that is not read.
    Ok(bytes)
}

/// Makes a file of these bytes, in the place of one that is there.
pub fn write_file(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let file = open(&path.for_the_system()?, c::O_WRONLY | c::O_CREAT | c::O_TRUNC)?;
    let written = write_all(file, bytes);
    // SAFETY: opened above, and not used any more.
    let closed = unsafe { c::close(file) };
    // Some systems only say here that it did not go well. (Interrupted, it is closed all the same.)
    if written.is_ok() && closed != 0 && c::last_error() != c::EINTR {
        return Err(Error::last());
    }
    written
}

/// Bytes of the system's as text, if they are.
pub(crate) fn text(bytes: &CStr) -> Option<String> {
    bytes.to_str().ok().map(String::from)
}
