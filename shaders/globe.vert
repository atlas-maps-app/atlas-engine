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
// and that light. Off, that is as absent here as it is there.

layout(constant_id = 15) const bool F_POINTS = true;
// The light that nobody sees any more on this output, for a white of 1
// (atlas_globe::look::unseen).
layout(constant_id = 16) const float FAINTEST = 3e-4;

layout(push_constant, std430) uniform Push {
    vec4 cam_o; // where the viewer is              (see globe.frag)
    vec4 cam_r; // xyz: right * tan(fov_x / 2)      w: exposure
    vec4 cam_u; // xyz: up * tan(fov_y / 2)         w: angular size of one pixel
    vec4 cam_f; // xyz: forward                     w: unused
    vec4 sun;   // xyz: direction to the sun (ECEF) w: sun illuminance
    vec4 moon, moonlight; // see globe.frag
    // Only with points. Where one is (unit space), as long as its light is in a
    // pixel right there. No light: this is the triangle that covers the screen.
    vec3 point;
    // Four numbers of 8 bits: how much red, green and blue there is in that light,
    // in hundredths of what sunlight has, and how many pixels of this screen look
    // like one, in 15ths (no fewer than 1.4: atlas_globe::points).
    uint look;
} pc;

out gl_PerVertex {
    vec4 gl_Position;
};
layout(location = 0) out vec3 v_aside;
// xyz: that light  w: how much of it is so little that nobody sees it
layout(location = 1) flat out vec4 v_light;
// How far away the point is. At a distance of 1 a pixel gets 1/e of its light.
layout(location = 2) out vec2 v_away;

void main() {
    vec2 ndc = vec2(float((gl_VertexIndex << 1) & 2), float(gl_VertexIndex & 2)) * 2.0 - 1.0;
    vec3 r = pc.cam_r.xyz, u = pc.cam_u.xyz, f = pc.cam_f.xyz;
    if (F_POINTS) {
        v_light = vec4(0.0);
        v_away = vec2(0.0);
        float most = length(pc.point);
        if (most > 0.0) {
            vec4 look = unpackUnorm4x8(pc.look);
            float left = FAINTEST / (most * pc.cam_r.w);
            v_light = vec4(look.xyz * (2.55 * most), left);
            // The circle around the light in which there is more than that, and
            // around it the same triangle as that of the screen: the largest
            // circle in that one has its middle at 0.1716 and is 1.1716 wide.
            v_away = (ndc - 0.1716) * (0.8535 * sqrt(-log(left)));
            // How much of right, down and ahead there is in the direction to it.
            vec3 at = pc.point * mat3(cross(f, u), cross(f, r), cross(u, r));
            // The light spreads like a bell, with a standard deviation of half a pixel.
            // (Pixels are square where the Earth is no unit sphere.)
            const vec3 TO_ECEF = vec3(1.0, 1.0, 0.9966471893352525);
            vec2 half_a_screen = vec2(length(r * TO_ECEF), length(u * TO_ECEF));
            ndc = at.xy / at.z + v_away * (0.7071 * 255.0 / 15.0 * look.w * pc.cam_u.w) / half_a_screen;
        }
    }
    // Vulkan clip space has +y down; the camera's up is towards -y.
    v_aside = ndc.x * r - ndc.y * u;
    gl_Position = vec4(ndc, 0.0, 1.0);
}
