# Geodesy and Sun (`atlas_geo`)

WGS84 constants, geodetic <-> ECEF, surface normal, ENU basis, a numerically
stable ray/ellipsoid intersection, and a low-precision solar ephemeris
(Astronomical Almanac formulas) giving the Sun's direction in ECEF.

## Known flaws

- `ecef_to_geodetic` is a fixed-point iteration that is not valid within
  ~50 km of the Earth's centre. Going "to the core" needs a robust closed
  form (e.g. Vermeille 2011).
- Sun direction is accurate to ~0.01° (1950-2050): no nutation, aberration
  or polar motion, and it uses UTC as UT1. The terminator is placed to about
  a kilometre, on the ground and in the air; in the air a quality tier
  resolves the shadow's edge only to its view step
  (`docs/parts/atmosphere.md`).
- Heights are ellipsoidal. No geoid (EGM2008) yet, so "sea level" is not
  available.
- No Moon, planets or stars yet (planned port of the stardroid catalogue).
