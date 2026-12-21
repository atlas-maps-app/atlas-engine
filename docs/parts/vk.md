# Vulkan ABI (`atlas_vk`)

Hand-written subset of the Vulkan C ABI: handles, structs, constants and
command tables (loader, global, instance, device, and one per optional
extension: surface, headless / Metal / Android surface, swapchain), plus a
run-time loader. Names are the verbatim C names.

## How it is kept honest

`abi_table()` (feature `abi-table`) lists every struct size, alignment and
field offset and every constant value. `cargo run -p xtask -- abi` turns that
list into a C program, compiles it against the real `vulkan_core.h` (from the
Android NDK) and writes `abi/expected.txt`. `e2e_vk_abi_matches_c_header`
compares the two, entry for entry, in both directions: 694 entries today.
A misdeclared field or constant cannot pass.

Commands are checked the same way. `abi_signatures()` lists every command as
declared in Rust; `xtask abi` writes each one out as a C function pointer
type and has the C compiler (`-Wall -Werror`) initialise a variable of the
header's `PFN_vk...` type with it, which fails on any difference in number of
arguments, width, signedness, pointee type or constness. The run also feeds
the compiler three deliberately wrong sets (an argument dropped, `u32`
widened to `u64`, `*const` turned into `*mut`) and stops unless all three are
rejected, so an accepting compiler means something. The accepted
declarations go to `abi/signatures.txt` (73 today) and
`e2e_vk_signatures_match_c_header` requires the crate to declare exactly
those: editing a signature without re-verifying it fails the suite.

## Loader

`Library::open` uses `dlopen` and accepts a Vulkan loader
(`vkGetInstanceProcAddr`) or a bare driver (`vk_icdGetInstanceProcAddr`).
Search order when no path is given: bundled next to the executable, then the
system. Device-level commands are resolved with `vkGetDeviceProcAddr`, so
calls skip the loader's trampoline.

## Known flaws

- Enumerations are passed as `u32` (`VkResult` as `i32`). The C compiler
  accepts that because those are the enums' underlying types on the
  supported targets; it would not notice two *different* enums being
  swapped in an argument list. Enum *values* are covered by the constant
  check.
- The signature check covers the commands' types, not the meaning of the
  calls (valid usage). That needs validation layers, which are not
  available on the development machine yet.
- 64-bit targets only (non-dispatchable handles are `u64`, `usize` is 8
  bytes; the ABI test asserts it). `extern "system"` is correct for
  aarch64/x86_64; 32-bit ARM hard-float would need `aapcs-vfp`.
- No Windows loader yet (`LoadLibrary`).
- Opening a bare driver skips `vk_icdNegotiateLoaderICDInterfaceVersion`;
  fine for SwiftShader, to be confirmed for KosmicKrisp.
- `VkPhysicalDeviceLimits` names only its first two fields; the rest is
  opaque padding of the right size.
- The library is never unloaded (deliberate: drivers keep process state).
