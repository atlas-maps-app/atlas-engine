#version 450
// Names, vertex stage: a name is a strip of pieces that follow each other from left to right. In each of
// them there is something to be seen of two letters that follow each other, and shaders/name.frag looks
// at no other. So one piece ends and the next one begins where the letter before the last one is over
// and the one behind it has not begun: in the middle between those two. (Where they reach over and under
// a narrow letter a bit of a halo is missing: docs/parts/names.md.)
//
// Piece n is made of words n - 1 and n: the letters on its left and on its right.

layout(push_constant, std430) uniform Push {
    // The same for all names of a picture.
    vec4 halo;   // The colour around the letters, and how much it hides.
    vec2 pixel;  // One of them, where the picture is 2 wide and 2 high.
    float reach; // How far the halo goes, in pixels.
    // The name.
    float size;  // How large the type is, in pixels.
    vec4 ink;    // The colour of the letters, and how clearly all of it is to be seen.
    vec2 at;     // Where its first letter begins on the line that it stands on, in pixels.
    float lean;  // How far it leans to the right, for as much up.
} pc;

layout(set = 0, binding = 0, std430) readonly buffer Words {
    uint word[];
};

const float STEPS = 40.0;  // samples in the size of the type, one after the other
const float UNITS = 1024.0;
const uint NONE = 0xffffffffu; // before the first letter of a name and behind its last one

layout(location = 0) flat out vec4 v_first;  // the first sample of both images: where in the picture,
layout(location = 1) flat out uvec4 v_image; // and where in the words, in bytes, and their sizes

#ifdef TURNED
// On a display that is turned the picture lies in the image turned clockwise by so many quarters, and
// names stand upright in the picture. So all numbers are about that, up to the end of `main`, and in
// shaders/name.frag as well.
layout(constant_id = 0) const uint QUARTERS = 1u;
#endif

// Where in the line the first sample of a letter's image is and where the last one, across and up.
vec4 ends(uint letter) {
    uint box = word[2u * (letter & 0xffffu) + 1u];
    vec2 first = vec2(ivec2(int(box << 24) >> 24, int(box << 16) >> 24));
    first.x += float(letter >> 16) * STEPS / UNITS;
    return vec4(first, first + vec2(box >> 16 & 255u, box >> 24) - 1.0);
}

uvec2 samples(uint letter) {
    uint about = 2u * (letter & 0xffffu);
    return uvec2(word[about], word[about + 1u] >> 16);
}

void main() {
    int piece = gl_VertexIndex / 6;
    int corner = gl_VertexIndex % 6;
    bool at_right = corner == 1 || corner == 2 || corner == 4;
    bool above = corner == 2 || corner == 4 || corner == 5;

    uint left = word[piece - 1];
    uint right = word[piece];
    v_image = uvec4(0u);
    vec4 a = vec4(0.0), b = vec4(0.0); // (There is always one of the two, and the other one follows from it.)
    if (left != NONE) {
        a = ends(left);
        v_image.xy = samples(left);
    }
    if (right != NONE) {
        b = ends(right);
        v_image.zw = samples(right);
    }
    // Where there is no letter one ends or begins that has no width.
    if (left == NONE) a = b.xyxw;
    if (right == NONE) b = a.zyzw;

    // The letter beyond the end of the piece on this side, if there is one.
    vec4 beyond = at_right ? b.zyzw : a.xyxw;
    uint other = NONE;
    if (at_right && right != NONE) other = word[piece + 1];
    if (!at_right && left != NONE) other = word[piece - 2];
    if (other != NONE) beyond = ends(other);
    float across = 0.5 * (at_right ? a.z + beyond.x : beyond.z + b.x);
    float up = above ? max(a.w, b.w) : min(a.y, b.y);

    // (Down in the picture is up in a letter. One that leans is moved to the right as it goes up.)
    vec2 step = vec2(pc.size, -pc.size) / STEPS;
    // Two of its pieces have the same corners where they meet, or there would be pixels between them.
    if (pc.lean != 0.0) up = above ? max(up, beyond.w) : min(up, beyond.y);
    vec3 leans = pc.lean * vec3(a.y, b.y, up);
    v_first = pc.at.xyxy + vec4(a.x + leans.x, a.y, b.x + leans.y, b.y) * step.xyxy;
    gl_Position = vec4((pc.at + vec2(across + leans.z, up) * step) * pc.pixel - 1.0, 0.0, 1.0);

#ifdef TURNED
    if (QUARTERS == 1u) {
        gl_Position.xy = vec2(-gl_Position.y, gl_Position.x);
    } else if (QUARTERS == 2u) {
        gl_Position.xy = -gl_Position.xy;
    } else {
        gl_Position.xy = vec2(gl_Position.y, -gl_Position.x);
    }
#endif
}
