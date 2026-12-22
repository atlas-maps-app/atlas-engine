# Camera (`atlas_camera`)

Six-degree-of-freedom free-fly camera: ECEF `f64` position, unit-quaternion
attitude, rotations applied in the camera's own frame (no gimbal lock, every
attitude reachable). Speed scales with altitude so motion feels the same from
orbit to street level; an optional floor keeps it above the ellipsoid. Below
the surface, with the floor off, the speed is that of the same height above.

One step first turns the camera, by yaw, then pitch, then roll, each about the
axes the one before left behind, and then moves it along its new axes.

What `fly` is tested for (`crates/atlas_camera/tests/fly.rs`, from a place
where every answer is a coordinate axis): the direction of all three
translations and all three rotations, their order within one step, turning
before moving, and the speed above and below the surface; and in the crate's
own tests the floor, the speed by altitude, and a thousand rolls without drift.

## Following the ground

With `FlyConfig::follow_ground` the camera flies around the Earth instead of
past it: moving along the ground keeps the height, and the view turns with the
ground by the smallest rotation, so what was level stays level. Seen from
orbit, moving sideways circles the globe with the same place under the
crosshair's angle. Off (the default), motion is a straight line through space.

## Controls (`FlyControls`)

Turns "these keys are held, the pointer moved this far, so much time passed"
into camera steps, without knowing any device.

- Movement eases in and out with a time constant of 0.12 s and is integrated
  exactly over each step: 30, 60 and 144 frames per second end within 2%, 1%
  and 0.5% of the way of a reference at 960. What remains is that the speed
  follows the altitude once per step.
- Dragging turns the view so that what was under the pointer stays under it.
- `Motion::Level` banks until the horizon is level and leaves the direction of
  view alone.
- Letting go ends in exact rest: the camera does not change by a bit any
  more, and `is_still` tells an application that it can stop drawing.

## Known flaws

- No touch or gamepad mapping.
- No "orbit a point", "follow a vehicle" or "fly to" modes yet.
- The floor is the ellipsoid, not terrain.
- Following the ground is parallel transport: after a closed loop over the
  ground the heading has turned (by the solid angle of the loop), as it does
  for anything carried around a sphere.
