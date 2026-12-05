# UX-003 — Reuse the waypoint gestures

In Move and Sentry, click to start or replace the route, Shift-click to append to the end, and Ctrl-click to keep the current leg and replace later destinations. Start on the first destination click without a separate confirmation step, and keep targeting active between successive Shift-clicks. [Move command semantics](../../requirements/navigation-routes-and-sentry.md#command-semantics) · [Sentry UI](../../requirements/navigation-routes-and-sentry.md#milestone-3-sentry-order-and-ui) · [Changelog](../../../CHANGELOG.md#fixed)

## Review checks

**Apply to:** Move and Sentry's world destination gestures. Use a deterministic route with a current leg and future destinations; for Sentry, use a forward leg and track the origin separately. Use destinations that don't require automatic detours, or compare the player-specified destinations rather than planner-inserted legs.

| Rule | Observable pass condition |
| --- | --- |
| UX-003.a | From idle, activate the mode and click one valid point. That click submits the new order with that endpoint; zero confirmation gestures are needed. |
| UX-003.b | With an active route, activate the mode and plain-click a new point. After acceptance, the new endpoint replaces the old player-specified destinations rather than appending to them. For Sentry, the new order may have its own captured origin. |
| UX-003.c | With an active route, Shift-click two distinct points, releasing Shift between clicks without reselecting the action. After acceptance, the current leg and existing destinations are preserved, and the new points occur after them in click order. |
| UX-003.d | With an active route, Ctrl-click a distinct point. After acceptance, the current leg is preserved, the superseded future destinations are gone, and the new point is the endpoint. Sentry's original anchor is preserved. |
