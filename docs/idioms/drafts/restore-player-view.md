# UX-010 — Restore the player’s view when they return

On refresh or reconnect in the same tab, restore the camera center and zoom for the same player and game run. If there’s no valid saved view, center on owned entities. Remember terminal visibility and width separately as a layout preference. [Session restoration](../../milestones/m5/m5-camera-worldspace-mapux.md#1-client-camera-m51)

## Review checks

**Apply to:** camera bootstrap/reconnect and terminal layout restoration. Use a non-default view with owned entities elsewhere. Compare world-space viewport center (not translation) and zoom. Use exact values when observable; otherwise allow one CSS pixel of reprojection rounding and the display's zoom precision.

| Rule | Observable pass condition |
| --- | --- |
| UX-010.a | For same-tab refresh and same-tab reconnect with the same player/run, the ready view matches the pre-interruption center and zoom. Include a resize case: the same world point remains centered at the new viewport size. |
| UX-010.b | With no valid view for the current player/run, the camera uses normal owned-entity centering instead of the saved location. Test a fresh tab without copied session state, a player change, a run change, and an invalid saved view separately. |
| UX-010.c | For each supported terminal layout, refresh in the same tab and verify identical visibility and width mode. Change player or run in that tab: the terminal layout still restores independently, even when the old camera view does not. |
