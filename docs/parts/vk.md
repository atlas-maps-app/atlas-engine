# Vulkan ABI (`atlas_vk`)

Hand-written subset of the Vulkan C ABI: handles, structs, constants and
command tables (loader, global, instance, device, and one per optional
extension: surface, headless / Metal / Android surface, swapchain, the times at
which a display has shown pictures, and for tests what a driver's compiler says
of a program), plus a run-time loader. Names are the verbatim C names.

## How it is kept honest

Three checks, each made by a C compiler against the real `vulkan_core.h`
(from the Android NDK) when `cargo run -p xtask -- abi` runs. Their results
are checked in, and three tests require the crate to declare exactly what
was verified, so an edit without re-verification fails the suite.

**Layout and values.** `abi_table()` (feature `abi-table`) lists every struct
size, alignment and field offset and every constant value. `xtask abi` turns
that list into a C program and writes what the header says to
`abi/expected.txt`. `e2e_vk_abi_matches_c_header` compares the two, entry for
entry, in both directions. ([README](../../README.md) says how many entries, fields
and commands there are, and `ci` counts them.) This catches a field at the
wrong place or of the wrong size, and a wrong constant. It cannot tell a
`float` from a `uint32_t` (same size), or a handle from a pointer to one.

**Field types.** That is what the second check is for. `abi_field_types()`
lists the type of every named field as declared in Rust. For each one,
`xtask abi` has the C compiler initialise a pointer to the C type that the
Rust type stands for with the address of the header's field
(`const float *p = &s->minDepth;`), which fails on any difference in base
type, signedness, pointer depth, pointee type, constness or array length.
Three deliberately wrong declarations (`f32` as `u32`, `*const f32` as
`*const u64`, a pointer to a handle as the handle) must be rejected, or the
run stops. The accepted list goes to `abi/fields.txt`,
and `e2e_vk_field_types_match_c_header` requires the crate to match it. The
first run of this check found six fields declared `*const c_void` whose C
type is a pointer to a structure; they now name their pointee.

Commands are checked the same way. `abi_signatures()` lists every command as
declared in Rust; `xtask abi` writes each one out as a C function pointer
type and has the C compiler (`-Wall -Werror`) initialise a variable of the
header's `PFN_vk...` type with it, which fails on any difference in number of
arguments, width, signedness, pointee type or constness. The run also feeds
the compiler three deliberately wrong sets (an argument dropped, `u32`
widened to `u64`, `*const` turned into `*mut`) and stops unless all three are
rejected, so an accepting compiler means something. The accepted
declarations go to `abi/signatures.txt` and
`e2e_vk_signatures_match_c_header` requires the crate to declare exactly
those: editing a signature without re-verifying it fails the suite.

## Loader

`Library::open` uses `dlopen` and accepts two kinds of library:

- **A driver by itself** (it exports `vk_icdGetInstanceProcAddr`; a loader
  never does). It is entered the way a loader enters it: first
  `vk_icdNegotiateLoaderICDInterfaceVersion` agrees on a version of the
  interface between them, up to 7. This is not a formality: SwiftShader
  answers `vkCreateInstance` with `VK_ERROR_INCOMPATIBLE_DRIVER` when it is
  skipped. A driver that refuses is reported as `GpuError::DriverRefused`.
- **A Vulkan loader** (`vkGetInstanceProcAddr`).

`DeviceInfo::entry` says which it was, and `atlas --measure` prints it. The
kinds that are not on the development machine are played by stand-ins compiled
by the tests (`tests/e2e/tests/entry.rs`): a loader, a driver that knows
version 5, one that knows 7 and hides the negotiation behind its own function,
as version 7 allows, one from before there was a negotiation, one that
refuses, and a library that has nothing to do with Vulkan.

**Where it looks** when no library is named: a program inside an application
bundle opens the driver in its bundle and nothing else, whatever is installed
or set in the environment. Outside a bundle (development) it looks in the system's
folders.

**It looks neither in the current folder nor next to the program**: somebody else may have put a
library there, among downloads for instance, and to open one is to run its code. What decides that is
the name:

- **On a Mac** both names have a whole path, in `/usr/local/lib` and in `/opt/homebrew/lib`. For a bare
  one, such as `libvulkan.dylib`, `dlopen` looks in the current folder too. There were two of those here
  at first, and one next to the program.
- **On Linux** `libvulkan.so.1` is a bare name, and goes to
  [the system's folders](https://man7.org/linux/man-pages/man8/ld.so.8.html): those that its administrator
  has listed, `/lib` and `/usr/lib`. `LD_LIBRARY_PATH` comes before them, and an empty item in it (as
  in `LD_LIBRARY_PATH=:/opt/lib`) *is* the current folder. The program does not change that: whoever sets
  this variable decides for every program that they start.
- **On Android** an application's bare name goes to its own libraries and to those that [the system
  offers to applications](https://source.android.com/docs/core/permissions/namespaces_libraries), never to
  the current folder. No variable of a user's changes that.
- **`ATLAS_VK_LIB` and `--vulkan`** name code to be run, and are taken at their word: a name without
  a slash is looked for by the system's rules, on a Mac in the current folder too.

A test starts the program in a folder that is full of such libraries, whose code says so when it runs,
and a copy of the program that lies among them, also with a folder `../Frameworks` like that of a
bundle, which counts in a bundle only.

Device-level commands are resolved with `vkGetDeviceProcAddr`, so calls skip
the loader's trampoline.

## Call tracing (`trace` feature, tests only)

The engine's `FrameStats` are counted by the engine itself. To judge a budget
from outside, the `trace` feature replaces every command in every table by a
trampoline that counts the call and jumps to the driver
(`src/trace.rs`; one generic trampoline per number of arguments, so nothing
is written per command). `trace::counts()` and `trace::since()` give the
calls by name. `tests/e2e/tests/soundness.rs` uses them to assert exactly how
often a steady frame calls each command, and that every object created is
destroyed exactly once.

Only `tests/e2e` asks for the feature
(`e2e_call_tracing_is_asked_for_by_the_tests_only`); the application is built
by itself (`cargo build -p atlas_app`), and `atlas_engine::CALL_TRACING` says
which kind of build a program is. Without the feature the tables hold the
driver's own entry points and none of this code exists in the program.

### Order watch

In the same builds `src/trace/order.rs` sits between the engine and the
driver and applies the rules a CPU driver never enforces: a semaphore must be
free before it is signalled, a command buffer finished before it is recorded
over and recorded anew after a one-time submission, nothing in flight may use an
object that is destroyed, nor may a descriptor set be written that something in flight
uses. "Finished" means what an application may know (a fence it waited for, an image it
got back), not what the driver happens to have done.

Commands name few of the objects that they need. The others are behind them: the views of
a framebuffer, their images, the memory of those, and all that a descriptor set leads to.
The watch notes what needs what when it is made. So it notices when any of it is destroyed
under a frame in flight, and also when commands are submitted that lead to something that
is gone: whether it was destroyed after anything was made from it or before, and even if
something else has got its handle since. (Memory that was freed may still hold the right
picture: a CPU driver does not show that.) For this it hears of everything that is made
and destroyed. Watched are pipelines, framebuffers, render passes, buffers, images, their
views and their memory, samplers, descriptor pools and their sets, command pools, swapchains,
fences and semaphores; not query pools.

And nothing may be drawn beyond an image: how large each one is, is noted, too, and a
framebuffer has to fit into all of its images, a pass into its framebuffer, and what is copied
into an image into the one of its smaller copies that it goes to.

A pipeline draws only in the part of a pass that it was made for, or in the same part of a
pass that is like that one. What "like" means is written in the specification ("Render Pass
Compatibility"), and is worked out from what each pass is made of: the formats and samples of
its images, what each part does with which of them, and what waits for what. It is compared
at every draw. A driver need not say anything if it is wrong, and the picture may be right
all the same: here it was, with a pipeline for a pass that had one part more.
So it is with framebuffers: each is good for passes like the one it was made for, and a pass
that begins without any is noticed, too.

Vulkan does not hear of it when the CPU writes to memory that shaders read, and a CPU driver has
long finished with it. So the engine says it (`written`, called where all such words are copied,
`Gpu::write_words`), and the watch knows from the draws which words every frame in flight reads:
those may not be written until its fence has been waited for. How a shader gets from a vertex to a
word is not in the calls. The watch takes it to be one word for every three vertices, and the one
behind the last, as it is for tiles on the ground (`shaders/land.vert`, `line.vert`). Those are
the only words that are written while others of the same buffer are in use ([store](store.md)).

It is a small state machine in safe code. Every one of its rules is broken on purpose, by
itself (`tests/e2e/tests/order.rs`) or on the stage below, and has to be named. Every GPU
test ends by requiring that none was broken (`e2e::gpu_lock`).

The state machine is fed by functions that stand in front of the driver. A
correct engine cannot show that they notice anything, so
`tests/e2e/tests/order_stage.rs` makes the wrong calls through them, on a stage
(`src/trace/stage.rs`): a driver that does nothing and reports success, unless
an answer says otherwise. Which results count is part of it: a wait that timed
out ends no frame, and a call that failed did not happen.

It can also play a display that keeps the shown image until the next present
(`hold_shown_images`), without which a CPU driver uses only one swapchain
image. The first thing it found was a real defect in the engine
(`docs/parts/present.md`, frames in flight).

It is not a validation layer: image layouts, barriers, query pools and most of what
structures say are not looked at. For the frames the engine records they are
asserted from the journal instead, and a real validation layer looks at them when
`xtask validate` is run (`docs/TESTING.md`).

### Android, played

`src/trace/android.rs` stands before the driver and does what Android's own part of
Vulkan does with a native window: it offers its kind of surface, says what a phone would
say of the window, turns what it shows, tells when that was seen, and writes down among the broken rules what is
done with a window that is gone. A test that wants to be on Android says so before it
opens a driver (`enter`). What it plays, and where it could differ, is in
[android](android.md#the-stand-in).

### Journal and answers

Four more tools in the same builds:

- **The journal** (`src/trace/journal.rs`) writes down every command with all of
  its arguments, structures and what they point to included, handles numbered
  by role. Its descriptions are generated by the macros that declare the
  structures and commands, so nothing is left out. Counts show neither the
  order of commands nor their arguments; this does.
  `tests/e2e/tests/commands.rs` compares steady frames, render passes and
  swapchains with it, line by line.
- **Answers** (`src/trace/answers.rs`) are given in the driver's place: this
  call fails, that present is suboptimal, the surface is 0 pixels wide. A CPU
  driver without a window says none of this by itself. A device command can be
  missing, and what the driver reports can be changed after the fact: limits,
  queue families, memory types, surface formats, the number of swapchain images,
  the times that the GPU has written down (`change_reports`). A made-up number never makes the driver write more than
  there is room for. A test that starts a whole program cannot call any of that in it:
  it says so in the environment, `ATLAS_ANSWERS="vkAllocateMemory 5 1 -2"` (the command,
  how many calls to let through, how many to answer, and what), and `ATLAS_VENDOR=4112` for who has made the GPU. The shipping program does
  not look there. And a command can be told to take longer (`hold`): what the engine says of a wait
  is judged without a guess how fast the machine is.
- **Programs** (`answers::change_programs`) are shown to a test on their way into
  the driver, which can be given another one instead. So the tests see what is
  compiled, and can compare its pictures with those of the program it was made of
  (`tests/e2e/tests/programs.rs`).
- **Costs** (`src/trace/costs.rs`): what the driver's compiler has made of each pipeline's
  programs, in its own numbers (`VK_KHR_pipeline_executable_properties`). The engine asks for
  none of it. While somebody asks (`costs::ask`), the extension, its feature and a flag are added
  on the way to the driver, which is asked for its numbers when the pipeline is there. So they
  are those of the engine's own pipelines. The program `phones` of the tests makes a table of them
  ([PHONES.md](../PHONES.md)). `ci` looks into the shipping program: it has no word of this.

## Known flaws

- Enumerations are passed as `u32` (`VkResult` as `i32`). The C compiler
  accepts that because those are the enums' underlying types on the
  supported targets; it would not notice two *different* enums being
  swapped in an argument list or in two fields. (Pointers to enums are the
  exception: C does tell those apart, so such fields name their enum.) Enum
  *values* are covered by the constant check.
- Structures the engine only ever points at with a null pointer
  (`VkPhysicalDeviceFeatures`, the vertex input descriptions, ...) are
  declared as opaque types: their names are verified, they have no layout.
- The order watch does not look at whether what the parts of a pass wait for is enough, at
  a draw outside of any pass, or at more parts than a pass has. Of letters and stars it does not know
  which words are read: they are written once, before anybody knows of their buffers.
- Call tracing supports one Vulkan driver per process, and its counters are
  process-wide: tests that read them hold the GPU lock.
- The signature check covers the commands' types, not the meaning of the
  calls (valid usage). That is what the validation layer is for, which `ci`
  does not run (`docs/TESTING.md`).
- 64-bit targets only (non-dispatchable handles are `u64`, `usize` is 8
  bytes; the ABI test asserts it). `extern "system"` is correct for
  aarch64/x86_64; 32-bit ARM hard-float would need `aapcs-vfp`.
- No Windows loader yet (`LoadLibrary`), and none for iOS: there the names
  looked for are those of Linux (`libvulkan.so`), which an application cannot
  have. It would open a framework inside its own bundle.
- Entering KosmicKrisp and MoltenVK directly has not been tried; their part
  of the interface was read, not run (`docs/DRIVERS.md`).
- `VkPhysicalDeviceLimits` names only the limits the engine reads (image,
  framebuffer and viewport dimensions, push-constant size); the rest is
  opaque padding, with the named fields' offsets verified.
- The header is the Android NDK's (version 335). Another platform's header
  has not been compared; the core structures used here do not differ.
- The library is never unloaded (deliberate: drivers keep process state).
