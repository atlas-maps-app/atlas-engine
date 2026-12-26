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
    /// There is nothing of that name.
    pub const NOT_THERE: Self = Self::System(c::ENOENT);
    /// The disk is full.
    pub const NO_ROOM: Self = Self::System(c::ENOSPC);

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
        with_an_end(&self.0)
    }
}

/// A text with a 0 at its end, as the system takes it. There must not be one in it. (This stands alone, or each of the many who
/// call it would have a copy.)
#[inline(never)]
pub(crate) fn with_an_end(text: &[u8]) -> Result<Vec<u8>, Error> {
    if text.contains(&0) {
        return Err(Error::System(c::EINVAL));
    }
    let mut out = Vec::with_capacity(text.len() + 1);
    out.extend_from_slice(text);
    out.push(0);
    Ok(out)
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

/// Who may do what with a file that is made, less what the user's `umask` takes away.
const ALL_MAY_READ_AND_WRITE: c_int = 0o666;
const ITS_USER_ALONE: c_int = 0o600;
const ITS_USER_ALONE_LOOKS: c::NewMode = 0o700;

/// Opens what has this name, which ends with a 0. A program that is started meanwhile does not get it.
fn open(path: &[u8], how: c_int, who: c_int) -> Result<c_int, Error> {
    // SAFETY: a text that ends with a 0, and the third argument that goes with `O_CREAT`.
    let opened = undisturbed(|| unsafe { c::open(path.as_ptr().cast(), how | c::O_CLOEXEC, who) } as isize)?;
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
        open(&path, c::O_RDONLY, 0).map(Self)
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

/// A file that grows. What was added to it stays, however the program ends after that: the system has it then, and gives it to
/// the disk when it likes. (If the power fails, the last of it may be gone.)
#[derive(Debug)]
pub struct Growing(File);

impl Growing {
    /// Makes it, for its user alone. What has this name already is never opened: it could be a pipe, or a link to somewhere else.
    pub fn new(path: &Path) -> Result<Self, Error> {
        let how = c::O_WRONLY | c::O_CREAT | c::O_EXCL | c::O_APPEND;
        open(&path.for_the_system()?, how, ITS_USER_ALONE).map(|file| Self(File(file)))
    }

    /// Adds this at its end, wherever that is by now. If it can do so in one piece, nothing that others add gets in between.
    pub fn add(&self, bytes: &[u8]) -> Result<(), Error> {
        write_all(self.0.0, bytes)
    }
}

/// Writes this to a file that somebody else has opened, by its number, and leaves it open.
///
/// # Safety
/// The number is that of a file that is open, and stays so until this returns: it may be another one's a moment later.
pub unsafe fn write_to(number: c_int, bytes: &[u8]) -> Result<(), Error> {
    write_all(number, bytes)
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
    let file = open(&path.for_the_system()?, c::O_WRONLY | c::O_CREAT | c::O_TRUNC, ALL_MAY_READ_AND_WRITE)?;
    closed(file, write_all(file, bytes))
}

/// Closes a file that was written, of which nobody else knows. What went wrong with it before comes first.
fn closed(file: c_int, written: Result<(), Error>) -> Result<(), Error> {
    // SAFETY: open until now, and not used any more.
    let closed = unsafe { c::close(file) };
    // Some systems only say here that it did not go well. (Interrupted, it is closed all the same.)
    if written.is_ok() && closed != 0 && c::last_error() != c::EINTR {
        return Err(Error::last());
    }
    written
}

/// Makes a file of these bytes in the place of what has this name, which only its user may read, and all of it
/// or nothing: whoever looks finds what was there before or what is there now, also if the program ends in the
/// middle of it.
///
/// It is written beside it first, as `name.new`, and that one is made anew. What has either of the two names is
/// never opened: it could be a pipe, or a link to somewhere else. Two of these for the same name at the same
/// time are in each other's way, so whoever may not be alone takes an [`Alone`].
pub fn replace_file(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let to = path.for_the_system()?;
    let beside = Path([&path.0, &b".new"[..]].concat()).for_the_system()?;
    // One may be left from a time when this ended in the middle.
    gone(&beside)?;
    let file = open(&beside, c::O_WRONLY | c::O_CREAT | c::O_EXCL, ITS_USER_ALONE)?;
    let written = closed(file, write_all(file, bytes).and_then(|()| synced(file)));
    let renamed = written.and_then(|()| renamed(&beside, &to));
    if renamed.is_err() {
        let _ = gone(&beside); // Why there is none is the first thing that went wrong.
    }
    renamed
}

/// Gives a file another name. What has that one already is gone then.
pub fn rename_file(path: &Path, to: &Path) -> Result<(), Error> {
    renamed(&path.for_the_system()?, &to.for_the_system()?)
}

/// Takes a file away. That there is none of this name is as good.
pub fn remove_file(path: &Path) -> Result<(), Error> {
    gone(&path.for_the_system()?)
}

/// [`replace_file`], or [`remove_file`] if there are no bytes for it, and waits until the disk knows of that as well. (Otherwise it hears
/// within a minute that a file is gone or has another name. If the battery gives out until then, what was there before is there again.)
#[cfg(feature = "internet")]
pub fn keep_file(path: &Path, bytes: Option<&[u8]>) -> Result<(), Error> {
    bytes.map_or_else(|| remove_file(path), |bytes| replace_file(path, bytes))?;
    match open(&path.parent().for_the_system()?, c::O_RDONLY, 0) {
        Ok(folder) => closed(folder, synced(folder)),
        // (Where there is no folder there is no file in it.)
        Err(Error::NOT_THERE) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Both names end with a 0.
fn renamed(path: &[u8], to: &[u8]) -> Result<(), Error> {
    // SAFETY: two texts that end with a 0.
    undisturbed(|| unsafe { c::rename(path.as_ptr().cast(), to.as_ptr().cast()) } as isize).map(|_| ())
}

/// Makes a folder that only its user may look into, if there is nothing of that name yet. The folder that it is to be in has
/// to be there.
pub fn make_folder(path: &Path) -> Result<(), Error> {
    let name = path.for_the_system()?;
    // SAFETY: a text that ends with a 0.
    match undisturbed(|| unsafe { c::mkdir(name.as_ptr().cast(), ITS_USER_ALONE_LOOKS) } as isize) {
        Ok(_) | Err(Error::System(c::EEXIST)) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Takes a name away, if it is there.
fn gone(path: &[u8]) -> Result<(), Error> {
    // SAFETY: a text that ends with a 0.
    match undisturbed(|| unsafe { c::unlink(path.as_ptr().cast()) } as isize) {
        Ok(_) | Err(Error::System(c::ENOENT)) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Waits until the system has given to the disk what was written. (On a Mac the disk may still have it in a
/// memory of its own then. If the power fails at that moment, the file is an older one, or damaged.)
fn synced(file: c_int) -> Result<(), Error> {
    // SAFETY: an open file.
    undisturbed(|| unsafe { c::fsync(file) } as isize).map(|_| ())
}

/// What only one can have at a time, of all programs that run and of all threads in them: a file that is locked
/// for as long as this is there. The system gives it back as well when the program ends, however it does. (If a
/// program starts another one, that has it too, until it has begun. So it may be taken a moment longer.)
#[derive(Debug)]
pub struct Alone {
    #[allow(dead_code, reason = "it is what is locked, and it is closed when this goes")]
    file: File,
    first: bool,
}

impl Alone {
    /// Makes the file, which stays, and locks it. `None` if somebody else has it. Nobody waits here.
    pub fn at(path: &Path) -> Result<Option<Self>, Error> {
        let path = path.for_the_system()?;
        // (A pipe that is opened for both does not wait for anybody.)
        let (file, first) = match open(&path, c::O_RDWR | c::O_CREAT | c::O_EXCL, ITS_USER_ALONE) {
            Err(Error::System(c::EEXIST)) => (open(&path, c::O_RDWR, 0)?, false),
            made => (made?, true),
        };
        let file = File(file);
        // SAFETY: an open file.
        match undisturbed(|| unsafe { c::flock(file.0, c::LOCK_EX | c::LOCK_NB) } as isize) {
            Ok(_) => Ok(Some(Self { file, first })),
            Err(Error::System(c::EWOULDBLOCK)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Whether the file was not there before: nobody ever had this. (Of two who come at the same moment one may have made it, and the
    /// other one has it. Then neither is told so.)
    pub fn is_first(&self) -> bool {
        self.first
    }
}

/// Bytes of the system's as text, if they are.
pub(crate) fn text(bytes: &CStr) -> Option<String> {
    bytes.to_str().ok().map(String::from)
}
