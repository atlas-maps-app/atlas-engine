# The debug package (`atlas_window::debug`)

Until now a log came from a phone only with a cable, `adb` and eight commands ([the first start](../FIRST_START.md)). A
debug package is to do it with a finger: another program beside the one for everybody, with a panel over the picture, a
log that is kept, and a way to hand it on. **This is the beginning of it: there is no such package yet, and no phone has
run any of this.**

## Off means absent

All of it is behind cargo features, and nothing for everybody enables them:

| | |
|---|---|
| `atlas_android/debug` | the library for the debug package. It is `atlas_app/debug` |
| `atlas_app/debug` | the panel, with what the next two have for it |
| `atlas_window/debug` | the log: what this page is about |
| `atlas_engine/panel` | what draws the panel |

Cargo unites the features of all that it builds in one call. So no package asks for one of these, not even for its tests
(`e2e_what_only_the_debug_package_has_is_asked_for_by_name`): the tests of the debug package are in files of their own,
`tests/debug*.rs`, which cargo leaves out without the feature. `xtask tests` and `xtask ci` build and run them in a second
call, and clippy looks at both programs, here and for Android.

```sh
cargo test -p atlas_window --features debug --test debug
```

## The last lines

`debug::lines` hands over the last lines of the log, each with its number, and `debug::newest` says the number of the
newest: a panel looks there before each picture and draws anew only if it is another one. They are those that go to the
system's log, whoever writes them, word for word. One kind is left out: while something moves the program says twice a
second where the camera is and how quick the pictures are. The panel shows the same, and after two minutes there would be
nothing else.

The newest 200 are there, or fewer if these are more than 32 KB. The memory for them, 35 KB, is asked for once. A line that
comes and a panel that reads ask for none. A reader has a copy of each line and holds no lock while it does something with
it, so it may write to the log itself.

`debug::crash` writes where nothing is, as a mistake in a driver would. It is there to see what a log says after a crash.

## Known flaws

- `Window::export` says "not yet", and `Window::heat` nothing.
- The lines are gone with the process: after a crash there are none.
