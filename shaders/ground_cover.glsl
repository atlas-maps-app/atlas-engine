// What covers the ground: the colour of the land at a place, out of tiles with a class for each cell
// (docs/parts/cover.md). For the globe's program, which has it as an optional part (globe.frag).
//
// A tile is 256 x 256 cells, and one more row and column on every side with those of its neighbours. So everything that is
// around a place is in one tile, whichever that is. One read gets the four cells nearest to it, and where cells are large in the
// picture three more get all nine around it. A border goes where two classes have as much weight as each other: round,
// and not along the cells.

// (Keep these in sync with atlas_cover.)
const uint COVER_ROWS = 128u;
const uint COVER_CLASSES = 12u;
const uint COVER_PLAIN = 116u; // from here on a tile is of one class, below it is in the image
const float COVER_ROUND = 1.5; // a cell is large in the picture if it is wider than 2 to the power of this, in pixels

// A class for each cell, as a number of 255ths.
layout(set = 0, binding = 3) uniform mediump sampler2DArray u_cover;
layout(set = 0, binding = 4, std140) uniform Cover {
    // Which tiles are there, and where. The number of a tile times `scatter` says in which row it stands (the upper 7 bits),
    // and what of it is told there (the others). The 7 lowest bits of an entry are 1 more than where it is in the image, or
    // COVER_PLAIN and its class. With 0 there is nothing.
    uvec4 tiles[COVER_ROWS];
    vec4 colours[COVER_CLASSES];
    uint scatter;
    uint finest;    // the finest level that there is anywhere
    float coarser;  // so many levels coarser than a pixel asks for, if there are more tiles in view than places for them
} cover;

// The entry of the tile that `at` is in, on this level. `at` goes from 0 to 1 across the face and up.
uint cover_entry(uint face, vec2 at, uint level) {
    uint tiles = 1u << level;
    uvec2 tile = min(uvec2(at * float(tiles)), uvec2(tiles - 1u));
    uint number = ((((tiles + tile.y) << level) + tile.x) * 8u + face) * cover.scatter;
    uvec4 row = cover.tiles[number >> 25];
    uvec4 found = mix(uvec4(0u), row & 127u, equal(row >> 7, uvec4(number & 0x1ffffffu)));
    return found.x | found.y | found.z | found.w;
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

// The colour at `s` (unit space) if a pixel is `along` wide there, or long, in units of the Earth's radius.
vec3 cover_color(vec3 s, float along) {
    // Which face of the cube it is on, and where: the first axis that is as long as any other, and the two after it.
    vec3 size = abs(s);
    bool is_x = size.x >= max(size.y, size.z);
    bool is_y = size.y >= size.z;
    vec3 on = mix(mix(s, s.zxy, bvec3(is_y)), s.yzx, bvec3(is_x));
    uint face = mix(mix(4u, 2u, is_y), 0u, is_x);
    // On the other side of the Earth the two axes change places.
    bool behind = on.z < 0.0;
    on.xy = mix(on.xy, on.yx, bvec2(behind));
    face += uint(behind);
    float middle = abs(on.z);
    vec2 at = 0.5 + 0.5 * on.xy / middle;

    // The level on which a cell is one to two pixels wide. (Towards the edges of a face cells get smaller, one way as
    // `middle` does and the other way as its square.)
    float cells = 128.0 * along;
    float wanted = -0.5 * log2(cells * cells / (middle * middle * middle));
    mediump vec3 color = vec3(0.0);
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
                color += counts * cover.colours[max(entry, COVER_PLAIN) - COVER_PLAIN].xyz;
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
                color += seen.x * cover.colours[kinds.x].xyz;
                color += seen.y * cover.colours[kinds.y].xyz;
                color += seen.z * cover.colours[kinds.z].xyz;
                color += seen.w * cover.colours[kinds.w].xyz;
            }
        }
    }
    return color;
}
