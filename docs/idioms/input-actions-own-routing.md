# DSGN-002 — Name the action before handling the input

Keyboard shortcuts, panel controls, and canvas gestures should resolve to a
stable client action ID before any owner acts on them. The action ID names the
player's intent; the owner that receives it still decides eligibility, arguments,
and execution. [Client input action mapping](../requirements/configurable-keyboard-controls.md)

Reuse the existing layer in `apps/web/src/features/input-actions/` rather than
adding another key table or a per-control mapping:

- `hudKeys`, `panCodes`: the single immutable list of shipped bindings.
- `lookupHudKey(scope, key)`: entity, Escape, picker-slot, and transfer keys.
- `lookupStageKey(exactKey, physicalCode)` / `isPanCode`: Stage keys and holds.
- `gestureId(surface, recognized)`: a gesture the UI or canvas has already
  classified, such as `panel/buildOption`, `minimap/drag`, or
  `world/destinationTap`.

```ts
import { lookupHudKey, gestureId } from "@/features/input-actions";

// Keyboard: match, then let the HUD decide whether this action can claim the key.
const id = lookupHudKey("entity", event.key.toLowerCase());

// A panel control already carries its EntityActionId; a clicked picker option
// uses the same ID its keyboard slot resolves to.
// The control and its shortcut both pass the same EntityActionId to one executor.
const controlId = action.id;
const optionId = gestureId("panel", "buildOption"); // -> "build.chooseBlueprint"

// Stage classifies the pointer gesture first; the action layer only names it.
const targetId = gestureId("world", "destinationTap");
```

Owners keep their arguments typed. Do not build a central payload schema, a
registration API, or a new state store to move data between them. Preserve the
current event ownership: the HUD keeps its capture listener, Stage keeps its
bubble listener and held-key tracking, canvas code keeps hit testing, thresholds,
projection, and drag lifetime, and intent submission stays with the intent queue.

## Review checks

**Apply to:** a new or changed keyboard shortcut, HUD control, minimap gesture,
or world gesture. Include at least one control that has both a key and a button,
one context-dependent key, and one gesture that must not fall through to the
world.

| Rule | Observable pass condition |
| --- | --- |
| DSGN-002.a | The binding fact appears once in `defaults.ts` (or a replacement single source), and the control, hint, and key path all read it from there. Adding an alias or changing a key does not require editing more than that source and the owner's argument wiring. |
| DSGN-002.b | Activating a panel control and pressing its shortcut invoke the same action ID and the same owner entry point. Neither sends an order until the owner's existing target and eligibility rules allow it. |
| DSGN-002.c | A context-dependent key resolves through the documented priority: the same key press produces exactly one claim, and an unavailable higher-priority action does not consume it. Show one case where the key reaches a lower scope and one where the higher scope wins. |
| DSGN-002.d | No new routing state, listener, registry, or binding table is introduced. Hold and release behavior, focus guards, capture/bubble order, gesture recognition, and per-event cost remain with their current owners. |
| DSGN-002.e | Verify the change in a rendered session as well as in tests: use real keyboard input for the capture/bubble claim and a real pointer gesture for the canvas path. Modeled synthetic events may characterize behavior but do not by themselves establish delivery. |
