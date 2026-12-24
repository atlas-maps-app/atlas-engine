#version 450
// Globe pass, vertex stage: one screen-covering triangle, no vertex buffers.
// Emits how far the view ray of each corner goes aside on every step ahead, in
// "unit space", the space in which the WGS84 ellipsoid is the unit sphere. That is
// linear in screen position, and as small as the picture's angle is: what a GPU
// rounds when it interpolates is small with it (globe.frag, `main`).
//
// With points of light in the sky (docs/parts/planets.md) there is one more
// triangle for each of them, just large enough for its light. The fragment stage
// is the same for all: a pixel with a point in it shows what it shows without,
// and that light. Off, that is as absent here as it is there. A planet comes with
// the constants below. Stars (docs/parts/stars.md) are in a buffer, and one draw
// has as many as can be seen: from vertex 3 on, three for each.

layout(constant_id = 0) const bool F_ATMOSPHERE = true;
layout(constant_id = 8) const bool F_SUN = true;
layout(constant_id = 14) const bool F_MOON = true;
layout(constant_id = 15) const bool F_POINTS = true;
// The light that nobody sees any more on this output, for a white of 1
// (atlas_globe::look::unseen).
layout(constant_id = 16) const float FAINTEST = 3e-4;
layout(constant_id = 17) const bool F_STARS = true; // not without points

layout(push_constant, std430) uniform Push {
    vec4 cam_o; // where the viewer is              (see globe.frag)
    vec4 cam_r; // xyz: right * tan(fov_x / 2)      w: exposure
    vec4 cam_u; // xyz: up * tan(fov_y / 2)         w: angular size of one pixel
    vec4 cam_f; // xyz: forward                     w: unused
    vec4 sun;   // xyz: direction to the sun (ECEF) w: sun illuminance
    vec4 moon, moonlight; // see globe.frag
    // Only with points. Where one is (ECEF), as long as its light is in a pixel right
    // there. No light: this is the triangle that covers the screen.
    vec3 point;
    // Four numbers of 8 bits: how much red, green and blue there is in that light,
    // in hundredths of what sunlight has, and how many pixels of this screen look
    // like one, in 15ths (no fewer than 1.4: atlas_globe::points).
    uint look;
    // For stars these four are how the sky is turned: a quaternion, whose square is
    // that number of pixels.
} pc;

// The brightest first (atlas_geo::stars). Three floats: where it is by the Earth's
// equator of the year 2000, as long as it is bright, as a part of the sun's light.
// And its colour as in `look`.
layout(set = 1, binding = 0, std430) readonly buffer Stars {
    uvec4 star[];
};

out gl_PerVertex {
    vec4 gl_Position;
};
layout(location = 0) out vec3 v_aside;
// How far away the point is. At a distance of 1 a pixel gets 1/e of its light.
layout(location = 1) out vec2 v_away;
// xyz: that light  w: how much of it is so little that nobody sees it
layout(location = 2) flat out vec4 v_light;
// The same for its glare: what is too bright for the screen scatters in the eye.
layout(location = 3) flat out vec4 v_glare;

// Of glare nobody misses this much: a step and a half on the screen.
const float FAINTEST_GLARE = 2e-3;
// And no point is brighter than this, or it would fill the picture through a long lens.
// To the naked eye Venus is as bright, and no star is.
const float BRIGHTEST = 2000.0;

const float FAR = 1.0, AHEAD = 2.0; // see globe.frag

void main() {
    int corner = gl_VertexIndex;
    if (F_STARS) {
        corner %= 3;
    }
    vec2 around = vec2(float((corner << 1) & 2), float(corner & 2)) * 2.0 - 1.0;
    vec2 ndc = around;
    vec3 r = pc.cam_r.xyz, u = pc.cam_u.xyz, f = pc.cam_f.xyz;
    if (F_POINTS) {
        v_away = vec2(0.0);
        v_light = vec4(0.0);
        v_glare = vec4(0.0);
        // Pixels are square where the Earth is no unit sphere.
        const vec3 TO_ECEF = vec3(1.0, 1.0, 0.9966471893352525);
        vec3 right = r * TO_ECEF, above = u * TO_ECEF, front = f * TO_ECEF;
        vec3 to = pc.point + 1e-18; // (so that it is a direction without a point, too)
        float most = length(pc.point);
        vec4 look = unpackUnorm4x8(pc.look);
        float pixel = 255.0 / 15.0 * look.w * pc.cam_u.w; // of an ordinary screen
        if (F_STARS) {
            if (gl_VertexIndex > 2) {
                uvec4 it = star[gl_VertexIndex / 3 - 1];
                vec4 turn = vec4(pc.point, uintBitsToFloat(pc.look));
                float fine = dot(turn, turn);
                to = uintBitsToFloat(it.xyz);
                float light = length(to);
                to += cross(turn.xyz, cross(turn.xyz, to) + turn.w * to) * (2.0 / fine);
                look = unpackUnorm4x8(it.w);
                pixel = fine * pc.cam_u.w;
                // As atlas_globe::points does it for planets.
                float z = dot(to, front) / light;
                most = z > 0.001 ? light * pc.sun.w / (0.5 * 3.14159265 * pixel * pixel * z * z * z) : 0.0;
                ndc = vec2(2.0); // all three corners: there is no triangle
            }
        }
        to = normalize(to);
        most = min(most * pc.cam_r.w, BRIGHTEST); // from here on as on the screen
        // Where in the picture it is. (Of what is not ahead there is no light.)
        vec2 half_a_screen = vec2(length(right), length(above));
        vec2 at = vec2(dot(to, right), -dot(to, above)) / (half_a_screen * half_a_screen * max(dot(to, front), 1e-3));
        // How much of the light comes through the air, roughly. `way` is through how much of it, in
        // units of all that is above the ground. For who looks up that follows from how steeply, and
        // from how high he stands: 1/e of it is left for every 8 km. For who looks down it is most
        // around the lowest point of the way, 35 units on either side if that is on the ground.
        // (Without air there is the Earth below the ground, and nothing above it. Of who is far away
        // it is known where the ray passes the Earth, as in globe.frag.)
        vec3 aside = at.x * r - at.y * u, ray = f + aside;
        bool is_far = pc.cam_o.w > FAR;
        float ahead = is_far ? pc.cam_o.w - AHEAD : 0.0;
        vec3 o = pc.cam_o.xyz + aside * ahead;
        float c = is_far ? dot(o, o) - 1.0 : max(pc.cam_o.w, 1e-8);
        float b = dot(o, normalize(ray));
        float down = ahead * length(ray) - b; // how far ahead the lowest point is
        float up = min(down, 0.0);
        float way = exp(min(((down > 0.0 ? b * b : 0.0) - c) * (F_ATMOSPHERE ? 398.6 : 1e9), 9.0));
        way *= (1.0 + clamp(35.0 * down, 0.0, 1.0)) / sqrt(up * up + 8e-4);
        vec3 comes = exp(-way * vec3(0.05, 0.12, 0.26));
        // (The fragment stage knows better what the air does to the light itself, and where the
        // Earth begins. Here it is about glare, and about what certainly nobody sees.)
        if (most * (F_ATMOSPHERE ? comes.x : 1.0) > FAINTEST) {
            // Eyes see no colour in what is faint.
            vec3 color = mix(vec3(1.0), look.xyz * 2.55, min(0.25 * most, 1.0)) / pc.cam_r.w;
            v_light = vec4(color * most, FAINTEST / most);
            float reach = -log(v_light.w); // the square of how far away there is as little
            // Behind sun and Moon there is no light, and no glare.
            if (F_SUN) {
                comes *= step(dot(to, pc.sun.xyz), 0.99998919);
            }
            if (F_MOON) {
                comes *= step(length(pc.moon.xyz), distance(to, normalize(pc.moon.xyz)));
            }
            // (A little more than white, so that nothing is divided by 0. Nobody would see that glare.)
            if (most * comes.y > 1.002) {
                // See globe.frag for how it spreads, and for why there is no pow().
                float over = 0.8685 * (most - 1.0 / comes.y);
                v_glare = vec4(color * comes * over, FAINTEST_GLARE / (over * comes.y));
                reach = max(reach, exp2(-0.66667 * log2(v_glare.w)) - 8.927);
            }
            // The circle around the light in which there is more than that, and
            // around it the same triangle as that of the screen: the largest
            // circle in that one has its middle at 0.1716 and is 1.1716 wide.
            v_away = (around - 0.1716) * (0.8535 * sqrt(reach));
            // The light spreads like a bell, with a standard deviation of half a pixel.
            ndc = at + v_away * (0.7071 * pixel) / half_a_screen;
        }
    }
    // Vulkan clip space has +y down; the camera's up is towards -y.
    v_aside = ndc.x * r - ndc.y * u;
    gl_Position = vec4(ndc, 0.0, 1.0);
}
