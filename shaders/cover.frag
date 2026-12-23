#version 450
// Land pass: paints the samples that the stencil test lets through.

layout(location = 0) out float o_inside;

void main() {
    o_inside = 1.0;
}
