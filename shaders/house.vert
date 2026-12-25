#version 450
// Buildings, vertex stage: closed meshes in tiles (atlas_buildings), on the plane that touches the
// ellipsoid in the middle of each tile. Here a corner gets its place, the light on it, and what the
// air between it and the viewer does to that. All light is worked out in f64 once for a picture
// (atlas_houses::light): what the sun or the Moon throws on a surface that looks there, what comes from
// the sky and from the ground, and how bright the air is in which they shine.
//
// The globe is drawn behind all buildings and hides none. So what lies behind the horizon is taken away
// here: corners that nobody can see go up to where one can be seen, which is on the line of the horizon.

layout(constant_id = 0) const bool F_ATMOSPHERE = true;
layout(constant_id = 1) const bool ROUND = false; // roofs that are curved: every corner has its say
// So close to where the viewer is nothing is seen, in metres (atlas_frame::NEAR).
layout(constant_id = 5) const float NEAR = 0.1;

layout(push_constant, std430) uniform Push {
    // The same for all tiles of a picture, each times the exposure (red, green, blue).
    // xyz: light on a surface that looks at the sun, or at the Moon
    // Then: light from everywhere else on a wall, how much more of it there is on what looks up, and on
    // what looks to the side where sun or Moon are. Nine numbers, one after the other. All of these are
    // what a white surface makes of that light.
    vec4 direct_all;    // direct, all.r
    vec4 all_up;        // all.gb, up.rg
    vec4 up_side;       // up.b, side
    vec4 air_x;         // The light in the air. w: x of the way to sun or Moon, in the tile's axes
    // The tile.
    vec4 from_y;        // xyz: where the viewer is, in steps to the east, north and up  w: y of that way
    // xyz: what a step to the east, north and up is across the picture, down in it, and ahead in metres.
    // w: three numbers of the plane up to which the Earth hides what is there, seen from the viewer: how
    // much it rises with a step to the east, with one to the north, and how high it is above the viewer.
    vec4 across, down, ahead;
} pc;

// Two words for each corner: steps to the east and to the north; steps up, and which way it looks
// (atlas_buildings::Vertex).
layout(set = 0, binding = 0, std430) readonly buffer Corners {
    uvec2 corner[];
};

// (A curved roof ends where its walls do, and those are drawn by another program.)
out gl_PerVertex {
    invariant vec4 gl_Position;
};
// The light that a flat face gives back: that of its first corner all over. Of a curved one it is what
// it gives back of sun or Moon where it looks straight at them.
layout(location = 0) flat out vec3 v_face;
// Of a curved one: what it gives back of all other light, and how far it is turned to sun or Moon. That is
// below 0 on its other side. (Where their light ends is somewhere between two corners. If each of these
// said how much of it there is, it would go on to the next one.)
layout(location = 1) centroid out vec4 v_round;
// How much of it the air lets through, and what the air adds. (Never from beside the triangle, where
// a pixel's middle may be of which it covers a corner only.)
layout(location = 2) centroid out vec3 v_clear;
layout(location = 3) centroid out vec3 v_haze;

const float PI = 3.14159265358979;
// What buildings look like until somebody says more about them (keep in sync with atlas_houses).
const vec3 WALL_ALBEDO = vec3(0.440, 0.420, 0.390);
const vec3 ROOF_ALBEDO = vec3(0.330, 0.260, 0.230);

// The air, as in globe.frag, in metres.
const vec3 BETA_R = vec3(5.802e-6, 13.558e-6, 33.1e-6);
const float BETA_M_SCA = 3.996e-6;
const float BETA_M_EXT = 4.440e-6;
const vec2 HALF_PER_HEIGHT = 0.5 / vec2(8000.0, 1200.0);
const float MIE_G = 0.8;

// The other way round from atlas_buildings::normal.
vec3 direction(vec2 at) {
    vec3 n = vec3(at, 127.0 - abs(at.x) - abs(at.y));
    float under = max(-n.z, 0.0);
    n.x += n.x < 0.0 ? under : -under;
    n.y += n.y < 0.0 ? under : -under;
    return normalize(n);
}

void main() {
    ivec2 word = ivec2(corner[gl_VertexIndex]);
    vec3 at = vec3(ivec3(word.x << 16, word.x, word.y << 16) >> 16);
    vec3 looks = direction(vec2(ivec2(word.y << 8, word.y) >> 24));

    vec3 way = at - pc.from_y.xyz;
    way.z = max(way.z, dot(vec2(pc.across.w, pc.down.w), way.xy) + pc.ahead.w);
    gl_Position = vec4(dot(pc.across.xyz, way), dot(pc.down.xyz, way), NEAR, dot(pc.ahead.xyz, way));

    // (Neither sun nor Moon shine from below the horizon, but for half of a disc.)
    vec2 aside = vec2(pc.air_x.w, pc.from_y.w);
    vec3 light = vec3(aside, sqrt(max(1.0 - dot(aside, aside), 0.0)));
    vec3 all = vec3(pc.direct_all.w, pc.all_up.xy);
    vec3 up = vec3(pc.all_up.zw, pc.up_side.x);
    float turned = dot(looks, light);
    vec3 other = all + up * looks.z + pc.up_side.yzw * dot(looks.xy, aside);
    // What is less steep than 87 degrees is a roof.
    bool is_roof = ROUND || looks.z > 0.05;
    vec3 albedo = is_roof ? ROOF_ALBEDO : WALL_ALBEDO;
    if (ROUND) {
        v_face = pc.direct_all.xyz * albedo;
        v_round = vec4(other * albedo, turned);
    } else {
        v_face = (pc.direct_all.xyz * max(turned, 0.0) + other) * albedo;
    }

    if (F_ATMOSPHERE) {
        // In metres. (A step is as long as the way ahead changes with it, whichever way that is.)
        float metres = length(pc.ahead.xyz);
        way *= metres;
        float far = max(length(way), 1e-3);
        // How dense air and haze are on average over all heights between here and there: at the middle
        // one, times sinh(x) / x, with its first terms. (To 0.1% for 5 km.)
        vec2 x = way.z * HALF_PER_HEIGHT;
        vec2 z = x * x;
        vec2 dense = exp(-(2.0 * metres * pc.from_y.z + way.z) * HALF_PER_HEIGHT) * (1.0 + z / 6.0 * (1.0 + z / 20.0 * (1.0 + z / 42.0)));
        vec3 lost = BETA_R * dense.x + BETA_M_EXT * dense.y;
        v_clear = exp(-lost * far);
        // How much of the light in the air comes this way (globe.frag, `phases`).
        float mu = dot(way, light) / far;
        float haze = 1.0 + MIE_G * MIE_G - 2.0 * MIE_G * mu;
        vec3 sent = BETA_R * (dense.x * 3.0 / (16.0 * PI) * (1.0 + mu * mu))
            + BETA_M_SCA * dense.y * (1.0 - MIE_G * MIE_G) / (4.0 * PI) / (haze * sqrt(haze));
        v_haze = pc.air_x.xyz * sent / lost * (1.0 - v_clear);
    }
}
