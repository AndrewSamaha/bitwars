import { afterEach, beforeEach, expect, it, vi } from "vitest";

const hooks = vi.hoisted(() => ({ effects: [] as Array<() => void | (() => void)> }));
vi.mock("react", () => ({
  default: {},
  useEffect: (effect: () => void | (() => void)) => { hooks.effects.push(effect); },
  useRef: (current: unknown) => ({ current }),
  useState: () => [0, vi.fn()],
}));
vi.mock("@/lib/axiom/client", () => ({ useLogger: () => ({ info: vi.fn(), debug: vi.fn(), warn: vi.fn(), error: vi.fn() }) }));
vi.mock("@/features/users/components/identity/SessionContext", () => ({ useSession: () => ({ effectivePlayerId: "me", actingAsId: null }) }));
vi.mock("@/features/hud/components/HUDContext", () => ({ useHUD: () => ({ actions: {
  clearSelection: vi.fn(), setSelectedAction: vi.fn(), setHovered: vi.fn(), setTooltip: vi.fn(),
} }) }));
vi.mock("@/features/content/contentManager", () => ({ contentManager: {
  startReporting: () => () => {}, beginWorld: vi.fn(), getEntityType: () => undefined,
} }));
vi.mock("@/features/content/contentEvents", () => ({ syncContentChangedEvent: vi.fn() }));
vi.mock("@/features/collection-routing/collectionRouting", () => ({ collectionRouting: { start: () => () => {} } }));
vi.mock("@/features/collection-routing/moveRouting", () => ({ moveRouting: { start: () => () => {} } }));
vi.mock("@/features/build-state/buildProgressStore", () => ({ buildProgressStore: { resetStream: vi.fn() } }));
// Use the real queue's root/member reconciliation, not dispatch-call assertions.
vi.mock("@/features/intent-queue/intentQueueManager", async importOriginal => {
  const actual = await importOriginal<typeof import("../src/features/intent-queue/intentQueueManager")>();
  return { ...actual, intentQueue: new actual.IntentQueueManager("test:convoy-overlay") };
});

import GameStateStreamBridge from "../src/features/gamestate/components/GameStateStreamBridge";
import { game } from "../src/features/gamestate/world";
import { intentQueue, type ConvoyOrderPayload } from "../src/features/intent-queue/intentQueueManager";

class Stream extends EventTarget {
  static current: Stream;
  static CLOSED = 2;
  readyState = 1;
  constructor(_url: string) { super(); Stream.current = this; }
  close() { this.readyState = Stream.CLOSED; }
  emit(type: string, payload: object) { this.dispatchEvent(new MessageEvent(type, { data: JSON.stringify(payload) })); }
}

const order = (root = "root", cursor = 1): ConvoyOrderPayload => ({
  intent_id: `${root}-intent`, client_cmd_id: root, last_client_cmd_id: root,
  player_id: "me", started_tick: 7, phase: "traveling", anchor: { x: 0, y: 0 },
  slots: [{ entity_id: 1, offset: { x: -3, y: 2 } }, { entity_id: 2, offset: { x: 3, y: -2 } }],
  route: { waypoints: [{ x: 0, y: 0 }, { x: 10, y: 20 }, { x: 30, y: 40 }], next_waypoint_index: cursor, direction: 1 },
});
function snapshot(orders: ConvoyOrderPayload[]) {
  Stream.current.emit("snapshot", { type: "snapshot", tick: 7, convoys: orders,
    entities: [1, 2].map(id => ({ id, owner_player_id: "me", pos: { x: id, y: 0 } })) });
}
function delta(updates: ConvoyOrderPayload[] = [], roots: string[] = []) {
  Stream.current.emit("delta", { type: "delta", tick: 8, updates: [], convoy_order_updates: updates,
    convoy_order_removals: roots.map(client_cmd_id => ({ client_cmd_id, player_id: "me" })) });
}
function entity(id: number) { return [...game.world.with("id")].find(ent => ent.id === id)!; }

let cleanups: Array<() => void> = [];
beforeEach(() => {
  vi.stubGlobal("window", new EventTarget());
  vi.stubGlobal("EventSource", Stream);
  intentQueue.resetForWorld("");
  game.runId = "";
  GameStateStreamBridge();
  for (const effect of hooks.effects.splice(0)) {
    const cleanup = effect();
    if (cleanup) cleanups.push(cleanup);
  }
});
afterEach(() => {
  for (const cleanup of cleanups.splice(0)) cleanup();
  vi.unstubAllGlobals();
});

it("hydrates Convoy member overlays with root identity and slot-adjusted current targets", () => {
  snapshot([order()]);
  expect(entity(1)).toMatchObject({ active_intent_kind: "convoy", active_intent_id: "root-intent",
    active_intent_started_tick: 7, active_intent_move_target: { x: 7, y: 22 } });
  expect(entity(2)).toMatchObject({ active_intent_kind: "convoy", active_intent_id: "root-intent",
    active_intent_move_target: { x: 13, y: 18 } });
});

it("updates existing entity targets on an intermediate route-only delta without replacing entities", () => {
  snapshot([order()]);
  const first = entity(1), second = entity(2);
  delta([order("root", 2)]);
  expect(entity(1)).toBe(first); expect(entity(2)).toBe(second);
  expect(first.active_intent_id).toBe("root-intent");
  expect(first.active_intent_move_target).toEqual({ x: 27, y: 42 });
  expect(second.active_intent_move_target).toEqual({ x: 33, y: 38 });
});

it("clears only a retired root's overlays and preserves a newer replacement member overlay", () => {
  snapshot([order()]);
  // A replacement for member 2 arrives before the old group's removal.
  delta([{ ...order("newer", 2), slots: [order().slots[1]!] }]);
  const replaced = entity(2);
  delta([], ["root"]);
  expect(entity(1).active_intent_kind).toBeUndefined();
  expect(entity(1).active_intent_id).toBeUndefined();
  expect(entity(1).active_intent_move_target).toBeUndefined();
  expect(entity(2)).toBe(replaced);
  expect(replaced).toMatchObject({ active_intent_kind: "convoy", active_intent_id: "newer-intent",
    active_intent_move_target: { x: 33, y: 38 } });
});
