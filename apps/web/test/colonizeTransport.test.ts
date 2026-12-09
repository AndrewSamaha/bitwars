import { afterEach, expect, it, vi } from "vitest";
const redis = vi.hoisted(() => ({ get: vi.fn(), hget: vi.fn(), hgetall: vi.fn(), hmget: vi.fn() }));
vi.mock("@/lib/db/connection", () => ({ redis }));
vi.mock("@/features/users/utils/auth", () => ({ requireAuthOr401: vi.fn(async () => ({ auth: { playerId: "me" }, res: null })) }));
vi.mock("@/lib/axiom/server", () => ({ logger: { info: vi.fn(), error: vi.fn() } }));
vi.mock("@/lib/content/contentReloadStatus", () => ({ readAcceptedContent: vi.fn(async () => ({ content_revision: "content" })) }));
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
