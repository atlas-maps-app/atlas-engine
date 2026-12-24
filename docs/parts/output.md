# Output transform and HDR

Scene values are scene-linear BT.709; 1.0 is a white Lambertian surface lit
head-on by the sun in space (sun illuminance = π).

| mode | format | encoding |
|------|--------|----------|
| `LinearHdr` | RGBA16F | none |
| `SdrSrgb` | RGBA8 UNORM | Narkowicz ACES fit, then the sRGB OETF |
| `SdrSrgb10` | A2B10G10R10 | the same |
| `Hdr10Pq` | A2B10G10R10 | BT.709 -> BT.2020, 1.0 = 203 cd/m² (BT.2408), SMPTE ST 2084 |

In all of them the light ends at 65 504, the largest number a half float holds, and
at the most each output can show. Without that, one instruction, an extreme exposure
fills a float target with infinities and with what is no number, and pixels in the
brightest light can turn black.

What covers only part of a pixel and is far brighter than the output can show is mixed
in between the two halves of the encoding: after the light has been brought to what
the output can show, and before the sRGB or PQ curve. That is how the edge of the
[sun](sun.md#how-it-is-drawn) is drawn.

[Names](names.md) are the only thing that comes after the encoding. They go over the picture as it
is stored, by the GPU's blending, and have their colours in the values of each output: white is 1.0,
or 0.58 in HDR10, which is 203 cd/m².

Tests compare the encoded targets with the transforms recomputed on the CPU
from the linear target: within 1.5 code values in 8 bits and in both of 10. The CPU
copy of the tone curve is itself pinned to exact fractions of the published
fit (`e2e_sdr_transform_is_pinned_to_published_numbers`), and its BT.2020 matrix
to the one that follows from the primaries and white point of the two
standards (`e2e_bt2020_matrix_follows_from_the_published_primaries`), so the
same slip in both copies cannot pass.
`atlas --output hdr10 --out x.png` writes a 16-bit PNG with a `cICP` chunk
(BT.2020 / PQ) that HDR-aware viewers show as HDR, and `--output sdr10` one of 16
bits in sRGB.

Colours outside of BT.709, such as the red line of an [aurora](aurora.md), have a
channel below zero. Linear and HDR10 outputs get all of it, SDR takes it for none.

## Dithering

256 or 1024 steps are too few for a slow gradient, a clear sky or the globe
from near: it breaks up into bands. With `Features::DITHER` every pixel is moved
up or down by less than half a step before it is rounded, in a fixed pattern
over the screen ("interleaved gradient noise", Jimenez 2014). Of a few
neighbours as many then show the upper step as the value is on its way there.
The program does this unless told otherwise (`--no-dither`).

Off from the exact value, root mean square, in steps of the output
(`tests/e2e/tests/dither.rs`: the globe, a blue sky, the sky before dawn, at the
pixel size of a screen 1200 pixels high):

| | without | with |
|---|---|---|
| 8 x 8 pixels together, SDR | 0.20 to 0.28 | 0.018 |
| 8 x 8 pixels together, SDR in 10 bits | 0.18 to 0.22 | 0.019 to 0.021 |
| 8 x 8 pixels together, HDR10 | 0.18 to 0.26 | 0.017 to 0.020 |
| single pixels, in luminance | 0.21 to 0.25 | 0.25 |

So areas are 9 to 16 times as exact, as if the output had three to four bits
more, and single pixels hardly less than before. Three choices make it so, each
measured on a gradient of one step in 40 pixels:

- **One step wide, not two.** What falls exactly on a step stays there. With
  the usual two, 12% of the pixels of black space would light up.
- **Green against red and blue.** Alike in all three, the grain would be 0.41
  steps of luminance instead of 0.25.
- **This pattern, not random numbers,** which leave 8 x 8 pixels three times as
  far off.

It costs 11 instructions, no texture and no memory. On the CPU driver a frame
takes as long as before (within 3%). Linear light in a float target has steps
enough: there the part changes neither the picture nor the program. HDR10 is
dithered in steps of 10 bits also where the surface takes it in a float format
(Apple), because 10 bits are what goes to the display.

The program must know how many steps the target has. At first it did not: SDR on a
surface of 10 bits was dithered in steps of 8, four times too coarse, and black was
not black (review of the GPU programs, finding 4). Since then 10 bits are an output
of their own, which the engine reports whenever the surface has them.

## Known flaws

- **HDR has not been seen on a display.** The encodings are verified
  numerically on offscreen targets. The swapchain path chooses an HDR10 or
  scRGB surface when one is offered (`docs/parts/present.md`), but the only
  surface available here offers neither. No HDR metadata is sent.
- **Dolby Vision cannot be produced from a Vulkan surface** on Android, macOS
  or iOS: it is a path of the platforms' video players. HDR10 is what an
  application can deliver, and a Dolby Vision display shows it as HDR10
  (`docs/DRIVERS.md`, with sources).
- HDR10 highlights are not tone-mapped to the display's peak luminance yet
  (values up to 10 000 cd/m² are encoded as-is).
- Mobile GPUs compress their targets, and grain compresses worse than bands.
  How much bandwidth dithering costs there has not been measured. Even areas,
  such as black space, are not touched.
- The pattern stands still while the picture moves under it. It has been judged
  by numbers, not by eyes on a display.
- **8 bits are the default for SDR**, also where 10 are offered. What a display of 8
  bits makes of a picture of 10 is up to the system: if it cuts off the last two,
  the bands are back, and a picture dithered to 8 bits is the better one. That needs
  a look at real displays.
- Float targets cost twice the bandwidth on mobile; `B10G11R11` should be measured
  before choosing defaults per device tier.
