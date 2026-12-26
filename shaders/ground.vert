#version 450
// The ground as a surface with real heights (atlas_ground): where a corner of a piece is, and how steep the ground is there.
//
// All lengths are parts of the Earth's radius at the equator, all ways are in the axes of a face of the cube. Every place is
// counted from one that is close to the viewer, as high as they are, and never from the centre of the Earth: docs/parts/ground.md says why, and
// `corner` in crates/atlas_ground/src/tests.rs is the same in the same order, held against 64 bits.

layout(push_constant) uniform Ground {
    // What all pieces on a face share.
    vec4 right_unit;    // xyz: the way to the right of the picture  w: how long a step of the grid is on the face
    vec4 down_u;        // xyz: the way down in it  w: where the first place is on the face, across
    vec4 ahead_v;       // xyz: the way ahead  w: the same, up
    vec4 offset_base;   // xyz: the first place, seen from the viewer  w: how high over the ellipsoid it is, in steps
    vec4 squash_near;   // xyz: how long the Earth is along each axis  w: where the picture begins
    vec2 part;          // How much of a step the first place is beyond a whole one
    // The piece.
    vec2 corner;        // Whole steps from there to its lower left corner
    float cell;         // How many steps its cells are wide: 1 on the finest level that there is
    uint first;         // The word with its first height
} pc;

// Two heights in each word, the first one in its lower half. They are counted from ZERO. A piece has one row and one column more
// on each side than it has corners, so that each of them has a neighbour everywhere. That is an odd number of heights. In the place of
// one more is how far its walls go down.
layout(set = 0, binding = 0, std430) readonly buffer Heights {
    uint two[];
};

// Which way is away from the ground: to the right of the picture, down in it, and ahead. How long it is says nothing.
layout(location = 0) out vec3 v_away;

const int SIDE = 33;
const int WIDE = SIDE + 2;
const int ZERO = 4096; // keep in sync with atlas_ground
const int CORNERS = SIDE * SIDE;
const float OUT = 0.1; // keep in sync with atlas_ground
const float STEP = 0.25 / 6378137.0; // How long a step of heights is: keep in sync with atlas_ground

int height(int number) {
    return int((two[pc.first + uint(number >> 1)] >> (16 * (number & 1))) & 0xffffu);
}

void main() {
    int number = gl_VertexIndex;
    ivec2 at = ivec2(number % SIDE, number / SIDE);
    vec2 beside = vec2(0.0);
    int deeper = 0;
    if (number >= CORNERS) {
        // The foot of a wall, under a corner on the border: below, above, on the left and on the right side. It stands a little outside, under
        // the ground beside it. So a wall is never a line, wherever one looks from. Under a corner of the piece it stands outside both ways, where
        // that of the other wall is: else there would be a gap between the two.
        int side = at.y - SIDE;
        at = side < 2 ? ivec2(at.x, side * (SIDE - 1)) : ivec2((side - 2) * (SIDE - 1), at.x);
        beside = OUT * (vec2(equal(at, ivec2(SIDE - 1))) - vec2(equal(at, ivec2(0))));
        deeper = height(WIDE * WIDE);
    }
    number = (at.y + 1) * WIDE + at.x + 1;
    float steps = float(height(number) - ZERO - deeper);
    float to_right = float(height(number + 1) - height(number - 1)) * STEP;
    float upwards = float(height(number + WIDE) - height(number - WIDE)) * STEP;
    vec3 d = vec3((pc.corner + (vec2(at) + beside) * pc.cell - pc.part) * pc.right_unit.w, 0.0);
    vec3 place = vec3(pc.down_u.w, pc.ahead_v.w, 1.0);
    vec3 squash = pc.squash_near.xyz;

    // How far beside the first place it is on a ball: normalize(place + d) - normalize(place), without that difference.
    float len = length(place);
    float more = dot(2.0 * place + d, d);
    float longer = sqrt(len * len + more);
    vec3 x = (d - place * (more / ((longer + len) * len))) / longer;
    vec3 s = (place + d) / longer;
    float two_cells = 2.0 * pc.cell * pc.right_unit.w / longer;

    // Which way up is at the first place, and how far that turns on the way: the same once more.
    vec3 up = place / (len * squash);
    len = length(up);
    up /= len;
    d = x / (squash * len);
    more = dot(2.0 * up + d, d);
    longer = sqrt(1.0 + more);
    vec3 turned = (d - up * (more / (longer + 1.0))) / longer;

    // How much higher it is than the first place, and how high. (Both are whole numbers of steps, so nothing is lost in between. They are worked out here and
    // no earlier: until then it keeps one number, and not two.)
    vec3 p = pc.offset_base.xyz + up * ((steps - pc.offset_base.w) * STEP) + x * squash + turned * (steps * STEP);
    gl_Position = vec4(dot(pc.right_unit.xyz, p), dot(pc.down_u.xyz, p), pc.squash_near.w, dot(pc.ahead_v.xyz, p));

    // From the corner on its left to that on its right the ground goes so far along the Earth and so far up, and as much from the one
    // below to the one above. Across both is away from it. (The foot of a wall has what its top has, but for what the
    // Earth turns on a tenth of a cell: 0.01 degrees.)
    up += turned;
    vec3 along = (vec3(1.0, 0.0, 0.0) - s * s.x) * squash + up * (to_right / two_cells);
    vec3 across = (vec3(0.0, 1.0, 0.0) - s * s.y) * squash + up * (upwards / two_cells);
    vec3 away = cross(along, across);
    v_away = vec3(dot(normalize(pc.right_unit.xyz), away), dot(normalize(pc.down_u.xyz), away), dot(pc.ahead_v.xyz, away));
}
