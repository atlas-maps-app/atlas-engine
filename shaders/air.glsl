// The air: what it is made of, how deep it is on the way from a place to space, and where in the table of a picture's
// air which ray is. For globe.frag and globe.vert, and for air_table.frag and air_table.vert, which fill that table.
//
// Lengths are in units of a, the Earth's radius at the equator, and all of it is in unit space, where the Earth is a ball
// of radius 1 (globe.frag). There c = |p|^2 - 1 says how high a place is.

const float PI = 3.14159265358979;
const float WGS84_A = 6378137.0;
const float A_OVER_B = 1.0033640898209764;
const float B_OVER_A = 0.9966471893352525;
const float HALF_E2 = 0.0033471899950706583; // half the first eccentricity squared
const float KM = 1000.0 / WGS84_A;

// What it is made of (Bruneton/Hillaire Earth parameters).
const float R_TOP = 1.0 + 100000.0 / WGS84_A;
const float R_TOP2_M1 = R_TOP * R_TOP - 1.0;
const vec3 BETA_R = vec3(5.802e-6, 13.558e-6, 33.1e-6) * WGS84_A; // Rayleigh scattering
const float BETA_M_SCA = 3.996e-6 * WGS84_A;                       // Mie scattering
const float MIE_G = 0.8; // how much more light the haze sends straight on (Henyey and Greenstein)
const float BETA_M_EXT = 4.440e-6 * WGS84_A;                       // Mie extinction
const vec3 BETA_O = vec3(0.650e-6, 1.881e-6, 0.085e-6) * WGS84_A;  // ozone absorption
const float INV_H_R = WGS84_A / 8000.0;
const float INV_H_M = WGS84_A / 1200.0;
const vec2 INV_H = vec2(INV_H_R, INV_H_M);
const float OZONE_CENTER = 25000.0 / WGS84_A;
const float INV_OZONE_HALF = WGS84_A / 15000.0;
// |p|^2 - 1 where ozone begins, where there is most of it, and where it ends.
const vec3 OZONE_AT = OZONE_CENTER + vec3(-1.0, 0.0, 1.0) / INV_OZONE_HALF;
const vec3 OZONE_C = OZONE_AT * (2.0 + OZONE_AT);

// How much air and haze scatter, times what is always the same in how much of it goes to which side (`phases` in
// globe.frag has the rest): per steradian. (Drivers put constants together where they can. In `phases` they could not
// if there may be a Moon, for its light and the sun's are chosen between. Then the last bit of a day's pixel would
// hang on whether the Moon is on.)
const vec3 TURN_R = BETA_R * (3.0 / (16.0 * PI));
const float TURN_M = BETA_M_SCA * ((1.0 - MIE_G * MIE_G) / (4.0 * PI));

vec3 extinction(vec3 depth) {
    return exp(-(BETA_R * depth.x + vec3(BETA_M_EXT * depth.y) + BETA_O * depth.z));
}

// What is under the parabola e^2 - s^2 from s = b on, times three. (`e2` is e^2.)
float parabola(float e2, float b) {
    float e = sqrt(max(e2, 0.0));
    float s = clamp(b, -e, e);
    return (e - s) * (e - s) * (e + e + s);
}

// |p| - 1 out of c = |p|^2 - 1, for places in the air: within 1 m up to 90 km. (Its series begins with
// c / 2 - c^2 / 8. What comes after that is in the 0.1234: without it this is 6 m off at 80 km.)
float height(float c) {
    return c * (0.5 - 0.1234 * c);
}

// How deep (Rayleigh, Mie, ozone) are from a place to space, by formula. `over` is how the way goes
// there (`over_level`), `f` is `flatter`, and `there` says how dense the first two are at the place.
vec3 depth_to_space(vec2 over, float f, vec2 there) {
    // Along a straight line c is lowest + s^2, with s counted from the lowest place on it. A height is
    // about c / 2, so what gets thinner as exp(-height / H) is a bell curve along the line. The rest of
    // such a curve from a place on, over its value there, is the ratio of Mills, here as a fraction
    // (within 7.4e-5 of it).
    float b = over.x;
    float lowest = over.y;
    vec2 z = abs(b) * sqrt(INV_H);
    vec2 rest = there * (1.253406 + z * (0.7701263 + 0.189934 * z)) / (1.0 + z * (1.414361 + z * (0.7713312 + 0.189934 * z)));
    // Towards a sun below the horizontal it is the whole curve but for the rest on the other side.
    rest = b < 0.0 ? (2.5066283 - 0.6266571 * b * b) * exp(-height(lowest) * f * INV_H) - rest : rest;
    // Heights grow by less than s^2 / 2: by the share c / 2, and by 1 - f. A curve is wider by half of
    // that. (The whole one by what c is at its lowest place: hence the b * b above.)
    rest *= 1.5 - 0.5 * f + 0.25 * (lowest + b * b);
    // Ozone gets denser and thinner in straight lines over the height. That is a sum of three
    // parabolas along the line, each from the place on to where the line leaves a ball.
    float ozone = parabola(OZONE_C.x - lowest, b) - 2.0 * parabola(OZONE_C.y - lowest, b) + parabola(OZONE_C.z - lowest, b);
    return vec3(rest * inversesqrt(INV_H), ozone * (2.0 / 3.0 / (OZONE_C.z - OZONE_C.x)));
}

// The table of a picture's air (docs/parts/atmosphere.md). Its size: keep in sync with atlas_globe::air.
const float COLUMNS = 64.0;
const float GROUND_ROWS = 32.0;
const float SKY_ROWS = 64.0;
// Light is stored times this, so that numbers of 16 bits have all of their bits left for the last of dusk, too.
const float STORED = 524288.0;
// And its root is what is stored. Where the shadow of the Earth ends on a dark sky light falls by powers of ten from one
// texel to the next. The square of a line between two roots is nearer to that than a line between the two lights.
// But through thin air a ray to the ground brings as much light as its way is long. `share` is that length, over that of the way to
// the horizon, and the light is stored without it: so there is nothing left that a line could miss. (1 for rays to the sky.)
vec3 stored(vec3 light, float share) {
    return sqrt(light / share);
}
vec3 light_of(vec3 texel) { // times that share
    return texel * texel;
}

// A column's place on a line without ends for the sine of the sun's height, and back. They are finest where the sun
// is a little below the horizon.
const float MIDDLE = -0.03;
const float SPREAD = 0.1;
float bend(float sine) {
    float m = sine - MIDDLE;
    return m / (abs(m) + SPREAD);
}
float straight(float x) {
    return MIDDLE + SPREAD * x / (1.0 - abs(x));
}

// Where in the table which ray is, and which ray a texel of it stands for: numbers that are the same for a whole
// picture. The corners' programs work them out, that of the picture and that of the table, from where the viewer and the
// sun are, and hand them on as they are.
//
// Rows say how a ray lies to the horizon, with rows of their own for rays that end on the ground and for those that
// leave the air: nothing is ever mixed across the horizon. Columns say how high the sun stands over the place that the ray
// hits, or over the horizon in its direction.
struct Air {
    vec4 ground; // rays to the ground: columns, a factor and what is added; rows, a factor and 1 / n
    vec4 sky;    // rays to the sky: columns, a factor and what is added; rows, a factor and root(c)
    vec4 side;   // xyz: horizontally towards the sun, times root(c) and the cosine of its height
                 // w: the sine of the sun's height over the horizon beside the sun
    vec4 ends;   // where the first column is on its line, and how far it is to the last: ground, sky
    vec4 viewer; // c, |o|, sine and cosine of the sun's height there
    vec4 poles;  // z of: up, horizontally towards the sun, across   w: how long one unit is on the way to the sun
    vec3 most;   // straight down in x, n, straight up in w
};

// If the sine of the sun's height is less than minus this at a place on the ground, no air above it is lit that anybody
// would see (11.5 degrees).
const float NIGHT = 0.2;
// The sine of how far around the Earth light goes that is level at the ground, until it has left the air: 10 degrees.
const float AROUND = sqrt(1.0 - 1.0 / (R_TOP * R_TOP));
// Rows of the ground tell heights of the air up to here, in the way of rays that come down through it: twice 16 km.
const float THICK = 32.0 * KM;

// `o` is where the viewer is, `c` is |o|^2 - 1, and `l` the direction to the sun in ECEF.
Air air_of(vec3 o, float c, vec3 l) {
    // The sun's direction is rounded, so that the table is not filled anew for every picture while the sun moves on.
    // (Exactly as atlas_globe::air does it, which says when it is filled.)
    l = floor(l * 16384.0 + 0.5) * (1.0 / 16384.0);
    vec3 way = l * vec3(1.0, 1.0, A_OVER_B);
    float unit = inversesqrt(dot(way, way));
    vec3 sun = way * unit;
    unit *= length(l);
    c = max(c, 1e-8); // on the ground at least: below it there is no horizon
    float root = sqrt(c);
    float r = sqrt(1.0 + c);
    vec3 up = o / r;
    float sine = clamp(dot(sun, up), -1.0, 1.0);
    vec3 side = sun - up * sine;
    float cosine = length(side);
    // The horizon is this far around the Earth.
    float near = 1.0 / r;
    float far = root / r;
    // The lowest sun over the ground, and over the horizon, that lights any air on a ray which counts. From the ground a ray
    // goes on up to the viewer, or out of the air before that, and comes around the Earth by as much as this. A ray to the sky
    // goes on behind the horizon, however near that is, until it is out of the air.
    vec2 night = -(NIGHT * vec2(max(near, 1.0 / R_TOP), 1.0 / R_TOP) + sqrt(1.0 - NIGHT * NIGHT) * vec2(min(far, AROUND), AROUND));
    // The least and the most sun over the ground that can be seen, where it may stand straight above, and over the
    // horizon: in the direction of the sun, and away from it.
    float middle = near * sine;
    float swing = far * cosine;
    vec4 ends = vec4(sine <= -near ? -1.0 : middle - swing, sine >= near ? 1.0 : middle + swing, middle - swing, middle + swing);
    // (With the sun straight above both can be the same. They are kept so far apart that the difference is still a number
    // that means something after `bend`.)
    ends.xz = min(max(ends.xz, night), 1.0 - 1e-4);
    ends.yw = max(ends.yw, ends.xz + 1e-4);
    ends = vec4(bend(ends.x), bend(ends.y), bend(ends.z), bend(ends.w));
    ends.yw -= ends.xz;
    vec2 across = (COLUMNS - 1.0) / COLUMNS / ends.yw;
    // Rows. A ray to the ground passes the Earth's centre at the distance q, and disc is 1 - q^2. Its place is
    // x = root(n) / (root(disc + n) + root(disc)): 1 on the horizon, and least straight down.
    float n = min(c, THICK + 0.1 * c / (1.0 + c));
    // (At least 1/256 of the way to the horizon. A way is the difference of two places, and of a shorter one next to nothing would
    // be left in 24 bits: from 2 m up a tenth of the light on it was lost. This is up to 49 m more air than there is.)
    float down = max(sqrt(n) / (sqrt(1.0 + n) + 1.0), 1.0 / 256.0);
    // A ray to the sky: by the root of how much longer the way to its lowest place is than that to the horizon.
    // The most of that is straight up, or from space where a ray only just touches the air.
    float highest = c > R_TOP2_M1 ? R_TOP2_M1 / (root + sqrt(c - R_TOP2_M1)) : r + root;
    vec2 rows = (vec2(GROUND_ROWS, SKY_ROWS) - 1.0) / (GROUND_ROWS + SKY_ROWS) / vec2(1.0 - down, sqrt(highest));
    vec3 level = side / max(cosine, 1e-9);
    return Air(vec4(across.x, 0.5 / COLUMNS - ends.x * across.x, rows.x, 1.0 / n), vec4(across.y, 0.5 / COLUMNS - ends.z * across.y, rows.y, root),
        vec4(side * root, middle), ends, vec4(c, r, sine, cosine), vec4(up.z, level.z, up.x * level.y - up.y * level.x, unit), vec3(down, n, highest));
}
