#version 450
// Land pass: paints the samples that the stencil test lets through.
//
// In a picture without ice it paints land with 1: the mean of a pixel's four samples is how much
// of it is land. If there is ice as well, it paints land with 48/255 and ice with 240/255. Then the
// mean is 12 steps of a byte for each sample that is land, and 60 for each that is ice: one number,
// which says how many there are of both (globe.frag). A GPU may round what it keeps up or down, and
// their mean again. With fewer steps between the numbers one would look like another then.

layout(constant_id = 0) const float PAINT = 1.0;

layout(location = 0) out float o_paint;

void main() {
    o_paint = PAINT;
}
