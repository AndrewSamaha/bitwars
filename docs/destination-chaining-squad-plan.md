# Destination chaining: proposed Tesselate squad

Status: Proposed squad and execution plan; not launch approval.
Specification: [Destination chaining parity](requirements/destination-chaining.md).
Workflow: [Delegated development with Tesselate](tesselate-workflow.md).
Delivery: additional commits on `fix/chaining-move` in
[PR #87](https://github.com/AndrewSamaha/bitwars/pull/87), preserving existing
history rather than opening a replacement PR.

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
                            Approved rendered verification
                                            |
                               Additional PR #87 commits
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

## Prerequisites before launch

1. Commit the agreed documentation before worker handoff. Preserve all current
   specification edits; do not silently copy uncommitted state into a run.
2. Inspect the earlier Tesselate run and establish a supported continuation or
   base strategy that preserves PR #87's history and exact-commit validation.
   Do not assume the old run is resumable, reset its budgets, or silently start
   over from `main` without the existing PR changes. New runs must obey the
   clean, synced `main` base policy.
3. Agree on the explicit cross-surface validation command or checked-in entry
   point, the performance evidence required, and the rendered verification
   arrangement.
4. Confirm the squad, model selections, resource limits, and graph. Use
   `supervision: {enabled: true}` for a new supervised run and keep the Driver
   responsive through detached execution and bounded status snapshots.

Saving this proposal does not authorize dispatch, implementation, publication,
or any live-game operation.
