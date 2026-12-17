# Entity acceleration and braking: proposed Tesselate squad

Status: Proposed. Not launched.
Date: 2026-12-17
Specification: [Entity acceleration and braking](./entity-acceleration.md).
Workflow: [Delegated development with Tesselate](../tesselate-workflow.md).
Base: `feat/entity-acceleration` off synced `main` (`8821794`), never local `main`.
Delivery: unpublished PR from a separate feature branch. No push, publication, PR
creation, or merge is authorized by this document.

## Scope

Implement the agreed acceleration and braking specification across content schema,
the `rts-engine` movement systems, the `sim` crate, and the client definition type.
The specification governs behavior and acceptance; this document only designs the
squad, dependencies, evidence flow, and delegated authority.

Excluded: separate deceleration or turn-rate fields, client-side simulation,
motion changes for projectiles, and any change to order eligibility, route limits,
formation geometry, or who may issue orders.

## Squad

Two implementation stages, one coder each, with independent targeted reviews per
stage. The split exists because the shared controller's API, damping ordering, and
brake formula are the contract every mover depends on; reviewing that commit before
six subsystems build on it is cheaper than discovering a formula defect afterwards.
One coder owns all movers because pass-through waypoint crossing must be a single
shared implementation for Move, Convoy, and Sentry, not a fork per order.

| Node | Kind | Role | Assignment |
| --- | --- | --- | --- |
| `test-contract` | advisory | Architecture and test-contract adviser | Settle the controller module and signature, damping-versus-controller ordering, the single-leg-crossing pass-through algorithm, anchor-speed proto fields, and the strict-zero `acceleration` rule including the three enforcement layers (server validation, generated-schema `if`/`then`, content test). Produce tick-by-tick expected trajectories for representative speeds (20, 90, 110, 400, 800 at 20 TPS), the exact list of existing tests whose expectations change and each replacement value, the baseline-red plan, the content-invariant test that proves the 24-type transfer and rejects a missing value, and the contents of the checked-in validation script. |
| `foundation` | code | Foundation coder | Schema field in `required`, validation rules, content values, regenerated schema, required client type, `format_version` 3 migration and its tests, shared controller and brake/floor helpers, damping ordering, `sim` mirror, and the validation script. Tests are written first and captured red before implementation. |
| `foundation-review-content` | review (preset `api-seam-reviewer`) | Content and schema seam reviewer | Field requirements: `acceleration` present in `required`, the `speed > 0` implies `acceleration > 0` invariant in server validation and the generated `if`/`then`, `speed == 0` implies `acceleration == 0`, no zero-means-instant path, generated schema with no hand edits, exactly the 24 mobile types authored at 400 with the pack-loading test proving it, the negative-case test, the required client type, and the content-hash consequence. Also verify the `format_version` 3 migration: v2 injection of 400 or 0, per-entity hash recompute, untouched revision hash and manifest, v1 chaining, and migration tests. |
| `foundation-review-math` | review (preset `behavior-parity-reviewer`) | Controller math and determinism reviewer | Brake algebra, floor and arrival bound, direction limiting, damping order and published velocity, `sim`/engine parity, no hard-coded 20 TPS. |
| `movers` | code, `base: foundation` | Movement-path coder | Wire Move, route chaining, combat pursuit/flee/return, collection, transport/delivery/resupply, Convoy/Sentry/Escort, scripted raiders, and the battle simulation through the controller. Implement pass-through and anchor-speed checkpointing. Update existing expectations with per-test justification and add trajectory, floor, overshoot, and determinism tests. |
| `movers-review-paths` | review (preset `behavior-parity-reviewer`) | Movement-path parity reviewer | Enumerate every velocity and position writer and trace each to the controller. Confirm no instantaneous full-speed write or direct slot position write remains, pass-through crosses at most one leg per tick, and no oscillation, overshoot, or escort-catch-up regression. |
| `movers-review-cost` | review (preset `integration-reviewer`) | Tick cost, persistence, and protocol reviewer | Per-entity and per-tick scaling, absence of allocations and scans, additive anchor-speed fields, older-checkpoint decode, snapshot/delta/reconnect, no protocol major bump, and client-only extrapolation. |
| `movers-review-evidence` | review (preset `final-spec-auditor`) | Test-evidence auditor | Confirm tests encode the formula, declared base failures are real, no arrival/overshoot/determinism assertion was weakened, and the validation script covers every changed surface. |

`test-contract` output is the shared evidence for both code stages. The two
foundation reviews read the full artifact; the three movers reviews receive it
plus the pinned foundation diff.

## Execution shape

```text
Test contract (advisory)
        |
   Foundation (code)
        |
   +-- Content/schema review ----+
   +-- Math/determinism review --+
                                 |
                          Supervisor gate
                                 |
   Movers (code, base: foundation)
        |
   +-- Movement-path parity --+
   +-- Cost/persistence/protocol --+
   +-- Test-evidence audit ---+
                                 |
                     Exact-commit validation
                                 |
                 Ready for human user testing
```

Parallel reviews within each stage run under Tesselate's pinned capacity, so a
three-review gate legitimately reports partial progress. Supervisor checkpoints
run before the movers dispatch and before completion is reported.

## Supervisor and Driver authority

The run starts with `supervision: {enabled: true}`. Tesselate renders privileged
actions as typed, human-sourced grants, and the person's instruction to keep the
squad moving authorizes the following standing scope for this run:

| Action | Standing authority | Boundary |
| --- | --- | --- |
| `squad_reshape` | The Driver may add, merge, split, replace, or remove roles, adjust briefs, and change dependencies inside the two-stage shape, without asking. | It may not remove the second independent review, the test-evidence audit, or the controller validation gate. It may not widen scope past the specification. |
| `attempt_retry` | The Driver may authorize a replacement attempt for a failed or timed-out worker within the per-task retry budget. | It must record the terminal reason first and preserve partial commits and logs. |
| `budget_change` | The Driver may raise review and worker budgets within the supervisor's offered limits when a gate is progressing, not stalled. | Raising a budget cannot convert an incomplete review into a pass. |
| `deadline_extend` | The Driver may extend the run clock within the supervisor's ceiling. | Extensions are audited and do not renew other grants. |
| `validation_substitute` | Not granted by default. | Requires a fresh human statement naming the substitute check, because a weakened gate is a product decision. |
| `acceptance_amend` | Not granted by default. | Specification changes go back to the person with an exact preview. |
| `finding_waive`, `review_waive` | Not granted by default. | Independent review remains real; a waiver is the person's call, not the Driver's. |

The Supervisor may recommend a graph change, reassign work, ask a scoped question,
or stop the run. It may not silently replace the squad, waive a gate, or amend
acceptance. It escalates material drift to the Driver, who relays it to the person
verbatim when a product choice, scope change, or waiver is implicated.

The Driver does not implement fixes, run workers' tests, or disposition findings.
It reads evidence, operates the run, relays approvals, and reports the exact
delivered commit with independent review results and remaining unverified items. A
worker finishing is not acceptance.

Escalation ladder, applied in order:

1. The Supervisor intervenes inside the approved graph: reassign a stale or failed
   worker, narrow an over-broad brief, request a correction round through the
   coder, or add a targeted review it can justify from the specification.
2. The Driver exercises the standing grants above to unblock: reshape the squad,
   retry a failed attempt, or extend the clock within limits.
3. The Driver escalates to the person when the choice changes product behavior,
   acceptance, validation scope, review independence, or the agreed base branch.
4. The Driver stops and preserves work on unknown runner ownership, conflicting
   receipts, or a run that would need scope beyond the specification.

## Validation

Use one checked-in entry point, `scripts/validate-entity-acceleration.mjs`,
modeled on `scripts/validate-destination-chaining.mjs`. It must run service-free
and cover:

- pinned pnpm version and `pnpm install --frozen-lockfile --ignore-scripts`;
- `comments:check`;
- `schema:check` plus a clean diff and status on generated paths;
- `packages/shared` build and the content preload generator;
- targeted web vitest for content definitions, movement routing, and any test
  touching entity definitions;
- web `typecheck`;
- `cargo test -p rts-engine --lib` and `cargo test -p sim`.

Genesis, determinism, and replay tests run under the same commands. No app,
engine, or Redis service starts in task worktrees. Rendered browser, live
gameplay, and cross-surface behavior are reported as unverified and deferred to
human testing, which does not waive component validation, two independent reviews,
or the test-evidence audit.

## Acceptance

- `acceleration` in the generated schema, validated for mobile types, absent or
  zero on static types, and set to 400 on exactly the 24 mobile types.
- Tick-exact tests for ramp-up, braking start distance, floor hold, one-tick final
  arrival, and cancel-coast.
- Pass-through with no zero-velocity waypoint tick and at most one extra leg
  crossed per tick, for Move, Convoy, and Sentry.
- Every mover traced to the shared controller with no remaining instantaneous
  write or direct slot position write.
- Determinism preserved; anchor speed survives checkpoint and restore; additive
  proto fields only with no major bump.
- The validation script passes on the exact delivered integration commit.
- Each changed existing assertion named with its new expected value and why the
  value follows from the model.

## Authorization

The person authorized the two-stage shape, supervisor-led track-keeping, and
Driver and Supervisor authority to reshape the squad and make unblocking decisions
within the boundaries above. That instruction supplies the human source for the
standing `squad_reshape`, `attempt_retry`, `budget_change`, and `deadline_extend`
grants recorded for this run. It does not authorize `acceptance_amend`,
`validation_substitute`, `finding_waive`, or `review_waive`; those need a fresh
statement, and this document authorizes no push, publication, or merge.

## Open items before launch

1. Commit this specification and squad to `feat/entity-acceleration` off synced
   `main` so worker checkouts contain the agreed documents.
2. Confirm the third movers review. It exceeds the two-review minimum and is the
   direct expression of the test-forward requirement.
3. Deployment sequencing: a match pinned to a pre-acceleration revision restarts
   on migrated content (`format_version` 3) and therefore moves under the new
   model. Confirm that is acceptable for any live match crossing this deploy; the
   run reports the constraint rather than avoiding it.
