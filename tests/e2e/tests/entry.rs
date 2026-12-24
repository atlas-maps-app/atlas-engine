//! How the engine gets into Vulkan: through a loader, or straight into a
//! driver, which has to be asked first which version of the interface it
//! speaks. The kinds of library that are not on this machine are played by
//! stand-ins (`tests/e2e/src/shim.rs`).

#![forbid(unsafe_code)]

use atlas_engine::{Engine, EngineConfig, Entry, GpuError, in_bundle};
use atlas_frame::{Features, OutputMode};
use atlas_math::DVec3;
use e2e::shim::{Shim, build};
use e2e::{globe_frame, gpu_lock, orbit_view, vulkan_library};

const SDR: OutputMode = OutputMode::SdrSrgb;

fn picture(library: &str) -> Result<(Entry, Vec<u8>), GpuError> {
    let mut eng = Engine::new(&EngineConfig::offscreen(160, 120, SDR, Some(library)))?;
    let v = orbit_view(30.0, 45.0, 2.0, 50.0, 160, 120, DVec3::new(0.6, 0.6, 0.5));
    eng.render(&globe_frame(&v, Features::ALL, 1, SDR))?;
    Ok((eng.device().entry, eng.pixels().to_vec()))
}

#[test]
fn e2e_every_kind_of_vulkan_library_is_entered_the_right_way() {
    let _gpu = gpu_lock();
    let Some(real) = vulkan_library() else {
        panic!("this test needs a driver named by ATLAS_VK_LIB or found by the tests");
    };
    let (_, expected) = picture(&real).expect("the driver the tests run on");
    let through = |shim| picture(build(shim, &real).to_str().expect("a UTF-8 path"));

    // Every one of these must give the picture the driver gives by itself. The
    // drivers that negotiate give nothing at all to a caller that does not.
    for (shim, entry) in [
        (Shim::Loader, Entry::Loader),
        (Shim::Driver5, Entry::Driver { interface: 5 }),
        (Shim::Driver7, Entry::Driver { interface: 7 }),
        (Shim::OldDriver, Entry::Driver { interface: 0 }),
    ] {
        let (entered, shown) = through(shim).unwrap_or_else(|e| panic!("{shim:?}: {e}"));
        assert_eq!(entered, entry, "{shim:?}");
        assert!(shown == expected, "{shim:?}: another picture");
    }
    assert_eq!(through(Shim::Refusing).err(), Some(GpuError::DriverRefused(-9)));
    assert_eq!(through(Shim::Unrelated).err(), Some(GpuError::NotVulkan));
    assert_eq!(picture("/no/such/library").err(), Some(GpuError::NoVulkanLibrary));
}

#[test]
fn e2e_a_program_in_a_bundle_looks_nowhere_else() {
    let inside = |p: &str| in_bundle(p.as_bytes());
    assert!(inside("/Applications/Atlas.app/Contents/MacOS/atlas"));
    assert!(inside("/Users/x/My Maps/Atlas.app/Contents/MacOS/atlas"));
    assert!(inside("/x/Atlas.app//Contents/./MacOS/./atlas"), "other ways to write the same");
    for outside in [
        "/usr/local/bin/atlas",
        "target/release/atlas",
        "/x/Atlas.app/Contents/Helpers/atlas",
        "/x/Atlas/Contents/MacOS/atlas",
        "/x/.app/Contents/MacOS/atlas",
        "atlas",
    ] {
        assert!(!inside(outside), "{outside}");
    }
    let bundled = atlas_vk::default_library_candidates(true);
    if cfg!(target_os = "macos") {
        assert!(!bundled.is_empty());
        for library in bundled {
            assert!(library.to_str().unwrap().starts_with("@executable_path/../Frameworks/"), "{library:?} is outside the bundle");
        }
    }
}
