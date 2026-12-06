# UX-004 — Make pending orders look pending

Show immediate feedback for a submitted destination without making it look accepted. Use yellow markers for pending waypoints and the normal current/future markers once accepted. Clear a rejected preview without hiding a route that is still active. [Route feedback](../../requirements/navigation-routes-and-sentry.md#browser-cutover-increment) · [Browser cutover](../../requirements/navigation-routes-and-sentry.md#browser-cutover)

## Review checks

**Apply to:** submitted destinations with a pending preview. Use a fixture that can hold an edit unconfirmed and resolve it independently of the existing route. An HTTP receipt alone does not establish that the route changed.

| Rule | Observable pass condition |
| --- | --- |
| UX-004.a | With confirmation withheld, the first rendered submission state shows the requested waypoint in the yellow pending style, distinguishable from accepted current/future markers visible in the same view. The preview does not replace the accepted route. |
| UX-004.b | Accept the edit and publish the updated route: the resolved preview disappears and the destination is shown in the normal accepted style, not both styles. |
| UX-004.c | Reject the edit without changing the accepted route: its preview disappears and the previously accepted markers remain. |
