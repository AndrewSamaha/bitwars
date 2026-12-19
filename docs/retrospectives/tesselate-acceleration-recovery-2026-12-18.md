# Retrospective: repairing the coordinator instead of the run

Dates: 2026-12-18 and 2026-12-19 (times UTC).
Repository: Bitwars, with coordinator work in the Tesselate repository.
Run: `ed80df87-393f-43f7-b279-a1008ae67c55` (launched 2026-12-17 15:27).
Current status: [Development paused](#pause-handoff-2026-12-19). The latest
Movers candidate was rejected and is not ready to merge.
December 18 snapshot: Foundation work approved by round 5 and fully dispositioned.
The run was paused on a person's decision about one further round.
See the [December 19 follow-up](#december-19-follow-up-from-review-admission-to-transport-recovery)
for what happened next.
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

The run now ends not on a defect but on a missing capability. The work is
complete, every gate the coordinator knows how to evaluate is satisfied, and the
only way to obtain the independent review that five findings never received is to
produce another commit — so verifying unchanged code would cost a coding round.
That is recorded below as a design finding rather than a fault.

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
| 18:50 | Five findings dispositioned on a person's instruction. | 22 fixed, 1 accepted; task moved to `revision_required`. |
| 18:54 | Resume. | Asks a person whether to buy another coding round; task is at 5 attempts against a limit of 4. |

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

## Where the run stood on December 18

Task `ecf34205` is `revision_required`, paused on a person's decision, with 23
findings and 23 dispositions. Every gate below the coding budget is closed:
regressions registered with before/after evidence, round 5 passed on the exact
submitted commits, and every finding carries a recorded outcome.

The five findings round 5 never reviewed were dispositioned on a person's
instruction after direct inspection of the delivered tree:

| Finding | Severity | Outcome | Basis |
| --- | --- | --- | --- |
| `5f83474a` | high | fixed | `steer` clamps the redirect to the brake ceiling; `brake_limited_redirect_never_exceeds_the_brake_target` and `engine_and_sim_agree_on_a_misaligned_brake` pin it |
| `9765712d` | medium | fixed | Damping now skips commanded movers via `is_velocity_commanded`; the 20/40-tick ramp is pinned by `RAMP_TICKS` and the sim-parity test |
| `f5ebc143` | low | accepted | Documentation discrepancy only; the delivered tables are the re-derived reserved-cap numbers and `floor_hold_is_reachable_inside_the_final_floor_step` proves the branch the old contract tables cannot express |
| `54ef6180` | medium | fixed | The web stager emits `format_version: 3`, and reload migrates through `Revision::load` |
| `4cea3b5f` | medium | fixed | `tick-cost.md` records p95 0.02013 → 0.04946 ms and p99 0.02033 → 0.05362 ms on a 4,096-entity fixture, zero missed budgets |

Each reason records that the basis is a direct reading of `b0fc6be`, not an
independent review. That distinction is the honest limit of this closure.

## Finding: the completion path cannot re-review an already-reviewed commit

The run cannot now close, and the reason is structural rather than a defect in
the work.

A task in `in_review` reaches a new review round only by first moving to
`revision_required`, which happens only once every finding has a disposition. A
disposition of `fixed` then requires a later round covering revised commits. The
combination means that reviewing an unchanged commit is unexpressible: to obtain
a second opinion on `b0fc6be`, the run must first produce a different commit.
Asking for a narrow review of five specific findings therefore costs a coding
round, a submission, and a review round — for no change to the code under review.

The run has now reached the point where that cost is the only remaining
obstacle. `max_task_retries` is 4 and the task has spent 5 attempts, so the
coordinator asks a person whether to buy another round or leave the foundation
for manual repair. Both answers are defensible; neither is a fix.

This is worth treating as a design question rather than a bug: "re-review this
commit for these findings" is a legitimate request that an operator will make
whenever independent verification is missing on work that is otherwise complete.
The current model has exactly one way to obtain review — a new commit — and no
notion of a scoped re-review.

## Prioritized follow-up

| Priority | Action | Verification needed |
| --- | --- | --- |
| P0 | Allow a deadline extension on an expired run. Expiry must not gate the operation that resolves expiry. | An expired run accepts an attributed extension and then dispatches. |
| P0 | Make every refusal name its object, condition and supported remedy. Six of the symptoms above were one sentence with no object. | An unknown identifier names the identifier and the nearest eligible one. |
| P0 | Require regression evidence to fail on an assertion, not a build error. | A script that fails to compile at the pre-fix commit is reported as inconclusive, not as failing. |
| P0 | Support a scoped re-review of an already-reviewed commit for named findings, without requiring a new commit. | A task whose work is complete but whose findings lack independent verification can obtain that review without spending a coding round. |
| P1 | Make the `fixed` disposition state its basis: independent review, or an operator's inspection. | Every completion summary distinguishes reviewed fixes from inspected ones, so a PR cannot imply more verification than occurred. |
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


## December 19 follow-up: from review admission to transport recovery

**Foundation recovery succeeded.** Scoped round 6 let two independent reviewers
check the five omitted dispositions on the unchanged foundation submission. It
used no coding attempt. Both reviewers reported a pass, but Tesselate initially
admitted neither response. One omitted `findings: []`; the other addressed the
accepted documentation exception in prose but omitted its numbered assessment.
The prompt did not show a complete scoped response, and the controller gave
neither reviewer a cheap way to correct its submission. The bounded correction
loop later admitted both reviews: one by deterministic normalization, the other
with one tool-free call to the original reviewer model. The exception remained
accepted, not fixed.

**Movers exposed the next gap.** In round 1 on `67bb904`, two reviewers submitted
valid rejections. Reviewer 3 returned `passed: true` with three unverified checks.
That contradicted the review contract, but it did not establish a third defect.
The new submission feedback distinguishes a worker finishing from a verdict being
admitted. It lets the original reviewer clarify that its assessment was incomplete
without removing any unverified checks. The other two verdicts stand either way.

**The correction itself needed actionable feedback.** The first clarification
call stopped with `correction_transport_failed`. Its receipt reported exactly
512 output tokens, the configured cap, but saved no provider finish reason.
Truncation was plausible, not confirmed. One of the two correction calls stayed
unused, yet ordinary resume could not retry and status did not offer a usable
recovery path. A cheap repair is only useful if the operator can tell whether
it was admitted, whether another call is safe, and what that call would cost.

The transport fix records the HTTP status and finish reason when available. It
separates confirmed truncation and rate limiting from unclassified failures,
and explicitly labels older exact-cap receipts as **suspected truncation**.
For an eligible stopped attempt, status offers a read-only preview. The attached
Driver can then authorize the one remaining correction call, with a higher cap
for truncation if needed. Tesselate preserves the prior receipt and refuses to
resend a reservation with no receipt. The same candidate, round, reviewer model,
and independent-review requirements remain in force.

**Verified:** isolated fixtures covered confirmed truncation, rate limiting, a
legacy exact-cap receipt, an unsupported provider reply, and restart after a
saved correction receipt without a duplicate call. Rust and TypeScript checks
and the Freehand smoke test passed. A read-only live preview on the saved Movers
candidate confirmed eligibility for call 2, with a proposed cap of 2,048 tokens.
It did not queue a retry, admit a verdict, or resume the run. At that check the
retry code was local and uncommitted, the updated bridge was not installed, and
Movers remained stopped. The pending live step is to install the update and use
the authorized preview/apply flow in Tesselate's
`docs/response-correction-spec.md` ("Recover the Bitwars Movers verdict").

That live step subsequently succeeded. The second clarification call admitted
the original review as incomplete (`passed: false`), retaining all three
unverified checks. The two peer rejections stayed in place. The supervisor
grouped their 12 findings into nine correction groups and dispatched Movers
revision round 2.

## December 19 follow-up: coder retries and review

| Time (UTC) | Event | Outcome |
| --- | --- | --- |
| 13:35-15:35 | First revision attempt on `fw-deepseek-flash-1214` | Hit the two-hour cap; left six modified files and no commit. Some tests failed on the incomplete work. |
| 20:32-22:32 | Authorized replacement on the same model | Read and tested the prior work, saved its diff, and cleared the worktree for baseline checks. Timed out without new implementation edits, a commit, or restoring the patch to the worktree. |
| 23:03-23:22 | Third attempt on `oauth-gpt-6.2-sol` | Received a narrower, regression-first brief and the preserved patch as evidence. Delivered six commits on top of `67bb904`. |
| By 23:44 | Three reviews completed on `53a9345` | All three rejections were admitted. The controller stopped before the supervisor could assess them: `checkpoint packet exceeds 32 KiB; no evidence was truncated`. |

Authorizing a timeout retry starts a fresh model invocation in the same
worktree; it does not extend the old attempt or resume its session. A live
process and a growing log are signs of activity, not implementation progress.
Check early for a reproduced failure, a focused test, or a checkpoint commit.
The third attempt changed both the model and the instructions, so this run
does not isolate which change mattered most.

The coder reported nine red-to-green regression cases, a passing component
validation run on `53a9345`, and a mixed-workload tick benchmark. Those are
worker results, not acceptance. The reviewers found cases the regressions
missed, and one reviewer noted that the benchmark measured `7a4b2ca` before
the later wireless collection change. Final controller validation did not run.
Rendered browser, live gameplay, and live cross-surface behavior remain
unverified.

## Pause handoff (2026-12-19)

| Item | Recorded state |
| --- | --- |
| Base | `d4482855c2ce071f1f53c4bd64b9301fb14b7b89`, which is also Bitwars `main` at the pause. |
| Foundation | `b0fc6be45d76bbc6ce769a39886089745a2058d6`; both scoped round-6 review receipts were admitted. Not merged into `main`. |
| Latest Movers candidate | `53a9345292d77faea38d855764af2fc7085f5048`, retained on local branch `archive/entity-acceleration-paused` and included unchanged in [draft PR #91](https://github.com/AndrewSamaha/bitwars/pull/91). |
| Movers round 2 | `721c4870-13ed-4203-bf16-e7c4f2a222b9`; review receipts `6fd75c22-49d8-467a-b453-bd39283187f4`, `9462e9ce-ac0e-47de-b1fc-0f4f00241020`, and `5f546d51-6540-4e3b-a38c-090ca7ff2074`. All three rejected the candidate; the 16 finding entries include duplicates. |
| Tesselate state | Stopped in Movers review. No running workers, pending approval, next correction round, or final controller validation. Effective run deadline: 2026-12-21 15:27 UTC; review the run clock and budgets before any future resume. |
| Earlier work | `movers-coder-round-2-wip-preserved.diff` remains in the local run directory as evidence, not as an accepted patch. |

The review receipts are the authoritative list of open findings. Among the
highest-priority issues are inherited velocity after switching from Move to
Build, same-tick combat movement after a final Move snap, engine/sim disagreement
on redirected arrival, and reported brake-rate violations. Reviewers also
flagged reverse waypoints, off-axis formation overshoot, wireless collection
steering, duplicate Escort velocity updates, and gaps in the test and
performance evidence. No finding is closed by this handoff.

If development resumes, first reproduce the oversized checkpoint packet in
isolated Tesselate state. Keep the verdicts, finding IDs, dispositions, and
evidence accessible via compact references rather than dropping evidence or
raising the limit by hand. Resume the same run from the three saved reviews
after verifying recovery compatibility; do not spend another review round
merely to rebuild a packet. Use the resulting correction brief to address the
findings, then require fresh independent review and controller validation of
the exact eventual integration commit. The draft PR preserves the unfinished candidate for
handoff only; it is not a submission for merge.
