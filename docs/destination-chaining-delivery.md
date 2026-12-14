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
Controller validation is separate and NOT claimed here. That initial delivery
stage added only evidence/status documentation. The round 2 code corrections
below supersede it and require fresh independent non-author reviews and
controller validation of the exact delivered SHA.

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

## Round 2 Review Corrections (2026-12-14)

Correction action `c37bbb8ad1ac912460f47f6a2362e15a0014724af36f353abb0dee9b7a203223`
addresses both supplied implementation findings. The corrected implementation
commits are `df00fd3` (overlays/retirement) and `7986bfb` (locked Zod alignment).
These are worker-local corrections, not passing independent review or controller
acceptance. Both non-author reviews and controller validation must run on the
final delivered SHA; no new review pass is claimed here.

- **Overlay finding:** the existing shared bridge synchronizer now includes
  Convoy for snapshot hydration, intermediate route-only deltas and root removal.
  It continues reading the real queue's root-matched reconciliation state, so an
  old removal cannot clear a newer replacement's overlay. Three stateful bridge
  regressions use real member slots/offsets and the actual queue, checking entity
  identity, root intent identity, current targets and matching-root retirement.
- **Retirement finding:** persistence planning retains attempted root identities
  before I/O; publication planning retains root/owner identities before delivery.
  Creation/restoration also conservatively retain publication identity because
  snapshots/reconnect may expose a root before its first delta. These small
  derived maps survive root completion/replacement and lost responses, and are
  cleared only by the corresponding successful removal acknowledgement. They
  hold no second route authority. Successful root snapshots still serve the
  existing member-target diff; persistence and publication ACKs stay separate.
- Four service-free response-loss tests execute the actual packed Redis
  transaction in memory and the real delta planner: persistence or publication
  commits but loses its first reply, then completion or replacement retires the
  root before retry. Removal replies can also be lost. Both removal channels
  remain retryable independently, and detached members' newer rows and
  replacement roots remain untouched. No live Redis is used.
- The self-contained immutable regression is
  `.tesselate-regressions/convoy-overlay-retirement.mjs` (SHA-256
  `f0ea9cbefff365cf852c074419a2a70627fa152886fd24945a97c4c5b2f3594f`).
  It embeds its tests and uses only pre-correction production seams. Running
  `node .tesselate-regressions/convoy-overlay-retirement.mjs` on an archive of
  reviewed source `0780e3842770d885683c4ee103dbaa5c231594a1` exits 1 with
  three overlay failures and four missing-removal failures; the corrected code
  passes those tests. The archive is not another worker's worktree. Scratch
  engine sources and a temporary web test are removed afterward; tracked source
  is not patched by this regression.
- **Frozen-install typecheck diagnosis:** app Zod 4.1.5 and the form resolver's
  hoisted Zod 4.6.6 have incompatible literal `_zod.version.minor` types (1 vs 6).
  Aligning the app to already-locked 4.6.6 removes the duplicate version. Only
  that direct dependency and its generated lock resolution change; there is no
  override, hoisting-policy change, type assertion, typecheck exclusion or schema
  fixture change. A form-resolver regression retains valid/invalid login behavior.
  The original frozen install succeeded but web typecheck failed with TS2769;
  after alignment frozen install and unchanged web typechecking succeed. The
  earlier checkout's supporting pass did not reproduce from the clean frozen
  setup until this correction. An additional explicit service-free run of
  `balance.test.ts`, `balanceAxis.test.ts`, `contentReloadStatus.test.ts` and
  `spawnConfig.test.ts` passes all 37 existing schema-consumer tests.

The full gate keeps the same pinned entry command and all earlier required
files/assertions. It adds the overlay/resolver component tests; the engine
library suite picks up the four retirement cases. A local full run after the
corrections passed frozen dependency setup, schema drift checks, shared build,
static preload generation, 22 selected web files (351 tests), web typecheck,
and 342 engine library tests with 8 explicitly ignored. A final committed-SHA
rerun is reported with the worker handoff, not substituted for controller
validation. Early fixture compilation/RESP-reader errors and a test-only error
assertion type error were corrected before delivery; no failing tests are left
committed. The pinned toolchain has no rustfmt component; formatting the new
Rust test used the installed stable rustfmt instead. No app/server/engine/Redis
service, secret provisioning, native browser or live game was used.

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
- Publication/persistence checks root bookkeeping O(g+u), with O((g+u)*g)
  missing-root detection against the existing live-order vector; u is retired
  attempted roots awaiting that channel's removal ACK. Healthy u=0 preserves
  the prior O(g^2) scan. The correction adds O(1) expected hash probes per changed
  root, plus one identity allocation per first persistence attempt and root/owner
  allocation per first possible publication, not per anchor tick. Additional
  memory is O(g+u) identities/owners, never routes/slots. During an outage u can
  grow with retired attempts; it cannot safely be evicted before ACK, and retries
  add O(u) idempotent root deletions/removals, never detached-member writes.
  Semantic changes still serialize O(w+m); periodic checkpoints contain accepted
  routes. The persistence diff on a changed root checks stable slots O(m^2) using
  old slots; this is not per-anchor-tick work. These are derived bookkeeping,
  not route authority. Fresh same-workload performance evidence supplements the
  original comparison in the linked report; response-loss outage tails and real
  Redis/network latency remain unmeasured.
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
