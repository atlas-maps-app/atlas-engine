//! What if this call failed? Asked of every call that something consists of, one after
//! the other: the driver's answer is given in its place (`atlas_vk::trace::answers`), and
//! the engine has to leave nothing behind.

use atlas_engine::vulkan_trace::answers::{Answer, answer};
use atlas_engine::vulkan_trace::journal::{self, Recording};
use atlas_engine::vulkan_trace::order;
use atlas_vk::{VK_ERROR_OUT_OF_HOST_MEMORY, VkResult};
use std::collections::BTreeMap;

/// The name of the command that a line of the journal is about.
pub fn command(line: &str) -> &str {
    line.split_once('(').expect("a call").0
}

/// Whether the command returns something that says so when it fails.
fn can_fail(command: &str) -> bool {
    let silent = [
        "vkGetPhysicalDeviceProperties",
        "vkGetPhysicalDeviceQueueFamilyProperties",
        "vkGetPhysicalDeviceMemoryProperties",
        "vkGetPhysicalDeviceFormatProperties",
        "vkGetDeviceQueue",
        "vkGetBufferMemoryRequirements",
        "vkGetImageMemoryRequirements",
        "vkFreeMemory",
        "vkUpdateDescriptorSets",
    ];
    !silent.contains(&command) && !command.starts_with("vkDestroy") && !command.starts_with("vkCmd")
}

/// What a call that fails says.
pub const FAILURE: VkResult = VK_ERROR_OUT_OF_HOST_MEMORY;

/// Requires that `lines`, the whole life of an engine, destroy all that they
/// create, once, children before parents. `failed` is a call that did nothing.
pub fn assert_nothing_left(lines: &[String], failed: Option<usize>, what: &str) {
    // What was created and not destroyed, by the name of the command that does.
    let mut left: BTreeMap<String, i64> = BTreeMap::new();
    let mut gone: Vec<&str> = Vec::new();
    let alive = |left: &BTreeMap<String, i64>, destroyer: &str| left.get(destroyer).is_some_and(|n| *n != 0);
    for (n, line) in lines.iter().enumerate() {
        let name = command(line);
        let destroyer = match name {
            "vkAllocateMemory" => "vkFreeMemory".to_string(),
            "vkCreateGraphicsPipelines" => "vkDestroyPipeline".to_string(),
            "vkCreateHeadlessSurfaceEXT" => "vkDestroySurfaceKHR".to_string(),
            // (Command buffers go with their pool, and so do descriptor sets.)
            _ if name.starts_with("vkCreate") => name.replace("vkCreate", "vkDestroy"),
            "vkFreeMemory" => name.to_string(),
            _ if name.starts_with("vkDestroy") => name.to_string(),
            _ => continue,
        };
        if destroyer == name {
            // An engine has one surface at a time.
            let orphans = name == "vkDestroySurfaceKHR" && alive(&left, "vkDestroySwapchainKHR");
            assert!(!orphans, "{what}: a surface is destroyed before its swapchain, in call {n}");
            *left.entry(destroyer).or_default() -= 1;
            gone.push(name);
        } else if Some(n) != failed {
            *left.entry(destroyer).or_default() += 1;
        }
    }
    left.retain(|_, n| *n != 0);
    assert!(left.is_empty(), "{what}: created and not destroyed (or destroyed twice, if negative): {left:?}");
    // Whatever belongs to a device before the device, and the instance after
    // everything.
    let at = |name: &str| gone.iter().position(|g| *g == name);
    if let Some(device) = at("vkDestroyDevice") {
        let after: Vec<&&str> = gone[device + 1..].iter().filter(|g| !["vkDestroySurfaceKHR", "vkDestroyInstance"].contains(g)).collect();
        assert!(after.is_empty(), "{what}: destroyed after their device: {after:?}");
    }
    if let Some(instance) = at("vkDestroyInstance") {
        assert_eq!(instance + 1, gone.len(), "{what}: destroyed after their instance: {:?}", &gone[instance + 1..]);
    }
}

/// Runs `life`, which starts an engine, does something with it and drops it,
/// once for every call that something consists of, with that call failing.
/// Returns how many there were.
///
/// `life` gets the journal, and the call that is going to fail; it returns the
/// lines from before the calls in question, and theirs.
pub fn fail_each_call(what: &str, life: impl Fn(&Recording, Option<&str>) -> [Vec<String>; 2]) -> usize {
    let whole_life = |failing: Option<&str>| {
        let journal = journal::record();
        let [before, during] = life(&journal, failing);
        let tried = before.len()..before.len() + during.len();
        ([before, during, journal.take()].concat(), tried)
    };
    // Once without a failure: which calls are there?
    let (lines, tried) = whole_life(None);
    assert_nothing_left(&lines, None, what);
    let mut failed = 0;
    for n in tried.filter(|n| can_fail(command(&lines[*n]))) {
        let name: &'static str = String::leak(command(&lines[n]).to_string());
        let nth = lines[..n].iter().filter(|l| command(l) == name).count();
        // The driver never hears of the call.
        let _answer = answer(&[Answer { command: name, after: nth as u64, times: 1, result: FAILURE, done: false }]);
        let what = format!("{what}, {} failing", lines[n]);
        let (after, _) = whole_life(Some(&lines[n]));
        assert_eq!(command(&after[n]), name, "{what}: another course of events");
        // Without `vkDestroyDevice` neither the device nor the instance below
        // it can be destroyed; that alone is left behind, on purpose.
        if name == "vkGetDeviceProcAddr" && nth == 0 {
            assert!(after[n + 1..].is_empty(), "{what}: {after:#?}");
        } else {
            assert_nothing_left(&after, Some(n), &what);
        }
        assert_eq!(order::take_violations(), [""; 0], "{what}");
        failed += 1;
    }
    failed
}
