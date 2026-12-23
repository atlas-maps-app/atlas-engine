#version 450
// Line pass, fragment stage: how much of a pixel is covered by the band of an edge
// (shaders/line.vert). Rivers are red, borders green, and of all that covers a pixel the most
// remains (docs/parts/lines.md).

layout(push_constant, std430) uniform Push {
    layout(offset = 96) float hair;
    uint size;
    layout(offset = 116) uint kind; // bit 3: borders
} pc;

layout(location = 0) in vec4 v_line;
layout(location = 0) out vec2 o_covered;

// How much of a pixel is on the near side of a straight line that is so far from its middle. A
// pixel is a square. Seen along the line it is a trapezoid, half as wide at the bottom as a, and
// at the top as b.
vec4 near(vec4 far, vec4 a, vec4 b) {
    vec4 x = min(abs(far), a);
    vec4 y = a - x;
    vec4 rest = mix(0.5 * y * y / max(a * a - b * b, 1e-12), 0.5 - x / (a + b), lessThan(x, b));
    return mix(rest, 1.0 - rest, greaterThan(far, vec4(0.0)));
}

void main() {
    // The way to the pixel from the nearest place of the edge, and how that changes from one
    // pixel to the next.
    bool at_last = v_line.y > v_line.x;
    vec2 way = vec2(max(at_last ? v_line.y : v_line.x, 0.0), v_line.z);
    vec3 right = dFdx(v_line.xyz);
    vec3 down = dFdy(v_line.xyz);
    vec2 along = at_last ? vec2(right.y, down.y) : vec2(right.x, down.x);
    vec2 aside = vec2(right.z, down.z);
    // Towards the sides of the picture a lens enlarges. To the side of an edge that is not linear:
    // what is linear has to be divided by the length of the ray that goes one forward.
    vec2 ray = (gl_FragCoord.xy - 0.5 * vec2(pc.size & 0xffffu, pc.size >> 16)) * 8.0 * pc.hair;
    float lens = inversesqrt(1.0 + dot(ray, ray));
    way.y *= lens;
    aside *= lens;
    float far = length(way);
    vec2 slope = abs(far > 1e-6 ? (way.x * along + way.y * aside) / far : aside);
    aside = abs(aside);
    // Between two lines at right angles to that way, one on each side of the edge. But no more
    // than between its two sides: seen from low over the ground its ends are long and flat.
    vec4 a = 0.5 * vec4(slope.xx + slope.yy, aside.xx + aside.yy);
    vec4 b = 0.5 * abs(vec4(slope.xx - slope.yy, aside.xx - aside.yy));
    vec4 part = near(vec2(v_line.w, -v_line.w).xyxy - vec2(far, abs(way.y)).xxyy, a, b);
    float covered = max(min(part.x - part.y, part.z - part.w), 0.0);
    o_covered = (pc.kind & 8u) != 0u ? vec2(0.0, covered) : vec2(covered, 0.0);
}
