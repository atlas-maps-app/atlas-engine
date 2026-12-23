#version 450
// Line pass, vertex stage: rivers and borders on the ground (docs/parts/lines.md).
//
// A line goes from every corner to the next one, except to one that begins another. Every such edge
// is a band painted on the ground around it, with round ends: together those of a line have no gaps
// where it bends. Half as wide as the band is, is so much of the ground as so many pixels show that
// look straight at it from as far away as the viewer is. Seen from the side a band is narrower, as
// everything on the ground is.
//
// Edge e is triangle e: a small one around all that is seen of its band, with soft edges. What
// line.frag has to know about a pixel is linear in the picture: how far it is before the edge's
// first end, beyond its last one, and to the side of it.
//
// Space, places and tiles are those of land.vert.

layout(push_constant, std430) uniform Push {
    // The same for all tiles of a picture.
    vec4 across;
    vec4 down;
    vec4 ahead;
    vec4 up;
    vec3 place;
    float unit;
    vec3 part;
    float near;
    float hair;
    uint size;
    // The tile.
    int x, y, z;
    uint kind;     // Bits 0-2 and 4-7 are those of a tile of land. 3: the lines are borders.
    float density; // Lines are so many times as wide: pixels of this screen that look like one.
} pc;

layout(set = 0, binding = 0, std430) readonly buffer Corners {
    uint corner[]; // 6 bits for a line's rank, 13 for the steps to the right, and 13 for those up
};

// In pixels on the ground: before the first end, beyond the last one, to the side (and that times
// the length of the ray that goes one forward), and half of the band's width.
layout(location = 0) out vec4 v_line;

const uint BEGINS = 63u;     // in place of a rank: the first corner of a line
const float LEVEL_0 = 5.3485; // the logarithm of the Earth's radius in pixels of zoom level 0
const float SOFT = 0.7072;   // from the middle of a pixel to its corner
const float LEAST = 1e-3;    // what a pixel on the ground is drawn as, in pixels, at least

// Where a corner is on the sphere: its distance from the place under the viewer (as in land.vert).
vec3 on_the_ground(uint word) {
    ivec2 q = (ivec2(word >> 13, word) & 0x1fff) << ((pc.kind >> 4) & 15u);
    q = (pc.kind & 4u) != 0u ? q.yx : q;
    uint axis = pc.kind & 3u;
    ivec3 whole = ivec3(pc.x, pc.y, pc.z) + (axis == 0u ? ivec3(0, q) : axis == 1u ? ivec3(q.y, 0, q.x) : ivec3(q, 0));
    vec3 d = (vec3(whole) - pc.part) * pc.unit;
    float n0 = length(pc.place);
    float m = dot(2.0 * pc.place + d, d);
    float n = sqrt(n0 * n0 + m);
    return (d - pc.place * (m / ((n + n0) * n0))) / n;
}

// A direction as the picture has it: across, down, and ahead.
vec3 turned(vec3 x) {
    return vec3(dot(pc.across.xyz, x), dot(pc.down.xyz, x), dot(pc.ahead.xyz, x));
}

// Half as wide as a line is where a pixel shows so much of the ground (docs/parts/lines.md).
// It begins as nothing, on the zoom level that is a quarter of its rank.
float half_width(float pixel, float rank) {
    float levels = -log2(pixel * pc.density) - LEVEL_0 - 0.25 * rank;
    float width = (pc.kind & 8u) != 0u ? min(4.0 * levels, 1.8) : min(0.7 * levels, 3.0);
    return 0.5 * pc.density * max(width, 0.0);
}

// One end of an edge, in the picture. Distances there are in pixels, along the edge and to its side.
struct End {
    vec2 at;
    mat2 ground; // how a pixel on the ground is drawn that goes along the edge, and one to its side
    float wide;  // half of the band's width
    float ray;   // the length of the ray to it that goes one forward
};
End ends[2];

// How far the band is seen in a direction from the first end.
float reach(vec2 n, vec2 to) {
    return SOFT + max(ends[0].wide * length(n * ends[0].ground), dot(n, to) + ends[1].wide * length(n * ends[1].ground));
}

void main() {
    int edge = gl_VertexIndex / 3;
    int which = gl_VertexIndex - 3 * edge;
    uint rank = corner[edge + 1] >> 26;
    vec3 a = on_the_ground(corner[edge]);
    vec3 b = on_the_ground(corner[edge + 1]);
    gl_Position = vec4(0.0, 0.0, 0.0, 1.0); // nothing, if all three are there
    v_line = vec4(0.0);

    // The part of it that is not behind the horizon, nor beside the viewer or behind them, nor so
    // far beside the picture that nothing of its band is seen: where a, b and what is between them
    // is on the right side of six planes, that is where these numbers are positive.
    vec3 offset = vec3(pc.across.w, pc.down.w, pc.ahead.w);
    vec3 pa = turned(a) + offset;
    vec3 pb = turned(b) + offset;
    float pixel = 8.0 * pc.hair;
    vec2 half_size = 0.5 * vec2(pc.size & 0xffffu, pc.size >> 16);
    vec2 most = 1.0 + 2.0 * (1.0 + pc.density) * (1.0 + pixel * pixel * dot(half_size, half_size)) / half_size;
    float h = pc.up.w;
    vec4 sides_a = vec4(most * pa.z - pa.xy, most * pa.z + pa.xy);
    vec4 sides_b = vec4(most * pb.z - pb.xy, most * pb.z + pb.xy);
    vec2 front_a = vec2(pa.z - pc.near, h - 0.5 * (1.0 + h) * dot(a, a));
    vec2 front_b = vec2(pb.z - pc.near, h - 0.5 * (1.0 + h) * dot(b, b));
    vec4 t = sides_a / (sides_a - sides_b);
    vec2 u = front_a / (front_a - front_b);
    vec4 t0 = mix(vec4(0.0), t, lessThan(sides_a, vec4(0.0)));
    vec4 t1 = mix(vec4(1.0), t, lessThan(sides_b, vec4(0.0)));
    vec2 u0 = max(mix(vec2(0.0), u, lessThan(front_a, vec2(0.0))), max(t0.xy, t0.zw));
    vec2 u1 = min(mix(vec2(1.0), u, lessThan(front_b, vec2(0.0))), min(t1.xy, t1.zw));
    vec2 part = vec2(max(u0.x, u0.y), min(u1.x, u1.y));
    if (rank == BEGINS || !(part.x < part.y)) {
        return;
    }

    vec3 way = normalize(b - a);
    mat2 turn = mat2(1.0);
    for (int i = 0; i < 2; ++i) {
        vec3 x = mix(a, b, part[i]);
        vec3 p = mix(pa, pb, part[i]);
        vec2 at = p.xy / p.z;
        float here = length(x - pc.up.xyz * h) * pixel;
        // How the picture changes with a way of one pixel on the ground.
        vec3 along = turned(way);
        vec3 aside = turned(cross(pc.up.xyz + x, way));
        vec2 scale = half_size * (here / p.z);
        mat2 ground = mat2((along.xy - at * along.z) * scale, (aside.xy - at * aside.z) * scale);
        if (i == 0 && dot(ground[0], ground[0]) > 0.0) {
            vec2 dir = normalize(ground[0]);
            turn = mat2(dir.x, -dir.y, dir.y, dir.x);
        }
        ends[i] = End(turn * (at * half_size), turn * ground, half_width(here, float(rank)), length(vec3(at * half_size * pixel, 1.0)));
    }
    if (ends[0].wide + ends[1].wide <= 0.0) {
        return;
    }

    // Its three sides: one along the edge, the others at an angle to that which makes the triangle
    // small. Each is as far out as the band is seen.
    vec2 to = ends[1].at - ends[0].at;
    float below = reach(vec2(0.0, -1.0), to);
    float s = below / (0.5 * max(to.x, 0.0) + 1.7320508 * below);
    vec2 slope = vec2(2.0 * s, 1.0 - s * s) / (1.0 + s * s);
    float right = reach(slope, to);
    float left = reach(vec2(-slope.x, slope.y), to);
    vec2 p = which == 0 ? vec2((right + slope.y * below) / slope.x, -below)
           : which == 1 ? vec2(-(left + slope.y * below) / slope.x, -below)
                        : 0.5 * vec2(right - left, right + left) / slope;

    vec2 along = max(vec2(ends[0].ground[0].x, ends[1].ground[0].x), LEAST);
    vec2 aside = vec2(ends[0].ground[1].y, ends[1].ground[1].y);
    aside = mix(vec2(1.0), vec2(-1.0), lessThan(aside, vec2(0.0))) * max(abs(aside), LEAST);
    vec2 q = p - to;
    v_line.x = (p.y / aside.x * ends[0].ground[1].x - p.x) / along.x;
    v_line.y = (q.x - q.y / aside.y * ends[1].ground[1].x) / along.y;
    v_line.z = p.y / aside.x * ends[0].ray;
    v_line.w = mix(ends[0].wide, ends[1].wide, clamp(p.x / max(to.x, LEAST), -2.0, 3.0));
    gl_Position = vec4((ends[0].at + p) * turn / half_size, 0.0, 1.0);
}
