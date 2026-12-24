#version 450
// Line pass, fragment stage: how much of a pixel is covered by the band of an edge
// (shaders/line.vert). Rivers are red, borders green, motorways blue, and other roads what is left. Of all
// that covers a pixel the most remains (docs/parts/lines.md).

layout(constant_id = 0) const bool F_ROADS = true; // some of the lines are roads

layout(push_constant, std430) uniform Push {
    layout(offset = 96) float hair;
    layout(offset = 116) uint kind; // bit 3: borders, bit 8: roads
    float density;
} pc;

layout(location = 0) in vec4 v_line;
layout(location = 1) flat in vec4 v_ends;
layout(location = 0) out vec4 o_covered; // without roads in the land nobody asks for the last two

// How much of a pixel is on the near side of a straight line that is so far from its middle. A
// pixel is a square: seen along the line a trapezoid. How the distance changes from this pixel to
// the next one, to the right and down, says how wide that is.
vec4 near(vec4 far, vec4 right, vec4 down) {
    right = abs(right);
    down = abs(down);
    vec4 a = 0.5 * (right + down);      // half as wide at the bottom
    vec4 b = 0.5 * abs(right - down);   // and at the top
    vec4 x = min(abs(far), a);
    vec4 y = a - x;
    // (It is a rectangle for a line that goes along the rows of the picture, or up and down.)
    vec4 rest = mix(0.5 * y * y / max(right * down, 1e-12), 0.5 - x / max(right, down), lessThan(x, b));
    return mix(rest, 1.0 - rest, greaterThan(far, vec4(0.0)));
}

void main() {
    vec3 far = v_line.xyz;
    vec3 right = dFdx(far);
    vec3 down = dFdy(far);
    // From how far away the line begins to be seen, as a part of how far ahead of the viewer the
    // ground is that this pixel shows. (Over the horizon it shows none, and there is no logarithm of
    // that.) And the place on the line that is nearest to it, beyond an end of the edge too if the line
    // goes on there: how far that is from the first end, and from the viewer, as such parts, too. Half
    // as wide as the band is there is so many pixels on the ground here, or none. (At the sides of a
    // picture everything is farther away than it is ahead: a lens enlarges there.)
    float begins = max(v_line.w, 1e-9);
    float on = clamp(-far.x, -v_ends.z, max(-far.x - far.y, 0.0) + v_ends.w) * 8.0 * pc.hair;
    float there = length(vec2(on, 0.0) - v_ends.xy * begins);
    float levels = log2(begins / there);
    bool is_second = (pc.kind & 8u) != 0u; // of the two kinds of lines in a tile, or of roads
    float width = is_second ? clamp(4.0 * levels, 0.0, 1.8) : clamp(0.7 * levels, 0.0, 3.0);
    if (F_ROADS) {
        if ((pc.kind & 256u) != 0u) {
            is_second = v_ends.y >= 0.0; // else a motorway
            width = is_second ? clamp(0.6 * levels, 0.0, 1.8) : clamp(levels, 0.0, 3.0);
        }
    }
    float wide = 0.5 * pc.density * width * there;
    vec2 wider = vec2(dFdx(wide), dFdy(wide));

    // The way to the pixel from the nearest place of the edge, and how far the band goes the other
    // way from there. (To a pixel that is on the edge there is none. It is taken to be beside it.)
    bool at_last = far.y > far.x;
    vec2 way = vec2(max(at_last ? far.y : far.x, 0.0), far.z);
    float away = length(way);
    way = away > 1e-6 ? way / away : vec2(0.0, 1.0);
    float back = wide + max(-far.x - far.y, 0.0) * way.x;
    // So much of the pixel is between two lines at right angles to that way, one on each side of the
    // edge. But no more than between its two sides (seen from low over the ground its ends are long
    // and flat), and no more than between its two ends. (Far out in a picture a band gets wider from one
    // pixel to the next. So its sides are not at the angle that its middle has, and each is asked for.)
    vec2 slope = way * mat2(at_last ? right.y : right.x, right.z, at_last ? down.y : down.x, down.z);
    const vec4 sides = vec4(-1.0, 1.0, -1.0, 1.0);
    vec4 beside = near(vec4(wide, -back, wide, -wide) - vec4(away, away, far.zz),
                       vec4(slope.xx, right.zz) + wider.x * sides, vec4(slope.yy, down.zz) + wider.y * sides);
    vec4 ends = near(wide + v_ends.zzww - far.xxyy, right.xxyy, down.xxyy);
    float covered = max(min(min(beside.x - beside.y, beside.z - beside.w), ends.x + ends.z - 1.0), 0.0);
    o_covered = is_second ? vec4(0.0, covered, 0.0, 0.0) : vec4(covered, 0.0, 0.0, 0.0);
    if (F_ROADS) {
        // (That is bit 8 again, in other words. Asked as above, a compiler would keep the answer from there to
        // here, and this program keeps as many numbers as it may already: docs/PHONES.md.)
        if ((pc.kind >> 8 & 1u) == 1u) {
            o_covered = o_covered.zwxy;
        }
    }
}
