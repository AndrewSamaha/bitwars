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

The client implementer must forward/filter these fields through the web delta
mappers and apply the clears and cue suppression. No web/client files are changed
in this engine assignment. The existing construction-progress batch includes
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
