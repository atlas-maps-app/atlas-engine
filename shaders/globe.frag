#version 450
// Globe pass, fragment stage: exact WGS84 ellipsoid by ray casting, optional
// graticule, optional atmosphere, optional aurora, the output transform, and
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
layout(constant_id = 3) const int SUN_STEPS = 4;
// 0: scene-linear (float target)  1: SDR, sRGB-encoded  2: HDR10, BT.2020 PQ
layout(constant_id = 4) const int OUTPUT_MODE = 0;
layout(constant_id = 5) const bool F_AURORA = true;
layout(constant_id = 6) const int AURORA_STEPS = 24;
layout(constant_id = 7) const bool F_DITHER = true;

layout(push_constant, std430) uniform Push {
    vec4 cam_o; // xyz: camera in unit space        w: |o|^2 - 1 (computed in f64)
    vec4 cam_r; // xyz: right * tan(fov_x / 2)      w: exposure
    vec4 cam_u; // xyz: up * tan(fov_y / 2)         w: angular size of one pixel
    vec4 cam_f; // xyz: forward                     w: Kp and time (see atlas_globe::pack_sky)
    vec4 sun;   // xyz: direction to the sun (ECEF) w: sun illuminance
} pc;

layout(location = 0) in vec3 v_dir;
layout(location = 0) out vec4 o_color;

const float PI = 3.14159265358979;
const float WGS84_A = 6378137.0;
const float A_OVER_B = 1.0033640898209764;
const float B_OVER_A = 0.9966471893352525;
const float HALF_E2 = 0.0033471899950706583; // half the first eccentricity squared

// Surface look until real data layers exist (keep in sync with atlas_globe).
const vec3 ALBEDO = vec3(0.020, 0.060, 0.140);
const vec3 GRATICULE_COLOR = vec3(0.90, 0.90, 0.90);
const float GRATICULE_OPACITY = 0.6;
const float GRATICULE_STEP = PI / 18.0; // 10 degrees
const float GRATICULE_MAX_LAT = 1.48352986; // 85 degrees: meridians stop here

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
const float KM = 1000.0 / WGS84_A;
const float AURORA_LO = 1.0 + 80.0 * KM;
const float AURORA_HI = 1.0 + 330.0 * KM;

// A fixed pattern over the screen, between 0 and 1, that takes every value
// equally often, also among any few neighbours ("interleaved gradient noise",
// Jimenez 2014).
float grain(vec2 pixel) {
    return fract(52.9829189 * fract(dot(pixel, vec2(0.06711056, 0.00583715))));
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

// Optical depth from p towards the sun, to the top of the atmosphere. `lu` is
// the sun direction in unit space, `k` the length of one unit of it (in a).
// `lit` is false when the planet blocks the sun.
vec3 sun_depth(vec3 p, vec3 lu, float k, out bool lit) {
    float b = dot(p, lu);
    float r2 = dot(p, p);
    lit = !(b < 0.0 && b * b - (r2 - 1.0) > 0.0);
    if (!lit) {
        return vec3(0.0); // nobody uses the depth of a blocked path
    }
    float t1 = -b + sqrt(max(b * b - (r2 - R_TOP * R_TOP), 0.0));
    vec3 acc = vec3(0.0);
    // Samples are spaced quadratically: density is highest near p.
    float inv_n = 1.0 / float(SUN_STEPS);
    for (int j = 0; j < SUN_STEPS; ++j) {
        float u0 = float(j) * inv_n;
        float u1 = float(j + 1) * inv_n;
        float um = (float(j) + 0.5) * inv_n;
        vec3 q = p + lu * (t1 * um * um);
        acc += density(altitude(q)) * (u1 * u1 - u0 * u0);
    }
    return acc * (t1 * k);
}

const float AURORA_POLEWARD = 14.0; // degrees from the pole that the oval never comes nearer than

float aurora_reach(float kp) {
    return 23.5 + 2.04 * kp; // its edge towards the equator at midnight, degrees from the pole
}

// Whether the oval can be anywhere on the way from pa to pb. Seen from the
// Earth's centre the distance to the pole changes at most as fast as the
// direction, which bounds it from both sides on the way.
bool aurora_between(vec3 pa, vec3 pb, float kp) {
    vec3 qa = normalize(pa * vec3(1.0, 1.0, B_OVER_A));
    vec3 qb = normalize(pb * vec3(1.0, 1.0, B_OVER_A));
    float sum = acos(min(abs(dot(qa, DIPOLE)), 1.0)) + acos(min(abs(dot(qb, DIPOLE)), 1.0));
    float way = acos(clamp(dot(qa, qb), -1.0, 1.0)) + 0.01;
    return sum - way < radians(2.0 * aurora_reach(kp)) && sum + way > radians(2.0 * AURORA_POLEWARD);
}

// What the aurora is like at p. x: its strength, 1 on average along the middle
// of the oval at midnight, and negative outside, where nothing else is known.
// y: counts curtains, sheets that stand 2.2 degrees apart, folded and
// drifting; whole numbers lie between two of them. z: the angle around the
// pole from magnetic midnight. w: height in km. `night` and `east` span the
// plane of the magnetic equator, `night` towards magnetic midnight. Every
// frequency around the pole and in time is whole, so nothing jumps.
vec4 aurora_at(vec3 p, vec3 night, vec3 east, float kp, float phase) {
    vec3 q = normalize(p * vec3(1.0, 1.0, B_OVER_A));
    float h = altitude(p) / KM;
    float colat = degrees(acos(min(abs(dot(q, DIPOLE)), 1.0))); // from the nearer magnetic pole
    vec2 a = vec2(dot(q, night), dot(q, east));
    float noon = 0.5 - 0.5 * a.x / max(length(a), 1e-6); // 0 at magnetic midnight, 1 at noon
    // The oval reaches further from the pole at night than by day.
    float edge = aurora_reach(kp) - (8.0 + 0.7 * kp) * noon;
    float inner = AURORA_POLEWARD + 5.0 * (1.0 - noon);
    float u = (edge - colat) / (edge - inner);
    if (u <= 0.0 || u >= 1.0) {
        return vec4(-1.0, 0.0, 0.0, h);
    }
    float band = smoothstep(0.0, 0.3, u) * (1.0 - smoothstep(0.6, 1.0, u)) * (1.0 - 0.75 * noon);
    float phi = atan(a.y, a.x);
    float fold = 0.60 * sin(7.0 * phi + 3.0 * phase) + 0.30 * sin(19.0 * phi - 7.0 * phase + 2.0 * sin(5.0 * phi + phase))
        + 0.10 * sin(67.0 * phi + 19.0 * phase + 2.0 * sin(23.0 * phi - 5.0 * phase))
        + 0.03 * sin(251.0 * phi - 41.0 * phase + 2.0 * sin(89.0 * phi + 13.0 * phase));
    // Some stretches are active, others faint.
    float lively = 1.0 + 0.6 * sin(4.0 * phi - 2.0 * phase + 1.7 * sin(3.0 * phi)) * sin(11.0 * phi + 5.0 * phase);
    return vec4(band * lively, (edge - colat) / 2.2 + fold, phi, h);
}

// How wide everything is as seen through one pixel: a pixel's size widens the
// profiles and keeps their light, so that nothing shimmers from far away.
struct Widths {
    float sheet;  // half the thickness of a curtain, of the distance between two
    float sharp;  // 1: curtains are told apart, 0: they blur into their average
    float ray;    // variance of the angle around the pole within the pixel
    float height; // scale height of the light in a curtain, km
    float peak;   // and where it is brightest
    float red;    // half the thickness of the red layer, km
};

// `pixel` is its size in km at the aurora, `rise` the share of it that is height.
Widths widths(float pixel, float rise) {
    float across = pixel / 244.0; // km from one curtain to the next
    float up = min(pixel * rise, 40.0); // more would reach out of the layer, and lose light
    // Variances add: a pixel is a box, curtains across and the red layer are
    // (1 - x^2)^2, a curtain's height is a Gumbel distribution. Means stay.
    float height = sqrt(14.0 * 14.0 + 0.0507 * up * up);
    return Widths(min(sqrt(0.09 * 0.09 + 0.583 * across * across), 0.5), 1.0 - smoothstep(0.5, 1.0, across), pixel * pixel / (12.0 * 2500.0 * 2500.0),
        height, 114.0 - 0.5772 * (height - 14.0), sqrt(100.0 * 100.0 + 0.583 * up * up));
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
float curtain_below(float h, Widths w) {
    return exp(-exp((w.peak - h) / w.height));
}

// Mean light between two points of the ray that are `way` km apart, per
// kilometre of path and per kilorayleigh of activity.
vec3 aurora_light(vec4 a, vec4 b, float way, float kp, float phase, Widths w) {
    if (max(a.x, b.x) <= 0.0) {
        return vec3(0.0);
    }
    a.yz = a.x < 0.0 ? b.yz : a.yz;
    b.yz = b.x < 0.0 ? a.yz : b.yz;
    a.x = max(a.x, 0.0);
    b.x = max(b.x, 0.0);
    float ds = b.y - a.y;
    float mid = a.y + 0.5 * ds;
    float reach = max(0.5 * abs(ds), 0.002);
    float sheets = mix(1.0, (curtains(mid + reach, w.sheet) - curtains(mid - reach, w.sheet)) / (2.0 * reach), w.sharp);
    // Where on the way, 0 to 1, the line of sight is inside the nearest
    // curtain. The light comes from there: from this height and, for the rays
    // that stand in the curtain, this place around the pole. So both stay
    // sharp however far apart the samples are.
    float inv = 1.0 / max(abs(ds), 1e-5);
    float meet = clamp((floor(mid) + 0.5 - a.y) * inv * sign(ds), 0.0, 1.0);
    float half_way = max(w.sheet * inv, smoothstep(0.5, 1.0, abs(ds)));
    float x0 = max(meet - half_way, 0.0);
    float x1 = min(meet + half_way, 1.0);
    float at = 0.5 * (x0 + x1);
    float turn = b.z - a.z;
    turn -= 2.0 * PI * round(turn / (2.0 * PI));
    float phi = a.z + turn * at;
    // Two sets of rays, 38 and 8 km apart on average, that bunch up and spread
    // out. Each fades by itself where the way through the curtain, or a pixel,
    // passes over several.
    float part = x1 - x0;
    float bunch = 173.0 * phi + 31.0 * phase;
    vec2 often = vec2(414.0, 1988.0) + 692.0 * cos(bunch);
    vec2 wave = cos(vec2(414.0, 1988.0) * phi + 4.0 * sin(bunch) + vec2(23.0, -23.0) * phase);
    wave *= exp(-0.5 * (turn * turn * part * part / 28.0 + w.ray) * often * often);
    float rays = 1.0 + 0.35 * (wave.x - wave.y);
    // Near its middle a curtain is brighter than at its rims, so its light
    // comes from less than its thickness: sqrt(3/7) of it.
    part *= part < 1.0 ? 0.655 : 1.0;
    float dh = b.w - a.w;
    // The way is straight and the Earth is not: in between it is lower than on
    // a line from end to end, by a kilometre in 220 and by 78 in 2000.
    float sag = way * way / (2.0 * 6400.0);
    float h = a.w + dh * at - sag * at * (1.0 - at);
    float up = max(0.5 * abs(dh - sag * (1.0 - 2.0 * at)) * part, 0.25);
    float glow = (curtain_below(h + up, w) - curtain_below(h - up, w)) / (2.0 * up);
    h = a.w + 0.5 * dh;
    up = max(0.5 * abs(dh), 0.25);
    float red = (0.02 + 0.015 * kp) * (bump_below((h + up - 230.0) / w.red) - bump_below((h - up - 230.0) / w.red)) / (2.0 * up);
    return mix(a.x, b.x, at) * sheets * rays * glow * KR_CURTAIN + 0.5 * (a.x + b.x) * red * KR_RED;
}

vec3 tonemap_aces(vec3 x) {
    // Narkowicz fit of the ACES filmic curve.
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
}

vec3 srgb_oetf(vec3 x) {
    return mix(1.055 * pow(x, vec3(1.0 / 2.4)) - 0.055, 12.92 * x, lessThanEqual(x, vec3(0.0031308)));
}

vec3 pq_oetf(vec3 y) {
    // SMPTE ST 2084; y is luminance / 10000 cd/m^2.
    const float M1 = 0.1593017578125, M2 = 78.84375;
    const float C1 = 0.8359375, C2 = 18.8515625, C3 = 18.6875;
    vec3 p = pow(clamp(y, 0.0, 1.0), vec3(M1));
    return pow((C1 + C2 * p) / (1.0 + C3 * p), vec3(M2));
}

void main() {
    vec3 o = pc.cam_o.xyz;
    float c = pc.cam_o.w;
    float dir_len = length(v_dir);
    vec3 d = v_dir / dir_len;
    vec3 l = pc.sun.xyz;
    float sun_e = pc.sun.w;

    // Ray / unit sphere. `c` arrives f64-accurate, and the near root uses the
    // cancellation-free form c / (-b + sqrt(disc)).
    float b = dot(o, d);
    float disc = b * b - c;
    bool hit = disc > 0.0 && b < 0.0;
    float t_ground = 0.0;
    vec3 ground = vec3(0.0);
    vec3 s = vec3(0.0);
    if (hit) {
        t_ground = c / (-b + sqrt(disc));
        s = o + d * t_ground;
        // Geodetic normal: gradient of the ellipsoid, back in ECEF.
        vec3 n = normalize(s * vec3(1.0, 1.0, A_OVER_B));
        vec3 albedo = ALBEDO;
        if (F_GRATICULE) {
            float lat = atan(s.z * A_OVER_B, length(s.xy)); // geodetic
            float lon = atan(s.y, s.x);
            // Analytic pixel footprint on the sphere: no screen derivatives,
            // so it does not depend on how a GPU forms them.
            float cos_i = max(-dot(d, s), 0.05);
            float w = max(t_ground * pc.cam_u.w / (dir_len * cos_i), 1e-9);
            float d_lat = abs(lat - round(lat / GRATICULE_STEP) * GRATICULE_STEP);
            float d_lon = abs(lon - round(lon / GRATICULE_STEP) * GRATICULE_STEP) * cos(lat);
            float dist = abs(lat) < GRATICULE_MAX_LAT ? min(d_lat, d_lon) : d_lat;
            float line = clamp(1.5 - dist / w, 0.0, 1.0);
            albedo = mix(albedo, GRATICULE_COLOR, line * GRATICULE_OPACITY);
        }
        ground = albedo * (sun_e / PI) * max(dot(n, l), 0.0);
    }

    vec3 radiance = ground;
    vec3 air = vec3(1.0); // what the atmosphere lets through along the whole ray
    float air_from = 0.0; // and where along the ray it begins and ends
    float air_to = 0.0;
    if (F_ATMOSPHERE) {
        // The sun in unit space: marching and the planet's shadow use it.
        vec3 ls = l * vec3(1.0, 1.0, A_OVER_B);
        vec3 lu = normalize(ls);
        // The real (ECEF) direction of view, |S^-1 d| / a long.
        vec3 de = d * vec3(1.0, 1.0, B_OVER_A);
        // Length of one unit-space unit, in a: along the view ray, along the sun ray.
        vec2 k = vec2(length(de), 1.0 / length(ls));
        // Segment of the ray inside the atmosphere shell.
        float disc_top = b * b - (c - R_TOP2_M1);
        if (disc_top > 0.0) {
            float sq = sqrt(disc_top);
            float t0 = max(-b - sq, 0.0);
            float t1 = hit ? t_ground : -b + sq;
            if (t1 > t0) {
                float ds = (t1 - t0) / float(VIEW_STEPS);
                vec3 depth = vec3(0.0); // optical depth from the camera so far
                vec3 sum_r = vec3(0.0);
                vec3 sum_m = vec3(0.0);
                for (int i = 0; i < VIEW_STEPS; ++i) {
                    vec3 p = o + d * (t0 + (float(i) + 0.5) * ds);
                    vec3 rho = density(altitude(p)) * (ds * k.x);
                    bool lit;
                    vec3 to_sun = sun_depth(p, lu, k.y, lit);
                    if (lit) {
                        vec3 tr = extinction(depth + 0.5 * rho + to_sun);
                        sum_r += tr * rho.x;
                        sum_m += tr * rho.y;
                    }
                    depth += rho;
                }
                // Scattering angle between the real directions of view and of the sun.
                float mu = dot(normalize(de), l);
                float phase_r = 3.0 / (16.0 * PI) * (1.0 + mu * mu);
                float phase_m = (1.0 - MIE_G * MIE_G) / (4.0 * PI * pow(1.0 + MIE_G * MIE_G - 2.0 * MIE_G * mu, 1.5));
                vec3 inscatter = sun_e * (sum_r * BETA_R * phase_r + sum_m * (BETA_M_SCA * phase_m));
                if (hit) {
                    // Sunlight is attenuated on its way down to the ground too.
                    bool lit;
                    vec3 to_sun = sun_depth(s, lu, k.y, lit);
                    ground *= lit ? extinction(to_sun) : vec3(0.0);
                }
                air = extinction(depth);
                air_from = t0;
                air_to = t1;
                radiance = inscatter + ground * air;
            }
        }
    }
    if (F_AURORA) {
        float kp = floor(pc.cam_f.w / 1024.0) * 0.1;
        float phase = (pc.cam_f.w - floor(pc.cam_f.w / 1024.0) * 1024.0) * (2.0 * PI / 1024.0);
        float disc_hi = b * b - (c - (AURORA_HI * AURORA_HI - 1.0));
        if (disc_hi > 0.0) {
            vec3 night = normalize(DIPOLE * dot(l, DIPOLE) - l);
            vec3 east = cross(DIPOLE, night);
            // Where the ray is between the two spheres: before the lower one,
            // and after it. The ground ends it.
            float far = sqrt(disc_hi);
            float end = hit ? t_ground : -b + far;
            float disc_lo = b * b - (c - (AURORA_LO * AURORA_LO - 1.0));
            float near = disc_lo > 0.0 ? sqrt(disc_lo) : 0.0;
            vec4 span = vec4(max(-b - far, 0.0), end, end, end);
            if (disc_lo > 0.0) {
                span.y = min(-b - near, end);
                span.z = max(-b + near, 0.0);
            }
            float km = length(d * vec3(1.0, 1.0, B_OVER_A)) / KM; // per unit along the ray
            // Kilorayleighs straight up under an average stretch of the oval,
            // relative to the sun like everything else.
            float brightness = 0.5 * pow(10.0, 0.25 * kp) * sun_e / PI;
            // Every pixel takes its samples a little earlier or later than its
            // neighbours do, by up to half a step. What few samples get wrong
            // then is fine grain instead of stripes across the picture.
            float shift = grain(gl_FragCoord.xy) - 0.5;
            vec3 light = vec3(0.0);
            for (int part = 0; part < 2; ++part) {
                vec2 t = part == 0 ? span.xy : span.zw;
                if (t.y <= t.x || !aurora_between(o + d * t.x, o + d * t.y, kp)) {
                    continue;
                }
                // Most of the light is low in the layer: the samples lie
                // closer together near the lowest point of the stretch.
                float lowest = clamp((-b - t.x) / (t.y - t.x), 0.0, 1.0);
                vec3 low = o + d * mix(t.x, t.y, lowest);
                float up = dot(d, normalize(low));
                Widths w = widths(km * mix(t.x, t.y, lowest) * pc.cam_u.w / dir_len, sqrt(max(1.0 - up * up, 0.0)));
                vec4 last = aurora_at(o + d * t.x, night, east, kp, phase);
                float from = t.x;
                for (int i = 1; i <= AURORA_STEPS; ++i) {
                    float s = i < AURORA_STEPS ? (float(i) + shift) / float(AURORA_STEPS) : 1.0;
                    float x = s - lowest;
                    float to = lowest + x * abs(x) / max(x < 0.0 ? lowest : 1.0 - lowest, 1e-6);
                    to = t.x + (t.y - t.x) * mix(s, to, 0.75);
                    vec4 next = aurora_at(o + d * to, night, east, kp, phase);
                    vec3 seen = from + to > air_from + air_to ? air : vec3(1.0);
                    light += seen * aurora_light(last, next, (to - from) * km, kp, phase, w) * (to - from);
                    last = next;
                    from = to;
                }
                radiance += light * (km * brightness);
                light = vec3(0.0);
            }
        }
    }

    vec3 color = radiance * pc.cam_r.w;
    if (F_AURORA && OUTPUT_MODE == 1) {
        color = max(color, vec3(0.0)); // sRGB cannot show a spectral red
    }
    if (OUTPUT_MODE == 1) {
        color = srgb_oetf(tonemap_aces(color));
    } else if (OUTPUT_MODE == 2) {
        // BT.709 -> BT.2020 primaries; scene 1.0 = 203 cd/m^2 (BT.2408 reference white).
        const mat3 TO_2020 = mat3(0.6274, 0.0691, 0.0164, 0.3293, 0.9195, 0.0880, 0.0433, 0.0114, 0.8956);
        color = pq_oetf(TO_2020 * color * (203.0 / 10000.0));
    }
    if (F_DITHER) {
        // Between two steps of the display, as many pixels show the upper one
        // as the value is on its way there. The pattern is just under one step
        // wide: what falls exactly on a step stays there, and black stays
        // black. Green, most of the brightness, goes against red and blue, so
        // that the grain is one of colour more than of brightness. x and y
        // change places because the aurora's samples follow the same pattern.
        float n = grain(gl_FragCoord.yx) - 0.5;
        color += vec3(n, -n, n) * (OUTPUT_MODE == 1 ? 0.99 / 255.0 : 0.99 / 1023.0);
    }
    o_color = vec4(color, 1.0);
}
