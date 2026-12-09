import { afterEach, expect, it, vi } from "vitest";
const redis = vi.hoisted(() => ({ get: vi.fn(), hget: vi.fn(), hgetall: vi.fn(), hmget: vi.fn() }));
vi.mock("@/lib/db/connection", () => ({ redis }));
vi.mock("@/features/users/utils/auth", () => ({ requireAuthOr401: vi.fn(async () => ({ auth: { playerId: "me" }, res: null })) }));
vi.mock("@/lib/axiom/server", () => ({ logger: { info: vi.fn(), error: vi.fn() } }));
vi.mock("@/lib/content/contentReloadStatus", () => ({ readAcceptedContent: vi.fn(async () => ({ content_revision: "content" })) }));
import { emitEventFromBuffer } from "@/lib/db/utils/delta";
import type { SseChannel } from "@/lib/db/utils/sse-channel";
import { BuildProgressStore } from "@/features/build-state/buildProgressStore";
import { GET as reconnect } from "@/app/api/v2/reconnect/route";
import { GET as progressV2 } from "@/app/api/v2/build-state/route";
import { GET as progressV3 } from "@/app/api/v3/build-state/route";
const channel = { entity_id: 1, player_id: "me", intent_id: "intent", client_cmd_id: "command", started_tick: 100,
  intent_kind: "colonize", colonize_planet_entity_id: 2, blueprint_id: "planet_blue_inhabitated", progress: 0.45 };
afterEach(() => vi.clearAllMocks());

it("reconnect forwards the colonization target and progress only for the authenticated player", async () => {
  redis.get.mockResolvedValue(JSON.stringify({ run_id: "run" }));
  redis.hget.mockResolvedValue("3");
  redis.hgetall.mockImplementation(async (key: string) => key.startsWith("snapshot_meta:") ? { tick: "120" }
    : key.endsWith(":active_intents") ? { 1: JSON.stringify(channel), 3: JSON.stringify({ ...channel, entity_id: 3, player_id: "other" }) } : {});
  const response = await reconnect();
  expect(response.status).toBe(200);
  expect((await response.json()).active_intents).toEqual([expect.objectContaining({
    intent_kind: "colonize", entity_id: 1, colonize_planet_entity_id: 2, progress: 0.45,
  })]);
});

it.each([progressV2, progressV3])("includes colonization in the existing owner-filtered progress endpoint", async get => {
  redis.hgetall.mockResolvedValue({ 1: JSON.stringify(channel), 3: JSON.stringify({ ...channel, entity_id: 3, player_id: "other" }) });
  redis.hmget.mockResolvedValue([JSON.stringify(channel), JSON.stringify({ ...channel, entity_id: 3, player_id: "other" })]);
  const response = await get(new Request("http://localhost/api/v3/build-state?ids=1,3"));
  expect(response.status).toBe(200);
  expect((await response.json()).build_state_by_entity).toEqual({ 1: { blueprint_id: "planet_blue_inhabitated", progress: 0.45 } });
});

it("delivers owner-scoped engine colonization progress through the SSE batch into the client store", async () => {
  const store = new BuildProgressStore(async () => ({}));
  const source = Symbol("colonize-progress");
  const loadError = vi.fn();
  const frames: string[] = [];
  const output = { write: async (frame: string) => {
    frames.push(frame);
    const payload = JSON.parse(frame.match(/^data: (.*)$/m)![1]!);
    store.applyStreamBatch(payload, Buffer.byteLength(frame));
  } } as unknown as SseChannel;
  store.setIds(source, ["1", "3"]);
  try {
    const batch = {
      type: "build-progress", run_id: "run", server_tick: 120, server_time_ms: 1000,
      recipients: ["me", "other"], states: [
        { entity_id: 1, owner_player_id: "me", blueprint_id: "planet_blue_inhabitated",
          progress: 0.45, progress_updated_at_unix_ms: 1000 },
        { entity_id: 3, owner_player_id: "other", blueprint_id: "planet_blue_inhabitated",
          progress: 0.9, progress_updated_at_unix_ms: 1000 },
      ],
    };
    const send = (value: typeof batch, playerId = "me") => emitEventFromBuffer(output, "120-0",
      Buffer.from(JSON.stringify(value)), loadError, undefined, playerId);
    await send(batch, "observer");
    expect(frames).toEqual([]);
    await send(batch);
    expect(store.getSnapshot()).toEqual({ 1: {
      blueprint_id: "planet_blue_inhabitated", progress: 0.45, progress_updated_at_unix_ms: 1000,
    } });
    // Server completion/cancellation clears the progress row in the same transport;
    // neither a progress row nor its removal is a completion lifecycle event.
    await send({ ...batch, server_tick: 121, states: [] });
    expect(store.getSnapshot()).toEqual({});
    expect(frames).toHaveLength(2);
    expect(frames.every(frame => frame.includes("event: build-progress"))).toBe(true);
    expect(loadError).not.toHaveBeenCalled();
  } finally {
    store.removeSource(source);
  }
});
