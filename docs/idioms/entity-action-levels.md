# DSGN-001 — Entity actions in the EntityDetailsPanel

Entity actions are organized into levels. When an entity is selected, its top-level actions are shown in the EntityDetailsPanel. Only one top-level action can be selected/highlighted at a time. If one action is selected/highlighted, selecting a second highlights that second action and unhighlights the first action. Only one top-level entity action selected at a time, as shown by a highlighted color. Some actions have child actions (second- and third-level actions), and those are displayed on the row below the selected action.

## Review checks

**Apply to:** the entity detail panel, for each changed entity/action combination and supported activation path. A *selected* action is a top-level action shown in the panel's selected color, not a hovered control or an order the entity is executing. A one-shot action that issues immediately need not remain selected after dispatch.

| Rule | Observable pass condition |
| --- | --- |
| DSGN-001.a | With an entity selected, count the top-level actions in its details panel: every action expected for the fixture is present there. Include a fixture that supports both actions in a switch case. |
| DSGN-001.b | Count top-level actions with the selected color after each activation, switch, and close: the count never exceeds one. With a picker or target mode active, the count is exactly one and the highlighted action owns that mode. A fixture with an executing order and no selected action has zero selected highlights. |
| DSGN-001.c | For each directed switch involving a changed action (`A → B` and `B → A`), use the button and each supported top-level shortcut in that state. When the second action enters its selection mode, its button is highlighted, the first button is not, and the first action's child controls are no longer shown. Include Collect → Build, Research → Build, Build → Move/Repair/Distance, and Build → Upgrade by shortcut when auditing those paths. |
| DSGN-001.d | For each action with children, inspect each visible level. Second-level controls are in the action row directly below the top-level row, not mixed into it or separated by an unrelated row. When a selected second-level action exposes third-level controls, those controls appear in the row below their selected parent. Only the selected branch exposes its children; controls may wrap within their group. |
