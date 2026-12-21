#version 450
// Globe pass, fragment stage: exact WGS84 ellipsoid by ray casting, optional
// graticule, optional atmosphere, and the output transform.
//
// Every optional part is behind a specialization constant. With a part's
// constant off no path in the SPIR-V leads to its code, so it never runs
// (tests/e2e/tests/rules.rs proves it on the shipped binary). Whether the
// driver also drops the dead code from the compiled program is up to it.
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

layout(push_constant, std430) uniform Push {
    vec4 cam_o; // xyz: camera in unit space        w: |o|^2 - 1 (computed in f64)
    vec4 cam_r; // xyz: right * tan(fov_x / 2)      w: exposure
    vec4 cam_u; // xyz: up * tan(fov_y / 2)         w: angular size of one pixel
    vec4 cam_f; // xyz: forward                     w: unused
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
                radiance = inscatter + ground * extinction(depth);
            }
        }
    }

    vec3 color = radiance * pc.cam_r.w;
    if (OUTPUT_MODE == 1) {
        color = srgb_oetf(tonemap_aces(color));
    } else if (OUTPUT_MODE == 2) {
        // BT.709 -> BT.2020 primaries; scene 1.0 = 203 cd/m^2 (BT.2408 reference white).
        const mat3 TO_2020 = mat3(0.6274, 0.0691, 0.0164, 0.3293, 0.9195, 0.0880, 0.0433, 0.0114, 0.8956);
        color = pq_oetf(TO_2020 * color * (203.0 / 10000.0));
    }
    o_color = vec4(color, 1.0);
}
