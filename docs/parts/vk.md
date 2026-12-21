# Vulkan ABI (`atlas_vk`)

Hand-written subset of the Vulkan C ABI: handles, structs, constants and
three command tables (global, instance, device), plus a run-time loader.
Names are the verbatim C names.

## How it is kept honest

`abi_table()` (feature `abi-table`) lists every struct size, alignment and
field offset and every constant value. `cargo run -p xtask -- abi` turns that
list into a C program, compiles it against the real `vulkan_core.h` (from the
Android NDK) and writes `abi/expected.txt`. `e2e_vk_abi_matches_c_header`
compares the two, entry for entry, in both directions: 570 entries today.
A misdeclared field or constant cannot pass.

## Loader

`Library::open` uses `dlopen` and accepts a Vulkan loader
(`vkGetInstanceProcAddr`) or a bare driver (`vk_icdGetInstanceProcAddr`).
Search order when no path is given: bundled next to the executable, then the
system. Device-level commands are resolved with `vkGetDeviceProcAddr`, so
calls skip the loader's trampoline.

## Known flaws

- **Function signatures are not machine-checked** (only layouts and
  constants are). They are short and reviewed against the specification.
- 64-bit targets only (non-dispatchable handles are `u64`, `usize` is 8
  bytes; the ABI test asserts it). `extern "system"` is correct for
  aarch64/x86_64; 32-bit ARM hard-float would need `aapcs-vfp`.
- No Windows loader yet (`LoadLibrary`).
- Opening a bare driver skips `vk_icdNegotiateLoaderICDInterfaceVersion`;
  fine for SwiftShader, to be confirmed for KosmicKrisp.
- `VkPhysicalDeviceLimits` names only its first two fields; the rest is
  opaque padding of the right size.
- The library is never unloaded (deliberate: drivers keep process state).
