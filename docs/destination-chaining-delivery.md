# Destination Chaining Follow-Up Delivery

Status: implementation candidate, NOT a fully verified feature. Two independent
non-author reviews and exact-SHA controller validation remain pending. No push,
PR creation, publication or merge performed or authorized. PR #87 is merged;
this work is for a NEW follow-up PR from a separate feature branch based on
main@2ce70c354fcdcba018a9a0d3766b6ae9a360c2e5.

## Implementation Map and Authority

- HUD owns action revision and ordered selection; Stage owns one shared
  activation-pinned destination press for Move/Sentry/Convoy. Only completed
  clicks reach the existing ordered queue. Shift release exits targeting only.
  Resupply, Build and other command dispatch remain separate.
- The queue shares typed group-route reconciliation for Sentry/Convoy, binds
  rapid pending appends to the first command UUID, and keeps pending previews
  distinct from confirmed routes. Convoy never derives CLEAR_THEN_APPEND.
- NavigationRoute owns common construction, validation, bounds, edits and one
  advance per arrival. Its ping-pong clear policy now replaces Sentry's separate
  editor. Convoy remains finite. FormationMover owns assembly/travel, layout and
  offsets; shared checkpoint membership/liveness helpers serve both group adapters; shared target synchronization updates member targets on leg changes.
- Convoy's adapter owns identity, eligibility, membership, dirty transitions,
  lifecycle and checkpoint normalization. Appends validate the exact current
  root/member set before mutation and never reassemble/reassign slots. Final
  arrival alone finishes member actions. One survivor can continue and append;
  creation still requires 2-256 members.
- Server root summaries and owner-filtered deltas/snapshots/reconnect carry route,
  cursor and edit watermark. Redis transactions share the formation-member
  writer. Pure appends write a root summary only. Browser storage retains only
  group-root metadata/current targets, not a full route duplicated per member;
  server hydration restores presentation on reconnect. Failed persistence/publication
  retains dirty work until acknowledgement; detached members' newer rows are
  not rewritten by old roots.
- Legacy destination-only checkpoints normalize to one leg without inventing an
  origin. Present malformed routes are rejected. Position/anchor/phase/cursor
  remain checkpoint-coherent; newer reconnect summaries are presentation, not
  restoration authority. The existing two-second default checkpoint window is
  unchanged; uncheckpointed edits may be lost. No local preview replay executor.

### Architecture Deviation

The advisory proposed importing ConvoyOrderState from intent.proto into
Delta. That creates an actual protobuf import cycle: intent.proto already
imports delta.proto for EventsStreamRecord. ConvoyOrderState and its additive
removal message therefore live beside ConvoySlot and the other order states in
navigation.proto. The protobuf package/type names and existing field tags are
unchanged. ConvoyIntent remains in intent.proto with additive root-reference
tag 3. Additive lifecycle reason STALE_ORDER (14) identifies a disappeared
Convoy/Sentry edit root without conflating it with an invalid/full route or
changed membership; both use the existing command-feedback message channel.
Transport ambiguity reports uncertainty and reconciles, never automatic replay.
TS and Rust bindings are generated from source. Protocol major remains
24 for coordinated deployment; mixed old engines reject appends and downgrade
preservation of new chains is not promised.

## Component Evidence

Initial regressions ran before the fix: Move passed; Sentry failed because
Shift release left targeting selected; Convoy failed because its first Shift
click cleared targeting; rapid Convoy queue clicks failed because click two was
REPLACE_ACTIVE rather than a distinct root-bound APPEND. These failures were
observed, not inferred. Running the new mocked HTTP regressions against an
archived main@2ce70c3 also produces four expected failures: old HTTP rejects
root-bound appends and one-survivor edits, while incorrectly defaulting an unknown
policy or accepting an extraneous edit-root on replacement. Those HTTP cases
pass on the candidate. The same lifecycle/queue regressions pass after the implementation.
Existing Move assertions remain; only stale Sentry/Convoy exception expectations
change to the approved new behavior.

Service-free gate: `node scripts/validate-destination-chaining.mjs`. It prints
HEAD, enforces pnpm 10.15.1, installs frozen dependencies with lifecycle hooks
ignored, regenerates/checks generated bindings including untracked drift,
builds shared, prepares only static content, explicitly invokes selected Vitest
files (no pretest/Redis suite), typechecks web, and runs engine library tests.
Local supporting gate passed on implementation SHA
6e8a252f01182dc4f873f50f41b0b5eae5f98c50: frozen dependency install, generated
TS/Rust consistency including untracked drift, shared build/static content,
20 service-free web test files (347 tests), web typecheck, and engine library
suite (338 passed, 8 explicitly ignored including the offline benchmark).
Controller validation is separate and NOT claimed here. Final delivery adds only
evidence/status documentation; it still requires two independent non-author
reviews and controller validation of its exact SHA.

Additional diagnostics were not hidden: the initial pre-fix lifecycle/queue and
archived-baseline HTTP failures are described above; an early local full gate
failed an existing Move focus assertion after an over-broad contenteditable guard
was attempted. That guard was removed and the existing assertion was preserved.
Early offline harness compile errors (snapshot tick type and unconstrained
collection type) were corrected. Subsequent full gates passed. Direct focused
web/engine reruns also pass; no failing tests are committed. The route-only
Convoy stream regression was observed failing before fixing its condition.

Material offline baseline/candidate timing, raw samples, byte/row costs and
explicit limitations are in [the performance report](destination-chaining-performance.md).
It is not a build substituted for performance evidence or a live full-tick claim.

## Scaling and Cost

Let s be selected entities, N world entities, g Convoy roots, m<=256 members and
w<=256 retained waypoints (including origin).

- Input transitions O(1); capture/compare O(s) only on activation/selection
  changes, not hover/frame renders. Submission O(s), group normalization
  O(s log s). Shared group reconciliation allocates an O(m) membership set to
  avoid O(m) membership searches per cached entity. In-memory group route objects
  are shared across members; browser storage is O(m) group metadata, not O(m*w)
  duplicated routes. No tick work exists merely to exit targeting.
- Creation retains existing O(m*N) entity lookups/layout and O(m log m) sorting,
  O(m) slots/tracking rows, plus two initial route points.
- Append searches O(g), sorts/checks O(m log m + m*N), and shared edit validates
  O(w). One bounded allocation/growth and one root-summary transaction; shared non-mutating route preflight rejects
  full/invalid routes before expensive member lookups; no m
  replacement activations or unchanged member-target writes.
- Movement retains the existing O(m*N) entity-vector lookups, pruning and shared
  mover. Destination lookup O(1). At arrival shared advance validates O(w), at
  most once/order/tick, then O(m) target synchronization. No route clone/scan for
  anchor-only movement. Sentry no longer rewrites member targets every tick.
- Publication checks root bookkeeping O(g), with O(g^2) missing-root detection
  against published/persisted maps (bounded by active roots, existing vector
  representation). Semantic changes serialize O(w+m); periodic checkpoints
  contain accepted routes. The persistence diff on a changed root checks stable
  slots O(m^2) using old slots; this is not per-anchor-tick work. Retained
  published owner IDs/dirty sets are derived bookkeeping, not route authority.
- Event/checkpoint storage grows boundedly. Real Redis/network latency and live
  scheduling are not measured by offline checks. See the [performance report](destination-chaining-performance.md); builds and unit passes are not performance evidence.

## Deferred Human User Testing

Explicitly UNVERIFIED, not gates for this implementation run:

- Real M/P/V and button activation, native capture/bubble/Pixi hits; plain and
  two-click Shift chains, mode highlight exit without entity deselection, and
  third-click ordinary selection.
- First/later release/repress, dual Shift, missed keyup, focus/blur, guarded input,
  hover, Escape/rearm/mode switch, selection changes, outside release, minimap,
  entity hits, pan/boxes; unchanged Resupply/Build behavior.
- Visible pending/confirmed/rejected/stale route feedback, owner-only state,
  reconnect and world-generation changes without stale overlays or preview replay.
- Live Sentry patrol after UI exit; Convoy appends during assembly/travel,
  intermediate advance versus final completion, detach/death, survivor slots,
  opportunistic combat and continuation without browser execution.
- Approved checkpoint/restart observation with retained content, recovery window
  and legacy one-leg data. Never reset a shared game to obtain evidence.
