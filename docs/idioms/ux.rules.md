# Measuring Bitwars UX idiom correspondence

Companion to [the UX idioms](ux.md). **UX-001** measures the project author's rule. The other sections are **draft rubrics for review**; they make the current wording testable without treating it as approved policy. A score describes the audited behavior, not whether the idiom itself is a good design.

## Scoring an audit

1. Before testing, list the feature surfaces, supported input paths, and applicable scenarios in scope. For each rule below, use one sample per applicable case named in the row. Sample distinct changed flows separately. Record the build, fixture, inputs, and expected outputs; don't drop a failing or untested case from the denominator.
2. Mark each sample **Pass**, **Fail**, **Unverified** (applicable but not observed), or **N/A** (not applicable; give the reason). Pass only when all conditions in that row hold for that sample. Use UI recordings, rendered output, or captured UI events/commands as appropriate. Source inspection can establish which paths exist, but alone does not verify a rendered behavior. For a state change, inspect the first rendered state after the specified trigger is processed; keep unrelated state fixed. This avoids adding a wall-clock SLA to an idiom that does not specify one.
3. Per idiom, let `A = Pass + Fail + Unverified`. Report **correspondence** as `Pass / A` (confirmed lower bound) and **coverage** as `(Pass + Fail) / A`, with counts and failed/unverified rule IDs. If `A = 0`, report N/A. Example: 3 pass, 1 fail, 1 unverified → correspondence 3/5 (60%); coverage 4/5 (80%). Report idioms separately so a high score elsewhere cannot hide a UX-001 violation.

## UX-001 — Entity actions in the EntityDetailsPanel

**Apply to:** the entity detail panel, for each changed entity/action combination and supported activation path. A *selected* action is a top-level action shown in the panel's selected color, not a hovered control or an order the entity is executing. A one-shot action that issues immediately need not remain selected after dispatch.

| Rule | Observable pass condition |
| --- | --- |
| UX-001.a | With an entity selected, count the top-level actions in its details panel: every action expected for the fixture is present there. Include a fixture that supports both actions in a switch case. |
| UX-001.b | Count top-level actions with the selected color after each activation, switch, and close: the count never exceeds one. With a picker or target mode active, the count is exactly one and the highlighted action owns that mode. A fixture with an executing order and no selected action has zero selected highlights. |
| UX-001.c | For each directed switch involving a changed action (`A → B` and `B → A`), use the button and each supported top-level shortcut in that state. When the second action enters its selection mode, its button is highlighted, the first button is not, and the first action's child controls are no longer shown. Include Collect → Build, Research → Build, Build → Move/Repair/Distance, and Build → Upgrade by shortcut when auditing those paths. |
| UX-001.d | For each action with children, inspect each visible level. Second-level controls are in the action row directly below the top-level row, not mixed into it or separated by an unrelated row. When a selected second-level action exposes third-level controls, those controls appear in the row below their selected parent. Only the selected branch exposes its children; controls may wrap within their group. |

## UX-002 — Select, act, target

**Apply to:** explicit entity commands that ask for a world target. Only score intermediate choices or cancellation when the flow has those stages. Direct commands and ordinary navigation are not target pickers.

| Rule | Observable pass condition |
| --- | --- |
| UX-002.a | Select an eligible entity: the available action appears in its HUD. Perform the intended target gesture before activating the action: zero orders of that action are submitted. |
| UX-002.b | Activate the action, complete any required intermediate choices, then choose a valid final target: exactly one order per intended actor is submitted, and none before the final target gesture. |
| UX-002.c | At each intermediate choice stage, its decision controls appear in the bottom entity HUD. World targets themselves are picked in the world, not counted as HUD controls. |
| UX-002.d | Press Escape from each incomplete picker stage: the picker stops accepting targets, the prior order is unaffected, and zero new orders are submitted. |

## UX-003 — Reuse the waypoint gestures

**Apply to:** Move and Sentry's world destination gestures. Use a deterministic route with a current leg and future destinations; for Sentry, use a forward leg and track the origin separately. Use destinations that don't require automatic detours, or compare the player-specified destinations rather than planner-inserted legs.

| Rule | Observable pass condition |
| --- | --- |
| UX-003.a | From idle, activate the mode and click one valid point. That click submits the new order with that endpoint; zero confirmation gestures are needed. |
| UX-003.b | With an active route, activate the mode and plain-click a new point. After acceptance, the new endpoint replaces the old player-specified destinations rather than appending to them. For Sentry, the new order may have its own captured origin. |
| UX-003.c | With an active route, Shift-click two distinct points, releasing Shift between clicks without reselecting the action. After acceptance, the current leg and existing destinations are preserved, and the new points occur after them in click order. |
| UX-003.d | With an active route, Ctrl-click a distinct point. After acceptance, the current leg is preserved, the superseded future destinations are gone, and the new point is the endpoint. Sentry's original anchor is preserved. |

## UX-004 — Make pending orders look pending

**Apply to:** submitted destinations with a pending preview. Use a fixture that can hold an edit unconfirmed and resolve it independently of the existing route. An HTTP receipt alone does not establish that the route changed.

| Rule | Observable pass condition |
| --- | --- |
| UX-004.a | With confirmation withheld, the first rendered submission state shows the requested waypoint in the yellow pending style, distinguishable from accepted current/future markers visible in the same view. The preview does not replace the accepted route. |
| UX-004.b | Accept the edit and publish the updated route: the resolved preview disappears and the destination is shown in the normal accepted style, not both styles. |
| UX-004.c | Reject the edit without changing the accepted route: its preview disappears and the previously accepted markers remain. |

## UX-005 — Show what the selected entity is doing

**Apply to:** active orders shown in the entity details pane; map checks apply to order types with a spatial route. Only score progress, phase, or current-leg checks if the player-visible state provides that information.

| Rule | Observable pass condition |
| --- | --- |
| UX-005.a | Select one entity with an active order. The pane names the actual order. Replace or finish it while selected: the pane shows the replacement or idle state after the corresponding update, not the previous order. |
| UX-005.b | With a known progress or phase value, the pane shows a matching value at the display's precision or a matching phase label. Change the published value while selected and verify the display follows it. |
| UX-005.c | With at least two visible owned entities on distinct routes, select one, then the other, then deselect. The selected order's route is shown on the world map; unselected routes are not shown by this overlay. The overlay clears on deselect. |
| UX-005.d | For a route with a known current leg and at least one future destination, match the current styling or label to the actual current leg. Future destinations do not use the current-leg indicator. A route without a published cursor must not present a guessed leg as current. |

## UX-006 — Explain the blocker and what happens next

**Apply to:** each player-visible rejection and waiting reason in the audited flow. Before testing, record the expected blocker, affected target/resource when relevant, order disposition, and known next step for each fixture.

| Rule | Observable pass condition |
| --- | --- |
| UX-006.a | Feedback states the actual constraint and identifies the relevant resource or target when one distinguishes the cause. A generic failure, mismatched resource, or raw code without an explanation fails. Exact copy is not scored. |
| UX-006.b | Compare a rejected attempt with an active-but-blocked order: their feedback makes clear which did not start and which is still waiting. A rejection of an attempted change does not say a previous order was canceled if it remains active. |
| UX-006.c | Where the next step is known, the feedback names the player's available recovery or what the unit will do next. Where no next step is known, it does not promise one. |

## UX-007 — Announce changes, not persistent conditions

**Apply to:** HUD notifications about a state transition. List the intended delivery channels per event before testing; an event may be log-only. Use a single affected entity and distinct event occurrences. Count deliveries per occurrence and channel.

| Rule | Observable pass condition |
| --- | --- |
| UX-007.a | For a notice delivered through the HUD, its title, body, and applicable entity focus follow the [shared message convention](../README.md#client-notifications). When shown in both toast and log, both identify the same event and affected entity. If a relevant visible entity is focusable, the provided focus target resolves to it. |
| UX-007.b | Enter a blocked state, then send at least two unchanged updates. Each intended channel gets one entry/alert on entry and zero on unchanged updates. Clear and re-enter the blocked state: the new occurrence is eligible to notify once again. |
| UX-007.c | Change the actual destination once, then send at least two updates that keep it unchanged. The log gets one destination-change entry for the change and zero additional entries for the unchanged updates. |
| UX-007.d | Reconnect with a known historical occurrence and no new occurrence. Count zero new live alerts for that event, even if it appears in history. |

## UX-008 — Place spatial alerts on the minimap

**Apply to:** event kinds explicitly designated to have a spatial alert and visible to the player. Use an in-range fixture away from map edges, with the expected event position different from the current camera center and other plausible event positions.

| Rule | Observable pass condition |
| --- | --- |
| UX-008.a | Trigger each in-scope event kind. A visible minimap ping appears centered on the map projection of the expected event position, within one CSS pixel for rounding. Record the expected source (for example, firing origin rather than target). |
| UX-008.b | Repeat with audio muted. The same visible ping still appears at the expected location; no sound is needed to locate it. |

## UX-009 — Let text input own the keyboard

**Apply to:** gameplay shortcuts that overlap text editing or navigation. Test the terminal and each distinct editable surface in scope. Include a fixture where the gameplay shortcut would otherwise be enabled.

| Rule | Observable pass condition |
| --- | --- |
| UX-009.a | With an editable focused, type a sequence containing the in-scope printable keys and press the in-scope editing/navigation keys. The text and caret behave normally for the field; no gameplay action, world selection change, or camera movement is triggered. |
| UX-009.b | With the game focused and no conflicting action or child shortcut active, hold each WASD and arrow key in turn. The camera moves in the corresponding direction during a rendered update and stops after keyup. |
| UX-009.c | Start panning, then move focus into an editable before releasing the key. The camera stops panning while the editable owns focus. |

## UX-010 — Restore the player's view when they return

**Apply to:** camera bootstrap/reconnect and terminal layout restoration. Use a non-default view with owned entities elsewhere. Compare world-space viewport center (not translation) and zoom. Use exact values when observable; otherwise allow one CSS pixel of reprojection rounding and the display's zoom precision.

| Rule | Observable pass condition |
| --- | --- |
| UX-010.a | For same-tab refresh and same-tab reconnect with the same player/run, the ready view matches the pre-interruption center and zoom. Include a resize case: the same world point remains centered at the new viewport size. |
| UX-010.b | With no valid view for the current player/run, the camera uses normal owned-entity centering instead of the saved location. Test a fresh tab without copied session state, a player change, a run change, and an invalid saved view separately. |
| UX-010.c | For each supported terminal layout, refresh in the same tab and verify identical visibility and width mode. Change player or run in that tab: the terminal layout still restores independently, even when the old camera view does not. |

## UX-011 — Treat fog-of-war sightings as last known, not live

**Apply to:** each player-facing surface that shows remembered entities. Inventory which surfaces and entity types retain a marker; don't require a world sprite for a type whose world presentation hides it under fog. Keep the viewer's map transform fixed or compare world coordinates.

| Rule | Observable pass condition |
| --- | --- |
| UX-011.a | See an entity, then lose vision. On surfaces that retain sightings, its marker stays at the last observed position when it moves unseen. It does not move, reflect hidden changes, or appear as a live sighting. |
| UX-011.b | Destroy the entity while unseen and keep the last observed location out of coverage. The retained marker does not disappear because of the unseen destruction. |
| UX-011.c | Reacquire the live entity at a different position: its current sighting replaces the remembered marker for that ID. No duplicate remains on the same surface. |
| UX-011.d | When destruction is witnessed, or the last observed location is observed empty and the entity is not seen elsewhere, the stale marker clears. Test both legitimate removal paths. |

## UX-012 — Distinguish what the player assigned from what the unit is using

**Apply to:** an entity details surface for a persistent manual assignment with an automatic fallback. Use distinct, identifiable targets A (assigned) and B (effective).

| Rule | Observable pass condition |
| --- | --- |
| UX-012.a | Force B to take over without editing the assignment. The details show both identities and make it clear which was assigned and which is currently in use. A label that silently relabels B as the assignment fails. |
| UX-012.b | Change or end the fallback while preserving the assignment. The assigned identity remains A, and the effective label follows the current destination or disappears when there is no difference. There is no stale B label. |
| UX-012.c | Clear the manual assignment via the supported control. Once applied, the details identify the destination as automatic and no longer show A as manually assigned. |
