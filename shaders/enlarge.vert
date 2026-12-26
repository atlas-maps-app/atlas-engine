#version 450
// The world's picture, enlarged to the one that people see, vertex stage: one triangle that covers it.

layout(push_constant, std430) uniform Push {
    // Of the image that the world was drawn in a corner of: where the middle of the world is, and from there to
    // where the target's right and lower edges lie (atlas_frame::scale). In parts of the image.
    vec2 middle;
    vec2 reach;
} pc;

out gl_PerVertex {
    vec4 gl_Position;
};
layout(location = 0) out vec2 v_at;

void main() {
    vec2 at = vec2(float((gl_VertexIndex << 1) & 2), float(gl_VertexIndex & 2)) * 2.0 - 1.0;
    gl_Position = vec4(at, 0.0, 1.0);
    v_at = pc.middle + pc.reach * at;
}
