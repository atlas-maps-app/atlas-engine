//! The only crate that creates or destroys Vulkan objects.
//!
//! Every object and every byte of device memory is counted, so "the engine
//! holds exactly N bytes of GPU memory" and "nothing leaked" are facts the
//! tests can assert. Per-frame command recording is not wrapped: callers use
//! the raw command table [`Gpu::d`] directly (no overhead, no hidden work).

use atlas_vk::*;
use core::ffi::{CStr, c_char, c_void};
use core::ptr::{null, null_mut};
use std::ffi::CString;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuError {
    /// No Vulkan library could be opened.
    NoVulkanLibrary,
    /// The library path contains a NUL byte.
    BadLibraryPath,
    /// The Vulkan library lacks a required command.
    MissingCommand(&'static str),
    /// A Vulkan command failed.
    Vk { call: &'static str, result: VkResult },
    /// No device with a graphics queue.
    NoSuitableDevice,
    /// No memory type satisfies the request.
    NoMemoryType,
    /// The device cannot render to this `VkFormat`.
    UnsupportedFormat(u32),
    /// The GPU did not finish a frame in time.
    Timeout,
}

impl core::fmt::Display for GpuError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NoVulkanLibrary => write!(f, "no Vulkan library found (set ATLAS_VK_LIB or bundle libvulkan)"),
            Self::BadLibraryPath => write!(f, "Vulkan library path contains a NUL byte"),
            Self::MissingCommand(name) => write!(f, "Vulkan library lacks {name}"),
            Self::Vk { call, result } => write!(f, "{call} failed with VkResult {result}"),
            Self::NoSuitableDevice => write!(f, "no Vulkan device with a graphics queue"),
            Self::NoMemoryType => write!(f, "no suitable Vulkan memory type"),
            Self::UnsupportedFormat(fmt) => write!(f, "device cannot render to VkFormat {fmt}"),
            Self::Timeout => write!(f, "GPU did not finish the frame in time"),
        }
    }
}

impl std::error::Error for GpuError {}

#[inline]
fn check(call: &'static str, result: VkResult) -> Result<(), GpuError> {
    if result == VK_SUCCESS { Ok(()) } else { Err(GpuError::Vk { call, result }) }
}

/// Exact device-memory and object accounting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuMemStats {
    /// Bytes of `VkDeviceMemory` currently allocated.
    pub live_bytes: u64,
    pub peak_bytes: u64,
    pub live_allocations: u32,
    /// Vulkan objects (images, views, buffers, passes, pipelines, ...) alive.
    pub live_objects: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct DeviceInfo {
    pub name: [u8; 256],
    pub api_version: u32,
    pub device_type: u32,
    pub max_image_dimension_2d: u32,
}

impl DeviceInfo {
    pub fn name(&self) -> &str {
        let len = self.name.iter().position(|&b| b == 0).unwrap_or(self.name.len());
        core::str::from_utf8(&self.name[..len]).unwrap_or("?")
    }
}

/// A 2D colour image with its view and dedicated memory.
#[derive(Clone, Copy, Debug)]
pub struct Image {
    pub image: VkImage,
    pub view: VkImageView,
    pub memory: VkDeviceMemory,
    /// Size of the backing allocation.
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub format: u32,
}

impl Image {
    pub const NULL: Self =
        Self { image: VkImage::NULL, view: VkImageView::NULL, memory: VkDeviceMemory::NULL, bytes: 0, width: 0, height: 0, format: 0 };
}

/// A persistently mapped, host-visible buffer.
#[derive(Clone, Copy, Debug)]
pub struct HostBuffer {
    pub buffer: VkBuffer,
    pub memory: VkDeviceMemory,
    /// Size of the backing allocation (>= `size`).
    pub bytes: u64,
    /// Usable size requested at creation.
    pub size: u64,
    pub mapped: *mut u8,
}

impl HostBuffer {
    pub const NULL: Self = Self { buffer: VkBuffer::NULL, memory: VkDeviceMemory::NULL, bytes: 0, size: 0, mapped: null_mut() };
}

/// A pipeline that draws without vertex buffers, blending or depth: the
/// shape of every screen-covering pass.
pub struct ScreenPipelineDesc<'a> {
    pub vert: VkShaderModule,
    pub frag: VkShaderModule,
    pub layout: VkPipelineLayout,
    pub render_pass: VkRenderPass,
    /// 32-bit specialization constants for the fragment stage; `spec[i]` is
    /// `constant_id = i`.
    pub spec: &'a [u32],
}

pub struct Gpu {
    pub instance: VkInstance,
    pub physical: VkPhysicalDevice,
    pub device: VkDevice,
    pub queue: VkQueue,
    pub queue_family: u32,
    /// Instance-level commands.
    pub i: InstanceFns,
    /// Device-level commands, for direct use on hot paths.
    pub d: DeviceFns,
    pub info: DeviceInfo,
    mem_props: VkPhysicalDeviceMemoryProperties,
    stats: GpuMemStats,
}

fn ext_name(e: &VkExtensionProperties) -> &CStr {
    // SAFETY: Vulkan guarantees extensionName is NUL-terminated within 256 bytes.
    unsafe { CStr::from_ptr(e.extensionName.as_ptr()) }
}

impl Gpu {
    /// Opens Vulkan and creates a device with one graphics queue.
    /// `library_path` overrides the default search (see `atlas_vk`).
    pub fn new(library_path: Option<&str>) -> Result<Self, GpuError> {
        let lib = match library_path {
            Some(p) => {
                let c = CString::new(p).map_err(|_| GpuError::BadLibraryPath)?;
                Library::open(&c).ok_or(GpuError::NoVulkanLibrary)?
            }
            None => Library::open_first(default_library_candidates()).ok_or(GpuError::NoVulkanLibrary)?,
        };
        let gipa = lib.get_instance_proc_addr;
        // SAFETY (all blocks below): arguments follow the Vulkan specification
        // for each command; pointers reference live locals for the call.
        let global = unsafe { GlobalFns::load(|n| gipa(VkInstance::NULL, n)) }.map_err(GpuError::MissingCommand)?;

        // --- instance ---
        let mut count = 0u32;
        check("vkEnumerateInstanceExtensionProperties", unsafe {
            (global.vkEnumerateInstanceExtensionProperties)(null(), &mut count, null_mut())
        })?;
        let mut exts = vec![VkExtensionProperties::zeroed(); count as usize];
        let r = unsafe { (global.vkEnumerateInstanceExtensionProperties)(null(), &mut count, exts.as_mut_ptr()) };
        if r != VK_SUCCESS && r != VK_INCOMPLETE {
            return Err(GpuError::Vk { call: "vkEnumerateInstanceExtensionProperties", result: r });
        }
        exts.truncate(count as usize);
        // Non-conformant "portability" drivers (MoltenVK) are hidden by the
        // loader unless asked for. Conformant ones (KosmicKrisp) need nothing.
        let portability = exts.iter().any(|e| ext_name(e) == c"VK_KHR_portability_enumeration");
        let instance_exts: [*const c_char; 1] = [c"VK_KHR_portability_enumeration".as_ptr()];

        let app = VkApplicationInfo {
            pApplicationName: c"atlas".as_ptr(),
            pEngineName: c"atlas".as_ptr(),
            apiVersion: VK_API_VERSION_1_1,
            ..VkApplicationInfo::new()
        };
        let ci = VkInstanceCreateInfo {
            flags: if portability { VK_INSTANCE_CREATE_ENUMERATE_PORTABILITY_BIT_KHR } else { 0 },
            pApplicationInfo: &app,
            enabledExtensionCount: portability as u32,
            ppEnabledExtensionNames: if portability { instance_exts.as_ptr() } else { null() },
            ..VkInstanceCreateInfo::new()
        };
        let mut instance = VkInstance::NULL;
        check("vkCreateInstance", unsafe { (global.vkCreateInstance)(&ci, null(), &mut instance) })?;
        let i = match unsafe { InstanceFns::load(|n| gipa(instance, n)) } {
            Ok(i) => i,
            Err(name) => return Err(GpuError::MissingCommand(name)), // cannot even destroy the instance
        };
        // From here on, failure must destroy the instance.
        let fail = |e: GpuError| -> GpuError {
            unsafe { (i.vkDestroyInstance)(instance, null()) };
            e
        };

        // --- physical device: prefer real GPUs over software ---
        let mut devices = [VkPhysicalDevice::NULL; 8];
        let mut n = devices.len() as u32;
        let r = unsafe { (i.vkEnumeratePhysicalDevices)(instance, &mut n, devices.as_mut_ptr()) };
        if r != VK_SUCCESS && r != VK_INCOMPLETE {
            return Err(fail(GpuError::Vk { call: "vkEnumeratePhysicalDevices", result: r }));
        }
        let mut best: Option<(u32, VkPhysicalDevice, u32, VkPhysicalDeviceProperties)> = None;
        for &pd in &devices[..n as usize] {
            let mut props = VkPhysicalDeviceProperties::zeroed();
            unsafe { (i.vkGetPhysicalDeviceProperties)(pd, &mut props) };
            let mut families = [VkQueueFamilyProperties::zeroed(); 16];
            let mut fam_count = families.len() as u32;
            unsafe { (i.vkGetPhysicalDeviceQueueFamilyProperties)(pd, &mut fam_count, families.as_mut_ptr()) };
            let Some(family) =
                families[..fam_count as usize].iter().position(|f| f.queueCount > 0 && f.queueFlags & VK_QUEUE_GRAPHICS_BIT != 0)
            else {
                continue;
            };
            let score = match props.deviceType {
                VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU => 4,
                VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU => 3,
                VK_PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU => 2,
                VK_PHYSICAL_DEVICE_TYPE_CPU => 1,
                _ => 0,
            };
            if best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, pd, family as u32, props));
            }
        }
        let Some((_, physical, queue_family, props)) = best else {
            return Err(fail(GpuError::NoSuitableDevice));
        };

        // --- device ---
        let mut count = 0u32;
        let r = unsafe { (i.vkEnumerateDeviceExtensionProperties)(physical, null(), &mut count, null_mut()) };
        if r != VK_SUCCESS {
            return Err(fail(GpuError::Vk { call: "vkEnumerateDeviceExtensionProperties", result: r }));
        }
        let mut dev_exts = vec![VkExtensionProperties::zeroed(); count as usize];
        let r = unsafe { (i.vkEnumerateDeviceExtensionProperties)(physical, null(), &mut count, dev_exts.as_mut_ptr()) };
        if r != VK_SUCCESS && r != VK_INCOMPLETE {
            return Err(fail(GpuError::Vk { call: "vkEnumerateDeviceExtensionProperties", result: r }));
        }
        dev_exts.truncate(count as usize);
        // The specification requires enabling this extension when a device offers it.
        let subset = dev_exts.iter().any(|e| ext_name(e) == c"VK_KHR_portability_subset");
        let device_ext_names: [*const c_char; 1] = [c"VK_KHR_portability_subset".as_ptr()];

        let priority = 1.0f32;
        let qci = VkDeviceQueueCreateInfo {
            queueFamilyIndex: queue_family,
            queueCount: 1,
            pQueuePriorities: &priority,
            ..VkDeviceQueueCreateInfo::new()
        };
        let dci = VkDeviceCreateInfo {
            queueCreateInfoCount: 1,
            pQueueCreateInfos: &qci,
            enabledExtensionCount: subset as u32,
            ppEnabledExtensionNames: if subset { device_ext_names.as_ptr() } else { null() },
            ..VkDeviceCreateInfo::new()
        };
        let mut device = VkDevice::NULL;
        let r = unsafe { (i.vkCreateDevice)(physical, &dci, null(), &mut device) };
        if r != VK_SUCCESS {
            return Err(fail(GpuError::Vk { call: "vkCreateDevice", result: r }));
        }
        let d = match unsafe { DeviceFns::load(|n| (i.vkGetDeviceProcAddr)(device, n)) } {
            Ok(d) => d,
            Err(name) => return Err(fail(GpuError::MissingCommand(name))),
        };
        let mut queue = VkQueue::NULL;
        unsafe { (d.vkGetDeviceQueue)(device, queue_family, 0, &mut queue) };
        let mut mem_props = VkPhysicalDeviceMemoryProperties::zeroed();
        unsafe { (i.vkGetPhysicalDeviceMemoryProperties)(physical, &mut mem_props) };

        let mut name = [0u8; 256];
        for (dst, src) in name.iter_mut().zip(props.deviceName.iter()) {
            *dst = *src as u8;
        }
        let info = DeviceInfo {
            name,
            api_version: props.apiVersion,
            device_type: props.deviceType,
            max_image_dimension_2d: props.limits.maxImageDimension2D,
        };
        Ok(Self { instance, physical, device, queue, queue_family, i, d, info, mem_props, stats: GpuMemStats::default() })
    }

    #[inline]
    pub fn stats(&self) -> GpuMemStats {
        self.stats
    }

    /// Whether `format` can be a colour attachment (optimal tiling).
    pub fn can_render_to(&self, format: u32) -> bool {
        let mut props = VkFormatProperties::zeroed();
        // SAFETY: valid physical device and out-pointer.
        unsafe { (self.i.vkGetPhysicalDeviceFormatProperties)(self.physical, format, &mut props) };
        props.optimalTilingFeatures & VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BIT != 0
    }

    fn memory_type(&self, type_bits: u32, required: u32, preferred: u32) -> Option<u32> {
        let types = &self.mem_props.memoryTypes[..self.mem_props.memoryTypeCount as usize];
        let find = |flags: u32| {
            types
                .iter()
                .enumerate()
                .position(|(idx, t)| type_bits & (1 << idx) != 0 && t.propertyFlags & flags == flags)
                .map(|idx| idx as u32)
        };
        find(required | preferred).or_else(|| find(required))
    }

    fn allocate(&mut self, req: &VkMemoryRequirements, required: u32, preferred: u32) -> Result<VkDeviceMemory, GpuError> {
        let memory_type = self.memory_type(req.memoryTypeBits, required, preferred).ok_or(GpuError::NoMemoryType)?;
        let ai = VkMemoryAllocateInfo { allocationSize: req.size, memoryTypeIndex: memory_type, ..VkMemoryAllocateInfo::new() };
        let mut memory = VkDeviceMemory::NULL;
        // SAFETY: valid device, create info and out-pointer.
        check("vkAllocateMemory", unsafe { (self.d.vkAllocateMemory)(self.device, &ai, null(), &mut memory) })?;
        self.stats.live_bytes += req.size;
        self.stats.peak_bytes = self.stats.peak_bytes.max(self.stats.live_bytes);
        self.stats.live_allocations += 1;
        Ok(memory)
    }

    fn free(&mut self, memory: VkDeviceMemory, bytes: u64) {
        if !memory.is_null() {
            // SAFETY: `memory` was allocated from this device and is no longer bound to live objects.
            unsafe { (self.d.vkFreeMemory)(self.device, memory, null()) };
            self.stats.live_bytes -= bytes;
            self.stats.live_allocations -= 1;
        }
    }

    /// Creates a single-mip 2D colour image, its memory and a view.
    pub fn create_image(&mut self, width: u32, height: u32, format: u32, usage: u32) -> Result<Image, GpuError> {
        let ci = VkImageCreateInfo {
            imageType: VK_IMAGE_TYPE_2D,
            format,
            extent: VkExtent3D { width, height, depth: 1 },
            mipLevels: 1,
            arrayLayers: 1,
            samples: VK_SAMPLE_COUNT_1_BIT,
            tiling: VK_IMAGE_TILING_OPTIMAL,
            usage,
            sharingMode: VK_SHARING_MODE_EXCLUSIVE,
            initialLayout: VK_IMAGE_LAYOUT_UNDEFINED,
            ..VkImageCreateInfo::new()
        };
        let mut out = Image { width, height, format, ..Image::NULL };
        // SAFETY: valid device and create infos; partial results are destroyed on failure.
        check("vkCreateImage", unsafe { (self.d.vkCreateImage)(self.device, &ci, null(), &mut out.image) })?;
        self.stats.live_objects += 1;
        let mut req = VkMemoryRequirements::zeroed();
        unsafe { (self.d.vkGetImageMemoryRequirements)(self.device, out.image, &mut req) };
        let result: Result<(), GpuError> = (|| {
            out.memory = self.allocate(&req, 0, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)?;
            out.bytes = req.size;
            check("vkBindImageMemory", unsafe { (self.d.vkBindImageMemory)(self.device, out.image, out.memory, 0) })?;
            let vi = VkImageViewCreateInfo {
                image: out.image,
                viewType: VK_IMAGE_VIEW_TYPE_2D,
                format,
                subresourceRange: VkImageSubresourceRange {
                    aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
                    baseMipLevel: 0,
                    levelCount: 1,
                    baseArrayLayer: 0,
                    layerCount: 1,
                },
                ..VkImageViewCreateInfo::new()
            };
            check("vkCreateImageView", unsafe { (self.d.vkCreateImageView)(self.device, &vi, null(), &mut out.view) })?;
            self.stats.live_objects += 1;
            Ok(())
        })();
        match result {
            Ok(()) => Ok(out),
            Err(e) => {
                self.destroy_image(out);
                Err(e)
            }
        }
    }

    pub fn destroy_image(&mut self, img: Image) {
        // SAFETY: handles came from this device (or are null) and are unused.
        unsafe {
            if !img.view.is_null() {
                (self.d.vkDestroyImageView)(self.device, img.view, null());
                self.stats.live_objects -= 1;
            }
            if !img.image.is_null() {
                (self.d.vkDestroyImage)(self.device, img.image, null());
                self.stats.live_objects -= 1;
            }
        }
        self.free(img.memory, img.bytes);
    }

    /// Creates a host-visible buffer and maps it for its whole lifetime.
    pub fn create_host_buffer(&mut self, size: u64, usage: u32) -> Result<HostBuffer, GpuError> {
        let ci = VkBufferCreateInfo { size, usage, sharingMode: VK_SHARING_MODE_EXCLUSIVE, ..VkBufferCreateInfo::new() };
        let mut out = HostBuffer { size, ..HostBuffer::NULL };
        // SAFETY: valid device and create infos; partial results are destroyed on failure.
        check("vkCreateBuffer", unsafe { (self.d.vkCreateBuffer)(self.device, &ci, null(), &mut out.buffer) })?;
        self.stats.live_objects += 1;
        let mut req = VkMemoryRequirements::zeroed();
        unsafe { (self.d.vkGetBufferMemoryRequirements)(self.device, out.buffer, &mut req) };
        let result: Result<(), GpuError> = (|| {
            out.memory = self.allocate(
                &req,
                VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT,
                VK_MEMORY_PROPERTY_HOST_CACHED_BIT,
            )?;
            out.bytes = req.size;
            check("vkBindBufferMemory", unsafe { (self.d.vkBindBufferMemory)(self.device, out.buffer, out.memory, 0) })?;
            let mut p: *mut c_void = null_mut();
            check("vkMapMemory", unsafe { (self.d.vkMapMemory)(self.device, out.memory, 0, VK_WHOLE_SIZE, 0, &mut p) })?;
            out.mapped = p as *mut u8;
            Ok(())
        })();
        match result {
            Ok(()) => Ok(out),
            Err(e) => {
                self.destroy_host_buffer(out);
                Err(e)
            }
        }
    }

    pub fn destroy_host_buffer(&mut self, buf: HostBuffer) {
        // SAFETY: handles came from this device (or are null) and are unused.
        // Freeing memory implicitly unmaps it.
        unsafe {
            if !buf.buffer.is_null() {
                (self.d.vkDestroyBuffer)(self.device, buf.buffer, null());
                self.stats.live_objects -= 1;
            }
        }
        self.free(buf.memory, buf.bytes);
    }

    /// One colour attachment, cleared on load, stored, left in `final_layout`.
    /// `sync_transfer` adds the dependencies needed when the image is copied
    /// out (read back) between frames.
    pub fn create_color_render_pass(&mut self, format: u32, final_layout: u32, sync_transfer: bool) -> Result<VkRenderPass, GpuError> {
        let attachment = VkAttachmentDescription {
            flags: 0,
            format,
            samples: VK_SAMPLE_COUNT_1_BIT,
            loadOp: VK_ATTACHMENT_LOAD_OP_CLEAR,
            storeOp: VK_ATTACHMENT_STORE_OP_STORE,
            stencilLoadOp: VK_ATTACHMENT_LOAD_OP_DONT_CARE,
            stencilStoreOp: VK_ATTACHMENT_STORE_OP_DONT_CARE,
            initialLayout: VK_IMAGE_LAYOUT_UNDEFINED,
            finalLayout: final_layout,
        };
        let color_ref = VkAttachmentReference { attachment: 0, layout: VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL };
        let subpass = VkSubpassDescription {
            pipelineBindPoint: VK_PIPELINE_BIND_POINT_GRAPHICS,
            colorAttachmentCount: 1,
            pColorAttachments: &color_ref,
            ..VkSubpassDescription::zeroed()
        };
        let deps = [
            // The previous frame's copy must finish before this frame clears.
            VkSubpassDependency {
                srcSubpass: VK_SUBPASS_EXTERNAL,
                dstSubpass: 0,
                srcStageMask: VK_PIPELINE_STAGE_TRANSFER_BIT | VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                dstStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                srcAccessMask: VK_ACCESS_TRANSFER_READ_BIT,
                dstAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
                dependencyFlags: 0,
            },
            // Rendering must finish before the copy reads the image.
            VkSubpassDependency {
                srcSubpass: 0,
                dstSubpass: VK_SUBPASS_EXTERNAL,
                srcStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                dstStageMask: VK_PIPELINE_STAGE_TRANSFER_BIT,
                srcAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
                dstAccessMask: VK_ACCESS_TRANSFER_READ_BIT,
                dependencyFlags: 0,
            },
        ];
        let ci = VkRenderPassCreateInfo {
            attachmentCount: 1,
            pAttachments: &attachment,
            subpassCount: 1,
            pSubpasses: &subpass,
            dependencyCount: if sync_transfer { deps.len() as u32 } else { 0 },
            pDependencies: if sync_transfer { deps.as_ptr() } else { null() },
            ..VkRenderPassCreateInfo::new()
        };
        let mut pass = VkRenderPass::NULL;
        // SAFETY: valid device; all pointers reference live locals.
        check("vkCreateRenderPass", unsafe { (self.d.vkCreateRenderPass)(self.device, &ci, null(), &mut pass) })?;
        self.stats.live_objects += 1;
        Ok(pass)
    }

    pub fn destroy_render_pass(&mut self, pass: VkRenderPass) {
        if !pass.is_null() {
            // SAFETY: created from this device, no longer in use.
            unsafe { (self.d.vkDestroyRenderPass)(self.device, pass, null()) };
            self.stats.live_objects -= 1;
        }
    }

    pub fn create_framebuffer(
        &mut self,
        pass: VkRenderPass,
        view: VkImageView,
        width: u32,
        height: u32,
    ) -> Result<VkFramebuffer, GpuError> {
        let ci = VkFramebufferCreateInfo {
            renderPass: pass,
            attachmentCount: 1,
            pAttachments: &view,
            width,
            height,
            layers: 1,
            ..VkFramebufferCreateInfo::new()
        };
        let mut fb = VkFramebuffer::NULL;
        // SAFETY: valid device; pointers reference live locals.
        check("vkCreateFramebuffer", unsafe { (self.d.vkCreateFramebuffer)(self.device, &ci, null(), &mut fb) })?;
        self.stats.live_objects += 1;
        Ok(fb)
    }

    pub fn destroy_framebuffer(&mut self, fb: VkFramebuffer) {
        if !fb.is_null() {
            // SAFETY: created from this device, no longer in use.
            unsafe { (self.d.vkDestroyFramebuffer)(self.device, fb, null()) };
            self.stats.live_objects -= 1;
        }
    }

    pub fn create_shader_module(&mut self, spirv: &[u32]) -> Result<VkShaderModule, GpuError> {
        let ci =
            VkShaderModuleCreateInfo { codeSize: core::mem::size_of_val(spirv), pCode: spirv.as_ptr(), ..VkShaderModuleCreateInfo::new() };
        let mut module = VkShaderModule::NULL;
        // SAFETY: `spirv` is a u32-aligned slice that outlives the call.
        check("vkCreateShaderModule", unsafe { (self.d.vkCreateShaderModule)(self.device, &ci, null(), &mut module) })?;
        self.stats.live_objects += 1;
        Ok(module)
    }

    pub fn destroy_shader_module(&mut self, module: VkShaderModule) {
        if !module.is_null() {
            // SAFETY: created from this device, no longer in use.
            unsafe { (self.d.vkDestroyShaderModule)(self.device, module, null()) };
            self.stats.live_objects -= 1;
        }
    }

    /// A layout with no descriptor sets and one push-constant range.
    pub fn create_push_layout(&mut self, stages: u32, bytes: u32) -> Result<VkPipelineLayout, GpuError> {
        let range = VkPushConstantRange { stageFlags: stages, offset: 0, size: bytes };
        let ci = VkPipelineLayoutCreateInfo { pushConstantRangeCount: 1, pPushConstantRanges: &range, ..VkPipelineLayoutCreateInfo::new() };
        let mut layout = VkPipelineLayout::NULL;
        // SAFETY: valid device; pointers reference live locals.
        check("vkCreatePipelineLayout", unsafe { (self.d.vkCreatePipelineLayout)(self.device, &ci, null(), &mut layout) })?;
        self.stats.live_objects += 1;
        Ok(layout)
    }

    pub fn destroy_pipeline_layout(&mut self, layout: VkPipelineLayout) {
        if !layout.is_null() {
            // SAFETY: created from this device, no longer in use.
            unsafe { (self.d.vkDestroyPipelineLayout)(self.device, layout, null()) };
            self.stats.live_objects -= 1;
        }
    }

    pub fn create_screen_pipeline(&mut self, desc: &ScreenPipelineDesc<'_>) -> Result<VkPipeline, GpuError> {
        const MAX_SPEC: usize = 16;
        assert!(desc.spec.len() <= MAX_SPEC, "too many specialization constants");
        let mut entries = [VkSpecializationMapEntry { constantID: 0, offset: 0, size: 4 }; MAX_SPEC];
        for (idx, e) in entries.iter_mut().enumerate() {
            e.constantID = idx as u32;
            e.offset = idx as u32 * 4;
        }
        let spec = VkSpecializationInfo {
            mapEntryCount: desc.spec.len() as u32,
            pMapEntries: entries.as_ptr(),
            dataSize: core::mem::size_of_val(desc.spec),
            pData: desc.spec.as_ptr() as *const c_void,
        };
        let stages = [
            VkPipelineShaderStageCreateInfo {
                stage: VK_SHADER_STAGE_VERTEX_BIT,
                module: desc.vert,
                pName: c"main".as_ptr(),
                ..VkPipelineShaderStageCreateInfo::new()
            },
            VkPipelineShaderStageCreateInfo {
                stage: VK_SHADER_STAGE_FRAGMENT_BIT,
                module: desc.frag,
                pName: c"main".as_ptr(),
                pSpecializationInfo: if desc.spec.is_empty() { null() } else { &spec },
                ..VkPipelineShaderStageCreateInfo::new()
            },
        ];
        let vertex_input = VkPipelineVertexInputStateCreateInfo::new();
        let input_assembly = VkPipelineInputAssemblyStateCreateInfo {
            topology: VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST,
            ..VkPipelineInputAssemblyStateCreateInfo::new()
        };
        // Viewport and scissor are dynamic: resizing never recompiles pipelines.
        let viewport = VkPipelineViewportStateCreateInfo { viewportCount: 1, scissorCount: 1, ..VkPipelineViewportStateCreateInfo::new() };
        let raster = VkPipelineRasterizationStateCreateInfo {
            polygonMode: VK_POLYGON_MODE_FILL,
            cullMode: VK_CULL_MODE_NONE,
            frontFace: VK_FRONT_FACE_COUNTER_CLOCKWISE,
            lineWidth: 1.0,
            ..VkPipelineRasterizationStateCreateInfo::new()
        };
        let multisample = VkPipelineMultisampleStateCreateInfo {
            rasterizationSamples: VK_SAMPLE_COUNT_1_BIT,
            ..VkPipelineMultisampleStateCreateInfo::new()
        };
        let blend_attachment = VkPipelineColorBlendAttachmentState {
            colorWriteMask: VK_COLOR_COMPONENT_R_BIT | VK_COLOR_COMPONENT_G_BIT | VK_COLOR_COMPONENT_B_BIT | VK_COLOR_COMPONENT_A_BIT,
            ..VkPipelineColorBlendAttachmentState::zeroed()
        };
        let blend = VkPipelineColorBlendStateCreateInfo {
            attachmentCount: 1,
            pAttachments: &blend_attachment,
            ..VkPipelineColorBlendStateCreateInfo::new()
        };
        let dynamic_states = [VK_DYNAMIC_STATE_VIEWPORT, VK_DYNAMIC_STATE_SCISSOR];
        let dynamic = VkPipelineDynamicStateCreateInfo {
            dynamicStateCount: dynamic_states.len() as u32,
            pDynamicStates: dynamic_states.as_ptr(),
            ..VkPipelineDynamicStateCreateInfo::new()
        };
        let ci = VkGraphicsPipelineCreateInfo {
            stageCount: stages.len() as u32,
            pStages: stages.as_ptr(),
            pVertexInputState: &vertex_input,
            pInputAssemblyState: &input_assembly,
            pViewportState: &viewport,
            pRasterizationState: &raster,
            pMultisampleState: &multisample,
            pColorBlendState: &blend,
            pDynamicState: &dynamic,
            layout: desc.layout,
            renderPass: desc.render_pass,
            subpass: 0,
            basePipelineIndex: -1,
            ..VkGraphicsPipelineCreateInfo::new()
        };
        let mut pipeline = VkPipeline::NULL;
        // SAFETY: valid device; every pointer references a live local.
        check("vkCreateGraphicsPipelines", unsafe {
            (self.d.vkCreateGraphicsPipelines)(self.device, VkPipelineCache::NULL, 1, &ci, null(), &mut pipeline)
        })?;
        self.stats.live_objects += 1;
        Ok(pipeline)
    }

    pub fn destroy_pipeline(&mut self, pipeline: VkPipeline) {
        if !pipeline.is_null() {
            // SAFETY: created from this device, no longer in use.
            unsafe { (self.d.vkDestroyPipeline)(self.device, pipeline, null()) };
            self.stats.live_objects -= 1;
        }
    }

    /// A command pool whose buffers are reset individually, plus one primary
    /// command buffer from it (freed with the pool).
    pub fn create_command_pool(&mut self) -> Result<(VkCommandPool, VkCommandBuffer), GpuError> {
        let ci = VkCommandPoolCreateInfo {
            flags: VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT,
            queueFamilyIndex: self.queue_family,
            ..VkCommandPoolCreateInfo::new()
        };
        let mut pool = VkCommandPool::NULL;
        // SAFETY: valid device; pointers reference live locals.
        check("vkCreateCommandPool", unsafe { (self.d.vkCreateCommandPool)(self.device, &ci, null(), &mut pool) })?;
        self.stats.live_objects += 1;
        let ai = VkCommandBufferAllocateInfo {
            commandPool: pool,
            level: VK_COMMAND_BUFFER_LEVEL_PRIMARY,
            commandBufferCount: 1,
            ..VkCommandBufferAllocateInfo::new()
        };
        let mut cmd = VkCommandBuffer::NULL;
        if let Err(e) = check("vkAllocateCommandBuffers", unsafe { (self.d.vkAllocateCommandBuffers)(self.device, &ai, &mut cmd) }) {
            self.destroy_command_pool(pool);
            return Err(e);
        }
        Ok((pool, cmd))
    }

    pub fn destroy_command_pool(&mut self, pool: VkCommandPool) {
        if !pool.is_null() {
            // SAFETY: created from this device; its buffers are not executing.
            unsafe { (self.d.vkDestroyCommandPool)(self.device, pool, null()) };
            self.stats.live_objects -= 1;
        }
    }

    pub fn create_fence(&mut self) -> Result<VkFence, GpuError> {
        let ci = VkFenceCreateInfo::new();
        let mut fence = VkFence::NULL;
        // SAFETY: valid device; pointers reference live locals.
        check("vkCreateFence", unsafe { (self.d.vkCreateFence)(self.device, &ci, null(), &mut fence) })?;
        self.stats.live_objects += 1;
        Ok(fence)
    }

    pub fn destroy_fence(&mut self, fence: VkFence) {
        if !fence.is_null() {
            // SAFETY: created from this device, not in use by a pending submission.
            unsafe { (self.d.vkDestroyFence)(self.device, fence, null()) };
            self.stats.live_objects -= 1;
        }
    }

    /// Blocks until the device is idle (before destroying in-use objects).
    pub fn wait_idle(&self) {
        // SAFETY: valid device. A failure here (device lost) leaves nothing to wait for.
        let _ = unsafe { (self.d.vkDeviceWaitIdle)(self.device) };
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        // SAFETY: the owner destroyed every child object first (asserted in
        // debug builds through the object counter).
        debug_assert_eq!(self.stats.live_objects, 0, "Vulkan objects leaked");
        debug_assert_eq!(self.stats.live_allocations, 0, "Vulkan memory leaked");
        unsafe {
            (self.d.vkDestroyDevice)(self.device, null());
            (self.i.vkDestroyInstance)(self.instance, null());
        }
    }
}
