#version 450
// Buildings, fragment stage: the light that a surface gives back, through the air, as the output shows
// it. From `grain` to `shown` this is what globe.frag does, but for the exposure, which is in all light
// here already: a wall and the ground beside it are parts of one picture. (tests/e2e/tests/street.rs
// holds the two texts against each other.)

layout(constant_id = 0) const bool F_ATMOSPHERE = true;
layout(constant_id = 1) const bool ROUND = false; // see house.vert
layout(constant_id = 2) const int OUTPUT_MODE = 0;
layout(constant_id = 3) const bool F_DITHER = true;
layout(constant_id = 4) const int OUTPUT_STEPS = 255;

layout(location = 0) flat in vec3 v_face;
layout(location = 1) centroid in vec4 v_round;
layout(location = 2) centroid in vec3 v_clear;
layout(location = 3) centroid in vec3 v_haze;
layout(location = 0) out vec4 o_color;

// A fixed pattern over the screen, between 0 and 1, that takes every value
// equally often, also among any few neighbours ("interleaved gradient noise",
// Jimenez 2014).
float grain(vec2 pixel) {
    return fract(52.9829189 * fract(dot(pixel, vec2(0.06711056, 0.00583715))));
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
    vec3 light = clamp(radiance, -65504.0, 65504.0);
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
    vec3 radiance = ROUND ? v_round.xyz + v_face * max(v_round.w, 0.0) : v_face;
    if (F_ATMOSPHERE) {
        radiance = v_haze + radiance * v_clear;
    }
    // (The exposure is in all light already.)
    vec3 color = shown(radiance);
    if (OUTPUT_MODE == 1) {
        color = srgb_oetf(color);
    } else if (OUTPUT_MODE == 2) {
        color = pq_oetf(color);
    }
    if (F_DITHER) {
        // The same pattern as on the globe.
        float n = grain(gl_FragCoord.yx) - 0.5;
        color += vec3(n, -n, n) * (OUTPUT_STEPS == 255 ? 0.99 / 255.0 : 0.99 / 1023.0);
    }
    o_color = vec4(color, 1.0);
}
