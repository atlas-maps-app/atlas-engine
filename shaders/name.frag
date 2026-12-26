#version 450
// Names, fragment stage: how much of a pixel is ink, and how much halo. The samples of a letter say how
// far it is to the edge of its ink, and between them that is read as from a picture
// (docs/parts/names.md).

layout(push_constant, std430) uniform Push {
    vec4 halo;
    vec2 pixel;
    float reach;
    float size;
    vec4 ink;
    vec2 at;
    float lean;
} pc;

layout(set = 0, binding = 0, std430) readonly buffer Words {
    uint word[];
};

const float STEPS = 40.0; // samples in the size of the type, one after the other
const float UNITS = 1024.0;
const float EDGE = 168.0; // the sample at the edge of the ink. One more is a unit further inside.

layout(location = 0) flat in vec4 v_first;
layout(location = 1) flat in uvec4 v_image;
layout(location = 0) out vec4 o_color;

#ifdef TURNED
layout(constant_id = 0) const uint QUARTERS = 1u; // as in shaders/name.vert

// Where in the picture this pixel is. (Exactly there: the size is a whole number, and these are halves. So
// from here on all is as on a display that is not turned, to the last bit.)
vec2 here() {
    vec2 size = round(2.0 / pc.pixel);
    vec2 place;
    if (QUARTERS == 1u) {
        place = vec2(gl_FragCoord.y, size.y - gl_FragCoord.x);
    } else if (QUARTERS == 2u) {
        place = size - gl_FragCoord.xy;
    } else {
        place = vec2(size.x - gl_FragCoord.y, gl_FragCoord.x);
    }
    return place;
}
#endif

float at(uint i) {
    return float(word[i >> 2] >> (8u * (i & 3u)) & 255u);
}

// How deep a place is in the ink of a letter, as its samples say it: 0 is as far outside as beyond its
// image. (It is always a number: the engine refuses names for which it might be none.)
float deep(vec2 place, uint first, uint samples) {
    uvec2 size = uvec2(samples & 255u, samples >> 8);
    float inside = 0.0;
    if (all(greaterThanEqual(place, vec2(0.0))) && all(lessThan(place + 1.0, vec2(size)))) {
        uvec2 whole = uvec2(place);
        vec2 part = place - vec2(whole);
        uint i = first + whole.y * size.x + whole.x;
        vec2 both = mix(vec2(at(i), at(i + size.x)), vec2(at(i + 1u), at(i + size.x + 1u)), part.x);
        inside = mix(both.x, both.y, part.y);
    }
    return inside;
}

void main() {
    // From the first sample of both images. (Not by way of the corners of the piece: a GPU puts those on
    // a grid, which may be as coarse as a sixteenth of a pixel.)
#ifdef TURNED
    vec4 way = here().xyxy - v_first;
#else
    vec4 way = gl_FragCoord.xyxy - v_first;
#endif
    vec4 place = way * (vec4(STEPS, -STEPS, STEPS, -STEPS) / pc.size);
    // (What leans is upright once every place is moved back to the left as far as it is up.)
    place.xz -= pc.lean * place.yw;
    // Of two letters that is there which is nearer. In pixels, and above 0 inside.
    float far = max(deep(place.xy, v_image.x, v_image.y), deep(place.zw, v_image.z, v_image.w));
    far = (far - EDGE) * pc.size / UNITS;
    // A pixel is ink as far as the edge of the ink goes through it.
    float full = clamp(far + 0.5, 0.0, 1.0);
    float around = clamp(far + 0.5 + pc.reach, 0.0, 1.0) * pc.halo.a;
    // The ink over the halo, and both over what is there: as much of it as the last number leaves.
    o_color = vec4(mix(pc.halo.rgb * around, pc.ink.rgb, full), mix(around, 1.0, full)) * pc.ink.a;
}
