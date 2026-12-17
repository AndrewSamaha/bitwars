# Entity acceleration and braking

Status: Proposed. No implementation commissioned.
Date: 2026-12-17
Scope: simulation movement. Related: [Entities and Abilities](./entities-and-abilities.md),
[Entity Intent System](./entity-intents.md), [Destination chaining](./destination-chaining.md),
[Escorts](./escorts.md), [Depot logistics](./depot-logistics.md),
[ADR 002 content versioning](../adr/002-content-versioning-and-evolution.md).

## Goal

Movement currently changes speed instantaneously. An entity with a Move target
reaches its authored maximum speed on its first movement tick, and stops on the
tick it reaches its stop boundary. Groups, collectors, combat pursuit, and
scripted raiders behave the same way: a system writes a velocity vector whose
length is already the maximum speed.

Make speed a controlled ramp instead:

1. Every entity type that can move declares an `acceleration` in its content
   definition, in world units per second squared.
2. An entity accelerates from rest toward its commanded velocity at that rate
   and never exceeds its authored maximum speed.
3. An entity decelerates at the same rate when it approaches the point where it
   must stop, so it arrives at its stop boundary without overshooting.
4. A commanded stop removes speed at the same rate instead of zeroing velocity
   in one tick.
5. A floor speed keeps a decelerating entity from crawling toward its stop point
   forever, while still guaranteeing that it can reach the stop boundary.

This is a movement-behavior change, not a new order type. Every existing
movement order keeps its current lifecycle, authority, and arrival conditions;
only the velocity trajectory between "start" and "arrive" changes.

## Current baseline

- `services/rts-engine/src/engine/intent.rs::follow_targets` resolves the
  per-type speed and writes `vel = direction × speed`. If the step would pass
  the stop boundary it snaps the position to the boundary and zeroes velocity
  in the same tick, recording a `ClampedMove` for projectile sweeps.
- `services/rts-engine/src/combat.rs` writes full-speed pursuit and flee
  velocities, snaps into weapon range, and zeroes velocity when it fires, when
  the target leaves, or when a staying unit is out of range.
- `services/rts-engine/src/engine/mod.rs::drive_velocity_toward` and
  `drive_velocity_to_band` write full-speed velocities for collection,
  transport/delivery, and resupply. Several handlers zero velocity on cancel or
  transfer.
- `services/rts-engine/src/engine/formation.rs::FormationMover` moves Convoy,
  Sentry, and Escort members by writing positions directly at `speed × dt` and
  deriving velocity from the displacement. Convoy and Sentry members have their
  ordinary velocity suppressed before integration; Escort followers are moved
  after integration.
- `services/rts-engine/scripts/raider.lua` computes its own velocity from
  `ctx.self.speed` and writes it through `npc_scripting.rs`.
- `services/rts-engine/src/physics.rs::integrate` applies one global exponential
  damping (`friction`, default 0.3 per second) to every non-projectile entity
  and then advances the position by the damped velocity.
- `services/rts-engine/src/battle/simulation.rs` runs the same combat pursuit
  and `integrate_entities` path for battle-sandbox replays.
- The standalone `sim` crate (`services/rts-engine/crates/sim`) independently
  reimplements target following in `systems.rs::tick_movement`; it is used by the
  `replay` and `replay_test` binaries and has its own tests.
- The browser does not simulate movement. It extrapolates `pos += vel × dt`
  between authoritative updates (`apps/web/src/features/gamestate/world.ts`) and
  rotates sprites toward the published velocity.

Consequences of the baseline: the first movement tick is a full-speed jump; every
arrival is a one-tick stop; and a Move route's intermediate waypoints produce the
same full-speed-into-instant-stop behavior at each leg.

## Vocabulary

- **Maximum speed** (`speed`): the existing authored cap, world units/second.
- **Acceleration** (`acceleration`): the new authored rate, world units/second².
  The same magnitude is used for speeding up and for slowing down. There is no
  separate deceleration field.
- **Commanded velocity**: the velocity the entity's current system wants it to
  travel at, before the acceleration limit is applied. It is at most the
  maximum speed and points along the system's chosen direction.
- **Stopping distance**: the minimum distance in which the entity can reduce
  its current speed to the floor speed at the authored acceleration.
- **Floor speed**: the lowest speed at which a braking entity keeps closing on
  its stop point; below it, the remaining approach is completed as a direct
  arrival.

## Content schema

Add one field to `EntityTypeDef` in `services/rts-engine/src/content.rs`:

- Name: `acceleration`.
- Type: finite `f32`, greater than or equal to zero, world units/second².
- Inclusive JSON Schema minimum of `0`.
- **Required in the definition.** `acceleration` joins `speed`, `stop_radius`,
  `mass`, `health`, and `fog_memory` in the top-level `required` list. A
  definition that omits it fails schema validation, and the engine rejects it
  when the schema check runs.
- Rust-side handling: `EntityTypeDef` is deserialized with a `0` default so a
  generated pack or an old revision can still report a precise invariant error
  instead of a generic missing-field error. `0` means zero: a mobile entity with
  `acceleration = 0` is invalid content, never a legacy instant ramp. The
  authoritative rejection for authored content is the schema's `required` entry
  plus the invariant below.
- **Invariant: `speed > 0` requires `acceleration > 0`.**
- Serialized as a plain number; not `skip_serializing_if`, so every exported
  definition carries its value. This keeps the canonical content hash, the editor
  preview, and the client definition honest about the value in use.
- Types with `speed == 0` set `acceleration: 0` explicitly. This keeps one shape
  for the editor, the schema, generated TypeScript, and the migration, and avoids
  a second "may be omitted only when" rule alongside the strict invariant.

Regenerate `packages/content/entity.schema.json` with
`generate_content_schema` after the Rust change; never hand-edit it.

### Initial value

Every type with `speed > 0` in `packages/content/entities.yaml` gets
`acceleration: 400` in this change, authored explicitly in the YAML rather than
left to the default. That is 24 types today:
`collector_solar`, `worker`, `habitat`, `processor`, `factory`, `scout`,
`raider`, the three `defense_pylon` variants, `fighter_v1`, `heavy_fighter`,
`kinetic_fighter`, `battleship`, `science_vessel`, `scout_long_range`,
`resource_transport`, `military_factory`, `marine_worker`, `waypoint`,
`food_storage_container`, `mineral_storage_container`, `power_storage_pod`,
and `collector_solar_v2`. Types with `speed == 0` set `acceleration: 0`. New
mobile types must author a positive value.

The transfer must be verified mechanically, not by eyeballing the YAML. Add a
content test that loads the shipped pack and asserts, for every entity type,
`speed > 0` implies `acceleration > 0`, and additionally that the 24 mobile
types ship `acceleration == 400`. A second assertion covers the negative case: a
type with `speed > 0` and no `acceleration` is rejected. This test is part of the
foundation commit and runs in the controller validation script, so a later content
edit that adds a mobile type without acceleration fails the gate.

At 400 u/s² the ramp is short enough to feel responsive and long enough to see:

| Maximum speed | Time to full speed | Braking distance |
| --- | --- | --- |
| 20 (solar collector) | 0.05 s (1 tick) | 0.5 u |
| 60 (processor, factory) | 0.15 s (3 ticks) | 4.5 u |
| 90 (worker) | 0.23 s (4.5 ticks) | 10.1 u |
| 110 (raider) | 0.28 s (5.5 ticks) | 15.1 u |
| 400 (fighters, battleship) | 1.0 s (20 ticks) | 200 u |
| 800 (habitat) | 2.0 s (40 ticks) | 800 u |

The value is uniform across every mobile type: a fighter and a habitat both
accelerate at 400 u/s². Only the resulting ramp time differs, because the faster
types need longer to reach their own maximum speed. Tuning remains a per-type
content decision, not a requirement of the model.

### Validation

Enforce the invariant at three layers so it cannot be bypassed by authoring in
a different surface.

**1. Server validation.** Extend `validate_gameplay_content` in `content.rs`:

- `acceleration` must be finite and `>= 0`.
- `speed > 0` requires `acceleration > 0`; the error names the entity, reads
  `entity {id}: acceleration must be positive when speed is positive`, and is a
  rejection, not a warning.
- `speed == 0` requires `acceleration == 0`; a stationary type with a positive
  acceleration is rejected as a contradiction, not silently ignored.
- Apply the same rules to every path that builds a `ContentPack` from
  definitions, so bootstrapping, editor previews, retained-revision loading, and
  live content reload all agree.

**2. Generated JSON Schema.** With `acceleration` in `required`, a missing field
is already a schema error. Add the conditional as well so the schema expresses
the value rule:

```rust
#[schemars(extend("if" = {"properties": {"speed": {"exclusiveMinimum": 0}}, "required": ["speed"]},
                  "then" = {"properties": {"acceleration": {"exclusiveMinimum": 0}},
                            "required": ["acceleration"]}))]
```

The field also carries `#[schemars(extend("minimum" = 0.0))]`. The content editor
validates against this generated schema with `validate: true`
(`apps/web/src/features/content/components/YamlEditor.tsx`), so both a missing
`acceleration` and a zero value on a mobile type are flagged while the content is
being authored, not only on publish. A checked-in schema assertion in the web
tests locks the `required` entry and the `if`/`then` presence in place so a
schemars upgrade cannot silently drop them. An in-progress draft that omits the
field is simply invalid until completed; the editor does not need a permissive
partial mode.

**3. Content tests.** The pack-loading test above asserts the invariant and the
initial value, and proves the negative case is rejected.

### Client definitions

- Add `acceleration: number` to the `EntityTypeDef` type in
  `apps/web/src/features/content/contentManager.ts` and to any editor model that
  enumerates entity fields. It is required, matching the schema and avoiding a
  client-side optional branch that no valid definition can reach. Test fixtures
  that build a typed `EntityTypeDef` gain `acceleration`; keeping it required
  makes the compiler find every fixture rather than leaving silent zeroes.
- No client behavior depends on it in this change. The browser keeps
  extrapolating the authoritative velocity; its ramp comes from the server.
- Update fixtures that construct typed `EntityTypeDef` values (for example
  `apps/web/test/moveRouting.test.ts`) only where a test asserts on the field or
  the type makes it required. Tests that do not exercise movement need no
  change.

## Simulation model

### Single shared controller

Implement one velocity controller and route every movement system through it.
Do not add per-order copies of the ramp math.

Suggested home: a pure module in `services/rts-engine/src/physics.rs`
(or a sibling `movement.rs`) with at least:

- `steer_toward(entity, command, acceleration, max_speed, params, dt)` which
  advances the entity's velocity one tick toward the command (travel direction
  plus desired speed, with an optional stopping point, or a plain stop) under the
  acceleration limit, clamps speed to `max_speed`, applies the floor only while
  braking toward a stopping point, and writes the resulting velocity to the same
  field `integrate` consumes.
- `stopping_speed_limit(distance_to_stop, acceleration, max_speed, v_floor)`
  returning the highest speed from which the entity can still stop within
  `distance_to_stop` after this tick.
- `braking_distance(speed, acceleration, v_floor)` returning the distance needed
  to go from `speed` to `v_floor`.

The functions take parameters explicitly (no globals) so unit tests, the battle
simulation, the tick path, and the `sim` crate can share the same definitions.
Where `sim` cannot depend on `rts-engine`, mirror the algorithm there behind the
same tests and record the deliberate duplication; do not let the two diverge
silently.

### Parameters

- `acceleration`: resolved per entity type from content.
- Maximum speed: the existing resolved `speed`.
- Floor speed: `min(max(2.0, 0.02 × max_speed), max_speed)` in world units per
  second. It is derived, not authored, so content keeps a single speed field.
  Examples: 90 → 2.0, 400 → 8.0, 800 → 16.0.
- One tick is `dt = 1 / tps`, 0.05 s at the default 20 TPS. All comparisons use
  `dt`; no constant may assume 20 TPS.

A floor is needed because a purely proportional ramp approaches zero
asymptotically and never satisfies an exact-distance arrival condition. The floor
also bounds the final approach to one deterministic tick.

### Per-tick rule

For each entity the active system produces a **command**: either a direction with
a desired speed (travel) or a stop.

1. **Resolve inputs.** Current speed `v = |vel|`, commanded speed `s_cmd` clamped
   to `[0, max_speed]`, and the distance `d` from the entity's position to the
   point where it must stop (its stop boundary, not its target centre).
2. **Choose the target speed.** For travel, `s_target` starts at `s_cmd`. If the
   system reports a finite stopping distance `d`, the brake rule caps it:
   `s_target = min(s_target, stopping_speed_limit(d, ...))`. For a stop,
   `s_target = 0`. Record whether the brake rule or the command supplied the cap.
3. **Rate-limit the speed toward the target.** If `s_target >= v`, the new
   scalar speed is `min(v + acceleration × dt, s_target)`. Otherwise it is
   `max(v − acceleration × dt, s_target)`.
4. **Apply the floor only to brake-limited speed.** When the brake rule is what
   capped `s_target`, a nonzero stopping distance remains (`d > v_floor × dt`),
   and the rate-limited speed would fall below `v_floor`, hold `v_floor` instead.
   This prevents an asymptotic approach to zero and bounds the final approach to
   one tick. The floor never overrides a command: an entity commanded below the
   floor, or a cancelled entity with no stopping point, simply travels or coasts
   at the commanded speed and stops in place at the authored rate.
5. **Detect the arrival tick.** Arrival keeps its existing definition: the
   entity's position is within `stop_radius` of the target, or this tick's step
   would reach the boundary (`v × dt >= d`). The hold at `v_floor` guarantees
   that `v × dt >= d` happens within a bounded number of ticks, instead of `v`
   shrinking toward zero forever. The final tick's speed is at most `v_floor`,
   which is itself below the continuous braking curve at that distance. The
   owning system then snaps the position to the stop boundary exactly as today
   and reports arrival; the controller does not rely on integration to land
   exactly on the boundary.
6. **Reorient without a full-speed swing.** A direction change is a reduction in
   the velocity aligned with the old heading plus a build-up along the new one.
   Rate-limit the vector change to `acceleration × dt` per tick, so a heading
   change or reversal sweeps down through lower speeds instead of snapping a
   full-speed vector. A full reversal therefore passes through zero and
   re-accelerates. The floor does not apply here, because a turn is not a stop
   and the entity keeps closing on (or leaving) its stopping point along the new
   direction.
7. **Write velocity.** Write the final vector; `integrate` advances the position
   from it.

### Braking math

With constant deceleration `a` from speed `v` down to the floor `v_f`, the
distance covered is `(v² − v_f²) / (2a)`. The speed from which the entity can
still brake within distance `d` is therefore

```text
stopping_speed_limit(d) = min(v, sqrt(v_f² + 2 × a × d))
```

At `d = 0` the limit is the floor speed, so a brake-limited entity never enters
its boundary at more than `v_f` beyond the ideal curve. The floor step then
guarantees that `d` reaches zero, and the existing arrival condition
(`v × dt >= d`) and snap still fire no later than the tick the entity reaches
the boundary. The brake rule only changes how much speed the entity carries into
that tick.

Worked example, worker (`max_speed = 90`, `a = 400`, `v_f = 2.0`). The full
braking distance from top speed is `(90² − 2²) / (2 × 400) = 10.1 u`, and the
ramp to the floor takes `(90 − 2) / 400 = 0.22 s`, about 4.4 ticks. A worker that
is already at top speed when the stop boundary comes within 10.1 u therefore
starts slowing that leg; a worker starting from rest on a short leg never reaches
top speed at all, which is the intended short-hop behavior. Both are bounded and
deterministic, and neither depends on a tick count hard-coded for one TPS.

The floor only applies while braking toward a stopping point. An entity commanded
to travel below the floor (for example a slow formation member) may hold that
speed indefinitely; the floor is a property of braking, not a minimum cruise
speed.

### Interaction with damping and random forces

`integrate` damps velocity by `exp(−friction × dt)` for every non-projectile
entity before advancing it. `physics::apply_random_forces` exists but currently
has no production caller, so damping is the only perturbation applied to
commanded hulls today. Damping must not silently lower the authored acceleration
or leave the published velocity permanently below the commanded speed.

- Damping must be applied before the controller, or skipped for entities under an
  active travel or stop command, so the controller's velocity is what the entity
  actually travels and what is published. The current call order damps after
  every system writes velocity; changing that ordering is part of this change.
- Preserve damping for uncommanded fragments, knockback, and drifting debris.
- If random forces are re-enabled later, apply them before the controller and
  treat the resulting speed as the current speed on the next tick. A genuine
  external velocity change never bypasses the ramp; it only changes the starting
  speed.
- Guarantee: the integrated displacement uses exactly the controller's chosen
  velocity, so `v × dt` and the braking bound above hold as written.
- Record the chosen ordering in `physics.rs` and cover it with a test that
  compares the stored, integrated, and published velocity for a commanded hull.

### Changed test expectations

The first tick of a new order must not leap to full speed. Existing tests and
behaviors that assert "arrives in N ticks at `speed × dt` constant" change to the
ramped trajectory. Enumerate them before coding: the `sim` movement tests, the
intent `follow_targets` tests, formation tests, escort tests, and convoy tests
all contain exact-tick arrival expectations, and scripting tests advance
positions from the velocity they read back.

## Implementation map

The expected touch points, to be confirmed by the architect before coding:

| File | Change |
| --- | --- |
| `services/rts-engine/src/content.rs` | `EntityTypeDef.acceleration`, validation, serialization. |
| `packages/content/entity.schema.json` | Regenerated by `generate_content_schema`. |
| `packages/content/entities.yaml` | `acceleration: 400` on all 24 mobile types. |
| `services/rts-engine/src/physics.rs` (or `movement.rs`) | Shared controller and brake/floor helpers; damping order relative to commanded velocity. |
| `services/rts-engine/src/engine/intent.rs` | `follow_targets` commands the stop boundary through the controller; arrival clamp unchanged. |
| `services/rts-engine/src/combat.rs` | Pursuit, flee, return-home, and out-of-range waiting use the controller. |
| `services/rts-engine/src/engine/mod.rs` | `drive_velocity_toward`/`drive_velocity_to_band` and their callers. |
| `services/rts-engine/src/engine/collection_routes.rs`, `resupply.rs` | Approach caps and reversals through the controller. |
| `services/rts-engine/src/engine/formation.rs` | Anchor and member motion through the controller instead of direct position writes. |
| `services/rts-engine/src/engine/navigation.rs` | Leg selection that can cross one waypoint in the same tick. |
| `services/rts-engine/src/npc_scripting.rs` | Apply the limit to script-returned velocities; optionally expose acceleration in the script context. |
| `services/rts-engine/src/battle/simulation.rs` | Verify the shared path and replay determinism. |
| `services/rts-engine/crates/sim/src/lib.rs`, `systems.rs` | `SimEntityTypeDef.acceleration` and the mirrored controller. |
| `apps/web/src/features/content/contentManager.ts` | `acceleration?: number` on the client definition. |
| `docs/requirements/entity-acceleration.md` | This specification; `docs/README.md` indexes it. |

No `.proto` change and no `ENGINE_PROTOCOL_MAJOR` bump. Do not add code comments
in authored code; keep rationale here. Run `pnpm comments:check` with the shared
validation.

## Waypoint pass-through

Carrying speed through changes how a route leg may end, because the current paths
treat "reached the stop boundary" and "the leg is complete" as the same event.
`NavigationRoute::advance` runs only after an arrived leg, and Convoy's and
Sentry's `FormationMover` report `Arrived` only after the anchor reaches the
destination. Under the agreed policy, arriving at an intermediate waypoint must
not end the tick's travel.

- **Leg selection before movement.** A Move, Sentry, or Convoy step resolves its
  target from the route's current leg at the start of the tick. If the
  remaining distance to that leg's stop boundary is at most this tick's step,
  process the leg boundary in the same tick rather than stopping there.
- **Single boundary per tick.** Carry the surplus step into at most one following
  leg per tick. This preserves the existing invariant that a duplicate
  destination cannot advance the route in a loop within one tick. A route whose
  legs are shorter than one tick's step therefore progresses one leg per tick,
  not all legs at once.
- **Leg completion events.** Advancing the route, syncing member targets, and
  marking the route dirty happen when the boundary is crossed, not on a later
  stop tick. The lifecycle event for the order still fires only at the final
  waypoint. A crossed intermediate waypoint produces no finished intent, no
  canceled intent, and no zeroed velocity.
- **Speed at the boundary.** The carried speed is the entry speed for the next
  leg. The direction limit applies on the following tick, so a sharp turn sweeps
  through lower speeds as usual instead of snapping the vector at the waypoint.
  The brake rule for the next leg uses the remaining distance from the crossed
  boundary, not from the previous leg's origin.
- **The final waypoint still stops.** The brake rule and the floor apply normally
  to the last leg, and the existing arrival clamp snaps the entity to that stop
  boundary. Reaching the final waypoint is a stop even though intermediate ones
  are not.
- **Recording the choice.** `ClampedMove` entries used by projectile sweeps
  currently exist only for the snapping arrival. A pass-through tick still
  integrates a normal displacement, so the sweep path needs no special entry for
  it; confirm that a hull passing a waypoint at full speed is not treated as a
  clamped stop.
- **Client presentation.** Route/waypoint presentation already comes from the
  published route state. Advancing the route inside the passing tick keeps the
  published route cursor correct on that same tick. Do not add a client-side
  prediction of the next leg.

For the formation orders specifically: `FormationMover::TravelTo` currently
reports `Arrived` and writes every member to its slot. Under pass-through, the
anchor keeps its speed across a crossed waypoint, members keep their slots, and
`ConvoyOrderState.traveling`/`SentryPhase` do not flip to an idle or assembling
state between legs. An order that pauses at a waypoint because it is assembling
or regrouping is not a route stop; the assembly barrier and combat suspension
keep their current semantics.

## Per-system application

Each system below keeps its own eligibility, lifecycle, and cancellation rules.
Only the velocity decision changes. Systems that currently write positions
directly must be brought under the controller, because a direct hop is the same
instantaneous-speed bug.

| System | Current behavior | Required behavior |
| --- | --- | --- |
| Move (`follow_targets`) | Full speed, snap at stop radius, zero on arrival. | Command the stop boundary as the stopping point; use the brake rule; arrival tick snaps as today. Route waypoints follow the chaining row below. |
| Move route chaining | Each leg ends with a stop; the next leg starts from zero. | **Agreed: carry speed through intermediate waypoints.** Each leg is still a finite route leg with its own stop boundary, and the final leg still finishes the intent once. The route advance, not the ramp, decides that another leg remains; the carried speed becomes the next leg's starting speed. Come to rest only at the final waypoint or on a command change. |
| Combat pursuit (`combat.rs`) | Full-speed vector; snap into weapon range; zero on fire, on target loss, and for a staying unit out of range. | Command the weapon-range boundary as the stopping point and brake into range. Holding position while firing may keep zero velocity because the unit has arrived; clearing a target, fleeing, returning home, or waiting out of range ramps down instead of zeroing. No drive-by firing, because the unit is in range before it fires. |
| Collection (`collection_routes.rs`, proximity and transport) | Full-speed vector, rate-capped by `speed.min(remaining/dt)`. | Keep the distance-based cap as the stopping point and pass it through the ramp. Approach bands keep their existing direction flip and gain the brake-before-reverse limit; verify the band does not thrash once reversals take several ticks. |
| Transport/Delivery/Resupply (`drive_velocity_toward`, `resupply.rs`) | Full-speed vector to contact range. | Brake into contact range and decelerate on completion or cancel. |
| Convoy/Sentry/Escort (`formation.rs`) | Position writes at `speed × dt`, velocity derived from displacement. | Advance the formation anchor under the controller and drive member velocities through it. Do not position-write members to their slots at a speed jump. Assembly and catch-up use the same ramp. Escort followers must still not overshoot their slot; clamp before the ramp. Carry anchor speed across crossed waypoints (see Waypoint pass-through). |
| Scripted raiders (`raider.lua`) | Script writes a full-speed velocity. | Keep the script's navigation decisions; apply the acceleration limit to the velocity the script returns before it reaches `integrate`. The script's speed checks must stay truthful, so pass the resolved acceleration into the script context if any script needs to reason about stopping distance. |
| Battle simulation (`battle/simulation.rs`) | Reuses combat pursuit and `integrate`. | Gets the same behavior through the shared combat and physics code. Replays remain deterministic for a fixed content pack. |
| Standalone `sim` crate | Independent full-speed `tick_movement`. | Same model and floor, resolved from `SimEntityTypeDef`. Its arrival snap and `finished` list keep their current meaning. |

## Stop semantics

- A command change to "stop" (cancel, hold, transfer complete, target lost)
  enters the brake path. With no remaining stopping point, the entity coasts
  down in place at the authored rate; the cancellation lifecycle event and state
  cleanup still happen on the tick the command changes. Do not delay lifecycle
  completion until the entity is still, and do not hold the floor on a cancel.
- Orders that must remain stationary while active (work, build, collect,
  colonize, repair, depot operation) keep zeroing velocity on the tick they
  enter the stationary state, because the entity has arrived and there is no
  remaining travel. The floor rule never forces such an entity to move.
- An entity that is destroyed, removed, or teleported clears its motion state;
  a teleported entity does not carry pre-teleport speed.
- `stop_radius` keeps its meaning: the arrival boundary. It is not replaced by
  the braking distance. The brake rule decides when to start slowing; the stop
  radius decides where the entity is considered arrived.

## Feedback and client behavior

- The server stays authoritative. Publish the ramped velocity in existing
  entity deltas; no protocol field is needed, and no client-side ramp is
  simulated.
- The browser's extrapolation and velocity-based sprite rotation already consume
  the published velocity, so acceleration appears without client changes.
  Rotation stability at very low speeds must be checked in the rendered game;
  the floor bounds the final approach, but it is not a guarantee against sprite
  jitter, and the client must not add smoothing that hides a server bug.
- If a client renders a stop/arrival anticipation effect, it must be driven by
  authoritative state, not by a locally predicted deceleration
  ([ADR 004](../adr/004-render-effects-from-authoritative-state.md)).
- No new player-facing control or setting. Acceleration is a content property.

## Persistence, recovery, and content evolution

- Entities need no new checkpoint field: velocity is already checkpointed and
  published with each entity, and the controller resumes from the checkpointed
  velocity. An entity restored mid-ramp continues from its stored velocity.
- Formation orders do need one new checkpointed value each: the anchor's scalar
  speed, because the anchor is not an entity and today only its position is
  checkpointed. Add it to `ConvoyOrderState` and `SentryOrderState` as a new
  field with a zero default, so an order restored from an older checkpoint starts
  its anchor at rest instead of jumping to full speed on recovery. Escort has no
  shared anchor, so its followers need nothing beyond their entity velocity.
- These additions are backward-compatible proto fields: old checkpoints decode
  with the default. They do not change existing field numbers or meaning. Confirm
  with `pnpm schema:check`; no `ENGINE_PROTOCOL_MAJOR` bump is required for
  additive fields.
- Because `acceleration` is serialized into every exported definition, publishing
  the new content produces a new content revision hash. Battle replays and
  retained revisions pinned to the previous hash are loadable only under the
  retained-revision rule below.
- Keep the snapshot/delta and reconnect paths unchanged; only their velocity
  values differ.
- Live content reload: `install_content_revision` already rewrites cached
  definition-derived values for active Move orders. Add acceleration to that
  refresh so a changed acceleration applies to an in-flight order. Define
  whether an in-flight order may also pick up a changed maximum speed; match the
  existing policy for `speed` and do not introduce a second policy.
- **Retained content revisions (ADR 002): migrate at load time, following the
  existing `format_version` mechanism.** Today `Revision::load_with` accepts
  format version 1 through `migrate_v1_definitions` and the current
  `MANIFEST_FORMAT_VERSION = 2`. Treat the acceleration change the same way:
  - Bump `MANIFEST_FORMAT_VERSION` to `3`.
  - Add `migrate_v2_definitions`, mirroring the v1 migration. It injects
    `acceleration` into every entity definition that lacks it: the initial
    default (`400`) for types with `speed > 0`, and `0` for static types. It then
    recomputes each affected per-entity `EntityManifest.definition_hash`,
    exactly as the v1 migration already does, and sets `format_version` to `3`.
  - Accept versions 1, 2, and 3 on load, chaining migrations so a v1 manifest
    runs the projectile migration and then the acceleration migration.
  - The on-disk manifest and its revision hash are immutable and are never
    rewritten. Migration is in-memory after the existing revision-hash
    verification, so `hash_json(manifest) == revision` must still be checked
    against the original bytes before any field is injected. Never recompute the
    revision hash itself; only the per-entity definition hashes change, as in
    the v1 path.
  - A migrated revision replays under the new movement model. Pre-acceleration
    battle replays and checkpoints are therefore not movement-identical after
    migration, because their entities now accelerate on the next simulated tick.
    State checkpointing stays compatible: saved positions and velocities are
    unchanged, and the controller resumes from them. Record this consequence in
    the migration test and in the delivery notes.
  - Migration has its own tests: a v2 fixture with a mobile type loads, gains
    `400`, recomputes hashes, validates, and reports format `3`; a v2 fixture
    with only static types loads with zeroed acceleration; an unknown future
    format is still rejected; a tampered manifest still fails the revision-hash
    check before migration runs.
- Determinism: all inputs are content values, tick number, and state. No wall
  clock, randomness, or iteration-order dependence may enter the controller.

## Performance

- Cost per moving entity per tick: one speed resolve, constant-time
  square-root and clamps, and vector scaling. No allocations, no new collections,
  no spatial scans, and no extra serialization.
- The controller replaces existing per-entity velocity writes rather than adding
  a second pass; the formation path loses its direct position writes.
- Content lookup per entity is the same hash-map lookup the systems already do.
  Where a system already resolves the definition once per entity per tick, reuse
  the resolved `acceleration`; do not look it up a second time.
- This is a material change to movement cost only if profiling shows it. If the
  implementation adds any allocation, collection, or second scan, measure p95/p99
  tick duration and missed tick budgets against a representative baseline with
  the same workload, and include the comparison in the delivery.

## Acceptance and regression matrix

| Area | Check |
| --- | --- |
| Schema | `EntityTypeDef` requires `acceleration`; generated `entity.schema.json` lists it in `required`, shows its description, its `minimum`, and the speed/acceleration `if`/`then`; a definition omitting the field fails deserialization or validation with a missing-field error; a mobile type with `acceleration: 0` fails the invariant with a named error; a static type with `acceleration: 0` passes; the editor flags a draft mobile type that omits it. |
| Content transfer | Every one of the 24 mobile types in the shipped pack has `acceleration == 400`, every static type has `0`, and the pack-loading test fails if any mobile type is added without a positive value. |
| Strict zero | No code path interprets `acceleration == 0` as instant or legacy movement; a mobile type with zero acceleration is rejected wherever content is validated. |
| Migration | A v2 revision with a mobile type loads and gains `acceleration = 400` at format `3`; a static-only v2 revision loads with `0`; per-entity hashes are recomputed while the revision hash and on-disk manifest stay untouched; a tampered revision still fails hash verification before migration; a v1 revision chains through both migrations. |
| First tick | A stationary worker commanded to Move has, after one tick, speed `acceleration × dt` (clamped), not full speed; the change from the previous published velocity is at most `acceleration × dt`. |
| Ramp up | A stationary worker commanded to Move reaches `speed` in the expected ticks and never exceeds it; the published and integrated speeds agree within the documented damping policy. |
| Ramp down | A mover approaching its stop boundary decelerates at the authored rate, holds at least the floor until it can arrive, and does not overshoot or oscillate. A mover whose order is cancelled coasts down in place without the floor. |
| Brake start | A destination closer than the full braking distance causes the entity to begin braking before the stop boundary, from the correct distance. |
| Floor | An entity approaching its stop boundary does not decrement forever below the floor; it holds `v_floor` until `d <= v_floor × dt`, then arrives on one tick. A cancelled entity coasts to zero without the floor. |
| Route chaining | A multi-leg Move route carries speed through intermediate waypoints: no zero-velocity tick at a crossed waypoint, the route cursor advances on the crossing tick, at most one extra leg is crossed per tick, and the final leg still finishes the intent exactly once. |
| Formation pass-through | A Convoy or Sentry order crosses a waypoint without dropping anchor speed, re-entering assembly, or clearing member velocity; the order stays traveling/patrolling between legs and publishes the advanced cursor on the crossing tick. |
| Anchor speed recovery | An order restored from a checkpoint with no anchor speed starts at rest and ramps up; saving and restoring a mid-leg order preserves the anchor's speed within one tick. |
| Combat | Pursuit brakes into weapon range; firing, target loss, flee, and return-home decelerate instead of zeroing; no target oscillation at range. |
| Collection/transport/resupply | Contact-range approach brakes; completion and cancel decelerate; no deliveries lost to a stop that starts too late or too early. |
| Formations | Convoy/Sentry/Escort members reach slots without overshoot, assembly completes, and no member exceeds its speed cap. Escort catch-up still converges. |
| Scripted raiders | Raiders still complete sweeps and hazard avoidance; no runaway speed or stuck approach. |
| Battle sandbox | Replays remain deterministic; a recorded replay of the same content hash reproduces. |
| Client | Rendered movement shows the ramp with no extra client logic; sprite rotation does not twitch at the floor speed. |
| Recovery | A snapshot taken mid-ramp restores velocity and continues the ramp. |
| Content reload | An acceleration change applies to active orders under the documented policy. |
| Determinism | `sim` and `rts-engine` agree on the same scenario; a fixed seed and content pack reproduce identical positions and arrival ticks. |

Existing movement tests that encode instantaneous speed need updating with
evidence: name each changed expectation and why the new value follows from the
model. Do not weaken arrival, overshoot, or determinism assertions to make the
new behavior pass.

## Non-goals

- Separate acceleration and deceleration rates.
- Momentum or inertia beyond what the authored ramp provides; random forces and
  knockback keep their current treatment.
- A separate authored turn rate, banking, or non-linear steering. Direction
  changes are bounded by the shared acceleration, not by a second content field.
- Per-player or per-unit acceleration upgrades or technologies.
- Client-side movement simulation or prediction.
- Changing stop radii, formation geometry, route limits, order lifecycles, or
  who may issue orders.
- Replacing damping, random forces, or the mass physics model.

## Decisions

- **Intermediate waypoints carry speed through.** Move, Sentry, and Convoy legs
  do not decelerate to rest at each waypoint. Only the final waypoint or a
  command change brings the entity to rest. If the next leg's turn is sharp, the
  shared direction limit handles it; the route never inserts an implicit stop.
- **Uniform initial acceleration of 400 u/s²** for every mobile type, authored
  explicitly on all 24 mobile types.
- **`acceleration = 0` means zero.** It is never reinterpreted as "legacy instant
  ramp". Mobile content with `acceleration = 0` is invalid and is rejected by
  schema validation and by the server's invariant check.
- **The field is required and breakage is accepted.** Old manifests and
  in-progress editor drafts are not a compatibility constraint. Old revisions are
  migrated at load (`format_version` 3); drafts are invalid until completed.
- **The 24 mobile types are set to 400 deliberately**, verified by a content
  test rather than by inspection.
- **`speed == 0` requires `acceleration == 0`.** A stationary type with a
  positive acceleration is a content contradiction, not a no-op.

## Open questions

1. Floor-formula coefficient `0.02 × max_speed` and the `2.0` absolute floor are
   starting values. Confirm them against rendered movement before locking them
   into tests.
2. Scripted NPCs: is passing `acceleration` into the Lua context required, or is
   applying the limit outside the script sufficient for the raider behavior we
   want? Prefer outside unless a script must reason about braking distance.
3. A long-running match pinned to a pre-acceleration revision will restart on
   migrated content and therefore move under the new model. Confirm that is
   acceptable for any live match crossing this deploy; it is a deployment
   decision, not a model question.
