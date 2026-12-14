# Destination chaining parity: Move, Sentry, and Convoy

Status: Round 2 review corrections implemented; independent re-review and exact-SHA validation pending.
Component evidence and remaining verification: [delivery notes](../destination-chaining-delivery.md).
Date: 2026-12-14
Delivery: NEW unpublished follow-up PR from a separate feature branch based on
merged `main@2ce70c354fcdcba018a9a0d3766b6ae9a360c2e5`. PR #87 is merged;
its historical changes remain in the base. No push, publication, PR creation,
or merge is authorized.

## Goal and scope

Move, Sentry, and Convoy share one destination-entry lifecycle: a plain click
submits one destination and exits targeting; holding Shift allows successive
completed destination clicks, and releasing Shift ends that targeting session.
Exiting targeting does not deselect entities or cancel previously submitted work.

This supersedes the earlier exception that Shift release leaves Sentry/Convoy
selected, and the original exclusion of Convoy waypoint chaining. It does not
make the commands' execution identical: Move retains its individual finite
routes, Sentry retains its group ping-pong patrol, and Convoy remains a finite
formation trip through its accepted destinations.

**Resupply and Build are explicitly excluded.** Preserve their current queueing,
target/picker dismissal, and modifier behavior. Do not extend the new persistent
Shift-targeting lifecycle to them or to Escort, Assign, Repair, Deliver,
Transport, Collect, Colonize, or other actions.

## Current baseline, not completed follow-up behavior

- The merged baseline implements Move's chain-exit and click-cancellation rules.
  The person has observed Move deselecting on Shift release in a rendered game.
- Sentry already supports server-owned route appends, but its targeting mode
  currently remains selected on Shift release.
- Convoy currently submits a single `REPLACE_ACTIVE` destination and deselects
  immediately, including on Shift clicks. Its HTTP and engine validation reject
  appends. Merely retaining its highlight or sending successive replacement
  commands would not implement Convoy chaining.

The earlier automated results and Move observation do not verify Sentry/Convoy
parity or the future Convoy route implementation.

## Player interaction contract

The [destination-chaining idiom](../idioms/chaining-move.md) applies to all three
modes, whether activated through the Entity Details button or its shortcut.

1. Activation arms the mode; it submits no destination. A Shift release while
   merely armed, with no completed chain or unfinished Shift destination click,
   leaves that mode armed.
2. A qualifying plain click submits one destination and deselects that mode.
3. A qualifying Shift click submits or queues its destination immediately, in
   click order, and leaves the same mode selected for more destinations. Do not
   collect a draft and submit it on Shift release or wait for server acceptance
   to recognize the next click. Existing ordered transport remains applicable.
4. After a chain begins, Shift release deselects only the mode. It submits no
   additional intent and neither cancels nor replays submitted destinations.
5. Shift release during the first or a later unfinished Shift click discards
   that click and exits targeting. Pressing Shift again before mouse-up cannot
   revive it. Earlier submitted destinations and entity selection remain intact.
6. The next world click is ordinary selection unless a destination mode is
   explicitly armed again. Keep selection/pan/box and minimap ownership intact.

A destination requires a matching down/up click, not mouse-down alone, a pan,
or a selection box. Pin it to the mode activation and the same ordered entity
selection at press. Escape, dismissal, mode switch, rearming, or a real selection
change invalidates the old click without selection fall-through. A press begun
without an action keeps its ordinary selection/pan/box outcome even if a mode is
armed before release. An equal rebuilt selection array is not a new selection.

Recover a missed keyup from eligible world input explicitly reporting Shift up.
Blur alone is not release evidence. Guarded keyboard events (text focus, not
ready, disconnected, or claimed upstream) do not dismiss or retire the active
HUD mode; they still invalidate an unfinished Shift click when release is known.
The next eligible world event reconciles any missed exit. Hover-only renders
must not change the outcome. Respect both physical Shift keys: one key's release
while Shift remains held is not the end of the chain.

A stale click or old chain exit must never dismiss a newly armed mode, including
a different one of Move/Sentry/Convoy. Preserve existing per-command Ctrl/Meta
behavior; this follow-up does not introduce a new Convoy clear-then-append policy.
Modifier combinations must not bypass the Shift-held-through-release requirement.

## Convoy route authority and lifecycle

Convoy chaining must be authoritative on the server, not a browser executor that
waits for arrival and submits the next one-shot Convoy. Reuse shared navigation
and formation primitives where appropriate rather than copying a second mover.

- A plain destination replaces current work using existing creation/ownership
  rules. A first Shift destination with no applicable active Convoy starts one;
  subsequent Shift destinations append to that same compatible group order.
- Bind each append to the intended root order and member selection, not whichever
  Convoy happens to be active when the request arrives. Give edits their own
  deduplicated command identities and preserve submission ordering. A stale root,
  incompatible membership, invalid target, or over-limit edit is rejected
  atomically, without changing an unrelated order or an already accepted route.
- Appending preserves root identity, authoritative origin, assembly/travel phase,
  current leg, stable formation slots, and member positions. It does not restart
  assembly or issue replacement/cancellation events for the existing Convoy.
- Visit accepted endpoints in order. Intermediate arrivals advance the route,
  not finish the root order or release all member action slots. Finish the finite
  Convoy only at the last accepted endpoint; it is not a Sentry patrol.
- Preserve existing creation limits (2-256 unique owned mobile members), member
  detach/death behavior, one-survivor continuation, deterministic formation,
  slowest-member speed, and opportunistic laser-fire rules. New route edits must
  validate against the actual authoritative group, not resurrect departed members.
- Bound retained route data to the shared 256-waypoint ceiling, counting any
  retained origin/intermediates. Reject over-limit edits before mutation. Duplicate
  destinations must not permit an unbounded advancement loop within a tick.
- Checkpoint route/cursor data with the order and retain it through normal
  snapshot/reconnect recovery. Already accepted legs continue without a browser.
  Preserve the existing checkpoint window; do not promise recovery of data never
  checkpointed. Support prior single-destination checkpoint data as one-leg routes
  or define an explicit compatible migration before changing its representation.

Extend HTTP/protocol/engine validation and generated bindings consistently as
needed; do not weaken the existing endpoint by accepting a policy the engine
cannot execute. Retain valid legacy `REPLACE_ACTIVE` requests. The implementation
plan must identify wire/root references, compatibility/versioning, owner-filtered
snapshot/delta publication, and checkpoint representation before coding them.
This is a bounded Convoy route extension, not a generic queue for all commands.

## Feedback and edge states

Reuse existing mode highlights, route/waypoint presentation, command feedback,
and Orders & Waypoints conventions. Distinguish locally pending destinations
from server-confirmed state; submitting a click is not proof of acceptance.

Rejected edits leave accepted routes intact and use existing rejection feedback.
They must not silently create a replacement order, replay a destination on
Shift release, or rearm a mode that the player exited. If the root has completed
or changed before an append is accepted, report that stale request rather than
retargeting it to another order. A later explicit click may start a new eligible
order using current authoritative state.

Do not expose non-owner route/member information or infer hidden world state
for previews. A cancelled click sends no order, changes no entity selection, and
must not clear a newer action. An interrupted or visibility-limited observation
is not a successful gameplay verification.

## Architecture and performance constraints

### DRY implementation is an acceptance requirement

Extend the existing shared backend primitives; do not copy Move or Sentry's
server/BE logic into a new Convoy-specific route implementation.

- Use `services/rts-engine/src/engine/navigation.rs` and the shared
  `NavigationRoute` editing, validation, limits, and advancement behavior for the
  common route mechanics. Move/Convoy finish at the end; Sentry uses ping-pong
  traversal. Those policy differences are not separate route algorithms.
- Reuse `services/rts-engine/src/engine/formation.rs` for group geometry,
  assembly, anchor travel, slot offsets, and movement progression. Convoy already
  uses the shared formation layer; adding waypoints must not fork that mover.
- If a common capability is missing, make the smallest useful extension or
  extraction in the shared layer and migrate affected callers. Keep
  command-specific eligibility, identity, lifecycle events, and combat policy
  with the owning orders through thin adapters; do not copy their whole handlers
  merely to gain route editing.
- Reuse compatible transport validation, route publication, and checkpoint
  helpers where their behavior is genuinely shared. Keep command-specific wire
  wrappers explicit. Generate schema bindings from the source schema rather than
  duplicating or hand-maintaining generated representations.
- Do not force unrelated commands into a generic queue, add a second route state
  store, or build a universal order framework just to claim reuse. Prefer typed
  existing primitives without new per-tick dispatch/allocation overhead.

The architect's plan and code review must identify which common primitives each
command calls, any extracted helper and migrated callers, and why any remaining
similar code is actually command-specific. A second copied route editor,
iterator, formation mover, or recovery algorithm fails review even if its tests
pass. Shared helpers must have direct regression coverage, with end-to-end
command coverage proving Convoy uses them and Move/Sentry keep their distinct
completion/patrol semantics. Parameterize common test cases where useful without
hiding command-specific invariants.

On the client, share the destination activation/click-exit lifecycle within the
existing HUD/Stage ownership boundary rather than copying Move's state machine
once for Sentry and again for Convoy. Keep each command's payload/submission
policy explicit; do not add a new global routing registry or state store.

### Authority and cost

Client activation/gesture bookkeeping stays with the existing HUD/Stage owners,
not a new action registry, per-frame world scan, or competing state store.
Describe work per handled input and per selected entity; compare/copy ordered
selection only when selection/activation changes, not on hover-only renders.

For the Convoy extension, document cost per intent, active order/member, and route
advance, including worst-case waypoint handling. Keep loops and route data
bounded, preserve server authority, and justify any new scans, allocations,
serialization, or I/O on the simulation tick path. For material tick-cost changes,
compare p95/p99 tick duration and missed budgets against the same representative
baseline workload, including near-limit groups/routes. A build or unit pass is
not performance evidence. No tick work is needed merely to deselect a client mode.

## Acceptance and regression matrix

Run applicable client scenarios for **each** mode and for both button and shortcut
activation. Test the actual owners and intent payloads, not only a shared helper.

| Case | Required result |
| --- | --- |
| Arm, then release Shift without a click | Mode remains armed; no intent. |
| Plain destination click | One destination; mode deselected; entities remain selected. |
| Hold Shift and complete two clicks | Two ordered destinations, mode still selected, no draft confirmation. |
| Release Shift after those clicks | Only mode deselected; route, selection, and submitted-intent count unchanged. |
| Click a third location after release | Ordinary selection; no additional destination or route replacement. |
| Release Shift during first/later click, including release/repress | Only unfinished destination discarded; mode deselected; earlier route/selection preserved. |
| Missing keyup recovered by eligible world input | Correct chain exit, no stale hit, duplicate intent, or route replacement. |
| Blur, guarded keyup, dual Shift keys, and hover-only render | Same ownership/release rules as Move; no render-dependent or premature exit. |
| Escape, rearm, mode switch, or selection change mid-click | No stale destination or selection fall-through; newer activation remains intact. |
| Arm a mode after an ordinary press | Original select/pan/box gesture completes; no destination. |
| Pan, Shift box, minimap gesture, or outside-canvas release | Existing gesture ownership preserved; no accidental destination. |
| Rebuild equal ordered selection during chain | Chain survives and still exits on genuine Shift release. |
| Resupply and Build with/without Shift | Existing queueing and target/picker dismissal unchanged; no new sticky targeting. |
| Convoy: two rapid Shift destinations while first is pending | One group root, ordered route edits, no independent replacement Convoys. |
| Convoy: append during assembly/travel and reach intermediate leg | No reset/teleport or root completion; members continue to next endpoint. |
| Convoy: invalid/stale/duplicate/out-of-order/over-limit edit | Deterministic atomic rejection or deduplication as applicable; accepted work unchanged. |
| Convoy: member detach/death, reconnect, checkpoint restoration | Existing formation/ownership semantics and accepted remaining route preserved. |
| Shared route/formation implementation | Review traces Convoy to shared editing/advancement and formation primitives, with no copied algorithm; shared regression cases and command-level tests preserve Move finite routes and Sentry ping-pong behavior. |
| Pending, accepted, and rejected destinations | Honest existing feedback and route display; client mode exit never implies server acceptance. |

Add regressions that expose today's Sentry exit failure and Convoy replacement-only
behavior before the fix. Cover queue/HTTP/protocol/engine persistence and lifecycle
paths for Convoy, not just mocked Stage calls. Keep Move's current regression
coverage and negative Resupply/Build checks. Native rendered browser/Pixi,
real keyboard/pointer delivery, live gameplay and cross-surface/end-to-end
acceptance are explicitly deferred to later human user testing. They remain
unverified and are not this run's implementation gates. Any later authorized
live verification belongs in the integration environment, not task worktrees;
never mutate/reset a shared game to obtain evidence.

## Delivery and verification evidence

Deliver reviewable conventional commits on a separate feature branch for a NEW
follow-up PR, preserving the merged history. Use the four-role Tesselate plan;
the Driver does not implement or run worker checks. Two independent non-author
reviews and controller validation of the exact delivered SHA using
`node scripts/validate-destination-chaining.mjs` remain required. Any later code
change needs applicable gates again. Material offline tick-cost evidence is not
waived. Worker-local checks are supporting evidence, not acceptance.

Record component/schema/typecheck/engine results, baseline/candidate performance
scope and limitations, independent verdicts and controller validation honestly.
End state is implementation ready for human user testing, NOT fully verified
gameplay. The deferred rendered/native/live/cross-surface checklist lives in the
[delivery notes](../destination-chaining-delivery.md).
