#version 450
// The world's picture, enlarged, fragment stage: the mean of the four pixels around a place, each as much as it is
// near. That is one read, which is what a phone has to spare. The mean is of what the pixels hold: of the light in a
// linear target, and of numbers that a display is given in all others.
// (How exactly a GPU has that mean is its own affair. One may know the place between two pixels in parts of 256, and
// round to whole steps after two of the four and again after all: tests/e2e/src/enlarging.rs.)

layout(set = 0, binding = 0) uniform sampler2D world;
layout(location = 0) in vec2 v_at;
layout(location = 0) out vec4 o_color;

void main() {
    o_color = texture(world, v_at);
}
