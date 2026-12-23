#version 450
// Land pass: where the corners of outlines are in the picture, as fans of triangles that are
// counted and not seen (docs/parts/land.md). Of land and ice alike, and of lakes, which count
// down where land counts up.
//
// An edge goes from every corner to the next one, except to one that begins another strip.
// Edge e is triangle e: to its two ends from one place in the square it is in, which is the
// same for all edges of the square: its middle, or for a large one close by a nearer place.
//
// Space: "unit space", as in globe.frag, where the ellipsoid is the unit sphere. Around it is a
// cube, on whose faces the tiles are. A place is counted in steps along the cube's edges from
// the place under the viewer, which keeps it exact close by. Whatever tile, level or face it is
// taken from, the numbers are the same, and so it is drawn at the same point to the last bit:
// between two tiles nothing shows.

layout(push_constant, std430) uniform Push {
    // The same for all tiles of a picture.
    vec4 across; // The three rows of the camera: a distance x from the place under the
    vec4 down;   // viewer is drawn at dot(row.xyz, x) + row.w, across and down, divided by
    vec4 ahead;  // its depth.
    vec4 up;     // xyz: from the centre to the place under the viewer  w: the viewer's height
    vec3 place;  // That place on the cube, whose faces are at 1 and -1.
    float unit;  // The length of a step there, on the last level.
    vec3 part;   // The part of a step that the place is into.
    float near;  // Less than the depth of any place in the picture.
    float hair;  // An eighth of a pixel, as an angle.
    uint size;   // The picture's width, and from bit 16 on its height, in pixels.
    // The tile.
    int x, y, z; // Whole steps from that place to the tile's lower left corner.
    uint kind;   // Bits 0-1: the axis that points out of its face. 2: it points inward. 3: its
                 // triangles go the other way round, and count less instead of more.
                 // 4-7: one of its steps is 2^n of the last level. 8-11: a square has 2^n.
    uint sides;  // Four bits for each: right, left, above, below. The tile beyond has another
                 // level, and the coarser one of the two a corner every 2^n steps of this one.
} pc;

layout(set = 0, binding = 0, std430) readonly buffer Corners {
    uint corner[];
};

const uint BEGINS = 0x8000u; // the first corner of a strip
const int STEPS = 4096;      // along the side of a tile
const float REACH = 32.0;    // heights of the viewer (see middle)
const float ROOM = 0.36;     // eighths of a pixel (see drawn)

ivec2 steps(uint word) {
    return ivec2(word >> 16, word & 0x7fffu);
}

// How many whole steps a place of the tile is from the one under the viewer, on the cube.
ivec3 whole(ivec2 q) {
    q <<= (pc.kind >> 4) & 15u;
    q = (pc.kind & 4u) != 0u ? q.yx : q;
    uint axis = pc.kind & 3u;
    return ivec3(pc.x, pc.y, pc.z) + (axis == 0u ? ivec3(0, q) : axis == 1u ? ivec3(q.y, 0, q.x) : ivec3(q, 0));
}

// Where the triangles of a square begin, in steps from the place under the viewer. That is its
// middle, unless the middle is much farther away than the square's nearest place. Low over the
// ground all sides of a square and its middle are next to the horizon. A triangle between them
// may cover half of the picture and still be no more than a line to a GPU, which looks at where
// its corners are in the picture. So it begins on the way from the nearest place to the middle,
// no farther behind that place than 32 times as far as the viewer is up.
vec3 middle(ivec2 q, int size) {
    vec3 low = vec3(whole(q)) - pc.part;
    vec3 wide = vec3(whole(q + size) - whole(q));
    vec3 nearest = low + clamp(-low, vec3(0.0), wide);
    vec3 way = low + 0.5 * wide - nearest;
    return nearest + way * min(1.0, (length(nearest) + REACH * pc.up.w / pc.unit) / max(length(way), 1.0));
}

// Where a place is drawn that is so many steps from the one under the viewer: its distance from
// that one. n: how far it is from the centre on the cube.
vec3 drawn(vec3 far, out float n) {
    // On the sphere: the difference of two unit vectors, without taking it.
    vec3 d = far * pc.unit;
    float n0 = length(pc.place);
    float m = dot(2.0 * pc.place + d, d);
    n = sqrt(n0 * n0 + m);
    vec3 x = (d - pc.place * (m / ((n + n0) * n0))) / n;

    // Behind the horizon: mirrored to the outside of the globe's edge.
    vec3 up = pc.up.xyz;
    float h = pc.up.w;
    float o = 1.0 + h;
    float g = sqrt(h * (2.0 + h));
    if (h < 0.5 * o * dot(x, x)) {
        vec3 l = normalize(x - up * dot(x, up)) * (g / o);
        vec3 y = x - l + up * (h / o);
        x += (up / o + l) * dot(y, y);
    }
    // Nothing may come up to the viewer's own height, or triangles would turn over: at most to
    // half as far below it as the horizon is. And where that is less than corners are moved when
    // they are rounded, to a little more than that: 0.045 pixels, for up to 0.044.
    float high = dot(x, up);
    float depth = abs(dot(pc.ahead.xyz, x) + pc.ahead.w);
    return x - up * max(0.0, high - h + max(0.5 * g * length(x - up * high), ROOM * pc.hair * depth));
}

vec3 corner_at(ivec2 q, out float n) {
    return drawn(vec3(whole(q)) - pc.part, n);
}

void main() {
    int edge = gl_VertexIndex / 3;
    int which = gl_VertexIndex - 3 * edge;
    uint next = corner[edge + 1];
    ivec2 a = steps(corner[edge]);
    ivec2 b = steps(next);
    bool is_edge = (next & BEGINS) == 0u; // else all three are one place: nothing
    float n;
    vec3 x;
    if (is_edge && which == 0) {
        // The square is where the middle of the edge is, or on its left if it runs along a side.
        uint square = (pc.kind >> 8) & 15u;
        ivec2 left = ivec2(-sign(b.y - a.y), sign(b.x - a.x));
        ivec2 q = clamp((2 * (a + b) + left) >> (square + 2u), ivec2(0), ivec2((STEPS >> square) - 1)) << square;
        x = drawn(middle(q, 1 << square), n);
    } else {
        ivec2 q = is_edge && which == 2 - int(pc.kind >> 3 & 1u) ? b : a;
        // Beside a tile of another level the border is what the coarser one of the two can draw:
        // a place between two of its corners is on the straight line from one to the other.
        ivec2 side = ivec2(equal(q, ivec2(STEPS))) - ivec2(equal(q, ivec2(0)));
        bool upright = side.x != 0;
        int over = 0;
        uint wide = 0u;
        if (upright != (side.y != 0)) {
            wide = (pc.sides >> (upright ? 2 - 2 * side.x : 10 - 2 * side.y)) & 15u;
            over = (upright ? q.y : q.x) & ((1 << wide) - 1);
        }
        ivec2 along = upright ? ivec2(0, 1) : ivec2(1, 0);
        x = corner_at(q - along * over, n);
        if (over != 0) {
            float n1;
            vec3 line = corner_at(q + along * ((1 << wide) - over), n1) - x;
            float t = float(over) / float(1 << wide);
            x += line * (t * n1 / mix(n, n1, t));
            // Rounded, it may be beside the line. A hair further out nothing shows between them.
            vec3 seen = x - pc.up.xyz * pc.up.w;
            vec3 off = cross(seen, line) * float(side.x - side.y);
            x += off * (pc.hair * sqrt(dot(seen, seen) / max(dot(off, off), 1e-30)));
        }
    }

    float w = dot(pc.ahead.xyz, x) + pc.ahead.w;
    vec2 p = vec2(dot(pc.across.xyz, x) + pc.across.w, dot(pc.down.xyz, x) + pc.down.w);
    // GPUs count in sixteenths of a pixel, or in less. A corner beside the viewer, neither before
    // nor behind them, may be too many of those away for 32 bits: here it is 2^30 at most.
    vec2 grid = 8.0 * vec2(pc.size & 0xffffu, pc.size >> 16);
    vec2 most = abs(p) * grid;
    w = (w < 0.0 ? -1.0 : 1.0) * max(abs(w), max(most.x, most.y) / 1073741824.0);
    // And they round to them. Corners that fall together then do so here, before the viewer and
    // behind them, and what is between them is nothing also where a triangle is cut off.
    if (abs(w) > pc.near) {
        p = round(p / w * grid) / grid * w;
    }
    gl_Position = vec4(p, w - pc.near, w);
}
