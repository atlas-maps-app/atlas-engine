//! Asks Java for what only Java has: a file that others may see, somebody to hand it to, and why the program has ended before.
//! There is no Java in this program. All goes through the functions that Java offers to others (`atlas_sys::java`), by the names
//! in `ndk/java.rs`, and whatever it refuses is a sentence here.

use super::super::*;
use crate::ndk::java::*;
use alloc::format;
use atlas_gate::plain;
use atlas_sys::java::{Answer, Machine, Member, Refused, jstring, jvalue, thing};

/// So much of a text is taken from Java at most, in its units of 16 bits.
const LONGEST: i32 = 2000;

/// This thread, while it may ask Java for something.
pub(super) struct Java(atlas_sys::java::Java);

/// What nobody expects: the signature says something else than those who call it.
fn another_kind<T>(member: &Member) -> Result<T, String> {
    Err(format!("{:?} gives something else", member.name))
}

impl Java {
    /// # Safety
    /// `vm` is what an activity has, and `level` the API level of this Android.
    pub unsafe fn new(vm: *mut JavaVM, level: i32) -> Result<Self, String> {
        // SAFETY: per the contract above. A process has one Java, which is there as long as the process.
        let machine = unsafe { Machine::new(vm.cast(), level) };
        atlas_sys::java::Java::new(machine, THREAD).map(Self).map_err(|refused| match refused {
            Refused::Unheard(answer) => format!("Java does not talk to this thread ({answer})"),
            _ => "Java has no memory for this".into(),
        })
    }

    /// Everything that `work` gets from Java is given back afterwards.
    pub fn apart<T>(&self, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        self.0.apart(work).unwrap_or_else(|refused| Err(self.why(refused)))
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
        // SAFETY: `xtask abi` has found it in Android's own classes, by its class, name and signature. That `on` and the arguments
        // are what these say is up to the few lines that call this, and the phone that is played looks at every one of them.
        let answer = unsafe { self.0.ask(member, on, arguments) };
        answer.map_err(|refused| {
            let name = member.name.to_str().unwrap_or_default();
            match refused {
                Refused::TooOld => format!("{name}: only from API level {} on", member.from),
                Refused::OfNothing => format!("{name}: there is nothing that could do it"),
                refused => format!("{name}: {}", self.why(refused)),
            }
        })
    }

    /// What was thrown, in Java's words.
    fn why(&self, refused: Refused) -> String {
        let Refused::Thrown(thrown) = refused else { return "Java does not do it".into() };
        // SAFETY: whatever is thrown is of this class, and every Android has that. (That may throw something, too.)
        let words = unsafe { self.0.ask(&IN_WORDS, thrown, &[]) };
        let words = if let Ok(Answer::Thing(words)) = words { self.words(words) } else { None };
        words.unwrap_or_else(|| "Java does not say why".into())
    }

    /// What a text of Java's has in it, or as much of that as is taken from there. `None` for null.
    pub fn words(&self, text: jstring) -> Option<String> {
        // SAFETY: a text that this thread has just been given, as `ask`.
        (!text.is_null()).then(|| plain(&unsafe { self.0.words(text, LONGEST) }))
    }

    /// A text for Java, as an argument.
    pub fn say(&self, words: &CStr) -> Result<jvalue, String> {
        self.0.say(words).map(thing).map_err(|refused| self.why(refused))
    }
}
