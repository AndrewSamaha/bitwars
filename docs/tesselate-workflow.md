# Delegated Development with Tesselate

Tesselate is the only way to delegate Bitwars planning, implementation, reviews,
and follow-up corrections. Follow the installed `tesselate-workflow` skill for
current commands and request formats. If it or Tesselate is unavailable, report
the blocker rather than switching launchers. Plain `git worktree` remains fine
for a person checking out a PR or testing locally, not as an alternate dispatcher.

## Agree on the specification and squad

The Driver/Human Liaison designs the workflow graph for the agreed task or
explicitly selects a template. It chooses the assignments, role specialties,
briefs, optional models, dependencies, parallel branches, integration points,
and decision owners. Examples and role presets are optional starting points;
there is no mandatory planner, UX, comparison, or other specialist roster.
The [agent guidance](../AGENTS.md) checklists describe responsibilities, not a
requirement to create each role as a separate agent.

Tesselate validates and executes that graph. Supported node kinds, independent
review, approval rules, validation, and resource limits remain mandatory. Each
code assignment needs at least two independent non-author reviews, or more if
project policy requires it. A custom role name does not grant capabilities.
The supervisor can recommend a graph change, not silently replace the squad or
reassign decision ownership; use the authorized extension/amendment path.

Before dispatch:

1. Check for existing work. Continue or explicitly adopt its run rather than
   starting a new one to escape spent attempts or review budgets. Adoption needs
   its exact approval/reconciliation flow; an upgrade does not migrate history.
2. For a genuinely new run, start from a clean checkout with local `main` synced
   to `origin/main` as the base. Fast-forward `main` only; if it is ahead or
   diverged, stop and preserve its commits rather than resetting or merging.
3. Agree on observable behavior, acceptance criteria, exclusions, and verification.
   Supply the relevant [design idioms](idioms/README.md), requirements, and ADRs.
   Carry server authority, tick cost, and interaction/review responsibilities into
   each applicable brief. Parallelize independent slices and review their combined
   behavior as well as each slice.
4. Use one current approved specification, not accumulated contradictory briefs.
   A planning-only run cannot authorize its own implementation. Use an explicit
   phase/specification amendment; present the exact preview for the required
   approval. Old evidence cannot automatically satisfy changed requirements.

## Start and drive without blocking

For a new run using the updated reasoning supervision, include this fragment
alongside the approved specification and explicit graph or selected template:

```json
{
  "supervision": { "enabled": true }
}
```

Supervision is opt-in. It uses stock harness prompt/result interfaces; do not
modify the harness or invent capability markers or tools to enable it.

- **Supervised runs:** `start` and subsequent `continue`/`resume` requests with
  the run ID detach automatically and return launch receipts plus durable
  status/log references. Do not manually keep a foreground loop alive. Losing
  the human-facing session does not by itself stop the detached controller.
- **Legacy/non-supervised runs and interrupted setup without a run ID:** use
  the background-job procedure in the installed skill. Those commands can drive
  workers until the next checkpoint; do not hold the human conversation open
  waiting for them. Resume the same run rather than relaunching the work.
- **Observe, do not block:** use bounded `status` snapshots and keep responding
  to the person. `feature await` is for unattended scripts, not a person-facing
  driver. A launch receipt or worker exit is not acceptance or completion.
- **One driving command at a time:** respect the controller/driver lock. Do not
  start another controller or resume a live worker session concurrently. Reviews
  share the pinned execution capacity; queued capacity is not a stalled model.
- **Keep the Driver's boundary:** author the graph, relay decisions faithfully,
  and read evidence. Do not implement worker fixes, run their tests, disposition
  their findings, or substitute a recommendation for human approval. Let the
  controller schedule and the workers execute the approved assignments.

Snapshot the selected graph/template revision and decision owners for the run.
Resume must not substitute a new template version, reset budgets, or reinterpret
old instructions. Use explicit authorized extensions or amendments for changes.

## Instructions, controls, and recovery

Distinguish queued guidance, instructions frozen into a prompt, observed launch,
and a model's acknowledgment. None alone proves the instruction was implemented;
a model acknowledgment is not a harness-certified startup receipt or a test pass.

- Without live injection, `NARROW_SCOPE` and `RETURN_VERDICT` are queued for a
  later invocation through an explicit carry-forward record. The current worker
  has not received them. Advisory guidance does not invalidate an otherwise
  eligible current result and cannot amend acceptance, scope, or verification.
- In supervised stock runs, urgent `STOP_AND_REPORT` requests cancellation from
  the runner that owns the child process. Preserve commits, dirty work, and logs;
  do not promise a graceful report or count interrupted work as a pass. Reconcile
  its exact terminal outcome before an attached Driver authorizes replacement
  with `retry: true` and a reason. Do not signal an unverified/reused PID.
- Legacy runs retain queued-only control behavior. Do not assume a stored message
  reached a live worker, invent a message-reading tool, or carry an old stop to a
  replacement attempt without an explicit record.
- On a stop or failure, inspect the recorded reason and route correction through
  Tesselate on the same run. Unknown process identity or missing/conflicting
  receipts remain blocked; preserve the work and agree on checked recovery.
  Do not switch orchestrators, silently skip gates, or replenish limits.
- Expected human questions are waiting states, not crashes. Show the full current
  question or preview and relay the person's exact answer through the supported
  resolution path. Changed questions/previews require renewed approval.

## Validate and deliver the exact result

Resolve the actual validation command before starting and ensure it covers all
changed surfaces. A local `.tesselate.toml` may be Git-excluded and is not proof
that the command is suitable for this task. In particular,
`cargo test -p rts-engine --lib` checks engine library tests only; it is not a
web/client, cross-surface integration, or tick-performance validation command.
Explicitly select the needed command when the local default is insufficient.

Use a checked-in validation entry point when several service-free checks must
run in sequence. Report any unavailable checks as unverified, not passed; that
does not waive applicable acceptance or approval gates. Coders and reviewers may
run permitted local checks in their assigned checkouts, but their claims do not
replace controller validation of the exact delivered integration SHA.

Reviews should start from the supplied pinned diff and relevant call sites,
reconcile prior findings individually, and report concrete in-scope defects and
unverified work. Do not resend resolved history as new correction instructions.
Soft budgets request a bounded verdict in the initial prompt; no live reminder
is promised. A hard timeout or incomplete review contributes no pass.

For material tick-cost changes, provide the baseline comparison required by
[AGENTS.md](../AGENTS.md); a passing build does not establish tick performance.
For player-facing changes, verify the agreed interactions and edge states.

Integrate into a separate feature branch, never local `main`. Publish only with
the person's approval through the supported publish flow. Report the exact
commit, independent review results, actual controller validation, and remaining
unverified cases. GitHub PRs are how feature work reaches `main`.

## Worktrees and live services

Do not start the Bitwars app, engine, or Redis in task worktrees or run tests
that reset or mutate a shared game. Coordinate any approved live verification in
the integration worktree only; the Driver does not run workers' checks. Generic
[README setup commands](../README.md#getting-started) are not permission to start
services or initialize data in a task checkout. Read [the game query guide](game-query.md)
before inspecting or controlling a running game.

Separate checkouts, filtered environments, and role prompts are not a sandbox
for same-user shell agents. They do not isolate Redis URLs, game IDs, ports,
credentials, or host files. If a task requires enforced isolation unavailable in
the configured execution environment, report the blocker rather than claiming
prompt restrictions enforce it.

If the integration checkout needs local settings or retained content, use
Tesselate's approved integration-only provisioning. Do not copy secrets into
worker checkouts or put them in prompts, logs, or commits. Verify that content
and spawn config paths refer to the intended checkout. To restore a saved game,
preserve the exact retained `packages/content/.revisions` data it references,
including its manifests and bundles. Do not reset Redis or disable restoration
to work around missing revision data.
