//! What the program says that it could ask of others, and the aurora out of an answer that somebody has
//! fetched for it.
#![forbid(unsafe_code)]

use e2e::gpu_lock;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// 14 November 2023, 22:13:20 in UTC.
const TIME: i64 = 1_700_000_000;

fn said(run: &Output) -> (String, String) {
    (String::from_utf8_lossy(&run.stdout).to_string(), String::from_utf8_lossy(&run.stderr).to_string())
}

#[test]
fn e2e_the_program_prints_every_request_as_the_document_has_it() {
    let run = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas"))).arg("--requests").output().expect("start the program");
    let (out, err) = said(&run);
    assert!(run.status.success() && err.is_empty(), "{out}{err}");
    let document = std::fs::read_to_string(e2e::source::root().join("docs/parts/ask.md")).expect("the document");
    let (_, rest) = document.split_once("<!-- What `atlas --requests` prints. -->\n\n").expect("where it begins");
    let (table, _) = rest.split_once("\n<!-- That is all of it. -->").expect("where it ends");
    assert_eq!(out.trim_end(), table.trim_end(), "docs/parts/ask.md has something else than the program says");
    // What it says is what the requests are: the first and the last line of the list that they are held
    // against, filled in by hand.
    for line in [
        "GET /app/json/?start=2026-12-23T00:00:00Z&end=2026-12-24T23:59:59Z&index=Kp HTTP/1.1",
        "GET /app/json/?start=2100-12-30T00:00:00Z&end=2100-12-31T23:59:59Z&index=Kp HTTP/1.1",
    ] {
        assert_eq!(out.matches(&format!("\n    {line}\n    Host: kp.gfz.de\n")).count(), 1, "{line}\n{out}");
    }
}

/// A picture without the text that says whose work is in it, and that text.
fn without_notice(png: Vec<u8>) -> (Vec<u8>, String) {
    let Some(at) = png.windows(4).position(|name| name == b"iTXt") else { return (png, String::new()) };
    let size = u32::from_be_bytes(png[at - 4..at].try_into().expect("four bytes")) as usize;
    let text = std::str::from_utf8(&png[at + 4..at + 4 + size]).expect("UTF-8").strip_prefix("Copyright\0\0\0\0\0");
    ([&png[..at - 4], &png[at + 4 + size + 4..]].concat(), text.expect("a copyright").to_string())
}

/// The night over the north of Norway with these options: the picture, if there is one, and what is said. Whoever has measured how
/// strong the lights are is named in both, or in neither.
fn night(folder: &Path, options: &[&str]) -> (Option<Vec<u8>>, String, String) {
    let path = folder.join("picture.png");
    let _ = std::fs::remove_file(&path);
    let mut atlas = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas")));
    atlas.args(["--no-names", "--no-land", "--no-stars", "--no-relief", "--size", "160x100", "--measure", "--exposure", "1e6"]);
    atlas.args(["--lat", "69.6", "--lon", "19", "--alt", "400", "--pitch", "25", "--time", &TIME.to_string()]);
    atlas.args(options).arg("--out").arg(&path);
    if let Some(lib) = e2e::vulkan_library() {
        atlas.args(["--vulkan", &lib]);
    }
    let run = atlas.output().expect("start the program");
    let (out, err) = said(&run);
    let picture = std::fs::read(&path).ok().map(|png| {
        let (png, whose) = without_notice(png);
        let number = out.lines().find_map(|line| line.strip_prefix("kp               "));
        assert_eq!(whose, number.map_or(String::new(), |number| format!("Kp {number}")), "{options:?}");
        png
    });
    assert_eq!(run.status.success(), picture.is_some(), "{options:?}: {out}{err}");
    (picture, out, err)
}

/// An answer with these numbers for the intervals from 18:00 on, on that day.
fn answer(numbers: &str) -> String {
    let times = ["2023-11-14T18:00:00Z", "2023-11-14T21:00:00Z", "2023-11-15T00:00:00Z"];
    let times: Vec<String> = times.iter().take(numbers.split(',').count()).map(|time| format!("\"{time}\"")).collect();
    format!(r#"{{"meta":{{"source":"GFZ Potsdam"}},"datetime":[{}],"Kp":[{numbers}]}}"#, times.join(","))
}

#[test]
fn e2e_an_answer_that_was_fetched_makes_the_aurora() {
    let _gpu = gpu_lock();
    let folder = e2e::source::artefacts("requests");
    let file = |name: &str, bytes: &[u8]| -> String {
        let path: PathBuf = folder.join(name);
        std::fs::write(&path, bytes).expect("write");
        path.to_str().expect("a path of letters").to_string()
    };
    let six = night(&folder, &["--aurora", "6"]).0.expect("a picture");
    let two = night(&folder, &["--aurora", "2"]).0.expect("a picture");
    let none = night(&folder, &["--no-aurora"]).0.expect("a picture");
    assert!(six != two && two != none && six != none, "the aurora does not show");

    // The number of the moment that is shown, and what is said of it.
    let good = file("good.json", answer("2,6.000,9").as_bytes());
    let (picture, out, err) = night(&folder, &["--kp", &good]);
    assert!(picture.as_ref() == Some(&six) && err.is_empty(), "not the picture of Kp 6: {out}{err}");
    let line = "kp               6.00, for the three hours from 21:00 UTC on (GFZ Helmholtz Centre for Geosciences, CC BY 4.0)\n";
    assert!(out.contains(line) && out.contains("aurora on"), "{out}");
    // There is none yet for the interval that has begun. So it is the one before it.
    let late = file("late.json", answer("2,-1").as_bytes());
    let (picture, out, err) = night(&folder, &["--kp", &late]);
    assert!(picture.as_ref() == Some(&two) && out.contains("2.00, for the three hours from 18:00 UTC on"), "{out}{err}");

    // The last of two options counts, whatever they are. And what is off is not even looked at.
    for (options, right) in [
        (&["--aurora", "2", "--kp", &good][..], &six),
        (&["--kp", &good, "--aurora", "2"], &two),
        (&["--kp", "/no/such/file", "--aurora", "2"], &two),
        (&["--kp", "/no/such/file", "--no-aurora"], &none),
    ] {
        let (picture, out, err) = night(&folder, options);
        assert!(picture.as_ref() == Some(right) && err.is_empty(), "{options:?}: {out}{err}");
        assert_eq!(out.contains("\nkp "), options == ["--aurora", "2", "--kp", &good], "{options:?}: {out}");
    }

    // Whoever names a file wants what is in it, or to know why not.
    let large = [answer("2,6").as_bytes(), &[b' '; 4096]].concat();
    let old = answer("2,6").replace("2023-11-14", "2023-11-13");
    let wrong = [
        ("/no/such/file".to_string(), "/no/such/file: "),
        (folder.to_str().expect("a path of letters").to_string(), "requests: not a file"),
        (file("large.json", &large), "large.json: too large"),
        (file("cut.json", &answer("2,6").as_bytes()[..60]), "cut.json: incomplete: it ends at byte 60"),
        (file("page.html", b"<html>404</html>"), "page.html: malformed: something else than what comes next at byte 0"),
        (file("half.json", answer("2,2.5").as_bytes()), "half.json: malformed: a number that the index does not have"),
        (file("none.json", answer("-1,null").as_bytes()), "none.json: there is no number in it"),
        (file("old.json", old.as_bytes()), "there is no number for this moment in it, the last one begins 25 h before it"),
        (file("coming.json", answer("-1,-1,3").as_bytes()), "in it, the last one begins 1 h after it"),
    ];
    for (path, why) in &wrong {
        let (picture, out, err) = night(&folder, &["--kp", path]);
        assert!(picture.is_none() && out.is_empty() && err.contains(why), "{path}: {out}{err}");
    }
    std::fs::remove_dir_all(&folder).expect("clean up");
}
