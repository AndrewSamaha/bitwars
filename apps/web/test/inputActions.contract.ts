import {
  type EntityActionId,
  gestureId,
  hudKeys,
  isPanCode,
  lookupHudKey,
  lookupStageKey,
  panCodes,
} from "../src/features/input-actions";

type AssertNever<T extends never> = T;

// Compiled by typecheck, not executed. Payload contracts live with the owner.
export function checkInputActionContract(token: "buildOption" | "selectOnly", code: string) {
  const activateEntity = (_id: EntityActionId) => {};
  const panelActions = {
    "build.chooseBlueprint": (_blueprintId: string, _append: boolean) => {},
    "selection.selectOnly": (_entityId: number) => {},
  };
  const build = gestureId("panel", "buildOption");
  panelActions[build]("blueprint", true);
  const id = gestureId("panel", token);
  const _id: "build.chooseBlueprint" | "selection.selectOnly" = id;
  // @ts-expect-error A union token does not prove that Build was recognized.
  const _buildOnly: "build.chooseBlueprint" = id;
  // @ts-expect-error A union does not correlate the ID with any owner's payload.
  panelActions[id](123);
  if (id === "selection.selectOnly") panelActions[id](123);
  // @ts-expect-error Build's owner still requires its append argument.
  panelActions[build]("blueprint");
  // @ts-expect-error Build's owner needs a blueprint ID, not an entity ID.
  panelActions[build](123, false);
  // @ts-expect-error Gesture lookup never accepts owner payloads.
  gestureId("panel", token, { entityId: 123 });
  // @ts-expect-error The minimap drag binding is not a world binding.
  gestureId("world", "drag");
  // @ts-expect-error No identity catalog for top-level controls.
  gestureId("panel", "move");
  // @ts-expect-error No binding for an out-of-scope surface.
  gestureId("entityLink", "activate");

  const keyboardId = lookupHudKey("entity", hudKeys.entity["entity.move"]);
  if (keyboardId) activateEntity(keyboardId);
  // @ts-expect-error Picker gestures are not top-level entity actions.
  activateEntity(build);
  // @ts-expect-error HUD must name one of the fixed scopes.
  lookupHudKey("panel", "m");

  const option = lookupHudKey("option", "b");
  if (option?.id === "picker.optionSlot") {
    type Expected = 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 13;
    type _MissingSlots = AssertNever<Exclude<Expected, typeof option.slot>>;
    type _ExtraSlots = AssertNever<Exclude<typeof option.slot, Expected>>;
  }
  const resource = lookupHudKey("transfer", "9");
  if (resource?.id === "picker.resourceSlot") {
    type Expected = 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8;
    type _MissingSlots = AssertNever<Exclude<Expected, typeof resource.slot>>;
    type _ExtraSlots = AssertNever<Exclude<typeof resource.slot, Expected>>;
  }
  const match = lookupStageKey("?", code);
  if (match?.id === "camera.panLeft") {
    const _code: (typeof panCodes)[keyof typeof panCodes][number] = match.code;
    // @ts-expect-error Physical alias identity is readonly.
    match.code = "KeyA";
  }
  if (isPanCode(code)) {
    const _code: (typeof panCodes)[keyof typeof panCodes][number] = code;
  }
  // @ts-expect-error Default alias tuples are readonly.
  panCodes["camera.panLeft"][0] = "KeyA";
  // @ts-expect-error Default glyphs are readonly.
  hudKeys.entity["entity.move"] = "m";
}
