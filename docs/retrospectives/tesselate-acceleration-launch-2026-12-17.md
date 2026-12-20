# Retrospective: acceleration spec intake and launch failures

Date: 2026-12-17 (times UTC).
Repository: Bitwars.
Run: `ed80df87-393f-43f7-b279-a1008ae67c55` (launched 15:27).
Status: Foundation corrected five times; round 5 later passed. This is a working
retrospective, not a delivery assessment.
Continuation: [Coordinator recovery](tesselate-acceleration-recovery-2026-12-18.md)
records what happened when the coordinator was repaired and the run resumed.
Specification: [Entity acceleration and braking](../requirements/entity-acceleration.md).
Squad: [Entity acceleration squad](../requirements/entity-acceleration-squad.md).

## Executive assessment

The specification and squad were agreed and committed, then six start attempts
failed before one succeeded. All six failures were intake or orchestration
defects, not implementation defects: a request field had the wrong type, a goal
exceeded a hard limit, the base branch violated a repository guard, and a stale
intent file made every subsequent start fail with a misleading message. None of
them was caused by the model or by the work being hard.

Two of the six failures are worth fixing in tooling because they cost wall time
and produced misleading errors. Two are documented policy that the operator must
know before starting. The remaining two were consequences of the first.

The underlying lesson is that Tesselate's start path validates several request
fields and repository guards in sequence, and a failure leaves durable state
behind. Retrying with a corrected request does not clear that state. The operator
needs one documented recovery step, and there is not one.

## Timeline

All times are UTC on 2026-12-17. Durations are from launch receipts.

| Time | Event | Outcome |
| --- | --- | --- |
| 13:12 | All Tesselate credentials expire. | Supervisor, Driver, coder, and reviewer tokens lapsed together. |
| 15:20 | `feature status` reports `unauthenticated session`. | Confirmed by the stored credential expiring at 13:12. |
| 15:21 | `install freehand` rerun. | Supervisor recovered locally; Driver reissued; no run history changed. |
| 15:21:50 | Launch `a469ed76`. | Failed: `Expected nonempty acceptance_criteria.` |
| 15:22:18 | Launch `1d0c466b` with criteria as text. | Failed: nine unrelated unfinished runs named; requires human independent-work attestation. |
| 15:22:53 | Launch `4f272ac3` with `independent_work: true`, base `feat/entity-acceleration`. | Failed: `Bitwars integration must be based on local main.` |
| 15:24:10 | Launch `66e19d9a` with base `main`, 43 KB spec embedded in the goal. | Failed: `invalid request: invalid or oversized goal`. |
| 15:25:38 | Launch `8689577e` with a 2.4 KB goal pointing at the committed spec. | Failed: `An interrupted setup exists; use feature resume.` |
| 15:27:05 | Stale intent file moved to `omp-runs/intents-archive/`. | The oversized goal was preserved as evidence, not deleted. |
| 15:27:27 | Launch `f90ac68d` links run `ed80df87`. | Phase `coding`; eight-node graph registered; adviser dispatched. |

## Failures and causes

### 1. `acceptance_criteria` must be a string

The first request passed a JSON array. The bridge reads
`string(request.acceptance_criteria, "acceptance_criteria")`, so the array failed
validation. The error text says "nonempty", which suggests an empty-list problem
rather than a type problem, so it misdirects.

This is a documentation gap. The skill and the workflow document both show
`acceptance_criteria` without stating its type, and a list is the natural shape
for a set of criteria.

**Follow-up:** state the string type in both documents, or accept a list and join
it. The error message should distinguish missing, empty, and wrong-type.

### 2. A 4,000-character goal cap is not documented at the point of use

`validate_spec` bounds the goal at 4,000 characters. The specification document
is about 43 KB, so embedding it fails. The failure arrives from a nested
supervisor subprocess as `invalid or oversized goal`, with no size stated and no
hint that the spec should be referenced rather than inlined.

**Follow-up:** report the limit and the actual length in the error. Document that
long specifications belong in a committed file that workers read, not in the goal.

### 3. Repository guard requires local `main`, and the docs were not on it

Tesselate refuses any Bitwars base other than local `main` exactly equal to its
upstream. That conflicts with the workflow rule that work is based on synced
`main` and integrated into a separate feature branch, because a spec commit
cannot sit on `main` without a push.

The resolution was to base on `main`, publish to `feat/entity-acceleration`, and
reference the spec by commit from a feature branch that shares the object
database. Task checkouts are git worktrees, so `git show <sha>:path` works.

This is a real tension, not just a documentation gap: the operator must decide
whether to commit docs to `main` through a PR first, or reference them by commit.
**Follow-up:** document the reference-by-commit pattern explicitly.

### 4. A failed launch leaves a durable intent that poisons every later start

This is the most damaging defect. The oversized-goal launch wrote a pending
intent file before failing validation downstream. `startFeature` checks for a
pending intent first and refuses with "An interrupted setup exists; use feature
resume." `feature resume` re-reads the same intent and fails on the same
oversized goal. There is no supported way to discard a setup that never created a
run, so the operator is stuck unless they find and move the file by hand.

The intent path is `omp-runs/intents/<sha256(repo path)>.json`. Moving it aside
allowed the next start to succeed.

**Follow-up, highest priority:** a start that fails validation should not leave an
intent, or resume should discard an intent whose spec cannot pass validation and
report that it did so. An operator-facing `feature abandon-setup` is the smaller
change. Deleting state by hand is not an acceptable documented recovery.

### 5. Credential expiry is silent until the next command

All credentials expired at 13:12. `feature status` reported `unauthenticated
session`, which does not say that recovery exists or how to invoke it. Recovery
required reading `omp_install.rs` to discover that `install freehand` renews a
lapsed supervisor from the existing token.

`freehand status` did report `Access token: expired (refreshed automatically)`,
which is about the model provider, not Tesselate, and would not lead an operator
to the fix.

**Follow-up:** have `feature status` name the recovery command when the supervisor
credential has lapsed, and document the 12-hour driver and worker lifetime
alongside the 72-hour driver-session rule.

### 6. The independent-work guard names nine runs without guidance

The guard is correct and the safety property matters: it prevents a new intake
from silently replenishing the budgets of an existing run. Its error lists nine
run IDs across unrelated work and says a human must attest independence, but does
not say how. The mechanism is the `independent_work: true` request field.

**Follow-up:** name the field in the error, and show each run's goal so the
operator can confirm the runs really are unrelated.

### 7. Operator branch hygiene nearly orphaned the referenced spec

While recording this retrospective, a commit intended for the docs branch landed
on local `main`, because the branch switch aborted on uncommitted files and the
commit ran anyway. Restoring `main` to upstream then force-moved the docs branch,
which briefly orphaned `71f577a`, the commit the run's goal references.

The commit objects survived, and the docs branch was rebuilt from `71f577a` with
the retrospective cherry-picked on top. Local `main` is back at `d448285` with
zero divergence from origin, and the run's own worktrees were never affected
because the run integrates on its own `tesselate/<run-id>` branch.

The mistake was possible because `git switch` aborting does not stop a chained
command, and because a branch name (`feat/entity-acceleration`) was reused for
two different purposes: the docs branch and the run's publish branch. Both are
operator errors, not tool defects.

**Follow-up:** the run publishes to `feat/entity-acceleration`, so documentation
that is not part of the implementation belongs on a separate branch. Use distinct
names, verify the current branch before committing, and never force-move a branch
that a run's evidence references.

## What worked

- The specification survived six failed launches without scope drift. Every
  attempt carried the same agreed decisions, including strict zero and
  carry-through waypoints.
- `install freehand` recovered credentials without touching run history, which
  mattered because nine unfinished runs exist in this repository.
- Referencing the spec by commit turned a hard limit into a workable pattern.
- The launch receipt recorded the exact failure for each attempt, so this
  retrospective did not need to guess. Every error string above is copied from a
  receipt.

## Prioritized follow-up

| Priority | Action | Verification needed |
| --- | --- | --- |
| P0 | Stop a failed start from leaving a poisoning intent, or let resume discard an invalid one and say so. | A fixture that fails spec validation mid-setup, followed by a clean start, with no manual file handling. |
| P1 | Report the goal size limit and actual size; accept or explicitly reject list-shaped acceptance criteria with a type-specific error. | Deterministic request-validation cases for missing, empty, wrong-type, and oversized fields. |
| P1 | Document credential lifetime and the `install freehand` recovery path at the point of failure. | `feature status` names the recovery command when the supervisor credential has lapsed. |
| P2 | Document the reference-a-committed-spec-by-SHA pattern and the local-`main` base guard together, since they interact. | The workflow document shows the pattern end to end, including how docs reach the base branch. |
| P2 | Name `independent_work` and list run goals in the unfinished-work error. | The error alone is sufficient for a human to decide. |

## Reviewer budget exhaustion

The foundation coder delivered a 25-file, 2,623-line diff at about 16:55. Both
foundation reviews started at 16:54:38 and were terminated at exactly 17:14:38,
1,200 seconds later. Neither produced a verdict. Their logs are 3.9 MB and
3.8 MB with 76 and 47 tool calls respectively, and both end mid-reasoning.

The default reviewer attempt ceiling is 1,200 seconds (20 minutes). That is the
`tesselate.ts:1477` default for `max_review_seconds`, and it is the value the
graph inherited because the start request set no supervision budget. The
attempt ledger confirms the timing: `started_at 16:54:38.928`, `deadline_at
17:14:38.928`, outcome `timed_out`.

The failure is a resource limit, not a finding. The supervisor's workflow-failure
checkpoint recorded `reviews: []`, `candidate: null`, `validation.passed=false`,
and it correctly refused to treat exhaustion as a pass. Its escalation offered
two choices: authorise a fresh review round under approved budgets, or halt for
direct human inspection.

### What was recoverable

- The raised budget applies prospectively: `review_seconds` was set to 7,200,
  verified in the run record, from the previous effective 1,200.
- The timed-out attempts were re-authorised through `retry_timed_out` for both
  reviewer labels, so the work is retried rather than discarded.
- The coder's foundation commit and the full diff were preserved, and the
  advisory artifact is intact. Nothing was lost except the two partial reviews.

### Cost of the default

Two 20-minute attempts at 47 and 76 tool calls produced zero assessment. With a
2-hour ceiling the same work might have completed, or might have spent far longer
inconclusively. The honest reading is that 20 minutes is too short for a review
that must check a 2,623-line diff against a 472-line test contract, and that no
budget alone guarantees a verdict. The reviewer prompt asks for a verdict within
minutes and 20 tool calls, a soft target both reviewers exceeded threefold.

### Additional problems found while recovering

1. **The `extend` action needs an attached Driver.** The first attempt failed
   with `role is not authorized for this operation` because the run had
   `driver_attached: false`; the launch process acts with a Driver credential but
   records no attachment. `feature attach` fixed it. A driver who has been
   driving a run since launch can still be told they are not authorised.
2. **The launch process holds the driver lock for the whole run.** Budget changes
   are impossible while a launch is live, so the only window is after a stop.
   That inverts the purpose of a budget change, which is most needed while work
   is running.
3. **Reviewer soft budgets are written into the prompt; hard budgets are not.**
   The prompt says "aim for a verdict within N seconds or 20 tool calls… No
   runtime reminder is promised." Neither reviewer could know it had 20 minutes
   total, or that it was about to be killed.
4. **No partial assessment survives a timeout.** A reviewer that has read the
   diff and formed half a verdict returns nothing. A checkpointed partial verdict,
   or a "report what you have" grace period, would have preserved real evidence.

## Detachment defect, fixed

The coordinator fix that mattered was not the supervisor parser or the dead-attempt
handler. It was a one-line detachment bug.

`launchWorker` spawned the worker runner detached and then awaited a promise
resolved by the child's `close` event. It also called `child.unref()`. `unref()`
removes the child from the set of handles that keep Node's event loop alive, so
with no other pending timer the loop emptied and the bridge exited while the
worker was still running. The worker's result was never recorded, the attempt
stayed `reserved`, and every workflow-failure checkpoint deadlocked behind it.

Reproduced in isolation: an unref'd detached child lets the parent exit in 0.1 s;
awaiting the same child without `unref` waits for its exit. The bridge log said so
directly: `Detected unsettled top-level await at bridge.ts:219`.

Two things made this expensive to find. The launch receipt reports `run-linked`
and never changes, so a dead controller and a working one look identical from the
outside. And the installed runtime file is embedded in the binary with
`include_str!`, so editing the source and reinstalling without rebuilding silently
reinstalls the old code; the installed file still contained the `unref` line after
an "install" that reported success.

Four coordinator commits were needed before the reviews could run:

| Commit | Fix |
| --- | --- |
| `f601c03` | Remove the worker `unref` so the bridge survives its child. |
| `d3ae879` | Hoist `finding_groups`/`summary` from inside `decision`, and complete trailing braces. Three consecutive supervisors returned that shape. |
| `ccf8d22` | `supersede_attempts` repair op, so an attempt orphaned before the fix can be closed as `interrupted` instead of blocking every repair forever. |
| `8c94326` | Name `DEFAULT_ATTEMPT_SECONDS`. |

172 library tests pass. The one e2e failure (`f11_real_session_acceptance_scenario`)
needs a real Freehand session and fails identically on clean `main`.

### The new failure mode

With detachment fixed, the run reaches a stage it could not reach before: the
foundation reviews actually completed and returned findings. The run then stopped
on a different error:

```
foundation: ... invalid request: checkpoint packet exceeds 32 KiB; no evidence was truncated
```

Both reviewers returned roughly 6.6 KB and 8.2 KB of JSON. The checkpoint packet
carries the full review bodies, so two substantive reviews plus the advisory
artifact exceed the 32 KiB packet ceiling. The ceiling is enforced deliberately
rather than truncating evidence, which is the right safety property but also means
a thorough pair of reviews cannot be assessed at all. This is the next real
bottleneck, and it only appears once the earlier defects are fixed.

## The run is now wedged in workflow-failure

At 17:27 the person observed that the run shows an error and nothing is running.
That is accurate. The recorded state is consistent and none of it is a live
process.

| Signal | Observed at 17:27:49 |
| --- | --- |
| Run `ed80df87` phase/state | `coding` / `stopped` |
| Recorded error | `foundation: Reviewer 1: reviewer hard execution budget exhausted; assessment is incomplete, not a pass.` plus the same for Reviewer 2 |
| Checkpoints | `7debfce9` applied, `3d05b63d` superseded, `85b019bf` superseded `2/2`, `76a52310` `running` `3/3` |
| Replacement checkpoint window | `started 17:24:31`, `assessment_deadline_at 17:26:31` — expired about a minute before observation |
| Supervisor attempt `76a52310 ... -3` | `reserved`, started `17:24:34.702`, deadline `17:26:31.372` |
| Heartbeat | `status: "starting"`, `working: true`, `updated_at 17:24:34.985`, never updated again |
| Process 88161 | gone |
| Reviewer relaunch | none; both reviewer heartbeats read `process ended` / `stopped` at `17:24:34.965` |

So there is a reserved attempt whose process has exited, a heartbeat frozen at
`starting` two seconds after launch, an expired assessment window, and no
proposal on the checkpoint. The reviewers were never re-dispatched, because the
replacement checkpoint never produced a decision.

### Why this keeps happening

The supervisor's own result, from `76a52310`, is a correct escalation:

> "Prior decision 7debfce9 ... is retained history and does not authorize
> resumption after a failure. No finding groups are raised because no candidate
> or review findings exist ... Escalating one policy-authorization question:
> halt, or record an attributed operational-recovery clearance naming the failed
> step before a fresh assessment."

The coordinator never accepted that escalation. `Action::Escalate` is legal for
this checkpoint, so the likely cause is that the proposal did not arrive before
the 120-second assessment window closed, and the attempt was left `reserved`
when its process exited. Every subsequent recovery step then had to work around a
`reserved` attempt that no process owns: `repair` refused with
`reconciliation-blocked`, `reconcile` could only revalidate the receipt, and
`recover` refused because there is no candidate to replace.

The deeper problem is that the workflow-failure checkpoint cannot clear itself.
It asks the person to record an operational recovery, and the only supported way
to record one is `feature repair` with `human_source`. But `repair` refuses while
any attempt looks live or ambiguous, and after a crashed supervisor the attempt is
always `reserved`. The one action the checkpoint names as the way out is blocked by
the state the checkpoint itself is in. That is a genuine deadlock, not operator
error.

### Cumulative cost of the recovery attempt

Between 17:19 and 17:25 the driver issued `attach`, `extend` twice,
`retry_timed_out`, `repair` three times, `recover` once, `reconcile` twice,
`resume` three times. Exactly one of those had a durable effect on the reviewers:
`review_seconds` is now 7,200. The reviewer attempts still show `timed_out` and
no new attempt was ever reserved for either of them. Everything else either fixed
its own blocker or failed at the next gate.

The honest lesson is that I kept issuing recovery commands and reading engine
source to guess the next one. That is precisely the behaviour the squad document
forbids the Driver from doing, and it produced churn without progress. The correct
move once `repair` reported `reconciliation-blocked` was to stop and report the
deadlock, not to keep finding adjacent commands.

### What is actually preserved

- The foundation coder's work: 25 files, 2,623-line diff, `workflow-foundation-round-1.diff`,
  and a clean coder checkout.
- The advisory test contract artifact, 31.5 KB.
- The raised review budget, 7,200 seconds, verified in the run record.
- Both timed-out attempts re-authorised, so no budget was silently reset.
- Run history is intact; every superseded checkpoint is retained.

Nothing needs to be rebuilt. The gate that has not been evaluated is the
foundation review.

### Options from here, in order of preference

1. **Record the operational recovery directly on the checkpoint.** This is what
   the supervisor asked for and what `repair` is meant to do. It currently
   deadlocks on the `reserved` attempt, so the practical form is a coordinator
   fix: allow `repair` to supersede a `reserved` attempt whose process is gone and
   whose heartbeat is stale, or let `reconcile` clear a `reserved` attempt to a
   terminal outcome from its receipt and exit status.
2. **Abandon this run and start a fresh one** with `max_review_seconds` set in the
   start request so the budget is right from the beginning, reusing the preserved
   foundation diff as evidence. This costs the run history and the spent advisory,
   but it is honest and unblocked.
3. **Close the run and review the foundation by hand.** The diff and contract are
   both available; a person can assess the foundation without the controller.

I do not recommend issuing further driver commands against `ed80df87` until one of
these is chosen.

## What the foundation reviews found

Both independent reviews returned `passed: false`, and both did the job the gate
exists to do. They disagree on the schema slice and agree on the defects.

Verified as sound by both reviewers, mechanically rather than by reading:

- `acceleration` is in the generated `required` list with `minimum: 0` and the
  `speed > 0` implies `acceleration > 0` conditional.
- Regenerating the schema through `generate_content_schema` produced a
  byte-identical file, so the committed schema is genuinely generated.
- The schema compiled under ajv 2020-12 accepts mobile 400 and rejects mobile 0,
  mobile missing, mobile negative, static missing, and static with a value.
- `entities.yaml` has 34 types, all with explicit `acceleration`.
- `cargo test -p rts-engine --lib` 368 passed / 8 ignored; `cargo test -p sim` all
  passed.

### High: the brake law does not solve the discrete stopping problem

Reviewer 2, at `services/rts-engine/src/movement.rs:11` and the `sim` mirror. The
delivered cap is

```
min(max_speed, sqrt(v_f^2 + 2a * max(0, d - v_f*dt)))
```

which reserves one floor-step. The discrete distance the next tick actually needs
is `v'*dt + (v'^2 - v_f^2)/2a`, so the self-consistent cap is

```
v' = -a*dt + sqrt((a*dt)^2 + v_f^2 + 2a*d)
```

The reserve used is 0.1–0.8 u where the tick's own step is 4.5–40 u. Braking
therefore starts at the continuous distance from which the entity cannot actually
stop, and the derived floor becomes unreachable at `a = 400`.

This matters more than a normal finding because the advisory's test contract
explicitly warned against the form that was implemented. The advisory said the
`d`-only form "leaves the last tick at floor speed with a residual gap" and that
reserving `v_f*dt` "is what makes the final approach bounded to one tick true".
It then gave the reserved-distance form as the correction. The coder implemented a
half-correction: enough to look right, not enough to be right. My own
specification carried the continuous-time formula, which is where the error
originated, so the primary mistake is mine; the advisory caught it and the coder
reintroduced it in weaker form.

Consequence for the test contract: the arrival ticks derived from the wrong cap
(90: 8, 400: 23, 800: 43 from full speed) are themselves now suspect and must be
re-derived from the corrected formula.

### Medium and low: floor coverage is vacuous

Reviewer 2 also found that the floor clamp is unreachable with the shipped
acceleration. Whenever `remaining > floor*dt` the cap is at least the floor, so the
rate limit never produces a value below it. The only test that covers the floor
constructs `v == floor` directly rather than arriving there, so it asserts the
clamp on a path that cannot occur in play. That is the exact weak-test pattern the
test-evidence auditor was briefed to catch, and a reviewer found it first.

### Medium and low: the validation script does not regenerate before diffing

Both reviewers independently found that `scripts/validate-entity-acceleration.mjs`
checks for generated drift with `git diff --exit-code HEAD` and `git status`
*before* any generation step, and never runs `generate_content_schema` at all.
`pnpm run schema:check` only regenerates the proto bindings, not the content
schema, so the drift guard cannot fail for a stale content schema. A generator that
is never run cannot prove a file is fresh.

### Other valid findings

- `resolve_acceleration`/`resolve_speed` are added but never called; `systems.rs`
  resolves inline, creating a second seam that can silently diverge.
- Removing velocity zeroing left an unused binding (`sim/src/intent.rs:15`) and an
  unused `integrate` import (`engine/mod.rs:46`), both new compiler warnings.
- `unknown_future_manifest_format_is_still_rejected` asserts only `is_err()`, so it
  would pass for an unrelated failure and does not prove the format guard fired.
- `redirect` can carry more speed than the brake cap allows: at 90 with a cap of 70
  and a 90-degree command the output magnitude is about 76.
- Neither reviewer could run `pnpm` checks (no `node_modules`), so the full
  validation script exit status is unverified. That is an environment limitation
  reported honestly, not a pass.

## Review size is bounded by prose, and that eventually fails

The 32 KiB packet ceiling was exceeded by two reviews (6.5 KB and 8.1 KB). The
response implemented now is: tell reviewers the JSON budget up front, ask them to
condense up to three times, then truncate deterministically while preserving the
verdict, finding count, severities, locations, and unverified items. Against the
two reviews that actually failed, truncation reaches 2,881 and 3,761 bytes with
all substance intact, and a reviewer that changes its verdict or finding count
while condensing fails the round.

That fixes the observed case. It does not fix the class of problem, and the reason
is worth recording plainly: **truncation bounds bytes, not information.** Each
finding needs a severity, a location, a decisive evidence snippet, and one
correction sentence. At a realistic minimum that is roughly 200-300 bytes per
finding once JSON overhead is counted. A five-reviewer movers stage with twenty
findings and their unverified items will exceed 4,096 bytes per review even at the
tightest prose settings, at which point the round fails with "findings are too
numerous for the packet budget". The budget did not become wrong; it became the
wrong shape.

Condensing harder is not the answer. Compressing evidence into vagueness is exactly
what makes a finding unactionable, and an unactionable finding is worse than an
oversized one because it looks like due diligence.

### The tool surface this points to

Reviewers and supervisors need a way to write and query review artifacts rather
than squeeze structured findings through a fixed-size message. The coordinator
already has the substrate: immutable hashed artifacts scoped to a checkpoint and
spec revision, admitted by `retrieve::apply`, with bounded ID-based paging (8
lookups, 64 KiB total, 8 KiB per read) and a `carry_forward` note so context
survives across reads. Advisory output uses it. Reviews are the only evidence that
does not.

Sketch of the surface worth specifying:

- **Reviewer writes findings as artifacts.** On submission the reviewer emits a
  small envelope - verdict, counts, and one artifact reference per finding or per
  finding group - instead of inlining every evidence string. The envelope stays
  well under any byte budget regardless of finding count.
- **Supervisor queries what it needs.** For each unresolved finding it retrieves
  the artifact by ID, paged, with the existing limits. Triage fields (severity,
  location, one-line claim) stay in the packet so the supervisor can decide what
  to read without spending a lookup on everything.
- **Bounded by construction.** No query language, no filesystem paths, no shell.
  The existing `ArtifactKind` and admission guards extend to review bodies; the
  private-content check already exists. A review artifact is immutable and hashed,
  so a supervisor cannot be shown a body that differs from what a reviewer wrote.
- **Findings keep stable IDs across revisions.** A reviewer asked to condense must
  not mint new finding identities, or reconciliation against prior rounds breaks.
  This is the same invariant the current revision loop enforces on counts; the
  artifact design must enforce it on IDs.
- **Cost accounting.** Paging adds latency to a supervisor assessment. The existing
  limits are the right guardrail, but a round that needs eight retrievals to
  adjudicate should be visible in telemetry rather than silently slow.
- **Fallback.** Keep the current truncation as a backstop for pathological input,
  and keep the packet ceiling. The artifact path should make truncation rare, not
  remove it.

The decision this leaves open is deliberate: implement the tool surface when a
stage actually needs it, not pre-emptively. The criterion is concrete - the first
round where condensation plus truncation still cannot fit its findings. At the
current scale (two reviewers, four to five findings each) the simpler mechanism is
adequate and cheaper to reason about. But it should be treated as a known ceiling
on the workflow, not a solved problem, and the movers stage with three reviewers
is the first place it may be tested.

## Proposal: a spec for agent-issued Tesselate commands

Workers currently have no channel to Tesselate. `ensureWorkerEnv` injects
`TESSELATE_WORKER=1` and strips every credential variable
(`TESSELATE_CREDENTIAL`, `TESSELATE_CREDENTIAL_FILE`,
`TESSELATE_SUPERVISOR_CREDENTIAL_FILE`), and the prompt is the only inbound
channel. An agent cannot query its remaining budget, report interim progress,
ask a question, or request more time. Everything is decided before the agent
starts and observed only after it ends.

Write a specification, `docs/requirements/tesselate-agent-commands.md`, covering a
scoped, read-mostly control channel for worker agents. It should define:

- **A distinct, least-privilege role.** A new `worker` credential class, bound to
  one run, one attempt, and one label, expiring with the attempt. It must not
  carry driver or supervisor authority, and it must not be able to start, resume,
  stop, or steer any run, including its own.
- **A read surface first.** `attempt.describe` returning the attempt's remaining
  seconds, the run's effective deadline, its role, its soft budget, and the list
  of checks it is permitted to run. This alone would have prevented the reviewer
  exhaustion: an agent that knows it has 18 minutes left behaves differently from
  one that does not.
- **A bounded write surface.** Exactly three operations, each append-only and
  rate-limited: `attempt.progress` with a short status string, `attempt.question`
  with a question that the driver may relay, and `attempt.request_budget` with a
  requested extension and a reason. A request is not a grant; it surfaces to the
  driver as a decision, which is what already exists.
- **No path to acceptance.** None of these may pass a review, waive a finding,
  amend acceptance, change a verdict, or extend a budget directly. They inform and
  request; the driver and supervisor decide. Preserve the existing rule that an
  agent's prose is evidence, never authorization.
- **Prompt-visible time.** Independent of the channel, the attempt deadline and
  soft budget must appear in the worker prompt, and `TESSELATE_DEADLINE` (or an
  equivalent readable file) should be present in the checkout. This is the
  cheapest fix and does not need a control channel at all.
- **Partial-verdict preservation.** On timeout, the runner should request a
  bounded partial report and record it as an incomplete assessment rather than
  discarding it. It must never be counted as a pass.
- **Least-privilege enforcement, not prompt trust.** Same-user processes share a
  filesystem; the prompt is not a sandbox. Scope the credential at the
  coordinator, bind it to the attempt, and reject any operation outside that
  attempt's run. State the residual risk explicitly, as the existing workflow
  document already does for same-user agents.
- **Audit and cost.** Every call is an audited event attributed to the attempt.
  Rate limits and payload caps keep a runaway agent from flooding the
  coordinator. The tick-path and simulation are unaffected because none of this
  runs in the engine.

Acceptance for that specification should include: an agent can read its remaining
budget and reaches its soft target more often; a budget request surfaces to the
driver and is refused or granted explicitly; a worker credential cannot perform
any driver or supervisor operation; every call is attributed in the audit trail;
and a timed-out reviewer yields a recorded partial assessment that is excluded
from quorum.

## Round 5: the correction landed, the bookkeeping did not

Round 5 is the first candidate that looks right on the substance. The coder reports,
with red-then-green evidence the reviews could check:

- The brake cap now matches the contract form
  `min(max_speed, sqrt(floor² + 2a·max(0, d − floor·dt)))`. At `d = 199.92` the cap is
  399.5998 where the rejected form gave 380.4997, and braking begins exactly at the
  full braking distance.
- A perpendicular redirect is capped: the first redirect tick measures **61.19**, not
  380, with no overshoot.
- Damping is scoped to uncommanded movers through a commanded predicate that covers
  active intents, formation members (refreshed at most once per tick), scripted
  raiders and engaged pursuers; fragments and knockback keep damping.
- Nine tests failed against `2963964` and pass against `b0fc6be`, including
  `brake_cap_matches_the_contract_form` and
  `full_speed_approach_matches_the_contract_tick_table`.
- Tick cost measured over 6,000 pooled samples: p95 0.0201 → 0.0495 ms, p99
  0.0203 → 0.0536 ms, zero missed 50 ms budgets.
- `node scripts/validate-entity-acceleration.mjs` passes: 292 web tests, 391 engine
  tests, all `sim` suites.

The coder also reported two specification conflicts rather than silently resolving
them: my prose's arrival paragraph disagrees with the reserved-cap form about speed at
arrival, and older advisory artifacts disagree with the supervisor's correction about
the cap. Both are defects in my document, carried into tests.

### The gate that would not open

The commit was still not reviewable, because the coder committed its regression test
but omitted the `TESSELATE_REGRESSION` footer. That produced a chain of six
attempts, each blocked by a different layer:

| Attempt | Blocked by | Resolution |
| --- | --- | --- |
| 1 | No footer; human alternative requested immediately | Built a nudge: list committed regression files, ask for the footer lines |
| 2 | Nudge never ran | `pending_input` is written before the question is raised, so resume short-circuits on it |
| 3 | Nudge ran, failed silently | My catch swallowed the error to avoid masking the alternative |
| 4 | Error surfaced: `historical action intent cannot dispatch a later task/review round` | The correction action predates the current round, so `register_regression` refuses it |
| 5 | Attempt to submit the human alternative | `reconciliation-blocked: active or ambiguous worker attempt` |
| 6 | The nudge's own reservation, rejected and never released | Guard refuses supersede until its 2-hour window expires at 14:24 |

**Attempt 3 is the one worth dwelling on.** A catch that sets a diagnostic flag but
never surfaces it turned a one-step diagnosis into three. The comment said "must not
mask the recorded alternative path below", and it honoured the letter of that while
burying the reason entirely. The fix was to put the error into the question the person
sees, which located the cause immediately.

**Attempt 6 is the old deadlock reintroduced.** The orphaned-reservation pattern that
blocked this run twice before reappeared in new code, because `reserve_attempt` was
called outside the `try` that finishes a failed attempt. A record was saved with a
pending attempt and no result; the coordinator then refuses every repair as ambiguous.
Fixed in `322210f` by deleting the record when the reservation is rejected, with a
test. But the fix cannot clear the instance it was written for: the guard correctly
refuses to close an attempt inside its window, so this run must wait until 14:24.

### Verified evidence the alternative needs

The human verification-alternative requires a reproduction that fails before and
passes after. Measured by hand:

- **Before** (`3f0983540`, regression overlaid): exit **1** — the controller suite
  fails to compile (`cannot find closing_step` in both modules), and the output lists
  the missing commanded-damping predicate, the absent engine and sim controller tests
  including `brake_cap_matches_the_contract_form` and
  `perpendicular_redirect_at_five_units_is_capped_at_the_brake_target`, and a
  validation script missing `contentRevisions.test.ts`.
- **After** (`b0fc6be`): exit **0**, "acceleration contract cap and damping scope
  regression passed."

Note that the older regressions pass at both commits, so they cannot serve as
fail-before evidence; only the round-5 regression distinguishes the two.

### What this run actually cost

Twenty coordinator commits across PR #6, from the detachment bug through to
reservation release. The foundation has not yet cleared its first gate. Review rounds
found six real defects that the coder's own tests missed, including a 2.25-unit
overshoot, so the gates earned their cost — but the ratio of harness work to feature
work is the honest headline, and most of the harness defects were mine.

## Prioritized follow-up, updated

| Priority | Action | Verification needed |
| --- | --- | --- |
| P0 | Correct the brake law to the discrete-exact cap `-a*dt + sqrt((a*dt)^2 + v_f^2 + 2a*d)` in both `movement.rs` files, and re-derive every arrival tick and floor test from it. | The five speeds arrive at the re-derived ticks; the floor is reached on a real approach and holds for at least one tick; a short leg starting from rest never brakes. |
| P0 | Fix the 32 KiB checkpoint packet ceiling for substantive reviews. Either raise it, summarise findings structurally before the packet, or pass full review bodies by artifact reference. | A foundation round with two multi-KB reviews is assessable; no evidence is silently truncated. |
| P1 | Make the validation script regenerate the content schema and preload list before asserting drift. | Deliberately staleness of `entity.schema.json` makes the script fail. |
| P1 | Remove the dead `unref`-adjacent seams: unused `resolve_*` methods, unused binding, unused import. | `cargo build` and `cargo test` emit no new warnings from this diff. |
| P1 | Strengthen `unknown_future_manifest_format_is_still_rejected` to assert the message, matching the other migration tests. | A malformed fixture that fails for an unrelated reason no longer satisfies it. |
| P2 | Scale the redirected velocity down to the brake-limited target so the direction limit cannot exceed the brake cap. | A 90-degree command at the braking boundary never integrates above the cap. |
| P2 | Give reviewers a way to run `pnpm` checks, or record that unverified status as a standing limitation. | Either the checks run, or readiness packets show them as unverified explicitly. |
| P2 | Correct the specification's brake formula. The continuous form is what the coder reproduced. | The spec and the implementation state the same discrete formula. |
| P0 | Delete the worker record when a reservation is rejected, and never call `reserve_attempt` outside the failure handler. | A rejected reservation leaves no pending attempt; the same orphan cannot block a later repair. |
| P1 | Surface every swallowed diagnostic in the question a person sees. A catch that records a reason without showing it converts one diagnosis into three. | A failed recovery attempt states its cause where the person reads it. |
| P1 | Let a driver close an attempt whose process never launched without waiting out its window. A reservation with no receipt and no log is provably not live. | The guard still refuses a genuinely live attempt, and accepts a provably-orphaned one immediately. |
| P2 | Build a tool surface for reviewers to write findings as artifacts and for supervisors to query them by ID, so review size stops being bounded by prose. Trigger: the first round where condensation plus truncation cannot fit its findings. | A five-reviewer, twenty-finding round is assessable within the packet ceiling, with stable finding IDs across revisions and retrievals visible in telemetry. |

## Open questions

1. Should Bitwars permit a documented base branch other than local `main`, given
   that docs and specs need to exist before implementation starts? The current
   guard forces a compromise on every documentation-led task.
2. Should a launch validation failure create any record at all? A durable intent
   exists so a crash can resume; it also makes a validation failure permanent.
   Distinguishing "setup started work" from "setup rejected the request" would
   resolve both.
