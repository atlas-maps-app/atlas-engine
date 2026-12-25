#version 450
// The ground as a surface with real heights: which way is away from it in a pixel. The depth of the pixel says where it is, and
// shaders/globe.frag, which reads both, does all the rest (docs/parts/ground.md).

layout(location = 0) in vec3 v_away; // shaders/ground.vert
layout(location = 0) out vec2 o_away;

// A direction as two numbers from -1 to 1: the ball becomes an octahedron, and that a square. What looks at the viewer is in its middle, and the half
// that does not is folded over from its four corners. With 16 bits of float each a direction is off by 0.06 degrees at most, and
// steps are half as large as that for whoever looks along a plain. (Three numbers of 10 bits had steps of 0.11 degrees there, and with a low sun one could see
// each of them.)
void main() {
    vec3 n = v_away / (abs(v_away.x) + abs(v_away.y) + abs(v_away.z));
    o_away = n.z <= 0.0 ? n.xy : (1.0 - abs(n.yx)) * vec2(n.x < 0.0 ? -1.0 : 1.0, n.y < 0.0 ? -1.0 : 1.0);
}
