# Bitwars design idioms

Use accepted idioms as defaults when designing or reviewing changes. Drafts are proposals, not approved policy. Each idiom has its own file with examples or references and observable review checks. A score describes the audited behavior, not whether the idiom itself is a good design.

## Accepted

- [DSGN-001 — Entity actions in the EntityDetailsPanel](entity-action-levels.md)
- [DSGN-002 — Name the action before handling the input](input-actions-own-routing.md)
- [DSGN-003 — One event, multiple cues](one-event-multiple-cues.md)

## Feature contracts

- [Chaining Move, Sentry, and Convoy destinations](chaining-move.md) - Agreed
  behavior for PR #87; Sentry/Convoy parity implementation and verification are
  pending the [follow-up specification](../requirements/destination-chaining.md).
  An agreed contract is not a claim that all modes already implement it.

## Scoring an audit

1. Before testing, list the feature surfaces, supported input paths, and applicable scenarios in scope. For each review check in the idiom's file, use one sample per applicable case named in the row. Sample distinct changed flows separately. Record the build, fixture, inputs, and expected outputs; don't drop a failing or untested case from the denominator.
2. Mark each sample **Pass**, **Fail**, **Unverified** (applicable but not observed), or **N/A** (not applicable; give the reason). Pass only when all conditions in that row hold for that sample. Use UI recordings, rendered output, or captured UI events/commands as appropriate. Source inspection can establish which paths exist, but alone does not verify a rendered behavior. For a state change, inspect the first rendered state after the specified trigger is processed; keep unrelated state fixed. This avoids adding a wall-clock SLA to an idiom that does not specify one.
3. Per idiom, let `A = Pass + Fail + Unverified`. Report **correspondence** as `Pass / A` (confirmed lower bound) and **coverage** as `(Pass + Fail) / A`, with counts and failed/unverified rules. If `A = 0`, report N/A. Example: 3 pass, 1 fail, 1 unverified → correspondence 3/5 (60%); coverage 4/5 (80%). Report idioms separately so a high score elsewhere cannot hide a violation.
