# Destination chaining: proposed Tesselate squad

Status: Round 2 review corrections implemented within the authorized four-role
follow-up; independent re-reviews and exact-SHA controller validation remain pending. See [delivery notes](destination-chaining-delivery.md).
Specification: [Destination chaining parity](requirements/destination-chaining.md).
Workflow: [Delegated development with Tesselate](tesselate-workflow.md).
Delivery: NEW unpublished follow-up PR from a separate feature branch, based on
merged main@2ce70c354fcdcba018a9a0d3766b6ae9a360c2e5. PR #87 is merged.
No push, publication, PR creation or merge is authorized.

## Scope

Implement the agreed Move/Sentry/Convoy destination-entry lifecycle, including
server-owned finite Convoy route chaining. Resupply, Build, and other actions
remain excluded. The specification governs behavior and acceptance; this plan
does not replace or expand it.

## Squad

Use four focused roles, with independent reviews running in parallel within
Tesselate's pinned execution capacity.

| Role | Assignment | Required output |
| --- | --- | --- |
| Architecture adviser | Identify the smallest shared route/formation changes, Convoy protocol and persistence contract, and frontend lifecycle reuse. | A concrete implementation map, authority boundaries, tick-cost analysis, and verification plan, not competing full designs. |
| End-to-end coder | Implement shared backend changes, protocol/API updates, client interaction, and regression tests as one coherent slice. | Candidate commits, test evidence, and any required baseline-versus-candidate performance measurements. |
| Backend reviewer | Independently trace server authority, route edits, membership, persistence, completion, and tick work. | Findings and a verdict, explicitly checking that Convoy reuses rather than copies route and formation algorithms. |
| Interaction/integration reviewer | Independently trace actual keyboard/pointer handling through transport to server behavior. | Findings and a verdict covering cancellation, modifier combinations, stale/rejected states, and unchanged Resupply/Build behavior. |

The review specialties guide attention; neither reviewer should ignore defects
elsewhere in the candidate. Both reviewers must be independent non-authors of
the code under review.

## Execution shape

```text
Architecture advisory
        |
End-to-end implementation
        |
        +-- Backend review ----------------+
        +-- Interaction/integration review -+
                                            |
                              Exact-commit validation
                                            |
                         Implementation ready for user testing
                                            |
                     Later human native/browser/live/cross-surface testing
```

The architecture advisory supplies the implementation map and verification plan
to the coder. Reviewers receive the specification, full advisory artifact,
pinned candidate diff, and relevant test and performance evidence. Material
scope or acceptance changes return to the person for approval.

Corrections stay with the coder and return through Tesselate's applicable review
and validation gates. Review briefs should be bounded and identify unverified
items explicitly. A worker finishing is not acceptance: delivery requires
independent review results and controller validation of the exact delivered
integration commit. Any later code change needs applicable gates again.

The human-facing Driver coordinates, relays approvals, and reads evidence. It
does not implement corrections or run the workers' tests. The controller owns
scheduling and authoritative validation; no separate test-running model is
proposed.

## Why one coder

The schema, authoritative Convoy route, intent submission, and targeting
lifecycle are tightly connected. Splitting frontend and backend prematurely
creates contract negotiation and integration work. One end-to-end owner reduces
conflicting edits and duplicate implementations; parallel independent reviews
provide useful concurrency without multiple authors editing the same seams.

Do not initially add separate UX planning, competing architects, a dedicated
test-writing agent, or an integration coder. The interaction contract is already
agreed. Additional roles or parallel implementation lanes need a concrete
justification and an explicitly approved graph change.

## Architecture and verification requirements

- Reuse shared route and formation algorithms with thin order-specific adapters;
  do not introduce a universal order framework or duplicate the existing logic.
- Keep gameplay authority on the server. Preserve root/member-bound edits,
  route limits, stable formation slots, checkpoint semantics, and finite Convoy
  completion as specified.
- Explain added work per entity, intent, and tick. For material tick-cost
  changes, compare p95/p99 tick duration and missed budgets against a baseline
  using the same representative workload, including near-limit routes/groups.
- Select service-free web, engine, schema/protocol, and applicable performance
  checks explicitly. The engine-only local validation default is insufficient.
- Track rendered keyboard/pointer verification separately from mocked input
  tests. Coordinate approved live verification in the integration environment;
  do not start app, engine, or Redis services in worker checkouts or mutate a
  shared game to run tests.

## Current Authorization and Deferred Verification

The human authorized retrying the SAME specification after repairing Tesselate's
advisory handoff. This intake replaces stopped pre-implementation run
63527612-3443-48d2-90d8-db49fb54af59, whose advisory/history remain intact and which
produced no implementation or reviewer commits. Historical merged work is not
changed scope. Do not replay old Move briefs or commits as normative instructions.

The four roles and their review/resource/authorization gates remain unchanged.
Native rendered browser/Pixi, live gameplay and full cross-surface/end-to-end
acceptance are explicitly deferred to later human user testing, not this run's
acceptance gates. Mark them unverified; do not claim a fully verified feature.
Component service-free checks, two independent non-author reviews, exact-SHA
controller validation and material offline tick-cost comparison are NOT waived.
No app/server/engine/Redis services or live-game access in task worktrees.
