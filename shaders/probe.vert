#version 450
// For tests only: one triangle that covers the screen, and the direction that each pixel looks in.

layout(push_constant, std430) uniform Push {
    vec4 right; // xyz: what the right edge of the picture adds to `ahead`
    vec4 up;    // xyz: and its upper edge
    vec4 ahead; // xyz: the middle of the picture    w: the mip to read
} pc;

layout(location = 0) out vec3 v_dir;

void main() {
    vec2 ndc = vec2(float((gl_VertexIndex << 1) & 2), float(gl_VertexIndex & 2)) * 2.0 - 1.0;
    v_dir = pc.ahead.xyz + ndc.x * pc.right.xyz - ndc.y * pc.up.xyz;
    gl_Position = vec4(ndc, 0.0, 1.0);
}
