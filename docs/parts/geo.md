# Geodesy and Sun (`atlas_geo`)

WGS84 constants, geodetic <-> ECEF, surface normal, ENU basis, a numerically
stable ray/ellipsoid intersection, and a low-precision solar ephemeris
(Astronomical Almanac formulas) giving the Sun's direction in ECEF.

**Places and areas** are how map data is held in memory, whatever format it came
from. A `Place` is a latitude and a longitude in whole steps of 1e-7 degrees, 8
bytes: 11 mm apart at most, the resolution of OpenStreetMap; rounding moves
nothing by more than 8 mm. `Areas` are rings of places, all in one list, with
where each ring and each area ends. That rings have three places or more and do
not repeat any is checked when `Areas` are made, whoever makes them.

## What the tests prove about the Sun

`crates/atlas_geo/tests/sun.rs`, at 9872 moments, every 3.7 days from 1950 to
2050. The expectation is a truncated VSOP87 series with nutation and
aberration (Meeus, *Astronomical Algorithms*, chapter 25), itself held to two
published worked examples (Meeus 25.b; NREL/TP-560-34302, table A5.1) to
0.0003°.

| quantity | largest error | rms | allowed |
|----------|---------------|-----|---------|
| right ascension | 0.0138° | | 0.015° |
| declination | 0.0054° | | 0.006° |
| direction over the ground | 0.0139° | 0.0047° | 0.015° |
| sidereal time against the IAU 1982 definition | 0.023 s (0.0001°) | | 0.03 s |

Sidereal time also reproduces Meeus' examples 12.a and 12.b within 0.002 s.
The slips these tests must notice are in `tests/mutants/geo_*.mutant`.

## Known flaws

- `ecef_to_geodetic` is a fixed-point iteration that is not valid within
  ~50 km of the Earth's centre. Going "to the core" needs a robust closed
  form (e.g. Vermeille 2011).
- Sun direction is accurate to 0.014° (1950-2050), slightly worse than the
  0.01° the Almanac gives for these formulas, which is exceeded 2% of the
  time: no nutation, no pull of the planets and the Moon on the Earth,
  aberration only as a constant. It also takes UTC for UT1 (up to 0.9 s, or
  0.004°, not in the numbers above) and ignores polar motion. The terminator
  is up to 1.6 km off, typically half a kilometre, on the ground and in the
  air; in the air a quality tier resolves the shadow's edge only to its view
  step (`docs/parts/atmosphere.md`).
- Between two places an outline is straight in latitude and longitude, as in the
  files it comes from. Over long distances that is neither the shortest way nor a
  constant heading on every map.
- Heights are ellipsoidal. No geoid (EGM2008) yet, so "sea level" is not
  available.
- No Moon, planets or stars yet (planned port of the stardroid catalogue).
