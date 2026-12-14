import { act } from "react";
import { describe, expect, it, vi } from "vitest";
import { mountClient, unit } from "./fixtures/stageInputFixture";
import { gestureId } from "@/features/input-actions";
import { minimapOffsetToWorld } from "@/features/pixijs/utils/minimap";

// Service-free integration evidence for the combined HUD capture and Stage bubble
// adapters on one phase-aware window. The window double models DOM capture/bubble
// ordering; native browser propagation, Pixi hit testing and native disabled
// controls remain unverified here.
type Client = Awaited<ReturnType<typeof mountClient>>;
const start = { x: 220, y: 145 };
const destination = { x: 1280, y: 800 };
const cameraCenter = { x: 12800, y: 5760 };
const disk = { x: 690, y: 110 };
const cameraPosition = (h: Client) => [h.world.position.x, h.world.position.y];
const orders = (h: Client) => Object.entries(h.queue)
  .filter(([name]) => name.startsWith("handle"))
  .flatMap(([, command]) => vi.mocked(command).mock.calls);

async function tap(h: Client, point: Parameters<Client["pointer"]>[1] = start) {
  await h.pointer("pointerdown", point);
  await h.pointer("pointerup", point);
}

function expectCenterAt(h: Client, x: number, y: number) {
  expect(h.world.position.x).toBeCloseTo(400 - x / 64);
  expect(h.world.position.y).toBeCloseTo(300 - y / 32);
}

const offsetAt = ({ x, y }: { x: number; y: number }) => minimapOffsetToWorld(x - disk.x, y - disk.y, 100, 45_000);

const actionButtons = (h: Client) => h.root.root.findAllByType("div").filter(node => node.props.role === "button");
const textOf = (node: { children: unknown[] }) => node.children.join("");
const actionName = (button: { findAllByType: (type: string) => Array<{ children: unknown[] }> }) =>
  textOf(button.findAllByType("span")[1]!);
const actionButton = (h: Client, name: string) =>
  actionButtons(h).find(button => actionName(button as never) === name)!;
const highlighted = (h: Client) => actionButtons(h)
  .filter(button => button.props["aria-pressed"]).map(button => actionName(button as never));
const clickAction = async (h: Client, name: string) => {
  const button = actionButton(h, name);
  await act(async () => { button.props.onClick(); });
};
const panelButtons = (h: Client) => h.root.root.findAllByType("button");
const buttonWith = (h: Client, text: string) => panelButtons(h).find(button => textOf(button).includes(text))!;
const clickPanelButton = async (button: { props: { disabled?: boolean; onClick?: (event: { shiftKey: boolean }) => void } }, shiftKey = false) => {
  // The test renderer does not deliver events to native-disabled buttons.
  if (button.props.disabled) return;
  await act(async () => { button.props.onClick?.({ shiftKey }); });
};

describe("combined HUD capture and Stage bubble", () => {
  it("lets the panel claim A before Stage pans, and leaves A to the camera when no entity owns it", async () => {
    const h = await mountClient([unit(1), unit(2)], ["1"]);
    // Both reviewed owners register their own window listener: HUD in capture phase
    // (re-registered per render with cleanup), Stage once in bubble phase.
    const keydownRegistrations = h.windowRegistrations.mock.calls.filter(([type]) => type === "keydown");
    const captureRegistrations = keydownRegistrations.filter(([, , options]) =>
      options && typeof options === "object" && options.capture);
    expect(captureRegistrations.length).toBeGreaterThan(0);
    expect(keydownRegistrations.filter(([, , options]) => !options)).toHaveLength(1);
    // Capture claim: the panel claims before the Stage bubble listener sees the key.
    expect(await h.deliverKey("a", { code: "KeyA" })).toEqual({ claimed: true, stopped: false, prevented: true });
    expect(h.hud.selectors.selectedAction).toBe("Assign");
    await h.tick();
    expect(cameraPosition(h)).toEqual([200, 120]);
    // A claimed repeat still prevents default without a second execution.
    expect(await h.deliverKey("a", { code: "KeyA", repeat: true })).toMatchObject({ claimed: true });
    expect(h.hud.selectors.selectedAction).toBe("Assign");
    await h.key("keyup", "a", "KeyA");
    expect(await h.deliverKey("Escape")).toMatchObject({ claimed: true, stopped: false });
    expect(h.hud.selectors.selectedAction).toBeNull();
    expect(orders(h)).toEqual([]);

    // A selected non-collector cannot open Assign, so the same physical code reaches Stage.
    h.content.entity_types.worker = { ...h.content.entity_types.worker, collector: { collects: [] } };
    await h.select("1", "2");
    await h.refresh();
    expect(actionButtons(h).map(button => button.props.title)).not.toContain("Press 'A' to assign");
    expect(await h.deliverKey("a", { code: "KeyA" })).toMatchObject({ claimed: false });
    expect(h.hud.selectors.selectedAction).toBeNull();
    await h.tick();
    expect(cameraPosition(h)).toEqual([204, 120]);
    await h.key("keyup", "a", "KeyA");
    await h.tick();
    expect(cameraPosition(h)).toEqual([204, 120]);
    expect(orders(h)).toEqual([]);
  });

  it("claims S and D only for eligible actions, otherwise the key remains a single pan", async () => {
    const h = await mountClient([unit(1, 1280, 800, { health: 50 })], ["1"]);
    expect(await h.deliverKey("s", { code: "KeyS" })).toMatchObject({ claimed: true });
    expect(h.hud.selectors.selectedAction).toBe("SelfDestruct");
    // The shortcut only opens the local four-step confirmation; nothing is sent.
    const steps = panelButtons(h).filter(button => /^\[[a-z]\] /.test(textOf(button)));
    expect(steps).toHaveLength(4);
    expect(orders(h)).toEqual([]);
    // Escape is consumed by the confirmation and clears the mode without a send.
    expect(await h.deliverKey("Escape")).toMatchObject({ claimed: true });
    expect(h.hud.selectors.selectedAction).toBeNull();
    expect(orders(h)).toEqual([]);
    expect(await h.deliverKey("d", { code: "KeyD" })).toMatchObject({ claimed: true });
    expect(h.hud.selectors.selectedAction).toBe("Measure");
    await h.deliverKey("Escape");
    await h.key("keyup", "s", "KeyS");
    await h.key("keyup", "d", "KeyD");
    expect(cameraPosition(h)).toEqual([200, 120]);

    // A foreign owner disables Self-Destruct; two selected entities disable Measure.
    h.player("other");
    await h.select("1", "2");
    await h.refresh();
    expect(await h.deliverKey("s", { code: "KeyS" })).toMatchObject({ claimed: false });
    expect(h.hud.selectors.selectedAction).toBeNull();
    await h.tick();
    expect(cameraPosition(h)).toEqual([200, 116]);
    await h.key("keyup", "s", "KeyS");
    expect(await h.deliverKey("d", { code: "KeyD" })).toMatchObject({ claimed: false });
    await h.tick();
    expect(cameraPosition(h)).toEqual([196, 116]);
    await h.key("keyup", "d", "KeyD");
    await h.tick();
    expect(cameraPosition(h)).toEqual([196, 116]);
    expect(orders(h)).toEqual([]);
  });

  it("enters Move by key or button and sends the same ordered spread intents on one target tap", async () => {
    const h = await mountClient([unit(1), unit(2, 1344, 800, { entity_type_id: "hauler" })], ["1", "2"]);
    const enter = async (entry: "key" | "button") => {
      if (entry === "key") expect(await h.deliverKey("m")).toMatchObject({ claimed: true });
      else await clickAction(h, "move");
      expect(h.hud.selectors.selectedAction).toBe("Move");
      expect(highlighted(h)).toEqual(["move"]);
      expect(orders(h)).toEqual([]);
    };
    // Both entries leave the same mode and the same single highlight: the shortcut
    // toggles off what it opened, and Escape clears either one.
    await enter("key");
    expect(await h.deliverKey("m")).toMatchObject({ claimed: true });
    expect(h.hud.selectors.selectedAction).toBeNull();
    await enter("button");
    expect(await h.deliverKey("Escape")).toMatchObject({ claimed: true });
    expect(h.hud.selectors.selectedAction).toBeNull();

    // Drive each entry through its own world tap at the nonidentity fixture camera.
    // The two ordered call arrays must match exactly, and each tap projects once.
    const tapped = {} as Record<"key" | "button", unknown[][]>;
    for (const entry of ["key", "button"] as const) {
      vi.mocked(h.queue.handleMoveCommand).mockClear();
      await enter(entry);
      h.world.toLocal.mockClear();
      await tap(h);
      expect(h.hud.selectors.selectedAction).toBeNull();
      expect(h.world.toLocal).toHaveBeenCalledTimes(1);
      // The panel's own per-render scan is baseline and runs alongside; Stage itself
      // resolves targets from the selection it already holds.
      // Snapshot the calls: mockClear may reset the backing array in place.
      tapped[entry] = [...vi.mocked(h.queue.handleMoveCommand).mock.calls];
    }
    expect(tapped.key).toEqual([
      [1, destination, { shift: false, ctrl: false }],
      [2, { x: 1265, y: 785 }, { shift: false, ctrl: false }],
    ]);
    expect(tapped.button).toEqual(tapped.key);
  });

  it.each(["shortcut", "button"] as const)("ends a Move chain on Shift release after arming by %s", async (entry) => {
    const h = await mountClient([unit(1)], ["1"]);
    if (entry === "shortcut") expect(await h.deliverKey("m", { code: "KeyM" })).toMatchObject({ claimed: true });
    else await clickAction(h, "move");
    expect(highlighted(h)).toEqual(["move"]);
    expect(orders(h)).toEqual([]);

    const modifiers = { shift: true, ctrl: false };
    const first = [1, destination, modifiers];
    const second = [1, { x: 1408, y: 832 }, modifiers];
    await h.key("keydown", "Shift", "ShiftLeft", { shiftKey: true });
    await tap(h, { ...start, shiftKey: true });
    expect(orders(h)).toEqual([first]);
    expect(highlighted(h)).toEqual(["move"]);
    await tap(h, { x: 222, y: 146, shiftKey: true });
    expect(orders(h)).toEqual([first, second]);
    expect(highlighted(h)).toEqual(["move"]);

    await h.key("keyup", "Shift", "ShiftLeft");
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);
    expect(orders(h)).toEqual([first, second]);
    expect.soft(h.hud.selectors.selectedAction).toBeNull();
    expect.soft(highlighted(h)).toEqual([]);

    await tap(h, { x: 224, y: 147 });
    expect(orders(h)).toEqual([first, second]);
    expect(h.hud.selectors.selectedEntities).toEqual([]);
  });

  it.each(["shortcut", "button"] as const)("drops a Shift click whose release happens after Shift is let go, armed by %s", async (entry) => {
    const h = await mountClient([unit(1)], ["1"]);
    if (entry === "shortcut") expect(await h.deliverKey("m", { code: "KeyM" })).toMatchObject({ claimed: true });
    else await clickAction(h, "move");
    const modifiers = { shift: true, ctrl: false };
    const first = [1, destination, modifiers];
    await h.key("keydown", "Shift", "ShiftLeft", { shiftKey: true });
    await tap(h, { ...start, shiftKey: true });
    expect(orders(h)).toEqual([first]);

    // Press the next destination, let go of Shift, then release the mouse.
    await h.pointer("pointerdown", { x: 222, y: 146, shiftKey: true });
    await h.key("keyup", "Shift", "ShiftLeft");
    await h.pointer("pointerup", { x: 222, y: 146 });
    expect(orders(h)).toEqual([first]);
    expect(h.hud.selectors.selectedAction).toBeNull();
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);

    // A press that begins after the release is an ordinary selection click.
    await tap(h, { x: 224, y: 147 });
    expect(orders(h)).toEqual([first]);
    expect(h.hud.selectors.selectedEntities).toEqual([]);
  });

  it("sends nothing when Escape dismisses Move between press and release", async () => {
    const h = await mountClient([unit(1)], ["1"]);
    expect(await h.deliverKey("m", { code: "KeyM" })).toMatchObject({ claimed: true });
    await h.key("keydown", "Shift", "ShiftLeft", { shiftKey: true });
    await h.pointer("pointerdown", { ...start, shiftKey: true });
    await h.key("keydown", "Escape", "Escape", { shiftKey: true });
    await act(async () => {});
    await h.pointer("pointerup", { ...start, shiftKey: true });
    expect(orders(h)).toEqual([]);
    expect(h.hud.selectors.selectedAction).toBeNull();
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);
  });

  it("also drops the click when Escape arrives through the capture path", async () => {
    const h = await mountClient([unit(1)], ["1"]);
    expect(await h.deliverKey("m", { code: "KeyM" })).toMatchObject({ claimed: true });
    await h.key("keydown", "Shift", "ShiftLeft", { shiftKey: true });
    await h.pointer("pointerdown", { ...start, shiftKey: true });
    // The panel claims Escape in the capture phase before Stage's bubble handler.
    expect(await h.deliverKey("Escape", { shiftKey: true })).toMatchObject({ claimed: true });
    await act(async () => {});
    await h.pointer("pointerup", { ...start, shiftKey: true });
    expect(orders(h)).toEqual([]);
    expect(h.hud.selectors.selectedAction).toBeNull();
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);
  });

  it("does not send a destination when Move is armed after the press, Shift held or not", async () => {
    for (const shiftKey of [true, false]) {
      const h = await mountClient([unit(1)], ["1"]);
      await h.pointer("pointerdown", { ...start, shiftKey });
      expect(await h.deliverKey("m", { code: "KeyM" })).toMatchObject({ claimed: true });
      await h.pointer("pointerup", { ...start, shiftKey });
      expect(orders(h)).toEqual([]);
      // Decision 4: the press began with no HUD action, so it keeps its ordinary
      // select/pan/box outcome. A plain blank tap clears; a Shift press is a box
      // gesture whose empty short release selects nothing and clears nothing.
      // Either way it is never a destination and never a replacement route, and
      // arming Move during the press stands.
      // Move stores the HUD kind "Move"; the seed text reads "move" (lowercase).
      expect(h.hud.selectors.selectedAction).toBe("Move");
      expect(h.hud.selectors.selectedEntities).toEqual(shiftKey ? ["1"] : []);
    }
  });

  it("clears the Move highlight when an Armed first Shift click is discarded by its release", async () => {
    const h = await mountClient([unit(1)], ["1"]);
    await clickAction(h, "move");
    expect(highlighted(h)).toEqual(["move"]);
    await h.key("keydown", "Shift", "ShiftLeft", { shiftKey: true });
    // No keyup: the pointerup's own Shift-up evidence discards the click and the
    // visible Move state with it, or the next blank click would send a route.
    await h.pointer("pointerdown", { ...start, shiftKey: true });
    await h.pointer("pointerup", { ...start, shiftKey: false });
    expect(orders(h)).toEqual([]);
    expect(h.hud.selectors.selectedAction).toBeNull();
    expect(highlighted(h)).toEqual([]);
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);
    await tap(h, { x: 70, y: 560 });
    expect(orders(h)).toEqual([]);
    expect(h.hud.selectors.selectedEntities).toEqual([]);
  });

  it("keeps a newly armed Sentry or Convoy after a chain whose Shift keyup was lost", async () => {
    const h = await mountClient([unit(1), unit(2, 1344, 800, { entity_type_id: "hauler" })], ["1"]);
    const startChain = async (ids: string[]) => {
      vi.mocked(h.queue.handleMoveCommand).mockClear();
      await h.select(...ids);
      if (h.hud.selectors.selectedAction !== "Move") await clickAction(h, "move");
      await h.key("keydown", "Shift", "ShiftLeft", { shiftKey: true });
      await tap(h, { ...start, shiftKey: true });
      expect(orders(h)).toHaveLength(ids.length);
      // Focus switches away and back; the Shift keyup is never delivered, so the
      // committed chain is still the live Stage activation.
      await act(async () => { h.browser.dispatchEvent(new Event("blur")); });
      await act(async () => { h.browser.dispatchEvent(new Event("focus")); });
      expect(h.hud.selectors.selectedAction).toBe("Move");
    };
    for (const [key, action, label, ids] of [
      ["p", "Sentry", "sentry", ["1"]],
      ["v", "Convoy", "convoy", ["1", "2"]],
    ] as const) {
      await startChain([...ids]);
      // The HUD claims this key in capture; Stage's stale-key reconciliation must
      // not write a Shift dismissal over the action the HUD just armed.
      expect(await h.deliverKey(key)).toMatchObject({ claimed: true });
      expect(h.hud.selectors.selectedAction).toBe(action);
      expect(h.hud.selectors.selectedAction).not.toBeNull();
      expect(highlighted(h)).toEqual([label]);
      expect(h.hud.selectors.selectedEntities).toEqual([...ids]);
      await act(async () => {});
      expect(h.hud.selectors.selectedAction).toBe(action);
      expect(orders(h)).toHaveLength(ids.length);
      // Leave the mode through the HUD, still without a delivered keyup.
      await act(async () => { h.hud.actions.setSelectedAction(null); });
      await h.key("keyup", "Shift", "ShiftLeft");
    }
  });

  it("still dismisses only Move on an unclaimed keydown after a chain whose Shift keyup was lost", async () => {
    const h = await mountClient([unit(1)], ["1"]);
    await clickAction(h, "move");
    await h.key("keydown", "Shift", "ShiftLeft", { shiftKey: true });
    await tap(h, { ...start, shiftKey: true });
    expect(orders(h)).toHaveLength(1);
    await act(async () => { h.browser.dispatchEvent(new Event("blur")); });
    await act(async () => { h.browser.dispatchEvent(new Event("focus")); });
    expect(h.hud.selectors.selectedAction).toBe("Move");
    // No HUD action owns Q, so the keydown's Shift-up flag is plain release
    // evidence: the chain closes and only Move is deselected.
    expect(await h.deliverKey("q")).toMatchObject({ claimed: false });
    expect(h.hud.selectors.selectedAction).toBeNull();
    expect(highlighted(h)).toEqual([]);
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);
    expect(orders(h)).toHaveLength(1);
  });

  it("keeps a Move armed from another mode after a chain whose Shift keyup was lost", async () => {
    const h = await mountClient([unit(1)], ["1"]);
    await clickAction(h, "move");
    await h.key("keydown", "Shift", "ShiftLeft", { shiftKey: true });
    await tap(h, { ...start, shiftKey: true });
    expect(orders(h)).toHaveLength(1);
    await act(async () => { h.browser.dispatchEvent(new Event("blur")); });
    await act(async () => { h.browser.dispatchEvent(new Event("focus")); });
    // Switch away through the HUD, then re-arm Move from Sentry by its shortcut.
    expect(await h.deliverKey("p")).toMatchObject({ claimed: true });
    expect(h.hud.selectors.selectedAction).toBe("Sentry");
    expect(await h.deliverKey("m")).toMatchObject({ claimed: true });
    expect(h.hud.selectors.selectedAction).toBe("Move");
    expect(highlighted(h)).toEqual(["move"]);
    await act(async () => {});
    expect(h.hud.selectors.selectedAction).toBe("Move");
    expect(orders(h)).toHaveLength(1);
  });

  it("switches Build to Upgrade before a slot and keeps unaffordable, Shift and disabled options", async () => {
    const worker = unit(1, 1280, 800, { health: 50 });
    const h = await mountClient([
      worker,
      unit(3, 1280, 800, { entity_type_id: "depot", health: 100, resources: [{ resource_type: "ore", amount: 100 }] }),
    ], ["1"]);
    Object.assign(h.content.entity_types.worker, {
      builds: Array.from({ length: 15 }, (_, slot) => ({ entity_type_id: `unit-${slot}` })),
      upgrades: [{ entity_type_id: "upgraded" }],
    });
    h.content.entity_types["unit-0"] = { build_cost: { ore: 500 } };
    await h.refresh();
    // Build and Upgrade shortcuts reach the same activation body, and B switches
    // pickers before the Upgrade slot claims it.
    expect(await h.deliverKey("u")).toMatchObject({ claimed: true });
    expect(h.hud.selectors.selectedAction).toBe("Upgrade");
    expect(await h.deliverKey("b")).toMatchObject({ claimed: true });
    expect(h.hud.selectors.selectedAction).toBe("Build");
    expect(textOf(buttonWith(h, "unit-13"))).toContain("[B] unit-13");

    // An unaffordable populated slot is claimed without a send and consumes repeats.
    expect(await h.deliverKey("q", { repeat: true })).toMatchObject({ claimed: true, prevented: true });
    expect(orders(h)).toEqual([]);
    expect(await h.deliverKey("q")).toMatchObject({ claimed: true, prevented: true });
    expect(orders(h)).toEqual([]);
    // A disabled native button stays disabled: the modeled click is ignored.
    expect(buttonWith(h, "unit-0").props.disabled).toBe(true);
    await clickPanelButton(buttonWith(h, "unit-0"), true);
    expect(orders(h)).toEqual([]);
    expect(h.hud.selectors.selectedAction).toBe("Build");

    // An affordable click sends the concrete option with the button's Shift flag.
    h.content.entity_types["unit-0"] = { build_cost: { ore: 5 } };
    await h.refresh();
    await clickPanelButton(buttonWith(h, "unit-0"));
    expect(orders(h)).toEqual([[1, "unit-0", false]]);
    expect(h.hud.selectors.selectedAction).toBeNull();
    await h.setMode("Build");
    await clickPanelButton(buttonWith(h, "unit-0"), true);
    expect(orders(h)).toEqual([[1, "unit-0", false], [1, "unit-0", true]]);

    // The shared keyboard slot path carries real modifier booleans, so Q and
    // Shift+Q record the same append flags production sends, not `undefined`.
    vi.mocked(h.queue.handleBuildCommand).mockClear();
    await h.setMode("Build");
    expect(await h.deliverKey("q", { code: "KeyQ" })).toMatchObject({ claimed: true, prevented: true });
    expect(h.hud.selectors.selectedAction).toBeNull();
    expect(h.queue.handleBuildCommand.mock.calls).toEqual([[1, "unit-0", false]]);
    await h.setMode("Build");
    expect(await h.deliverKey("q", { code: "KeyQ", shiftKey: true })).toMatchObject({ claimed: true, prevented: true });
    expect(h.queue.handleBuildCommand.mock.calls).toEqual([[1, "unit-0", false], [1, "unit-0", true]]);
    expect(h.queue.handleUpgradeCommand).not.toHaveBeenCalled();
  });

  it("keeps a minimap click and drag off the world path while Move is active", async () => {
    const click = { x: 740, y: 130 };
    // A distinct id keeps the hauler visual and the disk sprite separate in
    // GameStage's id-keyed live/render maps.
    const underMap = unit(3, (click.x - 200) * 64, (click.y - 120) * 32);
    const h = await mountClient([unit(1), unit(2, 0, 0, { entity_type_id: "hauler" }), underMap], ["1"]);
    expect(await h.deliverKey("m")).toMatchObject({ claimed: true });
    expect(h.hud.selectors.selectedAction).toBe("Move");

    await h.pointer("pointerdown", click, { child: underMap });
    await h.pointer("pointerup", click);
    const clickedOffset = offsetAt(click);
    expectCenterAt(h, cameraCenter.x + clickedOffset.x, cameraCenter.y + clickedOffset.y);
    expect(h.hud.selectors.selectedAction).toBe("Move");
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);
    expect(orders(h)).toEqual([]);
    expect(gestureId).toHaveBeenCalledWith("minimap", "click");

    // No Stage scan on a minimap gesture. The panel's own render scan is baseline,
    // so compare against the count captured after the mode was already set.
    const queriesAfterClick = h.query.mock.calls.length;
    // The drag anchors on the camera center the click just established.
    const anchor = { x: cameraCenter.x + clickedOffset.x, y: cameraCenter.y + clickedOffset.y };
    const down = { x: 740, y: 132 };
    const grabbedOffset = offsetAt(down);
    const outsideDisk = { x: 798, y: 125 };
    const outsideCanvas = { x: 824, y: 140 };
    await h.pointer("pointerdown", down, { child: underMap });
    for (const [event, point, prior] of [
      ["pointermove", outsideDisk, down],
      ["pointerupoutside", outsideCanvas, outsideDisk],
    ] as const) {
      const offset = offsetAt(prior);
      expectCenterAt(h, anchor.x + grabbedOffset.x - offset.x, anchor.y + grabbedOffset.y - offset.y);
      await h.pointer(event, point);
    }
    expect(h.hud.selectors.selectedAction).toBe("Move");
    expect(h.hud.selectors.selectedEntities).toEqual(["1"]);
    expect(orders(h)).toEqual([]);
    expect(h.query.mock.calls.length).toBe(queriesAfterClick);
    expect(vi.mocked(gestureId).mock.calls.filter(([surface]) => surface === "minimap"))
      .toEqual([["minimap", "click"], ["minimap", "drag"], ["minimap", "drag"]]);

    // The same pending Move target tap still sends exactly one order per actor,
    // projected once through the current camera (which the dragged minimap moved).
    const [cameraX, cameraY] = cameraPosition(h);
    await tap(h);
    expect(orders(h)).toEqual([[
      1,
      { x: (start.x - cameraX) * 64, y: (start.y - cameraY) * 32 },
      { shift: false, ctrl: false },
    ]]);
    expect(h.hud.selectors.selectedAction).toBeNull();
  });
});

describe("HUD capture cancels destination clicks", () => {
  it.each((["Move", "Sentry", "Convoy"] as const).flatMap(mode =>
    [false, true].map(shiftKey => ({ mode, shiftKey })),
  ))("Escape cancels $mode without selection fall-through, Shift=$shiftKey", async ({ mode, shiftKey }) => {
    const ids = mode === "Convoy" ? ["1", "2"] : ["1"];
    const h = await mountClient([unit(1), unit(2, 1344, 800, { entity_type_id: "hauler" })], ids);
    await clickAction(h, mode.toLowerCase());
    expect(highlighted(h)).toEqual([mode.toLowerCase()]);
    await h.pointer("pointerdown", { ...start, shiftKey });
    expect(await h.deliverKey("Escape", { shiftKey })).toMatchObject({ claimed: true });
    await h.pointer("pointerup", { ...start, shiftKey });
    expect(orders(h)).toEqual([]);
    expect(highlighted(h)).toEqual([]);
    expect(h.hud.selectors.selectedEntities).toEqual(ids);
  });
});

describe("HUD dismissal during a destination box", () => {
  it.each(["Move", "Sentry", "Convoy"] as const)("Escape cancels a %s box even when capture stops propagation", async mode => {
    const h = await mountClient([
      unit(1, 0, 0),
      unit(2, 1344, 800, { entity_type_id: "hauler" }),
      unit(3, 1472, 864),
    ], ["1", "2"]);
    await clickAction(h, mode.toLowerCase());
    await h.pointer("pointerdown", { x: 200, y: 130, shiftKey: true });
    await h.pointer("pointermove", { x: 225, y: 150, shiftKey: true });
    expect(await h.deliverKey("Escape", { shiftKey: true })).toMatchObject({ claimed: true });
    await h.pointer("pointerup", { x: 230, y: 150, shiftKey: true });
    expect(orders(h)).toEqual([]);
    expect(h.hud.selectors.selectedEntities).toEqual(["1", "2"]);
    expect(h.hud.selectors.selectedAction).toBeNull();
  });
});

describe("destination follow-up capture/bubble ownership", () => {
  it.each((["Sentry", "Convoy"] as const).flatMap(mode => ["shortcut", "button"].map(entry => ({mode,entry}))))(
    "$mode chain exits targeting only after $entry activation", async ({mode,entry}) => {
      const h = await mountClient([unit(1),unit(2)], ["1","2"]);
      const key = mode === "Sentry" ? "p" : "v";
      if (entry === "shortcut") expect(await h.deliverKey(key, {code:`Key${key.toUpperCase()}`})).toMatchObject({claimed:true});
      else await clickAction(h, mode.toLowerCase());
      expect(h.hud.selectors.selectedAction).toBe(mode); expect(orders(h)).toEqual([]);
      await tap(h,{...start,shiftKey:true}); await tap(h,{x:222,y:146,shiftKey:true});
      expect(orders(h)).toHaveLength(2); expect(highlighted(h)).toEqual([mode.toLowerCase()]);
      await h.key("keyup","Shift","ShiftLeft",{shiftKey:false});
      expect(highlighted(h)).toEqual([]); expect(h.hud.selectors.selectedEntities).toEqual(["1","2"]);
      await tap(h); expect(orders(h)).toHaveLength(2);
    });
});
