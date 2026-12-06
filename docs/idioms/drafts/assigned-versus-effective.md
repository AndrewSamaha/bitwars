# UX-012 — Distinguish what the player assigned from what the unit is using

When an automatic fallback differs from a persistent assignment, show both rather than silently presenting the fallback as the new assignment. For example, show the assigned depot and the effective drop-off when they differ. [Collection destinations](../../requirements/depot-logistics.md#assigning-collection-destinations)

## Review checks

**Apply to:** an entity details surface for a persistent manual assignment with an automatic fallback. Use distinct, identifiable targets A (assigned) and B (effective).

| Rule | Observable pass condition |
| --- | --- |
| UX-012.a | Force B to take over without editing the assignment. The details show both identities and make it clear which was assigned and which is currently in use. A label that silently relabels B as the assignment fails. |
| UX-012.b | Change or end the fallback while preserving the assignment. The assigned identity remains A, and the effective label follows the current destination or disappears when there is no difference. There is no stale B label. |
| UX-012.c | Clear the manual assignment via the supported control. Once applied, the details identify the destination as automatic and no longer show A as manually assigned. |
