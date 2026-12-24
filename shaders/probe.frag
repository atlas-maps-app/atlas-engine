#version 450
// For tests only: what an image on the faces of a cube says in the direction of a pixel.

layout(push_constant, std430) uniform Push {
    vec4 right;
    vec4 up;
    vec4 ahead;
} pc;

layout(set = 1, binding = 0) uniform samplerCube u_cube;

layout(location = 0) in vec3 v_dir;
layout(location = 0) out vec4 o_color;

void main() {
    o_color = vec4(textureLod(u_cube, v_dir, pc.ahead.w).rg, 0.0, 1.0);
}
