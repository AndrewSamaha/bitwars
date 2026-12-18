# Entity acceleration mover evidence

## Authority and writer map

| Previous motion site | Authoritative replacement |
| --- | --- |
| `intent.rs::follow_targets`: full-speed Move, zero at every route leg, and formation suppression | `navigation::steer_route` supplies either a travel command or the final stop boundary to `movement::Approach` / `steer`. The final snap still yields `ClampedMove`. A crossed intermediate changes the cursor and motion target immediately; it never finishes the action or inserts a projectile clamp. Formation members are assigned to their own integration path instead of losing their prior velocity. |
| `combat.rs`: pursuit, flee, return, waiting, target loss | Pursuit and return command the existing weapon-range or home boundary through `Approach`. Flee and waiting use `MotionLimits::steer` / `coast` with no floor. A firing hull at range holds position; ordered firing still leaves its order's motion alone. |
| `mod.rs`, `collection_routes.rs`, `resupply.rs`: source and depot travel, collection bands, resupply, delivery, resource transport, and repair approach | `drive_velocity_toward` / `drive_velocity_to_band` and the shared controller brake to the original contact/band edge. Transfer completion, loss, and non-working wait states coast; arrived collecting/gathering or repairing stays stationary. Arrival-limited contact steps leave transfers in their original tick phase. |
| `formation.rs`, `convoy.rs`, `sentry.rs`: direct slot position/derived velocity and full-speed anchors | The virtual anchor uses the same `steer_route` as Move, then each member steers to its translated slot and integrates once. Assembly uses finite stopping points; a moving slot caps desired closing speed before steering. Combat suspension leaves active combat velocity intact. A crossed leg retains slots, travel phase, and speed. |
| `escort.rs`: direct position and displacement-derived velocity | The shared slot follower integrates after the leader and after combat intent selection. No direct position write remains in either formation or escort motion. |
| `npc_scripting.rs`: Lua velocity overwrite | Rust applies `MotionLimits::steer` to each script command. Lua still chooses waypoints and hazard detours; the existing arrival radius gives Rust the optional remaining distance. Lua targeting hands off to combat rather than applying a second command. |
| `battle/simulation.rs`: pursuit integration | Sandbox uses the same combat, velocity preparation, and position integration as the production paths. Wall containment remains a physical boundary clamp; projectile motion is unchanged. |

Only a final Move leg creates a projectile arrival clamp. On short intermediate
legs the original heading is carried across the current boundary, with travel
limited to the available straight segment or the immediate following boundary.
A sharp turn uses the carried vector on the next tick. The unspent fraction of
an extremely short tick is not used to skip route cursors, and it does not lower
published velocity. Duplicate destinations still advance at most one cursor
per tick. Normal, unbounded steps integrate `velocity * dt`.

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

The previously reviewed standalone sim golden hashes were not changed by this
stage. Rendered browser behavior, live gameplay, and cross-surface behavior
remain unverified and deferred to human testing.

## Tick cost

No new tick allocation, spatial query, collection or full traversal is needed.
Velocity preparation replaces the existing damping traversal; moving owned
uncommanded hulls get one type probe and a coast step while debris continues to
damp. The existing integration scan gains constant-time intent and formation
membership probes; normal entities integrate there, and formation-owned
entities integrate in their existing member loops. Formation limits and the
reference heading are selected in existing validation lookups, eliminating the
old separate slowest-speed scan. An active Move uses one bounded leg lookahead,
scans no waypoints, and no longer needs to scan entities again or allocate a
separate temporary clamp list on arrival. Existing per-member scans retain their
prior scaling. No new serialization pass, Redis call, or I/O was added; snapshot
and emitted order payloads include one additive four-byte float when nonzero
(plus its protobuf field key).

An offline release-mode benchmark used the same 4,096-entity fixture on
`b0fc6be` and the mover implementation: 512 active three-leg Moves, 16 Convoys
of eight members, eight four-member Sentries, and a mix of idle hulls and
unowned drift. Each of three repetitions warmed up for 100 ticks and sampled
600 ticks at 20 TPS. The measured region was velocity preparation, Move,
ordinary integration, Convoy, and Sentry; no service, combat/economy work,
serialization, or network I/O was timed.

| Path | Samples | p95 | p99 | Missed 50 ms |
| --- | ---: | ---: | ---: | ---: |
| Foundation | 1800 | 0.3295 ms | 0.3368 ms | 0 |
| Movers | 1800 | 0.3842 ms | 0.3943 ms | 0 |

The measured movement increment was about 55 microseconds at p95 and 58
microseconds at p99. This is movement-phase CPU evidence, not a claim about
whole-server scheduling latency.
