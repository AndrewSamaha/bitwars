# UX-007 — Announce changes, not persistent conditions

Use the shared HUD message convention for toasts and log entries so notices describe the same event consistently and carry entity focus when relevant. Notify on entering a blocked state or on an actual destination change; don’t repeat the toast while nothing changes or replay old events as live alerts on reconnect. [Client notifications](../../README.md#client-notifications) · [Collection destinations](../../requirements/depot-logistics.md#assigning-collection-destinations) · [Gameplay event history](../../requirements/gameplay-event-history.md#goal-and-scope)

## Review checks

**Apply to:** HUD notifications about a state transition. List the intended delivery channels per event before testing; an event may be log-only. Use a single affected entity and distinct event occurrences. Count deliveries per occurrence and channel.

| Rule | Observable pass condition |
| --- | --- |
| UX-007.a | For a notice delivered through the HUD, its title, body, and applicable entity focus follow the [shared message convention](../../README.md#client-notifications). When shown in both toast and log, both identify the same event and affected entity. If a relevant visible entity is focusable, the provided focus target resolves to it. |
| UX-007.b | Enter a blocked state, then send at least two unchanged updates. Each intended channel gets one entry/alert on entry and zero on unchanged updates. Clear and re-enter the blocked state: the new occurrence is eligible to notify once again. |
| UX-007.c | Change the actual destination once, then send at least two updates that keep it unchanged. The log gets one destination-change entry for the change and zero additional entries for the unchanged updates. |
| UX-007.d | Reconnect with a known historical occurrence and no new occurrence. Count zero new live alerts for that event, even if it appears in history. |
