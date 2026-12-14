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
const root = "019237a0-0000-7000-8000-000000000002";
const body = { type:"Convoy",entity_ids:[1,2],target:{x:10,y:20},
  client_cmd_id:"019237a0-0000-7000-8000-000000000001",client_seq:1,policy:"REPLACE_ACTIVE" };
const post = (payload: unknown) => POST(new NextRequest("http://localhost/api/v1/intent",{method:"POST",body:JSON.stringify(payload)}));

it("encodes root-bound Convoy append without changing member order", async () => {
  expect((await post({ ...body, policy: "APPEND", order_client_cmd_id: root })).status).toBe(200);
  const envelope = fromBinary(IntentEnvelopeSchema, mockedRedis.xaddBuffer.mock.calls[0]![6] as Uint8Array);
  expect(envelope.payload).toMatchObject({ case: "convoy", value: { entityIds: [1n,2n], destination: { x: 10, y: 20 } } });
  if (envelope.payload.case !== "convoy") throw new Error("wrong payload");
  expect(envelope.payload.value.orderClientCmdId).toHaveLength(16);
});
it("preserves legacy replacement and accepts a root-bound one-survivor edit only", async () => {
  expect((await post(body)).status).toBe(200);
  expect((await post({ ...body, entity_ids: [1] })).status).toBe(400);
  expect((await post({ ...body, entity_ids: [1], policy: "APPEND", order_client_cmd_id: root })).status).toBe(200);
});
it.each([
  { entity_ids: [] }, { entity_ids: [1,1] }, { entity_ids: [1,-2] }, { entity_ids: Array.from({length:257},(_,i)=>i+1) },
  { target: {x:null,y:1} }, {policy:"CLEAR_THEN_APPEND"}, {policy:"typo"},
  {policy:"APPEND"}, {policy:"APPEND",order_client_cmd_id:"stale"}, {order_client_cmd_id:root},
])("rejects invalid Convoy atomically at HTTP boundary: %j", async change => {
  expect((await post({...body,...change})).status).toBe(400);
  expect(mockedRedis.xaddBuffer).not.toHaveBeenCalled();
});
