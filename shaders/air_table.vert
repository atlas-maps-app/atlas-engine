#version 450
#extension GL_GOOGLE_include_directive : require
// The table of a picture's air, vertex stage: one triangle that covers it, and what is the same for all of its rays.

layout(push_constant, std430) uniform Push {
    vec4 viewer; // xyz: where the viewer is, in unit space  w: |o|^2 - 1 (atlas_globe::air)
    vec4 sun;    // xyz: direction to the sun (ECEF)         w: unused
} pc;

out gl_PerVertex {
    vec4 gl_Position;
};
layout(location = 0) flat out vec4 v_viewer; // (see air.glsl)
layout(location = 1) flat out vec4 v_ends;
layout(location = 2) flat out vec4 v_poles;
// xyz: straight down in x, n, straight up in w  w: the sine of the sun's height over the horizon beside the sun
layout(location = 3) flat out vec4 v_most;

#include "air.glsl"

void main() {
    gl_Position = vec4(vec2(float((gl_VertexIndex << 1) & 2), float(gl_VertexIndex & 2)) * 2.0 - 1.0, 0.0, 1.0);
    Air air = air_of(pc.viewer.xyz, pc.viewer.w, pc.sun.xyz);
    v_viewer = air.viewer;
    v_ends = air.ends;
    v_poles = air.poles;
    v_most = vec4(air.most, air.side.w);
}
