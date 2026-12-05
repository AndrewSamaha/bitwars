# UX-002 — Select, act, target

Select the entity to reveal its available actions, then choose an action before picking a world target. Put intermediate choices in the same bottom HUD area. For staged pickers, let Escape cancel without issuing an order. [Resource transport and delivery](../../requirements/localized_resources.md#deliver-currently-held-resources)

## Review checks

**Apply to:** explicit entity commands that ask for a world target. Only score intermediate choices or cancellation when the flow has those stages. Direct commands and ordinary navigation are not target pickers.

| Rule | Observable pass condition |
| --- | --- |
| UX-002.a | Select an eligible entity: the available action appears in its HUD. Perform the intended target gesture before activating the action: zero orders of that action are submitted. |
| UX-002.b | Activate the action, complete any required intermediate choices, then choose a valid final target: exactly one order per intended actor is submitted, and none before the final target gesture. |
| UX-002.c | At each intermediate choice stage, its decision controls appear in the bottom entity HUD. World targets themselves are picked in the world, not counted as HUD controls. |
| UX-002.d | Press Escape from each incomplete picker stage: the picker stops accepting targets, the prior order is unaffected, and zero new orders are submitted. |
