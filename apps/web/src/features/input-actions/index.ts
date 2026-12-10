import { hudKeys, panCodes } from "./defaults";

export { hudKeys, panCodes };
export type EntityActionId = keyof typeof hudKeys.entity;

const cancelId = "mode.cancel";
const nearestMatch = Object.freeze({ id: "collect.chooseNearest" } as const);
const selectAllMatch = Object.freeze({ id: "deliver.selectAllResources" } as const);

const entityByKey: ReadonlyMap<string, EntityActionId> = new Map(
  (Object.keys(hudKeys.entity) as EntityActionId[]).map((id) => [hudKeys.entity[id], id] as const),
);

// Accumulate the zero-based indices of the shipped key string as a literal union.
type SlotIndex<Keys extends string, Slots extends number[] = []> =
  Keys extends `${infer _First}${infer Rest}`
    ? SlotIndex<Rest, [...Slots, Slots["length"]]>
    : Slots[number];

function slotMatches<Keys extends string, Id extends string>(keys: Keys, id: Id) {
  return Object.freeze(
    Array.from({ length: keys.length }, (_, slot) =>
      Object.freeze({ id, slot: slot as SlotIndex<Keys> }),
    ),
  );
}

const optionMatches = slotMatches(hudKeys.optionSlots, "picker.optionSlot");
const resourceMatches = slotMatches(hudKeys.resourceSlots, "picker.resourceSlot");
type OptionMatch = (typeof optionMatches)[number] | typeof nearestMatch;
type TransferMatch = (typeof resourceMatches)[number] | typeof selectAllMatch;

/** Match only within the given scope; callers decide priority and whether to claim. */
export function lookupHudKey(scope: "mode", exactKey: string): typeof cancelId | undefined;
export function lookupHudKey(scope: "entity", lowerKey: string): EntityActionId | undefined;
export function lookupHudKey(scope: "option", lowerKey: string): OptionMatch | undefined;
export function lookupHudKey(scope: "transfer", lowerKey: string): TransferMatch | undefined;
export function lookupHudKey(scope: "mode" | "entity" | "option" | "transfer", key: string) {
  if (typeof key !== "string") return undefined;
  switch (scope) {
    case "mode":
      return key === hudKeys.cancel ? cancelId : undefined;
    case "entity":
      return entityByKey.get(key);
    case "option": {
      if (key === hudKeys.nearest) return nearestMatch;
      // The old picker uses indexOf, including for synthetic empty or substring keys.
      const slot = hudKeys.optionSlots.indexOf(key);
      return slot >= 0 ? optionMatches[slot] : undefined;
    }
    case "transfer": {
      if (key === hudKeys.selectAll) return selectAllMatch;
      if (key.length !== 1) return undefined;
      const slot = hudKeys.resourceSlots.indexOf(key);
      return slot >= 0 ? resourceMatches[slot] : undefined;
    }
  }
}

type PanId = keyof typeof panCodes;
type PanCode = (typeof panCodes)[PanId][number];
type PanMatch = Readonly<{ id: PanId; code: PanCode }>;
type StageTapMatch = Readonly<{
  id: "camera.centerOnSelection" | "camera.jumpToLatestMinimapAlert"
    | "selection.cycleOwned" | "terminal.openAndFocus";
}>;
type StageMatch = PanMatch | StageTapMatch;

const panByCode: ReadonlyMap<string, PanMatch> = new Map(
  (Object.keys(panCodes) as PanId[]).flatMap((id) =>
    panCodes[id].map((code) => [code, Object.freeze({ id, code })] as const),
  ),
);
const stageTapByCode: ReadonlyMap<string, StageTapMatch> = new Map<string, StageTapMatch>([
  ["Space", Object.freeze({ id: "selection.cycleOwned" } as const)],
  ["KeyZ", Object.freeze({ id: "camera.centerOnSelection" } as const)],
  ["KeyX", Object.freeze({ id: "camera.jumpToLatestMinimapAlert" } as const)],
]);
const terminalMatch = Object.freeze({ id: "terminal.openAndFocus" } as const);

export function lookupStageKey(exactKey: string, physicalCode: string): StageMatch | undefined {
  if (exactKey === "i" || exactKey === "I") return terminalMatch;
  return stageTapByCode.get(physicalCode) ?? panByCode.get(physicalCode);
}

export function isPanCode(code: string): code is PanCode {
  return panByCode.has(code);
}

const gestureDefaults = Object.freeze({
  panel: Object.freeze({
    buildOption: "build.chooseBlueprint",
    upgradeOption: "upgrade.chooseBlueprint",
    researchOption: "research.chooseTechnology",
    collectOption: "collect.chooseResource",
    nearest: nearestMatch.id,
    toggleResource: "transfer.toggleResource",
    selectAll: selectAllMatch.id,
    automaticDepot: "assign.useAutomaticDepot",
    selectOnly: "selection.selectOnly",
  } as const),
  minimap: Object.freeze({
    click: "camera.centerOnPoint",
    drag: "camera.centerOnPoint",
  } as const),
  world: Object.freeze({
    panDrag: "camera.panByDrag",
    boxPreview: "selection.previewBox",
    boxRelease: "selection.selectInBox",
    doubleClick: "selection.selectTypeInView",
    selectionTap: "selection.toggleOrReplace",
    clearTap: "selection.clear",
    cancelTap: cancelId,
    destinationTap: "target.setDestination",
    assignTap: "target.assignDepot",
    escortTap: "target.escortLeader",
    transferTap: "target.transferDepot",
    repairTap: "target.repairEntity",
    colonizeTap: "target.colonizePlanet",
  } as const),
});

type Gestures = typeof gestureDefaults;

export function gestureId<S extends keyof Gestures, G extends keyof Gestures[S]>(
  surface: S,
  recognized: G,
): Gestures[S][G] {
  if (
    typeof surface !== "string" ||
    typeof recognized !== "string" ||
    !Object.hasOwn(gestureDefaults, surface) ||
    !Object.hasOwn(gestureDefaults[surface], recognized)
  ) {
    throw new TypeError("Unknown input gesture");
  }
  return gestureDefaults[surface][recognized];
}
