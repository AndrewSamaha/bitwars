# Keyboard action mapping

Status: v1 draft for discussion. Updated: 2026-12-05.

## Goal

Separate which key was pressed from what the game does about it. In v1 the
mapping is fixed in code and ships with the current controls. Players should
not notice a change. The mapping gives a later release a place to supply user
preferences without changing action handlers.

## V1 scope

- Add an immutable default mapping from keyboard input to stable client action
  IDs. Action IDs describe behavior, such as `camera.panLeft` or `entity.move`,
  not keys, display labels, or network intent kinds.
- Route existing gameplay shortcuts through that mapping. A pure lookup can
  return candidates by scope; the input handlers use current gameplay context
  to decide which candidate, if any, handles the event. The mapping does not
  own selection, picker state, eligibility, or action dispatch.
- Keep existing keyboard hints in sync with the shipped mapping where hints
  already exist, without changing the UI or its visibility rules.
- Do not add rebinding, a settings UI, conflict editing, mutable profiles,
  storage, or synchronization. Do not add a new state store. Existing runtime
  state, such as which pan keys are held or which picker is open, stays with
  its current owner.

## Shipped mapping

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

## Routing and behavior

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

Once resolved, a shortcut calls the same existing action path as before. Move
still enters targeting mode and waits for a target; the self-destruct shortcut
still opens confirmation and cannot confirm it. No changes to pointer gestures,
intent payloads, server checks, or pending, accepted, rejected, stale, and
visibility-limited feedback. The server remains authoritative for outcomes.

## Performance

Look up bindings on keyboard events, using a fixed number of scopes and current
eligibility checks. No new world scan or per-frame work. An action can still
perform its existing work after dispatch (for example, cycling owned selection
scans client entities). No server tick work, network changes, or added I/O.

## Acceptance checks

| Scenario | Pass condition |
| --- | --- |
| Mapping seam | Gameplay handlers consume action IDs or picker slots from the shipped mapping instead of deciding which raw key invokes each gameplay action. Existing shortcut labels read from the same defaults where applicable. |
| Priority | Exercise `A`/`S`/`D` with and without an eligible entity, `A` in Deliver, Build-to-Upgrade switching, and an unaffordable Build slot. The same owner claims the key as before; no second action fires. |
| Key semantics | Verify physical camera/selection bindings and logical Terminal/entity bindings on a layout where they differ. Confirm existing focus guards, tap repeat behavior, pan with either alias, and pan release still work as before. |
| Action parity | Move still waits for a target, `Shift` + Build slot still appends, and Self-Destruct still requires the existing confirmation. Escape still cancels in the existing applicable contexts. The same inputs produce the same intents. |
| Scope | No new screens, settings state, persistence, or server changes. |
