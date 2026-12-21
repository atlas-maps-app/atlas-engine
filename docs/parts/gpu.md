# GPU objects (`atlas_gpu`)

The only crate that creates or destroys Vulkan objects. Chooses a device
(discrete > integrated > virtual > CPU), creates one graphics queue, and
offers exactly the object kinds the engine needs. Every allocation and every
object is counted (`GpuMemStats`); `Gpu::drop` asserts (debug) that nothing
is left.

With a `SurfaceSource` it also creates the `VkSurfaceKHR` (headless, Metal or
Android), picks a device whose graphics queue can present to it, enables
`VK_KHR_swapchain`, and offers swapchains, image views for their images, and
semaphores. Without one, no surface extension is enabled. A failed start-up
unwinds: whatever was created (device, surface, instance) is destroyed in
that order.

Handles the macOS portability cases: enables
`VK_KHR_portability_enumeration` when the loader offers it and
`VK_KHR_portability_subset` when the device does (MoltenVK). Conformant
drivers such as KosmicKrisp need neither.

## Known flaws

- One `VkDeviceMemory` per resource. Fine for two resources; a sub-allocator
  (per-usage arenas, lazily allocated memory for transient attachments) is
  needed before tiles and textures arrive.
- No validation layers are available on the development machine, so Vulkan
  usage rules are enforced by review, not by the validator.
- Requests no device features and no extensions beyond portability; feature
  and limit negotiation (and the "adaptive" device tiers built on it) are
  not written yet.
- No pipeline cache object (`VkPipelineCache`) and no on-disk cache: first
  use of a pipeline compiles it.
- Device loss is reported as an error; there is no recovery path.
