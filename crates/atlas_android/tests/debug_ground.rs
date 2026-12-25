//! A debug package with finer ground in it (docs/parts/debug.md): it starts like every other, and has that ground as soon as there is
//! a surface. The whole program, on the phone that is played in `program.rs`, too.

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

/// Starts it with these options, with this file of finer ground in its package, and with what another one has left, and ends it as
/// Android does. If it ends by itself before there is a picture: why.
fn start(options: &str, finer: Option<&[u8]>, left: &[u8]) -> Result<Start, String> {
    let file = |name, bytes| Packed { name, bytes, breaks_after: None };
    let whole = std::fs::read(e2e::source::root().join("assets/ground.heights")).expect("it is there");
    let mut files = vec![file("ground.heights", whole.into())];
    files.extend(finer.map(|bytes| file("finer", bytes.into())));
    let options = format!("--tier 0 --no-relief --no-aurora {options}");
    let phone = Phone::new(&Model { options, files, ..Model::default() });
    // SAFETY: it is the function of that name.
    let activity = unsafe { phone.launch_again(left, ANativeActivity_onCreate) };
    activity.open(SHAPE);
    let window = activity.life().window.expect("a window");
    let mut looks = 0;
    while vulkan::shown(window).is_none() {
        if activity.life().finishing {
            let why = phone.errors().iter().find_map(|line| line.strip_prefix("error: ").map(str::to_string));
            return Err(why.unwrap_or_else(|| panic!("nobody knows why it has ended: {:#?}", phone.log())));
        }
        looks += 1;
        assert!(looks < LOOKS, "there is no picture: {:#?}", phone.log());
        std::thread::sleep(Duration::from_millis(1));
    }
    let left = activity.make_way();
    assert_eq!(phone.faults(), [""; 0]);
    let log = phone.log();
    let says = |words: &str| log.iter().any(|line| line.starts_with(words));
    let (goes_on, wants_land) = (says("goes on where it was"), says("no land: "));
    // (Not the line with the options, and not what the engine says of the programs that it makes.)
    let of_the_ground = |line: &String| line.contains("ground") && !["options", "makes a program"].iter().any(|other| line.contains(other));
    Ok(Start { ground: log.into_iter().filter(of_the_ground).collect(), goes_on, wants_land, left })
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

/// Finer ground for one degree.
fn finer() -> Vec<u8> {
    e2e::ground::rough_degree([86.0, 28.0])
}

/// What the log says of it: that it is there, and once the surface has it, what whoever has made it wants to have said.
fn told(is_there: bool, has_surface: bool) -> Vec<String> {
    let there =
        "this package has finer ground in it for a part of the Earth: it is there once the surface is on (DO, Everest, or --ground)";
    let seen = format!("ground: {}", e2e::ground::NOTICE);
    [(is_there, there.to_string()), (is_there && has_surface, seen)].into_iter().filter_map(|(is_so, line)| is_so.then_some(line)).collect()
}

/// Whoever has a surface has what was put into the package on it, and need not know what it is called. Another file goes before it,
/// if somebody names one.
#[test]
fn e2e_debug_a_package_with_finer_ground_shows_it() {
    let _gpu = a_driver();
    let finer = finer();
    let says = |options, finer| start(options, finer, &[]).map(|start| start.ground);
    assert_eq!(says("--ground", Some(&finer)), Ok(told(true, true)));
    assert_eq!(says("--ground", None), Ok(told(false, true)));
    assert_eq!(says("--finer finer", Some(&finer)), Ok(told(true, true)));
    let another = says("--finer another", Some(&finer));
    assert!(another.as_ref().is_err_and(|why| why.starts_with("another: ")), "{another:?}");
}

/// What people see first is the whole Earth, as in every other package: with land, for no surface is there unless somebody asks for
/// one. Nothing lies on that yet, and from far away it would be a blue ball.
#[test]
fn e2e_debug_a_package_with_finer_ground_starts_like_every_other() {
    let _gpu = a_driver();
    for finer in [Some(finer()), None] {
        let start = start("", finer.as_deref(), &[]).expect("a picture");
        assert_eq!((start.wants_land, start.ground), (true, told(finer.is_some(), false)));
    }
}

/// If the file is damaged whoever wants to see it is told so. Nobody else has to do without the Earth because of it.
#[test]
fn e2e_debug_finer_ground_that_is_damaged_is_said() {
    let _gpu = a_driver();
    let finer = finer();
    let half = &finer[..finer.len() / 2];
    assert!(start("", Some(half), &[]).is_ok_and(|start| start.wants_land));
    let why = start("--ground", Some(half), &[]).map(|start| start.ground);
    assert!(why.as_ref().is_err_and(|why| why.starts_with("finer: ")), "{why:?}");
}

/// Android ends the program when it needs the memory, and people come back to where they were. If another package was installed over
/// this one meanwhile the flight goes on all the same, and over the ground of the new one.
#[test]
fn e2e_debug_a_flight_goes_on_over_the_ground_of_this_package() {
    let _gpu = a_driver();
    let finer = finer();
    for (options, has_surface) in [("", false), ("--ground", true)] {
        for before in [true, false] {
            let first = start(options, before.then_some(&finer), &[]).expect("a picture");
            assert!(!first.goes_on && first.wants_land != has_surface);
            for now in [true, false] {
                let next = start(options, now.then_some(&finer), &first.left).expect("a picture");
                assert!(next.goes_on && next.wants_land != has_surface, "{options} {before} {now}");
                assert_eq!(next.ground, told(now, has_surface), "{options} {before} {now}");
            }
        }
    }
}
