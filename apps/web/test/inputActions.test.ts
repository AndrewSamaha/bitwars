import { describe, expect, it } from "vitest";
import {
  gestureId,
  hudKeys,
  isPanCode,
  lookupHudKey,
  lookupStageKey,
  panCodes,
} from "../src/features/input-actions";

const entityDefaults = {
  "entity.move": "m",
  "entity.convoy": "v",
  "entity.escort": "e",
  "entity.sentry": "p",
  "entity.assign": "a",
  "entity.collect": "c",
  "entity.resupply": "h",
  "entity.deliver": "l",
  "entity.transport": "o",
  "entity.build": "b",
  "entity.upgrade": "u",
  "entity.colonize": "y",
  "entity.research": "t",
  "entity.repair": "r",
  "entity.jettisonCargo": "j",
  "entity.selfDestruct": "s",
  "entity.measureDistance": "d",
};

const panDefaults = {
  "camera.panUp": ["KeyW", "ArrowUp"],
  "camera.panLeft": ["KeyA", "ArrowLeft"],
  "camera.panDown": ["KeyS", "ArrowDown"],
  "camera.panRight": ["KeyD", "ArrowRight"],
};

describe("HUD key candidates", () => {
  it("uses the same entity glyphs for hints and logical key matching", () => {
    for (const [id, key] of Object.entries(hudKeys.entity)) {
      const hintGlyph = key.toUpperCase();
      expect(lookupHudKey("entity", hintGlyph.toLowerCase())).toBe(id);
      expect(lookupHudKey("entity", hintGlyph)).toBeUndefined();
    }
  });

  it("matches the defaults used for picker and cancel hints", () => {
    expect(hudKeys).toEqual({
      entity: entityDefaults,
      cancel: "Escape",
      optionSlots: "qwetasdfgzxcvb",
      resourceSlots: "123456789",
      nearest: "n",
      selectAll: "a",
    });
    for (const [slot, key] of [...hudKeys.optionSlots].entries()) {
      expect(lookupHudKey("option", key)).toEqual({ id: "picker.optionSlot", slot });
    }
    for (const [slot, key] of [...hudKeys.resourceSlots].entries()) {
      expect(lookupHudKey("transfer", key)).toEqual({ id: "picker.resourceSlot", slot });
    }
    expect(lookupHudKey("option", hudKeys.nearest)).toEqual({ id: "collect.chooseNearest" });
    expect(lookupHudKey("transfer", hudKeys.selectAll)).toEqual({ id: "deliver.selectAllResources" });
    expect(lookupHudKey("mode", hudKeys.cancel)).toBe("mode.cancel");
  });

  it("preserves B as both the Build shortcut and the last option slot", () => {
    expect(hudKeys.optionSlots[13]?.toUpperCase()).toBe("B");
    expect(hudKeys.optionSlots[14]).toBeUndefined();
    expect(lookupHudKey("option", "b")).toEqual({ id: "picker.optionSlot", slot: 13 });
    expect(lookupHudKey("entity", "b")).toBe("entity.build");
  });

  it("keeps candidate scopes separate without claiming collisions", () => {
    expect(lookupHudKey("entity", "a")).toBe("entity.assign");
    expect(lookupHudKey("option", "a")).toEqual({ id: "picker.optionSlot", slot: 4 });
    expect(lookupHudKey("transfer", "a")).toEqual({ id: "deliver.selectAllResources" });
    expect(lookupHudKey("mode", "a")).toBeUndefined();
    expect(lookupHudKey("mode", "escape")).toBeUndefined();
    expect(lookupHudKey("entity", "Escape")).toBeUndefined();
    expect(lookupHudKey("entity", "n")).toBeUndefined();
    expect(lookupHudKey("transfer", "n")).toBeUndefined();
    expect(lookupHudKey("option", "1")).toBeUndefined();
    expect(lookupHudKey("option", "N")).toBeUndefined();
    expect(Reflect.apply(lookupHudKey, undefined, ["constructor", "a"])).toBeUndefined();
  });

  it("ignores non-string HUD keys without coercing them", () => {
    let coerced = false;
    const optionKey = {
      [Symbol.toPrimitive]: () => {
        coerced = true;
        return "q";
      },
    };
    expect(Reflect.apply(lookupHudKey, undefined, ["option", ["q"]])).toBeUndefined();
    expect(Reflect.apply(lookupHudKey, undefined, ["option", optionKey])).toBeUndefined();
    expect(Reflect.apply(lookupHudKey, undefined, ["transfer", null])).toBeUndefined();
    expect(coerced).toBe(false);
  });

  it("preserves the letter picker's synthetic indexOf matches, not the transfer picker's", () => {
    for (const [key, slot] of [["", 0], ["qwe", 0], ["tasd", 3], ["cvb", 11]] as const) {
      expect(lookupHudKey("option", key)).toEqual({ id: "picker.optionSlot", slot });
    }
    for (const key of ["Q", "qwE", "wa", " q", "q\n"]) {
      expect(lookupHudKey("option", key)).toBeUndefined();
    }
    for (const key of ["", "12", "123456789", "0", "10", "A", " 1", "1\n"]) {
      expect(lookupHudKey("transfer", key)).toBeUndefined();
    }
  });
});

describe("Stage key candidates", () => {
  it("resolves paired codes to one direction while preserving each held alias", () => {
    expect(panCodes).toEqual(panDefaults);
    for (const [id, [letter, arrow]] of Object.entries(panCodes)) {
      expect(isPanCode(letter)).toBe(true);
      expect(isPanCode(arrow)).toBe(true);
      expect(lookupStageKey("?", letter)).toEqual({ id, code: letter });
      expect(lookupStageKey("?", arrow)).toEqual({ id, code: arrow });
    }
    for (const code of ["", "a", "keya", "Space", "KeyZ", "KeyX", "KeyI"]) {
      expect(isPanCode(code)).toBe(false);
    }
  });

  it("prefers logical Terminal input and otherwise matches physical codes only", () => {
    expect(lookupStageKey("i", "Space")).toEqual({ id: "terminal.openAndFocus" });
    expect(lookupStageKey("I", "KeyD")).toEqual({ id: "terminal.openAndFocus" });
    expect(lookupStageKey("I", "")).toEqual({ id: "terminal.openAndFocus" });
    expect(lookupStageKey(" i", "KeyI")).toBeUndefined();
    expect(lookupStageKey("q", "KeyI")).toBeUndefined();
    expect(lookupStageKey("a", "KeyD")).toEqual({ id: "camera.panRight", code: "KeyD" });
    expect(lookupStageKey("a", "Space")).toEqual({ id: "selection.cycleOwned" });
    expect(lookupStageKey("a", "KeyZ")).toEqual({ id: "camera.centerOnSelection" });
    expect(lookupStageKey("a", "KeyX")).toEqual({ id: "camera.jumpToLatestMinimapAlert" });
    for (const key of [" ", "z", "x", "w", "ArrowUp"]) {
      expect(lookupStageKey(key, "KeyQ")).toBeUndefined();
    }
  });
});

describe("recognized gestures", () => {
  it("maps all panel choices, minimap gestures, and world gestures to IDs only", () => {
    for (const [token, id] of [
      ["buildOption", "build.chooseBlueprint"],
      ["upgradeOption", "upgrade.chooseBlueprint"],
      ["researchOption", "research.chooseTechnology"],
      ["collectOption", "collect.chooseResource"],
      ["nearest", "collect.chooseNearest"],
      ["toggleResource", "transfer.toggleResource"],
      ["selectAll", "deliver.selectAllResources"],
      ["automaticDepot", "assign.useAutomaticDepot"],
      ["selectOnly", "selection.selectOnly"],
    ] as const) {
      expect(gestureId("panel", token)).toBe(id);
    }
    expect(gestureId("minimap", "click")).toBe("camera.centerOnPoint");
    expect(gestureId("minimap", "drag")).toBe("camera.centerOnPoint");
    for (const [token, id] of [
      ["panDrag", "camera.panByDrag"],
      ["boxPreview", "selection.previewBox"],
      ["boxRelease", "selection.selectInBox"],
      ["doubleClick", "selection.selectTypeInView"],
      ["selectionTap", "selection.toggleOrReplace"],
      ["clearTap", "selection.clear"],
      ["cancelTap", "mode.cancel"],
      ["destinationTap", "target.setDestination"],
      ["assignTap", "target.assignDepot"],
      ["escortTap", "target.escortLeader"],
      ["transferTap", "target.transferDepot"],
      ["repairTap", "target.repairEntity"],
      ["colonizeTap", "target.colonizePlanet"],
    ] as const) {
      expect(gestureId("world", token)).toBe(id);
    }
  });

  it("has no fallback across surfaces or through inherited properties", () => {
    expect(() => Reflect.apply(gestureId, undefined, ["world", "drag"])).toThrow(TypeError);
    expect(() => Reflect.apply(gestureId, undefined, ["unknown", "click"])).toThrow(TypeError);
    for (const key of ["__proto__", "constructor", "toString", "hasOwnProperty"]) {
      expect(() => Reflect.apply(gestureId, undefined, [key, "click"])).toThrow(TypeError);
      expect(() => Reflect.apply(gestureId, undefined, ["panel", key])).toThrow(TypeError);
      expect(lookupHudKey("entity", key)).toBeUndefined();
      expect(lookupStageKey("?", key)).toBeUndefined();
      expect(isPanCode(key)).toBe(false);
    }
  });

  it("rejects coercible surfaces and tokens without converting them to property keys", () => {
    let coercions = 0;
    const token = {
      [Symbol.toPrimitive]: () => (++coercions === 1 ? "buildOption" : "__proto__"),
    };
    const surface = {
      [Symbol.toPrimitive]: () => {
        coercions++;
        return "panel";
      },
    };
    expect(() => Reflect.apply(gestureId, undefined, ["panel", token])).toThrow(TypeError);
    expect(() => Reflect.apply(gestureId, undefined, [surface, "buildOption"])).toThrow(TypeError);
    expect(coercions).toBe(0);
  });
});

it("freezes default records, alias tuples, and every kind of match at runtime", () => {
  for (const record of [hudKeys, hudKeys.entity, panCodes, ...Object.values(panCodes)]) {
    expect(Object.isFrozen(record)).toBe(true);
  }
  expect(Reflect.set(hudKeys.entity, "entity.move", "k")).toBe(false);
  expect(Reflect.set(panCodes["camera.panLeft"], "0", "KeyK")).toBe(false);
  for (const match of [
    lookupHudKey("option", "q"),
    lookupHudKey("option", "n"),
    lookupHudKey("transfer", "1"),
    lookupHudKey("transfer", "a"),
    lookupStageKey("?", "ArrowLeft"),
    lookupStageKey("?", "Space"),
    lookupStageKey("?", "KeyZ"),
    lookupStageKey("?", "KeyX"),
    lookupStageKey("i", "Space"),
  ]) {
    expect(match).toBeDefined();
    if (!match) continue;
    expect(Object.isFrozen(match)).toBe(true);
    expect(Reflect.set(match, "id", "changed")).toBe(false);
    if ("slot" in match) expect(Reflect.set(match, "slot", 99)).toBe(false);
    if ("code" in match) expect(Reflect.set(match, "code", "KeyK")).toBe(false);
  }
});

it("reserves a collision-free Colonize shortcut and names its own world gesture", () => {
  expect(lookupHudKey("entity", "y")).toBe("entity.colonize");
  expect(lookupHudKey("option", "y")).toBeUndefined();
  expect(lookupHudKey("transfer", "y")).toBeUndefined();
  expect(lookupStageKey("y", "KeyY")).toBeUndefined();
  expect(new Set(Object.values(hudKeys.entity)).size).toBe(Object.keys(hudKeys.entity).length);
  expect(gestureId("world", "colonizeTap")).toBe("target.colonizePlanet");
});
