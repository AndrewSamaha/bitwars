# Retrospective: repaired advisory handoff and blocked correction dispatch

Date: 2026-12-14 (event times in UTC).
Repository: Bitwars.
Run: `20acaffd-cb39-4487-8510-c679ed508608`.
Status: Stopped before correction round 2; this is not an accepted delivery.
Specification: [Destination chaining](../requirements/destination-chaining.md).
Squad: [Architecture adviser, coder, two reviewers](../destination-chaining-squad-plan.md).

## Executive assessment

The advisory handoff repair worked at the previously failing production point.
The supervisor received the advisory summary, returned `continue` in one call,
and dispatched the coder without a retrieval loop. One coder produced a candidate
in about 40 minutes. Two independent reviewers ran concurrently, returned in
about five minutes, and reported two concrete defects requiring correction.

The run then hit a different orchestration defect: the correction-dispatch
checkpoint supplied unresolved finding IDs that its proposal validator did not
consider in scope. The supervisor repeated the two original findings, without
duplicating them or inventing new IDs, and the coordinator rejected the proposal
with `finding outside checkpoint scope or grouped twice`.

The result is preserved implementation work, useful review findings, and no
accepted candidate. This is a successful repair of the initial handoff, not a
successful end-to-end feature delivery. We should repair the correction contract
rather than restart the architecture, add agents, waive the findings, or treat a
passing component suite as completion.

## Evidence and current disposition

- Baseline: `2ce70c354fcdcba018a9a0d3766b6ae9a360c2e5`, merged PR #87.
- Candidate: `0780e3842770d885683c4ee103dbaa5c231594a1`.
- Task: `287a06a4-66d3-41e6-af0c-aa350b140654`.
- Preserved candidate: eight commits in its Tesselate task checkout. The clean
  integration worktree remains at the baseline; the candidate was not integrated.
- Both reviewer processes completed normally but returned `passed: false`.
  Process success is not review acceptance.
- The lane is marked revision/round 2, but no round-2 coder invocation occurred.
- Final integration validation, passing independent reviews, publication, and
  user acceptance have not occurred. Native/browser/live/cross-surface acceptance
  remains explicitly deferred to the human, not an extra rejection reason.

Evidence was read from run status/records, frozen supervisor request packets and
responses, reviewer result logs, candidate Git objects, and the controller probe
log/receipt. No tests, benchmark, services, or game operations were executed for
this retrospective. Reviewer findings are reported as such, not independently
reproduced or dispositioned by the Driver. No run was resumed or changed.

The inspected Tesselate source is `32486d6` plus the uncommitted
`fix/advisory-handoff` changes installed for this retry. Those changes include
prerequisite summaries, bounded retrieval carry-forward, and no-progress checks;
the later finding-scope problem was not repaired as part of that patch.

## Timeline and cost

All times below are UTC on 2026-12-14. Durations come from terminal receipts;
rounding and small controller gaps explain differences between their sum and
wall time.

| Time | Event | Duration / outcome |
| --- | --- | --- |
| 01:01:23 | Run created from synced main. | New unpublished integration branch. |
| 01:01:24-01:06:03 | Architecture adviser. | 4m39s; 13 observed tool calls; 29,430-byte artifact and compact summary. |
| 01:06:05-01:06:15 | Initial before-implementation checkpoint. | 10.5s; one call, `continue`, no retrieval loop. |
| 01:06:16-01:46:34 | Coder round 1. | 40m19s; 95 observed tool calls; eight commits captured. |
| 01:46:37-01:51:35 | Backend reviewer. | 4m58s; 16 observed tool calls; one medium finding plus a validation discrepancy. |
| 01:46:37-01:51:30 | Interaction reviewer. | 4m52s; 17 observed tool calls; one medium finding. |
| 01:51:36-01:52:08 | Reviews-complete checkpoint. | 32.3s; valid `correct` decision applied for both findings. |
| 01:52:09-01:53:18 | Controller pre-correction probe. | 68.6s; exact-candidate component command exits 0. |
| 01:53:18-01:53:44 | Round-2 dispatch checkpoint. | 26.0s; proposal rejected for finding scope. |
| About 01:53:45 | Run stops. | About 52m22s elapsed; no correction worker launched. |

Review consumed about 9m50s of summed worker time but only 4m58s on the critical
path because both reviewers overlapped. That is materially less review wall time
than the earlier serial Move run, but these are different workloads: this is not
a controlled speed or quality comparison, and no review of corrected work exists.

The candidate spans 50 files, with 10,432 added and 487 removed lines. About 7,202
added lines are the two raw benchmark CSVs, so the total is not a code-size metric.
The offline measurements and detailed report are supporting evidence, not live
full-tick or Redis/network performance acceptance.

## What the coder delivered

The captured candidate includes shared Move/Sentry/Convoy targeting, authoritative
finite Convoy routes, root-bound queue/API/schema updates, checkpoint and
owner-publication paths, component regressions, a checked-in validation command,
and offline baseline/candidate measurements. It also updates delivery notes to a
new follow-up PR and retains the deferred human-testing checklist.

The coder documented an architectural adjustment: Convoy order state lives in
navigation.proto rather than importing it from intent.proto into deltas, avoiding
an existing protobuf import cycle while retaining package/type names and tags.
The backend reviewer reported that Convoy uses the shared NavigationRoute and
FormationMover primitives; no duplicated route/movement algorithm was reported.

These are implementation and reviewer observations, not acceptance of the whole
specification. The current code still has the two unresolved findings below.

## Review found defects the component suite missed

### Stale Convoy presentation after route updates

Finding: `0b83e726-088d-4303-b38f-03bc7a1f1365`.
Reviewer severity: medium.
Candidate location: `apps/web/src/features/gamestate/components/GameStateStreamBridge.tsx:346`.

The reviewer traced a route-only Convoy update into `syncMoveOverlays`, whose
update/removal branches still handle Escort, Move, and Sentry but not Convoy.
The queue can advance to the next leg while the entity presentation retains the
previous target. Snapshot hydration and root removal have the same gap.

The supplied regression asserted stream dispatch using empty member slots and a
mocked queue. It did not check actual entity overlay identity or target values.
The requested correction adds Convoy to the existing synchronization paths and
stateful hydration/advance/removal tests, including preservation of newer orders.

**Lesson:** A component test that proves a handler ran does not prove the player
state changed correctly. Keep service-free tests, but exercise real member state
at the queue-to-presentation boundary. This does not require the deferred live
user-testing phase to identify the missing synchronization.

### Retired roots can survive ambiguously successful writes

Finding: `e640a358-73b4-4f55-9d1f-6e404182c588`.
Reviewer severity: medium.
Candidate location: `services/rts-engine/src/engine/convoy.rs:76`.

The reviewer reported that removal detection remembers acknowledged persisted or
published roots, not all roots for which a write may have succeeded. If a write
commits but its response is lost, then the Convoy completes or is replaced before
retry, live/dirty tracking can disappear without generating a later root deletion
or owner removal event. Stale reconnect/publication state can remain.

The existing retry test repeated changes while the root was still live. It did
not cover retirement between an uncertain outcome and its retry. The requested
correction retains attempted-root/owner cleanup bookkeeping with separate
persistence and publication acknowledgement, cleared only after cleanup succeeds.

**Lesson:** Retry tests must include lifecycle transitions between attempt and
acknowledgement. A lost response is not the same as a write that never happened.

## Validation was mixed, not simply failed

| Evidence | Candidate | Result and limit |
| --- | --- | --- |
| Retained coder-local receipt | `6e8a252f01182dc4f873f50f41b0b5eae5f98c50` | Exit 0; supporting evidence on the implementation SHA before final documentation commit. |
| Interaction reviewer's report | Final `0780e38` | Exit 0: 347 web tests across 20 files, typecheck, schema/shared checks, and 338 engine library tests; 8 ignored. |
| Backend reviewer's report | Final `0780e38` | Exit 2 at LoginForm web typecheck, reporting incompatible Zod minor literal types (`1` versus `6`); engine checks not reached in that invocation. |
| Controller pre-correction probe | Exact final `0780e38` | Exit 0; receipt and log confirm component gate completed, including 338 engine passes and 8 ignored. |
| Final integration validation | None | Not reached; candidate lacks passing reviews and remains outside integration. |

The cause of the contradictory typecheck results was not isolated. Do not call it
a proved feature regression, a proved pre-existing bug, or harmless noise. A
follow-up should compare Node/pnpm/compiler versions, resolved dependency paths,
generated artifacts, and clean-checkout behavior before changing dependencies.

The controller probe is named `regression_before` but currently runs the full
validation command. Its pass neither resolves either finding nor demonstrates
fail-before evidence for those defects. New scoped regressions were requested,
but the correction worker never ran to author them.

The next checkpoint still receives `validation: {passed: false}`, plus a reference
to the successful probe, without an inline outcome summary. That boolean means
final validation is not passed, not that every check failed. Its supervisor
repeats the earlier failure narrative and does not reconcile the successful probe.
We need stage/candidate-specific `not_run`, `passed`, and `failed` evidence, not a
single boolean that hides the distinction between a probe and final acceptance.

Separately, the advisory-handoff tooling gate completed successfully: 129 Rust
unit tests, 13 integration tests, the helper checks, 54 workflow smoke cases, and
command/status/provisioning checks. The added stock-Freehand large-artifact case
also passed separately. This establishes that gate's observed result, not that
every valid real-model correction response is supported.

## Terminal cause: correction packet and proposal policy disagree

The reviews-complete checkpoint
`9fde25f9-8260-461e-85d8-e6069087d0bc` correctly applied a correction action for
the two reviewer findings. The controller then marked round 1 for revision,
advanced to round 2, cleared `lane.round_id`, and opened another
before-implementation checkpoint, `ffb8fee6-cb1c-4a1f-9e60-b115309925ce`.

That new packet contained:

```text
unresolved_groups: the two original finding IDs and applied correction action
reviews: []
evidence_refs: advisory artifact ID and controller probe ID
```

The supervisor returned `correct` and grouped each original finding exactly once.
There are no duplicate IDs in its response. However, the proposal validator in
Tesselate's `src/coordination/supervision.rs` requires each grouped finding to
appear in `packet.reviews[*].findings`. Neither ID can satisfy that check when
`reviews` is empty. The grouped evidence references would also need to be in the
packet's reference list, where those finding IDs are absent.

The rejection preserved safety, but the packet offered unresolved work that the
validator did not authorize the supervisor to reference in this way. This is a
controller/prompt/policy contract mismatch, not evidence that the model invented
new defects. The existing approved correction action was already available; the
second checkpoint introduced another opportunity to re-decide the same work.

The smoke fixture explains an important coverage gap. Its fake supervisor derives
findings only from `packet.evidence.reviews`, ignoring `unresolved_groups`. At a
revision checkpoint with empty reviews it returns `continue`, so it never tests
the real response seen here: re-emitting the supplied unresolved groups in a
`correct` proposal. Passing correction smoke cases therefore did not cover this
particular valid-looking model behavior and its scope conflict.

## Prioritized follow-up

These are proposed actions, not fixes or authorization to resume the run.

| Priority | Action | Verification needed |
| --- | --- | --- |
| P0 | Make correction dispatch consume the already applied correction action, or explicitly scope any necessary new checkpoint to the original findings and references. Clarify which decisions are legal at that transition. | Replay the captured round-2 packet/response in a deterministic fixture, plus a stock-interface workflow through rejection, correction dispatch, fresh reviews, and final validation. Unknown/cross-task IDs, duplicate groups, candidate mismatch, and budget resets must remain rejected. |
| P1 | Represent check evidence by stage, candidate, command, and outcome; include relevant probe outcomes in the decision packet. | A successful pre-correction probe is visible without being mistaken for final integration acceptance; a failed reviewer invocation remains visible too. |
| P1 | Correct the two reviewer findings through the existing coder/review flow after supported recovery is agreed. | Stateful overlay and ambiguous-write/retirement regressions fail before and pass after; both independent reviewers explicitly reconcile the original IDs on a new candidate. |
| P1 | Diagnose the Zod typecheck disagreement without speculative dependency changes. | Comparable clean-checkout evidence identifies the environment difference or demonstrates reproducibility on baseline and candidate. |
| P2 | Extend workflow fixtures to vary valid supervisor choices rather than always returning the easiest continuation at revision dispatch. | The same scoped unresolved work can progress under all documented legal responses, with no manufactured pass. |

## What we should keep

Keep the compact advisory summary, one end-to-end coder, parallel complementary
reviews, recorded raw performance evidence, explicit user-testing deferral, and
strict independent-review/final-validation gates. Review produced distinct,
actionable defects within about five minutes of wall time; adding more agents or
reopening product planning is not supported by this run's evidence.

The next improvement is consistency between the coordinator's state transitions
and the packets it asks a model to interpret. Do not turn another orchestration
failure into a reason to discard the candidate, refresh budgets, weaken finding
scope checks, or claim the feature ready for user testing.
