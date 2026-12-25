//! A debug package with finer ground in it shows that by itself (docs/parts/debug.md): the whole program, on the phone that is
//! played in `program.rs`, too.

use atlas_android::ANativeActivity_onCreate;
use atlas_engine::vulkan_trace::android as vulkan;
use atlas_window::android::stand_in::{Model, Packed, Phone, Shape, window_at};
use e2e::{gpu_lock, vulkan_library};
use std::time::Duration;

/// Small, because everything is drawn by the processor.
const SHAPE: Shape = Shape { width: 90, height: 160, turns: 0 };
/// Long enough for whatever has to happen, on a machine that others use too: so many looks, a millisecond or more apart.
const LOOKS: u32 = 60_000;

/// What is known of a start of the program.
struct Start {
    /// What the log says of the ground up to the first picture.
    ground: Vec<String>,
    /// It goes on with a flight, and it looks for the land that lies on a ground without heights.
    goes_on: bool,
    wants_land: bool,
    /// What it leaves for the next one.
    left: Vec<u8>,
}

/// Starts it with these options and with what another one has left, and ends it as Android does.
fn start(options: &str, has_finer: bool, left: &[u8]) -> Start {
    let file = |name, bytes| Packed { name, bytes, breaks_after: None };
    let whole = std::fs::read(e2e::source::root().join("assets/ground.heights")).expect("it is there");
    let mut files = vec![file("ground.heights", whole.into())];
    if has_finer {
        files.push(file("finer", e2e::ground::rough_degree([86.0, 28.0]).into()));
    }
    let options = format!("--tier 0 --no-relief --no-aurora {options}");
    let phone = Phone::new(&Model { options, files, ..Model::default() });
    // SAFETY: it is the function of that name.
    let activity = unsafe { phone.launch_again(left, ANativeActivity_onCreate) };
    activity.open(SHAPE);
    let window = activity.life().window.expect("a window");
    let mut looks = 0;
    while vulkan::shown(window).is_none() {
        looks += 1;
        assert!(looks < LOOKS && !activity.life().finishing, "there is no picture: {:#?}", phone.log());
        std::thread::sleep(Duration::from_millis(1));
    }
    let left = activity.make_way();
    assert_eq!(phone.faults(), [""; 0]);
    let log = phone.log();
    let says = |words: &str| log.iter().any(|line| line.starts_with(words));
    let (goes_on, wants_land) = (says("goes on where it was"), says("no land: "));
    // (Not the line with the options, and not what the engine says of the programs that it makes.)
    let of_the_ground = |line: &String| line.contains("ground") && !["options", "makes a program"].iter().any(|other| line.contains(other));
    Start { ground: log.into_iter().filter(of_the_ground).collect(), goes_on, wants_land, left }
}

/// The driver for as long as a test runs, with windows of the phone that is played.
fn a_driver() -> impl Drop {
    let gpu = gpu_lock();
    let look = |address| {
        let Shape { width, height, turns } = window_at(address)?;
        Some(vulkan::Window { width: width as u32, height: height as u32, turns })
    };
    vulkan::enter(look, &vulkan_library().expect("a Vulkan driver"));
    vulkan::look(true);
    gpu
}

/// What it says if it shows by itself what was put into the package, and what whoever has made that wants to have said.
fn shows() -> [String; 2] {
    let by_itself = "this package has finer ground in it, so it starts as with --finer finer (--no-ground: without)";
    [by_itself.into(), format!("ground: {}", e2e::ground::NOTICE)]
}

/// What was put into the package is shown without a word from anybody, and the log says so in one line. If it is not there, or if
/// an option says anything about the ground, all is as that says.
#[test]
fn e2e_debug_a_package_with_finer_ground_shows_it() {
    let _gpu = a_driver();
    let says = |options, has_finer| start(options, has_finer, &[]).ground;
    assert_eq!(says("", true), shows());
    assert_eq!(says("", false), [""; 0]);
    assert_eq!(says("--ground", true), [""; 0]);
    assert_eq!(says("--finer finer", true), shows()[1..]);
    assert_eq!(says("--no-ground", true), [""; 0]);
}

/// Android ends the program when it needs the memory, and people come back to where they were. If another package was installed over
/// this one meanwhile the flight goes on all the same, and over the ground of the new one: for that it was made.
#[test]
fn e2e_debug_a_flight_goes_on_over_the_ground_of_this_package() {
    let _gpu = a_driver();
    for before in [true, false] {
        let first = start("", before, &[]);
        assert!(!first.goes_on && first.wants_land != before);
        for now in [true, false] {
            let next = start("", now, &first.left);
            assert!(next.goes_on, "{before} {now}");
            assert_eq!(next.wants_land, !now, "{before} {now}");
            assert_eq!(next.ground, if now { shows().to_vec() } else { vec![] }, "{before} {now}");
        }
    }
}
