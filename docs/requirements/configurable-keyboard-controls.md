# Client input action mapping

Status: v1 draft for discussion. Updated: 2026-12-05.

## Goal

Separate how a player acts (keyboard shortcut, UI activation, click, or drag)
from what the game does about it. In v1 the mappings are fixed in code and ship
with the current controls. Players should not notice a change. The mappings
give a later release a place to supply user preferences without changing
action handlers.

## V1 scope

- Add immutable defaults that map keys and scoped gestures to stable client
  action IDs. Action IDs describe behavior, such as `camera.panLeft` or
  `entity.move`, not keys, DOM elements, display labels, or network intent kinds.
- Route existing gameplay shortcuts and the panel, minimap, and world gestures
  below through the same action layer. The lookup is stateless; callers supply
  the active scope and context. Existing owners still decide eligibility and
  execute actions. Do not add an event bus or move game state into the mapping.
- Keep existing keyboard hints in sync with the shipped mapping where hints
  already exist, without changing the UI or its visibility rules.
- Do not add rebinding, a settings UI, conflict editing, mutable profiles,
  storage, or synchronization. Do not add a new state store. Existing runtime
  state, such as which pan keys are held or which picker is open, stays with
  its current owner.

## Shipped keyboard mapping

| Scope | Existing bindings |
| --- | --- |
| Camera | Pan up `W` / `Up`, left `A` / `Left`, down `S` / `Down`, right `D` / `Right`; center on selection `Z`; jump to latest minimap alert `X` |
| Selection and interface | Cycle owned selection `Space`; open and focus terminal `I` |
| Entity actions | Move `M`, Convoy `V`, Escort `E`, Sentry `P`, Assign `A`, Collect `C`, Resupply `H`, Deliver `L`, Transport `O`, Build `B`, Upgrade `U`, Research `T`, Repair `R`, Jettison Cargo `J`, Self-Destruct (open confirmation) `S`, Measure distance `D` |
| Contextual actions | Cancel current gameplay mode with `Escape`; Build, Upgrade, and Collect option slots use `QWETASDFGZXCVB`; Collect nearest uses `N`; resource pickers use `1`-`9` and Deliver uses `A` for Select All |

Picker slot IDs identify the slot, not a blueprint or resource. The active
picker still decides what's in a slot. `Shift` + Build slot still appends a
build. Preserve physical `KeyboardEvent.code` matching for camera and selection
keys and logical `KeyboardEvent.key` matching for Terminal and entity keys.
V1 does not standardize layout, modifier, focus, or repeat behavior. Terminal
text editing and the self-destruct confirmation sequence are local inputs, not
bindings to gameplay actions.

## Keyboard priority

Preserve the current `EntityDetailPanel` and `GameStage` priority after their
existing readiness, focus, and event guards:

1. An active self-destruct confirmation owns its input. Otherwise `Escape`
   cancels an active gameplay mode as it does today.
2. An available Build or Upgrade shortcut can switch into its picker before
   the current picker handles an option key.
3. The active picker claims its existing keys. Preserve the resource picker's
   existing reservations and do not fall through when a claimed option cannot
   run (for example, an unaffordable Build option).
4. An available entity action claims its shortcut, subject to the current
   picker restrictions on Jettison Cargo and Self-Destruct.
5. Camera, selection, and terminal shortcuts handle unclaimed input.

For example, on QWERTY `A` can pan left, open Assign if available, or select all
in the Deliver picker. An unavailable top-level action does not take the key
from the camera. One key press does not dispatch both an entity and a camera
action. Keep the current handling of hold and key release; the lookup does not
track pressed keys or implement new keyboard lifecycle behavior.

## Shipped pointer and UI mapping

The UI or canvas recognizes a gesture before looking up its action. Supply the
surface (entity panel, minimap, or world), the recognized gesture, and the
arguments the action needs, such as a control's action ID, a target entity ID,
a point, or a drag delta. The action layer does not receive raw DOM or Pixi
objects. Button activation keeps its existing UI event path; don't replace it
with a global mouse listener. Each surface retains hit testing, thresholds,
coordinate transforms, gesture tracking, and event ownership.

| Surface | Existing gesture and resolved action |
| --- | --- |
| Entity detail panel | Activating the Move button and pressing the Move shortcut both resolve to `entity.move`. Other action buttons and picker choices use the same handlers as their equivalent shortcuts where those exist. A clicked picker option keeps its concrete option; a keyboard slot is resolved by the current picker. |
| Minimap | A click recenters the camera at the mapped point. A drag moves the camera while keeping the grabbed world point under the pointer. Keep the existing projection and drag anchor. |
| World canvas | A click selects, clears selection, or chooses a target according to current mode and hit. A drag pans the camera, or box-selects with Shift. Keep existing selection modifiers, double-click selection, and targeting gestures. |

A minimap gesture does not fall through to a world click or issue a Move order,
even while Move is active. A drag that started on the minimap continues to use
that surface's existing drag path. A camera drag or box selection is not also a
click-to-target; leave the existing gesture thresholds and release handling in
place. V1 does not change wheel zoom, hover, terminal editing, or other UI
interactions outside these surfaces.

## Action behavior and authority

Once resolved, use the existing action path. Move activation enters targeting
mode and waits for a valid target; it is not itself a target click. The
self-destruct button and shortcut still only open confirmation. Keep existing
visual feedback and eligibility rules, including disabled buttons, picker
options, and stale or visibility-limited targets. Do not change intent payloads,
server checks, or pending, accepted, and rejected feedback. The server remains
authoritative for gameplay outcomes; camera and selection remain client-side.

## Performance

Look up bindings on keyboard, UI activation, and recognized gesture events,
including updates to an active drag. Lookup checks a fixed number of scopes;
it does not add a world scan on pointer motion or a new per-frame pass. An
action can still perform its existing work (for example, box selection scans
rendered entities at release). No server tick work, network changes, or added
I/O.

## Acceptance checks

| Scenario | Pass condition |
| --- | --- |
| Mapping seam | Gameplay handlers consume action IDs and arguments, not raw keyboard or pointer events. Existing shortcut labels read from the same shipped defaults where applicable. |
| UI parity | The Move button and `M` enter the same mode without issuing an order. A subsequent world target click submits the same intent as before. Build button/slot options and disabled controls keep their existing behavior. |
| Minimap ownership | With Move active, click the minimap, then drag from inside it to outside it. The camera follows the existing click and drag behavior; neither gesture selects a world entity or submits an order. |
| World gesture parity | With a valid target under the pointer, distinguish a click from camera drag and Shift-drag using the existing threshold. Only a qualifying target click submits an order. Box selection and double-click selection work as before. |
| Priority | Exercise `A`/`S`/`D` with and without an eligible entity, `A` in Deliver, Build-to-Upgrade switching, and an unaffordable Build slot. The same owner claims the key as before; no second action fires. |
| Key semantics | Verify physical camera/selection bindings and logical Terminal/entity bindings on a layout where they differ. Confirm existing focus guards, tap repeat behavior, pan with either alias, and pan release still work as before. |
| Action parity | Move still waits for a target, `Shift` + Build slot still appends, and Self-Destruct still requires the existing confirmation. Escape still cancels in the existing applicable contexts. The same inputs produce the same intents. |
| Scope | No new screens, settings state, persistence, or server changes. |
