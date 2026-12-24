//! The Objective-C runtime, as far as a window needs it: finding classes and
//! sending messages.
//!
//! A message is a C call through `objc_msgSend` whose types nobody checks: a
//! wrong argument type is undefined behaviour, like a wrong Vulkan signature.
//! The runtime knows the true types, though. So [`msg!`] states them, and in
//! debug builds (all tests are) compares them with the runtime's before the
//! first call from each place in the code.

#[cfg(debug_assertions)]
use alloc::format;
#[cfg(any(debug_assertions, test))]
use alloc::string::{String, ToString};
use core::ffi::{CStr, c_char, c_void};

/// Any object, class or null.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Id(pub *mut c_void);

impl Id {
    pub const NULL: Self = Self(core::ptr::null_mut());
    pub fn is_null(self) -> bool {
        self.0.is_null()
    }
}

/// A method name known to the runtime.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Sel(*mut c_void);

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
    fn objc_retain(object: Id) -> Id;
    fn objc_release(object: Id);
    /// Never called like this: cast to the message's own type first.
    pub fn objc_msgSend();
}

#[cfg(debug_assertions)]
unsafe extern "C" {
    fn object_getClass(object: Id) -> *const c_void;
    fn class_getInstanceMethod(class: *const c_void, name: Sel) -> *const c_void;
    fn method_getTypeEncoding(method: *const c_void) -> *const c_char;
}

/// The class `name`; null when it does not exist.
pub fn class(name: &CStr) -> Id {
    // SAFETY: `name` is NUL-terminated; the runtime copies nothing from it.
    unsafe { objc_getClass(name.as_ptr()) }
}

pub fn selector(name: &CStr) -> Sel {
    // SAFETY: `name` is NUL-terminated; the runtime copies it.
    unsafe { sel_registerName(name.as_ptr()) }
}

impl Sel {
    pub const fn from_ptr(p: *mut c_void) -> Self {
        Self(p)
    }
    pub const fn as_ptr(self) -> *mut c_void {
        self.0
    }
}

/// An object this value keeps alive.
pub struct Owned(Id);

impl Owned {
    /// Takes over a reference the caller owns (from `alloc`/`init`).
    ///
    /// # Safety
    /// `object` is a live object with a reference that is the caller's to
    /// give away.
    pub unsafe fn from_new(object: Id) -> Self {
        Self(object)
    }
    /// Adds a reference to an object that somebody else owns.
    ///
    /// # Safety
    /// `object` is a live object.
    pub unsafe fn retain(object: Id) -> Self {
        // SAFETY: per the contract above.
        Self(unsafe { objc_retain(object) })
    }
    pub fn id(&self) -> Id {
        self.0
    }
    /// One more reference, never given back: the object lives for good.
    pub fn leak_reference(&self) -> Id {
        // SAFETY: `self` keeps the object alive.
        unsafe { objc_retain(self.0) }
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: gives back the one reference this value holds.
        unsafe { objc_release(self.0) };
    }
}

/// Temporary objects made by the system while this exists are freed with it.
pub struct Pool(*mut c_void);

impl Pool {
    pub fn new() -> Self {
        // SAFETY: no preconditions; popped once, in `drop`, and in the
        // reverse order of creation, since values are dropped that way.
        Self(unsafe { objc_autoreleasePoolPush() })
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        // SAFETY: the pool pushed by `new`.
        unsafe { objc_autoreleasePoolPop(self.0) };
    }
}

/// The code the runtime uses for a type (see "Type Encodings" in Apple's
/// Objective-C Runtime Programming Guide).
pub trait Encode {
    const CODE: &'static str;
}

macro_rules! encode {
    ($($t:ty => $code:literal),* $(,)?) => { $( impl Encode for $t { const CODE: &'static str = $code; } )* };
}

encode! {
    () => "v",
    Id => "@",
    bool => "B",
    i64 => "q",
    u64 => "Q",
    u16 => "S",
    f64 => "d",
    *const c_char => "*",
}

/// Sends a message: `msg![object, "name:with:", a => A, b => B; R]`.
///
/// Unsafe to use: `object` is a live object (or class) whose method of that
/// name takes these argument types and returns `R`, and the arguments are
/// what the method's documentation asks for.
macro_rules! msg {
    ($object:expr, $name:literal $(, $arg:expr => $t:ty)* ; $ret:ty) => {{
        use core::sync::atomic::{AtomicPtr, Ordering};
        static NAME: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(core::ptr::null_mut());
        // In every build, so that a type without a code does not compile.
        let _types = [
            <$ret as $crate::macos::objc::Encode>::CODE $(, <$t as $crate::macos::objc::Encode>::CODE)*
        ];
        let object: $crate::macos::objc::Id = $object;
        let mut name = $crate::macos::objc::Sel::from_ptr(NAME.load(Ordering::Relaxed));
        if name.as_ptr().is_null() {
            let text = concat!($name, "\0");
            name = $crate::macos::objc::selector(core::ffi::CStr::from_bytes_with_nul(text.as_bytes()).expect("a method name"));
            // A message to null does nothing and shows no type to compare.
            if !object.is_null() {
                #[cfg(debug_assertions)]
                $crate::macos::objc::check(object, name, $name, &_types);
                NAME.store(name.as_ptr(), Ordering::Relaxed);
            }
        }
        let send: unsafe extern "C" fn($crate::macos::objc::Id, $crate::macos::objc::Sel $(, $t)*) -> $ret =
            core::mem::transmute($crate::macos::objc::objc_msgSend as unsafe extern "C" fn());
        send(object, name $(, $arg)*)
    }};
}
pub(crate) use msg;

/// Panics unless the runtime declares the method with these types: the
/// returned one, then the arguments.
#[cfg(debug_assertions)]
pub fn check(object: Id, name: Sel, text: &str, types: &[&str]) {
    // SAFETY: `object` is live (the contract of `msg!`); the returned
    // pointers are the runtime's, valid as long as the class exists.
    let actual = unsafe {
        let method = class_getInstanceMethod(object_getClass(object), name);
        assert!(!method.is_null(), "Objective-C: the object has no method `{text}`");
        CStr::from_ptr(method_getTypeEncoding(method)).to_str().expect("ASCII").to_string()
    };
    let stated = format!("{}@:{}", types[0], types[1..].concat());
    assert_eq!(plain(&actual), stated, "Objective-C: `{text}` has other types than stated (runtime: {actual})");
}

/// An encoding without what does not matter here: stack offsets, `const` and
/// the like in front of a type, and class names.
#[cfg(any(debug_assertions, test))]
fn plain(encoding: &str) -> String {
    let mut out = String::new();
    let (mut depth, mut in_name, mut quoted) = (0, false, false);
    for c in encoding.chars() {
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '{' => {
                depth += 1;
                in_name = true;
                out.push(c);
            }
            '=' if in_name => {
                in_name = false;
                out.push(c);
            }
            '}' => {
                depth -= 1;
                out.push(c);
            }
            _ if in_name => out.push(c),
            '0'..='9' if depth == 0 => {}
            'r' | 'n' | 'N' | 'o' | 'O' | 'R' | 'V' => {}
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodings_are_reduced_to_their_types() {
        assert_eq!(plain("v24@0:8q16"), "v@:q");
        assert_eq!(plain("@24@0:8r*16"), "@@:*");
        assert_eq!(plain("@72@0:8{CGRect={CGPoint=dd}{CGSize=dd}}16Q48Q56B64"), "@@:{CGRect={CGPoint=dd}{CGSize=dd}}QQB");
        assert_eq!(plain("@\"NSString\"16@0:8"), "@@:");
    }

    #[test]
    fn a_message_with_the_right_types_is_sent() {
        let _pool = Pool::new();
        // SAFETY: NSObject and its class method `new`, and `hash`, exist and
        // have these types; the object is owned and released once.
        unsafe {
            let object = Owned::from_new(msg![class(c"NSObject"), "new"; Id]);
            assert!(!object.id().is_null());
            assert!(msg![object.id(), "isEqual:", object.id() => Id; bool]);
        }
    }

    #[test]
    #[should_panic(expected = "has other types than stated")]
    fn a_message_with_wrong_types_is_stopped() {
        let _pool = Pool::new();
        // SAFETY: the object is live; the wrong return type is what the check
        // has to stop before the message is sent.
        unsafe {
            let object = Owned::from_new(msg![class(c"NSObject"), "new"; Id]);
            let _: f64 = msg![object.id(), "hash"; f64];
        }
    }
}
