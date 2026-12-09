import { afterEach, expect, it, vi } from "vitest";
import { NextRequest } from "next/server";
import { fromBinary } from "@bufbuild/protobuf";
import { IntentEnvelopeSchema } from "@bitwars/shared/gen/intent_pb";
import { ENGINE_PROTOCOL_MAJOR } from "../src/lib/constants";
const mockedRedis = vi.hoisted(() => ({ get:vi.fn(async () => null), xaddBuffer:vi.fn(async (..._args:unknown[]) => "1-0") }));
vi.mock("@/lib/db/connection", () => ({ redis: mockedRedis }));
vi.mock("@/features/users/utils/auth", () => ({ requireAuthOr401: vi.fn(async () => ({auth:{playerId:"me"},res:null})) }));
vi.mock("@/features/users/server/session-state", () => ({getPlayerSessionState:vi.fn(async () => "active")}));
import { POST } from "../src/app/api/v1/intent/route";
afterEach(() => vi.clearAllMocks());
const body = { type:"Colonize",entity_id:3,planet_entity_id:9,
  client_cmd_id:"019237a0-0000-7000-8000-000000000001",client_seq:1,policy:"REPLACE_ACTIVE" };
const post = (payload: unknown) => POST(new NextRequest("http://localhost/api/v1/intent",{method:"POST",body:JSON.stringify(payload)}));

it("forwards a first-class Colonize intent without predicting its outcome",async () => {
  expect((await post(body)).status).toBe(200);
  const bytes=mockedRedis.xaddBuffer.mock.calls[0]![6] as Uint8Array;
  const envelope=fromBinary(IntentEnvelopeSchema,bytes);
  expect(envelope.playerId).toBe("me");
  expect(envelope.protocolVersion).toBe(ENGINE_PROTOCOL_MAJOR);
  expect(envelope.payload).toMatchObject({case:"colonize",value:{entityId:3n,planetEntityId:9n}});
});

it.each(["9","9.0"])("accepts a typed planet ID supplied as a numeric string: %s",async (planetId) => {
  expect((await post({...body,planet_entity_id:planetId})).status).toBe(200);
  const bytes=mockedRedis.xaddBuffer.mock.calls[0]![6] as Uint8Array;
  const envelope=fromBinary(IntentEnvelopeSchema,bytes);
  expect(envelope.payload).toMatchObject({case:"colonize",value:{entityId:3n,planetEntityId:9n}});
});

it.each([
  {planet_entity_id:0},{planet_entity_id:-4},{planet_entity_id:1.5},{planet_entity_id:"planet"},
  {planet_entity_id:3},{entity_id:0},{entity_id:-2},{entity_id:2.5},
])("rejects an unusable Colonize target without enqueuing it: %j",async (change) => {
  expect((await post({...body,...change})).status).toBe(400);
  expect(mockedRedis.xaddBuffer).not.toHaveBeenCalled();
});
