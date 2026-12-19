# Entity acceleration mover evidence

## Authority and writer map

| Previous motion site | Authoritative replacement |
| --- | --- |
| `intent.rs::follow_targets`: full-speed Move, zero at every route leg, and formation suppression | `navigation::steer_route` supplies either a travel command or the final stop boundary to `movement::Approach` / `steer`. The final snap still yields `ClampedMove`. A crossed intermediate changes the cursor and target immediately without finishing the action. If it consumes only a fraction of the tick, the combat sweep uses that same fraction and integrated endpoint. Formation members are assigned to their own integration path instead of losing their prior velocity. |
| `combat.rs`: pursuit, flee, return, waiting, target loss | Pursuit and return command the existing weapon-range or home boundary through `Approach`. Flee and waiting use `MotionLimits::steer` / `coast` with no floor. A firing or waiting hull with momentum coasts once; ordered firing leaves its order's motion alone. Current orders and script commands select ownership, and eligible combatants defer idle coasting until after acquisition. |
| `mod.rs`, `collection_routes.rs`, `resupply.rs`: source and depot travel, collection bands, resupply, delivery, resource transport, and repair approach | `drive_velocity_toward` / `drive_velocity_to_band` and the shared controller brake to the original contact/band edge. Transfer completion, loss, and non-working wait states coast; arrived collecting/gathering or repairing stays stationary. Arrival-limited contact steps leave transfers in their original tick phase. At the zero-yield outer edge of a wireless band a mobile collector aims one floor step (or the coordinate roundoff margin) inside; eligibility and the authored yield curve are unchanged. |
| `formation.rs`, `convoy.rs`, `sentry.rs`: direct slot position/derived velocity and full-speed anchors | The virtual anchor uses the same `steer_route` as Move, then each member steers to its translated slot and integrates once. Assembly uses finite stopping points; a moving slot caps desired closing speed before steering. Combat suspension leaves active combat velocity intact. An intermediate crossing retains slots, travel phase, and controller-derived speed. Slot followers use a fractional integration time when they reach the slot early; they do not replace velocity with displacement divided by the whole tick. The same fractional path feeds the kinetic sweep. |
| `escort.rs`: direct position and displacement-derived velocity | The shared slot follower integrates after the leader and after combat intent selection. No direct position write remains in either formation or escort motion. |
| `npc_scripting.rs`: Lua velocity overwrite | Rust applies `MotionLimits::steer` to each script command. Lua still chooses waypoints and hazard detours; the existing arrival radius gives Rust the optional remaining distance. Lua targeting hands off to combat rather than applying a second command. |
| `battle/simulation.rs`: pursuit integration | Sandbox uses the same combat, velocity preparation, and position integration as the production paths. Wall containment remains a physical boundary clamp; projectile motion is unchanged. |

A short intermediate step uses the carried vector and stops its integration at
its clamp fraction, not at a separately computed position. The projectile
sweep interpolates that same path for the moving fraction and holds the endpoint
for the remaining fraction. When the mover already overlaps an intermediate
radius, the following target supplies the heading on that tick. The cursor
advances at most once, including for duplicate destinations. If the short
continuation would consume the final leg, it applies the controller's final
brake cap rather than integrating a full-speed step to the endpoint. The final
arrival still finishes the order only once.

Velocity deltas now send every representable change in the server's velocity
instead of comparing consecutive ticks against an epsilon. This includes slow
ramps such as 0.005 u/s² at 20 TPS; position epsilon, authoritative state, and
browser extrapolation are unchanged.

Convoy and Sentry snapshot order messages add plain proto3 `float` fields (11
and 10 respectively). Old encoded orders omit the field and begin at anchor
speed zero; member velocity remains checkpointed as before. The current anchor
heading is inferred from the moving member closest to its slot, with a stable
slot-order tie break. Convoy route persistence and publication still mark only
route/phase/membership changes, not anchor-only motion. Sentry uses its existing
order update path. There is no protocol-major change or client simulation.

## Checks and changed expectations

Three engine regressions were written before mover changes: the first pursuit
tick must be 20 u/s, a crossed Convoy leg must retain 2 u/s per member, and a
crossed Move leg must retain 10 u/s without a clamp. The reviewed foundation
was red; the mover suite also checks short/duplicate legs, turn-rate limits,
route delta cursor, final arrival exactly once, both collection-band directions,
legacy and mid-ramp anchor recovery, and five cancel ticks with no floor. A
shipped worker Move and standalone sim agree tick-for-tick on positions and
velocities and both arrive at x=40 on tick 12; a tick-three engine checkpoint
reproduces the remaining trajectory and arrival tick. The sandbox's fixed-pack
replay and production-parity assertions remain exact.

| Existing witness | Updated expectation or setup and reason |
| --- | --- |
| `clamped_move_records_pre_snap_path_for_projectile_sweeps` | Snap still at y=0.75. Fraction is `9.25 / 16`, because the first 0.2 s tick from rest uses 80 u/s, not 90. |
| `server_advances_legs_without_finishing_or_replacing_root_order`, `checkpoint_preserves_route_identity_and_cursor`, `multi_leg_move_starts_at_first_via_and_keeps_one_root_order` | The same cursor, exact arrival positions, and lifecycle assertion now run the normal integration phase between movement commands; no intermediate pre-integration position snap is expected. |
| `arrivals_can_advance_a_ping_pong_route_without_releasing_members` | Intermediate speed is 2 u/s, not zero. Use distance/2-sized ticks to verify each original exact boundary/offset (the artificial 100 s tick formerly discarded its entire surplus). The separate short-leg test exercises surplus and duplicate caps. |
| `suspension_preserves_combat_motion_and_navigation_anchor` | Exercised at the Sentry order seam: integration with the supplied combat velocity 8 u/s moves 0.4 units, preserves the anchor and route, and resets the virtual anchor speed. |
| `convoy_shared_motion_is_not_distorted_by_ordinary_physics_damping`, `formation_following_is_independent_of_physics_damping` | The same position, speed, and damping assertions use the production division between ordinary and formation integration. Escort's manually moved leader publishes the velocity matching its fixture displacement. |
| `catches_up_then_matches_worker_and_stops_without_overshoot`, `slow_guards_fall_behind_without_slowing_worker`, `combat_keeps_slot_and_other_members_follow_then_guard_returns_to_moving_leader` | The test leader supplies 2 u/s while traveling, zero for hold, and -2 on the reversal. Existing slot equality, catch-up windows, and overshoot checks are unchanged. |
| `follows_depot_then_waits_for_missing_stock_and_resumes` | The distant approach starts at +20 u/s, reaches 0 on the first reversal tick, and reaches -20 u/s on the next; hold/transfer amounts and eligibility are unchanged. |
| `replay_records_a_pursuit_snap_before_integration` | Use a same-type defender holding its position to isolate the original x=5 pursuit snap. Ticks 1 and 2 reach x=1 and x=3, the next slows just short, and the floor closes the distance on tick 4. Simultaneously approaching hulls would otherwise enter range before either hull can produce this specific snap. |
| `replay_records_the_wall_stop_before_a_nonlethal_kinetic_hit` | Start at x=149.5 rather than 137 so the flee ramp at 37 TPS still reaches the same wall at x=150 during tick 2, before the same projectile contact. Wall and impact assertions are unchanged. |
| `sandbox_matches_the_production_laser_and_kinetic_phases` | The production-side fixture uses production velocity preparation. Exact entity, firing, and impact equality is unchanged. |
| `short_legs_bound_travel_without_cutting_speed_or_finishing_early` | The third tick still reaches x=3 without overshoot, but enters the final leg at `sqrt(724)` u/s instead of 90: the 1 u remaining distance and 0.1 u floor-step reserve set the brake cap. The order finishes exactly once on the next tick and velocity is then zero. The first two carried speeds (60 and 80) and all cursor and endpoint checks remain. |
| `idle_player_combatant_coasts_when_no_hostile_is_nearby` (formerly `player_combatant_preserves_velocity_when_no_hostile_is_nearby`) | With acquisition resolved, the combat loop now owns the idle coast that live physics previously applied before combat. The fixture starts at `(7,-3)` u/s; its 400 u/s² limit with a 1 s tick consumes all momentum in one step, giving zero instead of unchanged velocity. |

The immutable correction probes run against both SHAs:

- `node .tesselate-regressions/acceleration-route-trajectory.cjs`: 3 failures
  on `67bb904`, then 3 passes. The baseline omits the 60 u/s corner and
  short sharp-turn sweep, and uses the unbraked travel speed at the nearby
  reverse/final boundary. The corrected assertions pin position, velocity,
  sweep duration, cursor, and exactly-once completion.
- `node .tesselate-regressions/acceleration-mover-edges.cjs`: 6 failures on
  `67bb904`, then 6 passes. The baseline overwrites the guard's 70 u/s
  controller output with 30 u/s, omits the Convoy member clamp, coasts before
  acquiring a target (with and without a just-canceled Move), strands the
  theta collector at x=1600, and never emits the low-acceleration velocity.
  The delta probe also compares repeat-run protobuf bytes and final state.

The previously reviewed standalone sim golden hashes were not changed. The
shipped-worker and battle/production parity tests still pin positions,
velocities, arrival ticks, and combat events. Rendered browser behavior, live
gameplay, and cross-surface behavior remain unverified and deferred to human
testing.

## Tick cost

See [mixed tick workload and results](./tick-cost.md) for scaling, payload size,
and p95/p99 and missed-budget comparisons.
