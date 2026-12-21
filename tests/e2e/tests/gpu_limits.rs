//! Rules that Vulkan leaves to its caller, kept by the GPU crate's safe
//! functions: what an image may be used for, how much memory there is, how
//! many pieces of it may exist.

#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace;
use atlas_gpu::{Gpu, GpuError};
use atlas_vk::*;
use e2e::{gpu_lock, vulkan_library};

#[test]
fn e2e_images_that_could_have_no_view_are_refused() {
    let _gpu = gpu_lock();
    let mut gpu = Gpu::new(vulkan_library().as_deref(), None).expect("Vulkan");
    let before = vulkan_trace::counts();
    let (from, to) = (VK_IMAGE_USAGE_TRANSFER_SRC_BIT, VK_IMAGE_USAGE_TRANSFER_DST_BIT);
    for usage in [from, to, from | to] {
        let refused = gpu.create_image(16, 16, VK_FORMAT_R8G8B8A8_UNORM, usage).err();
        assert_eq!(refused, Some(GpuError::InvalidArgument("image usage")), "usage {usage:#x}");
    }
    assert_eq!(vulkan_trace::since(&before), [], "none of it reached the driver");
}

#[test]
fn e2e_buffers_larger_than_the_memory_are_refused() {
    let _gpu = gpu_lock();
    let mut gpu = Gpu::new(vulkan_library().as_deref(), None).expect("Vulkan");
    let before = vulkan_trace::counts();
    for size in [u64::MAX, 1 << 62, 1 << 50] {
        assert!(gpu.create_host_buffer(size, VK_BUFFER_USAGE_TRANSFER_DST_BIT).is_err(), "{size} bytes");
    }
    assert_eq!(vulkan_trace::since(&before), [], "none of it reached the driver");
    assert_eq!((gpu.stats().live_objects, gpu.stats().live_allocations), (0, 0));
}

#[test]
fn e2e_no_more_allocations_than_the_device_allows() {
    let _gpu = gpu_lock();
    let mut gpu = Gpu::new(vulkan_library().as_deref(), None).expect("Vulkan");
    let max = gpu.info().max_allocations;
    assert!(max >= 4096, "Vulkan promises 4096, the device says {max}");
    if max > 100_000 {
        return; // a device without a limit worth the name
    }
    let refused = (0..=max).find_map(|n| gpu.create_host_buffer(16, VK_BUFFER_USAGE_TRANSFER_DST_BIT).err().map(|e| (n, e)));
    assert_eq!(refused, Some((max, GpuError::TooManyAllocations)));
    assert_eq!((gpu.stats().live_allocations, gpu.stats().live_objects), (max, max), "the refused one left nothing behind");
    // The buffers go with the process; destroying them takes `unsafe`.
    gpu.abandon();
}
