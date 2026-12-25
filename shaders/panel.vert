#version 450
// A panel of characters over the picture, vertex stage: one rectangle, all of whose corners are corners of pixels. Which
// character a pixel is in, and which dot of it, shaders/panel.frag finds out by itself (docs/parts/panel.md).

layout(push_constant, std430) uniform Push {
    vec2 pixel;  // One of them, where the picture is 2 wide and 2 high.
    uvec2 at;    // The upper left corner, in pixels of the picture as people see it.
    uvec2 cells; // How many characters there are across and down.
    uint scale;  // How many pixels a dot is wide and high.
    uint first;  // Where in the words the colours begin. The characters are behind them.
} pc;

// On a display that is turned the picture lies in the image turned clockwise by so many quarters, as in shaders/name.vert.
layout(constant_id = 0) const uint QUARTERS = 0u;

void main() {
    int corner = gl_VertexIndex % 6;
    uvec2 far = uvec2(corner == 1 || corner == 2 || corner == 4, corner == 2 || corner == 4 || corner == 5);
    vec2 place = vec2(pc.at + far * pc.cells * uvec2(8u, 16u) * pc.scale) * pc.pixel - 1.0;
    if (QUARTERS == 1u) place = vec2(-place.y, place.x);
    if (QUARTERS == 2u) place = -place;
    if (QUARTERS == 3u) place = vec2(place.y, -place.x);
    gl_Position = vec4(place, 0.0, 1.0);
}
