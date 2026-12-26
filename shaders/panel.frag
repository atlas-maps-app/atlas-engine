#version 450
// A panel of characters over the picture, fragment stage: which character this pixel is in, which dot of it, and whether that is
// ink. All of it in whole numbers, from the pixel's own place: a dot is so many whole pixels, with no edge between two
// colours (docs/parts/panel.md).

layout(push_constant, std430) uniform Push {
    vec2 pixel;
    uvec2 at;
    uvec2 cells;
    uint scale;
    uint first;
} pc;

layout(constant_id = 0) const uint QUARTERS = 0u;

// First the letters, four words each, a bit for a dot: the lowest one is the upper left. Then for each frame that may be in
// flight 16 colours, ten bits for each of red, green and blue as the output stores them, and the characters
// (atlas_frame::panel says what is in one).
layout(set = 0, binding = 0, std430) readonly buffer Words {
    uint word[];
};

layout(location = 0) out vec4 o_color;

// Where in the picture this pixel is, as in shaders/name.frag.
vec2 here() {
    vec2 size = round(2.0 / pc.pixel);
    vec2 place;
    if (QUARTERS == 1u) {
        place = vec2(gl_FragCoord.y, size.y - gl_FragCoord.x);
    } else if (QUARTERS == 2u) {
        place = size - gl_FragCoord.xy;
    } else if (QUARTERS == 3u) {
        place = vec2(size.x - gl_FragCoord.y, gl_FragCoord.x);
    } else {
        place = gl_FragCoord.xy;
    }
    return place;
}

void main() {
    // (No pixel of the rectangle is outside of it. If a GPU thought so it would still not read behind the characters.)
    uvec2 place = min((uvec2(here()) - pc.at) / pc.scale, pc.cells * uvec2(8u, 16u) - 1u);
    uvec2 cell = place >> uvec2(3u, 4u);
    uint letter = word[pc.first + 16u + cell.y * pc.cells.x + cell.x];
    place &= uvec2(7u, 15u);
    // A quarter of one that is twice as large. (Whether a number without a sign is 0 is a question that Samsung's drivers for
    // Xclipse before version 25 get wrong now and then. Whether it is 1 is another one.)
    if ((letter >> 24u & 1u) == 1u) place = (place >> 1u) + (uvec2(letter >> 25u, letter >> 26u) & 1u) * uvec2(4u, 8u);
    uint dots = word[4u * (letter & 127u) + (place.y >> 2u)];
    bool ink = (dots >> (8u * (place.y & 3u) + place.x) & 1u) == 1u;
    uint color = word[pc.first + ((ink ? letter >> 8u : letter >> 12u) & 15u)];
    float hides = ink ? 1.0 : float(letter >> 16u & 255u) / 255.0;
    o_color = vec4(vec3(uvec3(color, color >> 10u, color >> 20u) & 1023u) / 1023.0 * hides, hides);
}
