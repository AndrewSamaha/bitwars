import { act } from "react";
import { describe, expect, it, vi } from "vitest";
import { mountStage, unit } from "./fixtures/stageInputFixture";
import { gestureId, isPanCode, lookupStageKey } from "@/features/input-actions";
import { COMMAND_FEEDBACK_EVENT, ENTITY_UNDER_ATTACK_EVENT } from "@/features/gamestate/events";
import { minimapOffsetToWorld } from "@/features/pixijs/utils/minimap";

type Stage = Awaited<ReturnType<typeof mountStage>>;
const start = { x: 220, y: 145 };
const destination = { x: 1280, y: 800 };
const cameraCenter = { x: 12800, y: 5760 }; // screen midpoint (400, 300) through the fixture camera
const disk = { x: 690, y: 110 };
const depot = () => unit(3, 1408, 800, { entity_type_id: "depot", health: 100 });
const cameraPosition = (h: Stage) => [h.world.position.x, h.world.position.y];
const orders = (h: Stage) => Object.entries(h.queue)
  .filter(([name]) => name.startsWith("handle"))
  .flatMap(([, command]) => vi.mocked(command).mock.calls);

async function tap(h: Stage, point = start, child?: ReturnType<typeof unit>) {
  await h.pointer("pointerdown", point, { child });
  await h.pointer("pointerup", point);
}

function expectCenterAt(h: Stage, x: number, y: number) {
  expect(h.world.position.x).toBeCloseTo(400 - x / 64);
  expect(h.world.position.y).toBeCloseTo(300 - y / 32);
}

const offsetAt = ({ x, y }: typeof disk) => minimapOffsetToWorld(x - disk.x, y - disk.y, 100, 45_000);

describe("Stage window listeners", () => {
  it.each([
    ["a", "KeyA", "ArrowLeft", 4, 0],
    ["s", "KeyS", "ArrowDown", 0, -4],
    ["d", "KeyD", "ArrowRight", -4, 0],
    ["w", "KeyW", "ArrowUp", 0, 4],
  ] as const)("pans once for both aliases of %s and releases each physical code independently", async (logical, letter, arrow, dx, dy) => {
    const h = await mountStage();
    const down = h.windowRegistrations.mock.calls.filter(([event]) => event === "keydown");
    expect(down).toHaveLength(1);
    expect(down[0]![2]).toBeUndefined(); // Stage registers in bubble phase.
    expect(await h.key("keydown", logical, letter, { claimed: true })).toBe(true);
    await h.tick();
    expect(cameraPosition(h)).toEqual([200, 120]);

    expect(await h.key("keydown", "unrelated", letter, { ctrlKey: true })).toBe(true);
    expect(await h.key("keydown", arrow, arrow, { metaKey: true, altKey: true })).toBe(true);
    await h.tick();
    expect(cameraPosition(h)).toEqual([200 + dx, 120 + dy]);

    h.focus("input");
    await h.key("keydown", logical, letter, { repeat: true, claimed: true });
    await h.key("keyup", "i", letter, { claimed: true });
    await h.tick();
    expect(cameraPosition(h)).toEqual([200 + 2 * dx, 120 + 2 * dy]);
    h.connect(false);
    await h.key("keyup", "other layout", arrow);
    h.connect(true);
    await h.tick();
    expect(cameraPosition(h)).toEqual([200 + 2 * dx, 120 + 2 * dy]);
  });

  it("keeps opposing cancellation, normalized diagonals and readiness clearing without a frame lookup", async () => {
    const h = await mountStage();
    await h.pointer("pointermove", start);
    expect(gestureId).not.toHaveBeenCalled();
    expect(h.query).not.toHaveBeenCalled();
    expect(h.world.toLocal).not.toHaveBeenCalled();
    expect(h.minimap.toLocal).toHaveBeenCalledTimes(1); // Existing measurement suppression.
    await h.key("keydown", "a", "KeyD");
    await h.key("keydown", "a", "KeyA");
    await h.tick();
    expect(cameraPosition(h)).toEqual([200, 120]);
    await h.key("keyup", "a", "KeyD");
    await h.key("keydown", "w", "ArrowUp");
    vi.mocked(lookupStageKey).mockClear();
    vi.mocked(isPanCode).mockClear();
    await h.tick(20);
    expect(h.world.position.x).toBeCloseTo(200 + 8 / Math.sqrt(2));
    expect(h.world.position.y).toBeCloseTo(120 + 8 / Math.sqrt(2));
    expect(lookupStageKey).not.toHaveBeenCalled();
    expect(isPanCode).not.toHaveBeenCalled();
    expect(gestureId).not.toHaveBeenCalled();

    await h.ready(false);
    expect(await h.key("keydown", "s", "KeyS")).toBe(false);
    const resting = cameraPosition(h);
    await h.tick();
    await h.ready(true);
    await h.tick();
    expect(cameraPosition(h)).toEqual(resting);
  });

  it("gives exact logical I priority over Space and pan, and preserves the Stage focus and repeat rules", async () => {
    const h = await mountStage(unit(1));
    const focus = vi.fn();
    const input = Object.assign(new HTMLInputElement(), { focus });
    h.hud.refs.inputRef.current = input;
    await act(async () => h.hud.actions.setTerminalOpen(false));
    h.focus("textarea");
    expect(await h.key("keydown", "i", "KeyA")).toBe(false);
    expect(await h.key("keydown", "a", "KeyA")).toBe(false);
    expect(h.raf).toHaveLength(0);
    h.focus("contenteditable"); // Stage intentionally only checks input/textarea.
    h.connect(false);
    expect(await h.key("keydown", "I", "Space")).toBe(false);
    h.connect(true);
    expect(await h.key("keydown", "I", "Space", { repeat: true, ctrlKey: true })).toBe(true);
    expect(await h.key("keydown", "i", "KeyD", { shiftKey: true, metaKey: true })).toBe(true);
    expect(await h.key("keydown", "ı", "KeyI")).toBe(false);
    expect(h.hud.selectors.isTerminalOpen).toBe(true);
    expect(h.hud.selectors.selectedEntities).toEqual([]);
    expect(focus).not.toHaveBeenCalled();
    expect(h.raf).toHaveLength(2);
    for (const cb of h.raf) cb(0);
    expect(focus).toHaveBeenCalledTimes(2);
    await h.tick();
    expect(cameraPosition(h)).toEqual([200, 120]);
  });

  it("centers and cycles on physical codes without claiming missing positions or candidates", async () => {
    const one = unit(1);
    const two = unit(2, 0, 0, { pos: undefined });
    const h = await mountStage(one, two, unit(3, 0, 0, { owner_player_id: "them" }));
    expect(await h.key("keydown", "z", "KeyW", { claimed: true })).toBe(true);
    expect(await h.key("keydown", "z", "KeyY")).toBe(false);
    expect(await h.key("keydown", "?", "KeyZ")).toBe(false);
    expect(await h.key("keydown", "?", "Space")).toBe(true);
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);
    expect(await h.key("keydown", "?", "KeyZ", { repeat: true })).toBe(true);
    expectCenterAt(h, one.pos!.x, one.pos!.y);
    expect(await h.key("keydown", "?", "Space", { repeat: true })).toBe(true);
    expect(h.hud.selectors.selectedEntities).toEqual(["2"]);
    expect(await h.key("keydown", "?", "KeyZ")).toBe(false);
    await h.key("keydown", "?", "Space");
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);
    h.game.world.remove(one);
    h.game.world.remove(two);
    expect(await h.key("keydown", "?", "Space")).toBe(false);
  });

  it("jumps to the stored ping position but only selects a still-owned entity", async () => {
    const owned = unit(1);
    const other = unit(2, 30, 40, { owner_player_id: "them" });
    const h = await mountStage(owned, other);
    expect(await h.key("keydown", "x", "KeyX")).toBe(false);
    await h.dispatch(ENTITY_UNDER_ATTACK_EVENT, other);
    expect(await h.key("keydown", "x", "KeyQ")).toBe(false);
    expect(await h.key("keydown", "?", "KeyX")).toBe(true);
    expectCenterAt(h, 30, 40);
    expect(h.hud.selectors.selectedEntities).toEqual([]);
    await h.dispatch(ENTITY_UNDER_ATTACK_EVENT, { id: 1, pos: { x: 75, y: 100 } });
    expect(await h.key("keydown", "?", "KeyX")).toBe(true);
    expectCenterAt(h, 75, 100); // Not the current entity position.
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);
    await h.select();
    h.game.world.remove(owned);
    expect(await h.key("keydown", "?", "KeyX")).toBe(true);
    expect(h.hud.selectors.selectedEntities).toEqual([]);
    await h.dispatch(ENTITY_UNDER_ATTACK_EVENT, { pos: { x: 22, y: 33 } });
    expect(await h.key("keydown", "?", "KeyX")).toBe(true);
    expectCenterAt(h, 22, 33);
    expect(h.hud.selectors.selectedEntities).toEqual([]);
  });
});

describe("minimap down owns the gesture", () => {
  it.each([{ x: 740, y: 130 }, { x: 790, y: 110 }])("recenters a tap, including the disk rim, without world work in Move at %j", async (point) => {
    const underMap = unit(2, (point.x - 200) * 64, (point.y - 120) * 32);
    const h = await mountStage(unit(1), underMap);
    await h.select("1");
    await h.setMode("Move");
    await tap(h, point, underMap);
    const offset = offsetAt(point);
    expectCenterAt(h, cameraCenter.x + offset.x, cameraCenter.y + offset.y);
    expect(h.world.position.set).toHaveBeenCalledTimes(1);
    expect(h.world.toLocal).toHaveBeenCalledTimes(2);
    expect(h.minimap.toLocal).toHaveBeenCalledTimes(2);
    expect(h.query).not.toHaveBeenCalled();
    expect(h.hud.selectors.selectedAction).toBe("Move");
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);
    expect(orders(h)).toEqual([]);
    expect(vi.mocked(gestureId).mock.calls.filter(([surface]) => surface === "minimap"))
      .toEqual([["minimap", "click"]]);
  });

  it("keeps the anchor through sub-threshold motion, crossing the disk and release outside the canvas", async () => {
    const down = { x: 740, y: 132 };
    const underMap = unit(2, 540 * 64, 12 * 32);
    const h = await mountStage(unit(1), underMap);
    await h.select("1");
    await h.setMode("Move");
    const grabbedOffset = offsetAt(down);
    await h.pointer("pointerdown", down, { child: underMap });
    const slight = { x: 741, y: 134 };
    await h.pointer("pointermove", slight);
    const outsideDisk = { x: 798, y: 125 };
    const outsideCanvas = { x: 824, y: 140 };
    for (const [event, point] of [["pointermove", outsideDisk], ["pointerupoutside", outsideCanvas]] as const) {
      const prior = event === "pointermove" ? slight : outsideDisk;
      const offset = offsetAt(prior);
      expectCenterAt(h, cameraCenter.x + grabbedOffset.x - offset.x, cameraCenter.y + grabbedOffset.y - offset.y);
      await h.pointer(event, point);
    }
    const offset = offsetAt(outsideCanvas);
    expectCenterAt(h, cameraCenter.x + grabbedOffset.x - offset.x, cameraCenter.y + grabbedOffset.y - offset.y);
    expect(h.world.position.set).toHaveBeenCalledTimes(3);
    expect(h.world.toLocal).toHaveBeenCalledTimes(4);
    expect(h.minimap.toLocal).toHaveBeenCalledTimes(6);
    expect(h.query).not.toHaveBeenCalled();
    expect(orders(h)).toEqual([]);
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);
    expect(h.hud.selectors.selectedAction).toBe("Move");

    // A clean Move press on the child above did not seed a retained world press.
    expect(vi.mocked(gestureId).mock.calls.filter(([surface]) => surface === "minimap"))
      .toEqual([["minimap", "drag"], ["minimap", "drag"], ["minimap", "drag"]]);
    await tap(h);
    expect(h.queue.handleMoveCommand).toHaveBeenCalledTimes(1);
    expect(h.hud.selectors.selectedAction).toBeNull();
  });

  it("treats a square corner as world-owned and never hands a world-origin pan to the disk", async () => {
    const h = await mountStage(unit(1));
    await h.select("1");
    await h.setMode("Move");
    const corner = { x: 789, y: 209 };
    await h.pointer("pointerdown", corner);
    await h.pointer("pointermove", disk);
    await h.pointer("pointerup", disk);
    expect(cameraPosition(h)).toEqual([101, 21]);
    expect(h.world.toLocal).not.toHaveBeenCalled();
    expect(h.query).not.toHaveBeenCalled();
    expect(h.hud.selectors.selectedAction).toBe("Move");
    expect(orders(h)).toEqual([]);
  });
});

describe("Stage world recognizers", () => {
  it.each([
    { dx: 3, dy: 0, pan: false }, { dx: 3, dy: 3, pan: false },
    { dx: 4, dy: 0, pan: true }, { dx: 0, dy: -4, pan: true },
  ])("separates a qualifying target tap from an axis-threshold pan: $dx,$dy", async ({ dx, dy, pan }) => {
    const underPointer = unit(2);
    const h = await mountStage(unit(1), underPointer);
    await h.select("1");
    await h.setMode("Move");
    const end = { x: start.x + dx, y: start.y + dy };
    await h.pointer("pointerdown", start, { child: underPointer });
    await h.pointer("pointermove", end);
    await h.pointer("pointerup", end);
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);
    if (pan) {
      expect(cameraPosition(h)).toEqual([200 + dx, 120 + dy]);
      expect(h.world.toLocal).not.toHaveBeenCalled();
      expect(h.query).not.toHaveBeenCalled();
      expect(orders(h)).toEqual([]);
      expect(h.hud.selectors.selectedAction).toBe("Move");
      expect(gestureId).toHaveBeenCalledWith("world", "panDrag");
      expect(gestureId).not.toHaveBeenCalledWith("world", "destinationTap");
    } else {
      expect(cameraPosition(h)).toEqual([200, 120]);
      expect(h.world.toLocal).toHaveBeenCalledTimes(1);
      expect(h.query).toHaveBeenCalledTimes(1);
      expect(orders(h)).toEqual([[1, { x: 1280 + dx * 64, y: 800 + dy * 32 }, { shift: false, ctrl: false }]]);
      expect(h.hud.selectors.selectedAction).toBeNull();
      expect(gestureId).toHaveBeenCalledWith("world", "destinationTap");
      expect(gestureId).not.toHaveBeenCalledWith("world", "panDrag");
    }
  });

  it("latches a camera drag out-and-back but keeps far release without delivered motion a tap", async () => {
    const h = await mountStage(unit(1));
    await h.select("1");
    await h.setMode("Move");
    await h.pointer("pointerdown", start);
    await h.pointer("pointermove", { x: start.x + 4, y: start.y });
    await h.pointer("pointermove", start);
    await h.pointer("pointerup", start);
    expect(h.world.position.set.mock.calls).toEqual([[204, 120], [200, 120]]);
    expect(orders(h)).toEqual([]);
    expect(h.hud.selectors.selectedAction).toBe("Move");

    await h.pointer("pointerdown", start);
    await h.pointer("pointerup", disk); // Even a release over the disk remains a world tap.
    expect(h.queue.handleMoveCommand.mock.calls).toEqual([[1, { x: 31360, y: -320 }, { shift: false, ctrl: false }]]);
    expect(h.world.toLocal).toHaveBeenCalledTimes(1);
    expect(h.world.position.set).toHaveBeenCalledTimes(2);
  });

  it("uses release bounds for a Shift box and clears the preview without also targeting", async () => {
    const owned = unit(2, 1472, 864); // screen (223,147)
    const foreign = unit(3, 1472, 864, { owner_player_id: "them" });
    const h = await mountStage(unit(1, 0, 0), owned, foreign);
    await h.select("1");
    await h.setMode("Move");
    h.box.clear.mockClear();
    await h.pointer("pointerdown", { ...start, shiftKey: true });
    await h.pointer("pointermove", { x: 219, y: 143 });
    expect(h.box.rect.mock.calls).toEqual([[219, 143, 1, 2], [219, 143, 1, 2]]);
    expect(gestureId).toHaveBeenCalledWith("world", "boxPreview");
    const counts = h.query.mock.calls.length;
    await h.pointer("pointerup", { x: 224, y: 147 });
    expect(counts).toBe(0);
    expect(h.query).toHaveBeenCalledTimes(3); // Existing per-visual lookup, not an additional world scan.
    expect(h.box.clear).toHaveBeenCalledTimes(2);
    expect(h.hud.selectors.selectedEntities).toEqual(["1", "2"]);
    expect(gestureId).toHaveBeenCalledWith("world", "boxRelease");
    expect(gestureId).not.toHaveBeenCalledWith("world", "destinationTap");
    expect(h.hud.selectors.selectedAction).toBe("Move");
    expect(h.world.position.set).not.toHaveBeenCalled();
    expect(h.world.toLocal).not.toHaveBeenCalled();
    expect(orders(h)).toEqual([]);
  });

  it("uses the down hit and down Shift; a missing or foreign press is not a blank tap", async () => {
    const one = unit(1);
    const two = unit(2, 1408, 800);
    const foreign = unit(3, 1600, 800, { owner_player_id: "them" });
    const h = await mountStage(one, two, foreign);
    await h.select("1", "2");
    await h.pointer("pointerdown", { ...start, shiftKey: true }, { child: one, source: "originalEvent" });
    await h.pointer("pointerup", { x: 222, y: 145 }); // Pointer now over 2, Shift released.
    expect(h.hud.selectors.selectedEntities).toEqual(["2"]);
    expect(gestureId).toHaveBeenCalledWith("world", "selectionTap");
    await tap(h, { x: 225, y: 145 }, foreign);
    expect(h.hud.selectors.selectedEntities).toEqual(["2"]);
    await h.pointer("pointerdown", start, { child: one });
    h.game.world.remove(one);
    await h.pointer("pointerup", start);
    expect(h.hud.selectors.selectedEntities).toEqual(["2"]);
    await tap(h);
    expect(h.hud.selectors.selectedEntities).toEqual([]);
  });

  it("uses a qualifying owned tap latch for native left double-click, including Shift-add and partial visibility", async () => {
    const one = unit(1);
    const partial = unit(2, 601 * 64, 800); // screen center x=801, sprite intersects the viewport
    const offscreen = unit(3, 620 * 64, 800);
    const remembered = unit(4, 1408, 800, { remembered: { last_seen_tick: 1 } });
    const foreign = unit(5, 1408, 800, { owner_player_id: "them" });
    const otherType = unit(6, 1600, 800, { entity_type_id: "hauler" });
    const h = await mountStage(one, partial, offscreen, remembered, foreign, otherType);
    await h.select("6");
    await h.pointer("pointerdown", { ...start, shiftKey: true }, { child: one });
    await h.pointer("pointerup", start);
    expect(h.hud.selectors.selectedEntities).toEqual(["6", "1"]);
    await h.doubleClick(2);
    expect(h.hud.selectors.selectedEntities).toEqual(["6", "1"]);
    await h.doubleClick(0, true);
    expect(h.hud.selectors.selectedEntities).toEqual(["6", "1", "2"]);
    await h.doubleClick();
    expect(h.hud.selectors.selectedEntities).toEqual(["1", "2"]);
    expect(gestureId).toHaveBeenCalledWith("world", "doubleClick");
    await h.pointer("pointerdown", disk);
    await h.select("6");
    await h.doubleClick();
    await h.pointer("pointerup", disk);
    expect(h.hud.selectors.selectedEntities).toEqual(["6"]);
  });
});

describe("destination taps and mode timing", () => {
  const modifiers = [
    { name: "plain", down: {}, up: {}, shift: false, ctrl: false },
    { name: "non-Shift Ctrl", down: { ctrlKey: true }, up: { shiftKey: true, ctrlKey: true }, shift: false, ctrl: false },
    { name: "non-Shift Meta", down: { metaKey: true }, up: { metaKey: true }, shift: false, ctrl: false },
    { name: "Shift (Ctrl only at release)", down: { shiftKey: true }, up: { ctrlKey: true }, shift: true, ctrl: false },
    { name: "Shift+Ctrl (modifiers released)", down: { shiftKey: true, ctrlKey: true }, up: {}, shift: true, ctrl: true },
    { name: "Shift+Meta (modifiers released)", down: { shiftKey: true, metaKey: true }, up: {}, shift: true, ctrl: true },
  ];
  it.each((["Move", "Sentry"] as const).flatMap((mode) => modifiers.map((row) => ({ ...row, mode }))))(
    "$mode uses the pinned flags for $name",
    async ({ mode, down, up, shift, ctrl }) => {
      const h = await mountStage(unit(1), unit(2, 1344, 800, { entity_type_id: "hauler" }));
      await h.select("1", "2");
      await h.setMode(mode);
      await h.pointer("pointerdown", { ...start, ...down });
      expect(orders(h)).toEqual([]);
      await h.pointer("pointerup", { ...start, ...up });
      if (mode === "Move") {
        expect(orders(h)).toEqual([
          [1, destination, { shift, ctrl }],
          [2, { x: 1265, y: 785 }, { shift, ctrl }],
        ]);
      } else {
        expect(orders(h)).toEqual([[[1, 2], destination, { shift, ctrl }]]);
      }
      expect(h.world.toLocal).toHaveBeenCalledTimes(1);
      expect(h.query).toHaveBeenCalledTimes(mode === "Move" ? 2 : 0);
      expect(h.hud.selectors.selectedAction).toBe(shift ? mode : null);
    },
  );

  it("allows a short Shift release after previewing a large box; Convoy remains a grouped replacement", async () => {
    const h = await mountStage(unit(1), unit(2));
    await h.select("1", "2");
    await h.setMode("Convoy");
    await h.pointer("pointerdown", { ...start, shiftKey: true, ctrlKey: true }, { source: "federated" });
    await h.pointer("pointermove", { x: 400, y: 300, shiftKey: true });
    await h.pointer("pointerup", start);
    expect(h.box.clear).toHaveBeenCalledTimes(2);
    expect(orders(h)).toEqual([[[1, 2], destination]]);
    expect(h.hud.selectors.selectedAction).toBeNull();
  });

  it("does not project or submit a destination if the selection vanished", async () => {
    const h = await mountStage(unit(1));
    await h.select("1");
    await h.setMode("Move");
    await h.pointer("pointerdown", start);
    await h.select();
    await h.pointer("pointerup", start);
    expect(h.world.toLocal).not.toHaveBeenCalled();
    expect(h.query).not.toHaveBeenCalled();
    expect(orders(h)).toEqual([]);
    expect(h.hud.selectors.selectedAction).toBe("Move");
  });

  it.each([
    { fromMove: true, shiftKey: true, sends: true }, { fromMove: true, shiftKey: false, sends: false },
    { fromMove: false, shiftKey: true, sends: false }, { fromMove: false, shiftKey: false, sends: true },
  ])("preserves an in-flight tap across HUD mode changes: $fromMove, Shift=$shiftKey", async ({ fromMove, shiftKey, sends }) => {
    const h = await mountStage(unit(1));
    await h.select("1");
    await h.setMode(fromMove ? "Move" : null);
    await h.pointer("pointerdown", { ...start, shiftKey });
    // Model the result of HUD Escape or activating Move. The real provider and
    // Stage selector effect settle before release; this does not test HUD key claims.
    await h.setMode(fromMove ? null : "Move");
    await h.pointer("pointerup", start);
    expect(orders(h)).toEqual(sends ? [[1, destination, { shift: shiftKey, ctrl: false }]] : []);
    expect(h.hud.selectors.selectedAction).toBe(!fromMove && shiftKey ? "Move" : null);
    expect(h.hud.selectors.selectedEntities).toEqual(fromMove && !shiftKey ? [] : ["1"]);
  });
});

describe("entity targets and release payloads", () => {
  it.each([
    { name: "plain release", down: { shiftKey: true, ctrlKey: true }, up: {}, flags: [false, false] },
    { name: "release Shift", down: {}, up: { shiftKey: true }, flags: [true, false] },
    { name: "release Ctrl", down: { shiftKey: true }, up: { ctrlKey: true }, flags: [true, true] },
    { name: "release Meta", down: {}, up: { metaKey: true }, flags: [false, false] },
    { name: "release Shift+Ctrl", down: {}, up: { shiftKey: true, ctrlKey: true }, flags: [true, true] },
  ])("Resupply sends positive per-actor capacities with $name flags, not down-time or Meta flags", async ({ down, up, flags }) => {
    const target = depot();
    const h = await mountStage(unit(1), unit(2, 0, 0, { entity_type_id: "hauler" }), target);
    await h.select("1", "2");
    await h.setMode({ kind: "Resupply", resourceTypeIds: [] });
    const point = { x: 222, y: 145 };
    await h.pointer("pointerdown", { ...point, ...down }, { child: target });
    await h.pointer("pointerup", { ...point, ...up });
    expect(orders(h)).toEqual([[1, 3, { ore: 11 }, ...flags], [2, 3, { ore: 30, gas: 5 }, ...flags]]);
    expect(h.hud.selectors.selectedAction).toBeNull();
    expect(h.hud.selectors.selectedEntities).toEqual(["1", "2"]);
    expect(h.world.toLocal).not.toHaveBeenCalled();
  });

  it("Assign rejects an unsupported group without partial dispatch, then uses the pressed depot for the eligible actors", async () => {
    const target = depot();
    const h = await mountStage(unit(1), unit(2, 0, 0, { entity_type_id: "hauler" }), target);
    await h.select("1", "2");
    await h.setMode("Assign");
    await tap(h, { x: 222, y: 145 }, target);
    expect(orders(h)).toEqual([]);
    expect(h.hud.selectors.selectedAction).toBe("Assign");
    await h.select("1");
    await tap(h, { x: 222, y: 145 }, target);
    expect(h.queue.handleAssignCommand.mock.calls).toEqual([[1, 3]]);
    expect(gestureId).toHaveBeenCalledWith("world", "assignTap");
    expect(h.hud.selectors.selectedAction).toBeNull();
  });

  it("keeps Escort blank taps silent, invalid-target feedback once and valid sends grouped", async () => {
    const leader = unit(2, 1280, 800);
    const foreign = unit(4, 1600, 800, { owner_player_id: "them" });
    const h = await mountStage(unit(1, 100, 100), leader, unit(3, 120, 120), foreign);
    const feedback = vi.fn((event: Event) => (event as CustomEvent).detail);
    h.browser.addEventListener(COMMAND_FEEDBACK_EVENT, feedback);
    await h.select("1", "3");
    await h.setMode("Escort");
    await tap(h, { x: 300, y: 300 });
    expect(orders(h)).toEqual([]);
    expect(feedback).not.toHaveBeenCalled();
    await tap(h, { x: 225, y: 145 }, foreign);
    expect(orders(h)).toEqual([]);
    expect(feedback.mock.results.map(({ value }) => value)).toEqual([{ kind: "escort-invalid-target" }]);
    expect(h.hud.selectors.selectedAction).toBe("Escort");
    await tap(h, start, leader);
    expect(orders(h)).toEqual([[[1, 3], 2]]);
    expect(gestureId).toHaveBeenCalledWith("world", "escortTap");
    expect(feedback).toHaveBeenCalledTimes(1);
    expect(h.hud.selectors.selectedAction).toBeNull();
  });

  it("keeps Repair's plain/Shift blank behavior and only sends for capable non-target actors", async () => {
    const injured = unit(3, 1408, 800);
    const h = await mountStage(unit(1), unit(2, 0, 0, { entity_type_id: "hauler" }), injured);
    await h.select("1", "2", "3");
    await h.setMode("Repair");
    await h.pointer("pointerdown", { x: 400, y: 300, shiftKey: true });
    await h.pointer("pointerup", { x: 400, y: 300 });
    expect(h.hud.selectors.selectedAction).toBe("Repair");
    await tap(h, { x: 400, y: 300 });
    expect(h.hud.selectors.selectedAction).toBeNull();
    expect(orders(h)).toEqual([]);
    await h.setMode("Repair");
    await tap(h, { x: 222, y: 145 }, injured);
    expect(orders(h)).toEqual([[1, 3]]);
    expect(gestureId).toHaveBeenCalledWith("world", "repairTap");
    expect(h.hud.selectors.selectedAction).toBeNull();
  });

  it("keeps Deliver resource/capacity eligibility and Transport's local donor step", async () => {
    const donor = depot();
    const target = unit(4, 1600, 800, { entity_type_id: "depot", resources: [{ resource_type: "ore", amount: 100 }] });
    const h = await mountStage(unit(1), donor, target);
    await h.select("1");
    await h.setMode({ kind: "Deliver", resourceTypeIds: ["ore"] });
    await tap(h, { x: 225, y: 145 }, target);
    expect(orders(h)).toEqual([]);
    expect(h.hud.selectors.selectedAction).toEqual({ kind: "Deliver", resourceTypeIds: ["ore"] });
    await tap(h, { x: 222, y: 145 }, donor);
    expect(orders(h)).toEqual([[1, 3, ["ore"], undefined]]);
    expect(gestureId).toHaveBeenCalledWith("world", "transferTap");

    await h.setMode({ kind: "Transport", resourceTypeIds: [] });
    await tap(h, { x: 222, y: 145 }, donor);
    expect(h.hud.selectors.selectedAction).toEqual({ kind: "Transport", donorId: "3", resourceTypeIds: [] });
    expect(orders(h)).toHaveLength(1);
    await h.setMode({ kind: "Transport", donorId: "3", resourceTypeIds: ["ore"] });
    await tap(h, { x: 225, y: 145 }, target);
    expect(orders(h)).toEqual([[1, 3, ["ore"], undefined], [1, 4, ["ore"], 3]]);
    expect(h.hud.selectors.selectedAction).toBeNull();
  });
});

describe("conditional retained-press characterization (modeled child delivery, not native Pixi evidence)", () => {
  it.each([false, true])("Assign: minimap keeps that gesture off the world path, then a blank tap can consume the old press (drag=%s)", async (drag) => {
    const underMap = unit(3, 490 * 64, -10 * 32, { entity_type_id: "depot", health: 100 });
    const h = await mountStage(unit(1), underMap);
    await h.select("1");
    await h.setMode("Assign");
    await h.pointer("pointerdown", disk, { child: underMap });
    const outside = { x: 825, y: 140 };
    if (drag) await h.pointer("pointermove", outside);
    await h.pointer(drag ? "pointerupoutside" : "pointerup", drag ? outside : disk);
    expect(orders(h)).toEqual([]);
    expect(h.query).not.toHaveBeenCalled();
    expect(h.hud.selectors.selectedAction).toBe("Assign");
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);

    await tap(h, { x: 70, y: 560 }); // Separately delivered blank Stage down/up.
    expect(orders(h)).toEqual([[1, 3]]);
    expect(h.hud.selectors.selectedAction).toBeNull();
  });

  it("an owned child press in a non-nav mode under the disk can suppress the next blank Move tap", async () => {
    const underMap = unit(2, 490 * 64, -10 * 32);
    const h = await mountStage(unit(1), underMap);
    await h.select("1");
    await tap(h, disk, underMap);
    expect(h.query).not.toHaveBeenCalled();
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);
    expect(orders(h)).toEqual([]);
    await h.setMode("Move");
    await tap(h, { x: 70, y: 560 });
    expect(h.hud.selectors.selectedEntities).toEqual(["2"]);
    expect(h.hud.selectors.selectedAction).toBe("Move");
    expect(orders(h)).toEqual([]);
  });

  it("Assign: a moved world pan can also leave a delivered child press for a later blank tap", async () => {
    const target = depot();
    const h = await mountStage(unit(1), target);
    await h.select("1");
    await h.setMode("Assign");
    await h.pointer("pointerdown", { x: 222, y: 145 }, { child: target });
    await h.pointer("pointermove", { x: 270, y: 148 });
    await h.pointer("pointerup", { x: 270, y: 148 });
    expect(cameraPosition(h)).toEqual([248, 123]);
    expect(h.query).not.toHaveBeenCalled();
    expect(orders(h)).toEqual([]);
    expect(h.hud.selectors.selectedAction).toBe("Assign");
    await tap(h, { x: 70, y: 560 });
    expect(orders(h)).toEqual([[1, 3]]);
    expect(h.hud.selectors.selectedAction).toBeNull();
  });
});
