//! `--live kp`: the northern lights as strong as they are now. The program that asks is the one that ships, the server is on
//! this machine, and there is a fence around both (`e2e::near`). And that nobody asks anybody without that option.
#![forbid(unsafe_code)]

use atlas_gate::Kept;
use atlas_gate::ask::Ask;
use atlas_live::CONNECTS;
use e2e::gpu_lock;
use e2e::near::{Fenced, HOST, Server, Shows, Speaks, Then, near, says, serves, text};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

const HAS_WINDOWS: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));
const DAY: i64 = 86_400;
const NEW: Speaks = Speaks::Tls13;
const CREDIT: &str = "GFZ Helmholtz Centre for Geosciences, CC BY 4.0";

fn now() -> i64 {
    atlas_sys::unix_time() as i64
}

fn program() -> String {
    e2e::program(env!("CARGO_BIN_EXE_atlas")).to_str().expect("a path of letters").to_string()
}

/// What only somebody who asks has to say: the name of the thread, and that no answer came in time.
const WHOEVER_ASKS: [&str; 2] = ["atlas-live", "there was no whole answer in time"];

/// Whether this text is in the program.
fn is_in_the_program(text: &str) -> bool {
    let program = std::fs::read(program()).expect("read the program");
    program.windows(text.len()).any(|bytes| bytes == text.as_bytes())
}

/// Whether there is a connection here. If not, the program has to say so, and nothing else, and nobody is in it who could ask.
fn connects() -> bool {
    assert_eq!(WHOEVER_ASKS.map(is_in_the_program), [CONNECTS; 2], "{WHOEVER_ASKS:?}");
    if !CONNECTS {
        let run = Command::new(program()).args(["--measure", "--live", "kp"]).output().expect("start the program");
        assert_eq!(run.status.code(), Some(2), "{}", text(&run));
        assert!(String::from_utf8_lossy(&run.stderr).starts_with("error: --live: this system has no connection yet\n"), "{}", text(&run));
        assert!(run.stdout.is_empty());
    }
    CONNECTS
}

/// The day that a question of this moment is about, as it says it.
fn date(moment: i64) -> String {
    let question = Ask::kp(moment).expect("a day of the list").text();
    question.split_once("&end=").expect("a day").1[..10].to_string()
}

/// A place and a moment at which it is night under the northern or the southern lights: no longer ago than a day.
struct Night {
    time: i64,
    options: Vec<String>,
}

impl Night {
    /// Midnight where the oval is nearest to the equator, on the side of the Earth that has winter.
    fn last() -> Self {
        let now = now();
        let is_north = atlas_geo::sun::sun_direction_ecef(now as f64).z < 0.0;
        let (lat, lon, heading, midnight) = if is_north { (57, -73, 0, 17_460) } else { (-57, 107, 180, 60_660) };
        let time = (now - midnight).div_euclid(DAY) * DAY + midnight;
        let options = format!("--lat {lat} --lon {lon} --heading {heading} --alt 400 --pitch 25 --time {time}");
        Self { time, options: options.split(' ').map(str::to_string).collect() }
    }

    /// What a server says to a question that has come now. For the three hours of this night it has the first number, and the
    /// second one for all others.
    fn answer(&self, question: &[u8], [measured, others]: [&str; 2]) -> Vec<u8> {
        let (now, question) = (now(), std::str::from_utf8(question).expect("a question"));
        let day = |name: &str| question.split_once(name).expect("a day").1[..10].to_string();
        let mut of = [vec![], vec![], vec![]];
        for date_of in [day("?start="), day("&end=")] {
            for hour in (0..24).step_by(3) {
                // (A number is there as soon as its three hours have begun.)
                if date_of == date(now) && hour > now.rem_euclid(DAY) / 3600 {
                    break;
                }
                let is_it = date_of == date(self.time) && (hour..hour + 3).contains(&(self.time.rem_euclid(DAY) / 3600));
                let number = if is_it { measured } else { others };
                for (list, item) in
                    of.iter_mut().zip([number.to_string(), format!("\"{date_of}T{hour:02}:00:00Z\""), "\"pre\"".to_string()])
                {
                    list.push(item);
                }
            }
        }
        let [numbers, times, status] = of.map(|list| list.join(","));
        let content =
            format!(r#"{{"Kp":[{numbers}],"datetime":[{times}],"meta":{{"source":"a test","license":"none"}},"status":[{status}]}}"#);
        let length = content.len();
        format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\nContent-Type: application/json\r\n\r\n{content}")
            .into_bytes()
    }
}

/// A server that has these numbers.
fn server(numbers: [&'static str; 2]) -> Server {
    let answer = move |question: &[u8], to: &mut std::process::ChildStdin| {
        let _ = to.write_all(&Night::last().answer(question, numbers)).and_then(|()| to.flush());
        Then::Ends
    };
    Server::new(Shows::Right, NEW, Arc::new(answer))
}

/// A folder of a user who has never had this program, as empty as they come.
fn home(name: &str) -> PathBuf {
    let folder = e2e::source::artefacts("live").join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("Library/Application Support")).expect("a folder");
    folder
}

fn kept(home: &Path) -> PathBuf {
    home.join("Library/Application Support/atlas-maps-app")
}

/// All that is in a folder, with the modes.
fn all_in(folder: &Path) -> Vec<(String, u32)> {
    let Ok(all) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut all: Vec<_> = all
        .map(|entry| {
            let entry = entry.expect("an entry");
            (entry.file_name().into_string().expect("letters"), entry.metadata().expect("its mode").permissions().mode() & 0o777)
        })
        .collect();
    all.sort();
    all
}

/// Behind the fence, as the user whose folder this is.
fn as_user<'a>(server: &Server, home: &Path) -> Fenced<'a> {
    near().fenced(server.port).env("HOME", home.to_str().expect("a path of letters"))
}

/// What the program needs for any picture here.
fn usual(atlas: &mut Command) {
    atlas.args(["--no-names", "--no-land", "--no-stars", "--no-relief", "--tier", "1"]);
    if let Some(lib) = e2e::vulkan_library() {
        atlas.args(["--vulkan", &lib]);
    }
}

/// A picture without the text that says whose work is in it, and that text.
fn without_notice(png: &[u8]) -> (Vec<u8>, String) {
    let (mut rest, mut text, mut at) = (png[..8].to_vec(), String::new(), 8);
    while at < png.len() {
        let size = u32::from_be_bytes(png[at..at + 4].try_into().expect("four bytes")) as usize;
        let chunk = &png[at..at + 12 + size];
        if &chunk[4..8] == b"iTXt" {
            text += std::str::from_utf8(&chunk[8..8 + size]).expect("UTF-8").strip_prefix("Copyright\0\0\0\0\0").expect("a copyright");
        } else {
            rest.extend(chunk);
        }
        at += chunk.len();
    }
    (rest, text)
}

/// The picture of this night with these options, and what was said.
fn picture(fenced: &Fenced, night: &Night, options: &str) -> (Vec<u8>, String, String) {
    picture_in(Path::new("."), fenced, night, options)
}

/// The same for a program that is started in this folder.
fn picture_in(place: &Path, fenced: &Fenced, night: &Night, options: &str) -> (Vec<u8>, String, String) {
    let path = e2e::source::artefacts("live").join("picture.png");
    let _ = std::fs::remove_file(&path);
    let mut atlas = fenced.command(&program());
    usual(&mut atlas);
    atlas.args(["--size", "160x100", "--measure", "--frames", "3", "--exposure", "1e6"]).args(&night.options);
    let run = atlas.args(options.split_whitespace()).arg("--out").arg(&path).current_dir(place).output().expect("start the program");
    assert!(run.status.success(), "{options}: {}", text(&run));
    let [out, err] = [run.stdout, run.stderr].map(|said| String::from_utf8(said).expect("text"));
    (std::fs::read(&path).expect("a picture"), out, err)
}

/// A file with an answer that somebody has fetched, for `--kp`.
fn file_with(night: &Night, number: &'static str) -> String {
    let answer = night.answer(Ask::kp(now()).expect("a day of the list").text().as_bytes(), [number, number]);
    let path = e2e::source::artefacts("live").join("fetched.json");
    std::fs::write(&path, content_of(&answer)).expect("write");
    path.to_str().expect("a path of letters").to_string()
}

fn content_of(answer: &[u8]) -> &[u8] {
    &answer[answer.windows(4).position(|end| end == b"\r\n\r\n").expect("a head") + 4..]
}

/// The whole way: the question goes to the server, its number is on show and is the one for the moment that is shown, whatever else
/// was said about how strong they are; it is said who has measured it. And the next start knows it without asking, wherever it starts.
#[test]
fn e2e_the_northern_lights_are_as_strong_as_they_are_now() {
    if !connects() || !serves("that the northern lights are as strong as they are now") {
        return;
    }
    let _gpu = gpu_lock();
    let (night, server, home) = (Night::last(), server(["8.000", "5.000"]), home("now"));
    let eight = picture(&as_user(&server, &home), &night, "--aurora 8").0;
    let two = picture(&as_user(&server, &home), &night, "--aurora 2").0;
    assert!(eight != two, "the lights do not show");
    assert_eq!((server.seen().len(), all_in(&kept(&home))), (0, vec![]), "nobody has said that somebody may be asked");

    let hour = night.time.rem_euclid(DAY) / 3600 / 3 * 3;
    let number = format!("kp               8.00, for the three hours from {hour:02}:00 UTC on ({CREDIT})\n");
    let of_a_file = format!("--kp {} --live kp", file_with(&night, "5.000"));
    let mut before = now();
    for (start, options) in ["--live kp --aurora 2", "--aurora 2 --live kp", &of_a_file].into_iter().enumerate() {
        let fenced = as_user(&server, &home);
        let place = home.join(["Library", "Library/Application Support", "."][start]);
        let (shown, out, err) = picture_in(&place, &fenced, &night, options);
        let (shown, whose) = without_notice(&shown);
        assert!(shown == eight && err.is_empty(), "{options}: not the picture of 8\n{out}{err}");
        assert_eq!(whose, format!("Kp 8.00, for the three hours from {hour:02}:00 UTC on ({CREDIT})"));
        assert_eq!((out.matches(&number).count(), out.contains("kp               5.00")), (1, false), "{out}");
        assert!(out.contains("later frames 0 total"), "somebody who asks costs pictures something\n{out}");
        let seen = server.seen();
        assert_eq!(seen.len(), 1, "{options}");
        let question = String::from_utf8(seen[0].question.clone()).expect("text");
        assert!([before, now()].iter().any(|time| Ask::kp(*time).expect("a day of the list").text() == question), "{question}");
        let line = if start == 0 {
            let came = night.answer(question.as_bytes(), ["8.000", "5.000"]).len();
            assert_eq!(fenced.said(), ["thread atlas-live", &format!("to {HOST} 443"), "judged true"]);
            format!(
                "live kp          asked 1, answered 1, failed 0, refused 0, not sent 0, 151 bytes out, {came} in; the last answer is of 0:0"
            )
        } else {
            assert_eq!(fenced.said(), ["thread atlas-live"]);
            "live kp          asked 0, answered 0, failed 0, refused 0, not sent 0, 0 bytes out, 0 in; the last answer is of 0:0"
                .to_string()
        };
        assert!(out.contains(&line), "{line}\n{out}");
        // Nobody else may look at what is kept.
        assert_eq!(all_in(&home.join("Library/Application Support")), [("atlas-maps-app".to_string(), 0o700)]);
        assert_eq!(all_in(&kept(&home)), [("kp.kept".to_string(), 0o600), ("kp.lock".to_string(), 0o600)]);
        // And there is nothing else in the user's folder.
        let names = |folder: &Path| all_in(folder).into_iter().map(|(name, _)| name).collect::<Vec<_>>();
        assert_eq!((names(&home), names(&home.join("Library"))), (vec!["Library".to_string()], vec!["Application Support".to_string()]));
        before = now();
    }
}

/// Then they are as strong as was said, or as usual, and it is said why. And nobody is asked again for a while.
#[test]
fn e2e_without_an_answer_they_are_as_strong_as_was_said() {
    if !connects() || !serves("what is shown without an answer") {
        return;
    }
    let _gpu = gpu_lock();
    let (night, home) = (Night::last(), home("no answer"));
    let server = Server::new(Shows::OtherName, NEW, says(b"nobody should hear this"));
    let two = picture(&as_user(&server, &home), &night, "--aurora 2").0;
    for (said, line, why) in [
        (
            3,
            "asked 1, answered 0, failed 0, refused 0, not sent 1, 0 bytes out, 0 in",
            "kp.gfz.de: the server does not show a good certificate for its name",
        ),
        (
            1,
            "asked 0, answered 0, failed 0, refused 0, not sent 0, 0 bytes out, 0 in",
            "there is no number for this moment, and it is too early to ask again",
        ),
    ] {
        let fenced = as_user(&server, &home);
        let (shown, out, err) = picture(&fenced, &night, "--aurora 2 --live kp");
        assert!(shown == two, "not the picture of 2\n{out}{err}");
        assert_eq!(err, format!("--live kp: {why}\n"));
        assert!(out.contains(&format!("live kp          {line}")), "{out}");
        assert!(out.starts_with("kp               2.00, which nobody has measured\n") && !out.contains("\nkp  "), "{out}");
        assert_eq!((fenced.said().len(), server.seen().len()), (said, 1), "{out}");
    }
    // What a file says somebody has measured, and that is said as well, also in the file of the picture.
    let (shown, out, _) = picture(&as_user(&server, &home), &night, &format!("--live kp --kp {}", file_with(&night, "5.000")));
    let (shown, whose) = without_notice(&shown);
    let hour = night.time.rem_euclid(DAY) / 3600 / 3 * 3;
    let number = format!("5.00, for the three hours from {hour:02}:00 UTC on ({CREDIT})");
    assert!(out.starts_with(&format!("kp               {number}\n")) && out.matches(CREDIT).count() == 1, "{out}");
    assert_eq!(whose, format!("Kp {number}"));
    assert!(shown == picture(&as_user(&server, &home), &night, "--aurora 5").0, "not the picture of 5");
    assert_eq!(server.seen().len(), 1);
}

/// If it could not be remembered when somebody was asked, or if no answer could have a number for the moment that is shown.
#[test]
fn e2e_where_an_answer_would_be_of_no_use_nobody_is_asked() {
    if !connects() {
        return;
    }
    let _gpu = gpu_lock();
    let (night, server, home) = (Night::last(), server(["8.000", "5.000"]), home("no use"));
    let bare = home.join("Library");
    let homeless = near().fenced(server.port).env("HOME", "somewhere");
    let long_ago = format!("--live kp --time {}", night.time - 3 * DAY);
    for (fenced, options, why) in [
        (homeless, "--live kp", "HOME does not say where the folder of the user is".to_string()),
        (
            as_user(&server, &bare),
            "--live kp",
            format!("{}/Library/Application Support/atlas-maps-app: No such file or directory (os error 2)", bare.display()),
        ),
        (as_user(&server, &home), &long_ago, "nobody has a number for a moment that is so far away (--time)".to_string()),
    ] {
        let (_, out, err) = picture(&fenced, &night, options);
        assert_eq!(err, format!("--live kp: nobody is asked: {why}\n"));
        assert!(out.starts_with("kp               3.00, which nobody has measured\n") && !out.contains("live kp"), "{out}");
        assert_eq!((fenced.said(), server.seen().len()), (vec![], 0), "{out}");
    }
    assert_eq!(all_in(&home.join("Library/Application Support")), []);
}

/// The names of all libraries that the loader has loaded.
fn loaded(run: &mut Command) -> BTreeSet<String> {
    let run = run.output().expect("start the program");
    assert!(run.status.success(), "{}", text(&run));
    let said = String::from_utf8_lossy(&run.stderr);
    let all: BTreeSet<String> = said.lines().filter_map(|line| Some(line.split_once("> ")?.1.to_string())).collect();
    all.into_iter().filter(|name| name.starts_with("/usr/lib/") || name.starts_with("/System/")).collect()
}

/// Without `--live`, or with the northern lights off, there is nobody who could ask: no thread, no file, no connection. And not one
/// library more is loaded than a program has that has a window.
#[test]
fn e2e_switched_off_nobody_is_there() {
    if !connects() {
        return;
    }
    let _gpu = gpu_lock();
    let (night, server, home) = (Night::last(), server(["8.000", "5.000"]), home("off"));
    let mut without = None;
    for options in ["--no-aurora", "--no-aurora --live kp", "--live kp --no-aurora", "--aurora 5"] {
        let fenced = as_user(&server, &home);
        let (shown, out, err) = picture(&fenced, &night, options);
        assert!(err.is_empty() && !out.contains("live kp") && !out.contains("\nkp  "), "{out}{err}");
        assert_eq!((fenced.said(), server.seen().len()), (vec![], 0), "{options}");
        assert_eq!(shown == *without.get_or_insert(shown.clone()), options != "--aurora 5", "{options}");
    }
    assert_eq!(all_in(&home.join("Library/Application Support")), []);

    // Nor does it remember that somebody has switched it on. It was last time, and by what is on the disk it would be time to ask.
    let asked = now() - DAY;
    let file = kept(&home).join("kp.kept");
    std::fs::create_dir(kept(&home)).expect("a folder");
    std::fs::write(kept(&home).join("kp.lock"), "").expect("write");
    std::fs::write(&file, Kept { asked, again: asked + 3600, used: asked, ..Kept::default() }.bytes("kp")).expect("write");
    let before = (std::fs::read(&file).expect("read"), all_in(&kept(&home)));
    let fenced = as_user(&server, &home);
    let (shown, out, err) = picture(&fenced, &night, "--aurora 5");
    assert!(err.is_empty() && !out.contains("live kp") && !out.contains("\nkp  "), "{out}{err}");
    assert_eq!((fenced.said(), server.seen().len()), (vec![], 0), "somebody is asked because it was switched on once");
    assert_eq!((std::fs::read(&file).expect("read"), all_in(&kept(&home))), before);
    assert!(shown != without.expect("a picture"), "the lights do not show");
    if serves("that it would have been time to ask") {
        picture(&fenced, &night, "--aurora 5 --live kp");
        assert_eq!(server.seen().len(), 1);
    }

    let folder = e2e::source::artefacts("live");
    let small = "#[link(name = \"AppKit\", kind = \"framework\")] #[link(name = \"QuartzCore\", kind = \"framework\")] #[link(name = \"objc\")]\n\
        unsafe extern \"C\" {}\nfn main() {}\n";
    std::fs::write(folder.join("small.rs"), small).expect("write a file");
    let mut rustc = Command::new("rustc");
    let made = rustc.args(["--edition=2024", "-o"]).arg(folder.join("small")).arg(folder.join("small.rs")).output().expect("start rustc");
    assert!(made.status.success(), "{}", text(&made));
    let fenced = as_user(&server, &home).alone().env("DYLD_PRINT_LIBRARIES", "1");
    let small = loaded(&mut fenced.command(folder.join("small").to_str().expect("letters")));
    let atlas = loaded(fenced.command(&program()).arg("--requests"));
    assert!(small.len() > 100, "{small:?}");
    assert_eq!(atlas.difference(&small).collect::<Vec<_>>(), Vec::<&String>::new());
}

/// Runs a script in a window. `None` where there are none.
fn window(fenced: &Fenced, night: &Night, options: &str, script: &str) -> Option<String> {
    let path = e2e::source::artefacts("live").join("script.txt");
    std::fs::write(&path, script).expect("write the script");
    let mut atlas = fenced.command(&program());
    usual(&mut atlas);
    atlas.args(["--window", "--size", "160x100", "--exposure", "1e6"]).args(&night.options).args(options.split_whitespace());
    let run = atlas.arg("--script").arg(&path).output().expect("start the program");
    if !HAS_WINDOWS {
        return None;
    }
    assert!(run.status.success(), "{options}: {}", text(&run));
    let out = String::from_utf8(run.stdout).expect("text");
    assert!(e2e::watched(&out), "{out}");
    Some(out)
}

/// The number from the last time is there at once, and the new one glides in: what is on show does not leap.
#[test]
fn e2e_window_a_new_number_glides_in() {
    if !connects() || !serves("that a new number glides in") {
        return;
    }
    let _gpu = gpu_lock();
    let (night, home) = (Night::last(), home("glides"));
    let shot = |name: &str| e2e::source::artefacts("live").join(format!("{name}.png"));
    let capture = |name: &str| {
        let _ = std::fs::remove_file(shot(name));
        format!("capture {}\n", shot(name).display())
    };
    // Four hours ago somebody was asked.
    let asked = now() - 4 * 3600;
    let answer = night.answer(Ask::kp(now()).expect("a day of the list").text().as_bytes(), ["2.000", "2.000"]);
    let before = Kept { asked, again: asked + 3 * 3600, answered: asked, used: asked, answer: content_of(&answer), ..Kept::default() };
    std::fs::create_dir(kept(&home)).expect("a folder");
    std::fs::write(kept(&home).join("kp.kept"), before.bytes("kp")).expect("write");
    // The server answers when the picture is there that shows what was known before.
    let first = shot("old");
    let server = Server::new(
        Shows::Right,
        NEW,
        Arc::new(move |question, to| {
            for _ in 0..12_000 {
                if first.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            let _ = to.write_all(&Night::last().answer(question, ["8.000", "5.000"])).and_then(|()| to.flush());
            Then::Ends
        }),
    );
    // (7.5 seconds are a quarter of the way.)
    let script = ["frames 1\nanswer\n", &capture("old"), "answer\n", &capture("new"), "frames 450\n", &capture("later")].concat();
    let fenced = as_user(&server, &home);
    let Some(out) = window(&fenced, &night, "--aurora 6 --live kp", &script) else { return };
    let numbers: Vec<&str> = out.lines().filter(|line| line.starts_with("kp  ")).map(|line| &line[17..21]).collect();
    assert_eq!((numbers, server.seen().len()), (vec!["2.00", "8.00"], 1), "{out}");

    let steady = |strength: &str, first: &str, later: &str| {
        let script = ["frames 1\n", &capture(first), "frames 450\n", &capture(later)].concat();
        window(&as_user(&server, &home), &night, &format!("--aurora {strength}"), &script);
    };
    steady("2", "two", "two later");
    steady("3.5", "more", "more later");
    let read = |name: &str| without_notice(&std::fs::read(shot(name)).expect("a picture")).0;
    assert!(read("old") == read("two"), "the number from before is not on show at once");
    assert!(read("new") == read("two"), "the new number is there all at once");
    // (The pixels stand in the files as they are, and what does not is a few bytes.)
    let distance = |a: &str, b: &str| {
        let [a, b] = [read(a), read(b)];
        assert_eq!(a.len(), b.len());
        a.iter().zip(&b).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.len() as f64
    };
    let (there, off) = (distance("later", "more later"), distance("later", "two later"));
    assert!(there < 0.05 && off > 1.0, "after a quarter of the time: {there} from where it should be, {off} from where it was");
    assert_eq!(server.seen().len(), 1);
}

/// If the folder is gone when they come on again, nobody can be asked any more. Then they are as strong as was given, from the first
/// picture on, and nobody says that this is the number that was known before. While they are off a picture has nobody's number.
#[test]
fn e2e_window_no_number_is_left_when_nobody_can_be_asked_any_more() {
    if !connects() || !HAS_WINDOWS {
        return;
    }
    let _gpu = gpu_lock();
    let (night, server, home) = (Night::last(), Server::silent(), home("goes"));
    let asked = now() - 4 * 3600;
    let answer = night.answer(Ask::kp(now()).expect("a day of the list").text().as_bytes(), ["2.000", "2.000"]);
    let before = Kept { asked, again: asked + 3 * 3600, answered: asked, used: asked, answer: content_of(&answer), ..Kept::default() };
    std::fs::create_dir(kept(&home)).expect("a folder");
    std::fs::write(kept(&home).join("kp.kept"), before.bytes("kp")).expect("write");

    let shot = |name: &str| e2e::source::artefacts("live").join(format!("{name}.png"));
    let names = ["known", "off", "on", "later"];
    let script = |of: &str, waits: &str| {
        let [known, off, on, later] = names.map(|name| {
            let _ = std::fs::remove_file(shot(&format!("{name}{of}")));
            format!("capture {}\n", shot(&format!("{name}{of}")).display())
        });
        let key = "press n\nrelease n\n";
        ["frames 1\n", waits, &known, key, &off, key, &on, "frames 3\n", &later].concat()
    };
    // The first picture goes into a pipe. At that the program stands still until somebody takes it out, for a pipe has room for less.
    // By then it knows the number, and before it goes on the folder is gone.
    let with = script(" goes", "answer\n");
    let pipe = shot("known goes");
    assert!(Command::new("mkfifo").arg(&pipe).status().expect("mkfifo").success());
    let (from, to) = (home.join("Library"), home.join("Elsewhere"));
    let known = std::thread::spawn(move || {
        let mut pipe = std::fs::File::open(pipe).expect("open the pipe");
        std::fs::rename(from, to).expect("take the folder away");
        let mut png = Vec::new();
        pipe.read_to_end(&mut png).expect("read the picture");
        png
    });
    let out = window(&as_user(&server, &home), &night, "--aurora 5 --live kp", &with).expect("there are windows");
    let numbers: Vec<&str> = out.lines().filter_map(|line| line.strip_prefix("kp               ")).collect();
    let hour = night.time.rem_euclid(DAY) / 3600 / 3 * 3;
    let measured = format!("2.00, for the three hours from {hour:02}:00 UTC on ({CREDIT})");
    assert_eq!(numbers, [&measured, "5.00, which nobody has measured"], "{out}");
    let known = without_notice(&known.join().expect("a picture"));
    assert_eq!(known.1, format!("Kp {measured}"));

    // The same pictures without anybody who could be asked, and always as strong as that.
    window(&as_user(&server, &home), &night, "--aurora 5", &script("", ""));
    let read = |name: &str| std::fs::read(shot(name)).expect("a picture");
    for name in &names[1..] {
        assert!(read(&format!("{name} goes")) == read(name), "{name}: not the picture of 5, or it says that somebody has measured it");
    }
    assert!(read("off") != read("on") && known.0 != read("known"), "the lights do not show");
}

/// `N` switches them off, and with them whoever asks, and on again. Nobody asks as long as they are off, and what was known
/// is still known then.
#[test]
fn e2e_window_nobody_is_asked_while_the_lights_are_off() {
    if !connects() || !serves("that nobody is asked while the lights are off") {
        return;
    }
    let _gpu = gpu_lock();
    let (night, server, home) = (Night::last(), server(["8.000", "5.000"]), home("keys"));
    let fenced = as_user(&server, &home);
    if window(&fenced, &night, "--live kp --no-aurora", "frames 3\n").is_none() {
        return;
    }
    assert_eq!((fenced.said(), server.seen().len(), all_in(&home.join("Library/Application Support"))), (vec![], 0, vec![]));

    // (With what it told first it says that it has asked, if it told so before the answer was there.)
    let key = "press n\nrelease n\nframes 1\n";
    let script = [key, "answer\nframes 1\nlive 1\n", key, key, "answer\nframes 1\n"].concat();
    let fenced = as_user(&server, &home);
    let out = window(&fenced, &night, "--live kp --no-aurora", &script).expect("there are windows");
    assert_eq!(fenced.said(), ["thread atlas-live", &format!("to {HOST} 443"), "judged true", "thread atlas-live"], "{out}");
    assert_eq!((out.matches("kp               8.00, for").count(), server.seen().len()), (1, 1), "{out}");
}

/// Whoever switches them off and on while a question is on its way has nobody else asked: what is known on the disk is that somebody
/// was.
#[test]
fn e2e_window_only_one_asks_at_a_time() {
    if !connects() {
        return;
    }
    let _gpu = gpu_lock();
    let (night, server, home) = (Night::last(), Server::silent(), home("one"));
    let fenced = as_user(&server, &home);
    let key = "press n\nrelease n\nframes 1\n";
    let script = ["frames 1\nanswer\nframes 1\n", key, key, "frames 120\n", key, key, "frames 120\n"].concat();
    if window(&fenced, &night, "--live kp", &script).is_none() {
        return;
    }
    let said = fenced.said();
    assert_eq!(said.iter().filter(|line| line.starts_with("thread ")).count(), 3, "{said:?}");
    assert_eq!(said.iter().filter(|line| line.starts_with("to ")).count(), 1, "{said:?}");
}

/// Whoever closes the window while a server does not answer waits for nobody.
#[test]
fn e2e_window_closes_while_a_question_is_on_its_way() {
    if !connects() {
        return;
    }
    let _gpu = gpu_lock();
    let (night, server, home) = (Night::last(), Server::silent(), home("closes"));
    // (The first one who asks for the fence waits for all that belongs to it, and that takes longer than the program does.)
    let fenced = as_user(&server, &home);
    let begin = Instant::now();
    if window(&fenced, &night, "--live kp", "frames 1\nanswer\nframes 1\nclose\n").is_none() {
        return;
    }
    assert!(begin.elapsed() < Duration::from_secs(20), "it waits for a server that says nothing");
    assert!(server.seen().len() <= 1);
}
