# The disc of the sun (inside the globe pass)

The sun itself: a disc of 32 arc minutes where the light comes from, hidden by the
Earth, dimmed and reddened by the air. The part is `Features::SUN` (not one of
`Features::ALL`). The program has it on; `--no-sun` and the key U switch it off.

## Model

| quantity | value | where it comes from |
|----------|-------|---------------------|
| where it stands | `View::sun_dir`, the direction that lights everything else; within 0.015° | [geo.md](geo.md) |
| radius | 0.26645°: 695 700 km at a distance of one astronomical unit, 149 597 870.7 km | the nominal solar radius of the [International Astronomical Union](https://arxiv.org/abs/1605.09788) |
| how bright it is | 46 239 times a white surface in full sun, about 2·10⁹ cd/m² | follows from the two above: what the disc sends is what the Earth is lit by |
| behind the air | that, times what the air lets through along the ray | the integral that the [atmosphere](atmosphere.md) has worked out for the sky there |

A float target holds the whole number, 46 239, at the exposure of the day. SDR and
HDR10 show the most they can.

## How it is drawn

For a ray that misses the Earth, by its angle from the middle of the sun:

1. **How much of the pixel the disc covers** follows from the distance to its edge,
   which is one pixel wide. Away from the middle of a picture a pixel spans a
   smaller angle, and a smaller one still along the line that leads there. Both are
   taken into account, so the edge is as sharp in a corner as in the middle.
2. **It is mixed in behind the output's curve.** The covered part of a pixel shows
   what the output makes of the sun, the rest what it makes of the sky. Mixed in
   before, as light, a hundredth of the sun is as white as all of it: the edge would
   be jagged.
3. **It is never less than a pixel wide**, but fainter instead. So it does not go
   out between two pixels when the picture is small or its angle wide.

The part stays in the GPU program as long as it is on, whether the sun is in the
picture or not ([below](#tried-and-rejected)).

## The eyes

The exposure follows the light as eyes do ([window](window.md#exposure)), and
whoever looks into the sun does not see in the dark. Light that scatters in the eye
lies like a veil over all it sees: 0.1 cd/m² for each lux that comes from a source
10° away (Stiles and Holladay). For the sun that is daylight, in space as well as on
the ground. `atlas_globe::look::light_in_view` adds this to the light of the scene if
the sun is in the picture, as far as the air lets it through. The exposure then rises
all through a sunset. If the sun blinded until it has set, the exposure would leap at
that moment, threefold on a mountain of 3000 m and eightfold 100 km up; now a tenth
of a degree changes it by 1.1 and 1.9 times at most.

Whether it is in the picture is decided without the GPU (`sun_in_sight`): "no" is
certain, "yes" is also said when only its edge might be.

## Budget

- No pass, no draw, no texture, no memory, no byte more per frame: the direction and
  the light of the sun are there already. One more specialization constant.
- 43 instructions, whatever else is on: 120 instead of 77 for the bare globe, 1,032
  instead of 989 with atmosphere, graticule and aurora (`e2e_the_gpu_program_stays_within_its_budget`). A
  pixel of the sky goes through 11 of them if the sun is somewhere else, one of the
  ground through none.

## Measured

Against a circle in the sky, sampled 256 times per pixel in `f64`, in space:

| | off by |
|---|---|
| the share of a pixel it covers, fields of view of 2° to 20° | at most 0.06, 0.006 to 0.016 root mean square |
| the same in the corners of a picture of 100° (1200 x 800) | at most 0.05 |
| all of its light, together | at most 1.2% |
| its middle | at most 0.024 pixels |
| a pixel of its edge as a display shows it, against 64 finer ones | at most 0.06 of white; 0.94 if it is mixed in before the curve |

Its light behind the air, against the reference's own way through it, from noon to a
sunrise seen from orbit, in tiers 0 to 3: off by at most 29.5%, 11.6%, 4.8% and 1.1%.

CPU time per frame in ms on SwiftShader, summed over all cores, 1280 x 720. It says
nothing about a GPU. SwiftShader goes through all the code of the part for every
pixel, without effect, where a GPU jumps over it:

| | without | with |
|---|---:|---:|
| the bare globe | 20 | 22 |
| atmosphere, tier 1: only sky | 54.0 | 57.8 |
| sky and ground | 144.0 | 147.4 |
| only ground | 176.2 | 181.4 |

## Tried and rejected

- **Mixing it in before the output's curve**, as light: see the edge above.
- **Leaving it out of the program while it is out of view**, as an aurora is. The
  sun comes into view whenever somebody turns around, and the first frame with
  another program waits for its compiler: 35 to 130 ms on SwiftShader. Eleven
  instructions per pixel of the sky are the lesser evil.

## Known flaws

- **The disc is the same all over.** The real one gets darker and redder towards its
  edge, to about half at 95% of the radius. Only an exposure of 1/50 000 would show
  it.
- **No refraction.** A real sun that sets stands some 0.6° higher and is flattened by
  a sixth. Here it is round and sets some minutes too early.
- **No glare**, no halo in the lens, no rays. It is a disc.
- Its size is that of the mean distance; over the year the real one changes by 1.7%
  to either side.
- **Where the horizon cuts it, the cut is hard**: each pixel is on one side of the
  horizon or the other, as for the globe itself.
- Where the sun is smaller than a pixel, in the corners of small pictures at 110°, it
  gives up to 1.3 times its light, and up to 2.2 times at 170°.
- In the window the sun moves in steps of 0.01°, between which nothing is drawn. At a
  field of view of 1° on 720 lines that is 7 pixels at once.
- HDR10 is written up to 10 000 cd/m². What a display makes of a sun far beyond its
  own peak has not been seen ([output](output.md#known-flaws)).
