import { afterEach, expect, it, vi } from "vitest";
import { ColonizeRejectionReason as Reason, LifecycleReason, LifecycleState as State } from "@bitwars/shared/gen/intent_pb";
import { ColonizeLifecyclePresentation } from "@/features/gamestate/colonizeLifecycle";
import { IntentQueueManager, type SendIntentParams } from "@/features/intent-queue/intentQueueManager";
import { formatMessage } from "@/features/hud/messages";
import { colonizeBlocker, colonizeReasonText, planetColonizableHint } from "@/features/hud/colonizeTargets";
import type { Entity } from "@/features/gamestate/world";
import type { EntityTypeDef } from "@/features/content/contentManager";

const definition = { health: 100, colonizes: { entity_type_id: "planet_blue", duration_seconds: 120, range: 1200 } } as EntityTypeDef;
const actor: Entity = { id: 1, health: 100, entity_type_id: "habitat", owner_player_id: "me", pos: { x: 0, y: 0 }, resources: [{ resource_type: "food", amount: 4 }] };
const neutral: Entity = { id: 2, health: 100, entity_type_id: "planet_blue", owner_player_id: "universe", pos: { x: 1200, y: 0 }, resource_deposit: { amount: 10, remaining: 9 } };
const converted = (): Entity => ({ ...neutral, entity_type_id: "planet_blue_inhabitated", owner_player_id: "me", resource_deposit: null });
const lookup = { getKindForClientCmd: () => "colonize", getEntityIdForClientCmd: () => 1, getColonizeTargetForClientCmd: () => 2 };
const payload = (state: State) => ({ clientCmdId: "colonize-a", entityId: 1, playerId: "me", state, reason: LifecycleReason.NONE });
afterEach(() => { vi.unstubAllGlobals(); vi.restoreAllMocks(); });

it("preflight uses inclusive center range, live deposits, and neutral owners without mutating world state", () => {
  expect(colonizeBlocker(actor, neutral, definition, "me")).toBeNull();
  expect(colonizeBlocker(actor, { ...neutral, owner_player_id: "neutral" }, definition, "me")).toBeNull();
  expect(colonizeBlocker(actor, { ...neutral, pos: { x: 1200, y: 1 } }, definition, "me")).toBe(Reason.OUT_OF_RANGE);
  expect(colonizeBlocker(actor, { ...neutral, owner_player_id: "" }, definition, "me")).toBe(Reason.TARGET_NOT_NEUTRAL);
  expect(colonizeBlocker(actor, { ...neutral, resource_deposit: { amount: 0, remaining: 9 } }, definition, "me")).toBe(Reason.TARGET_NO_DEPOSIT);
  expect(colonizeBlocker(actor, converted(), definition, "me")).toBe(Reason.TARGET_WRONG_TYPE);
  expect(planetColonizableHint(neutral, [actor], () => definition, "me")).toBe(true);
  expect(planetColonizableHint(neutral, [{ ...actor, owner_player_id: "them" }], () => definition, "me")).toBe(false);
  expect(planetColonizableHint({ ...neutral, remembered: { last_seen_tick: 1 } }, [actor], () => definition, "me")).toBe(false);
  expect(neutral.resource_deposit?.remaining).toBe(9);
});

it.each([
  [undefined, Reason.ACTOR_MISSING],
  [{ ...actor, remembered: { last_seen_tick: 1 } }, Reason.ACTOR_MISSING],
  [{ ...actor, owner_player_id: "them" }, Reason.ACTOR_NOT_OWNED],
  [{ ...actor, health: 0 }, Reason.ACTOR_DEAD],
] as const)("explains invalid actors using server reason %s", (entity, reason) => {
  expect(colonizeBlocker(entity, neutral, definition, "me")).toBe(reason);
  expect(colonizeReasonText(reason)).not.toBe(colonizeReasonText(Reason.UNSPECIFIED));
});

it("keeps unsupported and missing targets distinct", () => {
  expect(colonizeBlocker(actor, neutral, { ...definition, colonizes: undefined }, "me")).toBe(Reason.ACTOR_UNSUPPORTED);
  expect(colonizeBlocker(actor, undefined, definition, "me")).toBe(Reason.TARGET_MISSING);
});

it("submits a first-class ordered intent without a completion cue or inventory mutation", async () => {
  const queue = new IntentQueueManager("colonize:submit");
  const send = vi.fn(async (_params: SendIntentParams) => {});
  queue.setSendCallback(send);
  queue.handleColonizeCommand(1, 2);
  await queue.whenSubmitted();
  expect(send).toHaveBeenCalledTimes(1);
  expect(send).toHaveBeenCalledWith(expect.objectContaining({ kind: "Colonize", entityId: 1, planetEntityId: 2, clientSeq: 1, policy: "REPLACE_ACTIVE" }));
  const command = send.mock.calls[0]![0];
  expect(queue.getEntityState(1).active).toMatchObject({ kind: "colonize", colonizePlanetEntityId: 2 });
  expect(queue.getKindForClientCmd(command.clientCmdId)).toBe("colonize");
  expect(queue.getColonizeTargetForClientCmd(command.clientCmdId)).toBe(2);
  queue.onLifecycleEvent({ clientCmdId: command.clientCmdId, intentId: "i", playerId: "me", serverTick: "10", state: State.ACCEPTED, reason: 0 });
  expect(queue.getEntityState(1).active?.intentId).toBe("i");
  expect(neutral.owner_player_id).toBe("universe");
  expect(actor.resources).toEqual([{ resource_type: "food", amount: 4 }]);
  queue.onLifecycleEvent({ clientCmdId: command.clientCmdId, intentId: "i", playerId: "me", serverTick: "20", state: State.FINISHED, reason: 0 });
  expect(queue.getEntityState(1).active).toBeNull();
  expect(queue.getColonizeTargetForClientCmd(command.clientCmdId)).toBe(2);
});

it("restores the target on reconnect without replaying historical success", async () => {
  vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ last_processed_client_seq: 4, active_intents: [{
    entity_id: 1, intent_kind: "colonize", intent_id: "intent", client_cmd_id: "restored", started_tick: 20,
    colonize_planet_entity_id: 2, progress: 0.7,
  }] }))));
  const queue = new IntentQueueManager("colonize:restore");
  await queue.reconcileWithServer();
  expect(queue.getEntityState(1).active).toMatchObject({ kind: "colonize", colonizePlanetEntityId: 2, intentId: "intent" });
  expect(queue.getColonizeTargetForClientCmd("restored")).toBe(2);
  const status = vi.fn(), success = vi.fn();
  const presentation = new ColonizeLifecyclePresentation(status, success);
  presentation.flush(new Map([["2", converted()]]), "me");
  expect(success).not.toHaveBeenCalled();
  expect(status).not.toHaveBeenCalled();
});

it.each(["lifecycle first", "world first"])("delivers one completion focused on the surviving planet (%s)", order => {
  const status = vi.fn(), success = vi.fn();
  const presentation = new ColonizeLifecyclePresentation(status, success);
  const world = new Map<string, Entity>([["1", actor], ["2", neutral]]);
  if (order === "lifecycle first") {
    presentation.receive(payload(State.FINISHED), lookup, "me", world);
    expect(success).not.toHaveBeenCalled();
    // A missing actor alone, or new ownership without the final type, is insufficient.
    world.delete("1");
    presentation.flush(world, "me");
    expect(success).not.toHaveBeenCalled();
    world.set("2", { ...neutral, owner_player_id: "me" });
    presentation.flush(world, "me");
    expect(success).not.toHaveBeenCalled();
  }
  world.delete("1");
  const planet = converted();
  world.set("2", planet);
  if (order === "world first") presentation.receive(payload(State.FINISHED), lookup, "me", world);
  else presentation.flush(world, "me");
  expect(success).toHaveBeenCalledTimes(1);
  expect(success).toHaveBeenCalledWith(planet);
  expect(status).toHaveBeenCalledTimes(1);
  expect(status).toHaveBeenCalledWith(expect.objectContaining({ actorEntityId: "1", planetEntityId: "2", state: "completed" }));
  presentation.receive(payload(State.FINISHED), lookup, "me", world);
  presentation.flush(world, "me");
  expect(success).toHaveBeenCalledTimes(1);
});

it("does not announce success from acceptance, observer events, last-known state, or elapsed time", () => {
  const status = vi.fn(), success = vi.fn();
  const presentation = new ColonizeLifecyclePresentation(status, success);
  const world = new Map<string, Entity>([["2", converted()]]);
  presentation.receive(payload(State.ACCEPTED), lookup, "me", world);
  presentation.flush(world, "me");
  expect(success).not.toHaveBeenCalled();
  presentation.receive(payload(State.FINISHED), lookup, "observer", world);
  expect(success).not.toHaveBeenCalled();
  world.set("2", { ...converted(), remembered: { last_seen_tick: 2 } });
  presentation.receive(payload(State.FINISHED), lookup, "me", world);
  expect(success).not.toHaveBeenCalled();
  presentation.reset();
  world.set("2", converted());
  presentation.flush(world, "me");
  expect(success).not.toHaveBeenCalled();
});

it.each([State.CANCELED, State.REJECTED])("delivers typed failures once, using the same blocker wording (state %s)", state => {
  const status = vi.fn(), success = vi.fn();
  const presentation = new ColonizeLifecyclePresentation(status, success);
  const event = { ...payload(state), colonizeRejection: { reason: Reason.OUT_OF_RANGE, planetEntityId: "2" } };
  presentation.receive(event, lookup, "me", new Map());
  presentation.receive(event, lookup, "me", new Map());
  expect(status).toHaveBeenCalledTimes(1);
  const detail = status.mock.calls[0]![0];
  expect(formatMessage({ kind: "colonize-status", detail }).message).toContain(colonizeReasonText(Reason.OUT_OF_RANGE));
  expect(success).not.toHaveBeenCalled();
});

it("preserves the generic busy rejection and explains content-change and interruption cancellations", () => {
  const status = vi.fn();
  const presentation = new ColonizeLifecyclePresentation(status, vi.fn());
  presentation.receive({ ...payload(State.REJECTED), reason: LifecycleReason.ENTITY_BUSY }, lookup, "me", new Map());
  expect(formatMessage({ kind: "colonize-status", detail: status.mock.calls[0]![0] }).message).toContain("The habitat is busy.");
  for (const reason of [Reason.CONTENT_CHANGED, Reason.INTERRUPTED]) expect(colonizeReasonText(reason)).not.toBe(colonizeReasonText(0));
});

it("uses streamed positions rather than extrapolated rendering positions for range hints", () => {
  const moving = { ...actor, pos: { x: 1200, y: 0 }, authoritative_pos: { x: -1, y: 0 } };
  expect(colonizeBlocker(moving, neutral, definition, "me")).toBe(Reason.OUT_OF_RANGE);
  expect(planetColonizableHint(neutral, [moving], () => definition, "me")).toBe(false);
});

it("keeps active colonization target metadata across a browser queue reload", async () => {
  const stored = new Map<string, string>();
  vi.stubGlobal("localStorage", { getItem: (key: string) => stored.get(key) ?? null, setItem: (key: string, value: string) => stored.set(key, value) });
  const queue = new IntentQueueManager("colonize:persisted");
  queue.setSendCallback(async () => {});
  queue.handleColonizeCommand(1, 2);
  await queue.whenSubmitted();
  const command = queue.getEntityState(1).active!.clientCmdId;
  const restored = new IntentQueueManager("colonize:persisted");
  expect(restored.getEntityState(1).active).toMatchObject({ kind: "colonize", colonizePlanetEntityId: 2 });
  expect(restored.getColonizeTargetForClientCmd(command)).toBe(2);
  expect(restored.getKindForClientCmd(command)).toBe("colonize");
});
