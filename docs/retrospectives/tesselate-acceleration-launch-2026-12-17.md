# Retrospective: acceleration spec intake and launch failures

Date: 2026-12-17 (times UTC).
Repository: Bitwars.
Run: `ed80df87-393f-43f7-b279-a1008ae67c55` (launched 15:27).
Status: Live; foundation not yet dispatched. This is a launch-phase retrospective,
not a delivery assessment.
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

## Open questions

1. Should Bitwars permit a documented base branch other than local `main`, given
   that docs and specs need to exist before implementation starts? The current
   guard forces a compromise on every documentation-led task.
2. Should a launch validation failure create any record at all? A durable intent
   exists so a crash can resume; it also makes a validation failure permanent.
   Distinguishing "setup started work" from "setup rejected the request" would
   resolve both.
