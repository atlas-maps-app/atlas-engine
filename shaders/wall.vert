#version 450
// For tests only: one wall, four corners of it anywhere before the viewer or behind him.

layout(push_constant, std430) uniform Push {
    // A corner as the GPU wants it: how far to the right and down, the depth there, and how far ahead, by which it
    // divides the others.
    vec4 corner;
    vec4 along; // what its one side adds to that
    vec4 up;    // and its other one
    vec4 color;
} pc;

void main() {
    // Two triangles, which go around the same way.
    const vec2 CORNERS[6] = vec2[6](vec2(0, 0), vec2(1, 0), vec2(1, 1), vec2(0, 0), vec2(1, 1), vec2(0, 1));
    vec2 at = CORNERS[gl_VertexIndex];
    gl_Position = pc.corner + at.x * pc.along + at.y * pc.up;
}
