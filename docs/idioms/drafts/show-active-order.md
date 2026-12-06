# UX-005 — Show what the selected entity is doing

Use the entity details pane for its active order and meaningful progress or phase. For route orders, show spatial details on the world map for the selected owned entity, not every unit at once. Distinguish the current leg from future destinations when both are known. [Active intent UI](../../milestones/m8b-intent-ui.md#ui-surfaces-m8b) · [Sentry UI](../../requirements/navigation-routes-and-sentry.md#milestone-3-sentry-order-and-ui) · [Selected routes](../../../CHANGELOG.md#added)

## Review checks

**Apply to:** active orders shown in the entity details pane; map checks apply to order types with a spatial route. Only score progress, phase, or current-leg checks if the player-visible state provides that information.

| Rule | Observable pass condition |
| --- | --- |
| UX-005.a | Select one entity with an active order. The pane names the actual order. Replace or finish it while selected: the pane shows the replacement or idle state after the corresponding update, not the previous order. |
| UX-005.b | With a known progress or phase value, the pane shows a matching value at the display's precision or a matching phase label. Change the published value while selected and verify the display follows it. |
| UX-005.c | With at least two visible owned entities on distinct routes, select one, then the other, then deselect. The selected order's route is shown on the world map; unselected routes are not shown by this overlay. The overlay clears on deselect. |
| UX-005.d | For a route with a known current leg and at least one future destination, match the current styling or label to the actual current leg. Future destinations do not use the current-leg indicator. A route without a published cursor must not present a guessed leg as current. |
