#version 450
// Globe pass, vertex stage: one screen-covering triangle, no vertex buffers.
// Emits how far the view ray of each corner goes aside on every step ahead, in
// "unit space", the space in which the WGS84 ellipsoid is the unit sphere. That is
// linear in screen position, and as small as the picture's angle is: what a GPU
// rounds when it interpolates is small with it (globe.frag, `main`).

layout(push_constant, std430) uniform Push {
    vec4 cam_o; // where the viewer is              (see globe.frag)
    vec4 cam_r; // xyz: right * tan(fov_x / 2)      w: exposure
    vec4 cam_u; // xyz: up * tan(fov_y / 2)         w: angular size of one pixel
    vec4 cam_f; // xyz: forward                     w: unused
    vec4 sun;   // xyz: direction to the sun (ECEF) w: sun illuminance
} pc;

layout(location = 0) out vec3 v_aside;
layout(location = 1) flat out vec3 v_light;

void main() {
    vec2 ndc = vec2(float((gl_VertexIndex << 1) & 2), float(gl_VertexIndex & 2)) * 2.0 - 1.0;
    // Vulkan clip space has +y down; the camera's up is towards -y.
    v_aside = ndc.x * pc.cam_r.xyz - ndc.y * pc.cam_u.xyz;
    gl_Position = vec4(ndc, 0.0, 1.0);
    const vec3 TO_ECEF = vec3(1.0, 1.0, 6356752.314245179 / 6378137.0);
    v_light = sqrt(0.5) * (normalize(pc.cam_u.xyz * TO_ECEF) - normalize(pc.cam_r.xyz * TO_ECEF));
}
