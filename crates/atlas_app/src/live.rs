//! The northern lights as strong as they are now (`--live kp`): **the only thing that the program asks anybody for, and only if
//! somebody has told it to.** What it asks stands in `atlas_gate::ask`, when in `atlas_live`, and by what way in its `wire.rs`.
//! Here is when nobody is asked at all, and what of an answer is on show (`docs/parts/ask.md`).
//!
//! On a phone whoever has the package that can use the internet turns it on by hand ([`Lights::turn`]). That is kept, and nothing else
//! turns it on.

use crate::{Args, complain, kp, now, say};
use alloc::format;
use alloc::string::{String, ToString};
use atlas_gate::Kp;
use atlas_gate::ask::Source;
use atlas_live::{CONNECTS, Https, Live, Told};
#[cfg(not(feature = "internet"))]
use atlas_sys::variable;
use atlas_sys::{Path, make_folder};
use core::fmt::Write as _;
use core::time::Duration;
#[cfg(feature = "internet")]
use {
    alloc::boxed::Box,
    atlas_gate::ask::Ask,
    atlas_live::last_of,
    atlas_sys::{keep_file, read_file},
};

const KP: Source = Source::Kp;
/// Seconds in which the lights go from one number to the next.
const GLIDES: f64 = 30.0;
/// A folder of ours in the one that each user of a Mac has for what programs keep. (`Library/Caches` is no place for it: the system
/// empties that when its disk is full, and with it goes when somebody was asked last.)
#[cfg(not(feature = "internet"))]
const FOLDER: &str = "Library/Application Support/atlas-maps-app";
/// So long whoever makes a single picture waits for an answer: a little longer than one may take.
pub const PATIENCE: Duration = Duration::from_secs(35);
/// No answer has a number for a moment that is further away than this, in seconds.
const NEAR: f64 = 2.0 * 86_400.0;
const TOO_EARLY: &str = "there is no number for this moment, and it is too early to ask again";
#[cfg(feature = "internet")]
const NO_FOLDER: &str = "there is no folder for it";

/// Whether somebody can be asked for what `--live` names.
pub fn check(name: &str) -> Result<(), String> {
    if name != KP.about().name {
        return Err(format!("--live {name}: there is only --live {}", KP.about().name));
    }
    if CONNECTS { Ok(()) } else { Err("--live: this system has no connection yet".to_string()) }
}

/// How strong the northern lights are, from one picture to the next.
pub struct Lights {
    /// As strong as somebody has said, or as usual, and what was measured, if that is out of a file. It counts as long as there is no
    /// number for the moment that is shown.
    given: f32,
    of_a_file: Option<Kp>,
    /// Somebody has said `--live`, or has turned it on by hand. Nobody is ever asked without this. (Nothing here remembers the first one. But on
    /// a phone Android hands over what somebody has typed to every start, until it is started anew itself.)
    on: bool,
    /// Nothing is in the way of asking.
    may_ask: bool,
    /// The lights are on.
    wanted: bool,
    /// The moment that is shown, if it stands still.
    time: Option<f64>,
    /// There while somebody is asked.
    live: Option<Live>,
    /// What it says of its news, and what it told then.
    news: u32,
    told: Told,
    /// What was measured for the moment that is shown, and whether anything ever was.
    kp: Option<Kp>,
    measured: bool,
    glide: Glide,
    /// Why nobody can be asked, or why what somebody has chosen could not be kept.
    #[cfg(feature = "internet")]
    trouble: Option<String>,
}

/// All that there is to see of it, for whoever has turned it on or may do so.
#[cfg(feature = "internet")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State<'a> {
    /// Somebody has turned it on.
    pub on: bool,
    /// The lights are on. As long as they are not nobody is asked, whatever somebody has turned on.
    pub lights: bool,
    /// A question is on its way, or will be within a second.
    pub waits: bool,
    /// What was measured for the moment that is shown.
    pub kp: Option<Kp>,
    /// When somebody was asked last, or the program tried to, also before this start and before it was turned off: seconds since the beginning
    /// of 1970, in UTC. `None` if nobody ever was, or if nobody can say when.
    pub last: Option<i64>,
    /// If it is on: why there is no number, or why it will be off again after this start. If it is off: only that this could not be kept,
    /// and so it may be on again after this start. Then this is the reason, and nothing else.
    pub wrong: Option<&'a str>,
}

/// From one strength to another, since when.
#[derive(Clone, Copy)]
struct Glide {
    from: f32,
    to: f32,
    since: f64,
}

impl Glide {
    fn at(strength: f32) -> Self {
        Self { from: strength, to: strength, since: 0.0 }
    }

    fn strength(self, seconds: f64) -> f32 {
        let share = ((seconds - self.since) / GLIDES).clamp(0.0, 1.0) as f32;
        self.from + (self.to - self.from) * share
    }
}

impl Lights {
    /// Asks nobody yet, and does nothing else but to look what somebody has chosen, on a phone. (Not if the program measures itself: then there
    /// is no page that says whose a number is, and what is measured would depend on who has tapped what.)
    pub(crate) fn new(args: &Args) -> Self {
        #[cfg(not(feature = "internet"))]
        let on = args.live;
        #[cfg(feature = "internet")]
        let on = args.live || !args.measure && is_on();
        Self {
            given: args.kp,
            of_a_file: args.kp_from,
            on,
            may_ask: on,
            wanted: false,
            time: args.time,
            live: None,
            news: 0,
            #[cfg(not(feature = "internet"))]
            told: Told::default(),
            #[cfg(feature = "internet")]
            told: Told::only(atlas_window::folder().and_then(|folder| last_of(KP, &folder))),
            kp: None,
            measured: false,
            glide: Glide::at(args.kp),
            #[cfg(feature = "internet")]
            trouble: None,
        }
    }

    /// How strong they are at this `moment`, by the clock, in a picture so many `seconds` after some other one. `wanted`: somebody
    /// wants to see them. As long as nobody does, nobody is asked. This waits for nothing.
    pub fn look(&mut self, wanted: bool, moment: f64, seconds: f64) -> f32 {
        self.wanted = wanted;
        // (Where there is no connection the compiler sees that nothing of what follows is ever needed, and leaves it out.)
        if !CONNECTS || !self.may_ask {
            return self.given;
        }
        if wanted != self.live.is_some() {
            #[cfg(feature = "internet")]
            self.remember();
            self.live = if wanted { self.start() } else { None };
            self.news = 0;
        }
        let Some(live) = self.live() else { return self.glide.strength(seconds) };
        // (Nobody was to be asked as long as the program was not on show.)
        #[cfg(feature = "internet")]
        if live.rests() && atlas_window::on_show().is_none_or(|it| it.is()) {
            live.go_on();
        }
        let news = live.news();
        if news != self.news {
            (self.news, self.told) = (news, live.told());
            if let Some(why) = self.told.wrong.as_ref().filter(|_| !self.told.is_asking()) {
                complain("--live kp", &format!("{}: {why}", KP.about().host));
            }
        }
        let kp = self.told.kp(moment as i64);
        if kp != self.kp {
            let to = kp.map_or(self.given, Kp::value);
            // (The first one is there at once. What was on show until then nobody has measured.)
            let from = if self.measured { self.glide.strength(seconds) } else { to };
            (self.kp, self.measured, self.glide) = (kp, true, Glide { from, to, since: seconds });
            self.tell();
        }
        self.glide.strength(seconds)
    }

    /// The same, but it waits for an answer, and says if there is none: for whoever makes a single picture and has nothing else
    /// to do.
    pub fn wait(&mut self, wanted: bool, moment: f64, seconds: f64) -> f32 {
        self.look(wanted, moment, seconds);
        let Some(live) = self.live() else { return self.given };
        live.settle(PATIENCE);
        let strength = self.look(wanted, moment, seconds);
        if self.kp.is_none() {
            if self.told.wrong.is_none() {
                complain("--live kp", TOO_EARLY);
            }
            self.tell();
        }
        strength
    }

    /// Whoever asks, while somebody is asked: nobody, and nothing of it in the program, where there is no connection.
    fn live(&self) -> Option<&Live> {
        if CONNECTS { self.live.as_ref() } else { None }
    }

    /// What somebody has measured of what is on show, if anybody has.
    fn known(&self) -> Option<Kp> {
        self.kp.or(self.of_a_file)
    }

    /// Says how strong they are, for which hours, and who has measured it, or that nobody has.
    fn tell(&self) {
        match self.known() {
            Some(kp) => say(format_args!("kp               {}", kp::from(kp))),
            None => say(format_args!("kp               {:.2}, which nobody has measured", self.given)),
        }
    }

    /// Whether something was told that no picture has seen yet.
    pub fn has_news(&self) -> bool {
        self.live().is_some_and(|live| live.news() != self.news)
    }

    /// The one place of the program that has somebody asked. (Nobody gets here where there is no connection.)
    fn start(&mut self) -> Option<Live> {
        // (On a phone it is Java that has a connection.)
        let wire = Https {
            #[cfg(feature = "internet")]
            java: atlas_window::java(),
            #[cfg(feature = "internet")]
            is_open: atlas_window::on_show().map(|it| Box::new(move || it.is()) as _),
        };
        let started = self.folder().and_then(|folder| Live::start(KP, &folder, wire));
        // (It would hardly go better in the next picture.)
        self.may_ask = started.is_ok();
        let why = match started {
            Ok(live) => return Some(live),
            Err(why) => why,
        };
        // From now on they are as strong as was given. If a number was known until the lights went off, it is not on show any more.
        (self.kp, self.glide) = (None, Glide::at(self.given));
        let why = format!("nobody is asked: {why}");
        complain("--live kp", &why);
        #[cfg(feature = "internet")]
        (self.trouble = Some(why));
        self.tell();
        None
    }

    /// Where is kept when somebody was asked, and what the answer was. It is made if there is none.
    fn folder(&self) -> Result<Path, String> {
        if self.time.is_some_and(|time| (time - now()).abs() > NEAR) {
            return Err("nobody has a number for a moment that is so far away (--time)".to_string());
        }
        let folder = place()?;
        make_folder(&folder).map_err(|why| format!("{folder}: {why}"))?;
        Ok(folder)
    }

    /// For a picture in a file: whose number is in it. Nothing if nobody has measured it, or the lights are off.
    pub fn whose(&self) -> Option<String> {
        self.known().filter(|_| self.wanted).map(|kp| format!("Kp {}", kp::from(kp)))
    }

    /// For the title of the window: how strong they are, for which hours, and who says so.
    pub fn write(&self, text: &mut String) {
        let _ = match self.known() {
            Some(kp) => {
                let (hour, file) = (kp::hour(kp), if self.kp.is_none() { ", from a file" } else { "" });
                write!(text, "  Kp {:.2}, {hour:02}:00 to {:02}:00 UTC, GFZ (CC BY 4.0){file}", kp.value(), hour + 3)
            }
            None if self.on => write!(text, "  Kp {:.2}, not measured", self.given),
            None => return,
        };
    }

    /// For `--measure`: what was asked, and what came of it. Nothing if nobody was to be asked.
    pub fn line(&self) -> Option<String> {
        self.live().map(|_| self.told.line(KP, now() as i64))
    }
}

/// On a Mac that is a folder of the user's.
#[cfg(not(feature = "internet"))]
fn place() -> Result<Path, String> {
    let home = variable(c"HOME").filter(|home| home.starts_with('/')).ok_or("HOME does not say where the folder of the user is")?;
    Ok(Path::from(&home).join(FOLDER))
}

/// On a phone it is one that Android has for it, or there is none. (`HOME` is no place for it. In a test on a Mac that would be the folder of
/// whoever runs it.)
#[cfg(feature = "internet")]
fn place() -> Result<Path, String> {
    atlas_window::folder().ok_or_else(|| NO_FOLDER.to_string())
}

/// The switch of the package that can use the internet.
#[cfg(feature = "internet")]
impl Lights {
    /// Somebody has turned it on or off. The next picture goes by that, and so does every start from now on, until somebody does it
    /// again.
    ///
    /// On: nobody is asked before a second has gone by, so that a tap by mistake can be taken back.
    ///
    /// Off: nobody is asked any more, and nothing is sent that was not sent yet. The lights are as strong as usual again. How often
    /// somebody was asked stays, so nobody is asked more often by whoever turns it off and on.
    pub fn turn(&mut self, on: bool) {
        say(format_args!("live kp          turned {}", if on { "on" } else { "off" }));
        (self.on, self.may_ask, self.trouble) = (on, on, None);
        if !on {
            self.remember();
            self.live = None;
            self.told = Told::only(self.told.last);
            (self.kp, self.measured, self.glide) = (None, false, Glide::at(self.given));
        }
        if let Err(why) = keep(on) {
            let whole = format!("this is not kept for the next start: {why}");
            complain("--live kp", &whole);
            // (What follows from it, if it is off, whoever shows it says in words of his own.)
            self.trouble = Some(if on { whole } else { why });
        }
    }

    /// For whoever shows it. This reads no file, waits for nobody and takes no memory, so it can be looked at for each picture.
    pub fn state(&self) -> State<'_> {
        let asks = self.live.as_ref().filter(|live| live.is_settled() || self.told.is_asking());
        let waits = asks.is_some() && self.told.is_asking();
        let wrong = asks.filter(|_| !waits).and_then(|_| match &self.told.wrong {
            Some(why) => Some(why.as_str()),
            None => self.known().is_none().then_some(TOO_EARLY),
        });
        State {
            on: self.on,
            lights: self.wanted,
            waits,
            kp: self.known(),
            // (One of later than now is from a clock that was wrong.)
            last: self.told.last.filter(|last| *last <= now() as i64),
            wrong: self.trouble.as_deref().or(wrong),
        }
    }

    /// Whoever asks is about to go. What he has found out is all that will be known of it. (Without news of his that is what is known here
    /// already. He may not even have looked at the disk yet.)
    fn remember(&mut self) {
        if let Some(live) = self.live.as_ref().filter(|live| live.news() != self.news) {
            self.told = live.told();
        }
    }
}

/// What somebody agrees to who turns it on: who is asked, how often, and for what, word for word as on the first day of all. This is
/// what is kept of it. So if a later version asks for anything else, or more often, what an earlier one has kept says nothing any more, and
/// nobody is asked until somebody turns it on once again.
#[cfg(feature = "internet")]
fn agreed() -> String {
    let (about, question) = (KP.about(), Ask::every().next().map(Ask::text).unwrap_or_default());
    format!("{} may be asked, at most {} times in 24 hours:\n{question}", about.host, about.a_day)
}

/// Where that is kept: the folder, and the file that is only there if it is on. None if there is no folder for it.
#[cfg(feature = "internet")]
fn choice() -> Option<(Path, Path)> {
    let folder = atlas_window::folder()?;
    let file = folder.join(&format!("{}.on", KP.about().name));
    Some((folder, file))
}

/// Whether somebody has turned it on. If there is nothing, or anything else than what is kept of that, nobody has.
#[cfg(feature = "internet")]
fn is_on() -> bool {
    let Some((_, file)) = choice() else { return false };
    let agreed = agreed();
    read_file(&file, agreed.len()).is_ok_and(|there| there == agreed.as_bytes())
}

/// Keeps what somebody has chosen.
#[cfg(feature = "internet")]
fn keep(on: bool) -> Result<(), String> {
    // (Where there is no folder it is off in every start.)
    let Some((folder, file)) = choice() else { return if on { Err(NO_FOLDER.to_string()) } else { Ok(()) } };
    let there = if on { make_folder(&folder) } else { Ok(()) };
    // (To take a file away needs no room. So it can be turned off on a phone that is full.)
    let agreed = on.then(agreed);
    there.and_then(|()| keep_file(&file, agreed.as_deref().map(str::as_bytes))).map_err(|why| why.to_string())
}

/// For tests: the lights of a phone's program that was started with these options. (See `crate::activity`.)
#[cfg(all(feature = "internet", feature = "stand-in"))]
pub fn lights(options: &str) -> Result<Lights, String> {
    const MEASURE: &str = "--measure";
    let measure = options.split_whitespace().any(|option| option == MEASURE);
    let options = ["--window"].into_iter().chain(options.split_whitespace().filter(|option| *option != MEASURE));
    crate::parse_args(options.map(String::from), false).map(|args| Lights::new(&Args { measure, ..args }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_measure::{AllocScope, heap_tracking_active};
    use e2e as _; // (It counts what is taken from memory.)

    #[test]
    fn a_new_number_glides_in() {
        let glide = Glide { from: 2.0, to: 5.0, since: 100.0 };
        for (seconds, right) in [(99.0, 2.0), (100.0, 2.0), (110.0, 3.0), (115.0, 3.5), (130.0, 5.0), (1.0e9, 5.0)] {
            assert!((glide.strength(seconds) - right).abs() < 1.0e-5, "{seconds}: {}", glide.strength(seconds));
        }
        assert_eq!(Glide::at(3.0).strength(-5.0), 3.0);
    }

    fn args(options: &[&str]) -> Args {
        crate::parse_args(options.iter().map(|option| option.to_string()), false).expect("options that are right")
    }

    /// Without `--live` it is the strength that was given, and nothing else happens: nobody is there who could ask.
    #[test]
    fn switched_off_there_is_nobody() {
        let args = args(&["--measure", "--aurora", "4"]);
        // (In the tests of the whole workspace `now` also asks the phone that is played whether it has slept. The lock of that phone, one
        // of std's, takes memory on a Mac when it is used for the first time, whoever that is. On 2026-12-25 it was this test, which then
        // counted what is no part of the program.)
        now();
        let scope = AllocScope::begin();
        let mut lights = Lights::new(&args);
        for wanted in [true, false, true] {
            assert_eq!(lights.look(wanted, now(), 5.0), 4.0);
            assert_eq!(lights.wait(wanted, now(), 5.0), 4.0);
        }
        assert_eq!((scope.allocs(), heap_tracking_active()), (0, true));
        assert!(lights.live.is_none() && lights.line().is_none() && !lights.has_news());
        let mut title = String::new();
        lights.write(&mut title);
        assert_eq!(title, "");
    }

    fn title(lights: &Lights) -> String {
        let mut title = "Atlas".to_string();
        lights.write(&mut title);
        title
    }

    /// What was measured for the three hours that begin at this hour of a day.
    fn measured(hour: i64, thirds: u8) -> Option<Kp> {
        Some(Kp { begins: 20_812 * 86_400 + hour * 3600, thirds })
    }

    /// The title says how strong they are, for which hours, and who has measured it. The licence asks for that. If nobody has, it
    /// says so.
    #[test]
    fn the_title_names_who_has_measured_it() {
        let mut lights = Lights::new(&args(&["--window", "--aurora", "5"]));
        lights.on = true;
        assert_eq!(title(&lights), "Atlas  Kp 5.00, not measured");
        lights.of_a_file = measured(3, 15);
        for on in [true, false] {
            lights.on = on;
            assert_eq!(title(&lights), "Atlas  Kp 5.00, 03:00 to 06:00 UTC, GFZ (CC BY 4.0), from a file");
        }
        for (hour, right) in [(6, "06:00 to 09:00"), (21, "21:00 to 24:00")] {
            lights.kp = measured(hour, 13);
            assert_eq!(title(&lights), format!("Atlas  Kp 4.33, {right} UTC, GFZ (CC BY 4.0)"));
        }
    }

    /// A number was known, the lights went off and on again, and now nobody can be asked: here because the moment is one of long ago,
    /// which nobody has a number for. Then they are as strong as was given, from the first picture on, and nobody has measured that.
    #[test]
    fn no_number_is_left_when_nobody_can_be_asked_any_more() {
        if !CONNECTS {
            return;
        }
        let mut lights = Lights::new(&args(&["--window", "--aurora", "5"]));
        (lights.on, lights.may_ask, lights.time) = (true, true, Some(0.0));
        (lights.kp, lights.measured, lights.glide) = (measured(6, 24), true, Glide::at(8.0));
        for seconds in [1.0, 2.0] {
            assert_eq!(lights.look(true, now(), seconds), 5.0);
            assert_eq!((title(&lights), lights.whose()), ("Atlas  Kp 5.00, not measured".to_string(), None));
        }
    }

    #[test]
    fn only_what_is_there_can_be_asked_for() {
        assert_eq!(check("kp").is_ok(), CONNECTS);
        assert_eq!(check("weather"), Err("--live weather: there is only --live kp".to_string()));
    }
}
