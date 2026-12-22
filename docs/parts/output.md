# Output transform and HDR

Scene values are scene-linear BT.709; 1.0 is a white Lambertian surface lit
head-on by the sun in space (sun illuminance = π).

| mode | format | encoding |
|------|--------|----------|
| `LinearHdr` | RGBA16F | none |
| `SdrSrgb` | RGBA8 UNORM | Narkowicz ACES fit, then the sRGB OETF |
| `Hdr10Pq` | A2B10G10R10 | BT.709 -> BT.2020, 1.0 = 203 cd/m² (BT.2408), SMPTE ST 2084 |

Tests compare the encoded targets with the transforms recomputed on the CPU
from the linear target: within 1.5 code values in both 8 and 10 bit. The CPU
copy of the tone curve is itself pinned to exact fractions of the published
fit (`e2e_sdr_transform_is_pinned_to_published_numbers`), and its BT.2020 matrix
to the one that follows from the primaries and white point of the two
standards (`e2e_bt2020_matrix_follows_from_the_published_primaries`), so the
same slip in both copies cannot pass.
`atlas --output hdr10 --out x.png` writes a 16-bit PNG with a `cICP` chunk
(BT.2020 / PQ) that HDR-aware viewers show as HDR.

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
- The SDR path has no dithering: gradients in the atmosphere can band in
  8 bit.
- 10-bit and float targets cost bandwidth on mobile; `B10G11R11` and
  dithered 8-bit paths should be measured before choosing defaults per
  device tier.
