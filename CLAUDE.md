# Atlas engine: standing rules

These rules hold for every change, by anyone (human or agent). They come from
the project owner. When a rule and a convenient shortcut disagree, the rule
wins.

## What this is

A map engine built from scratch around an exact globe: pure Rust, native
Vulkan, no dependencies, for ARM mobile GPUs first. It grows in small
increments from the globe to 2D vector maps to a real 3D world.
See `docs/ARCHITECTURE.md` and `docs/ROADMAP.md`.

## Hard rules

1. **No dependencies.** No crates from a registry or git, no bindgen, no
   vendored third-party code. Every dependency in every `Cargo.toml` is a
   `path` dependency inside this repository. `e2e_no_external_dependencies`
   enforces it. Dev-time tools (glslc, a C compiler for the ABI probe) may be
   used by `xtask`, but their *outputs* are checked in and the engine builds
   with `cargo` alone. The only non-Rust things that may ship next to the
   binary are the Vulkan loader and a Vulkan-on-Metal driver (KosmicKrisp).

2. **Tests are never deleted or weakened.** Every test is listed in
   `tests/e2e/LEDGER.txt`, which is append-only. A change that removes,
   renames, `#[ignore]`s or loosens an established test is wrong, even if it
   makes the suite green. If a test is truly mistaken (it asserts something
   false about the world), fix the *expectation* with a written justification
   in the test and in the commit message; do not delete it. New behaviour
   comes with new edge-to-edge tests in the same change.

3. **Edge to edge.** A feature is established when a test drives it the way
   an application does (camera in, frame built, executed on Vulkan, pixels
   read back) and judges the pixels or the measured numbers. Prefer
   comparison against an independent reference (`tests/e2e/src/reference.rs`)
   or a physical property over golden images. GPU tests never skip.

4. **Small increments.** One capability per change, fully tested, documented,
   green. Nothing established may regress: the whole suite passes before
   every commit (`cargo run -p xtask -- ci`).

5. **Measure, then adopt.** A technique enters the engine when a measurement
   shows its advantage (frame time, bytes, allocations, GPU memory) on the
   target class of hardware. Record the numbers in the part's document.
   No technique is added for being fashionable.

6. **Every part can be turned off, and is then absent.** A part that is off
   emits no packets, creates no GPU objects, and is specialised out of every
   shader (specialization constants / pipeline keys). Settings of a disabled
   part must not change the pipeline or the image
   (`e2e_parts_that_are_off_cost_nothing`).

7. **Budgets are contracts.** Steady-state frames allocate nothing on the
   heap, create no Vulkan objects, and upload only what the frame packets
   say. `FrameStats` reports exact counts; tests assert equalities.

8. **`unsafe` is fenced.** Only `atlas_sys` (what a program asks of the
   system), `atlas_vk` (ABI), `atlas_gpu` (object lifetime), `atlas_engine`
   (command recording), `atlas_measure` (allocator), `atlas_window` (windows
   and input) and `atlas_android` (where the app for Android begins) may
   contain `unsafe`, and the two files in which a program starts:
   `crates/atlas_app/src/bin/atlas.rs` and
   `tests/ends/src/main.rs`. Every other crate has
   `#![forbid(unsafe_code)]`. Every `unsafe` block states why it is sound.

9. **Outside data is quarantined.** Any byte that enters from a file or the
   network goes through one separate module, `atlas_gate`, that accepts only
   the minimal, expected, validated form and converts it to engine types. It
   opens nothing itself: the application opens the files that somebody names,
   and hands it their bytes. Outgoing requests are built only by that module
   from an allow-list; no other crate may open sockets or files of foreign
   origin. On macOS, and in the Android package with internet, the system makes
   the encrypted connection for them: one place,
   `crates/atlas_live/src/wire.rs`, hands `atlas_sys` a request of that list
   and nothing else, and what comes back goes to the gate.

10. **World-space math is `f64`; `f32` exists only in GPU packets.** Each part
    narrows precision at exactly one documented place.

11. **Document parts and their flaws.** Each part has `docs/parts/<part>.md`
    with: what it does, its budget, measured numbers, and a "Known flaws"
    list. Update it in the same change.

12. **Independent review after large achievements.** After each milestone an
    independent reviewer agent (not the author, given the code and not the
    author's conclusions) reviews correctness, Vulkan usage, soundness and
    whether the tests really prove what they claim. Findings are fixed or
    recorded as known flaws.

## Working practice

- Run everything: `cargo run -p xtask -- ci` (tests, release build, Android
  type-check). Tests find a Vulkan driver through `ATLAS_VK_LIB`, else a
  SwiftShader CPU driver on the machine (see `docs/TESTING.md`).
- New test: add it, then `ATLAS_LEDGER_UPDATE=1 cargo test -p e2e --test ledger`.
- Shader change: edit `shaders/*`, then `cargo run -p xtask -- shaders`.
- New Vulkan struct/constant: add it to `atlas_vk`, then
  `cargo run -p xtask -- abi` (verifies against the real C header).
- Vulkan struct and function names in `atlas_vk` are the verbatim C names.
- Format with `cargo fmt --all`.
