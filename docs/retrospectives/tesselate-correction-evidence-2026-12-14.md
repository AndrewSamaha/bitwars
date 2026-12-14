# Retrospective: recovered correction run blocked on evidence coverage

Date: 2026-12-14 (all event times UTC).
Repository: Bitwars.
Run: `20acaffd-cb39-4487-8510-c679ed508608`.
Status: Stopped; corrected candidate has two passing reviews, not accepted delivery.
Previous snapshot: [Handoff retry retrospective](tesselate-handoff-retry-2026-12-14.md).

## Assessment

The human-approved checkpoint recovery worked: the same run resumed, acknowledged
the original corrections, dispatched one correction coder, and obtained two
independent passing reviews of the corrected candidate. Both reviewers reported
successful full component validation and explicitly reconciled both original
finding IDs, rather than silently omitting them.

The run stopped again at a different orchestration boundary, before integration.
One registered regression plan covers two findings in two separate groups. The
TypeScript controller executes that combined plan while submitting evidence for
only the first group. Rust admission requires evidence to cover every finding in
the named plan, so it rejects the submission. Its generic error says "invalid,
duplicate, dirty or stale validation evidence" without identifying coverage.

This is not a failed corrected-code validation or a newly detected gameplay
defect. It is a controller/native evidence-contract mismatch. The rejected probe
was an intentionally failing pre-fix regression: all three overlay tests and all
four retirement tests failed against the old candidate. That is useful retained
fail-before output, but it never became accepted coordinator evidence. No
controller post-fix probe or final integration validation followed.

Keep the candidate, reviews, receipts, original findings, budgets and stop intact.
Do not repeat implementation, reset attempts, weaken evidence admission, or call
the feature ready merely because the reviews passed.

## Scope and evidence discipline

This follows the earlier snapshot through recovery and the stop at 12:00:03; it
does not replace the earlier account of round 1. The Driver inspected supported
status, supervision, task and review APIs; worker results and retained tool-output
logs; controller launch/terminal receipts; Git objects and worktree status; and
the installed Tesselate source. No worker tests, benchmark, services or game
operations were run for this retrospective. No workflow mutation, resume,
recovery, publication or merge was performed.

Tesselate is at clean commit `d7a886ee8b9bf7056546b3ba929b867d5a4c9dc1`
(`fix/checkpoint-recovery`); the installed controller matches its source.
Root-cause attribution comes from retained identities plus source tracing, not a
fresh execution of the rejected native request. Reviewer passes are durable
review records, not independent reproduction by the Driver.

## Timeline and cost

| Time | Event | Result |
| --- | --- | --- |
| 01:53:45 | Earlier correction dispatch stops. | Original candidate and findings retained; see previous retrospective. |
| 11:34:46 | Fresh Driver attached after expired credential replacement. | Supported stale detach and explicit attachment; no budget reset. |
| 11:34:53 | Recovery preview created. | Exact 600-second absolute window, ending 11:44:53. |
| 11:36:22 / 11:36:28 | Human approval recorded / recovery applied. | Failed checkpoint superseded; original packet, error and spent attempt retained. |
| 11:37:13 | Human-authorized retry resumes detached controller. | Same run, specification and limits. |
| 11:37:14-11:37:24 | Replacement dispatch assessment. | 9.9s; continue, no new correction or scope. |
| 11:37:25-11:54:37 | Correction coder, round 2. | 17m12s; 44 observed tool calls; three commits. |
| 11:54:41-11:59:00 | Backend re-review. | 4m20s; 15 observed tool calls; pass, both findings assessed. |
| 11:54:41-11:58:58 | Interaction re-review. | 4m17s; 15 observed tool calls; pass, both findings assessed. |
| 11:59:01-11:59:50 | Controller scoped pre-fix probe. | 49.0s; expected exit 1 with seven targeted failures; evidence submission rejected. |
| 11:59:51-12:00:02 | Workflow-failure supervisor. | 10.7s; stop, not readiness or retry authorization. |
| 12:00:03 | Detached launch records failure. | Run stopped; no live worker reported. |

The resumed segment took about 22m50s wall time. Parallel reviews used about
8m37s summed worker time but about 4m20s wall time. The roughly 9h43m gap between
the original stop and resume includes tooling repair and human decisions, not
model execution time. These observations establish neither dollar cost nor a
controlled speed comparison with another run.

## Preserved result and acceptance boundary

Baseline: `2ce70c354fcdcba018a9a0d3766b6ae9a360c2e5`.
Original candidate: `0780e3842770d885683c4ee103dbaa5c231594a1`.
Corrected candidate: `f67934d4e817a3e7d6622b4f9f8a420ee5ebcf42`.
Task: `287a06a4-66d3-41e6-af0c-aa350b140654`.
Review round: `440a323e-2c33-4f1c-9a7c-f334206ee7c6`.

The task checkout is clean at the corrected candidate. Clean integration remains
at baseline. The durable task is `in_review`, attempts 2; the controller lane is
review/round 2. No accepted finding-resolution records exist.

The correction commits are:

- `df00fd378344bb918ca5d080a723cc70a2fe3c2b`: shared Convoy overlay synchronization,
  ambiguous-retirement bookkeeping and regression payload.
- `7986bfb30f522fe93e29bb6021afb565588b1bab`: align the web app's Zod requirement
  and lockfile resolution to already-locked 4.6.6, plus login resolver coverage.
  This is an actual dependency change, not an unchanged-environment recheck; it
  does not prove the earlier typecheck disagreement was harmless noise.
- `f67934d4e817a3e7d6622b4f9f8a420ee5ebcf42`: round-2 delivery documentation and
  retained performance evidence.

| Gate / evidence | Observed result | What remains |
| --- | --- | --- |
| Coder-local full command on final SHA | Reported exit 0: 351 web tests, web typecheck, schema/shared checks, 342 engine passes and 8 ignored. | Author evidence is not controller acceptance. |
| Two independent reviews on final SHA | Both durably passed, no findings or in-scope unverified items. Both report running the full command successfully. | Does not discharge native correction resolutions or final integration validation. |
| Original finding reconciliation | Each reviewer explicitly assesses both original IDs as corrected. | Coordinator resolutions is still empty. |
| Controller scoped pre-fix regression on original SHA | Receipt exit 1; three web assertions and four engine retirement assertions fail as intended. Receipt log hash matches. | Native evidence admission rejected it. |
| Controller scoped post-fix regression | Not reached. | Still required; reviewer execution of matching tests is supporting evidence only. |
| Final integration validation | Not reached; no final validation execution recorded. | Required on the exact delivered SHA. |
| Native-browser/live/cross-surface acceptance | Explicitly deferred to human user testing. | Unverified, not an extra rejection reason or a passed gate. |

Durable passing reviews: `2f4f775e-6577-49c1-a92c-53c3c7a7ac0d` (backend)
and `ff87c9d1-9de0-4f16-ba70-add85bf31aee` (interaction).

## Root cause: plan coverage and group coverage disagree

The original correction action is
`c37bbb8ad1ac912460f47f6a2362e15a0014724af36f353abb0dee9b7a203223`.
It has two singleton groups:

```text
Group A: 0b83e726-088d-4303-b38f-03bc7a1f1365 (Convoy overlays)
Group B: e640a358-73b4-4f55-9d1f-6e404182c588 (ambiguous root retirement)
```

The coder supplied one TESSELATE_REGRESSION manifest for that action:

```text
Plan:    c620eb95bdf4c5e13c937d031d55204ec2ab7073aff1179043941ba368a99e60
Path:    .tesselate-regressions/convoy-overlay-retirement.mjs
Command: node .tesselate-regressions/convoy-overlay-retirement.mjs
Source:  f67934d4e817a3e7d6622b4f9f8a420ee5ebcf42
Payload: f0ea9cbefff365cf852c074419a2a70627fa152886fd24945a97c4c5b2f3594f
Coverage: [A, B]
```

The registered payload hash matches its content. The plan embeds all seven
targeted tests, runs them against source without live services, and is immutable
across before/after use.

At Tesselate commit `d7a886e`, the mismatch is visible in three steps:

1. `omp/tesselate.ts` in `registerRegressionPlans` registers the plan with the
   union of all finding IDs in its correction action. The manifest has no
   per-group selector.
2. `omp/tesselate.ts:1847` resolves corrections one group at a time. Its plan
   selector at `omp/tesselate.ts:1857` accepts a plan whose coverage is a superset
   of the current group. It calls `regressionProbe` with only that group's IDs;
   `omp/tesselate.ts:1840` submits those IDs alongside the combined plan ID.
3. `src/coordination/supervision.rs:1813` admits plan-backed evidence only if it
   contains every ID in the plan. Evidence `[A]` naming plan `[A, B]` fails that
   predicate. The `[B]` iteration would have the same mismatch, but was not reached.

The first-group identity reconstructed from purpose, task, old SHA, revision,
action, `[A]`, and plan ID exactly matches the retained failed probe:

```text
Evidence ID:
probe:1143379824b369947f52051d4b50d465af437addd7912be955d2d17cbdeaafc5
Execution ID: c63058b3-bb7f-421c-90e7-513b15f69899
```

That evidence ID is absent from the native ledger. The only admitted check is
the earlier full-command pre-correction probe on `0780e38`, which exited 0 and
does not demonstrate these newly authored regressions. Thus duplicate evidence
is not the supported diagnosis. The source path rechecks clean HEAD before
submission; the retained time ordering, revision, command and paths are
consistent. Coverage is the concrete failing admission predicate, not evidence
of a dirty checkout.

The two independent reviews had already passed before this probe was attempted.
The final workflow-failure checkpoint
`119ce7a9-1f44-4057-8d36-362e1e4c2cdc` applied stop. Its sparse packet has no
candidate or reviews, so its response could only discuss the generic rejection,
not explain this coverage mismatch. That is a diagnostic limitation, not proof
that the passing reviews disappeared.

## What worked and what the fixtures missed

Recovery preserved the original failure and correction lineage, used the
remaining dispatch assessment attempt, and completed before the approved window
expired. Recovery preview `905bcd95-0b08-45a6-be36-59e25c5c5fe5`
was applied as event `7e41f008-a64b-4061-8ee0-b569f99629ee`; replacement
checkpoint `1a61f72d-660d-41fb-9fb0-ce9527adec50` is applied, and original
checkpoint `ffb8fee6-cb1c-4a1f-9e60-b115309925ce` remains superseded. The dispatch acknowledgment added no scope or new findings. Reviewer
specialties remained complementary, and both checked the two corrections and
full component gate. The fail-before payload exposed the actual original defects
with assertion failures, not just setup or compilation failure.

The passing recovery smoke test did not establish this production-shaped path.
In `omp/tesselate.test.ts:953`, checkpoint-recovery enables neither the
multi-group fixture nor the new-regression fixture. Other cases exercise these
axes separately. The recovery case therefore does not test one action with two
singleton groups, one newly authored union-coverage payload, two fresh reviews,
native before/after admission, both resolutions, and exact-SHA final validation
in combination. The correction-dispatch smoke covers multiple groups without
this newly authored shared plan. Coverage of individual transitions is not
coverage of their composition.

## Authority and performance limits remain relevant

Reviewers report preserved server-owned routes and shared NavigationRoute /
FormationMover use. The retirement fix retains possible external root identities,
not a second authoritative route. This report does not independently certify the
gameplay implementation.

Both reviewers audited the round-2 offline measurements. The retained report uses
baseline `2ce70c3` and implementation `7986bfb`; the final candidate adds only
documentation/evidence after that implementation. Reported pooled timings:

| Workload | Baseline p95 / p99 ms | Candidate p95 / p99 ms | Measured >50 ms misses |
| --- | --- | --- | --- |
| Common one-leg | 1.378 / 1.478 | 1.395 / 1.534 | 0 / 0 |
| Mixed near-limit | 1.429 / 1.956 | 5.082 / 5.570 | 0 / 0 |

The mixed trace is not equal-output work: baseline rejects route appends while
candidate accepts and serializes finite-route transitions. These are offline
CPU/serialization measurements, not full live-tick, Redis or network guarantees.
The report explicitly excludes response-loss outage/churn tails: retained pending
identities add O(g+u) memory, and missing-root scans can be O((g+u)*g), where u is
retired roots awaiting removal acknowledgement. Correctness injection does not
measure latency or bound growth during prolonged failures. Preserve this limit
in any delivery claim; do not equate zero healthy-trace misses with outage safety.

## Prioritized actions and acceptance for follow-up

These are proposed follow-ups, not implementation or recovery authorization.

| Priority | Action / owner | Required evidence |
| --- | --- | --- |
| P0 | Tesselate architect/coder: reconcile plan-execution coverage with per-group resolution. Either admit one full-coverage before/after pair and reuse it only for independently assessed groups, or define genuine group-scoped payloads end to end. | Captured-shape fixture reaches both resolutions and exact-SHA integration validation. Reject unknown IDs, cross-task/candidate plans, omitted coverage, altered payloads and review bypass. Do not simply weaken the native predicate. |
| P0 | Tesselate recovery owner: define checked recovery from this applied workflow-failure stop. | Preserve both coder attempts, round-2 reviews, probe execution/exit/hash, correction IDs, run deadline and limits. Reconcile retained receipt versus absent evidence without blindly rerunning tests, launching another coder, or manufacturing a pass. Obtain explicit human recovery authorization. |
| P1 | Tesselate diagnostics owner: return a specific rejection and useful failure packet. | Distinguish plan coverage, duplicate ID, revision, dirty tree and time errors; show expected/submitted coverage and stage/candidate without secrets or unbounded transcripts. |
| P1 | Tesselate test owner: compose multi-group corrections, shared plans, recovery, fresh reviews and final validation in one fixture. | Exercise replay/crash after terminal receipt but before evidence admission, partial group review, multiple plans, and unchanged attempt accounting; include negative cases. |
| P1 | Driver lifecycle owner: define pre-expiry renewal and explicit expired-session replacement. | Driver credentials have a 12-hour TTL; the controller renewal list excludes Driver. Renewal must not revive revoked/expired credentials or silently steal an attachment. This was a recovery precondition, not this terminal cause. |
| P2 | Game/performance owners: retain outage/churn limits in the handoff and track bounded pending-root behavior. | Do not claim healthy offline timings establish outage tails; additional required verification needs explicit scope and the normal worker/review flow. |

No more agents or new feature plan is justified by this stop. The next work is
contract repair and checked reconciliation in Tesselate, followed by the existing
remaining acceptance gates, not another implementation restart.

## Local evidence locator

These are machine-local supporting records, not portable repository artifacts:

- Run root: `/Users/andrew/Development/.tesselate/omp-runs/20acaffd-cb39-4487-8510-c679ed508608/`.
- Controller receipt: `/Users/andrew/Development/.tesselate/feature-launches/ac3c2f71-860c-4428-b8ee-766087ad739f.json`.
- Pre-fix log under the run root: `probe-regression_before-c63058b3-bb7f-421c-90e7-513b15f69899.log`; its `.receipt.json` records exit 1 and matching log SHA-256 `5f059be13bde7b22f88e64690fb25d5bf8db27dd7c7760887695df85588f1d98`.
- Round-2 worker logs under the run root: `workflow-destination-chaining-coder-round-2-494784c2-f3f0-4212-9eea-9317e0417244.log`, `workflow-destination-chaining-reviewer-0-round-2-70023c93-dc85-45d0-abeb-b768a097136e.log`, and `workflow-destination-chaining-reviewer-1-round-2-bbf747a3-5c18-41bd-9660-27df86512279.log`.
- Candidate Git artifacts: `docs/destination-chaining-delivery.md`, `docs/destination-chaining-performance.md`, and `docs/evidence/destination-chaining/round-2/` at `f67934d`; these are not in the baseline integration checkout.

The previous retrospective and existing dirty documentation were preserved. This
report records the stopped state; it does not authorize retry or accept delivery.
