#!/usr/bin/env python3
"""Works out places on the planes of surveys with 50 digits, for tests/planes.rs. Prints what planes.txt has.

Nothing here is taken from the assembler. For Switzerland it goes the way of swisstopo's document "Formulas and constants for the
calculation of the Swiss conformal cylindrical projection" (chapters 1.4, 2.1, 2.2, 3.2), for the Arctic that of EPSG guidance note 7-2 (polar
stereographic, variant B), step by step in the form in which these write them. Sines and arcs are series.

  python3 -I ask_planes.py > planes.txt
"""

from decimal import Decimal as D, getcontext

getcontext().prec = 60
LITTLE = D(10) ** -55


def atan(x):
    if abs(x) > 1:
        return (PI / 2 if x > 0 else -PI / 2) - atan(1 / x)
    halved = 0
    while abs(x) > D("0.01"):
        x, halved = x / (1 + (1 + x * x).sqrt()), halved + 1
    total, power, n = D(0), x, 1
    while abs(power) > LITTLE:
        total, power, n = total + power / n, -power * x * x, n + 2
    return total * 2**halved


PI = D(1)  # (for the next line, which does not need it)
PI = 4 * (4 * atan(D(1) / 5) - atan(D(1) / 239))


def sincos(x):
    x = x % (2 * PI)
    out = []
    for term, n in ((x, 1), (D(1), 0)):
        total = D(0)
        while abs(term) > LITTLE:
            total, term, n = total + term, -term * x * x / ((n + 1) * (n + 2)), n + 2
        out.append(total)
    return out


def tan(x):
    sin, cos = sincos(x)
    return sin / cos


def asin(x):
    return atan(x / (1 - x * x).sqrt())


def atan2(y, x):
    return atan(y / x) if x > 0 else atan(y / x) + (PI if y >= 0 else -PI) if x else (PI / 2 if y > 0 else -PI / 2)


def rad(degrees):
    return D(degrees) * PI / 180


A, F = D(6378137), 1 / D("298.257223563")
E2 = F * (2 - F)
BESSEL, B2 = D("6377397.155"), D("0.006674372230614")


def swiss(lat, lon, height):
    (s, c), (so, co) = sincos(rad(lat)), sincos(rad(lon))
    n = A / (1 - E2 * s * s).sqrt()
    x, y, z = (n + D(height)) * c * co, (n + D(height)) * c * so, (n * (1 - E2) + D(height)) * s
    x, y, z = x - D("674.374"), y - D("15.056"), z - D("405.346")
    out, lon = (x * x + y * y).sqrt(), atan2(y, x)
    lat = atan(z / out)
    for _ in range(40):
        s, _c = sincos(lat)
        lat = atan((z + BESSEL / (1 - B2 * s * s).sqrt() * B2 * s) / out)
    e = B2.sqrt()
    lat0, lon0 = rad(46 + D(57) / 60 + D("8.66") / 3600), rad(7 + D(26) / 60 + D("22.5") / 3600)
    s0, c0 = sincos(lat0)
    radius = BESSEL * (1 - B2).sqrt() / (1 - B2 * s0 * s0)
    alpha = (1 + B2 / (1 - B2) * c0**4).sqrt()
    b0 = asin(s0 / alpha)
    k = tan(PI / 4 + b0 / 2).ln() - alpha * tan(PI / 4 + lat0 / 2).ln() + alpha * e / 2 * ((1 + e * s0) / (1 - e * s0)).ln()
    s, _c = sincos(lat)
    big = alpha * tan(PI / 4 + lat / 2).ln() - alpha * e / 2 * ((1 + e * s) / (1 - e * s)).ln() + k
    b, l = 2 * (atan(big.exp()) - PI / 4), alpha * (lon - lon0)
    (sb, cb), (sl, cl), (sb0, cb0) = sincos(b), sincos(l), sincos(b0)
    along, up = atan(sl / (sb0 * sb / cb + cb0 * cl)), cb0 * sb - sb0 * cb * cl
    return D(2600000) + radius * along, D(1200000) + radius / 2 * ((1 + up) / (1 - up)).ln()


def arctic(lat, lon, _height):
    e = E2.sqrt()

    def t(lat):
        s, _c = sincos(lat)
        return tan(PI / 4 - lat / 2) * ((1 + e * s) / (1 - e * s)) ** (e / 2)

    s, c = sincos(rad(70))
    k0 = c / (1 - E2 * s * s).sqrt() * ((1 + e) ** (1 + e) * (1 - e) ** (1 - e)).sqrt() / (2 * t(rad(70)))
    rho = 2 * A * k0 * t(rad(lat)) / ((1 + e) ** (1 + e) * (1 - e) ** (1 - e)).sqrt()
    s, c = sincos(rad(lon) + rad(45))
    return rho * s, -rho * c


print("# Of ask_planes.py: the plane, latitude, longitude and height on WGS84, and where that is, in metres")
for name, plane, places in (
    ("2056", swiss, ["45.9764 7.6586 4530", "46.02 7.748 1660", "45.82 5.96 400", "47.81 10.49 700", "46.5 6.0 0", "46.95 7.44 600", "45.83 9.02 9000"]),
    ("3413", arctic, ["67.9 13.1 30", "68.35 14.6 1000", "89.99999 100 0", "85 179.5 0", "80 -179.5 0", "70 -45 0", "60 135 100", "61.25 -135.5 0"]),
):
    for place in places:
        print(name, place, *(f"{number:.9f}" for number in plane(*place.split())))
