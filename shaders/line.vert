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
// line.frag has to know about the ground that a pixel shows is linear in the picture, as parts of
// how far ahead of the viewer that is: how far it is before the edge's first end, beyond its last
// one, and to the side of it, and from how far away the line begins to be seen.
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

// In pixels on the ground, one of which is as much as the middle of the picture would show of it
// from so far ahead: before the first end, beyond the last one, to the side. And from how far away
// the line begins to be seen, as a part of how far ahead of the viewer that ground is.
layout(location = 0) out vec4 v_line;
// As parts of how far away it begins to be seen: how far from the first end the viewer gets nearest
// to the line through both ends, and how near that is. And how far it goes on beyond both ends,
// where the edge would, in the measure of the first three above.
layout(location = 1) flat out vec4 v_ends;

const uint BEGINS = 63u;     // in place of a rank: the first corner of a line, and what is after all
const float LEVEL_0 = 5.3485; // the logarithm of the Earth's radius in pixels of zoom level 0
const float GRID = 16.0;     // GPUs know a place to so much of a pixel, or better
const float SOFT = 0.7515;   // from the middle of a pixel to its corner, and as much as that rounds
const int CORNERS = 2;       // so many of a line's next ones an edge looks at, beyond its own
// How much of a pixel one on the ground is drawn as, at least (it is divided by). Where a line comes
// from the horizon that goes under somebody's feet it is less than a thousandth.
const float LEAST = 1e-6;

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

// How far that goes, each way in the same measure. (All directions above are on the sphere that the
// ellipsoid is stretched to: from pole to pole they are up to 0.3 % longer there.)
vec3 measured(vec3 seen) {
    return vec3(4.0 * pc.hair * vec2(pc.size & 0xffffu, pc.size >> 16) * seen.xy, seen.z);
}

float length_of(vec3 seen) {
    return length(measured(seen));
}

// Half as wide as a line is so many zoom levels closer than where it begins (docs/parts/lines.md).
// It is less than nothing where the line is not seen yet.
float half_width(float levels) {
    float width = (pc.kind & 8u) != 0u ? min(4.0 * levels, 1.8) : min(0.7 * levels, 3.0);
    return 0.5 * pc.density * width;
}

// One end of an edge, in the picture. Distances there are in pixels, along the edge and to its side.
struct End {
    vec2 at;
    mat2 ground; // how a pixel on the ground is drawn that goes along the edge, and one to its side
    float wide;  // half of the band's width in such pixels, and as much more as a lens enlarges it
};
End ends[2];

// Half as far as it is from one corner of the picture to the other, in pixels.
float around;

// How far the band is seen in a direction from an end.
float reach(int i, vec2 n) {
    return ends[i].wide * length(n * ends[i].ground);
}

// How far all that is seen of the edge goes in a direction from one of its ends: as far as its band
// does, but no farther than the picture. (For somebody who stands in a band there is no end to it, and
// the other end of the edge may be a million pixels away. In a triangle as large as that GPUs do not
// find the right numbers for a pixel.)
float reach(vec2 n, int from, vec2 to) {
    return SOFT + min(max(reach(from, n), dot(n, to) + reach(1 - from, n)), around - dot(n, ends[from].at));
}

void main() {
    int edge = gl_VertexIndex / 3;
    int which = gl_VertexIndex - 3 * edge;
    uint rank = corner[edge + 1] >> 26;
    vec3 a = on_the_ground(corner[edge]);
    vec3 b = on_the_ground(corner[edge + 1]);
    gl_Position = vec4(0.0, 0.0, 0.0, 1.0); // nothing, if all three are there
    v_line = vec4(0.0);
    v_ends = vec4(0.0);

    // Straight between two places on the ground is a way under it: by this times t (1 - t).
    vec3 way = b - a;
    float deep = 0.5 * dot(way, way);
    vec3 higher = turned(pc.up.xyz + 0.5 * (a + b));

    // The part of it that is not behind the horizon, nor beside the viewer or behind them, nor so
    // far beside the picture that nothing of its band is seen: where a, b and what is between them
    // is on the right side of six planes, that is where these numbers are positive. They are as large
    // as they get when it is raised to the ground: from close by it may only then be in the picture,
    // or before the horizon.
    vec3 offset = vec3(pc.across.w, pc.down.w, pc.ahead.w);
    vec3 pa = turned(a) + offset;
    vec3 pb = turned(b) + offset;
    float pixel = 8.0 * pc.hair;
    vec2 half_size = 0.5 * vec2(pc.size & 0xffffu, pc.size >> 16);
    // How far out a line may be whose band is in the picture, as parts of the way to its sides, and how
    // close before the viewer.
    float oblique = 1.0 + pixel * pixel * dot(half_size, half_size);
    float widest = 1.5 * pc.density * pixel;
    // (This is 1 in ordinary pictures, and less where a line may be far beside the picture and its band
    // still reach into it: as many times farther out than the side of the picture as this goes into 1.
    // docs/parts/lines.md, "A line beside the picture".)
    float rest = max(1.0 - widest * widest * oblique, 0.05);
    vec2 most = (1.0 + (1.0 + 1.5 * pc.density) * oblique / half_size) / rest;
    float closest = pc.near * min(1.0, 1.5 * rest);
    float h = pc.up.w;
    vec4 more = 0.25 * deep * max(vec4(most * higher.z - higher.xy, most * higher.z + higher.xy), 0.0);
    vec4 sides_a = vec4(most * pa.z - pa.xy, most * pa.z + pa.xy) + more;
    vec4 sides_b = vec4(most * pb.z - pb.xy, most * pb.z + pb.xy) + more;
    float before = closest - 0.25 * deep * max(higher.z, 0.0);
    vec2 front_a = vec2(pa.z - before, h - 0.5 * (1.0 + h) * (dot(a, a) - 0.5 * deep));
    vec2 front_b = vec2(pb.z - before, h - 0.5 * (1.0 + h) * (dot(b, b) - 0.5 * deep));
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

    // It is raised, and turned, so that it is on the ground where it is nearest to the viewer, and
    // beside its place by as little as can be everywhere else, seen from there.
    float nearest = clamp(dot(pc.up.xyz * h - a, way) / (2.0 * deep), part.x, part.y);
    float middle = 0.5 * (part.x + part.y);
    vec3 normal = pc.up.xyz + mix(a, b, nearest);
    // There it is as wide as it gets.
    vec3 to_it = mix(pa, pb, nearest) + turned(normal) * (deep * nearest * (1.0 - nearest));
    float begins = exp2(-LEVEL_0 - 0.25 * float(rank)) / (pc.density * pixel);
    float wide = half_width(log2(begins / length_of(to_it)));
    if (wide <= 0.0) {
        return;
    }
    way = normalize(way + normal * (deep * (1.0 - middle - nearest)));
    vec2 raised = deep * (part * (1.0 - part) + (part.y - middle) * abs(part - nearest));
    vec3 both[2] = vec3[](mix(pa, pb, part.x) + higher * raised.x, mix(pa, pb, part.y) + higher * raised.y);
    // (Which may bring an end nearer than anything that can be seen, or both.)
    vec2 far = vec2(both[0].z, both[1].z);
    vec2 cut = clamp((closest - far) / (far.yx - far), 0.0, 1.0);
    if (max(far.x, far.y) <= closest) {
        return;
    }
    vec3 first = far.x < closest ? mix(both[0], both[1], cut.x) : both[0];
    both[1] = far.y < closest ? mix(both[1], both[0], cut.y) : both[1];
    both[0] = first;

    // One end may be a million pixels beside the picture. In 32 bits it does not say well enough then
    // which way the edge goes. So its direction, and what is to its side, is told from the end that is
    // closer to the middle of the picture.
    vec2 way_out = vec2(length(both[0].xy * half_size) * both[1].z, length(both[1].xy * half_size) * both[0].z);
    int closer = way_out.x > way_out.y ? 1 : 0;
    mat2 turn = mat2(1.0);
    vec2 scale = half_size * pixel;
    vec3 first_seen = vec3(0.0);
    for (int n = 0; n < 2; ++n) {
        int i = n ^ closer;
        normal = pc.up.xyz + mix(a, b, part[i]);
        vec3 p = both[i];
        vec2 at = p.xy / p.z;
        // How the picture changes with a way of one pixel on the ground.
        vec3 side = cross(normal, way);
        vec3 along = turned(way);
        vec3 aside = turned(side);
        float long_way = length_of(along);
        float long_side = length_of(aside);
        along /= long_way;
        aside /= long_side;
        if (i == 0) {
            // How far from here the viewer gets nearest to the line, and how near.
            vec3 from = measured(p);
            float on = -dot(from, measured(along));
            v_ends.xy = vec2(on, length(from + on * measured(along))) / begins;
        }
        if (n == 0) {
            // How far ahead the ground is that a pixel shows follows from the way there, of which a part
            // goes ahead.
            first_seen = begins / p.z * vec3(1.0, (i == 0 ? pixel : -pixel) * along.z, -pixel * aside.z);
        }
        // Half as wide as it is: at the sides of the picture it is farther away than it is ahead.
        float band = wide * length(vec3(at * scale, 1.0));
        mat2 ground = mat2((along.xy - at * along.z) * scale, (aside.xy - at * aside.z) * scale);
        // (An edge that goes right to the viewer's eye has no direction in the picture.)
        if (n == 0 && dot(ground[0], ground[0]) > 0.0) {
            vec2 dir = normalize(ground[0]);
            turn = mat2(dir.x, -dir.y, dir.y, dir.x);
        }
        // (So it begins to change. Half of the band's width towards the viewer is more than as many
        // times that, and without end for somebody who stands in it.)
        float larger = max(1.0 - band * pixel * length(vec2(along.z, aside.z)), 1e-4);
        ends[i] = End(turn * (at * half_size), turn * ground, band / larger);

        // Where the line goes on, a pixel at this end is covered by more than one edge, and what remains
        // is the most that one of them covers. So this one also says how far the line goes on beyond
        // here between this edge's own two sides, but no farther than a pixel reaches: along the next
        // corners, and so far if it is still there after two of them. It is taken to go on where
        // another tile has the rest of it, and where nothing but the end of what is seen of this edge is.
        // (A pixel may reach much farther along the line than the picture makes a way along it shorter:
        // seen from low, and not straight ahead, a row of the picture goes a long way along the line
        // before it has crossed it.)
        float enough = 1.5 * (abs(ground[1].x) + abs(ground[1].y)) / max(abs(determinant(ground)), LEAST);
        float on = part[i] == float(i) ? 0.0 : enough;
        vec2 from = vec2(0.0);
        int last = edge + i;
        for (int m = 0; on < enough; ++m) {
            uvec2 steps = uvec2(corner[last] >> 13, corner[last]) & 4095u;
            bool ends_here = corner[last + i] >> 26 == BEGINS;
            if (ends_here && steps.x != 0u && steps.y != 0u) {
                break;
            }
            if (ends_here || m == CORNERS) {
                on = enough;
                break;
            }
            last += 2 * i - 1;
            vec3 next = (on_the_ground(corner[last]) - (i == 0 ? a : b)) / (pixel * p.z);
            vec2 to = vec2(dot(next, i == 0 ? -way : way) * long_way, dot(next, side) * long_side);
            float inside = abs(to.y) > band ? (sign(to.y) * band - from.y) / (to.y - from.y) : 1.0;
            on = max(on, mix(from.x, to.x, inside));
            if (inside < 1.0 || to.x < from.x) {
                break;
            }
            from = to;
        }
        v_ends[2 + i] = min(on, enough);
    }

    // Its three sides: one along the edge, the others at an angle to that which makes the triangle
    // small. Each is as far out as the band is seen.
    around = length(half_size) + 1.0;
    vec2 to = ends[1 - closer].at - ends[closer].at;
    float below = reach(vec2(0.0, -1.0), closer, to);
    float high = 0.5 * (below + reach(vec2(0.0, 1.0), closer, to));
    if (high <= 0.0) {
        return;
    }
    float s = high / (min(0.5 * abs(to.x), around) + 1.7320508 * high);
    vec2 slope = vec2(2.0 * s, 1.0 - s * s) / (1.0 + s * s);
    float right = reach(slope, closer, to);
    float left = reach(vec2(-slope.x, slope.y), closer, to);
    vec2 p = which == 0 ? vec2((right + slope.y * below) / slope.x, -below)
           : which == 1 ? vec2(-(left + slope.y * below) / slope.x, -below)
                        : 0.5 * vec2(right - left, right + left) / slope;

    // GPUs round a corner. One that is rounded here is drawn where the numbers belong that go with it.
    vec2 drawn = round((ends[closer].at + p) * turn * GRID) / GRID;
    p = turn * drawn;
    vec2 along = max(vec2(ends[0].ground[0].x, ends[1].ground[0].x), LEAST);
    float aside = ends[closer].ground[1].y;
    v_line.z = (p.y - ends[closer].at.y) / (aside < 0.0 ? min(aside, -LEAST) : max(aside, LEAST));
    v_line.x = (v_line.z * ends[0].ground[1].x + ends[0].at.x - p.x) / along.x;
    v_line.y = (p.x - ends[1].at.x - v_line.z * ends[1].ground[1].x) / along.y;
    v_line.w = dot(first_seen, vec3(1.0, closer == 0 ? v_line.x : v_line.y, v_line.z));
    gl_Position = vec4(drawn / half_size, 0.0, 1.0);
}
