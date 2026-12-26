//! Asks Java for what only Java has: a file that others may see, somebody to hand it to, and why the program has ended before.
//! There is no Java in this program. All goes through the functions that Java offers to others, by name (`ndk/java.rs`), and
//! whatever it refuses is a sentence here.

use super::super::*;
use crate::ndk::java::*;
use alloc::{format, vec};
use atlas_gate::plain;

/// So much of a text is taken from Java at most, in its units of 16 bits.
const LONGEST: i32 = 2000;
/// So many things of Java's are in hand at a time at most: what the calls give, the texts for them, and a class for each.
const ROOM: i32 = 64;

/// This thread, while it may ask Java for something.
pub(super) struct Java {
    vm: *mut JavaVM,
    jni: *mut JNIEnv,
    level: i32,
    /// It could not do so before.
    ours: bool,
}

/// What a call gives.
enum Answer {
    Nothing,
    Number(i32),
    Long(i64),
    /// Or null.
    Thing(jobject),
}

/// An argument that is a thing of Java's, or null.
pub(super) fn thing(thing: jobject) -> jvalue {
    jvalue { l: thing }
}

/// One that is a number.
pub(super) fn number(number: i32) -> jvalue {
    jvalue { i: number }
}

/// What nobody expects: the signature says something else than those who call it.
fn another_kind<T>(member: &Member) -> Result<T, String> {
    Err(format!("{:?} gives something else", member.name))
}

impl Java {
    /// # Safety
    /// `vm` is what an activity has that is there for as long as this, and `level` the API level of this Android.
    pub unsafe fn new(vm: *mut JavaVM, level: i32) -> Result<Self, String> {
        let (mut there, mut jni) = (null_mut(), null_mut());
        // SAFETY: per the contract above, and there is room for the answer. (It is an error if this thread may not ask yet.)
        let ours = unsafe { GetEnv.get(vm)(vm, &mut there, JNI_VERSION_1_6) } != 0;
        if ours {
            // (It stays what it is called. Else Java would give it a name of its own, and Android's report of a crash that one.)
            let mut called = JavaVMAttachArgs { version: JNI_VERSION_1_6, name: THREAD.as_ptr(), group: null_mut() };
            // SAFETY: as above, and what is handed over is there until this is done.
            let answer = unsafe { AttachCurrentThread.get(vm)(vm, &mut jni, (&raw mut called).cast()) };
            if answer != 0 {
                return Err(format!("Java does not talk to this thread ({answer})"));
            }
        } else {
            jni = there.cast();
        }
        // SAFETY: Java has just given it to this thread. (If there is no memory for this, something is thrown as well.)
        unsafe {
            if PushLocalFrame.get(jni)(jni, ROOM) != 0 {
                ExceptionClear.get(jni)(jni);
                if ours {
                    DetachCurrentThread.get(vm)(vm);
                }
                return Err("Java has no memory for this".into());
            }
        }
        Ok(Self { vm, jni, level, ours })
    }

    /// Everything that `work` gets from Java is given back afterwards.
    pub fn apart<T>(&self, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let jni = self.jni;
        // SAFETY: it belongs to this thread, for as long as `self` is there.
        if unsafe { PushLocalFrame.get(jni)(jni, ROOM) } != 0 {
            return Err(self.thrown());
        }
        let result = work();
        // SAFETY: as above, and nobody has any of that any more.
        unsafe { PopLocalFrame.get(jni)(jni, null_mut()) };
        result
    }

    /// Calls something that gives a thing. If it gives none that is a refusal, too.
    pub fn object(&self, member: &Member, on: jobject, arguments: &[jvalue]) -> Result<jobject, String> {
        let thing = self.object_or_null(member, on, arguments)?;
        if thing.is_null() { Err(format!("{}: Android gives nothing", member.name.to_str().unwrap_or_default())) } else { Ok(thing) }
    }

    /// Calls something that gives a thing, or null.
    pub fn object_or_null(&self, member: &Member, on: jobject, arguments: &[jvalue]) -> Result<jobject, String> {
        if let Answer::Thing(thing) = self.ask(member, on, arguments)? { Ok(thing) } else { another_kind(member) }
    }

    /// Calls something that gives a number.
    pub fn number(&self, member: &Member, on: jobject, arguments: &[jvalue]) -> Result<i32, String> {
        if let Answer::Number(number) = self.ask(member, on, arguments)? { Ok(number) } else { another_kind(member) }
    }

    /// Calls something that gives a long one.
    pub fn long(&self, member: &Member, on: jobject, arguments: &[jvalue]) -> Result<i64, String> {
        if let Answer::Long(number) = self.ask(member, on, arguments)? { Ok(number) } else { another_kind(member) }
    }

    /// Calls something, whatever it gives.
    pub fn call(&self, member: &Member, on: jobject, arguments: &[jvalue]) -> Result<(), String> {
        self.ask(member, on, arguments).map(|_| ())
    }

    /// Calls a method of `on`, or whatever else `member` is, with these arguments.
    fn ask(&self, member: &Member, on: jobject, arguments: &[jvalue]) -> Result<Answer, String> {
        let name = member.name.to_str().unwrap_or_default();
        if self.level < member.from {
            return Err(format!("{name}: only from API level {} on", member.from));
        }
        if member.kind == Kind::Method && on.is_null() {
            return Err(format!("{name}: there is nothing that could do it"));
        }
        // SAFETY: `xtask abi` has found it in Android's own classes, by its class, name and signature. That `on` and the arguments
        // are what these say is up to the few lines that call this, and the phone that is played looks at every one of them.
        unsafe { self.attempt(member, on, arguments) }.ok_or_else(|| format!("{name}: {}", self.thrown()))
    }

    /// The same. If something is thrown it is not looked at: `None`.
    ///
    /// # Safety
    /// `on` and the arguments are what the member's class and signature say, and this Android has it.
    unsafe fn attempt(&self, member: &Member, on: jobject, arguments: &[jvalue]) -> Option<Answer> {
        let (jni, arguments) = (self.jni, arguments.as_ptr());
        let (name, signature) = (member.name.as_ptr(), member.signature.as_ptr());
        // SAFETY: `jni` belongs to this thread, the names end, and all else is per the contract above. After each call it is asked
        // whether something was thrown, and nothing else is called then.
        unsafe {
            let class = FindClass.get(jni)(jni, member.class.as_ptr());
            self.is_well()?;
            if member.kind == Kind::Field {
                let field = GetStaticFieldID.get(jni)(jni, class, name, signature);
                self.is_well()?;
                let value = GetStaticObjectField.get(jni)(jni, class, field);
                return self.is_well().map(|()| Answer::Thing(value));
            }
            let find = if member.kind == Kind::Static { GetStaticMethodID.get(jni) } else { GetMethodID.get(jni) };
            let method = find(jni, class, name, signature);
            self.is_well()?;
            let gives = member.signature.to_bytes().rsplit(|byte| *byte == b')').next().and_then(|gives| gives.first());
            let answer = match (member.kind, gives) {
                (Kind::New, _) => Answer::Thing(NewObjectA.get(jni)(jni, class, method, arguments)),
                (Kind::Static, _) => Answer::Thing(CallStaticObjectMethodA.get(jni)(jni, class, method, arguments)),
                (_, Some(b'V')) => {
                    CallVoidMethodA.get(jni)(jni, on, method, arguments);
                    Answer::Nothing
                }
                (_, Some(b'I')) => Answer::Number(CallIntMethodA.get(jni)(jni, on, method, arguments)),
                (_, Some(b'J')) => Answer::Long(CallLongMethodA.get(jni)(jni, on, method, arguments)),
                _ => Answer::Thing(CallObjectMethodA.get(jni)(jni, on, method, arguments)),
            };
            self.is_well().map(|()| answer)
        }
    }

    /// `None` if something was thrown that nobody has looked at yet.
    fn is_well(&self) -> Option<()> {
        // SAFETY: it belongs to this thread. This may be asked at any time.
        (unsafe { ExceptionCheck.get(self.jni)(self.jni) } == 0).then_some(())
    }

    /// What was thrown, in Java's words. Afterwards Java may be asked for something again.
    fn thrown(&self) -> String {
        let jni = self.jni;
        // SAFETY: it belongs to this thread, and these two may be called then.
        let thrown = unsafe {
            let thrown = ExceptionOccurred.get(jni)(jni);
            ExceptionClear.get(jni)(jni);
            thrown
        };
        // SAFETY: whatever is thrown is of this class, and every Android has that.
        let words = if thrown.is_null() { None } else { unsafe { self.attempt(&IN_WORDS, thrown, &[]) } };
        // SAFETY: as above. (That may have thrown something, too.)
        unsafe { ExceptionClear.get(jni)(jni) };
        let words = if let Some(Answer::Thing(words)) = words { self.words(words) } else { None };
        words.unwrap_or_else(|| "Java does not say why".into())
    }

    /// What a text of Java's has in it, or as much of that as is taken from there. `None` for null.
    pub fn words(&self, text: jstring) -> Option<String> {
        if text.is_null() {
            return None;
        }
        let jni = self.jni;
        // SAFETY: it belongs to this thread, and that is a text of Java's.
        let long = unsafe { GetStringLength.get(jni)(jni, text) }.clamp(0, LONGEST);
        let mut bytes = vec![0u8; 3 * long as usize + 1];
        // SAFETY: as above. So many units are there, each of them is three bytes at most, and a 0 comes after them.
        unsafe { GetStringUTFRegion.get(jni)(jni, text, 0, long, bytes.as_mut_ptr().cast()) };
        let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
        Some(plain(&bytes[..end]))
    }

    /// A text for Java, as an argument.
    pub fn say(&self, words: &CStr) -> Result<jvalue, String> {
        let jni = self.jni;
        // SAFETY: it belongs to this thread, and the text ends.
        let text = unsafe { NewStringUTF.get(jni)(jni, words.as_ptr()) };
        self.is_well().map(|()| thing(text)).ok_or_else(|| self.thrown())
    }
}

impl Drop for Java {
    fn drop(&mut self) {
        // SAFETY: they belong to this thread, and nobody has anything any more that has come from there.
        unsafe {
            PopLocalFrame.get(self.jni)(self.jni, null_mut());
            if self.ours {
                DetachCurrentThread.get(self.vm)(self.vm);
            }
        }
    }
}
