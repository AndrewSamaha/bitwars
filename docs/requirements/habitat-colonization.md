# Habitat Colonization Requirements

Status: agreed 2026-12-08. Implementation is driven through a Tesselate run whose
briefs reference this document as the authority for behavior.

## Purpose

Let a player convert a neutral `planet_blue` into its inhabited variant
(`planet_blue_inhabitated`) owned by that player. The habitat performs the
conversion and is consumed. No resources are charged; the habitat is the price.
The conversion is a timed channel like construction, and the planet keeps its
identity, position, and food stock.

## Agreed decisions

1. **Data placement.** The ability is a field on the entity type that can perform
   it, not on the planet. A new content field carries it; do not overload
   `builds` (spawns a separate product at an offset, charges the target's
   `build_cost`, and the client prices it) and do not overload `upgrades`
   (self-transform only, cannot name a separate target entity).
2. **In-place conversion.** The planet entity keeps its ID and position and
   becomes `planet_blue_inhabitated`. Reuse the semantics already implemented for
   the join-time conversion in `engine/generation.rs`. A new entity plus planet
   destruction is rejected.
3. **Eligibility.** Target must be exactly `planet_blue`, owned by the universe
   (neutral) owner, alive, and have a live food deposit. Race conditions between
   concurrent claims do not need extra machinery beyond re-validating at channel
   completion.
4. **Reach.** The habitat must be physically within a content/spawn-configured
   range of the planet. Players expand by moving a habitat to a planet, then
   colonizing. The channel cancels if the pair moves out of range.
5. **What the player pays.** The habitat. No resource charge and no technology
   prerequisite in this version; the habitat's mineral and energy cargo is
   transferred to the new planet, so the player does not lose carried stock.
6. **Food.** The planet's remaining food deposit is deposited into the new
   planet's `food` inventory. Deposit stock is converted, never discarded and
   never double-counted.
7. **Habitat cargo.** Remaining minerals, energy, and food move into the new
   planet's inventory after its starting values, clamped per resource to the
   planet's `max_capacity`.
8. **Channel inactivity.** While colonizing, the habitat is entirely inactive,
   exactly like an upgrade: no maintenance cost, no depot, no sensor, no
   collection, no construction, no autonomous combat.
9. **Completion state.** The new planet spawns at full `planet_blue_inhabitated`
   health. The habitat is removed at completion. If the channel is cancelled,
   interrupted, or the habitat or planet dies first, the planet stays an
   unowned `planet_blue` with its deposit intact and the habitat is not restored.
10. **Intent surface.** A first-class `ColonizeIntent { entity_id, planet_entity_id }`
    with its own `ActionState` exec variant, lifecycle kind, and rejection detail.
    Do not reuse `BuildIntent` or `UpgradeIntent`.

## Content model

Add one field to the entity definition of the acting type:

```yaml
habitat:
  colonizes:
    entity_type_id: planet_blue            # required, target type
    duration_seconds: 120                   # required, positive, finite
    range: 1200                             # required, positive, finite
```

- Field name `colonizes`, a single optional option object (`ColonizeOptionDef`),
  not a list. The name describes the action (a habitat colonizes), not the
  target. Adding a second target type later is a separate decision.
- `entity_type_id` must exist. `duration_seconds` and `range` are validated
  positive and finite at content load. Reject an option whose target is the
  acting type.
- `entity.schema.json` is generated from Rust (`generate_content_schema`);
  regenerate `packages/content/entity.schema.json` and commit it.
- Only `habitat` gets the option in this version.
- **Remove the dead `planet_blue -> planet_blue_inhabitated` entry** from
  `planet_blue.builds`: planets are universe-owned and cannot activate builds,
  so that option is unreachable and misleading once colonization exists.
  `planet_blue -> planet_ice` and `dead_planet_blue` remain untouched.
- Colonization eligibility rules stay in engine code, not in the content
  definition. Content decides *what* can be colonized and the timing/range;
  code decides who is allowed and what the world must look like.

## Server behavior

### Validation at intent acceptance

All checks are server-authoritative and run when the intent is accepted, not on
the tick path for every entity:

- Actor exists, is alive, is owned by the requesting player, and its content
  definition has `colonizes`.
- Target exists, is `colonizes.entity_type_id`, is universe-owned, is alive, and
  has a live food deposit (`amount > 0`, `remaining > 0`).
- Center distance between actor and target is at most `colonizes.range`.
- Actor is not already executing a non-interruptible action; existing
  replace/append policy semantics apply unchanged.
- Rejections carry a typed detail (target missing, not neutral, wrong type, no
  deposit, out of range, actor unsupported, target dead) so the client can
  explain the blocker. Do not collapse these into one generic failure.

### Channel

- Model it as a build-like channel with progress `0..=1` and
  `duration_seconds`. No upfront payment and no per-tick charge; there is no
  refund path to design because nothing is spent.
- The habitat is inactive for the whole channel (decision 8). Reuse the existing
  upgrade inactivity treatment rather than adding a parallel mechanism.
- Re-validate range and both endpoints each tick the channel advances. If either
  endpoint died, the actor lost ownership, or the pair separated, cancel with a
  typed reason.
- Progress is exposed in the entity's action state and through the existing
  construction-progress transport so the client can render a progress bar.
- Completion performs the conversion atomically inside the completing tick:
  1. Take the planet's remaining deposit stock.
  2. Take the habitat's inventory.
  3. Replace the planet with the target type: same ID, position, full target
     health, cleared deposit, no velocity.
  4. Set the planet's owner to the habitat's owner.
  5. Initialize the planet's inventory from its `initial_resources`, then add the
     converted deposit to `food` and the habitat cargo, clamped to capacity.
  6. Remove the habitat entity (not health zero; no wreck, no despawn explosion
     event, no drop).
  7. Finish the intent and emit the normal lifecycle completion event.
- Determinism: completion depends only on tick state, no RNG, no wall clock.

### Ordering and tick cost

- Conversion touches two entities once, at completion. It must not introduce a
  full-entity scan per tick.
- The planet's removal and the type/owner/inventory change must be visible in the
  same tick's delta so no client observes the habitat gone while the planet is
  still neutral.
- Conversion must not leave the target referenced by collection routes, assigned
  depots, escorts, or convoys. If an existing route or assignment points at the
  planet as a source, handle it the same way the join-time conversion already
  does, or document the chosen behavior. The habitat's own depot/collection
  assignments are dropped with it.

## Networking and client

- Add `ColonizeIntent` to `Intent.kind`, a `ColonizeState` exec variant with
  target ID and progress, and a `ColonizeRejectionDetail`. Generated Rust and TS
  are committed together; `ENGINE_PROTOCOL_MAJOR` is bumped because the intent
  and action state change.
- The web API intent route accepts and forwards the new intent like the others.
- The client sends the intent; the server decides every outcome. The client may
  show the channeling progress from the authoritative state and may not predict
  completion, ownership, or inventory.
- Action surface per DSGN-001: the habitat's details panel gets a top-level
  `Colonize` action with its own selection mode that picks a valid planet.
  Selecting another top-level action unhighlights it, and only the selected
  branch shows children. Do not bury it under Build or Upgrade.
- Required states: pending target selection, out-of-range target, no eligible
  planet in range, target not a blue planet, target owned or dead, channel
  running with progress, cancelled with reason, and completed. Show the blocker
  before the player commits, using the same rejection detail the server returns.
- The planet's own panel shows it is colonizable only when the player has a
  habitat in range; this is a client-side hint computed from authoritative
  positions, never a claim about the server's decision.

## Fog of war

- The conversion must not leak information. The habitat keeps its own
  `fog_memory` behavior while channeling.
- A player who has previously observed the planet keeps a last-known
  `planet_blue` until they legitimately re-observe it, then sees
  `planet_blue_inhabitated` with its owner. Do not broadcast the owner change to
  observers who cannot see the planet.
- The acting player sees their own new planet immediately.

## Persistence and reload

- An active colonization is restored like an active build/upgrade: the intent
  kind, target, and progress survive a checkpoint and restart.
- Restoration re-validates the option against current content and the world. If
  content reload removed the habitat's `colonizes` option or changed its target
  type, drop the channel rather than resuming an invalid action.
- Snapshots containing the new planet, its inventory, and its owner restore
  without special migration.
- Content reload must not reject a definition that removes `colonizes` while it
  is unused, and must follow the existing rule for removing dependencies of
  in-progress actions.

## Verification

Unit and integration tests must cover, in the engine:

- acceptance for each rejection reason, and acceptance of the happy path;
- range check at acceptance and cancellation when the pair separates mid-channel;
- no resource charge and no maintenance charge while channeling;
- inactivity: no collection, no depot funding, no sensor, no construction;
- completion runs under tick advance (not wall clock) and is deterministic;
- planet keeps ID and position, gets full health, new owner, cleared deposit;
- food deposit becomes planet food exactly once (no duplication, no loss);
- habitat minerals and energy land in planet inventory and clamp at capacity;
- habitat entity is gone and no despawn/destruction event is emitted;
- cancelling leaves a neutral `planet_blue` with its deposit and kills nothing
  else; habitat death mid-channel cancels; planet death mid-channel cancels;
- intent completion, lifecycle event, and progress transport;
- checkpoint/restore of an active colonization;
- the planet does not become eligible for a second colonization.

Client tests must cover the action surface, the selection mode, each blocker
state, progress rendering, and that the client treats completion as server
truth. Schema regeneration must leave `packages/shared/src/gen` and
`services/rts-engine/src/pb` committed and clean.

## Out of scope

- Colonizing other planet types, multi-target colonization, and colonization of
  player-owned planets.
- Technology prerequisites in the content definition. If a prerequisite is added
  later, it is a new field with its own requirement representation.
- Terrain or population simulation for the new planet.
- Refunds, partial refunds, or salvage of habitat cargo on cancellation.
- A build/upgrade contract change beyond removing the dead planet build entry.

## Known baseline failures

These fail on the base commit and are not caused by this feature. A separate
baseline task fixes the first two because they exercise configuration this
feature depends on: the starting food/energy grant exceeds `habitat` capacity
when the legacy (non-converting) start is used. The rest are environmental
(missing Axiom token, module resolution) and must be treated as pre-existing.

- `cargo test -p rts-engine --lib`: `engine::generation::tests::conversion_preserves_planet_identity_and_legacy_starts_keep_the_deposit`
- `apps/web`: `test/spawnConfig.test.ts > procedural spawn rules > accepts legacy starts without conversion and validates inhabited planet loadouts`
- `apps/web`: `buildStateV3`, `gameStateKnowledge`, `redis-streams`, `scenarioAccess` (environmental)

**Rule chosen for the legacy-start bug (baseline fixer).** A configured starting
grant larger than the recipient's `max_capacity` is clamped per resource to that
capacity when the player spawns, on the engine's authoritative path, instead of
rejecting the whole configuration. Both the Rust (`SpawnConfig::starting_resource_amount`)
and web validators accept such a grant; a recipient that has *no* capacity for a
granted resource is still a configuration error (`cannot hold <resource>`). The
default grant (1,500 food, 1,500 minerals, 700 energy) therefore fits
`planet_blue_inhabitated` exactly, and a legacy non-converting start whose
`habitat` recipient holds less receives the clamped stock. Capacities and
`build_cost` are unchanged; this is configuration semantics only and does not
affect colonization. The two failures above are fixed by this rule.
