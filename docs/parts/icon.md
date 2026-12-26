# The icon (`xtask/src/icon.rs`)

![The icon: an A out of two meridians and a parallel over the globe](../images/icon.png)

An A over the globe: two meridians are its legs, and a parallel is its bar. The bar is green, and in
[the debug package](debug.md) it is orange, so that nobody takes one program for the other.

```sh
cargo run -p xtask -- icon --out FOLDER             # icon.png and icon-debug.png, 256 pixels wide
cargo run -p xtask -- icon --out FOLDER --size 24   # from 1 to 2048
```

**It is drawn once**, in [`drawing.rs`](../../xtask/src/icon/drawing.rs), as seven shapes and not as pixels: areas and lines, each
in one colour. Everything else is made of that file. What is not the same in the two icons is an entry of a list there (`LOOKS`), and
another colour would be one more entry.

- **The A is geometry.** Meridians and parallels are circles, and circles on a ball that is seen from far away are parts of
  ellipses. So the legs are the meridians 34 degrees to both sides of the middle, the bar is the parallel of 14 degrees
  north, and a test holds them against places turned on a ball.
- **The land is that of the Earth**: Natural Earth's coarsest one (1:110 million, public domain), seen from above 30 degrees north
  and 14 degrees east, with 130 corners. A grid of 118,276 places was asked in its own polygons: 95.6 % of them are right, and the
  others are near a coast that was made simpler.
- **It is flat.** The night is one dark shape on the right side of the globe, through which one sees land and water.
- **It can be read in small pictures.** At 24 pixels the legs are 1.9 pixels wide and the bar 1.7. How much lighter they are there and at 48
  than what is beside them, by the rule for web pages ([WCAG 2.2,
  1.4.11](https://www.w3.org/TR/WCAG22/#non-text-contrast), which wants 3 for what has to be made out): the legs 3.5 times or more,
  the green bar 2.2 times, and the orange one 1.8 times.
- **What matters lies in the middle.** Android shows 72 of the 108 at most, in a shape that each phone chooses, and promises to show
  [a circle of 66](https://developer.android.com/develop/ui/views/launch/icon_design_adaptive). The ring around the globe is 60 wide.

**How it becomes pixels** ([`fill.rs`](../../xtask/src/icon/fill.rs)): each pixel is asked at 64 places, or at 256 up to a width of
256. What can be seen through mixes the numbers that colours are written with, as Android and browsers do it. The places of a pixel are
mixed as light is: half white and half black is written as 188, and not as 128. **The PNG files** are written by
[`png.rs`](../../xtask/src/icon/png.rs), which packs what is of one colour. Nothing of all this is in the engine or in the programs
that ship.

In the package for Android it is [shapes as well](android.md#the-icon).

## On a Mac

An [application bundle](../DRIVERS.md#kosmickrisp-the-intended-driver-on-apple-silicon) has the icon in one file, `Atlas.icns`, with
seven pictures from 16 to 1,024 pixels wide. There a program brings its shape along: a square of 824 in a picture of 1,024 with round
corners, and nothing around it.

`iconutil`, a program of macOS, makes the file out of our pictures and packs them better than we do: 190,266 bytes, and at most
250,000. The same drawing makes the same file each time; another macOS may pack it otherwise. Three more sizes, which are the same
pictures for displays with twice as many pixels, would make it 258,647. Where there is no `iconutil`, `xtask bundle` says so and
touches nothing: one without an icon would look finished, and only whoever gets it would see what is missing.

macOS 27.2.1 shows it as it is, without a grey tile around it. That was asked once by hand, and no test asks it.

## Known flaws

- The bar stays below the 3 that the rule for web pages asks for, in both icons: what makes the A readable at 24 pixels is its legs.
- The A is on a globe that is seen from 24 degrees north, and the land as from 30. So the bar is not where the parallel of
  14 degrees is on that land.
- A picture of 16 pixels is the same drawing made small, and not one of its own. The legs are thinner than two pixels there.
- The PNG files are larger than they have to be: 30,742 bytes at 256 pixels, and 145,225 at 1,024. What packs them knows nothing but runs
  of one byte.
- [Releases](../RELEASES.md) have no bundle for Macs in them, only the program. So it has no icon there.
- Where a phone gives every icon the colour of the wallpaper, both programs look the same but for their names.
