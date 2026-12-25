#version 450
#extension GL_GOOGLE_include_directive : require
// Fills the table of a picture's air (docs/parts/atmosphere.md). Every texel of three small images is a ray
// (air.glsl, `Air`): the first gets the light that comes along it to the viewer out of the air itself, the second that
// out of the haze, both without how much of it is thrown to the viewer's side, and the third what comes through the whole way.

layout(location = 0) out vec4 o_air;
layout(location = 1) out vec4 o_haze;
layout(location = 2) out vec4 o_through;

layout(location = 0) flat in vec4 v_viewer; // (see air.glsl)
layout(location = 1) flat in vec4 v_ends;
layout(location = 2) flat in vec4 v_poles;
// xyz: straight down in x, n, straight up in w  w: the sine of the sun's height over the horizon beside the sun
layout(location = 3) flat in vec4 v_most;

#include "air.glsl"

// Where eight samples of a piece of a ray are, from 0 to 1, and how much each counts (Gauss and Legendre).
const int SAMPLES = 8;
const float AT[SAMPLES] = float[](0.0198550718, 0.1016667613, 0.2372337950, 0.4082826788, 0.5917173212, 0.7627662050, 0.8983332387, 0.9801449282);
const float COUNTS[SAMPLES] = float[](0.0506142681, 0.1111905172, 0.1568533229, 0.1813418917, 0.1813418917, 0.1568533229, 0.1111905172, 0.0506142681);

// How dense air and haze are where |p|^2 - 1 is c.
vec2 density_at(float c) {
    return exp(-height(c) * INV_H);
}

// Between which places a ray is in the planet's shadow: where p . sun < 0 and (p . sun)^2 > c. With s counted from
// its place nearest to the Earth's centre c is s^2 - disc and p . sun is sun.x + sun.y s, so that is
// where a s^2 + 2 h s + k > 0. If nowhere, both are beyond any end.
vec2 shadow(float disc, vec2 sun) {
    float a = sun.y * sun.y - 1.0;
    a = abs(a) < 1e-7 ? -1e-7 : a;
    float h = sun.x * sun.y;
    float k = sun.x * sun.x + disc;
    float d = h * h - a * k;
    // The two places where that changes, without a difference of two like numbers.
    float root = sqrt(max(d, 0.0));
    root = h < 0.0 ? root - h : -root - h;
    vec2 turns = vec2(root / a, k / root);
    turns = vec2(min(turns.x, turns.y), max(turns.x, turns.y));
    // Where the sun is on the horizontal.
    float level = -sun.x / (abs(sun.y) > 1e-6 ? sun.y : 1e-6);
    vec2 dark = d > 0.0 ? turns : vec2(9.0);
    if (a > 0.0) {
        // No real ray: a column beside those that can be seen. It is dark up to a place, or from one on.
        dark = d <= 0.0 ? vec2(-9.0, 9.0) : sun.y < 0.0 && level >= turns.x ? vec2(turns.y, 9.0) : vec2(-9.0, turns.x);
    }
    dark = sun.y > 0.0 ? vec2(dark.x, min(dark.y, level)) : vec2(max(dark.x, level), dark.y);
    return dark.y > dark.x ? dark : vec2(9.0);
}

void main() {
    float c = v_viewer.x;
    float r = v_viewer.y;
    float root_c = sqrt(c);
    vec2 at = gl_FragCoord.xy - 0.5;
    float column = at.x / (COLUMNS - 1.0);
    // The ray at the viewer: b = o . d, and disc = b^2 - c.
    bool ground = at.y < GROUND_ROWS;
    float b, disc;
    float share = 1.0;
    if (ground) {
        float x = v_most.x + at.y / (GROUND_ROWS - 1.0) * (1.0 - v_most.x);
        share = x;
        float root = 0.5 * sqrt(v_most.y) * (1.0 / x - x);
        disc = root * root;
        b = -sqrt(disc + c);
    } else {
        float x = (at.y - GROUND_ROWS) / (SKY_ROWS - 1.0);
        float w = v_most.z * x * x;
        b = w - root_c;
        disc = w * (w - 2.0 * root_c);
    }
    float aside = sqrt(max(1.0 - disc, 0.0)); // how far from the Earth's centre it passes
    vec2 turn = vec2(b, aside) / r; // cosine and sine of its angle to the zenith
    // How the sun stands to it, and the cosine of the angle between the two over the horizon.
    vec2 sun;
    float azimuth;
    if (ground) {
        // From its height over the viewer and its height over the ground: in between it is a straight line.
        float m = straight(v_ends.x + column * v_ends.y);
        float low = -sqrt(disc);
        sun.y = (m - r * v_viewer.z) / (low - b);
        sun.x = m - low * sun.y;
        azimuth = clamp((sun.y - turn.x * v_viewer.z) / max(turn.y * v_viewer.w, 1e-9), -1.0, 1.0);
    } else {
        float m = straight(v_ends.z + column * v_ends.w);
        azimuth = clamp((m - v_most.w) / max(root_c * v_viewer.w / r, 1e-6), -1.0, 1.0);
        sun.y = turn.x * v_viewer.z + turn.y * azimuth * v_viewer.w;
        sun.x = aside * (turn.y * v_viewer.z - turn.x * azimuth * v_viewer.w);
    }
    vec3 light = vec3(0.0);
    vec3 haze = vec3(0.0);
    vec3 through = vec3(1.0);
    // Where it comes into the air, or begins at the viewer, and where it leaves it or hits the ground. (A ray that passes
    // above all of the air leaves it no later than it comes there.)
    float leaves = sqrt(max(disc + R_TOP2_M1, 0.0));
    vec2 ends = vec2(max(-leaves, b), ground ? -sqrt(disc) : leaves);
    if (ends.y > ends.x) {
        // The z of its direction, and of its lowest place: that is where most of the air is. A texel stands for two rays, one on
        // each side of the sun. Theirs are the sum and the difference of two numbers, and the mean of their squares is
        // used here.
        vec2 dz = vec2(turn.x * v_poles.x + turn.y * azimuth * v_poles.y, turn.y * sqrt(max(1.0 - azimuth * azimuth, 0.0)) * v_poles.z);
        vec2 z = vec2(r * v_poles.x, 0.0) + dz * (clamp(0.0, ends.x, ends.y) - b);
        // The Earth is flatter than a ball: heights are this much of |p| - 1 there. They are the same along a ray past a ball
        // if all lengths are the root of that shorter.
        float lower = 1.0 - HALF_E2 * dot(z, z);
        float shorter = sqrt(lower);
        disc *= lower;
        ends *= shorter;
        // How long one unit is along the ray, and on the way to the sun, in a.
        vec2 unit = vec2(sqrt(1.0 - 2.0 * HALF_E2 * dot(dz, dz)), v_poles.w) / shorter;
        // From here on it goes up from its lowest place, a ray to the ground backwards. So the ground is never between
        // a place on it and space, and how deep the air is between two places is a difference of two ways to space.
        ends = ground ? -ends.yx : ends;
        sun *= vec2(shorter, ground ? -1.0 : 1.0);
        // The end that is nearer to the viewer, and how deep the air is above it.
        float end = ground ? ends.y : ends.x;
        float c_end = max(end * end - disc, 0.0);
        vec3 viewer = depth_to_space(vec2(end, -disc), 1.0, density_at(c_end));

        // The way before the shadow of the planet, and that after it, are both cut at their lowest places. In between the
        // light changes slowly, and a few samples do. They lie evenly in the logarithm of the way from there, counted in
        // this length, on which the ray climbs 8 km from its lowest place.
        float low = abs(clamp(0.0, ends.x, ends.y));
        float climb = sqrt(low * low + 16.0 * KM) - low;
        vec2 dark = clamp(shadow(disc, sun), ends.x, ends.y);
        for (int part = 0; part < 4; ++part) {
            vec2 piece = part < 2 ? vec2(ends.x, dark.x) : vec2(dark.y, ends.y);
            float near = clamp(0.0, piece.x, piece.y);
            float way = (((part & 1) == 0 ? piece.x : piece.y) - near) / climb;
            if (way == 0.0) {
                continue;
            }
            way = sign(way) * log(abs(way) + sqrt(way * way + 1.0));
            for (int i = 0; i < SAMPLES; ++i) {
                float e = 0.5 * exp(way * AT[i]);
                float s = near + climb * (e - 0.25 / e);
                float ds = climb * abs(way) * COUNTS[i] * (e + 0.25 / e);
                float cs = max(s * s - disc, 0.0);
                vec2 there = density_at(cs);
                vec3 depth = unit.x * abs(viewer - depth_to_space(vec2(s, -disc), 1.0, there));
                float b_sun = sun.x + sun.y * s;
                depth += unit.y * depth_to_space(vec2(b_sun, cs - b_sun * b_sun), 1.0, there);
                vec3 comes = extinction(depth) * ds;
                light += comes * there.x;
                haze += comes * there.y;
            }
        }
        light *= TURN_R * (unit.x * STORED);
        haze *= TURN_M * unit.x * STORED;
        // (The other end comes last: what is not needed in between does not have to be kept.)
        end = ground ? ends.x : ends.y;
        c_end = max(end * end - disc, 0.0);
        through = extinction(unit.x * abs(viewer - depth_to_space(vec2(end, -disc), 1.0, density_at(c_end))));
    }
    o_air = vec4(stored(light, share), 0.0);
    o_haze = vec4(stored(haze, share), 0.0);
    o_through = vec4(through, 0.0);
}
