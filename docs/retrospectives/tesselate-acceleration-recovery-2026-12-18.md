# Retrospective: repairing the coordinator instead of the run

Date: 2026-12-18 (times UTC).
Repository: Bitwars, with coordinator work in the Tesselate repository.
Run: `ed80df87-393f-43f7-b279-a1008ae67c55` (launched 2026-12-17 15:27).
Status: Foundation work approved by round 5 but not yet dispositioned. The run is
active, paused on a review-record requirement, with a decision owed to a person.
Specification: [Entity acceleration and braking](../requirements/entity-acceleration.md).
Squad: [Entity acceleration squad](../requirements/entity-acceleration-squad.md).
Predecessor: [Launch failures](tesselate-acceleration-launch-2026-12-17.md).

## Executive assessment

This session set out to unblock one run and instead produced fifteen coordinator
commits, six of which fixed defects discovered only by trying to use the
coordinator. The run advanced further than it had all day: the regression gate
that had blocked it since the previous evening cleared with real before/after
evidence, the reviewers passed the exact submitted commits, and the run reached
task disposition for the first time. It then stopped on a requirement that a
person must decide, not a defect.

The headline is not that the defects were hard. It is that every one of them was
invisible from the outside: each surfaced as a short sentence with no object,
no cause, and no remedy, so the only way forward was to read the source of the
tool while using it. A run that needs its operator to read the coordinator's
source is not a run in progress; it is a debugging session with extra steps.

Two of the fixes came from a specification written the same morning, before any
of this happened. That is the strongest evidence in this document that the
specification was aimed at the right target: the orphaned reservation and the
transcribed identifier both occurred again, unprompted, and both were absorbed
by code that already existed.

## What the run achieved

| Fact | Value |
| --- | --- |
| Submitted commits reviewed | `a6c8a2d`, `c3c00f2`, `5d38f58`, `cc2f659`, `d5541c2`, `b0fc6be` |
| Round 5 reviews | Two, both passed, 18 resolved-finding citations across them, no unverified items |
| Regression evidence | `2963964` exit 1, `b0fc6be` exit 0, registered against the open correction |
| Attempts | 46 total: 33 succeeded, 6 failed, 4 interrupted, 3 timed out |
| Checkpoints | 19 total: 8 applied, 10 superseded, 1 failed |
| Findings on the task | 23, of which 18 carry a disposition |

## Timeline

All times UTC on 2026-12-18. The run's own clock expired at 15:27 while the
coordinator was being repaired.

| Time | Event | Outcome |
| --- | --- | --- |
| 15:27 | Run deadline reached. | Every recovery operation refused with `run is not active`. |
| 15:29 | Diagnosis by reading state. | One reserved attempt with no delivery and an empty session directory. |
| 15:41 | 72-hour extension applied. | Person-approved manual failover edit; recorded as event 7864. |
| 15:43 | Orphan attempt reconciled. | Closed as a pre-launch reservation, receipt retained. |
| 16:12 | Review rounds raised 5 → 7. | Attributed policy event with human source. |
| 16:20 | Round 6 dispatch. | Footer coder reserved, then failed its own delivery. |
| 16:23 | Resume reconciled the fresh attempt. | Coordinator closed an attempt the driver was about to dispatch. |
| 16:36 | Per-label attempts raised 2 → 4. | Two attempts spent on an unsatisfiable footer request. |
| 16:40 | Footer coder succeeded. | Two footers returned; first successful footer round. |
| 17:02 | Regressions registered. | Cross-revision lookup fixed; before/after evidence recorded. |
| 17:08 | Attribution fixed. | Footers registered against the blocked correction; ten resolutions recorded. |
| 17:08 | Task disposition attempted. | Refused within seconds: five findings lack a supervisor disposition. |

## What was wrong with the coordinator

Each item is a commit in the Tesselate repository, with the symptom as the
operator saw it.

| Symptom | Cause | Fix |
| --- | --- | --- |
| `run is not active` on every recovery, including the operation that extends the deadline | Deadline extension is gated behind the same active-run check as dispatch | Not fixed; recorded as the first P0 below |
| A reserved attempt with no process looked identical to a live one | Reservations never advanced to running, and nothing settled them from evidence | `reconcile_attempt` with receipt, failed-spawn and pre-launch cases |
| Resume killed the attempt it was about to dispatch | An unreceipted reservation was closed without considering that reservation precedes launch | An attempt inside its deadline is never closed without a receipt |
| `historical action intent cannot dispatch a later task/review round` after a footer was written | The correction predated an amendment, and registration required the current revision | Resolve a correction by ID across revisions, and name it when unknown |
| Footer offered for twelve files, most of which already existed at the candidate | The nudge listed every committed test | Offer only files new relative to the correction candidate |
| Footers filed against a correction whose findings were already resolved | Registration fell back to the first open correction | Attribute to the correction the controller is asking about |
| A review body silently shortened at the packet boundary | A deterministic truncation fallback | Store whole or refuse; reference by artifact |
| A correction written before an amendment could not receive its regression | Registration looked the correction up only at the current revision | Resolve by ID across revisions |
| `needs-driver` for a run with nothing running | No process meant "driver owes a decision" | `idle` with its own remedy |
| A reviewer told to copy a UUID byte-for-byte | Identity transcription in the prompt | Cite a short ref; the controller resolves it |

## What this cost, and who paid it

Fifteen coordinator commits to move a few hundred lines of movement code through
review. Ten were written this session and seven of those ten fixed defects in the
coordinator rather than in the run. Two were mine, introduced the same day while
fixing the others: closing a live reservation, and shipping a bridge that was not
rebuilt because `include_str!` had cached the old file.

The operator's cost is harder to see in a commit log. Each symptom above
arrived as one short sentence. Diagnosing one meant reading SQLite rows,
`record.json`, the projection, the delivery manifest, and the Rust arm that
raised it. Six times over, that is not a workflow; it is a debugging session.
The specification written this morning exists because of exactly this, and this
session is the evidence for its two success measures: no manual state edits in
any acceptance scenario, and one command that explains any run.

## Honest assessment of the evidence

Round 5's two reviewers passed the exact submitted commits, so the review record is
honest. The regression evidence is weaker than its gate suggests. Of the four
scripts, only `acceleration-contract-cap-and-damping-scope` failed on an
assertion at `2963964`. `acceleration-foundation-corrections` and
`acceleration-brake-law` failed there because they could not compile against the
old signature (`argument #5 of type f32 is missing`), and
`acceleration-reconciliation` passed at both commits, so it distinguishes
nothing.

A compile break proves an API changed; it does not prove a behaviour was wrong.
The gate accepted it because the gate checks exit status. This is worth fixing
before the next feature, because a passing gate that rests on a build failure is
worse than a failing one.

## Where the run stands

Task `ecf34205` is `in_review` at round 5 with 23 findings and 18 dispositions.
The five without a disposition are all from round 2:

| Finding | Severity | Claim |
| --- | --- | --- |
| `5f83474a` | high | 10° misaligned braking arrives at 137.08 u/s |
| `9765712d` | medium | Damping precedes the controller, so the ramp starts from a damped value |
| `f5ebc143` | low | Approach-tick tables differ from the test contract |
| `54ef6180` | medium | Live reload publishes definitions lacking `acceleration` |
| `4cea3b5f` | medium | Per-tick whole-array damping pass without a tick-cost comparison |

Clearing the gate requires a supervisor disposition for each. That is an
authority decision, not a fix, and it was deliberately left to a person.

## Prioritized follow-up

| Priority | Action | Verification needed |
| --- | --- | --- |
| P0 | Allow a deadline extension on an expired run. Expiry must not gate the operation that resolves expiry. | An expired run accepts an attributed extension and then dispatches. |
| P0 | Make every refusal name its object, condition and supported remedy. Six of the symptoms above were one sentence with no object. | An unknown identifier names the identifier and the nearest eligible one. |
| P0 | Require regression evidence to fail on an assertion, not a build error. | A script that fails to compile at the pre-fix commit is reported as inconclusive, not as failing. |
| P1 | Attribute the ten superseded checkpoints: record why each was superseded by whom, so adoption does not require reading the projection. | A checkpoint list shows one attributable reason per supersession. |
| P1 | Record the five undispositioned findings with an explicit outcome rather than leaving them silent. | Task disposition cannot succeed while any finding has no recorded outcome. |
| P1 | Rebuild the bridge when its embedded source changes, or make installation refuse a stale build. | Installing after editing `omp/tesselate.ts` without a rebuild never ships the old file. |
| P2 | Give the status command the same block the API returns, including live workers and the blocked object. | Terminal status answers the five questions without a second command. |

## Open questions

1. Should a review round that resolves every finding also inherit dispositions
   for findings from rounds it superseded, or should each round's record stand
   as written?
2. Is the run's 24-hour budget appropriate for a foundation slice with five
   review rounds, or should the budget scale with the graph?
3. When a gate can be satisfied by any non-zero exit, is that a gate or a
   formality? This document argues it is a formality, and that the evidence
   rules should say so explicitly.
