# The first start on a real phone

Two phones have run Atlas so far, and [what they said](PHONES.md#what-the-first-phone-said) has changed the program. So whatever happens is news, and
the log is worth having even if nothing is seen.

**Only want to look at it?** A [release](https://github.com/atlas-maps-app/atlas-engine/releases) has three packages for phones. The one for you ends in
`-android-arm64.apk`. Fetch it with the phone's browser and tap it. Android asks whether the browser may install programs: allow that, install, and take
it back afterwards. (A Samsung may refuse as long as its **Auto Blocker** is on: Settings, Security and privacy. Switch it on again afterwards.)

- The one that ends in `-internet.apk` is the same program with one right more, to go online. It [asks nobody for anything](parts/ask.md) until somebody
  has turned that on in it.
- The one that ends in `-debug.apk` is Atlas Debug, for whoever wants to find out what goes wrong. It is a program of its own beside the other one.

**An older Atlas is there already?** From 0.2.0 on a newer one simply goes over it, and it goes on where you were. But 0.1.0, and one that you have built
yourself, have to be removed first, as any other app: their key is another one, and the phone refuses to put a new one in their place.

All that follows is for whoever wants to help, and holds for the first two.

**No cable at hand?** Then take the third one, [Atlas Debug](parts/debug.md#how-to-get-one): the phone's browser can fetch it, and it can be on
the phone beside another one. Steps 2 to 4 are the same with it. In the place of step 5 tap the button in the upper left corner, DO, and "measure it".
When Atlas is back where it was, tap DO again and "share the log". That one file has all of it but the picture, and is in the folder Download/Atlas as
well. Whatever looks wrong on the way can be marked there at once: the log has all numbers of that moment then. (One phone has run this one so far.)

**Which phone?** One with Android 10 or later that is not older than about 2021. Best is a GPU called Mali-G57 or later, or Adreno 660 or
later. A phone with a "PowerVR" should not be the first one: other programs have had to give up on those.

**On the computer:** the package, a terminal, and `adb`, the program that talks to the phone. That is a part of Android's
[platform tools](https://developer.android.com/tools/releases/platform-tools), which come with Android Studio, too. The package is called
`atlas.apk` here, and `atlas-0.2.0-android-arm64.apk` or the like in a [release](https://github.com/atlas-maps-app/atlas-engine/releases). The commands
below are for a Mac or for Linux, and are typed in the folder in which it is.

**Once, on the phone:**

1. Settings, About phone (on a Samsung also "Software information"): tap "Build number" seven times. That unlocks the "Developer options".
2. In the Developer options (at the end of the settings, or under System) switch on **USB debugging**.
   - Samsung: if that switch is grey, first Settings, Security and privacy, **Auto Blocker** off. Switch it on again when all is done.
   - Xiaomi, Redmi, POCO: also switch on **Install via USB**, just below.
3. Plug the phone into the computer and say yes to the question on its screen. Battery saver off, and leave it unlocked.

**Can it work at all?** This only asks, and changes nothing:

```sh
adb shell "getprop ro.product.model; getprop ro.build.version.release; getprop ro.product.cpu.abilist; pm list features | grep vulkan"
```

It should show the phone's name, 10 or more, a line with `arm64-v8a` in it, and `android.hardware.vulkan.version=` with 4198400 or more. If one of
these is missing, Atlas cannot run on that phone, and another one is needed. (`no devices`: another cable, or another USB port.
`unauthorized`: the question on the phone's screen still waits for a yes.)

**1. Onto the phone:** `adb install -r atlas.apk` (with the name that yours has). It says `Success`. The program asks for no rights and
sends nothing (the one with internet: see above). Away again: `adb uninstall io.github.atlas_maps_app.atlas`. That is needed, too, if it says
`INSTALL_FAILED_UPDATE_INCOMPATIBLE`: an older one is there with another key.

**2. Start it:** tap "Atlas" among the programs. Its icon is an A over the globe. **Leave it alone for the first ten seconds:** the phone has to
prepare a few things, and if it is called away meanwhile it may ask whether to close Atlas.

**3. What should come, in this order:**

- for a moment an empty screen, then the Earth with Africa in the middle, lit as it is right now, with a few names on it;
- within a few seconds light and shadow on its mountains (in release 0.1.0 the picture also gets a little better when nothing moves);
- one finger pulls the globe along, and it turns on for a while when let go; two fingers part and it comes closer, down to coasts,
  rivers and towns; two fingers going around each other turn it, going up together they tilt it;
- hold the phone sideways: the picture stands upright at once, and nothing is stretched;
- go to the home screen and come back: the same place as before.

**4. What would be wrong:** it closes by itself; it stays black; land, names or stars are missing; stripes, blocks or wrong colours; the
picture lies on its side; it stands still for a moment whenever something new comes into view. A photo or one sentence is enough.

**5. The numbers.** Copy all of this at once. Atlas flies by itself, measures and closes: a minute on a quick phone, about two on a slow one. Do not
touch the phone meanwhile. It is over when the terminal waits for the next command.

```sh
adb shell cmd gpu vkjson > gpu.json
T=$(adb shell "date '+%m-%d %H:%M:%S.000'")
adb logcat -T "$T" -s atlas vulkan linker libc DEBUG AndroidRuntime ActivityManager:E Adreno-GSL AdrenoVK-0 Adreno IMGSRV mali > atlas.log & L=$!
sleep 1; adb shell "setprop debug.atlas ' --measure'; am start -S -W -n io.github.atlas_maps_app.atlas/android.app.NativeActivity" | tee start.log
sleep 8; adb exec-out screencap -p > atlas.png
for i in $(seq 300); do sleep 1; grep -qE "the program has ended|Fatal signal|FATAL EXCEPTION|ANR in" atlas.log && break; done
sleep 3; kill $L; adb shell "setprop debug.atlas ''"
```

(If that was stopped in the middle, run its last line once more, or Atlas goes on measuring at every start.)

**What to send back**, from the same folder: `atlas.log`, `start.log`, `gpu.json` and `atlas.png`. They say which phone, GPU and driver it is, how
long the first picture took, what a picture costs with every part and without, and if it did not work, over what it stopped.
(The package of release 0.1.0 is older than this page, and says less.)
`atlas.png` is a picture of the whole screen eight seconds after the start, and `atlas.log` may also name other programs that crashed: look at
both before they go to anybody.

**Only two minutes?** The switches, step 1 and step 5, and look at the phone while it flies. That answers three questions that only two phones
have been asked yet, and with an older version: does it start, does the picture look right, and what does it cost on a real GPU.

**The package with internet** raises one question more, for no phone has asked anybody yet. Put it on the
phone in the same way, over the other one or without it. In the upper left corner is a small button that says `Kp 3.0 usual`. Tap it, and a page opens in its
place. Read that, and tap TURN ON at its lower end. TURN OFF stands there now, and within half a minute the page should say how strong the lights are,
from when to when that is, and who has measured it. Tap the × in its corner: the small button is there again, and it is blue now and says
`Kp 2.7 now` or another number. If it says `no news`, tap it, for the page says why in one sentence: a photo of that is all that is needed. Then close
Atlas and start it again: it should still be on. One tap on TURN OFF on the page, and nobody is asked any more.
