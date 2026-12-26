#version 450
#extension GL_GOOGLE_include_directive : require
// Globe pass, vertex stage: one screen-covering triangle, no vertex buffers. It
// says where the middle of the picture is: a pixel finds its ray from where it is
// itself (globe.frag, `main`), so nothing here is interpolated. With a table of the
// picture's air it says where in that which ray is, too (air.glsl).
//
// With points of light in the sky (docs/parts/planets.md) there is one more
// triangle for each of them, just large enough for its light. The fragment stage
// is the same for all: a pixel with a point in it shows what it shows without,
// and that light. Off, that is as absent here as it is there. A planet comes with
// the constants below. Stars (docs/parts/stars.md) are in a buffer, and one draw
// has as many as can be seen: from vertex 3 on, three for each.

layout(constant_id = 0) const bool F_ATMOSPHERE = true;
layout(constant_id = 8) const bool F_SUN = true;
layout(constant_id = 14) const bool F_MOON = true;
layout(constant_id = 15) const bool F_POINTS = true;
// The light that nobody sees any more on this output, for a white of 1
// (atlas_globe::look::unseen).
layout(constant_id = 16) const float FAINTEST = 3e-4;
layout(constant_id = 17) const bool F_STARS = true; // not without points
layout(constant_id = 18) const bool F_RELIEF = true;
layout(constant_id = 21) const bool F_AIR_TABLE = true; // (see globe.frag)
layout(constant_id = 22) const int AURORA_IMAGE = 0;    // (see there, too)

layout(push_constant, std430) uniform Push {
    vec4 cam_o; // where the viewer is              (see globe.frag)
    vec4 cam_r; // xyz: right * tan(fov_x / 2)      w: exposure
    vec4 cam_u; // xyz: up * tan(fov_y / 2)         w: angular size of one pixel
    vec4 cam_f; // xyz: forward                     w: unused
    vec4 sun;   // xyz: direction to the sun (ECEF) w: sun illuminance
    vec4 moon, moonlight; // see globe.frag
    // Only with points. Where one is (ECEF), as long as its light is in a pixel right
    // there. No light: this is the triangle that covers the screen.
    vec3 point;
    // Four numbers of 8 bits: how much red, green and blue there is in that light,
    // in hundredths of what sunlight has, and how many pixels of this screen look
    // like one, in 15ths (no fewer than 1.4: atlas_globe::points). In the highest bit
    // whether it is the light of the Moon: its glare is for the triangle that covers the
    // screen.
    uint look;
    // For stars these four are how the sky is turned: a quaternion, whose square is
    // that number of pixels.
} pc;

// The brightest first (atlas_geo::stars). Three floats: where it is by the Earth's
// equator of the year 2000, as long as it is bright, as a part of the sun's light.
// And its colour as in `look`.
layout(set = 1, binding = 0, std430) readonly buffer Stars {
    uvec4 star[];
};

out gl_PerVertex {
    vec4 gl_Position;
};
// Where the middle of the picture is, in pixels (xy), and how far it is from one to
// the next if the picture goes from -1 to 1 (zw).
layout(location = 0) flat out vec4 v_picture;
// Where the point is, in pixels (xy). At a distance of 1/z of them a pixel gets 1/e of
// its light. Its glare is as bright everywhere up to so far from it, in these units, that
// this is the square of it (w: 0, but for the Moon).
layout(location = 1) flat out vec4 v_point;
// xyz: that light  w: how much of it is so little that nobody sees it
layout(location = 2) flat out vec4 v_light;
// Its glare: what is too bright for the screen scatters in the eye.
// xyz: how bright it looks for every doubling  w: how strong it is
layout(location = 3) flat out vec4 v_glare;
// To the upper left of the picture, in ECEF. Light on the ground comes from there (docs/parts/relief.md),
// and from half way up the sky, so that this is sqrt(1/2) long.
layout(location = 4) flat out vec3 v_upper_left;
// Only with a table of the air (`Air` in air.glsl).
layout(location = 5) flat out vec4 v_air_ground;
layout(location = 6) flat out vec4 v_air_sky;
layout(location = 7) flat out vec4 v_air_side;
// And only with the Moon: that of its light has the same rows, and columns of its own.
layout(location = 8) flat out vec4 v_moon_columns; // of rays to the ground, and of rays to the sky
layout(location = 9) flat out vec4 v_moon_side;
// Only where the aurora is read out of an image: how many texels that has, across and down.
layout(location = 10) flat out vec2 v_texels;

#include "air.glsl"

// Glare that is so strong, for a white of 1, looks 0.7 times as bright, and what is
// stronger as bright as the logarithm of that (globe.frag, docs/parts/planets.md).
const float DAZZLES = 0.01;
// And no point is brighter than this, or it would fill the picture through a long lens.
// To the naked eye Venus is as bright, and no star is.
const float BRIGHTEST = 2000.0;

const float FAR = 1.0, AHEAD = 2.0; // see globe.frag

void main() {
    int corner = gl_VertexIndex;
    if (F_STARS) {
        corner %= 3;
    }
    vec2 around = vec2(float((corner << 1) & 2), float(corner & 2)) * 2.0 - 1.0;
    vec2 ndc = around;
    vec3 r = pc.cam_r.xyz, u = pc.cam_u.xyz, f = pc.cam_f.xyz;
    // Pixels are square where the Earth is no unit sphere.
    const vec3 TO_ECEF = vec3(1.0, 1.0, B_OVER_A);
    vec2 half_a_screen = vec2(length(r * TO_ECEF), length(u * TO_ECEF));
    // (There is a whole number of pixels, so this is exact.)
    vec2 middle = 0.5 * floor(2.0 * half_a_screen / pc.cam_u.w + 0.5);
    if (F_AIR_TABLE) {
        // (Where the viewer is, also if the constants say something else, for he is far away.)
        bool is_far = pc.cam_o.w > FAR;
        vec3 o = pc.cam_o.xyz - (is_far ? pc.cam_o.w - AHEAD : 0.0) * f;
        float c = is_far ? dot(o, o) - 1.0 : pc.cam_o.w;
        Air air = air_of(o, c, pc.sun.xyz);
        v_air_ground = air.ground;
        v_air_sky = air.sky;
        v_air_side = air.side;
        if (F_MOON) {
            air = air_of(o, c, normalize(pc.moonlight.xyz * TO_ECEF));
            v_moon_columns = vec4(air.ground.xy, air.sky.xy);
            v_moon_side = air.side;
        }
    }
    if (F_POINTS) {
        v_point = vec4(0.0);
        v_light = vec4(0.0);
        v_glare = vec4(0.0);
        vec3 to = pc.point + 1e-18; // (so that it is a direction without a point, too)
        float most = length(pc.point);
        uint look = pc.look;
        float fine = float(pc.look >> 24 & 127u) / 15.0; // so many pixels look like one of an ordinary screen
        bool screen = most == 0.0 || pc.look >> 31 == 1u; // the triangle that covers it
        if (F_STARS) {
            if (gl_VertexIndex > 2) {
                screen = false;
                uvec4 it = star[gl_VertexIndex / 3 - 1];
                vec4 turn = vec4(pc.point, uintBitsToFloat(pc.look));
                fine = dot(turn, turn);
                to = uintBitsToFloat(it.xyz);
                float light = length(to);
                to += cross(turn.xyz, cross(turn.xyz, to) + turn.w * to) * (2.0 / fine);
                look = it.w;
                float pixel = fine * pc.cam_u.w;
                // As atlas_globe::points does it for planets.
                float z = dot(to * TO_ECEF, f) / light;
                most = z > 0.001 ? light * pc.sun.w / (0.5 * 3.14159265 * pixel * pixel * z * z * z) : 0.0;
            }
        }
        // What nobody sees has no triangle: until somebody does, all three corners of a light are in one place.
        // (Those of the globe's own one remain where they are. A light that kept them would draw the
        // whole globe once more, and the picture would not even show it.)
        if (!screen) {
            ndc = vec2(2.0);
        }
        to = normalize(to);
        most *= pc.cam_r.w; // from here on as on the screen
        most = screen ? most : min(most, BRIGHTEST);
        // Where in the picture it is. (Of what is not ahead there is no light.)
        vec3 it = to * TO_ECEF;
        vec2 at = vec2(dot(it, r), -dot(it, u)) / (half_a_screen * half_a_screen * max(dot(it, f), 1e-3));
        // Where the way there comes closest to the Earth. (Of who is far away it is known where the
        // ray passes it, as in globe.frag.)
        vec3 aside = at.x * r - at.y * u, ray = f + aside;
        bool is_far = pc.cam_o.w > FAR;
        float ahead = is_far ? pc.cam_o.w - AHEAD : 0.0;
        vec3 o = pc.cam_o.xyz + aside * ahead;
        float c = is_far ? dot(o, o) - 1.0 : max(pc.cam_o.w, 1e-8);
        float b = dot(o, normalize(ray));
        float down = ahead * length(ray) - b; // how far ahead the lowest point is
        float into = (down > 0.0 ? b * b : 0.0) - c; // more than 0: the ground is in the way
        vec3 comes = vec3(1.0);
        if (F_ATMOSPHERE) {
            // How much of the light comes through the air, roughly. `way` is through how much of it, in
            // units of all that is above the ground. For who looks up that follows from how steeply,
            // and from how high he stands: 1/e of it is left for every 8 km. For who looks down it is
            // most around the lowest point of the way, 35 units on either side if that is on the ground.
            float up = min(down, 0.0);
            float way = exp(min(into * 398.6, 9.0)) * (1.0 + clamp(35.0 * down, 0.0, 1.0)) / sqrt(up * up + 8e-4);
            comes = exp(-way * vec3(0.05, 0.12, 0.26));
        }
        // (The fragment stage knows better what the air does to the light itself, and of which pixels
        // the Earth takes it. Here it is about glare, and about what certainly nobody sees.)
        if (most * comes.x > FAINTEST) {
            // How far the middle of the light is under the edge of the Earth, as an angle.
            float level = max(down, 0.0);
            float below = min(down, 0.0) + into / (level + sqrt(max(level * level - into, 0.0)));
            // Behind the sun and the Moon there is no light, and no glare.
            float radius = 1e-9, enough = 1.0 / most; // with so much of its light it is as bright as white
            float high = radius; // so far up and down from its middle there is light
            if (F_SUN) {
                comes *= step(dot(to, pc.sun.xyz), 0.99998919);
            }
            if (F_MOON) {
                float sine = length(pc.moon.xyz);
                if (screen) { // it is no point
                    radius = sine;
                    enough = 1.0 / (pc.moon.w * pc.cam_r.w);
                    // That is as far as the edge of the disc. Up is away from the Earth, across the way there: that
                    // is o - to * b, and where the Moon sets it is one unit long. (This is how far that goes along
                    // to - pc.moon.xyz / sine, and needs fewer numbers at a time.)
                    float along = dot(o, to) - b - (dot(o, pc.moon.xyz) - b * dot(to, pc.moon.xyz)) / sine;
                    high = max(sine - abs(along), high);
                } else {
                    comes *= step(sine, distance(to, pc.moon.xyz / sine));
                }
            }
            // Nor behind the Earth. The Moon's sets as slowly as its lit part. (With air, too: what is said above of
            // a way through the ground lets a bright light shine for minutes after it has set.)
            comes *= clamp(0.5 - 0.5 * below / high, 0.0, 1.0);
            // Eyes see no colour in what is faint. (There is a function for three of four such numbers. Some
            // GPUs get it wrong: docs/DRIVERS.md.)
            vec3 color = vec3(uvec3(look) >> uvec3(0, 8, 16) & 255u) / 100.0;
            color = mix(vec3(1.0), color, min(0.25 * most, 1.0)) / pc.cam_r.w;
            float little = FAINTEST / most;
            float reach = -log(little); // the square of how far away there is no more than that
            // What is more than white. (Of a glare as faint as this nobody would see anything.)
            float over = most * (comes.x - enough);
            if (over > 2e-3) {
                // See globe.frag for how it spreads, and for why there is no pow().
                v_glare = vec4(color * comes * (DAZZLES * 0.6931472 / comes.x), 0.8685 / DAZZLES * over);
                reach = max(reach, exp2(0.66667 * log2(v_glare.w / 0.2214)) - 8.927);
            }
            // (The light of the Moon is that of its disc, in globe.frag. Here 1 leaves nothing of the bell, and
            // with 0 no pixel looks for a glare.)
            v_light = vec4(color * most, screen ? step(2e-3, over) : little);
            // The circle around the light in which there is more than that, and
            // around it the same triangle as that of the screen: the largest
            // circle in that one has its middle at 0.1716 and is 1.1716 wide.
            vec2 away = (around - 0.1716) * (0.8535 * sqrt(reach));
            // The light spreads like a bell, with a standard deviation of half a pixel.
            ndc = screen ? ndc : at + away * (0.7071 * fine) / middle;
            float size = radius / (pc.cam_u.w * fine); // (the glare is even as far as half of its radius)
            v_point = vec4(middle + middle * at, 1.4142 / fine, 0.5 * size * size);
        }
    }
    gl_Position = vec4(ndc, 0.0, 1.0);
    // Last, because a compiler may write all of the results at the end, and keeps until then what was ready before
    // (docs/PHONES.md).
    v_picture = vec4(middle, 1.0 / middle);
    if (AURORA_IMAGE == 2) {
        // The picture need not be a whole number of these texels wide. And the first of them has
        // its middle at the corner of the picture: so every pixel lies between four.
        middle = half_a_screen / pc.cam_u.w;
        v_picture = vec4(middle + 0.5, 1.0 / middle);
    }
    if (AURORA_IMAGE == 1) {
        // There is room for one for 2 x 2 pixels, and there is one behind the last pixel (atlas_globe::aurora). But of
        // the picture that people see: if the world is drawn smaller, the number of the instance says how many
        // (atlas_globe::aurora::told).
        int told = gl_InstanceIndex >> 2;
        v_texels = told == 0 ? floor(middle) + 2.0 : vec2(float(told & 0x7fff), float((told >> 15) & 0x7fff));
    }
    if (F_RELIEF) {
        // The upper left is that of what people see. A display that is turned wants a picture that is turned
        // clockwise, by so many quarters as the engine says with the number of the instance.
        int quarters = gl_InstanceIndex;
        float up = float(1 - (quarters & 2)), aside = float(((quarters + 1) & 2) - 1);
        vec2 wide = middle * pc.cam_u.w; // half_a_screen
        v_upper_left = sqrt(0.5) * TO_ECEF * (u * (up / wide.y) + r * (aside / wide.x));
    }
}
