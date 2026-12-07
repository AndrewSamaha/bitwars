# Bitwars design idioms

Use accepted idioms as defaults when designing or reviewing changes. Drafts are proposals, not approved policy. Each idiom has its own file with examples or references and observable review checks. A score describes the audited behavior, not whether the idiom itself is a good design.

## Accepted

- [UX-001 — Entity actions in the EntityDetailsPanel](entity-action-levels.md)
- [One event, multiple cues](one-event-multiple-cues.md)
- [UX-013 — Name the action before handling the input](input-actions-own-routing.md)

## Drafts

- [UX-002 — Select, act, target](drafts/select-act-target.md)
- [UX-003 — Reuse the waypoint gestures](drafts/waypoint-gestures.md)
- [UX-004 — Make pending orders look pending](drafts/pending-orders.md)
- [UX-005 — Show what the selected entity is doing](drafts/show-active-order.md)
- [UX-006 — Explain the blocker and what happens next](drafts/explain-blockers.md)
- [UX-007 — Announce changes, not persistent conditions](drafts/announce-changes.md)
- [UX-008 — Place spatial alerts on the minimap](drafts/spatial-alerts-on-minimap.md)
- [UX-009 — Let text input own the keyboard](drafts/text-input-owns-keyboard.md)
- [UX-010 — Restore the player’s view when they return](drafts/restore-player-view.md)
- [UX-011 — Treat fog-of-war sightings as last known, not live](drafts/last-known-sightings.md)
- [UX-012 — Distinguish what the player assigned from what the unit is using](drafts/assigned-versus-effective.md)

## Scoring an audit

1. Before testing, list the feature surfaces, supported input paths, and applicable scenarios in scope. For each review check in the idiom's file, use one sample per applicable case named in the row. Sample distinct changed flows separately. Record the build, fixture, inputs, and expected outputs; don't drop a failing or untested case from the denominator.
2. Mark each sample **Pass**, **Fail**, **Unverified** (applicable but not observed), or **N/A** (not applicable; give the reason). Pass only when all conditions in that row hold for that sample. Use UI recordings, rendered output, or captured UI events/commands as appropriate. Source inspection can establish which paths exist, but alone does not verify a rendered behavior. For a state change, inspect the first rendered state after the specified trigger is processed; keep unrelated state fixed. This avoids adding a wall-clock SLA to an idiom that does not specify one.
3. Per idiom, let `A = Pass + Fail + Unverified`. Report **correspondence** as `Pass / A` (confirmed lower bound) and **coverage** as `(Pass + Fail) / A`, with counts and failed/unverified rules. If `A = 0`, report N/A. Example: 3 pass, 1 fail, 1 unverified → correspondence 3/5 (60%); coverage 4/5 (80%). Report idioms separately so a high score elsewhere cannot hide a violation.
