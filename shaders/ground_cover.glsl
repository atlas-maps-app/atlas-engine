// What covers the ground: the colour of the land at a place, out of tiles with a class for each cell
// (docs/parts/cover.md). For the globe's program, which has it as an optional part (globe.frag).
//
// Everything that is around a place is in one tile (ground_tiles.glsl). One read gets the four cells nearest to it, and where cells are large in the
// picture three more get all nine around it. A border goes where two classes have as much weight as each other: round,
// and not along the cells.

// (Keep these in sync with atlas_cover.)
const uint COVER_CLASSES = 12u;
const uint COVER_PLAIN = 116u; // from here on a tile is of one class, below it is in the image
const float COVER_ROUND = 1.5; // a cell is large in the picture if it is wider than 2 to the power of this, in pixels

// A class for each cell, as a number of 255ths.
layout(set = 0, binding = 3) uniform mediump sampler2DArray u_cover;
layout(set = 0, binding = 4, std140) uniform Cover {
    // Which tiles are there, and where: 1 more than where one is in the image, or COVER_PLAIN and its class.
    uvec4 tiles[TILE_ROWS];
    vec4 colours[COVER_CLASSES]; // and 1, or 0 for the class that says that nobody knows what is there
    uint scatter;
    uint finest;    // the finest level that there is anywhere
    float coarser;  // so many levels coarser than a pixel asks for, if there are more tiles in view than places for them
} cover;

// What is told of the tile that `at` is in, on this level.
uint cover_entry(uint face, vec2 at, uint level) {
    uint number = tile_number(face, at, level) * cover.scatter;
    return tile_told(cover.tiles[number >> 25], number);
}

// What two cells beside each other have of a place that is so far from the middle of the first, along one axis: a spline over the three
// nearest cells, or a line between the two.
mediump vec2 cover_part(float place, bool is_round) {
    mediump vec2 away = abs(vec2(place, place - 1.0));
    mediump vec2 far = max(1.5 - away, 0.0), close = max(0.5 - away, 0.0);
    return is_round ? 0.5 * far * far - 1.5 * close * close : 1.0 - away;
}

// 1 for each of these four classes that is the same as this one, and 0 for the others.
mediump vec4 cover_same(mediump vec4 classes, mediump float one) {
    return 1.0 - min(300.0 * abs(classes - one), 1.0);
}

// The colour at `s` (unit space) if a pixel is `along` wide there, or long, in units of the Earth's radius. And for how much of it is known what
// is there, 0 to 1.
vec4 cover_color(vec3 s, float along) {
    uint face;
    vec2 at;
    float middle = tile_face(s, face, at);
    float wanted = tile_level(middle, along);
    mediump vec4 color = vec4(0.0);
    for (int i = 0; i < 2; ++i) {
        float level = clamp(wanted - cover.coarser, 0.0, float(cover.finest));
        // Shortly before the next one sets in it comes in little by little, so that nothing jumps in flight.
        float counts = abs(float(1 - i) - clamp(4.0 * fract(level) - 3.0, 0.0, 1.0));
        if (counts > 0.0) {
            uint here = uint(level) + uint(i);
            uint entry = cover_entry(face, at, here);
            // What is not there yet is shown out of a coarser one that is. (Without an entry, and not on level 0 yet: levels are
            // fewer than 64.)
            while (here > 64u * entry) {
                --here;
                entry = cover_entry(face, at, here);
            }
            if (entry - 1u >= COVER_PLAIN - 1u) { // (0 less 1 is more than any)
                color += counts * cover.colours[max(entry, COVER_PLAIN) - COVER_PLAIN];
            } else {
                // The place from the middle of the first cell of the hem on, in cells, and how large one is in the picture. One that is
                // large has round borders: between the nine cells around a place. For small ones the four nearest do, as nobody
                // sees the difference. (A place right at the end of a face may be rounded to 1, or to less than 0. It is in the last tile
                // there, as `cover_entry` says, and not in the first cell of one behind it. And no `exp2`, which need not be exact.)
                float tiles = float(1u << here);
                vec2 on = at * tiles;
                vec2 place = (on - clamp(floor(on), 0.0, tiles - 1.0)) * 256.0 + 0.5;
                float large = wanted - float(here), sheet = float(entry - 1u);
                // Which classes the four nearest cells have, how near these are, and how much the class of each has of all.
                mediump vec4 classes = vec4(0.0), near = vec4(0.0);
                mediump vec4 share = vec4(0.0);
                for (int four = 0; four < (large > COVER_ROUND ? 4 : 1); ++four) {
                    // Four cells at a time. The next ones are beside them, or above or below, wherever the place is nearer to. (A read in
                    // the middle between four texels gets just these, however exact a GPU is about where it reads. The hem is
                    // one cell wide, and what lies behind it has nothing of the place.)
                    vec2 first = floor(place);
                    first += mix(vec2(-2.0), vec2(2.0), greaterThan(place - first, vec2(0.5))) * vec2(four & 1, four >> 1);
                    mediump vec4 there = textureGather(u_cover, vec3((first + 1.0) / 258.0, sheet));
                    mediump vec2 x = cover_part(place.x - first.x, large > COVER_ROUND);
                    mediump vec2 y = cover_part(place.y - first.y, large > COVER_ROUND);
                    mediump vec4 part = x.xyyx * y.yyxx;
                    if (four == 0) {
                        classes = there;
                        near = part;
                    }
                    share.x += dot(part, cover_same(there, classes.x));
                    share.y += dot(part, cover_same(there, classes.y));
                    share.z += dot(part, cover_same(there, classes.z));
                    share.w += dot(part, cover_same(there, classes.w));
                }
                // The larger a cell is in the picture, the more the class with the most of a place is all that is seen there. The
                // border is a pixel wide then. If a cell is hardly wider than that itself, it is a mixture.
                float sharp = 1.0 - 1.0 / clamp(0.5 * exp2(large), 1.0, 1000.0);
                float most = max(max(share.x, share.y), max(share.z, share.w));
                // (Not less than 16 bits can hold, or it may be 0.)
                vec4 seen = near * max(1.0 - sharp * most / max(share, 1e-4), 0.0);
                seen *= counts / dot(seen, vec4(1.0));
                uvec4 kinds = uvec4(classes * 255.0 + 0.5);
                color += seen.x * cover.colours[kinds.x];
                color += seen.y * cover.colours[kinds.y];
                color += seen.z * cover.colours[kinds.z];
                color += seen.w * cover.colours[kinds.w];
            }
        }
    }
    return color;
}
