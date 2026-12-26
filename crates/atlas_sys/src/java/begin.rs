//! A real Java for a test, on a machine that has one: this process is the program that begins it. (On a phone it is the other way
//! round, and Java is there before the program.) Nothing that ships has any of this.

use super::*;
use core::ffi::c_int;

/// One option, as `java` takes it. What an option needs beside its text, none here does.
#[repr(C)]
pub struct JavaVMOption {
    pub optionString: *const c_char,
    pub extraInfo: *mut c_void,
}

#[repr(C)]
pub struct JavaVMInitArgs {
    pub version: i32,
    pub nOptions: i32,
    pub options: *mut JavaVMOption,
    /// Not 0: what it does not know is no mistake.
    pub ignoreUnrecognized: u8,
}

type Create = unsafe extern "C" fn(*mut *mut JavaVM, *mut *mut c_void, *mut c_void) -> i32;

unsafe extern "C" {
    fn dlopen(library: *const c_char, how: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    fn _exit(code: c_int) -> !;
}
/// What it needs is looked for at once.
const RTLD_NOW: c_int = 2;

/// Begins the Java that this library has (`libjvm`), with options as `java` takes them. It stays until the process ends, and there
/// is no other one: whoever asks for a second one gets a number.
pub fn begin(library: &CStr, options: &[&CStr]) -> Result<Machine, i32> {
    let mut options: Vec<JavaVMOption> =
        options.iter().map(|text| JavaVMOption { optionString: text.as_ptr(), extraInfo: null_mut() }).collect();
    let nOptions = options.len() as i32;
    let mut how = JavaVMInitArgs { version: JNI_VERSION_1_6, nOptions, options: options.as_mut_ptr(), ignoreUnrecognized: 0 };
    let (mut vm, mut jni) = (null_mut(), null_mut());
    // SAFETY: texts that end. The function has this type wherever there is Java (`jni.h`), and what it is given is there until it
    // returns. It only reads the texts.
    let answer = unsafe {
        let library = dlopen(library.as_ptr(), RTLD_NOW);
        let create = if library.is_null() { null_mut() } else { dlsym(library, c"JNI_CreateJavaVM".as_ptr()) };
        if create.is_null() {
            return Err(0);
        }
        core::mem::transmute::<*mut c_void, Create>(create)(&mut vm, &mut jni, (&raw mut how).cast())
    };
    if answer != 0 {
        return Err(answer);
    }
    // SAFETY: Java has just made it, and nobody ends it. (It is as new as any phone that is asked for something.)
    Ok(unsafe { Machine::new(vm.cast(), i32::MAX) })
}

/// Ends the process at once, with this number, and Java with it.
///
/// Whoever ends as usual (`exit`) takes apart what Java has noted down for itself, while a thread of Java's still goes on. If Java is strict
/// (`-Xcheck:jni`) that thread compares a hundred times a second what is done about signals with what it has noted. So now and then it says at the
/// very end that somebody has changed that, though nobody has.
pub fn leave(code: c_int) -> ! {
    // SAFETY: nothing of anybody's is called any more, and it does not return.
    unsafe { _exit(code) }
}
