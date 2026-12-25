# Releases

Programs that are ready to start, for whoever does not want to build anything:
[github.com/atlas-maps-app/atlas-engine/releases](https://github.com/atlas-maps-app/atlas-engine/releases).

| file | for | before it is published |
|---|---|---|
| `atlas-VERSION-macos-aarch64.tar.gz` | Macs with Apple silicon | its program has drawn Europe, with SwiftShader |
| `atlas-VERSION-linux-x86_64.tar.gz` | Linux on Intel and AMD | the same, with Mesa's driver for the processor |
| `atlas-VERSION-linux-aarch64.tar.gz` | Linux on ARM | the same |
| `atlas-VERSION-android-arm64.apk` | phones with Android 10 or later | it is read back, and Android's own tools find nothing wrong. **Nobody has started one on a phone yet** ([what to do](FIRST_START.md), step by step) |

An archive has the program, every file that it draws from, the licence, and a `README.txt` that says how to
start it. None has a Vulkan driver in it.

## Making one

1. A commit raises `version` in `Cargo.toml` and says in `docs/releases/VERSION.md` what is new and what is known
   to be wrong. That text is published with the files. For phones it points to [the first start](FIRST_START.md), as
   that page is in this release (`blob/vVERSION/docs/FIRST_START.md`; 0.1.0 does not have it yet).
2. When GitHub has [run every test](TESTING.md#on-other-machines) on that commit, somebody of the project
   starts it by hand: `gh workflow run release.yml`, or "Run workflow" on the page of the workflow.

Everything else does `.github/workflows/release.yml`, in four jobs:

- `ready` refuses a version that is there already, one without a text, and a commit of which the tests
  have not passed.
- `programs` runs `xtask release` on a Mac, on Linux on Intel and on Linux on ARM. That packs the archive, unpacks it
  in another place with the system's own `tar`, looks at every file, and lets the program there draw a picture. It
  has to be the one that the program draws in the repository, to the last bit.
- `phone` runs `xtask release --phone`, which is [`xtask apk`](parts/android.md) under another name.
- `publish` takes the four files and makes the release, and with it the tag `vVERSION`.

If anything goes wrong nothing is published. A release that is there is never changed: what is wrong with it
is mended in the next one.

`cargo run -p xtask -- release` makes the archive for your own machine, in `target/release-files`. It needs a
driver, as the tests do (`ATLAS_VK_LIB`). On the same machine and with the same compiler the same commit gives the
same archive, byte for byte: the files are as old as the commit and belong to nobody.

## What it may do

Every other workflow of this repository may only read. This one has to write, so it is held to more:

- Only `publish` may write anything. It takes a number and a text out of the repository, and starts
  nothing that comes with it or was made out of it.
- What comes from others: Mesa's driver, Rust's library for Android, and two steps of GitHub's own that carry
  files from one machine to the next. Those are named by their hashes, so that nobody can put something else
  in their place.
- It asks whoever starts it for nothing, because that would become part of a command, and there is no
  password of the project in it.

`e2e_a_release_is_made_of_what_has_passed_and_written_in_one_place` holds the file to its last word.

## Known flaws

- **Android's packages are signed with a key that is made for each release.** Android takes a newer one only after the
  older one has been removed, and nobody can tell by the signature whose it is. A key that lasts has to be
  kept secret, and that is for the owner of the repository to decide.
- **Apple does not know the program.** There is no certificate behind it, so macOS refuses to start what a browser has
  fetched until somebody says that they want it. The `README.txt` says how.
- Nothing is signed by the project. GitHub shows the SHA-256 of every file, and the log of the run has the same
  numbers. Whoever takes over the repository could publish something else. (GitHub can make releases
  unchangeable. That is a setting of the owner.)
- The programs are made with the compiler that GitHub's machines have on that day, and the log says which. They are
  not the same byte for byte as those of another machine.
- On Linux a program needs a system that is not much older than the one it was made on. The `README.txt` says which
  version of glibc: made on Ubuntu 24.04 it is 2.35, which Ubuntu 22.04 and Debian 12 have.
