# Habitat colonization engine implementation

Authority: `docs/requirements/habitat-colonization.md`. This note describes the
engine slice and the transport seam for the separately assigned client work; it
does not amend the requirements. No DSGN idiom deviation is introduced.

## Transitions and ordering

`engine/colonize.rs` contains the Redis-free production preflight, channel step,
completion, lifecycle payload/dedupe, and consumption-delta helpers. Acceptance
runs before the generic ownership rejection, preserving typed missing/foreign
actor details. Replace/append policy remains in `IntentManager`.

Collection advances channels using its existing entity-ID index, after deposit
collection/depletion, while indices still refer to the same vector positions.
Only IDs survive this phase. Both online and single-tick paths complete ready
channels after laser, kinetic, and radiation death resolution, immediately before
escort validation, discovery, and the combined entity delta. Each completion
revalidates both endpoints and range. Habitat IDs define competing claim order.

Progress is a normalized simulation-step fraction, quantized to avoid f32
accumulation delaying a 120-second channel beyond its 2400th 20-TPS step. Saved
snapshot progress takes precedence over newer tracking writes on restore.
Wall-clock values are presentation timestamps only.

`state::convert_planet_in_place` serves join-time and channel conversion. It
preserves identity/position and initializes full health, zero motion, owner,
and initial inventory. Colonization alone adds remaining deposit food and cargo,
capacity-clamped; the join-time starting-grant contract is unchanged. Consumption
removes the habitat directly, not through death, despawn, wreck, or salvage code.

## Inactivity and references

Upgrade and Colonize share the existing inactive-channel checks. A derived
`supply.waiting_for` marker (`upgrade` / `colonize`) also disables depot and sensor
consumers that otherwise do not receive the intent table; it is set synchronously
with activation and restored from the validated action. Operating payments cannot
clear it. Cancellation/replacement/completion clears it. Upgrade payment from its
own stock or its ordinary eligible depot remains supported; colonization never
pays. Colonizing cargo cannot fund other actors, linked storage payments,
resupplies, transport routes, or collection deliveries. Passive inventory growth
is paused as well.

The converted source is retained by ID, but it is no longer a resource node.
Existing collection travel plans therefore use their established
`source_incompatible` blocked state rather than being silently retargeted;
workers keep their cargo and can receive a new order. This is the chosen behavior
for routes referencing the planet. Consumed habitat/planet depot assignments are
cleared in the completion-only cleanup. Habitat transport/UI/retry tracking is
dropped; existing delivery/resupply endpoint validation cancels lost endpoints.
Convoy/sentry/escort membership is detached, and the normal same-tick escort
validator cancels followers whose habitat leader vanished. A neutral planet
cannot have a valid player escort or convoy assignment before conversion.

Fog observation remains on the normal discovery path. Inactive habitats retain
their content fog-memory policy but contribute no sensors, including impact
witness coverage. Hidden planet observations are not rewritten; the new owner
sees its own converted entity immediately.

## Client integration seam

Generated Rust and TypeScript include these additive delta fields:

- `Delta.non_destructive_removed_entity_ids`: subset of actual removals consumed
  without destruction. Player projections must intersect this with their own
  authorized removal list; every observer must suppress destruction cues for it.
- `EntityDelta.clear_resource_deposit` and `EntityDelta.clear_supply`: explicit
  clears, since an omitted sparse optional message otherwise means unchanged.

The integrated web delta mappers forward/filter these fields. Explicit clears
become JSON nulls (an omitted field still means unchanged); the stream bridge
clears the deposit and removes the supply component. Consumption suppresses
explosion cues for every authorized viewer, independently of private intent
history or lifecycle/delta arrival order. The existing construction-progress batch includes
Colonize rows with `intent_kind = colonize` and produced-type blueprint
`planet_blue_inhabitated`; the existing periodic build-progress payload includes
those same authoritative fractions. Completion never comes from client timers.

## Tick cost and verification

No new full-world scan/index, content clone, spatial search, or per-channel Redis
request runs during channel progress. The added active-intent traversal selects
channels, sorts their IDs, and allocates channel-sized ID/effect vectors. Endpoint
validation uses collection's already-built index. Existing collection, logistics,
regeneration, and discovery loops perform constant-time inactivity checks on
entities they already visit. Construction tracking uses the existing batched
HMGET/HSET and periodic progress publication, with one extra row per channel.
Only lifecycle transitions publish lifecycle/tracking I/O.

The ready-channel traversal scales with active intents; full entity lookups,
vector removal, and reference cleanup run only for completion/cancellation
transitions. Completion cleanup scans existing assignments once per consumed
habitat, not once per active channel each tick. Consumption marker filtering uses
the existing sorted removal IDs. No performance percentile claim is made: a
representative baseline/p95/p99 comparison requires authorized harness validation.

Tests in `colonize.rs`, restore tests in `engine/mod.rs`, and content/reload tests
exercise the production reducers and payloads without constructing Redis-backed
Engine instances. Coverage includes typed acceptance, range boundaries and
cancellation, deterministic tick progress, no charge/inactivity, cargo protection,
stock transfer/clamping/identity, competing claims, death precedence,
non-destructive atomic delta/clears, lifecycle dedupe/completion, progress
transport, fog memory, converted routes, and checkpoint restore/revalidation.

Worker verification: `cargo check -p rts-engine --lib` and `git diff --check`.
Rust generation uses the engine build script; TypeScript generation uses the
repository's Buf configuration. No tests, app, engine, Redis, or shared services
were run. The harness must execute `cargo test -p rts-engine --lib` and perform
final feature/client validation; this note does not claim they have passed.


## Integration audit (round 1)

The task branch merges the exact contribution tips `4a4cafb` (engine) and
`184b2be` (client), without squashing or importing another branch. Their shared
ancestry includes the separate legacy-start baseline fix `854c4c8`; its resolved
entries are removed from the requirements' Known baseline failures list. The
requirements remain the behavior authority; no idiom deviations are introduced.

Static seam audit:

| Contract | Evidence / disposition |
| --- | --- |
| Intent and version | Stage -> intent queue -> `/api/v1/intent` -> generated Colonize envelope use actor and target IDs, with protocol major 24 in web and Rust. `colonizeIntent.test.ts` and `colonizeAction.test.ts` cover forwarding without world mutation. |
| Acceptance and cancellation | Engine preflight and channel/completion share eligibility checks; typed lifecycle details cross protobuf/SSE into the shared blocker formatter. `colonizeRejectionSse.test.ts` and `colonizeLifecycle.test.ts` cover owner filtering, typed failures, dedupe, and busy fallback. |
| Action and progress | Colonize has its own exclusive top-level branch, target gesture, panel progress registration and Stage progress arc. Existing owner-scoped progress tracking/batches and reconnect retain the target and fraction; `colonizeAction.test.ts` and `colonizeTransport.test.ts` cover those paths. |
| Completion and consumption | The delta contains the surviving planet's type/owner/health/inventory and the habitat's non-destructive removal. Client completion requires FINISHED plus the authoritative converted world state, in either arrival order. Owner/observer binary-to-SSE-to-ECS tests in `colonizeRemovalStream.test.ts` cover this atomically, without a Build or destruction cue. |
| Sparse clears | Fixed an integration defect: the web mapper omitted Rust's clear flags. Conversion now clears stale deposits; supply null removes the ECS component, while sparse omissions preserve existing state. Transport tests include both cases. |
| Fog and cargo privacy | The visibility projection filters conversion updates and consumption markers and strips non-owned inventory/supply. Hidden observers receive no new ownership/type or consumption IDs; existing authoritative memory remains unchanged. `colonizeRemovalTransport.test.ts` covers filtered removals, and engine colonization tests cover observation memory. |
| Restore/reload and tick cost | Existing engine tests cover checkpointed target/progress and revalidation, content dependency rules, death-before-completion, inactive cargo/sensors, competing claims and exact-once transfers. Integration adds no simulation tick scan, allocation, serialization or I/O. The activation funding helper reuses the existing non-indexed availability path when no shadow actor is needed, removing a newly unused wrapper warning without changing payments or scan count. |
| Generated artifacts | Resolved duplicate field-14 declarations by retaining one non-destructive-removal field, then regenerated Rust and TS. Fixed the content schema generator's standalone module linkage to use the library content model, whose validation now depends on the engine-owned output mapping. Regeneration produces the committed content schema unchanged. |

No unresolved critical/high integration finding remains from this source audit.
This is not a runtime pass or a rendered-session idiom score. DSGN-001/002 input
and branch coverage is present in the client tests; real rendered keyboard and
pointer delivery remains unverified because this worker must not start the app.

Integration checks: shared TypeScript build, web typecheck, Rust library check,
content schema generation, and whitespace checks pass. No tests or game/shared
services were run by this worker. Existing Rust warnings are not suppressed;
the newly unused availability wrapper is used by the production path again.
The harness still owns `cargo test -p rts-engine --lib`, execution of the added
client tests, and final runtime/performance validation. No p95/p99 claim is made.

## Resolution audit (round 1)

Both round-1 integration reviews returned no findings. A separate build check
found one defect that neither report caught, so it is fixed here.

- `engine/colonize.rs` `acceptance_reports_each_typed_reason` used a closure
  (`let check = |actor, target| ...`) that captured one `&ContentPack` borrow
  for the whole test body. Mutating the cloned fixtures between calls then
  failed to borrow-check with E0502/E0506, so `cargo check -p rts-engine
  --lib --tests` (and therefore the harness command `cargo test -p rts-engine
  --lib`) did not compile. The checks now go through a plain `fn check(...)`
  helper that takes the pack explicitly, which keeps each call's borrows
  independent while asserting the same reasons. No assertion was weakened or
  removed.

Verification performed without executing tests: `cargo check -p rts-engine
--lib --tests` exits 0, and the content schema regenerates byte-identical. The
new `lib test` warning set contains only pre-existing deprecation/dead-code
items that also fire at the base commit. The only `#[ignore]` attributes in the crate are pre-existing Redis-required tests (`engine/mod.rs`, `io/redis.rs`, `engine/content_reload.rs`, `engine/initial_resources_tests.rs`, `engine/collection_capacity_tests.rs`); this change adds none, as the diff against the base commit shows.
The harness still owns `cargo test -p rts-engine --lib` and the web suites.
