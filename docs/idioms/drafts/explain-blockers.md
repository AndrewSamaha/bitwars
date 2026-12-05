# UX-006 — Explain the blocker and what happens next

Name the relevant constraint, resource, or target instead of giving a generic failure. Distinguish an order that was rejected from one that is still active but waiting, and say what will happen next when known. [Intent feedback](../../requirements/entity-intents.md#ux-and-controls) · [Collection destinations](../../requirements/depot-logistics.md#assigning-collection-destinations)

## Review checks

**Apply to:** each player-visible rejection and waiting reason in the audited flow. Before testing, record the expected blocker, affected target/resource when relevant, order disposition, and known next step for each fixture.

| Rule | Observable pass condition |
| --- | --- |
| UX-006.a | Feedback states the actual constraint and identifies the relevant resource or target when one distinguishes the cause. A generic failure, mismatched resource, or raw code without an explanation fails. Exact copy is not scored. |
| UX-006.b | Compare a rejected attempt with an active-but-blocked order: their feedback makes clear which did not start and which is still waiting. A rejection of an attempted change does not say a previous order was canceled if it remains active. |
| UX-006.c | Where the next step is known, the feedback names the player's available recovery or what the unit will do next. Where no next step is known, it does not promise one. |
