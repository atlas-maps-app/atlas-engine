// Tiles of the ground for the globe's program: which one a place is in, how fine a pixel wants it, and where it is told what there is of it. What
// covers the ground (ground_cover.glsl) and photos of it (ground_photos.glsl) lie in such ones.
//
// A tile is 256 x 256 cells, and one more row and column on every side with those of its neighbours. So everything that is
// around a place is in one tile, whichever that is.

// (Keep these in sync with atlas_cover.)
const uint TILE_ROWS = 128u;

// Which face of the cube `s` (unit space) is on, and where: `at` goes from 0 to 1 across the face and up. What it returns is how near
// that is to the middle of the face, where it is 1.
float tile_face(vec3 s, out uint face, out vec2 at) {
    // The first axis that is as long as any other, and the two after it.
    vec3 size = abs(s);
    bool is_x = size.x >= max(size.y, size.z);
    bool is_y = size.y >= size.z;
    vec3 on = mix(mix(s, s.zxy, bvec3(is_y)), s.yzx, bvec3(is_x));
    face = mix(mix(4u, 2u, is_y), 0u, is_x);
    // On the other side of the Earth the two axes change places.
    bool behind = on.z < 0.0;
    on.xy = mix(on.xy, on.yx, bvec2(behind));
    face += uint(behind);
    float middle = abs(on.z);
    at = 0.5 + 0.5 * on.xy / middle;
    return middle;
}

// The level on which a cell is one to two pixels wide, if a pixel is `along` wide there, in units of the Earth's radius. (Towards the edges of
// a face cells get smaller, one way as `middle` does and the other way as its square.)
float tile_level(float middle, float along) {
    float cells = 128.0 * along;
    return -0.5 * log2(cells * cells / (middle * middle * middle));
}

// The number of the tile that `at` is in, on this level. Times the `scatter` of a table it says in which row of that the tile stands (the
// upper 7 bits), and by what it is found there (the others).
uint tile_number(uint face, vec2 at, uint level) {
    uint tiles = 1u << level;
    uvec2 tile = min(uvec2(at * float(tiles)), uvec2(tiles - 1u));
    return (((tiles + tile.y) << level) + tile.x) * 8u + face;
}

// What is told of the tile with this number in its row: the 7 lowest bits of its entry. With 0 there is nothing.
uint tile_told(uvec4 row, uint number) {
    uvec4 found = mix(uvec4(0u), row & 127u, equal(row >> 7, uvec4(number & 0x1ffffffu)));
    return found.x | found.y | found.z | found.w;
}
