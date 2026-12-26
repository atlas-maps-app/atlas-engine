# Releases

Programs that are ready to start, for whoever does not want to build anything:
[github.com/atlas-maps-app/atlas-engine/releases](https://github.com/atlas-maps-app/atlas-engine/releases).

| file | for | before it is published |
|---|---|---|
| `atlas-VERSION-macos-aarch64.tar.gz` | Macs with Apple silicon | its program has drawn Europe with SwiftShader. Nobody looks at the picture, but it is the one that the program draws in the repository, in thousands of colours |
| `atlas-VERSION-linux-x86_64.tar.gz` | Linux on Intel and AMD | the same, with Mesa's driver for the processor |
| `atlas-VERSION-linux-aarch64.tar.gz` | Linux on ARM | the same |
| `atlas-VERSION-android-arm64.apk` | phones with Android 10 or later. It asks for no permission, so Android opens no connection for it | it is read back, and Android's own tools find nothing wrong. **No test starts it on a phone**, and [two phones](PHONES.md#what-the-first-phone-said) have run an older version of the program ([what to do](FIRST_START.md), step by step) |
| `atlas-VERSION-android-arm64-internet.apk` | the same phones. The same app, but it may go online: it asks [one server one thing](parts/ask.md), and nobody until somebody has turned that on | the same, and that it asks for this one permission and no other |
| `atlas-VERSION-android-arm64-debug.apk` | a phone on which something goes wrong: [Atlas Debug](parts/debug.md), an app of its own beside the other one. It cannot go online either | the same as the first one, without a permission |

An archive has the program, every file that it draws from, the licence, and a `README.txt` that says how to
start it. None has a Vulkan driver in it.

## Is it what was published?

The page of a release shows a SHA-256 beside each file. `shasum -a 256 FILE` on a Mac, and `sha256sum FILE` on Linux,
have to print the same number. Then the file is the one on that page, and whole. The number says nothing about who
made it ([below](#known-flaws)). For every release after 0.1.0 GitHub has also signed which files belong to it and which commit they are made of:
`gh release verify-asset vVERSION FILE` holds a file against that. On a Mac compare it before you tell the system that you want the program: the
`README.txt` in the archive says how.

A package for phones says besides with which key it is signed ([below](#the-key-of-androids-packages)).

A phone that fetches the package by itself asks first whether programs from there may be installed, and may warn that
it does not know who made this one. In more and more countries Google wants to know that
([android](parts/android.md#the-first-run-on-a-phone)).

## Making one

1. A commit raises `version` in `Cargo.toml`, with it `Cargo.lock`, and `versionCode` and `versionName` in
   `xtask/src/apk/manifest.txt`. (0.1.0 has the code 100, and 1.0.0 has 10,000. That ends where one of the last two
   numbers goes beyond 99: 0.1.100 would have the code of 0.2.0, and Android goes by the code.) It says in
   `docs/releases/VERSION.md` what is new and what is known to be wrong. That text is published with the files. For
   phones it points to [the first start](FIRST_START.md), as that page is in this release
   (`blob/vVERSION/docs/FIRST_START.md`; 0.1.0 does not have it yet).
2. When that commit is on `main`, GitHub has [run the tests on Linux](TESTING.md#on-other-machines) there, and `xtask ci` has
   passed on a Mac (only there are the window and the bundle tested, and nobody asks whether you did that), somebody of
   the project starts it by hand: `gh workflow run release.yml`, or "Run workflow" on the page of the workflow.

Everything else does `.github/workflows/release.yml`, in four jobs:

- `ready` refuses every branch but `main`, a version that is there already, one without a text, and a commit of which
  the tests have not passed after it was pushed to `main`.
- `programs` runs `xtask release` on a Mac, on Linux on Intel and on Linux on ARM. That packs the archive, unpacks it
  in another place with the system's own `tar`, looks at every file, and lets the program there draw a picture. It
  has to be the one that the program draws in the repository, to the last bit, and a picture of Europe has more
  than 5,000 colours. (A black one has one. The first release was tried with a view from 3 km up instead of 3,000: a
  green field.)
- `phone` runs `xtask release --phone`, which is [`xtask apk`](parts/android.md) three times: as it is, with `--internet`
  and with `--debug`. It signs the first two with [the key that lasts](#the-key-of-androids-packages).
- `publish` takes the six files by their names, and refuses if there is another one. It asks once more whether the
  version is there, and makes the release, and with it the tag `vVERSION`.

If anything goes wrong nothing is published. We never change a release that is there: what is wrong with it
is mended in the next one. Since 26 December 2026 GitHub holds us to that. The files and the tag of a release that is published from then
on [stay as they are](https://docs.github.com/en/code-security/supply-chain-security/understanding-your-software-supply-chain/immutable-releases),
and no tag that begins with `v` can be moved or deleted, by nobody. (0.1.0 is older: only its tag is held.)

`cargo run -p xtask -- release` makes the archive for your own machine, in `target/release-files`. It needs a
driver, and unlike the tests it looks for none in a Mac's browsers: `ATLAS_VK_LIB` names one. On the same machine, in
the same folder and with the same compiler the same commit gives the same archive, byte for byte: the files are as old
as the commit and belong to nobody. From another folder a Mac's program differs in its UUID, a number that the linker
gives it, and in the signature over that: in 47 bytes when it was tried.

## The key of Android's packages

A phone puts a newer Atlas in the place of an older one only if both are signed with the same key. From 0.2.0 on every release has the same one, in the
package for everybody and in the one with internet. This is the SHA-256 of its certificate, which `apksigner verify --print-certs FILE` prints (a program of
Android's SDK):

    567c18d983fa1754267fbeb25aae2507258fbc782239d22a5a8818b883a62226

- The owner of this repository has made it on a computer of their own: RSA with 4,096 bits, good until 2054. It is in no file here.
- GitHub has it in the settings of this repository, in the environment `release`: the secret `ANDROID_KEY` is the file (PKCS #12, as base64), and
  `ANDROID_KEY_PASSWORD` opens it. GitHub shows them to nobody any more, and `release.yml` hands them to one step. So the owner keeps both as well, and can put
  them there again.
- Only `main` may use that environment. ([GitHub's pages](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/control-deployments)
  name that as a use of an environment without deployments, which this one is. That another branch is turned away has not been tried here.)
- Without that key there is no release: `xtask release --phone` makes nothing then. Nor with another one, for it compares the certificate with this number.
  And when the key is gone again `release.yml` asks Android's own `apksigner` whose the two packages are, and compares that with the number above.
- `xtask release --phone --any-key` makes the three packages for a trial, with a key of the machine it runs on. `xtask ci` does so, too.
- Atlas Debug has [a key of its own](parts/debug.md#the-package), which lies open in this repository. A newer one goes over an older one, whoever
  has made it.
- 0.1.0 had a key that was made for it and is gone. Whoever has that one on a phone has to remove it first.

## What it may do

Every other workflow of this repository may only read. This one has to write, so it is held to more:

- Only `publish` may write anything. It takes a number and a text out of the repository, and starts
  nothing that comes with it or was made out of it.
- What comes from others: Mesa's driver, Rust's library for Android, and two steps of GitHub's own that carry
  files from one machine to the next. Those are named by their hashes, so that nobody can put something else
  in their place.
- It asks whoever starts it for nothing, because that would become part of a command.
- One step is told two secrets, the key of Android's packages and what opens it. The job that this step is in may write nothing, and what
  has been fetched from others for it is Rust's library alone. (GitHub's own step that keeps the packages for the last job comes when the key is gone.) Of all that `xtask` starts there only
  the program that signs is told what opens the key.

`e2e_a_release_is_made_of_what_has_passed_and_written_in_one_place` holds the file to its last word.

## Known flaws

- **Whoever has the key of Android's packages, and what opens it, can make one that a phone takes for a newer Atlas.** Nobody can take that back: Android
  asks nobody whether a key is still good. Whoever can change `main` can use it, too. And if both were lost, there would be no newer Atlas that goes over the one on a phone. (Android has a way
  to go on with another key. The old one is needed for that, and nothing here does it.)
- **Apple does not know the program.** There is no certificate behind it, so macOS refuses to start what a browser has
  fetched until somebody says that they want it. The `README.txt` says how, and what macOS says.
- Nothing else is signed by the project. GitHub shows the SHA-256 of every file, and the log of the run has the same
  numbers, [for 90 days](https://docs.github.com/en/organizations/managing-organization-settings/configuring-the-retention-period-for-github-actions-artifacts-and-logs-in-your-organization)
  and for whoever is signed in there. Whoever takes over the repository could publish something else as a newer version. In
  [the older ones](#making-one) nothing can be replaced, and even when one is deleted its version is used up.
- The programs are made with the compiler that GitHub's machines have on that day, and the log says which, as long as it is there. They are
  not the same byte for byte as those of another machine.
- On Linux a program needs a system that is not much older than the one it was made on. The `README.txt` says which
  version of glibc: made on Ubuntu 24.04 it is 2.35, which Ubuntu 22.04 and Debian 12 have.
