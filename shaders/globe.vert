#version 450
// Globe pass, vertex stage: one screen-covering triangle, no vertex buffers.
// Emits the (unnormalised) view ray of each corner in "unit space", the space
// in which the WGS84 ellipsoid is the unit sphere. The ray is linear in screen
// position, so interpolation is exact.

layout(push_constant, std430) uniform Push {
    vec4 cam_o; // xyz: camera in unit space        w: |o|^2 - 1 (computed in f64)
    vec4 cam_r; // xyz: right * tan(fov_x / 2)      w: exposure
    vec4 cam_u; // xyz: up * tan(fov_y / 2)         w: angular size of one pixel
    vec4 cam_f; // xyz: forward                     w: unused
    vec4 sun;   // xyz: direction to the sun (ECEF) w: sun illuminance
} pc;

layout(location = 0) out vec3 v_dir;

void main() {
    vec2 ndc = vec2(float((gl_VertexIndex << 1) & 2), float(gl_VertexIndex & 2)) * 2.0 - 1.0;
    // Vulkan clip space has +y down; the camera's up is towards -y.
    v_dir = pc.cam_f.xyz + ndc.x * pc.cam_r.xyz - ndc.y * pc.cam_u.xyz;
    gl_Position = vec4(ndc, 0.0, 1.0);
}
