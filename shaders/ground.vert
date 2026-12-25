#version 450
// The ground as a surface with real heights (atlas_ground): where a corner of a piece is. It gives nothing but a place, and
// what is drawn is nothing but depth.
//
// All lengths are parts of the Earth's radius at the equator, all ways are in the axes of a face of the cube. Every place is
// counted from one that is close to the viewer, and never from the centre of the Earth: docs/parts/ground.md says why, and
// `corner` in crates/atlas_ground/src/tests.rs is the same in the same order, held against 64 bits.

layout(push_constant) uniform Ground {
    // What all pieces on a face share.
    vec4 right_unit;    // xyz: the way to the right of the picture  w: how long a step of the grid is on the face
    vec4 down_u;        // xyz: the way down in it  w: where the first place is on the face, across
    vec4 ahead_v;       // xyz: the way ahead  w: the same, up
    vec4 offset_metre;  // xyz: the first place, seen from the viewer  w: how long a step of heights is
    vec4 squash_near;   // xyz: how long the Earth is along each axis  w: where the picture begins
    vec2 part;          // How much of a step the first place is beyond a whole one
    // The piece.
    vec2 corner;        // Whole steps from there to its lower left corner
    float cell;         // How many steps its cells are wide: 1 on the finest level that there is
    uint first;         // The word with its first height
} pc;

// Two heights in each word, the first one in its lower half. They are counted from ZERO. A piece has an odd number of them. In the
// place of one more is how far its walls go down.
layout(set = 0, binding = 0, std430) readonly buffer Heights {
    uint two[];
};

const int SIDE = 33;
const int ZERO = 4096; // keep in sync with atlas_ground
const int CORNERS = SIDE * SIDE;

void main() {
    int number = gl_VertexIndex;
    ivec2 at = ivec2(number % SIDE, number / SIDE);
    int deeper = 0;
    if (number >= CORNERS) {
        // The foot of a wall, under a corner on the border: below, above, on the left and on the right side.
        int side = at.y - SIDE;
        at = side < 2 ? ivec2(at.x, side * (SIDE - 1)) : ivec2((side - 2) * (SIDE - 1), at.x);
        number = at.y * SIDE + at.x;
        deeper = int(two[pc.first + uint(CORNERS >> 1)] >> 16);
    }
    float h = float(int((two[pc.first + uint(number >> 1)] >> (16 * (number & 1))) & 0xffffu) - ZERO - deeper) * pc.offset_metre.w;
    vec3 d = vec3((pc.corner + vec2(at) * pc.cell - pc.part) * pc.right_unit.w, 0.0);
    vec3 place = vec3(pc.down_u.w, pc.ahead_v.w, 1.0);
    vec3 squash = pc.squash_near.xyz;

    // How far beside the first place it is on a ball: normalize(place + d) - normalize(place), without that difference.
    float len = length(place);
    float more = dot(2.0 * place + d, d);
    float longer = sqrt(len * len + more);
    vec3 x = (d - place * (more / ((longer + len) * len))) / longer;

    // Which way up is at the first place, and how far that turns on the way: the same once more.
    vec3 up = place / (len * squash);
    len = length(up);
    up /= len;
    d = x / (squash * len);
    more = dot(2.0 * up + d, d);
    longer = sqrt(1.0 + more);
    vec3 turned = (d - up * (more / (longer + 1.0))) / longer;

    vec3 p = pc.offset_metre.xyz + up * h + x * squash + turned * h;
    gl_Position = vec4(dot(pc.right_unit.xyz, p), dot(pc.down_u.xyz, p), pc.squash_near.w, dot(pc.ahead_v.xyz, p));
}
