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
// A Mali has room for 64 numbers while it works on a corner. More are written to memory and read
// again, which takes longer than all the arithmetic here. So nothing is in arrays, what comes late is
// worked out late, and the next corners are looked at while there is little else to remember
// (docs/parts/lines.md, "Room for 64 numbers").
//
// Nothing leaves `main` early. With a way out before the loop over the next corners Mesa's compiler for
// Mali goes down (docs/PHONES.md, "What compilers say").
//
// Space, places and tiles are those of land.vert.

layout(constant_id = 0) const bool F_ROADS = true; // some of the lines are roads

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
    uint kind;     // Bits 0-2 and 4-7 are those of a tile of land. 3: the lines are borders. 8: they are roads.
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
// where the edge would, in the measure of the first three above. (The second is less than nothing for a
// motorway. Nobody asks which side the viewer is on.)
layout(location = 1) flat out vec4 v_ends;

const uint BEGINS = 63u;     // in place of a rank: the first corner of a line, and what is after all
const float LEVEL_0 = 5.3485; // the logarithm of the Earth's radius in pixels of zoom level 0
const float GRID = 16.0;     // GPUs know a place to so much of a pixel, or better
const float SOFT = 0.7515;   // from the middle of a pixel to its corner, and as much as that rounds
const int CORNERS = 2;       // so many of a line's next ones an edge looks at, beyond its own
const float MUCH = 1e9;      // radii of the Earth: farther than anything
// How much of a pixel one on the ground is drawn as, at least (it is divided by). Where a line comes
// from the horizon that goes under somebody's feet it is less than a thousandth.
const float LEAST = 1e-6;

// So much of what is 1 ahead a pixel shows in the middle of the picture, and so much of it is half as
// wide and half as high as the picture.
float pixel;
vec2 half_size;

// How many steps a corner is from the place under the viewer, on the cube.
vec3 whole(uint word) {
    ivec2 q = (ivec2(word >> 13, word) & 0x1fff) << ((pc.kind >> 4) & 15u);
    q = (pc.kind & 4u) != 0u ? q.yx : q;
    uint axis = pc.kind & 3u;
    return vec3(ivec3(pc.x, pc.y, pc.z) + (axis < 1u ? ivec3(0, q) : axis == 1u ? ivec3(q.y, 0, q.x) : ivec3(q, 0)));
}

// Where a place is on the sphere that is so many steps from the one under the viewer: its distance from
// that one (as in land.vert). w: how far it is from the centre on the cube.
vec4 on_the_ground(vec3 steps) {
    vec3 d = (steps - pc.part) * pc.unit;
    float n0 = length(pc.place);
    float m = 2.0 * dot(pc.place + 0.5 * d, d);
    float n = sqrt(n0 * n0 + m);
    return vec4((d - pc.place * (m / ((n + n0) * n0))) / n, n);
}

// A direction as the picture has it: across, down, and ahead. (Places and directions on the ground are
// on the sphere that the ellipsoid is stretched to: from pole to pole they are up to 0.3 % longer there.
// Here they are as long as they are.)
vec3 turned(vec3 x) {
    return vec3(half_size * vec2(dot(pc.across.xyz, x), dot(pc.down.xyz, x)), dot(pc.ahead.xyz, x));
}

// And a place, from the viewer.
vec3 seen(vec3 x) {
    return vec3(half_size * vec2(dot(pc.across.xyz, x) + pc.across.w, dot(pc.down.xyz, x) + pc.down.w),
                dot(pc.ahead.xyz, x) + pc.ahead.w);
}

// Half as wide as a line is so many zoom levels closer than where it begins (docs/parts/lines.md).
// It is less than nothing where the line is not seen yet.
float half_width(float levels, bool is_road, bool is_motorway) {
    float width = (pc.kind & 8u) != 0u ? min(4.0 * levels, 1.8) : min(0.7 * levels, 3.0);
    if (is_road) {
        width = is_motorway ? min(levels, 3.0) : min(0.6 * levels, 1.8);
    }
    return 0.5 * pc.density * width;
}

// Where the line goes on beyond an end of the edge, a pixel there is covered by more than one edge, and
// what remains is the most that one of them covers. So each one also says how far the line goes on
// between this edge's own two sides, along the next corners. It is taken to go on for ever if it is
// still there after two of them, and where another tile has the rest of it.
//
// `end` was moved to where the edge's corner is seen, along it and by `moved / above`. The next corners were not:
// they are counted from where the end was before. (From the moved one the corner after a short edge lay behind
// it: the line was taken to end there, and a pixel that is far longer on the ground showed half of it.)
float goes_on(float on, vec3 end, float moved, vec3 along, vec3 aside, float above, float wide, int last, int i) {
    float band = wide * pixel * length(end);
    // No farther than a pixel reaches. (That may be much farther along the line than the picture makes a
    // way along it shorter: seen from low, and not straight ahead, a row of the picture goes a long way
    // along the line before it has crossed it.)
    vec2 y = abs(aside.xy * end.z - end.xy * aside.z);
    above = max(above, LEAST * end.z);
    float enough = 1.5 * pixel * end.z * (y.x + y.y) / above;
    moved /= above;
    vec2 from = vec2(0.0);
    for (int m = 0; on < enough; ++m) {
        uint word = corner[last];
        bool ends_here = corner[last + i] >> 26 == BEGINS;
        if (ends_here && (word & 0x1ffe000u) > 0u && (word & 0xfffu) > 0u) {
            break;
        }
        if (ends_here || m == CORNERS) {
            on = MUCH;
            break;
        }
        last += 2 * i - 1;
        vec3 there = seen(on_the_ground(whole(corner[last])).xyz) - end;
        float ahead = dot(there, along) - moved;
        vec2 to = vec2(i == 0 ? -ahead : ahead, dot(there, aside));
        float inside = abs(to.y) > band ? (sign(to.y) * band - from.y) / (to.y - from.y) : 1.0;
        on = max(on, mix(from.x, to.x, inside));
        if (inside < 1.0 || to.x < from.x) {
            break;
        }
        from = to;
    }
    return min(on, enough) / (pixel * end.z);
}

// What is in the picture, for somebody to whom the edge goes to the right.
vec2 turned(vec2 x, vec2 dir) {
    return vec2(dot(dir, x), dir.x * x.y - dir.y * x.x);
}

// One end of an edge, in the picture. All of this is along the edge, in pixels.
struct End {
    float at;
    float along; // how a pixel on the ground is drawn that goes along the edge
    float aside; // and one to its side
    float wide;  // half of the band's width in such pixels, and as much more as a lens enlarges it
};
// And at a right angle to it. That is the same at both ends, for the edge is straight.
float line_at;
float line_aside;

// The end that is at `at` in the picture, as parts of how far ahead it is. In the middle of the picture a
// pixel to the edge's side would be drawn as `aside`. Of one along the edge and of one to its side so much
// goes ahead as `lean` says.
End end_of(vec2 at, vec2 dir, float along, float aside, vec2 lean, float wide) {
    // Half as wide as it is: at the sides of the picture it is farther away than it is ahead.
    float band = wide * length(vec3(at, 1.0));
    // (So it begins to change. Half of the band's width towards the viewer is more than as many
    // times that, and without end for somebody who stands in it.)
    float larger = max(1.0 - band * pixel * length(lean), 1e-4);
    float on = dot(dir, at);
    return End(on / pixel, along, aside - on * lean.y, band / larger);
}

// Half as far as it is from one corner of the picture to the other, in pixels.
float around;

// How far the band is seen in a direction from an end.
float reach(End end, vec2 n) {
    return end.wide * length(vec2(n.x * end.along, n.x * end.aside + n.y * line_aside));
}

// How far all that is seen of the edge goes in a direction from one of its ends: as far as its band
// does, but no farther than the picture. (For somebody who stands in a band there is no end to it, and
// the other end of the edge may be a million pixels away. In a triangle as large as that GPUs do not
// find the right numbers for a pixel.)
float reach(vec2 n, End from, End other) {
    return SOFT + min(max(reach(from, n), n.x * (other.at - from.at) + reach(other, n)), around - n.x * from.at - n.y * line_at);
}

void main() {
    int edge = gl_VertexIndex / 3;
    int which = gl_VertexIndex - 3 * edge;
    uint rank = corner[edge + 1] >> 26;
    vec3 from = whole(corner[edge]);
    vec3 to = whole(corner[edge + 1]);
    vec4 a = on_the_ground(from);
    vec4 b = on_the_ground(to);
    gl_Position = vec4(0.0, 0.0, 0.0, 1.0); // nothing, if all three are there
    v_line = vec4(0.0);
    v_ends = vec4(0.0);
    pixel = 8.0 * pc.hair;
    half_size = 0.5 * pixel * vec2(pc.size & 0xffffu, pc.size >> 16);

    // Straight between two places on the ground is a way under it: by this times t (1 - t).
    vec3 way = b.xyz - a.xyz;
    float deep = 0.5 * dot(way, way);
    vec3 higher = turned(pc.up.xyz + 0.5 * (a.xyz + b.xyz));

    // The part of it that is not behind the horizon, nor beside the viewer or behind them, nor so
    // far beside the picture that nothing of its band is seen: where a, b and what is between them
    // is on the right side of six planes, that is where these numbers are positive. They are as large
    // as they get when it is raised to the ground: from close by it may only then be in the picture,
    // or before the horizon.
    vec3 pa = seen(a.xyz);
    vec3 pb = seen(b.xyz);
    // How far out a line may be whose band is in the picture, as parts of how far ahead it is, and how
    // close before the viewer.
    float oblique = 1.0 + dot(half_size, half_size);
    float widest = 1.5 * pc.density * pixel;
    // (This is 1 in ordinary pictures, and less where a line may be far beside the picture and its band
    // still reach into it: as many times farther out than the side of the picture as this goes into 1.
    // docs/parts/lines.md, "A line beside the picture".)
    float rest = max(1.0 - widest * widest * oblique, 0.05);
    vec2 most = (half_size + (1.0 + 1.5 * pc.density) * pixel * oblique) / rest;
    float closest = pc.near * min(1.0, 1.5 * rest);
    float h = pc.up.w;
    vec4 more = 0.25 * deep * max(vec4(most * higher.z - higher.xy, most * higher.z + higher.xy), 0.0);
    vec4 sides_a = vec4(most * pa.z - pa.xy, most * pa.z + pa.xy) + more;
    vec4 sides_b = vec4(most * pb.z - pb.xy, most * pb.z + pb.xy) + more;
    float before = closest - 0.25 * deep * max(higher.z, 0.0);
    vec2 front_a = vec2(pa.z - before, h - 0.5 * (1.0 + h) * (dot(a.xyz, a.xyz) - 0.5 * deep));
    vec2 front_b = vec2(pb.z - before, h - 0.5 * (1.0 + h) * (dot(b.xyz, b.xyz) - 0.5 * deep));
    vec4 t = sides_a / (sides_a - sides_b);
    vec2 u = front_a / (front_a - front_b);
    vec4 t0 = mix(vec4(0.0), t, lessThan(sides_a, vec4(0.0)));
    vec4 t1 = mix(vec4(1.0), t, lessThan(sides_b, vec4(0.0)));
    vec2 u0 = max(mix(vec2(0.0), u, lessThan(front_a, vec2(0.0))), max(t0.xy, t0.zw));
    vec2 u1 = min(mix(vec2(1.0), u, lessThan(front_b, vec2(0.0))), min(t1.xy, t1.zw));
    vec2 part = vec2(max(u0.x, u0.y), min(u1.x, u1.y));
    if (rank != BEGINS && part.x < part.y) {
        // It is raised, and turned, so that it is on the ground where it is nearest to the viewer, and
        // beside its place by as little as can be everywhere else, seen from there.
        float nearest = clamp((h * dot(pc.up.xyz, way) - dot(a.xyz, way)) / (2.0 * deep), part.x, part.y);
        // Where it touches the ground is not told from both corners. Five kilometres away 32 bits know
        // them to a fifth of a millimetre, and from close by a pixel may show less. It is worked out
        // from the steps: in those every 4096th of the way from corner to corner is exact. (On the
        // sphere it is another part of the way than on the cube: `share.x`, and `share.y` is what is
        // left of it.)
        float over = round(4096.0 * nearest) / 4096.0;
        vec2 share = vec2(over * b.w, (1.0 - over) * a.w);
        share /= share.x + share.y;
        vec3 touching = on_the_ground(from + over * (to - from)).xyz;
        vec3 it = seen(touching);
        // There it is as wide as it gets.
        // (The rank of a road says which kind it is as well, and what is seen first has the 12th of all.)
        bool is_road = F_ROADS && (pc.kind & 256u) != 0u;
        bool is_motorway = is_road && (rank & 1u) != 0u;
        float seen_from = is_road ? 12.0 + float(rank >> 1) : float(rank);
        float begins = exp2(-LEVEL_0 - 0.25 * seen_from) / (pc.density * pixel);
        float far_off = length(it);
        float wide = half_width(log2(begins / far_off), is_road, is_motorway);
        vec3 normal = pc.up.xyz + touching;
        // It is raised, and turned, to be beside its place by as little as can be, as the viewer sees it. From
        // afar that is as far over the ground at both ends as under it in the middle: by half of its depth.
        // Somebody close by sees best what is before their feet: there it is on the ground where it is
        // nearest to them. Between these it goes by how far away it is, in lengths of what is seen of it.
        // (At x from its middle it is over the ground by deep * (x * (x - tilt) - (1 - less) * to_end^2).)
        float middle = 0.5 * (part.x + part.y);
        float from_middle = share.x - middle;
        float to_end = part.y - middle;
        float afar = far_off * far_off / (far_off * far_off + 0.8 * deep * to_end * to_end);
        float less = 1.0 - 0.5 * afar;
        float tilt = less * (1.0 - afar) * from_middle;
        it += turned(normal) * (deep * (from_middle * (from_middle - tilt) - (1.0 - less) * to_end * to_end));
        way += normal * (deep * (1.0 - 2.0 * middle - tilt));
        float over_ground = deep * afar * less * to_end * to_end;
        vec3 along = turned(way);
        float size = length(along);
        along /= size;
        vec3 aside = normalize(turned(cross(normal, way)));

        // From here on the edge is a part of a straight line. Where that is nearest to the viewer,
        // which way it goes, and the plane through it and the viewer are the same for all of the edge,
        // and an end is no more than so far along it from there.
        float here = dot(it, along);
        vec3 foot = it - here * along;
        vec2 at = here + size * vec2(part.x - share.x, share.y - (1.0 - part.y));
        vec3 plane = cross(foot, along);      // stands on the plane through the viewer and the line
        float above = abs(dot(plane, aside)); // how high the viewer is over the ground of the line
        // From afar both ends are over the ground, by `over_ground`. They are moved along the edge until the
        // line across it there, on the ground, goes through the corner as it is seen: there the next edge
        // begins, which may be raised by less. (From close by one end may be higher, and is seen beyond its
        // corner. The next edge is there as well.)
        at *= above / (above + over_ground);
        // How far the line goes on beyond both ends. It is taken to go on where nothing but the end of
        // what is seen of this edge is.
        vec2 on = mix(vec2(0.0), vec2(MUCH), notEqual(part, vec2(0.0, 1.0)));
        // (Raised and moved, an end may be nearer than anything that can be seen, or behind the viewer, or both
        // may. So nothing moves them after this.)
        vec2 far = foot.z + at * along.z;
        if (wide > 0.0 && max(far.x, far.y) > closest) {
            bvec2 is_cut = lessThan(far, vec2(closest));
            at = mix(at, vec2((closest - foot.z) / along.z), is_cut);
            on = mix(on, vec2(MUCH), is_cut);
            for (int i = 0; i < 2; ++i) {
                float end_at = i == 0 ? at.x : at.y;
                vec3 end = foot + end_at * along;
                // (It was at `end_at * (above + over_ground) / above`. One that is cut off goes on anyway.)
                float so_far = goes_on(i == 0 ? on.x : on.y, end, end_at * over_ground, along, aside, above, wide, edge + i, i);
                on = i == 0 ? vec2(so_far, on.y) : vec2(on.x, so_far);
            }
            vec2 viewer = vec2(-at.x, length(foot)) / begins;

            // One end may be a million pixels beside the picture. So places in it are counted from the
            // end that is closer to its middle.
            vec3 first = foot + at.x * along;
            vec3 last = foot + at.y * along;
            bool from_last = length(first.xy) * last.z > length(last.xy) * first.z;
            vec3 p = from_last ? last : first;
            vec3 q = from_last ? first : last;
            p.xy /= p.z;
            q.xy /= q.z;
            // Which way the line goes in the picture. (One that goes right to the viewer's eye has no
            // direction there.) A way of one pixel along it is drawn so long, as a part of how far
            // ahead that is.
            float drawn = length(plane.xy);
            vec2 dir = drawn > 0.0 ? vec2(plane.y, -plane.x) / drawn : vec2(1.0, 0.0);
            vec2 y = turned(aside.xy, dir);
            vec2 lean = vec2(along.z, aside.z);
            line_at = turned(p.xy, dir).y / pixel;
            line_aside = y.y - turned(p.xy, dir).y * lean.y;
            End closer = end_of(p.xy, dir, drawn / p.z, y.x, lean, wide);
            End other = end_of(q.xy, dir, drawn / q.z, y.x, lean, wide);

            // Its three sides: one along the edge, the others at an angle to that which makes the
            // triangle small. Each is as far out as the band is seen.
            around = length(half_size) / pixel + 1.0;
            float below = reach(vec2(0.0, -1.0), closer, other);
            float high = 0.5 * (below + reach(vec2(0.0, 1.0), closer, other));
            if (high > 0.0) {
                float s = high / (min(0.5 * abs(other.at - closer.at), around) + 1.7320508 * high);
                vec2 slope = vec2(2.0 * s, 1.0 - s * s) / (1.0 + s * s);
                float right = reach(slope, closer, other);
                float left = reach(vec2(-slope.x, slope.y), closer, other);
                vec2 c = which == 0 ? vec2((right + slope.y * below) / slope.x, -below)
                       : which == 1 ? vec2(-(left + slope.y * below) / slope.x, -below)
                                    : 0.5 * vec2(right - left, right + left) / slope;

                // GPUs round a corner. One that is rounded here is drawn where the numbers belong that
                // go with it.
                c += vec2(closer.at, line_at);
                vec2 corner_at = round(vec2(dir.x * c.x - dir.y * c.y, dir.y * c.x + dir.x * c.y) * GRID) / GRID;
                c = turned(corner_at, dir);
                float beside = (c.y - line_at) / (line_aside < 0.0 ? min(line_aside, -LEAST) : max(line_aside, LEAST));
                float beyond_closer = (c.x - closer.at - beside * closer.aside) / max(closer.along, LEAST);
                float beyond_other = (c.x - other.at - beside * other.aside) / max(other.along, LEAST);
                // (How far ahead the ground is that a pixel shows follows from the way there, of which
                // a part goes ahead.)
                v_line = vec4(from_last ? vec2(-beyond_other, beyond_closer) : vec2(-beyond_closer, beyond_other), beside,
                              begins / p.z * (1.0 - pixel * (lean.x * beyond_closer + lean.y * beside)));
                v_ends = vec4(viewer.x, is_motorway ? -viewer.y : viewer.y, on);
                gl_Position = vec4(corner_at * pixel / half_size, 0.0, 1.0);
            }
        }
    }
}
