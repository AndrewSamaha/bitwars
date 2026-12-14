import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { create, toBinary, type MessageInitShape } from "@bufbuild/protobuf";
import { parse as parseUuid } from "uuid";
import { DeltaSchema } from "@bitwars/shared/gen/delta_pb";
import { ColonizeRejectionReason, EventsStreamRecordSchema, LifecycleState, type EventsStreamRecord } from "@bitwars/shared/gen/intent_pb";
import {
  BUILD_COMPLETED_EVENT, COLONIZE_COMPLETED_EVENT, COLONIZE_STATUS_EVENT, ENTITY_EXPLODED_EVENT,
} from "@/features/gamestate/events";
import { emitEventFromBuffer } from "@/lib/db/utils/delta";
import type { SseChannel } from "@/lib/db/utils/sse-channel";
import { VisibilityFilter } from "@/lib/db/utils/visibility";

const hooks = vi.hoisted(() => ({ effects: [] as Array<() => void | (() => void)> }));
const session = vi.hoisted(() => ({ effectivePlayerId: "me", actingAsId: null }));
const logger = vi.hoisted(() => ({ info: vi.fn(), debug: vi.fn(), warn: vi.fn(), error: vi.fn() }));
const command = "0199aabb-ccdd-7ee1-8abc-0123456789ab";
vi.mock("react", () => ({
  default: {},
  useEffect: (effect: () => void | (() => void)) => { hooks.effects.push(effect); },
  useRef: (current: unknown) => ({ current }),
  useState: () => [0, vi.fn()],
}));
vi.mock("@/lib/axiom/client", () => ({ useLogger: () => logger }));
vi.mock("@/features/users/components/identity/SessionContext", () => ({ useSession: () => session }));
vi.mock("@/features/hud/components/HUDContext", () => ({ useHUD: () => ({ actions: {
  clearSelection: vi.fn(), setSelectedAction: vi.fn(), setHovered: vi.fn(), setTooltip: vi.fn(),
} }) }));
vi.mock("@/features/content/contentManager", () => ({ contentManager: {
  startReporting: () => () => {}, beginWorld: vi.fn(),
  getEntityType: () => ({ fog_memory: "forget_when_hidden", sensor: { range: 100 } }),
} }));
vi.mock("@/features/content/contentEvents", () => ({ syncContentChangedEvent: vi.fn() }));
vi.mock("@/features/collection-routing/collectionRouting", () => ({ collectionRouting: { start: () => () => {} } }));
vi.mock("@/features/collection-routing/moveRouting", () => ({ moveRouting: { start: () => () => {} } }));
vi.mock("@/features/build-state/buildProgressStore", () => ({ buildProgressStore: { resetStream: vi.fn() } }));
vi.mock("@/features/intent-queue/intentQueueManager", () => ({ intentQueue: {
  applyMoveOrders: vi.fn(), applyConvoyOrders: vi.fn(), applySentryOrders: vi.fn(), applyEscortOrders: vi.fn(), resetForWorld: vi.fn(),
  getEntityState: () => ({}), onLifecycleEvent: vi.fn(),
  getKindForClientCmd: vi.fn(() => session.effectivePlayerId === "me" ? "colonize" : null),
  getEntityIdForClientCmd: vi.fn(() => session.effectivePlayerId === "me" ? 1 : null),
  getColonizeTargetForClientCmd: vi.fn(() => session.effectivePlayerId === "me" ? 2 : undefined),
} }));

import GameStateStreamBridge from "@/features/gamestate/components/GameStateStreamBridge";
import { game } from "@/features/gamestate/world";
import { intentQueue } from "@/features/intent-queue/intentQueueManager";
import { minimapMemory } from "@/features/gamestate/minimapMemory";

class Stream extends EventTarget {
  static current: Stream;
  static CLOSED = 2;
  readyState = 1;
  constructor(_url: string) { super(); Stream.current = this; }
  close() { this.readyState = Stream.CLOSED; }
  emit(type: string, payload: object) {
    this.dispatchEvent(new MessageEvent(type, { data: JSON.stringify(payload) }));
  }
}

const habitat = { id: 1, entity_type_id: "habitat", owner_player_id: "me", health: 100, pos: { x: 0, y: 0 } };
const planet = { id: 2, entity_type_id: "planet_blue", owner_player_id: "universe", health: 100, pos: { x: 10, y: 0 },
  resource_deposit: { amount: 100, remaining: 90 } };
const entity = (id: number | string) => [...game.world.with("id")].find(value => String(value.id) === String(id));
let cleanups: Array<() => void> = [];

beforeEach(() => {
  vi.clearAllMocks();
  vi.stubGlobal("window", new EventTarget());
  vi.stubGlobal("EventSource", Stream);
  game.runId = "";
  session.effectivePlayerId = "me";
});
afterEach(() => {
  for (const cleanup of cleanups.splice(0)) cleanup();
  minimapMemory.clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

function setup(viewer: string) {
  const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
  session.effectivePlayerId = viewer;
  GameStateStreamBridge();
  for (const effect of hooks.effects.splice(0)) {
    const cleanup = effect();
    if (cleanup) cleanups.push(cleanup);
  }
  const visibility = new VisibilityFilter(viewer, { scout: { sensor: { range: 100 } } });
  Stream.current.emit("snapshot", visibility.filterSnapshot({ type: "snapshot", tick: 1, entities: [habitat, planet,
    { id: 3, entity_type_id: "scout", owner_player_id: viewer, health: 100, pos: { x: 0, y: 0 } },
  ] }));
  const exploded = vi.fn(), completed = vi.fn(), status = vi.fn(), buildCompleted = vi.fn();
  window.addEventListener(ENTITY_EXPLODED_EVENT, event => exploded((event as CustomEvent).detail));
  window.addEventListener(COLONIZE_COMPLETED_EVENT, event => completed((event as CustomEvent).detail));
  window.addEventListener(COLONIZE_STATUS_EVENT, event => status((event as CustomEvent).detail));
  window.addEventListener(BUILD_COMPLETED_EVENT, event => buildCompleted((event as CustomEvent).detail));
  const destroy = vi.fn();
  Object.assign(entity(1)!, { sprite: { destroy } });
  const errors = vi.fn();
  // Run actual protobuf decoding, JSON mapping, and per-viewer projection before
  // delivering the SSE event to the bridge, not just to its lifecycle presenter.
  const send = async (record: EventsStreamRecord) => {
    const write = vi.fn(async (frame: string) => {
      const type = frame.match(/^event: (.*)$/m)![1]!;
      const payload = JSON.parse(frame.match(/^data: (.*)$/m)![1]!);
      Stream.current.emit(type, payload);
    });
    await emitEventFromBuffer({ write } as unknown as SseChannel, "2-0",
      Buffer.from(toBinary(EventsStreamRecordSchema, record)), errors, visibility);
    expect(errors).not.toHaveBeenCalled();
    expect(logger.error).not.toHaveBeenCalled();
    expect(consoleError).not.toHaveBeenCalled();
    return write;
  };
  const lifecycle = (state: LifecycleState, dead = false) => send(create(EventsStreamRecordSchema, {
    record: { case: "lifecycle", value: { entityId: 1n, playerId: "me", clientCmdId: parseUuid(command), serverTick: 2n,
      state, ...(dead ? { colonizeRejection: { reason: ColonizeRejectionReason.ACTOR_DEAD, planetEntityId: 2n } } : {}),
    } },
  }));
  const delta = (consumed: boolean) => send(create(EventsStreamRecordSchema, {
    record: { case: "delta", value: create(DeltaSchema, {
      tick: 2n, removedEntityIds: [1n], nonDestructiveRemovedEntityIds: consumed ? [1n] : [],
      updates: consumed ? [{ id: 2n, entityTypeId: "planet_blue_inhabitated", ownerPlayerId: "me", health: 200,
        clearResourceDeposit: true, clearSupply: true,
        resources: { resources: [{ resourceType: "food", amount: 120 }, { resourceType: "minerals", amount: 25 }] },
      }] : [],
    }) },
  }));
  return { exploded, completed, status, buildCompleted, destroy, lifecycle, delta, send };
}

it.each([
  ["me", "lifecycle first"], ["me", "delta first"],
  ["observer", "lifecycle first"], ["observer", "delta first"],
])("removes consumed habitats without destruction cues for %s (%s)", async (viewer, order) => {
  const h = setup(viewer);
  minimapMemory.upsert({ ...habitat, last_seen_tick: 1 });
  if (order === "lifecycle first") {
    await h.lifecycle(LifecycleState.FINISHED);
    expect(entity(1)).toBeDefined();
    expect(entity(2)?.entity_type_id).toBe("planet_blue");
    expect(h.completed).not.toHaveBeenCalled();
  }
  await h.delta(true);
  expect(entity(1)).toBeUndefined();
  expect(minimapMemory.get(1)).toBeUndefined();
  expect(h.destroy).toHaveBeenCalledOnce();
  expect(entity(2)).toMatchObject({ entity_type_id: "planet_blue_inhabitated", owner_player_id: "me", health: 200 });
  expect(entity(2)?.resource_deposit).toBeNull();
  expect(entity(2)?.supply).toBeUndefined();
  if (viewer === "me") expect(entity(2)?.resources).toEqual([
    { resource_type: "food", amount: 120 }, { resource_type: "minerals", amount: 25 },
  ]);
  else expect(entity(2)?.resources).toBeUndefined();
  expect(h.exploded).not.toHaveBeenCalled();
  if (order === "delta first") {
    expect(h.completed).not.toHaveBeenCalled();
    await h.lifecycle(LifecycleState.FINISHED);
  }
  await h.lifecycle(LifecycleState.FINISHED);
  expect(h.completed).toHaveBeenCalledTimes(viewer === "me" ? 1 : 0);
  if (viewer === "me") expect(h.status).toHaveBeenCalledWith(expect.objectContaining({ state: "completed", planetEntityId: "2" }));
  else expect(intentQueue.getKindForClientCmd).not.toHaveBeenCalled();
  expect(h.exploded).not.toHaveBeenCalled();
  expect(h.buildCompleted).not.toHaveBeenCalled();
});

it.each(["me", "observer"])("does not need a queued intent or lifecycle to suppress marked removal for %s", async viewer => {
  const h = setup(viewer);
  await h.delta(true);
  expect(entity(1)).toBeUndefined();
  expect(h.destroy).toHaveBeenCalledOnce();
  expect(h.exploded).not.toHaveBeenCalled();
  expect(h.completed).not.toHaveBeenCalled();
  expect(intentQueue.getKindForClientCmd).not.toHaveBeenCalled();
});

it.each([
  ["me", "lifecycle first"], ["me", "delta first"],
  ["observer", "lifecycle first"], ["observer", "delta first"],
])("retains genuine habitat death feedback during a channel for %s (%s)", async (viewer, order) => {
  const h = setup(viewer);
  await h.lifecycle(LifecycleState.IN_PROGRESS);
  if (viewer === "me") expect(entity(1)?.active_intent_kind).toBe("colonize");
  if (order === "lifecycle first") await h.lifecycle(LifecycleState.CANCELED, true);
  await h.delta(false);
  if (order === "delta first") await h.lifecycle(LifecycleState.CANCELED, true);
  expect(h.exploded).toHaveBeenCalledOnce();
  expect(h.exploded).toHaveBeenCalledWith(expect.objectContaining({ id: 1, entity_type_id: "habitat" }));
  expect(entity(1)).toBeUndefined();
  expect(h.destroy).toHaveBeenCalledOnce();
  expect(entity(2)).toMatchObject(planet);
  expect(h.completed).not.toHaveBeenCalled();
  expect(h.buildCompleted).not.toHaveBeenCalled();
  if (viewer === "me") expect(h.status).toHaveBeenCalledWith(expect.objectContaining({ state: "cancelled", reason: ColonizeRejectionReason.ACTOR_DEAD }));
});

it("normalizes marker IDs and never treats a marker alone as removal or as a future death exemption", () => {
  const h = setup("me");
  const delta = (fields: object) => Stream.current.emit("delta", { type: "delta", tick: 2, updates: [], ...fields });
  delta({ non_destructive_removed_entity_ids: [1] });
  expect(entity(1)).toBeDefined();
  delta({ removed_entity_ids: ["1"] });
  expect(h.exploded).toHaveBeenCalledOnce();
  delta({ updates: [habitat] });
  delta({ removed_entity_ids: [1], non_destructive_removed_entity_ids: ["1"] });
  expect(entity(1)).toBeUndefined();
  expect(h.exploded).toHaveBeenCalledOnce();
});

it("suppresses only marked removals in a delta that also contains a genuine death", () => {
  const h = setup("me");
  Stream.current.emit("delta", { type: "delta", tick: 2, updates: [],
    removed_entity_ids: [1, 3], non_destructive_removed_entity_ids: ["1"],
  });
  expect(entity(1)).toBeUndefined();
  expect(entity(3)).toBeUndefined();
  expect(h.exploded).toHaveBeenCalledOnce();
  expect(h.exploded).toHaveBeenCalledWith(expect.objectContaining({ id: 3 }));
  expect(h.completed).not.toHaveBeenCalled();
});

it("applies explicit supply clears while sparse omissions retain existing deposit state", async () => {
  const h = setup("me");
  const update = (updates: MessageInitShape<typeof DeltaSchema>) => h.send(create(EventsStreamRecordSchema, {
    record: { case: "delta", value: create(DeltaSchema, updates) },
  }));
  await update({ tick: 2n, updates: [{ id: 1n, supply: {
    depotId: 1n, operational: false, waitingFor: "colonize",
  } }] });
  expect(entity(1)?.supply?.waiting_for).toBe("colonize");
  await update({ tick: 3n, updates: [{ id: 1n, health: 99 }, { id: 2n, health: 99 }] });
  expect(entity(1)?.supply?.waiting_for).toBe("colonize");
  expect(entity(2)?.resource_deposit).toEqual(planet.resource_deposit);
  await update({ tick: 4n, updates: [{ id: 1n, clearSupply: true }, { id: 2n, clearResourceDeposit: true }] });
  expect(entity(1)?.supply).toBeUndefined();
  expect(Object.hasOwn(entity(1)!, "supply")).toBe(false);
  expect(entity(2)?.resource_deposit).toBeNull();
  expect(h.exploded).not.toHaveBeenCalled();
  expect(h.completed).not.toHaveBeenCalled();
});
