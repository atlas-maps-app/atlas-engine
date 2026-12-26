// Photos of the ground, from satellites and aeroplanes: the colour that it has at a place, out of tiles
// (docs/parts/photos.md). For the globe's program, which has it as an optional part (globe.frag).
//
// A tile has the cells of its neighbours around its own (ground_tiles.glsl). So a GPU mixes the four cells around a place by itself.

// Red, green and blue as sRGB, and how much the photo counts there: less than 1 where it ends.
layout(set = 0, binding = 5) uniform mediump sampler2DArray u_photos;
layout(set = 0, binding = 6, std140) uniform Photos {
    // Which tiles are there, and where: 1 more than where one is in the image.
    uvec4 tiles[TILE_ROWS];
    vec4 colours[12]; // nothing here
    uint scatter;
    uint finest;    // the finest level that there is anywhere
    float coarser;  // so many levels coarser than a pixel asks for, if there are more tiles in view than places for them
    uint coarsest;  // no tile of a coarser one is there now
} photos;

uint photo_entry(uint face, vec2 at, uint level) {
    uint number = tile_number(face, at, level) * photos.scatter;
    return tile_told(photos.tiles[number >> 25], number);
}

// The colour at `s` (unit space, of any length) if a pixel is `along` wide there, in units of the Earth's radius, and how much of it counts
// there (w).
vec4 photo_color(vec3 s, float along) {
    uint face;
    vec2 at;
    float middle = tile_face(s, face, at);
    float level = clamp(tile_level(middle, along) - photos.coarser, 0.0, float(photos.finest));
    mediump vec4 color = vec4(0.0);
    for (int i = 0; i < 2; ++i) {
        // Shortly before the next one sets in it comes in little by little, so that nothing jumps in flight.
        float counts = abs(float(1 - i) - clamp(4.0 * fract(level) - 3.0, 0.0, 1.0));
        if (counts > 0.0) {
            uint here = uint(level) + uint(i);
            uint entry = photo_entry(face, at, here);
            // What is not there is shown out of a coarser one that is.
            while (entry < 1u && here > photos.coarsest) {
                --here;
                entry = photo_entry(face, at, here);
            }
            if (entry >= 1u) {
                float tiles = float(1u << here);
                vec2 on = at * tiles;
                // From the edge of the first cell of the hem on. (At the end of a face: as in ground_cover.glsl.)
                vec2 place = (on - clamp(floor(on), 0.0, tiles - 1.0)) * 256.0 + 1.0;
                mediump vec4 there = textureLod(u_photos, vec3(place / 258.0, float(entry - 1u)), 0.0);
                color += counts * there.w * vec4(there.xyz, 1.0);
            }
        }
    }
    color.xyz /= max(color.w, 1e-3);
    return color;
}
