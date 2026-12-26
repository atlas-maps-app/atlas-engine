# The icon (`xtask/src/icon.rs`)

![The icon: an A out of two meridians and a parallel over the globe](../images/icon.png)

An A over the globe: two meridians are its legs, and a parallel is its bar. The bar is blue, and in
[the debug package](debug.md) it is orange, so that nobody takes one program for the other.

```sh
cargo run -p xtask -- icon --out FOLDER             # icon.png and icon-debug.png, 256 pixels wide
cargo run -p xtask -- icon --out FOLDER --size 24   # from 1 to 2048
```

**It is drawn once**, in [`drawing.rs`](../../xtask/src/icon/drawing.rs), as sixteen shapes and not as pixels: areas and lines, each
with a colour, or with a paint that goes from one colour to another. Everything else is made of that file. What is not the same in the
two icons is an entry of a list there (`LOOKS`), and another colour would be one more entry.

- **The A is geometry.** Meridians and parallels are circles, and circles on a ball that is seen from far away are parts of
  ellipses. So the legs are the meridians 32.4 degrees to both sides of the middle, the bar is the parallel of 16.5 degrees
  north, and a test holds them against places turned on a ball.
- **The land is that of the Earth**: Natural Earth's coarsest one (1:110 million, public domain), seen from above 30 degrees north
  and 14 degrees east, with 130 corners. A grid of 118,276 places was asked in its own polygons: 95.6 % of them are right, and the
  others are near a coast that was made simpler.
- **Depth comes from light**: on the globe from the upper left, in a thin glow around it, and in the shadows of the legs and of the
  bar. A soft shadow is the same line four times, each one narrower, in a colour that hides little: Android has nothing softer for
  such drawings.
- **It is made for small pictures.** At 24 pixels the legs and the bar are two pixels wide, and lie on whole ones as well as bows
  can. How much lighter they are there than what is beside them, by the rule for web pages ([WCAG 2.2,
  1.4.11](https://www.w3.org/TR/WCAG22/#non-text-contrast), which wants 3 for what has to be made out): the legs 3.3 times or more, the
  blue bar 1.4 times, and the orange one 1.9 times.
- **What matters lies in the middle.** Android shows 72 of the 108 at most, in a shape that each phone chooses, and promises to show
  [a circle of 66](https://developer.android.com/develop/ui/views/launch/icon_design_adaptive). The ring around the globe is 60 wide.
  Of the glow the last faint bit is outside of the 66.

**How it becomes pixels** ([`fill.rs`](../../xtask/src/icon/fill.rs)): each pixel is asked at 64 places, or at 256 up to a width of
256. What can be seen through mixes the numbers that colours are written with, as Android and browsers do it. The places of a pixel are
mixed as light is: half white and half black is written as 188, and not as 128. **The PNG files** are written by
[`png.rs`](../../xtask/src/icon/png.rs), which packs what is of one colour. Nothing of all this is in the engine or in the programs
that ship.

In the package for Android it is [shapes as well](android.md#the-icon).

## Known flaws

- The bar is far below the 3 that the rule for web pages asks for, in both icons: what makes the A readable at 24 pixels is its legs.
- The A is on a globe that is seen from 24 degrees north, and the land as from 30. So the bar is not where the parallel of
  16.5 degrees is on that land.
- A picture of 16 pixels is the same drawing made small, and not one of its own. The legs are thinner than two pixels there.
- The PNG files are large: 133,990 bytes at 256 pixels, and 860,324 at 1,024. What packs them knows nothing but runs of one byte, and in a paint
  that goes from one colour to another there are few.
- Where a phone gives every icon the colour of the wallpaper, both programs look the same but for their names.
