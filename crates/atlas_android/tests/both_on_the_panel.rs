//! The debug package that may go online, on a phone that is played (docs/parts/internet.md): there is the debug panel alone, and in it the
//! switch for the internet.
//!
//! Only with both features: `cargo test -p atlas_android --features internet,debug,e2e/internet,e2e/debug --test both_on_the_panel`.

mod person;

use person::{Display, Person, on, on_android, server};

const DISPLAY: Display = on((360, 800, 0), 1, ([24, 24], 8, 4, 1), ([0, 384], 45, 26, 1));

impl Person<'_> {
    /// Opens the panel, on which it is off.
    fn opens_it(&mut self) {
        self.waits("the debug panel's button", |person| person.finds("debug").or(person.finds("/s")).is_some());
        assert_eq!(self.finds("Kp "), None, "the other button is there as well: {:#?}", self.reads());
        let at = self.middle((2, 1), "xxxx");
        self.down(0, at);
        self.up(0);
        self.is_open = true;
        self.waits_for("PARTS");
        self.waits_for("It is off. Nobody is asked.");
        self.rests();
    }

    /// On PARTS, where it is off: reads what it would be to turn it on, and does.
    fn turns_it_on(&mut self) {
        self.taps("○internet");
        self.waits_for("TURN ON");
        self.has_read_it();
        self.taps("TURN ON");
    }
}

/// It is off at the first start, and nobody is asked. The first tap says what it would be to turn it on, and has turned nothing on. There the button is
/// that does, and it takes no finger that went down in the same second. Then one question goes out, and the panel says so in both places. One tap
/// turns it off again, and two taps do no more than that.
#[test]
fn e2e_on_android_the_debug_panel_has_a_switch_for_the_internet() {
    let _gpu = on_android();
    // (With a disk: where nothing can be kept nobody is asked, and the panel says other words. That is the test after this one.)
    let folder = server::folder("both");
    let phone = server::phone(DISPLAY, Some(&folder), server::options());
    let mut person = Person::new(&phone, DISPLAY);
    person.opens_it();
    assert_eq!(server::asked(&phone), 0, "nobody has turned it on");
    let turned = |what: &str| phone.log().iter().filter(|line| line.contains(&format!("turned {what}"))).count();
    // (With its sign, for NOW has a line about the internet as well, and may still be there.)
    person.taps("PARTS");
    for _ in 0..2 {
        person.taps("○internet");
        person.waits_for("Turn on the internet?");
        person.waits_for("Every server sees that.");
        person.taps("TURN ON");
        person.rests();
        assert!(person.finds("Turn on the internet?").is_some(), "it takes a finger too soon: {:#?}", person.reads());
        person.taps("leave it off");
        person.waits_for("○internet");
    }
    assert_eq!((turned("on"), server::asked(&phone)), (0, 0), "nobody has turned it on: {:#?}", phone.log());
    person.turns_it_on();
    person.waits_for("kp.gfz.de may be asked from now on.");
    person.waits_for("●internet");
    person.taps("NOW");
    person.waits_for("It is on");
    // (It goes out a second after the tap, and on a quick machine all has come to rest by then.)
    person.waits("a question", |_| server::asked(&phone) > 0);
    person.rests();
    assert_eq!((turned("on"), server::asked(&phone)), (1, 1));
    person.taps("PARTS");
    let at = person.waits_for("●internet");
    let (x, y) = person.middle(at, "●internet");
    let mut tap = || [person.fingers.after(0.05).down(0, x, y), person.fingers.after(0.05).up(0)];
    let both = [tap(), tap()].concat();
    person.activity.inputs(both);
    person.rests();
    assert!(person.finds("Nobody is asked any more.").is_some(), "two taps are not as good as one: {:#?}", person.reads());
    person.taps("NOW");
    person.waits_for("It is off. Nobody is asked.");
    person.rests();
    assert_eq!((turned("on"), server::asked(&phone)), (1, 1), "it is off");
    person.ends();
}

/// A phone on which nothing can be kept, neither that it is on nor when somebody was asked last. So nobody is, and the panel says in both places why,
/// and not that somebody may be. To turn it off nothing has to be kept there.
#[test]
fn e2e_on_android_the_debug_panel_says_that_it_was_not_kept() {
    let _gpu = on_android();
    let folder = server::folder("both_nothing").join("is_not_there/files");
    let phone = server::phone(DISPLAY, Some(&folder), server::options());
    let mut person = Person::new(&phone, DISPLAY);
    person.opens_it();
    person.taps("PARTS");
    person.turns_it_on();
    person.waits_for("internet: this is not kept");
    person.waits_for("●internet");
    assert_eq!(person.finds("may be asked"), None, "{:#?}", person.reads());
    person.taps("NOW");
    // (That is what follows from it, and at the end of a page that has more than there is room for.)
    person.brings("What is wrong: nobody is asked");
    person.rests();
    assert_eq!(server::asked(&phone), 0);
    person.taps("PARTS");
    person.taps("●internet");
    person.waits_for("Nobody is asked any more.");
    person.taps("NOW");
    person.waits_for("It is off. Nobody is asked.");
    person.rests();
    assert_eq!(server::asked(&phone), 0);
    person.ends();
}
