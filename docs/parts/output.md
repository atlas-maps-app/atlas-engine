# Output transform and HDR

Scene values are scene-linear BT.709; 1.0 is a white Lambertian surface lit
head-on by the sun in space (sun illuminance = π).

| mode | format | encoding |
|------|--------|----------|
| `LinearHdr` | RGBA16F | none |
| `SdrSrgb` | RGBA8 UNORM | Narkowicz ACES fit, then the sRGB OETF |
| `Hdr10Pq` | A2B10G10R10 | BT.709 -> BT.2020, 1.0 = 203 cd/m² (BT.2408), SMPTE ST 2084 |

Tests compare the encoded targets with the transforms recomputed on the CPU
from the linear target: within 1.5 code values in both 8 and 10 bit.
`atlas --output hdr10 --out x.png` writes a 16-bit PNG with a `cICP` chunk
(BT.2020 / PQ) that HDR-aware viewers show as HDR.

## Known flaws

- **No display yet.** HDR10 is verified numerically on an off-screen target.
  Presenting it needs the swapchain path with
  `VK_COLOR_SPACE_HDR10_ST2084_EXT` and HDR metadata (roadmap increment 2).
- **Dolby Vision** is a licensed format negotiated by the platform's video
  and display stack, not a Vulkan surface format. The realistic path is
  HDR10 (PQ) output, which Dolby Vision displays accept; this needs
  confirming per platform when the swapchain path exists.
- HDR10 highlights are not tone-mapped to the display's peak luminance yet
  (values up to 10 000 cd/m² are encoded as-is).
- The SDR path has no dithering: gradients in the atmosphere can band in
  8 bit.
- 10-bit and float targets cost bandwidth on mobile; `B10G11R11` and
  dithered 8-bit paths should be measured before choosing defaults per
  device tier.
