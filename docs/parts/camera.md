# Camera (`atlas_camera`)

Six-degree-of-freedom free-fly camera: ECEF `f64` position, unit-quaternion
attitude, rotations applied in the camera's own frame (no gimbal lock, every
attitude reachable). Speed scales with altitude so motion feels the same from
orbit to street level; an optional floor keeps it above the ellipsoid.

## Known flaws

- No input device binding yet (keyboard/mouse/touch/gamepad): the window
  layer is a roadmap increment. The fly logic itself is fully tested.
- No inertia or smoothing; no "orbit a point", "follow a vehicle" or
  "fly to" modes yet.
- The floor is the ellipsoid, not terrain.
