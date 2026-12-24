//! A trial, not to stay: does a driver for phones start on a machine without such a GPU, which devices
//! does it say there are, and would it tell what programs cost? The driver is the first argument.

use atlas_vk::*;
use core::ffi::{CStr, c_char};
use core::ptr::{null, null_mut};
use std::ffi::CString;

/// Text in an array of C, which ends at the first 0.
fn text(field: &[c_char]) -> String {
    let bytes: Vec<u8> = field.iter().map(|c| *c as u8).take_while(|b| *b != 0).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn version(v: u32) -> String {
    format!("{}.{}.{}", VK_API_VERSION_MAJOR(v), VK_API_VERSION_MINOR(v), VK_API_VERSION_PATCH(v))
}

fn main() {
    let path = CString::new(std::env::args().nth(1).expect("which driver?")).expect("a path");
    let library = Library::open(&path).unwrap_or_else(|e| panic!("{path:?}: {e:?}"));
    println!("entered as {:?}", library.entry);
    let gipa = library.get_instance_proc_addr;
    // SAFETY: the names are those of the tables, the arguments follow the specification, and every
    // pointer is to a local with as much room as stated. The process ends with the instance.
    unsafe {
        let global = GlobalFns::load(|n| gipa(VkInstance::NULL, n)).expect("the first commands");
        let mut speaks = 0;
        let asked = VersionFns::load(|n| gipa(VkInstance::NULL, n)).map(|f| (f.vkEnumerateInstanceVersion)(&mut speaks));
        println!("the library speaks Vulkan {} ({asked:?})", version(speaks));
        let app = VkApplicationInfo { apiVersion: VK_API_VERSION_1_1, ..VkApplicationInfo::new() };
        let info = VkInstanceCreateInfo { pApplicationInfo: &app, ..VkInstanceCreateInfo::new() };
        let mut instance = VkInstance::NULL;
        let made = (global.vkCreateInstance)(&info, null(), &mut instance);
        assert_eq!(made, VK_SUCCESS, "vkCreateInstance");
        let i = InstanceFns::load(|n| gipa(instance, n)).expect("the commands of an instance");
        let mut devices = [VkPhysicalDevice::NULL; 8];
        let mut count = devices.len() as u32;
        let listed = (i.vkEnumeratePhysicalDevices)(instance, &mut count, devices.as_mut_ptr());
        println!("vkEnumeratePhysicalDevices: {listed}, {count} devices");
        for device in &devices[..count as usize] {
            let mut p = VkPhysicalDeviceProperties::zeroed();
            (i.vkGetPhysicalDeviceProperties)(*device, &mut p);
            println!(
                "  {}, Vulkan {}, driver {}, {:x}:{:x}",
                text(&p.deviceName),
                version(p.apiVersion),
                version(p.driverVersion),
                p.vendorID,
                p.deviceID
            );
            let mut n = 0;
            (i.vkEnumerateDeviceExtensionProperties)(*device, null(), &mut n, null_mut());
            let mut offered = vec![VkExtensionProperties::zeroed(); n as usize];
            (i.vkEnumerateDeviceExtensionProperties)(*device, null(), &mut n, offered.as_mut_ptr());
            let names: Vec<String> = offered.iter().map(|e| text(&e.extensionName)).collect();
            let wanted: &CStr = c"VK_KHR_pipeline_executable_properties";
            println!("  {wanted:?}: {}", if names.iter().any(|n| n.as_bytes() == wanted.to_bytes()) { "offered" } else { "NOT offered" });
            println!("  {n} extensions: {}", names.join(" "));
        }
    }
}
