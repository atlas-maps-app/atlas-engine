//! A phone with a server that is played, and a folder that the program has for itself: for what comes of turning the internet on. (The real
//! server is never asked by a test.)

use super::Display;
use atlas_window::android::stand_in::{Model, Phone, Place, Server, Shows, Talk, Then};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DAY: i64 = 86_400;
/// What the server has measured, whatever hour it is asked for: 6 1/3.
pub const MEASURED: &str = "Kp 6.33";

/// The time of this moment, which stands still, over a place where it is noon: nobody sees northern lights there, which never let a picture
/// rest. (Android takes 91 characters.)
pub fn options() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).expect("a clock that is right").as_secs() as i64;
    let noon = 180 - now.rem_euclid(DAY) / 240;
    let options = format!("--time {now} --lat 0 --lon {noon} --exposure 1 --tier 0 --no-dither");
    assert!(options.len() <= 91, "{options}");
    options
}

/// The folder that a program has for itself, on a phone on which it never was before. What it keeps about the internet is beside it.
pub fn folder(name: &str) -> PathBuf {
    let all = e2e::source::artefacts("internet_page").join(name);
    let _ = std::fs::remove_dir_all(&all);
    let folder = all.join("files");
    std::fs::create_dir_all(&folder).expect("a folder");
    folder
}

/// Nothing is left of when somebody was asked last, nor of the answer. So whoever may ask does so at once.
pub fn forget(folder: &Path) {
    for name in ["kp.kept", "kp.lock"] {
        std::fs::remove_file(folder.with_file_name("no_backup").join(name)).expect("somebody was asked before");
    }
}

pub fn phone(display: Display, folder: Option<&Path>, options: String) -> Phone {
    let server = Server {
        places: vec![Place::Answers],
        search: Arc::default(),
        shows: Shows::Right,
        holds: Arc::default(),
        says: Arc::new(|question| (answer(question), Then::Ends)),
        piece: 4096,
    };
    let folder = folder.map(Path::to_path_buf);
    Phone::new(&Model { options, dots: 160 * display.density, folder, server: Some(server), ..Model::default() })
}

/// What it says: this number for each three hours of the two days that the question has. (There is none for hours that are still to come, and
/// nobody looks at those.)
fn answer(question: &[u8]) -> Vec<u8> {
    let question = std::str::from_utf8(question).expect("a question");
    let day = |name: &str| question.split_once(name).expect("a day").1[..10].to_string();
    let times: Vec<String> = [day("?start="), day("&end=")]
        .iter()
        .flat_map(|day| (0..24).step_by(3).map(move |hour| format!("\"{day}T{hour:02}:00:00Z\"")))
        .collect();
    let all = |what: &str| vec![what; times.len()].join(",");
    let content = format!(
        r#"{{"Kp":[{}],"datetime":[{}],"meta":{{"source":"a test","license":"none"}},"status":[{}]}}"#,
        all("6.333"),
        times.join(","),
        all("\"pre\"")
    );
    let length = content.len();
    format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\nContent-Type: application/json\r\n\r\n{content}")
        .into_bytes()
}

/// How often somebody was asked on this phone, once no thread asks for anything any more. Each time that was one whole question for the
/// northern lights to the one server, in secret, and nothing else.
pub fn asked(phone: &Phone) -> usize {
    for _ in 0..20_000 {
        if !phone.asks_java() {
            let talks = phone.talks();
            for Talk { host, port, is_secret, heard, is_closed, .. } in &talks {
                assert_eq!((host.as_deref(), *port, *is_secret, *is_closed), (Some("kp.gfz.de"), 443, true, true), "{talks:#?}");
                let heard = String::from_utf8_lossy(heard);
                assert!(heard.starts_with("GET /app/json/?start=") && heard.ends_with("\r\n\r\n"), "{heard:?}");
                assert_eq!(heard.matches("GET ").count(), 1, "{heard:?}");
            }
            return talks.len();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("a thread is left that asks for something: {:#?}", phone.talks());
}
