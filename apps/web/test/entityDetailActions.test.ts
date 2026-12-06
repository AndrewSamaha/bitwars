import React, { act, useEffect } from "react";
import { create, type ReactTestInstance, type ReactTestRenderer } from "react-test-renderer";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const fixture = vi.hoisted(() => {
  const makeDefinition = () => ({
    health: 100, speed: 10, max_capacity: { food: 100, minerals: 100 },
    collector: { collects: ["food", "minerals"], transport_rate_per_second: 8 }, repair: {},
    builds: [{ entity_type_id: "waypoint" }], upgrades: [{ entity_type_id: "upgraded" }], researches: ["sensors"],
  });
  const makeEntity = () => ({
    id: 41, entity_type_id: "builder", owner_player_id: "owner", health: 100, pos: { x: 0, y: 0 },
    active_intent_kind: "collect", remembered: undefined as { last_seen_tick: number } | undefined,
    resources: [{ resource_type: "food", amount: 2 }, { resource_type: "minerals", amount: 3 }],
  });
  return {
    makeDefinition, definition: makeDefinition(), makeEntity, entity: makeEntity(),
    donor: { ...makeEntity(), id: 42, entity_type_id: "donor", active_intent_kind: "" },
    donorDefinition: { collector: { collects: ["water"] } },
    blueprintCosts: new Map<string, Record<string, number>>(),
    revision: 0, ready: true, connected: true, playerId: "owner",
    queue: {
      handleMoveCommand: vi.fn(), handleBuildCommand: vi.fn(), handleUpgradeCommand: vi.fn(),
      handleSelfDestructCommand: vi.fn(), handleCollectCommand: vi.fn(), handleResearchCommand: vi.fn(),
      handleAssignCommand: vi.fn(), handleJettisonCargoCommand: vi.fn(),
    },
  };
});
vi.mock("@/features/gamestate/components/BootContext", () => ({ useBoot: () => ({ ready: fixture.ready }) }));
vi.mock("@/features/gamestate/connection", () => ({ gameConnection: { check: () => fixture.connected } }));
vi.mock("@/features/users/components/identity/SessionContext", () => ({ useSession: () => ({ effectivePlayerId: fixture.playerId }) }));
vi.mock("@/features/gamestate/world", () => ({ game: { world: { with: () => [fixture.entity, fixture.donor] } } }));
vi.mock("@/features/content/contentManager", () => ({ contentManager: {
  subscribe: () => () => {}, getContentVersion: () => String(fixture.revision),
  getContent: () => ({ entity_types: { builder: fixture.definition }, technologies: { sensors: { display_name: "Sensors" } } }),
  getEntityType: (id: string) => id === "builder" ? fixture.definition : id === "donor" ? fixture.donorDefinition
    : { build_cost: fixture.blueprintCosts.get(id) },
  getResourceType: () => undefined,
} }));
vi.mock("@/features/intent-queue/intentQueueManager", () => ({ intentQueue: { getEntityState: () => undefined, ...fixture.queue } }));
vi.mock("@/features/hud/components/CollectionAssignment", () => ({ CollectionAssignment: () => null }));
vi.mock("@/features/build-state/buildProgressStore", () => {
  const snapshot = {};
  return { buildProgressStore: { subscribe: () => () => {}, getSnapshot: () => snapshot, setIds: vi.fn(), removeSource: vi.fn() } };
});

import AvailableAction from "@/features/hud/components/AvailableAction";
import EntityDetailPanel from "@/features/hud/components/EntityDetailPanel";
import { HUDProvider, useHUD } from "@/features/hud/components/HUDContext";
import { hudKeys } from "@/features/input-actions";

// Model window-capture -> target -> window-bubble from actual registrations.
// The bubble probe is not Stage; native browser delivery belongs to integration.
class KeyWindow extends EventTarget {
  private readonly keyCapture = new EventTarget();

  override addEventListener(...[type, listener, options]: Parameters<EventTarget["addEventListener"]>) {
    if (type === "keydown" && (typeof options === "boolean" ? options : options?.capture)) {
      this.keyCapture.addEventListener(type, listener);
    } else {
      super.addEventListener(type, listener, options);
    }
  }

  override removeEventListener(...[type, listener, options]: Parameters<EventTarget["removeEventListener"]>) {
    if (type === "keydown" && (typeof options === "boolean" ? options : options?.capture)) {
      this.keyCapture.removeEventListener(type, listener);
    } else {
      super.removeEventListener(type, listener, options);
    }
  }

  deliverKey(event: Event, target: EventTarget, stopped: () => boolean) {
    // In a browser event.target is the same node at all three phases.
    Object.defineProperty(event, "target", { value: target });
    this.keyCapture.dispatchEvent(event);
    if (!stopped()) target.dispatchEvent(event);
    if (!stopped()) this.dispatchEvent(event);
  }
}

function SelectedEntity() {
  const value = useHUD();
  useEffect(() => { value.actions.setSelection([String(fixture.entity.id)]); }, [value.actions]);
  useEffect(() => { hud = value; }, [value]);
  return React.createElement(EntityDetailPanel);
}

let hud: ReturnType<typeof useHUD>;
let root: ReactTestRenderer;
let events: KeyWindow;
const bubble = vi.fn((_claimed: boolean) => {});
const renderPanel = () => React.createElement(HUDProvider, { persist: false, children: React.createElement(SelectedEntity) });
const refresh = async () => {
  fixture.revision++;
  await act(async () => root.update(renderPanel()));
};
const actionButtons = () => root.root.findAllByType("div").filter(node => node.props.role === "button");
const textOf = (node: ReactTestInstance) => node.children.join("");
const actionName = (button: ReactTestInstance) => textOf(button.findAllByType("span")[1]!);
const actionButton = (name: string) => actionButtons().find(button => actionName(button) === name)!;
const highlighted = () => actionButtons().filter(button => button.props["aria-pressed"]).map(actionName);
const hasText = (text: string) => root.root.findAllByType("span").some(node => textOf(node) === text);
const clickAction = async (name: string) => { await act(async () => { actionButton(name).props.onClick(); }); };
const buttons = () => root.root.findAllByType("button");
const buttonWith = (text: string) => buttons().find(button => textOf(button).includes(text))!;
const clickOption = async (button: ReactTestInstance, shiftKey = false) => {
  // Test renderer does not implement native disabled event delivery.
  if (button.props.disabled) return;
  await act(async () => { button.props.onClick({ shiftKey }); });
};
type KeyOptions = Pick<KeyboardEventInit, "code" | "repeat" | "shiftKey" | "ctrlKey" | "metaKey" | "altKey"> & {
  editableAncestor?: string; prevented?: boolean;
};
const deliverKey = async (key: string, options: KeyOptions = {}) => {
  const { editableAncestor, prevented, ...keyboard } = options;
  const target = new EventTarget();
  Object.assign(target, {
    closest: (selectors: string) => editableAncestor && selectors.split(", ").includes(editableAncestor) ? target : null,
  });
  const atTarget = vi.fn((_claimed: boolean) => {});
  target.addEventListener("keydown", event => atTarget(event.defaultPrevented));
  bubble.mockClear();
  // A browser KeyboardEvent always carries boolean modifier flags; a bare Event
  // leaves them undefined, which would silently skip the handler's Shift branch.
  const event = Object.assign(new Event("keydown", { bubbles: true, cancelable: true }),
    { shiftKey: false, ctrlKey: false, metaKey: false, altKey: false }, keyboard, { key });
  const stop = vi.spyOn(event, "stopImmediatePropagation");
  if (prevented) event.preventDefault();
  const stopped = () => stop.mock.calls.length > 0;
  await act(async () => { events.deliverKey(event, target, () => stopped() || event.cancelBubble); });
  return {
    claimed: event.defaultPrevented, stopped: stopped(),
    atTarget: atTarget.mock.calls.flat(), atBubble: bubble.mock.calls.flat(),
  };
};
const press = async (key: string, options?: KeyOptions) => (await deliverKey(key, options)).claimed;
const expectNoQueueCalls = () => {
  for (const command of Object.values(fixture.queue)) expect(command).not.toHaveBeenCalled();
};

beforeEach(async () => {
  vi.clearAllMocks();
  fixture.definition = fixture.makeDefinition();
  fixture.entity = fixture.makeEntity();
  fixture.blueprintCosts.clear();
  fixture.revision = 0;
  fixture.ready = fixture.connected = true;
  fixture.playerId = "owner";
  vi.stubGlobal("React", React);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  events = new KeyWindow();
  events.addEventListener("keydown", event => bubble(event.defaultPrevented));
  vi.stubGlobal("window", events);
  vi.stubGlobal("document", Object.assign(new EventTarget(), { documentElement: { style: { setProperty: () => {} } } }));
  await act(async () => { root = create(renderPanel()); });
});
afterEach(async () => {
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
});

it.each(["collect", "research"])("replaces the %s picker with Build, then closes Build when moving", async (previous) => {
  const previousLabel = `${previous[0]?.toUpperCase()}${previous.slice(1)}:`;
  await clickAction(previous);
  expect(highlighted()).toEqual([previous]);
  expect(hasText(previousLabel)).toBe(true);
  await clickAction("build");
  expect(highlighted()).toEqual(["build"]);
  expect(hasText(previousLabel)).toBe(false);
  expect(hasText("Build:")).toBe(true);
  expect(await press("m")).toBe(true);
  expect(highlighted()).toEqual(["move"]);
  expect(hasText("Build:")).toBe(false);
});

it.each(["distance", "repair"])("switches from Build to %s without retaining a picker", async (action) => {
  await clickAction("build");
  await clickAction(action);
  expect(highlighted()).toEqual([action]);
  expect(hasText("Build:")).toBe(false);
  expect(await press("Escape")).toBe(true);
  expect(highlighted()).toEqual([]);
});

it("keeps order status separate from selection and cancels the confirmation when switching", async () => {
  expect(hasText("intent: collect")).toBe(true);
  expect(highlighted()).toEqual([]);
  await clickAction("self destruct");
  expect(highlighted()).toEqual(["self destruct"]);
  expect(hasText("Confirm self-destruct sequence:")).toBe(true);
  await clickAction("research");
  expect(highlighted()).toEqual(["research"]);
  expect(hasText("Confirm self-destruct sequence:")).toBe(false);
  expect(fixture.queue.handleSelfDestructCommand).not.toHaveBeenCalled();
  await press("Escape");
  expect(highlighted()).toEqual([]);
  expect(hasText("Research:")).toBe(false);
  expect(hasText("intent: collect")).toBe(true);
});

it("switches from Build to Upgrade by shortcut and sends only the visible child command", async () => {
  await press("b");
  expect(highlighted()).toEqual(["build"]);
  await press("u");
  expect(highlighted()).toEqual(["upgrade"]);
  expect(hasText("Build:")).toBe(false);
  expect(hasText("Upgrade:")).toBe(true);
  await press("q");
  expect(fixture.queue.handleUpgradeCommand.mock.calls).toEqual([[41, "upgraded"]]);
  expect(fixture.queue.handleBuildCommand).not.toHaveBeenCalled();
  expect(highlighted()).toEqual([]);
  await press("b");
  await press("Q", { shiftKey: true });
  expect(fixture.queue.handleBuildCommand.mock.calls).toEqual([[41, "waypoint", true]]);
});

it("activates and toggles the same Move mode by button and logical shortcut without dispatch", async () => {
  const move = root.root.findAllByType(AvailableAction).find(node => node.props.action.name === "move")!;
  expect(move.props.action.id).toBe("entity.move");
  const key = hudKeys.entity["entity.move"].toUpperCase();
  expect(actionButton("move").props.title).toBe(`Press '${key}' to move`);
  expect(textOf(actionButton("move").findAllByType("span")[0]!)).toBe(`[${key}]`);
  await clickAction("move");
  expect(hud.selectors.selectedAction).toBe("Move");
  expect(highlighted()).toEqual(["move"]);
  expect(actionButton("move").props.title).toBe("move (selected)");
  expect(await deliverKey("M", { code: "KeyA", repeat: true })).toEqual({
    claimed: true, stopped: false, atTarget: [true], atBubble: [true],
  });
  expect(hud.selectors.selectedAction).toBe("Move");
  expect(await press("M", { code: "KeyA" })).toBe(true);
  expect(hud.selectors.selectedAction).toBeNull();
  expect(await press("a", { code: "KeyM" })).toBe(true);
  expect(hud.selectors.selectedAction).toBe("Assign");
  expect(await press("M", { code: "KeyA" })).toBe(true);
  expect(hud.selectors.selectedAction).toBe("Move");
  expect(highlighted()).toEqual(["move"]);
  await clickAction("move");
  expect(hud.selectors.selectedAction).toBeNull();
  expectNoQueueCalls();
});

it("claims A/S/D in capture only when an eligible action owns the key", async () => {
  for (const [key, action] of [["a", "Assign"], ["s", "SelfDestruct"], ["d", "Measure"]]) {
    expect(await deliverKey(key)).toEqual({ claimed: true, stopped: false, atTarget: [true], atBubble: [true] });
    expect(hud.selectors.selectedAction).toBe(action);
    await press("Escape");
  }
  fixture.playerId = "different-player";
  fixture.definition.collector.collects = [];
  await act(async () => { hud.actions.setSelection(["41", "42"]); });
  await refresh();
  for (const key of ["a", "s", "d"]) {
    expect(await deliverKey(key)).toEqual({ claimed: false, stopped: false, atTarget: [false], atBubble: [false] });
    expect(hud.selectors.selectedAction).toBeNull();
  }
  await clickAction("distance");
  expect(highlighted()).toEqual([]);
  expectNoQueueCalls();
});

it("retains readiness, prevented, editable, chord, and exact Escape guards", async () => {
  for (const options of [
    { ctrlKey: true }, { altKey: true }, { metaKey: true }, { editableAncestor: "input" },
    { editableAncestor: "textarea" }, { editableAncestor: "[contenteditable=true]" },
  ]) expect(await press("m", options)).toBe(false);
  expect(await press("m", { prevented: true })).toBe(true);
  expect(highlighted()).toEqual([]);
  fixture.ready = false;
  await refresh();
  expect(await press("m")).toBe(false);
  await clickAction("move"); // Shortcut-only guards do not affect clicks.
  expect(highlighted()).toEqual(["move"]);
  fixture.ready = true;
  fixture.connected = false;
  await refresh();
  expect(await press("Escape")).toBe(false);
  fixture.connected = true;
  expect(await press("escape")).toBe(false);
  expect(await deliverKey("Escape", { editableAncestor: "input", ctrlKey: true, repeat: true })).toEqual({
    claimed: true, stopped: false, atTarget: [true], atBubble: [true],
  });
  expect(highlighted()).toEqual([]);
  expect(await press("M", { shiftKey: true })).toBe(true);
  expect(highlighted()).toEqual(["move"]);
  expectNoQueueCalls();
});

const blueprints = (count: number) => Array.from({ length: count }, (_, slot) => ({ entity_type_id: `unit-${slot}` }));

it("switches to Build before consuming the Upgrade B slot, and uses slot 13 in Build", async () => {
  fixture.definition.builds = blueprints(15);
  fixture.definition.upgrades = blueprints(14).map(option => ({ entity_type_id: `upgrade-${option.entity_type_id}` }));
  await refresh();
  expect(await press("u")).toBe(true);
  expect(textOf(buttonWith("upgrade-unit-13"))).toContain("[B] upgrade-unit-13");
  expect(await press("b", { repeat: true })).toBe(true);
  expect(highlighted()).toEqual(["upgrade"]);
  expect(await press("b")).toBe(true);
  expect(highlighted()).toEqual(["build"]);
  expect(hasText("Upgrade:")).toBe(false);
  expect(textOf(buttonWith("unit-13"))).toContain("[B] unit-13");
  expect(await press("b", { repeat: true })).toBe(true);
  expect(highlighted()).toEqual(["build"]);
  expectNoQueueCalls();
  expect(await press("b")).toBe(true);
  expect(fixture.queue.handleBuildCommand.mock.calls).toEqual([[41, "unit-13", false]]);
  expect(highlighted()).toEqual([]);
  await clickAction("build");
  expect(textOf(buttonWith("unit-14"))).toContain("[] unit-14");
  await clickOption(buttonWith("unit-14"), true);
  expect(fixture.queue.handleBuildCommand.mock.calls).toEqual([[41, "unit-13", false], [41, "unit-14", true]]);
});

it("falls back to toggling Build when its B slot is empty and leaves B to Upgrade if Build is disabled", async () => {
  await press("b");
  expect(highlighted()).toEqual(["build"]);
  expect(await press("b")).toBe(true);
  expect(highlighted()).toEqual([]);
  fixture.definition.builds = [];
  fixture.definition.upgrades = blueprints(14);
  await refresh();
  await clickAction("build");
  expect(highlighted()).toEqual([]);
  await press("u");
  expect(await press("b")).toBe(true);
  expect(fixture.queue.handleUpgradeCommand.mock.calls).toEqual([[41, "unit-13"]]);
  expect(fixture.queue.handleBuildCommand).not.toHaveBeenCalled();
});

it("claims an unaffordable populated slot, blocks its disabled click, but admits Shift-build", async () => {
  fixture.definition.builds = blueprints(5); // A is slot 4, where it would otherwise trigger Assign.
  fixture.blueprintCosts.set("unit-4", { food: 99 });
  await refresh();
  await clickAction("build");
  const option = buttonWith("unit-4");
  expect(option.props.disabled).toBe(true);
  expect(textOf(option)).toContain("[A] unit-4");
  expect(await deliverKey("a", { code: "KeyA" })).toEqual({
    claimed: true, stopped: false, atTarget: [true], atBubble: [true],
  });
  expect(await deliverKey("f")).toEqual({ claimed: false, stopped: false, atTarget: [false], atBubble: [false] });
  await clickOption(option, true);
  expect(highlighted()).toEqual(["build"]);
  expectNoQueueCalls();
  expect(await press("A", { shiftKey: true })).toBe(true);
  expect(fixture.queue.handleBuildCommand.mock.calls).toEqual([[41, "unit-4", true]]);
  expect(highlighted()).toEqual([]);
  fixture.definition.builds = blueprints(4);
  await refresh();
  await clickAction("build");
  expect(await press("w")).toBe(true); // A populated slot still executes normally.
  expect(fixture.queue.handleBuildCommand.mock.calls.at(-1)).toEqual([41, "unit-1", false]);
  await clickAction("build");
  expect(await press("a")).toBe(true); // Empty slot falls through to top-level Assign.
  expect(highlighted()).toEqual(["assign"]);
  expect(fixture.queue.handleBuildCommand).toHaveBeenCalledTimes(2);
});

it.each(["click", "key"])("keeps an affordable Upgrade child eligible after its parent disables (%s)", async (path) => {
  await press("u");
  fixture.entity.health = 98;
  await refresh();
  expect(highlighted()).toEqual(["upgrade"]);
  expect(await press("u")).toBe(false);
  expect(buttonWith("upgraded").props.disabled).toBe(false);
  if (path === "click") await clickOption(buttonWith("upgraded"));
  else expect(await press("q")).toBe(true);
  expect(fixture.queue.handleUpgradeCommand.mock.calls).toEqual([[41, "upgraded"]]);
  expect(highlighted()).toEqual([]);
});

it("reserves Transport A and missing digits without applying Deliver All or triggering Assign", async () => {
  await press("o");
  await act(async () => { hud.actions.setSelectedAction({ kind: "Transport", donorId: "42", resourceTypeIds: [] }); });
  const food = () => buttonWith("[1] food");
  expect(buttons().some(button => textOf(button) === "[A]ll")).toBe(false);
  expect(await press("1")).toBe(true);
  expect(food().props["aria-pressed"]).toBe(true);
  expect(await deliverKey("A", { code: "KeyA" })).toEqual({
    claimed: true, stopped: false, atTarget: [true], atBubble: [true],
  });
  expect(await press("9")).toBe(true);
  expect(hud.selectors.selectedAction).toEqual({ kind: "Transport", donorId: "42", resourceTypeIds: ["food"] });
  await clickOption(buttonWith("[2] minerals"));
  expect(hud.selectors.selectedAction).toEqual({ kind: "Transport", donorId: "42", resourceTypeIds: ["minerals"] });
  await press("h");
  expect(highlighted()).toEqual(["resupply"]);
  expect(await press("9")).toBe(false);
  expect(await press("a")).toBe(true);
  expect(highlighted()).toEqual(["assign"]);
  expectNoQueueCalls();
});

it("shares Deliver Select All and resource selection across clicks and shortcuts", async () => {
  await clickAction("deliver");
  await clickOption(buttonWith("[A]ll"));
  const all = { kind: "Deliver", resourceTypeIds: ["food", "minerals"] };
  expect(hud.selectors.selectedAction).toEqual(all);
  expect(await press("1")).toBe(true);
  expect(hud.selectors.selectedAction).toEqual({ kind: "Deliver", resourceTypeIds: ["minerals"] });
  expect(await press("a")).toBe(true);
  expect(hud.selectors.selectedAction).toEqual(all);
  await clickOption(buttonWith("[1] food"));
  expect(hud.selectors.selectedAction).toEqual({ kind: "Deliver", resourceTypeIds: ["minerals"] });
  expectNoQueueCalls();
});

it.each([
  { key: "q", hint: "[q] food", assignment: { resourceTypeId: "food", nearestCompatible: false } },
  { key: "n", hint: "[n] nearest", assignment: { nearestCompatible: true } },
])("resolves Collect $key and the concrete button to the same command", async ({ key, hint, assignment }) => {
  await clickAction("collect");
  await clickOption(buttonWith(hint));
  expect(highlighted()).toEqual([]);
  await press("c");
  expect(await press(key)).toBe(true);
  expect(highlighted()).toEqual([]);
  expect(fixture.queue.handleCollectCommand.mock.calls).toEqual([
    [41, assignment, "REPLACE_ACTIVE"], [41, assignment, "REPLACE_ACTIVE"],
  ]);
});

it("retains the Collect automatic single choice, zero shared choices, and click-only Research", async () => {
  fixture.definition.collector.collects = ["food"];
  await refresh();
  expect(await press("c")).toBe(true);
  expect(highlighted()).toEqual([]);
  expect(fixture.queue.handleCollectCommand.mock.calls).toEqual([[41, { resourceTypeId: "food", nearestCompatible: false }, "REPLACE_ACTIVE"]]);
  await act(async () => { hud.actions.setSelection(["41", "42"]); });
  expect(await press("c")).toBe(true);
  expect(highlighted()).toEqual([]);
  expect(fixture.queue.handleCollectCommand).toHaveBeenCalledTimes(1);
  await press("a");
  await clickOption(buttonWith("Use automatic destination"));
  expect(fixture.queue.handleAssignCommand.mock.calls).toEqual([[41, 0], [42, 0]]);
  await clickOption(buttons().find(button => button.props["aria-label"] === "Select only builder (id: 41)")!);
  expect(hud.selectors.selectedEntities).toEqual(["41"]);
  await press("t");
  expect(await press("q")).toBe(false);
  expect(fixture.queue.handleResearchCommand).not.toHaveBeenCalled();
  await clickOption(buttonWith("Sensors"));
  expect(fixture.queue.handleResearchCommand.mock.calls).toEqual([[41, "sensors"]]);
});

const confirmationSteps = () => buttons().filter(button => /^\[[a-z]\] /.test(textOf(button)));
const activeStep = () => confirmationSteps().findIndex(button => button.props.className.includes("bg-primary"));

it.each(["shortcut", "button"])("opens the same four-step confirmation without dispatch (%s)", async (opening) => {
  if (opening === "shortcut") {
    expect(await press("s")).toBe(true);
  } else {
    await act(async () => { hud.actions.setSelection(["41", "42"]); });
    await clickAction("self destruct");
  }
  expect(confirmationSteps()).toHaveLength(4);
  expect(highlighted()).toEqual(["self destruct"]);
  expect(activeStep()).toBe(0);
  expectNoQueueCalls();
  expect(await deliverKey("Shift")).toEqual({ claimed: false, stopped: false, atTarget: [false], atBubble: [false] });
  const firstKey = textOf(confirmationSteps()[0]!).charAt(1);
  for (const key of [firstKey, "Escape"]) {
    expect(await deliverKey(key, { repeat: true })).toEqual({ claimed: true, stopped: true, atTarget: [], atBubble: [] });
    expect(activeStep()).toBe(0);
  }
  expect(await deliverKey(firstKey.toUpperCase(), { ctrlKey: true, editableAncestor: "textarea" })).toEqual({
    claimed: true, stopped: true, atTarget: [], atBubble: [],
  });
  expect(activeStep()).toBe(1);
  await clickOption(confirmationSteps()[1]!);
  expect(activeStep()).toBe(2);
  await press(textOf(confirmationSteps()[2]!).charAt(1));
  expect(activeStep()).toBe(3);
  expectNoQueueCalls();
  await clickOption(confirmationSteps()[3]!);
  expect(fixture.queue.handleSelfDestructCommand.mock.calls).toEqual(opening === "shortcut" ? [[41]] : [[41], [42]]);
  expect(highlighted()).toEqual([]);
});

it("consumes Escape and wrong letters inside confirmation and cancels on modeled outside pointerdown", async () => {
  for (const key of ["Escape", "?"]) {
    await press("s");
    expect(await deliverKey(key)).toEqual({ claimed: true, stopped: true, atTarget: [], atBubble: [] });
    expect(highlighted()).toEqual([]);
  }
  await press("s");
  await act(async () => { document.dispatchEvent(new Event("pointerdown")); });
  expect(highlighted()).toEqual([]);
  expectNoQueueCalls();
});

it.each(["selection", "player", "health", "ownership", "visibility"])("invalidates confirmation after a %s change", async (change) => {
  await clickAction("self destruct");
  await press(textOf(confirmationSteps()[0]!).charAt(1));
  expect(activeStep()).toBe(1);
  if (change === "selection") await act(async () => { hud.actions.setSelection(["42"]); });
  if (change === "player") fixture.playerId = "other";
  if (change === "health") fixture.entity.health = 0;
  if (change === "ownership") fixture.entity.owner_player_id = "other";
  if (change === "visibility") fixture.entity.remembered = { last_seen_tick: 1 };
  await refresh();
  expect(confirmationSteps()).toHaveLength(0);
  expect(hud.selectors.selectedAction).toBeNull();
  expectNoQueueCalls();
});

it("keeps open-picker shortcut restrictions off enabled Self-Destruct and Jettison clicks", async () => {
  await clickAction("research");
  expect(await press("s")).toBe(false);
  expect(await press("j")).toBe(false);
  expect(highlighted()).toEqual(["research"]);
  await clickAction("self destruct");
  expect(highlighted()).toEqual(["self destruct"]);
  expectNoQueueCalls();
  await press("Escape");
  await clickAction("research");
  await clickAction("jettison cargo");
  expect(highlighted()).toEqual([]);
  expect(fixture.queue.handleJettisonCargoCommand.mock.calls).toEqual([[41]]);
  expect(fixture.queue.handleSelfDestructCommand).not.toHaveBeenCalled();
  expect(hasText("intent: collect")).toBe(true);
});
