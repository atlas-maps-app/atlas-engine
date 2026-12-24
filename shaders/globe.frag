#version 450
// Globe pass, fragment stage: exact WGS84 ellipsoid by ray casting, optional
// land, optional graticule, optional atmosphere, optional aurora, optional sun,
// optional Moon, optional points of light in the sky, the output transform, and
// optional dithering.
//
// Every optional part is behind a specialization constant. With a part's
// constant off no path in the SPIR-V leads to its code
// (tests/e2e/tests/rules.rs), and `atlas_spirv` cuts it out before the driver
// gets the program (programs.rs). For that a part's `if` is on constants alone:
// `if (F_PART)`, with whatever else it depends on in another `if` inside.
//
// Space: "unit space" = ECEF scaled by S = (1/a, 1/a, 1/b), in which the
// ellipsoid is the unit sphere. Positions in unit space are dimensionless; the
// atmosphere's lengths and heights are in units of the semi-major axis a. A
// direction u in ECEF is S u (normalised) in unit space, and a length t along a
// unit-space unit vector d is t |S^-1 d| in ECEF: the factor lies between b and
// a and belongs to the ray, so view and sun rays each carry their own.

layout(constant_id = 0) const bool F_ATMOSPHERE = true;
layout(constant_id = 1) const bool F_GRATICULE = true;
layout(constant_id = 2) const int VIEW_STEPS = 16;
layout(constant_id = 3) const int SUN_STEPS = 4; // 1: the whole way to the sun in one, by formula
// 0: scene-linear (float target)  1: SDR, sRGB-encoded  2: HDR10, BT.2020 PQ
layout(constant_id = 4) const int OUTPUT_MODE = 0;
layout(constant_id = 5) const bool F_AURORA = true;
layout(constant_id = 6) const int AURORA_STEPS = 24;
layout(constant_id = 7) const bool F_DITHER = true;
layout(constant_id = 8) const bool F_SUN = true;
layout(constant_id = 9) const int OUTPUT_STEPS = 255; // 255 or 1023, for the dithering
layout(constant_id = 10) const bool F_LAND = true; // and what is on it
layout(constant_id = 11) const bool F_ICE = true;
layout(constant_id = 12) const bool F_RIVERS = true;
layout(constant_id = 13) const bool F_BORDERS = true;
layout(constant_id = 14) const bool F_MOON = true;
layout(constant_id = 15) const bool F_POINTS = true;

layout(push_constant, std430) uniform Push {
    vec4 cam_o; // xyz: camera in unit space        w: |o|^2 - 1 (computed in f64)
                // Of a viewer who is far away (w > FAR): the place straight ahead that is
                // nearest to the Earth's centre, and how far ahead that is, plus AHEAD.
    vec4 cam_r; // xyz: right * tan(fov_x / 2)      w: exposure
    vec4 cam_u; // xyz: up * tan(fov_y / 2)         w: angular size of one pixel
    vec4 cam_f; // xyz: forward                     w: Kp and time (see atlas_globe::pack_sky)
    vec4 sun;   // xyz: direction to the sun (ECEF) w: sun illuminance
    // Only with the Moon. xyz: direction to it (ECEF), as long as the sine of its angular
    // radius  w: its radiance where sun and viewer are equally high above its ground
    vec4 moon;
    // The light that it throws on the Earth. xyz: where that comes from (unit space)
    // w: how much of the sun's illuminance it has. If nobody would see it, 0, and it
    // comes from where the sun is: so there is none in the shadow of the Earth.
    vec4 moonlight;
} pc;

// How much of the pixel is land, 0 to 1 (shaders/land.vert). If there is ice in the picture, what
// is land and what is ice, in 255ths: one for each of the pixel's four samples that is land, five
// for each that is ice (shaders/cover.frag). The rest is water.
layout(input_attachment_index = 0, set = 0, binding = 1) uniform subpassInput u_ground;
// How much of it is covered by rivers, and by borders (shaders/line.frag).
layout(input_attachment_index = 1, set = 0, binding = 2) uniform subpassInput u_lines;

// Where the middle of the picture is, in pixels (xy), and how far it is from one to the next if the
// picture goes from -1 to 1 (zw).
layout(location = 0) flat in vec4 v_picture;
// Only with points of light: where in the picture one is, in pixels (xy), how much of its size one of
// these is (z), its light, and its glare (shaders/globe.vert).
layout(location = 1) flat in vec3 v_point;
layout(location = 2) flat in vec4 v_light;
layout(location = 3) flat in vec4 v_glare;
layout(location = 0) out vec4 o_color;

const float PI = 3.14159265358979;
const float WGS84_A = 6378137.0;
const float A_OVER_B = 1.0033640898209764;
const float B_OVER_A = 0.9966471893352525;
const float HALF_E2 = 0.0033471899950706583; // half the first eccentricity squared

// Surface look until real data layers exist (keep in sync with atlas_globe).
const vec3 ALBEDO = vec3(0.020, 0.060, 0.140); // the sea and lakes, and all if there is no land
const vec3 LAND_ALBEDO = vec3(0.130, 0.170, 0.070);
const vec3 ICE_ALBEDO = vec3(0.700, 0.750, 0.800);
const vec3 BORDER_COLOR = vec3(0.900, 0.350, 0.100);
const vec3 GRATICULE_COLOR = vec3(0.90, 0.90, 0.90);
const float GRATICULE_OPACITY = 0.6;
const float GRATICULE_STEP = PI / 18.0; // 10 degrees
const float GRATICULE_MAX_LAT = 1.48352986; // 85 degrees: meridians stop here

// |o|^2 - 1 of a viewer who is far away: from 1.41 radii on, 2 600 km up. There both ways
// to find the globe's edge are about as exact (docs/parts/globe.md).
const float FAR = 1.0;
const float AHEAD = 2.0; // (keep in sync with atlas_globe)

// Atmosphere (Bruneton/Hillaire Earth parameters), lengths in units of a.
const float R_TOP = 1.0 + 100000.0 / WGS84_A;
const float R_TOP2_M1 = R_TOP * R_TOP - 1.0;
const vec3 BETA_R = vec3(5.802e-6, 13.558e-6, 33.1e-6) * WGS84_A; // Rayleigh scattering
const float BETA_M_SCA = 3.996e-6 * WGS84_A;                       // Mie scattering
const float BETA_M_EXT = 4.440e-6 * WGS84_A;                       // Mie extinction
const vec3 BETA_O = vec3(0.650e-6, 1.881e-6, 0.085e-6) * WGS84_A;  // ozone absorption
const float INV_H_R = WGS84_A / 8000.0;
const float INV_H_M = WGS84_A / 1200.0;
const float OZONE_CENTER = 25000.0 / WGS84_A;
const float INV_OZONE_HALF = WGS84_A / 15000.0;
const float MIE_G = 0.8;

// Aurora (docs/parts/aurora.md). Radiance of one kilorayleigh, in linear BT.709
// with 1 = a white surface in full sun. Spectral colours lie outside BT.709,
// hence the negative components. Curtains: the green line of oxygen, 557.7 nm,
// and a fifth of it in the violet band of nitrogen, 427.8 nm, (1.1406e-9,
// -1.0483e-9, 7.8265e-9). Above them the red line of oxygen, 630 nm.
const vec3 KR_CURTAIN = vec3(1.2240e-9, 6.0757e-9, -7.6425e-10) + 0.2 * vec3(1.1406e-9, -1.0483e-9, 7.8265e-9);
const vec3 KR_RED = vec3(6.7625e-9, -5.0694e-10, -7.4000e-11);
const vec3 DIPOLE = vec3(0.047278, -0.152731, 0.987136); // geomagnetic north, 80.8 N 72.8 W (2025)
const vec3 EQUATOR_X = normalize(vec3(DIPOLE.z, 0.0, -DIPOLE.x)); // two directions in the plane of the magnetic
const vec3 EQUATOR_Y = cross(DIPOLE, EQUATOR_X);                  // equator, a quarter of a turn apart
const float KM = 1000.0 / WGS84_A;
const float AURORA_LO = 1.0 + 80.0 * KM;
const float AURORA_HI = 1.0 + 330.0 * KM;
const float AURORA_FOOT = 1.0 + 114.0 * KM; // the curtains are brightest here
const float AURORA_TALL = 300.0; // half of the most that a pixel counts as high, km
const float AURORA_TOP = AURORA_HI + AURORA_TALL * KM; // what passes above this sees none of it

// The disc of the sun, in radians: 695 700 km at a distance of one astronomical
// unit (docs/parts/sun.md).
const float SUN_RADIUS = 4.65047e-3;

// What the full Earth makes of the dark side of the Moon, by illuminance of the sun
// (docs/parts/moon.md).
const float EARTHSHINE = 0.1218 * 1.19e-4 / PI;

// A fixed pattern over the screen, between 0 and 1, that takes every value
// equally often, also among any few neighbours ("interleaved gradient noise",
// Jimenez 2014).
float grain(vec2 pixel) {
    return fract(52.9829189 * fract(dot(pixel, vec2(0.06711056, 0.00583715))));
}

// The angle around the middle at which (x, y) is, from -PI to PI, as exact as 32 bits
// can hold it: to 3e-7. (Of atan and asin Vulkan asks no more than 4096 times the error
// of a rounding, and drivers make use of that. With Mesa's, lines of the graticule were
// up to 21 m beside their places, and the aurora 1.4 km. This adds, multiplies and divides,
// which all GPUs do well. And it chooses with `mix`: of `?:` the compiler makes branches,
// and there is a loop around this where the aurora is.)
float angle(float y, float x) {
    vec2 a = abs(vec2(x, y));
    float q = min(a.x, a.y) / max(max(a.x, a.y), 1e-30);
    float z = q * q;
    float t = q * (0.999999344 + z * (-0.333298594 + z * (0.199465662 + z * (-0.139086306
        + z * (0.0964220017 + z * (-0.055912368 + z * (0.0218629874 - z * 0.00405457569)))))));
    t = mix(t, 0.5 * PI - t, a.y > a.x);
    t = mix(t, PI - t, x < 0.0);
    return mix(t, -t, y < 0.0);
}

// Relative density of (Rayleigh, Mie, ozone) at altitude h.
vec3 density(float h) {
    return vec3(exp(-h * INV_H_R), exp(-h * INV_H_M), max(0.0, 1.0 - abs(h - OZONE_CENTER) * INV_OZONE_HALF));
}

// Height above the ellipsoid of a unit-space point, in units of a. |p| - 1 is
// stretched by up to a/b towards the poles (0.34%); the factor undoes that to
// about 1e-4 of the height (docs/parts/atmosphere.md).
float altitude(vec3 p) {
    return (length(p) - 1.0) * (1.0 - HALF_E2 * p.z * p.z);
}

vec3 extinction(vec3 depth) {
    return exp(-(BETA_R * depth.x + vec3(BETA_M_EXT * depth.y) + BETA_O * depth.z));
}

// There is no pow() in any program: compilers of some Adreno GPUs crash on it (docs/DRIVERS.md).
// Vulkan asks it to be as exact as exp2(y * log2(x)), so that costs nothing. But the logarithm of
// 0 is not defined, and x has to be kept above it.

// How much of the light that they scatter goes from one direction into another with this cosine between
// them, per steradian. x: by air (Rayleigh's law). y: by haze (Mie's).
vec2 phases(float mu) {
    float haze = inversesqrt(1.0 + MIE_G * MIE_G - 2.0 * MIE_G * mu); // of 0.04 or more
    return vec2(3.0 / (16.0 * PI) * (1.0 + mu * mu), (1.0 - MIE_G * MIE_G) / (4.0 * PI) * haze * haze * haze);
}

vec2 phases_bare(float mu) {
    float haze = inversesqrt(1.0 + MIE_G * MIE_G - 2.0 * MIE_G * mu);
    return vec2(1.0 + mu * mu, haze * haze * haze);
}
vec2 phases_precise(float mu) {
    precise float haze = inversesqrt(1.0 + MIE_G * MIE_G - 2.0 * MIE_G * mu);
    precise vec2 turn = vec2(3.0 / (16.0 * PI) * (1.0 + mu * mu), (1.0 - MIE_G * MIE_G) / (4.0 * PI) * haze * haze * haze);
    return turn;
}
vec2 phases_bare_precise(float mu) {
    precise float haze = inversesqrt(1.0 + MIE_G * MIE_G - 2.0 * MIE_G * mu);
    precise vec2 turn = vec2(1.0 + mu * mu, haze * haze * haze);
    return turn;
}
const vec3 TURN_R = BETA_R * (3.0 / (16.0 * PI));
const float TURN_M = BETA_M_SCA * ((1.0 - MIE_G * MIE_G) / (4.0 * PI));

const vec2 INV_H = vec2(INV_H_R, INV_H_M);
// |p|^2 - 1 where ozone begins, where there is most of it, and where it ends.
const vec3 OZONE_AT = OZONE_CENTER + vec3(-1.0, 0.0, 1.0) / INV_OZONE_HALF;
const vec3 OZONE_C = OZONE_AT * (2.0 + OZONE_AT);

// What is under the parabola e^2 - s^2 from s = b on, times three. (`e2` is e^2.)
float parabola(float e2, float b) {
    float e = sqrt(max(e2, 0.0));
    float s = clamp(b, -e, e);
    return (e - s) * (e - s) * (e + e + s);
}

// How deep (Rayleigh, Mie, ozone) are from a place to space, by formula: c = |p|^2 - 1 and
// b = p . direction are those of the place, `there` is how dense the first two are at it.
vec3 depth_to_space(float c, float b, vec2 there) {
    // Along a straight line c is s^2 - low, with s counted from the line's place nearest to the
    // Earth's centre. A height is about c / 2, so what gets thinner as exp(-height / H) is a
    // bell curve along the line. The rest of such a curve from a place on, over its value there,
    // is the ratio of Mills, here as a fraction (within 7.4e-5 of it).
    float low = b * b - c;
    vec2 z = abs(b) * sqrt(INV_H);
    vec2 rest = there * (1.253406 + z * (0.7701263 + 0.189934 * z)) / (1.0 + z * (1.414361 + z * (0.7713312 + 0.189934 * z)));
    // Towards a sun below the horizontal it is the whole curve but for the rest on the other
    // side. How high that place is has to be known better: a height is c / 2 - c^2 / 8. And
    // there the line goes around a larger ball, and stays low for longer.
    rest = b < 0.0 ? (2.5066283 - 0.6266571 * low) * exp(low * (0.5 + 0.125 * low) * INV_H) - rest : rest;
    // Ozone gets denser and thinner in straight lines over the height. That is a sum of three
    // parabolas along the line, each from the place on to where the line leaves a ball.
    float ozone = parabola(low + OZONE_C.x, b) - 2.0 * parabola(low + OZONE_C.y, b) + parabola(low + OZONE_C.z, b);
    return vec3(rest * inversesqrt(INV_H), ozone * (2.0 / 3.0 / (OZONE_C.z - OZONE_C.x)));
}

// How long one unit of unit space is on the way to the sun, in a.
float sun_unit() {
    return inversesqrt(1.0 + (A_OVER_B * A_OVER_B - 1.0) * pc.sun.z * pc.sun.z);
}

// The sun's direction in unit space, where rays go through the air and the planet has its shadow. `k` is
// sun_unit(). On its way through the air this asks for it at every step, and does not keep it: a GPU has few
// registers (see the aurora, below).
vec3 sun_in_unit_space(float k) {
    return pc.sun.xyz * (k * vec3(1.0, 1.0, A_OVER_B));
}

// Whether the planet is in the way of a light. x: |p| times the sine of the light's height over the
// horizontal at p. y: |p|^2 - 1.
bool dark(vec2 over) {
    return over.x < 0.0 && over.x * over.x - over.y > 0.0;
}

// Optical depth from p towards the light in direction `to`, up to the top of the atmosphere. `k` is how
// long one unit of unit space is that way, in a. `over` is what `dark` calls so, and `there` how dense air
// and haze are at p.
vec3 depth_to_light(vec3 p, vec3 to, float k, vec2 over, vec2 there) {
    vec3 depth = vec3(0.0);
    if (SUN_STEPS == 1) {
        depth = depth_to_space(max(over.y, 0.0), over.x, there);
    } else {
        // In steps: what the formula is held against.
        float t1 = -over.x + sqrt(max(over.x * over.x - (over.y - R_TOP2_M1), 0.0));
        // Samples are spaced quadratically: density is highest near p.
        float inv_n = 1.0 / float(SUN_STEPS);
        for (int j = 0; j < SUN_STEPS; ++j) {
            float u0 = float(j) * inv_n;
            float u1 = float(j + 1) * inv_n;
            float um = (float(j) + 0.5) * inv_n;
            vec3 q = p + to * (t1 * um * um);
            depth += density(altitude(q)) * (t1 * (u1 * u1 - u0 * u0));
        }
    }
    return depth * k;
}

// The aurora needs many numbers, and a GPU has few registers: a Mali 64 for a pixel. What does not
// fit goes to memory and comes back, which took three to twelve times as long there as all the rest
// (docs/PHONES.md). So this keeps little on its way along the ray. What takes a step or two to
// work out is worked out again wherever it is needed, and a factor goes into the product at once.
// `e2e_no_program_keeps_more_than_a_phone_has_room_for` counts what it keeps.

// The activity, Kp, and the time in units of 1024 s (atlas_globe::pack_sky).
float aurora_kp() {
    return floor(pc.cam_f.w / 1024.0) * 0.1;
}
float aurora_time() {
    return fract(pc.cam_f.w / 1024.0);
}

// The edges of the oval at 114 km, degrees from the magnetic pole: where it
// reaches furthest, at midnight, and where it comes nearest, at noon.
float aurora_reach(float kp) {
    return 23.5 + 2.04 * kp;
}
float aurora_hole(float kp) {
    return 8.1 + 1.03 * kp;
}

// How many degrees from the pole a place is that has this sine, to 3e-5, or 3 m on the ground,
// as far as 46 degrees. Further away, where there is no aurora, it is less exact, and more
// than 46 (see `angle`).
float degrees_off(float sine) {
    float z = sine * sine;
    return sine * (57.2953453 + z * (9.57094002 + z * (3.99132299 + z * (4.36624289 + z * (-3.18622351 + z * 6.85921478)))));
}

// Whether the oval can be anywhere on the way from pa to pb. Seen from the
// Earth's centre the distance to the pole changes at most as fast as the
// direction, which bounds it from both sides on the way. Higher up the oval
// reaches up to 0.9 degrees further, as the field lines lean.
bool aurora_between(vec3 pa, vec3 pb, float kp) {
    vec3 qa = normalize(pa * vec3(1.0, 1.0, B_OVER_A));
    vec3 qb = normalize(pb * vec3(1.0, 1.0, B_OVER_A));
    float sum = acos(min(abs(dot(qa, DIPOLE)), 1.0)) + acos(min(abs(dot(qb, DIPOLE)), 1.0));
    float way = acos(clamp(dot(qa, qb), -1.0, 1.0)) + 0.01;
    return sum - way < radians(2.0 * aurora_reach(kp) + 1.8) && sum + way > radians(2.0 * aurora_hole(kp));
}

// Smooth waves between -1 and 1 that repeat with every whole number: a sine
// made of two parabolas. It takes only what every GPU computes alike, for any
// number of turns; how exact sin is Vulkan promises between -pi and pi only.
vec4 wave(vec4 turns) {
    turns -= round(turns);
    return turns * (8.0 - 16.0 * abs(turns));
}

// What a pixel cannot tell apart: its size widens the profiles, keeps their light,
// and takes away the finest folds, so that nothing shimmers from far away.
struct Widths {
    float sheet; // half the thickness of a curtain, of the distance between two
    float sharp; // 1: curtains are told apart, 0: they blur into their average
    float ray;   // variance of the angle around the pole within the pixel
    float tall;  // half of what the pixel is high, km
};

// `pixel` is its size in km at the aurora, `rise` the share of it that is height.
Widths widths(float pixel, float rise) {
    // Curtains are 244 km apart. A pixel mostly lies on a slope of their folds, and
    // so across more of them.
    float across = 1.2 * pixel / 244.0;
    float around = pixel * pixel / (12.0 * 2500.0 * 2500.0);
    // Variances add: a pixel is a box, a curtain across is (1 - x^2)^2.
    return Widths(min(sqrt(0.09 * 0.09 + 0.583 * across * across), 0.5), 1.0 - smoothstep(0.5, 1.0, across), around,
        clamp(0.5 * pixel * rise, 0.125, AURORA_TALL));
}

// What the aurora is like at p. x: its strength, 1 on average along the middle
// of the oval at midnight, and negative outside, where nothing else is known.
// y: counts curtains, sheets that stand 2.2 degrees apart, folded and
// drifting; whole numbers lie between two of them. z: the angle around the
// pole from magnetic midnight, in turns. w: height in km. `midnight` is the
// direction of magnetic midnight in the plane of the magnetic equator.
// Every frequency around the pole and in time is whole, so nothing jumps.
vec4 aurora_at(vec3 p, vec2 midnight, Widths w) {
    float kp = aurora_kp();
    float time = aurora_time();
    vec3 q = normalize(p * vec3(1.0, 1.0, B_OVER_A));
    float h = altitude(p) / KM;
    vec2 a = vec2(dot(q, EQUATOR_X), dot(q, EQUATOR_Y));
    a = vec2(dot(a, midnight), a.y * midnight.x - a.x * midnight.y); // towards midnight, and a quarter of a turn from there
    float off = length(a); // the sine of the distance to the pole
    // Curtains and their rays stand along the magnetic field. A field line of
    // a dipole climbs as the square of that sine: what counts is the place
    // where the one through p comes down to 114 km.
    float colat = degrees_off(off * sqrt(AURORA_FOOT / length(p)));
    float noon = 0.5 - 0.5 * a.x / max(off, 1e-6); // 0 at magnetic midnight, 1 at noon
    // The oval reaches further from the pole at night than by day.
    float edge = aurora_reach(kp) - (8.0 + 0.7 * kp) * noon;
    float inner = mix(17.4, aurora_hole(kp), noon);
    float u = (edge - colat) / (edge - inner);
    if (u <= 0.0 || u >= 1.0) {
        return vec4(-1.0, 0.0, 0.0, h);
    }
    float band = smoothstep(0.0, 0.3, u) * (1.0 - smoothstep(0.6, 1.0, u)) * (1.0 - 0.75 * noon);
    float phi = angle(a.y, a.x) / (2.0 * PI);
    // Folds at four scales. All but the largest are bent by waves of their own.
    vec4 bend = wave(vec4(5.0, 23.0, 89.0, 3.0) * phi + vec4(1.0, -5.0, 13.0, 0.0) * time);
    vec4 folds = wave(vec4(7.0, 19.0, 67.0, 251.0) * phi + vec4(3.0, -7.0, 19.0, -41.0) * time + 0.32 * vec4(0.0, bend.xyz));
    // Some stretches are active, others faint.
    vec4 lively = wave(vec4(4.0 * phi - 2.0 * time + 0.27 * bend.w, 11.0 * phi + 5.0 * time, 0.0, 0.0));
    // How deep they are, of the distance between two curtains. A pixel leaves less of the finer ones.
    vec4 deep = vec4(0.60, 0.30, 0.10, 0.03) * exp(w.ray * vec4(-0.5 * 7.0 * 7.0, -0.5 * 19.0 * 19.0, -0.5 * 67.0 * 67.0, -0.5 * 251.0 * 251.0));
    return vec4(band * (1.0 + 0.6 * lively.x * lively.y), (edge - colat) / 2.2 + dot(folds, deep), phi, h);
}

// The next three are integrals, so that the mean over any stretch, short or
// long, is a difference and a division: no light is lost between two samples.

// Of (1 - x^2)^2, one in all.
float bump_below(float x) {
    x = clamp(x, -1.0, 1.0);
    return 0.5 + x * (0.9375 + x * x * (-0.625 + 0.1875 * x * x));
}

// Across the curtains, one for each.
float curtains(float s, float width) {
    return floor(s) + bump_below((fract(s) - 0.5) / width);
}

// Over the height of a curtain, one in all: a Chapman layer.
float curtain_below(float h) {
    return exp(-exp((114.0 - h) / 14.0));
}

// Mean light between two points of the ray, per kilometre of path and per
// kilorayleigh of activity. First the red glow above the curtains.
float red_light(vec4 a, vec4 b, Widths w) {
    float dh = b.w - a.w;
    float h = a.w + 0.5 * dh;
    float up = sqrt(0.25 * dh * dh + w.tall * w.tall);
    float red = (bump_below((h + up - 230.0) / 100.0) - bump_below((h - up - 230.0) / 100.0)) / (2.0 * up);
    return 0.5 * (max(a.x, 0.0) + max(b.x, 0.0)) * red;
}

// And the curtains. The two points are `way` km apart.
float curtain_light(vec4 a, vec4 b, float way, Widths w) {
    a.yz = a.x < 0.0 ? b.yz : a.yz;
    b.yz = b.x < 0.0 ? a.yz : b.yz;
    float ds = b.y - a.y;
    float mid = a.y + 0.5 * ds;
    float reach = max(0.5 * abs(ds), 0.002);
    float light = mix(1.0, (curtains(mid + reach, w.sheet) - curtains(mid - reach, w.sheet)) / (2.0 * reach), w.sharp);
    // Where on the way, 0 to 1, the line of sight is inside the nearest
    // curtain. The light comes from there: from this height and, for the rays
    // that stand in the curtain, this place around the pole. So both stay
    // sharp however far apart the samples are.
    float inv = 1.0 / max(abs(ds), 1e-5);
    float middle = floor(mid) + 0.5 - a.y; // of that curtain, from a
    float meet = clamp(middle * inv * sign(ds), 0.0, 1.0);
    float many = smoothstep(0.5, 1.0, abs(ds)); // 1: there may be several, take all of the way
    float half_way = max(w.sheet * inv, many);
    float x0 = max(meet - half_way, 0.0);
    float x1 = min(meet + half_way, 1.0);
    float at = 0.5 * (x0 + x1);
    light *= mix(max(a.x, 0.0), max(b.x, 0.0), at);
    // How bright the curtain is in the middle of each half of that stretch.
    vec2 ends = (x1 - x0) * vec2(-0.5, 0.5);
    vec2 aside = (ds * (at + 0.5 * ends) - middle) / w.sheet;
    aside = max(1.0 - aside * aside, 0.03);
    // The way is straight and the Earth is not: in between it is lower than on
    // a line from end to end, by a kilometre in 220 and by 78 in 2000.
    float dh = b.w - a.w;
    float sag = way * way / (2.0 * 6400.0);
    // How bright the curtain is at the heights the way leads through, on average
    // over each half of it. Low over the horizon the lower half is much longer
    // for the same climb. Where the way begins or ends inside the curtain, one
    // half has more of its light. The pixel sees further up and down than the ray in
    // its middle, but of that no more on one half than on the other.
    float h = a.w + at * (dh - sag * (1.0 - at));
    vec2 rise = ends * (dh - sag * (1.0 - 2.0 * at - ends)); // from there to both ends
    vec2 tall = sqrt(rise * rise + w.tall * w.tall);
    vec2 share = mix(vec2(1.0), aside * aside, w.sharp * (1.0 - many) * (abs(rise) / tall));
    rise = dh < 0.0 ? vec2(tall.x, -tall.y) : vec2(-tall.x, tall.y);
    vec2 halves = (vec2(curtain_below(h + rise.x), curtain_below(h + rise.y)) - curtain_below(h)) / rise;
    light *= dot(halves, share) / (share.x + share.y);
    // Two sets of rays, 38 and 8 km apart on average, that bunch up and spread
    // out. Each fades by itself where the way, or a pixel, passes over several.
    float turn = b.z - a.z;
    turn -= round(turn);
    float phi = a.z + turn * at;
    float time = aurora_time();
    float bunch = 173.0 * phi + 31.0 * time;
    bunch -= round(bunch);
    vec2 often = vec2(414.0, 1988.0) + 692.0 * (1.0 - 4.0 * abs(bunch)); // rays around the pole, if all were as dense
    vec2 at_ray = vec2(414.0, 1988.0) * phi + bunch * (4.0 - 8.0 * abs(bunch)) + vec2(23.0, -23.0) * time;
    vec2 clear = exp(-0.5 * (1.41 * turn * turn + w.ray) * often * often);
    return light * (1.0 + 0.35 * dot(wave(vec4(at_ray, 0.0, 0.0)).xy, vec2(clear.x, -clear.y)));
}

vec3 tonemap_aces(vec3 x) {
    // Narkowicz fit of the ACES filmic curve.
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
}

vec3 srgb_oetf(vec3 x) {
    const vec3 STRAIGHT = vec3(0.0031308); // up to here it is a straight line
    return mix(1.055 * exp2(log2(max(x, STRAIGHT)) / 2.4) - 0.055, 12.92 * x, lessThanEqual(x, STRAIGHT));
}

vec3 pq_oetf(vec3 y) {
    // SMPTE ST 2084; y is luminance / 10000 cd/m^2, from 0 to 1.
    const float M1 = 0.1593017578125, M2 = 78.84375;
    const float C1 = 0.8359375, C2 = 18.8515625, C3 = 18.6875;
    vec3 p = exp2(M1 * log2(max(y, vec3(1.0e-30)))); // (which is as black as 0)
    return exp2(M2 * log2((C1 + C2 * p) / (1.0 + C3 * p)));
}

// The light that the output gives off for a radiance: still linear, but no more
// than there can be. A float target holds the radiance itself.
vec3 shown(vec3 radiance) {
    // No further than the largest half float, whatever the exposure: beyond it a
    // float target holds "infinite" or no number at all, and the curves below
    // would divide one infinity by another.
    vec3 light = clamp(radiance * pc.cam_r.w, -65504.0, 65504.0);
    if (OUTPUT_MODE == 1) {
        light = tonemap_aces(light);
    } else if (OUTPUT_MODE == 2) {
        // BT.709 -> BT.2020 primaries; scene 1.0 = 203 cd/m^2 (BT.2408 reference white).
        const mat3 TO_2020 = mat3(0.6274, 0.0691, 0.0164, 0.3293, 0.9195, 0.0880, 0.0433, 0.0114, 0.8956);
        light = clamp(TO_2020 * light * (203.0 / 10000.0), 0.0, 1.0);
    }
    return light;
}

void main() {
    vec3 o = pc.cam_o.xyz;
    float c = pc.cam_o.w;
    // How far the ray goes aside on every step ahead. That follows from which pixel this is, and not
    // from the corners of the triangle: a GPU puts those on a grid, of 1/16 of a pixel on some, and all
    // that it interpolates goes with them. There is a triangle for every light in the sky, and a pixel
    // has the very same ray in each of them. (Where an image is turned, as on some phones, `cam_r` and
    // `cam_u` are what is turned, and nothing here.)
    vec2 at = (gl_FragCoord.xy - v_picture.xy) * v_picture.zw;
    vec3 aside = at.x * pc.cam_r.xyz - at.y * pc.cam_u.xyz; // up is towards -y
    vec3 dir = pc.cam_f.xyz + aside;
    float dir_len = length(dir);
    vec3 d = dir / dir_len;
    vec3 l = pc.sun.xyz;
    float sun_e = pc.sun.w;

    // Ray / unit sphere. `c` arrives f64-accurate, and the near root uses the
    // cancellation-free form c / (-b + sqrt(disc)).
    // From far away `b * b - c` is a difference of two numbers as large as the square of the
    // distance, in which the small one that counts is lost, and so is what 32 bits leave
    // out of a direction, times the distance. There `o` is a place near the Earth: the ray
    // passes it as far aside as it goes on the way there. And ways along the ray begin at
    // its own place nearest to the centre, so that everything near the Earth is a small
    // number, however far away the viewer is.
    bool is_far = c > FAR;
    float ahead = is_far ? c - AHEAD : 0.0;
    o += aside * ahead;
    float b = dot(o, d);
    // Where on the ray the viewer is.
    float eye = is_far ? b - ahead * dir_len : 0.0;
    bool down = (is_far ? eye : b) < 0.0;
    o -= d * (is_far ? b : 0.0);
    c = is_far ? dot(o, o) - 1.0 : c;
    b = is_far ? 0.0 : b;
    float disc = b * b - c;
    bool hit = disc > 0.0 && down;
    vec2 front = vec2(0.0); // light of the aurora in front of the air: of the curtains, and red
    vec3 ground = vec3(0.0); // light from behind the air: from the ground, or else of the aurora
    if (F_AURORA) {
        // It comes first, as nothing of the ground and the air has to be kept then on its way. Only
        // its light has to wait for them. (Most rays into space are done with at once.)
        if (disc > 1.0 - AURORA_TOP * AURORA_TOP) {
            vec2 midnight = -normalize(vec2(dot(l, EQUATOR_X), dot(l, EQUATOR_Y)));
            // Every pixel takes its samples a little earlier or later than its
            // neighbours do, by up to half a step. What few samples get wrong
            // then is fine grain instead of stripes across the picture.
            float shift = grain(gl_FragCoord.xy) - 0.5;
            vec2 light = vec2(0.0);
            // The ray's way through the layer, from its lowest point up on both sides: first
            // towards the viewer, then away. Where that point lies below the layer the two do
            // not meet.
            for (float side = -1.0; side < 2.0; side += 2.0) {
                // Where the ray is lowest, or where the ground ends it. The pixel sees half its
                // height further up and down than this ray: from far away also a ray that
                // passes above or below the layer stands for light from there.
                float stop = hit ? c / (-b + sqrt(disc)) : -b;
                float turn = max(stop, eye);
                vec2 shell = vec2(AURORA_LO, AURORA_HI) + vec2(-1.0, 1.0) * min(0.5 * (turn - eye) * pc.cam_u.w / dir_len, AURORA_TALL * KM);
                shell = disc + (shell * shell - 1.0);
                float far = sqrt(max(shell.y, 0.0));
                float end = hit ? stop : -b + far;
                float highest = side < 0.0 ? max(-b - far, eye) : end;
                float lowest = turn;
                if (shell.x > 0.0) {
                    float near = -b + side * sqrt(shell.x);
                    lowest = side < 0.0 ? min(near, end) : max(near, eye);
                }
                float len = (highest - lowest) * side;
                // The first part lies in front of the air, the second behind.
                front = light;
                light = vec2(0.0);
                if (len > 0.0 && aurora_between(o + d * lowest, o + d * highest, aurora_kp())) {
                    // How high its lowest point is, and how steeply the ray climbs away from it.
                    vec3 low = o + d * lowest;
                    float r = length(low);
                    float h = (r - 1.0) / KM;
                    float climb = abs(dot(d, low));
                    float km = (1.0 - HALF_E2 * d.z * d.z) / KM; // per unit along the ray, to 6e-6
                    Widths w = widths(km * (lowest - eye) * pc.cam_u.w / dir_len, sqrt(max(1.0 - climb * climb / (r * r), 0.0)));
                    // The samples lie where the light is. They begin where a curtain
                    // does, with a hundredth of its light below, and half of them
                    // cover the next six tenths (or six tenths of what is left, if
                    // the ray never comes down that far). The others lie further
                    // and further apart. From a height follows how far along the
                    // ray it is. The dark part below belongs to the first step.
                    // A pixel that is taller than a curtain sees light from further down.
                    float more = w.tall / (1.0 + 225.0 / (w.tall * w.tall));
                    vec2 high = vec2(92.6 - more, max(123.4, h + 12.9) + 0.4 * more);
                    vec2 q = max((high - h) * KM * (2.0 + (high + h) * KM), 0.0);
                    vec2 at = min(q / (climb + sqrt(climb * climb + q) + 1e-9), vec2(0.45, 0.9) * len);
                    float rest = len - at.x;
                    float middle = clamp((at.y - at.x) / rest, 0.01, 0.45);
                    // (How that is done: docs/parts/aurora.md, "How it is drawn", 2.)
                    float k = middle / (1.0 - 2.0 * middle);
                    float start = lowest + side * at.x;
                    float stretch = side * rest * k;
                    float bend = 1.0 + k;
                    vec4 last;
                    float from = lowest;
                    for (int i = 0; i <= AURORA_STEPS; ++i) {
                        float s = (float(i) + (i < AURORA_STEPS ? shift : 0.0)) / float(AURORA_STEPS);
                        float to = i > 0 ? start + stretch * s / (bend - s) : from;
                        vec4 next = aurora_at(o + d * to, midnight, w);
                        if (i > 0 && max(last.x, next.x) > 0.0) {
                            float way = abs(to - from) * km;
                            light.y += red_light(last, next, w) * way;
                            light.x += curtain_light(last, next, way, w) * way;
                        }
                        last = next;
                        from = to;
                    }
                }
                // Kilorayleighs straight up under an average stretch of the oval,
                // relative to the sun like everything else.
                float kp = aurora_kp();
                light *= 0.5 * exp2(0.25 * 3.3219281 * kp) * sun_e / PI; // 10^(kp / 4)
                light.y *= 0.02 + 0.015 * kp;
            }
            ground = light.x * KR_CURTAIN + light.y * KR_RED;
        }
    }
    // Where on the ray the ground is.
    float t_ground = hit ? c / (-b + sqrt(disc)) : 0.0;
    vec3 light = vec3(0.0); // what the air sends here
    vec3 air = vec3(1.0); // what it lets through along the whole ray
    if (F_ATMOSPHERE) {
        // Segment of the ray inside the atmosphere shell.
        float disc_top = disc + R_TOP2_M1;
        if (disc_top > 0.0) {
            float sq = sqrt(disc_top);
            float t0 = max(-b - sq, eye);
            float t1 = hit ? t_ground : -b + sq;
            if (t1 > t0) {
                // Length of one unit-space unit, in a: along the view ray, along the sun ray.
                float k = length(d * vec3(1.0, 1.0, B_OVER_A));
                float k_sun = sun_unit();
                float ds = 0.0;
                vec3 depth = vec3(0.0); // optical depth from the camera so far
                if (AURORA_STEPS == 1) {
                // How light turns into the ray follows from the angle between the real (ECEF) directions of
                // view and of the light.
                vec2 of_sun = phases(dot(l * vec3(1.0, 1.0, B_OVER_A), d) / k);
                vec2 of_moon;
                if (F_MOON) {
                    of_moon = pc.moonlight.w * phases(dot(d * vec3(1.0, 1.0, B_OVER_A), pc.moonlight.xyz) / k);
                }
                ds = (t1 - t0) / float(VIEW_STEPS);
                for (int i = 0; i < VIEW_STEPS; ++i) {
                    vec3 p = o + d * (t0 + (float(i) + 0.5) * ds);
                    vec3 there = density(altitude(p));
                    vec3 to = sun_in_unit_space(k_sun);
                    vec2 over = vec2(dot(p, to), dot(p, p) - 1.0);
                    vec2 turns = of_sun;
                    if (F_MOON) {
                        // Where the sun does not shine the Moon does. (It does elsewhere too, but there
                        // it is a 400 000th of what there is.) So a moonlit night takes as many steps as
                        // a day, and not twice as many.
                        if (dark(over)) {
                            to = pc.moonlight.xyz;
                            over.x = dot(p, to);
                            turns = of_moon;
                        }
                    }
                    if (!dark(over)) {
                        vec3 to_light = depth_to_light(p, to, k_sun, over, there.xy);
                        light += extinction(depth + there * (0.5 * ds * k) + to_light) * (BETA_R * (turns.x * there.x) + BETA_M_SCA * turns.y * there.y);
                    }
                    depth += there * (ds * k);
                }
                }
                if (AURORA_STEPS == 2) {
                // How light turns into the ray follows from the angle between the real (ECEF) directions of
                // view and of the light.
                vec2 of_sun = phases_bare(dot(l * vec3(1.0, 1.0, B_OVER_A), d) / k);
                vec2 of_moon;
                if (F_MOON) {
                    of_moon = pc.moonlight.w * phases_bare(dot(d * vec3(1.0, 1.0, B_OVER_A), pc.moonlight.xyz) / k);
                }
                ds = (t1 - t0) / float(VIEW_STEPS);
                for (int i = 0; i < VIEW_STEPS; ++i) {
                    vec3 p = o + d * (t0 + (float(i) + 0.5) * ds);
                    vec3 there = density(altitude(p));
                    vec3 to = sun_in_unit_space(k_sun);
                    vec2 over = vec2(dot(p, to), dot(p, p) - 1.0);
                    vec2 turns = of_sun;
                    if (F_MOON) {
                        // Where the sun does not shine the Moon does. (It does elsewhere too, but there
                        // it is a 400 000th of what there is.) So a moonlit night takes as many steps as
                        // a day, and not twice as many.
                        if (dark(over)) {
                            to = pc.moonlight.xyz;
                            over.x = dot(p, to);
                            turns = of_moon;
                        }
                    }
                    if (!dark(over)) {
                        vec3 to_light = depth_to_light(p, to, k_sun, over, there.xy);
                        light += extinction(depth + there * (0.5 * ds * k) + to_light) * (TURN_R * (turns.x * there.x) + TURN_M * turns.y * there.y);
                    }
                    depth += there * (ds * k);
                }
                }
                if (AURORA_STEPS == 3) {
                // How light turns into the ray follows from the angle between the real (ECEF) directions of
                // view and of the light.
                vec2 of_sun = phases_precise(dot(l * vec3(1.0, 1.0, B_OVER_A), d) / k);
                vec2 of_moon;
                if (F_MOON) {
                    of_moon = pc.moonlight.w * phases_precise(dot(d * vec3(1.0, 1.0, B_OVER_A), pc.moonlight.xyz) / k);
                }
                ds = (t1 - t0) / float(VIEW_STEPS);
                for (int i = 0; i < VIEW_STEPS; ++i) {
                    vec3 p = o + d * (t0 + (float(i) + 0.5) * ds);
                    vec3 there = density(altitude(p));
                    vec3 to = sun_in_unit_space(k_sun);
                    vec2 over = vec2(dot(p, to), dot(p, p) - 1.0);
                    vec2 turns = of_sun;
                    if (F_MOON) {
                        // Where the sun does not shine the Moon does. (It does elsewhere too, but there
                        // it is a 400 000th of what there is.) So a moonlit night takes as many steps as
                        // a day, and not twice as many.
                        if (dark(over)) {
                            to = pc.moonlight.xyz;
                            over.x = dot(p, to);
                            turns = of_moon;
                        }
                    }
                    if (!dark(over)) {
                        vec3 to_light = depth_to_light(p, to, k_sun, over, there.xy);
                        light += extinction(depth + there * (0.5 * ds * k) + to_light) * (BETA_R * (turns.x * there.x) + BETA_M_SCA * turns.y * there.y);
                    }
                    depth += there * (ds * k);
                }
                }
                if (AURORA_STEPS == 4) {
                // How light turns into the ray follows from the angle between the real (ECEF) directions of
                // view and of the light.
                vec2 of_sun = phases_bare_precise(dot(l * vec3(1.0, 1.0, B_OVER_A), d) / k);
                vec2 of_moon;
                if (F_MOON) {
                    of_moon = pc.moonlight.w * phases_bare_precise(dot(d * vec3(1.0, 1.0, B_OVER_A), pc.moonlight.xyz) / k);
                }
                ds = (t1 - t0) / float(VIEW_STEPS);
                for (int i = 0; i < VIEW_STEPS; ++i) {
                    vec3 p = o + d * (t0 + (float(i) + 0.5) * ds);
                    vec3 there = density(altitude(p));
                    vec3 to = sun_in_unit_space(k_sun);
                    vec2 over = vec2(dot(p, to), dot(p, p) - 1.0);
                    vec2 turns = of_sun;
                    if (F_MOON) {
                        // Where the sun does not shine the Moon does. (It does elsewhere too, but there
                        // it is a 400 000th of what there is.) So a moonlit night takes as many steps as
                        // a day, and not twice as many.
                        if (dark(over)) {
                            to = pc.moonlight.xyz;
                            over.x = dot(p, to);
                            turns = of_moon;
                        }
                    }
                    if (!dark(over)) {
                        vec3 to_light = depth_to_light(p, to, k_sun, over, there.xy);
                        light += extinction(depth + there * (0.5 * ds * k) + to_light) * (TURN_R * (turns.x * there.x) + TURN_M * turns.y * there.y);
                    }
                    depth += there * (ds * k);
                }
                }
                if (AURORA_STEPS == 5) {
                // How light turns into the ray follows from the angle between the real (ECEF) directions of
                // view and of the light.
                vec2 of_sun = phases(dot(l * vec3(1.0, 1.0, B_OVER_A), d) / k);
                vec2 of_moon;
                if (F_MOON) {
                    of_moon = pc.moonlight.w * phases(dot(d * vec3(1.0, 1.0, B_OVER_A), pc.moonlight.xyz) / k);
                }
                ds = (t1 - t0) / float(VIEW_STEPS);
                for (int i = 0; i < VIEW_STEPS; ++i) {
                    vec3 p = o + d * (t0 + (float(i) + 0.5) * ds);
                    vec3 there = density(altitude(p));
                    vec3 to = sun_in_unit_space(k_sun);
                    vec2 over = vec2(dot(p, to), dot(p, p) - 1.0);
                    vec2 turns = of_sun;
                    if (F_MOON) {
                        // Where the sun does not shine the Moon does. (It does elsewhere too, but there
                        // it is a 400 000th of what there is.) So a moonlit night takes as many steps as
                        // a day, and not twice as many.
                        if (dark(over)) {
                            to = pc.moonlight.xyz;
                            over.x = dot(p, to);
                        }
                    }
                    if (!dark(over)) {
                        vec3 to_light = depth_to_light(p, to, k_sun, over, there.xy);
                        light += extinction(depth + there * (0.5 * ds * k) + to_light) * (BETA_R * (turns.x * there.x) + BETA_M_SCA * turns.y * there.y);
                    }
                    depth += there * (ds * k);
                }
                }
                if (AURORA_STEPS == 6) {
                // How light turns into the ray follows from the angle between the real (ECEF) directions of
                // view and of the light.
                vec2 of_sun = phases_bare(dot(l * vec3(1.0, 1.0, B_OVER_A), d) / k);
                vec2 of_moon;
                if (F_MOON) {
                    of_moon = pc.moonlight.w * phases_bare(dot(d * vec3(1.0, 1.0, B_OVER_A), pc.moonlight.xyz) / k);
                }
                ds = (t1 - t0) / float(VIEW_STEPS);
                for (int i = 0; i < VIEW_STEPS; ++i) {
                    vec3 p = o + d * (t0 + (float(i) + 0.5) * ds);
                    vec3 there = density(altitude(p));
                    vec3 to = sun_in_unit_space(k_sun);
                    vec2 over = vec2(dot(p, to), dot(p, p) - 1.0);
                    vec2 turns = of_sun;
                    if (F_MOON) {
                        // Where the sun does not shine the Moon does. (It does elsewhere too, but there
                        // it is a 400 000th of what there is.) So a moonlit night takes as many steps as
                        // a day, and not twice as many.
                        if (dark(over)) {
                            to = pc.moonlight.xyz;
                            turns = of_moon;
                        }
                    }
                    if (!dark(over)) {
                        vec3 to_light = depth_to_light(p, to, k_sun, over, there.xy);
                        light += extinction(depth + there * (0.5 * ds * k) + to_light) * (TURN_R * (turns.x * there.x) + TURN_M * turns.y * there.y);
                    }
                    depth += there * (ds * k);
                }
                }
                if (AURORA_STEPS == 7) {
                // How light turns into the ray follows from the angle between the real (ECEF) directions of
                // view and of the light.
                vec2 of_sun = phases_bare_precise(dot(l * vec3(1.0, 1.0, B_OVER_A), d) / k);
                vec2 of_moon;
                if (F_MOON) {
                    of_moon = pc.moonlight.w * phases_bare_precise(dot(d * vec3(1.0, 1.0, B_OVER_A), pc.moonlight.xyz) / k);
                }
                ds = (t1 - t0) / float(VIEW_STEPS);
                for (int i = 0; i < VIEW_STEPS; ++i) {
                    vec3 p = o + d * (t0 + (float(i) + 0.5) * ds);
                    vec3 there = density(altitude(p));
                    vec3 to = sun_in_unit_space(k_sun);
                    precise float slope = dot(p, to);
                    vec2 over = vec2(slope, dot(p, p) - 1.0);
                    vec2 turns = of_sun;
                    if (F_MOON) {
                        // Where the sun does not shine the Moon does. (It does elsewhere too, but there
                        // it is a 400 000th of what there is.) So a moonlit night takes as many steps as
                        // a day, and not twice as many.
                        if (dark(over)) {
                            to = pc.moonlight.xyz;
                            slope = dot(p, to);
                            over.x = slope;
                            turns = of_moon;
                        }
                    }
                    if (!dark(over)) {
                        vec3 to_light = depth_to_light(p, to, k_sun, over, there.xy);
                        light += extinction(depth + there * (0.5 * ds * k) + to_light) * (TURN_R * (turns.x * there.x) + TURN_M * turns.y * there.y);
                    }
                    depth += there * (ds * k);
                }
                }
                if (AURORA_STEPS == 8) {
                // How light turns into the ray follows from the angle between the real (ECEF) directions of
                // view and of the light.
                vec2 of_sun = phases(dot(l * vec3(1.0, 1.0, B_OVER_A), d) / k);
                vec2 of_moon;
                if (F_MOON) {
                    of_moon = pc.moonlight.w * phases(dot(d, pc.moonlight.xyz * vec3(1.0, 1.0, B_OVER_A)) / k);
                }
                ds = (t1 - t0) / float(VIEW_STEPS);
                for (int i = 0; i < VIEW_STEPS; ++i) {
                    vec3 p = o + d * (t0 + (float(i) + 0.5) * ds);
                    vec3 there = density(altitude(p));
                    vec3 to = sun_in_unit_space(k_sun);
                    vec2 over = vec2(dot(p, to), dot(p, p) - 1.0);
                    vec2 turns = of_sun;
                    if (F_MOON) {
                        // Where the sun does not shine the Moon does. (It does elsewhere too, but there
                        // it is a 400 000th of what there is.) So a moonlit night takes as many steps as
                        // a day, and not twice as many.
                        if (dark(over)) {
                            to = pc.moonlight.xyz;
                            over.x = dot(p, to);
                            turns = of_moon;
                        }
                    }
                    if (!dark(over)) {
                        vec3 to_light = depth_to_light(p, to, k_sun, over, there.xy);
                        light += extinction(depth + there * (0.5 * ds * k) + to_light) * (BETA_R * (turns.x * there.x) + BETA_M_SCA * turns.y * there.y);
                    }
                    depth += there * (ds * k);
                }
                }
                if (AURORA_STEPS == 9) {
                // How light turns into the ray follows from the angle between the real (ECEF) directions of
                // view and of the light.
                vec2 of_sun = phases(dot(l * vec3(1.0, 1.0, B_OVER_A), d) / k);
                vec2 of_moon;
                if (F_MOON) {
                    of_moon = pc.moonlight.w * phases(dot(d * vec3(1.0, 1.0, B_OVER_A), pc.moonlight.xyz) / k);
                }
                ds = (t1 - t0) / float(VIEW_STEPS);
                for (int i = 0; i < VIEW_STEPS; ++i) {
                    vec3 p = o + d * (t0 + (float(i) + 0.5) * ds);
                    vec3 there = density(altitude(p));
                    vec3 to = sun_in_unit_space(k_sun);
                    vec2 over = vec2(dot(p, to), dot(p, p) - 1.0);
                    vec2 turns = of_sun;
                    if (F_MOON) {
                        // Where the sun does not shine the Moon does. (It does elsewhere too, but there
                        // it is a 400 000th of what there is.) So a moonlit night takes as many steps as
                        // a day, and not twice as many.
                        if (dark(over)) {
                            to = pc.moonlight.xyz;
                            over.x = dot(p, to);
                            turns = of_moon;
                        }
                    }
                    if (!dark(over)) {
                        vec3 to_light = depth_to_light(p, to, k_sun, over, there.xy);
                        light += extinction(depth + there * (0.5 * ds * k) + to_light) * (BETA_R * (turns.x * there.x) + BETA_M_SCA * turns.y * there.y);
                    }
                    depth += there * (ds * k);
                }
                }
                if (AURORA_STEPS == 10) {
                // How light turns into the ray follows from the angle between the real (ECEF) directions of
                // view and of the light.
                vec2 of_sun = phases_bare(dot(l * vec3(1.0, 1.0, B_OVER_A), d) / k);
                vec2 of_moon;
                if (F_MOON) {
                    of_moon = pc.moonlight.w * phases_bare(dot(d, pc.moonlight.xyz * vec3(1.0, 1.0, B_OVER_A)) / k);
                }
                ds = (t1 - t0) / float(VIEW_STEPS);
                for (int i = 0; i < VIEW_STEPS; ++i) {
                    vec3 p = o + d * (t0 + (float(i) + 0.5) * ds);
                    vec3 there = density(altitude(p));
                    vec3 to = sun_in_unit_space(k_sun);
                    vec2 over = vec2(dot(p, to), dot(p, p) - 1.0);
                    vec2 turns = of_sun;
                    if (F_MOON) {
                        // Where the sun does not shine the Moon does. (It does elsewhere too, but there
                        // it is a 400 000th of what there is.) So a moonlit night takes as many steps as
                        // a day, and not twice as many.
                        if (dark(over)) {
                            to = pc.moonlight.xyz;
                            over.x = dot(p, to);
                            turns = of_moon;
                        }
                    }
                    if (!dark(over)) {
                        vec3 to_light = depth_to_light(p, to, k_sun, over, there.xy);
                        light += extinction(depth + there * (0.5 * ds * k) + to_light) * (TURN_R * (turns.x * there.x) + TURN_M * turns.y * there.y);
                    }
                    depth += there * (ds * k);
                }
                }
                if (AURORA_STEPS == 11) {
                // How light turns into the ray follows from the angle between the real (ECEF) directions of
                // view and of the light.
                vec2 of_sun = phases_bare_precise(dot(l * vec3(1.0, 1.0, B_OVER_A), d) / k);
                vec2 of_moon;
                if (F_MOON) {
                    of_moon = pc.moonlight.w * phases_bare_precise(dot(d, pc.moonlight.xyz * vec3(1.0, 1.0, B_OVER_A)) / k);
                }
                ds = (t1 - t0) / float(VIEW_STEPS);
                for (int i = 0; i < VIEW_STEPS; ++i) {
                    vec3 p = o + d * (t0 + (float(i) + 0.5) * ds);
                    vec3 there = density(altitude(p));
                    vec3 to = sun_in_unit_space(k_sun);
                    vec2 over = vec2(dot(p, to), dot(p, p) - 1.0);
                    vec2 turns = of_sun;
                    if (F_MOON) {
                        // Where the sun does not shine the Moon does. (It does elsewhere too, but there
                        // it is a 400 000th of what there is.) So a moonlit night takes as many steps as
                        // a day, and not twice as many.
                        if (dark(over)) {
                            to = pc.moonlight.xyz;
                            over.x = dot(p, to);
                            turns = of_moon;
                        }
                    }
                    if (!dark(over)) {
                        vec3 to_light = depth_to_light(p, to, k_sun, over, there.xy);
                        light += extinction(depth + there * (0.5 * ds * k) + to_light) * (TURN_R * (turns.x * there.x) + TURN_M * turns.y * there.y);
                    }
                    depth += there * (ds * k);
                }
                }
                if (AURORA_STEPS == 12) {
                // How light turns into the ray follows from the angle between the real (ECEF) directions of
                // view and of the light.
                vec2 of_sun = phases_bare_precise(dot(l * vec3(1.0, 1.0, B_OVER_A), d) / k);
                vec2 of_moon;
                if (F_MOON) {
                    of_moon = pc.moonlight.w * phases_bare_precise(dot(d, pc.moonlight.xyz * vec3(1.0, 1.0, B_OVER_A)) / k);
                }
                ds = (t1 - t0) / float(VIEW_STEPS);
                for (int i = 0; i < VIEW_STEPS; ++i) {
                    vec3 p = o + d * (t0 + (float(i) + 0.5) * ds);
                    vec3 there = density(altitude(p));
                    vec3 to = sun_in_unit_space(k_sun);
                    precise float slope = dot(p, to);
                    vec2 over = vec2(slope, dot(p, p) - 1.0);
                    vec2 turns = of_sun;
                    if (F_MOON) {
                        // Where the sun does not shine the Moon does. (It does elsewhere too, but there
                        // it is a 400 000th of what there is.) So a moonlit night takes as many steps as
                        // a day, and not twice as many.
                        if (dark(over)) {
                            to = pc.moonlight.xyz;
                            slope = dot(p, to);
                            over.x = slope;
                            turns = of_moon;
                        }
                    }
                    if (!dark(over)) {
                        vec3 to_light = depth_to_light(p, to, k_sun, over, there.xy);
                        light += extinction(depth + there * (0.5 * ds * k) + to_light) * (TURN_R * (turns.x * there.x) + TURN_M * turns.y * there.y);
                    }
                    depth += there * (ds * k);
                }
                }
                light *= sun_e * ds * k;
                air = extinction(depth);
            }
        }
    }
    if (hit) {
        vec3 s = o + d * t_ground;
        // Geodetic normal: gradient of the ellipsoid, back in ECEF.
        vec3 n = normalize(s * vec3(1.0, 1.0, A_OVER_B));
        vec3 albedo = ALBEDO;
        if (F_LAND) {
            float land = subpassLoad(u_ground).x;
            vec3 its_albedo = LAND_ALBEDO;
            if (F_RIVERS) {
                its_albedo = mix(its_albedo, ALBEDO, subpassLoad(u_lines).x);
            }
            if (F_ICE) {
                // How many samples are land, and five times as many as are ice. The mask has 12 steps
                // for each of these numbers (cover.frag), so it does not matter which way a GPU
                // rounds what it keeps there.
                float samples = floor(21.25 * land + 0.5);
                float ice = floor(0.2 * samples);
                // From here on ice is land of another colour.
                samples -= 4.0 * ice;
                land = 0.25 * samples;
                its_albedo = mix(its_albedo, ICE_ALBEDO, ice / max(samples, 1.0));
            }
            // A pixel shows the ground if its middle does. Samples of it may be in the sky all
            // the same. They have what is just behind the horizon, for the ground goes on
            // there, but never higher than half as far below the viewer's level (land.vert).
            // So in a pixel that is less than 1.42 of them below that level samples may have
            // nothing: the two that are higher than its middle, and in the last tenth of a pixel
            // one more. The others say what it is. (Towards the sides of the picture pixels are
            // smaller than in its middle: there it is some more of them.)
            float below = -(b + eye) / pc.cam_u.w;
            if (below < 1.42) {
                land = step(below < 0.1 ? 0.125 : 0.375, land);
            }
            albedo = mix(albedo, its_albedo, land);
        }
        if (F_GRATICULE) {
            float lat = angle(s.z * A_OVER_B, length(s.xy)); // geodetic
            float lon = angle(s.y, s.x);
            // Analytic pixel footprint on the sphere: no screen derivatives,
            // so it does not depend on how a GPU forms them.
            float cos_i = max(-dot(d, s), 0.05);
            float w = max((t_ground - eye) * pc.cam_u.w / (dir_len * cos_i), 1e-9);
            float d_lat = abs(lat - round(lat / GRATICULE_STEP) * GRATICULE_STEP);
            float d_lon = abs(lon - round(lon / GRATICULE_STEP) * GRATICULE_STEP) * length(n.xy); // (times the cosine of the latitude)
            float dist = abs(lat) < GRATICULE_MAX_LAT ? min(d_lat, d_lon) : d_lat;
            float line = clamp(1.5 - dist / w, 0.0, 1.0);
            albedo = mix(albedo, GRATICULE_COLOR, line * GRATICULE_OPACITY);
        }
        if (F_LAND) {
            if (F_BORDERS) { // over all that is drawn on the ground
                albedo = mix(albedo, BORDER_COLOR, subpassLoad(u_lines).y);
            }
        }
        float falls = max(dot(n, l), 0.0); // how much of the sun's light the ground gets
        if (F_MOON) { // and of the Moon's
            falls += pc.moonlight.w * max(dot(n, pc.moonlight.xyz), 0.0);
        }
        ground = albedo * (sun_e / PI) * falls;
        if (F_ATMOSPHERE) {
            // Sunlight is attenuated on its way down to the ground too, and moonlight.
            float k = sun_unit();
            vec3 to = sun_in_unit_space(k);
            if (F_MOON) {
                bool choose = true;
                if (AURORA_STEPS == 9) {
                    choose = false;
                }
                if (AURORA_STEPS == 11) {
                    choose = false;
                }
                if (choose) {
                    if (dot(s, to) < 0.0) {
                        to = pc.moonlight.xyz;
                    }
                }
            }
            vec2 over = vec2(dot(s, to), dot(s, s) - 1.0);
            ground *= dark(over) ? vec3(0.0) : extinction(depth_to_light(s, to, k, over, vec2(1.0)));
        }
    }

    vec3 radiance = ground;
    if (F_ATMOSPHERE) {
        radiance = light + ground * air;
    }
    if (F_AURORA) {
        radiance += front.x * KR_CURTAIN + front.y * KR_RED;
        if (OUTPUT_MODE == 1) {
            radiance = max(radiance, vec3(0.0)); // sRGB cannot show a spectral red
        }
    }

    vec3 with_point = radiance;
    if (F_POINTS) {
        if (v_light.w > 0.0) {
            // At a distance of 1 a pixel gets 1/e of the light.
            vec2 away = (gl_FragCoord.xy - v_point.xy) * v_point.z;
            float off = dot(away, away);
            // What is over white scatters in the eye, and lies over all that is around it: the glare of
            // a light at an angle of so many degrees is 1.5e5 / (1 + (angle / 0.045)^2)^1.5 per steradian
            // (CIE 135/1, 1999). An ordinary pixel is a 47th of a degree wide for the eye.
            float near = inversesqrt(off + 8.927);
            with_point += v_glare.xyz * max(near * near * near - v_glare.w, 0.0);
            if (!hit) { // behind the air, and behind sun and Moon
                with_point += air * v_light.xyz * max(exp(-off) - v_light.w, 0.0);
            }
        }
    }
    vec3 color = shown(with_point);
    if (F_SUN) {
        if (!hit) {
            // From the middle of the sun to that of the pixel. Angles this small
            // are their own chords.
            vec3 aside = normalize(d * vec3(1.0, 1.0, B_OVER_A)) - l;
            float pixel = pc.cam_u.w / dir_len; // how large it is, seen from here
            float reach = SUN_RADIUS + pixel;
            if (dot(aside, aside) < reach * reach) {
                // Away from the middle of the picture a pixel is narrower in that
                // direction than across it.
                float narrow = pixel / dir_len;
                float off = max(length(aside), 1e-9);
                float lean = dot(aside, normalize(pc.cam_f.xyz * vec3(1.0, 1.0, B_OVER_A))) / off;
                float along = pixel * sqrt(1.0 - lean * lean);
                // The sun is never less than a pixel wide, or it would come and go
                // between them. Then it is fainter for that.
                float cover = clamp((max(SUN_RADIUS, 0.5 * along) - off) / along + 0.5, 0.0, 1.0);
                float size = max(SUN_RADIUS, 0.5 * pixel) * max(SUN_RADIUS, 0.5 * narrow) + pixel * narrow / 12.0;
                // The covered part of a pixel shows what the output makes of the
                // sun. As large a part of the sun's light would be white as well,
                // and the edge jagged.
                color = mix(color, shown(radiance + air * (sun_e / (PI * size))), cover);
            }
        }
    }
    if (F_MOON) { // in front of the sun
        if (!hit) {
            float sine = length(pc.moon.xyz);
            vec3 m = pc.moon.xyz / sine;
            vec3 off = normalize(d * vec3(1.0, 1.0, B_OVER_A)) - m;
            float pixel = pc.cam_u.w / dir_len;
            // It is never drawn less than 1.4 pixels wide, or it would come and go between them.
            // Then it is fainter for that.
            float radius = max(sine, 0.7 * pixel);
            float reach = radius + pixel;
            // (Twice the square: a chord is longer than the sine, up to that much close to the Moon.)
            if (dot(off, off) < 2.0 * reach * reach) {
                // Across the line of sight its middle is the origin and its radius 1. x points
                // towards the sun, or up if that is behind the viewer, and y to one of the horns.
                float full = -dot(l, m); // the cosine of the phase angle: 1 at full Moon
                vec3 side = l + m * full + pc.cam_u.xyz * 1e-4;
                float slant = length(side);
                mat2x3 axes = mat2x3(side, cross(m, side)) * (1.0 / slant);
                vec2 at = off * axes / radius;
                // A little more than half a pixel. Away from the middle of the picture a pixel is
                // narrower in that direction than across it.
                vec2 lean = normalize(pc.cam_f.xyz * vec3(1.0, 1.0, B_OVER_A)) * axes;
                vec2 h = 0.7 * pixel / radius * sqrt(1.0 - lean * lean);
                // Four rows through the pixel, of which the middle ones count more. In each the
                // dark side goes from one limb to the terminator, and the lit one on to the other. (One
                // after another, and not side by side: that would take 8 more of a GPU's few registers.)
                vec3 sum = vec3(0.0); // how much of the pixel is covered, how much of it is lit, how bright that is
                for (int row = 0; row < 4; ++row) {
                    // (Together a little more than 1. In 32 bits it would be less, and a star that is behind the
                    // Moon would shine through it, if only by a ten-millionth.)
                    float counts = (row == 0 || row == 3 ? 0.4375 : 0.9375) / 2.7499995;
                    float y = at.y + h.y * (0.5 * float(row) - 0.75);
                    float limb = sqrt(max(1.0 - y * y, 0.0));
                    float terminator = -full * limb;
                    float inside = smoothstep(-h.x, h.x, limb - at.x);
                    sum.x += counts * (inside - smoothstep(-h.x, h.x, -limb - at.x));
                    float lit = counts * (inside - smoothstep(-h.x, h.x, terminator - at.x));
                    sum.y += lit;
                    // How high sun and viewer stand over the middle of what is lit of it.
                    float x = 0.5 * (max(terminator, at.x - h.x) + min(limb, at.x + h.x));
                    float eye_up = sqrt(max(limb * limb - x * x, 0.0));
                    float sun_up = max(x * slant + eye_up * full, 0.0);
                    sum.z += lit * sun_up / (sun_up + eye_up + 1e-6);
                }
                float disc = clamp(sum.x, 0.0, 1.0);
                float bright = clamp(sum.y, 0.0, 1.0); // (or a little less than nothing)
                // (Where nothing is lit, `bright` is 0. The driver that tests use makes a number of 0/0
                // with the next clamp, and none of them can see that another GPU need not.)
                float light = 2.0 * pc.moon.w * sum.z / max(bright, 1e-6);
                // The Earth shines on the dark side, the more the thinner the crescent is. To eyes
                // that are used to the night that would be white like the rest. But beside what
                // the sun lights it is never more than a glimmer.
                float dark = 0.5 - 0.5 * full;
                float earthshine = dark * dark * min(EARTHSHINE * sun_e, 0.05 / pc.cam_r.w);
                // As with the sun, the covered part of a pixel shows what the output makes of it. (No
                // mix() here: some drivers work out x + a * (y - x), and then a bright star is still
                // to be seen where all of the pixel is covered.)
                vec3 arrives = air * (sine * sine / (radius * radius));
                for (int i = 0; i < 2; ++i) {
                    float part = i == 0 ? disc : bright;
                    color = color * (1.0 - part) + shown(radiance + arrives * (i == 0 ? earthshine : light)) * part;
                }
            }
        }
    }
    if (OUTPUT_MODE == 1) {
        color = srgb_oetf(color);
    } else if (OUTPUT_MODE == 2) {
        color = pq_oetf(color);
    }
    if (F_DITHER) {
        // Between two steps of the display, as many pixels show the upper one
        // as the value is on its way there. The pattern is just under one step
        // wide: what falls exactly on a step stays there, and black stays
        // black. Green, most of the brightness, goes against red and blue, so
        // that the grain is one of colour more than of brightness. x and y
        // change places because the aurora's samples follow the same pattern.
        float n = grain(gl_FragCoord.yx) - 0.5;
        color += vec3(n, -n, n) * (OUTPUT_STEPS == 255 ? 0.99 / 255.0 : 0.99 / 1023.0);
    }
    o_color = vec4(color, 1.0);
}
