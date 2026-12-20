# Entity acceleration controller parity

The engine depends on the standalone sim crate. Both call the same
`sim::movement::steer` and `arrival_fraction` functions. The engine adapts its
protobuf vectors without allocating. Both execution paths use the same
distance calculation, swept circle test and final boundary snap.

## Braking

At 20 Hz an acceleration of 400 allows a velocity change of 20 per tick.
A continuous stopping curve can require larger changes when integration
advances by the new speed for the entire tick. The shared controller instead
inverts a sum of whole steps. With floor speed f and step a × dt, the distance
for n braking steps is

    dt × (1.5 × f + n × f + step × n × (n + 1) / 2)

The first term reserves one floor step and half a step of margin. Interpolating
between adjacent integer values of n gives the speed target. The controller
solves the quadratic once and interpolates in constant time. Subtracting
one tick of travel takes an aligned mover to the next lower step on the curve.
When the full speed range fits in one update the continuous curve with a
single floor step reserved suffices.

A close replacement order can request more braking than one tick allows.
Steering respects the vector limit even then. A geometric arrival ends the
order immediately and clears velocity. An entity missing the circle keeps
steering. No second subsystem may move it after the final snap that tick.

## Verification

- The sim approach tests independently sum braking steps, check each speed
  change, and pin arrival ticks from rest and full speed at five speed caps.
  Redirect tests cover 10, 20 and 40 Hz.
- Engine navigation tests run both execution paths from the same snapshot.
  A worker with velocity (50, 75) misses a radius 0.75 target at (1.15, 0)
  on its first tick even though forward displacement exceeds the gap.
- A separate checkpoint test saves a turn with a nonzero cursor, restores
  the order, and compares every entity, order and completion record through
  80 ticks. A floor test enters the final approach at 22, holds 2 for one
  tick, then snaps and emits exactly one completion.
