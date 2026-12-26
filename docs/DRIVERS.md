# Drivers, bundling, HDR displays and the language

What the engine runs on, what may ship next to it, and what has and has not
been run. Facts about other projects were read on 2026-12-21 from the sources
listed at the end; they are marked **read**, **read in source** (their code,
not their documentation) or **unverified**. But for the two phones in the
first table nothing here was measured on a real GPU.

## What has been run

| driver | where | status |
|---|---|---|
| SwiftShader (CPU, Vulkan 1.3) | development machine; GitHub's machines, Linux on Intel | every test runs on it here, and there the tests that have to notice the planted bugs ([testing](TESTING.md#on-other-machines)) |
| lavapipe (CPU, Mesa 25.2.8, Vulkan 1.4) | GitHub's machines, Linux on Intel and on ARM | every test but those of windows runs on it after every push ([testing](TESTING.md#on-other-machines)) |
| KosmicKrisp (Metal 4) | Apple silicon, macOS 26 or later | opened, but has drawn nothing: no device here, see below |
| MoltenVK | macOS before 26, Intel Macs, iOS | never run |
| PanVK (Mali) and Turnip (Adreno), Mesa 25.2.8 | GitHub's machines, Linux on ARM, with GPUs that are only played | they compile the engine's programs and say what these cost ([phones](PHONES.md#what-compilers-say)); nothing can be drawn there |
| Arm's own for a Mali-G710 (0xd803000, Vulkan 1.4.343) | a phone, once, with an older version | drew for five minutes, with no error in the log ([phones](PHONES.md#what-the-first-phone-said)) |
| Imagination's own for a PowerVR DXT-48-1536 (0x6a5136, Vulkan 1.4.344) | a phone, on two days | draws all that it was asked for but for [one thing](#known-of-phones-drivers), which it no longer is ([phones](PHONES.md#what-the-second-phone-said-the-next-day)) |
| All other Android drivers (Mali, Adreno, PowerVR, ...) | devices | **never run**. What Android itself does between a program and its driver is played by the tests ([android](parts/android.md)) |

The development machine is a virtual Mac. Its only Metal device is the
paravirtual one, which reports Metal families up to Apple5 and neither Metal 3
nor Metal 4 (probed locally). KosmicKrisp takes the first device that supports
Metal 4 (**read in source**, [6]), so it lists no device here, and the same is
reported for hosted macOS CI runners ([9]). The one of SDK 1.4.370.0 was tried
here on 2026-12-23. It opens, and has no device: the engine says "no Vulkan device
with a graphics queue" when it enters the driver directly, and that
`vkEnumeratePhysicalDevices` failed (-3) through the SDK's loader. It can only draw
on a physical Apple silicon Mac.

## Known of phones' drivers

What others have found, who have met more phones than this engine, which has met two, and one that it has found
itself. Only what it does something about is listed here.

- **PowerVR before 1.386.1368**: images of a swapchain are garbage if they are not so many times 32
  pixels wide. PPSSPP found this on an Honor 7S and rounds the width down for those drivers (**read in
  source**, [17]). So does this engine, and makes the height smaller with it (`surface::size_for_driver`):
  Android stretches the picture to its window (**read in source**, [13]) in each direction by itself
  (**read in source**, [19]).
- **Times of 0.** Dawn, the WebGPU of Chrome, found that the GPUs of "various Android devices" report that
  they have worked for no time at all, or for suspiciously little, if they are asked inside of a render pass,
  and that it is much better outside (**read**, [18]). This engine asks outside, and takes a 0 for no answer
  (`FrameStats::gpu_ns`). Else the quality of the pictures would climb as if there were time for anything.
  What is too little but not 0 would go unnoticed.
- **Adreno 5xx, and a set with nothing in it.** Vulkan allows a layout for descriptor sets that names nothing.
  Between two others such a one crashes the drivers of these GPUs, whatever their version: Godot puts something
  in there for them (**read in source**, [22]). This engine had one, for programs that read light and shadow on
  the ground as their third set and have no land or no stars in the others, and made it at every start. Now the
  layout of the third set stands there as well (`create_cube_layout`), as that of the stars does where there is no
  land. Beside the tables of the air it is a kind of its own, with one image in it (`create_table_layout`).
  Nobody has to bind anything for it, for no program reads it. A test looks at all that a whole start says
  to the driver (`e2e_on_android_a_whole_start_has_no_set_with_nothing_in_it`).
- **PowerVR D-Series, and northern lights that every pixel works out for itself.** The first one that this engine has met
  itself, on a DXT-48-1536 (driver 0x6a5136, Vulkan 1.4.344) on 2026-12-25. With the air switched off there were blocks of
  exactly 16 x 8 pixels in the picture, strewn without any order, on the ground each in one of three colours. They lay over the
  lights, and over ground before which there are none: there a pixel has nothing to add up, and showed a lot. With the air on
  the picture was right, for then the lights came [out of an image](parts/aurora.md#out-of-an-image). No error was reported, and no
  driver here draws anything of that kind, neither SwiftShader nor Mesa's for the CPU.
  - **What the phone said when it was asked.** Later that day it drew the same view twice, again and again. Where every pixel works
    out the lights the two pictures were never the same: they differed in 1.1 to 2.3 of their 2.6 million pixels, with air and
    without, at all four tiers, and in each of 14 ways to write that loop, one of them without any branch in it. Out of the image the
    two were the same to the last bit. So were all pictures without lights, whether the air came out of its table, or every
    pixel worked it out, or there was none.
  - **So it is not how the loop is written**, and what goes wrong is not known. The program that fills the image has the same
    loop and nothing else in it. The most likely reason, and no more than a guess, is that values of a pixel get lost
    where a program needs as many registers at once as that loop does beside all else that the globe's program has.
  - **What this engine does.** On GPUs of this maker (`0x1010`), whatever the driver, northern lights come out of the image from
    however far away, and where that cannot be made there are none (`Engine::parts`,
    `e2e_powervr_has_every_aurora_out_of_an_image`). On all others every pixel works them out from where one is too wide for the image,
    as they are [sharper that way](parts/aurora.md#out-of-an-image). And on all of them they come out of it without air, too, and over the
    surface of the ground. Whoever turns the image off (`--no-aurora-image`) sees what a GPU makes of them.
  - **No program has a `switch`** any more, or goes on with a value that nobody has set
    (`e2e_no_program_has_a_switch_or_a_value_that_nobody_has_set`). That loop had both, and Dawn goes round two things for this
    maker, whatever the driver's version: a `switch`, for which it writes ifs, and the conditions of loops and branches, which
    it guards (**read in source**, [23]). It was not the reason here. It costs nothing, and stays.
  - **What nobody has seen yet** is the image from so far away that its texels are only two pixels wide. On such a phone that is
    the first picture of every flight by night. So it is the first thing to look at there.

## KosmicKrisp (the intended driver on Apple silicon)

- Vulkan 1.4 conformant; Khronos recommends it over MoltenVK on Apple silicon
  with macOS 26 or later, and has deprecated MoltenVK (**read**, [1]).
- Needs Metal 4: macOS 26+, Apple silicon. No Intel, and no iOS yet
  (**read**, [2][4]). On iOS the only choice today is MoltenVK.
- Needs no portability extension: no `VK_KHR_portability_subset`, and the
  portability enumeration flag is "not needed or supported" (**read**, [4]).
  The engine enables the enumeration extension and the subset extension only
  when they are offered, so both drivers are handled by the same code
  (`atlas_gpu`).
- Present modes: FIFO and IMMEDIATE only (**read in source**, [6]). The
  engine's choice (`choose_present_mode`) falls back to FIFO when MAILBOX is
  missing.
- Licence: MIT, which may ship with a GPL 3 program. Whether LLVM or
  SPIRV-Tools code inside the built library needs further notices is
  **unverified**.
- Reported speed against MoltenVK is mixed (faster uncapped, slower under
  FIFO until frame latency was tuned, in one public report [10]). Rule 5
  applies: whichever is faster for this engine has to be measured.

## Bundling (allowed by the project rules: the loader and the driver)

**Without the loader** is what this engine does. KosmicKrisp exports
`vk_icdGetInstanceProcAddr`, `vk_icdNegotiateLoaderICDInterfaceVersion` and
`vk_icdGetPhysicalDeviceProcAddr`, and no `vkGetInstanceProcAddr` (**read in
source**, [6]). The engine enters such a driver directly
(`docs/parts/vk.md`, Loader): no loader, no manifest, no search path, no
layers.

```
cargo run -p xtask -- bundle --driver /path/to/libvulkan_kosmickrisp.dylib \
                             --notice /path/to/its/licence
```

makes `target/Atlas.app` with the program, [its icon](parts/icon.md#on-a-mac), the driver, the eight files of the Earth and that
of the stars, the licences of program, driver and letters, whose the stars are, and an ad hoc
signature. The program in it opens that driver and no other; neither `ATLAS_VK_LIB` nor an
option can name another one. Started from the Finder it opens its window.
`crates/atlas_app/tests/bundle.rs` makes such a bundle with a stand-in for the driver and runs
it. To give a bundle to other people without a warning from macOS takes a developer certificate and
notarisation, which this project does not have. ([Releases](RELEASES.md) have no bundle in them, only the program, and
say how to get past the warning.)

**With the Vulkan loader** (the way LunarG documents, **read**, [2][4][7]; not
needed here, listed for the case that layers are wanted; the engine draws through the
SDK's loader with SwiftShader behind it, which is how the validation layer watches it,
`docs/TESTING.md`):

```
Atlas.app/Contents/
  MacOS/atlas
  Frameworks/libvulkan.1.dylib            the loader
  Frameworks/libvulkan_kosmickrisp.dylib  the driver
  Resources/vulkan/icd.d/kosmickrisp.json manifest; "library_path" is
                                          relative to the manifest:
                                          ../../../Frameworks/libvulkan_kosmickrisp.dylib
```

The loader looks in the bundle's `Resources/vulkan/icd.d` first, then in user
and system directories. `VK_LOADER_SEARCH_ONLY_IN_BUNDLE` (loader 1.4.363 or
later) restricts it to the bundle, which is what an isolated application
wants. Applications started from the Finder do not inherit shell variables,
so such a variable is set by the program itself before the library is opened.
Bundled libraries are signed with the application's own identity (the
hardened runtime loads no others), with code in `Contents/Frameworks` and
manifests in `Contents/Resources` ([12]).

Open points:

- KosmicKrisp has drawn nothing for this engine yet: it needs a physical Mac.
- The test suite finds SwiftShader inside other applications' bundles when
  `ATLAS_VK_LIB` is not set (the first match in `/Applications`, in name
  order). Results therefore depend on what is installed, and the tests load
  code from a third-party bundle. Naming the driver with `ATLAS_VK_LIB` avoids
  both.

## What the programs avoid

`e2e_no_program_leaves_an_angle_to_the_driver` (`tests/e2e/tests/rules.rs`) holds all of them to this:

- **Angles from the driver**: `sin`, `atan` and the like may be as wrong as their makers like, or nearly. The
  programs have [their own](parts/globe.md).
- **`pow()`.** Qualcomm's compiler, which the drivers of Adreno GPUs have, crashes on some of them. Dawn, which is
  Chrome's way to Vulkan, writes something else for all of its versions (**read in source**, [20]). So
  does this engine: `exp2(y * log2(x))`, and `x * sqrt(x)` for a power of 1.5. Vulkan asks `pow(x, y)`
  to be as exact as the first of these and no more (**read**, [21]). The logarithm of 0 is not defined, so where x can be 0
  it is kept a little above it.
- **Four numbers in one word.** `unpackUnorm4x8()`, which takes them out, and its three relatives go wrong with Arm's
  drivers. Dawn does it by hand for all versions of them (**read in source**, [20]). So does this engine with the
  colours of stars and planets: a shift and a mask.

Two more things the pictures have shown, and tests of the picture look for them:

- **What follows from a triangle's corners, where triangles have to agree.** A GPU puts corners on a grid, of 1/16 of a
  pixel with SwiftShader and of 1/256 with Mesa, and all that it works out between them goes with them. So a pixel has its
  ray from where it is itself (`gl_FragCoord`, [globe](parts/globe.md)).
- **`mix(x, y, 1)` where it has to be y.** SwiftShader works out x + 1 * (y - x), which leaves a rest of an x that is much
  larger: a star shone through the Moon.

And two things that drivers do where a pixel has four samples ([depth](parts/depth.md)). No program can
avoid them, and the tests have to know:

- **Mesa's driver for the CPU runs a program for every sample**, not once for the pixel, if it reads what an earlier
  part of the pass has left, and tells it where that sample is. Vulkan asks for neither.
- **SwiftShader takes the depth of a sample from the wrong place**: as far to the left of the pixel's middle as the
  sample is to its right, and the other way round. It shows only where two things go through each other. No other
  driver has been seen to do that. A test asks once, and fails if one that is not SwiftShader does it.

## HDR on a display

Reachable from a Vulkan surface (the engine's format choice is in
`docs/parts/present.md`; none of it has been seen on a display):

- **HDR10** (BT.2020, PQ): `VK_COLOR_SPACE_HDR10_ST2084_EXT` with a 10-bit or
  16-bit float format, through `VK_EXT_swapchain_colorspace`, on Android and
  on Apple platforms (**read**, [13][12]).
- **HLG**: `VK_COLOR_SPACE_HDR10_HLG_EXT`. Not implemented in the engine.
- **scRGB / Apple EDR**: 16-bit float in extended linear sRGB.
- On KosmicKrisp the Metal layer is switched to extended range only for
  float formats, so HDR10 there needs `R16G16B16A16_SFLOAT`; a 10-bit PQ
  swapchain would not be shown as HDR (**read in source**, [6]). The engine
  therefore asks for the float format first on Apple platforms
  (`choose_surface_format`, `hdr_float_first`), and for the 10-bit format
  first elsewhere, where it costs half the bandwidth.
- Static metadata (mastering display, content light level) goes through
  `VK_EXT_hdr_metadata`. Not sent by the engine yet.

**Dolby Vision cannot be produced by an application that renders to a Vulkan
surface**, on Android, macOS or iOS. Android's Vulkan layer does not offer
`VK_COLOR_SPACE_DOLBYVISION_EXT` and treats it as plain BT.2020 PQ (**read in
source**, [13]); the Vulkan specification marks that colour space as legacy
and says there is no swapchain extension to signal Dolby Vision metadata
([14]); on both platforms Dolby Vision is a path of the video player, and
Dolby's kit for games names only Xbox ([15]). What the engine can deliver is
HDR10, which a Dolby Vision display shows as HDR10.

"Highest possible colour depth" therefore means: 16-bit float scene-linear
inside the engine; 10 bits per channel PQ or 16-bit float on the display.

## The language: Rust, and why not Rattle yet

Rattle exists: `github.com/anthropics/rattle`, published 2026-12-17,
Apache-2.0. It is a Rust-like language whose contracts are proved down to
machine code. Its README calls it a research preview that is not maintained,
and it compiles only for x86-64 Linux without glibc (**read**, [16]). There is
no ARM, macOS, iOS or Android target, so it cannot build this engine for a
phone or an Apple silicon Mac today. The engine is Rust. The parts that would
gain most from proved contracts are the ones that already keep their
invariants in one place: the gate for foreign data, the frame checks
and the GPU crate's argument checks. They are the candidates if Rattle gains
an AArch64 target.

## Sources

Read on 2026-12-21. Statements marked "read in source" refer to the tags named
here; later versions may differ.

1. Khronos blog, 2026-11-25, "From portability to conformance":
   khronos.org/blog/from-portability-to-conformance-a-new-chapter-for-layered-vulkan-on-apple
2. LunarG, "The State of Vulkan on Apple", 2026-10-15:
   lunarg.com/the-state-of-vulkan-on-apple-oct-2026/
4. Vulkan SDK for macOS, Getting Started (SDK 1.4.370.0):
   vulkan.lunarg.com/doc/view/latest/mac/getting_started.html
6. KosmicKrisp source at tag `vulkan-sdk-1.4.370.0`:
   github.com/LunarG/KosmicKrisp (`src/kosmickrisp/bridge/mtl_device.m`,
   `src/vulkan/wsi/wsi_common_metal.c`, `wsi_common_metal_layer.m`)
7. Vulkan loader, driver interface:
   github.com/KhronosGroup/Vulkan-Loader/blob/main/docs/LoaderDriverInterface.md
9. Reports of the paravirtual GPU lacking Metal 4: public issue threads of
   several projects, September to December 2026.
10. vkQuake issue 814 (comments to 2026-11-25): github.com/Novum/vkQuake/issues/814
12. Apple: "Placing content in a bundle";
    `CAMetalLayer.wantsExtendedDynamicRangeContent`; `CAEDRMetadata`.
13. Android: `frameworks/native/vulkan/libvulkan/swapchain.cpp`
    (android17-release); source.android.com/docs/core/display/hdr
14. Vulkan specification, `VkColorSpaceKHR`:
    docs.vulkan.org/refpages/latest/refpages/source/VkColorSpaceKHR.html
15. Dolby, Dolby Vision for games: professional.dolby.com (page dated 2025)
16. Rattle: github.com/anthropics/rattle
17. PPSSPP, read on 2026-12-24: github.com/hrydgard/ppsspp (`Common/GPU/Vulkan/VulkanContext.cpp`, issues
    11743 and 15773)
18. Dawn, commit 14aabfca88e5: dawn.googlesource.com/dawn/+/14aabfca88e5956630dc96ce06ef0c8eefd4afe5
19. Android, `NATIVE_WINDOW_SCALING_MODE_SCALE_TO_WINDOW`, read on 2026-12-24:
    `frameworks/native/libs/nativewindow/include/system/window.h`
20. Dawn, read on 2026-12-24: github.com/google/dawn
    (`src/dawn/native/vulkan/PhysicalDeviceVk.cpp`, `PolyfillPow`, `PolyfillPackUnpack4x8Norm`)
21. Vulkan specification, precision of GLSL.std.450 instructions:
    docs.vulkan.org/spec/latest/appendices/spirvenv.html
22. Godot, read on 2026-12-24: github.com/godotengine/godot
    (`drivers/vulkan/rendering_device_driver_vulkan.cpp`, `adreno_5xx_empty_descriptor_set_layout_workaround`)
23. Dawn, read on 2026-12-25: github.com/google/dawn (`src/dawn/native/vulkan/PhysicalDeviceVk.cpp`,
    `src/dawn/native/Toggles.cpp`, `vulkan_polyfill_switch_with_if` and `guard_control_flow_conditions`)
