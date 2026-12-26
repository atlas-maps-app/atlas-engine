# Camera (`atlas_camera`)

Six-degree-of-freedom free-fly camera: ECEF `f64` position, unit-quaternion
attitude, rotations applied in the camera's own frame (no gimbal lock, every
attitude reachable). Speed scales with altitude so motion feels the same from
orbit to street level; an optional floor keeps it above the ellipsoid, and [ground](#over-ground) above that. Below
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

## Fingers (`touch::Hand`)

Turns "this finger is down, is there now, is up" into cameras, without knowing
any device. Places are in points, times are those of the fingers.

- **One finger** holds the ground that it touched. The camera goes around the
  Earth so that this place stays under the finger, at the same height, with the
  horizon and north where they were. Let go in motion the Earth turns on, with
  a time constant of 0.35 s, never faster than eight times the height in a
  second or 3 radians a second. A finger that has rested for 0.05 s throws
  nothing, nor does the last one of two within 0.15 s.
- On **the sky** a finger looks around: the camera stays where it is and keeps
  its bank. From about 2,600 km on it turns the Earth there too, as one in the
  middle of the picture would. A view of the sky from there would have nothing
  in it to find the way back by.
- **Two fingers** decide within 8 points what they are. If they part or close,
  the height is divided by as much as they part, between 2 m and 50,000 km, and
  the ground between them stays there. If they turn by more than 12 points along
  their circle the picture turns with them, by what is beyond these. Going up, the
  view comes down to what is below, so that the whole Earth is in the middle at the end.
- Two fingers **side by side that go up or down together** raise and lower the
  view by 0.3 degrees a point, about the ground in the middle of the picture,
  which stays as far away as it is. It ends near the horizon, sooner the higher
  the camera is.

What it takes to be sure of two fingers is the same on every device, however seldom
it looks at them: they take hold where they were when it was clear, if they went at a steady
pace to where they are now. (At first it was where they were when somebody looked. At ten
pictures a second that was up to 50 points later, and of a short gesture nothing was left.)

All of these ask one question: where is the camera of this height, and with this
view of the horizon, that sees this ground at that point of the picture? `hold`
answers it by turning the camera about the middle of the Earth, which would be
exact on a ball. On the ellipsoid each round leaves one part in 298 of the
error, and at most twelve are done.

Around the poles north is in another direction with every step, and a picture
that keeps to it spins about the finger. So north counts fully up to 75 degrees
of latitude and not at all from 85 on, where the camera goes the shortest way.

Ground that is seen at less than eight degrees cannot be held: a point of the
picture is kilometres there. A finger that goes farther up holds on to the last
place where it can be held, and has its ground again when it comes back.

`crates/atlas_camera/tests/touch.rs` judges all this with a projection of its
own: 4,000 drags from ten metres to 25,000 km everywhere on the Earth keep the
ground within a thousandth of a point under the finger, the height to nine
digits, and the horizon.

## Over ground

All of the above takes the Earth for an ellipsoid. Where somebody has ground that is higher (`Ground`, a trait with two questions;
[the application's](ground.md#the-camera) is the only one), `fly_over`, `step_over`, `down_over` and `up_over` take it along:

- When fingers take hold they ask **once** how high the ground is that is drawn where they touch. Until they let go, and while the Earth glides on after
  that, the hand works on an ellipsoid with both axes longer by so much (`Ellipsoid::raised`), and every height counts from there. So what a finger touches
  stays under it, and two fingers that part to twice as far halve the height over that ground, down to 2 m. (On the ellipsoid itself, 800 m over the summit
  of Mount Everest, the ground moved 119 points under a finger that moved 10, and two fingers took the camera 3 km under it.) An ellipsoid with longer axes is
  one centimetre lower at 45 degrees than ground that is 8,848 m high everywhere, which nobody can see.
- What is higher than the camera, or seen at less than eight degrees, cannot be held. A finger there turns the view, as on the sky, and has it
  under itself that way.
- **Nobody is in the ground**, nor less than 2 m over it (`Camera::lift`). Whoever would be is lifted straight up, after every step of keys, fingers and glides.
  A glide goes on over a mountain, and stays as high as that has made it. What fingers hold stays under them meanwhile: from the new height the camera
  goes to where that is so, and is lifted there once more if it has to be, until nothing changes any more. That does not come to rest where the ground
  behind the camera is steeper than the way to what is held: farther back it is only higher, and one step went for up to five kilometres. So whoever has
  not come to rest after 24 times, or would be a quarter farther from what is held than without the ground, goes no farther back at all, only as high as
  two fingers ask for, and the view turns (`e2e_touch_a_slope_behind_the_camera_throws_nobody`, `e2e_no_stroke_in_the_mountains_throws_the_camera`). Two
  fingers that raise the view raise it less then (`e2e_touch_what_is_held_stays_while_the_ground_lifts`).
- The speed of keys and the greatest speed of a glide go by the height over the ground.

`fly`, `step`, `down` and `up` are the same without any ground (`Flat`), and to the last bit what they were before there was any
(`e2e_touch_flat_ground_is_none`, and all tests from before, which know nothing of it).

## Known flaws

- No gamepad mapping.
- Pinching, turning and raising end when the fingers leave. Only a drag goes on.
- Two fingers do one thing at a time: to raise the view and to go down takes two
  gestures.
- Fingers are where they were when the system said so. Nothing is foretold, so
  the ground trails a fast finger by what the display takes to show a frame.
- No "orbit a point", "follow a vehicle" or "fly to" modes yet.
- Where the ground right behind the camera is steeper than the way to what a finger holds, that cannot be pushed away: the camera would have to climb for
  kilometres within one picture. It goes no farther back, and the view turns.
- A finger that drags while a key presses the camera onto a slope makes the picture tremble: 594 of 60,000 such steps go back against the one before, in 53
  of 200 drags. Nobody gets under the ground by that.
- A key can take the camera below a mountain that a finger holds. The finger then takes hold of what it is on, which turns the view: from below there is
  nothing to go around.
- Following the ground is parallel transport: after a closed loop over the
  ground the heading has turned (by the solid angle of the loop), as it does
  for anything carried around a sphere.
