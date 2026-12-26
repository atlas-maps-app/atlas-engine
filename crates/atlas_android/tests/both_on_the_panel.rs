//! The debug package that may go online, on a phone that is played (docs/parts/internet.md): there is the debug panel alone, and in it the
//! switch for the internet.
//!
//! Only with both features: `cargo test -p atlas_android --features internet,debug,e2e/internet,e2e/debug --test both_on_the_panel`.

mod person;

use person::{Display, Person, on, on_android, phone};

const PLAIN: &str = "--time 1.75e9 --exposure 1 --tier 0 --no-dither --no-atmosphere --no-stars";
const DISPLAY: Display = on((360, 800, 0), 1, ([24, 24], 8, 4, 1), ([0, 384], 45, 26, 1));

/// It is off at the first start. One tap turns it on, and one more off again, and the panel says so in both places.
#[test]
fn e2e_on_android_the_debug_panel_has_a_switch_for_the_internet() {
    let _gpu = on_android();
    let phone = phone(DISPLAY, PLAIN);
    let mut person = Person::new(&phone, DISPLAY);
    person.waits("the debug panel's button", |person| person.finds("debug").or(person.finds("/s")).is_some());
    assert_eq!(person.finds("Kp "), None, "the other button is there as well: {:#?}", person.reads());
    let at = person.middle((2, 1), "xxxx");
    person.down(0, at);
    person.up(0);
    person.is_open = true;
    person.waits_for("PARTS");
    person.waits_for("It is off. Nobody is asked.");
    // (With its sign, for NOW has a line about the internet as well, and may still be there.)
    for (switch, says, stands) in
        [("○internet", "(kp.gfz.de) is asked now", "It is on"), ("●internet", "Nobody is asked any more.", "It is off. Nobody is asked.")]
    {
        person.taps("PARTS");
        person.taps(switch);
        person.waits_for(says);
        person.taps("NOW");
        person.waits_for(stands);
    }
    person.ends();
}
