import React, { act, useEffect } from "react";
import { create, type ReactTestInstance, type ReactTestRenderer } from "react-test-renderer";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const fixture = vi.hoisted(() => ({
  build: vi.fn(), upgrade: vi.fn(), selfDestruct: vi.fn(),
  entity: { id: 41, entity_type_id: "builder", owner_player_id: "owner", health: 100, pos: { x: 0, y: 0 }, active_intent_kind: "collect" },
  definition: {
    health: 100, speed: 10, collector: { collects: ["food", "minerals"] }, repair: {},
    builds: [{ entity_type_id: "waypoint" }], upgrades: [{ entity_type_id: "upgraded" }], researches: ["sensors"],
  },
}));
vi.mock("@/features/gamestate/components/BootContext", () => ({ useBoot: () => ({ ready: true }) }));
vi.mock("@/features/gamestate/connection", () => ({ gameConnection: { check: () => true } }));
vi.mock("@/features/users/components/identity/SessionContext", () => ({ useSession: () => ({ effectivePlayerId: "owner" }) }));
vi.mock("@/features/gamestate/world", () => ({ game: { world: { with: () => [fixture.entity] } } }));
vi.mock("@/features/content/contentManager", () => ({ contentManager: {
  subscribe: () => () => {}, getContentVersion: () => "fixture",
  getContent: () => ({ technologies: { sensors: { display_name: "Sensors" } } }),
  getEntityType: (id: string) => id === "builder" ? fixture.definition : undefined,
  getResourceType: () => undefined,
} }));
vi.mock("@/features/intent-queue/intentQueueManager", () => ({ intentQueue: {
  getEntityState: () => undefined, handleBuildCommand: fixture.build,
  handleUpgradeCommand: fixture.upgrade, handleSelfDestructCommand: fixture.selfDestruct,
} }));
vi.mock("@/features/hud/components/CollectionAssignment", () => ({ CollectionAssignment: () => null }));

import EntityDetailPanel from "@/features/hud/components/EntityDetailPanel";
import { HUDProvider, useHUD } from "@/features/hud/components/HUDContext";

function SelectedEntity() {
  const { actions } = useHUD();
  useEffect(() => { actions.setSelection([String(fixture.entity.id)]); }, [actions]);
  return React.createElement(EntityDetailPanel);
}

let root: ReactTestRenderer;
let events: EventTarget;
const actionButtons = () => root.root.findAllByType("div").filter(node => node.props.role === "button");
const actionName = (button: ReactTestInstance) => button.findAllByType("span")[1]?.children.join("");
const highlighted = () => actionButtons().filter(button => button.props["aria-pressed"]).map(actionName);
const hasText = (text: string) => root.root.findAllByType("span").some(node => node.children.join("") === text);
const clickAction = async (name: string) => {
  await act(async () => actionButtons().find(button => actionName(button) === name)!.props.onClick());
};
const press = async (key: string, shiftKey = false) => {
  const event = Object.assign(new Event("keydown", { cancelable: true }), { key, shiftKey });
  await act(async () => { events.dispatchEvent(event); });
  return event.defaultPrevented;
};

beforeEach(async () => {
  vi.clearAllMocks();
  vi.stubGlobal("React", React);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  events = new EventTarget();
  vi.stubGlobal("window", events);
  vi.stubGlobal("document", Object.assign(new EventTarget(), { documentElement: { style: { setProperty: () => {} } } }));
  await act(async () => {
    root = create(React.createElement(HUDProvider, { persist: false, children: React.createElement(SelectedEntity) }));
  });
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
  expect(fixture.selfDestruct).not.toHaveBeenCalled();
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
  expect(fixture.upgrade.mock.calls).toEqual([[41, "upgraded"]]);
  expect(fixture.build).not.toHaveBeenCalled();
  expect(highlighted()).toEqual([]);
  await press("b");
  await press("Q", true);
  expect(fixture.build.mock.calls).toEqual([[41, "waypoint", true]]);
});
