#version 450
// For tests only: the one colour of a wall.

layout(push_constant, std430) uniform Push {
    vec4 corner, along, up; // see wall.vert
    vec4 color;
} pc;

layout(location = 0) out vec4 o_color;

void main() {
    o_color = pc.color;
}
