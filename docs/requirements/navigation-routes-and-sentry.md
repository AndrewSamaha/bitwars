# Server navigation routes and Sentry

Status: Move migration, shared formation movement, and Sentry implemented. Interactive gameplay validation remains outstanding.

## Destination-entry follow-up

[Destination chaining parity](destination-chaining.md) is the agreed follow-up
for PR #87. Move, Sentry, and Convoy share the same Shift-held destination-entry
and Shift-release exit lifecycle; exiting targeting never stops an accepted
Sentry patrol or deselects its entities. The existing Sentry route append/edit
semantics below remain, but its UI exit parity is not implemented yet. Convoy
also needs server-owned finite-route support. Resupply and Build are excluded.
The [interaction idiom](../idioms/chaining-move.md) describes the common click and
cancellation rules; older completed milestones do not certify this follow-up.

## Goals and agreed behavior

1. Move waypoint execution becomes authoritative on the server. Browser disconnects
   must not prevent subsequent legs from starting.
2. Sentry is a maintained server order for one or more ships. It follows a route
   forward and backward continuously, without repeating endpoints.
3. A single ship's initial waypoint is its authoritative position at acceptance.
   A group's initial waypoint is the authoritative centroid at acceptance.
4. Groups assemble and travel using an anchor and stable formation offsets at the
   slowest surviving member's speed. Ships break formation when engaging enemies.
5. Sentry uses the existing click/Shift-click waypoint interaction. It starts on
   the first destination click; no draft confirmation step is required.
6. Individual replacement orders detach only their target member. Death removes a
   member. Remaining offsets stay stable; a one-member order can continue.

## Automatic collection routing

Transport collection issued by the browser is planned in a module Web Worker.
The worker considers living, currently known owned waypoints within a corridor
around the direct depot-to-source segment. The corridor extends
`max(1500, 0.25 * direct distance)` world units from the segment, including its
endpoints. Remote, foreign, destroyed, and remembered-only waypoints do not
enable safe routing.

With no eligible corridor waypoints, both the initial approach and recurring
trip use direct segments, even through known radiation; ordinary damage applies.
Otherwise, the worker builds a cached waypoint graph and uses Dijkstra to find
radiation-safe connections. Safe direct segments remain eligible. The recurring
route and initial approach must each be no longer than 1.5 times their own direct
distance; an unsafe, unreachable, or excessively long route blocks collection.
Known radiation uses content-defined bands and worker shielding, with a
100-world-unit safety margin. Player/run-scoped remembered hazards survive
browser reloads; no authoritative hidden-world data is used.

The browser sends a `CollectionTravelPlan` with pinned source/depot IDs,
depot-to-source intermediate waypoint IDs, and a separate initial approach.
The server validates ownership, compatibility, discovery, finite positions,
and the limit of 256 intermediates per list. It deliberately does not validate
hazard safety: routing is assistance, not a restriction on legal movement.
Proximity collection and collection submitted without a plan retain their
existing behavior.

The maintained Collect action executes the initial approach, collects, returns
through the reverse route, deposits, and repeats without browser involvement.
Route cursors and command identity are saved with positions in periodic world
checkpoints; accepted plans also appear in active command tracking.
Missing/incompatible destinations or required waypoints stop motion and publish
`routing_blocked`; there is no direct-path fallback or endpoint reselection.
After a restart, a tracked plan without a matching position checkpoint also
blocks until a client replans. Accepting a route does not force a world snapshot.
If the current source depletes while the worker is carrying cargo on a valid
depot-bound leg, the engine completes that saved leg (including partial
unloads), then holds with `route_block_code: source_depleted` in collector
telemetry. The browser can replace the route when connected; the engine never
guesses a radiation-safe route to another source while offline.

While connected, the browser replans on relevant world changes and blocked
states. When eligible corridor waypoints exist but a newly known hazard leaves
no safe route within the stretch limit, it issues one hold-position Move and
saves the interrupted collection assignment. Removing the last eligible
waypoint permits direct travel again. New player commands supersede the saved
assignment. Offline workers continue accepted routes but cannot discover new
safe detours.

On a run change while the game connection remains live, the browser clears
old collection plans and immediately permits new collection orders; it does
not wait for a second connection-state transition to re-enable the planner.

Routing status appears in the entity detail panel; this is environmental
radiation avoidance, not avoidance of moving enemies or collision pathfinding.

Verification: deterministic planner/lifecycle tests, engine route regressions,
a real Chromium Web Worker run against the observed hub 910/resource layout,
and an isolated production-engine smoke covering collection, return, checkpoint
serialization, and waypoint disappearance. The live game was not modified.


## Automatic user Move routing

An individual browser-issued Move uses the same radiation graph as transport
collection. It normally plans in a Web Worker; if that Worker fails to start or
crashes, the browser uses the same planner on the main thread rather than
dismissing the Move. For each requested leg, currently visible, living owned
waypoints within `max(1500, 0.25 * direct distance)` of the leg enable safe
routing. Remembered radiation sources remain hazards, but remembered-only
waypoints cannot be used. Worker shielding and the 100-unit margin apply.
Safe direct legs use no intermediates. With no eligible waypoint network,
ordinary direct movement remains available even through known radiation.
Otherwise, an unsafe leg requires a safe detour no longer than 1.5 times its
direct length and at most 255 intermediate destinations; if none exists the
browser does not send that Move and reports why.

The browser sends intermediate waypoint **coordinates**, followed by the
player's requested final coordinate, in one Move intent. The engine validates
all coordinates and its 256-destination route limit before replacing or
editing an order. It executes and checkpoints the complete route without a
browser connection. Shift plans from the end of the active route; Ctrl keeps
the current leg, discards future legs, and plans from that current destination.
Subsequent clicks are planned in order per entity; a newer replacement or
different action cancels pending plans. Unlike maintained collection, a Move
does not replan after acceptance when hazards or waypoint positions change.
This does not apply to Convoy, Sentry, Escort, or autonomous movement.

Individual Move route creation is selected explicitly when the engine activates
the command, independently of the entity ID used in lifecycle events. Convoy,
Sentry, and Escort members retain their group-owned movement and do not publish
individual Move routes. Checkpoint restoration keeps the individual Move's real
entity ID alongside its saved route cursor.

## Existing implementation

- `engine/intent.rs`: one active action per entity, Move steering and completion.
- `engine/convoy.rs`: group validation, assembly, anchor movement, member lifecycle.
- `engine/mod.rs`: command ingestion, both tick paths, combat eligibility, recovery.
- `combat.rs`: deterministic acquisition, pursuit, range, cooldowns, damage.
- `io/redis.rs`: active tracking, reconnect summaries and world checkpoints.
- `intentQueueManager.ts`: browser command submission, pending previews, and
  server-owned route reconciliation.
- `GameStage.tsx`: click/keyboard handling, destination assignment, route rendering.

Idle entities with `combat.on_near_enemy_strategy: approach` remember their
position when autonomous pursuit first moves them. After the engagement ends,
they return at their content-defined speed and stop at that position. A new
engagement interrupts the return without changing its destination. Active
player and group orders own movement instead; they cancel a pending idle return.
Idle return anchors are saved in the authoritative snapshot alongside entities
and restored across engine restarts, including during pursuit or return. An
accepted order clears the anchor before movement advances, even if the order
finishes in that same tick. A non-movement order also stops return velocity.


Move and Convoy keep ordered movement while firing in-range lasers. Sentry
and Escort own their own combat interruption and return-to-formation movement;
other active player actions suppress autonomous combat.

## Shared concepts

`NavigationRoute` owns waypoints, next waypoint index, traversal direction and
traversal mode (`finish` or `ping_pong`). Advancing a route is deterministic and
independent of entity movement, combat, Redis and UI. Endpoints are visited once
per reversal: `Start, A, B, C, B, A, Start, A, ...`.

Orders own identity, owner, members, lifecycle, route and interruption policy.
Formation state owns anchor, offsets and assembly progress. Extract formation
mechanics from Convoy rather than copying them into Sentry. Convoy remains a
finite trip; Sentry remains active across waypoint arrivals and combat.

Limits: at most 256 members and 256 retained waypoints per route. Validate owned,
living, mobile members and finite destinations before mutating any action.
Reject over-limit edits atomically. Consecutive identical destinations must not
cause an unbounded loop within a tick.

## Milestone 1: migrate Move routes

### Command semantics

- Click / `REPLACE_ACTIVE`: replace the selected entity's current order with a new
  Move route ending at the clicked point, after any planned intermediates.
- Shift-click / `APPEND`: append a planned leg to an active Move route; start a
  new Move route if idle. Reject `ENTITY_BUSY` if another kind of order is active.
- Ctrl-click / `CLEAR_THEN_APPEND`: on an active Move route, retain the current leg,
  discard later destinations, and append the planned leg ending at the clicked
  point. If idle, start a new Move route. Reject when another kind of order is active.
- Multi-selection retains independent Move routes and existing destination
  assignment. Convoy remains an explicit separate command.

Appending is a route edit with its own command ID and sequence number. It does
not replace the root order identity or emit a cancellation for that order. Emit
ACCEPTED and FINISHED for the edit itself; root FINISHED means the entire Move
route has ended. Internal leg arrivals never release the member action slot.
Deduplication and sequencing apply to edits exactly as to other commands.

Each accepted Move creates one server order with entity ID, owner, root command
and intent IDs, start tick, and route. Existing steering and stop radii apply to
each leg. Leg completion updates the active destination for the next tick. An
individual replacement/death removes both its Move action and route.

### Persistence and publication

Checkpoint Move orders and route cursors together with entity positions. Recover
only valid orders whose latest tracking still identifies that root order; never
resurrect a later replacement. Recovery uses the latest checkpoint, with the same
rollback window as other world state. Browser reconnect needs no replay of
waypoints to continue execution.

Publish owner-only Move route summaries through snapshots, route-change deltas,
and reconnect. Include root identity, current waypoint index and ordered
waypoints. Update tracking when the active leg or route changes. Completion and
replacement publish route removal even when position and velocity do not change.

### Browser cutover

- Send Shift/Ctrl edits immediately; retain only display/pending state locally.
- Stop draining local queues on lifecycle events and reconnect.
- Keep optimistic edit IDs separate from the active root command, so an edit's
  FINISHED/REJECTED cannot clear the root order.
- Serialize intent HTTP submissions per browser session so rapid waypoint edits
  arrive in sequence. A failed submission must not block later submissions.
- Render authoritative current and remaining waypoints. Show pending destinations
  until accepted or rejected; reconcile on connection failure.
- Version persisted storage. Discard legacy unsent browser queues rather than
  replaying them alongside server routes; preserve the sequence counter and
  reconcile active orders. Surface a one-time migration notice if a queue was
  discarded. Never silently claim those old destinations were migrated.
- Retire local execution fields and stale comments once all consumers have moved.
- Bump protocol version with the browser cutover, then restart engine and web
  together. Backend route support can land first while the old client still
  submits single destinations.

### Acceptance checks

Execution continues across disconnects; append/clear semantics work while moving
and idle; busy non-Move orders reject without mutation; edits preserve root IDs;
intermediate arrivals do not emit root FINISHED; replacement/death remove routes;
reconnect and checkpoint recovery retain route progress; owner filtering covers
both updates and removals; fast clicks remain ordered; no legacy queue draining.

## Milestone 2: shared formation navigation

Extract slot assignment, assembly and shared anchor advancement into a mover
usable by Convoy and Sentry. Preserve existing Convoy behavior and member-scoped
lifecycle events. A caller chooses its destination and decides what arrival means.
The mover must support suspension and regrouping without finishing actions.

Acceptance: deterministic slots, largest-hull clearance, assembly barrier, minimum
speed, exact arrival, stable offsets after detach/death, and checkpoint recovery.

## Milestone 3: Sentry order and UI

A new Sentry command accepts member IDs and the first destination. Capture the
starting position/centroid server-side, prepend it, assign deterministic slots,
and start assembly. Single-member Sentry uses zero offset and needs no formation
assembly. Route traversal uses `ping_pong`.

Select Sentry, click to start, Shift-click to append destinations to the same
order. Capture the member selection for that order so selection changes cannot
accidentally append to an unrelated group. An append identifies the order by its
root ID. Normal click replaces with a new Sentry order. Ctrl-click preserves the
current target and starting waypoint, removes future user destinations, and
installs the new endpoint; remap the cursor explicitly and preserve the active
leg rather than teleporting or skipping it.

If appending while moving in reverse, preserve the current target and direction.
The new endpoint will be visited on the next outward traversal. Appending during
combat edits the stored route without changing the interruption anchor or current
leg. Sentry selection clears Move/Convoy and other command modes. Display the
complete route, direction/current destination, and assembly/patrol/combat/regroup
status. Choose a non-conflicting keyboard shortcut during UI implementation.

### Combat and resumption

Phases: `assembling -> patrolling -> engaged -> regrouping -> patrolling`.
Combat may interrupt assembly or regrouping too. Preserve the phase/route target
being interrupted and freeze the group's navigation anchor.

Combat must report engagement decisions (attacker, target, strategy) independently
of shot events; approaching and cooldown waiting still count as engaged. Preserve
current deterministic targeting and weapon rules. Allow autonomous combat for
Sentry members while ordinary Move/Convoy keep existing suppression.

When a member acquires an eligible enemy, pause group route advancement. Members
with `approach` pursue and attack independently at their own speeds and ranges.
Other members hold or react using their own combat profiles. No group formation
position write may override a member's combat movement. Resolve movement ownership
before integration; combat currently also snaps positions near weapon range, so
that behavior must be accounted for in the refactor.

Once all surviving members have no eligible targets, return to stable offsets
around the saved interruption anchor, then resume the same route target and
direction. Clear residual pursuit velocities before holding/regrouping. Target
death, leaving acquisition range and lost validity all end engagement when no
replacement target is available. Another encounter during regrouping suspends it
again without advancing the route. Do not reset weapon cooldowns on phase changes.

Open policy: a pursuit leash would prevent an enemy drawing patrols arbitrarily
far away. Initial implementation preserves existing acquisition behavior unless
an explicit leash distance is agreed; do not invent a content default silently.

### Persistence and lifecycle

Persist route, direction, cursor, anchor, offsets, phase, interruption state and
members with the world checkpoint. Re-evaluate combat targets against the recovered
world; do not trust stale target IDs or resume an invalid chase. Keep an explicit
safe recovery rule for each phase. Sentry never emits FINISHED on waypoint arrival;
it ends by cancellation, replacement, or losing its final member.

Route edits and membership changes are atomic at command validation and Redis
tracking boundaries. Reconnect and streaming publish owner-only route, member and
phase summaries. Extend explicit game-query representations for inspection.

### Acceptance checks

Single and grouped ping-pong patrols; server-captured origin; Shift/Ctrl editing in
both directions and during combat; independent pursuit with different ranges;
cooldown waiting; target loss/death and reacquisition; regrouping before resumption;
combat during assembly/regrouping; member replacement/death; no movement overwrite;
checkpoint recovery in every phase; no target/destination information leak.

## Implementation progress

- [x] Inspect movement, combat, convoy, UI and persistence boundaries.
- [x] Record agreed behavior and migration plan.
- [x] Server Move route execution and reusable route traversal.
- [x] Move route checkpoints, Redis tracking and reconnect summaries.
- [x] Owner-only route summaries in snapshots/game-query.
- [x] Route-change streaming, including removal notifications.
- [x] Browser cutover, queue migration and route display.
- [x] Shared formation mover.
- [x] Sentry command, edits and UI.
- [x] Combat arbitration, regrouping and Sentry recovery.

### First implementation increment

The backend supports active Move route append/clear, root-preserving leg
advancement, and checkpoint recovery. Reconnect includes `move_route` in each
active Move summary. `Snapshot.move_orders` is projected through owner filtering.
The browser remains on its existing queue behavior until route-change streaming
and the client storage migration are implemented together. Sentry is specified
but not exposed as a command yet. Ping-pong traversal is implemented and tested
as a reusable primitive; combat and formation integration remain later milestones.

### Browser cutover increment

Protocol 15 streams private `move_order_updates` and `move_order_removals` alongside
entity deltas. Removals include owner and root command identity. Publication
acknowledgement preserves retries after failed Redis writes. Root replacement
publishes both the old root removal and new root update. `last_client_cmd_id`
correlates pending previews with the latest accepted route mutation.

Route-edit lifecycle events carry `route_edit=true`, so the browser never treats
an edit's FINISHED as root completion. All command kinds share one HTTP submission
chain. Browser state stores authoritative routes and temporary previews, with no
local execution queue. Storage schema 2 discards legacy unsent waypoints, preserves
the sequence counter, and delivers a one-time migration toast through the existing
notification flow, also recording it in the client message log. Snapshots,
reconnect summaries and deltas restore the remaining route without replaying it.
Pending previews use yellow waypoint markers; accepted destinations use normal
current/future markers. Restart engine and web together for the protocol cutover.

### Shared formation increment

`engine/formation.rs` owns deterministic centroid/grid construction, assembly,
regrouping and minimum-speed anchor travel. The mover borrows the owning order's
anchor and stable slots directly, using the existing slot wire type, so checkpoints
retain a single source of formation state. No protocol or storage migration is
needed for this extraction.

Callers select `Assemble`, `TravelTo(destination)`, or `Suspended`. The result
reports readiness, travel or arrival; it never advances a route, removes members,
or emits lifecycle events. Suspension leaves anchor, positions and velocities
untouched so combat can own movement. The caller must suppress ordinary movement
for assembly/travel, hold non-engaged members during combat, and regroup before
resuming rigid travel. Assembly and regrouping use the same fixed-slot movement.

Convoy now delegates geometry and movement to this component. It retains
validation, ownership, member detach/death handling, its next-tick assembly barrier,
Redis tracking, checkpoint recovery and completion events. Tests cover existing
Convoy behavior, strong physics damping, suspension preserving combat motion,
regrouping, independent arrival decisions and repeated ping-pong route legs.
Sentry order state, UI and combat arbitration are the remaining milestone.

### Sentry increment

Protocol 16 adds maintained Sentry orders, route updates/removals, and checkpoint
state. Select **Sentry (P)** with one or more mobile ships, then click the first
destination. Shift-click appends to the same full selected group; Ctrl-click
retains the origin and active target and replaces the other destinations with a
new endpoint. A normal click starts a replacement order. The complete route and
active waypoint are rendered, and Orders & Waypoints shows phase and direction.

The server captures the origin, assembles deterministic slots, and advances one
shared anchor at the slowest member's speed. Acquiring a combat target suspends
the whole formation while combat controls individual ships. Acquisition remains
engagement during pursuit and weapon cooldowns. Once no member has a target,
survivors regroup at their stable slots around the frozen anchor and continue the
same leg. Individual replacements detach members; surviving offsets are retained.

Checkpoint recovery preserves assembly, patrol, and regrouping state. Engaged
orders recover into regrouping and re-evaluate targets on the next tick. Ordinary
steering clears residual pursuit velocity before combat or formation movement.
Redis reconnect summaries and owner-filtered snapshots/deltas include membership,
route, anchor, and phase; game-query snapshots expose the same explicit data.
Sentry arrivals never finish the root order. Route-edit lifecycle events finish
only their own edit command.

Engine and web must restart together for protocol 16. Rust compilation and web
TypeScript checks passed during implementation. Automated gameplay tests and a
live browser gameplay pass have not been run for this increment.
